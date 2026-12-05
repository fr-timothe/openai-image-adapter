// ==============================================================
// Name:    catalog
// Goal:    Map the model ids the adapter exposes to a provider, its
//          endpoints and the way sizes translate into its fields.
// Exports: Catalog, ModelEntry, ProviderKind, AspectRatioSpec,
//          ResolutionSpec, ResolutionStep, ModeDefaults
// ==============================================================

use serde::Deserialize;
use serde_json::{Map, Value};

const BUILTIN: &str = include_str!("../models.json");

/// Provider protocols the adapter speaks.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Wavespeed,
    Kie,
}

impl ProviderKind {
    /// Name shown in `/v1/models` and logs.
    pub fn name(self) -> &'static str {
        match self {
            Self::Wavespeed => "wavespeed",
            Self::Kie => "kie",
        }
    }
}

/// Field that receives the aspect ratio, and the values it accepts.
#[derive(Clone, Debug, Deserialize)]
pub struct AspectRatioSpec {
    pub field: String,
    pub values: Vec<String>,
}

/// One resolution value, used when the longest side is at most `max_side`.
#[derive(Clone, Debug, Deserialize)]
pub struct ResolutionStep {
    pub max_side: u32,
    pub value: String,
}

/// Field that receives the resolution, and its steps (ascending).
#[derive(Clone, Debug, Deserialize)]
pub struct ResolutionSpec {
    pub field: String,
    pub steps: Vec<ResolutionStep>,
}

/// Input fields sent by default, per mode.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ModeDefaults {
    #[serde(default)]
    pub text_to_image: Map<String, Value>,
    #[serde(default)]
    pub image_to_image: Map<String, Value>,
}

/// One model the adapter exposes.
#[derive(Clone, Debug, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub provider: ProviderKind,
    /// Provider model used when no source image is sent.
    pub text_to_image: Option<String>,
    /// Provider model used when source images are sent.
    pub image_to_image: Option<String>,
    /// Input field that receives the source images.
    pub image_field: String,
    #[serde(default)]
    pub max_images: Option<usize>,
    #[serde(default)]
    pub aspect_ratio: Option<AspectRatioSpec>,
    #[serde(default)]
    pub resolution: Option<ResolutionSpec>,
    #[serde(default)]
    pub defaults: ModeDefaults,
}

/// Every model the adapter exposes, in display order.
#[derive(Clone, Debug)]
pub struct Catalog {
    entries: Vec<ModelEntry>,
}

impl Catalog {
    /// The models shipped in `models.json`.
    ///
    /// Fails only if the embedded file is invalid.
    pub fn builtin() -> Result<Self, String> {
        Self::from_entries(parse(BUILTIN, "built-in models.json")?)
    }

    /// The built-in models plus those of `extra` (JSON text); an extra
    /// model with an existing id replaces the built-in one.
    ///
    /// Fails when `extra` is invalid or a model has no endpoint.
    pub fn with_extra(extra: &str, origin: &str) -> Result<Self, String> {
        let mut entries = parse(BUILTIN, "built-in models.json")?;
        for entry in parse(extra, origin)? {
            match entries.iter_mut().find(|e| e.id == entry.id) {
                Some(slot) => *slot = entry,
                None => entries.push(entry),
            }
        }
        Self::from_entries(entries)
    }

    /// The model with this id, if any.
    pub fn get(&self, id: &str) -> Option<&ModelEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// All models, in display order.
    pub fn entries(&self) -> &[ModelEntry] {
        &self.entries
    }

    fn from_entries(entries: Vec<ModelEntry>) -> Result<Self, String> {
        for entry in &entries {
            if entry.text_to_image.is_none() && entry.image_to_image.is_none() {
                return Err(format!(
                    "model {} has neither text_to_image nor image_to_image",
                    entry.id
                ));
            }
        }
        Ok(Self { entries })
    }
}

fn parse(text: &str, origin: &str) -> Result<Vec<ModelEntry>, String> {
    serde_json::from_str(text).map_err(|e| format!("{origin}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_parses() {
        let catalog = Catalog::builtin().unwrap();
        let ws = catalog.get("wavespeed/seedream-v5.5").unwrap();
        assert_eq!(ws.provider, ProviderKind::Wavespeed);
        assert_eq!(
            ws.image_to_image.as_deref(),
            Some("bytedance/seedream-v5.5/edit")
        );
        let kie = catalog.get("kie/seedream-5.5").unwrap();
        assert_eq!(kie.defaults.text_to_image["aspect_ratio"], "1:1");
    }

    #[test]
    fn extra_models_replace_and_append() {
        let extra = r#"[
            {"id":"kie/seedream-5.5","provider":"kie","image_to_image":"x","image_field":"image_urls"},
            {"id":"wavespeed/other","provider":"wavespeed","text_to_image":"a/b","image_field":"images"}
        ]"#;
        let catalog = Catalog::with_extra(extra, "test").unwrap();
        assert_eq!(catalog.entries().len(), 3);
        assert!(
            catalog
                .get("kie/seedream-5.5")
                .unwrap()
                .text_to_image
                .is_none()
        );
        assert!(catalog.get("wavespeed/other").is_some());
    }

    #[test]
    fn model_without_endpoint_is_rejected() {
        let extra = r#"[{"id":"x","provider":"kie","image_field":"image_urls"}]"#;
        assert!(Catalog::with_extra(extra, "test").is_err());
    }
}
