#![forbid(unsafe_code)]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use craterun_core::CrateRunError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

pub const MAX_READ_BYTES: usize = 2 * 1024 * 1024;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathGuardError {
    InvalidPath,
    PathOutsideProject,
    ReservedName,
    ProtectedPath,
}

impl PathGuardError {
    pub const fn as_code(&self) -> &'static str {
        match self {
            Self::InvalidPath => "invalid_path",
            Self::PathOutsideProject => "path_outside_project",
            Self::ReservedName => "reserved_name",
            Self::ProtectedPath => "protected_path",
        }
    }
}

impl From<PathGuardError> for CrateRunError {
    fn from(value: PathGuardError) -> Self {
        match value {
            PathGuardError::PathOutsideProject => {
                Self::PathOutsideProject("path keluar dari folder proyek".into())
            }
            PathGuardError::ProtectedPath => {
                Self::PathOutsideProject("tulis ke .git/ ditolak (S-11)".into())
            }
            PathGuardError::ReservedName => {
                Self::Validation("nama berkas reservasi atau diakhiri titik/spasi ditolak".into())
            }
            PathGuardError::InvalidPath => Self::Validation("path tidak valid".into()),
        }
    }
}

/// Penjaga path tahap 1 (leksikal), cocok dengan testdata/vectors/path_guard.json (S-10).
pub fn guard_path(rel: &str, for_write: bool) -> Result<String, PathGuardError> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(PathGuardError::InvalidPath);
    }
    let bytes = rel.as_bytes();
    if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || rel.starts_with('/')
        || rel.starts_with('\\')
    {
        return Err(PathGuardError::PathOutsideProject);
    }

    let mut parts: Vec<String> = Vec::new();
    for seg in rel.replace('\\', "/").split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(PathGuardError::PathOutsideProject);
        }
        if seg.contains(':') || seg.ends_with('.') || seg.ends_with(' ') || is_windows_reserved(seg)
        {
            return Err(PathGuardError::ReservedName);
        }
        parts.push(seg.nfc().collect());
    }

    if parts.is_empty() {
        return Err(PathGuardError::InvalidPath);
    }
    if for_write && parts[0].eq_ignore_ascii_case(".git") {
        return Err(PathGuardError::ProtectedPath);
    }
    Ok(parts.join("/"))
}

fn is_windows_reserved(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).to_ascii_lowercase();
    if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") {
        return true;
    }
    if let Some(rest) = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"))
    {
        return rest.len() == 1 && matches!(rest.as_bytes()[0], b'1'..=b'9');
    }
    false
}

/// Penjaga path tahap 2: verifikasi komponen tanpa mengikuti symlink keluar proyek (S-10).
pub fn resolve_under_root(
    project_root: &Path,
    rel: &str,
    for_write: bool,
) -> Result<PathBuf, CrateRunError> {
    let normalized = guard_path(rel, for_write)?;
    let canon_root = project_root
        .canonicalize()
        .map_err(|e| CrateRunError::NotFound(format!("akar proyek tidak ditemukan: {e}")))?;

    let mut cur = canon_root.clone();
    for part in normalized.split('/') {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) {
                    return Err(CrateRunError::PathOutsideProject(format!(
                        "symlink atau reparse point ditolak pada komponen '{part}' (S-10)"
                    )));
                }
                if for_write && meta.is_file() {
                    reject_hardlink(&meta)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !for_write {
                    return Err(CrateRunError::NotFound(format!(
                        "berkas '{normalized}' tidak ditemukan"
                    )));
                }
            }
            Err(e) => return Err(CrateRunError::Internal(e.to_string())),
        }
    }

    if cur.exists() {
        let real = cur
            .canonicalize()
            .map_err(|e| CrateRunError::Internal(e.to_string()))?;
        if !real.starts_with(&canon_root) {
            return Err(CrateRunError::PathOutsideProject(
                "jalur nyata keluar dari akar proyek".into(),
            ));
        }
    }
    Ok(cur)
}

#[cfg(unix)]
fn reject_hardlink(meta: &fs::Metadata) -> Result<(), CrateRunError> {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() > 1 {
        return Err(CrateRunError::PathOutsideProject(
            "tulis pada berkas hardlink (nlink > 1) ditolak (S-10)".into(),
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn reject_hardlink(_meta: &fs::Metadata) -> Result<(), CrateRunError> {
    // Penolakan hardlink native Windows (GetFileInformationByHandle) ditegakkan oleh craterun_os::reject_hardlink_path.
    Ok(())
}

#[cfg(windows)]
fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Berkas penentu eksekusi yang memicu konfirmasi ulang trust bila diubah (S-12, FR-42).
pub fn affects_execution(rel: &str) -> bool {
    let lower = rel.replace('\\', "/").to_ascii_lowercase();
    if lower.starts_with(".github/") {
        return false;
    }
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    matches!(
        file_name,
        ".craterun.toml"
            | "package.json"
            | "pyproject.toml"
            | "setup.py"
            | "cargo.toml"
            | "build.rs"
            | "makefile"
            | "requirements.txt"
            | "go.mod"
    )
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub affects_execution: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileReadResult {
    pub path: String,
    pub is_binary: bool,
    pub content: Option<String>,
    pub size: u64,
    pub truncated: bool,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

pub fn list_tree(project_root: &Path, rel_dir: &str) -> Result<Vec<FileEntry>, CrateRunError> {
    let target = if rel_dir.is_empty() || rel_dir == "." {
        project_root
            .canonicalize()
            .map_err(|e| CrateRunError::NotFound(e.to_string()))?
    } else {
        resolve_under_root(project_root, rel_dir, false)?
    };
    let canon_root = project_root
        .canonicalize()
        .map_err(|e| CrateRunError::NotFound(e.to_string()))?;

    let mut out = Vec::new();
    let entries = fs::read_dir(&target).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| CrateRunError::Internal(e.to_string()))?;
        let full = entry.path();
        let meta =
            fs::symlink_metadata(&full).map_err(|e| CrateRunError::Internal(e.to_string()))?;
        if is_symlink_or_reparse_point(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = full
            .strip_prefix(&canon_root)
            .unwrap_or(&full)
            .to_string_lossy()
            .replace('\\', "/");
        out.push(FileEntry {
            name,
            affects_execution: affects_execution(&rel),
            path: rel,
            kind: if meta.is_dir() {
                "dir".into()
            } else {
                "file".into()
            },
            size: meta.len(),
        });
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

pub fn read_file_bounded(
    project_root: &Path,
    rel: &str,
    max_bytes: usize,
) -> Result<FileReadResult, CrateRunError> {
    let limit = max_bytes.min(MAX_READ_BYTES);
    let path = resolve_under_root(project_root, rel, false)?;
    let meta = fs::symlink_metadata(&path).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    if is_symlink_or_reparse_point(&meta) {
        return Err(CrateRunError::PathOutsideProject(
            "symlink atau reparse point ditolak (S-10)".into(),
        ));
    }
    if !meta.is_file() {
        return Err(CrateRunError::Validation(
            "target bukan berkas biasa".into(),
        ));
    }
    let mut file = fs::File::open(&path).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    let mut buf = Vec::with_capacity(limit.min(meta.len() as usize));
    let read_len = (&mut file)
        .take((limit + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| CrateRunError::Internal(e.to_string()))?;
    let truncated = read_len > limit;
    if truncated {
        buf.truncate(limit);
    }
    let sniff = &buf[..buf.len().min(BINARY_SNIFF_BYTES)];
    let is_binary = sniff.contains(&0u8);
    let sha = sha256_hex(&buf);
    Ok(FileReadResult {
        path: guard_path(rel, false)?,
        is_binary,
        content: if is_binary {
            None
        } else {
            Some(String::from_utf8_lossy(&buf).into_owned())
        },
        size: meta.len(),
        truncated,
        sha256: sha,
    })
}

pub fn write_file_checked(
    project_root: &Path,
    rel: &str,
    content: &str,
    base_sha: Option<&str>,
) -> Result<String, CrateRunError> {
    let path = resolve_under_root(project_root, rel, true)?;
    if path.exists() {
        if let Some(expected) = base_sha {
            let existing = fs::read(&path).map_err(|e| CrateRunError::Internal(e.to_string()))?;
            let actual = sha256_hex(&existing);
            if actual != expected {
                return Err(CrateRunError::Conflict(
                    "base_sha usang: berkas telah berubah di disk".into(),
                ));
            }
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    }
    fs::write(&path, content.as_bytes()).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    Ok(sha256_hex(content.as_bytes()))
}

pub fn create_entry(project_root: &Path, rel: &str, is_dir: bool) -> Result<(), CrateRunError> {
    let path = resolve_under_root(project_root, rel, true)?;
    if path.exists() {
        return Err(CrateRunError::Conflict(
            "berkas atau folder sudah ada".into(),
        ));
    }
    if is_dir {
        fs::create_dir_all(&path).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| CrateRunError::Internal(e.to_string()))?;
        }
        fs::write(&path, b"").map_err(|e| CrateRunError::Internal(e.to_string()))?;
    }
    Ok(())
}

pub fn rename_entry(project_root: &Path, from: &str, to: &str) -> Result<(), CrateRunError> {
    let src = resolve_under_root(project_root, from, true)?;
    let dst = resolve_under_root(project_root, to, true)?;
    if !src.exists() {
        return Err(CrateRunError::NotFound(
            "berkas asal tidak ditemukan".into(),
        ));
    }
    if dst.exists() {
        return Err(CrateRunError::Conflict("berkas tujuan sudah ada".into()));
    }
    fs::rename(src, dst).map_err(|e| CrateRunError::Internal(e.to_string()))
}

pub fn delete_entry(project_root: &Path, rel: &str) -> Result<(), CrateRunError> {
    let target = resolve_under_root(project_root, rel, true)?;
    if !target.exists() {
        return Err(CrateRunError::NotFound("berkas tidak ditemukan".into()));
    }
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|e| CrateRunError::Internal(e.to_string()))
    } else {
        fs::remove_file(&target).map_err(|e| CrateRunError::Internal(e.to_string()))
    }
}

pub fn search_project(
    project_root: &Path,
    query: &str,
    max_matches: usize,
) -> Result<Vec<SearchMatch>, CrateRunError> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let canon_root = project_root
        .canonicalize()
        .map_err(|e| CrateRunError::NotFound(e.to_string()))?;
    let mut matches = Vec::new();
    walk_search(&canon_root, &canon_root, query, max_matches, &mut matches)?;
    Ok(matches)
}

fn walk_search(
    root: &Path,
    dir: &Path,
    query: &str,
    max_matches: usize,
    out: &mut Vec<SearchMatch>,
) -> Result<(), CrateRunError> {
    if out.len() >= max_matches {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| CrateRunError::Internal(e.to_string()))?;
    for entry in entries {
        if out.len() >= max_matches {
            break;
        }
        let entry = entry.map_err(|e| CrateRunError::Internal(e.to_string()))?;
        let path = entry.path();
        let meta =
            fs::symlink_metadata(&path).map_err(|e| CrateRunError::Internal(e.to_string()))?;
        if is_symlink_or_reparse_point(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".git" || name == "node_modules" || name == "target" {
            continue;
        }
        if meta.is_dir() {
            walk_search(root, &path, query, max_matches, out)?;
        } else if meta.is_file() && meta.len() <= MAX_READ_BYTES as u64 {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if let Ok(res) = read_file_bounded(root, &rel, MAX_READ_BYTES) {
                if let Some(content) = res.content {
                    let q_lower = query.to_ascii_lowercase();
                    for (idx, line) in content.lines().enumerate() {
                        if line.to_ascii_lowercase().contains(&q_lower) {
                            out.push(SearchMatch {
                                path: rel.clone(),
                                line: idx + 1,
                                text: line.chars().take(200).collect(),
                            });
                            if out.len() >= max_matches {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn all_26_path_guard_vectors_pass() {
        let vec_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/vectors/path_guard.json");
        let raw = fs::read_to_string(&vec_path).expect("baca path_guard.json");
        let data: Value = serde_json::from_str(&raw).unwrap();
        let cases = data["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 26);

        for case in cases {
            let input = case["input"].as_str().unwrap();
            let for_write = case["for_write"].as_bool().unwrap();
            let expect = &case["expect"];
            let actual = guard_path(input, for_write);
            if let Some(ok_expected) = expect.get("ok").and_then(Value::as_str) {
                assert_eq!(
                    actual.as_deref(),
                    Ok(ok_expected),
                    "kasus ok gagal: {input:?}"
                );
            } else {
                let err_expected = expect["err"].as_str().unwrap();
                let err_actual = actual
                    .err()
                    .unwrap_or_else(|| panic!("seharusnya gagal: {input:?}"));
                assert_eq!(
                    err_actual.as_code(),
                    err_expected,
                    "kode galat tidak cocok untuk {input:?}"
                );
            }
        }
    }

    #[test]
    fn binary_detection_and_base_sha_conflict() {
        let tmp =
            std::env::temp_dir().join(format!("craterun-fs-test-{}", craterun_core::new_id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("bin.dat"), b"\x89PNG\x00\x01\x02").unwrap();
        let bin = read_file_bounded(&tmp, "bin.dat", MAX_READ_BYTES).unwrap();
        assert!(bin.is_binary);
        assert!(bin.content.is_none());

        let sha1 = write_file_checked(&tmp, "app.txt", "v1", None).unwrap();
        let sha2 = write_file_checked(&tmp, "app.txt", "v2", Some(&sha1)).unwrap();
        assert_ne!(sha1, sha2);
        assert!(matches!(
            write_file_checked(&tmp, "app.txt", "v3", Some(&sha1)),
            Err(CrateRunError::Conflict(_))
        ));
        assert!(write_file_checked(&tmp, ".git/config", "evil", None).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_hardlink_are_rejected() {
        use std::os::unix::fs::symlink;
        let base =
            std::env::temp_dir().join(format!("craterun-sym-test-{}", craterun_core::new_id()));
        let proj = base.join("proj");
        let outside = base.join("outside.txt");
        fs::create_dir_all(&proj).unwrap();
        fs::write(&outside, "secret").unwrap();
        symlink(&outside, proj.join("link.txt")).unwrap();

        assert!(matches!(
            read_file_bounded(&proj, "link.txt", MAX_READ_BYTES),
            Err(CrateRunError::PathOutsideProject(_))
        ));

        fs::hard_link(&outside, proj.join("hard.txt")).unwrap();
        assert!(matches!(
            write_file_checked(&proj, "hard.txt", "overwrite", None),
            Err(CrateRunError::PathOutsideProject(_))
        ));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ntfs_alternate_data_streams_are_rejected() {
        assert_eq!(
            guard_path("notes.txt:$DATA", false),
            Err(PathGuardError::ReservedName)
        );
        assert_eq!(
            guard_path(".git::$INDEX_ALLOCATION", true),
            Err(PathGuardError::ReservedName)
        );
    }
}
