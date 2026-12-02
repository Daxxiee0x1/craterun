#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use craterun_core::{CrateRunError, RuntimeKind, TrustLevel};

#[derive(Debug, Clone)]
pub struct EnvPlan {
    pub runtime: RuntimeKind,
    pub version: Option<String>,
    pub cache_env: BTreeMap<String, String>,
    pub wrapper_argv: Vec<String>,
}

pub trait RuntimeEnvManager: Send + Sync {
    fn probe_mise(&self) -> Option<String>;
    fn prepare_trusted_env(
        &self,
        trust: TrustLevel,
        runtime: RuntimeKind,
        version: Option<&str>,
        shared_cache_dir: &Path,
    ) -> Result<EnvPlan, CrateRunError>;
}

#[derive(Debug, Default, Clone)]
pub struct MiseManager;

#[cfg(windows)]
fn configure_background_command(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_background_command(_cmd: &mut Command) {}

impl RuntimeEnvManager for MiseManager {
    fn probe_mise(&self) -> Option<String> {
        let mut cmd = Command::new("mise");
        configure_background_command(&mut cmd);
        let out = cmd.arg("--version").output().ok()?;
        if out.status.success() {
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            None
        }
    }

    fn prepare_trusted_env(
        &self,
        trust: TrustLevel,
        runtime: RuntimeKind,
        version: Option<&str>,
        shared_cache_dir: &Path,
    ) -> Result<EnvPlan, CrateRunError> {
        if trust != TrustLevel::Trusted {
            return Err(CrateRunError::TrustRequired(
                "environment host mise hanya untuk proyek berstatus Tepercaya (S-01)".into(),
            ));
        }
        let mut cache_env = BTreeMap::new();
        let cache_root: PathBuf = shared_cache_dir.to_path_buf();
        match runtime {
            RuntimeKind::Node => {
                cache_env.insert(
                    "npm_config_cache".into(),
                    cache_root.join("npm").to_string_lossy().to_string(),
                );
            }
            RuntimeKind::Python => {
                cache_env.insert(
                    "PIP_CACHE_DIR".into(),
                    cache_root.join("pip").to_string_lossy().to_string(),
                );
            }
            RuntimeKind::Rust => {
                cache_env.insert(
                    "CARGO_HOME".into(),
                    cache_root.join("cargo").to_string_lossy().to_string(),
                );
            }
            RuntimeKind::Go => {
                cache_env.insert(
                    "GOMODCACHE".into(),
                    cache_root.join("gomod").to_string_lossy().to_string(),
                );
            }
        }
        let spec = match version {
            Some(v) => format!("{}@{v}", runtime.as_str()),
            None => runtime.as_str().to_string(),
        };
        let wrapper_argv = vec!["mise".into(), "exec".into(), spec, "--".into()];
        Ok(EnvPlan {
            runtime,
            version: version.map(ToString::to_string),
            cache_env,
            wrapper_argv,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_host_env_for_untrusted_projects() {
        let mgr = MiseManager;
        let err = mgr.prepare_trusted_env(
            TrustLevel::Untrusted,
            RuntimeKind::Node,
            Some("20"),
            Path::new("/tmp/cache"),
        );
        assert!(matches!(err, Err(CrateRunError::TrustRequired(_))));
    }

    #[test]
    fn two_trusted_projects_share_cache_path() {
        let mgr = MiseManager;
        let a = mgr
            .prepare_trusted_env(
                TrustLevel::Trusted,
                RuntimeKind::Node,
                Some("20"),
                Path::new("/tmp/shared-cache"),
            )
            .unwrap();
        let b = mgr
            .prepare_trusted_env(
                TrustLevel::Trusted,
                RuntimeKind::Node,
                Some("20"),
                Path::new("/tmp/shared-cache"),
            )
            .unwrap();
        assert_eq!(
            a.cache_env.get("npm_config_cache"),
            b.cache_env.get("npm_config_cache")
        );
    }
}
