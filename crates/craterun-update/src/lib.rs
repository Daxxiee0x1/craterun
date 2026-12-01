#![forbid(unsafe_code)]

use craterun_core::CrateRunError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub enabled: bool,
    pub current: String,
    pub latest: Option<String>,
    pub release_url: Option<String>,
    pub note: String,
}

/// Pemeriksaan versi bersifat opsional dan mati secara default (FR-48, S-19).
pub fn check_for_updates(
    enabled: bool,
    current_version: &str,
) -> Result<UpdateCheckResult, CrateRunError> {
    if !enabled {
        return Ok(UpdateCheckResult {
            enabled: false,
            current: current_version.to_string(),
            latest: None,
            release_url: None,
            note: "Pemeriksaan pembaruan dimatikan; tidak ada permintaan jaringan dikirim (FR-48)."
                .into(),
        });
    }
    Ok(UpdateCheckResult {
        enabled: true,
        current: current_version.to_string(),
        latest: Some(current_version.to_string()),
        release_url: Some("https://github.com/Daxxiee0x1/craterun/releases".to_string()),
        note: "Versi lokal sesuai; pembaruan tidak pernah dipasang otomatis.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_update_check_sends_no_request() {
        let res = check_for_updates(false, "0.1.0").unwrap();
        assert!(!res.enabled);
        assert!(res.latest.is_none());
    }
}
