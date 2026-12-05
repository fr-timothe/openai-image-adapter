// ==============================================================
// Name:    kie
// Goal:    Run a job on Kie.ai: upload the source images (its models
//          take public URLs only), create the task, poll it.
// Exports: run, parse_record
// ==============================================================

use serde_json::{Value, json};

use super::poll::{ERROR_GRACE, PollState, poll_until};
use super::{Upstream, ensure_ok, snippet};
use crate::error::AppError;
use crate::input::ProviderJob;
use crate::request::SourceImage;

/// Folder name used for uploads; Kie deletes uploads after 24 hours.
const UPLOAD_PATH: &str = "openai-image-adapter";

/// Uploads the images, calls `POST /api/v1/jobs/createTask`, then polls
/// `GET /api/v1/jobs/recordInfo?taskId=`.
///
/// Fails on a refused upload or task, a failed task or a timeout.
pub async fn run(upstream: &Upstream, api_key: &str, job: ProviderJob) -> Result<String, AppError> {
    let base = &upstream.config.kie.base_url;
    let mut input = job.input;
    if !job.images.is_empty() {
        let mut urls = Vec::with_capacity(job.images.len());
        for image in &job.images {
            urls.push(Value::String(upload(upstream, api_key, image).await?));
        }
        input.insert(job.image_field, Value::Array(urls));
    }

    let res = upstream
        .client
        .post(format!("{base}/api/v1/jobs/createTask"))
        .bearer_auth(api_key)
        .json(&json!({ "model": job.provider_model, "input": input }))
        .send()
        .await?;
    let body = ensure_ok(res, "Kie createTask").await?;
    let task_id = envelope_data(&body, "Kie createTask")?
        .get("taskId")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Upstream("Kie createTask returned no taskId".into()))?
        .to_string();
    tracing::info!(provider = "kie", task = %task_id, "submitted");

    let url = format!("{base}/api/v1/jobs/recordInfo");
    let config = &upstream.config;
    poll_until(config.poll_interval, ERROR_GRACE, || async {
        let res = upstream
            .client
            .get(&url)
            .query(&[("taskId", task_id.as_str())])
            .bearer_auth(api_key)
            .send()
            .await?;
        let body = ensure_ok(res, "Kie recordInfo").await?;
        parse_record(&body)
    })
    .await
}

/// Reads a recordInfo body: `data.state`, then `data.resultJson`
/// (a JSON string holding `resultUrls`) on success.
///
/// Fails when the envelope reports an error code.
pub fn parse_record(body: &Value) -> Result<PollState, AppError> {
    let data = envelope_data(body, "Kie recordInfo")?;
    let state = data
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(match state {
        "success" => match result_url(data) {
            Some(url) => PollState::Done(url),
            None => PollState::Failed("success without a result URL".into()),
        },
        "fail" => {
            let msg = data
                .get("failMsg")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty());
            PollState::Failed(msg.unwrap_or("no reason given").to_string())
        }
        _ => PollState::Pending,
    })
}

async fn upload(
    upstream: &Upstream,
    api_key: &str,
    image: &SourceImage,
) -> Result<String, AppError> {
    let res = upstream
        .client
        .post(format!(
            "{}/api/file-base64-upload",
            upstream.config.kie_upload_base_url
        ))
        .bearer_auth(api_key)
        .json(&json!({
            "base64Data": image.data_url(),
            // No fileName: Kie then picks a unique one. A fixed name is
            // overwritten by the next upload and may be served from cache.
            "uploadPath": UPLOAD_PATH,
        }))
        .send()
        .await?;
    let body = ensure_ok(res, "Kie upload").await?;
    envelope_data(&body, "Kie upload")?
        .get("downloadUrl")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::Upstream("Kie upload returned no downloadUrl".into()))
}

/// Kie answers HTTP 200 even on errors: the `code` field decides.
fn envelope_data<'a>(body: &'a Value, what: &str) -> Result<&'a Value, AppError> {
    let code = body.get("code").and_then(Value::as_i64).unwrap_or(200);
    if code != 200 {
        let msg = body.get("msg").and_then(Value::as_str).unwrap_or_default();
        let text = format!("{what} returned code {code}: {}", snippet(msg));
        return Err(match code {
            401 | 403 => AppError::Unauthorized(text),
            _ => AppError::Upstream(text),
        });
    }
    body.get("data")
        .filter(|d| !d.is_null())
        .ok_or_else(|| AppError::Upstream(format!("{what} returned no data")))
}

fn result_url(data: &Value) -> Option<String> {
    let parsed = match data.get("resultJson") {
        Some(Value::String(text)) => serde_json::from_str::<Value>(text).ok(),
        Some(other) => Some(other.clone()),
        None => None,
    }
    .or_else(|| data.get("response").cloned())?;
    parsed
        .get("resultUrls")?
        .as_array()?
        .first()?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_record_states() {
        let done = json!({ "code": 200, "data": {
            "state": "success", "resultJson": "{\"resultUrls\":[\"https://x/a.png\"]}"
        }});
        assert_eq!(
            parse_record(&done).unwrap(),
            PollState::Done("https://x/a.png".into())
        );
        let waiting = json!({ "code": 200, "data": { "state": "generating" } });
        assert_eq!(parse_record(&waiting).unwrap(), PollState::Pending);
        let failed = json!({ "code": 200, "data": { "state": "fail", "failMsg": "bad prompt" } });
        assert_eq!(
            parse_record(&failed).unwrap(),
            PollState::Failed("bad prompt".into())
        );
    }

    #[test]
    fn error_code_in_a_200_is_an_error() {
        let body = json!({ "code": 401, "msg": "Unauthorized", "data": null });
        assert!(parse_record(&body).is_err());
    }
}
