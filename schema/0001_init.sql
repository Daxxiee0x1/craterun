-- CrateRun: skema SQLite inti. Semua waktu berupa teks RFC 3339 UTC. id berupa ULID (teks).
-- Aplikasi WAJIB menjalankan: PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE schema_migrations (
  version    INTEGER PRIMARY KEY,
  applied_at TEXT NOT NULL
) STRICT;

CREATE TABLE settings (
  key        TEXT PRIMARY KEY,
  value_json TEXT NOT NULL CHECK (json_valid(value_json))
) STRICT;

-- ---------------------------------------------------------------- proyek dan tag
CREATE TABLE projects (
  id                    TEXT PRIMARY KEY,
  name                  TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
  root_path             TEXT NOT NULL UNIQUE,
  origin_url            TEXT,
  source_kind           TEXT NOT NULL CHECK (source_kind IN ('git_url', 'local_folder')),
  trust_level           TEXT NOT NULL DEFAULT 'untrusted'
                        CHECK (trust_level IN ('untrusted', 'trusted', 'blocked')),
  trust_needs_reconfirm INTEGER NOT NULL DEFAULT 0 CHECK (trust_needs_reconfirm IN (0, 1)),
  detected_runtime_json TEXT CHECK (detected_runtime_json IS NULL OR json_valid(detected_runtime_json)),
  default_mode          TEXT NOT NULL DEFAULT 'read_only'
                        CHECK (default_mode IN ('sandbox', 'host', 'read_only')),
  created_at            TEXT NOT NULL,
  last_run_at           TEXT,
  archived              INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
) STRICT;
CREATE INDEX idx_projects_last_run ON projects (last_run_at DESC);

CREATE TABLE tags (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (length(name) BETWEEN 1 AND 50)
) STRICT;

CREATE TABLE project_tags (
  project_id TEXT    NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  tag_id     INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
  PRIMARY KEY (project_id, tag_id)
) STRICT;

-- ---------------------------------------------------------------- trust (hanya-tambah)
-- Satu-satunya jalan mengubah projects.trust_level adalah menyisipkan baris di sini.
-- Menaikkan ke 'trusted' hanya sah bila actor = 'ui' (FR-36: CLI tidak bisa melewati UI).
CREATE TABLE trust_events (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  project_id    TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  from_level    TEXT NOT NULL CHECK (from_level IN ('untrusted', 'trusted', 'blocked')),
  to_level      TEXT NOT NULL CHECK (to_level   IN ('untrusted', 'trusted', 'blocked')),
  actor         TEXT NOT NULL CHECK (actor IN ('ui', 'system')),
  requested_via TEXT NOT NULL DEFAULT 'ui' CHECK (requested_via IN ('ui', 'cli')),
  reason        TEXT NOT NULL,
  script_digest TEXT,
  at            TEXT NOT NULL,
  CHECK (from_level <> to_level),
  CHECK (to_level <> 'trusted' OR actor = 'ui')
) STRICT;
CREATE INDEX idx_trust_events_project ON trust_events (project_id, id);

CREATE TRIGGER trust_events_no_update BEFORE UPDATE ON trust_events
BEGIN SELECT RAISE(ABORT, 'trust_events bersifat hanya-tambah'); END;
CREATE TRIGGER trust_events_no_delete BEFORE DELETE ON trust_events
WHEN EXISTS (SELECT 1 FROM projects WHERE id = OLD.project_id)  -- hapus proyek (cascade) tetap boleh
BEGIN SELECT RAISE(ABORT, 'trust_events bersifat hanya-tambah'); END;

CREATE TRIGGER trust_events_check_from BEFORE INSERT ON trust_events
WHEN NEW.from_level <> (SELECT trust_level FROM projects WHERE id = NEW.project_id)
BEGIN SELECT RAISE(ABORT, 'from_level tidak sama dengan trust_level saat ini'); END;

CREATE TRIGGER trust_events_apply AFTER INSERT ON trust_events
BEGIN
  UPDATE projects SET trust_level = NEW.to_level, trust_needs_reconfirm = 0 WHERE id = NEW.project_id;
END;

-- Basis perbandingan FR-29: hash skrip install/run saat terakhir dipercaya.
CREATE TABLE script_digests (
  project_id  TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  file_path   TEXT NOT NULL,
  sha256      TEXT NOT NULL CHECK (length(sha256) = 64),
  captured_at TEXT NOT NULL,
  PRIMARY KEY (project_id, file_path)
) STRICT;

-- ---------------------------------------------------------------- sandbox
CREATE TABLE sandbox_profiles (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL UNIQUE,
  network_mode TEXT NOT NULL DEFAULT 'none' CHECK (network_mode IN ('none', 'allowlist')),
  cpu_limit    REAL    NOT NULL DEFAULT 2 CHECK (cpu_limit > 0),
  mem_limit_mb INTEGER NOT NULL DEFAULT 2048 CHECK (mem_limit_mb >= 64),
  pids_limit   INTEGER NOT NULL DEFAULT 256 CHECK (pids_limit >= 16),
  timeout_s    INTEGER NOT NULL DEFAULT 1800 CHECK (timeout_s > 0),
  disposable   INTEGER NOT NULL DEFAULT 1 CHECK (disposable IN (0, 1)),
  created_at   TEXT NOT NULL
) STRICT;

CREATE TABLE network_allowlist (
  profile_id TEXT    NOT NULL REFERENCES sandbox_profiles (id) ON DELETE CASCADE,
  host       TEXT    NOT NULL,
  port       INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
  PRIMARY KEY (profile_id, host, port)
) STRICT;
CREATE TRIGGER allowlist_only_when_allowlist BEFORE INSERT ON network_allowlist
WHEN (SELECT network_mode FROM sandbox_profiles WHERE id = NEW.profile_id) <> 'allowlist'
BEGIN SELECT RAISE(ABORT, 'entri allowlist hanya untuk profil network_mode = allowlist'); END;

CREATE TABLE project_sandbox (
  project_id         TEXT PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
  sandbox_profile_id TEXT REFERENCES sandbox_profiles (id) ON DELETE SET NULL
) STRICT;

-- ---------------------------------------------------------------- snippet (FR-12)
CREATE TABLE snippets (
  id             TEXT PRIMARY KEY,
  name           TEXT NOT NULL,
  description    TEXT NOT NULL DEFAULT '',
  language       TEXT NOT NULL,
  repo_path      TEXT NOT NULL,      -- repo git katalog tempat snippet disimpan (versi = riwayat git)
  file_path      TEXT NOT NULL,
  current_commit TEXT,
  trust_level    TEXT NOT NULL DEFAULT 'untrusted' CHECK (trust_level IN ('untrusted', 'trusted', 'blocked')),
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL,
  UNIQUE (repo_path, file_path)
) STRICT;

CREATE TABLE snippet_tags (
  snippet_id TEXT    NOT NULL REFERENCES snippets (id) ON DELETE CASCADE,
  tag_id     INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
  PRIMARY KEY (snippet_id, tag_id)
) STRICT;

-- Pencarian teks penuh. Diisi aplikasi (bukan trigger) agar isi berkas tidak dibaca oleh SQL.
CREATE VIRTUAL TABLE snippets_fts USING fts5 (snippet_id UNINDEXED, name, description, body);

-- ---------------------------------------------------------------- run (FR-06, FR-30)
CREATE TABLE runs (
  id                   TEXT PRIMARY KEY,
  project_id           TEXT REFERENCES projects (id) ON DELETE CASCADE,
  snippet_id           TEXT REFERENCES snippets (id) ON DELETE CASCADE,
  status               TEXT NOT NULL CHECK (status IN
                         ('created', 'preflight', 'awaiting_decision', 'preparing', 'installing',
                          'starting', 'running', 'stopping', 'exited', 'failed', 'canceled')),
  started_at           TEXT NOT NULL,
  ended_at             TEXT,
  exit_code            INTEGER,
  isolation_level      TEXT NOT NULL CHECK (isolation_level IN ('host_env', 'container', 'microvm')),
  trust_level_at_start TEXT NOT NULL CHECK (trust_level_at_start IN ('untrusted', 'trusted')),
  command              TEXT NOT NULL,
  log_path             TEXT NOT NULL,
  sandbox_profile_id   TEXT REFERENCES sandbox_profiles (id) ON DELETE SET NULL,
  disposable           INTEGER NOT NULL DEFAULT 0 CHECK (disposable IN (0, 1)),
  -- tepat satu subjek
  CHECK ((project_id IS NOT NULL) <> (snippet_id IS NOT NULL)),
  -- metrik "run untrusted yang melewati sandbox = 100%" ditegakkan juga di DB
  CHECK (trust_level_at_start <> 'untrusted' OR isolation_level <> 'host_env'),
  CHECK (ended_at IS NULL OR status IN ('exited', 'failed', 'canceled')),
  CHECK (exit_code IS NULL OR status IN ('exited', 'failed', 'canceled'))
) STRICT;
CREATE INDEX idx_runs_project ON runs (project_id, started_at DESC);
CREATE INDEX idx_runs_snippet ON runs (snippet_id, started_at DESC);

CREATE TABLE run_steps (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id     TEXT    NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  ordinal    INTEGER NOT NULL CHECK (ordinal >= 0),
  phase      TEXT    NOT NULL CHECK (phase IN ('install', 'postinstall', 'build', 'run')),
  command    TEXT    NOT NULL,
  started_at TEXT,
  ended_at   TEXT,
  exit_code  INTEGER,
  UNIQUE (run_id, ordinal)
) STRICT;

CREATE TABLE run_ports (
  run_id             TEXT    NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  port               INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
  protocol           TEXT    NOT NULL CHECK (protocol IN ('tcp', 'udp')),
  published_loopback INTEGER NOT NULL DEFAULT 0 CHECK (published_loopback IN (0, 1)),
  approved_at        TEXT,
  PRIMARY KEY (run_id, port, protocol),
  CHECK (published_loopback = 0 OR approved_at IS NOT NULL)   -- FR-51: publikasi butuh persetujuan
) STRICT;

CREATE TABLE file_changes (
  run_id      TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  path        TEXT NOT NULL,
  change_kind TEXT NOT NULL CHECK (change_kind IN ('added', 'modified', 'deleted')),
  before_sha  TEXT,
  after_sha   TEXT,
  PRIMARY KEY (run_id, path)
) STRICT;

CREATE TABLE scan_findings (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  run_id     TEXT REFERENCES runs (id) ON DELETE SET NULL,
  rule_id    TEXT NOT NULL,
  severity   TEXT NOT NULL CHECK (severity IN ('info', 'low', 'medium', 'high')),
  file_path  TEXT,
  line       INTEGER CHECK (line IS NULL OR line > 0),
  message    TEXT NOT NULL,
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_findings_project ON scan_findings (project_id, id);

-- ---------------------------------------------------------------- secrets (FR-10): hanya rujukan
-- NILAI rahasia tidak pernah masuk database; hanya nama dan kunci di OS keychain.
CREATE TABLE secret_refs (
  id               INTEGER PRIMARY KEY,
  project_id       TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  name             TEXT NOT NULL CHECK (name GLOB '[A-Za-z_][A-Za-z0-9_]*'),
  keychain_account TEXT NOT NULL,
  inject_policy    TEXT NOT NULL DEFAULT 'trusted_only' CHECK (inject_policy IN ('trusted_only', 'per_run')),
  UNIQUE (project_id, name)
) STRICT;

-- ---------------------------------------------------------------- disk (FR-28)
CREATE TABLE disk_usage (
  project_id  TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  kind        TEXT NOT NULL CHECK (kind IN ('repo', 'env', 'image', 'cache', 'logs')),
  bytes       INTEGER NOT NULL CHECK (bytes >= 0),
  measured_at TEXT NOT NULL,
  PRIMARY KEY (project_id, kind)
) STRICT;

INSERT INTO schema_migrations (version, applied_at) VALUES (1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
