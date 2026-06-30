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
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{admin, auth::AuthUser, error::AppError, orders, pricing, uklon, yandex, AppState};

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

/// Connection/credentials health of a provider.
pub enum ProviderHealth {
    /// Reachable and authorized.
    Ok,
    /// Credentials/token expired — needs a refresh.
    TokenExpired,
    /// Some other failure.
    Error(String),
}

/// Normalized order request (provider-agnostic).
pub struct OrderRequest {
    pub route: Vec<[f64; 2]>,
    /// Address text per route point (Yandex's orderdraft REQUIRES it). Aligned
    /// with `route` by index; `""` when unknown.
    pub addresses: Vec<String>,
    /// Tariff/product to order (provider class id, e.g. `start` / `Econom`).
    pub class: Option<String>,
    pub payment_type: Option<String>,
    pub comment: Option<String>,
    /// Pre-fetched offer / fare id (optional; adapters fetch fresh if absent).
    pub offer: Option<String>,
}

impl OrderRequest {
    fn address(&self, i: usize) -> Option<&str> {
        self.addresses.get(i).map(String::as_str).filter(|s| !s.is_empty())
    }
}

/// Result of placing (or drafting) an order.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderResult {
    /// Upstream order id (present once placed/drafted).
    pub order_ref: Option<String>,
    /// `false` = nothing dispatched (draft / availability check only).
    pub committed: bool,
    /// `draft` | `ready` | `committed`.
    pub status: String,
    /// Raw upstream response of the last step.
    pub upstream: serde_json::Value,
}

/// Assigned car (once a driver accepts).
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct Car {
    pub model: Option<String>,
    pub plate: Option<String>,
    pub color: Option<String>,
}

/// Assigned driver.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct Driver {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub rating: Option<f64>,
}

/// Normalized live status of an order (provider-agnostic).
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderStatusOut {
    pub order_ref: String,
    /// Unified status: `search` | `accepted` | `driving` | `waiting` |
    /// `transporting` | `complete` | `cancelled` (+ raw fallthrough).
    pub status: Option<String>,
    /// Human ETA to pickup, e.g. `4 мин`.
    pub eta: Option<String>,
    pub eta_seconds: Option<i64>,
    /// Present once a driver is assigned.
    pub car: Option<Car>,
    pub driver: Option<Driver>,
    /// Raw upstream payload (for debugging / extra fields).
    pub raw: serde_json::Value,
}

/// A taxi service adapter: fetches/normalizes tariffs, checks health, and orders.
#[async_trait]
pub trait TaxiProvider: Send + Sync {
    /// Stable code matching `integrations.provider_code`.
    #[allow(dead_code)]
    fn code(&self) -> &'static str;
    /// Price the route, returning normalized tariffs.
    async fn quote(&self, state: &AppState, route: &[[f64; 2]]) -> Result<QuoteResult, AppError>;
    /// Lightweight credentials check (used by the admin status indicator).
    async fn health(&self, state: &AppState) -> ProviderHealth;
    /// Place an order. With `confirm=false` it stops BEFORE dispatching a car
    /// (draft / availability check). With `confirm=true` it places a REAL order.
    async fn order(
        &self,
        state: &AppState,
        req: &OrderRequest,
        confirm: bool,
    ) -> Result<OrderResult, AppError>;
    /// Cancel a previously placed order by its upstream id.
    async fn cancel(
        &self,
        state: &AppState,
        order_ref: &str,
    ) -> Result<serde_json::Value, AppError>;
    /// Live status of an order (status, ETA, assigned car/driver).
    async fn status(
        &self,
        state: &AppState,
        order_ref: &str,
    ) -> Result<OrderStatusOut, AppError>;
}

fn str_opt(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_string).filter(|s| !s.is_empty())
}

/// Number that may arrive as a JSON number OR a string (e.g. rating "4.84").
fn num_opt(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().replace(',', ".").parse().ok()))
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

    async fn health(&self, state: &AppState) -> ProviderHealth {
        // Refreshing the CSRF token validates the session cookie.
        match yandex::get_csrf(state, true).await {
            Ok(_) => ProviderHealth::Ok,
            Err(e) => {
                let s = e.to_string();
                if s.contains("expired") || s.contains("YANDEX_COOKIE") || s.contains("401") {
                    ProviderHealth::TokenExpired
                } else {
                    ProviderHealth::Error(s)
                }
            }
        }
    }

    async fn order(
        &self,
        state: &AppState,
        req: &OrderRequest,
        confirm: bool,
    ) -> Result<OrderResult, AppError> {
        const DRAFT: &str = "https://ya-authproxy.taxi.yandex.ru/external/3.0/orderdraft";
        const COMMIT: &str = "https://ya-authproxy.taxi.yandex.ru/external/3.0/ordercommit";
        const STATUS: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/taxiontheway";

        let class = req.class.as_deref().unwrap_or("start").to_string();
        let payment_type = req.payment_type.as_deref().unwrap_or("cash").to_string();
        let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();

        let offer = match req.offer.clone() {
            Some(o) => o,
            None => pricing::fetch_offer(state, &req.route, &class).await?,
        };

        let route_objs: Vec<serde_json::Value> = req
            .route
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut o = serde_json::json!({ "geopoint": p });
                if let Some(name) = req.address(i) {
                    o["fullname"] = serde_json::json!(name);
                    o["short_text"] = serde_json::json!(name);
                }
                o
            })
            .collect();
        let draft_body = serde_json::json!({
            "id": userid, "offer": offer, "class": [class], "route": route_objs,
            "payment": { "type": payment_type, "payment_method_id": payment_type },
            "requirements": {}, "parks": [], "tariffv2": true,
            "dont_call": false, "dont_sms": false,
            "comment": req.comment.clone().unwrap_or_default(),
        });

        let draft = yandex::post_json(state, DRAFT, &draft_body).await?;
        let order_ref = draft["orderid"]
            .as_str()
            .or_else(|| draft["id"].as_str())
            .map(str::to_string);

        if !confirm {
            return Ok(OrderResult {
                order_ref,
                committed: false,
                status: "draft".into(),
                upstream: draft,
            });
        }

        let oid = order_ref
            .clone()
            .ok_or_else(|| AppError::Upstream("draft returned no orderid to commit".into()))?;
        let poll = serde_json::json!({ "id": userid, "orderid": oid, "format_currency": true });
        for _ in 0..4 {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let _ = yandex::post_json(state, STATUS, &poll).await;
        }
        let commit = yandex::post_json(state, COMMIT, &serde_json::json!({ "id": userid, "orderid": oid })).await?;
        tracing::warn!("REAL Yandex order committed: {oid}");
        Ok(OrderResult {
            order_ref,
            committed: true,
            status: "committed".into(),
            upstream: commit,
        })
    }

    async fn cancel(&self, state: &AppState, order_ref: &str) -> Result<serde_json::Value, AppError> {
        const STATUS: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/taxiontheway";
        let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();
        let body = serde_json::json!({
            "id": userid, "orderid": order_ref, "break": "user",
            "show_text": true, "format_currency": true,
        });
        yandex::post_json(state, STATUS, &body).await
    }

    async fn status(&self, state: &AppState, order_ref: &str) -> Result<OrderStatusOut, AppError> {
        const STATUS: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/taxiontheway";
        let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();
        let body = serde_json::json!({
            "id": userid, "orderid": order_ref, "format_currency": true,
        });
        let v = yandex::post_json(state, STATUS, &body).await?;

        // Yandex puts BOTH driver and car fields inside the `driver` object.
        let d = &v["driver"];
        let driver = if d.is_object() {
            Some(Driver {
                name: str_opt(&d["name"]).or_else(|| str_opt(&d["short_name"])),
                phone: str_opt(&d["phone"]),
                rating: num_opt(&d["rating"]),
            })
        } else {
            None
        };
        let car = if d["model"].is_string() || d["plates"].is_string() {
            Some(Car {
                model: str_opt(&d["model"]),
                plate: str_opt(&d["plates"]).or_else(|| str_opt(&d["yellow_car_number"])),
                color: str_opt(&d["color"]),
            })
        } else {
            None
        };

        // ETA to pickup lives in routeinfo.time_left (seconds).
        let eta_seconds = v["routeinfo"]["time_left"]
            .as_f64()
            .map(|x| x as i64)
            .or_else(|| v["time_left_raw"].as_i64());

        Ok(OrderStatusOut {
            order_ref: order_ref.to_string(),
            status: str_opt(&v["status"]).or_else(|| str_opt(&v["status_for_client"])),
            eta: None, // frontend formats from eta_seconds
            eta_seconds,
            car,
            driver,
            raw: v,
        })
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

    async fn quote(&self, state: &AppState, route: &[[f64; 2]]) -> Result<QuoteResult, AppError> {
        // POST /api/v1/fare-estimate. Body needs a client-generated `fare_id`
        // and the route as `{points:[{name,lat,lng}]}` (our points are [lon,lat]).
        let fare_id = Uuid::new_v4().simple().to_string();
        let points: Vec<serde_json::Value> = route
            .iter()
            .map(|p| serde_json::json!({ "name": "", "lat": p[1], "lng": p[0] }))
            .collect();
        let body = serde_json::json!({
            "fare_id": fare_id,
            "include_route_info": true,
            "route": { "points": points },
        });

        let v = uklon::post_json(state, "/api/v1/fare-estimate", &body).await?;
        Ok(normalize_uklon(&v))
    }

    async fn health(&self, state: &AppState) -> ProviderHealth {
        match uklon::get_json(state, "/api/v1/payments/wallet-balance").await {
            Ok(_) => ProviderHealth::Ok,
            Err(e) => {
                let s = e.to_string().to_lowercase();
                // Auth/credential problems → "нужно обновить токен".
                let token_issue = ["401", "expired", "refresh", "обновит", "unauthor"]
                    .iter()
                    .any(|k| s.contains(k));
                if token_issue {
                    ProviderHealth::TokenExpired
                } else {
                    ProviderHealth::Error(e.to_string())
                }
            }
        }
    }

    async fn order(
        &self,
        state: &AppState,
        req: &OrderRequest,
        confirm: bool,
    ) -> Result<OrderResult, AppError> {
        let product_type = req.class.clone().unwrap_or_else(|| "Standard".into());

        // A fresh fare-estimate gives a valid fare_id + the product's extra_cost.
        let fare_id = Uuid::new_v4().simple().to_string();
        let points: Vec<serde_json::Value> = req
            .route
            .iter()
            .enumerate()
            .map(|(i, p)| {
                serde_json::json!({ "name": req.address(i).unwrap_or(""), "lat": p[1], "lng": p[0] })
            })
            .collect();
        let fe_body = serde_json::json!({
            "fare_id": fare_id, "include_route_info": true, "route": { "points": points },
        });
        let fe = uklon::post_json(state, "/api/v1/fare-estimate", &fe_body).await?;

        let product = fe["product_fares"]
            .as_array()
            .and_then(|a| {
                a.iter().find(|p| {
                    p["product_type"]
                        .as_str()
                        .map(|s| s.eq_ignore_ascii_case(&product_type))
                        .unwrap_or(false)
                })
            })
            .ok_or_else(|| AppError::Upstream(format!("uklon: product '{product_type}' unavailable")))?;
        let extra_cost = product["extra"].as_f64().unwrap_or(0.0);

        // Without confirm we stop here — nothing is dispatched.
        if !confirm {
            return Ok(OrderResult {
                order_ref: None,
                committed: false,
                status: "ready".into(),
                upstream: fe,
            });
        }

        let cash_id = yandex::env_opt("UKLON_CASH_PAYMENT_ID")
            .unwrap_or_else(|| "6a81c070bcdc4aa6814317a50b022e97".into());
        let order_body = serde_json::json!({
            "fare_id": fare_id,
            "product_type": product["product_type"],
            "extra_cost": extra_cost,
            "payment_method_id": cash_id,
            "comment": req.comment.clone().unwrap_or_default(),
        });
        let resp = uklon::post_json(state, "/api/v1/orders", &order_body).await?;
        let order_ref = resp["id"]
            .as_str()
            .or_else(|| resp.as_str())
            .map(str::to_string);
        tracing::warn!("REAL Uklon order placed: {order_ref:?}");
        Ok(OrderResult {
            order_ref,
            committed: true,
            status: "committed".into(),
            upstream: resp,
        })
    }

    async fn cancel(&self, state: &AppState, order_ref: &str) -> Result<serde_json::Value, AppError> {
        let body = serde_json::json!({ "comment": "", "reason": "client" });
        uklon::delete_json(state, &format!("/api/v1/orders/{order_ref}"), &body).await
    }

    async fn status(&self, state: &AppState, order_ref: &str) -> Result<OrderStatusOut, AppError> {
        let v = uklon::get_json(state, &format!("/api/v1/orders/{order_ref}")).await?;

        // Uklon statuses → our unified vocabulary (matches the frontend).
        let status = v["status"].as_str().map(|s| match s {
            "processing_started" | "processing" | "suspended" | "resumed" => "search",
            "accepted" => "accepted",
            "arrived" => "waiting",
            "run" | "running" => "transporting",
            "completed" => "complete",
            "canceled" | "cancelled" => "cancelled",
            other => other,
        }
        .to_string());

        let veh = &v["vehicle"];
        let car = if veh.is_object() {
            let model = match (str_opt(&veh["make"]), str_opt(&veh["model"])) {
                (Some(mk), Some(md)) => Some(format!("{mk} {md}")),
                (Some(mk), None) => Some(mk),
                (None, md) => md.or_else(|| str_opt(&veh["brand"])),
            };
            Some(Car {
                model,
                plate: str_opt(&veh["license_plate"]),
                color: str_opt(&veh["color"]),
            })
        } else {
            None
        };

        let drv = &v["driver"];
        let driver = if drv.is_object() {
            Some(Driver {
                name: str_opt(&drv["name"]),
                phone: str_opt(&drv["phone"]),
                rating: num_opt(&drv["rating"]),
            })
        } else {
            None
        };

        Ok(OrderStatusOut {
            order_ref: order_ref.to_string(),
            status,
            eta: str_opt(&v["pickup_eta_text"]),
            eta_seconds: v["pickup_eta"].as_i64().or_else(|| v["arrival_distance_time"].as_i64()),
            car,
            driver,
            raw: v,
        })
    }
}

/// Map a raw Uklon `/api/v1/fare-estimate` response into our unified shape.
fn normalize_uklon(v: &serde_json::Value) -> QuoteResult {
    let currency = v["currency_symbol"]
        .as_str()
        .or_else(|| v["currency"].as_str())
        .unwrap_or("")
        .to_string();

    let distance = v["route"]["distance_meters"]
        .as_f64()
        .map(|m| format!("{:.1} км", m / 1000.0));
    let time = v["route"]["duration_seconds"]
        .as_i64()
        .map(|s| format!("{} мин", (s + 59) / 60));
    let fare_id = v["fare_id"].as_str();

    let tariffs = v["product_fares"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|p| p["availability"]["available"].as_bool().unwrap_or(true))
                // "Delivery" is a courier product, not a passenger ride — exclude it.
                .filter(|p| {
                    !p["product_type"]
                        .as_str()
                        .map(|s| s.eq_ignore_ascii_case("delivery"))
                        .unwrap_or(false)
                })
                .map(|p| {
                    // The app's total = low + extra (booking fee).
                    let low = p["low"].as_f64().unwrap_or(0.0);
                    let extra = p["extra"].as_f64().unwrap_or(0.0);
                    let price = low + extra;
                    let eta = p["pickup_eta"].as_i64();
                    let class = p["product_type"].as_str().unwrap_or("").to_string();
                    ProviderTariff {
                        class: class.to_lowercase(),
                        name: class,
                        price: Some(price),
                        price_text: format!("{} {}", price as i64, currency).trim().to_string(),
                        eta_seconds: eta,
                        eta_text: eta.map(|s| format!("{} мин", (s + 59) / 60)),
                        offer: fare_id.map(str::to_string),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    QuoteResult {
        currency,
        distance,
        time,
        tariffs,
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

// ------------------------------ order ------------------------------

/// Body for placing an order with a chosen provider + tariff.
#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderBody {
    /// Route `[lon, lat]`, pickup → destination (2..=5 points).
    pub route: Vec<[f64; 2]>,
    /// Address text per route point (REQUIRED by Yandex). Same order as `route`.
    pub addresses: Option<Vec<String>>,
    /// Tariff/product class to order (provider class, e.g. `start` / `Econom`).
    pub class: Option<String>,
    #[schema(example = "cash")]
    pub payment_type: Option<String>,
    pub comment: Option<String>,
    /// Pre-fetched offer / fare id from the quote (optional).
    pub offer: Option<String>,
}

/// Whether to actually dispatch a car.
#[derive(Debug, Deserialize, IntoParams)]
pub struct OrderOpts {
    /// `true` → place a REAL order (dispatches a driver, real money!).
    /// Default `false` → stop before dispatch (draft / availability check).
    pub confirm: Option<bool>,
}

async fn load_adapter(
    state: &AppState,
    id: Uuid,
) -> Result<Box<dyn TaxiProvider>, AppError> {
    let row = sqlx::query_as::<_, IntegrationRow>(
        "SELECT id, name, logo_url, provider_code FROM integrations WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::NotFound)?;

    row.provider_code
        .as_deref()
        .and_then(provider_for)
        .ok_or_else(|| AppError::Validation("no adapter for this provider".into()))
}

/// Place an order with a provider (auth required). `?confirm=true` dispatches a
/// real car. Without it, returns a draft / availability check (no car).
#[utoipa::path(
    post,
    path = "/api/providers/{id}/order",
    tag = "providers",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "Integration id"), OrderOpts),
    request_body = OrderBody,
    responses(
        (status = 200, description = "Order placed or drafted", body = OrderResult),
        (status = 400, description = "Bad request", body = crate::error::ErrorResponse),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream error", body = crate::error::ErrorResponse)
    )
)]
pub async fn place_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(opts): Query<OrderOpts>,
    Json(body): Json<OrderBody>,
) -> Result<Json<OrderResult>, AppError> {
    if body.route.len() < 2 {
        return Err(AppError::Validation(
            "route must contain at least 2 points [lon,lat]".into(),
        ));
    }
    let adapter = load_adapter(&state, id).await?;
    let req = OrderRequest {
        route: body.route.clone(),
        addresses: body.addresses.clone().unwrap_or_default(),
        class: body.class.clone(),
        payment_type: body.payment_type.clone(),
        comment: body.comment.clone(),
        offer: body.offer.clone(),
    };
    let confirm = opts.confirm.unwrap_or(false);
    let res = adapter.order(&state, &req, confirm).await?;

    // Record in our order history (scoped to the user).
    let route_json = serde_json::Value::Array(
        body.route.iter().map(|p| serde_json::json!({ "geopoint": p })).collect(),
    );
    let hist_status = if res.committed { "committed" } else { "draft" };
    if let Err(e) = orders::record_order(
        &state.pool,
        user.user_id,
        res.order_ref.as_deref(),
        hist_status,
        body.class.as_deref().unwrap_or(""),
        body.payment_type.as_deref().unwrap_or(""),
        body.offer.as_deref().unwrap_or(""),
        &route_json,
    )
    .await
    {
        tracing::error!("failed to record order history: {e}");
    }

    Ok(Json(res))
}

/// Live status of an order placed with a provider (auth required). Poll this.
#[utoipa::path(
    get,
    path = "/api/providers/{id}/order/{order_ref}",
    tag = "providers",
    security(("bearer_auth" = [])),
    params(
        ("id" = String, Path, description = "Integration id"),
        ("order_ref" = String, Path, description = "Upstream order id")
    ),
    responses(
        (status = 200, description = "Normalized order status", body = OrderStatusOut),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream error", body = crate::error::ErrorResponse)
    )
)]
pub async fn order_status(
    State(state): State<AppState>,
    _user: AuthUser,
    Path((id, order_ref)): Path<(Uuid, String)>,
) -> Result<Json<OrderStatusOut>, AppError> {
    let adapter = load_adapter(&state, id).await?;
    Ok(Json(adapter.status(&state, &order_ref).await?))
}

/// Cancel an order placed with a provider (auth required).
#[utoipa::path(
    post,
    path = "/api/providers/{id}/order/{order_ref}/cancel",
    tag = "providers",
    security(("bearer_auth" = [])),
    params(
        ("id" = String, Path, description = "Integration id"),
        ("order_ref" = String, Path, description = "Upstream order id")
    ),
    responses(
        (status = 200, description = "Cancellation result (raw upstream)"),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream error", body = crate::error::ErrorResponse)
    )
)]
pub async fn cancel_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, order_ref)): Path<(Uuid, String)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let adapter = load_adapter(&state, id).await?;
    let v = adapter.cancel(&state, &order_ref).await?;
    if let Err(e) = orders::mark_cancelled(&state.pool, user.user_id, &order_ref).await {
        tracing::error!("failed to mark order cancelled: {e}");
    }
    Ok(Json(v))
}

// --------------------------- admin health ---------------------------

/// Health/status of one integration's provider, for the admin panel.
#[derive(Debug, Serialize, ToSchema)]
pub struct IntegrationHealth {
    pub integration_id: Uuid,
    pub provider_code: Option<String>,
    /// `ok` | `token_expired` | `no_adapter` | `disabled` | `error`.
    #[schema(example = "token_expired")]
    pub status: String,
    /// Extra context when `status = error`.
    pub detail: Option<String>,
}

#[derive(sqlx::FromRow)]
struct HealthRow {
    id: Uuid,
    provider_code: Option<String>,
    enabled: bool,
}

/// Check credentials/connection of every integration's provider (admin).
///
/// Lets the panel show a status like "нужно обновить токен" instead of an
/// integration silently failing. Hits each provider's upstream, so it's a bit
/// slower than a plain list.
#[utoipa::path(
    get,
    path = "/api/admin/health",
    tag = "admin",
    security(("admin_auth" = [])),
    responses(
        (status = 200, description = "Per-integration provider health", body = [IntegrationHealth]),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn health(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<IntegrationHealth>>, AppError> {
    admin::require_admin(&headers)?;

    let rows = sqlx::query_as::<_, HealthRow>(
        "SELECT id, provider_code, enabled FROM integrations ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let (status, detail): (String, Option<String>) = if !r.enabled {
            ("disabled".into(), None)
        } else {
            match r.provider_code.as_deref().and_then(provider_for) {
                None => ("no_adapter".into(), None),
                Some(adapter) => match adapter.health(&state).await {
                    ProviderHealth::Ok => ("ok".into(), None),
                    ProviderHealth::TokenExpired => ("token_expired".into(), None),
                    ProviderHealth::Error(e) => ("error".into(), Some(e)),
                },
            }
        };
        out.push(IntegrationHealth {
            integration_id: r.id,
            provider_code: r.provider_code,
            status,
            detail,
        });
    }
    Ok(Json(out))
}
