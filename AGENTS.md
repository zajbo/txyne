# AGENTS.md

Guide for any AI agent or developer working on Txyne. It is written so the project can be handed over without any prior chat history. Facts here were checked against the code on `main`; if code and this file disagree, the code wins and this file should be fixed.

## What Txyne is

Txyne ("InterGalactic Multi-Purpose-Entity Know-It-All") is a small Windows desktop helper. It is a single `txyne.exe` with no installer, no Python, no Node.

- **Translation:** select text in any program, press **Ctrl+Alt+T** (global hotkey, configurable), and the translation pops up. Typed or pasted text can be translated with **Ctrl+Enter**.
- **Local LLM:** runs entirely on the user's PC. Two backends:
  - `Backend::Local` - Txyne downloads the official llama.cpp Windows build of `llama-server` and runs it with a chosen GGUF model.
  - `Backend::Api` - any OpenAI-compatible `/v1/chat/completions` endpoint (Ollama, LM Studio, llama-server, or a cloud endpoint if the user sets one).
- **Voice input:** push-to-talk. `cpal` captures the microphone, and a NeMo speech model in ONNX format (Parakeet by default) is run through `transcribe-rs`. ONNX Runtime is loaded dynamically from a DLL that is downloaded on first use.
- **Language detection:** `whatlang`, with an *Auto-detect* option. Czech input goes to English by default, other input goes to Czech; the user picks the pair.
- **Updates and rollback:** in-app, from GitHub Releases. Each component has its own button in *About*: the program itself, the llama.cpp engine, and the speech model.

Tech stack: Rust 2024 edition, `egui`/`eframe` (glow backend) for the UI, `global-hotkey` and `tray-icon` for system integration, `ureq` for HTTP, `ort` / `transcribe-rs` for speech, `windows-sys` and `tauri-winrt-notification` on Windows.

## Repository layout

```
src/
  main.rs        entry point; single-instance check, starts the eframe app
  app.rs         the whole UI (TxyneApp): tabs, settings, About, tray, hotkey handling
  config.rs      user config (TOML), defaults, models_dir override
  brand.rs       compile-time branding (name, accent colour, logo) from branding/<brand>/
  engine.rs      downloads and runs llama-server (own backend)
  llm.rs         streaming client for OpenAI-compatible chat completions + health check
  models.rs      model catalogue, Hugging Face downloads, GGUF header reading
  download.rs    file download helper with progress
  hw.rs          hardware detection, used for model recommendations
  lang.rs        language list and detection
  voice.rs       microphone capture, ONNX speech model, default voice model constant
  canary.rs      Canary voice model support
  update.rs      self-update and rollback from GitHub Releases (repo: zajbo/txyne)
  platform.rs    Windows-specific code (window show/hide, single instance, notifications)
build.rs         picks branding/<TXYNE_BRAND> (default: default) and copies it into OUT_DIR
branding/        brand folders; branding/default is the public one
docs/            user and developer docs (BUILD, BRANDING, images); README.md + README.cs.md
.github/workflows/build.yml   Windows build and release workflow
.cargo/config.toml            cross-compile settings for x86_64-pc-windows-gnu
```

Config, models and engine data live under the user's `%LOCALAPPDATA%\Txyne` (default models folder `%LOCALAPPDATA%\Txyne\models`, overridable with `models_dir`).

## Build, test, lint

Native build (on Windows, or any host with the Rust toolchain for the target):

```
cargo build --release                       # -> target/release/txyne.exe on Windows
TXYNE_BRAND=<folder> cargo build --release  # build with a branding folder from branding/
```

Cross-compile for Windows from Linux (used in cloud sandboxes):

```
sudo apt-get install mingw-w64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

Tests are unit tests (`#[test]`) in `voice.rs`, `update.rs`, `models.rs` and `lang.rs`. Run them with:

```
cargo test
```

Lint: `cargo clippy`. Keep new code free of warnings.

**Formatting:** do not run `cargo fmt` over the whole repository. It reformats untouched files and produces unrelated diffs. Format only the code you change, or follow the style of the surrounding lines.

## Release flow

Workflow: `.github/workflows/build.yml`, runner `windows-latest`.

- **Manual build:** Actions tab -> *Build Windows exe* -> *Run workflow*. The `brand` input selects a folder in `branding/` (default `default`). Result: a `txyne-win64-<brand>` artifact with `txyne.exe` and a zip.
- **Release:** push a tag matching `v*` (for example `v0.3.0`). The workflow builds, and attaches `txyne.exe` and `txyne-win64.zip` to the GitHub Release, with generated release notes.
- Bump `version` in `Cargo.toml` before tagging.
- **Updater contract:** `update.rs` calls `releases/latest` on `zajbo/txyne` and looks for an asset named exactly `txyne.exe`. Renaming that asset or publishing a release without it breaks the in-app update button.

Current state (2026-12): `Cargo.toml` is at 0.2.0. Check the repository's tags and releases before assuming a release exists.

## Branding

- `branding/default/` is the public brand: name "Txyne", accent `#7C5CFF`, the Txyne logo.
- Other brand folders (for example for a company) are kept **out of the public repository**. `.gitignore` excludes `branding/init-cz/`. Private brand names, customer logos and customer-specific text must not be committed or named in this repository, in code, docs, commit messages or PR descriptions.
- `brand.toml` fields: `name`, `tagline`, `accent`, `vendor`, `website`. The logo is `logo.png`.
- Window, taskbar and tray icon always show the Txyne "T", whatever the brand. The brand logo appears only in the tab bar.

## Decisions already taken (do not change without asking the owner)

- **UI language is English.** No Czech text in the UI. Docs: the README exists in English (`README.md`) and Czech (`README.cs.md`); other docs are English.
- **App description** is "InterGalactic Multi-Purpose-Entity Know-It-All" / "Multi-Purpose-Entity", not "universal translator".
- **Window, taskbar and tray icon** always show the Txyne "T". The brand logo is shown only in the tab bar.
- **About tab:** one update button per component (Txyne, llama.cpp engine, speech model), not one button for everything.
- **Radio buttons** are stacked vertically, one per line.
- **Sections** in the settings UI are separated by a horizontal rule and spacing, using the helpers `section()` and `section_line()` in `app.rs`. Use them for new sections.
- **Model download** uses one plain text field with the full Hugging Face repo name (for example `tencent/Hy-MT3-7B-GGUF:Q4_K_M`). Do not split it into vendor / name / quantisation fields.
- **Voice model** is user-definable (`cfg.voice_model`, an `owner/repo@revision` spec). The default is `DEFAULT_VOICE_MODEL` in `voice.rs` (Parakeet TDT v3 ONNX, pinned to `onnx-asr-v0.13`). Canary 1B v2 is an optional alternative. Only ONNX models that `transcribe-rs` supports work; GGUF models from other projects do not.
- **Models folder:** the user can choose a shared folder (`models_dir`), for example to share with LM Studio.
- **Context slider** maximum follows the model's `<arch>.context_length` read from the GGUF header; the number field accepts larger values.

## Conventions for contributors

- **Pull requests go to `main`.** Work on a feature branch, open a PR, and keep the PR focused on one goal.
- Keep code, UI strings, comments and docs in English. The user may write to you in Czech, but the repository stays English (except `README.cs.md`).
- Do not commit secrets, tokens, private branding, customer names or logos. Public docs describe private branding only in general terms.
- Verify facts in the code before writing them into docs. Do not copy numbers or names from memory; for example, the default voice model and the llama.cpp fallback tag (`FALLBACK_TAG` in `engine.rs`) change over time.
- When you change user-visible behaviour, update both READMEs if the change affects the install or everyday-use steps, and the relevant file under `docs/`.
- Do not add a new dependency without a reason; the binary is meant to stay small.

## Known open issues (as of 2026-12-21)

- Voice input has returned "no speech recognised" on some machines with the default model. A likely cause (the NeMo ONNX file was fetched from a moving branch instead of the pinned `onnx-asr-v0.13` tag) was identified; confirm on a real Windows machine before closing it.
- The in-app updater and the README download link depend on a GitHub Release with a `txyne.exe` asset. Until a release is published, both point to nothing.
- Model downloads from the Hugging Face CDN cannot be tested from sandboxed cloud environments; test them on a real machine.

## Working in a cloud sandbox

- Windows GUI and voice cannot be tested in a Linux sandbox. Compile with the cross-compile steps above and test on Windows, or use the GitHub Actions build.
- Linux UI checks are possible with Xvfb and `xdotool` (needs `libgtk-3-dev`, `libxdo-dev`, `libasound2-dev`, `libxkbcommon-x11-0`). Focus the window with `xdotool windowfocus` before typing.
- The HF CDN is blocked by the sandbox proxy in some environments, so real model downloads will fail there.
