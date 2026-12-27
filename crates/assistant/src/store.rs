//! Per-document conversation memory, stored as JSON files in the configuration folder.
//!
//! Keys are document identities: `part:<canonical path>`, `project:<canonical path>` or a
//! temporary `part-unsaved:<id>` key for a part that has not been saved yet. The file name is a
//! hash of the key, so arbitrary paths never become file names.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::chat::{ChatMessage, Role};

pub const CHATS_DIR: &str = "chats";
/// How many recent messages are sent to the model from a stored conversation.
pub const HISTORY_LIMIT: usize = 32;
/// How many recent user turns keep their image attachments in a request.
pub const ATTACHMENT_TURNS: usize = 3;
/// Older tool results are cut to this many characters in later requests.
pub const OLD_TOOL_RESULT_CHARS: usize = 1500;

/// A conversation bound to one document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub key: String,
    /// Stable provider session id; used for OpenCode Go's `x-opencode-session` header.
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub updated_at: u64,
}

impl Conversation {
    pub fn new(key: impl Into<String>) -> Self {
        Conversation {
            key: key.into(),
            session_id: new_session_id(),
            messages: Vec::new(),
            updated_at: now(),
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = now();
    }

    /// Clears the messages and starts a fresh provider session.
    pub fn clear(&mut self) {
        self.messages.clear();
        self.session_id = new_session_id();
        self.touch();
    }

    /// Recent non-empty conversation messages, oldest first.
    pub fn history(&self, limit: usize) -> Vec<ChatMessage> {
        let mut out: Vec<ChatMessage> = self
            .messages
            .iter()
            .filter(|m| sendable(m))
            .cloned()
            .collect();
        if limit > 0 && out.len() > limit {
            out = out.split_off(out.len() - limit);
            trim_leading_tool_chain(&mut out);
        }
        out
    }

    /// History for one request: up to `limit` recent messages before the active turn plus the
    /// whole active turn (from the last user message on), so a long tool loop never drops the
    /// user's request or its earlier tool calls.
    pub fn request_history(&self, limit: usize) -> Vec<ChatMessage> {
        let all: Vec<ChatMessage> = self
            .messages
            .iter()
            .filter(|m| sendable(m))
            .cloned()
            .collect();
        let turn_start = all.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
        let cut = if limit > 0 && turn_start > limit {
            turn_start - limit
        } else {
            0
        };
        let mut out = all[cut..].to_vec();
        trim_leading_tool_chain(&mut out);
        compact_for_request(&mut out);
        out
    }
}

/// Keeps image attachments on the active turn and the previous turns, and cuts old tool results,
/// so a long conversation does not grow every request without bound.
fn compact_for_request(messages: &mut [ChatMessage]) {
    let last_user = messages.iter().rposition(|m| m.role == Role::User);
    let mut turns = 0usize;
    let mut keep_attachments = vec![false; messages.len()];
    for (index, message) in messages.iter().enumerate().rev() {
        if message.role == Role::User {
            turns += 1;
            keep_attachments[index] = turns <= ATTACHMENT_TURNS;
        }
    }
    for (index, message) in messages.iter_mut().enumerate() {
        if message.role == Role::User && !message.attachments.is_empty() && !keep_attachments[index]
        {
            let kinds: Vec<String> = message
                .attachments
                .iter()
                .map(|attachment| attachment.mime.clone())
                .collect();
            message.attachments.clear();
            if !message.content.trim().is_empty() {
                message.content.push_str("\n\n");
            }
            message.content.push_str(&format!(
                "[Earlier attachment not sent again: {}]",
                kinds.join(", ")
            ));
        }
        if message.role == Role::Tool
            && last_user.is_some_and(|last| index < last)
            && message.content.chars().count() > OLD_TOOL_RESULT_CHARS
        {
            let cut: String = message
                .content
                .chars()
                .take(OLD_TOOL_RESULT_CHARS)
                .collect();
            message.content =
                format!("{cut}\n[…cut from an earlier turn; call the tool again if needed]");
        }
    }
}

fn sendable(m: &ChatMessage) -> bool {
    m.role != Role::System
        && (!m.content.trim().is_empty()
            || !m.attachments.is_empty()
            || !m.tool_calls.is_empty()
            || m.tool_call_id.is_some())
}

/// Drops leading tool results whose call was trimmed away.
fn trim_leading_tool_chain(out: &mut Vec<ChatMessage>) {
    while out.first().is_some_and(|m| m.role == Role::Tool) {
        out.remove(0);
    }
}

/// A fresh provider session id.
pub fn new_session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("ses_{:x}{:x}", nanos as u64, std::process::id())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Stable hash of a document key (FNV-1a 64-bit).
fn key_hash(key: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Conversation files under the configuration folder (`~/.config/cabinetcraft/chats`).
#[derive(Clone, Debug, Default)]
pub struct Store {
    root: Option<PathBuf>,
}

impl Store {
    pub fn new() -> Self {
        Store {
            root: cabinetcraft_core::config::dir().map(|d| d.join(CHATS_DIR)),
        }
    }

    /// A store on an explicit folder, for tests.
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Store {
            root: Some(root.into()),
        }
    }

    /// A store that keeps nothing on disk.
    pub fn disabled() -> Self {
        Store { root: None }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// File used for a document key; `None` when the store is disabled.
    pub fn file_for(&self, key: &str) -> Option<PathBuf> {
        self.root
            .as_ref()
            .map(|root| root.join(format!("{:016x}.json", key_hash(key))))
    }

    /// Loads a conversation; missing or broken files start an empty conversation.
    pub fn load(&self, key: &str) -> Conversation {
        let Some(path) = self.file_for(key) else {
            return Conversation::new(key);
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Conversation::new(key);
        };
        match serde_json::from_str::<Conversation>(&text) {
            Ok(mut saved) => {
                saved.key = key.to_string();
                if saved.session_id.is_empty() {
                    saved.session_id = new_session_id();
                }
                saved
            }
            Err(e) => {
                eprintln!("[assistant] {}: {e}", path.display());
                Conversation::new(key)
            }
        }
    }

    /// Writes a conversation atomically with owner-only permissions on Unix.
    pub fn save(&self, conversation: &Conversation) -> Result<(), String> {
        let Some(path) = self.file_for(&conversation.key) else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(conversation).map_err(|e| e.to_string())?;
        cabinetcraft_core::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        restrict(&path);
        Ok(())
    }

    /// Removes the stored conversation of a document.
    pub fn remove(&self, key: &str) -> Result<(), String> {
        let Some(path) = self.file_for(key) else {
            return Ok(());
        };
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Moves a stored conversation after the document is saved under a new path. Any old
    /// conversation of the target path is replaced, even when the source has nothing stored.
    pub fn migrate(&self, old_key: &str, new_key: &str) -> Result<(), String> {
        if old_key == new_key {
            return Ok(());
        }
        self.remove(new_key)?;
        let Some(old_path) = self.file_for(old_key) else {
            return Ok(());
        };
        if !old_path.exists() {
            return Ok(());
        }
        let mut conversation = self.load(old_key);
        conversation.key = new_key.to_string();
        conversation.touch();
        self.save(&conversation)?;
        let _ = std::fs::remove_file(&old_path);
        Ok(())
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

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-assistant-store-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip_per_document() {
        let root = temp_root("roundtrip");
        let store = Store::with_root(&root);
        let mut part = Conversation::new("part:/tmp/cocina.cabprt");
        part.messages.push(ChatMessage::user("Hola"));
        part.messages
            .push(ChatMessage::assistant("Hola, ¿qué diseñamos?"));
        part.touch();
        store.save(&part).unwrap();
        let mut project = Conversation::new("project:/tmp/casa.cabprj");
        project.messages.push(ChatMessage::user("Proyecto"));
        store.save(&project).unwrap();

        assert_eq!(store.load("part:/tmp/cocina.cabprt"), part);
        assert_eq!(store.load("project:/tmp/casa.cabprj"), project);
        assert_ne!(
            store.file_for("part:/tmp/cocina.cabprt"),
            store.file_for("project:/tmp/casa.cabprj")
        );
        assert!(store.load("part:/tmp/otro.cabprt").messages.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = store.file_for("part:/tmp/cocina.cabprt").unwrap();
            let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn history_keeps_tool_calls_and_results() {
        let mut conversation = Conversation::new("part:/tmp/a.cabprt");
        conversation.messages.push(ChatMessage::user("lista"));
        conversation
            .messages
            .push(ChatMessage::assistant_tool_calls(
                "",
                vec![crate::chat::ToolCall {
                    id: "call_1".into(),
                    name: "parts".into(),
                    arguments: "{}".into(),
                }],
            ));
        conversation
            .messages
            .push(ChatMessage::tool_result("call_1", "{\"panels\":[]}"));
        let history = conversation.history(HISTORY_LIMIT);
        assert_eq!(history.len(), 3);
        assert_eq!(history[1].tool_calls[0].name, "parts");
        assert_eq!(history[2].tool_call_id.as_deref(), Some("call_1"));
        let trimmed = conversation.history(2);
        assert_eq!(trimmed.len(), 2);
        assert_eq!(trimmed[0].role, Role::Assistant);
        assert_eq!(trimmed[0].tool_calls.len(), 1);
        let only_result = conversation.history(1);
        assert!(only_result.is_empty(), "orphan tool result is dropped");
    }

    #[test]
    fn request_history_keeps_the_whole_active_tool_turn() {
        let mut conversation = Conversation::new("part:/tmp/x.cabprt");
        for i in 0..20 {
            conversation
                .messages
                .push(ChatMessage::user(format!("old {i}")));
            conversation
                .messages
                .push(ChatMessage::assistant(format!("reply {i}")));
        }
        conversation
            .messages
            .push(ChatMessage::user("armá el mueble"));
        for round in 0..12 {
            let call = crate::chat::ToolCall {
                id: format!("call_{round}"),
                name: "command".into(),
                arguments: "{}".into(),
            };
            conversation
                .messages
                .push(ChatMessage::assistant_tool_calls("", vec![call]));
            conversation.messages.push(ChatMessage::tool_result(
                format!("call_{round}"),
                "{\"ok\":true}",
            ));
        }
        let history = conversation.request_history(HISTORY_LIMIT);
        assert!(history.len() > HISTORY_LIMIT);
        assert!(
            history
                .iter()
                .any(|m| m.role == Role::User && m.content == "armá el mueble"),
            "the active user request survives a long tool loop"
        );
        assert_eq!(
            history.last().unwrap().tool_call_id.as_deref(),
            Some("call_11")
        );
        assert_eq!(history.first().unwrap().role, Role::User);
    }

    #[test]
    fn history_drops_empty_messages_and_limits_the_window() {
        let mut conversation = Conversation::new("part:/tmp/x.cabprt");
        for i in 0..40 {
            conversation
                .messages
                .push(ChatMessage::user(format!("u{i}")));
            conversation
                .messages
                .push(ChatMessage::assistant(format!("a{i}")));
        }
        conversation.messages.push(ChatMessage::assistant(""));
        let history = conversation.history(HISTORY_LIMIT);
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history.first().unwrap().content, "u24");
        assert_eq!(history.last().unwrap().content, "a39");
    }

    #[test]
    fn migrate_moves_a_conversation_to_the_saved_path() {
        let root = temp_root("migrate");
        let store = Store::with_root(&root);
        let mut conversation = Conversation::new("part-unsaved:0");
        conversation.messages.push(ChatMessage::user("Sin guardar"));
        conversation.touch();
        store.save(&conversation).unwrap();
        store
            .migrate("part-unsaved:0", "part:/tmp/nuevo.cabprt")
            .unwrap();
        assert!(store.load("part-unsaved:0").messages.is_empty());
        let moved = store.load("part:/tmp/nuevo.cabprt");
        assert_eq!(moved.messages[0].content, "Sin guardar");
        assert_eq!(moved.key, "part:/tmp/nuevo.cabprt");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_replaces_the_target_and_clears_it_without_a_source() {
        let root = temp_root("migrate-replace");
        let store = Store::with_root(&root);
        let mut target = Conversation::new("part:/tmp/destino.cabprt");
        target.messages.push(ChatMessage::user("Viejo destino"));
        store.save(&target).unwrap();
        let mut source = Conversation::new("part:/tmp/origen.cabprt");
        source.messages.push(ChatMessage::user("Origen"));
        store.save(&source).unwrap();
        store
            .migrate("part:/tmp/origen.cabprt", "part:/tmp/destino.cabprt")
            .unwrap();
        assert!(store.load("part:/tmp/origen.cabprt").messages.is_empty());
        let moved = store.load("part:/tmp/destino.cabprt");
        assert_eq!(moved.messages[0].content, "Origen");
        assert_eq!(moved.messages.len(), 1);

        store
            .migrate("part:/tmp/inexistente.cabprt", "part:/tmp/destino.cabprt")
            .unwrap();
        assert!(
            store.load("part:/tmp/destino.cabprt").messages.is_empty(),
            "target chat is cleared even when the source has nothing stored"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_clears_only_that_document() {
        let root = temp_root("remove");
        let store = Store::with_root(&root);
        let mut a = Conversation::new("a");
        a.messages.push(ChatMessage::user("a"));
        let mut b = Conversation::new("b");
        b.messages.push(ChatMessage::user("b"));
        store.save(&a).unwrap();
        store.save(&b).unwrap();
        store.remove("a").unwrap();
        assert!(store.load("a").messages.is_empty());
        assert_eq!(store.load("b").messages.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn disabled_store_keeps_nothing_on_disk() {
        let store = Store::disabled();
        let mut conversation = Conversation::new("part:/tmp/x.cabprt");
        conversation.messages.push(ChatMessage::user("hola"));
        store.save(&conversation).unwrap();
        assert!(store.file_for(&conversation.key).is_none());
        assert!(store.load(&conversation.key).messages.is_empty());
    }

    #[test]
    fn attachments_survive_round_trip_and_history() {
        let root = temp_root("attachments");
        let store = Store::with_root(&root);
        let attachment = crate::chat::Attachment::from_bytes("image/jpeg", &[1, 2, 3]);
        let mut conversation = Conversation::new("part:/tmp/foto.cabprt");
        conversation
            .messages
            .push(ChatMessage::user_with_attachments(
                "mirá",
                vec![attachment.clone()],
            ));
        store.save(&conversation).unwrap();
        let loaded = store.load("part:/tmp/foto.cabprt");
        assert_eq!(loaded.messages[0].attachments, vec![attachment.clone()]);
        assert_eq!(
            loaded.request_history(HISTORY_LIMIT)[0].attachments.len(),
            1
        );
        assert_eq!(loaded.history(1)[0].attachments.len(), 1);
        let mut only = Conversation::new("part:/tmp/solo.cabprt");
        only.messages
            .push(ChatMessage::user_with_attachments("", vec![attachment]));
        assert_eq!(only.history(HISTORY_LIMIT).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn request_history_keeps_recent_images_and_cuts_old_tool_results() {
        let mut conversation = Conversation::new("part:/tmp/img.cabprt");
        let attachment = crate::chat::Attachment::from_bytes("image/jpeg", &[1, 2, 3]);
        let long_result = "x".repeat(OLD_TOOL_RESULT_CHARS + 500);
        for i in 0..4 {
            conversation
                .messages
                .push(ChatMessage::user_with_attachments(
                    format!("turno {i}"),
                    vec![attachment.clone()],
                ));
            let call = crate::chat::ToolCall {
                id: format!("call_{i}"),
                name: "parts".into(),
                arguments: "{}".into(),
            };
            conversation
                .messages
                .push(ChatMessage::assistant_tool_calls("", vec![call]));
            conversation.messages.push(ChatMessage::tool_result(
                format!("call_{i}"),
                long_result.clone(),
            ));
            conversation.messages.push(ChatMessage::assistant("listo"));
        }
        let history = conversation.request_history(HISTORY_LIMIT);
        let images = history
            .iter()
            .filter(|m| m.role == Role::User && !m.attachments.is_empty())
            .count();
        assert_eq!(
            images, ATTACHMENT_TURNS,
            "only the latest turns carry images"
        );
        let old_user = history
            .iter()
            .find(|m| m.role == Role::User && m.content.starts_with("turno 0"))
            .unwrap();
        assert!(
            old_user
                .content
                .contains("Earlier attachment not sent again")
        );
        assert!(old_user.attachments.is_empty());
        let old_tool = history
            .iter()
            .find(|m| m.role == Role::Tool && m.tool_call_id.as_deref() == Some("call_0"))
            .unwrap();
        assert!(old_tool.content.contains("cut from an earlier turn"));
        assert!(old_tool.content.chars().count() < long_result.chars().count());
        let active_tool = history
            .iter()
            .find(|m| m.role == Role::Tool && m.tool_call_id.as_deref() == Some("call_3"))
            .unwrap();
        assert_eq!(active_tool.content, long_result);
        assert_eq!(conversation.messages[0].attachments.len(), 1);
    }
}
