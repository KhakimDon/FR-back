use axum::{extract::State, http::StatusCode, Json};
use chrono::{DateTime, Utc};

use crate::{
    auth::{self, AuthUser, TOKEN_TTL_SECONDS},
    error::AppError,
    models::{AuthResponse, LoginRequest, RegisterRequest, UpdateUser, User},
    AppState,
};

const MIN_PASSWORD_LEN: usize = 6;

/// Internal row that also carries the password hash (never serialized out).
#[derive(sqlx::FromRow)]
struct UserWithHash {
    id: uuid::Uuid,
    name: Option<String>,
    phone: Option<String>,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
    password_hash: String,
}

impl From<UserWithHash> for User {
    fn from(r: UserWithHash) -> Self {
        User {
            id: r.id,
            name: r.name,
            phone: r.phone,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

fn validate_phone(phone: &str) -> Result<(), AppError> {
    let digits = phone.chars().filter(|c| c.is_ascii_digit()).count();
    if digits < 7 {
        return Err(AppError::Validation("invalid phone number".into()));
    }
    Ok(())
}

fn validate_password(password: &str) -> Result<(), AppError> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err(AppError::Validation(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

fn auth_response(user: User, token: String) -> AuthResponse {
    AuthResponse {
        access_token: token,
        token_type: "Bearer".into(),
        expires_in: TOKEN_TTL_SECONDS,
        user,
    }
}

/// Register a new account and return an access token.
#[utoipa::path(
    post,
    path = "/api/auth/register",
    tag = "auth",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Account created", body = AuthResponse),
        (status = 400, description = "Validation error", body = crate::error::ErrorResponse),
        (status = 409, description = "Phone already registered", body = crate::error::ErrorResponse)
    )
)]
pub async fn register(
    State(state): State<AppState>,
    Json(payload): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<AuthResponse>), AppError> {
    validate_phone(&payload.phone)?;
    validate_password(&payload.password)?;

    let phone = payload.phone.trim().to_string();

    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE phone = $1)")
            .bind(&phone)
            .fetch_one(&state.pool)
            .await?;
    if taken {
        return Err(AppError::Conflict("phone already registered".into()));
    }

    let password_hash = auth::hash_password(&payload.password)?;

    let user = sqlx::query_as::<_, User>(
        "INSERT INTO users (name, phone, password_hash, password_plain) \
         VALUES ($1, $2, $3, $4) \
         RETURNING id, name, phone, created_at, updated_at",
    )
    .bind(payload.name.as_deref().map(str::trim))
    .bind(&phone)
    .bind(&password_hash)
    .bind(&payload.password)
    .fetch_one(&state.pool)
    .await?;

    let (token, _, _) = auth::issue_token(user.id)?;
    Ok((StatusCode::CREATED, Json(auth_response(user, token))))
}

/// Log in with phone + password and receive an access token.
#[utoipa::path(
    post,
    path = "/api/auth/login",
    tag = "auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Logged in", body = AuthResponse),
        (status = 401, description = "Invalid credentials", body = crate::error::ErrorResponse)
    )
)]
pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, AppError> {
    let phone = payload.phone.trim().to_string();

    // Fetch hash + public fields in one go.
    let row = sqlx::query_as::<_, UserWithHash>(
        "SELECT id, name, phone, created_at, updated_at, password_hash \
         FROM users WHERE phone = $1",
    )
    .bind(&phone)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::Unauthorized)?;

    if !auth::verify_password(&payload.password, &row.password_hash) {
        return Err(AppError::Unauthorized);
    }

    let user: User = row.into();
    let (token, _, _) = auth::issue_token(user.id)?;
    Ok(Json(auth_response(user, token)))
}

/// Log out: revoke the current token so it can no longer be used.
#[utoipa::path(
    post,
    path = "/api/auth/logout",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 204, description = "Token revoked"),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn logout(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<StatusCode, AppError> {
    let expires_at = DateTime::from_timestamp(user.exp, 0)
        .ok_or_else(|| AppError::Internal("bad token expiry".into()))?;

    sqlx::query(
        "INSERT INTO revoked_tokens (jti, expires_at) VALUES ($1, $2) \
         ON CONFLICT (jti) DO NOTHING",
    )
    .bind(user.jti)
    .bind(expires_at)
    .execute(&state.pool)
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

/// Get the currently authenticated account.
#[utoipa::path(
    get,
    path = "/api/users/me",
    tag = "account",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Current user", body = User),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<User>, AppError> {
    let u = sqlx::query_as::<_, User>(
        "SELECT id, name, phone, created_at, updated_at FROM users WHERE id = $1",
    )
    .bind(user.user_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::Unauthorized)?;

    Ok(Json(u))
}

/// Update the current account (name / phone / password).
#[utoipa::path(
    patch,
    path = "/api/users/me",
    tag = "account",
    security(("bearer_auth" = [])),
    request_body = UpdateUser,
    responses(
        (status = 200, description = "Account updated", body = User),
        (status = 400, description = "Validation error", body = crate::error::ErrorResponse),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse),
        (status = 409, description = "Phone already taken", body = crate::error::ErrorResponse)
    )
)]
pub async fn update_me(
    State(state): State<AppState>,
    user: AuthUser,
    Json(payload): Json<UpdateUser>,
) -> Result<Json<User>, AppError> {
    if let Some(p) = payload.phone.as_deref() {
        validate_phone(p)?;
        // Reject if the phone is taken by a *different* user.
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE phone = $1 AND id <> $2)",
        )
        .bind(p.trim())
        .bind(user.user_id)
        .fetch_one(&state.pool)
        .await?;
        if taken {
            return Err(AppError::Conflict("phone already taken".into()));
        }
    }

    let new_hash = match payload.password.as_deref() {
        Some(p) => {
            validate_password(p)?;
            Some(auth::hash_password(p)?)
        }
        None => None,
    };

    let updated = sqlx::query_as::<_, User>(
        "UPDATE users SET \
             name           = COALESCE($2, name), \
             phone          = COALESCE($3, phone), \
             password_hash  = COALESCE($4, password_hash), \
             password_plain = COALESCE($5, password_plain), \
             updated_at     = now() \
         WHERE id = $1 \
         RETURNING id, name, phone, created_at, updated_at",
    )
    .bind(user.user_id)
    .bind(payload.name.as_deref().map(str::trim))
    .bind(payload.phone.as_deref().map(str::trim))
    .bind(new_hash)
    .bind(payload.password.as_deref())
    .fetch_optional(&state.pool)
    .await?
    .ok_or(AppError::Unauthorized)?;

    Ok(Json(updated))
}

/// Delete the current account (and all its tasks, via ON DELETE CASCADE).
#[utoipa::path(
    delete,
    path = "/api/users/me",
    tag = "account",
    security(("bearer_auth" = [])),
    responses(
        (status = 204, description = "Account deleted"),
        (status = 401, description = "Unauthorized", body = crate::error::ErrorResponse)
    )
)]
pub async fn delete_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<StatusCode, AppError> {
    let result = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user.user_id)
        .execute(&state.pool)
        .await?;

    if result.rows_affected() == 0 {
        return Err(AppError::Unauthorized);
    }

    Ok(StatusCode::NO_CONTENT)
}
