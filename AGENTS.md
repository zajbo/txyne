# AGENTS.md

Guide for AI agents and developers working on Txyne. Facts here were checked against the code. If the code and this file disagree, the code wins, and this file should be fixed.

## What Txyne is

Txyne is a Windows desktop translator. It is one `txyne.exe` with no installer. It is written in Rust (2024 edition) with `egui`/`eframe` (glow) for the UI.

- **Text:** select text in any program and press Ctrl+Alt+T, or type or paste text and press Ctrl+Enter.
- **Backends:** `Backend::Local` downloads the llama.cpp `llama-server` and runs a GGUF model. `Backend::Api` uses any OpenAI-compatible endpoint.
- **Documents:** DOCX, ODT, EPUB, PDF, HTML, SRT/VTT and more (`src/docs.rs`).
- **Pictures and scanned PDFs:** a small built-in detector (`src/ocr.rs`, models in `assets/ocr/`) finds the text areas. The OCR/Vision model reads them, the translation model translates them, and `src/imgtrans.rs` draws the text back in place. This runs when the option "Keep formatting in translated pictures" is on.
- **PDFs with a text layer:** BabelDOC keeps the layout when it is installed. It is an optional download in About, pinned to `BABELDOC_VERSION` in `src/babeldoc.rs`, and runs as a subprocess. Without it, `src/pdfkeep.rs` translates the text.
- **Voice input:** push-to-talk. The default speech model is `DEFAULT_VOICE_MODEL` in `src/voice.rs`, run through `transcribe-rs`. ONNX Runtime is downloaded on first use.
- **Updates:** from GitHub Releases. About has one update button per component: the program, the llama.cpp engine, the speech model and BabelDOC.

## Repository layout

```
src/
  main.rs        entry point; single-instance check, starts the app
  app.rs         the UI (TxyneApp): tabs, settings, About, queue, tray, hotkey
  config.rs      user config (TOML), defaults, models_dir override
  brand.rs       compile-time branding (name, tagline, accent, logo) from branding/<brand>/
  engine.rs      downloads and runs llama-server
  llm.rs         client for OpenAI-compatible chat completions
  models.rs      model catalogue, Hugging Face downloads, GGUF header reading
  docs.rs        reading of document formats
  keepfmt.rs     translation of DOCX/ODT/EPUB/HTML/SRT with the format kept
  pdfkeep.rs     PDF translation without BabelDOC
  babeldoc.rs    BabelDOC install, rollback, removal and the subprocess run
  scanpdf.rs     scanned PDF translation
  ocr.rs         built-in text detector and reader (ONNX)
  imgtrans.rs    picture text reading back into the picture
  export.rs      saving results
  pdfview.rs     side-by-side PDF view
  voice.rs       microphone, speech model, default voice model
  canary.rs      optional Canary voice model
  lang.rs        language list and detection
  hw.rs          hardware detection for model recommendations
  download.rs    download helper with progress
  update.rs      updates and rollback from GitHub Releases (repo zajbo/txyne)
  platform.rs    Windows-specific code (window, job objects, single instance, notifications)
  applog.rs      application log
build.rs         picks branding/<TXYNE_BRAND> (default: default)
branding/        brand folders; branding/default is the public one
docs/            user and developer docs
.github/workflows/build.yml   Windows build and release workflow
.cargo/config.toml            cross-compile settings for x86_64-pc-windows-gnu
```

Config, models and engine data live in `%LOCALAPPDATA%\Txyne`. The models folder can be changed with `models_dir`.

## Build and test

Native build on Windows:

```
cargo build --release                       # -> target/release/txyne.exe
TXYNE_BRAND=<folder> cargo build --release  # with a folder from branding/
```

Cross-compile from Linux (used in cloud sandboxes):

```
sudo apt-get install mingw-w64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

Unit tests: `cargo test`. Lint: `cargo clippy`. Keep new code free of warnings.

**Formatting:** do not run `cargo fmt` over the whole repository. It reformats untouched files. Format only the code you change.

## Release flow

- The workflow is `.github/workflows/build.yml`, on `windows-latest`. It runs on a tag `v*` or from the Actions tab (*Run workflow*).
- A tag run attaches `txyne.exe` and a zip to the GitHub Release.
- Bump `version` in `Cargo.toml` before tagging.
- **Updater contract:** `update.rs` reads `releases/latest` on `zajbo/txyne` and looks for an asset named exactly `txyne.exe`. Renaming it breaks the update button.

## Branding

- `branding/default/` is the public brand.
- Private brand folders are excluded in `.gitignore`. They must not be committed, and their names, logos and customer details must not appear in code, docs, commits or PR descriptions.
- The window, taskbar and tray icon always show the Txyne "T". The brand logo appears only in the tab bar.

## Decisions already taken (do not change without asking the owner)

- **UI language is English.** Docs are English, except `README.cs.md`, which is the Czech README. Keep both READMEs matching.
- **App description** is the one in `brand.rs`. Do not call the app a universal translator.
- **About:** one update button per component.
- **Radio buttons** are stacked vertically. **Sections** in settings use the `section()` helper with a horizontal rule.
- **Model download** uses one text field with the full Hugging Face repo name, for example `tencent/Hy-MT3-7B-GGUF:Q4_K_M`.
- **Voice model** is user-definable (`cfg.voice_model`, `owner/repo@revision`).
- **Preview** opens a finished file or picture in its own program, from a temp copy.

## Conventions for contributors

- Pull requests go to `main`. Keep each PR to one goal.
- Keep code, UI strings, comments and docs in English.
- When a user-visible install or everyday-use step changes, update both READMEs.
- Check facts in the code before writing them into docs. Do not copy numbers or model names from memory.
- Do not add a dependency without a reason; the binary is meant to stay small.

## Known open issues (as of 0.7.0)

- **Mixed PDFs:** a PDF with a text layer is translated as text. The text inside its pictures is not translated, and no warning is shown.
- **Voice:** "no speech recognised" was reported on some machines with an earlier model. Confirm on a real Windows machine.
- **Model downloads** from the Hugging Face CDN cannot be tested in sandboxes that block it.

## Working in a cloud sandbox

- Windows GUI and voice cannot be tested on Linux. Use the GitHub Actions build for Windows checks.
- Linux UI checks work with Xvfb and `xdotool`. They need `libgtk-3-dev`, `libxdo-dev`, `libasound2-dev` and `libxkbcommon-x11-0`. Focus the window with `xdotool windowfocus` before typing.
- BabelDOC is not installed in the sandbox, so its output can only be checked on Windows.
