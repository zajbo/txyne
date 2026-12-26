//! Persistent configuration (TOML in %LOCALAPPDATA%\Txyne\config.toml) and data paths.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const APP_NAME: &str = "Txyne";

pub const DEFAULT_PROMPT: &str = "You are a professional translator. Translate the user's text from {source} to {target}. \
Preserve meaning, tone, formatting, line breaks, names and numbers. \
Output only the translation: no explanations, no notes, no quotes.";

pub const DEFAULT_IMAGE_PROMPT: &str = "Read all the text in this image exactly as written, in its original language, \
keeping line breaks and reading order. Output only the text: no description, no comments, no translation. \
If there is no text, output nothing.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    /// Any OpenAI-compatible endpoint (Ollama, LM Studio, llama-server, cloud...).
    Api,
    /// Txyne downloads and runs its own llama.cpp `llama-server`.
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineVariant {
    Cpu,
    Vulkan,
}

impl EngineVariant {
    pub fn label(self) -> &'static str {
        match self {
            EngineVariant::Cpu => "CPU",
            EngineVariant::Vulkan => "Vulkan (GPU)",
        }
    }
    /// Part of the llama.cpp release asset name: llama-bXXXX-bin-win-{tag}-x64.zip
    pub fn asset_tag(self) -> &'static str {
        match self {
            EngineVariant::Cpu => "cpu",
            EngineVariant::Vulkan => "vulkan",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // --- general ---
    pub hotkey: String,
    pub capture_selection: bool,
    pub auto_translate_on_hotkey: bool,
    pub notify_on_done: bool,
    pub start_hidden: bool,
    pub hide_on_minimize: bool,
    pub close_to_tray: bool,
    /// Smart pair: text in `primary_lang` (or close relatives) goes to `secondary_lang`,
    /// anything else goes to `primary_lang`. Codes are ISO 639-1.
    pub primary_lang: String,
    pub secondary_lang: String,
    /// Languages added to the built-in list, e.g. "sw Swahili, eu Basque".
    pub extra_languages: String,
    /// Three languages pinned at the top of the language dropdowns (ISO codes).
    pub favorite_langs: Vec<String>,

    // --- LLM ---
    pub backend: Backend,
    pub api_url: String,
    pub api_key: String,
    pub api_model: String,
    pub temperature: f32,
    pub system_prompt: String,
    /// Vision model for reading images (OCR), taken from the API endpoint above.
    pub image_model: String,
    /// Instruction sent with every image.
    pub image_prompt: String,
    /// Seconds to wait for the model's answer to one image (slow CPUs need a lot).
    pub image_timeout_s: u32,
    /// Translate the text inside a dropped picture and save a translated copy of the picture.
    #[serde(default)]
    pub keep_picture: bool,
    /// Vision projector (`mmproj-*.gguf`) for an OCR run. Set only on a copy of the config, never saved.
    #[serde(skip)]
    pub mmproj_file: String,

    // --- local engine ---
    pub engine_variant: EngineVariant,
    pub local_model: String, // file name inside models dir
    pub ctx_size: u32,
    /// Folder for .gguf models; empty = default (%LOCALAPPDATA%\Txyne\models).
    pub models_dir: String,
    pub threads: u32, // 0 = auto
    /// Minutes the model stays in RAM after last use. 0 = keep while app runs.
    pub keep_alive_min: u32,
    pub unload_on_exit: bool,
    pub port: u16,

    // --- voice ---
    pub voice_enabled: bool,
    pub voice_preload: bool,
    /// Hugging Face repo of the speech model ("owner/repo" or "owner/repo@revision").
    pub voice_model: String,
    /// Language spoken into the microphone (Canary needs a hint).
    pub voice_lang: String,
    /// Input device name; empty = system default.
    pub mic_device: String,
    pub notify_only_background: bool,
    /// Let the LLM identify the source language before translating.
    pub auto_detect: bool,
    /// "dark" | "light" | "system"
    pub theme: String,
    /// Manually chosen source language when auto_detect is off.
    pub source_lang: String,
    /// Translate PDFs with BabelDOC (keeps the layout) when it is installed.
    pub pdf_babeldoc: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Ctrl+Alt+T".into(),
            capture_selection: true,
            auto_translate_on_hotkey: true,
            notify_on_done: true,
            start_hidden: false,
            hide_on_minimize: false,
            close_to_tray: false,
            primary_lang: "cs".into(),
            secondary_lang: "en".into(),
            extra_languages: String::new(),
            favorite_langs: vec!["en".into(), "de".into(), "cs".into()],
            backend: Backend::Local,
            api_url: "http://localhost:11434/v1".into(),
            api_key: String::new(),
            api_model: String::new(),
            temperature: 0.2,
            system_prompt: DEFAULT_PROMPT.into(),
            image_model: String::new(),
            image_prompt: DEFAULT_IMAGE_PROMPT.into(),
            image_timeout_s: 5000,
            keep_picture: false,
            mmproj_file: String::new(),
            engine_variant: EngineVariant::Cpu,
            local_model: String::new(),
            ctx_size: 8192,
            models_dir: String::new(),
            threads: 0,
            keep_alive_min: 15,
            unload_on_exit: true,
            port: 18733,
            voice_enabled: true,
            voice_preload: false,
            voice_model: crate::voice::DEFAULT_VOICE_MODEL.into(),
            voice_lang: "cs".into(),
            mic_device: String::new(),
            notify_only_background: false,
            auto_detect: true,
            theme: "dark".into(),
            source_lang: "cs".into(),
            pdf_babeldoc: true,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        migrate_old_config();
        let cfg: Self = std::fs::read_to_string(config_file())
            .ok()
            .and_then(|s| toml::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        set_models_override(&cfg.models_dir);
        cfg
    }

    pub fn save(&self) {
        set_models_override(&self.models_dir);
        let path = config_file();
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = std::fs::write(path, s);
        }
    }
}

/// Settings file: in the data folder, next to the engine, models, voice and log.
fn config_file() -> PathBuf {
    data_dir().join("config.toml")
}

/// Older versions kept the settings in %APPDATA%\Txyne. If that file exists and the new one does not,
/// it is copied over once. The old file is left in place.
fn migrate_old_config() {
    let old = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP_NAME).join("config.toml");
    let new = config_file();
    if !new.exists() && old.is_file() && std::fs::copy(&old, &new).is_ok() {
        log::info!("settings copied from {} to {}", old.display(), new.display());
    }
}

/// %LOCALAPPDATA%\Txyne
pub fn data_dir() -> PathBuf {
    let d = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME);
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn sub_dir(name: &str) -> PathBuf {
    let d = data_dir().join(name);
    let _ = std::fs::create_dir_all(&d);
    d
}

static MODELS_OVERRIDE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Sets the user's models folder from the config (empty = default).
pub fn set_models_override(path: &str) {
    if let Ok(mut o) = MODELS_OVERRIDE.write() {
        *o = path.trim().to_string();
    }
}

/// Current models folder: the user's choice, or %LOCALAPPDATA%\Txyne\models.
pub fn models_dir() -> PathBuf {
    let custom = MODELS_OVERRIDE.read().map(|o| o.clone()).unwrap_or_default();
    if custom.is_empty() {
        return sub_dir("models");
    }
    let d = PathBuf::from(custom);
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn engine_dir() -> PathBuf {
    sub_dir("engine")
}
pub fn voice_dir() -> PathBuf {
    sub_dir("voice")
}
