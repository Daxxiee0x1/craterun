#![deny(unsafe_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use craterun_core::{new_id, now_utc, CrateRunError};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub logs_dir: PathBuf,
    pub repos_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub run_dir: PathBuf,
    pub socket_path: PathBuf,
    pub ui_token_path: PathBuf,
    pub empty_hooks_dir: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    pub fn resolve(exe_dir: Option<&Path>) -> Result<Self, CrateRunError> {
        let (data_dir, portable) = if let Ok(custom) = env::var("CRATERUN_HOME") {
            if !custom.trim().is_empty() {
                (PathBuf::from(custom), true)
            } else {
                (default_user_data_dir()?, false)
            }
        } else if let Some(dir) = exe_dir.filter(|d| d.join("portable.flag").is_file()) {
            (dir.join("craterun-data"), true)
        } else {
            (default_user_data_dir()?, false)
        };

        let run_dir = resolve_run_dir(&data_dir);
        let socket_path = if cfg!(windows) {
            let user_id = current_user_pipe_id();
            if portable {
                let tag = short_path_hash(&data_dir);
                PathBuf::from(format!(r"\\.\pipe\craterun-{user_id}-{tag}"))
            } else {
                PathBuf::from(format!(r"\\.\pipe\craterun-{user_id}"))
            }
        } else {
            run_dir.join("craterund.sock")
        };
        let ui_token_path = run_dir.join("ui.token");

        Ok(Self {
            db_path: data_dir.join("craterun.sqlite3"),
            logs_dir: data_dir.join("logs"),
            repos_dir: data_dir.join("repos"),
            cache_dir: data_dir.join("cache"),
            empty_hooks_dir: data_dir.join("empty-hooks"),
            data_dir,
            run_dir,
            socket_path,
            ui_token_path,
            portable,
        })
    }

    pub fn from_root(data_dir: PathBuf, portable: bool) -> Self {
        let run_dir = data_dir.join("run");
        let socket_path = if cfg!(windows) {
            let tag = short_path_hash(&data_dir);
            PathBuf::from(format!(r"\\.\pipe\craterun-test-{tag}"))
        } else {
            run_dir.join("craterund.sock")
        };
        Self {
            db_path: data_dir.join("craterun.sqlite3"),
            logs_dir: data_dir.join("logs"),
            repos_dir: data_dir.join("repos"),
            cache_dir: data_dir.join("cache"),
            empty_hooks_dir: data_dir.join("empty-hooks"),
            ui_token_path: run_dir.join("ui.token"),
            data_dir,
            run_dir,
            socket_path,
            portable,
        }
    }

    pub fn ipc_endpoint_path(&self) -> PathBuf {
        self.run_dir.join("ipc.endpoint")
    }

    pub fn ensure_dirs(&self) -> Result<(), CrateRunError> {
        for dir in [
            &self.data_dir,
            &self.logs_dir,
            &self.repos_dir,
            &self.cache_dir,
            &self.empty_hooks_dir,
            &self.run_dir,
        ] {
            fs::create_dir_all(dir).map_err(|e| {
                CrateRunError::Internal(format!("gagal membuat direktori {}: {e}", dir.display()))
            })?;
        }
        set_dir_owner_only(&self.run_dir)?;
        Ok(())
    }

    pub fn write_ui_token(&self) -> Result<String, CrateRunError> {
        self.ensure_dirs()?;
        let mut hasher = Sha256::new();
        hasher.update(new_id().as_bytes());
        hasher.update(now_utc().as_bytes());
        hasher.update(std::process::id().to_le_bytes());
        let token = format!("{:x}", hasher.finalize());
        fs::write(&self.ui_token_path, &token)
            .map_err(|e| CrateRunError::Internal(format!("gagal menulis ui.token: {e}")))?;
        set_file_owner_only(&self.ui_token_path)?;

        let endpoint_path = self.ipc_endpoint_path();
        fs::write(
            &endpoint_path,
            self.socket_path.to_string_lossy().as_bytes(),
        )
        .map_err(|e| CrateRunError::Internal(format!("gagal menulis ipc.endpoint: {e}")))?;
        set_file_owner_only(&endpoint_path)?;

        Ok(token)
    }

    pub fn read_ui_token(&self) -> Result<String, CrateRunError> {
        let raw = fs::read_to_string(&self.ui_token_path)
            .map_err(|e| CrateRunError::NotFound(format!("ui.token tidak terbaca: {e}")))?;
        Ok(raw.trim().to_string())
    }
}

fn short_path_hash(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..12].to_string()
}

fn sanitize_pipe_token(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        "user".to_string()
    } else {
        cleaned
    }
}

fn current_user_pipe_id() -> String {
    #[cfg(windows)]
    {
        if let Ok(sid) = win_security::current_user_sid() {
            return sanitize_pipe_token(&sid);
        }
    }
    let user = env::var("USERNAME")
        .or_else(|_| env::var("USER"))
        .unwrap_or_else(|_| "user".to_string());
    sanitize_pipe_token(&user)
}

fn default_user_data_dir() -> Result<PathBuf, CrateRunError> {
    if let Some(proj) = directories::ProjectDirs::from("io.github", "daxxiee0x1", "craterun") {
        return Ok(proj.data_local_dir().to_path_buf());
    }
    Err(CrateRunError::Internal(
        "tidak dapat menentukan direktori data pengguna".into(),
    ))
}

fn resolve_run_dir(data_dir: &Path) -> PathBuf {
    if cfg!(target_os = "linux") {
        if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("craterun");
            }
        }
    } else if cfg!(target_os = "macos") {
        // Jalur socket Unix macOS dibatasi sekitar 104 byte; pilih TMPDIR yang pendek.
        let tmp = env::temp_dir().join("craterun");
        if tmp.to_string_lossy().len() < 80 {
            return tmp;
        }
    }
    data_dir.join("run")
}

pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Mencegah jendela konsol muncul pada Windows saat proses latar dijalankan dari aplikasi GUI.
#[cfg(windows)]
pub fn configure_background_command(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(WINDOWS_CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn configure_background_command(_cmd: &mut Command) {}

/// Mencari berkas eksekusi di PATH pada Windows (.exe, .cmd, .bat, .com) tanpa memakai shell.
#[cfg(windows)]
pub fn resolve_host_program(program: &str) -> String {
    let has_path_or_ext =
        program.contains('/') || program.contains('\\') || Path::new(program).extension().is_some();
    if has_path_or_ext {
        return program.to_string();
    }
    let Some(path_var) = env::var_os("PATH") else {
        return program.to_string();
    };
    let exts = ["exe", "cmd", "bat", "com"];
    for dir in env::split_paths(&path_var) {
        for ext in exts {
            let candidate = dir.join(format!("{program}.{ext}"));
            if candidate.is_file() {
                return candidate.to_string_lossy().to_string();
            }
        }
    }
    program.to_string()
}

#[cfg(not(windows))]
pub fn resolve_host_program(program: &str) -> String {
    program.to_string()
}

/// Mendeteksi argumen awal interpreter Python yang benar-benar bisa dieksekusi per OS.
/// Di Windows menghindari alias Microsoft Store `python3.exe` (exit code 49) dengan memilih `python` atau `py -3`.
pub fn detect_python_argv() -> Vec<String> {
    let candidates: &[&[&str]] = if cfg!(windows) {
        &[&["python"], &["py", "-3"]]
    } else {
        &[&["python3"], &["python"]]
    };

    for candidate in candidates {
        let Some((program, prefix_args)) = candidate.split_first() else {
            continue;
        };
        let mut cmd = Command::new(program);
        configure_background_command(&mut cmd);
        cmd.args(prefix_args).arg("--version");
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                return candidate.iter().map(|s| (*s).to_string()).collect();
            }
        }
    }

    if cfg!(windows) {
        vec!["python".to_string()]
    } else {
        vec!["python3".to_string()]
    }
}

/// Memeriksa apakah interpreter Python host mendukung pembuatan `.venv` lengkap dengan `ensurepip`.
pub fn python_supports_venv() -> bool {
    let argv = detect_python_argv();
    let Some((program, prefix_args)) = argv.split_first() else {
        return false;
    };
    let mut cmd = Command::new(program);
    configure_background_command(&mut cmd);
    cmd.args(prefix_args)
        .args(["-c", "import venv, ensurepip"])
        .output()
        .is_ok_and(|out| out.status.success())
}

#[cfg(unix)]
pub fn set_dir_owner_only(path: &Path) -> Result<(), CrateRunError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|e| CrateRunError::Internal(format!("gagal set chmod 0700: {e}")))
}

#[cfg(windows)]
pub fn set_dir_owner_only(path: &Path) -> Result<(), CrateRunError> {
    win_security::set_owner_only_dacl(path, true)
}

#[cfg(not(any(unix, windows)))]
pub fn set_dir_owner_only(_path: &Path) -> Result<(), CrateRunError> {
    Ok(())
}

#[cfg(unix)]
pub fn set_file_owner_only(path: &Path) -> Result<(), CrateRunError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| CrateRunError::Internal(format!("gagal set chmod 0600: {e}")))
}

#[cfg(windows)]
pub fn set_file_owner_only(path: &Path) -> Result<(), CrateRunError> {
    win_security::set_owner_only_dacl(path, false)
}

#[cfg(not(any(unix, windows)))]
pub fn set_file_owner_only(_path: &Path) -> Result<(), CrateRunError> {
    Ok(())
}

/// Menolak penulisan/mutasi pada berkas hardlink (nlink > 1) atau reparse point (S-10).
#[cfg(unix)]
pub fn reject_hardlink_path(path: &Path) -> Result<(), CrateRunError> {
    use std::os::unix::fs::MetadataExt;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(CrateRunError::PathOutsideProject(
                    "symlink ditolak pada berkas target (S-10)".into(),
                ));
            }
            if meta.is_file() && meta.nlink() > 1 {
                return Err(CrateRunError::PathOutsideProject(
                    "tulis pada berkas hardlink (nlink > 1) ditolak (S-10)".into(),
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CrateRunError::Internal(e.to_string())),
    }
}

#[cfg(windows)]
pub fn reject_hardlink_path(path: &Path) -> Result<(), CrateRunError> {
    win_security::reject_hardlink_path(path)
}

#[cfg(not(any(unix, windows)))]
pub fn reject_hardlink_path(_path: &Path) -> Result<(), CrateRunError> {
    Ok(())
}

#[cfg(windows)]
pub fn create_owner_only_named_pipe(
    pipe_path: &Path,
    first_instance: bool,
) -> Result<tokio::net::windows::named_pipe::NamedPipeServer, CrateRunError> {
    win_security::create_owner_only_named_pipe(pipe_path, first_instance)
}

/// Penjaga pohon proses anak: Windows Job Object dengan KILL_ON_JOB_CLOSE (T-017) atau PID di POSIX.
pub struct ProcessTreeGuard {
    #[cfg(windows)]
    inner: win_security::WindowsJobObject,
    #[cfg(not(windows))]
    pid: u32,
}

impl ProcessTreeGuard {
    pub fn for_pid(pid: u32) -> Result<Self, CrateRunError> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: win_security::WindowsJobObject::attach_pid(pid)?,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self { pid })
        }
    }

    pub fn terminate(&self) {
        #[cfg(windows)]
        {
            self.inner.terminate();
        }
        #[cfg(unix)]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &self.pid.to_string()])
                .status();
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = self.pid;
        }
    }
}

#[cfg(windows)]
mod win_security;

/// Validasi target sebelum membuka editor eksternal via argv (FR-31, T-030).
pub fn prepare_editor_argv(
    editor_bin: &str,
    project_root: &Path,
    rel_path: &str,
) -> Result<(String, Vec<String>), CrateRunError> {
    if editor_bin.trim().is_empty() || editor_bin.starts_with('-') {
        return Err(CrateRunError::Validation("nama editor tidak valid".into()));
    }
    if is_forbidden_editor_shell(editor_bin) {
        return Err(CrateRunError::Validation(
            "shell tidak diizinkan sebagai editor eksternal (ADR-003)".into(),
        ));
    }
    if rel_path.starts_with('-') || rel_path.contains('\0') || rel_path.contains(':') {
        return Err(CrateRunError::Validation(
            "jalur berkas editor tidak valid".into(),
        ));
    }
    let root = project_root
        .canonicalize()
        .map_err(|e| CrateRunError::NotFound(format!("akar proyek tidak valid: {e}")))?;
    let target = root
        .join(rel_path)
        .canonicalize()
        .map_err(|e| CrateRunError::NotFound(format!("berkas target tidak ditemukan: {e}")))?;
    if !target.starts_with(&root) {
        return Err(CrateRunError::PathOutsideProject(
            "target editor keluar dari folder proyek".into(),
        ));
    }
    let target_arg = strip_windows_verbatim_prefix(&target.to_string_lossy());
    Ok((editor_bin.to_string(), vec!["--".to_string(), target_arg]))
}

fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return rest.to_string();
        }
    }
    path.to_string()
}

fn normalize_editor_input(raw: &str) -> &str {
    let cleaned = raw.trim().trim_matches('"').trim_matches('\'').trim();
    match cleaned.to_ascii_lowercase().as_str() {
        "vscode" | "vs code" | "visual studio code" => "code",
        "vscode-insiders" | "vs code insiders" | "visual studio code insiders" => "code-insiders",
        "vscodium" => "codium",
        "sublime" | "sublime text" => "subl",
        _ => cleaned,
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn is_forbidden_editor_shell(editor_bin: &str) -> bool {
    let bin_name = editor_bin
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(editor_bin)
        .to_ascii_lowercase();
    matches!(
        bin_name.as_str(),
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "cmd"
            | "cmd.exe"
            | "powershell"
            | "powershell.exe"
            | "pwsh"
            | "pwsh.exe"
            | "wsl"
            | "wsl.exe"
    )
}

fn find_executable_in_path(program: &str) -> Option<PathBuf> {
    let trimmed = normalize_editor_input(program);
    if trimmed.is_empty() {
        return None;
    }
    let raw = Path::new(trimmed);
    if trimmed.contains('/') || trimmed.contains('\\') {
        if is_executable_file(raw) {
            return Some(raw.to_path_buf());
        }
        #[cfg(windows)]
        if raw.extension().is_none() {
            for ext in ["exe", "cmd", "bat", "com"] {
                let candidate = PathBuf::from(format!("{trimmed}.{ext}"));
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        return None;
    }

    let path_var = env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: &[&str] = if raw.extension().is_some() {
        &[""]
    } else {
        // Skip extensionless shims on Windows so VS Code's POSIX `bin\code` script is never picked.
        &["exe", "cmd", "bat", "com"]
    };
    #[cfg(not(windows))]
    let exts: &[&str] = &[""];

    for dir in env::split_paths(&path_var) {
        for ext in exts {
            let candidate = if ext.is_empty() {
                dir.join(trimmed)
            } else {
                dir.join(format!("{trimmed}.{ext}"))
            };
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn known_os_editor_paths(name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let pf = env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let rels: &[&str] = match name {
        "code" => &[
            r"Programs\Microsoft VS Code\bin\code.cmd",
            r"Programs\Microsoft VS Code\Code.exe",
            r"Microsoft VS Code\bin\code.cmd",
            r"Microsoft VS Code\Code.exe",
        ],
        "code-insiders" => &[
            r"Programs\Microsoft VS Code Insiders\bin\code-insiders.cmd",
            r"Programs\Microsoft VS Code Insiders\Code - Insiders.exe",
        ],
        "cursor" => &[
            r"Programs\cursor\resources\app\bin\cursor.cmd",
            r"Programs\cursor\Cursor.exe",
        ],
        "windsurf" => &[
            r"Programs\Windsurf\bin\windsurf.cmd",
            r"Programs\Windsurf\Windsurf.exe",
        ],
        "codium" => &[
            r"Programs\VSCodium\bin\codium.cmd",
            r"Programs\VSCodium\VSCodium.exe",
        ],
        "zed" => &[r"Programs\Zed\Zed.exe"],
        "subl" => &[r"Sublime Text\subl.exe", r"Sublime Text 3\subl.exe"],
        "notepad++" => &[r"Notepad++\notepad++.exe"],
        _ => &[],
    };
    for root in [local, pf, pf86].into_iter().flatten() {
        for rel in rels {
            out.push(root.join(rel));
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn known_os_editor_paths(name: &str) -> Vec<PathBuf> {
    let rels: &[&str] = match name {
        "code" => &["Visual Studio Code.app/Contents/Resources/app/bin/code"],
        "code-insiders" => {
            &["Visual Studio Code - Insiders.app/Contents/Resources/app/bin/code-insiders"]
        }
        "cursor" => &["Cursor.app/Contents/Resources/app/bin/cursor"],
        "windsurf" => &["Windsurf.app/Contents/Resources/app/bin/windsurf"],
        "codium" => &["VSCodium.app/Contents/Resources/app/bin/codium"],
        "zed" => &["Zed.app/Contents/MacOS/cli"],
        "subl" => &["Sublime Text.app/Contents/SharedSupport/bin/subl"],
        _ => &[],
    };
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    let mut out = Vec::new();
    for root in roots {
        for rel in rels {
            out.push(root.join(rel));
        }
    }
    out
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn known_os_editor_paths(_name: &str) -> Vec<PathBuf> {
    Vec::new()
}

fn probe_editor_candidate(candidate: &str) -> Option<String> {
    let normalized = normalize_editor_input(candidate);
    if normalized.is_empty() || normalized.starts_with('-') || is_forbidden_editor_shell(normalized)
    {
        return None;
    }
    if let Some(found) = find_executable_in_path(normalized) {
        return Some(found.to_string_lossy().to_string());
    }
    let lower = normalized.to_ascii_lowercase();
    for path in known_os_editor_paths(&lower) {
        if is_executable_file(&path) {
            return Some(path.to_string_lossy().to_string());
        }
    }
    None
}

/// Menyelesaikan biner editor eksternal lintas OS tanpa shell (PATH + lokasi instalasi umum).
pub fn resolve_editor_program(editor_bin: &str) -> Result<String, CrateRunError> {
    let trimmed = normalize_editor_input(editor_bin);
    let auto_mode = trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto");
    if !auto_mode {
        if trimmed.starts_with('-') {
            return Err(CrateRunError::Validation("nama editor tidak valid".into()));
        }
        if is_forbidden_editor_shell(trimmed) {
            return Err(CrateRunError::Validation(
                "shell tidak diizinkan sebagai editor eksternal (ADR-003)".into(),
            ));
        }
        return probe_editor_candidate(trimmed).ok_or_else(|| {
            CrateRunError::NotFound(format!(
                "editor '{trimmed}' tidak ditemukan di PATH; atur editor di Pengaturan atau pastikan biner editor terpasang"
            ))
        });
    }

    for env_key in ["VISUAL", "EDITOR"] {
        if let Ok(val) = env::var(env_key) {
            let cand = val.trim();
            if !cand.is_empty() && !cand.contains(char::is_whitespace) {
                if let Some(found) = probe_editor_candidate(cand) {
                    return Ok(found);
                }
            }
        }
    }

    for name in [
        "code",
        "code-insiders",
        "cursor",
        "windsurf",
        "codium",
        "zed",
        "subl",
        "notepad++",
        "nvim",
        "vim",
        "nano",
    ] {
        if let Some(found) = probe_editor_candidate(name) {
            return Ok(found);
        }
    }

    Err(CrateRunError::NotFound(
        "editor eksternal (code, cursor, windsurf, zed, subl) tidak ditemukan; pilih atau isi jalur editor di Pengaturan".into(),
    ))
}

pub fn open_in_editor(
    editor_bin: &str,
    project_root: &Path,
    rel_path: &str,
) -> Result<String, CrateRunError> {
    let trimmed = normalize_editor_input(editor_bin);
    let validate_bin = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        "code"
    } else {
        trimmed
    };
    let (_validated_bin, mut args) = prepare_editor_argv(validate_bin, project_root, rel_path)?;
    let resolved = resolve_editor_program(trimmed)?;
    let resolved_lower = resolved.to_ascii_lowercase();
    if (resolved_lower.ends_with("notepad++.exe") || resolved_lower.ends_with("notepad.exe"))
        && args.first().is_some_and(|a| a == "--")
    {
        args.remove(0);
    }
    let mut cmd = Command::new(&resolved);
    if resolved_lower.ends_with(".cmd") || resolved_lower.ends_with(".bat") {
        configure_background_command(&mut cmd);
    }
    cmd.args(&args)
        .spawn()
        .map_err(|e| CrateRunError::Internal(format!("gagal membuka editor eksternal: {e}")))?;
    Ok(resolved)
}

/// Menyamarkan path home dan nama pengguna sebelum laporan doctor disalin (FR-50).
pub fn redact_personal_info(text: &str) -> String {
    let mut out = text.to_string();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = env::var(var) {
            if home.len() > 1 {
                out = out.replace(&home, "<HOME>");
            }
        }
    }
    for var in ["USER", "USERNAME"] {
        if let Ok(user) = env::var(var) {
            if user.len() > 1 {
                out = out.replace(&user, "<USER>");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_dir_and_token_permissions_are_strict() {
        let tmp = env::temp_dir().join(format!("craterun-os-test-{}", new_id()));
        let paths = AppPaths::from_root(tmp.clone(), true);
        let token = paths.write_ui_token().unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(paths.read_ui_token().unwrap(), token);
        assert!(paths.ipc_endpoint_path().is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&paths.run_dir).unwrap().permissions().mode() & 0o777;
            let tok_mode = fs::metadata(&paths.ui_token_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(tok_mode, 0o600);
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn editor_rejects_dash_prefix_shell_and_escape() {
        let tmp = env::temp_dir().join(format!("craterun-ed-test-{}", new_id()));
        fs::create_dir_all(&tmp).unwrap();
        let f = tmp.join("ok.txt");
        fs::write(&f, "hi").unwrap();
        assert!(prepare_editor_argv("code", &tmp, "-evil").is_err());
        assert!(prepare_editor_argv("code", &tmp, "../outside").is_err());
        assert!(prepare_editor_argv("code", &tmp, "ok.txt:ads").is_err());
        assert!(prepare_editor_argv("cmd.exe", &tmp, "ok.txt").is_err());
        assert!(prepare_editor_argv("powershell.exe", &tmp, "ok.txt").is_err());
        let (bin, args) = prepare_editor_argv("code", &tmp, "ok.txt").unwrap();
        assert_eq!(bin, "code");
        assert_eq!(args[0], "--");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_editor_rejects_shells_and_missing_binary() {
        assert!(matches!(
            resolve_editor_program("cmd.exe"),
            Err(CrateRunError::Validation(_))
        ));
        assert!(matches!(
            resolve_editor_program("\"powershell.exe\""),
            Err(CrateRunError::Validation(_))
        ));
        assert!(matches!(
            resolve_editor_program("craterun-nonexistent-editor-xyz-999"),
            Err(CrateRunError::NotFound(_))
        ));
        assert_eq!(normalize_editor_input("  \"VS Code\"  "), "code");
        assert_eq!(normalize_editor_input("Sublime Text"), "subl");
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Users\dev\app"),
            r"C:\Users\dev\app"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\app"),
            r"\\server\share\app"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/tmp/project/main.rs"),
            "/tmp/project/main.rs"
        );
    }

    #[test]
    fn redaction_hides_home_and_user() {
        for var in ["HOME", "USERPROFILE"] {
            if let Ok(home) = env::var(var) {
                let raw = format!("log at {home}/secret/file.txt");
                let red = redact_personal_info(&raw);
                assert!(!red.contains(&home));
                assert!(red.contains("<HOME>"));
            }
        }
    }

    #[test]
    fn hardlink_is_rejected_on_unix_and_windows() {
        let base = env::temp_dir().join(format!("craterun-hl-test-{}", new_id()));
        fs::create_dir_all(&base).unwrap();
        let orig = base.join("orig.txt");
        let link = base.join("hard.txt");
        fs::write(&orig, "secret").unwrap();
        assert!(reject_hardlink_path(&orig).is_ok());

        fs::hard_link(&orig, &link).unwrap();
        assert!(matches!(
            reject_hardlink_path(&link),
            Err(CrateRunError::PathOutsideProject(_))
        ));
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn windows_job_object_terminates_child_process() {
        let py = detect_python_argv();
        let mut cmd = Command::new(&py[0]);
        cmd.args(&py[1..])
            .args(["-c", "import time; time.sleep(30)"]);
        let mut child = cmd
            .spawn()
            .expect("gagal spawn python untuk uji job object");
        let guard = ProcessTreeGuard::for_pid(child.id()).expect("gagal attach job object");
        guard.terminate();
        let status = child.wait().expect("gagal menunggu proses anak berhenti");
        assert!(!status.success());
    }
}
