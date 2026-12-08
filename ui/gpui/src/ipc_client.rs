use std::sync::OnceLock;

use craterun_core::{
    DetectionResult, DoctorCheck, ErrorGuidance, IsolationLevel, Locale, LogLine, Project,
    RunConfig, RunPhase, RunRecord, RunStatus, SandboxStatus, ScanFinding, Snippet, TrustLevel,
};
use craterun_i18n::t_ipc_error;
use craterun_ipc::{ClientKind, call_ipc, default_ipc_endpoint, default_run_dir};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct IpcCallError {
    pub summary: String,
    pub technical_detail: String,
}

impl IpcCallError {
    pub fn disconnected_err(locale: Locale, detail: String) -> Self {
        Self {
            summary: craterun_i18n::tr(locale, "daemon.disconnected.desc").to_string(),
            technical_detail: detail,
        }
    }
}

fn shared_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to initialize IPC tokio runtime")
    })
}

pub fn call_daemon_blocking(
    method: &str,
    params: Value,
    locale: Locale,
) -> Result<Value, IpcCallError> {
    let run_dir = default_run_dir();
    let socket = default_ipc_endpoint(&run_dir);
    let token_path = run_dir.join("ui.token");
    let token = std::fs::read_to_string(&token_path)
        .map(|s| s.trim().to_string())
        .map_err(|e| {
            IpcCallError::disconnected_err(
                locale,
                format!("ui.token ({}) unavailable: {e}", token_path.display()),
            )
        })?;

    let resp = shared_runtime()
        .block_on(call_ipc(
            &socket,
            ClientKind::Ui,
            Some(&token),
            method,
            params,
        ))
        .map_err(|e| {
            IpcCallError::disconnected_err(
                locale,
                format!("endpoint={} method={method} error={e}", socket.display()),
            )
        })?;

    if let Some(err) = resp.error {
        let hint = err
            .data
            .as_ref()
            .and_then(|d| d.get("hint"))
            .and_then(Value::as_str)
            .unwrap_or(&err.message);
        return Err(IpcCallError {
            summary: t_ipc_error(locale, err.code).to_string(),
            technical_detail: format!(
                "method={method} code={} name={} hint={hint}",
                err.code, err.message
            ),
        });
    }
    Ok(resp.result.unwrap_or(Value::Null))
}

#[derive(Debug, Clone, Deserialize)]
pub struct DaemonStatePayload {
    #[serde(default)]
    pub running_runs: Vec<String>,
    #[serde(default)]
    pub sandbox: Option<SandboxStatus>,
}

#[derive(Debug, Clone)]
pub struct DaemonSnapshot {
    pub connected: bool,
    pub error: Option<IpcCallError>,
    pub projects: Vec<Project>,
    pub sandbox: Option<SandboxStatus>,
    pub running_run_ids: Vec<String>,
    pub active_runs: Vec<RunRecord>,
}

pub fn fetch_snapshot(locale: Locale) -> DaemonSnapshot {
    match call_daemon_blocking("project.list", json!({}), locale) {
        Ok(val) => {
            let projects: Vec<Project> = serde_json::from_value(val).unwrap_or_default();
            let state = call_daemon_blocking("daemon.state", json!({}), locale)
                .ok()
                .and_then(|v| serde_json::from_value::<DaemonStatePayload>(v).ok());
            let running_run_ids = state
                .as_ref()
                .map(|s| s.running_runs.clone())
                .unwrap_or_default();
            let sandbox = state.and_then(|s| s.sandbox).or_else(|| {
                call_daemon_blocking("sandbox.status", json!({}), locale)
                    .ok()
                    .and_then(|v| serde_json::from_value::<SandboxStatus>(v).ok())
            });
            let mut active_runs = Vec::new();
            for rid in &running_run_ids {
                if let Ok(v) = call_daemon_blocking("run.status", json!({ "run_id": rid }), locale)
                {
                    if let Ok(rec) = serde_json::from_value::<RunRecord>(v) {
                        active_runs.push(rec);
                    }
                }
            }
            DaemonSnapshot {
                connected: true,
                error: None,
                projects,
                sandbox,
                running_run_ids,
                active_runs,
            }
        }
        Err(err) => DaemonSnapshot {
            connected: false,
            error: Some(err),
            projects: Vec::new(),
            sandbox: None,
            running_run_ids: Vec::new(),
            active_runs: Vec::new(),
        },
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitStatusPayload {
    pub branch: String,
    pub head: String,
    #[serde(default)]
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigGetPayload {
    pub config: Option<RunConfig>,
    pub detection: DetectionResult,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigValidationItem {
    pub path: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigValidatePayload {
    pub valid: bool,
    #[serde(default)]
    pub errors: Vec<ConfigValidationItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PreviewStepPayload {
    pub phase: RunPhase,
    pub command: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RunPreviewPayload {
    pub preview_token: String,
    pub steps: Vec<PreviewStepPayload>,
    pub isolation_level: IsolationLevel,
    #[serde(default)]
    pub findings: Vec<ScanFinding>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RunStartPayload {
    pub run_id: String,
    pub status: RunStatus,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LogsReadPayload {
    #[serde(default)]
    pub lines: Vec<LogLine>,
    pub next_seq: u64,
    #[serde(default)]
    pub guidance: Vec<ErrorGuidance>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FsTreeEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub affects_execution: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FsReadPayload {
    pub path: String,
    pub is_binary: bool,
    pub content: Option<String>,
    pub size: u64,
    pub truncated: bool,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FsSearchMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SnippetDetailPayload {
    pub snippet: Snippet,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateCheckPayload {
    pub current: String,
    pub latest: Option<String>,
    pub url: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct ProjectWorkspaceData {
    pub project: Project,
    pub git: Option<GitStatusPayload>,
    pub config: Option<ConfigGetPayload>,
    pub toml_source: String,
    pub toml_sha: Option<String>,
    pub tree: Vec<FsTreeEntry>,
    pub runs: Vec<RunRecord>,
    pub latest_logs: LogsReadPayload,
    pub secrets: Vec<String>,
}

pub fn fetch_project_workspace(
    project_id: &str,
    rel_dir: &str,
    locale: Locale,
) -> Result<ProjectWorkspaceData, IpcCallError> {
    let proj_val = call_daemon_blocking("project.get", json!({ "id": project_id }), locale)?;
    let project: Project =
        serde_json::from_value(proj_val["project"].clone()).map_err(|e| IpcCallError {
            summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
            technical_detail: format!("decode project.get: {e}"),
        })?;

    let git = call_daemon_blocking("git.status", json!({ "project_id": project_id }), locale)
        .ok()
        .and_then(|v| serde_json::from_value::<GitStatusPayload>(v).ok());

    let config = call_daemon_blocking("config.get", json!({ "project_id": project_id }), locale)
        .ok()
        .and_then(|v| serde_json::from_value::<ConfigGetPayload>(v).ok());

    let (toml_source, toml_sha) = match call_daemon_blocking(
        "fs.read",
        json!({ "project_id": project_id, "path": ".craterun.toml" }),
        locale,
    ) {
        Ok(v) => {
            if let Ok(file) = serde_json::from_value::<FsReadPayload>(v) {
                (file.content.unwrap_or_default(), Some(file.sha256))
            } else {
                (String::new(), None)
            }
        }
        Err(_) => {
            let proposed = config
                .as_ref()
                .and_then(|c| c.detection.proposed_toml.clone())
                .unwrap_or_default();
            (proposed, None)
        }
    };

    let tree = call_daemon_blocking(
        "fs.tree",
        json!({ "project_id": project_id, "path": rel_dir }),
        locale,
    )
    .ok()
    .and_then(|v| serde_json::from_value::<Vec<FsTreeEntry>>(v["entries"].clone()).ok())
    .unwrap_or_default();

    let runs: Vec<RunRecord> = call_daemon_blocking(
        "run.list",
        json!({ "project_id": project_id, "limit": 10 }),
        locale,
    )
    .ok()
    .and_then(|v| serde_json::from_value(v).ok())
    .unwrap_or_default();

    let latest_logs = if let Some(latest) = runs.first() {
        read_run_logs(&latest.id, 1, 5000, locale).unwrap_or(LogsReadPayload {
            lines: Vec::new(),
            next_seq: 1,
            guidance: Vec::new(),
        })
    } else {
        LogsReadPayload {
            lines: Vec::new(),
            next_seq: 1,
            guidance: Vec::new(),
        }
    };

    let secrets = call_daemon_blocking("secret.list", json!({ "project_id": project_id }), locale)
        .ok()
        .and_then(|v| serde_json::from_value::<Vec<String>>(v["names"].clone()).ok())
        .unwrap_or_default();

    Ok(ProjectWorkspaceData {
        project,
        git,
        config,
        toml_source,
        toml_sha,
        tree,
        runs,
        latest_logs,
        secrets,
    })
}

pub fn read_run_logs(
    run_id: &str,
    from_seq: u64,
    limit: usize,
    locale: Locale,
) -> Result<LogsReadPayload, IpcCallError> {
    let locale_str = match locale {
        Locale::Id => "id",
        Locale::En => "en",
    };
    let v = call_daemon_blocking(
        "logs.read",
        json!({ "run_id": run_id, "from_seq": from_seq, "limit": limit, "locale": locale_str }),
        locale,
    )?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode logs.read: {e}"),
    })
}

pub fn import_project(
    source: &str,
    is_local: bool,
    name: Option<&str>,
    locale: Locale,
) -> Result<String, IpcCallError> {
    let src_obj = if is_local {
        json!({ "path": source })
    } else {
        json!({ "url": source })
    };
    let mut params = json!({ "source": src_obj });
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        params["name"] = json!(n.trim());
    }
    let val = call_daemon_blocking("project.import", params, locale)?;
    val.get("project_id")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| IpcCallError {
            summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
            technical_detail: "project.import missing project_id".into(),
        })
}

pub fn remove_project(project_id: &str, locale: Locale) -> Result<(), IpcCallError> {
    call_daemon_blocking("project.remove", json!({ "id": project_id }), locale)?;
    Ok(())
}

/// Enforces two-step UI trust elevation/change via `trust.request` -> `trust.confirm`.
pub fn change_trust_via_ui(
    project_id: &str,
    to_level: TrustLevel,
    reason: &str,
    locale: Locale,
) -> Result<TrustLevel, IpcCallError> {
    let req = call_daemon_blocking(
        "trust.request",
        json!({ "project_id": project_id, "to_level": to_level.as_str() }),
        locale,
    )?;
    let request_id = req
        .get("request_id")
        .and_then(Value::as_str)
        .ok_or_else(|| IpcCallError {
            summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
            technical_detail: "trust.request missing request_id".into(),
        })?;
    let conf = call_daemon_blocking(
        "trust.confirm",
        json!({ "request_id": request_id, "decision": "allow", "reason": reason }),
        locale,
    )?;
    let level_str = conf
        .get("trust_level")
        .and_then(Value::as_str)
        .unwrap_or(to_level.as_str());
    Ok(TrustLevel::parse(level_str).unwrap_or(to_level))
}

pub fn request_run_preview(
    project_id: &str,
    mode: &str,
    locale: Locale,
) -> Result<RunPreviewPayload, IpcCallError> {
    let v = call_daemon_blocking(
        "run.preview",
        json!({ "project_id": project_id, "mode": mode }),
        locale,
    )?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode run.preview: {e}"),
    })
}

pub fn start_run_with_preview(
    project_id: &str,
    mode: &str,
    preview_token: &str,
    locale: Locale,
) -> Result<RunStartPayload, IpcCallError> {
    let v = call_daemon_blocking(
        "run.start",
        json!({ "project_id": project_id, "mode": mode, "preview_token": preview_token }),
        locale,
    )?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode run.start: {e}"),
    })
}

pub fn stop_run(run_id: &str, locale: Locale) -> Result<(), IpcCallError> {
    call_daemon_blocking("run.stop", json!({ "run_id": run_id }), locale)?;
    Ok(())
}

pub fn list_fs_tree(
    project_id: &str,
    rel_dir: &str,
    locale: Locale,
) -> Result<Vec<FsTreeEntry>, IpcCallError> {
    let v = call_daemon_blocking(
        "fs.tree",
        json!({ "project_id": project_id, "path": rel_dir }),
        locale,
    )?;
    Ok(serde_json::from_value(v["entries"].clone()).unwrap_or_default())
}

pub fn read_fs_file(
    project_id: &str,
    rel_path: &str,
    locale: Locale,
) -> Result<FsReadPayload, IpcCallError> {
    let v = call_daemon_blocking(
        "fs.read",
        json!({ "project_id": project_id, "path": rel_path }),
        locale,
    )?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode fs.read: {e}"),
    })
}

pub fn write_fs_file(
    project_id: &str,
    rel_path: &str,
    content: &str,
    base_sha: Option<&str>,
    locale: Locale,
) -> Result<String, IpcCallError> {
    let mut params = json!({
        "project_id": project_id,
        "path": rel_path,
        "content": content,
    });
    if let Some(sha) = base_sha {
        params["base_sha"] = json!(sha);
    }
    let v = call_daemon_blocking("fs.write", params, locale)?;
    Ok(v.get("new_sha")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

pub fn create_fs_entry(
    project_id: &str,
    rel_path: &str,
    kind: &str,
    locale: Locale,
) -> Result<(), IpcCallError> {
    call_daemon_blocking(
        "fs.create",
        json!({ "project_id": project_id, "path": rel_path, "kind": kind }),
        locale,
    )?;
    Ok(())
}

pub fn delete_fs_entry(
    project_id: &str,
    rel_path: &str,
    locale: Locale,
) -> Result<(), IpcCallError> {
    call_daemon_blocking(
        "fs.delete",
        json!({ "project_id": project_id, "path": rel_path, "confirm": true }),
        locale,
    )?;
    Ok(())
}

pub fn search_fs(
    project_id: &str,
    query: &str,
    locale: Locale,
) -> Result<Vec<FsSearchMatch>, IpcCallError> {
    let v = call_daemon_blocking(
        "fs.search",
        json!({ "project_id": project_id, "query": query }),
        locale,
    )?;
    Ok(serde_json::from_value(v["matches"].clone()).unwrap_or_default())
}

pub fn validate_toml(
    candidate_toml: &str,
    locale: Locale,
) -> Result<ConfigValidatePayload, IpcCallError> {
    let v = call_daemon_blocking(
        "config.validate",
        json!({ "candidate_toml": candidate_toml }),
        locale,
    )?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode config.validate: {e}"),
    })
}

pub fn git_commit(project_id: &str, message: &str, locale: Locale) -> Result<String, IpcCallError> {
    let v = call_daemon_blocking(
        "git.commit",
        json!({ "project_id": project_id, "message": message, "paths": [] }),
        locale,
    )?;
    Ok(v.get("commit")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

pub fn git_pull(project_id: &str, locale: Locale) -> Result<(String, bool), IpcCallError> {
    let v = call_daemon_blocking("git.pull", json!({ "project_id": project_id }), locale)?;
    let commit = v
        .get("commit")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let needs_reconfirm = v
        .get("needs_reconfirm")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok((commit, needs_reconfirm))
}

pub fn open_in_external_editor(
    project_id: &str,
    path: &str,
    editor: Option<&str>,
    locale: Locale,
) -> Result<String, IpcCallError> {
    let mut params = json!({ "project_id": project_id, "path": path });
    if let Some(ed) = editor.map(str::trim).filter(|s| !s.is_empty()) {
        params["editor"] = json!(ed);
    }
    let v = call_daemon_blocking("os.openInEditor", params, locale)?;
    Ok(v.get("editor")
        .and_then(Value::as_str)
        .unwrap_or("editor")
        .to_string())
}

pub fn set_secret(
    project_id: &str,
    name: &str,
    value: &str,
    locale: Locale,
) -> Result<(), IpcCallError> {
    call_daemon_blocking(
        "secret.set",
        json!({ "project_id": project_id, "name": name, "value": value }),
        locale,
    )?;
    Ok(())
}

pub fn list_snippets(query: Option<&str>, locale: Locale) -> Result<Vec<Snippet>, IpcCallError> {
    let params = match query.filter(|q| !q.trim().is_empty()) {
        Some(q) => json!({ "q": q.trim() }),
        None => json!({}),
    };
    let v = call_daemon_blocking("snippet.list", params, locale)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn get_snippet_detail(id: &str, locale: Locale) -> Result<SnippetDetailPayload, IpcCallError> {
    let v = call_daemon_blocking("snippet.get", json!({ "id": id }), locale)?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode snippet.get: {e}"),
    })
}

pub fn create_snippet(
    name: &str,
    language: &str,
    description: &str,
    body: &str,
    locale: Locale,
) -> Result<String, IpcCallError> {
    let v = call_daemon_blocking(
        "snippet.create",
        json!({
            "name": name,
            "language": language,
            "description": description,
            "body": body,
        }),
        locale,
    )?;
    Ok(v.get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

pub fn run_doctor_checks(locale: Locale) -> Result<Vec<DoctorCheck>, IpcCallError> {
    let v = call_daemon_blocking("doctor.run", json!({}), locale)?;
    Ok(serde_json::from_value(v["checks"].clone()).unwrap_or_default())
}

pub fn get_setting(key: &str, locale: Locale) -> Option<String> {
    let v = call_daemon_blocking("settings.get", json!({ "key": key }), locale).ok()?;
    v.get("value_json")
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

pub fn set_setting(key: &str, value: Value, locale: Locale) -> Result<(), IpcCallError> {
    call_daemon_blocking(
        "settings.set",
        json!({ "key": key, "value": value }),
        locale,
    )?;
    Ok(())
}

pub fn check_updates(locale: Locale) -> Result<UpdateCheckPayload, IpcCallError> {
    let v = call_daemon_blocking("update.check", json!({}), locale)?;
    serde_json::from_value(v).map_err(|e| IpcCallError {
        summary: craterun_i18n::tr(locale, "err.unknown").to_string(),
        technical_detail: format!("decode update.check: {e}"),
    })
}

#[derive(Debug, Clone, Default)]
pub struct AiConfigPayload {
    pub protocol: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
}

#[derive(Debug, Clone)]
pub struct AiConfigSaveResult {
    pub has_api_key: bool,
    pub warning: Option<String>,
}

pub fn get_ai_config(locale: Locale) -> Result<AiConfigPayload, IpcCallError> {
    let v = call_daemon_blocking("ai.config.get", json!({}), locale)?;
    Ok(AiConfigPayload {
        protocol: v
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("openai_compatible")
            .to_string(),
        base_url: v
            .get("base_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        has_api_key: v
            .get("has_api_key")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn save_ai_config(
    protocol: &str,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
    clear_api_key: bool,
    locale: Locale,
) -> Result<AiConfigSaveResult, IpcCallError> {
    let mut params = json!({
        "protocol": protocol,
        "base_url": base_url,
        "model": model,
        "clear_api_key": clear_api_key,
    });
    if let Some(key) = api_key {
        params["api_key"] = json!(key);
    }
    let v = call_daemon_blocking("ai.config.set", params, locale)?;
    Ok(AiConfigSaveResult {
        has_api_key: v
            .get("has_api_key")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        warning: v
            .get("warning")
            .and_then(Value::as_str)
            .map(ToString::to_string),
    })
}

pub fn shutdown_daemon(locale: Locale) -> Result<(), IpcCallError> {
    call_daemon_blocking("daemon.shutdown", json!({}), locale)?;
    Ok(())
}
