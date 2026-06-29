//! Shared client for the Uklon PWA API (`m.uklon.com.ua/api/...`).
//!
//! Auth is a short-lived Bearer JWT (~1h) plus a few identifying headers, all
//! read from env (`UKLON_*`). When the token expires, calls return 401 with a
//! hint to refresh `UKLON_TOKEN` in `.env`.

use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, AUTHORIZATION, REFERER, USER_AGENT};

use crate::{error::AppError, yandex::env_opt, AppState};

pub const BASE: &str = "https://m.uklon.com.ua";
const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/149.0.0.0 Safari/537.36";
const UKLON_AGENT: &str = "UklonPwa/1.35.0";

/// Attach the standard Uklon headers (auth + identifying headers) to a request.
fn with_headers(mut rb: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder, AppError> {
    let token = env_opt("UKLON_TOKEN")
        .ok_or_else(|| AppError::Upstream("UKLON_TOKEN is not set in .env".into()))?;

    rb = rb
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
    Ok(rb)
}

async fn finish(resp: reqwest::Response) -> Result<serde_json::Value, AppError> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon read body failed: {e}")))?;

    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(AppError::Upstream(
            "uklon returned 401 — UKLON_TOKEN expired, refresh it in .env".into(),
        ));
    }
    if !status.is_success() {
        return Err(AppError::Upstream(format!("uklon returned {status}: {text}")));
    }
    serde_json::from_str(&text)
        .map_err(|e| AppError::Upstream(format!("invalid JSON from uklon: {e}")))
}

/// GET a JSON resource from Uklon. `path` starts with `/api/...`.
pub async fn get_json(state: &AppState, path: &str) -> Result<serde_json::Value, AppError> {
    let rb = with_headers(state.http.get(format!("{BASE}{path}")))?;
    let resp = rb
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon request failed: {e}")))?;
    finish(resp).await
}

/// POST a JSON body to Uklon. `path` starts with `/api/...`.
/// (Used by the upcoming fare-estimate call.)
#[allow(dead_code)]
pub async fn post_json(
    state: &AppState,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    let rb = with_headers(state.http.post(format!("{BASE}{path}")))?.json(body);
    let resp = rb
        .send()
        .await
        .map_err(|e| AppError::Upstream(format!("uklon request failed: {e}")))?;
    finish(resp).await
}
