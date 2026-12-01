"""Pemeriksa aturan keras arsitektur CrateRun (AGENTS.md).
Jalankan: python3 -I tools/lint_arch.py
"""
from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATES_JSON = json.loads((ROOT / "tools/crates.json").read_text(encoding="utf-8"))
ALLOWED_UI_DEPS = {"craterun-ipc", "craterun-core", "craterun-i18n"}
PROCESS_RE = re.compile(r"\b(?:std|tokio)::process\b")
SHELL_RE = re.compile(r'Command::new\(\s*"(?:sh|bash|zsh|dash|cmd|cmd\.exe|powershell|pwsh)"\s*\)')
UNSAFE_FORBID_RE = re.compile(r"#!\[forbid\(unsafe_code\)\]")


def parse_workspace_deps(cargo_toml: Path) -> set[str]:
    data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
    found: set[str] = set()
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        deps = data.get(section, {})
        if isinstance(deps, dict):
            for key in deps:
                if key.startswith("craterun"):
                    found.add(key)
    return found


def main() -> int:
    errors: list[str] = []

    # 1. Periksa keberadaan, ketergantungan lapisan, izin proses, dan #![forbid(unsafe_code)].
    for name, meta in CRATES_JSON.items():
        cdir = ROOT / "crates" / name
        toml_path = cdir / "Cargo.toml"
        if not toml_path.exists():
            errors.append(f"Crate hilang: {toml_path}")
            continue

        declared = parse_workspace_deps(toml_path)
        allowed = set(meta["deps"])
        extra = declared - allowed
        if extra:
            errors.append(f"{name}: ketergantungan di luar crates.json: {sorted(extra)}")

        entry = cdir / "src" / ("main.rs" if (cdir / "src/main.rs").exists() else "lib.rs")
        if not entry.exists():
            errors.append(f"{name}: src/lib.rs atau src/main.rs tidak ditemukan")
            continue

        if name != "craterun-os" and not UNSAFE_FORBID_RE.search(entry.read_text(encoding="utf-8")):
            errors.append(f"{name}: wajib mencantumkan #![forbid(unsafe_code)] di {entry.relative_to(ROOT)}")

        for rs in sorted((cdir / "src").rglob("*.rs")):
            src = rs.read_text(encoding="utf-8")
            rel = rs.relative_to(ROOT)
            if not meta["may_spawn_process"] and PROCESS_RE.search(src):
                errors.append(f"{rel}: dilarang memakai std::process atau tokio::process")
            if SHELL_RE.search(src):
                errors.append(f"{rel}: dilarang memanggil shell (ADR-003)")

    # 2. Periksa aturan keras #1 untuk semua crate UI di ui/.
    ui_root = ROOT / "ui"
    if ui_root.exists():
        for toml_path in sorted(ui_root.rglob("Cargo.toml")):
            declared = parse_workspace_deps(toml_path)
            forbidden = declared - ALLOWED_UI_DEPS
            if forbidden:
                errors.append(
                    f"{toml_path.relative_to(ROOT)}: UI hanya boleh bergantung pada {sorted(ALLOWED_UI_DEPS)}, ditemukan {sorted(forbidden)}"
                )
            src_dir = toml_path.parent / "src"
            if src_dir.exists():
                for rs in sorted(src_dir.rglob("*.rs")):
                    src = rs.read_text(encoding="utf-8")
                    rel = rs.relative_to(ROOT)
                    if PROCESS_RE.search(src):
                        errors.append(f"{rel}: UI dilarang memulai proses")
                    if SHELL_RE.search(src):
                        errors.append(f"{rel}: UI dilarang memanggil shell (ADR-003)")

    if errors:
        for err in errors:
            print("GAGAL:", err, file=sys.stderr)
        return 1

    print(f"ok lint_arch ({len(CRATES_JSON)} crate + UI diperiksa)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
