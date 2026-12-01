"""Menjalankan migrasi pada SQLite kosong dan menguji invarian yang ditegakkan DB.
Jalankan: python3 -I schema/check_schema.py   (hanya stdlib)"""
import sqlite3
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NOW = "2026-11-30T00:00:00Z"


def fresh() -> sqlite3.Connection:
    db = sqlite3.connect(":memory:", isolation_level=None)
    db.execute("PRAGMA foreign_keys = ON")
    for f in sorted(HERE.glob("000*.sql")):
        db.executescript(f.read_text(encoding="utf-8"))
    return db


def must_fail(db, sql, args=(), why=""):
    try:
        db.execute(sql, args)
    except sqlite3.IntegrityError as e:
        return str(e)
    raise AssertionError(f"SEHARUSNYA GAGAL: {why}")


def project(db, pid="p1", path=None):
    db.execute("INSERT INTO projects (id,name,root_path,source_kind,created_at) VALUES (?,?,?,?,?)",
               (pid, pid, path or f"/w/{pid}", "git_url", NOW))


def trust(db, pid, frm, to, actor, via="ui"):
    db.execute("INSERT INTO trust_events (project_id,from_level,to_level,actor,requested_via,reason,at) "
               "VALUES (?,?,?,?,?,?,?)", (pid, frm, to, actor, via, "uji", NOW))


def run_row(db, rid, **kw):
    v = dict(id=rid, project_id="p1", snippet_id=None, status="created", started_at=NOW, ended_at=None,
             exit_code=None, isolation_level="container", trust_level_at_start="untrusted",
             command="npm start", log_path="/l/x.log", sandbox_profile_id=None, disposable=0)
    v.update(kw)
    cols = ",".join(v)
    db.execute(f"INSERT INTO runs ({cols}) VALUES ({','.join('?' * len(v))})", tuple(v.values()))


tests = []


def t(fn):
    tests.append(fn)
    return fn


@t
def migrasi_berurutan():
    db = fresh()
    assert [r[0] for r in db.execute("SELECT version FROM schema_migrations ORDER BY 1")] == [1, 2]


@t
def proyek_baru_untrusted():
    db = fresh(); project(db)
    assert db.execute("SELECT trust_level, default_mode FROM projects").fetchone() == ("untrusted", "read_only")


@t
def naik_ke_trusted_hanya_oleh_ui():
    db = fresh(); project(db)
    must_fail(db, "INSERT INTO trust_events (project_id,from_level,to_level,actor,reason,at) VALUES ('p1','untrusted','trusted','system','x',?)", (NOW,), "actor system tidak boleh menaikkan trust")
    trust(db, "p1", "untrusted", "trusted", "ui", via="cli")  # permintaan CLI yang dikonfirmasi di UI
    assert db.execute("SELECT trust_level FROM projects").fetchone()[0] == "trusted"


@t
def turun_oleh_system_boleh_dan_reset_flag():
    db = fresh(); project(db); trust(db, "p1", "untrusted", "trusted", "ui")
    db.execute("UPDATE projects SET trust_needs_reconfirm = 1")
    trust(db, "p1", "trusted", "untrusted", "system")
    assert db.execute("SELECT trust_level, trust_needs_reconfirm FROM projects").fetchone() == ("untrusted", 0)


@t
def trust_events_hanya_tambah():
    db = fresh(); project(db); trust(db, "p1", "untrusted", "trusted", "ui")
    must_fail(db, "UPDATE trust_events SET reason='x'", why="update harus diblok")
    must_fail(db, "DELETE FROM trust_events", why="delete harus diblok")


@t
def from_level_harus_cocok():
    db = fresh(); project(db)
    must_fail(db, "INSERT INTO trust_events (project_id,from_level,to_level,actor,reason,at) VALUES ('p1','trusted','blocked','ui','x',?)", (NOW,), "from_level tidak cocok")


@t
def hapus_proyek_cascade_tetap_jalan():
    db = fresh(); project(db); trust(db, "p1", "untrusted", "trusted", "ui")
    db.execute("DELETE FROM projects WHERE id='p1'")
    assert db.execute("SELECT count(*) FROM trust_events").fetchone()[0] == 0


@t
def untrusted_tidak_boleh_host_env():
    db = fresh(); project(db)
    must_fail(db, "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path) VALUES ('r','p1','created',?,'host_env','untrusted','x','l')", (NOW,), "untrusted di host")
    run_row(db, "r1", isolation_level="host_env", trust_level_at_start="trusted")
    run_row(db, "r2", isolation_level="container", trust_level_at_start="untrusted")


@t
def run_punya_tepat_satu_subjek():
    db = fresh(); project(db)
    must_fail(db, "INSERT INTO runs (id,status,started_at,isolation_level,trust_level_at_start,command,log_path) VALUES ('r','created',?,'container','untrusted','x','l')", (NOW,), "tanpa subjek")
    db.execute("INSERT INTO snippets (id,name,language,repo_path,file_path,created_at,updated_at) VALUES ('s1','a','sh','/c','a.sh',?,?)", (NOW, NOW))
    must_fail(db, "INSERT INTO runs (id,project_id,snippet_id,status,started_at,isolation_level,trust_level_at_start,command,log_path) VALUES ('r','p1','s1','created',?,'container','untrusted','x','l')", (NOW,), "dua subjek")


@t
def kode_keluar_hanya_saat_selesai():
    db = fresh(); project(db)
    must_fail(db, "INSERT INTO runs (id,project_id,status,started_at,isolation_level,trust_level_at_start,command,log_path,exit_code) VALUES ('r','p1','running',?,'container','untrusted','x','l',0)", (NOW,), "exit_code saat running")
    run_row(db, "ok", status="exited", exit_code=0, ended_at=NOW)


@t
def publikasi_port_butuh_persetujuan():
    db = fresh(); project(db); run_row(db, "r1")
    must_fail(db, "INSERT INTO run_ports (run_id,port,protocol,published_loopback) VALUES ('r1',3000,'tcp',1)", why="tanpa approved_at")
    db.execute("INSERT INTO run_ports (run_id,port,protocol,published_loopback,approved_at) VALUES ('r1',3000,'tcp',1,?)", (NOW,))


@t
def allowlist_hanya_untuk_profil_allowlist():
    db = fresh()
    db.execute("INSERT INTO sandbox_profiles (id,name,created_at) VALUES ('sp1','default',?)", (NOW,))
    must_fail(db, "INSERT INTO network_allowlist VALUES ('sp1','registry.npmjs.org',443)", why="profil network none")
    db.execute("UPDATE sandbox_profiles SET network_mode='allowlist' WHERE id='sp1'")
    db.execute("INSERT INTO network_allowlist VALUES ('sp1','registry.npmjs.org',443)")


@t
def batas_sandbox_masuk_akal():
    db = fresh()
    must_fail(db, "INSERT INTO sandbox_profiles (id,name,mem_limit_mb,created_at) VALUES ('x','x',8,?)", (NOW,), "mem terlalu kecil")
    must_fail(db, "INSERT INTO sandbox_profiles (id,name,cpu_limit,created_at) VALUES ('y','y',0,?)", (NOW,), "cpu nol")


@t
def settings_harus_json():
    db = fresh()
    must_fail(db, "INSERT INTO settings VALUES ('lang','bukan json')", why="json tidak valid")
    db.execute("""INSERT INTO settings VALUES ('lang','"id"')""")


@t
def nama_secret_valid_dan_unik():
    db = fresh(); project(db)
    db.execute("INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','API_KEY','craterun/p1/API_KEY')")
    must_fail(db, "INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','API_KEY','z')", why="duplikat")
    must_fail(db, "INSERT INTO secret_refs (project_id,name,keychain_account) VALUES ('p1','1; DROP','z')", why="nama tidak valid")


@t
def fts_snippet():
    db = fresh()
    db.execute("INSERT INTO snippets_fts (snippet_id,name,description,body) VALUES ('s1','cek port','memeriksa port terbuka','ss -ltn')")
    assert db.execute("SELECT snippet_id FROM snippets_fts WHERE snippets_fts MATCH 'port'").fetchone()[0] == "s1"


@t
def izin_ai_default_kosong_dan_cascade():
    db = fresh(); project(db)
    assert db.execute("SELECT count(*) FROM ai_project_permissions").fetchone()[0] == 0
    db.execute("INSERT INTO ai_providers (id,name,protocol,base_url,model,created_at) VALUES ('a','lokal','openai_compatible','http://localhost:11434','m',?)", (NOW,))
    db.execute("INSERT INTO ai_project_permissions VALUES ('p1','a',?)", (NOW,))
    db.execute("DELETE FROM projects WHERE id='p1'")
    assert db.execute("SELECT count(*) FROM ai_project_permissions").fetchone()[0] == 0
    must_fail(db, "INSERT INTO ai_providers (id,name,protocol,base_url,model,created_at) VALUES ('b','x','openai_compatible','ftp://x','m',?)", (NOW,), "skema URL")


bad = 0
for fn in tests:
    try:
        fn(); print("ok  ", fn.__name__)
    except Exception as e:  # noqa: BLE001
        bad += 1; print("GAGAL", fn.__name__, "->", repr(e))
print(f"{len(tests) - bad}/{len(tests)} lulus")
sys.exit(1 if bad else 0)
