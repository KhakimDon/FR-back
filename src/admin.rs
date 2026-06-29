use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{error::AppError, AppState};

// Demo credentials for the admin panel. Override via .env if you like.
const DEFAULT_ADMIN_USER: &str = "admin";
const DEFAULT_ADMIN_PASS: &str = "admin";
// Static session token returned on login and required by admin endpoints.
const DEFAULT_ADMIN_TOKEN: &str = "admin-demo-token";

fn admin_user() -> String {
    std::env::var("ADMIN_USERNAME").unwrap_or_else(|_| DEFAULT_ADMIN_USER.into())
}
fn admin_pass() -> String {
    std::env::var("ADMIN_PASSWORD").unwrap_or_else(|_| DEFAULT_ADMIN_PASS.into())
}
fn admin_token() -> String {
    std::env::var("ADMIN_TOKEN").unwrap_or_else(|_| DEFAULT_ADMIN_TOKEN.into())
}

/// Admin login payload.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AdminLoginRequest {
    #[schema(example = "admin")]
    pub username: String,
    #[schema(example = "admin")]
    pub password: String,
}

/// Admin login response — carries the session token.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLoginResponse {
    pub token: String,
    #[schema(example = "Bearer")]
    pub token_type: String,
}

/// A user row as seen by the admin panel (includes phone + plain password).
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct AdminUser {
    pub id: Uuid,
    pub name: Option<String>,
    #[schema(example = "+998901234567")]
    pub phone: Option<String>,
    /// Plain-text password (demo only).
    #[schema(example = "secret123")]
    pub password: Option<String>,
    /// How many real taxi orders this user placed (committed + cancelled).
    pub orders_total: i64,
    /// How many of them the user cancelled.
    pub orders_cancelled: i64,
    /// How many actually went through (committed / successful).
    pub orders_committed: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Reject the request unless it carries a valid admin bearer token.
pub(crate) fn require_admin(headers: &HeaderMap) -> Result<(), AppError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);

    match token {
        Some(t) if t == admin_token() => Ok(()),
        _ => Err(AppError::Unauthorized),
    }
}

/// Admin login. Returns a session token when username/password match.
#[utoipa::path(
    post,
    path = "/api/admin/login",
    tag = "admin",
    request_body = AdminLoginRequest,
    responses(
        (status = 200, description = "Logged in", body = AdminLoginResponse),
        (status = 401, description = "Invalid credentials", body = crate::error::ErrorResponse)
    )
)]
pub async fn login(
    Json(payload): Json<AdminLoginRequest>,
) -> Result<Json<AdminLoginResponse>, AppError> {
    if payload.username == admin_user() && payload.password == admin_pass() {
        Ok(Json(AdminLoginResponse {
            token: admin_token(),
            token_type: "Bearer".into(),
        }))
    } else {
        Err(AppError::Unauthorized)
    }
}

/// List all users (admin only). Includes phone and plain-text password.
#[utoipa::path(
    get,
    path = "/api/admin/users",
    tag = "admin",
    security(("admin_auth" = [])),
    responses(
        (status = 200, description = "All users", body = [AdminUser]),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<AdminUser>>, AppError> {
    require_admin(&headers)?;

    let users = sqlx::query_as::<_, AdminUser>(
        "SELECT u.id, u.name, u.phone, u.password_plain AS password, \
                COALESCE(o.committed, 0) + COALESCE(o.cancelled, 0) AS orders_total, \
                COALESCE(o.cancelled, 0) AS orders_cancelled, \
                COALESCE(o.committed, 0) AS orders_committed, \
                u.created_at, u.updated_at \
         FROM users u \
         LEFT JOIN ( \
             SELECT user_id, \
                    COUNT(*) FILTER (WHERE status = 'committed') AS committed, \
                    COUNT(*) FILTER (WHERE status = 'cancelled') AS cancelled \
             FROM orders GROUP BY user_id \
         ) o ON o.user_id = u.id \
         ORDER BY u.created_at DESC",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(users))
}

/// Delete a user by id (admin only).
#[utoipa::path(
    delete,
    path = "/api/admin/users/{id}",
    tag = "admin",
    security(("admin_auth" = [])),
    responses(
        (status = 204, description = "User deleted"),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 404, description = "Not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn delete_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<StatusCode, AppError> {
    require_admin(&headers)?;

    let res = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}
