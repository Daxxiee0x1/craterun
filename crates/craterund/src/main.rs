#![forbid(unsafe_code)]

use craterun_os::AppPaths;
use craterund::{serve_ipc, DaemonState};

#[tokio::main]
async fn main() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(ToOwned::to_owned));
    let paths = AppPaths::resolve(exe_dir.as_deref())
        .map_err(|e| format!("craterund gagal menyelesaikan direktori data: {e}"))?;
    let state =
        DaemonState::initialize(paths).map_err(|e| format!("craterund gagal inisialisasi: {e}"))?;

    let shutdown_state = std::sync::Arc::clone(&state);
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("menerima sinyal berhenti, menutup daemon");
            shutdown_state.shutdown.notify_one();
        }
    });

    serve_ipc(state)
        .await
        .map_err(|e| format!("craterund berhenti dengan galat: {e}"))
}
