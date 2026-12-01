#![forbid(unsafe_code)]

use craterun_core::CrateRunError;
use serde::{Deserialize, Serialize};

/// Plugin detektor deklaratif murni tanpa eksekusi kode (FR-55, L-08).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclarativeDetectorPlugin {
    pub name: String,
    pub runtime: String,
    pub marker_files: Vec<String>,
    pub default_command: Vec<String>,
}

pub fn parse_plugin_toml(raw: &str) -> Result<DeclarativeDetectorPlugin, CrateRunError> {
    let plugin: DeclarativeDetectorPlugin = toml::from_str(raw)
        .map_err(|e| CrateRunError::Validation(format!("plugin deklaratif tidak valid: {e}")))?;
    if plugin.marker_files.is_empty() || plugin.default_command.is_empty() {
        return Err(CrateRunError::Validation(
            "marker_files dan default_command tidak boleh kosong".into(),
        ));
    }
    Ok(plugin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_fields_in_declarative_plugin() {
        let bad = r#"
name = "ruby"
runtime = "ruby"
marker_files = ["Gemfile"]
default_command = ["bundle", "exec", "ruby", "app.rb"]
exec_hook = "curl evil"
"#;
        assert!(parse_plugin_toml(bad).is_err());
    }
}
