//! Provider abstraction over multiple taxi services.
//!
//! Each integration row (see `integrations`) carries a `provider_code` that
//! selects a code-side adapter implementing [`TaxiProvider`]. Adapters fetch
//! prices from their own upstream API and normalize them into our unified
//! [`ProviderTariff`] shape, so the frontend speaks ONE format regardless of
//! the source. Yandex is the first adapter; add more by implementing the trait
//! and registering it in [`provider_for`].

use axum::{
    async_trait,
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{error::AppError, uklon, yandex, AppState};

// ----------------------------- unified shapes -----------------------------

/// One normalized tariff offered by a provider for the requested route.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProviderTariff {
    /// Provider-internal class id, e.g. `econom`, `business`.
    pub class: String,
    /// Human name, e.g. `Эконом`, `Комфорт`.
    pub name: String,
    /// Numeric price (zone currency), if parseable.
    pub price: Option<f64>,
    /// Pre-formatted price, e.g. `24 000 сум`.
    pub price_text: String,
    /// Estimated wait for a car in seconds (pickup ETA), if known.
    pub eta_seconds: Option<i64>,
    /// Human ETA, e.g. `4 мин`.
    pub eta_text: Option<String>,
    /// Opaque token the provider needs to place an order for this tariff.
    pub offer: Option<String>,
}

/// A provider "block" with its tariffs for the route. One per enabled
/// integration. `available=false` means we have no working adapter / it failed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProviderQuote {
    /// Integration id (from the admin "Интеграции" section).
    pub integration_id: Uuid,
    /// Adapter code, e.g. `yandex`.
    pub provider_code: Option<String>,
    /// Display name.
    pub name: String,
    /// Display logo (URL or data URI).
    pub logo_url: Option<String>,
    /// Whether tariffs were fetched successfully.
    pub available: bool,
    pub currency: Option<String>,
    pub distance: Option<String>,
    pub time: Option<String>,
    /// Cheapest numeric price across tariffs (for the collapsed block).
    pub min_price: Option<f64>,
    /// Cheapest price, pre-formatted.
    pub min_price_text: Option<String>,
    /// All tariffs of this provider (shown when the block is expanded).
    pub tariffs: Vec<ProviderTariff>,
    /// Error message when `available=false`.
    pub error: Option<String>,
}

/// What an adapter returns for a route (before we attach integration display info).
pub struct QuoteResult {
    pub currency: String,
    pub distance: Option<String>,
    pub time: Option<String>,
    pub tariffs: Vec<ProviderTariff>,
}

/// Request body: the route to price.
#[derive(Debug, Deserialize, ToSchema)]
pub struct QuoteRequest {
    /// Route points `[lon, lat]`, origin → destination (2..=5 points).
    #[schema(example = json!([[69.327258, 41.327032], [69.272919, 41.283741]]))]
    pub route: Vec<[f64; 2]>,
}

// ------------------------------- trait -------------------------------

/// A taxi service adapter: fetches and normalizes tariffs (and later orders).
#[async_trait]
pub trait TaxiProvider: Send + Sync {
    /// Stable code matching `integrations.provider_code`. Used to route orders
    /// to the right adapter (coming next).
    #[allow(dead_code)]
    fn code(&self) -> &'static str;
    /// Price the route, returning normalized tariffs.
    async fn quote(&self, state: &AppState, route: &[[f64; 2]]) -> Result<QuoteResult, AppError>;
}

/// Registry: map an integration's `provider_code` to its adapter.
/// Returns `None` for codes we don't implement yet (display-only integrations).
pub fn provider_for(code: &str) -> Option<Box<dyn TaxiProvider>> {
    match code {
        "yandex" => Some(Box::new(YandexProvider)),
        "uklon" => Some(Box::new(UklonProvider)),
        _ => None,
    }
}

// --------------------------- Yandex adapter ---------------------------

const YANDEX_ROUTESTATS_URL: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/routestats";

pub struct YandexProvider;

#[async_trait]
impl TaxiProvider for YandexProvider {
    fn code(&self) -> &'static str {
        "yandex"
    }

    async fn quote(&self, state: &AppState, route: &[[f64; 2]]) -> Result<QuoteResult, AppError> {
        let body = serde_json::json!({
            "id": yandex::env_opt("YANDEX_USERID").unwrap_or_default(),
            "route": route,
            "format_currency": true,
            "summary_version": 2,
            "supports_paid_options": true,
            "tariff_requirements": [],
        });

        let v = yandex::post_json(state, YANDEX_ROUTESTATS_URL, &body).await?;
        Ok(normalize_yandex(&v))
    }
}

/// Map a raw Yandex routestats response into our unified shape.
fn normalize_yandex(v: &serde_json::Value) -> QuoteResult {
    let currency = v["currency_rules"]["sign"].as_str().unwrap_or("").to_string();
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
                    ProviderTariff {
                        class: s["class"].as_str().unwrap_or("").to_string(),
                        name: s["name"].as_str().unwrap_or("").to_string(),
                        price,
                        price_text: format!("{final_price_str} {currency}").trim().to_string(),
                        eta_seconds: s["estimated_waiting"]["seconds"].as_i64(),
                        eta_text: str_opt(&s["estimated_waiting"]["message"]),
                        offer: str_opt(&s["offer"]),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    QuoteResult {
        currency,
        distance: str_opt(&v["distance"]),
        time: str_opt(&v["time"]),
        tariffs,
    }
}

// --------------------------- Uklon adapter ---------------------------

pub struct UklonProvider;

#[async_trait]
impl TaxiProvider for UklonProvider {
    fn code(&self) -> &'static str {
        "uklon"
    }

    async fn quote(&self, state: &AppState, _route: &[[f64; 2]]) -> Result<QuoteResult, AppError> {
        // TODO: wire the real fare/price-estimate endpoint once we have its
        // request/response shape (capture it from m.uklon.com.ua/order).
        //
        // For now we do a live connectivity probe against a known endpoint so
        // the integration surfaces a truthful status:
        //   - token expired  -> 401 error ("refresh UKLON_TOKEN")
        //   - token valid     -> the "fare endpoint not wired yet" message below
        let _balance = uklon::get_json(state, "/api/v1/payments/wallet-balance").await?;
        Err(AppError::Upstream(
            "uklon: соединение есть, но эндпоинт расчёта цены ещё не подключён — \
             пришлите запрос fare estimate со страницы /order"
                .into(),
        ))
    }
}

// ------------------------------ helpers ------------------------------

/// Minimal integration row needed to build a quote block.
#[derive(sqlx::FromRow)]
struct IntegrationRow {
    id: Uuid,
    name: String,
    logo_url: Option<String>,
    provider_code: Option<String>,
}

fn min_price(tariffs: &[ProviderTariff]) -> (Option<f64>, Option<String>) {
    tariffs
        .iter()
        .filter(|t| t.price.is_some())
        .min_by(|a, b| {
            a.price
                .unwrap()
                .partial_cmp(&b.price.unwrap())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|t| (t.price, Some(t.price_text.clone())))
        .unwrap_or((None, None))
}

/// Build a `ProviderQuote` for one integration (calling its adapter if any).
async fn quote_one(state: &AppState, row: IntegrationRow, route: &[[f64; 2]]) -> ProviderQuote {
    let mut quote = ProviderQuote {
        integration_id: row.id,
        provider_code: row.provider_code.clone(),
        name: row.name,
        logo_url: row.logo_url,
        available: false,
        currency: None,
        distance: None,
        time: None,
        min_price: None,
        min_price_text: None,
        tariffs: vec![],
        error: None,
    };

    let adapter = row.provider_code.as_deref().and_then(provider_for);
    let Some(adapter) = adapter else {
        quote.error = Some("no adapter for this provider yet".into());
        return quote;
    };

    match adapter.quote(state, route).await {
        Ok(res) => {
            let (mp, mpt) = min_price(&res.tariffs);
            quote.available = true;
            quote.currency = Some(res.currency);
            quote.distance = res.distance;
            quote.time = res.time;
            quote.min_price = mp;
            quote.min_price_text = mpt;
            quote.tariffs = res.tariffs;
        }
        Err(e) => {
            quote.error = Some(e.to_string());
        }
    }
    quote
}

fn validate_route(route: &[[f64; 2]]) -> Result<(), AppError> {
    if route.len() < 2 {
        return Err(AppError::Validation(
            "route must contain at least 2 points [lon,lat]".into(),
        ));
    }
    Ok(())
}

// ------------------------------ endpoints ------------------------------

/// Quotes from ALL enabled providers for a route (one block per integration).
///
/// Public (browsing prices needs no auth). Disabled integrations are skipped.
/// Providers without a working adapter come back with `available=false`.
#[utoipa::path(
    post,
    path = "/api/providers/quotes",
    tag = "providers",
    request_body = QuoteRequest,
    responses(
        (status = 200, description = "Quotes per provider", body = [ProviderQuote]),
        (status = 400, description = "Bad route", body = crate::error::ErrorResponse)
    )
)]
pub async fn quotes(
    State(state): State<AppState>,
    Json(req): Json<QuoteRequest>,
) -> Result<Json<Vec<ProviderQuote>>, AppError> {
    validate_route(&req.route)?;

    let rows = sqlx::query_as::<_, IntegrationRow>(
        "SELECT id, name, logo_url, provider_code FROM integrations \
         WHERE enabled = true ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;

    // Sequential for now (only Yandex live). Can be parallelized when there are
    // many providers — each adapter call is independent.
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(quote_one(&state, row, &req.route).await);
    }
    Ok(Json(out))
}

/// Quote a single provider (the block the user tapped). Public.
#[utoipa::path(
    post,
    path = "/api/providers/{id}/quote",
    tag = "providers",
    params(("id" = String, Path, description = "Integration id")),
    request_body = QuoteRequest,
    responses(
        (status = 200, description = "Quote for one provider", body = ProviderQuote),
        (status = 400, description = "Bad route", body = crate::error::ErrorResponse),
        (status = 404, description = "Integration not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn quote_provider(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<QuoteRequest>,
) -> Result<Json<ProviderQuote>, AppError> {
    validate_route(&req.route)?;

    let row = sqlx::query_as::<_, IntegrationRow>(
        "SELECT id, name, logo_url, provider_code FROM integrations WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::NotFound)?;

    Ok(Json(quote_one(&state, row, &req.route).await))
}
