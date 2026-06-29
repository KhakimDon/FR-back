//! Service integrations (taxi providers etc.). Yandex is seeded first; more
//! can be added from the admin panel. Each has an auto-generated id, a name,
//! a logo, and an enabled flag so a provider can be switched off.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{admin, error::AppError, AppState};

/// A configured integration (e.g. a taxi provider).
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct Integration {
    /// Auto-generated id.
    pub id: Uuid,
    #[schema(example = "Яндекс.Такси")]
    pub name: String,
    /// Logo image URL or data URI.
    pub logo_url: Option<String>,
    /// Adapter code that selects the integration implementation, e.g. `yandex`.
    /// `null` → display-only (no working adapter yet).
    pub provider_code: Option<String>,
    /// Whether this integration is active.
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Payload to add a new integration. The id is generated automatically.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateIntegration {
    #[schema(example = "Wildberries")]
    pub name: String,
    /// Logo image URL or data URI.
    pub logo_url: Option<String>,
    /// Adapter code, e.g. `yandex`. Leave empty for a display-only integration.
    pub provider_code: Option<String>,
}

/// Partial update. Omitted fields stay unchanged.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateIntegration {
    pub name: Option<String>,
    pub logo_url: Option<String>,
    pub provider_code: Option<String>,
    /// Toggle the integration on/off.
    pub enabled: Option<bool>,
}

const COLS: &str = "id, name, logo_url, provider_code, enabled, created_at, updated_at";

// ------------------------------ public ------------------------------

/// List ENABLED integrations (public — for the app to know active providers).
#[utoipa::path(
    get,
    path = "/api/integrations",
    tag = "integrations",
    responses((status = 200, description = "Enabled integrations", body = [Integration]))
)]
pub async fn list_enabled(
    State(state): State<AppState>,
) -> Result<Json<Vec<Integration>>, AppError> {
    let rows = sqlx::query_as::<_, Integration>(&format!(
        "SELECT {COLS} FROM integrations WHERE enabled = true ORDER BY created_at"
    ))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

// ------------------------------ admin ------------------------------

/// List ALL integrations (admin).
#[utoipa::path(
    get,
    path = "/api/admin/integrations",
    tag = "admin",
    security(("admin_auth" = [])),
    responses(
        (status = 200, description = "All integrations", body = [Integration]),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn list_all(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Integration>>, AppError> {
    admin::require_admin(&headers)?;
    let rows = sqlx::query_as::<_, Integration>(&format!(
        "SELECT {COLS} FROM integrations ORDER BY created_at"
    ))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

/// Add a new integration (admin). Returns the created row with its new id.
#[utoipa::path(
    post,
    path = "/api/admin/integrations",
    tag = "admin",
    security(("admin_auth" = [])),
    request_body = CreateIntegration,
    responses(
        (status = 201, description = "Created", body = Integration),
        (status = 400, description = "Validation error", body = crate::error::ErrorResponse),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateIntegration>,
) -> Result<(StatusCode, Json<Integration>), AppError> {
    admin::require_admin(&headers)?;

    let name = payload.name.trim();
    if name.is_empty() {
        return Err(AppError::Validation("name is required".into()));
    }

    let row = sqlx::query_as::<_, Integration>(&format!(
        "INSERT INTO integrations (name, logo_url, provider_code) VALUES ($1, $2, $3) RETURNING {COLS}"
    ))
    .bind(name)
    .bind(payload.logo_url.as_deref().map(str::trim))
    .bind(payload.provider_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .fetch_one(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

/// Update an integration — rename, change logo, or enable/disable (admin).
#[utoipa::path(
    patch,
    path = "/api/admin/integrations/{id}",
    tag = "admin",
    security(("admin_auth" = [])),
    params(("id" = String, Path, description = "Integration id")),
    request_body = UpdateIntegration,
    responses(
        (status = 200, description = "Updated", body = Integration),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 404, description = "Not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdateIntegration>,
) -> Result<Json<Integration>, AppError> {
    admin::require_admin(&headers)?;

    let row = sqlx::query_as::<_, Integration>(&format!(
        "UPDATE integrations SET \
             name          = COALESCE($2, name), \
             logo_url      = COALESCE($3, logo_url), \
             provider_code = COALESCE($4, provider_code), \
             enabled       = COALESCE($5, enabled), \
             updated_at    = now() \
         WHERE id = $1 RETURNING {COLS}"
    ))
    .bind(id)
    .bind(payload.name.as_deref().map(str::trim))
    .bind(payload.logo_url.as_deref().map(str::trim))
    .bind(payload.provider_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(payload.enabled)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok(Json(row))
}

/// Delete an integration (admin).
#[utoipa::path(
    delete,
    path = "/api/admin/integrations/{id}",
    tag = "admin",
    security(("admin_auth" = [])),
    params(("id" = String, Path, description = "Integration id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 404, description = "Not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    admin::require_admin(&headers)?;
    let res = sqlx::query("DELETE FROM integrations WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}
