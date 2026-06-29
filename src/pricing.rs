use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{error::AppError, yandex, AppState};

const ROUTESTATS_URL: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/routestats";

/// Request body: the route to price.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RoutestatsRequest {
    /// Route points as `[lon, lat]`, from origin to destination (2..=5 points).
    #[schema(example = json!([[69.327258, 41.327032], [69.272919, 41.283741]]))]
    pub route: Vec<[f64; 2]>,
}

/// Query options for the pricing endpoint.
#[derive(Debug, Deserialize, IntoParams)]
pub struct PriceOpts {
    /// Return the full raw Yandex response instead of the simplified price list.
    pub raw: Option<bool>,
}

/// One tariff with its price for the route.
#[derive(Debug, Serialize, ToSchema)]
pub struct Tariff {
    /// Internal class id, e.g. `start`, `business`, `vip`.
    pub class: String,
    /// Human name, e.g. `Старт`, `Комфорт`.
    pub name: String,
    /// Final price as a number (in the zone currency), if parseable.
    pub price: Option<f64>,
    /// Pre-formatted price text, e.g. `24000 сум`.
    pub price_text: String,
    /// Estimated wait for a car, e.g. `4 мин`.
    pub waiting: Option<String>,
    /// Estimated wait in seconds.
    pub waiting_seconds: Option<i64>,
}

/// Simplified price list for a route.
#[derive(Debug, Serialize, ToSchema)]
pub struct PriceList {
    /// Currency sign, e.g. `сум`.
    pub currency: String,
    /// ISO currency code, e.g. `UZS`.
    pub currency_code: String,
    /// Route distance, e.g. `8,1 км`.
    pub distance: Option<String>,
    /// Route time, e.g. `21 мин`.
    pub time: Option<String>,
    /// Yandex offer id for this estimate.
    pub offer: Option<String>,
    pub tariffs: Vec<Tariff>,
}

/// Fetch a fresh price offer id for `class` on the given route.
///
/// Each order needs a fresh `offer` (it expires after ~1-2 min). Returns the
/// class-specific offer, falling back to the top-level one.
pub async fn fetch_offer(
    state: &AppState,
    route: &[[f64; 2]],
    class: &str,
) -> Result<String, AppError> {
    let body = serde_json::json!({
        "id": yandex::env_opt("YANDEX_USERID").unwrap_or_default(),
        "route": route,
        "format_currency": true,
        "summary_version": 2,
        "supports_paid_options": true,
        "tariff_requirements": [],
    });

    let v = yandex::post_json(state, ROUTESTATS_URL, &body).await?;

    if let Some(arr) = v["service_levels"].as_array() {
        for s in arr {
            if s["class"].as_str() == Some(class) {
                if let Some(offer) = s["offer"].as_str() {
                    return Ok(offer.to_string());
                }
            }
        }
    }

    v["offer"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::Upstream("routestats returned no offer".into()))
}

/// Build the simplified price list from the raw Yandex response.
fn to_price_list(v: &serde_json::Value) -> PriceList {
    let currency = v["currency_rules"]["sign"].as_str().unwrap_or("").to_string();
    let currency_code = v["currency_rules"]["code"].as_str().unwrap_or("").to_string();

    let str_opt = |x: &serde_json::Value| x.as_str().map(str::to_string);

    let tariffs = v["service_levels"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|s| {
                    let price = s["max_price_as_decimal"].as_f64().or_else(|| {
                        s["prices"]["args"]["final_price"]
                            .as_str()
                            .and_then(|x| x.parse().ok())
                    });
                    let final_price_str = s["prices"]["args"]["final_price"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| price.map(|p| format!("{p:.0}")))
                        .unwrap_or_default();
                    Tariff {
                        class: s["class"].as_str().unwrap_or("").to_string(),
                        name: s["name"].as_str().unwrap_or("").to_string(),
                        price,
                        price_text: format!("{final_price_str} {currency}").trim().to_string(),
                        waiting: str_opt(&s["estimated_waiting"]["message"]),
                        waiting_seconds: s["estimated_waiting"]["seconds"].as_i64(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    PriceList {
        currency,
        currency_code,
        distance: str_opt(&v["distance"]),
        time: str_opt(&v["time"]),
        offer: str_opt(&v["offer"]),
        tariffs,
    }
}

/// Get the price list per tariff for a route.
///
/// Proxies to Yandex `routestats` with the caller's Yandex credentials (from
/// env). The CSRF token is fetched and refreshed automatically.
///
/// Returns a simplified price list by default; pass `?raw=true` for the full
/// upstream JSON.
#[utoipa::path(
    post,
    path = "/api/routestats",
    tag = "pricing",
    params(PriceOpts),
    request_body = RoutestatsRequest,
    responses(
        (status = 200, description = "Price list per tariff", body = PriceList),
        (status = 400, description = "Bad route", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream (Yandex) error, e.g. 401 if not authorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn routestats(
    State(state): State<AppState>,
    Query(opts): Query<PriceOpts>,
    Json(req): Json<RoutestatsRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    if req.route.len() < 2 {
        return Err(AppError::Validation(
            "route must contain at least 2 points [lon,lat]".into(),
        ));
    }

    // 3.0/routestats body. `id` must match x-yataxi-userid.
    let body = serde_json::json!({
        "id": yandex::env_opt("YANDEX_USERID").unwrap_or_default(),
        "route": req.route,
        "format_currency": true,
        "summary_version": 2,
        "supports_paid_options": true,
        "tariff_requirements": [],
    });

    let value = yandex::post_json(&state, ROUTESTATS_URL, &body).await?;

    if opts.raw.unwrap_or(false) {
        return Ok(Json(value));
    }

    let price_list = to_price_list(&value);
    Ok(Json(serde_json::to_value(price_list).unwrap_or(value)))
}
