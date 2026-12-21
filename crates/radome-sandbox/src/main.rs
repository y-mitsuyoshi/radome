//! Binary entrypoint for `radome-sandbox` (HTTP + GraphQL + SSE + gRPC + WebSocket).

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use radome_sandbox::{SandboxHttpState, build_http_router, serve_grpc, serve_websocket};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let mut stderr = std::io::stderr();
            let _ = writeln!(stderr, "radome-sandbox error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let http_bind =
        std::env::var("SANDBOX_HTTP_BIND").unwrap_or_else(|_| "0.0.0.0:4020".to_owned());
    let grpc_bind =
        std::env::var("SANDBOX_GRPC_BIND").unwrap_or_else(|_| "0.0.0.0:4021".to_owned());
    let ws_bind = std::env::var("SANDBOX_WS_BIND").unwrap_or_else(|_| "0.0.0.0:4022".to_owned());
    let redirect_target = std::env::var("SANDBOX_REDIRECT_TARGET")
        .unwrap_or_else(|_| "http://localhost:4020/echo".to_owned());

    let http_listener = TcpListener::bind(&http_bind)
        .await
        .map_err(|err| format!("failed to bind HTTP {http_bind}: {err}"))?;
    let grpc_listener = TcpListener::bind(&grpc_bind)
        .await
        .map_err(|err| format!("failed to bind gRPC {grpc_bind}: {err}"))?;
    let ws_listener = TcpListener::bind(&ws_bind)
        .await
        .map_err(|err| format!("failed to bind WS {ws_bind}: {err}"))?;

    let http_addr = http_listener
        .local_addr()
        .map_err(|err| format!("failed to query HTTP address: {err}"))?;
    let grpc_addr = grpc_listener
        .local_addr()
        .map_err(|err| format!("failed to query gRPC address: {err}"))?;
    let ws_addr = ws_listener
        .local_addr()
        .map_err(|err| format!("failed to query WS address: {err}"))?;

    {
        let mut stderr = std::io::stderr();
        let _ = writeln!(
            stderr,
            "radome-sandbox listening on http={http_addr} grpc={grpc_addr} ws={ws_addr} redirect_target={redirect_target}"
        );
    }

    let state = Arc::new(SandboxHttpState::new(redirect_target));
    let router = build_http_router(state);

    tokio::select! {
        res = axum::serve(http_listener, router) => {
            res.map_err(|err| format!("HTTP sandbox server exited: {err}"))
        }
        res = serve_grpc(grpc_listener) => res,
        res = serve_websocket(ws_listener) => res,
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}
