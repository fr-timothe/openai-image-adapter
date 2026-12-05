// ==============================================================
// Name:    wavespeed
// Goal:    Run a job on WaveSpeed: submit, then poll the prediction.
//          Source images are sent inline as data URLs.
// Exports: run, parse_result
// ==============================================================

use serde_json::Value;

use super::poll::{ERROR_GRACE, PollState, poll_until};
use super::{Upstream, ensure_ok, snippet};
use crate::error::AppError;
use crate::input::ProviderJob;

/// Submits to `POST /api/v3/{model}` and polls
/// `GET /api/v3/predictions/{id}/result`.
///
/// Fails on a refused submission, a failed prediction or a timeout.
pub async fn run(upstream: &Upstream, api_key: &str, job: ProviderJob) -> Result<String, AppError> {
    let base = &upstream.config.wavespeed.base_url;
    let mut input = job.input;
    if !job.images.is_empty() {
        let images = job
            .images
            .iter()
            .map(|i| Value::String(i.data_url()))
            .collect();
        input.insert(job.image_field, Value::Array(images));
    }

    let res = upstream
        .client
        .post(format!("{base}/api/v3/{}", job.provider_model))
        .bearer_auth(api_key)
        .json(&input)
        .send()
        .await?;
    let body = ensure_ok(res, "WaveSpeed submit").await?;
    let data = body.get("data").unwrap_or(&body);
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            let message = body
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            AppError::Upstream(format!(
                "WaveSpeed submit returned no prediction id: {}",
                snippet(message)
            ))
        })?
        .to_string();
    tracing::info!(provider = "wavespeed", task = %id, "submitted");

    let url = format!("{base}/api/v3/predictions/{id}/result");
    let config = &upstream.config;
    poll_until(config.poll_interval, ERROR_GRACE, || async {
        let res = upstream
            .client
            .get(&url)
            .bearer_auth(api_key)
            .send()
            .await?;
        let body = ensure_ok(res, "WaveSpeed result").await?;
        Ok(parse_result(&body))
    })
    .await
}

/// Reads a result body: `data.status` and `data.outputs`.
pub fn parse_result(body: &Value) -> PollState {
    let data = body.get("data").unwrap_or(body);
    let status = data
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match status {
        "completed" => match data
            .get("outputs")
            .and_then(Value::as_array)
            .and_then(|o| o.first())
        {
            Some(Value::String(url)) => PollState::Done(url.clone()),
            Some(item) => match item.get("url").and_then(Value::as_str) {
                Some(url) => PollState::Done(url.to_string()),
                None => PollState::Failed("completed without an image URL".into()),
            },
            None => PollState::Failed("completed without outputs".into()),
        },
        "failed" | "cancelled" | "timeout" | "deleted" => {
            let reason = data
                .get("error")
                .and_then(Value::as_str)
                .filter(|e| !e.is_empty());
            PollState::Failed(reason.unwrap_or(status).to_string())
        }
        _ => PollState::Pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_result_states() {
        let done = json!({ "code": 200, "data": { "status": "completed", "outputs": ["https://x/a.png"] } });
        assert_eq!(
            parse_result(&done),
            PollState::Done("https://x/a.png".into())
        );
        let running = json!({ "data": { "status": "processing", "outputs": [] } });
        assert_eq!(parse_result(&running), PollState::Pending);
        let failed = json!({ "data": { "status": "failed", "error": "nsfw" } });
        assert_eq!(parse_result(&failed), PollState::Failed("nsfw".into()));
        let cancelled = json!({ "data": { "status": "cancelled", "error": "" } });
        assert_eq!(
            parse_result(&cancelled),
            PollState::Failed("cancelled".into())
        );
    }
}
