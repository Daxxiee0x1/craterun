# CrateRun (Local Code Workspace)

CrateRun is a local-first desktop workspace and CLI written in Rust and GPUI 0.2.2. It stores git repositories on your machine, detects their runtimes, and runs them with an explicit trust model and container sandbox isolation. Everything runs locally without a cloud backend or user account.

**Isolation boundary (FR-45, S-06):** Container sandboxing reduces risk by separating processes, network access, and project files, but containers share the host kernel on Linux (or a Linux VM on macOS and Windows). CrateRun does not guarantee protection against kernel exploits, hypervisor escapes, or sandbox-aware malware.

## Applications

CrateRun consists of three applications that communicate over a local JSON-RPC endpoint using a user-scoped Unix domain socket (Linux and macOS) or named pipe (Windows), with no open TCP port. On first launch, the library starts empty with no preloaded sample data.

### CrateRun desktop app (`app/craterun-desktop` + `ui/gpui`)

`CrateRun` is a native desktop executable built on GPUI 0.2.2 with no Electron or WebView runtime and no external `.dll` dependencies. Double-clicking `CrateRun` checks the local daemon IPC endpoint, starts itself in the background as `CrateRun --daemon` if the daemon is not running (without opening a console window on Windows), waits for the handshake, and opens the window.

The UI is a thin client that depends only on `craterun-ipc`, `craterun-core`, and `craterun-i18n`. It never accesses the filesystem, git, or child processes directly. Implemented screens include:

- Project library with search, trust and running-state filters, and play/stop controls
- Project view with tabs for plain-text sanitized console logs, a read-only code viewer and lightweight path-guarded file editor, `.craterun.toml` run config inspection, secrets management, and in-app docs, paired with an inspector showing active trust and isolation status
- Snippets catalog for runnable scripts and small tools versioned in git
- Settings for dark and light WCAG AA themes, text scaling (`normal`, `large`, `double`), and English or Indonesian UI text
- Modal workflows for onboarding, repository import with URL normalization, explicit trust confirmation, pre-run command preview with heuristic scan findings, command palette (`Ctrl+K` / `Cmd+K`), and keyboard shortcuts (`Ctrl+/` / `Cmd+/`)
- Bottom process dock displaying active runs, isolation status, and stop controls

### Local daemon (`crates/craterund`)

`craterund` owns all core logic: SQLite storage, explicit trust transitions, container argument building, process execution, ANSI log sanitization, path traversal checks, git operations, runtime detection, and heuristic scanning. Both the desktop app and the CLI send requests to `craterund` over local IPC. You can let the `CrateRun` desktop binary auto-start it via `CrateRun --daemon`, or run the standalone `craterund` binary directly.

### Companion CLI (`crates/craterun-cli`)

`craterun` is a thin command-line client that talks to the same `craterund` daemon on Windows, macOS, and Linux.

| Command | Purpose |
| --- | --- |
| `craterun version` | Print the CLI version |
| `craterun list` | List imported projects |
| `craterun status <project_id>` | Show project metadata and current status |
| `craterun import <source> [--name <name>]` | Import a git URL or local directory |
| `craterun config <project_id>` | Show the detected or `.craterun.toml` run config |
| `craterun preview <project_id> [--mode sandbox\|host]` | Preview exact install and run commands without executing |
| `craterun run <project_id> [--mode sandbox\|host]` | Preview and start a project run |
| `craterun stop <run_id>` | Stop a running process |
| `craterun logs <run_id> [-f]` | Read sanitized process logs |
| `craterun trust <project_id> [--to <level>]` | Request a trust change for confirmation in the desktop UI |
| `craterun doctor` | Run read-only checks for container engines, `mise`, and local setup |

Global flags: `--json` for machine-readable output, `--socket <path>` for a custom IPC endpoint, and `--lang <id|en>` for output language.

The CLI enforces the same trust rules as the desktop app. `craterun trust` intentionally has no `--yes` flag; elevating a repository to trusted requires explicit confirmation in the UI.

## Architecture and trust model

```text
+---------------------+        +---------------------+
| CrateRun GUI (GPUI) |        |   craterun (CLI)    |
+----------+----------+        +----------+----------+
           |    Local JSON-RPC IPC        |
           |  (Unix socket / named pipe)  |
           +-------------+----------------+
                         v
            +-------------------------+
            |    craterund (daemon)   |
            |  trust, fs, scan, logs  |
            +---+------+------+---+---+
                |      |      |   |
      +---------+      |      |   +----------+
      v                v      v              v
    mise         Podman/Docker  git       SQLite +
  (trusted)       (untrusted)  (argv)     log files
```

Every imported or cloned repository starts as **untrusted**:

- Untrusted projects run inside a Podman or Docker container built from explicit argv lists (never through `sh -c` or `cmd /c`) with `--network=none`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, `--read-only`, `--tmpfs /tmp:rw,nosuid,size=256m`, and CPU, memory, and PID limits. Mounting host sockets (`docker.sock`, `podman.sock`, Windows `docker_engine` pipe) or the user home directory is rejected.
- Trusted projects run in an isolated per-project runtime environment managed by `mise` on the host after explicit user confirmation in the UI.
- Pre-run inspection previews exact install and run commands and runs heuristic checks (`craterun-scan`) for patterns such as `curl | sh`, npm lifecycle scripts, `build.rs`, references to sensitive paths (`.ssh`, `.aws`, `/etc/shadow`), and common typosquatting candidates. Results are labeled as findings to review, not a safety verdict.
- Sanitized logs strip non-SGR terminal escape sequences and control characters inside `craterund` before storing logs or sending lines to the UI, which renders plain text only.

## Run configuration (`.craterun.toml`)

Each repository can include a `.craterun.toml` file to declare its runtime, commands, non-secret environment variables, and suggested ports. When absent, `craterun-detect` inspects `package.json`, `.nvmrc`, `pyproject.toml`, `requirements.txt`, `Cargo.toml`, `rust-toolchain.toml`, and `go.mod` to propose a configuration for preview.

```toml
[project]
name = "example-web"
description = "Local web service"

[runtime]
name = "node"       # node | python | rust | go
version = "20"

[run]
install = "npm ci"
command = ["npm", "start"]
workdir = "."       # relative path inside repo; no ".." or absolute paths
timeout_s = 3600

[env]
NODE_ENV = "development"

[ports]
expose = [3000]     # proposal only; publishing requires explicit approval
```

Validation rules enforced by `schema/craterun-toml.schema.json` and `craterun-detect`:

- Shell operators (`|`, `;`, `&`, `$`, backticks, `<`, `>`, `(`, `)`, newlines, backslashes) are rejected rather than escaped.
- Environment variable keys containing `KEY`, `TOKEN`, `SECRET`, `PASSWORD`, `PASSWD`, or `CREDENTIAL` are rejected so secrets do not enter git.
- Unknown keys are rejected (`additionalProperties: false`).

## Portable mode and data locations

By default, CrateRun stores its SQLite database, sanitized logs, cloned repositories, cache, and IPC runtime files in the standard per-OS user data directory (`directories`).

To keep data alongside the binary (FR-47):

- Create an empty file named `portable.flag` next to the `CrateRun` executable, or
- Set the `CRATERUN_HOME` environment variable to a target directory.

## Keyboard shortcuts

| Shortcut (Windows / Linux) | Shortcut (macOS) | Action |
| --- | --- | --- |
| `Ctrl+K` | `Cmd+K` | Open command palette and search projects |
| `Ctrl+/` | `Cmd+/` | Show keyboard shortcuts |
| `Ctrl+Enter` | `Cmd+Enter` | Open pre-run preview for the active project |
| `Esc` | `Esc` | Close the active dialog or palette |
| `Tab` / `Shift+Tab` | `Tab` / `Shift+Tab` | Move focus between controls |

## Build and run from source

### Prerequisites

- Rust stable `>= 1.85` (for `ui/gpui` and `app/craterun-desktop`, which use Rust edition 2024; the core workspace requires `>= 1.82`) with `rustfmt` and `clippy`
- `git`
- `mise` (for trusted project environments)
- `podman` (recommended rootless on Linux) or `docker` (for untrusted container sandboxes)

On Linux, install the desktop build headers first (GPUI supports both Wayland and X11 with Vulkan):

```bash
# Debian / Ubuntu
sudo apt-get update
sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libvulkan-dev libfontconfig1-dev pkg-config

# Arch Linux / Omarchy
sudo pacman -S --needed libxcb libxkbcommon libxkbcommon-x11 vulkan-icd-loader vulkan-headers fontconfig pkgconf

# Fedora
sudo dnf install libxcb-devel libxkbcommon-devel libxkbcommon-x11-devel vulkan-loader-devel vulkan-headers fontconfig-devel pkgconf-pkg-config
```

On Windows, `--release` builds require the Windows 10 or 11 SDK (`fxc.exe`, included with Visual Studio Build Tools) so GPUI can compile HLSL shaders.

### Run the desktop app

```bash
cargo run --release --manifest-path app/craterun-desktop/Cargo.toml
```

### Build release binaries

```bash
# Desktop single binary (includes auto-start daemon)
cargo build --release --manifest-path app/craterun-desktop/Cargo.toml
# Windows: app/craterun-desktop/target/release/CrateRun.exe
# macOS / Linux: app/craterun-desktop/target/release/CrateRun

# Companion CLI (optional)
cargo build --release -p craterun-cli
# Output: target/release/craterun (or craterun.exe)
```

## Current limitations

| Area | Current status |
| --- | --- |
| Secrets storage | `craterun-secrets` defines the `KeychainBackend` trait and masks injected values in process logs (best effort), while `craterund` currently uses an in-memory `MemoryKeychain` rather than persistent native OS keychain storage |
| Install-phase sandbox networking | Untrusted container runs default to `--network=none`; scoped egress allowlisting for package installation is not yet implemented |
| Post-v1 foundation crates | `craterun-ai`, `craterun-analysis`, `craterun-deps`, `craterun-plugins`, and `craterun-update` hold early schema and validation types; network-dependent features stay off by default |
| Pre-stable binaries | Early builds are unsigned, so Windows SmartScreen and macOS Gatekeeper may warn on first launch |

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) for the full license text and [NOTICE](NOTICE) for copyright and third-party dependency attributions.
