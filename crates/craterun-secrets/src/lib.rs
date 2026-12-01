#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::Mutex;

use craterun_core::CrateRunError;

pub trait KeychainBackend: Send + Sync {
    fn set(&self, account: &str, value: &str) -> Result<(), CrateRunError>;
    fn get_for_injection(&self, account: &str) -> Result<Option<String>, CrateRunError>;
    fn delete(&self, account: &str) -> Result<(), CrateRunError>;
}

#[derive(Default)]
pub struct MemoryKeychain {
    entries: Mutex<BTreeMap<String, String>>,
}

impl MemoryKeychain {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeychainBackend for MemoryKeychain {
    fn set(&self, account: &str, value: &str) -> Result<(), CrateRunError> {
        if account.trim().is_empty() {
            return Err(CrateRunError::Validation("akun keychain kosong".into()));
        }
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| CrateRunError::Internal("lock keychain rusak".into()))?;
        guard.insert(account.to_string(), value.to_string());
        Ok(())
    }

    fn get_for_injection(&self, account: &str) -> Result<Option<String>, CrateRunError> {
        let guard = self
            .entries
            .lock()
            .map_err(|_| CrateRunError::Internal("lock keychain rusak".into()))?;
        Ok(guard.get(account).cloned())
    }

    fn delete(&self, account: &str) -> Result<(), CrateRunError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| CrateRunError::Internal("lock keychain rusak".into()))?;
        guard.remove(account);
        Ok(())
    }
}

/// Validasi nama variabel rahasia sebelum dimasukkan ke secret_refs (S-08, FR-10).
pub fn validate_secret_name(name: &str) -> Result<(), CrateRunError> {
    let mut chars = name.chars();
    let first = chars
        .next()
        .ok_or_else(|| CrateRunError::Validation("nama rahasia tidak boleh kosong".into()))?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(CrateRunError::Validation(
            "nama rahasia harus diawali huruf ASCII atau '_'".into(),
        ));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(CrateRunError::Validation(
            "nama rahasia hanya boleh memuat huruf ASCII, angka, atau '_'".into(),
        ));
    }
    Ok(())
}

pub fn keychain_account(project_id: &str, name: &str) -> String {
    format!("craterun/{project_id}/{name}")
}

/// Penyamaran nilai rahasia pada log proses (S-08, best-effort).
#[derive(Debug, Default, Clone)]
pub struct SecretMasker {
    values: Vec<String>,
}

impl SecretMasker {
    pub fn new(values: Vec<String>) -> Self {
        let mut clean: Vec<String> = values.into_iter().filter(|v| !v.is_empty()).collect();
        // Nilai lebih panjang disamarkan lebih dulu agar substring tidak memecah penggantian.
        clean.sort_by_key(|v| std::cmp::Reverse(v.len()));
        Self { values: clean }
    }

    pub fn mask(&self, line: &str) -> String {
        let mut out = line.to_string();
        for val in &self.values {
            if out.contains(val.as_str()) {
                out = out.replace(val.as_str(), "***");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canary_secret_is_masked_in_log_output() {
        let kc = MemoryKeychain::new();
        let acct = keychain_account("p1", "API_TOKEN");
        kc.set(&acct, "CANARY_SECRET_9911").unwrap();
        let val = kc.get_for_injection(&acct).unwrap().unwrap();
        let masker = SecretMasker::new(vec![val]);
        let masked = masker.mask("stdout: token=CANARY_SECRET_9911 ok");
        assert!(!masked.contains("CANARY_SECRET_9911"));
        assert_eq!(masked, "stdout: token=*** ok");
    }

    #[test]
    fn secret_name_validation_matches_db_glob() {
        assert!(validate_secret_name("API_KEY").is_ok());
        assert!(validate_secret_name("_TOKEN_1").is_ok());
        assert!(validate_secret_name("1BAD").is_err());
        assert!(validate_secret_name("A;DROP").is_err());
    }
}
