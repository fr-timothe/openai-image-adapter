// ==============================================================
// Name:    output
// Goal:    Fetch a provider's result image and return it as base64.
// Exports: fetch_b64
// ==============================================================

use base64::Engine;

use crate::error::AppError;

/// Downloads `url` (or decodes it, for a `data:` URL) and returns the
/// image bytes as standard base64.
///
/// Fails when the download fails or does not return 2xx.
pub async fn fetch_b64(client: &reqwest::Client, url: &str) -> Result<String, AppError> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (_, data) = rest
            .split_once(";base64,")
            .ok_or_else(|| AppError::Upstream("result data URL is not base64".into()))?;
        return Ok(data.to_string());
    }
    let res = client.get(url).send().await?;
    if !res.status().is_success() {
        return Err(AppError::Upstream(format!(
            "result download answered HTTP {}",
            res.status().as_u16()
        )));
    }
    let bytes = res.bytes().await?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&bytes))
}
