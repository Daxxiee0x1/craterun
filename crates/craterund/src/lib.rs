#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use craterun_core::{
    new_id, now_utc, CrateRunError, Locale, RequestedVia, Snippet, SourceKind, TrustLevel,
};
use craterun_detect::{
    apply_project_preflight, detect_project, diagnose_stderr_for_locale, normalize_repo_input,
    parse_and_validate_craterun_toml, plan_preflight_steps, NormalizedRepo, PreflightStep,
};
use craterun_doctor::run_doctor;
use craterun_fs::{
    affects_execution, create_entry, delete_entry, list_tree, read_file_bounded, rename_entry,
    resolve_under_root, search_project, write_file_checked, MAX_READ_BYTES,
};
use craterun_git::{GitExecutor, HardenedGit};
use craterun_ipc::{
    authorize_method, encode_ndjson, read_ndjson_line, ClientKind, RpcRequest, RpcResponse,
    HANDSHAKE_TIMEOUT, PROTOCOL_VERSION,
};
use craterun_os::AppPaths;
use craterun_runner::{log_path_for_run, read_log_lines, PreviewStep, RunnerState};
use craterun_sandbox::{ContainerEngine, SystemContainerEngine};
use craterun_scan::scan_project;
use craterun_secrets::{keychain_account, validate_secret_name, KeychainBackend, MemoryKeychain};
use craterun_store::Store;
use craterun_trust::{capture_script_digests, check_script_drift, TrustManager};
use craterun_update::check_for_updates;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

pub struct DaemonState {
    pub paths: AppPaths,
    pub ui_token: String,
    pub store: Mutex<Store>,
    pub git: HardenedGit,
    pub trust: TrustManager,
    pub runner: RunnerState,
    pub keychain: MemoryKeychain,
    pub shutdown: Notify,
}

impl DaemonState {
    pub fn initialize(paths: AppPaths) -> Result<Arc<Self>, CrateRunError> {
        paths.ensure_dirs()?;
        let ui_token = paths.write_ui_token()?;
        let store = Store::open(&paths.db_path)?;
        let recovered = store.recover_stale_runs()?;
        if recovered > 0 {
            tracing::warn!(recovered, "memulihkan run non-final saat start daemon");
        }
        let git = HardenedGit::new(paths.empty_hooks_dir.clone());
        Ok(Arc::new(Self {
            paths,
            ui_token,
            store: Mutex::new(store),
            git,
            trust: TrustManager::new(),
            runner: RunnerState::new(),
            keychain: MemoryKeychain::new(),
            shutdown: Notify::new(),
        }))
    }

    pub async fn dispatch(
        &self,
        client_kind: ClientKind,
        method: &str,
        params: Value,
    ) -> Result<Value, CrateRunError> {
        authorize_method(client_kind, method)?;
        match method {
            "daemon.shutdown" => {
                self.runner.stop_all();
                self.shutdown.notify_one();
                Ok(json!({ "ok": true }))
            }
            "daemon.state" => {
                let sb = SystemContainerEngine.status();
                Ok(json!({
                    "running_runs": self.runner.active_run_ids(),
                    "tray_visible": false,
                    "sandbox": sb,
                }))
            }
            "project.list" => {
                let store = self.lock_store()?;
                let list = store.list_projects()?;
                Ok(serde_json::to_value(list).map_err(internal_err)?)
            }
            "project.get" => {
                let id = req_str(&params, "id")?;
                let store = self.lock_store()?;
                let project = store
                    .get_project(id)?
                    .ok_or_else(|| CrateRunError::NotFound(format!("proyek {id} tidak ada")))?;
                let detected = detect_project(Path::new(&project.root_path)).ok();
                Ok(json!({ "project": project, "detected_runtime": detected }))
            }
            "project.import" => self.handle_import(params),
            "project.remove" => {
                let id = req_str(&params, "id")?;
                let store = self.lock_store()?;
                store.remove_project(id)?;
                Ok(json!({ "ok": true }))
            }
            "trust.request" => {
                let project_id = req_str(&params, "project_id")?;
                let to_level = TrustLevel::parse(req_str(&params, "to_level")?)?;
                let via = match client_kind {
                    ClientKind::Ui => RequestedVia::Ui,
                    ClientKind::Cli => RequestedVia::Cli,
                };
                let store = self.lock_store()?;
                let req = self
                    .trust
                    .request_change(&store, project_id, to_level, via)?;
                Ok(json!({ "request_id": req.request_id }))
            }
            "trust.confirm" => {
                let request_id = req_str(&params, "request_id")?;
                let decision = req_str(&params, "decision")?;
                let allow = match decision {
                    "allow" => true,
                    "deny" => false,
                    _ => {
                        return Err(CrateRunError::Validation(
                            "decision harus allow atau deny".into(),
                        ))
                    }
                };
                let reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("konfirmasi melalui UI");
                let store = self.lock_store()?;
                let (pid, level, _) = self.trust.confirm_ui(&store, request_id, allow, reason)?;
                Ok(json!({ "project_id": pid, "trust_level": level }))
            }
            "trust.history" => {
                let project_id = req_str(&params, "project_id")?;
                let store = self.lock_store()?;
                let events = store.list_trust_events(project_id)?;
                Ok(serde_json::to_value(events).map_err(internal_err)?)
            }
            "config.get" => {
                let project_id = req_str(&params, "project_id")?;
                let root = self.project_root(project_id)?;
                let detection = detect_project(&root)?;
                let toml_path = root.join(".craterun.toml");
                let config = if toml_path.is_file() {
                    let raw = std::fs::read_to_string(&toml_path).map_err(internal_err)?;
                    let parsed = parse_and_validate_craterun_toml(&raw).map_err(|errs| {
                        CrateRunError::Validation(serde_json::to_string(&errs).unwrap_or_default())
                    })?;
                    Some(apply_project_preflight(&root, parsed))
                } else {
                    detection.proposed_config.clone()
                };
                Ok(json!({
                    "config": config,
                    "has_file": toml_path.is_file(),
                    "detection": detection,
                }))
            }
            "config.validate" => {
                let candidate = req_str(&params, "candidate_toml")?;
                match parse_and_validate_craterun_toml(candidate) {
                    Ok(cfg) => Ok(json!({ "valid": true, "errors": [], "config": cfg })),
                    Err(errs) => Ok(json!({ "valid": false, "errors": errs })),
                }
            }
            "run.preview" => self.handle_run_preview(params),
            "run.start" => self.handle_run_start(params).await,
            "run.status" => {
                let run_id = req_str(&params, "run_id")?;
                let store = self.lock_store()?;
                let run = store
                    .get_run(run_id)?
                    .ok_or_else(|| CrateRunError::NotFound(format!("run {run_id} tidak ada")))?;
                Ok(serde_json::to_value(run).map_err(internal_err)?)
            }
            "run.list" => {
                let project_id = req_str(&params, "project_id")?;
                let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let store = self.lock_store()?;
                let runs = store.list_runs_for_project(project_id, limit)?;
                Ok(serde_json::to_value(runs).map_err(internal_err)?)
            }
            "run.stop" => {
                let run_id = req_str(&params, "run_id")?;
                let store = self.lock_store()?;
                if let Some(run) = store.get_run(run_id)? {
                    if !run.status.is_final() {
                        store.update_run_status(
                            run_id,
                            craterun_core::RunStatus::Canceled,
                            None,
                            Some(&now_utc()),
                        )?;
                    }
                    self.runner.stop_run(run_id);
                    let _ = SystemContainerEngine.cleanup_labeled(run_id);
                    Ok(json!({ "ok": true }))
                } else {
                    Err(CrateRunError::NotFound(format!("run {run_id} tidak ada")))
                }
            }
            "logs.read" => {
                let run_id = req_str(&params, "run_id")?;
                let from_seq = params.get("from_seq").and_then(Value::as_u64).unwrap_or(1);
                let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(500) as usize;
                let path = log_path_for_run(&self.paths.logs_dir, run_id);
                let (lines, next_seq) = read_log_lines(&path, from_seq, limit)?;
                let stderr_joined: String = lines
                    .iter()
                    .filter(|l| l.stream == craterun_core::LogStream::Stderr)
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let locale_str = params
                    .get("locale")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .or_else(|| {
                        self.lock_store()
                            .ok()?
                            .get_setting("ui.locale")
                            .ok()
                            .flatten()
                    });
                let locale = if locale_str.as_deref().is_some_and(|s| s.contains("en")) {
                    Locale::En
                } else {
                    Locale::Id
                };
                let guidance = diagnose_stderr_for_locale(&stderr_joined, locale);
                Ok(json!({ "lines": lines, "next_seq": next_seq, "guidance": guidance }))
            }
            "fs.tree" => {
                let pid = req_str(&params, "project_id")?;
                let path = params.get("path").and_then(Value::as_str).unwrap_or("");
                let root = self.project_root(pid)?;
                let entries = list_tree(&root, path)?;
                Ok(json!({ "entries": entries }))
            }
            "fs.read" => {
                let pid = req_str(&params, "project_id")?;
                let path = req_str(&params, "path")?;
                let max_bytes = params
                    .get("max_bytes")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .unwrap_or(MAX_READ_BYTES);
                let root = self.project_root(pid)?;
                let res = read_file_bounded(&root, path, max_bytes)?;
                Ok(serde_json::to_value(res).map_err(internal_err)?)
            }
            "fs.search" => {
                let pid = req_str(&params, "project_id")?;
                let query = req_str(&params, "query")?;
                let root = self.project_root(pid)?;
                let matches = search_project(&root, query, 200)?;
                Ok(json!({ "matches": matches }))
            }
            "fs.write" => {
                let pid = req_str(&params, "project_id")?;
                let path = req_str(&params, "path")?;
                let content = req_str(&params, "content")?;
                let base_sha = params.get("base_sha").and_then(Value::as_str);
                let root = self.project_root(pid)?;
                let resolved = resolve_under_root(&root, path, true)?;
                craterun_os::reject_hardlink_path(&resolved)?;
                let new_sha = write_file_checked(&root, path, content, base_sha)?;
                if affects_execution(path) {
                    let store = self.lock_store()?;
                    let _ = check_script_drift(&store, pid, &root);
                }
                Ok(json!({ "new_sha": new_sha }))
            }
            "fs.create" => {
                let pid = req_str(&params, "project_id")?;
                let path = req_str(&params, "path")?;
                let kind = req_str(&params, "kind")?;
                let root = self.project_root(pid)?;
                create_entry(&root, path, kind == "dir")?;
                Ok(json!({ "ok": true }))
            }
            "fs.rename" => {
                let pid = req_str(&params, "project_id")?;
                let from = req_str(&params, "from")?;
                let to = req_str(&params, "to")?;
                let root = self.project_root(pid)?;
                let resolved_from = resolve_under_root(&root, from, true)?;
                craterun_os::reject_hardlink_path(&resolved_from)?;
                rename_entry(&root, from, to)?;
                Ok(json!({ "ok": true }))
            }
            "fs.delete" => {
                let pid = req_str(&params, "project_id")?;
                let path = req_str(&params, "path")?;
                let confirm = params
                    .get("confirm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !confirm {
                    return Err(CrateRunError::Validation(
                        "penghapusan berkas wajib confirm=true".into(),
                    ));
                }
                let root = self.project_root(pid)?;
                let resolved = resolve_under_root(&root, path, true)?;
                craterun_os::reject_hardlink_path(&resolved)?;
                delete_entry(&root, path)?;
                Ok(json!({ "ok": true }))
            }
            "git.status" => {
                let pid = req_str(&params, "project_id")?;
                let root = self.project_root(pid)?;
                let st = self.git.status(&root)?;
                Ok(serde_json::to_value(st).map_err(internal_err)?)
            }
            "git.diff" => {
                let pid = req_str(&params, "project_id")?;
                let path = params.get("path").and_then(Value::as_str);
                let root = self.project_root(pid)?;
                let diff = self.git.diff(&root, path)?;
                Ok(json!({ "unified_diff": diff }))
            }
            "git.commit" => {
                let pid = req_str(&params, "project_id")?;
                let message = req_str(&params, "message")?;
                let paths: Vec<String> = params
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(ToString::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let root = self.project_root(pid)?;
                let commit = self.git.commit(&root, message, &paths)?;
                Ok(json!({ "commit": commit }))
            }
            "git.pull" => {
                let pid = req_str(&params, "project_id")?;
                let root = self.project_root(pid)?;
                let commit = self.git.pull(&root)?;
                let store = self.lock_store()?;
                let needs_reconfirm = check_script_drift(&store, pid, &root)?;
                Ok(json!({ "commit": commit, "needs_reconfirm": needs_reconfirm }))
            }
            "scan.run" => {
                let pid = req_str(&params, "project_id")?;
                let root = self.project_root(pid)?;
                let report = scan_project(&root)?;
                Ok(serde_json::to_value(report).map_err(internal_err)?)
            }
            "sandbox.status" => {
                let status = SystemContainerEngine.status();
                Ok(serde_json::to_value(status).map_err(internal_err)?)
            }
            "snippet.list" => {
                let q = params.get("q").and_then(Value::as_str);
                let store = self.lock_store()?;
                let list = store.search_snippets(q)?;
                Ok(serde_json::to_value(list).map_err(internal_err)?)
            }
            "snippet.get" => {
                let id = req_str(&params, "id")?;
                let snippet = {
                    let store = self.lock_store()?;
                    store
                        .get_snippet(id)?
                        .ok_or_else(|| CrateRunError::NotFound(format!("snippet {id} tidak ada")))?
                };
                let body = read_file_bounded(
                    Path::new(&snippet.repo_path),
                    &snippet.file_path,
                    MAX_READ_BYTES,
                )
                .ok()
                .and_then(|r| r.content)
                .unwrap_or_default();
                Ok(json!({ "snippet": snippet, "body": body }))
            }
            "snippet.create" => {
                let name = req_str(&params, "name")?;
                let language = req_str(&params, "language")?;
                let body = req_str(&params, "body")?;
                let id = new_id();
                let now = now_utc();
                let repo_path = self.paths.repos_dir.join("snippets");
                std::fs::create_dir_all(&repo_path).map_err(internal_err)?;
                let file_path = format!("{id}.{language}");
                std::fs::write(repo_path.join(&file_path), body).map_err(internal_err)?;
                let snippet = Snippet {
                    id: id.clone(),
                    name: name.to_string(),
                    description: params
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    language: language.to_string(),
                    repo_path: repo_path.to_string_lossy().to_string(),
                    file_path,
                    current_commit: None,
                    trust_level: TrustLevel::Untrusted,
                    created_at: now.clone(),
                    updated_at: now,
                };
                let store = self.lock_store()?;
                store.insert_snippet(&snippet, body)?;
                Ok(json!({ "id": id }))
            }
            "secret.set" => {
                let pid = req_str(&params, "project_id")?;
                let name = req_str(&params, "name")?;
                let value = req_str(&params, "value")?;
                validate_secret_name(name)?;
                let acct = keychain_account(pid, name);
                self.keychain.set(&acct, value)?;
                let store = self.lock_store()?;
                store.register_secret_ref(pid, name, &acct)?;
                Ok(json!({ "ok": true }))
            }
            "secret.list" => {
                let pid = req_str(&params, "project_id")?;
                let store = self.lock_store()?;
                let names = store.list_secret_names(pid)?;
                Ok(json!({ "names": names }))
            }
            "doctor.run" => {
                let checks = run_doctor();
                Ok(json!({ "checks": checks }))
            }
            "settings.get" => {
                let key = req_str(&params, "key")?;
                let store = self.lock_store()?;
                let val = store.get_setting(key)?;
                Ok(json!({ "key": key, "value_json": val }))
            }
            "settings.set" => {
                let key = req_str(&params, "key")?;
                let value = params
                    .get("value")
                    .ok_or_else(|| CrateRunError::Validation("parameter value wajib ada".into()))?;
                let json_str = serde_json::to_string(value).map_err(internal_err)?;
                let store = self.lock_store()?;
                store.set_setting(key, &json_str)?;
                Ok(json!({ "ok": true }))
            }
            "ai.config.get" => {
                const AI_KEY_ACCT: &str = "craterun/ai/api_key";
                let raw = {
                    let store = self.lock_store()?;
                    store.get_setting("ai.config")?
                };
                let parsed: Value = raw
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or_else(|| json!({}));
                let protocol = match opt_str(&parsed, "protocol") {
                    "" => "openai_compatible",
                    other => other,
                };
                let base_url = opt_str(&parsed, "base_url");
                let model = opt_str(&parsed, "model");
                let has_api_key = self.keychain.get_for_injection(AI_KEY_ACCT)?.is_some();
                Ok(json!({
                    "protocol": protocol,
                    "base_url": base_url,
                    "model": model,
                    "has_api_key": has_api_key,
                }))
            }
            "ai.config.set" => {
                const AI_KEY_ACCT: &str = "craterun/ai/api_key";
                let protocol = match opt_str(&params, "protocol") {
                    "" => "openai_compatible",
                    other => other,
                };
                if !matches!(protocol, "openai_compatible" | "anthropic_compatible") {
                    return Err(CrateRunError::Validation(
                        "protokol AI harus openai_compatible atau anthropic_compatible".into(),
                    ));
                }
                let base_url = opt_str(&params, "base_url").trim();
                let model = opt_str(&params, "model").trim();
                let warning = validate_ai_base_url(base_url)?;
                let clear_key = params
                    .get("clear_api_key")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if clear_key {
                    self.keychain.delete(AI_KEY_ACCT)?;
                } else {
                    let trimmed_key = opt_str(&params, "api_key").trim();
                    if !trimmed_key.is_empty() {
                        self.keychain.set(AI_KEY_ACCT, trimmed_key)?;
                    }
                }
                let cfg_json = serde_json::to_string(&json!({
                    "protocol": protocol,
                    "base_url": base_url,
                    "model": model,
                }))
                .map_err(internal_err)?;
                {
                    let store = self.lock_store()?;
                    store.set_setting("ai.config", &cfg_json)?;
                }
                let has_api_key = self.keychain.get_for_injection(AI_KEY_ACCT)?.is_some();
                Ok(json!({
                    "ok": true,
                    "has_api_key": has_api_key,
                    "warning": warning,
                }))
            }
            "os.openInEditor" => {
                let pid = req_str(&params, "project_id")?;
                let path = req_str(&params, "path")?;
                let explicit_editor = params
                    .get("editor")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let saved_editor = if explicit_editor.is_none() {
                    self.lock_store()?
                        .get_setting("ui.external_editor")?
                        .map(|raw| raw.trim().trim_matches('"').trim().to_string())
                        .filter(|s| !s.is_empty())
                } else {
                    None
                };
                let editor = explicit_editor
                    .or(saved_editor)
                    .unwrap_or_else(|| "auto".into());
                let root = self.project_root(pid)?;
                let opened = craterun_os::open_in_editor(&editor, &root, path)?;
                Ok(json!({ "ok": true, "editor": opened }))
            }
            "update.check" => {
                let store = self.lock_store()?;
                let enabled = store
                    .get_setting("update_check_enabled")?
                    .is_some_and(|v| v == "true");
                let res = check_for_updates(enabled, env!("CARGO_PKG_VERSION"))?;
                Ok(serde_json::to_value(res).map_err(internal_err)?)
            }
            other => Err(CrateRunError::NotFound(format!(
                "metode IPC tidak dikenal: {other}"
            ))),
        }
    }

    fn handle_import(&self, params: Value) -> Result<Value, CrateRunError> {
        let raw_source = params
            .pointer("/source/url")
            .or_else(|| params.pointer("/source/path"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                CrateRunError::Validation("source.url atau source.path wajib diisi".into())
            })?;
        let norm = normalize_repo_input(raw_source)
            .map_err(|e| CrateRunError::Validation(format!("{}: {}", e.code, e.message)))?;

        let id = new_id();
        let (name, root_path, origin_url, source_kind) = match norm {
            NormalizedRepo::LocalPath { path, .. } => {
                let pb = PathBuf::from(&path);
                let canon = pb
                    .canonicalize()
                    .map_err(|e| CrateRunError::NotFound(format!("folder lokal tidak ada: {e}")))?;
                let derived = canon
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("proyek")
                    .to_string();
                (
                    params
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&derived)
                        .to_string(),
                    canon,
                    None,
                    SourceKind::LocalFolder,
                )
            }
            NormalizedRepo::Remote {
                path,
                clone_url,
                ref_name,
                ..
            } => {
                let derived = path.rsplit('/').next().unwrap_or("repo").to_string();
                let proj_name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&derived)
                    .to_string();
                let dest = self.paths.repos_dir.join(format!("{proj_name}-{id}"));
                self.git
                    .clone_untrusted(&clone_url, &dest, ref_name.as_deref())?;
                (proj_name, dest, Some(clone_url), SourceKind::GitUrl)
            }
        };

        let detected = detect_project(&root_path)?;
        let det_json = serde_json::to_string(&detected).ok();
        let store = self.lock_store()?;
        let project = store.insert_project(
            &id,
            &name,
            &root_path.to_string_lossy(),
            origin_url.as_deref(),
            source_kind,
            det_json.as_deref(),
        )?;
        let _ = capture_script_digests(&store, &project.id, &root_path);
        Ok(json!({
            "project_id": project.id,
            "trust_level": project.trust_level,
            "detected_runtime": detected,
        }))
    }

    fn handle_run_preview(&self, params: Value) -> Result<Value, CrateRunError> {
        let pid = req_str(&params, "project_id")?;
        let mode = params
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("sandbox");
        let (project, root) = {
            let store = self.lock_store()?;
            let p = store
                .get_project(pid)?
                .ok_or_else(|| CrateRunError::NotFound("proyek tidak ditemukan".into()))?;
            let r = PathBuf::from(&p.root_path);
            (p, r)
        };
        let cfg = load_or_detect_config(&root)?;
        let is_container = mode == "sandbox";
        let use_python_venv = is_container || craterun_os::python_supports_venv();
        let windows_host_venv = cfg!(windows) && !is_container;
        let plan = plan_preflight_steps(&root, &cfg, use_python_venv, windows_host_venv);
        let to_preview_step = |step: PreflightStep| PreviewStep {
            phase: step.phase,
            command: step.command,
            note: step.note,
        };
        let preview = self.runner.create_preview_with_steps(
            &project.id,
            project.trust_level,
            project.trust_needs_reconfirm,
            mode,
            &cfg,
            plan.pre_install_steps
                .into_iter()
                .map(to_preview_step)
                .collect(),
            plan.install_step.map(to_preview_step),
            plan.build_steps.into_iter().map(to_preview_step).collect(),
            plan.run_command,
        )?;
        let scan = scan_project(&root)?;
        Ok(json!({
            "preview_token": preview.preview_token,
            "steps": preview.steps,
            "isolation_level": preview.isolation_level,
            "findings": scan.findings,
            "disclaimer": scan.disclaimer,
        }))
    }

    async fn handle_run_start(&self, params: Value) -> Result<Value, CrateRunError> {
        let pid = req_str(&params, "project_id")?;
        let mode = req_str(&params, "mode")?;
        let preview_token = req_str(&params, "preview_token")?;
        let (project, root) = {
            let store = self.lock_store()?;
            let p = store
                .get_project(pid)?
                .ok_or_else(|| CrateRunError::NotFound("proyek tidak ditemukan".into()))?;
            let r = PathBuf::from(&p.root_path);
            (p, r)
        };
        let cfg = load_or_detect_config(&root)?;
        let run = self
            .runner
            .start_run(
                &self.store,
                &self.keychain,
                &self.paths.logs_dir,
                &self.paths.cache_dir,
                &project.id,
                &root,
                project.trust_level,
                project.trust_needs_reconfirm,
                mode,
                preview_token,
                &cfg,
            )
            .await?;
        Ok(json!({
            "run_id": run.id,
            "status": run.status,
            "exit_code": run.exit_code,
        }))
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, Store>, CrateRunError> {
        self.store
            .lock()
            .map_err(|_| CrateRunError::Internal("lock database rusak".into()))
    }

    fn project_root(&self, pid: &str) -> Result<PathBuf, CrateRunError> {
        let store = self.lock_store()?;
        let project = store
            .get_project(pid)?
            .ok_or_else(|| CrateRunError::NotFound(format!("proyek {pid} tidak ditemukan")))?;
        Ok(PathBuf::from(project.root_path))
    }
}

fn load_or_detect_config(root: &Path) -> Result<craterun_core::RunConfig, CrateRunError> {
    let toml_path = root.join(".craterun.toml");
    let cfg = if toml_path.is_file() {
        let raw = std::fs::read_to_string(&toml_path).map_err(internal_err)?;
        parse_and_validate_craterun_toml(&raw).map_err(|errs| {
            CrateRunError::Validation(serde_json::to_string(&errs).unwrap_or_default())
        })?
    } else {
        let det = detect_project(root)?;
        det.proposed_config.ok_or_else(|| {
            CrateRunError::Validation(
                "runtime tidak terdeteksi dan .craterun.toml belum ada; tambahkan .craterun.toml"
                    .into(),
            )
        })?
    };
    Ok(apply_project_preflight(root, cfg))
}

fn opt_str<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(Value::as_str).unwrap_or("")
}

fn req_str<'a>(params: &'a Value, key: &str) -> Result<&'a str, CrateRunError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| CrateRunError::Validation(format!("parameter '{key}' wajib berupa string")))
}

fn validate_ai_base_url(base_url: &str) -> Result<Option<String>, CrateRunError> {
    if base_url.is_empty() {
        return Ok(None);
    }
    let lower = base_url.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Ok(None);
    }
    if let Some(rest) = lower.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or("");
        let host_only = host.split(':').next().unwrap_or(host);
        if host_only == "localhost" || host_only == "127.0.0.1" {
            return Ok(None);
        }
        return Ok(Some(
            "Peringatan: endpoint http:// ke alamat non-localhost tidak terenkripsi.".into(),
        ));
    }
    Err(CrateRunError::Validation(
        "URL endpoint AI harus diawali https:// atau http://".into(),
    ))
}

fn internal_err<E: std::fmt::Display>(e: E) -> CrateRunError {
    CrateRunError::Internal(e.to_string())
}

#[cfg(unix)]
pub async fn serve_ipc(state: Arc<DaemonState>) -> Result<(), CrateRunError> {
    use tokio::net::UnixListener;

    if state.paths.socket_path.exists() {
        let _ = std::fs::remove_file(&state.paths.socket_path);
    }
    let listener = UnixListener::bind(&state.paths.socket_path).map_err(|e| {
        CrateRunError::Internal(format!(
            "gagal bind socket {}: {e}",
            state.paths.socket_path.display()
        ))
    })?;
    craterun_os::set_file_owner_only(&state.paths.socket_path)?;
    tracing::info!(socket = %state.paths.socket_path.display(), "craterund mendengarkan IPC");

    loop {
        tokio::select! {
            _ = state.shutdown.notified() => {
                break;
            }
            accepted = listener.accept() => {
                let (stream, _) = match accepted {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!(error = %e, "gagal menerima koneksi IPC");
                        continue;
                    }
                };
                // Verifikasi peer credentials (hanya UID pengguna yang sama, S-15).
                if let Ok(cred) = stream.peer_cred() {
                    let my_uid = current_unix_uid(&state.paths.ui_token_path);
                    if let Some(expected) = my_uid {
                        if cred.uid() != expected {
                            tracing::warn!(peer_uid = cred.uid(), expected, "menolak koneksi dari UID berbeda");
                            continue;
                        }
                    }
                }
                let st = Arc::clone(&state);
                tokio::spawn(async move {
                    let _ = handle_connection(st, stream).await;
                });
            }
        }
    }
    state.runner.stop_all();
    let _ = std::fs::remove_file(&state.paths.socket_path);
    Ok(())
}

#[cfg(unix)]
fn current_unix_uid(token_path: &Path) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(token_path).ok().map(|m| m.uid())
}

#[cfg(windows)]
pub async fn serve_ipc(state: Arc<DaemonState>) -> Result<(), CrateRunError> {
    let mut server = craterun_os::create_owner_only_named_pipe(&state.paths.socket_path, true)?;
    tracing::info!(
        pipe = %state.paths.socket_path.display(),
        "craterund mendengarkan named pipe IPC"
    );

    loop {
        tokio::select! {
            _ = state.shutdown.notified() => {
                break;
            }
            connected = server.connect() => {
                if let Err(e) = connected {
                    tracing::warn!(error = %e, "gagal menerima koneksi named pipe IPC");
                    continue;
                }
                let client_stream = server;
                server = craterun_os::create_owner_only_named_pipe(
                    &state.paths.socket_path,
                    false,
                )?;
                let st = Arc::clone(&state);
                tokio::spawn(async move {
                    let _ = handle_connection(st, client_stream).await;
                });
            }
        }
    }
    state.runner.stop_all();
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub async fn serve_ipc(_state: Arc<DaemonState>) -> Result<(), CrateRunError> {
    Err(CrateRunError::UnsupportedOnOs(
        "server IPC lokal tidak didukung pada OS ini".into(),
    ))
}

/// Alias kompatibilitas; gunakan `serve_ipc` untuk server lintas OS (Unix socket / Windows named pipe).
pub async fn serve_unix_socket(state: Arc<DaemonState>) -> Result<(), CrateRunError> {
    serve_ipc(state).await
}

#[cfg(any(unix, windows))]
async fn handle_connection<S>(state: Arc<DaemonState>, stream: S) -> Result<(), CrateRunError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);

    // Handshake wajib dalam 5 detik (S-15).
    let first_line = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_ndjson_line(&mut reader))
        .await
        .map_err(|_| CrateRunError::Validation("timeout handshake 5 detik".into()))??
        .ok_or_else(|| CrateRunError::Validation("koneksi ditutup sebelum handshake".into()))?;

    let hs_req: RpcRequest = serde_json::from_str(&first_line)
        .map_err(|e| CrateRunError::Validation(format!("JSON handshake tidak valid: {e}")))?;
    let hs_id = hs_req.id.clone().unwrap_or(Value::Null);
    if hs_req.method != "daemon.handshake" {
        let resp = RpcResponse::err(
            hs_id,
            &CrateRunError::Validation("metode pertama wajib daemon.handshake".into()),
        );
        let _ = write_half.write_all(&encode_ndjson(&resp)?).await;
        let _ = write_half.flush().await;
        return Ok(());
    }

    let version = hs_req
        .params
        .get("protocol_version")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    if version != PROTOCOL_VERSION {
        let resp = RpcResponse::err(
            hs_id,
            &CrateRunError::Validation(format!(
                "protocol_version {version} tidak cocok (diharapkan {PROTOCOL_VERSION})"
            )),
        );
        let _ = write_half.write_all(&encode_ndjson(&resp)?).await;
        let _ = write_half.flush().await;
        return Ok(());
    }

    let client_kind: ClientKind = hs_req
        .params
        .get("client_kind")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .ok_or_else(|| CrateRunError::Validation("client_kind wajib ui atau cli".into()))?;

    if client_kind == ClientKind::Ui {
        let provided = hs_req
            .params
            .get("ui_token")
            .and_then(Value::as_str)
            .unwrap_or("");
        if provided != state.ui_token {
            let resp = RpcResponse::err(
                hs_id,
                &CrateRunError::UiConfirmationRequired("ui_token tidak valid".into()),
            );
            let _ = write_half.write_all(&encode_ndjson(&resp)?).await;
            let _ = write_half.flush().await;
            return Ok(());
        }
    }

    let hs_resp = RpcResponse::ok(
        hs_id,
        json!({
            "server_version": env!("CARGO_PKG_VERSION"),
            "session_id": new_id(),
            "capabilities": ["run", "logs", "fs.read", "trust", "doctor"],
        }),
    );
    write_half
        .write_all(&encode_ndjson(&hs_resp)?)
        .await
        .map_err(internal_err)?;
    write_half.flush().await.map_err(internal_err)?;

    while let Some(line) = read_ndjson_line(&mut reader).await? {
        let req: RpcRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                let resp = RpcResponse::err(
                    Value::Null,
                    &CrateRunError::Validation(format!("JSON-RPC rusak: {e}")),
                );
                let _ = write_half.write_all(&encode_ndjson(&resp)?).await;
                let _ = write_half.flush().await;
                continue;
            }
        };
        let req_id = req.id.clone().unwrap_or(Value::Null);
        let resp = match state.dispatch(client_kind, &req.method, req.params).await {
            Ok(result) => RpcResponse::ok(req_id, result),
            Err(err) => RpcResponse::err(req_id, &err),
        };
        write_half
            .write_all(&encode_ndjson(&resp)?)
            .await
            .map_err(internal_err)?;
        write_half.flush().await.map_err(internal_err)?;
    }
    Ok(())
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use craterun_core::error_codes;
    use craterun_ipc::call_ipc;

    #[tokio::test]
    async fn end_to_end_ipc_enforces_cli_vs_ui_trust_and_runs_trusted_project() {
        let tmp_root = if cfg!(target_os = "macos") {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let base = tmp_root.join(format!("cr-e2e-{}", new_id()));
        let sample_proj = base.join("sample-py");
        std::fs::create_dir_all(&sample_proj).unwrap();
        std::fs::write(
            sample_proj.join("main.py"),
            "print('halo dari craterund')\n",
        )
        .unwrap();
        let mut py_cmd = craterun_os::detect_python_argv();
        py_cmd.push("main.py".to_string());
        let cmd_json = serde_json::to_string(&py_cmd).unwrap();
        std::fs::write(
            sample_proj.join(".craterun.toml"),
            format!(
                "[runtime]\nname = \"python\"\nversion = \"3.12\"\n\n[run]\ncommand = {cmd_json}\n"
            ),
        )
        .unwrap();

        let paths = AppPaths::from_root(base.join("data"), true);
        let state = DaemonState::initialize(paths.clone()).unwrap();
        let server_state = Arc::clone(&state);
        let handle = tokio::spawn(async move {
            let _ = serve_ipc(server_state).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;

        // 1. Impor proyek lokal -> otomatis untrusted.
        let imp = call_ipc(
            &paths.socket_path,
            ClientKind::Cli,
            None,
            "project.import",
            json!({ "source": { "path": sample_proj.to_string_lossy() } }),
        )
        .await
        .unwrap();
        let pid = imp.result.unwrap()["project_id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. CLI mengajukan trust.request (boleh), lalu mencoba trust.confirm -> DITOLAK -32006.
        let req = call_ipc(
            &paths.socket_path,
            ClientKind::Cli,
            None,
            "trust.request",
            json!({ "project_id": pid, "to_level": "trusted" }),
        )
        .await
        .unwrap();
        let req_id = req.result.unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_string();

        let cli_confirm = call_ipc(
            &paths.socket_path,
            ClientKind::Cli,
            None,
            "trust.confirm",
            json!({ "request_id": req_id, "decision": "allow" }),
        )
        .await
        .unwrap();
        assert_eq!(
            cli_confirm.error.unwrap().code,
            error_codes::UI_CONFIRMATION_REQUIRED
        );

        // 3. UI tanpa token valid -> ditolak.
        assert!(call_ipc(
            &paths.socket_path,
            ClientKind::Ui,
            Some("token-palsu"),
            "trust.confirm",
            json!({ "request_id": req_id, "decision": "allow" }),
        )
        .await
        .is_err());

        // 4. UI dengan ui.token sah -> trust.confirm berhasil!
        let ui_confirm = call_ipc(
            &paths.socket_path,
            ClientKind::Ui,
            Some(&state.ui_token),
            "trust.confirm",
            json!({ "request_id": req_id, "decision": "allow" }),
        )
        .await
        .unwrap();
        assert_eq!(ui_confirm.result.unwrap()["trust_level"], "trusted");

        // 5. Preview -> Start -> Read logs.
        let pv = call_ipc(
            &paths.socket_path,
            ClientKind::Ui,
            Some(&state.ui_token),
            "run.preview",
            json!({ "project_id": pid, "mode": "host" }),
        )
        .await
        .unwrap();
        let pv_token = pv.result.unwrap()["preview_token"]
            .as_str()
            .unwrap()
            .to_string();

        let started = call_ipc(
            &paths.socket_path,
            ClientKind::Ui,
            Some(&state.ui_token),
            "run.start",
            json!({ "project_id": pid, "mode": "host", "preview_token": pv_token }),
        )
        .await
        .unwrap();
        let run_res = started.result.unwrap();
        assert_eq!(run_res["exit_code"], 0);
        let run_id = run_res["run_id"].as_str().unwrap().to_string();

        let logs = call_ipc(
            &paths.socket_path,
            ClientKind::Cli,
            None,
            "logs.read",
            json!({ "run_id": run_id, "from_seq": 1 }),
        )
        .await
        .unwrap();
        let lines = logs.result.unwrap()["lines"].as_array().unwrap().clone();
        assert!(lines
            .iter()
            .any(|l| l["text"].as_str().unwrap().contains("halo dari craterund")));

        // 6. Shutdown lewat UI.
        let _ = call_ipc(
            &paths.socket_path,
            ClientKind::Ui,
            Some(&state.ui_token),
            "daemon.shutdown",
            json!({}),
        )
        .await
        .unwrap();
        let _ = handle.await;
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn node_preflight_injects_npm_install_when_dirs_missing() {
        let tmp = std::env::temp_dir().join(format!("cr-node-pre-{}", new_id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(
            tmp.join(".craterun.toml"),
            "[runtime]\nname = \"node\"\n\n[run]\ncommand = [\"npm\", \"run\", \"dev\"]\n",
        )
        .unwrap();

        let cfg = load_or_detect_config(&tmp).unwrap();
        assert_eq!(cfg.run.install, Some(vec!["npm".into(), "install".into()]));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn preflight_handles_rust_go_and_python_requirements() {
        let tmp_rust = std::env::temp_dir().join(format!("cr-rust-pre-{}", new_id()));
        std::fs::create_dir_all(tmp_rust.join("src")).unwrap();
        std::fs::write(
            tmp_rust.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            tmp_rust.join(".craterun.toml"),
            "[runtime]\nname = \"rust\"\n\n[run]\ncommand = [\"cargo\", \"run\", \"--release\"]\n",
        )
        .unwrap();
        let rust_cfg = load_or_detect_config(&tmp_rust).unwrap();
        assert_eq!(
            rust_cfg.run.install,
            Some(vec!["cargo".into(), "build".into(), "--release".into()])
        );
        let _ = std::fs::remove_dir_all(&tmp_rust);

        let tmp_go = std::env::temp_dir().join(format!("cr-go-pre-{}", new_id()));
        std::fs::create_dir_all(&tmp_go).unwrap();
        std::fs::write(
            tmp_go.join("go.mod"),
            "module example.com/demo\n\ngo 1.22\n",
        )
        .unwrap();
        std::fs::write(tmp_go.join("main.go"), "package main\nfunc main() {}\n").unwrap();
        let go_cfg = load_or_detect_config(&tmp_go).unwrap();
        assert_eq!(
            go_cfg.run.install,
            Some(vec!["go".into(), "mod".into(), "download".into()])
        );
        assert_eq!(
            go_cfg.run.command,
            vec!["go".to_string(), "run".to_string(), ".".to_string()]
        );
        let _ = std::fs::remove_dir_all(&tmp_go);

        let tmp_py = std::env::temp_dir().join(format!("cr-py-pre-{}", new_id()));
        std::fs::create_dir_all(&tmp_py).unwrap();
        std::fs::write(tmp_py.join("requirements.txt"), "requests==2.32.0\n").unwrap();
        std::fs::write(tmp_py.join("app.py"), "print('hi')\n").unwrap();
        let py_cfg = load_or_detect_config(&tmp_py).unwrap();
        assert_eq!(
            py_cfg.run.install,
            Some(vec![
                "python".into(),
                "-m".into(),
                "pip".into(),
                "install".into(),
                "-r".into(),
                "requirements.txt".into()
            ])
        );
        assert_eq!(
            py_cfg.run.command,
            vec!["python".to_string(), "app.py".to_string()]
        );
        let _ = std::fs::remove_dir_all(&tmp_py);
    }

    #[tokio::test]
    async fn auto_detected_python_project_runs_without_craterun_toml() {
        let base = std::env::temp_dir().join(format!("cr-py-auto-{}", new_id()));
        let proj_dir = base.join("py-app");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::write(proj_dir.join("app.py"), "print('auto-py-ok')\n").unwrap();

        let paths = AppPaths::from_root(base.join("data"), true);
        let state = DaemonState::initialize(paths).unwrap();
        let imp = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": proj_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pid = imp["project_id"].as_str().unwrap().to_string();
        let req = state
            .dispatch(
                ClientKind::Ui,
                "trust.request",
                json!({ "project_id": pid, "to_level": "trusted" }),
            )
            .await
            .unwrap();
        let req_id = req["request_id"].as_str().unwrap().to_string();
        state
            .dispatch(
                ClientKind::Ui,
                "trust.confirm",
                json!({ "request_id": req_id, "decision": "allow" }),
            )
            .await
            .unwrap();

        let pv = state
            .dispatch(
                ClientKind::Ui,
                "run.preview",
                json!({ "project_id": pid, "mode": "host" }),
            )
            .await
            .unwrap();
        let pv_token = pv["preview_token"].as_str().unwrap().to_string();
        let run = state
            .dispatch(
                ClientKind::Ui,
                "run.start",
                json!({ "project_id": pid, "mode": "host", "preview_token": pv_token }),
            )
            .await
            .unwrap();
        assert_eq!(run["exit_code"], 0);
        let run_id = run["run_id"].as_str().unwrap().to_string();
        let logs = state
            .dispatch(
                ClientKind::Ui,
                "logs.read",
                json!({ "run_id": run_id, "from_seq": 1 }),
            )
            .await
            .unwrap();
        assert!(logs["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"].as_str().unwrap_or("").contains("auto-py-ok")));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn run_preview_plans_preflight_steps_for_node_rust_go_and_python() {
        let base = std::env::temp_dir().join(format!("cr-preview-all-{}", new_id()));
        let paths = AppPaths::from_root(base.join("data"), true);
        let state = DaemonState::initialize(paths).unwrap();

        // Node with build script and missing node_modules + dist -> install, build, run
        let node_dir = base.join("node-dist");
        std::fs::create_dir_all(&node_dir).unwrap();
        std::fs::write(
            node_dir.join("package.json"),
            r#"{"scripts":{"build":"tsc","start":"node dist/index.js"}}"#,
        )
        .unwrap();
        let imp_node = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": node_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pv_node = state
            .dispatch(
                ClientKind::Ui,
                "run.preview",
                json!({ "project_id": imp_node["project_id"], "mode": "sandbox" }),
            )
            .await
            .unwrap();
        let node_steps = pv_node["steps"].as_array().unwrap();
        assert_eq!(node_steps.len(), 3);
        assert_eq!(node_steps[0]["phase"], "install");
        assert_eq!(node_steps[1]["phase"], "build");
        assert_eq!(node_steps[1]["command"], json!(["npm", "run", "build"]));
        assert_eq!(node_steps[2]["phase"], "run");
        assert_eq!(node_steps[2]["command"], json!(["npm", "start"]));

        // Rust missing target/release -> build --release, run --release
        let rust_dir = base.join("rust-app");
        std::fs::create_dir_all(rust_dir.join("src")).unwrap();
        std::fs::write(
            rust_dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(rust_dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        let imp_rust = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": rust_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pv_rust = state
            .dispatch(
                ClientKind::Ui,
                "run.preview",
                json!({ "project_id": imp_rust["project_id"], "mode": "sandbox" }),
            )
            .await
            .unwrap();
        let rust_steps = pv_rust["steps"].as_array().unwrap();
        assert_eq!(rust_steps.len(), 2);
        assert_eq!(rust_steps[0]["phase"], "build");
        assert_eq!(
            rust_steps[0]["command"],
            json!(["cargo", "build", "--release"])
        );
        assert_eq!(
            rust_steps[1]["command"],
            json!(["cargo", "run", "--release"])
        );

        // Go missing vendor/bin/go.sum with cmd/api -> go mod tidy, go run ./cmd/api
        let go_dir = base.join("go-app");
        std::fs::create_dir_all(go_dir.join("cmd/api")).unwrap();
        std::fs::write(
            go_dir.join("go.mod"),
            "module example.com/api\n\ngo 1.22\n\nrequire github.com/pkg/errors v0.9.1\n",
        )
        .unwrap();
        std::fs::write(
            go_dir.join("cmd/api/main.go"),
            "package main\nfunc main() {}\n",
        )
        .unwrap();
        let imp_go = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": go_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pv_go = state
            .dispatch(
                ClientKind::Ui,
                "run.preview",
                json!({ "project_id": imp_go["project_id"], "mode": "sandbox" }),
            )
            .await
            .unwrap();
        let go_steps = pv_go["steps"].as_array().unwrap();
        assert_eq!(go_steps.len(), 2);
        assert_eq!(go_steps[0]["command"], json!(["go", "mod", "tidy"]));
        assert_eq!(go_steps[1]["command"], json!(["go", "run", "./cmd/api"]));

        // Python with requirements.txt and app.py -> venv, pip install --only-binary=:all:, run app.py
        let py_dir = base.join("py-reqs");
        std::fs::create_dir_all(&py_dir).unwrap();
        std::fs::write(py_dir.join("requirements.txt"), "# offline test\n").unwrap();
        std::fs::write(py_dir.join("app.py"), "print('ok')\n").unwrap();
        let imp_py = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": py_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pv_py = state
            .dispatch(
                ClientKind::Ui,
                "run.preview",
                json!({ "project_id": imp_py["project_id"], "mode": "sandbox" }),
            )
            .await
            .unwrap();
        let py_steps = pv_py["steps"].as_array().unwrap();
        assert_eq!(py_steps.len(), 3);
        assert_eq!(
            py_steps[0]["command"],
            json!(["python", "-m", "venv", ".venv"])
        );
        assert_eq!(
            py_steps[1]["command"],
            json!([
                ".venv/bin/python",
                "-m",
                "pip",
                "install",
                "-r",
                "requirements.txt",
                "--only-binary=:all:"
            ])
        );
        assert_eq!(
            py_steps[2]["command"],
            json!([".venv/bin/python", "app.py"])
        );
        assert!(pv_py["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["rule_id"] == "python-project-structure"));

        // Execute the Python requirements.txt project end-to-end when host supports ensurepip/venv.
        if craterun_os::python_supports_venv() {
            let pid = imp_py["project_id"].as_str().unwrap().to_string();
            let req = state
                .dispatch(
                    ClientKind::Ui,
                    "trust.request",
                    json!({ "project_id": pid, "to_level": "trusted" }),
                )
                .await
                .unwrap();
            let req_id = req["request_id"].as_str().unwrap().to_string();
            state
                .dispatch(
                    ClientKind::Ui,
                    "trust.confirm",
                    json!({ "request_id": req_id, "decision": "allow" }),
                )
                .await
                .unwrap();
            let host_pv = state
                .dispatch(
                    ClientKind::Ui,
                    "run.preview",
                    json!({ "project_id": pid, "mode": "host" }),
                )
                .await
                .unwrap();
            let tok = host_pv["preview_token"].as_str().unwrap().to_string();
            let started = state
                .dispatch(
                    ClientKind::Ui,
                    "run.start",
                    json!({ "project_id": pid, "mode": "host", "preview_token": tok }),
                )
                .await
                .unwrap();
            assert_eq!(started["exit_code"], 0);
            assert!(py_dir.join(".venv").is_dir());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn open_in_editor_uses_saved_setting_and_rejects_shell() {
        let base = std::env::temp_dir().join(format!("cr-ed-rpc-{}", new_id()));
        let proj_dir = base.join("sample");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::write(proj_dir.join("index.js"), "console.log('hi');\n").unwrap();

        let paths = AppPaths::from_root(base.join("data"), true);
        let state = DaemonState::initialize(paths).unwrap();
        let imp = state
            .dispatch(
                ClientKind::Ui,
                "project.import",
                json!({ "source": { "path": proj_dir.to_string_lossy() } }),
            )
            .await
            .unwrap();
        let pid = imp["project_id"].as_str().unwrap().to_string();

        state
            .dispatch(
                ClientKind::Ui,
                "settings.set",
                json!({ "key": "ui.external_editor", "value": "cmd.exe" }),
            )
            .await
            .unwrap();

        let err = state
            .dispatch(
                ClientKind::Ui,
                "os.openInEditor",
                json!({ "project_id": pid, "path": "index.js" }),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CrateRunError::Validation(_)));
        let _ = std::fs::remove_dir_all(&base);
    }
}
