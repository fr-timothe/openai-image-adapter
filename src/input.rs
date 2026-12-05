// ==============================================================
// Name:    input
// Goal:    Build the provider input of a job from its catalog entry:
//          mode, provider model, defaults, size and extra fields.
// Exports: ProviderJob, build
// ==============================================================

use serde_json::{Map, Value};

use crate::catalog::ModelEntry;
use crate::error::AppError;
use crate::request::{ImageJob, SourceImage};
use crate::size::{nearest_aspect_ratio, parse_size, resolution_for};

/// A job ready for a provider: the images are placed in `image_field`
/// by the provider, which knows how to encode or upload them.
#[derive(Clone, Debug)]
pub struct ProviderJob {
    pub provider_model: String,
    pub input: Map<String, Value>,
    pub images: Vec<SourceImage>,
    pub image_field: String,
}

/// Picks text-to-image or image-to-image from the presence of source
/// images and fills the input in this order: catalog defaults, prompt,
/// fields derived from `size` (or `size` itself when it is not "WxH"),
/// then the caller's extra fields.
///
/// Fails when the model lacks the mode needed or too many images are sent.
pub fn build(entry: &ModelEntry, job: ImageJob) -> Result<ProviderJob, AppError> {
    let editing = !job.images.is_empty();
    let (provider_model, defaults) = if editing {
        let model = entry.image_to_image.clone().ok_or_else(|| {
            AppError::BadRequest(format!("{} does not take source images", entry.id))
        })?;
        (model, &entry.defaults.image_to_image)
    } else {
        let model = entry.text_to_image.clone().ok_or_else(|| {
            AppError::BadRequest(format!("{} needs at least one source image", entry.id))
        })?;
        (model, &entry.defaults.text_to_image)
    };
    if let Some(max) = entry.max_images
        && job.images.len() > max
    {
        return Err(AppError::BadRequest(format!(
            "{} takes at most {max} source images, got {}",
            entry.id,
            job.images.len()
        )));
    }

    let mut input = defaults.clone();
    input.insert("prompt".into(), Value::String(job.prompt));
    let size = job
        .size
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto");
    if let Some(raw) = size.filter(|s| parse_size(s).is_none()) {
        // Not "WxH": a provider value such as Kie's "3K", from a raw override.
        input.insert("size".into(), Value::String(raw.to_string()));
    }
    if let Some(dims) = size.and_then(parse_size) {
        if let Some(spec) = &entry.aspect_ratio
            && let Some(ratio) = nearest_aspect_ratio(dims, &spec.values)
        {
            input.insert(spec.field.clone(), Value::String(ratio.into()));
        }
        if let Some(spec) = &entry.resolution
            && let Some(value) = resolution_for(dims, &spec.steps)
        {
            input.insert(spec.field.clone(), Value::String(value.into()));
        }
    }
    input.extend(job.extra);

    Ok(ProviderJob {
        provider_model,
        input,
        images: job.images,
        image_field: entry.image_field.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::request::ResponseFormat;
    use serde_json::json;

    fn job(model: &str, size: Option<&str>, images: usize, extra: Value) -> ImageJob {
        ImageJob {
            model: model.into(),
            prompt: "a cat".into(),
            size: size.map(str::to_string),
            response_format: ResponseFormat::B64Json,
            images: (0..images)
                .map(|_| SourceImage {
                    mime: "image/png".into(),
                    bytes: vec![1, 2],
                })
                .collect(),
            extra: extra.as_object().cloned().unwrap_or_default(),
        }
    }

    #[test]
    fn kie_text_to_image_gets_default_ratio() {
        let catalog = Catalog::builtin().unwrap();
        let entry = catalog.get("kie/seedream-5.5").unwrap();
        let built = build(entry, job(&entry.id, None, 0, json!({}))).unwrap();
        assert_eq!(built.provider_model, "seedream/5-5-text-to-image");
        assert_eq!(built.input["aspect_ratio"], "1:1");
        assert_eq!(built.input["prompt"], "a cat");
    }

    #[test]
    fn size_maps_to_provider_fields_and_extra_wins() {
        let catalog = Catalog::builtin().unwrap();
        let entry = catalog.get("wavespeed/seedream-v5.5").unwrap();
        let built = build(
            entry,
            job(
                &entry.id,
                Some("1792x1024"),
                2,
                json!({ "resolution": "3k" }),
            ),
        )
        .unwrap();
        assert_eq!(built.provider_model, "bytedance/seedream-v5.5/edit");
        assert_eq!(built.input["aspect_ratio"], "16:9");
        assert_eq!(built.input["resolution"], "3k");
        assert_eq!(built.images.len(), 2);
        assert_eq!(built.image_field, "images");
    }

    #[test]
    fn a_size_that_is_not_wxh_is_forwarded() {
        let catalog = Catalog::builtin().unwrap();
        let entry = catalog.get("kie/seedream-5.5").unwrap();
        let built = build(entry, job(&entry.id, Some("3K"), 1, json!({}))).unwrap();
        assert_eq!(built.input["size"], "3K");
        let auto = build(entry, job(&entry.id, Some("auto"), 1, json!({}))).unwrap();
        assert!(auto.input.get("size").is_none());
    }

    #[test]
    fn too_many_images_is_rejected() {
        let catalog = Catalog::builtin().unwrap();
        let entry = catalog.get("kie/seedream-5.5").unwrap();
        assert!(build(entry, job(&entry.id, None, 11, json!({}))).is_err());
    }
}
