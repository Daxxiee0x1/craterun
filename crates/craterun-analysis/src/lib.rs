#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const ANALYSIS_BOUNDARY_NOTE: &str =
    "Laporan pengamatan perilaku dibatasi oleh lingkungan OS; hasil bukan bukti bebas risiko atau berbahaya (FR-54).";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BehaviorObservationReport {
    pub run_id: String,
    pub os: String,
    pub network_attempts: Vec<String>,
    pub outside_workspace_reads: Vec<String>,
    pub child_processes: Vec<String>,
    pub limitation_note: String,
}

impl BehaviorObservationReport {
    pub fn empty(run_id: impl Into<String>) -> Self {
        Self {
            run_id: run_id.into(),
            os: std::env::consts::OS.to_string(),
            network_attempts: Vec::new(),
            outside_workspace_reads: Vec::new(),
            child_processes: Vec::new(),
            limitation_note: ANALYSIS_BOUNDARY_NOTE.to_string(),
        }
    }
}
