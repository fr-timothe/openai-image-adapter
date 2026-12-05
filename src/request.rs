// ==============================================================
// Name:    request
// Goal:    Read an OpenAI Images request (JSON generation or
//          multipart edit) into one ImageJob.
// Exports: ImageJob, SourceImage, ResponseFormat, from_json,
//          from_multipart
// ==============================================================

use axum::extract::Multipart;
use base64::Engine;
use serde_json::{Map, Value};

use crate::error::AppError;

/// OpenAI fields the adapter reads or ignores itself; every other
/// field is forwarded to the provider (Lumiverse's raw override).
const RESERVED_FIELDS: &[&str] = &[
    "model",
    "prompt",
    "n",
    "size",
    "quality",
    "response_format",
    "style",
    "moderation",
    "input_fidelity",
    "user",
    "image",
    "image[]",
    "mask",
];

/// One source image sent with an edit.
#[derive(Clone, Debug)]
pub struct SourceImage {
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl SourceImage {
    /// The image as a `data:` URL.
    pub fn data_url(&self) -> String {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&self.bytes);
        format!("data:{};base64,{}", self.mime, b64)
    }
}

/// How the caller wants the image back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseFormat {
    B64Json,
    Url,
}

/// Everything the adapter needs from one OpenAI request.
#[derive(Clone, Debug)]
pub struct ImageJob {
    pub model: String,
    pub prompt: String,
    pub size: Option<String>,
    pub response_format: ResponseFormat,
    pub images: Vec<SourceImage>,
    /// Non-OpenAI fields, forwarded as provider input.
    pub extra: Map<String, Value>,
}

/// Reads a `/images/generations` JSON body.
///
/// Fails when the body is not an object or lacks `model` or `prompt`.
pub fn from_json(body: Value) -> Result<ImageJob, AppError> {
    let Value::Object(fields) = body else {
        return Err(AppError::BadRequest(
            "the body must be a JSON object".into(),
        ));
    };
    let text = |key: &str| fields.get(key).and_then(Value::as_str).map(str::to_string);
    let job = ImageJob {
        model: text("model").unwrap_or_default(),
        prompt: text("prompt").unwrap_or_default(),
        size: text("size"),
        response_format: response_format(text("response_format").as_deref()),
        images: Vec::new(),
        extra: extra_fields(fields.iter().map(|(k, v)| (k.clone(), v.clone()))),
    };
    validate(job)
}

/// Reads a `/images/edits` multipart body: `image` or `image[]` file
/// parts, the other parts as text fields.
///
/// Fails on a malformed body or a missing `model` or `prompt`.
pub async fn from_multipart(mut multipart: Multipart) -> Result<ImageJob, AppError> {
    let mut images = Vec::new();
    let mut fields: Vec<(String, String)> = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("invalid multipart body: {e}")))?
    {
        let name = field.name().unwrap_or_default().to_string();
        if name == "image" || name == "image[]" {
            let mime = field.content_type().unwrap_or("image/png").to_string();
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("cannot read image part: {e}")))?;
            images.push(SourceImage {
                mime,
                bytes: bytes.to_vec(),
            });
        } else if name == "mask" {
            // Masks are not supported by these providers: read and drop.
            field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("cannot read mask part: {e}")))?;
        } else {
            let value = field
                .text()
                .await
                .map_err(|e| AppError::BadRequest(format!("cannot read field {name}: {e}")))?;
            fields.push((name, value));
        }
    }
    let text = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let job = ImageJob {
        model: text("model").unwrap_or_default(),
        prompt: text("prompt").unwrap_or_default(),
        size: text("size"),
        response_format: response_format(text("response_format").as_deref()),
        images,
        extra: extra_fields(fields.iter().map(|(k, v)| (k.clone(), form_value(v)))),
    };
    validate(job)
}

fn validate(job: ImageJob) -> Result<ImageJob, AppError> {
    if job.model.trim().is_empty() {
        return Err(AppError::BadRequest("missing field: model".into()));
    }
    if job.prompt.trim().is_empty() {
        return Err(AppError::BadRequest("missing field: prompt".into()));
    }
    Ok(job)
}

fn response_format(value: Option<&str>) -> ResponseFormat {
    match value {
        Some("url") => ResponseFormat::Url,
        _ => ResponseFormat::B64Json,
    }
}

fn extra_fields(fields: impl Iterator<Item = (String, Value)>) -> Map<String, Value> {
    fields
        .filter(|(k, _)| !RESERVED_FIELDS.contains(&k.as_str()))
        .collect()
}

/// Multipart values are text; Lumiverse sends objects, numbers and
/// booleans as JSON, so a value that parses as JSON (other than a bare
/// string) keeps its type. "16:9" or "2K" stay strings.
fn form_value(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(_)) | Err(_) => Value::String(raw.to_string()),
        Ok(other) => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_body_keeps_only_extra_fields() {
        let job = from_json(json!({
            "model": "kie/seedream-5.5", "prompt": "a cat", "n": 1,
            "size": "1024x1024", "response_format": "b64_json", "size_hint": "2K"
        }))
        .unwrap();
        assert_eq!(job.size.as_deref(), Some("1024x1024"));
        assert_eq!(job.response_format, ResponseFormat::B64Json);
        assert_eq!(job.extra.len(), 1);
        assert_eq!(job.extra["size_hint"], "2K");
    }

    #[test]
    fn missing_prompt_is_rejected() {
        assert!(from_json(json!({ "model": "x" })).is_err());
    }

    #[test]
    fn form_values_keep_json_types() {
        assert_eq!(form_value("16:9"), json!("16:9"));
        assert_eq!(form_value("true"), json!(true));
        assert_eq!(form_value("3"), json!(3));
        assert_eq!(form_value("{\"a\":1}"), json!({ "a": 1 }));
        assert_eq!(form_value("\"quoted\""), json!("\"quoted\""));
    }
}
