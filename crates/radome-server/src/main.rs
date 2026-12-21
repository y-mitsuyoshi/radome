//! Binary entrypoint for `radome-server` (browser-native Axum IPC bridge).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use radome_app_core::default_workspace_registry_path;
use radome_server::{ServerConfig, ServerState, build_router};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let mut stderr = std::io::stderr();
            let _ = writeln!(stderr, "radome-server error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let bind_addr = std::env::var("RADOME_BIND").unwrap_or_else(|_| "127.0.0.1:1420".to_owned());
    let dist_dir = std::env::var("RADOME_DIST_DIR")
        .map_or_else(|_| PathBuf::from("apps/desktop/dist"), PathBuf::from);
    let spill_dir = std::env::var("RADOME_SPILL_DIR").map_or_else(
        |_| std::env::temp_dir().join(format!("radome-server-spill-{}", std::process::id())),
        PathBuf::from,
    );
    let demo_workspace = std::env::var("RADOME_DEMO_WORKSPACE")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let config = ServerConfig {
        dist_dir,
        spill_dir,
        demo_workspace,
        seed_demo_secret: true,
        workspace_registry: default_workspace_registry_path(),
    };

    let state = Arc::new(ServerState::from_config(&config)?);
    let router = build_router(Arc::clone(&state));
    let listener = TcpListener::bind(&bind_addr)
        .await
        .map_err(|err| format!("failed to bind {bind_addr}: {err}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|err| format!("failed to query local address: {err}"))?;

    {
        let mut stderr = std::io::stderr();
        let _ = writeln!(
            stderr,
            "radome-server listening on http://{local_addr} (workspace_loaded={})",
            state.core().has_workspace()
        );
    }

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|err| format!("server exited with error: {err}"))
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
