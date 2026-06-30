mod admin;
mod auth;
mod drivers;
mod error;
mod handlers;
mod integrations;
mod models;
mod order;
mod orders;
mod pricing;
mod providers;
mod uklon;
mod suggest;
mod users;
mod yandex;

use std::net::SocketAddr;

use axum::{
    response::Redirect,
    routing::{get, post},
    Router,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use utoipa::{
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
    Modify, OpenApi,
};
use utoipa_swagger_ui::SwaggerUi;

/// Shared application state injected into every handler.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub http: reqwest::Client,
    /// Cached Yandex CSRF token, auto-refreshed from cookies. See `yandex`.
    pub csrf: std::sync::Arc<tokio::sync::RwLock<Option<yandex::CsrfCache>>>,
    /// Cached Uklon token pair, auto-refreshed via refresh_token. See `uklon`.
    pub uklon_token: std::sync::Arc<tokio::sync::RwLock<Option<uklon::TokenCache>>>,
}

/// Adds the `bearer_auth` (JWT) security scheme so Swagger shows an "Authorize" button.
struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
            components.add_security_scheme(
                "admin_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .build(),
                ),
            );
        }
    }
}

/// OpenAPI document — drives the Swagger UI.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Back — Tasks API",
        version = "0.1.0",
        description = "Демо-бэкенд на Rust (Axum + sqlx + PostgreSQL) с JWT-авторизацией."
    ),
    modifiers(&SecurityAddon),
    paths(
        users::register,
        users::login,
        users::logout,
        users::me,
        users::update_me,
        users::delete_me,
        handlers::list_tasks,
        handlers::get_task,
        handlers::create_task,
        handlers::update_task,
        handlers::delete_task,
        drivers::nearest_drivers,
        pricing::routestats,
        suggest::suggest,
        order::create_order,
        order::order_status,
        order::cancel_order,
        orders::list_orders,
        orders::get_order,
        providers::quotes,
        providers::quote_provider,
        providers::place_order,
        providers::order_status,
        providers::cancel_order,
        providers::health,
        integrations::list_enabled,
        integrations::list_all,
        integrations::create,
        integrations::update,
        integrations::delete,
        admin::login,
        admin::list_users,
        admin::delete_user,
        orders::admin_list_orders,
        handlers::health,
    ),
    components(schemas(
        models::Task,
        models::CreateTask,
        models::UpdateTask,
        models::User,
        models::RegisterRequest,
        models::LoginRequest,
        models::AuthResponse,
        models::UpdateUser,
        drivers::NearestDriversResponse,
        drivers::Driver,
        drivers::Position,
        pricing::RoutestatsRequest,
        pricing::PriceList,
        pricing::Tariff,
        suggest::SuggestResponse,
        suggest::Suggestion,
        order::OrderPoint,
        order::CreateOrderRequest,
        order::CreateOrderResponse,
        order::OrderStatus,
        order::Driver,
        order::Car,
        admin::AdminLoginRequest,
        admin::AdminLoginResponse,
        admin::AdminUser,
        orders::Order,
        orders::AdminOrder,
        integrations::Integration,
        integrations::CreateIntegration,
        integrations::UpdateIntegration,
        providers::QuoteRequest,
        providers::ProviderQuote,
        providers::ProviderTariff,
        providers::OrderBody,
        providers::OrderResult,
        providers::OrderStatusOut,
        providers::Car,
        providers::Driver,
        providers::IntegrationHealth,
        error::ErrorResponse,
    )),
    tags(
        (name = "auth", description = "Регистрация, вход, выход"),
        (name = "account", description = "Текущий аккаунт: профиль, изменение, удаление"),
        (name = "tasks", description = "Задачи текущего пользователя"),
        (name = "drivers", description = "Ближайшие водители (прокси к Яндекс.Такси)"),
        (name = "pricing", description = "Прайс по тарифам для маршрута (прокси к Яндекс.Такси)"),
        (name = "suggest", description = "Подсказки адресов (прокси к Яндекс.Такси persuggest)"),
        (name = "order", description = "Заказ такси: создать/статус/отмена (прокси к Яндекс.Такси)"),
        (name = "orders", description = "История заказов (в нашей БД)"),
        (name = "integrations", description = "Интеграции (провайдеры такси и др.)"),
        (name = "providers", description = "Котировки тарифов от всех провайдеров (единый формат)"),
        (name = "admin", description = "Админка: вход, пользователи, история, интеграции"),
        (name = "system", description = "Служебные эндпоинты")
    )
)]
struct ApiDoc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "back=debug,info".into()),
        )
        .init();

    let database_url =
        std::env::var("DATABASE_URL").expect("DATABASE_URL must be set (see .env)");

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await?;

    // Apply migrations from ./migrations at startup.
    sqlx::migrate!("./migrations").run(&pool).await?;

    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let state = AppState {
        pool,
        http,
        csrf: std::sync::Arc::new(tokio::sync::RwLock::new(None)),
        uklon_token: std::sync::Arc::new(tokio::sync::RwLock::new(None)),
    };

    let app = Router::new()
        .route("/", get(|| async { Redirect::permanent("/swagger-ui/") }))
        .route("/health", get(handlers::health))
        // auth
        .route("/api/auth/register", post(users::register))
        .route("/api/auth/login", post(users::login))
        .route("/api/auth/logout", post(users::logout))
        // account
        .route(
            "/api/users/me",
            get(users::me).patch(users::update_me).delete(users::delete_me),
        )
        // tasks
        .route(
            "/api/tasks",
            get(handlers::list_tasks).post(handlers::create_task),
        )
        .route(
            "/api/tasks/:id",
            get(handlers::get_task)
                .patch(handlers::update_task)
                .delete(handlers::delete_task),
        )
        // drivers (proxy to Yandex)
        .route("/api/drivers/nearest", get(drivers::nearest_drivers))
        // pricing (proxy to Yandex, needs creds in .env)
        .route("/api/routestats", post(pricing::routestats))
        // address suggestions (proxy to Yandex persuggest)
        .route("/api/suggest", get(suggest::suggest))
        // order lifecycle (proxy to Yandex). create commits only with ?confirm=true
        .route("/api/order", post(order::create_order))
        .route("/api/order/:orderid", get(order::order_status))
        .route("/api/order/:orderid/cancel", post(order::cancel_order))
        // order history (our DB)
        .route("/api/orders", get(orders::list_orders))
        .route("/api/orders/:id", get(orders::get_order))
        // integrations (public: enabled list)
        .route("/api/integrations", get(integrations::list_enabled))
        // provider quotes (public — unified tariffs across all providers)
        .route("/api/providers/quotes", post(providers::quotes))
        .route("/api/providers/:id/quote", post(providers::quote_provider))
        .route("/api/providers/:id/order", post(providers::place_order))
        .route(
            "/api/providers/:id/order/:order_ref",
            get(providers::order_status),
        )
        .route(
            "/api/providers/:id/order/:order_ref/cancel",
            post(providers::cancel_order),
        )
        // admin panel
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/users", get(admin::list_users))
        .route("/api/admin/users/:id", axum::routing::delete(admin::delete_user))
        .route("/api/admin/orders", get(orders::admin_list_orders))
        .route("/api/admin/health", get(providers::health))
        .route(
            "/api/admin/integrations",
            get(integrations::list_all).post(integrations::create),
        )
        .route(
            "/api/admin/integrations/:id",
            axum::routing::patch(integrations::update).delete(integrations::delete),
        )
        .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()))
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state);

    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".into());
    let addr: SocketAddr = format!("{host}:{port}").parse()?;

    tracing::info!("listening on http://{addr}");
    tracing::info!("swagger UI on http://{addr}/swagger-ui");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;

    Ok(())
}
