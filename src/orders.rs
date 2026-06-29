//! Order history stored in OUR platform's database (not fetched from Yandex).
//!
//! `order.rs` records a row here when a draft/order is created and flips the
//! status to `cancelled` on cancellation. These endpoints expose the history.

use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{admin, auth::AuthUser, error::AppError, AppState};

/// A stored order (history entry) for the current user.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct Order {
    pub id: Uuid,
    /// Yandex order id, if the order reached that stage.
    pub order_ref: Option<String>,
    /// `draft` | `committed` | `cancelled`.
    #[schema(example = "committed")]
    pub status: String,
    pub class: Option<String>,
    pub payment_type: Option<String>,
    pub offer: Option<String>,
    /// Route points as sent to Yandex (`[{geopoint, fullname, ...}]`).
    pub route: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Same as `Order`, plus who placed it — for the admin panel.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct AdminOrder {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_name: Option<String>,
    #[schema(example = "+998 915491754")]
    pub user_phone: Option<String>,
    pub order_ref: Option<String>,
    #[schema(example = "committed")]
    pub status: String,
    pub class: Option<String>,
    pub payment_type: Option<String>,
    pub offer: Option<String>,
    pub route: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// --------------------------- recording helpers ---------------------------

/// Insert a new order-history row. Returns the new row id.
#[allow(clippy::too_many_arguments)]
pub async fn record_order(
    pool: &PgPool,
    user_id: Uuid,
    order_ref: Option<&str>,
    status: &str,
    class: &str,
    payment_type: &str,
    offer: &str,
    route: &serde_json::Value,
) -> Result<Uuid, AppError> {
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO orders (user_id, order_ref, status, class, payment_type, offer, route) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(user_id)
    .bind(order_ref)
    .bind(status)
    .bind(class)
    .bind(payment_type)
    .bind(offer)
    .bind(route)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

/// Mark this user's order (by Yandex order_ref) as cancelled.
pub async fn mark_cancelled(
    pool: &PgPool,
    user_id: Uuid,
    order_ref: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE orders SET status = 'cancelled', updated_at = now() \
         WHERE user_id = $1 AND order_ref = $2",
    )
    .bind(user_id)
    .bind(order_ref)
    .execute(pool)
    .await?;
    Ok(())
}

// ----------------------------- user history -----------------------------

const ORDER_COLS: &str =
    "id, order_ref, status, class, payment_type, offer, route, created_at, updated_at";

/// List the current user's order history (newest first).
#[utoipa::path(
    get,
    path = "/api/orders",
    tag = "orders",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Order history", body = [Order]),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn list_orders(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<Order>>, AppError> {
    let rows = sqlx::query_as::<_, Order>(&format!(
        "SELECT {ORDER_COLS} FROM orders WHERE user_id = $1 ORDER BY created_at DESC"
    ))
    .bind(user.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

/// Get one of the current user's orders by id.
#[utoipa::path(
    get,
    path = "/api/orders/{id}",
    tag = "orders",
    security(("bearer_auth" = [])),
    params(("id" = String, Path, description = "Our order id")),
    responses(
        (status = 200, description = "Order", body = Order),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 404, description = "Not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn get_order(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Order>, AppError> {
    let row = sqlx::query_as::<_, Order>(&format!(
        "SELECT {ORDER_COLS} FROM orders WHERE id = $1 AND user_id = $2"
    ))
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok(Json(row))
}

// ----------------------------- admin history -----------------------------

/// List ALL orders across users (admin only) — newest first.
#[utoipa::path(
    get,
    path = "/api/admin/orders",
    tag = "admin",
    security(("admin_auth" = [])),
    responses(
        (status = 200, description = "All orders", body = [AdminOrder]),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn admin_list_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<AdminOrder>>, AppError> {
    admin::require_admin(&headers)?;

    let rows = sqlx::query_as::<_, AdminOrder>(
        "SELECT o.id, o.user_id, u.name AS user_name, u.phone AS user_phone, \
                o.order_ref, o.status, o.class, o.payment_type, o.offer, o.route, \
                o.created_at, o.updated_at \
         FROM orders o JOIN users u ON u.id = o.user_id \
         ORDER BY o.created_at DESC",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}
