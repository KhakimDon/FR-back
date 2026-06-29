use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{error::AppError, yandex, AppState};

const SUGGEST_URL: &str = "https://ya-authproxy.taxi.yandex.ru/4.0/persuggest/v1/suggest";
const ZEROSUGGEST_URL: &str =
    "https://ya-authproxy.taxi.yandex.ru/4.0/persuggest/v1/zerosuggest";

/// Query for address suggestions.
#[derive(Debug, Deserialize, IntoParams)]
pub struct SuggestQuery {
    /// Longitude of the user/map position (context for ranking).
    #[param(example = 69.327258)]
    pub lon: f64,
    /// Latitude of the user/map position.
    #[param(example = 41.327032)]
    pub lat: f64,
    /// Typed text. If empty/omitted, returns the "zero suggest" popup
    /// (recent / saved / recommended places).
    #[param(example = "мирзо улугбека")]
    pub part: Option<String>,
    /// Point role: `a` = pickup (откуда), `b` = destination (куда). Default `a`.
    #[param(example = "a")]
    pub r#type: Option<String>,
    /// Return the full raw Yandex response instead of the simplified list.
    pub raw: Option<bool>,
}

/// A single address suggestion.
#[derive(Debug, Serialize, ToSchema)]
pub struct Suggestion {
    /// Primary line, e.g. `улица Мирзо Улугбека, 58` or org name `Magic City`.
    pub title: String,
    /// Secondary line, e.g. `Ташкент`.
    pub subtitle: Option<String>,
    /// Full address text.
    pub text: String,
    /// Short address text.
    pub short_text: Option<String>,
    /// `[lon, lat]` of the place.
    pub position: Option<[f64; 2]>,
    /// `address` | `organization` | `userplace` ...
    pub kind: Option<String>,
    pub city: Option<String>,
    pub street: Option<String>,
    pub house: Option<String>,
    pub country: Option<String>,
    /// Yandex `uri` of the place (can be passed to other Yandex APIs).
    pub uri: Option<String>,
}

/// Simplified suggestions response.
#[derive(Debug, Serialize, ToSchema)]
pub struct SuggestResponse {
    pub results: Vec<Suggestion>,
}

fn str_opt(x: &serde_json::Value) -> Option<String> {
    x.as_str().map(str::to_string)
}

fn to_suggestions(v: &serde_json::Value) -> SuggestResponse {
    let results = v["results"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|r| {
                    let position = r["position"].as_array().and_then(|a| {
                        match (a.first()?.as_f64(), a.get(1)?.as_f64()) {
                            (Some(lon), Some(lat)) => Some([lon, lat]),
                            _ => None,
                        }
                    });
                    Suggestion {
                        title: r["title"]["text"]
                            .as_str()
                            .or_else(|| r["text"].as_str())
                            .unwrap_or("")
                            .to_string(),
                        subtitle: str_opt(&r["subtitle"]["text"]),
                        text: r["text"].as_str().unwrap_or("").to_string(),
                        short_text: str_opt(&r["short_text"]),
                        position,
                        kind: str_opt(&r["type"]),
                        city: str_opt(&r["city"]),
                        street: str_opt(&r["street"]),
                        house: str_opt(&r["house"]),
                        country: str_opt(&r["country"]),
                        uri: str_opt(&r["uri"]),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    SuggestResponse { results }
}

/// Address suggestions for the address input popup.
///
/// With `part` empty → `zerosuggest` (recent/saved/recommended places shown when
/// the field is focused). With `part` set → live suggestions while typing.
/// Proxies to Yandex `persuggest`; CSRF is handled automatically.
#[utoipa::path(
    get,
    path = "/api/suggest",
    tag = "suggest",
    params(SuggestQuery),
    responses(
        (status = 200, description = "Address suggestions", body = SuggestResponse),
        (status = 502, description = "Upstream (Yandex) error", body = crate::error::ErrorResponse)
    )
)]
pub async fn suggest(
    State(state): State<AppState>,
    Query(q): Query<SuggestQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let point = [q.lon, q.lat];
    let kind = q.r#type.as_deref().unwrap_or("a");
    let part = q.part.unwrap_or_default();

    let (url, body) = if part.trim().is_empty() {
        (
            ZEROSUGGEST_URL,
            serde_json::json!({
                "type": kind,
                "client_id": "turboapp-taxi",
                "position": point,
                "state": { "accuracy": 0, "location": point },
            }),
        )
    } else {
        (
            SUGGEST_URL,
            serde_json::json!({
                "action": "user_input",
                "type": kind,
                "client_id": "turboapp-taxi",
                "part": part,
                "position": point,
                "state": { "accuracy": 0, "location": point },
            }),
        )
    };

    let value = yandex::post_json(&state, url, &body).await?;

    if q.raw.unwrap_or(false) {
        return Ok(Json(value));
    }

    Ok(Json(
        serde_json::to_value(to_suggestions(&value)).unwrap_or(value),
    ))
}
