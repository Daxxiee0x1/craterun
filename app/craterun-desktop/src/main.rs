#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use craterun_ipc::{ClientKind, call_ipc, default_ipc_endpoint, default_run_dir};
use craterun_os::AppPaths;
use craterund::{DaemonState, serve_ipc};
use serde_json::json;

enum LaunchMode {
    Desktop,
    Daemon,
}

fn parse_launch_mode() -> LaunchMode {
    for arg in std::env::args().skip(1) {
        if arg == "--daemon" {
            return LaunchMode::Daemon;
        }
    }
    LaunchMode::Desktop
}

fn run_daemon_blocking() -> Result<(), String> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to create daemon tokio runtime: {e}"))?;

    rt.block_on(async {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(ToOwned::to_owned));
        let paths = AppPaths::resolve(exe_dir.as_deref())
            .map_err(|e| format!("craterund failed to resolve data paths: {e}"))?;
        let state = DaemonState::initialize(paths)
            .map_err(|e| format!("craterund failed to initialize: {e}"))?;

        let shutdown_state = Arc::clone(&state);
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                tracing::info!("received interrupt signal, shutting down daemon");
                shutdown_state.shutdown.notify_one();
            }
        });

        serve_ipc(state)
            .await
            .map_err(|e| format!("craterund exited with error: {e}"))
    })
}

fn probe_daemon_ready(run_dir: &Path) -> bool {
    let token_path = run_dir.join("ui.token");
    let Ok(raw_token) = std::fs::read_to_string(&token_path) else {
        return false;
    };
    let token = raw_token.trim();
    if token.is_empty() {
        return false;
    }
    let endpoint = default_ipc_endpoint(run_dir);
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    rt.block_on(async {
        match tokio::time::timeout(
            Duration::from_millis(400),
            call_ipc(
                &endpoint,
                ClientKind::Ui,
                Some(token),
                "daemon.handshake",
                json!({}),
            ),
        )
        .await
        {
            Ok(Ok(resp)) => resp.error.is_none(),
            _ => false,
        }
    })
}

/// Ensures `craterund` is running by spawning this executable with `--daemon` when needed.
fn ensure_daemon_running() {
    let run_dir = default_run_dir();
    if probe_daemon_ready(&run_dir) {
        return;
    }

    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };

    let mut cmd = Command::new(current_exe);
    cmd.arg("--daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Prevent flashing a console window on Windows when auto-starting the background daemon.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    if cmd.spawn().is_err() {
        return;
    }

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if probe_daemon_ready(&run_dir) {
            return;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn main() {
    match parse_launch_mode() {
        LaunchMode::Daemon => {
            if let Err(err) = run_daemon_blocking() {
                eprintln!("{err}");
                std::process::exit(1);
            }
        }
        LaunchMode::Desktop => {
            ensure_daemon_running();
            craterun_gpui::run_gpui_app();
        }
    }
}
