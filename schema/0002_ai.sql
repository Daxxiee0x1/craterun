-- Fitur AI (setelah v1): FR-15..FR-21. Kunci API disimpan di keychain; di sini hanya rujukannya.
PRAGMA foreign_keys = ON;

CREATE TABLE ai_providers (
  id               TEXT PRIMARY KEY,
  name             TEXT NOT NULL UNIQUE,
  protocol         TEXT NOT NULL CHECK (protocol IN ('openai_compatible', 'anthropic_compatible')),
  base_url         TEXT NOT NULL CHECK (base_url LIKE 'http://%' OR base_url LIKE 'https://%'),
  model            TEXT NOT NULL,
  keychain_account TEXT,             -- NULL untuk endpoint lokal tanpa kunci
  created_at       TEXT NOT NULL
) STRICT;

-- Mati secara default (FR-17): baris baru hanya dibuat saat pengguna memberi izin.
CREATE TABLE ai_project_permissions (
  project_id  TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
  provider_id TEXT NOT NULL REFERENCES ai_providers (id) ON DELETE CASCADE,
  granted_at  TEXT NOT NULL,
  PRIMARY KEY (project_id, provider_id)
) STRICT;

INSERT INTO schema_migrations (version, applied_at) VALUES (2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
