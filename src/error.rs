// ==============================================================
// Name:    error
// Goal:    One error type, rendered as an OpenAI-style JSON error.
// Exports: AppError
// ==============================================================

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Failure of a request, with the HTTP status it maps to.
#[derive(Debug)]
pub enum AppError {
    /// The caller sent something the adapter cannot use (400).
    BadRequest(String),
    /// Missing or wrong bearer token (401).
    Unauthorized(String),
    /// The provider refused the job or answered something unexpected (502).
    Upstream(String),
    /// The provider did not finish within MAX_WAIT_SECS (504).
    Timeout(String),
}

impl AppError {
    /// Short label used in logs and in the JSON `type` field.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "invalid_request_error",
            Self::Unauthorized(_) => "authentication_error",
            Self::Upstream(_) => "upstream_error",
            Self::Timeout(_) => "timeout_error",
        }
    }

    /// Human-readable message.
    pub fn message(&self) -> &str {
        match self {
            Self::BadRequest(m) | Self::Unauthorized(m) | Self::Upstream(m) | Self::Timeout(m) => m,
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
            Self::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind(), self.message())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "message": self.message(), "type": self.kind() } });
        (self.status(), Json(body)).into_response()
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        // Without the URL: a query string could carry an identifier.
        Self::Upstream(format!(
            "request to the provider failed: {}",
            err.without_url()
        ))
    }
}
