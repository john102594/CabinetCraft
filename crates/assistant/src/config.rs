//! AI connector profiles: provider presets, the local settings file and the active connector.
//!
//! Tokens live only in `~/.config/cabinetcraft/ai.json` (owner-only permissions on Unix), never in
//! document files (`.cabprt` / `.cabprj`).

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "ai.json";

/// Wire protocol of a connector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// OpenAI Chat Completions API and compatible gateways.
    #[default]
    OpenAi,
    /// Anthropic Messages API.
    Anthropic,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Protocol::OpenAi => "OpenAI-compatible",
            Protocol::Anthropic => "Anthropic",
        }
    }
}

/// One provider configuration: endpoint, model and credentials.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connector {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub protocol: Protocol,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    /// Reasoning effort sent with requests (empty = provider default).
    #[serde(default)]
    pub effort: String,
    /// Send a stable `x-opencode-session` header with the conversation id (OpenCode Go).
    #[serde(default)]
    pub session_header: bool,
}

impl fmt::Debug for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connector")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &if self.api_key.is_empty() { "" } else { "***" })
            .field("effort", &self.effort)
            .field("session_header", &self.session_header)
            .finish()
    }
}

impl Connector {
    /// Full URL of an API path below the configured base URL.
    pub fn endpoint(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.base_url.trim().trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    /// Basic validation before a request: URL shape and model present.
    pub fn validate(&self) -> Result<(), String> {
        let base = self.base_url.trim();
        if base.is_empty() {
            return Err("the connector needs a base URL".into());
        }
        if !base.starts_with("http://") && !base.starts_with("https://") {
            return Err("the base URL must start with http:// or https://".into());
        }
        if self.model.trim().is_empty() {
            return Err("the connector needs a model".into());
        }
        Ok(())
    }

    /// True for endpoints on the local machine (Ollama, LM Studio…), where a token is optional.
    pub fn is_local(&self) -> bool {
        let base = self.base_url.trim().to_ascii_lowercase();
        ["://localhost", "://127.0.0.1", "://[::1]", "://0.0.0.0"]
            .iter()
            .any(|host| base.contains(host))
    }

    /// The connector is remote and has no API token configured yet.
    pub fn missing_token(&self) -> bool {
        !self.is_local() && self.api_key.trim().is_empty()
    }
}

fn preset(
    id: &str,
    name: &str,
    protocol: Protocol,
    base_url: &str,
    model: &str,
    session_header: bool,
) -> Connector {
    Connector {
        id: id.into(),
        name: name.into(),
        protocol,
        base_url: base_url.into(),
        model: model.into(),
        api_key: String::new(),
        effort: String::new(),
        session_header,
    }
}

/// Known providers ready to configure with a token. Models are editable defaults.
pub fn presets() -> Vec<Connector> {
    vec![
        preset(
            "openai",
            "OpenAI",
            Protocol::OpenAi,
            "https://api.openai.com/v1",
            "gpt-4.1-mini",
            false,
        ),
        preset(
            "opencode-go",
            "OpenCode Go",
            Protocol::OpenAi,
            "https://opencode.ai/inference/go/openai/v1",
            "deepseek-v4.1-flash",
            true,
        ),
        preset(
            "anthropic",
            "Anthropic (Claude)",
            Protocol::Anthropic,
            "https://api.anthropic.com/v1",
            "claude-sonnet-4-5",
            false,
        ),
        preset(
            "gemini",
            "Google Gemini",
            Protocol::OpenAi,
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "gemini-2.5-flash",
            false,
        ),
        preset(
            "openrouter",
            "OpenRouter",
            Protocol::OpenAi,
            "https://openrouter.ai/api/v1",
            "openai/gpt-4.1-mini",
            false,
        ),
        preset(
            "deepseek",
            "DeepSeek",
            Protocol::OpenAi,
            "https://api.deepseek.com/v1",
            "deepseek-chat",
            false,
        ),
        preset(
            "groq",
            "Groq",
            Protocol::OpenAi,
            "https://api.groq.com/openai/v1",
            "llama-3.3-70b-versatile",
            false,
        ),
        preset(
            "mistral",
            "Mistral",
            Protocol::OpenAi,
            "https://api.mistral.ai/v1",
            "mistral-large-latest",
            false,
        ),
        preset(
            "xai",
            "xAI (Grok)",
            Protocol::OpenAi,
            "https://api.x.ai/v1",
            "grok-3",
            false,
        ),
        preset(
            "ollama",
            "Ollama (local)",
            Protocol::OpenAi,
            "http://localhost:11434/v1",
            "llama3.1",
            false,
        ),
        preset(
            "custom",
            "Custom (OpenAI-compatible)",
            Protocol::OpenAi,
            "",
            "",
            false,
        ),
    ]
}

/// Local AI settings: connector list and the connector used by the chat panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub active: Option<String>,
    pub connectors: Vec<Connector>,
}

impl Config {
    /// Default settings file path.
    pub fn path() -> Option<PathBuf> {
        cabinetcraft_core::config::dir().map(|d| d.join(FILE_NAME))
    }

    /// Reads the local settings; a missing or broken file means an empty configuration.
    pub fn load() -> Config {
        let Some(path) = Self::path() else {
            return Config::default();
        };
        Self::load_from(&path).unwrap_or_else(|e| {
            eprintln!("[assistant] {e}");
            Config::default()
        })
    }

    /// Reads settings from an explicit path; missing file means defaults.
    pub fn load_from(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                if text.trim().is_empty() {
                    return Ok(Config::default());
                }
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes the settings with owner-only permissions.
    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::path() else {
            return Err("no configuration folder".into());
        };
        self.save_to(&path)
    }

    /// Writes the settings to an explicit path with owner-only permissions on Unix.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        cabinetcraft_core::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        restrict(path);
        Ok(())
    }

    /// The chosen connector, or the first one when none is chosen.
    pub fn active_connector(&self) -> Option<&Connector> {
        self.active
            .as_deref()
            .and_then(|id| self.connectors.iter().find(|c| c.id == id))
            .or_else(|| self.connectors.first())
    }

    pub fn connector(&self, id: &str) -> Option<&Connector> {
        self.connectors.iter().find(|c| c.id == id)
    }

    /// Makes an id unique among the configured connectors.
    pub fn unique_id(&self, base: &str) -> String {
        if !self.connectors.iter().any(|c| c.id == base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|id| !self.connectors.iter().any(|c| c.id == *id))
            .unwrap_or_else(|| base.to_string())
    }

    /// Adds a connector (with a unique id) and returns the id it received.
    pub fn add(&mut self, mut connector: Connector) -> String {
        connector.id = self.unique_id(&connector.id);
        let id = connector.id.clone();
        self.connectors.push(connector);
        if self.active.is_none() {
            self.active = Some(id.clone());
        }
        id
    }

    /// Removes a connector and moves the active choice when needed.
    pub fn remove(&mut self, id: &str) {
        self.connectors.retain(|c| c.id != id);
        if self.active.as_deref() == Some(id) {
            self.active = self.connectors.first().map(|c| c.id.clone());
        }
    }
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        eprintln!("[assistant] {}: {e}", path.display());
    }
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-assistant-config-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE_NAME)
    }

    #[test]
    fn presets_include_the_expected_providers() {
        let list = presets();
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        for id in [
            "openai",
            "opencode-go",
            "anthropic",
            "gemini",
            "openrouter",
            "ollama",
        ] {
            assert!(ids.contains(&id), "missing preset {id}");
        }
        let go = list.iter().find(|c| c.id == "opencode-go").unwrap();
        assert_eq!(go.base_url, "https://opencode.ai/inference/go/openai/v1");
        assert!(go.session_header);
        assert!(go.validate().is_ok());
    }

    #[test]
    fn config_round_trip_and_permissions() {
        let path = temp_file("roundtrip");
        let mut config = Config::default();
        let mut conn = presets().into_iter().next().unwrap();
        conn.api_key = "sk-test-secret".into();
        conn.effort = "high".into();
        let id = config.add(conn);
        assert_eq!(config.active.as_deref(), Some(id.as_str()));
        config.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("sk-test-secret"));
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back, config);
        assert_eq!(back.active_connector().unwrap().api_key, "sk-test-secret");
        assert_eq!(back.active_connector().unwrap().effort, "high");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "the token file is owner-only");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn adding_duplicates_gets_unique_ids_and_removing_moves_active() {
        let mut config = Config::default();
        let openai = presets().into_iter().next().unwrap();
        let first = config.add(openai.clone());
        let second = config.add(openai);
        assert_eq!(first, "openai");
        assert_eq!(second, "openai-2");
        config.active = Some(second.clone());
        config.remove(&second);
        assert_eq!(config.active.as_deref(), Some("openai"));
        assert_eq!(config.connectors.len(), 1);
    }

    #[test]
    fn remote_connectors_need_a_token_but_local_ones_do_not() {
        let mut remote = presets().into_iter().next().unwrap();
        assert!(remote.missing_token());
        remote.api_key = "sk-test".into();
        assert!(!remote.missing_token());
        let local = Connector {
            base_url: "http://localhost:11434/v1".into(),
            ..presets().into_iter().next().unwrap()
        };
        assert!(local.is_local());
        assert!(!local.missing_token());
    }

    #[test]
    fn debug_hides_the_token() {
        let mut conn = presets().into_iter().next().unwrap();
        conn.api_key = "super-secret".into();
        let debug = format!("{conn:?}");
        assert!(!debug.contains("super-secret"));
        assert!(debug.contains("***"));
    }
}
