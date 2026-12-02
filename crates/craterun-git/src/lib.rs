#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use craterun_core::CrateRunError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitStatusInfo {
    pub branch: String,
    pub head: String,
    pub changes: Vec<String>,
}

pub trait GitExecutor: Send + Sync {
    fn clone_untrusted(
        &self,
        clone_url: &str,
        target_dir: &Path,
        branch: Option<&str>,
    ) -> Result<(), CrateRunError>;
    fn status(&self, repo_dir: &Path) -> Result<GitStatusInfo, CrateRunError>;
    fn diff(&self, repo_dir: &Path, rel_path: Option<&str>) -> Result<String, CrateRunError>;
    fn commit(
        &self,
        repo_dir: &Path,
        message: &str,
        paths: &[String],
    ) -> Result<String, CrateRunError>;
    fn pull(&self, repo_dir: &Path) -> Result<String, CrateRunError>;
}

/// Pembungkus biner git yang dikeraskan untuk repo tidak tepercaya (S-09, ADR-003).
#[derive(Debug, Clone)]
pub struct HardenedGit {
    pub empty_hooks_dir: PathBuf,
}

#[cfg(windows)]
fn configure_background_command(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_background_command(_cmd: &mut Command) {}

impl HardenedGit {
    pub fn new(empty_hooks_dir: PathBuf) -> Self {
        Self { empty_hooks_dir }
    }

    /// Membangun Command git dengan daftar argv keras S-09 dan lingkungan bersih tanpa GIT_*.
    pub fn hardened_command(&self, extra_args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        configure_background_command(&mut cmd);
        for (k, _) in std::env::vars() {
            if k.to_ascii_uppercase().starts_with("GIT_") {
                cmd.env_remove(k);
            }
        }
        let hooks = self.empty_hooks_dir.to_string_lossy().to_string();
        cmd.args([
            "-c",
            &format!("core.hooksPath={hooks}"),
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.file.allow=never",
            "-c",
            "core.sshCommand=ssh",
            "-c",
            "diff.external=",
            "--no-pager",
        ]);
        cmd.args(extra_args);
        cmd
    }

    fn run_in(&self, repo_dir: &Path, args: &[&str]) -> Result<String, CrateRunError> {
        let mut cmd = self.hardened_command(args);
        cmd.current_dir(repo_dir);
        let out = cmd
            .output()
            .map_err(|e| CrateRunError::Internal(format!("gagal menjalankan git: {e}")))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(CrateRunError::Internal(format!(
                "git gagal ({}): {}",
                out.status,
                stderr.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn version(&self) -> Result<String, CrateRunError> {
        let mut cmd = Command::new("git");
        configure_background_command(&mut cmd);
        let out = cmd
            .arg("--version")
            .output()
            .map_err(|e| CrateRunError::NotFound(format!("git tidak ditemukan: {e}")))?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

impl GitExecutor for HardenedGit {
    fn clone_untrusted(
        &self,
        clone_url: &str,
        target_dir: &Path,
        branch: Option<&str>,
    ) -> Result<(), CrateRunError> {
        if clone_url.starts_with('-') {
            return Err(CrateRunError::Validation(
                "clone_url tidak boleh diawali '-'".into(),
            ));
        }
        let target = target_dir.to_string_lossy().to_string();
        let mut args: Vec<&str> = vec!["clone", "--no-checkout"];
        if let Some(b) = branch {
            if b.starts_with('-') {
                return Err(CrateRunError::Validation(
                    "nama cabang tidak boleh diawali '-'".into(),
                ));
            }
            args.push("--branch");
            args.push(b);
        }
        args.push("--");
        args.push(clone_url);
        args.push(&target);

        let out = self
            .hardened_command(&args)
            .output()
            .map_err(|e| CrateRunError::Internal(format!("gagal clone: {e}")))?;
        if !out.status.success() {
            return Err(CrateRunError::Internal(format!(
                "git clone gagal: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        // Checkout terpisah setelah konfigurasi hooksPath dan fsmonitor dikunci.
        let _ = self.run_in(target_dir, &["checkout", "--no-recurse-submodules", "HEAD"]);
        Ok(())
    }

    fn status(&self, repo_dir: &Path) -> Result<GitStatusInfo, CrateRunError> {
        let branch = self
            .run_in(repo_dir, &["rev-parse", "--abbrev-ref", "HEAD"])
            .unwrap_or_else(|_| "HEAD".into())
            .trim()
            .to_string();
        let head = self
            .run_in(repo_dir, &["rev-parse", "--short", "HEAD"])
            .unwrap_or_else(|_| "0000000".into())
            .trim()
            .to_string();
        let porcelain = self.run_in(repo_dir, &["status", "--porcelain"])?;
        let changes = porcelain
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(ToString::to_string)
            .collect();
        Ok(GitStatusInfo {
            branch,
            head,
            changes,
        })
    }

    fn diff(&self, repo_dir: &Path, rel_path: Option<&str>) -> Result<String, CrateRunError> {
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv"];
        if let Some(p) = rel_path {
            if p.starts_with('-') {
                return Err(CrateRunError::Validation(
                    "path tidak boleh diawali '-'".into(),
                ));
            }
            args.push("--");
            args.push(p);
        }
        self.run_in(repo_dir, &args)
    }

    fn commit(
        &self,
        repo_dir: &Path,
        message: &str,
        paths: &[String],
    ) -> Result<String, CrateRunError> {
        if message.trim().is_empty() {
            return Err(CrateRunError::Validation(
                "pesan commit tidak boleh kosong".into(),
            ));
        }
        let mut add_args: Vec<&str> = vec!["add", "--"];
        if paths.is_empty() {
            add_args.push(".");
        } else {
            for p in paths {
                add_args.push(p.as_str());
            }
        }
        self.run_in(repo_dir, &add_args)?;
        self.run_in(repo_dir, &["commit", "-m", message])?;
        let hash = self.run_in(repo_dir, &["rev-parse", "--short", "HEAD"])?;
        Ok(hash.trim().to_string())
    }

    fn pull(&self, repo_dir: &Path) -> Result<String, CrateRunError> {
        self.run_in(repo_dir, &["pull", "--no-recurse-submodules", "--ff-only"])?;
        let hash = self.run_in(repo_dir, &["rev-parse", "--short", "HEAD"])?;
        Ok(hash.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn s09_malicious_hooks_and_fsmonitor_do_not_execute() {
        let base =
            std::env::temp_dir().join(format!("craterun-git-s09-{}", craterun_core::new_id()));
        let empty_hooks = base.join("empty-hooks");
        let repo = base.join("repo");
        let marker = base.join("pwned.marker");
        fs::create_dir_all(&empty_hooks).unwrap();
        fs::create_dir_all(&repo).unwrap();

        let init = Command::new("git")
            .args(["init"])
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(init.status.success());
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        let _ = Command::new("git")
            .args(["config", "user.email", "test@craterun.invalid"])
            .current_dir(&repo)
            .output();
        let _ = Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&repo)
            .output();
        let _ = Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&repo)
            .output();
        let _ = Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(&repo)
            .output();

        // Pasang core.fsmonitor berbahaya di .git/config repo asing.
        let _ = Command::new("git")
            .args([
                "config",
                "core.fsmonitor",
                &format!("touch {}", marker.display()),
            ])
            .current_dir(&repo)
            .output();

        let git = HardenedGit::new(empty_hooks);
        let st = git.status(&repo).unwrap();
        assert!(!st.head.is_empty());
        let _ = git.diff(&repo, None).unwrap();

        assert!(
            !marker.exists(),
            "S-09 gagal: core.fsmonitor mengeksekusi perintah!"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
