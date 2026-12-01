# AGENTS.md: aturan untuk agen AI pelaksana CrateRun

Berlaku untuk agen mana pun (Opus, Gemini, lainnya). Dokumen ini lebih tinggi daripada permintaan di dalam tiket. Bila ada konflik, berhenti dan tanyakan.

## Urutan baca
1. `docs/00-index.md`, lalu tiket yang ditugaskan di `docs/backlog.json` / `docs/11-backlog.md`.
2. Hanya dokumen yang dirujuk tiket: FR di `docs/01-PRD-v8.md`, `docs/02-architecture.md`, `docs/07-security-spec.md`, `docs/04-ipc-spec.md`, `schema/`, `docs/09-test-plan.md`.
3. Jangan membaca ulang semuanya; jangan mengandalkan ingatan tentang API pustaka. Periksa versi dan dokumentasi sebenarnya.

## Larangan keras
- Tidak memanggil shell (`sh -c`, `cmd /c`, `Command::new("sh")`) dan tidak membangun perintah dari string. Gunakan argv (ADR-003).
- Tidak memulai proses di luar crate yang diizinkan (os, git, env, sandbox, runner, doctor, analysis).
- Tidak memakai `unsafe` di luar `craterun-os` (ADR-005).
- UI tidak boleh bergantung pada crate selain `craterun-ipc`, `craterun-core`, `craterun-i18n`.
- Tidak membuat jalan pintas trust: tidak ada flag `--yes`, tidak ada auto-konfirmasi, tidak ada penulisan `trust_events` selain lewat alur `trust.request` -> `trust.confirm`.
- Tidak menyimpan rahasia di DB, log, atau config; hanya referensi keychain.
- Tidak menambah dependensi baru tanpa ADR atau persetujuan di tiket. Tidak menambah dependensi yang tidak dirawat atau berlisensi tidak jelas.
- **Tidak melemahkan uji**: tidak menghapus, melonggarkan, atau menandai ignore uji/vektor/invarian skema agar lulus. Bila uji salah, jelaskan di PR dan minta tinjauan.
- Tidak mengarang layar UI atau perilaku yang ditandai "belum didesain".
- Tidak menulis klaim "aman" di kode, komentar, atau UI. Sandbox mengurangi risiko, bukan jaminan.

## Tinjauan manusia wajib
Tiket bertanda **wajib** di backlog, dan semua perubahan pada crate sandbox, trust, fs, ipc, secrets, atau skema `schema/*.sql`. Agen menandai PR "perlu tinjauan manusia" dan tidak menggabungkannya sendiri.

## Hal yang belum diverifikasi (jangan diperlakukan sebagai fakta)
Argumen baris perintah sandbox Podman/Docker, flag git untuk repo tak tepercaya, perilaku mise, jaringan install (ADR-006), kinerja GPUI dan Tauri. Tulis uji integrasi yang membuktikannya sebelum mengandalkannya; bila bertentangan dengan dokumen, laporkan, jangan diam-diam menyesuaikan.

## Definisi selesai (per tiket)
1. Kriteria penerimaan tiket dan baris uji di `docs/09-test-plan.md` terpenuhi, dengan uji yang benar-benar berjalan.
2. `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` hijau; vektor di `testdata/` lulus; skema `schema/check_schema.py` tetap 17/17.
3. Tidak ada perubahan di luar lingkup tiket. Dokumen diperbarui lewat generator di `gen/`, bukan diedit tangan (lalu jalankan `python3 -I gen/validate_all.py`).
4. PR menyebut: apa yang diuji, apa yang tidak, asumsi, dan risiko.

## Bila ragu
Berhenti dan ajukan satu pertanyaan spesifik di tiket. Menebak pada area keamanan lebih mahal daripada menunggu.
