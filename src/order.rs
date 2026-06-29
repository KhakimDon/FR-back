//! Order lifecycle: draft → (commit) → status → cancel.
//!
//! SAFETY: `orderdraft` only creates a draft and does NOT dispatch a car.
//! `ordercommit` places a REAL order (real money, a real driver is dispatched)
//! and only runs when the caller passes `?confirm=true`. By default this
//! endpoint stops at the draft.

use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{auth::AuthUser, error::AppError, orders, pricing, yandex, AppState};

const DRAFT_URL: &str = "https://ya-authproxy.taxi.yandex.ru/external/3.0/orderdraft";
const COMMIT_URL: &str = "https://ya-authproxy.taxi.yandex.ru/external/3.0/ordercommit";
// Status poll AND cancellation both go through taxiontheway: polling sends no
// `break`; cancelling sends `"break":"user"`. (Confirmed from a real request.)
const STATUS_URL: &str = "https://ya-authproxy.taxi.yandex.ru/3.0/taxiontheway";

// ------------------------------ create order ------------------------------

/// A single route point.
#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderPoint {
    /// `[lon, lat]`.
    #[schema(example = json!([69.327258, 41.327032]))]
    pub point: [f64; 2],
    /// Full address text (recommended — Yandex may require it).
    pub fullname: Option<String>,
    /// Short address text.
    pub short_text: Option<String>,
    /// Yandex `uri` of the place (from `/api/suggest`).
    pub uri: Option<String>,
}

/// Body for creating an order.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateOrderRequest {
    /// Route: pickup first, destination(s) after (2..=5 points).
    pub route: Vec<OrderPoint>,
    /// Tariff class. Default `start`.
    #[schema(example = "start")]
    pub class: Option<String>,
    /// Payment method type, e.g. `cash` / `card`. Default `cash`.
    #[schema(example = "cash")]
    pub payment_type: Option<String>,
    /// Pre-fetched offer id. If omitted, a fresh one is fetched via routestats.
    pub offer: Option<String>,
}

/// Whether to actually place the order.
#[derive(Debug, Deserialize, IntoParams)]
pub struct CreateOpts {
    /// `true` → COMMIT a real order (dispatches a driver, real money!).
    /// Default `false` → stop at the draft.
    pub confirm: Option<bool>,
}

/// Result of creating an order.
#[derive(Debug, Serialize, ToSchema)]
pub struct CreateOrderResponse {
    /// The order/draft id.
    pub orderid: Option<String>,
    /// `false` = draft only (no car). `true` = real order placed.
    pub committed: bool,
    /// Offer id used.
    pub offer: String,
    /// Raw upstream response of the last step (draft, or commit if confirmed).
    pub upstream: serde_json::Value,
}

/// Create a taxi order.
///
/// Steps: fetch a fresh `offer` (unless provided) → `orderdraft`. With
/// `?confirm=true` it then runs `ordercommit` — a REAL order (real money, a real
/// driver is dispatched). Without it, stops at the draft (safe, no car).
#[utoipa::path(
    post,
    path = "/api/order",
    tag = "order",
    security(("bearer_auth" = [])),
    params(CreateOpts),
    request_body = CreateOrderRequest,
    responses(
        (status = 200, description = "Draft created (or order committed if confirm=true)", body = CreateOrderResponse),
        (status = 400, description = "Bad request", body = crate::error::ErrorResponse),
        (status = 401, description = "Unauthorized — sign in to order", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream (Yandex) error", body = crate::error::ErrorResponse)
    )
)]
pub async fn create_order(
    State(state): State<AppState>,
    user: AuthUser,
    Query(opts): Query<CreateOpts>,
    Json(req): Json<CreateOrderRequest>,
) -> Result<Json<CreateOrderResponse>, AppError> {
    if req.route.len() < 2 {
        return Err(AppError::Validation(
            "route must contain at least 2 points (pickup + destination)".into(),
        ));
    }

    let class = req.class.as_deref().unwrap_or("start").to_string();
    let payment_type = req.payment_type.as_deref().unwrap_or("cash").to_string();
    let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();

    // 1) Offer (fresh, unless caller supplied one).
    let offer = match req.offer {
        Some(o) => o,
        None => {
            let coords: Vec<[f64; 2]> = req.route.iter().map(|p| p.point).collect();
            pricing::fetch_offer(&state, &coords, &class).await?
        }
    };

    // 2) Build route objects for the draft.
    let route_objs: Vec<serde_json::Value> = req
        .route
        .iter()
        .map(|p| {
            let mut o = serde_json::json!({ "geopoint": p.point });
            if let Some(v) = &p.fullname {
                o["fullname"] = serde_json::json!(v);
            }
            if let Some(v) = &p.short_text {
                o["short_text"] = serde_json::json!(v);
            }
            if let Some(v) = &p.uri {
                o["uri"] = serde_json::json!(v);
            }
            o
        })
        .collect();

    let route_json = serde_json::Value::Array(route_objs);

    let draft_body = serde_json::json!({
        "id": userid,
        "offer": offer,
        "class": [class],
        "route": route_json,
        "payment": { "type": payment_type, "payment_method_id": payment_type },
        "requirements": {},
        "parks": [],
        "tariffv2": true,
        "dont_call": false,
        "dont_sms": false,
        "comment": "",
    });

    // 3) Draft (no car dispatched).
    let draft = yandex::post_json(&state, DRAFT_URL, &draft_body).await?;
    let orderid = draft["orderid"]
        .as_str()
        .or_else(|| draft["id"].as_str())
        .map(str::to_string);

    // 4) Commit only if explicitly confirmed.
    let (committed, upstream) = if opts.confirm.unwrap_or(false) {
        let oid = orderid
            .clone()
            .ok_or_else(|| AppError::Upstream("draft returned no orderid to commit".into()))?;

        // Let the draft "settle" — poll taxiontheway a few times so Yandex can
        // find available parks before commit (otherwise commit fails "no parks").
        let poll_body = serde_json::json!({
            "id": userid, "orderid": oid, "format_currency": true,
        });
        for _ in 0..4 {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let _ = yandex::post_json(&state, STATUS_URL, &poll_body).await;
        }

        let commit_body = serde_json::json!({ "id": userid, "orderid": oid });
        let commit = yandex::post_json(&state, COMMIT_URL, &commit_body).await?;
        tracing::warn!("REAL order committed: orderid={oid}");
        (true, commit)
    } else {
        (false, draft)
    };

    // 5) Record in our platform's order history (scoped to the user).
    let status = if committed { "committed" } else { "draft" };
    if let Err(e) = orders::record_order(
        &state.pool,
        user.user_id,
        orderid.as_deref(),
        status,
        &class,
        &payment_type,
        &offer,
        &route_json,
    )
    .await
    {
        tracing::error!("failed to record order history: {e}");
    }

    Ok(Json(CreateOrderResponse {
        orderid,
        committed,
        offer,
        upstream,
    }))
}

// ------------------------------ status ------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct Driver {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub rating: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Car {
    pub model: Option<String>,
    pub plate: Option<String>,
    pub color: Option<String>,
}

/// Simplified order status.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderStatus {
    pub orderid: String,
    /// `search` | `driving` | `waiting` | `transporting` | `complete` | `cancelled` ...
    pub status: Option<String>,
    /// Human ETA, e.g. `3 мин`.
    pub eta: Option<String>,
    pub eta_seconds: Option<i64>,
    /// Driver info (present once a driver is assigned).
    pub driver: Option<Driver>,
    /// Car info (present once a driver is assigned).
    pub car: Option<Car>,
    /// Recommended polling interval in seconds (from Yandex).
    pub poll_interval: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct StatusOpts {
    /// Return the full raw Yandex response.
    pub raw: Option<bool>,
}

fn str_opt(x: &serde_json::Value) -> Option<String> {
    x.as_str().map(str::to_string)
}

fn to_status(orderid: &str, v: &serde_json::Value) -> OrderStatus {
    // Driver/car can live under a few shapes depending on status; probe common ones.
    let d = &v["driver"];
    let c = &v["car"];

    let driver = if d.is_object() {
        Some(Driver {
            name: str_opt(&d["name"]),
            phone: str_opt(&d["phone"]).or_else(|| str_opt(&v["phone"])),
            rating: d["rating"].as_f64(),
        })
    } else {
        None
    };

    let car = if c.is_object() {
        Some(Car {
            model: str_opt(&c["model"]),
            plate: str_opt(&c["plates"]).or_else(|| str_opt(&c["number"])),
            color: str_opt(&c["color"]),
        })
    } else {
        None
    };

    OrderStatus {
        orderid: orderid.to_string(),
        status: str_opt(&v["status"]).or_else(|| str_opt(&v["request"]["status"])),
        eta: str_opt(&v["time_left"]).or_else(|| str_opt(&v["eta"])),
        eta_seconds: v["time_left_raw"].as_i64().or_else(|| v["eta_seconds"].as_i64()),
        driver,
        car,
        poll_interval: v["polling_interval"]
            .as_i64()
            .or_else(|| v["polling_delay"].as_i64()),
    }
}

/// Get the status of an order (poll this every few seconds while active).
#[utoipa::path(
    get,
    path = "/api/order/{orderid}",
    tag = "order",
    security(("bearer_auth" = [])),
    params(
        ("orderid" = String, Path, description = "Order id from create"),
        StatusOpts
    ),
    responses(
        (status = 200, description = "Order status", body = OrderStatus),
        (status = 401, description = "Unauthorized — sign in to order", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream (Yandex) error", body = crate::error::ErrorResponse)
    )
)]
pub async fn order_status(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(orderid): Path<String>,
    Query(opts): Query<StatusOpts>,
) -> Result<Json<serde_json::Value>, AppError> {
    let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();
    let body = serde_json::json!({
        "id": userid,
        "orderid": orderid,
        "format_currency": true,
    });

    let v = yandex::post_json(&state, STATUS_URL, &body).await?;

    if opts.raw.unwrap_or(false) {
        return Ok(Json(v));
    }

    Ok(Json(
        serde_json::to_value(to_status(&orderid, &v)).unwrap_or(v),
    ))
}

// ------------------------------ cancel ------------------------------

/// Cancel an order.
///
/// Cancellation is `taxiontheway` with `"break":"user"` (same endpoint as the
/// status poll). NOTE: cancelling after a driver is assigned may incur a fee.
#[utoipa::path(
    post,
    path = "/api/order/{orderid}/cancel",
    tag = "order",
    security(("bearer_auth" = [])),
    params(("orderid" = String, Path, description = "Order id to cancel")),
    responses(
        (status = 200, description = "Cancellation result (raw upstream)"),
        (status = 401, description = "Unauthorized — sign in to order", body = crate::error::ErrorResponse),
        (status = 502, description = "Upstream (Yandex) error", body = crate::error::ErrorResponse)
    )
)]
pub async fn cancel_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path(orderid): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let userid = yandex::env_opt("YANDEX_USERID").unwrap_or_default();
    let body = serde_json::json!({
        "id": userid,
        "orderid": orderid,
        "break": "user",
        "show_text": true,
        "format_currency": true,
    });

    let v = yandex::post_json(&state, STATUS_URL, &body).await?;

    // Reflect the cancellation in our platform's order history.
    if let Err(e) = orders::mark_cancelled(&state.pool, user.user_id, &orderid).await {
        tracing::error!("failed to mark order cancelled: {e}");
    }

    Ok(Json(v))
}
