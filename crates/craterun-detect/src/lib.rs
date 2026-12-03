#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use craterun_core::{
    CrateRunError, DetectionResult, ErrorGuidance, PortsConfig, ProjectMetaConfig, RunConfig,
    RunSectionConfig, RuntimeConfig, RuntimeKind,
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

/// Deteksi runtime dan usulan run config tanpa mengeksekusi apa pun (FR-03, T-012).
pub fn detect_project(root: &Path) -> Result<DetectionResult, CrateRunError> {
    let mut found: Vec<(RuntimeKind, Option<String>, String)> = Vec::new();
    let mut ambiguity_reasons = Vec::new();

    let pkg_path = root.join("package.json");
    let nvmrc_path = root.join(".nvmrc");
    let mut node_scripts: Option<serde_json::Map<String, serde_json::Value>> = None;
    if pkg_path.is_file() || nvmrc_path.is_file() {
        let mut pkg_ver = None;
        let mut nvm_ver = None;
        if let Ok(raw) = fs::read_to_string(&pkg_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(eng) = v.pointer("/engines/node").and_then(|x| x.as_str()) {
                    pkg_ver = extract_digits_version(eng);
                }
                if let Some(scripts) = v.get("scripts").and_then(|x| x.as_object()) {
                    node_scripts = Some(scripts.clone());
                }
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
        let src = if cargo.is_file() {
            "Cargo.toml"
        } else {
            "rust-toolchain.toml"
        };
        found.push((RuntimeKind::Rust, None, src.to_string()));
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
            RuntimeKind::Node => detect_node_commands(root, node_scripts.as_ref()),
            RuntimeKind::Python => (
                reqs.is_file().then(|| {
                    vec![
                        "pip".into(),
                        "install".into(),
                        "-r".into(),
                        "requirements.txt".into(),
                    ]
                }),
                vec!["python".into(), "main.py".into()],
            ),
            RuntimeKind::Rust => (None, vec!["cargo".into(), "run".into()]),
            RuntimeKind::Go => (None, vec!["go".into(), "run".into(), ".".into()]),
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

fn detect_node_commands(
    root: &Path,
    scripts: Option<&serde_json::Map<String, serde_json::Value>>,
) -> (Option<Vec<String>>, Vec<String>) {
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
        _ => vec!["npm".into(), "start".into()],
    };

    (install, command)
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
}
