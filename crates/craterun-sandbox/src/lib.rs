#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use craterun_core::{CrateRunError, NetworkMode, RuntimeKind, SandboxProfile, SandboxStatus};

#[derive(Debug, Clone)]
pub struct ContainerRunSpec {
    pub run_id: String,
    pub workdir_host: PathBuf,
    pub workdir_rel: String,
    pub image: String,
    pub command_argv: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub disposable: bool,
}

pub trait ContainerEngine: Send + Sync {
    fn status(&self) -> SandboxStatus;
    fn build_run_argv(
        &self,
        profile: &SandboxProfile,
        spec: &ContainerRunSpec,
    ) -> Result<(String, Vec<String>), CrateRunError>;
    fn cleanup_labeled(&self, run_id: &str) -> Result<(), CrateRunError>;
}

#[derive(Debug, Default, Clone)]
pub struct SystemContainerEngine;

#[cfg(windows)]
fn configure_background_command(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_background_command(_cmd: &mut Command) {}

impl SystemContainerEngine {
    fn detect_engine() -> Option<(String, String)> {
        for bin in ["podman", "docker"] {
            let mut cmd = Command::new(bin);
            configure_background_command(&mut cmd);
            if let Ok(out) = cmd.arg("--version").output() {
                if out.status.success() {
                    let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Some((bin.to_string(), ver));
                }
            }
        }
        None
    }
}

pub fn default_image_for_runtime(rt: RuntimeKind, version: Option<&str>) -> String {
    let ver = version.unwrap_or("latest");
    match rt {
        RuntimeKind::Node => format!("docker.io/library/node:{ver}-slim"),
        RuntimeKind::Python => format!("docker.io/library/python:{ver}-slim"),
        RuntimeKind::Rust => format!("docker.io/library/rust:{ver}-slim"),
        RuntimeKind::Go => format!("docker.io/library/golang:{ver}-alpine"),
    }
}

/// Menyiapkan argumen install tanpa skrip siklus hidup untuk repo untrusted (FR-49, S-04).
pub fn harden_untrusted_install_argv(
    rt: RuntimeKind,
    argv: &[String],
) -> (Vec<String>, Option<&'static str>) {
    match rt {
        RuntimeKind::Node => {
            let mut out = argv.to_vec();
            if !out.iter().any(|a| a == "--ignore-scripts") {
                out.push("--ignore-scripts".into());
            }
            (out, None)
        }
        RuntimeKind::Python => {
            let mut out = argv.to_vec();
            if !out.iter().any(|a| a.starts_with("--only-binary")) {
                out.push("--only-binary=:all:".into());
            }
            (out, None)
        }
        RuntimeKind::Rust => (
            argv.to_vec(),
            Some("Catatan S-04: build.rs dan proc-macro Cargo tetap mengeksekusi kode di dalam sandbox."),
        ),
        RuntimeKind::Go => (argv.to_vec(), None),
    }
}

/// Pembangun argumen kontainer sesuai S-02 dan S-03 (hanya argv, tanpa shell).
pub fn build_container_argv(
    engine_bin: &str,
    profile: &SandboxProfile,
    spec: &ContainerRunSpec,
) -> Result<(String, Vec<String>), CrateRunError> {
    if profile.mem_limit_mb < 64 || profile.cpu_limit <= 0.0 || profile.pids_limit < 16 {
        return Err(CrateRunError::Validation(
            "batas resource profil sandbox tidak valid (S-05)".into(),
        ));
    }
    if spec.command_argv.is_empty() {
        return Err(CrateRunError::Validation(
            "command_argv kontainer tidak boleh kosong".into(),
        ));
    }
    if !is_safe_mount_path(&spec.workdir_host) {
        return Err(CrateRunError::Validation(
            "mount home directory dilarang oleh S-02".into(),
        ));
    }

    let mut args = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--name".to_string(),
        format!("craterun-{}", spec.run_id),
        "--label".to_string(),
        format!("craterun={}", spec.run_id),
    ];

    match profile.network_mode {
        NetworkMode::None => args.push("--network=none".to_string()),
        // ADR-006: allowlist membutuhkan proxy egress internal yang sedang menunggu spike SP-NET.
        NetworkMode::Allowlist => args.push("--network=none".to_string()),
    }

    args.extend([
        "--cap-drop=ALL".to_string(),
        "--security-opt=no-new-privileges".to_string(),
        format!("--pids-limit={}", profile.pids_limit),
        format!("--memory={}m", profile.mem_limit_mb),
        format!("--cpus={}", profile.cpu_limit),
        "--read-only".to_string(),
        "--tmpfs".to_string(),
        "/tmp:rw,nosuid,size=256m".to_string(),
        "--mount".to_string(),
        format!(
            "type=bind,src={},dst=/work",
            spec.workdir_host.to_string_lossy()
        ),
    ]);

    // Pada mode non-disposable, .git dipasang read-only (S-03).
    let git_dir = spec.workdir_host.join(".git");
    if !spec.disposable && git_dir.exists() {
        args.push("--mount".to_string());
        args.push(format!(
            "type=bind,src={},dst=/work/.git,readonly",
            git_dir.to_string_lossy()
        ));
    }

    let container_workdir = normalize_container_workdir(&spec.workdir_rel)?;
    args.push("--workdir".to_string());
    args.push(container_workdir);

    for (k, v) in &spec.env {
        args.push("--env".to_string());
        args.push(format!("{k}={v}"));
    }

    args.push(spec.image.clone());
    args.extend(spec.command_argv.iter().cloned());

    assert_s02_invariants(&args)?;
    Ok((engine_bin.to_string(), args))
}

fn normalize_container_workdir(rel: &str) -> Result<String, CrateRunError> {
    if rel.is_empty() || rel == "." {
        return Ok("/work".to_string());
    }
    let normalized = rel.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(CrateRunError::Validation(
            "workdir_rel kontainer harus relatif di bawah /work".into(),
        ));
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(CrateRunError::Validation(
                "workdir_rel kontainer tidak boleh keluar dari /work".into(),
            ));
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        Ok("/work".to_string())
    } else {
        Ok(format!("/work/{}", parts.join("/")))
    }
}

fn normalize_host_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    let mut norm = stripped.replace('\\', "/");
    while norm.len() > 1 && norm.ends_with('/') {
        norm.pop();
    }
    let bytes = norm.as_bytes();
    let is_win_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if cfg!(windows) || is_win_drive {
        norm.to_ascii_lowercase()
    } else {
        norm
    }
}

fn collect_home_dirs() -> Vec<String> {
    let mut homes = Vec::new();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(var) {
            let norm = normalize_host_path(&val);
            if norm.len() > 1 && !homes.contains(&norm) {
                homes.push(norm);
            }
        }
    }
    if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
        let combined = format!("{drive}{path}");
        let norm = normalize_host_path(&combined);
        if norm.len() > 1 && !homes.contains(&norm) {
            homes.push(norm);
        }
    }
    homes
}

fn extract_mount_src(arg: &str) -> Option<&str> {
    for part in arg.split(',') {
        if let Some(src) = part
            .strip_prefix("src=")
            .or_else(|| part.strip_prefix("source="))
        {
            return Some(src);
        }
    }
    None
}

fn extract_volume_src(spec: &str) -> Option<&str> {
    let b = spec.as_bytes();
    let start = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        2
    } else {
        0
    };
    spec[start..]
        .find(':')
        .map(|rel_idx| &spec[..start + rel_idx])
}

fn is_home_path_match(candidate: &str, homes: &[String]) -> bool {
    let norm = normalize_host_path(candidate);
    homes.iter().any(|h| h == &norm)
}

/// Pemeriksaan statis S-02 pada daftar argv kontainer sebelum proses dijalankan.
pub fn assert_s02_invariants(args: &[String]) -> Result<(), CrateRunError> {
    assert_s02_invariants_with_homes(args, &collect_home_dirs())
}

fn assert_s02_invariants_with_homes(
    args: &[String],
    homes: &[String],
) -> Result<(), CrateRunError> {
    for (idx, arg) in args.iter().enumerate() {
        let lower = arg.to_ascii_lowercase();
        let slash_lower = lower.replace('\\', "/");
        if lower == "--privileged"
            || lower == "--network=host"
            || lower == "--device"
            || lower.starts_with("--device=")
            || lower.contains("docker.sock")
            || lower.contains("podman.sock")
            || lower.contains("docker_engine")
            || slash_lower.contains("//./pipe/")
        {
            return Err(CrateRunError::Validation(format!(
                "argumen kontainer terlarang oleh S-02: {arg}"
            )));
        }

        if extract_mount_src(arg).is_some_and(|src| is_home_path_match(src, homes)) {
            return Err(CrateRunError::Validation(
                "mount home directory dilarang oleh S-02".into(),
            ));
        }
        if arg
            .strip_prefix("--volume=")
            .or_else(|| arg.strip_prefix("-v="))
            .and_then(extract_volume_src)
            .is_some_and(|src| is_home_path_match(src, homes))
        {
            return Err(CrateRunError::Validation(
                "mount home directory dilarang oleh S-02".into(),
            ));
        }
        if (arg == "-v" || arg == "--volume")
            && args
                .get(idx + 1)
                .map(String::as_str)
                .and_then(extract_volume_src)
                .is_some_and(|src| is_home_path_match(src, homes))
        {
            return Err(CrateRunError::Validation(
                "mount home directory dilarang oleh S-02".into(),
            ));
        }
    }
    Ok(())
}

impl ContainerEngine for SystemContainerEngine {
    fn status(&self) -> SandboxStatus {
        match Self::detect_engine() {
            Some((engine, version)) => {
                let os_level = if cfg!(target_os = "linux") {
                    "container (host Linux kernel)"
                } else {
                    "container (Linux VM)"
                };
                SandboxStatus {
                    engine: Some(engine),
                    version: Some(version),
                    isolation_level: os_level.to_string(),
                    available: true,
                    reason: None,
                }
            }
            None => SandboxStatus {
                engine: None,
                version: None,
                isolation_level: "none".to_string(),
                available: false,
                reason: Some(
                    "Podman atau Docker tidak ditemukan di PATH. Repo Belum tepercaya hanya bisa dibaca."
                        .to_string(),
                ),
            },
        }
    }

    fn build_run_argv(
        &self,
        profile: &SandboxProfile,
        spec: &ContainerRunSpec,
    ) -> Result<(String, Vec<String>), CrateRunError> {
        let Some((engine, _)) = Self::detect_engine() else {
            return Err(CrateRunError::SandboxUnavailable(
                "Podman/Docker tidak terpasang".into(),
            ));
        };
        build_container_argv(&engine, profile, spec)
    }

    fn cleanup_labeled(&self, run_id: &str) -> Result<(), CrateRunError> {
        if let Some((engine, _)) = Self::detect_engine() {
            let mut cmd = Command::new(engine);
            configure_background_command(&mut cmd);
            let _ = cmd
                .args(["rm", "-f", &format!("craterun-{run_id}")])
                .output();
        }
        Ok(())
    }
}

pub fn is_safe_mount_path(path: &Path) -> bool {
    let homes = collect_home_dirs();
    if is_home_path_match(&path.to_string_lossy(), &homes) {
        return false;
    }
    if path
        .canonicalize()
        .is_ok_and(|canon| is_home_path_match(&canon.to_string_lossy(), &homes))
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s02_container_argv_has_strict_isolation_and_no_forbidden_flags() {
        let profile = SandboxProfile::default();
        let spec = ContainerRunSpec {
            run_id: "01TEST".into(),
            workdir_host: PathBuf::from("/tmp/craterun-copy"),
            workdir_rel: ".".into(),
            image: default_image_for_runtime(RuntimeKind::Node, Some("20")),
            command_argv: vec!["npm".into(), "start".into()],
            env: BTreeMap::new(),
            disposable: true,
        };
        let (bin, args) = build_container_argv("podman", &profile, &spec).unwrap();
        assert_eq!(bin, "podman");
        assert!(args.contains(&"--rm".to_string()));
        assert!(args.contains(&"--network=none".to_string()));
        assert!(args.contains(&"--cap-drop=ALL".to_string()));
        assert!(args.contains(&"--security-opt=no-new-privileges".to_string()));
        assert!(args.contains(&"--read-only".to_string()));
        assert!(assert_s02_invariants(&args).is_ok());
    }

    #[test]
    fn s02_rejects_privileged_and_socket_mounts() {
        assert!(assert_s02_invariants(&["--privileged".to_string()]).is_err());
        assert!(assert_s02_invariants(&["--network=host".to_string()]).is_err());
        assert!(assert_s02_invariants(&["/var/run/docker.sock".to_string()]).is_err());
    }

    #[test]
    fn s04_untrusted_install_disables_npm_lifecycle_scripts() {
        let (argv, _) =
            harden_untrusted_install_argv(RuntimeKind::Node, &["npm".into(), "ci".into()]);
        assert!(argv.contains(&"--ignore-scripts".to_string()));
    }

    #[test]
    fn s02_rejects_windows_docker_pipe_home_mount_and_workdir_escape() {
        assert!(assert_s02_invariants(&[r"\\.\pipe\docker_engine".to_string()]).is_err());
        assert!(assert_s02_invariants(&["//./pipe/docker_engine".to_string()]).is_err());

        let homes = vec![normalize_host_path(r"C:\Users\Admin")];
        assert!(assert_s02_invariants_with_homes(
            &[r"type=bind,src=c:\users\admin\,dst=/work".to_string()],
            &homes,
        )
        .is_err());
        assert!(assert_s02_invariants_with_homes(
            &[r"type=bind,src=\\?\C:\Users\Admin,dst=/work".to_string()],
            &homes,
        )
        .is_err());
        assert!(assert_s02_invariants_with_homes(
            &["-v".to_string(), r"C:\Users\Admin:/work".to_string()],
            &homes,
        )
        .is_err());
        assert!(assert_s02_invariants_with_homes(
            &[r"type=bind,src=C:\Users\Admin\projects\demo,dst=/work".to_string()],
            &homes,
        )
        .is_ok());
        assert!(normalize_container_workdir(r"..\escape").is_err());
        assert_eq!(
            normalize_container_workdir(r"sub\app").unwrap(),
            "/work/sub/app"
        );
    }
}
