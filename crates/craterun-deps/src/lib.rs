#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const DEPS_DISCLAIMER: &str =
    "Temuan dependensi untuk diperiksa, bukan jaminan bebas kerentanan (FR-53).";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyComponent {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SbomExport {
    pub format: String,
    pub disclaimer: String,
    pub components: Vec<DependencyComponent>,
}

impl SbomExport {
    pub fn new(components: Vec<DependencyComponent>) -> Self {
        Self {
            format: "craterun-sbom-v1".to_string(),
            disclaimer: DEPS_DISCLAIMER.to_string(),
            components,
        }
    }
}
