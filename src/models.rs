use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

// ----------------------------- Tasks -----------------------------

/// A task / todo item.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct Task {
    /// Unique identifier.
    pub id: Uuid,
    /// Short title of the task.
    #[schema(example = "Купить молоко")]
    pub title: String,
    /// Optional longer description.
    #[schema(example = "2 литра, в магазине у дома")]
    pub description: Option<String>,
    /// Whether the task is completed.
    pub done: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Payload for creating a new task.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTask {
    #[schema(example = "Купить молоко")]
    pub title: String,
    #[schema(example = "2 литра, в магазине у дома")]
    pub description: Option<String>,
}

/// Payload for partially updating a task. Any omitted field is left unchanged.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTask {
    #[schema(example = "Купить молоко и хлеб")]
    pub title: Option<String>,
    pub description: Option<String>,
    pub done: Option<bool>,
}

// ----------------------------- Users -----------------------------

/// A registered user (public view — never exposes the password hash).
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
pub struct User {
    pub id: Uuid,
    #[schema(example = "TEST")]
    pub name: Option<String>,
    #[schema(example = "+998 915491754")]
    pub phone: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Registration payload — name + phone + password.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterRequest {
    #[schema(example = "TEST")]
    pub name: Option<String>,
    /// Phone number — used as the login identifier.
    #[schema(example = "+998 915491754")]
    pub phone: String,
    /// Plain-text password (min 6 chars).
    #[schema(example = "Xakim21345#")]
    pub password: String,
}

/// Login payload — phone + password.
#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    #[schema(example = "+998 915491754")]
    pub phone: String,
    #[schema(example = "Xakim21345#")]
    pub password: String,
}

/// Successful auth response containing the bearer token.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuthResponse {
    /// JWT access token. Send as `Authorization: Bearer <token>`.
    pub access_token: String,
    #[schema(example = "Bearer")]
    pub token_type: String,
    /// Lifetime of the token in seconds.
    #[schema(example = 86400)]
    pub expires_in: i64,
    pub user: User,
}

/// Payload for updating the current account. Omitted fields stay unchanged.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUser {
    #[schema(example = "Новое имя")]
    pub name: Option<String>,
    /// New phone number.
    #[schema(example = "+998901234567")]
    pub phone: Option<String>,
    /// New password (min 6 chars).
    #[schema(example = "newsecret123")]
    pub password: Option<String>,
}
