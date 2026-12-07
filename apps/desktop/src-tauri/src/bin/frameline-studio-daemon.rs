use std::process::ExitCode;
use std::sync::Arc;

use frameline_desktop_lib::init_tracing;
use frameline_desktop_lib::preview_server::{resolve_bind_port, start_preview_server};
use frameline_desktop_lib::state::AppState;
use tracing::info;

const DEFAULT_DAEMON_PORT: u16 = 47821;

#[tokio::main(worker_threads = 2)]
async fn main() -> ExitCode {
    init_tracing();

    let state = match AppState::initialize() {
        Ok(s) => Arc::new(s),
        Err(err) => {
            eprintln!("frameline-studio-daemon: failed initializing studio state: {err:#}");
            return ExitCode::FAILURE;
        }
    };

    let port = resolve_bind_port(DEFAULT_DAEMON_PORT);
    match start_preview_server(state, port).await {
        Ok((addr, mut server_handle)) => {
            info!(
                url = %format!("http://{addr}"),
                "frameline-studio-daemon ready (Ctrl+C to stop)"
            );
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    info!("received Ctrl+C, shutting down frameline-studio-daemon");
                    server_handle.abort();
                }
                _ = &mut server_handle => {}
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("frameline-studio-daemon: server error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
