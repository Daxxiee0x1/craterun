#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use craterun_core::Locale;
use craterun_i18n::{t, t_ipc_error};
use craterun_ipc::{call_ipc, default_ipc_endpoint, default_run_dir, ClientKind};
use serde_json::{json, Value};

#[derive(Parser, Debug)]
#[command(
    name = "craterun",
    version,
    about = "CLI pendamping tipis untuk daemon lokal craterund (FR-36)"
)]
struct Cli {
    #[arg(long, global = true, help = "Keluaran JSON stabil")]
    json: bool,
    #[arg(long, global = true, help = "Jalur socket daemon khusus")]
    socket: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        default_value = "id",
        help = "Bahasa keluaran: id atau en"
    )]
    lang: String,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Version,
    List,
    Status {
        project_id: String,
    },
    Import {
        source: String,
        #[arg(long)]
        name: Option<String>,
    },
    Config {
        project_id: String,
    },
    Preview {
        project_id: String,
        #[arg(long, default_value = "sandbox")]
        mode: String,
    },
    Run {
        project_id: String,
        #[arg(long, default_value = "sandbox")]
        mode: String,
    },
    Stop {
        run_id: String,
    },
    Logs {
        run_id: String,
        #[arg(short = 'f', long)]
        follow: bool,
    },
    /// Mengajukan perubahan trust ke UI. Sengaja tidak ada flag --yes (FR-36, S-16).
    Trust {
        project_id: String,
        #[arg(long, default_value = "trusted")]
        to: String,
    },
    Doctor,
}

fn default_socket_path() -> PathBuf {
    default_ipc_endpoint(&default_run_dir())
}

fn looks_like_local_path(source: &str) -> bool {
    let b = source.as_bytes();
    let is_win_drive = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'/' || b[2] == b'\\');
    is_win_drive
        || source.starts_with('/')
        || source.starts_with("~/")
        || source.starts_with("~\\")
        || source.starts_with("./")
        || source.starts_with(".\\")
        || source.starts_with("\\\\")
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let locale = if cli.lang.eq_ignore_ascii_case("en") {
        Locale::En
    } else {
        Locale::Id
    };
    let socket = cli.socket.unwrap_or_else(default_socket_path);

    if matches!(cli.command, Commands::Version) {
        let v = env!("CARGO_PKG_VERSION");
        if cli.json {
            println!("{}", json!({ "version": v }));
        } else {
            println!("craterun {v}");
        }
        return Ok(());
    }

    let res: Result<Value, String> = match cli.command {
        Commands::Version => unreachable!(),
        Commands::List => ipc(&socket, locale, "project.list", json!({})).await,
        Commands::Status { project_id } => {
            ipc(&socket, locale, "project.get", json!({ "id": project_id })).await
        }
        Commands::Import { source, name } => {
            let src = if looks_like_local_path(&source) {
                json!({ "path": source })
            } else {
                json!({ "url": source })
            };
            ipc(
                &socket,
                locale,
                "project.import",
                json!({ "source": src, "name": name }),
            )
            .await
        }
        Commands::Config { project_id } => {
            ipc(
                &socket,
                locale,
                "config.get",
                json!({ "project_id": project_id }),
            )
            .await
        }
        Commands::Preview { project_id, mode } => {
            ipc(
                &socket,
                locale,
                "run.preview",
                json!({ "project_id": project_id, "mode": mode }),
            )
            .await
        }
        Commands::Run { project_id, mode } => {
            match ipc(
                &socket,
                locale,
                "run.preview",
                json!({ "project_id": project_id, "mode": mode }),
            )
            .await
            {
                Ok(pv) => {
                    let token = pv["preview_token"].as_str().unwrap_or("").to_string();
                    ipc(
                        &socket,
                        locale,
                        "run.start",
                        json!({
                            "project_id": project_id,
                            "mode": mode,
                            "preview_token": token,
                        }),
                    )
                    .await
                }
                Err(e) => Err(e),
            }
        }
        Commands::Stop { run_id } => {
            ipc(&socket, locale, "run.stop", json!({ "run_id": run_id })).await
        }
        Commands::Logs { run_id, follow: _ } => {
            ipc(
                &socket,
                locale,
                "logs.read",
                json!({ "run_id": run_id, "from_seq": 1 }),
            )
            .await
        }
        Commands::Trust { project_id, to } => {
            ipc(
                &socket,
                locale,
                "trust.request",
                json!({ "project_id": project_id, "to_level": to }),
            )
            .await
        }
        Commands::Doctor => ipc(&socket, locale, "doctor.run", json!({})).await,
    };

    match res {
        Ok(val) => {
            if cli.json {
                println!("{}", serde_json::to_string(&val).unwrap_or_default());
            } else {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            }
            Ok(())
        }
        Err(msg) => Err(msg),
    }
}

async fn ipc(socket: &Path, locale: Locale, method: &str, params: Value) -> Result<Value, String> {
    let resp = call_ipc(socket, ClientKind::Cli, None, method, params)
        .await
        .map_err(|_| {
            t(locale, "cli.no_daemon")
                .unwrap_or("Tidak dapat terhubung ke daemon craterund.")
                .to_string()
        })?;
    if let Some(err) = resp.error {
        return Err(format!(
            "[{}] {} ({})",
            err.code,
            t_ipc_error(locale, err.code),
            err.message
        ));
    }
    Ok(resp.result.unwrap_or(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_command_has_no_yes_bypass_flag() {
        let parsed = Cli::try_parse_from(["craterun", "trust", "p1", "--yes"]);
        assert!(
            parsed.is_err(),
            "FR-36: flag --yes tidak boleh ada pada CLI trust"
        );
    }
}
