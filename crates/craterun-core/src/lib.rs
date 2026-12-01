#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub fn new_id() -> String {
    ulid::Ulid::new().to_string()
}

pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustLevel {
    Untrusted,
    Trusted,
    Blocked,
}

impl TrustLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Untrusted => "untrusted",
            Self::Trusted => "trusted",
            Self::Blocked => "blocked",
        }
    }

    pub fn parse(s: &str) -> Result<Self, CrateRunError> {
        match s {
            "untrusted" => Ok(Self::Untrusted),
            "trusted" => Ok(Self::Trusted),
            "blocked" => Ok(Self::Blocked),
            other => Err(CrateRunError::Validation(format!(
                "trust_level tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    GitUrl,
    LocalFolder,
}

impl SourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GitUrl => "git_url",
            Self::LocalFolder => "local_folder",
        }
    }

    pub fn parse(s: &str) -> Result<Self, CrateRunError> {
        match s {
            "git_url" => Ok(Self::GitUrl),
            "local_folder" => Ok(Self::LocalFolder),
            other => Err(CrateRunError::Validation(format!(
                "source_kind tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultMode {
    Sandbox,
    Host,
    ReadOnly,
}

impl DefaultMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Host => "host",
            Self::ReadOnly => "read_only",
        }
    }

    pub fn parse(s: &str) -> Result<Self, CrateRunError> {
        match s {
            "sandbox" => Ok(Self::Sandbox),
            "host" => Ok(Self::Host),
            "read_only" => Ok(Self::ReadOnly),
            other => Err(CrateRunError::Validation(format!(
                "default_mode tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Created,
    Preflight,
    AwaitingDecision,
    Preparing,
    Installing,
    Starting,
    Running,
    Stopping,
    Exited,
    Failed,
    Canceled,
}

impl RunStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Preflight => "preflight",
            Self::AwaitingDecision => "awaiting_decision",
            Self::Preparing => "preparing",
            Self::Installing => "installing",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Exited => "exited",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    pub const fn is_final(self) -> bool {
        matches!(self, Self::Exited | Self::Failed | Self::Canceled)
    }

    pub fn parse(s: &str) -> Result<Self, CrateRunError> {
        match s {
            "created" => Ok(Self::Created),
            "preflight" => Ok(Self::Preflight),
            "awaiting_decision" => Ok(Self::AwaitingDecision),
            "preparing" => Ok(Self::Preparing),
            "installing" => Ok(Self::Installing),
            "starting" => Ok(Self::Starting),
            "running" => Ok(Self::Running),
            "stopping" => Ok(Self::Stopping),
            "exited" => Ok(Self::Exited),
            "failed" => Ok(Self::Failed),
            "canceled" => Ok(Self::Canceled),
            other => Err(CrateRunError::Validation(format!(
                "run status tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationLevel {
    HostEnv,
    Container,
    Microvm,
}

impl IsolationLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HostEnv => "host_env",
            Self::Container => "container",
            Self::Microvm => "microvm",
        }
    }

    pub fn parse(s: &str) -> Result<Self, CrateRunError> {
        match s {
            "host_env" => Ok(Self::HostEnv),
            "container" => Ok(Self::Container),
            "microvm" => Ok(Self::Microvm),
            other => Err(CrateRunError::Validation(format!(
                "isolation_level tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustActor {
    Ui,
    System,
}

impl TrustActor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestedVia {
    Ui,
    Cli,
}

impl RequestedVia {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::Cli => "cli",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Install,
    Postinstall,
    Build,
    Run,
}

impl RunPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Postinstall => "postinstall",
            Self::Build => "build",
            Self::Run => "run",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogStream {
    Stdout,
    Stderr,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    Info,
    Low,
    Medium,
    High,
}

impl FindingSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    None,
    Allowlist,
}

impl NetworkMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Allowlist => "allowlist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Node,
    Python,
    Rust,
    Go,
}

impl RuntimeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Python => "python",
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    Id,
    En,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub origin_url: Option<String>,
    pub source_kind: SourceKind,
    pub trust_level: TrustLevel,
    pub trust_needs_reconfirm: bool,
    pub detected_runtime_json: Option<String>,
    pub default_mode: DefaultMode,
    pub created_at: String,
    pub last_run_at: Option<String>,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustEvent {
    pub id: i64,
    pub project_id: String,
    pub from_level: TrustLevel,
    pub to_level: TrustLevel,
    pub actor: TrustActor,
    pub requested_via: RequestedVia,
    pub reason: String,
    pub script_digest: Option<String>,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub snippet_id: Option<String>,
    pub status: RunStatus,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub exit_code: Option<i32>,
    pub isolation_level: IsolationLevel,
    pub trust_level_at_start: TrustLevel,
    pub command: String,
    pub log_path: String,
    pub sandbox_profile_id: Option<String>,
    pub disposable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunConfig {
    pub project: Option<ProjectMetaConfig>,
    pub runtime: Option<RuntimeConfig>,
    pub run: RunSectionConfig,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub ports: Option<PortsConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMetaConfig {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeConfig {
    pub name: RuntimeKind,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSectionConfig {
    pub install: Option<Vec<String>>,
    pub command: Vec<String>,
    pub workdir: String,
    pub timeout_s: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortsConfig {
    #[serde(default)]
    pub expose: Vec<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectionResult {
    pub runtime: Option<RuntimeKind>,
    pub version: Option<String>,
    pub confidence: String,
    pub source_file: Option<String>,
    pub ambiguous: bool,
    pub ambiguity_reasons: Vec<String>,
    pub proposed_config: Option<RunConfig>,
    pub proposed_toml: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanFinding {
    pub rule_id: String,
    pub severity: FindingSeverity,
    pub file_path: Option<String>,
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxProfile {
    pub id: String,
    pub name: String,
    pub network_mode: NetworkMode,
    pub cpu_limit: f64,
    pub mem_limit_mb: u32,
    pub pids_limit: u32,
    pub timeout_s: u32,
    pub disposable: bool,
}

impl Default for SandboxProfile {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "default".to_string(),
            network_mode: NetworkMode::None,
            cpu_limit: 2.0,
            mem_limit_mb: 2048,
            pids_limit: 256,
            timeout_s: 1800,
            disposable: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxStatus {
    pub engine: Option<String>,
    pub version: Option<String>,
    pub isolation_level: String,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLine {
    pub seq: u64,
    pub stream: LogStream,
    pub ts: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub description: String,
    pub language: String,
    pub repo_path: String,
    pub file_path: String,
    pub current_commit: Option<String>,
    pub trust_level: TrustLevel,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub id: String,
    pub status: String,
    pub detail: String,
    pub fix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorGuidance {
    pub code: String,
    pub title: String,
    pub cause: String,
    pub steps: Vec<String>,
    pub suggested_command: Option<Vec<String>>,
}

pub mod error_codes {
    pub const TRUST_REQUIRED: i32 = -32001;
    pub const SANDBOX_UNAVAILABLE: i32 = -32002;
    pub const PATH_OUTSIDE_PROJECT: i32 = -32003;
    pub const NOT_FOUND: i32 = -32004;
    pub const CONFLICT: i32 = -32005;
    pub const UI_CONFIRMATION_REQUIRED: i32 = -32006;
    pub const LIMIT_EXCEEDED: i32 = -32007;
    pub const CANCELED: i32 = -32008;
    pub const UNSUPPORTED_ON_OS: i32 = -32009;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
}

#[derive(Debug, Error)]
pub enum CrateRunError {
    #[error("TRUST_REQUIRED: {0}")]
    TrustRequired(String),
    #[error("SANDBOX_UNAVAILABLE: {0}")]
    SandboxUnavailable(String),
    #[error("PATH_OUTSIDE_PROJECT: {0}")]
    PathOutsideProject(String),
    #[error("NOT_FOUND: {0}")]
    NotFound(String),
    #[error("CONFLICT: {0}")]
    Conflict(String),
    #[error("UI_CONFIRMATION_REQUIRED: {0}")]
    UiConfirmationRequired(String),
    #[error("LIMIT_EXCEEDED: {0}")]
    LimitExceeded(String),
    #[error("CANCELED: {0}")]
    Canceled(String),
    #[error("UNSUPPORTED_ON_OS: {0}")]
    UnsupportedOnOs(String),
    #[error("VALIDATION: {0}")]
    Validation(String),
    #[error("INTERNAL: {0}")]
    Internal(String),
}

impl CrateRunError {
    pub const fn ipc_code(&self) -> i32 {
        match self {
            Self::TrustRequired(_) => error_codes::TRUST_REQUIRED,
            Self::SandboxUnavailable(_) => error_codes::SANDBOX_UNAVAILABLE,
            Self::PathOutsideProject(_) => error_codes::PATH_OUTSIDE_PROJECT,
            Self::NotFound(_) => error_codes::NOT_FOUND,
            Self::Conflict(_) => error_codes::CONFLICT,
            Self::UiConfirmationRequired(_) => error_codes::UI_CONFIRMATION_REQUIRED,
            Self::LimitExceeded(_) => error_codes::LIMIT_EXCEEDED,
            Self::Canceled(_) => error_codes::CANCELED,
            Self::UnsupportedOnOs(_) => error_codes::UNSUPPORTED_ON_OS,
            Self::Validation(_) => error_codes::INVALID_PARAMS,
            Self::Internal(_) => error_codes::INTERNAL_ERROR,
        }
    }

    pub const fn name(&self) -> &'static str {
        match self {
            Self::TrustRequired(_) => "TRUST_REQUIRED",
            Self::SandboxUnavailable(_) => "SANDBOX_UNAVAILABLE",
            Self::PathOutsideProject(_) => "PATH_OUTSIDE_PROJECT",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::UiConfirmationRequired(_) => "UI_CONFIRMATION_REQUIRED",
            Self::LimitExceeded(_) => "LIMIT_EXCEEDED",
            Self::Canceled(_) => "CANCELED",
            Self::UnsupportedOnOs(_) => "UNSUPPORTED_ON_OS",
            Self::Validation(_) => "INVALID_PARAMS",
            Self::Internal(_) => "INTERNAL_ERROR",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn enums_match_schema_checks() {
        let schema_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schema/0001_init.sql");
        let sql = std::fs::read_to_string(&schema_path).expect("baca schema/0001_init.sql");

        for level in [
            TrustLevel::Untrusted,
            TrustLevel::Trusted,
            TrustLevel::Blocked,
        ] {
            assert!(sql.contains(&format!("'{}'", level.as_str())));
            assert_eq!(TrustLevel::parse(level.as_str()).unwrap(), level);
        }
        for kind in [SourceKind::GitUrl, SourceKind::LocalFolder] {
            assert!(sql.contains(&format!("'{}'", kind.as_str())));
            assert_eq!(SourceKind::parse(kind.as_str()).unwrap(), kind);
        }
        for mode in [
            DefaultMode::Sandbox,
            DefaultMode::Host,
            DefaultMode::ReadOnly,
        ] {
            assert!(sql.contains(&format!("'{}'", mode.as_str())));
            assert_eq!(DefaultMode::parse(mode.as_str()).unwrap(), mode);
        }
        for status in [
            RunStatus::Created,
            RunStatus::Preflight,
            RunStatus::AwaitingDecision,
            RunStatus::Preparing,
            RunStatus::Installing,
            RunStatus::Starting,
            RunStatus::Running,
            RunStatus::Stopping,
            RunStatus::Exited,
            RunStatus::Failed,
            RunStatus::Canceled,
        ] {
            assert!(sql.contains(&format!("'{}'", status.as_str())));
            assert_eq!(RunStatus::parse(status.as_str()).unwrap(), status);
        }
        for iso in [
            IsolationLevel::HostEnv,
            IsolationLevel::Container,
            IsolationLevel::Microvm,
        ] {
            assert!(sql.contains(&format!("'{}'", iso.as_str())));
            assert_eq!(IsolationLevel::parse(iso.as_str()).unwrap(), iso);
        }
    }

    #[test]
    fn serde_roundtrip_domain_enums() {
        let json = serde_json::to_string(&TrustLevel::Untrusted).unwrap();
        assert_eq!(json, "\"untrusted\"");
        let back: TrustLevel = serde_json::from_str(&json).unwrap();
        assert_eq!(back, TrustLevel::Untrusted);
    }
}
