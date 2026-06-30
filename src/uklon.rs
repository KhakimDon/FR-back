//! Client for the Uklon PWA API (`m.uklon.com.ua/api/...`).
//!
//! Auth is a short-lived Bearer JWT (~1h). It is refreshed AUTOMATICALLY via the
//! OAuth refresh flow (`POST api/v1/account/auth`, `grant_type=refresh_token`),
//! analogous to how `yandex` mints its CSRF token from the session cookie.
//!
//! The long-lived secret is `UKLON_REFRESH_TOKEN` (env seed). Uklon ROTATES the
//! refresh token on each refresh, so the latest pair is persisted in the
//! `provider_tokens` table and cached in memory (`AppState.uklon_token`).

use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, AUTHORIZATION, REFERER, USER_AGENT};

use crate::{error::AppError, yandex::env_opt, AppState};

pub const BASE: &str = "https://m.uklon.com.ua";
const AUTH_PATH: &str = "/api/v1/account/auth";
const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/149.0.0.0 Safari/537.36";
const UKLON_AGENT: &str = "UklonPwa/1.35.0";

/// In-memory cache of the current Uklon token pair.
#[derive(Clone)]
pub struct TokenCache {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds when the access token stops being valid.
    pub expires_at: i64,
}

// ----------------------------- refresh flow -----------------------------

/// Current refresh token: memory cache → DB (`provider_tokens`) → env seed.
async fn current_refresh_token(state: &AppState) -> Result<String, AppError> {
    if let Some(c) = state.uklon_token.read().await.as_ref() {
        if !c.refresh_token.is_empty() {
            return Ok(c.refresh_token.clone());
        }
    }
    let db: Option<Option<String>> =
        sqlx::query_scalar("SELECT refresh_token FROM provider_tokens WHERE provider = 'uklon'")
            .fetch_optional(&state.pool)
            .await?;
    if let Some(Some(rt)) = db {
        if !rt.trim().is_empty() {
            return Ok(rt);
        }
    }
    env_opt("UKLON_REFRESH_TOKEN").ok_or_else(|| {
        AppError::Upstream(
            "uklon: нет refresh_token — задайте UKLON_REFRESH_TOKEN в .env (нужно обновить токен)"
                .into(),
        )
    })
}

/// Exchange the refresh token for a fresh access token; persist the new pair.
async fn refresh(state: &AppState) -> Result<TokenCache, AppError> {
    let client_id = env_opt("UKLON_CLIENT_ID")
        .ok_or_else(|| AppError::Upstream("UKLON_CLIENT_ID is not set".into()))?;
    let client_secret = env_opt("UKLON_CLIENT_SECRET")
        .ok_or_else(|| AppError::Upstream("UKLON_CLIENT_SECRET is not set".into()))?;
    let refresh_token = current_refresh_token(state).await?;

    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("refresh_token", refresh_token.as_str()),
    ];

    let mut rb = state
        .http
        .post(format!("{BASE}{AUTH_PATH}"))
        .header(ACCEPT, "application/json, text/plain, */*")
        .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9,uk;q=0.7")
        .header(USER_AGENT, UA)
        .header(REFERER, format!("{BASE}/order"))
        .header("uklon-agent", UKLON_AGENT);
    if let Some(v) = env_opt("UKLON_APP_UID") {
        rb = rb.header("app_uid", v);
    }
    if let Some(v) = env_opt("UKLON_LOCALE") {
        rb = rb.header("locale", v);
    }

    let resp = rb
        .form(&form)
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon auth request failed: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon auth read failed: {e}")))?;

    if !status.is_success() {
        return Err(AppError::Upstream(format!(
            "uklon refresh token rejected ({status}): {text} — обновите UKLON_REFRESH_TOKEN в .env"
        )));
    }

    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| AppError::Upstream(format!("uklon auth invalid JSON: {e}")))?;
    let access_token = v["access_token"]
        .as_str()
        .ok_or_else(|| AppError::Upstream("uklon auth: no access_token in response".into()))?
        .to_string();
    // Uklon rotates the refresh token; keep the old one if a new one is absent.
    let new_refresh = v["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&refresh_token)
        .to_string();
    // The access-token JWT lives ~1h; the response's expires_in can describe the
    // longer grant, so cap it. The 401-retry is the backstop either way.
    let expires_in = v["expires_in"].as_i64().unwrap_or(3600).clamp(60, 3600);
    let expires_at = chrono::Utc::now().timestamp() + expires_in;

    // Persist the latest pair (refresh-token rotation survives restarts).
    let expires_dt = chrono::DateTime::from_timestamp(expires_at, 0);
    sqlx::query(
        "INSERT INTO provider_tokens (provider, access_token, refresh_token, expires_at, updated_at) \
         VALUES ('uklon', $1, $2, $3, now()) \
         ON CONFLICT (provider) DO UPDATE SET \
             access_token = EXCLUDED.access_token, \
             refresh_token = EXCLUDED.refresh_token, \
             expires_at = EXCLUDED.expires_at, \
             updated_at = now()",
    )
    .bind(&access_token)
    .bind(&new_refresh)
    .bind(expires_dt)
    .execute(&state.pool)
    .await?;

    let cache = TokenCache {
        access_token,
        refresh_token: new_refresh,
        expires_at,
    };
    *state.uklon_token.write().await = Some(cache.clone());
    tracing::info!("refreshed Uklon access token (valid {expires_in}s)");
    Ok(cache)
}

/// Return a valid access token, refreshing if absent/near-expiry or `force`d.
///
/// Preference: fresh in-memory cache → refresh via refresh_token → static
/// `UKLON_TOKEN` fallback (manual mode, used only if no refresh_token is set).
async fn access_token(state: &AppState, force: bool) -> Result<String, AppError> {
    let now = chrono::Utc::now().timestamp();
    if !force {
        if let Some(c) = state.uklon_token.read().await.as_ref() {
            if !c.access_token.is_empty() && now < c.expires_at - 60 {
                return Ok(c.access_token.clone());
            }
        }
    }
    match refresh(state).await {
        Ok(c) => Ok(c.access_token),
        Err(refresh_err) => {
            // No refresh_token configured yet → fall back to a static access token.
            match env_opt("UKLON_TOKEN") {
                Some(tok) => Ok(tok),
                None => Err(refresh_err),
            }
        }
    }
}

// ----------------------------- requests -----------------------------

fn api_headers(rb: reqwest::RequestBuilder, token: &str) -> reqwest::RequestBuilder {
    let mut rb = rb
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(ACCEPT, "application/json, text/plain, */*")
        .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9,uk;q=0.7")
        .header(USER_AGENT, UA)
        .header(REFERER, format!("{BASE}/order"))
        .header("uklon-agent", UKLON_AGENT);
    if let Some(v) = env_opt("UKLON_APP_UID") {
        rb = rb.header("app_uid", v);
    }
    if let Some(v) = env_opt("UKLON_CLIENT_ID") {
        rb = rb.header("client_id", v);
    }
    if let Some(v) = env_opt("UKLON_CITY") {
        rb = rb.header("city", v);
    }
    if let Some(v) = env_opt("UKLON_LOCALE") {
        rb = rb.header("locale", v);
    }
    rb
}

async fn send(
    state: &AppState,
    method: &reqwest::Method,
    path: &str,
    body: Option<&serde_json::Value>,
    token: &str,
) -> Result<(reqwest::StatusCode, String), AppError> {
    let url = format!("{BASE}{path}");
    let mut rb = api_headers(state.http.request(method.clone(), url), token);
    if let Some(b) = body {
        rb = rb.json(b);
    }
    let resp = rb
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon request failed: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon read body failed: {e}")))?;
    Ok((status, text))
}

fn finish(status: reqwest::StatusCode, text: String) -> Result<serde_json::Value, AppError> {
    if !status.is_success() {
        return Err(AppError::Upstream(format!("uklon returned {status}: {text}")));
    }
    if text.trim().is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|e| AppError::Upstream(format!("invalid JSON from uklon: {e}")))
}

/// Send a request to Uklon, auto-refreshing the access token and retrying once
/// on 401.
async fn request(
    state: &AppState,
    method: reqwest::Method,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, AppError> {
    let token = access_token(state, false).await?;
    let (status, text) = send(state, &method, path, body, &token).await?;

    if status == reqwest::StatusCode::UNAUTHORIZED {
        tracing::warn!("uklon {path} -> 401, refreshing access token and retrying");
        let token = access_token(state, true).await?;
        let (status, text) = send(state, &method, path, body, &token).await?;
        return finish(status, text);
    }
    finish(status, text)
}

/// GET a JSON resource from Uklon. `path` starts with `/api/...`.
pub async fn get_json(state: &AppState, path: &str) -> Result<serde_json::Value, AppError> {
    request(state, reqwest::Method::GET, path, None).await
}

/// POST a JSON body to Uklon. `path` starts with `/api/...`.
pub async fn post_json(
    state: &AppState,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    request(state, reqwest::Method::POST, path, Some(body)).await
}

/// DELETE with a JSON body (used to cancel an order). `path` starts with `/api/...`.
pub async fn delete_json(
    state: &AppState,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    request(state, reqwest::Method::DELETE, path, Some(body)).await
}
