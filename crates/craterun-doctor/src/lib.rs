#![forbid(unsafe_code)]

use std::process::Command;

use craterun_core::DoctorCheck;
use craterun_env::{MiseManager, RuntimeEnvManager};
use craterun_os::redact_personal_info;
use craterun_sandbox::{ContainerEngine, SystemContainerEngine};

/// Pemeriksaan sistem hanya-baca (FR-50, T-028). Tidak mengubah sistem dan tidak mengirim data.
pub fn run_doctor() -> Vec<DoctorCheck> {
    let mut checks = Vec::new();

    let sb = SystemContainerEngine.status();
    checks.push(DoctorCheck {
        id: "sandbox_engine".into(),
        status: if sb.available { "ok".into() } else { "warning".into() },
        detail: match (&sb.engine, &sb.version) {
            (Some(e), Some(v)) => format!("{e}: {v} ({})", sb.isolation_level),
            _ => sb
                .reason
                .unwrap_or_else(|| "Podman/Docker tidak terdeteksi".into()),
        },
        fix: if sb.available {
            "Tidak diperlukan tindakan.".into()
        } else {
            "Pasang Podman (rootless disarankan di Linux) atau Docker untuk menjalankan repo Belum tepercaya.".into()
        },
    });

    let mise = MiseManager.probe_mise();
    checks.push(DoctorCheck {
        id: "mise".into(),
        status: if mise.is_some() {
            "ok".into()
        } else {
            "warning".into()
        },
        detail: mise
            .clone()
            .unwrap_or_else(|| "mise tidak terdeteksi di PATH".into()),
        fix: if mise.is_some() {
            "Tidak diperlukan tindakan.".into()
        } else {
            "Pasang mise (https://mise.jdx.dev) untuk environment proyek Tepercaya.".into()
        },
    });

    let mut git_cmd = Command::new("git");
    craterun_os::configure_background_command(&mut git_cmd);
    let git_ver = git_cmd
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    checks.push(DoctorCheck {
        id: "git".into(),
        status: if git_ver.is_some() {
            "ok".into()
        } else {
            "error".into()
        },
        detail: git_ver
            .clone()
            .unwrap_or_else(|| "git tidak ditemukan di PATH".into()),
        fix: if git_ver.is_some() {
            "Tidak diperlukan tindakan.".into()
        } else {
            "Pasang git karena CrateRun memakai git sebagai satu-satunya backend versi.".into()
        },
    });

    checks.push(DoctorCheck {
        id: "isolation_level".into(),
        status: "info".into(),
        detail: format!("OS: {} / arch: {} / isolasi: {}", std::env::consts::OS, std::env::consts::ARCH, sb.isolation_level),
        fix: "Kontainer mengurangi risiko tetapi berbagi kernel host (atau VM Linux di macOS/Windows).".into(),
    });

    checks
}

pub fn format_redacted_report(checks: &[DoctorCheck]) -> String {
    let mut lines = vec!["CrateRun Doctor Report (path dan nama pengguna disamarkan)".to_string()];
    for c in checks {
        lines.push(format!(
            "- [{}] {}: {} | saran: {}",
            c.status, c.id, c.detail, c.fix
        ));
    }
    redact_personal_info(&lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_returns_actionable_checks_and_redacts_home() {
        let checks = run_doctor();
        assert!(checks.len() >= 4);
        for c in &checks {
            assert!(!c.fix.is_empty());
        }
        let report = format_redacted_report(&checks);
        for var in ["HOME", "USERPROFILE"] {
            if let Ok(home) = std::env::var(var) {
                assert!(!report.contains(&home));
            }
        }
    }
}
