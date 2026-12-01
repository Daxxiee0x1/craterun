use craterun_core::DoctorCheck;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoCheckItem {
    pub key: &'static str,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoTargetKind {
    RemoteHttps,
    RemoteSsh,
    LocalPath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInputPreview {
    pub valid: bool,
    pub kind: Option<RepoTargetKind>,
    pub normalized_target: Option<String>,
    pub repo_name: Option<String>,
    pub branch_ref: Option<String>,
    pub clone_argv_preview: Option<String>,
    pub error_code: Option<&'static str>,
    pub checks: Vec<RepoCheckItem>,
}

/// UI-side live preview of repository URL/path normalization matching UX-07 and repo_url.json.
/// The daemon enforces canonical normalization on `project.import`.
pub fn preview_repo_input(raw: &str) -> RepoInputPreview {
    let s = raw.trim();
    let non_empty = !s.is_empty();
    let no_ctrl = non_empty && !s.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7f);
    let no_opt = non_empty && !s.starts_with('-');
    let lower = s.to_ascii_lowercase();
    let first_seg = s.split('/').next().unwrap_or(s);
    let forbidden_scheme = lower.starts_with("file:")
        || lower.starts_with("git://")
        || s.starts_with("ext::")
        || s.starts_with("fd::")
        || first_seg.contains("::");
    let safe_scheme = non_empty && !forbidden_scheme;

    let mut checks = vec![
        RepoCheckItem {
            key: "import.check.non_empty",
            passed: non_empty,
        },
        RepoCheckItem {
            key: "import.check.safe_chars",
            passed: no_ctrl && no_opt,
        },
        RepoCheckItem {
            key: "import.check.safe_scheme",
            passed: safe_scheme,
        },
    ];

    let fail = |code: &'static str, mut chks: Vec<RepoCheckItem>| {
        chks.push(RepoCheckItem {
            key: "import.check.structure",
            passed: false,
        });
        RepoInputPreview {
            valid: false,
            kind: None,
            normalized_target: None,
            repo_name: None,
            branch_ref: None,
            clone_argv_preview: None,
            error_code: Some(code),
            checks: chks,
        }
    };

    if !non_empty {
        return fail("empty", checks);
    }
    if !no_opt {
        return fail("looks_like_option", checks);
    }
    if !no_ctrl {
        return fail("invalid_characters", checks);
    }
    if forbidden_scheme {
        let code = if s.starts_with("ext::") || s.starts_with("fd::") || first_seg.contains("::") {
            "unsupported_transport"
        } else {
            "unsupported_scheme"
        };
        return fail(code, checks);
    }

    // Local path acceptance (POSIX, home-relative, Windows drive/UNC).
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
        checks.push(RepoCheckItem {
            key: "import.check.structure",
            passed: true,
        });
        let name = s
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("project")
            .to_string();
        return RepoInputPreview {
            valid: true,
            kind: Some(RepoTargetKind::LocalPath),
            normalized_target: Some(s.to_string()),
            repo_name: Some(name),
            branch_ref: None,
            clone_argv_preview: Some(format!("local_folder: {s}")),
            error_code: None,
            checks,
        };
    }

    // SCP-like SSH: git@host:org/repo(.git)
    if let Some(((user, host), tail)) = parse_scp_like(s) {
        return finish_remote("ssh", &host.to_ascii_lowercase(), tail, Some(user), checks);
    }

    // Explicit scheme://...
    if let Some(pos) = s.find("://") {
        let scheme_raw = &s[..pos];
        if is_valid_scheme(scheme_raw) {
            let scheme = scheme_raw.to_ascii_lowercase();
            if !matches!(scheme.as_str(), "https" | "http" | "ssh") {
                return fail("unsupported_scheme", checks);
            }
            let rest = &s[pos + 3..];
            let (auth, tail) = match rest.find('/') {
                Some(idx) => (&rest[..idx], &rest[idx + 1..]),
                None => (rest, ""),
            };
            let (user, hostport) = if let Some((u, h)) = auth.rsplit_once('@') {
                if scheme != "ssh" || u.contains(':') {
                    return fail("credentials_in_url", checks);
                }
                (Some(u), h)
            } else {
                (None, auth)
            };
            let host = hostport.to_ascii_lowercase();
            if scheme == "http" && !is_localhost_host(&host) {
                return fail("insecure_scheme", checks);
            }
            return finish_remote(&scheme, &host, tail, user, checks);
        }
    }

    // Bare host/org/repo (Postel tolerance).
    let (host, tail) = match s.find('/') {
        Some(idx) => (&s[..idx], &s[idx + 1..]),
        None => (s, ""),
    };
    if !host.contains('.') {
        return fail("unrecognized", checks);
    }
    finish_remote("https", &host.to_ascii_lowercase(), tail, None, checks)
}

fn finish_remote(
    scheme: &str,
    host: &str,
    raw_path: &str,
    user: Option<&str>,
    mut checks: Vec<RepoCheckItem>,
) -> RepoInputPreview {
    let fail = |code: &'static str, mut chks: Vec<RepoCheckItem>| {
        chks.push(RepoCheckItem {
            key: "import.check.structure",
            passed: false,
        });
        RepoInputPreview {
            valid: false,
            kind: None,
            normalized_target: None,
            repo_name: None,
            branch_ref: None,
            clone_argv_preview: None,
            error_code: Some(code),
            checks: chks,
        }
    };

    if !is_valid_host(host) {
        return fail("invalid_host", checks);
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
        return fail("invalid_characters", checks);
    }
    let parts: Vec<&str> = stripped.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return fail("missing_repo", checks);
    }
    let clean_path = parts.join("/");
    let repo_name = parts.last().copied().unwrap_or("repo").to_string();
    let (kind, clone_url) = if scheme == "ssh" {
        (
            RepoTargetKind::RemoteSsh,
            format!("ssh://{}@{}/{clean_path}.git", user.unwrap_or("git"), host),
        )
    } else {
        (
            RepoTargetKind::RemoteHttps,
            format!("{scheme}://{host}/{clean_path}.git"),
        )
    };
    let mut cmd =
        "git -c core.hooksPath=<empty> -c core.fsmonitor=false -c protocol.ext.allow=never -c protocol.file.allow=never clone --no-checkout"
            .to_string();
    if let Some(r) = ref_name {
        cmd.push_str(&format!(" --branch {r}"));
    }
    cmd.push_str(&format!(" -- {clone_url}"));

    checks.push(RepoCheckItem {
        key: "import.check.structure",
        passed: true,
    });
    RepoInputPreview {
        valid: true,
        kind: Some(kind),
        normalized_target: Some(clone_url),
        repo_name: Some(repo_name),
        branch_ref: ref_name.map(ToString::to_string),
        clone_argv_preview: Some(cmd),
        error_code: None,
        checks,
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

/// Formats a redacted doctor report removing personal paths and usernames (FR-50).
pub fn format_redacted_doctor_report(checks: &[DoctorCheck]) -> String {
    let mut lines =
        vec!["CrateRun Doctor Report (personal paths and username redacted, FR-50)".to_string()];
    for c in checks {
        lines.push(format!(
            "- [{}] {}: {} | fix: {}",
            c.status, c.id, c.detail, c.fix
        ));
    }
    let mut joined = lines.join("\n");
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(var) {
            if !val.is_empty() {
                joined = joined.replace(&val, "<HOME>");
            }
        }
    }
    for var in ["USER", "USERNAME"] {
        if let Ok(val) = std::env::var(var) {
            if val.len() >= 2 {
                joined = joined.replace(&val, "<USER>");
            }
        }
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::PathBuf;

    #[test]
    fn matches_all_repo_url_security_vectors() {
        let vec_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/vectors/repo_url.json");
        let raw = std::fs::read_to_string(&vec_path).expect("read repo_url.json");
        let data: Value = serde_json::from_str(&raw).unwrap();
        let cases = data["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = case["input"].as_str().unwrap();
            let expect = &case["expect"];
            let actual = preview_repo_input(input);
            if let Some(ok_obj) = expect.get("ok") {
                assert!(
                    actual.valid,
                    "expected ok for {input:?}, got {:?}",
                    actual.error_code
                );
                if let Some(expected_clone) = ok_obj.get("clone_url").and_then(Value::as_str) {
                    assert_eq!(actual.normalized_target.as_deref(), Some(expected_clone));
                }
            } else {
                let expected_err = expect["err"].as_str().unwrap();
                assert!(!actual.valid, "expected error {expected_err} for {input:?}");
                assert_eq!(actual.error_code, Some(expected_err), "input: {input:?}");
            }
        }
    }
}
