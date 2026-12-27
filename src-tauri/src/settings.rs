use crate::db::Db;
use anyhow::Result;
use serde::{Deserialize, Serialize};

pub const GEMINI_CONTEXT: u32 = 65_536;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub user_name: String,
    /// Which backend answers: "local" (llama-server) or "gemini" (Google's cloud API, opt-in).
    pub provider: String,
    pub gemini_api_key: String,
    pub gemini_model: String,
    /// Gemini's OpenAI-compatible endpoint.
    pub gemini_url: String,
    /// Base URL of llama-server (OpenAI-compatible).
    pub server_url: String,
    pub api_key: String,
    /// Start llama-server ourselves when Jackson launches.
    pub autostart_server: bool,
    pub server_binary: String,
    pub model_path: String,
    pub mmproj_path: String,
    pub port: u16,
    pub ctx_size: u32,
    pub gpu_layers: i32,
    pub threads: u32,
    pub batch_size: u32,
    pub extra_args: String,
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: i32,
    pub repeat_penalty: f32,
    pub max_tokens: u32,
    pub seed: i64,
    pub thinking: bool,
    pub system_prompt_extra: String,
    pub allowed_folders: Vec<String>,
    pub hotkey: String,
    pub memory_enabled: bool,
    pub notifications: bool,
    pub theme: String,
    /// Set once the first-launch wizard has been completed or skipped.
    pub onboarded: bool,
    pub mcp_servers: Vec<crate::mcp::McpServerConfig>,
    pub skills_disabled: Vec<String>,
    pub plugins_disabled: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default();
        Settings {
            user_name: String::new(),
            provider: "local".into(),
            gemini_api_key: String::new(),
            gemini_model: "gemini-flash-latest".into(),
            gemini_url: "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            server_url: "http://127.0.0.1:8080".into(),
            api_key: String::new(),
            autostart_server: false,
            server_binary: String::new(),
            model_path: String::new(),
            mmproj_path: String::new(),
            port: 8080,
            ctx_size: 8192,
            gpu_layers: 99,
            threads: std::thread::available_parallelism().map(|n| (n.get() / 2).max(2) as u32).unwrap_or(4),
            batch_size: 512,
            extra_args: String::new(),
            temperature: 0.6,
            top_p: 0.9,
            top_k: 20,
            repeat_penalty: 1.05,
            max_tokens: 1024,
            seed: -1,
            thinking: false,
            system_prompt_extra: String::new(),
            allowed_folders: ["Documents", "Downloads", "Desktop"]
                .iter()
                .map(|d| format!("{home}/{d}"))
                .collect(),
            hotkey: "Super+J".into(),
            memory_enabled: true,
            notifications: true,
            theme: "system".into(),
            onboarded: false,
            mcp_servers: vec![],
            skills_disabled: vec![],
            plugins_disabled: vec![],
        }
    }
}

impl Settings {
    pub fn load(db: &Db) -> Settings {
        db.get_setting("settings")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<()> {
        db.set_setting("settings", &serde_json::to_string(self)?)
    }

    pub fn is_gemini(&self) -> bool {
        self.provider == "gemini"
    }

    /// Context budget for prompts. Gemini accepts far more; this caps cost and free-tier token use.
    pub fn context_tokens(&self) -> u32 {
        if self.is_gemini() { GEMINI_CONTEXT } else { self.ctx_size }
    }

    pub fn base_url(&self) -> String {
        self.server_url.trim_end_matches('/').trim_end_matches("/v1").to_string()
    }
}
