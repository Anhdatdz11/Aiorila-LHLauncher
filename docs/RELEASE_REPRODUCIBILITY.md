# Release Reproducibility & Input Provenance

This document records how `Aiorila-LHLauncher` and its packaged backend runtime artifacts are assembled, what inputs are public vs. external/restricted, and how to verify builds before signing or publishing.

> **Important:** No private Ed25519 signing keys, player saves, or restricted game runtime assets are stored in this repository.

## 1. Input Classification

| Component | Source | Classification | Verification |
| --- | --- | --- | --- |
| Launcher Rust (`src-tauri`, `installer`, `uninstaller`, `updater`, `crates/lh-tuf-core`) | This repository (`Cargo.lock`) | Public | `cargo test --workspace --locked --offline` |
| Launcher UI (`src`, `src-installer`, `src-uninstaller`) | This repository (`package-lock.json`) | Public | `npx tsc --noEmit`, `npm run build`, `npm run build:installer`, `npm run build:uninstaller` |
| Feedback service | Private repository | Not published | Tested separately |
| `lh-server.exe` | `OverField-LH-Core` release build (`--locked --offline`) | Public source (built externally into release dir) | Static CRT check (`VCRUNTIME140.dll` absent), SHA-256 recorded |
| Embedded Python 3.11 runtime + broker (`lhcore_guest_backend.py`, `launcher_profile_tool.py`, `observe_dispatch.py`) | `OverField-LocalPlay` checkout + PSF embeddable zip | External input | Leak regex scan + deterministic `backend-runtime.zip` SHA-256 |
| Game client & compiled CN Nov25 catalog | User-supplied local installation | Restricted (never redistributed in git) | Manifest SHA-256 (`derived_manifest.sha256.json`) |

## 2. Pinned Toolchains (Verified Baseline)

- **Rust:** `1.98.1` (MSVC target on Windows x64)
- **Node.js:** `20+` (verified on `v26.13.0`)
- **Python:** `3.11.9` (stdlib-only broker scripts)

## 3. Pre-Signing Artifact Verification

When packaging a backend release with `scripts/package_backend_release.py`:

```powershell
python scripts/package_backend_release.py `
  --version <VERSION> `
  --lh-server <PATH_TO_LH_SERVER_EXE> `
  --localplay <PATH_TO_LOCALPLAY> `
  --python-runtime <PATH_TO_EMBED_PYTHON> `
  --provenance-report <OUTPUT_DIR>\provenance.json
```

The script verifies:
1. `lh-server.exe` does not dynamically depend on `VCRUNTIME140.dll`.
2. Packaged broker/runtime files contain no forbidden local user paths, tokens, or keys.
3. Optional `--provenance-report` emits input SHA-256 digests, Python/platform metadata, and output artifact SHA-256 digests so clean-Windows rebuilds can compare outputs byte-for-byte before signing.

## 4. Clean-Windows Reproduction Checklist

1. Check out the exact Launcher and Core tags into clean directories.
2. Run `npm ci` and build all three UIs (`npm run build`, `npm run build:installer`, `npm run build:uninstaller`).
3. Run `npx tsc --noEmit`.
4. Run `cargo test --workspace --locked --offline -- --test-threads=2`.
5. Run `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`.
6. Compare generated SHA-256 sums against the provenance report prior to signing channels.
7. Never publish or distribute signing keys, saves, logs, or restricted assets.
