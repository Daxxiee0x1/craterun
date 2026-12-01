#![forbid(unsafe_code)]

use craterun_core::CrateRunError;
use serde::{Deserialize, Serialize};

pub const AI_ANALYSIS_DISCLAIMER: &str = "Bantuan analisis, bukan jaminan keamanan.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProtocol {
    OpenaiCompatible,
    AnthropicCompatible,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub id: String,
    pub name: String,
    pub protocol: AiProtocol,
    pub base_url: String,
    pub model: String,
}

/// Validasi endpoint AI (FR-15, FR-19): memperingatkan http:// ke host non-localhost.
pub fn validate_provider_url(base_url: &str) -> Result<Option<String>, CrateRunError> {
    let lower = base_url.trim().to_ascii_lowercase();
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
            "Peringatan FR-19: endpoint http:// ke host non-localhost tidak terenkripsi.".into(),
        ));
    }
    Err(CrateRunError::Validation(
        "base_url penyedia AI harus diawali https:// atau http://".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_on_non_localhost_http() {
        assert!(validate_provider_url("http://localhost:11434")
            .unwrap()
            .is_none());
        assert!(validate_provider_url("http://remote.example/v1")
            .unwrap()
            .is_some());
        assert!(validate_provider_url("ftp://bad").is_err());
    }
}
