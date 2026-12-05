// ==============================================================
// Name:    providers
// Goal:    Run a ProviderJob on its provider and return the URL of
//          the first result image.
// Exports: Upstream, run, poll, wavespeed, kie
// ==============================================================

pub mod kie;
pub mod poll;
pub mod wavespeed;

use std::sync::Arc;

use crate::catalog::ProviderKind;
use crate::config::Config;
use crate::error::AppError;
use crate::input::ProviderJob;

/// Shared HTTP client and settings used by every provider call.
#[derive(Clone)]
pub struct Upstream {
    pub client: reqwest::Client,
    pub config: Arc<Config>,
}

/// Submits the job, waits for it, and returns the result image URL.
///
/// Fails when the provider refuses the job, reports a failure, or
/// does not finish within the configured wait.
pub async fn run(
    upstream: &Upstream,
    kind: ProviderKind,
    api_key: &str,
    job: ProviderJob,
) -> Result<String, AppError> {
    match kind {
        ProviderKind::Wavespeed => wavespeed::run(upstream, api_key, job).await,
        ProviderKind::Kie => kie::run(upstream, api_key, job).await,
    }
}

/// Turns a non-2xx answer into an error carrying the start of its body.
pub(crate) async fn ensure_ok(
    res: reqwest::Response,
    what: &str,
) -> Result<serde_json::Value, AppError> {
    let status = res.status();
    let text = res.text().await?;
    if !status.is_success() {
        let message = format!(
            "{what} answered HTTP {}: {}",
            status.as_u16(),
            snippet(&text)
        );
        return Err(match status.as_u16() {
            401 | 403 => AppError::Unauthorized(message),
            _ => AppError::Upstream(message),
        });
    }
    serde_json::from_str(&text)
        .map_err(|_| AppError::Upstream(format!("{what} answered non-JSON: {}", snippet(&text))))
}

/// The first 300 characters of a provider message, for errors.
pub(crate) fn snippet(text: &str) -> String {
    text.chars().take(300).collect()
}
