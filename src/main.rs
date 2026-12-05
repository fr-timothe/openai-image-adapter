// ==============================================================
// Name:    main
// Goal:    Start the adapter, or run `healthcheck` for Docker.
// ==============================================================

use std::process::ExitCode;

use openai_image_adapter::catalog::Catalog;
use openai_image_adapter::config::Config;
use openai_image_adapter::server::{AppState, router};

#[tokio::main]
async fn main() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck(config.port).await;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    match serve(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

/// Loads the catalog, binds the port and serves until SIGTERM or Ctrl-C.
async fn serve(config: Config) -> Result<(), String> {
    let catalog = match &config.models_file {
        Some(path) => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
            Catalog::with_extra(&text, path)?
        }
        None => Catalog::builtin()?,
    };
    let models: Vec<&str> = catalog.entries().iter().map(|e| e.id.as_str()).collect();
    tracing::info!(port = config.port, ?models, "starting");

    let port = config.port;
    let app = router(AppState::new(config, catalog)?);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|e| format!("cannot bind port {port}: {e}"))?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("server error: {e}"))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}

/// Exit 0 when `/health` answers 2xx (the image has no curl).
async fn healthcheck(port: u16) -> ExitCode {
    let Ok(client) = reqwest::Client::builder().no_proxy().build() else {
        return ExitCode::FAILURE;
    };
    match client
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .await
    {
        Ok(res) if res.status().is_success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
