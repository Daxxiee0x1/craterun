#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use craterun_core::{error_codes, CrateRunError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Daftar metode khusus UI yang wajib ditolak untuk klien CLI (S-16).
pub const UI_ONLY_METHODS: &[&str] = &[
    "daemon.shutdown",
    "project.remove",
    "trust.confirm",
    "fs.write",
    "fs.create",
    "fs.rename",
    "fs.delete",
    "git.commit",
    "ports.publish",
    "usage.clean",
    "snippet.create",
    "secret.set",
    "settings.set",
    "ai.config.set",
    "os.openInEditor",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Ui,
    Cli,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcErrorObject {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcErrorObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcNotification {
    pub jsonrpc: String,
    pub method: String,
    pub params: Value,
}

impl RpcRequest {
    pub fn new(id: impl Into<Value>, method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id: Some(id.into()),
            method: method.into(),
            params,
        }
    }
}

impl RpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, err: &CrateRunError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(RpcErrorObject {
                code: err.ipc_code(),
                message: err.name().to_string(),
                data: Some(serde_json::json!({ "hint": err.to_string() })),
            }),
        }
    }
}

pub fn is_ui_only_method(method: &str) -> bool {
    UI_ONLY_METHODS.contains(&method)
}

pub fn authorize_method(client_kind: ClientKind, method: &str) -> Result<(), CrateRunError> {
    if client_kind == ClientKind::Cli && is_ui_only_method(method) {
        return Err(CrateRunError::UiConfirmationRequired(
            "Konfirmasi dilakukan di aplikasi.".into(),
        ));
    }
    Ok(())
}

pub fn encode_ndjson<T: Serialize>(value: &T) -> Result<Vec<u8>, CrateRunError> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|e| CrateRunError::Internal(format!("serialisasi JSON gagal: {e}")))?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(CrateRunError::LimitExceeded(
            "pesan IPC melebihi batas 1 MiB".into(),
        ));
    }
    bytes.push(b'\n');
    Ok(bytes)
}

pub async fn read_ndjson_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<String>, CrateRunError> {
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|e| CrateRunError::Internal(format!("baca IPC gagal: {e}")))?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(nl) = available.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            if buf.len() + nl > MAX_FRAME_BYTES {
                return Err(CrateRunError::LimitExceeded(
                    "pesan IPC melebihi batas 1 MiB".into(),
                ));
            }
            buf.extend_from_slice(&available[..nl]);
            reader.consume(take);
            break;
        }
        let len = available.len();
        if buf.len() + len > MAX_FRAME_BYTES {
            return Err(CrateRunError::LimitExceeded(
                "pesan IPC melebihi batas 1 MiB".into(),
            ));
        }
        buf.extend_from_slice(available);
        reader.consume(len);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| CrateRunError::Validation("pesan IPC bukan UTF-8 valid".into()))
}

/// Menentukan direktori runtime default konsisten dengan craterund di Linux, macOS, dan Windows.
pub fn default_run_dir() -> PathBuf {
    if let Ok(home) = std::env::var("CRATERUN_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join("run");
        }
    }
    if cfg!(target_os = "linux") {
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("craterun");
            }
        }
    } else if cfg!(target_os = "windows") {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local)
                    .join("daxxiee0x1")
                    .join("craterun")
                    .join("data")
                    .join("run");
            }
        }
    } else if cfg!(target_os = "macos") {
        let tmp = std::env::temp_dir().join("craterun");
        if tmp.to_string_lossy().len() < 80 {
            return tmp;
        }
    }
    std::env::temp_dir().join("craterun")
}

/// Menentukan endpoint IPC lokal: Unix domain socket di Linux/macOS atau named pipe di Windows (S-15).
pub fn default_ipc_endpoint(run_dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let endpoint_file = run_dir.join("ipc.endpoint");
        if let Ok(raw) = std::fs::read_to_string(&endpoint_file) {
            let trimmed = raw.trim();
            if trimmed.starts_with(r"\\.\pipe\craterun-") {
                return PathBuf::from(trimmed);
            }
        }
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let cleaned: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let suffix = if cleaned.is_empty() {
            "user".to_string()
        } else {
            cleaned
        };
        PathBuf::from(format!(r"\\.\pipe\craterun-{suffix}"))
    }
    #[cfg(not(windows))]
    {
        run_dir.join("craterund.sock")
    }
}

#[cfg(any(unix, windows))]
async fn call_stream<S>(
    stream: S,
    client_kind: ClientKind,
    ui_token: Option<&str>,
    method: &str,
    params: Value,
) -> Result<RpcResponse, CrateRunError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);

    let hs = RpcRequest::new(
        1,
        "daemon.handshake",
        serde_json::json!({
            "client_kind": client_kind,
            "protocol_version": PROTOCOL_VERSION,
            "ui_token": ui_token,
        }),
    );
    write_half
        .write_all(&encode_ndjson(&hs)?)
        .await
        .map_err(|e| CrateRunError::Internal(e.to_string()))?;
    write_half
        .flush()
        .await
        .map_err(|e| CrateRunError::Internal(e.to_string()))?;

    let hs_line = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_ndjson_line(&mut reader))
        .await
        .map_err(|_| CrateRunError::Internal("handshake melewati batas 5 detik".into()))??
        .ok_or_else(|| CrateRunError::Internal("koneksi ditutup saat handshake".into()))?;
    let hs_resp: RpcResponse = serde_json::from_str(&hs_line)
        .map_err(|e| CrateRunError::Internal(format!("respons handshake tidak valid: {e}")))?;
    if let Some(err) = hs_resp.error {
        return Err(map_rpc_error(err));
    }

    if method == "daemon.handshake" {
        return Ok(hs_resp);
    }

    let req = RpcRequest::new(2, method, params);
    write_half
        .write_all(&encode_ndjson(&req)?)
        .await
        .map_err(|e| CrateRunError::Internal(e.to_string()))?;
    write_half
        .flush()
        .await
        .map_err(|e| CrateRunError::Internal(e.to_string()))?;

    let line = read_ndjson_line(&mut reader)
        .await?
        .ok_or_else(|| CrateRunError::Internal("koneksi IPC terputus sebelum respons".into()))?;
    let resp: RpcResponse = serde_json::from_str(&line)
        .map_err(|e| CrateRunError::Internal(format!("respons IPC tidak valid: {e}")))?;
    Ok(resp)
}

#[cfg(unix)]
pub async fn call_ipc(
    endpoint: &Path,
    client_kind: ClientKind,
    ui_token: Option<&str>,
    method: &str,
    params: Value,
) -> Result<RpcResponse, CrateRunError> {
    use tokio::net::UnixStream;

    let stream = UnixStream::connect(endpoint).await.map_err(|e| {
        CrateRunError::NotFound(format!(
            "tidak dapat tersambung ke socket {}: {e}",
            endpoint.display()
        ))
    })?;
    call_stream(stream, client_kind, ui_token, method, params).await
}

#[cfg(windows)]
pub async fn call_ipc(
    endpoint: &Path,
    client_kind: ClientKind,
    ui_token: Option<&str>,
    method: &str,
    params: Value,
) -> Result<RpcResponse, CrateRunError> {
    use tokio::net::windows::named_pipe::ClientOptions;

    const ERROR_PIPE_BUSY: i32 = 231;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let stream = loop {
        match ClientOptions::new().open(endpoint) {
            Ok(client) => break client,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(CrateRunError::NotFound(format!(
                        "named pipe {} sibuk melewati batas waktu: {e}",
                        endpoint.display()
                    )));
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(e) => {
                return Err(CrateRunError::NotFound(format!(
                    "tidak dapat tersambung ke named pipe {}: {e}",
                    endpoint.display()
                )));
            }
        }
    };
    call_stream(stream, client_kind, ui_token, method, params).await
}

#[cfg(not(any(unix, windows)))]
pub async fn call_ipc(
    _endpoint: &Path,
    _client_kind: ClientKind,
    _ui_token: Option<&str>,
    _method: &str,
    _params: Value,
) -> Result<RpcResponse, CrateRunError> {
    Err(CrateRunError::UnsupportedOnOs(
        "transport IPC lokal tidak didukung pada OS ini".into(),
    ))
}

/// Alias kompatibilitas; gunakan `call_ipc` untuk transport lintas OS (Unix socket / Windows named pipe).
pub async fn call_unix_socket(
    socket_path: &Path,
    client_kind: ClientKind,
    ui_token: Option<&str>,
    method: &str,
    params: Value,
) -> Result<RpcResponse, CrateRunError> {
    call_ipc(socket_path, client_kind, ui_token, method, params).await
}

fn map_rpc_error(err: RpcErrorObject) -> CrateRunError {
    match err.code {
        error_codes::TRUST_REQUIRED => CrateRunError::TrustRequired(err.message),
        error_codes::SANDBOX_UNAVAILABLE => CrateRunError::SandboxUnavailable(err.message),
        error_codes::PATH_OUTSIDE_PROJECT => CrateRunError::PathOutsideProject(err.message),
        error_codes::NOT_FOUND => CrateRunError::NotFound(err.message),
        error_codes::CONFLICT => CrateRunError::Conflict(err.message),
        error_codes::UI_CONFIRMATION_REQUIRED => CrateRunError::UiConfirmationRequired(err.message),
        error_codes::LIMIT_EXCEEDED => CrateRunError::LimitExceeded(err.message),
        error_codes::CANCELED => CrateRunError::Canceled(err.message),
        error_codes::UNSUPPORTED_ON_OS => CrateRunError::UnsupportedOnOs(err.message),
        _ => CrateRunError::Internal(err.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cli_cannot_call_ui_only_methods() {
        assert!(matches!(
            authorize_method(ClientKind::Cli, "trust.confirm"),
            Err(CrateRunError::UiConfirmationRequired(_))
        ));
        assert!(authorize_method(ClientKind::Ui, "trust.confirm").is_ok());
        assert!(authorize_method(ClientKind::Cli, "trust.request").is_ok());
    }

    #[tokio::test]
    async fn rejects_frames_larger_than_1_mib() {
        let mut payload = vec![b'a'; MAX_FRAME_BYTES + 1];
        payload.push(b'\n');
        let mut reader = BufReader::new(Cursor::new(payload));
        let res = read_ndjson_line(&mut reader).await;
        assert!(matches!(res, Err(CrateRunError::LimitExceeded(_))));
    }

    #[test]
    fn spec_json_examples_deserialize_cleanly() {
        let req_json = r#"{"jsonrpc": "2.0", "id": 1, "method": "daemon.handshake", "params": {"client_kind": "cli", "protocol_version": 1}}"#;
        let req: RpcRequest = serde_json::from_str(req_json).unwrap();
        assert_eq!(req.method, "daemon.handshake");

        let err_json = r#"{"jsonrpc": "2.0", "id": 3, "error": {"code": -32006, "message": "UI_CONFIRMATION_REQUIRED", "data": {"hint": "Konfirmasi dilakukan di aplikasi."}}}"#;
        let resp: RpcResponse = serde_json::from_str(err_json).unwrap();
        assert_eq!(
            resp.error.unwrap().code,
            error_codes::UI_CONFIRMATION_REQUIRED
        );

        let notif_json = r#"{"jsonrpc": "2.0", "method": "logs.line", "params": {"subscription_id": "sub_1", "run_id": "01JD8ZA0KX", "seq": 1, "stream": "app", "ts": "2026-11-30T08:00:01Z", "text": "[craterun] mulai di sandbox"}}"#;
        let notif: RpcNotification = serde_json::from_str(notif_json).unwrap();
        assert_eq!(notif.method, "logs.line");
    }
}
