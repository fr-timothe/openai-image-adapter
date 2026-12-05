// ==============================================================
// Name:    server
// Goal:    HTTP routes of the adapter (OpenAI Images API subset).
// Exports: AppState, router
// Depends: catalog, request, prompt, input, providers, output
// ==============================================================

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Multipart, Request, State};
use axum::http::HeaderMap;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::catalog::{Catalog, ProviderKind};
use crate::config::Config;
use crate::error::AppError;
use crate::input;
use crate::output::fetch_b64;
use crate::providers::{self, Upstream};
use crate::request::{self, ImageJob, ResponseFormat};

/// Up to 10 source images of 10 MB each, plus room for the form.
const MAX_BODY_BYTES: usize = 128 * 1024 * 1024;

/// Limits of one provider HTTP call (upload, submit, check, download).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Shared state of every request.
#[derive(Clone)]
pub struct AppState {
    pub catalog: Arc<Catalog>,
    pub upstream: Upstream,
}

impl AppState {
    /// Builds the state and its HTTP client.
    ///
    /// Fails if the TLS client cannot start.
    pub fn new(config: Config, catalog: Catalog) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("openai-image-adapter/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| format!("cannot build the HTTP client: {e}"))?;
        Ok(Self {
            catalog: Arc::new(catalog),
            upstream: Upstream {
                client,
                config: Arc::new(config),
            },
        })
    }
}

/// The routes, served both under `/v1` and at the root, so the base URL
/// works with or without `/v1`. Only `/health` skips ADAPTER_TOKEN.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/models", get(models))
        .route("/images/generations", post(generations))
        .route("/images/edits", post(edits))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_token));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .nest("/v1", api.clone())
        .merge(api)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

/// Checks ADAPTER_TOKEN before the body is read.
async fn require_token(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    if let Some(token) = &state.upstream.config.adapter_token {
        let sent = bearer(req.headers()).unwrap_or_default();
        if !constant_time_eq(sent.as_bytes(), token.as_bytes()) {
            return Err(AppError::Unauthorized(
                "wrong or missing adapter token".into(),
            ));
        }
    }
    Ok(next.run(req).await)
}

async fn models(State(state): State<AppState>) -> Json<Value> {
    let data: Vec<Value> = state
        .catalog
        .entries()
        .iter()
        .map(|e| json!({ "id": e.id, "object": "model", "owned_by": e.provider.name() }))
        .collect();
    Json(json!({ "object": "list", "data": data }))
}

async fn generations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, AppError> {
    handle(&state, &headers, request::from_json(body)?).await
}

async fn edits(
    State(state): State<AppState>,
    headers: HeaderMap,
    multipart: Multipart,
) -> Result<Json<Value>, AppError> {
    handle(&state, &headers, request::from_multipart(multipart).await?).await
}

async fn handle(
    state: &AppState,
    headers: &HeaderMap,
    mut job: ImageJob,
) -> Result<Json<Value>, AppError> {
    let entry = state.catalog.get(&job.model).ok_or_else(|| {
        AppError::BadRequest(format!("unknown model {}; see GET /v1/models", job.model))
    })?;
    let api_key = resolve_key(&state.upstream.config, entry.provider, headers)?;
    job.prompt = state
        .upstream
        .config
        .prompt
        .apply(&job.prompt, !job.images.is_empty());
    let format = job.response_format;
    let (model, image_count) = (entry.id.clone(), job.images.len());
    let provider_job = input::build(entry, job)?;

    let started = Instant::now();
    let max_wait = state.upstream.config.max_wait;
    tracing::info!(%model, images = image_count, "job started");
    let work = async {
        let url = providers::run(&state.upstream, entry.provider, &api_key, provider_job).await?;
        let item = match format {
            ResponseFormat::Url => json!({ "url": url }),
            ResponseFormat::B64Json => {
                json!({ "b64_json": fetch_b64(&state.upstream.client, &url).await? })
            }
        };
        Ok::<_, AppError>(item)
    };
    // One deadline for uploads, submit, polling and download.
    let result = tokio::time::timeout(max_wait, work)
        .await
        .unwrap_or_else(|_| {
            Err(AppError::Timeout(format!(
                "the job did not finish within {} s",
                max_wait.as_secs()
            )))
        });
    let secs = started.elapsed().as_secs_f32();
    match result {
        Ok(item) => {
            tracing::info!(%model, secs, "job done");
            Ok(Json(json!({ "created": unix_now(), "data": [item] })))
        }
        Err(err) => {
            tracing::warn!(%model, secs, "job failed: {err}");
            Err(err)
        }
    }
}

/// Provider key: the one in the environment when set, else the caller's
/// bearer token. With ADAPTER_TOKEN set (checked by `require_token`),
/// the bearer is that token, so the key must come from the environment.
fn resolve_key(
    config: &Config,
    kind: ProviderKind,
    headers: &HeaderMap,
) -> Result<String, AppError> {
    let bearer = bearer(headers);
    let env_key = match kind {
        ProviderKind::Wavespeed => config.wavespeed.api_key.as_deref(),
        ProviderKind::Kie => config.kie.api_key.as_deref(),
    };
    if config.adapter_token.is_some() {
        return env_key.map(str::to_string).ok_or_else(|| {
            AppError::Unauthorized(format!("no {} key is set on the adapter", kind.name()))
        });
    }
    env_key.or(bearer).map(str::to_string).ok_or_else(|| {
        AppError::Unauthorized(format!(
            "send your {} API key as the bearer token",
            kind.name()
        ))
    })
}

/// The bearer token of the request, if any and not blank.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Compares without stopping at the first difference.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}
