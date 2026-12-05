// ==============================================================
// Name:    openai_image_adapter
// Goal:    Serve the OpenAI Images API and run each request on an
//          asynchronous image provider (WaveSpeed, Kie.ai).
// Exports: catalog, config, error, input, output, providers,
//          prompt, request, server, size
// ==============================================================

pub mod catalog;
pub mod config;
pub mod error;
pub mod input;
pub mod output;
pub mod prompt;
pub mod providers;
pub mod request;
pub mod server;
pub mod size;
