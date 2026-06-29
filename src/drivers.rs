use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{error::AppError, AppState};

const YANDEX_URL: &str =
    "https://ya-authproxy.taxi.yandex.ru/integration/turboapp/v1/nearestdrivers";

/// Query parameters for the nearest-drivers lookup.
#[derive(Debug, Deserialize, IntoParams)]
pub struct NearestQuery {
    /// Longitude of the search point.
    #[param(example = 69.327258)]
    pub lon: f64,
    /// Latitude of the search point.
    #[param(example = 41.327032)]
    pub lat: f64,
    /// Comma-separated tariff classes. Defaults to `start` (базовый тариф в UZ).
    #[param(example = "start")]
    pub classes: Option<String>,
    /// Ask Yandex for a simplified (shorter) track. Defaults to `true`.
    pub simplify: Option<bool>,
}

/// A single position point of a driver's recent track.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Position {
    pub lon: f64,
    pub lat: f64,
    /// Heading in degrees, if known.
    pub direction: Option<f64>,
    /// Speed in m/s, if known.
    pub speed: Option<f64>,
    /// ISO-8601 timestamp of this position.
    pub timestamp: String,
}

/// A nearby driver returned by Yandex.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Driver {
    pub id: String,
    /// Tariff class the driver is shown under (e.g. `econom`).
    pub display_tariff: String,
    /// Whether the driver is currently free.
    pub free: bool,
    pub static_icon: Option<bool>,
    /// Recent track, newest first. `[0]` is the current position.
    pub positions: Vec<Position>,
}

/// Response with the nearby drivers.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct NearestDriversResponse {
    pub drivers: Vec<Driver>,
}

/// Find nearby Yandex drivers around a point.
///
/// Proxies the request to Yandex Turbo App `nearestdrivers` and returns the
/// drivers with their recent tracks.
#[utoipa::path(
    get,
    path = "/api/drivers/nearest",
    tag = "drivers",
    params(NearestQuery),
    responses(
        (status = 200, description = "Nearby drivers", body = NearestDriversResponse),
        (status = 502, description = "Upstream (Yandex) error", body = crate::error::ErrorResponse)
    )
)]
pub async fn nearest_drivers(
    State(state): State<AppState>,
    Query(q): Query<NearestQuery>,
) -> Result<Json<NearestDriversResponse>, AppError> {
    let classes: Vec<String> = q
        .classes
        .as_deref()
        .unwrap_or("start")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Mirror the payload a real Yandex Turbo App client sends.
    let body = serde_json::json!({
        "id": uuid::Uuid::new_v4().simple().to_string(),
        "point": [q.lon, q.lat],
        "classes": classes,
        "current_drivers": [],
        "is_retro": false,
        "simplify": q.simplify.unwrap_or(true),
    });

    // This is a read-only lookup, so retry transient network errors / 5xx.
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }
        match state.http.post(YANDEX_URL).json(&body).send().await {
            Ok(resp) => {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if status.is_success() {
                    let parsed: NearestDriversResponse = serde_json::from_str(&text)
                        .map_err(|e| AppError::Upstream(format!("unexpected response shape: {e}")))?;
                    return Ok(Json(parsed));
                }
                // 4xx won't fix itself — fail fast; retry only 5xx.
                if !status.is_server_error() {
                    return Err(AppError::Upstream(format!("yandex returned {status}: {text}")));
                }
                last_err = format!("yandex returned {status}: {text}");
            }
            Err(e) => last_err = format!("request failed: {e}"),
        }
    }
    Err(AppError::Upstream(format!("after retries: {last_err}")))
}
