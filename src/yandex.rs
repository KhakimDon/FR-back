//! Shared helpers for talking to the authenticated Yandex Taxi API
//! (`ya-authproxy`): credentials from env, auto-refreshing CSRF token, and a
//! `post_json` that retries once on 401.

use reqwest::header::{ACCEPT_LANGUAGE, AUTHORIZATION, COOKIE, ORIGIN, REFERER, USER_AGENT};

use crate::{error::AppError, AppState};

const CSRF_URL: &str = "https://ya-authproxy.taxi.yandex.ru/csrf_token";

/// Browser-like UA so Yandex treats the call like the Turbo App web client.
pub const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/149.0.0.0 Safari/537.36";

/// In-memory cache of the Yandex CSRF token (auto-refreshed from cookies).
#[derive(Debug, Clone)]
pub struct CsrfCache {
    pub token: String,
    /// Unix seconds when the token stops being valid.
    pub expires_at: i64,
}

/// Read an env var, returning None if unset or blank.
pub fn env_opt(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

/// Fetch a fresh CSRF token from Yandex using the session cookies.
async fn fetch_csrf(state: &AppState) -> Result<(String, i64), AppError> {
    let cookie = env_opt("YANDEX_COOKIE")
        .ok_or_else(|| AppError::Upstream("YANDEX_COOKIE is not set in .env".into()))?;

    let resp = state
        .http
        .post(CSRF_URL)
        .header(COOKIE, cookie)
        .header(ORIGIN, "https://taxi.yandex.ru")
        .header(REFERER, "https://taxi.yandex.ru/")
        .header(USER_AGENT, UA)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("csrf request failed: {e}")))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Upstream(format!("csrf read failed: {e}")))?;

    if !status.is_success() {
        return Err(AppError::Upstream(format!(
            "csrf_token returned {status}: {text} — likely YANDEX_COOKIE expired, refresh it in .env"
        )));
    }

    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| AppError::Upstream(format!("csrf invalid JSON: {e}")))?;

    let token = v["sk"]
        .as_str()
        .ok_or_else(|| AppError::Upstream("csrf response has no 'sk'".into()))?
        .to_string();
    let max_age = v["max-age-seconds"].as_i64().unwrap_or(3600);

    Ok((token, max_age))
}

/// Return a valid CSRF token, refreshing if absent/near-expiry or `force`d.
pub async fn get_csrf(state: &AppState, force: bool) -> Result<String, AppError> {
    let now = chrono::Utc::now().timestamp();

    if !force {
        let guard = state.csrf.read().await;
        if let Some(c) = guard.as_ref() {
            if now < c.expires_at - 60 {
                return Ok(c.token.clone());
            }
        }
    }

    let (token, max_age) = fetch_csrf(state).await?;
    let mut guard = state.csrf.write().await;
    *guard = Some(CsrfCache {
        token: token.clone(),
        expires_at: now + max_age,
    });
    tracing::info!("refreshed Yandex CSRF token (valid {max_age}s)");
    Ok(token)
}

/// Build and send a POST to an authenticated Yandex endpoint with the given CSRF.
async fn send(
    state: &AppState,
    url: &str,
    body: &serde_json::Value,
    csrf: &str,
) -> Result<(reqwest::StatusCode, String), AppError> {
    let mut rb = state
        .http
        .post(url)
        .header(ORIGIN, "https://taxi.yandex.ru")
        .header(REFERER, "https://taxi.yandex.ru/")
        .header(USER_AGENT, UA)
        .header(ACCEPT_LANGUAGE, "ru")
        .header("x-requested-with", "XMLHttpRequest")
        .header("x-taxi", format!("{UA} turboapp_taxi"))
        .header("x-csrf-token", csrf)
        .json(body);

    if let Some(cookie) = env_opt("YANDEX_COOKIE") {
        rb = rb.header(COOKIE, cookie);
    }
    if let Some(uid) = env_opt("YANDEX_USERID") {
        rb = rb.header("x-yataxi-userid", uid);
    }
    if let Some(phone) = env_opt("YANDEX_PHONE_ID") {
        rb = rb.header("x-personal-phone-id", phone);
    }
    if let Some(auth) = env_opt("YANDEX_AUTHORIZATION") {
        rb = rb.header(AUTHORIZATION, auth);
    }

    let resp = rb
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("request failed: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Upstream(format!("read body failed: {e}")))?;
    Ok((status, text))
}

/// POST a JSON body to an authenticated Yandex endpoint, using the cached CSRF
/// token and retrying once with a fresh token on 401. Returns parsed JSON.
pub async fn post_json(
    state: &AppState,
    url: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    let csrf = get_csrf(state, false).await?;
    let (mut status, mut text) = send(state, url, body, &csrf).await?;

    if status == reqwest::StatusCode::UNAUTHORIZED {
        tracing::warn!("{url} -> 401, refreshing CSRF and retrying");
        let csrf = get_csrf(state, true).await?;
        (status, text) = send(state, url, body, &csrf).await?;
    }

    if !status.is_success() {
        return Err(AppError::Upstream(format!("yandex returned {status}: {text}")));
    }

    serde_json::from_str(&text)
        .map_err(|e| AppError::Upstream(format!("invalid JSON from yandex: {e}")))
}
