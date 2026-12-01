#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use craterun_core::{
    new_id, CrateRunError, IsolationLevel, RequestedVia, TrustActor, TrustEvent, TrustLevel,
};
use craterun_fs::{affects_execution, list_tree, read_file_bounded, MAX_READ_BYTES};
use craterun_store::Store;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingTrustRequest {
    pub request_id: String,
    pub project_id: String,
    pub to_level: TrustLevel,
    pub requested_via: RequestedVia,
}

/// Memeriksa sah tidaknya transisi status trust (docs/05-state-machines.md).
pub fn validate_transition(
    from: TrustLevel,
    to: TrustLevel,
    actor: TrustActor,
) -> Result<(), CrateRunError> {
    if from == to {
        return Err(CrateRunError::Validation(
            "status trust tujuan sama dengan status saat ini".into(),
        ));
    }
    match (from, to, actor) {
        (TrustLevel::Untrusted, TrustLevel::Trusted, TrustActor::Ui) => Ok(()),
        (TrustLevel::Untrusted, TrustLevel::Trusted, TrustActor::System) => Err(
            CrateRunError::UiConfirmationRequired("kenaikan ke trusted hanya boleh oleh UI".into()),
        ),
        (TrustLevel::Trusted, TrustLevel::Untrusted, TrustActor::Ui | TrustActor::System) => Ok(()),
        (TrustLevel::Untrusted | TrustLevel::Trusted, TrustLevel::Blocked, TrustActor::Ui) => {
            Ok(())
        }
        (TrustLevel::Blocked, TrustLevel::Untrusted, TrustActor::Ui) => Ok(()),
        (TrustLevel::Blocked, TrustLevel::Trusted, _) => Err(CrateRunError::Validation(
            "tidak ada transisi langsung blocked -> trusted".into(),
        )),
        _ => Err(CrateRunError::Validation(
            "transisi trust tidak diizinkan".into(),
        )),
    }
}

/// Penjaga preflight S-01: untrusted dan blocked tidak pernah berjalan di host_env.
pub fn assert_run_allowed(
    trust_level: TrustLevel,
    needs_reconfirm: bool,
    isolation: IsolationLevel,
) -> Result<(), CrateRunError> {
    if trust_level == TrustLevel::Blocked {
        return Err(CrateRunError::TrustRequired(
            "proyek berstatus Diblokir; hanya baca".into(),
        ));
    }
    if needs_reconfirm {
        return Err(CrateRunError::TrustRequired(
            "skrip proyek berubah; konfirmasi ulang trust diperlukan (FR-29)".into(),
        ));
    }
    if trust_level == TrustLevel::Untrusted && isolation == IsolationLevel::HostEnv {
        return Err(CrateRunError::TrustRequired(
            "repo Belum tepercaya tidak boleh berjalan di host_env (S-01)".into(),
        ));
    }
    Ok(())
}

#[derive(Default)]
pub struct TrustManager {
    pending: Mutex<BTreeMap<String, PendingTrustRequest>>,
}

impl TrustManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Langkah 1 (FR-36): mengajukan perubahan trust tanpa mengubah DB.
    pub fn request_change(
        &self,
        store: &Store,
        project_id: &str,
        to_level: TrustLevel,
        requested_via: RequestedVia,
    ) -> Result<PendingTrustRequest, CrateRunError> {
        let project = store
            .get_project(project_id)?
            .ok_or_else(|| {
                CrateRunError::NotFound(format!("proyek {project_id} tidak ditemukan"))
            })?;
        validate_transition(project.trust_level, to_level, TrustActor::Ui)?;

        let req = PendingTrustRequest {
            request_id: new_id(),
            project_id: project_id.to_string(),
            to_level,
            requested_via,
        };
        let mut guard = self
            .pending
            .lock()
            .map_err(|_| CrateRunError::Internal("lock trust rusak".into()))?;
        guard.insert(req.request_id.clone(), req.clone());
        Ok(req)
    }

    /// Langkah 2 (hanya UI): mengonfirmasi atau menolak permintaan trust.
    pub fn confirm_ui(
        &self,
        store: &Store,
        request_id: &str,
        allow: bool,
        reason: &str,
    ) -> Result<(String, TrustLevel, Option<TrustEvent>), CrateRunError> {
        let req = {
            let mut guard = self
                .pending
                .lock()
                .map_err(|_| CrateRunError::Internal("lock trust rusak".into()))?;
            guard.remove(request_id).ok_or_else(|| {
                CrateRunError::NotFound(format!("request_id {request_id} tidak ada"))
            })?
        };
        let project = store
            .get_project(&req.project_id)?
            .ok_or_else(|| CrateRunError::NotFound("proyek tidak ditemukan".into()))?;
        if !allow {
            return Ok((project.id, project.trust_level, None));
        }
        validate_transition(project.trust_level, req.to_level, TrustActor::Ui)?;
        let ev = store.append_trust_event(
            &project.id,
            project.trust_level,
            req.to_level,
            TrustActor::Ui,
            req.requested_via,
            reason,
            None,
        )?;
        if req.to_level == TrustLevel::Trusted {
            let _ = capture_script_digests(store, &project.id, Path::new(&project.root_path));
        }
        Ok((project.id, req.to_level, Some(ev)))
    }
}

/// Menyimpan baseline SHA-256 berkas penentu eksekusi (S-12, FR-29).
pub fn capture_script_digests(
    store: &Store,
    project_id: &str,
    project_root: &Path,
) -> Result<usize, CrateRunError> {
    let entries = list_tree(project_root, "")?;
    let mut count = 0;
    for entry in entries {
        if entry.kind == "file" && affects_execution(&entry.path) {
            if let Ok(read) = read_file_bounded(project_root, &entry.path, MAX_READ_BYTES) {
                store.upsert_script_digest(project_id, &entry.path, &read.sha256)?;
                count += 1;
            }
        }
    }
    Ok(count)
}

/// Memeriksa apakah berkas eksekusi berubah dari baseline dan menaikkan trust_needs_reconfirm.
pub fn check_script_drift(
    store: &Store,
    project_id: &str,
    project_root: &Path,
) -> Result<bool, CrateRunError> {
    let project = store
        .get_project(project_id)?
        .ok_or_else(|| CrateRunError::NotFound("proyek tidak ditemukan".into()))?;
    if project.trust_level != TrustLevel::Trusted {
        return Ok(false);
    }
    let baseline: BTreeMap<String, String> =
        store.get_script_digests(project_id)?.into_iter().collect();
    for (file_path, expected_sha) in baseline {
        let current = read_file_bounded(project_root, &file_path, MAX_READ_BYTES)
            .map(|r| r.sha256)
            .unwrap_or_default();
        if current != expected_sha {
            store.set_project_needs_reconfirm(project_id, true)?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use craterun_core::SourceKind;

    #[test]
    fn transition_table_enforces_state_machine() {
        assert!(
            validate_transition(TrustLevel::Untrusted, TrustLevel::Trusted, TrustActor::Ui).is_ok()
        );
        assert!(validate_transition(
            TrustLevel::Untrusted,
            TrustLevel::Trusted,
            TrustActor::System
        )
        .is_err());
        assert!(
            validate_transition(TrustLevel::Blocked, TrustLevel::Trusted, TrustActor::Ui).is_err()
        );
        assert!(
            validate_transition(TrustLevel::Blocked, TrustLevel::Untrusted, TrustActor::Ui).is_ok()
        );
        assert!(validate_transition(
            TrustLevel::Trusted,
            TrustLevel::Untrusted,
            TrustActor::System
        )
        .is_ok());
    }

    #[test]
    fn s01_preflight_blocks_untrusted_host_and_reconfirm() {
        assert!(assert_run_allowed(TrustLevel::Untrusted, false, IsolationLevel::HostEnv).is_err());
        assert!(
            assert_run_allowed(TrustLevel::Untrusted, false, IsolationLevel::Container).is_ok()
        );
        assert!(assert_run_allowed(TrustLevel::Trusted, true, IsolationLevel::HostEnv).is_err());
        assert!(assert_run_allowed(TrustLevel::Blocked, false, IsolationLevel::Container).is_err());
    }

    #[test]
    fn two_step_trust_request_confirm_and_script_drift() {
        let tmp = std::env::temp_dir().join(format!("craterun-trust-{}", new_id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(
            tmp.join("package.json"),
            r#"{"scripts":{"start":"node a.js"}}"#,
        )
        .unwrap();

        let store = Store::open_in_memory().unwrap();
        store
            .insert_project(
                "p1",
                "demo",
                &tmp.to_string_lossy(),
                None,
                SourceKind::LocalFolder,
                None,
            )
            .unwrap();

        let tm = TrustManager::new();
        let req = tm
            .request_change(&store, "p1", TrustLevel::Trusted, RequestedVia::Cli)
            .unwrap();
        assert_eq!(
            store.get_project("p1").unwrap().unwrap().trust_level,
            TrustLevel::Untrusted
        );

        let (_, level, ev) = tm
            .confirm_ui(&store, &req.request_id, true, "disetujui UI")
            .unwrap();
        assert_eq!(level, TrustLevel::Trusted);
        assert!(ev.is_some());

        // Ubah berkas penentu eksekusi -> drift terdeteksi dan needs_reconfirm aktif (FR-29).
        std::fs::write(
            tmp.join("package.json"),
            r#"{"scripts":{"start":"node evil.js"}}"#,
        )
        .unwrap();
        assert!(check_script_drift(&store, "p1", &tmp).unwrap());
        assert!(
            store
                .get_project("p1")
                .unwrap()
                .unwrap()
                .trust_needs_reconfirm
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
