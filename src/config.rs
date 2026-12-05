// ==============================================================
// Name:    config
// Goal:    Read the adapter settings from environment variables.
// Exports: Config, ProviderEndpoint
// ==============================================================

use std::time::Duration;

use crate::prompt::PromptRules;

/// Base URL and optional server-side API key of one provider.
#[derive(Clone)]
pub struct ProviderEndpoint {
    pub base_url: String,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for ProviderEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderEndpoint")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Every setting the adapter reads at start-up.
#[derive(Clone)]
pub struct Config {
    pub port: u16,
    pub poll_interval: Duration,
    pub max_wait: Duration,
    /// When set, callers must send it as their bearer token and the
    /// provider keys come from the environment only.
    pub adapter_token: Option<String>,
    pub wavespeed: ProviderEndpoint,
    pub kie: ProviderEndpoint,
    pub kie_upload_base_url: String,
    /// Optional JSON file whose models are added to the built-in ones.
    pub models_file: Option<String>,
    /// Prompt rewrites (PROMPT_STYLE, EDIT_PROMPT_PREFIX).
    pub prompt: PromptRules,
}

impl Config {
    /// Builds the configuration from the process environment.
    ///
    /// Fails when a numeric variable does not parse.
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            port: parse_or("PORT", 8080)?,
            poll_interval: Duration::from_millis(parse_or("POLL_INTERVAL_MS", 2000)?),
            max_wait: Duration::from_secs(parse_or("MAX_WAIT_SECS", 280)?),
            adapter_token: env_opt("ADAPTER_TOKEN"),
            wavespeed: ProviderEndpoint {
                base_url: env_or("WAVESPEED_BASE_URL", "https://api.wavespeed.ai"),
                api_key: env_opt("WAVESPEED_API_KEY"),
            },
            kie: ProviderEndpoint {
                base_url: env_or("KIE_BASE_URL", "https://api.kie.ai"),
                api_key: env_opt("KIE_API_KEY"),
            },
            kie_upload_base_url: env_or("KIE_UPLOAD_BASE_URL", "https://kieai.redpandaai.co"),
            models_file: env_opt("MODELS_FILE"),
            prompt: PromptRules {
                style: env_opt("PROMPT_STYLE"),
                edit_prefix: env_opt("EDIT_PROMPT_PREFIX"),
            },
        })
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("port", &self.port)
            .field("poll_interval", &self.poll_interval)
            .field("max_wait", &self.max_wait)
            .field(
                "adapter_token",
                &self.adapter_token.as_ref().map(|_| "<redacted>"),
            )
            .field("wavespeed", &self.wavespeed)
            .field("kie", &self.kie)
            .field("kie_upload_base_url", &self.kie_upload_base_url)
            .field("models_file", &self.models_file)
            .field("prompt", &self.prompt)
            .finish()
    }
}

/// Returns the variable when it is set and not blank.
fn env_opt(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn env_or(name: &str, default: &str) -> String {
    env_opt(name)
        .unwrap_or_else(|| default.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn parse_or<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match env_opt(name) {
        Some(raw) => raw
            .parse()
            .map_err(|_| format!("{name} is not a valid number: {raw}")),
        None => Ok(default),
    }
}
