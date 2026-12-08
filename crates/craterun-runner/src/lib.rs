#![forbid(unsafe_code)]

pub mod ansi;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craterun_core::{
    new_id, now_utc, CrateRunError, IsolationLevel, LogLine, LogStream, RunConfig, RunPhase,
    RunRecord, RunStatus, SandboxProfile, TrustLevel,
};
use craterun_env::{MiseManager, RuntimeEnvManager};
use craterun_sandbox::{
    default_image_for_runtime, harden_untrusted_install_argv, ContainerEngine, ContainerRunSpec,
    SystemContainerEngine,
};
use craterun_secrets::{KeychainBackend, SecretMasker};
use craterun_store::Store;
use craterun_trust::assert_run_allowed;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

pub const PREVIEW_TOKEN_TTL: Duration = Duration::from_secs(600);

/// Validasi transisi mesin status Run (docs/05-state-machines.md).
pub fn validate_run_transition(from: RunStatus, to: RunStatus) -> bool {
    matches!(
        (from, to),
        (RunStatus::Created, RunStatus::Preflight)
            | (RunStatus::Preflight, RunStatus::AwaitingDecision)
            | (RunStatus::Preflight, RunStatus::Preparing)
            | (RunStatus::Preflight, RunStatus::Failed)
            | (RunStatus::AwaitingDecision, RunStatus::Preparing)
            | (RunStatus::AwaitingDecision, RunStatus::Canceled)
            | (RunStatus::Preparing, RunStatus::Installing)
            | (RunStatus::Preparing, RunStatus::Starting)
            | (RunStatus::Preparing, RunStatus::Failed)
            | (RunStatus::Preparing, RunStatus::Canceled)
            | (RunStatus::Installing, RunStatus::Starting)
            | (RunStatus::Installing, RunStatus::Failed)
            | (RunStatus::Installing, RunStatus::Canceled)
            | (RunStatus::Starting, RunStatus::Running)
            | (RunStatus::Starting, RunStatus::Failed)
            | (RunStatus::Running, RunStatus::Stopping)
            | (RunStatus::Running, RunStatus::Exited)
            | (RunStatus::Running, RunStatus::Failed)
            | (RunStatus::Stopping, RunStatus::Exited)
            | (RunStatus::Stopping, RunStatus::Failed)
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewStep {
    pub phase: RunPhase,
    pub command: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunPreview {
    pub preview_token: String,
    pub project_id: String,
    pub mode: String,
    pub isolation_level: IsolationLevel,
    pub steps: Vec<PreviewStep>,
}

#[derive(Debug, Clone)]
struct IssuedPreview {
    project_id: String,
    isolation_level: IsolationLevel,
    steps: Vec<PreviewStep>,
    issued_at: Instant,
}

#[derive(Default)]
pub struct RunnerState {
    previews: Mutex<BTreeMap<String, IssuedPreview>>,
    active_pids: Mutex<BTreeMap<String, u32>>,
    active_jobs: Mutex<BTreeMap<String, Arc<craterun_os::ProcessTreeGuard>>>,
}

impl RunnerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Membuat pratinjau perintah tanpa menjalankan proses atau kontainer apa pun (FR-25).
    pub fn create_preview(
        &self,
        project_id: &str,
        trust_level: TrustLevel,
        needs_reconfirm: bool,
        requested_mode: &str,
        config: &RunConfig,
    ) -> Result<RunPreview, CrateRunError> {
        let install_step = config.run.install.as_ref().map(|cmd| PreviewStep {
            phase: RunPhase::Install,
            command: cmd.clone(),
            note: None,
        });
        self.create_preview_with_steps(
            project_id,
            trust_level,
            needs_reconfirm,
            requested_mode,
            config,
            Vec::new(),
            install_step,
            Vec::new(),
            config.run.command.clone(),
        )
    }

    /// Membuat pratinjau multi-tahap (pre-install venv, install, build, run) tanpa mengeksekusi apa pun.
    #[allow(clippy::too_many_arguments)]
    pub fn create_preview_with_steps(
        &self,
        project_id: &str,
        trust_level: TrustLevel,
        needs_reconfirm: bool,
        requested_mode: &str,
        config: &RunConfig,
        pre_install_steps: Vec<PreviewStep>,
        install_step: Option<PreviewStep>,
        build_steps: Vec<PreviewStep>,
        run_command: Vec<String>,
    ) -> Result<RunPreview, CrateRunError> {
        let isolation = match requested_mode {
            "sandbox" => IsolationLevel::Container,
            "host" => IsolationLevel::HostEnv,
            other => {
                return Err(CrateRunError::Validation(format!(
                    "mode run tidak dikenal: {other} (harus sandbox atau host)"
                )))
            }
        };
        assert_run_allowed(trust_level, needs_reconfirm, isolation)?;

        let mut steps = Vec::new();
        steps.extend(pre_install_steps);
        if let Some(ins) = install_step {
            if isolation == IsolationLevel::Container {
                let rt = config
                    .runtime
                    .as_ref()
                    .map(|r| r.name)
                    .unwrap_or(craterun_core::RuntimeKind::Node);
                let (hardened, harden_note) = harden_untrusted_install_argv(rt, &ins.command);
                let note = match (ins.note, harden_note) {
                    (Some(a), Some(b)) => Some(format!("{a} {b}")),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b.to_string()),
                    (None, None) => None,
                };
                steps.push(PreviewStep {
                    phase: ins.phase,
                    command: hardened,
                    note,
                });
            } else {
                steps.push(ins);
            }
        }
        steps.extend(build_steps);
        steps.push(PreviewStep {
            phase: RunPhase::Run,
            command: run_command,
            note: None,
        });

        let token = format!("pv_{}", new_id());
        let mut guard = self
            .previews
            .lock()
            .map_err(|_| CrateRunError::Internal("lock preview rusak".into()))?;
        guard.insert(
            token.clone(),
            IssuedPreview {
                project_id: project_id.to_string(),
                isolation_level: isolation,
                steps: steps.clone(),
                issued_at: Instant::now(),
            },
        );

        Ok(RunPreview {
            preview_token: token,
            project_id: project_id.to_string(),
            mode: requested_mode.to_string(),
            isolation_level: isolation,
            steps,
        })
    }

    /// Mengonsumsi preview_token yang segar (maks 10 menit) dan memulai run (FR-06, FR-23, S-01).
    #[allow(clippy::too_many_arguments)]
    pub async fn start_run(
        &self,
        store: &Mutex<Store>,
        keychain: &dyn KeychainBackend,
        logs_dir: &Path,
        cache_dir: &Path,
        project_id: &str,
        project_root: &Path,
        trust_level: TrustLevel,
        needs_reconfirm: bool,
        mode: &str,
        preview_token: &str,
        config: &RunConfig,
    ) -> Result<RunRecord, CrateRunError> {
        let preview = {
            let mut guard = self
                .previews
                .lock()
                .map_err(|_| CrateRunError::Internal("lock preview rusak".into()))?;
            guard.remove(preview_token).ok_or_else(|| {
                CrateRunError::Validation(
                    "preview_token tidak ditemukan atau sudah terpakai; panggil run.preview dulu (FR-25)".into(),
                )
            })?
        };
        if preview.project_id != project_id || preview.issued_at.elapsed() > PREVIEW_TOKEN_TTL {
            return Err(CrateRunError::Validation(
                "preview_token kedaluwarsa atau bukan milik proyek ini".into(),
            ));
        }
        let isolation = match mode {
            "sandbox" => IsolationLevel::Container,
            "host" => IsolationLevel::HostEnv,
            _ => {
                return Err(CrateRunError::Validation(
                    "mode run harus sandbox atau host".into(),
                ))
            }
        };
        if preview.isolation_level != isolation {
            return Err(CrateRunError::Validation(
                "mode run tidak sesuai dengan preview_token".into(),
            ));
        }
        // Lapis kedua S-01 (selain trust crate dan CHECK DB).
        assert_run_allowed(trust_level, needs_reconfirm, isolation)?;

        let run_id = new_id();
        fs::create_dir_all(logs_dir).map_err(|e| CrateRunError::Internal(e.to_string()))?;
        let log_path = logs_dir.join(format!("{run_id}.log"));
        let cmd_display = config.run.command.join(" ");
        let record = RunRecord {
            id: run_id.clone(),
            project_id: Some(project_id.to_string()),
            snippet_id: None,
            status: RunStatus::Running,
            started_at: now_utc(),
            ended_at: None,
            exit_code: None,
            isolation_level: isolation,
            trust_level_at_start: trust_level,
            command: cmd_display.clone(),
            log_path: log_path.to_string_lossy().to_string(),
            sandbox_profile_id: None,
            disposable: isolation == IsolationLevel::Container,
        };
        let secret_names: Vec<String> = {
            let guard = store
                .lock()
                .map_err(|_| CrateRunError::Internal("lock database rusak".into()))?;
            guard.insert_run(&record)?;
            if trust_level == TrustLevel::Trusted && isolation == IsolationLevel::HostEnv {
                guard.list_secret_names(project_id)?
            } else {
                Vec::new()
            }
        };

        // Hanya proyek trusted yang boleh meng-inject rahasia dari keychain (S-08).
        let mut secret_env: BTreeMap<String, String> = BTreeMap::new();
        let mut secret_vals: Vec<String> = Vec::new();
        for name in secret_names {
            let acct = craterun_secrets::keychain_account(project_id, &name);
            if let Some(val) = keychain.get_for_injection(&acct)? {
                secret_vals.push(val.clone());
                secret_env.insert(name, val);
            }
        }
        let masker = Arc::new(SecretMasker::new(secret_vals));

        let mut seq = 1u64;
        append_log_line(
            &log_path,
            &LogLine {
                seq,
                stream: LogStream::App,
                ts: now_utc(),
                text: format!(
                    "[craterun] mulai ({}, isolasi: {})",
                    trust_level.as_str(),
                    isolation.as_str()
                ),
            },
        )?;
        seq += 1;

        let workdir = if config.run.workdir.is_empty() || config.run.workdir == "." {
            project_root.to_path_buf()
        } else {
            craterun_fs::resolve_under_root(project_root, &config.run.workdir, false)?
        };

        let mut last_code = 0i32;
        for step in &preview.steps {
            // Aturan tetap #1: perintah "$ ..." WAJIB tampil sebelum output (FR-23).
            append_log_line(
                &log_path,
                &LogLine {
                    seq,
                    stream: LogStream::App,
                    ts: now_utc(),
                    text: format!("$ {}", step.command.join(" ")),
                },
            )?;
            seq += 1;

            let (program, args, extra_env) = if isolation == IsolationLevel::Container {
                let engine = SystemContainerEngine;
                let rt = config
                    .runtime
                    .as_ref()
                    .map(|r| r.name)
                    .unwrap_or(craterun_core::RuntimeKind::Node);
                let ver = config.runtime.as_ref().and_then(|r| r.version.as_deref());
                let spec = ContainerRunSpec {
                    run_id: run_id.clone(),
                    workdir_host: project_root.to_path_buf(),
                    workdir_rel: config.run.workdir.clone(),
                    image: default_image_for_runtime(rt, ver),
                    command_argv: step.command.clone(),
                    env: config.env.clone(),
                    disposable: true,
                };
                let (bin, argv) = engine.build_run_argv(&SandboxProfile::default(), &spec)?;
                (bin, argv, BTreeMap::new())
            } else {
                let rt = config
                    .runtime
                    .as_ref()
                    .map(|r| r.name)
                    .unwrap_or(craterun_core::RuntimeKind::Node);
                let ver = config.runtime.as_ref().and_then(|r| r.version.as_deref());
                let plan = MiseManager.prepare_trusted_env(trust_level, rt, ver, cache_dir)?;
                let (prog, rest) = resolve_host_command(&workdir, &step.command)?;
                let mut env_all = plan.cache_env;
                env_all.extend(config.env.clone());
                env_all.extend(secret_env.clone());
                (prog, rest, env_all)
            };

            let mut cmd = Command::new(&program);
            cmd.args(&args)
                .current_dir(&workdir)
                .envs(&extra_env)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            cmd.creation_flags(craterun_os::WINDOWS_CREATE_NO_WINDOW);
            let mut child = cmd
                .spawn()
                .map_err(|e| CrateRunError::Internal(format!("gagal memulai {program}: {e}")))?;

            let _step_job_guard = if let Some(pid) = child.id() {
                if let Ok(mut guard) = self.active_pids.lock() {
                    guard.insert(run_id.clone(), pid);
                }
                match craterun_os::ProcessTreeGuard::for_pid(pid) {
                    Ok(job) => {
                        let job = Arc::new(job);
                        if let Ok(mut jobs) = self.active_jobs.lock() {
                            jobs.insert(run_id.clone(), Arc::clone(&job));
                        }
                        Some(job)
                    }
                    Err(_) => None,
                }
            } else {
                None
            };

            if let Some(stdout) = child.stdout.take() {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let clean = masker.mask(&ansi::sanitize_str(&line));
                    append_log_line(
                        &log_path,
                        &LogLine {
                            seq,
                            stream: LogStream::Stdout,
                            ts: now_utc(),
                            text: clean,
                        },
                    )?;
                    seq += 1;
                }
            }
            if let Some(stderr) = child.stderr.take() {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let clean = masker.mask(&ansi::sanitize_str(&line));
                    append_log_line(
                        &log_path,
                        &LogLine {
                            seq,
                            stream: LogStream::Stderr,
                            ts: now_utc(),
                            text: clean,
                        },
                    )?;
                    seq += 1;
                }
            }

            let status = child
                .wait()
                .await
                .map_err(|e| CrateRunError::Internal(format!("menunggu proses gagal: {e}")))?;
            last_code = status.code().unwrap_or(-1);
            if !status.success() {
                break;
            }
        }

        if let Ok(mut guard) = self.active_pids.lock() {
            guard.remove(&run_id);
        }
        if let Ok(mut jobs) = self.active_jobs.lock() {
            jobs.remove(&run_id);
        }
        let final_status = if last_code == 0 {
            RunStatus::Exited
        } else {
            RunStatus::Failed
        };
        let ended = now_utc();
        {
            let guard = store
                .lock()
                .map_err(|_| CrateRunError::Internal("lock database rusak".into()))?;
            guard.update_run_status(&run_id, final_status, Some(last_code), Some(&ended))?;
        }
        append_log_line(
            &log_path,
            &LogLine {
                seq,
                stream: LogStream::App,
                ts: ended.clone(),
                text: format!("[craterun] selesai dengan kode keluar {last_code}"),
            },
        )?;

        Ok(RunRecord {
            status: final_status,
            ended_at: Some(ended),
            exit_code: Some(last_code),
            ..record
        })
    }

    pub fn active_run_ids(&self) -> Vec<String> {
        self.active_pids
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Menghentikan pohon proses aktif (Windows Job Object KILL_ON_JOB_CLOSE atau SIGTERM POSIX).
    pub fn stop_run(&self, run_id: &str) {
        if let Ok(mut jobs) = self.active_jobs.lock() {
            if let Some(job) = jobs.remove(run_id) {
                job.terminate();
            }
        }
        if let Ok(mut pids) = self.active_pids.lock() {
            pids.remove(run_id);
        }
    }

    pub fn stop_all(&self) {
        if let Ok(mut jobs) = self.active_jobs.lock() {
            for (_, job) in std::mem::take(&mut *jobs) {
                job.terminate();
            }
        }
        if let Ok(mut pids) = self.active_pids.lock() {
            pids.clear();
        }
    }
}

/// Menyelesaikan program host tanpa shell (venv lokal, python/pip lintas OS, dan `.cmd`/`.exe` Windows).
fn resolve_host_command(
    workdir: &Path,
    command: &[String],
) -> Result<(String, Vec<String>), CrateRunError> {
    let Some((first, rest)) = command.split_first() else {
        return Err(CrateRunError::Validation("perintah kosong".into()));
    };

    if matches!(first.as_str(), "python" | "python3") {
        let py_argv = craterun_os::detect_python_argv();
        if let Some((py_bin, py_prefix)) = py_argv.split_first() {
            let mut args: Vec<String> = py_prefix.to_vec();
            args.extend(rest.iter().cloned());
            return Ok((craterun_os::resolve_host_program(py_bin), args));
        }
    }

    if matches!(first.as_str(), "pip" | "pip3") {
        let py_argv = craterun_os::detect_python_argv();
        if let Some((py_bin, py_prefix)) = py_argv.split_first() {
            let mut args: Vec<String> = py_prefix.to_vec();
            args.push("-m".into());
            args.push("pip".into());
            args.extend(rest.iter().cloned());
            return Ok((craterun_os::resolve_host_program(py_bin), args));
        }
    }

    // Path relatif seperti `.venv/bin/python` diselesaikan terhadap `workdir` agar konsisten di POSIX dan Windows.
    let first_path = Path::new(first);
    if (first.contains('/') || first.contains('\\')) && first_path.is_relative() {
        let joined = workdir.join(first_path);
        return Ok((joined.to_string_lossy().to_string(), rest.to_vec()));
    }

    Ok((craterun_os::resolve_host_program(first), rest.to_vec()))
}

fn append_log_line(path: &Path, line: &LogLine) -> Result<(), CrateRunError> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| CrateRunError::Internal(format!("gagal buka log: {e}")))?;
    let encoded = serde_json::to_string(line)
        .map_err(|e| CrateRunError::Internal(format!("serialisasi log gagal: {e}")))?;
    writeln!(file, "{encoded}")
        .map_err(|e| CrateRunError::Internal(format!("tulis log gagal: {e}")))
}

pub fn read_log_lines(
    log_path: &Path,
    from_seq: u64,
    limit: usize,
) -> Result<(Vec<LogLine>, u64), CrateRunError> {
    let capped = limit.min(5000);
    if !log_path.exists() {
        return Ok((Vec::new(), from_seq));
    }
    let raw = fs::read_to_string(log_path)
        .map_err(|e| CrateRunError::Internal(format!("baca log gagal: {e}")))?;
    let mut out = Vec::new();
    let mut next_seq = from_seq;
    for line in raw.lines() {
        if let Ok(parsed) = serde_json::from_str::<LogLine>(line) {
            if parsed.seq >= from_seq {
                next_seq = parsed.seq + 1;
                out.push(parsed);
                if out.len() >= capped {
                    break;
                }
            }
        }
    }
    Ok((out, next_seq))
}

pub fn log_path_for_run(logs_dir: &Path, run_id: &str) -> PathBuf {
    logs_dir.join(format!("{run_id}.log"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use craterun_core::{RunSectionConfig, RuntimeConfig, RuntimeKind, SourceKind};
    use craterun_secrets::MemoryKeychain;

    #[test]
    fn run_state_machine_rejects_invalid_transitions() {
        assert!(validate_run_transition(
            RunStatus::Created,
            RunStatus::Preflight
        ));
        assert!(validate_run_transition(
            RunStatus::Running,
            RunStatus::Stopping
        ));
        assert!(!validate_run_transition(
            RunStatus::Exited,
            RunStatus::Running
        ));
        assert!(!validate_run_transition(
            RunStatus::Created,
            RunStatus::Running
        ));
    }

    #[test]
    fn s01_preview_blocks_untrusted_on_host() {
        let runner = RunnerState::new();
        let cfg = RunConfig {
            project: None,
            runtime: Some(RuntimeConfig {
                name: RuntimeKind::Node,
                version: Some("20".into()),
            }),
            run: RunSectionConfig {
                install: None,
                command: vec!["node".into(), "-v".into()],
                workdir: ".".into(),
                timeout_s: None,
            },
            env: BTreeMap::new(),
            ports: None,
        };
        assert!(matches!(
            runner.create_preview("p1", TrustLevel::Untrusted, false, "host", &cfg),
            Err(CrateRunError::TrustRequired(_))
        ));
        assert!(runner
            .create_preview("p1", TrustLevel::Untrusted, false, "sandbox", &cfg)
            .is_ok());
    }

    #[tokio::test]
    async fn trusted_run_emits_dollar_command_before_stdout_and_masks_secret() {
        let tmp = std::env::temp_dir().join(format!("craterun-runner-{}", new_id()));
        let proj_dir = tmp.join("proj");
        let logs_dir = tmp.join("logs");
        let cache_dir = tmp.join("cache");
        fs::create_dir_all(&proj_dir).unwrap();

        let kc = MemoryKeychain::new();
        let acct = craterun_secrets::keychain_account("p1", "DEMO_SECRET");
        kc.set(&acct, "CANARY_VALUE_777").unwrap();
        let store = Mutex::new(Store::open_in_memory().unwrap());
        {
            let s = store.lock().unwrap();
            s.insert_project(
                "p1",
                "demo",
                &proj_dir.to_string_lossy(),
                None,
                SourceKind::LocalFolder,
                None,
            )
            .unwrap();
            s.append_trust_event(
                "p1",
                TrustLevel::Untrusted,
                TrustLevel::Trusted,
                craterun_core::TrustActor::Ui,
                craterun_core::RequestedVia::Ui,
                "uji",
                None,
            )
            .unwrap();
            s.register_secret_ref("p1", "DEMO_SECRET", &acct).unwrap();
        }

        let py_prefix = craterun_os::detect_python_argv();
        let expected_cmd_prefix = format!("$ {}", py_prefix.join(" "));
        let mut command = py_prefix;
        command.extend([
            "-c".into(),
            "import os; print('val=' + os.environ['DEMO_SECRET'])".into(),
        ]);

        let cfg = RunConfig {
            project: None,
            runtime: Some(RuntimeConfig {
                name: RuntimeKind::Python,
                version: Some("3.12".into()),
            }),
            run: RunSectionConfig {
                install: None,
                command,
                workdir: ".".into(),
                timeout_s: Some(10),
            },
            env: BTreeMap::new(),
            ports: None,
        };

        let runner = RunnerState::new();
        let pv = runner
            .create_preview("p1", TrustLevel::Trusted, false, "host", &cfg)
            .unwrap();
        let run = runner
            .start_run(
                &store,
                &kc,
                &logs_dir,
                &cache_dir,
                "p1",
                &proj_dir,
                TrustLevel::Trusted,
                false,
                "host",
                &pv.preview_token,
                &cfg,
            )
            .await
            .unwrap();
        let (lines, _) = read_log_lines(Path::new(&run.log_path), 1, 100).unwrap();
        assert_eq!(
            run.status,
            RunStatus::Exited,
            "run gagal dengan exit_code={:?}, log={lines:?}",
            run.exit_code
        );
        assert_eq!(run.exit_code, Some(0));

        let cmd_idx = lines
            .iter()
            .position(|l| l.text.starts_with(&expected_cmd_prefix))
            .expect("baris perintah $ harus ada");
        let out_idx = lines
            .iter()
            .position(|l| l.stream == LogStream::Stdout)
            .expect("baris stdout harus ada");
        assert!(
            cmd_idx < out_idx,
            "FR-23: $ perintah harus mendahului stdout"
        );
        assert!(lines[out_idx].text.contains("val=***"));
        assert!(!lines[out_idx].text.contains("CANARY_VALUE_777"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
