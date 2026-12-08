#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use craterun_core::{
    CrateRunError, DetectionResult, ErrorGuidance, PortsConfig, ProjectMetaConfig, RunConfig,
    RunPhase, RunSectionConfig, RuntimeConfig, RuntimeKind,
};
use serde::{Deserialize, Serialize};

pub const MAX_TOML_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NormalizedRepo {
    Remote {
        kind: String,
        host: String,
        path: String,
        clone_url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ref_name: Option<String>,
    },
    LocalPath {
        kind: String,
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoUrlError {
    pub code: &'static str,
    pub message: String,
}

/// Normalisasi input URL/path repo sesuai UX-07 / FR-01 dan testdata/vectors/repo_url.json.
pub fn normalize_repo_input(raw: &str) -> Result<NormalizedRepo, RepoUrlError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(err("empty", "alamat repo kosong"));
    }
    if s.starts_with('-') {
        return Err(err("looks_like_option", "alamat tidak boleh diawali '-'"));
    }
    let first_seg = s.split('/').next().unwrap_or(s);
    if s.starts_with("ext::") || s.starts_with("fd::") || first_seg.contains("::") {
        return Err(err(
            "unsupported_transport",
            "transport git tidak diizinkan",
        ));
    }
    let b = s.as_bytes();
    let is_win_drive = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'/' || b[2] == b'\\');
    if is_win_drive
        || s.starts_with('/')
        || s.starts_with("~/")
        || s.starts_with("~\\")
        || s.starts_with("\\\\")
    {
        if s.contains('\0') {
            return Err(err("invalid_characters", "karakter NUL ditolak"));
        }
        return Ok(NormalizedRepo::LocalPath {
            kind: "local_path".into(),
            path: s.to_string(),
        });
    }
    if s.to_ascii_lowercase().starts_with("file:") {
        return Err(err("unsupported_scheme", "skema file: tidak diizinkan"));
    }

    // Bentuk SCP-like: git@host:org/repo(.git)
    if let Some((user_host, path)) = parse_scp_like(s) {
        let (user, host) = user_host;
        return finish_remote("ssh", &host.to_ascii_lowercase(), path, Some(user));
    }

    // Bentuk URL eksplisit: scheme://...
    if let Some(pos) = s.find("://") {
        let scheme_raw = &s[..pos];
        if is_valid_scheme(scheme_raw) {
            let scheme = scheme_raw.to_ascii_lowercase();
            if !matches!(scheme.as_str(), "https" | "http" | "ssh") {
                return Err(err("unsupported_scheme", "skema URL tidak didukung"));
            }
            let rest = &s[pos + 3..];
            let (auth, tail) = match rest.find('/') {
                Some(idx) => (&rest[..idx], &rest[idx + 1..]),
                None => (rest, ""),
            };
            let (user, hostport) = if let Some((u, h)) = auth.rsplit_once('@') {
                if scheme != "ssh" || u.contains(':') {
                    return Err(err("credentials_in_url", "kredensial di dalam URL ditolak"));
                }
                (Some(u), h)
            } else {
                (None, auth)
            };
            let host = hostport.to_ascii_lowercase();
            if scheme == "http" && !is_localhost_host(&host) {
                return Err(err(
                    "insecure_scheme",
                    "http:// hanya diizinkan untuk localhost atau 127.0.0.1",
                ));
            }
            let kind = if scheme == "ssh" { "ssh" } else { &scheme };
            return finish_remote(kind, &host, tail, user);
        }
    }

    // Tanpa skema: host/org/repo
    let (host, tail) = match s.find('/') {
        Some(idx) => (&s[..idx], &s[idx + 1..]),
        None => (s, ""),
    };
    if !host.contains('.') {
        return Err(err("unrecognized", "format alamat repo tidak dikenali"));
    }
    finish_remote("https", &host.to_ascii_lowercase(), tail, None)
}

fn err(code: &'static str, msg: &str) -> RepoUrlError {
    RepoUrlError {
        code,
        message: msg.to_string(),
    }
}

fn parse_scp_like(s: &str) -> Option<((&str, &str), &str)> {
    let (left, right) = s.split_once(':')?;
    if right.starts_with("//") {
        return None;
    }
    let (user, host) = left.split_once('@')?;
    if user.is_empty()
        || host.is_empty()
        || !user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return None;
    }
    Some(((user, host), right))
}

fn is_valid_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn is_localhost_host(host: &str) -> bool {
    let (h, port) = match host.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host, None),
    };
    let host_ok = h == "localhost" || h == "127.0.0.1";
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    host_ok && port_ok
}

fn is_valid_host(host: &str) -> bool {
    let (h, port) = match host.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host, None),
    };
    if let Some(p) = port {
        if p.is_empty() || p.len() > 5 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    if h.is_empty() || h.len() > 253 {
        return false;
    }
    let bytes = h.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'.' || *b == b'-')
}

fn has_bad_path_char(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_whitespace()
            || (c as u32) < 0x20
            || matches!(
                c,
                '|' | ';' | '&' | '$' | '`' | '<' | '>' | '"' | '\'' | '\\' | '(' | ')' | '{' | '}'
            )
    })
}

fn split_web_tree_ref(path: &str) -> (&str, Option<&str>) {
    for marker in ["/-/tree/", "/-/blob/", "/tree/", "/blob/"] {
        if let Some(idx) = path.find(marker) {
            let base = &path[..idx];
            let rest = &path[idx + marker.len()..];
            let ref_name = rest.split('/').next().unwrap_or("");
            if !ref_name.is_empty() {
                return (base, Some(ref_name));
            }
        }
    }
    (path, None)
}

fn finish_remote(
    kind: &str,
    host: &str,
    raw_path: &str,
    user: Option<&str>,
) -> Result<NormalizedRepo, RepoUrlError> {
    if !is_valid_host(host) {
        return Err(err("invalid_host", "host URL tidak valid"));
    }
    let no_query = raw_path
        .split('?')
        .next()
        .unwrap_or(raw_path)
        .split('#')
        .next()
        .unwrap_or(raw_path);
    let (base_path, ref_name) = split_web_tree_ref(no_query);
    let trimmed = base_path.trim_matches('/');
    let stripped = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    if has_bad_path_char(stripped) || stripped.split('/').any(|seg| seg == "..") {
        return Err(err("invalid_characters", "path memuat karakter terlarang"));
    }
    let parts: Vec<&str> = stripped.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return Err(err("missing_repo", "path repo harus memuat org/repo"));
    }
    let clean_path = parts.join("/");
    let clone_url = if kind == "ssh" {
        format!("ssh://{}@{}/{clean_path}.git", user.unwrap_or("git"), host)
    } else {
        format!("{kind}://{host}/{clean_path}.git")
    };
    Ok(NormalizedRepo::Remote {
        kind: kind.to_string(),
        host: host.to_string(),
        path: clean_path,
        clone_url,
        ref_name: ref_name.map(ToString::to_string),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigValidationError {
    pub path: String,
    pub code: String,
    pub message: String,
}

/// Parser dan validator ketat .craterun.toml (docs/12-run-config.md, ADR-003).
pub fn parse_and_validate_craterun_toml(
    raw: &str,
) -> Result<RunConfig, Vec<ConfigValidationError>> {
    if raw.len() > MAX_TOML_BYTES {
        return Err(vec![ConfigValidationError {
            path: "/".into(),
            code: "LIMIT_EXCEEDED".into(),
            message: "ukuran .craterun.toml melebihi batas 64 KiB".into(),
        }]);
    }
    let val: toml::Value = toml::from_str(raw).map_err(|e| {
        vec![ConfigValidationError {
            path: "/".into(),
            code: "TOML_SYNTAX".into(),
            message: format!("sintaks TOML tidak valid: {e}"),
        }]
    })?;

    let mut errors = Vec::new();
    let Some(root) = val.as_table() else {
        return Err(vec![ConfigValidationError {
            path: "/".into(),
            code: "INVALID_ROOT".into(),
            message: "akar .craterun.toml harus berupa tabel".into(),
        }]);
    };

    for key in root.keys() {
        if !matches!(
            key.as_str(),
            "project" | "runtime" | "run" | "env" | "ports"
        ) {
            errors.push(ConfigValidationError {
                path: format!("/{key}"),
                code: "UNKNOWN_KEY".into(),
                message: format!("kunci tingkat atas '{key}' tidak dikenal"),
            });
        }
    }

    let project = parse_project_section(root.get("project"), &mut errors);
    let runtime = parse_runtime_section(root.get("runtime"), &mut errors);
    let run = parse_run_section(root.get("run"), &mut errors);
    let env = parse_env_section(root.get("env"), &mut errors);
    let ports = parse_ports_section(root.get("ports"), &mut errors);

    if !errors.is_empty() {
        return Err(errors);
    }

    Ok(RunConfig {
        project,
        runtime,
        run: run.expect("run wajib ada bila tanpa error"),
        env,
        ports,
    })
}

fn parse_project_section(
    v: Option<&toml::Value>,
    errors: &mut Vec<ConfigValidationError>,
) -> Option<ProjectMetaConfig> {
    let table = v?.as_table().or_else(|| {
        errors.push(ConfigValidationError {
            path: "/project".into(),
            code: "TYPE_MISMATCH".into(),
            message: "[project] harus berupa tabel".into(),
        });
        None
    })?;
    for k in table.keys() {
        if !matches!(k.as_str(), "name" | "description") {
            errors.push(ConfigValidationError {
                path: format!("/project/{k}"),
                code: "UNKNOWN_KEY".into(),
                message: format!("kunci '{k}' tidak dikenal di [project]"),
            });
        }
    }
    let name = table
        .get("name")
        .and_then(|x| x.as_str())
        .map(ToString::to_string);
    if let Some(n) = &name {
        if n.is_empty() || n.len() > 100 {
            errors.push(ConfigValidationError {
                path: "/project/name".into(),
                code: "INVALID_LENGTH".into(),
                message: "project.name harus 1..100 karakter".into(),
            });
        }
    }
    let description = table
        .get("description")
        .and_then(|x| x.as_str())
        .map(ToString::to_string);
    Some(ProjectMetaConfig { name, description })
}

fn parse_runtime_section(
    v: Option<&toml::Value>,
    errors: &mut Vec<ConfigValidationError>,
) -> Option<RuntimeConfig> {
    let table = v?.as_table().or_else(|| {
        errors.push(ConfigValidationError {
            path: "/runtime".into(),
            code: "TYPE_MISMATCH".into(),
            message: "[runtime] harus berupa tabel".into(),
        });
        None
    })?;
    for k in table.keys() {
        if !matches!(k.as_str(), "name" | "version") {
            errors.push(ConfigValidationError {
                path: format!("/runtime/{k}"),
                code: "UNKNOWN_KEY".into(),
                message: format!("kunci '{k}' tidak dikenal di [runtime]"),
            });
        }
    }
    let name = match table.get("name").and_then(|x| x.as_str()) {
        Some("node") => RuntimeKind::Node,
        Some("python") => RuntimeKind::Python,
        Some("rust") => RuntimeKind::Rust,
        Some("go") => RuntimeKind::Go,
        Some(other) => {
            errors.push(ConfigValidationError {
                path: "/runtime/name".into(),
                code: "BAD_RUNTIME".into(),
                message: format!("runtime '{other}' tidak didukung (node|python|rust|go)"),
            });
            return None;
        }
        None => {
            errors.push(ConfigValidationError {
                path: "/runtime/name".into(),
                code: "MISSING_REQUIRED".into(),
                message: "runtime.name wajib diisi bila bagian [runtime] ada".into(),
            });
            return None;
        }
    };
    let version = table.get("version").and_then(|x| x.as_str()).map(|ver| {
        if !is_valid_runtime_version(ver) {
            errors.push(ConfigValidationError {
                path: "/runtime/version".into(),
                code: "BAD_VERSION".into(),
                message: format!("format versi runtime '{ver}' tidak valid"),
            });
        }
        ver.to_string()
    });
    Some(RuntimeConfig { name, version })
}

fn is_valid_runtime_version(ver: &str) -> bool {
    if ver == "lts" || ver == "latest" {
        return true;
    }
    let parts: Vec<&str> = ver.split('.').collect();
    (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn parse_run_section(
    v: Option<&toml::Value>,
    errors: &mut Vec<ConfigValidationError>,
) -> Option<RunSectionConfig> {
    let Some(val) = v else {
        errors.push(ConfigValidationError {
            path: "/run".into(),
            code: "MISSING_RUN".into(),
            message: "bagian [run] wajib ada".into(),
        });
        return None;
    };
    let Some(table) = val.as_table() else {
        errors.push(ConfigValidationError {
            path: "/run".into(),
            code: "TYPE_MISMATCH".into(),
            message: "[run] harus berupa tabel".into(),
        });
        return None;
    };
    for k in table.keys() {
        if !matches!(k.as_str(), "install" | "command" | "workdir" | "timeout_s") {
            errors.push(ConfigValidationError {
                path: format!("/run/{k}"),
                code: "UNKNOWN_KEY".into(),
                message: format!("kunci '{k}' tidak dikenal di [run]"),
            });
        }
    }

    let install = table
        .get("install")
        .and_then(|x| parse_command_value(x, "/run/install", errors));
    let command = match table.get("command") {
        Some(cmd) => parse_command_value(cmd, "/run/command", errors).unwrap_or_default(),
        None => {
            errors.push(ConfigValidationError {
                path: "/run/command".into(),
                code: "MISSING_COMMAND".into(),
                message: "run.command wajib ada".into(),
            });
            Vec::new()
        }
    };

    let workdir = match table.get("workdir") {
        Some(w) => match w.as_str() {
            Some(s) => {
                if s.len() > 256
                    || s.starts_with('/')
                    || s.contains('\\')
                    || s.contains(':')
                    || s.contains('\0')
                    || s.split('/').any(|seg| seg == "..")
                {
                    errors.push(ConfigValidationError {
                        path: "/run/workdir".into(),
                        code: "WORKDIR_ESCAPE".into(),
                        message: format!("workdir '{s}' harus relatif di dalam akar repo"),
                    });
                }
                s.to_string()
            }
            None => {
                errors.push(ConfigValidationError {
                    path: "/run/workdir".into(),
                    code: "TYPE_MISMATCH".into(),
                    message: "run.workdir harus berupa string".into(),
                });
                ".".to_string()
            }
        },
        None => ".".to_string(),
    };

    let timeout_s = table.get("timeout_s").and_then(|t| match t.as_integer() {
        Some(n) if (1..=86400).contains(&n) => Some(n as u32),
        _ => {
            errors.push(ConfigValidationError {
                path: "/run/timeout_s".into(),
                code: "TIMEOUT_RANGE".into(),
                message: "run.timeout_s harus integer 1..86400".into(),
            });
            None
        }
    });

    Some(RunSectionConfig {
        install,
        command,
        workdir,
        timeout_s,
    })
}

fn parse_command_value(
    v: &toml::Value,
    path: &str,
    errors: &mut Vec<ConfigValidationError>,
) -> Option<Vec<String>> {
    if let Some(arr) = v.as_array() {
        if arr.is_empty() || arr.len() > 64 {
            errors.push(ConfigValidationError {
                path: path.into(),
                code: "LIMIT_EXCEEDED".into(),
                message: "array argv harus berisi 1..64 elemen".into(),
            });
            return None;
        }
        let mut out = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            match item.as_str() {
                Some(s) if !s.is_empty() && s.len() <= 1024 => out.push(s.to_string()),
                _ => errors.push(ConfigValidationError {
                    path: format!("{path}/{idx}"),
                    code: "INVALID_ARGV_ITEM".into(),
                    message: "setiap elemen argv harus string 1..1024 karakter".into(),
                }),
            }
        }
        return Some(out);
    }
    if let Some(s) = v.as_str() {
        if s.is_empty() || s.len() > 1024 {
            errors.push(ConfigValidationError {
                path: path.into(),
                code: "INVALID_LENGTH".into(),
                message: "string perintah harus 1..1024 karakter".into(),
            });
            return None;
        }
        let has_shell_op = s.chars().any(|c| {
            matches!(
                c,
                '|' | ';' | '&' | '$' | '`' | '<' | '>' | '(' | ')' | '\n' | '\\'
            )
        });
        if has_shell_op {
            errors.push(ConfigValidationError {
                path: path.into(),
                code: "SHELL_OPERATOR_FORBIDDEN".into(),
                message: "operator shell ditolak (ADR-003); gunakan array argv atau skrip di repo"
                    .into(),
            });
            return None;
        }
        let tokens: Vec<String> = s.split_whitespace().map(ToString::to_string).collect();
        if tokens.is_empty() || tokens.len() > 64 {
            errors.push(ConfigValidationError {
                path: path.into(),
                code: "INVALID_ARGV_ITEM".into(),
                message: "perintah kosong atau melebihi 64 argumen".into(),
            });
            return None;
        }
        return Some(tokens);
    }
    errors.push(ConfigValidationError {
        path: path.into(),
        code: "TYPE_MISMATCH".into(),
        message: "perintah harus string atau array argv".into(),
    });
    None
}

fn parse_env_section(
    v: Option<&toml::Value>,
    errors: &mut Vec<ConfigValidationError>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(val) = v else {
        return out;
    };
    let Some(table) = val.as_table() else {
        errors.push(ConfigValidationError {
            path: "/env".into(),
            code: "TYPE_MISMATCH".into(),
            message: "[env] harus berupa tabel".into(),
        });
        return out;
    };
    if table.len() > 64 {
        errors.push(ConfigValidationError {
            path: "/env".into(),
            code: "LIMIT_EXCEEDED".into(),
            message: "[env] maksimal 64 kunci".into(),
        });
    }
    for (k, raw_v) in table {
        let valid_ident = k
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_')
            && k.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !valid_ident {
            errors.push(ConfigValidationError {
                path: format!("/env/{k}"),
                code: "INVALID_ENV_NAME".into(),
                message: format!("nama env '{k}' harus huruf besar ASCII/angka/'_'"),
            });
        }
        let upper = k.to_ascii_uppercase();
        if ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"]
            .iter()
            .any(|bad| upper.contains(bad))
        {
            errors.push(ConfigValidationError {
                path: format!("/env/{k}"),
                code: "SECRET_IN_ENV".into(),
                message: format!(
                    "variabel '{k}' terlihat seperti rahasia; simpan di OS keychain (FR-10)"
                ),
            });
        }
        match raw_v.as_str() {
            Some(s) if s.len() <= 4096 => {
                out.insert(k.clone(), s.to_string());
            }
            _ => errors.push(ConfigValidationError {
                path: format!("/env/{k}"),
                code: "INVALID_ENV_VALUE".into(),
                message: "nilai env harus string <= 4096 karakter".into(),
            }),
        }
    }
    out
}

fn parse_ports_section(
    v: Option<&toml::Value>,
    errors: &mut Vec<ConfigValidationError>,
) -> Option<PortsConfig> {
    let table = v?.as_table().or_else(|| {
        errors.push(ConfigValidationError {
            path: "/ports".into(),
            code: "TYPE_MISMATCH".into(),
            message: "[ports] harus berupa tabel".into(),
        });
        None
    })?;
    for k in table.keys() {
        if k != "expose" {
            errors.push(ConfigValidationError {
                path: format!("/ports/{k}"),
                code: "UNKNOWN_KEY".into(),
                message: format!("kunci '{k}' tidak dikenal di [ports]"),
            });
        }
    }
    let mut expose = Vec::new();
    if let Some(arr) = table.get("expose").and_then(|x| x.as_array()) {
        if arr.len() > 16 {
            errors.push(ConfigValidationError {
                path: "/ports/expose".into(),
                code: "LIMIT_EXCEEDED".into(),
                message: "maksimal 16 port di [ports].expose".into(),
            });
        }
        let mut seen = HashSet::new();
        for item in arr {
            match item.as_integer() {
                Some(p) if (1..=65535).contains(&p) => {
                    let port = p as u16;
                    if !seen.insert(port) {
                        errors.push(ConfigValidationError {
                            path: "/ports/expose".into(),
                            code: "DUPLICATE_PORT".into(),
                            message: format!("port duplikat {port}"),
                        });
                    } else {
                        expose.push(port);
                    }
                }
                _ => errors.push(ConfigValidationError {
                    path: "/ports/expose".into(),
                    code: "PORT_RANGE".into(),
                    message: "port harus integer 1..65535".into(),
                }),
            }
        }
    }
    Some(PortsConfig { expose })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightStep {
    pub phase: RunPhase,
    pub command: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightPlan {
    pub pre_install_steps: Vec<PreflightStep>,
    pub install_step: Option<PreflightStep>,
    pub build_steps: Vec<PreflightStep>,
    pub run_command: Vec<String>,
}

/// Deteksi runtime dan usulan run config tanpa mengeksekusi apa pun (FR-03, T-012).
pub fn detect_project(root: &Path) -> Result<DetectionResult, CrateRunError> {
    let mut found: Vec<(RuntimeKind, Option<String>, String)> = Vec::new();
    let mut ambiguity_reasons = Vec::new();

    let pkg_path = root.join("package.json");
    let nvmrc_path = root.join(".nvmrc");
    let mut node_pkg_json: Option<serde_json::Value> = None;
    if pkg_path.is_file() || nvmrc_path.is_file() {
        let mut pkg_ver = None;
        let mut nvm_ver = None;
        if let Ok(raw) = fs::read_to_string(&pkg_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(eng) = v.pointer("/engines/node").and_then(|x| x.as_str()) {
                    pkg_ver = extract_digits_version(eng);
                }
                node_pkg_json = Some(v);
            }
        }
        if let Ok(raw) = fs::read_to_string(&nvmrc_path) {
            nvm_ver = extract_digits_version(&raw);
        }
        if let (Some(a), Some(b)) = (&pkg_ver, &nvm_ver) {
            if a != b {
                ambiguity_reasons.push(format!(
                    "versi Node bentrok antara package.json ({a}) dan .nvmrc ({b})"
                ));
            }
        }
        let src = if pkg_path.is_file() {
            "package.json"
        } else {
            ".nvmrc"
        };
        found.push((RuntimeKind::Node, nvm_ver.or(pkg_ver), src.to_string()));
    }

    let pyproj = root.join("pyproject.toml");
    let reqs = root.join("requirements.txt");
    if pyproj.is_file() || reqs.is_file() {
        let src = if pyproj.is_file() {
            "pyproject.toml"
        } else {
            "requirements.txt"
        };
        found.push((RuntimeKind::Python, Some("3.12".into()), src.to_string()));
    }

    let cargo = root.join("Cargo.toml");
    let rust_tc = root.join("rust-toolchain.toml");
    if cargo.is_file() || rust_tc.is_file() {
        let rust_ver = fs::read_to_string(&rust_tc).ok().and_then(|raw| {
            toml::from_str::<toml::Value>(&raw).ok().and_then(|v| {
                v.get("toolchain")
                    .and_then(|t| t.get("channel"))
                    .and_then(|c| c.as_str())
                    .and_then(extract_digits_version)
            })
        });
        let src = if cargo.is_file() {
            "Cargo.toml"
        } else {
            "rust-toolchain.toml"
        };
        found.push((RuntimeKind::Rust, rust_ver, src.to_string()));
    }

    let gomod = root.join("go.mod");
    if gomod.is_file() {
        let ver = fs::read_to_string(&gomod).ok().and_then(|s| {
            s.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("go ")
                    .and_then(extract_digits_version)
            })
        });
        found.push((RuntimeKind::Go, ver, "go.mod".into()));
    }

    // Deteksi proyek Python mandiri hanya jika belum ada manifest ekosistem lain.
    if found.is_empty() {
        if root.join("main.py").is_file() {
            found.push((RuntimeKind::Python, Some("3.12".into()), "main.py".into()));
        } else if root.join("app.py").is_file() {
            found.push((RuntimeKind::Python, Some("3.12".into()), "app.py".into()));
        }
    }

    if found.len() > 1 {
        let list: Vec<&str> = found.iter().map(|(r, _, _)| r.as_str()).collect();
        ambiguity_reasons.push(format!(
            "lebih dari satu ekosistem terdeteksi ({}); pilih secara eksplisit di .craterun.toml",
            list.join(", ")
        ));
    }

    let ambiguous = !ambiguity_reasons.is_empty();
    let primary = found.first().cloned();

    let (proposed_config, proposed_toml) = if let Some((rt, ver, _)) = &primary {
        let (install, command) = match rt {
            RuntimeKind::Node => detect_node_commands(root, node_pkg_json.as_ref()),
            RuntimeKind::Python => detect_python_commands(root),
            RuntimeKind::Rust => detect_rust_commands(root),
            RuntimeKind::Go => detect_go_commands(root),
        };
        let cfg = RunConfig {
            project: None,
            runtime: Some(RuntimeConfig {
                name: *rt,
                version: ver.clone(),
            }),
            run: RunSectionConfig {
                install: install.clone(),
                command: command.clone(),
                workdir: ".".into(),
                timeout_s: None,
            },
            env: BTreeMap::new(),
            ports: None,
        };
        let mut toml_lines = vec![
            "[runtime]".to_string(),
            format!("name = \"{}\"", rt.as_str()),
        ];
        if let Some(v) = ver {
            toml_lines.push(format!("version = \"{v}\""));
        }
        toml_lines.push(String::new());
        toml_lines.push("[run]".to_string());
        if let Some(ins) = &install {
            toml_lines.push(format!("install = \"{}\"", ins.join(" ")));
        }
        let cmd_json = serde_json::to_string(&command).unwrap_or_else(|_| "[]".into());
        toml_lines.push(format!("command = {cmd_json}"));
        toml_lines.push("workdir = \".\"".to_string());
        (Some(cfg), Some(toml_lines.join("\n")))
    } else {
        (None, None)
    };

    Ok(DetectionResult {
        runtime: primary.as_ref().map(|(r, _, _)| *r),
        version: primary.as_ref().and_then(|(_, v, _)| v.clone()),
        confidence: if primary.is_none() {
            "none".into()
        } else if ambiguous {
            "ambiguous".into()
        } else {
            "high".into()
        },
        source_file: primary.map(|(_, _, s)| s),
        ambiguous,
        ambiguity_reasons,
        proposed_config,
        proposed_toml,
    })
}

/// Menyisipkan tahap install/build preflight yang hilang pada konfigurasi proyek (Node, Rust, Go, Python).
pub fn apply_project_preflight(root: &Path, mut cfg: RunConfig) -> RunConfig {
    let workdir = resolve_workdir_path(root, &cfg.run.workdir);

    if workdir.join("package.json").is_file() {
        let is_npm_run = is_npm_run_command(&cfg.run.command);
        let missing_dirs = !workdir.join("node_modules").is_dir() || !workdir.join("dist").is_dir();
        let has_npm_lock = workdir.join("package-lock.json").is_file()
            || workdir.join("npm-shrinkwrap.json").is_file();
        let replacing_ci_without_lock = !has_npm_lock
            && cfg
                .run
                .install
                .as_deref()
                .is_some_and(|args| args.len() >= 2 && args[0] == "npm" && args[1] == "ci");

        if (is_npm_run && missing_dirs && cfg.run.install.is_none()) || replacing_ci_without_lock {
            cfg.run.install = Some(vec!["npm".into(), "install".into()]);
        }
    }

    if workdir.join("Cargo.toml").is_file() && cfg.run.install.is_none() {
        if let Some(build_cmd) = rust_preflight_build_for_command(&workdir, &cfg.run.command) {
            cfg.run.install = Some(build_cmd);
        }
    }

    if workdir.join("go.mod").is_file()
        && cfg.run.install.is_none()
        && is_go_run_command(&cfg.run.command)
    {
        if let Some(go_install) = go_preflight_install(&workdir) {
            cfg.run.install = Some(go_install);
        }
    }

    if cfg.run.install.is_none() && is_python_run_command(&cfg.run.command) {
        if let Some(py_install) = python_preflight_install(&workdir) {
            cfg.run.install = Some(py_install);
        }
    }

    cfg
}

/// Menyusun urutan langkah preflight (venv, install, build) dan perintah run untuk pratinjau.
pub fn plan_preflight_steps(
    root: &Path,
    cfg: &RunConfig,
    use_python_venv: bool,
    windows_host_venv: bool,
) -> PreflightPlan {
    let workdir = resolve_workdir_path(root, &cfg.run.workdir);
    let mut pre_install_steps = Vec::new();
    let mut build_steps = Vec::new();
    let mut run_command = cfg.run.command.clone();
    let mut install_argv = cfg.run.install.clone();
    let mut install_phase = RunPhase::Install;
    let mut install_note = None;

    if install_argv
        .as_deref()
        .is_some_and(|args| args.len() >= 2 && args[0] == "cargo" && args[1] == "build")
    {
        install_phase = RunPhase::Build;
        if !workdir.join("target").join("release").is_dir()
            && install_argv
                .as_deref()
                .is_some_and(|args| args.iter().any(|a| a == "--release" || a == "-r"))
        {
            install_note = Some(
                "Direktori target/release belum ada; membangun rilis Cargo sebelum menjalankan."
                    .into(),
            );
        }
    }

    if workdir.join("package.json").is_file() && !workdir.join("dist").is_dir() {
        let pkg = fs::read_to_string(workdir.join("package.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
        if node_needs_build_step(pkg.as_ref(), &cfg.run.command) {
            build_steps.push(PreflightStep {
                phase: RunPhase::Build,
                command: vec!["npm".into(), "run".into(), "build".into()],
                note: Some(
                    "Direktori dist belum ada; menjalankan npm run build sebelum perintah run."
                        .into(),
                ),
            });
        }
    }

    let has_py_manifest =
        workdir.join("requirements.txt").is_file() || workdir.join("pyproject.toml").is_file();
    let is_python_project = cfg
        .runtime
        .as_ref()
        .is_some_and(|r| r.name == RuntimeKind::Python)
        || (has_py_manifest
            && (is_python_run_command(&cfg.run.command)
                || install_argv.as_deref().is_some_and(is_pip_install_command)));

    if is_python_project {
        let existing_venv = detect_existing_venv_python(&workdir, windows_host_venv);
        let has_pip_install = install_argv.as_deref().is_some_and(is_pip_install_command);
        let target_venv_py = if let Some(existing) = existing_venv {
            Some(existing)
        } else if use_python_venv && has_pip_install {
            pre_install_steps.push(PreflightStep {
                phase: RunPhase::Install,
                command: vec!["python".into(), "-m".into(), "venv".into(), ".venv".into()],
                note: Some(
                    "Direktori .venv belum ada; menyiapkan virtual environment Python sebelum memasang dependensi."
                        .into(),
                ),
            });
            Some(default_venv_python_path(windows_host_venv).to_string())
        } else {
            None
        };

        if let Some(venv_py) = target_venv_py {
            if let Some(ins) = install_argv.take() {
                install_argv = Some(rewrite_python_command_for_venv(&ins, &venv_py));
            }
            run_command = rewrite_python_command_for_venv(&run_command, &venv_py);
        } else if has_pip_install && !has_python_venv_dir(&workdir) {
            install_note = Some(
                "Virtual environment .venv tidak tersedia di host ini; menjalankan pemasangan pip dengan interpreter Python aktif."
                    .into(),
            );
        }
    }

    let install_step = install_argv.map(|command| PreflightStep {
        phase: install_phase,
        command,
        note: install_note,
    });

    PreflightPlan {
        pre_install_steps,
        install_step,
        build_steps,
        run_command,
    }
}

fn resolve_workdir_path(root: &Path, workdir: &str) -> std::path::PathBuf {
    if workdir.is_empty() || workdir == "." {
        root.to_path_buf()
    } else {
        root.join(workdir)
    }
}

fn is_npm_run_command(command: &[String]) -> bool {
    matches!(command, [bin, arg] if bin == "npm" && arg == "start")
        || matches!(
            command,
            [bin, sub, script]
                if bin == "npm"
                    && sub == "run"
                    && matches!(script.as_str(), "dev" | "start" | "preview")
        )
}

fn node_needs_build_step(pkg: Option<&serde_json::Value>, command: &[String]) -> bool {
    let Some(scripts) = pkg
        .and_then(|v| v.get("scripts"))
        .and_then(|s| s.as_object())
    else {
        return false;
    };
    if !scripts.contains_key("build") {
        return false;
    }
    if matches!(command, [bin, sub, script] if bin == "npm" && sub == "run" && script == "preview")
        || matches!(command, [bin, entry, ..] if bin == "node" && entry.contains("dist"))
    {
        return true;
    }
    let is_npm_start = matches!(command, [bin, arg] if bin == "npm" && arg == "start")
        || matches!(
            command,
            [bin, sub, script] if bin == "npm" && sub == "run" && script == "start"
        );
    is_npm_start
        && scripts
            .get("start")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("dist") || s.contains("build"))
}

fn detect_node_commands(
    root: &Path,
    pkg_json: Option<&serde_json::Value>,
) -> (Option<Vec<String>>, Vec<String>) {
    let scripts = pkg_json
        .and_then(|v| v.get("scripts"))
        .and_then(|s| s.as_object());
    let has_node_modules = root.join("node_modules").is_dir();
    let has_dist = root.join("dist").is_dir();
    let has_npm_lock =
        root.join("package-lock.json").is_file() || root.join("npm-shrinkwrap.json").is_file();

    let install = if !has_node_modules || !has_dist || !has_npm_lock {
        Some(vec!["npm".into(), "install".into()])
    } else {
        Some(vec!["npm".into(), "ci".into()])
    };

    let command = match scripts {
        Some(map) if map.contains_key("start") => vec!["npm".into(), "start".into()],
        Some(map) if map.contains_key("dev") => vec!["npm".into(), "run".into(), "dev".into()],
        Some(map) if map.contains_key("preview") => {
            vec!["npm".into(), "run".into(), "preview".into()]
        }
        _ => detect_node_fallback_command(root, pkg_json),
    };

    (install, command)
}

fn detect_node_fallback_command(root: &Path, pkg_json: Option<&serde_json::Value>) -> Vec<String> {
    if let Some(main_entry) = pkg_json
        .and_then(|v| v.get("main"))
        .and_then(|m| m.as_str())
    {
        let clean = main_entry.trim();
        if !clean.is_empty()
            && !clean.starts_with('/')
            && !clean.contains("..")
            && root.join(clean).is_file()
        {
            return vec!["node".into(), clean.to_string()];
        }
    }
    for candidate in ["index.js", "server.js", "app.js", "src/index.js"] {
        if root.join(candidate).is_file() {
            return vec!["node".into(), candidate.to_string()];
        }
    }
    vec!["npm".into(), "start".into()]
}

fn detect_rust_commands(root: &Path) -> (Option<Vec<String>>, Vec<String>) {
    let has_target_release = root.join("target").join("release").is_dir();
    let bin_arg = detect_rust_explicit_bin(root);

    let install = if has_target_release {
        None
    } else {
        let mut build = vec!["cargo".into(), "build".into(), "--release".into()];
        if let Some(bin) = &bin_arg {
            build.push("--bin".into());
            build.push(bin.clone());
        }
        Some(build)
    };

    let mut command = vec!["cargo".into(), "run".into(), "--release".into()];
    if let Some(bin) = bin_arg {
        command.push("--bin".into());
        command.push(bin);
    }

    (install, command)
}

fn detect_rust_explicit_bin(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    if raw.len() > MAX_TOML_BYTES {
        return None;
    }
    let val: toml::Value = toml::from_str(&raw).ok()?;
    if val
        .get("package")
        .and_then(|p| p.get("default-run"))
        .and_then(|v| v.as_str())
        .is_some()
    {
        return None;
    }
    let bins = val.get("bin").and_then(|v| v.as_array())?;
    if bins.len() >= 2 {
        return bins[0]
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
    }
    None
}

fn rust_preflight_build_for_command(workdir: &Path, command: &[String]) -> Option<Vec<String>> {
    if !matches!(command, [bin, sub, ..] if bin == "cargo" && sub == "run") {
        return None;
    }
    let wants_release = command.iter().any(|a| a == "--release" || a == "-r");
    let has_release = workdir.join("target").join("release").is_dir();
    let has_debug = workdir.join("target").join("debug").is_dir();

    if wants_release && !has_release {
        Some(vec!["cargo".into(), "build".into(), "--release".into()])
    } else if !wants_release && !has_release && !has_debug {
        Some(vec!["cargo".into(), "build".into()])
    } else {
        None
    }
}

fn detect_go_commands(root: &Path) -> (Option<Vec<String>>, Vec<String>) {
    let install = go_preflight_install(root);
    let entry = detect_go_entrypoint(root);
    (install, vec!["go".into(), "run".into(), entry])
}

fn is_go_run_command(command: &[String]) -> bool {
    matches!(command, [bin, sub, ..] if bin == "go" && sub == "run")
}

fn go_mod_has_requires(workdir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(workdir.join("go.mod")) else {
        return false;
    };
    raw.lines().any(|line| {
        let trimmed = line.trim();
        trimmed.starts_with("require ") || trimmed == "require (" || trimmed.starts_with("require(")
    })
}

fn go_preflight_install(workdir: &Path) -> Option<Vec<String>> {
    let has_vendor = workdir.join("vendor").is_dir();
    let has_output = workdir.join("bin").is_dir()
        || workdir.join("dist").is_dir()
        || workdir.join("build").is_dir();
    let has_go_sum = workdir.join("go.sum").is_file();
    let has_requires = go_mod_has_requires(workdir);

    if has_vendor {
        return None;
    }
    if has_requires && !has_go_sum {
        return Some(vec!["go".into(), "mod".into(), "tidy".into()]);
    }
    if !has_output {
        return Some(vec!["go".into(), "mod".into(), "download".into()]);
    }
    None
}

fn detect_go_entrypoint(root: &Path) -> String {
    if root.join("main.go").is_file() || dir_has_go_main_package(root) {
        return ".".into();
    }
    let cmd_dir = root.join("cmd");
    if let Ok(entries) = fs::read_dir(&cmd_dir) {
        let mut subdirs: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        subdirs.sort();
        for sub in subdirs {
            let p = cmd_dir.join(&sub);
            if p.join("main.go").is_file() || dir_has_go_main_package(&p) {
                return format!("./cmd/{sub}");
            }
        }
    }
    ".".into()
}

fn dir_has_go_main_package(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("go") {
            continue;
        }
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.ends_with("_test.go"))
        {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if raw
                .lines()
                .take(40)
                .any(|line| line.trim() == "package main")
            {
                return true;
            }
        }
    }
    false
}

fn detect_python_commands(root: &Path) -> (Option<Vec<String>>, Vec<String>) {
    let install = python_detect_install(root);
    let command = detect_python_entrypoint(root);
    (install, command)
}

fn python_detect_install(workdir: &Path) -> Option<Vec<String>> {
    if workdir.join("requirements.txt").is_file() {
        Some(vec![
            "python".into(),
            "-m".into(),
            "pip".into(),
            "install".into(),
            "-r".into(),
            "requirements.txt".into(),
        ])
    } else if workdir.join("pyproject.toml").is_file() && !has_python_venv_dir(workdir) {
        Some(vec![
            "python".into(),
            "-m".into(),
            "pip".into(),
            "install".into(),
            ".".into(),
        ])
    } else {
        None
    }
}

fn python_preflight_install(workdir: &Path) -> Option<Vec<String>> {
    if has_python_venv_dir(workdir) {
        return None;
    }
    python_detect_install(workdir)
}

fn detect_python_entrypoint(root: &Path) -> Vec<String> {
    let reqs_lower = fs::read_to_string(root.join("requirements.txt"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let uses_streamlit = reqs_lower.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "streamlit"
            || trimmed.starts_with("streamlit=")
            || trimmed.starts_with("streamlit>")
            || trimmed.starts_with("streamlit<")
            || trimmed.starts_with("streamlit~")
    });

    if root.join("manage.py").is_file() {
        return vec!["python".into(), "manage.py".into(), "runserver".into()];
    }

    for candidate in [
        "main.py",
        "app.py",
        "run.py",
        "server.py",
        "index.py",
        "bot.py",
        "cli.py",
        "src/main.py",
        "src/app.py",
    ] {
        let full = root.join(candidate);
        if full.is_file() {
            if uses_streamlit && matches!(candidate, "app.py" | "main.py") {
                if let Ok(src) = fs::read_to_string(&full) {
                    if src.contains("import streamlit") || src.contains("from streamlit") {
                        return vec![
                            "python".into(),
                            "-m".into(),
                            "streamlit".into(),
                            "run".into(),
                            candidate.into(),
                        ];
                    }
                }
            }
            return vec!["python".into(), candidate.into()];
        }
    }

    if let Ok(entries) = fs::read_dir(root) {
        let mut py_files: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| {
                name.ends_with(".py")
                    && name != "setup.py"
                    && name != "conftest.py"
                    && !name.starts_with("test_")
                    && !name.ends_with("_test.py")
                    && !name.starts_with('_')
            })
            .collect();
        py_files.sort();
        if py_files.len() == 1 {
            return vec!["python".into(), py_files.remove(0)];
        }
    }

    vec!["python".into(), "main.py".into()]
}

fn has_python_venv_dir(workdir: &Path) -> bool {
    workdir.join(".venv").is_dir() || workdir.join("venv").is_dir()
}

fn default_venv_python_path(windows_host_venv: bool) -> &'static str {
    if windows_host_venv {
        r".venv\Scripts\python.exe"
    } else {
        ".venv/bin/python"
    }
}

fn detect_existing_venv_python(workdir: &Path, windows_host_venv: bool) -> Option<String> {
    let candidates: &[&str] = if windows_host_venv {
        &[
            r".venv\Scripts\python.exe",
            r"venv\Scripts\python.exe",
            ".venv/bin/python",
            "venv/bin/python",
        ]
    } else {
        &[
            ".venv/bin/python",
            "venv/bin/python",
            ".venv/bin/python3",
            "venv/bin/python3",
        ]
    };
    for rel in candidates {
        if workdir.join(rel).is_file() {
            return Some((*rel).to_string());
        }
    }
    None
}

fn is_python_run_command(command: &[String]) -> bool {
    let Some(first) = command.first() else {
        return false;
    };
    let lower = first.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "python" | "python3" | "py" | "pytest" | "uvicorn" | "gunicorn" | "flask" | "streamlit"
    ) || lower.ends_with("/python")
        || lower.ends_with("/python3")
        || lower.ends_with(r"\python.exe")
}

fn is_pip_install_command(command: &[String]) -> bool {
    matches!(command, [bin, sub, ..] if matches!(bin.as_str(), "pip" | "pip3") && sub == "install")
        || matches!(
            command,
            [bin, flag, mod_name, sub, ..]
                if is_python_executable_name(bin)
                    && flag == "-m"
                    && mod_name == "pip"
                    && sub == "install"
        )
}

fn is_python_executable_name(bin: &str) -> bool {
    let lower = bin.to_ascii_lowercase();
    matches!(lower.as_str(), "python" | "python3" | "py")
        || lower.ends_with("/python")
        || lower.ends_with("/python3")
        || lower.ends_with(r"\python.exe")
}

fn rewrite_python_command_for_venv(command: &[String], venv_py: &str) -> Vec<String> {
    let Some((first, rest)) = command.split_first() else {
        return Vec::new();
    };
    if matches!(first.as_str(), "python" | "python3") {
        let mut out = Vec::with_capacity(command.len());
        out.push(venv_py.to_string());
        out.extend(rest.iter().cloned());
        return out;
    }
    if matches!(first.as_str(), "pip" | "pip3") {
        let mut out = Vec::with_capacity(command.len() + 2);
        out.push(venv_py.to_string());
        out.push("-m".into());
        out.push("pip".into());
        out.extend(rest.iter().cloned());
        return out;
    }
    command.to_vec()
}

fn extract_digits_version(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .trim_start_matches(['v', 'V', '^', '~', '>', '<', '='])
        .split_whitespace()
        .next()?;
    let digits: String = clean
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if digits.is_empty() || !is_valid_runtime_version(&digits) {
        None
    } else {
        Some(digits)
    }
}

/// Analisis galat deterministik luring untuk memberi langkah perbaikan (UX-12, FR-14).
pub fn diagnose_stderr(stderr_text: &str) -> Vec<ErrorGuidance> {
    let mut out = Vec::new();

    if let Some(idx) = stderr_text.find("Cannot find module '") {
        let rest = &stderr_text[idx + "Cannot find module '".len()..];
        if let Some(end) = rest.find('\'') {
            let pkg = &rest[..end];
            if !pkg.starts_with('.') && !pkg.contains('/') {
                out.push(ErrorGuidance {
                    code: "NODE_MISSING_MODULE".into(),
                    title: format!("Paket Node '{pkg}' belum terpasang"),
                    cause: "Modul diimpor oleh kode tetapi belum ada di node_modules proyek.".into(),
                    steps: vec![
                        format!("Tambahkan '{pkg}' ke package.json atau jalankan tahap install."),
                        "Untuk repo Belum tepercaya, install dilakukan di dalam sandbox dengan --ignore-scripts (FR-49).".into(),
                    ],
                    suggested_command: Some(vec![
                        "npm".into(),
                        "install".into(),
                        pkg.to_string(),
                        "--ignore-scripts".into(),
                    ]),
                });
            }
        }
    }

    if stderr_text.contains("ENETUNREACH") || stderr_text.contains("EAI_AGAIN") {
        out.push(ErrorGuidance {
            code: "SANDBOX_NETWORK_DISABLED".into(),
            title: "Koneksi jaringan keluar diblokir oleh sandbox".into(),
            cause: "Sandbox berjalan dengan --network=none secara default (FR-09).".into(),
            steps: vec![
                "Pastikan dependensi sudah ter-cache atau terpasang sebelum tahap run.".into(),
                "Periksa apakah kode mencoba menghubungi host pihak ketiga tanpa izin.".into(),
            ],
            suggested_command: None,
        });
    }

    if stderr_text.contains("EADDRINUSE") {
        out.push(ErrorGuidance {
            code: "PORT_CONFLICT".into(),
            title: "Port sudah dipakai proses lain".into(),
            cause: "Layanan lain di mesin sedang mendengarkan port yang sama (FR-51).".into(),
            steps: vec![
                "Hentikan proses yang memakai port tersebut atau ubah port di .craterun.toml."
                    .into(),
                "Publikasi port sandbox selalu dibatasi ke 127.0.0.1 atas persetujuan pengguna."
                    .into(),
            ],
            suggested_command: None,
        });
    }

    if stderr_text.contains("ffmpeg") || stderr_text.contains("libssl") {
        out.push(ErrorGuidance {
            code: "SYSTEM_DEPENDENCY_MISSING".into(),
            title: "Dependensi sistem (ffmpeg/libssl) tidak ditemukan".into(),
            cause: "Proyek membutuhkan pustaka atau biner sistem di luar runtime bahasa (FR-14)."
                .into(),
            steps: vec![
                "Linux: pasang lewat paket distro (misalnya apt/dnf).".into(),
                "macOS: pasang lewat Homebrew. Windows: pasang lewat winget/choco.".into(),
                "CrateRun tidak menjalankan installer sistem secara otomatis.".into(),
            ],
            suggested_command: None,
        });
    }

    if stderr_text.contains("Missing script: \"start\"") {
        out.push(ErrorGuidance {
            code: "NODE_MISSING_START_SCRIPT".into(),
            title: "Skrip 'start' tidak ditemukan di package.json".into(),
            cause: "Proyek ini tidak mendefinisikan skrip 'start'; proyek Vite/web modern umumnya memakai 'dev'."
                .into(),
            steps: vec![
                "Pastikan node_modules sudah terpasang lewat npm install.".into(),
                "Gunakan perintah npm run dev di .craterun.toml atau periksa bagian scripts pada package.json."
                    .into(),
            ],
            suggested_command: Some(vec!["npm".into(), "run".into(), "dev".into()]),
        });
    }

    if stderr_text.contains("npm ci")
        && (stderr_text.contains("package-lock.json")
            || stderr_text.contains("in sync")
            || stderr_text.contains("EUSAGE"))
    {
        out.push(ErrorGuidance {
            code: "NPM_CI_LOCKFILE_ERROR".into(),
            title: "Perintah npm ci gagal karena lockfile tidak tersedia atau tidak sinkron".into(),
            cause: "npm ci membutuhkan package-lock.json yang cocok persis dengan package.json."
                .into(),
            steps: vec![
                "Jalankan npm install terlebih dulu agar node_modules terbentuk sebelum npm start atau npm run dev."
                    .into(),
            ],
            suggested_command: Some(vec!["npm".into(), "install".into()]),
        });
    }

    let missing_node_tool = stderr_text.contains("Cannot find package")
        || stderr_text.contains("is not recognized as an internal or external command")
        || stderr_text.contains("vite: not found")
        || (stderr_text.contains("ENOENT")
            && (stderr_text.contains("node_modules") || stderr_text.contains("dist")));
    if missing_node_tool {
        out.push(ErrorGuidance {
            code: "NODE_DEPS_OR_BUILD_MISSING".into(),
            title: "Direktori node_modules atau dist belum tersedia".into(),
            cause: "Dependensi atau hasil build proyek Node belum terpasang sebelum perintah pengembangan dijalankan."
                .into(),
            steps: vec![
                "Jalankan npm install sebelum memulai pengembangan dengan npm start atau npm run dev."
                    .into(),
                "Bila proyek memakai tahap build untuk membuat dist, jalankan npm run build setelah npm install."
                    .into(),
            ],
            suggested_command: Some(vec!["npm".into(), "install".into()]),
        });
    }

    if stderr_text.contains("could not determine which binary to run") {
        out.push(ErrorGuidance {
            code: "RUST_MULTIPLE_BINS".into(),
            title: "Cargo menemukan lebih dari satu target biner".into(),
            cause: "Proyek Rust ini memiliki beberapa target [[bin]] tanpa default-run.".into(),
            steps: vec![
                "Tambahkan --bin <nama_biner> pada perintah run di .craterun.toml atau atur default-run di Cargo.toml."
                    .into(),
            ],
            suggested_command: None,
        });
    }

    if stderr_text.contains("a bin target must be available for `cargo run`") {
        out.push(ErrorGuidance {
            code: "RUST_NO_BIN_TARGET".into(),
            title: "Crate Rust ini tidak memiliki target biner untuk cargo run".into(),
            cause: "Cargo.toml hanya mendefinisikan library (src/lib.rs) tanpa src/main.rs atau [[bin]]."
                .into(),
            steps: vec![
                "Jalankan cargo test atau tentukan contoh/biner yang tepat di .craterun.toml."
                    .into(),
            ],
            suggested_command: Some(vec!["cargo".into(), "test".into()]),
        });
    }

    if stderr_text.contains("missing go.sum entry") {
        out.push(ErrorGuidance {
            code: "GO_MISSING_GOSUM".into(),
            title: "Checksum modul di go.sum belum lengkap".into(),
            cause: "go.mod merujuk modul yang entri go.sum-nya belum sinkron.".into(),
            steps: vec![
                "Jalankan go mod tidy sebelum go run agar go.sum diperbarui dan modul diunduh."
                    .into(),
            ],
            suggested_command: Some(vec!["go".into(), "mod".into(), "tidy".into()]),
        });
    }

    if stderr_text.contains("no required module provides package")
        || stderr_text.contains("cannot find package")
    {
        out.push(ErrorGuidance {
            code: "GO_MISSING_MODULE".into(),
            title: "Dependensi modul Go belum terunduh".into(),
            cause: "Paket Go yang diimpor belum tersedia di cache modul atau direktori vendor."
                .into(),
            steps: vec!["Jalankan go mod download sebelum menjalankan proyek Go.".into()],
            suggested_command: Some(vec!["go".into(), "mod".into(), "download".into()]),
        });
    }

    if stderr_text.contains("no Go files in") {
        out.push(ErrorGuidance {
            code: "GO_NO_ROOT_FILES".into(),
            title: "Tidak ada berkas .go di direktori target".into(),
            cause: "Entrypoint proyek Go kemungkinan berada di subfolder seperti ./cmd/<nama>."
                .into(),
            steps: vec![
                "Periksa folder cmd/ lalu arahkan perintah go run ke paket utama di .craterun.toml."
                    .into(),
            ],
            suggested_command: None,
        });
    }

    if let Some(idx) = stderr_text.find("ModuleNotFoundError: No module named '") {
        let rest = &stderr_text[idx + "ModuleNotFoundError: No module named '".len()..];
        if let Some(end) = rest.find('\'') {
            let module = &rest[..end];
            if !module.is_empty() {
                out.push(ErrorGuidance {
                    code: "PYTHON_MISSING_MODULE".into(),
                    title: format!("Modul Python '{module}' belum terpasang"),
                    cause: "Dependensi dari requirements.txt belum terpasang di environment Python aktif."
                        .into(),
                    steps: vec![
                        "Pasang dependensi lewat python -m pip install -r requirements.txt di dalam .venv proyek."
                            .into(),
                    ],
                    suggested_command: Some(vec![
                        "python".into(),
                        "-m".into(),
                        "pip".into(),
                        "install".into(),
                        "-r".into(),
                        "requirements.txt".into(),
                    ]),
                });
            }
        }
    }

    if stderr_text.contains("externally-managed-environment") {
        out.push(ErrorGuidance {
            code: "PYTHON_EXTERNALLY_MANAGED".into(),
            title: "Python sistem menolak pemasangan pip global (PEP 668)".into(),
            cause: "Distro Linux/macOS ini mewajibkan virtual environment (.venv) untuk pip install."
                .into(),
            steps: vec![
                "Siapkan .venv proyek terlebih dulu lewat python -m venv .venv lalu jalankan ulang Pratinjau."
                    .into(),
            ],
            suggested_command: Some(vec![
                "python".into(),
                "-m".into(),
                "venv".into(),
                ".venv".into(),
            ]),
        });
    }

    if stderr_text.contains("ensurepip is not available")
        || stderr_text.contains("No module named pip")
    {
        out.push(ErrorGuidance {
            code: "PYTHON_VENV_OR_PIP_MISSING".into(),
            title: "Modul venv/pip belum terpasang pada Python host".into(),
            cause: "Instalasi Python host belum menyertakan paket python3-venv atau pip.".into(),
            steps: vec![
                "Pada Debian/Ubuntu, pasang paket python3-venv atau python3-pip lalu jalankan ulang."
                    .into(),
            ],
            suggested_command: None,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::PathBuf;

    #[test]
    fn all_26_repo_url_vectors_pass() {
        let vec_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/vectors/repo_url.json");
        let raw = fs::read_to_string(&vec_path).expect("baca repo_url.json");
        let data: Value = serde_json::from_str(&raw).unwrap();
        let cases = data["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 26);

        for case in cases {
            let input = case["input"].as_str().unwrap();
            let expect = &case["expect"];
            let actual = normalize_repo_input(input);
            if let Some(err_code) = expect.get("err").and_then(Value::as_str) {
                let e = actual
                    .err()
                    .unwrap_or_else(|| panic!("seharusnya ditolak: {input:?}"));
                assert_eq!(e.code, err_code, "kode error beda pada {input:?}");
            } else {
                let ok = actual.unwrap_or_else(|e| panic!("seharusnya valid: {input:?} -> {e:?}"));
                match ok {
                    NormalizedRepo::LocalPath { kind, path } => {
                        assert_eq!(kind, expect["kind"].as_str().unwrap());
                        assert_eq!(path, expect["path"].as_str().unwrap());
                    }
                    NormalizedRepo::Remote {
                        kind,
                        host,
                        path,
                        clone_url,
                        ref_name,
                    } => {
                        assert_eq!(kind, expect["kind"].as_str().unwrap());
                        assert_eq!(host, expect["host"].as_str().unwrap());
                        assert_eq!(path, expect["path"].as_str().unwrap());
                        assert_eq!(clone_url, expect["clone_url"].as_str().unwrap());
                        assert_eq!(
                            ref_name.as_deref(),
                            expect.get("ref").and_then(Value::as_str)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn all_11_run_config_fixtures_match_schema() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/run_config");
        let mut valid_cnt = 0;
        for entry in fs::read_dir(base.join("valid")).unwrap() {
            let p = entry.unwrap().path();
            let raw = fs::read_to_string(&p).unwrap();
            assert!(
                parse_and_validate_craterun_toml(&raw).is_ok(),
                "seharusnya sah: {}",
                p.display()
            );
            valid_cnt += 1;
        }
        assert_eq!(valid_cnt, 3);

        let mut invalid_cnt = 0;
        for entry in fs::read_dir(base.join("invalid")).unwrap() {
            let p = entry.unwrap().path();
            let raw = fs::read_to_string(&p).unwrap();
            assert!(
                parse_and_validate_craterun_toml(&raw).is_err(),
                "seharusnya ditolak: {}",
                p.display()
            );
            invalid_cnt += 1;
        }
        assert_eq!(invalid_cnt, 8);
    }

    #[test]
    fn detector_reports_conflict_and_monorepo_ambiguity() {
        let tmp = std::env::temp_dir().join(format!("craterun-det-{}", craterun_core::new_id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("package.json"), r#"{"engines":{"node":"20"}}"#).unwrap();
        fs::write(tmp.join(".nvmrc"), "18\n").unwrap();
        fs::write(tmp.join("requirements.txt"), "flask==3.0\n").unwrap();

        let det = detect_project(&tmp).unwrap();
        assert!(det.ambiguous);
        assert_eq!(det.confidence, "ambiguous");
        assert!(det.ambiguity_reasons.len() >= 2);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn error_diagnoser_detects_missing_express() {
        let list = diagnose_stderr("Error: Cannot find module 'express'\nRequire stack:");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].code, "NODE_MISSING_MODULE");
        assert_eq!(
            list[0].suggested_command.as_deref(),
            Some(
                &[
                    "npm".to_string(),
                    "install".to_string(),
                    "express".to_string(),
                    "--ignore-scripts".to_string()
                ][..]
            )
        );
    }

    #[test]
    fn detect_node_vite_without_node_modules_proposes_npm_install_and_dev() {
        let tmp =
            std::env::temp_dir().join(format!("craterun-det-vite-{}", craterun_core::new_id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("package.json"),
            r#"{"scripts":{"dev":"vite","build":"vite build"}}"#,
        )
        .unwrap();
        fs::write(tmp.join("package-lock.json"), "{}").unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("proposed config");
        assert_eq!(cfg.run.install, Some(vec!["npm".into(), "install".into()]));
        assert_eq!(
            cfg.run.command,
            vec!["npm".to_string(), "run".to_string(), "dev".to_string()]
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detect_node_with_start_and_present_dirs_proposes_ci_and_start() {
        let tmp =
            std::env::temp_dir().join(format!("craterun-det-node-{}", craterun_core::new_id()));
        fs::create_dir_all(tmp.join("node_modules")).unwrap();
        fs::create_dir_all(tmp.join("dist")).unwrap();
        fs::write(
            tmp.join("package.json"),
            r#"{"scripts":{"start":"node dist/index.js","dev":"vite"}}"#,
        )
        .unwrap();
        fs::write(tmp.join("package-lock.json"), "{}").unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("proposed config");
        assert_eq!(cfg.run.install, Some(vec!["npm".into(), "ci".into()]));
        assert_eq!(
            cfg.run.command,
            vec!["npm".to_string(), "start".to_string()]
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn error_diagnoser_detects_missing_start_and_missing_dist() {
        let list = diagnose_stderr("npm error Missing script: \"start\"\nnpm error EUSAGE");
        assert!(list.iter().any(|g| g.code == "NODE_MISSING_START_SCRIPT"));

        let list2 = diagnose_stderr("Error: ENOENT: open 'dist/index.js'");
        assert!(list2.iter().any(|g| g.code == "NODE_DEPS_OR_BUILD_MISSING"));
    }

    #[test]
    fn detect_rust_without_release_proposes_build_and_run_release() {
        let tmp =
            std::env::temp_dir().join(format!("craterun-det-rust-{}", craterun_core::new_id()));
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(tmp.join("src/main.rs"), "fn main() {}\n").unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("rust proposed config");
        assert_eq!(
            cfg.run.install,
            Some(vec!["cargo".into(), "build".into(), "--release".into()])
        );
        assert_eq!(
            cfg.run.command,
            vec![
                "cargo".to_string(),
                "run".to_string(),
                "--release".to_string()
            ]
        );

        fs::create_dir_all(tmp.join("target/release")).unwrap();
        let det_ready = detect_project(&tmp).unwrap();
        let cfg_ready = det_ready.proposed_config.expect("rust ready config");
        assert_eq!(cfg_ready.run.install, None);
        assert_eq!(
            cfg_ready.run.command,
            vec![
                "cargo".to_string(),
                "run".to_string(),
                "--release".to_string()
            ]
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detect_go_missing_vendor_and_cmd_entrypoint_proposes_download_or_tidy() {
        let tmp = std::env::temp_dir().join(format!("craterun-det-go-{}", craterun_core::new_id()));
        fs::create_dir_all(tmp.join("cmd/server")).unwrap();
        fs::write(
            tmp.join("go.mod"),
            "module example.com/demo\n\ngo 1.22\n\nrequire github.com/pkg/errors v0.9.1\n",
        )
        .unwrap();
        fs::write(
            tmp.join("cmd/server/main.go"),
            "package main\nfunc main() {}\n",
        )
        .unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("go proposed config");
        assert_eq!(
            cfg.run.install,
            Some(vec!["go".into(), "mod".into(), "tidy".into()])
        );
        assert_eq!(
            cfg.run.command,
            vec![
                "go".to_string(),
                "run".to_string(),
                "./cmd/server".to_string()
            ]
        );

        fs::write(tmp.join("go.sum"), "").unwrap();
        let det2 = detect_project(&tmp).unwrap();
        let cfg2 = det2.proposed_config.expect("go config with sum");
        assert_eq!(
            cfg2.run.install,
            Some(vec!["go".into(), "mod".into(), "download".into()])
        );

        fs::create_dir_all(tmp.join("vendor")).unwrap();
        let det3 = detect_project(&tmp).unwrap();
        let cfg3 = det3.proposed_config.expect("go config with vendor");
        assert_eq!(cfg3.run.install, None);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detect_python_requirements_auto_detects_entrypoint_and_venv_plan() {
        let tmp = std::env::temp_dir().join(format!("craterun-det-py-{}", craterun_core::new_id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("requirements.txt"), "flask==3.0\n").unwrap();
        fs::write(tmp.join("app.py"), "print('ok')\n").unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("python proposed config");
        assert_eq!(
            cfg.run.install,
            Some(vec![
                "python".into(),
                "-m".into(),
                "pip".into(),
                "install".into(),
                "-r".into(),
                "requirements.txt".into()
            ])
        );
        assert_eq!(
            cfg.run.command,
            vec!["python".to_string(), "app.py".to_string()]
        );

        let plan = plan_preflight_steps(&tmp, &cfg, true, false);
        assert_eq!(plan.pre_install_steps.len(), 1);
        assert_eq!(
            plan.pre_install_steps[0].command,
            vec!["python", "-m", "venv", ".venv"]
        );
        assert_eq!(
            plan.install_step.as_ref().unwrap().command,
            vec![
                ".venv/bin/python",
                "-m",
                "pip",
                "install",
                "-r",
                "requirements.txt"
            ]
        );
        assert_eq!(plan.run_command, vec![".venv/bin/python", "app.py"]);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn plan_node_adds_build_step_when_dist_missing_and_start_uses_dist() {
        let tmp =
            std::env::temp_dir().join(format!("craterun-det-dist-{}", craterun_core::new_id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("package.json"),
            r#"{"scripts":{"build":"tsc","start":"node dist/index.js"}}"#,
        )
        .unwrap();

        let det = detect_project(&tmp).unwrap();
        let cfg = det.proposed_config.expect("node config");
        let plan = plan_preflight_steps(&tmp, &cfg, false, false);
        assert_eq!(
            plan.install_step.as_ref().unwrap().command,
            vec!["npm", "install"]
        );
        assert_eq!(plan.build_steps.len(), 1);
        assert_eq!(plan.build_steps[0].phase, RunPhase::Build);
        assert_eq!(plan.build_steps[0].command, vec!["npm", "run", "build"]);
        assert_eq!(plan.run_command, vec!["npm", "start"]);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn error_diagnoser_handles_rust_go_and_python_errors() {
        let r = diagnose_stderr("error: `cargo run` could not determine which binary to run");
        assert!(r.iter().any(|g| g.code == "RUST_MULTIPLE_BINS"));

        let g = diagnose_stderr("missing go.sum entry for module github.com/pkg/errors");
        assert!(g.iter().any(|g| g.code == "GO_MISSING_GOSUM"));

        let p = diagnose_stderr("ModuleNotFoundError: No module named 'flask'");
        assert!(p.iter().any(|g| g.code == "PYTHON_MISSING_MODULE"));
    }
}
