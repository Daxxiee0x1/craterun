"""Menjalankan implementasi referensi terhadap testdata/vectors/*.json. Jalankan: python3 -I tools/vectors/check_vectors.py"""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import ref_impl as R  # noqa: E402

V = HERE.parent.parent / "testdata" / "vectors"
bad = total = 0
for c in json.loads((V / "repo_url.json").read_text(encoding="utf-8"))["cases"]:
    total += 1; got = R.normalize_repo_input(c["input"])
    if got != c["expect"]: bad += 1; print("URL  ", repr(c["input"]), got, "!=", c["expect"])
for c in json.loads((V / "ansi_sanitize.json").read_text(encoding="utf-8"))["cases"]:
    total += 1; got = R.sanitize_log(c["input"])
    if got != c["expect"]: bad += 1; print("ANSI ", c["name"], repr(got)[:80], "!=", repr(c["expect"])[:80])
for c in json.loads((V / "path_guard.json").read_text(encoding="utf-8"))["cases"]:
    total += 1; got = R.guard_path(c["input"], c["for_write"])
    if got != c["expect"]: bad += 1; print("PATH ", repr(c["input"]), got, "!=", c["expect"])
print(f"{total - bad}/{total} vektor lulus")
sys.exit(1 if bad else 0)
