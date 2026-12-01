#![forbid(unsafe_code)]

use std::path::Path;

use craterun_core::{
    now_utc, CrateRunError, DefaultMode, IsolationLevel, Project, RequestedVia, RunRecord,
    RunStatus, Snippet, SourceKind, TrustActor, TrustEvent, TrustLevel,
};
use rusqlite::{params, Connection, OptionalExtension};

const MIGRATION_0001: &str = include_str!("../../../schema/0001_init.sql");
const MIGRATION_0002: &str = include_str!("../../../schema/0002_ai.sql");

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, CrateRunError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CrateRunError::Internal(format!("gagal membuat direktori DB: {e}")))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| CrateRunError::Internal(format!("gagal membuka SQLite: {e}")))?;
        Self::init(conn, true)
    }

    pub fn open_in_memory() -> Result<Self, CrateRunError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| CrateRunError::Internal(format!("gagal membuka SQLite memori: {e}")))?;
        Self::init(conn, false)
    }

    fn init(conn: Connection, enable_wal: bool) -> Result<Self, CrateRunError> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|e| CrateRunError::Internal(format!("PRAGMA foreign_keys gagal: {e}")))?;
        if enable_wal {
            conn.execute_batch("PRAGMA journal_mode = WAL;")
                .map_err(|e| CrateRunError::Internal(format!("PRAGMA journal_mode gagal: {e}")))?;
        }
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), CrateRunError> {
        let has_migrations_table: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='schema_migrations')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| CrateRunError::Internal(e.to_string()))?;

        let current_version: i64 = if has_migrations_table {
            self.conn
                .query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| CrateRunError::Internal(e.to_string()))?
        } else {
            0
        };

        if current_version < 1 {
            self.conn
                .execute_batch(MIGRATION_0001)
                .map_err(|e| CrateRunError::Internal(format!("migrasi 0001 gagal: {e}")))?;
        }
        if current_version < 2 {
            self.conn
                .execute_batch(MIGRATION_0002)
                .map_err(|e| CrateRunError::Internal(format!("migrasi 0002 gagal: {e}")))?;
        }
        Ok(())
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn insert_project(
        &self,
        id: &str,
        name: &str,
        root_path: &str,
        origin_url: Option<&str>,
        source_kind: SourceKind,
        detected_runtime_json: Option<&str>,
    ) -> Result<Project, CrateRunError> {
        let created_at = now_utc();
        self.conn
            .execute(
                "INSERT INTO projects (id, name, root_path, origin_url, source_kind, detected_runtime_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    name,
                    root_path,
                    origin_url,
                    source_kind.as_str(),
                    detected_runtime_json,
                    created_at
                ],
            )
            .map_err(map_sql_err)?;
        self.get_project(id)?
            .ok_or_else(|| CrateRunError::NotFound(format!("proyek {id} tidak ditemukan")))
    }

    pub fn get_project(&self, id: &str) -> Result<Option<Project>, CrateRunError> {
        self.conn
            .query_row(
                "SELECT id, name, root_path, origin_url, source_kind, trust_level, trust_needs_reconfirm,
                        detected_runtime_json, default_mode, created_at, last_run_at, archived
                 FROM projects WHERE id = ?1",
                params![id],
                row_to_project,
            )
            .optional()
            .map_err(map_sql_err)
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, CrateRunError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, root_path, origin_url, source_kind, trust_level, trust_needs_reconfirm,
                        detected_runtime_json, default_mode, created_at, last_run_at, archived
                 FROM projects WHERE archived = 0 ORDER BY last_run_at DESC, created_at DESC",
            )
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map([], row_to_project)
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn remove_project(&self, id: &str) -> Result<(), CrateRunError> {
        let changed = self
            .conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])
            .map_err(map_sql_err)?;
        if changed == 0 {
            return Err(CrateRunError::NotFound(format!(
                "proyek {id} tidak ditemukan"
            )));
        }
        Ok(())
    }

    pub fn set_project_needs_reconfirm(
        &self,
        project_id: &str,
        needs: bool,
    ) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "UPDATE projects SET trust_needs_reconfirm = ?1 WHERE id = ?2",
                params![i64::from(needs), project_id],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_trust_event(
        &self,
        project_id: &str,
        from_level: TrustLevel,
        to_level: TrustLevel,
        actor: TrustActor,
        requested_via: RequestedVia,
        reason: &str,
        script_digest: Option<&str>,
    ) -> Result<TrustEvent, CrateRunError> {
        let at = now_utc();
        self.conn
            .execute(
                "INSERT INTO trust_events (project_id, from_level, to_level, actor, requested_via, reason, script_digest, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    project_id,
                    from_level.as_str(),
                    to_level.as_str(),
                    actor.as_str(),
                    requested_via.as_str(),
                    reason,
                    script_digest,
                    at
                ],
            )
            .map_err(map_sql_err)?;
        let id = self.conn.last_insert_rowid();
        Ok(TrustEvent {
            id,
            project_id: project_id.to_string(),
            from_level,
            to_level,
            actor,
            requested_via,
            reason: reason.to_string(),
            script_digest: script_digest.map(ToString::to_string),
            at,
        })
    }

    pub fn list_trust_events(&self, project_id: &str) -> Result<Vec<TrustEvent>, CrateRunError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, project_id, from_level, to_level, actor, requested_via, reason, script_digest, at
                 FROM trust_events WHERE project_id = ?1 ORDER BY id ASC",
            )
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map(params![project_id], |r| {
                let from_s: String = r.get(2)?;
                let to_s: String = r.get(3)?;
                let actor_s: String = r.get(4)?;
                let via_s: String = r.get(5)?;
                Ok(TrustEvent {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    from_level: TrustLevel::parse(&from_s).unwrap_or(TrustLevel::Untrusted),
                    to_level: TrustLevel::parse(&to_s).unwrap_or(TrustLevel::Untrusted),
                    actor: if actor_s == "ui" {
                        TrustActor::Ui
                    } else {
                        TrustActor::System
                    },
                    requested_via: if via_s == "cli" {
                        RequestedVia::Cli
                    } else {
                        RequestedVia::Ui
                    },
                    reason: r.get(6)?,
                    script_digest: r.get(7)?,
                    at: r.get(8)?,
                })
            })
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn upsert_script_digest(
        &self,
        project_id: &str,
        file_path: &str,
        sha256: &str,
    ) -> Result<(), CrateRunError> {
        let now = now_utc();
        self.conn
            .execute(
                "INSERT INTO script_digests (project_id, file_path, sha256, captured_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project_id, file_path) DO UPDATE SET sha256 = excluded.sha256, captured_at = excluded.captured_at",
                params![project_id, file_path, sha256, now],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn get_script_digests(
        &self,
        project_id: &str,
    ) -> Result<Vec<(String, String)>, CrateRunError> {
        let mut stmt = self
            .conn
            .prepare("SELECT file_path, sha256 FROM script_digests WHERE project_id = ?1 ORDER BY file_path")
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map(params![project_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn insert_run(&self, run: &RunRecord) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "INSERT INTO runs (id, project_id, snippet_id, status, started_at, ended_at, exit_code,
                                   isolation_level, trust_level_at_start, command, log_path, sandbox_profile_id, disposable)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    run.id,
                    run.project_id,
                    run.snippet_id,
                    run.status.as_str(),
                    run.started_at,
                    run.ended_at,
                    run.exit_code,
                    run.isolation_level.as_str(),
                    run.trust_level_at_start.as_str(),
                    run.command,
                    run.log_path,
                    run.sandbox_profile_id,
                    i64::from(run.disposable),
                ],
            )
            .map_err(map_sql_err)?;
        if let Some(pid) = &run.project_id {
            let _ = self.conn.execute(
                "UPDATE projects SET last_run_at = ?1 WHERE id = ?2",
                params![run.started_at, pid],
            );
        }
        Ok(())
    }

    pub fn update_run_status(
        &self,
        run_id: &str,
        status: RunStatus,
        exit_code: Option<i32>,
        ended_at: Option<&str>,
    ) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "UPDATE runs SET status = ?1, exit_code = ?2, ended_at = ?3 WHERE id = ?4",
                params![status.as_str(), exit_code, ended_at, run_id],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn get_run(&self, run_id: &str) -> Result<Option<RunRecord>, CrateRunError> {
        self.conn
            .query_row(
                "SELECT id, project_id, snippet_id, status, started_at, ended_at, exit_code,
                        isolation_level, trust_level_at_start, command, log_path, sandbox_profile_id, disposable
                 FROM runs WHERE id = ?1",
                params![run_id],
                row_to_run,
            )
            .optional()
            .map_err(map_sql_err)
    }

    pub fn list_runs_for_project(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<RunRecord>, CrateRunError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, project_id, snippet_id, status, started_at, ended_at, exit_code,
                        isolation_level, trust_level_at_start, command, log_path, sandbox_profile_id, disposable
                 FROM runs WHERE project_id = ?1 ORDER BY started_at DESC LIMIT ?2",
            )
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map(params![project_id, limit as i64], row_to_run)
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn recover_stale_runs(&self) -> Result<usize, CrateRunError> {
        let now = now_utc();
        let changed = self
            .conn
            .execute(
                "UPDATE runs SET status = 'failed', ended_at = ?1
                 WHERE status NOT IN ('exited', 'failed', 'canceled')",
                params![now],
            )
            .map_err(map_sql_err)?;
        Ok(changed)
    }

    pub fn register_secret_ref(
        &self,
        project_id: &str,
        name: &str,
        keychain_account: &str,
    ) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "INSERT INTO secret_refs (project_id, name, keychain_account)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(project_id, name) DO UPDATE SET keychain_account = excluded.keychain_account",
                params![project_id, name, keychain_account],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_secret_names(&self, project_id: &str) -> Result<Vec<String>, CrateRunError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM secret_refs WHERE project_id = ?1 ORDER BY name")
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map(params![project_id], |r| r.get(0))
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn insert_snippet(
        &self,
        snippet: &Snippet,
        body_for_fts: &str,
    ) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "INSERT INTO snippets (id, name, description, language, repo_path, file_path, current_commit, trust_level, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    snippet.id,
                    snippet.name,
                    snippet.description,
                    snippet.language,
                    snippet.repo_path,
                    snippet.file_path,
                    snippet.current_commit,
                    snippet.trust_level.as_str(),
                    snippet.created_at,
                    snippet.updated_at,
                ],
            )
            .map_err(map_sql_err)?;
        self.conn
            .execute(
                "INSERT INTO snippets_fts (snippet_id, name, description, body) VALUES (?1, ?2, ?3, ?4)",
                params![snippet.id, snippet.name, snippet.description, body_for_fts],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn search_snippets(&self, query: Option<&str>) -> Result<Vec<Snippet>, CrateRunError> {
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT s.id, s.name, s.description, s.language, s.repo_path, s.file_path,
                            s.current_commit, s.trust_level, s.created_at, s.updated_at
                     FROM snippets s
                     JOIN snippets_fts f ON f.snippet_id = s.id
                     WHERE snippets_fts MATCH ?1
                     ORDER BY s.updated_at DESC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map(params![q], row_to_snippet)
                .map_err(map_sql_err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(map_sql_err)?;
            return Ok(rows);
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, description, language, repo_path, file_path,
                        current_commit, trust_level, created_at, updated_at
                 FROM snippets ORDER BY updated_at DESC",
            )
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map([], row_to_snippet)
            .map_err(map_sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_sql_err)?;
        Ok(rows)
    }

    pub fn get_snippet(&self, id: &str) -> Result<Option<Snippet>, CrateRunError> {
        self.conn
            .query_row(
                "SELECT id, name, description, language, repo_path, file_path,
                        current_commit, trust_level, created_at, updated_at
                 FROM snippets WHERE id = ?1",
                params![id],
                row_to_snippet,
            )
            .optional()
            .map_err(map_sql_err)
    }

    pub fn set_setting(&self, key: &str, value_json: &str) -> Result<(), CrateRunError> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                params![key, value_json],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, CrateRunError> {
        self.conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_sql_err)
    }
}

fn row_to_project(r: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    let sk: String = r.get(4)?;
    let tl: String = r.get(5)?;
    let reconfirm: i64 = r.get(6)?;
    let dm: String = r.get(8)?;
    let archived: i64 = r.get(11)?;
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        root_path: r.get(2)?,
        origin_url: r.get(3)?,
        source_kind: SourceKind::parse(&sk).unwrap_or(SourceKind::GitUrl),
        trust_level: TrustLevel::parse(&tl).unwrap_or(TrustLevel::Untrusted),
        trust_needs_reconfirm: reconfirm != 0,
        detected_runtime_json: r.get(7)?,
        default_mode: DefaultMode::parse(&dm).unwrap_or(DefaultMode::ReadOnly),
        created_at: r.get(9)?,
        last_run_at: r.get(10)?,
        archived: archived != 0,
    })
}

fn row_to_run(r: &rusqlite::Row<'_>) -> rusqlite::Result<RunRecord> {
    let st: String = r.get(3)?;
    let iso: String = r.get(7)?;
    let tl: String = r.get(8)?;
    let disp: i64 = r.get(12)?;
    Ok(RunRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        snippet_id: r.get(2)?,
        status: RunStatus::parse(&st).unwrap_or(RunStatus::Created),
        started_at: r.get(4)?,
        ended_at: r.get(5)?,
        exit_code: r.get(6)?,
        isolation_level: IsolationLevel::parse(&iso).unwrap_or(IsolationLevel::Container),
        trust_level_at_start: TrustLevel::parse(&tl).unwrap_or(TrustLevel::Untrusted),
        command: r.get(9)?,
        log_path: r.get(10)?,
        sandbox_profile_id: r.get(11)?,
        disposable: disp != 0,
    })
}

fn row_to_snippet(r: &rusqlite::Row<'_>) -> rusqlite::Result<Snippet> {
    let tl: String = r.get(7)?;
    Ok(Snippet {
        id: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        language: r.get(3)?,
        repo_path: r.get(4)?,
        file_path: r.get(5)?,
        current_commit: r.get(6)?,
        trust_level: TrustLevel::parse(&tl).unwrap_or(TrustLevel::Untrusted),
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

fn map_sql_err(err: rusqlite::Error) -> CrateRunError {
    let msg = err.to_string();
    if msg.contains("UNIQUE constraint") {
        CrateRunError::Conflict(msg)
    } else if msg.contains("CHECK constraint") || msg.contains("ABORT") {
        CrateRunError::Validation(msg)
    } else {
        CrateRunError::Internal(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-11-30T00:00:00Z";

    fn fresh() -> Store {
        Store::open_in_memory().expect("open_in_memory")
    }

    fn add_project(store: &Store, pid: &str) {
        store
            .conn()
            .execute(
                "INSERT INTO projects (id,name,root_path,source_kind,created_at) VALUES (?1,?1,?2,'git_url',?3)",
                params![pid, format!("/w/{pid}"), NOW],
            )
            .unwrap();
    }

    fn add_trust(store: &Store, pid: &str, frm: &str, to: &str, actor: &str, via: &str) {
        store
            .conn()
            .execute(
                "INSERT INTO trust_events (project_id,from_level,to_level,actor,requested_via,reason,at)
                 VALUES (?1,?2,?3,?4,?5,'uji',?6)",
                params![pid, frm, to, actor, via, NOW],
            )
            .unwrap();
    }

    // 17 invarian dari schema/check_schema.py (T-003).
    #[test]
    fn inv01_migrasi_berurutan() {
        let s = fresh();
        let mut stmt = s
            .conn()
            .prepare("SELECT version FROM schema_migrations ORDER BY 1")
            .unwrap();
        let versions: Vec<i64> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(versions, vec![1, 2]);
    }

    #[test]
    fn inv02_proyek_baru_untrusted() {
        let s = fresh();
        add_project(&s, "p1");
        let p = s.get_project("p1").unwrap().unwrap();
        assert_eq!(p.trust_level, TrustLevel::Untrusted);
        assert_eq!(p.default_mode, DefaultMode::ReadOnly);
    }

    #[test]
    fn inv03_naik_ke_trusted_hanya_oleh_ui() {
        let s = fresh();
        add_project(&s, "p1");
        let res = s.conn().execute(
            "INSERT INTO trust_events (project_id,from_level,to_level,actor,reason,at)
             VALUES ('p1','untrusted','trusted','system','x',?1)",
            params![NOW],
        );
        assert!(res.is_err());
        add_trust(&s, "p1", "untrusted", "trusted", "ui", "cli");
        assert_eq!(
            s.get_project("p1").unwrap().unwrap().trust_level,
            TrustLevel::Trusted
        );
    }

    #[test]
    fn inv04_turun_oleh_system_boleh_dan_reset_flag() {
        let s = fresh();
        add_project(&s, "p1");
        add_trust(&s, "p1", "untrusted", "trusted", "ui", "ui");
        s.set_project_needs_reconfirm("p1", true).unwrap();
        add_trust(&s, "p1", "trusted", "untrusted", "system", "ui");
        let p = s.get_project("p1").unwrap().unwrap();
        assert_eq!(p.trust_level, TrustLevel::Untrusted);
        assert!(!p.trust_needs_reconfirm);
    }

    #[test]
    fn inv05_trust_events_hanya_tambah() {
        let s = fresh();
        add_project(&s, "p1");
        add_trust(&s, "p1", "untrusted", "trusted", "ui", "ui");
        assert!(s
            .conn()
            .execute("UPDATE trust_events SET reason='x'", [])
            .is_err());
        assert!(s.conn().execute("DELETE FROM trust_events", []).is_err());
    }

    #[test]
    fn inv06_from_level_harus_cocok() {
        let s = fresh();
        add_project(&s, "p1");
        let res = s.conn().execute(
            "INSERT INTO trust_events (project_id,from_level,to_level,actor,reason,at)
             VALUES ('p1','trusted','blocked','ui','x',?1)",
            params![NOW],
        );
        assert!(res.is_err());
    }

    #[test]
    fn inv07_hapus_proyek_cascade_tetap_jalan() {
        let s = fresh();
        add_project(&s, "p1");
        add_trust(&s, "p1", "untrusted", "trusted", "ui", "ui");
        s.remove_project("p1").unwrap();
        let count: i64 = s
            .conn()
            .query_row("SELECT count(*) FROM trust_events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn inv08_untrusted_tidak_boleh_host_env() {
        let s = fresh();
        add_project(&s, "p1");
        let bad = s.conn().execute(
            "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
             VALUES ('r','p1','created',?1,'host_env','untrusted','x','l')",
            params![NOW],
        );
        assert!(bad.is_err());
        s.conn()
            .execute(
                "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('r1','p1','created',?1,'host_env','trusted','x','l')",
                params![NOW],
            )
            .unwrap();
        s.conn()
            .execute(
                "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('r2','p1','created',?1,'container','untrusted','x','l')",
                params![NOW],
            )
            .unwrap();
    }

    #[test]
    fn inv09_run_punya_tepat_satu_subjek() {
        let s = fresh();
        add_project(&s, "p1");
        assert!(s
            .conn()
            .execute(
                "INSERT INTO runs (id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('r','created',?1,'container','untrusted','x','l')",
                params![NOW],
            )
            .is_err());
        s.conn()
            .execute(
                "INSERT INTO snippets (id,name,language,repo_path,file_path,created_at,updated_at)
                 VALUES ('s1','a','sh','/c','a.sh',?1,?1)",
                params![NOW],
            )
            .unwrap();
        assert!(s
            .conn()
            .execute(
                "INSERT INTO runs (id,project_id,snippet_id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('r','p1','s1','created',?1,'container','untrusted','x','l')",
                params![NOW],
            )
            .is_err());
    }

    #[test]
    fn inv10_kode_keluar_hanya_saat_selesai() {
        let s = fresh();
        add_project(&s, "p1");
        assert!(s
            .conn()
            .execute(
                "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path,exit_code)
                 VALUES ('r','p1','running',?1,'container','untrusted','x','l',0)",
                params![NOW],
            )
            .is_err());
        s.conn()
            .execute(
                "INSERT INTO runs (id,project_id,status,started_at,ended_at,exit_code,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('ok','p1','exited',?1,?1,0,'container','untrusted','x','l')",
                params![NOW],
            )
            .unwrap();
    }

    #[test]
    fn inv11_publikasi_port_butuh_persetujuan() {
        let s = fresh();
        add_project(&s, "p1");
        s.conn()
            .execute(
                "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path)
                 VALUES ('r1','p1','running',?1,'container','untrusted','x','l')",
                params![NOW],
            )
            .unwrap();
        assert!(s
            .conn()
            .execute(
                "INSERT INTO run_ports (run_id,port,protocol,published_loopback) VALUES ('r1',3000,'tcp',1)",
                [],
            )
            .is_err());
        s.conn()
            .execute(
                "INSERT INTO run_ports (run_id,port,protocol,published_loopback,approved_at) VALUES ('r1',3000,'tcp',1,?1)",
                params![NOW],
            )
            .unwrap();
    }

    #[test]
    fn inv12_allowlist_hanya_untuk_profil_allowlist() {
        let s = fresh();
        s.conn()
            .execute(
                "INSERT INTO sandbox_profiles (id,name,created_at) VALUES ('sp1','default',?1)",
                params![NOW],
            )
            .unwrap();
        assert!(s
            .conn()
            .execute(
                "INSERT INTO network_allowlist VALUES ('sp1','registry.npmjs.org',443)",
                [],
            )
            .is_err());
        s.conn()
            .execute(
                "UPDATE sandbox_profiles SET network_mode='allowlist' WHERE id='sp1'",
                [],
            )
            .unwrap();
        s.conn()
            .execute(
                "INSERT INTO network_allowlist VALUES ('sp1','registry.npmjs.org',443)",
                [],
            )
            .unwrap();
    }

    #[test]
    fn inv13_batas_sandbox_masuk_akal() {
        let s = fresh();
        assert!(s
            .conn()
            .execute(
                "INSERT INTO sandbox_profiles (id,name,mem_limit_mb,created_at) VALUES ('x','x',8,?1)",
                params![NOW],
            )
            .is_err());
        assert!(s
            .conn()
            .execute(
                "INSERT INTO sandbox_profiles (id,name,cpu_limit,created_at) VALUES ('y','y',0,?1)",
                params![NOW],
            )
            .is_err());
    }

    #[test]
    fn inv14_settings_harus_json() {
        let s = fresh();
        assert!(s.set_setting("lang", "bukan json").is_err());
        s.set_setting("lang", "\"id\"").unwrap();
        assert_eq!(s.get_setting("lang").unwrap().as_deref(), Some("\"id\""));
    }

    #[test]
    fn inv15_nama_secret_valid_dan_unik() {
        let s = fresh();
        add_project(&s, "p1");
        s.conn()
            .execute(
                "INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','API_KEY','craterun/p1/API_KEY')",
                [],
            )
            .unwrap();
        assert!(s
            .conn()
            .execute(
                "INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','API_KEY','z')",
                [],
            )
            .is_err());
        assert!(s
            .conn()
            .execute(
                "INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','1; DROP','z')",
                [],
            )
            .is_err());
    }

    #[test]
    fn inv16_fts_snippet() {
        let s = fresh();
        s.conn()
            .execute(
                "INSERT INTO snippets_fts (snippet_id,name,description,body)
                 VALUES ('s1','cek port','memeriksa port terbuka','ss -ltn')",
                [],
            )
            .unwrap();
        let found: String = s
            .conn()
            .query_row(
                "SELECT snippet_id FROM snippets_fts WHERE snippets_fts MATCH 'port'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, "s1");
    }

    #[test]
    fn inv17_izin_ai_default_kosong_dan_cascade() {
        let s = fresh();
        add_project(&s, "p1");
        let cnt: i64 = s
            .conn()
            .query_row("SELECT count(*) FROM ai_project_permissions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cnt, 0);
        s.conn()
            .execute(
                "INSERT INTO ai_providers (id,name,protocol,base_url,model,created_at)
                 VALUES ('a','lokal','openai_compatible','http://localhost:11434','m',?1)",
                params![NOW],
            )
            .unwrap();
        s.conn()
            .execute(
                "INSERT INTO ai_project_permissions VALUES ('p1','a',?1)",
                params![NOW],
            )
            .unwrap();
        s.remove_project("p1").unwrap();
        let cnt_after: i64 = s
            .conn()
            .query_row("SELECT count(*) FROM ai_project_permissions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cnt_after, 0);
        assert!(s
            .conn()
            .execute(
                "INSERT INTO ai_providers (id,name,protocol,base_url,model,created_at)
                 VALUES ('b','x','openai_compatible','ftp://x','m',?1)",
                params![NOW],
            )
            .is_err());
    }
}
