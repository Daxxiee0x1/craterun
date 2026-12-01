"""Implementasi REFERENSI (Python) untuk tiga spesifikasi kecil. Bukan kode produksi: ini menegaskan
perilaku yang diharapkan dari port Rust, dan harus lulus testdata/vectors/*.json."""
import re
import unicodedata

# ---------------------------------------------------------------- 1. URL repo (UX-07)
_BAD = re.compile(r"[\s;|&$`<>\"'\\(){}\x00-\x1f]")
_HOST = re.compile(r"^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?(:\d{1,5})?$")


def normalize_repo_input(raw: str) -> dict:
    s = raw.strip()
    if not s:
        return {"err": "empty"}
    if s.startswith("-"):
        return {"err": "looks_like_option"}
    if s.startswith(("ext::", "fd::")) or "::" in s.split("/")[0]:
        return {"err": "unsupported_transport"}
    # jalur lokal
    if re.match(r"^[A-Za-z]:[\\/]", s) or s.startswith(("/", "~/", "~\\", "\\\\")):
        if "\x00" in s:
            return {"err": "invalid_characters"}
        return {"kind": "local_path", "path": s}
    if s.lower().startswith("file:"):
        return {"err": "unsupported_scheme"}
    # scp-like: git@host:org/repo(.git)
    m = re.match(r"^([A-Za-z0-9._-]+)@([A-Za-z0-9.-]+):(?!//)(.+)$", s)
    if m:
        user, host, path = m.groups()
        return _finish("ssh", host.lower(), path, None, user)
    m = re.match(r"^([A-Za-z][A-Za-z0-9+.-]*)://(.*)$", s)
    if m:
        scheme, rest = m.group(1).lower(), m.group(2)
        if scheme not in ("https", "http", "ssh"):
            return {"err": "unsupported_scheme"}
        auth, _, tail = rest.partition("/")
        if "@" in auth:
            user, _, hostport = auth.rpartition("@")
            if scheme != "ssh" or ":" in user:
                return {"err": "credentials_in_url"}
        else:
            user, hostport = None, auth
        host = hostport.lower()
        if scheme == "http" and not re.match(r"^(localhost|127\.0\.0\.1)(:\d+)?$", host):
            return {"err": "insecure_scheme"}
        return _finish("ssh" if scheme == "ssh" else scheme, host, tail, scheme, user)
    # tanpa skema: host/org/repo
    host, _, tail = s.partition("/")
    if "." not in host:
        return {"err": "unrecognized"}
    return _finish("https", host.lower(), tail, None, None)


def _finish(kind, host, path, _scheme, user):
    if not _HOST.match(host):
        return {"err": "invalid_host"}
    path = path.split("?")[0].split("#")[0]
    ref = None
    m = re.match(r"^(.*?)/(?:-/)?(?:tree|blob)/([^/]+)(?:/.*)?$", path)
    if m:
        path, ref = m.group(1), m.group(2)
    path = path.strip("/")
    if path.endswith(".git"):
        path = path[:-4]
    if _BAD.search(path) or ".." in path.split("/"):
        return {"err": "invalid_characters"}
    parts = [p for p in path.split("/") if p]
    if len(parts) < 2:
        return {"err": "missing_repo"}
    path = "/".join(parts)
    if kind == "ssh":
        clone = f"ssh://{user or 'git'}@{host}/{path}.git"
    else:
        clone = f"{kind}://{host}/{path}.git"
    out = {"kind": kind, "host": host, "path": path, "clone_url": clone}
    if ref:
        out["ref"] = ref
    return out


# ---------------------------------------------------------------- 2. sanitizer log (FR-23)
_BIDI = set(range(0x202A, 0x202F)) | set(range(0x2066, 0x206A)) | {0x200E, 0x200F, 0x061C}
MAX_LINE = 8192


def sanitize_log(text: str) -> str:
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        o = ord(c)
        if c == "\x1b":
            i += 1
            if i >= n:
                break
            k = text[i]
            if k == "[":  # CSI
                j = i + 1
                while j < n and 0x30 <= ord(text[j]) <= 0x3F:
                    j += 1
                while j < n and 0x20 <= ord(text[j]) <= 0x2F:
                    j += 1
                if j >= n:
                    i = n
                    continue
                params, final = text[i + 1:j], text[j]
                if final == "m" and re.fullmatch(r"[0-9;]*", params) and all(
                        (p == "" or int(p) <= 255) for p in params.split(";")):
                    out.append("\x1b[" + params + "m")
                i = j + 1
            elif k in "]PX^_":  # OSC, DCS, SOS, PM, APC: buang sampai BEL atau ST
                j = i + 1
                while j < n and text[j] != "\x07" and not (text[j] == "\x1b" and j + 1 < n and text[j + 1] == "\\"):
                    j += 1
                i = n if j >= n else (j + 1 if text[j] == "\x07" else j + 2)
            else:  # ESC + satu karakter (RIS dst.)
                i += 1
            continue
        i += 1
        if c == "\n" or c == "\t":
            out.append(c)
        elif c == "\r":
            if i < n and text[i] == "\n":
                continue
            out.append("\n")
        elif o < 0x20 or o == 0x7F or 0x80 <= o <= 0x9F:
            continue
        elif o in _BIDI:
            out.append(f"<U+{o:04X}>")
        else:
            out.append(c)
    res = "".join(out)
    lines = []
    for ln in res.split("\n"):
        vis = re.sub(r"\x1b\[[0-9;]*m", "", ln)
        if len(vis) > MAX_LINE:
            ln = vis[:MAX_LINE] + "…[dipotong]"
        lines.append(ln)
    return "\n".join(lines)


# ---------------------------------------------------------------- 3. penjaga path (FR-40/41/42), tahap leksikal
_RESERVED = {"con", "prn", "aux", "nul", *{f"com{i}" for i in range(1, 10)}, *{f"lpt{i}" for i in range(1, 10)}}


def guard_path(rel: str, for_write: bool = False) -> dict:
    if rel == "" or "\x00" in rel:
        return {"err": "invalid_path"}
    if re.match(r"^[A-Za-z]:", rel) or rel.startswith(("/", "\\")):
        return {"err": "path_outside_project"}
    parts = []
    for p in rel.replace("\\", "/").split("/"):
        if p in ("", "."):
            continue
        if p == "..":
            return {"err": "path_outside_project"}
        if p.endswith((".", " ")) or p.split(".")[0].lower() in _RESERVED:
            return {"err": "reserved_name"}
        parts.append(unicodedata.normalize("NFC", p))
    if not parts:
        return {"err": "invalid_path"}
    if for_write and parts[0].lower() == ".git":
        return {"err": "protected_path"}
    return {"ok": "/".join(parts)}
