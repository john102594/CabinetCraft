//! Chat streaming against OpenAI-compatible and Anthropic endpoints.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{Connector, Protocol};

const CHAT_TIMEOUT: Duration = Duration::from_secs(300);
const TEST_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// One image attached to a user message (base64 bytes with their MIME type).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// MIME type, for example `image/jpeg`.
    pub mime: String,
    /// Base64-encoded image bytes.
    pub data: String,
}

impl Attachment {
    /// Builds an attachment from raw image bytes.
    pub fn from_bytes(mime: impl Into<String>, bytes: &[u8]) -> Self {
        Attachment {
            mime: mime.into(),
            data: b64_encode(bytes),
        }
    }

    /// Decoded image bytes.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        b64_decode(&self.data)
    }

    /// `data:` URL used by OpenAI-compatible vision endpoints.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    fn plain(role: Role, content: impl Into<String>) -> Self {
        ChatMessage {
            role,
            content: content.into(),
            attachments: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::plain(Role::System, content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::plain(Role::User, content)
    }

    /// A user message with image attachments (the content may be empty).
    pub fn user_with_attachments(content: impl Into<String>, attachments: Vec<Attachment>) -> Self {
        ChatMessage {
            role: Role::User,
            content: content.into(),
            attachments,
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::plain(Role::Assistant, content)
    }

    pub fn assistant_tool_calls(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        ChatMessage {
            role: Role::Assistant,
            content: content.into(),
            attachments: Vec::new(),
            tool_calls,
            tool_call_id: None,
        }
    }

    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        ChatMessage {
            role: Role::Tool,
            content: content.into(),
            attachments: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

/// Events sent by `stream_chat` while a response arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Delta(String),
    ToolCalls(Vec<ToolCall>),
    Done,
    Error(String),
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// Drops empty messages and joins consecutive messages of the same role.
fn normalized(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    for message in messages {
        if message.content.trim().is_empty()
            && message.role != Role::System
            && message.tool_calls.is_empty()
            && message.tool_call_id.is_none()
            && message.attachments.is_empty()
        {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.role == message.role
            && last.role != Role::Tool
            && last.tool_calls.is_empty()
            && message.tool_calls.is_empty()
            && last.attachments.is_empty()
            && message.attachments.is_empty()
        {
            last.content.push_str("\n\n");
            last.content.push_str(&message.content);
        } else {
            out.push(message.clone());
        }
    }
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn b64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn b64_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length".into());
    }
    let chunks = bytes.len() / 4;
    let mut out = Vec::with_capacity(chunks * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == chunks;
        let pad = chunk.iter().rev().take_while(|&&b| b == b'=').count();
        if pad > 2 || (!last && pad > 0) {
            return Err("invalid base64 padding".into());
        }
        let mut n = 0u32;
        for (i, &b) in chunk.iter().enumerate() {
            let v = if b == b'=' {
                if i < 4 - pad {
                    return Err("invalid base64 padding".into());
                }
                0
            } else {
                u32::from(b64_value(b).ok_or_else(|| "invalid base64 character".to_string())?)
            };
            n = (n << 6) | v;
        }
        let data = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&data[..3 - pad]);
    }
    Ok(out)
}

fn send_request(
    agent: &ureq::Agent,
    connector: &Connector,
    endpoint: &str,
    payload: &Value,
    stream: bool,
    session_id: &str,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let body = serde_json::to_string(payload).map_err(|e| format!("request: {e}"))?;
    let mut builder = ureq::http::Request::post(endpoint)
        .header("Content-Type", "application/json")
        .header(
            "Accept",
            if stream {
                "text/event-stream"
            } else {
                "application/json"
            },
        );
    let key = connector.api_key.trim();
    match connector.protocol {
        Protocol::OpenAi => {
            if !key.is_empty() {
                builder = builder.header("Authorization", format!("Bearer {key}"));
            }
        }
        Protocol::Anthropic => {
            if !key.is_empty() {
                builder = builder.header("x-api-key", key);
            }
            builder = builder.header("anthropic-version", "2023-06-01");
        }
    }
    if connector.session_header && !session_id.is_empty() {
        builder = builder.header("x-opencode-session", session_id);
    }
    let request = builder.body(body).map_err(|e| format!("request: {e}"))?;
    agent
        .run(request)
        .map_err(|e| format!("{}: {e}", connector.name))
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect::<String>() + "…"
}

/// Human readable message from an error response body.
fn error_message(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        for pointer in ["/error/message", "/error", "/message", "/detail"] {
            if let Some(message) = value.pointer(pointer).and_then(Value::as_str)
                && !message.trim().is_empty()
            {
                return truncate(message.trim(), 500);
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        "empty error response".into()
    } else {
        truncate(trimmed, 500)
    }
}

fn failure(response: &mut ureq::http::Response<ureq::Body>) -> String {
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    format!("HTTP {status}: {}", error_message(&text))
}

/// Accumulates streamed tool calls across SSE events.
#[derive(Default)]
struct ToolAccum {
    openai: BTreeMap<usize, (String, String, String)>,
    anthropic: BTreeMap<usize, (String, String, String)>,
}

impl ToolAccum {
    fn push_openai(&mut self, value: &Value) {
        let Some(calls) = value
            .pointer("/choices/0/delta/tool_calls")
            .and_then(Value::as_array)
        else {
            return;
        };
        for call in calls {
            let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let entry = self
                .openai
                .entry(index)
                .or_insert_with(|| (String::new(), String::new(), String::new()));
            if let Some(id) = call.get("id").and_then(Value::as_str) {
                entry.0 = id.to_string();
            }
            if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
                entry.1.push_str(name);
            }
            if let Some(args) = call.pointer("/function/arguments").and_then(Value::as_str) {
                entry.2.push_str(args);
            }
        }
    }

    fn start_anthropic(&mut self, value: &Value) {
        let Some(block) = value.get("content_block") else {
            return;
        };
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            return;
        }
        let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        let id = block
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let name = block
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.anthropic.insert(index, (id, name, String::new()));
    }

    fn push_anthropic(&mut self, value: &Value) {
        let Some(delta) = value.get("delta") else {
            return;
        };
        if delta.get("type").and_then(Value::as_str) != Some("input_json_delta") {
            return;
        }
        let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(entry) = self.anthropic.get_mut(&index) else {
            return;
        };
        if let Some(partial) = delta.get("partial_json").and_then(Value::as_str) {
            entry.2.push_str(partial);
        }
    }

    fn into_calls(self) -> Vec<ToolCall> {
        let mut calls: Vec<ToolCall> = Vec::new();
        for (_index, (id, name, arguments)) in self.openai {
            if name.is_empty() {
                continue;
            }
            calls.push(ToolCall {
                id: if id.is_empty() {
                    format!("call_{}", calls.len() + 1)
                } else {
                    id
                },
                name,
                arguments: if arguments.trim().is_empty() {
                    "{}".into()
                } else {
                    arguments
                },
            });
        }
        for (index, (id, name, arguments)) in self.anthropic {
            if name.is_empty() {
                continue;
            }
            calls.push(ToolCall {
                id: if id.is_empty() {
                    format!("call_{}", calls.len() + 1)
                } else {
                    id
                },
                name,
                arguments: if arguments.trim().is_empty() {
                    "{}".into()
                } else {
                    arguments
                },
            });
            let _ = index;
        }
        calls
    }
}

/// Handles one complete SSE event. Returns `true` when the stream is finished.
fn handle_sse(
    protocol: Protocol,
    event: &str,
    data: &str,
    emit: &mut impl FnMut(StreamEvent),
    tools: &mut ToolAccum,
) -> Result<bool, String> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    match protocol {
        Protocol::OpenAi => {
            if trimmed == "[DONE]" {
                return Ok(true);
            }
            let value: Value =
                serde_json::from_str(trimmed).map_err(|e| format!("invalid stream event: {e}"))?;
            if value.get("error").is_some() {
                return Err(error_message(trimmed));
            }
            if let Some(text) = value
                .pointer("/choices/0/delta/content")
                .and_then(Value::as_str)
                && !text.is_empty()
            {
                emit(StreamEvent::Delta(text.to_string()));
            }
            tools.push_openai(&value);
            Ok(false)
        }
        Protocol::Anthropic => {
            let value: Value =
                serde_json::from_str(trimmed).map_err(|e| format!("invalid stream event: {e}"))?;
            let kind = if event.is_empty() {
                value
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            } else {
                event
            };
            match kind {
                "content_block_start" => tools.start_anthropic(&value),
                "content_block_delta" => {
                    let delta = value.get("delta");
                    if delta
                        .and_then(|d| d.get("type"))
                        .and_then(Value::as_str)
                        .is_some_and(|t| t == "text_delta")
                        && let Some(text) =
                            delta.and_then(|d| d.get("text")).and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        emit(StreamEvent::Delta(text.to_string()));
                    }
                    tools.push_anthropic(&value);
                }
                "message_stop" => return Ok(true),
                "error" => return Err(error_message(trimmed)),
                _ => {}
            }
            Ok(false)
        }
    }
}

fn openai_request_messages(messages: &[ChatMessage]) -> Vec<Value> {
    messages
        .iter()
        .map(|message| match message.role {
            Role::Tool => json!({
                "role": "tool",
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
                "content": message.content,
            }),
            Role::Assistant if !message.tool_calls.is_empty() => {
                let calls: Vec<Value> = message
                    .tool_calls
                    .iter()
                    .map(|call| {
                        json!({
                            "id": call.id,
                            "type": "function",
                            "function": { "name": call.name, "arguments": call.arguments },
                        })
                    })
                    .collect();
                json!({
                    "role": "assistant",
                    "content": if message.content.is_empty() {
                        Value::Null
                    } else {
                        json!(message.content)
                    },
                    "tool_calls": calls,
                })
            }
            Role::User if !message.attachments.is_empty() => {
                let mut parts: Vec<Value> = Vec::new();
                if !message.content.trim().is_empty() {
                    parts.push(json!({ "type": "text", "text": message.content }));
                }
                for attachment in &message.attachments {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": attachment.data_url() },
                    }));
                }
                json!({ "role": "user", "content": parts })
            }
            _ => json!({ "role": message.role.as_str(), "content": message.content }),
        })
        .collect()
}

fn anthropic_request_messages(messages: &[ChatMessage]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        match message.role {
            Role::System => {}
            Role::User if !message.attachments.is_empty() => {
                let mut blocks: Vec<Value> = message
                    .attachments
                    .iter()
                    .map(|attachment| {
                        json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": attachment.mime,
                                "data": attachment.data,
                            },
                        })
                    })
                    .collect();
                if !message.content.trim().is_empty() {
                    blocks.push(json!({ "type": "text", "text": message.content }));
                }
                out.push(json!({ "role": "user", "content": blocks }));
            }
            Role::User => out.push(json!({ "role": "user", "content": message.content })),
            Role::Assistant => {
                if message.tool_calls.is_empty() {
                    out.push(json!({ "role": "assistant", "content": message.content }));
                } else {
                    let mut blocks = Vec::new();
                    if !message.content.trim().is_empty() {
                        blocks.push(json!({ "type": "text", "text": message.content }));
                    }
                    for call in &message.tool_calls {
                        let input: Value =
                            serde_json::from_str(&call.arguments).unwrap_or_else(|_| json!({}));
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": call.id,
                            "name": call.name,
                            "input": input,
                        }));
                    }
                    out.push(json!({ "role": "assistant", "content": blocks }));
                }
            }
            Role::Tool => {
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": message.content,
                });
                if let Some(last) = out.last_mut()
                    && last.get("role") == Some(&json!("user"))
                    && last.get("content").is_some_and(Value::is_array)
                {
                    if let Some(array) = last.get_mut("content").and_then(Value::as_array_mut) {
                        array.push(block);
                    }
                } else {
                    out.push(json!({ "role": "user", "content": [block] }));
                }
            }
        }
    }
    out
}

/// Streams a chat response, calling `emit` with text deltas and always finishing with
/// `StreamEvent::Done` or `StreamEvent::Error`.
pub fn stream_chat(
    connector: &Connector,
    messages: &[ChatMessage],
    session_id: &str,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(StreamEvent),
) {
    stream_chat_tools(connector, messages, &[], session_id, cancel, emit);
}

/// Same as `stream_chat`, with function tools the model may call.
pub fn stream_chat_tools(
    connector: &Connector,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
    session_id: &str,
    cancel: Arc<AtomicBool>,
    mut emit: impl FnMut(StreamEvent),
) {
    if let Err(e) = connector.validate() {
        emit(StreamEvent::Error(e));
        return;
    }
    let messages = normalized(messages);
    let (endpoint, payload) = match connector.protocol {
        Protocol::OpenAi => {
            let mut payload = json!({
                "model": connector.model.trim(),
                "stream": true,
                "messages": openai_request_messages(&messages),
            });
            if !connector.effort.trim().is_empty() {
                payload["reasoning_effort"] = json!(connector.effort.trim());
            }
            if !tools.is_empty() {
                payload["tools"] = json!(
                    tools
                        .iter()
                        .map(|tool| json!({
                            "type": "function",
                            "function": {
                                "name": tool.name,
                                "description": tool.description,
                                "parameters": tool.parameters,
                            },
                        }))
                        .collect::<Vec<_>>()
                );
            }
            (connector.endpoint("chat/completions"), payload)
        }
        Protocol::Anthropic => {
            let system = messages
                .iter()
                .filter(|m| m.role == Role::System)
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let conversation = anthropic_request_messages(&messages);
            let mut payload = json!({
                "model": connector.model.trim(),
                "stream": true,
                "max_tokens": 4096,
                "messages": conversation,
            });
            if !system.is_empty() {
                payload["system"] = json!(system);
            }
            if !connector.effort.trim().is_empty() {
                payload["output_config"] = json!({ "effort": connector.effort.trim() });
            }
            if !tools.is_empty() {
                payload["tools"] = json!(
                    tools
                        .iter()
                        .map(|tool| json!({
                            "name": tool.name,
                            "description": tool.description,
                            "input_schema": tool.parameters,
                        }))
                        .collect::<Vec<_>>()
                );
            }
            (connector.endpoint("messages"), payload)
        }
    };
    let agent = agent(CHAT_TIMEOUT);
    let mut response = match send_request(&agent, connector, &endpoint, &payload, true, session_id)
    {
        Ok(response) => response,
        Err(e) => {
            emit(StreamEvent::Error(e));
            return;
        }
    };
    if !response.status().is_success() {
        emit(StreamEvent::Error(failure(&mut response)));
        return;
    }
    let reader = response.body_mut().as_reader();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();
    let mut data = String::new();
    let mut event = String::new();
    let mut finished = false;
    let mut tool_accum = ToolAccum::default();
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                emit(StreamEvent::Error(format!("reading response: {e}")));
                return;
            }
        }
        let text = line.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            if !data.is_empty() {
                match handle_sse(
                    connector.protocol,
                    &event,
                    &data,
                    &mut emit,
                    &mut tool_accum,
                ) {
                    Ok(stop) => {
                        if stop {
                            finished = true;
                        }
                    }
                    Err(e) => {
                        emit(StreamEvent::Error(e));
                        return;
                    }
                }
                data.clear();
                event.clear();
                if finished {
                    break;
                }
            }
            continue;
        }
        if text.starts_with(':') {
            continue;
        }
        if let Some(rest) = text.strip_prefix("event:") {
            event = rest.trim().to_string();
        } else if let Some(rest) = text.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    if !finished && !data.is_empty() && !cancel.load(Ordering::Relaxed) {
        match handle_sse(
            connector.protocol,
            &event,
            &data,
            &mut emit,
            &mut tool_accum,
        ) {
            Ok(_) => {}
            Err(e) => {
                emit(StreamEvent::Error(e));
                return;
            }
        }
    }
    if !cancel.load(Ordering::Relaxed) {
        let calls = tool_accum.into_calls();
        if !calls.is_empty() {
            emit(StreamEvent::ToolCalls(calls));
        }
    }
    emit(StreamEvent::Done);
}

/// One model from a provider's model list, with the reasoning effort levels it advertises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
}

/// URL of the provider's model list. OpenCode Go serves its models under the
/// `/go/v1/models` root even though chat lives under `/go/openai/v1`.
fn models_endpoint(connector: &Connector) -> String {
    let base = connector.base_url.trim().trim_end_matches('/');
    if base.starts_with("https://opencode.ai/inference/go/") {
        "https://opencode.ai/inference/go/v1/models".into()
    } else {
        connector.endpoint("models")
    }
}

/// Lists the models the provider offers for this connector (used by the model picker).
pub fn list_models(connector: &Connector, session_id: &str) -> Result<Vec<String>, String> {
    Ok(list_model_info(connector, session_id)?
        .into_iter()
        .map(|model| model.id)
        .collect())
}

/// Lists models together with the reasoning effort levels they advertise.
pub fn list_model_info(connector: &Connector, session_id: &str) -> Result<Vec<ModelInfo>, String> {
    let base = connector.base_url.trim();
    if base.is_empty() {
        return Err("the connector needs a base URL".into());
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("the base URL must start with http:// or https://".into());
    }
    let endpoint = models_endpoint(connector);
    let mut builder =
        ureq::http::Request::get(endpoint.as_str()).header("Accept", "application/json");
    let key = connector.api_key.trim();
    match connector.protocol {
        Protocol::OpenAi => {
            if !key.is_empty() {
                builder = builder.header("Authorization", format!("Bearer {key}"));
            }
        }
        Protocol::Anthropic => {
            if !key.is_empty() {
                builder = builder.header("x-api-key", key);
            }
            builder = builder.header("anthropic-version", "2023-06-01");
        }
    }
    if connector.session_header && !session_id.is_empty() {
        builder = builder.header("x-opencode-session", session_id);
    }
    let request = builder.body(()).map_err(|e| format!("request: {e}"))?;
    let agent = agent(TEST_TIMEOUT);
    let mut response = agent
        .run(request)
        .map_err(|e| format!("{}: {e}", connector.name))?;
    if !response.status().is_success() {
        return Err(failure(&mut response));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("reading response: {e}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("invalid response: {e}"))?;
    let list = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.get("models").and_then(Value::as_array))
        .or_else(|| value.as_array());
    let mut models: Vec<ModelInfo> = Vec::new();
    for item in list.into_iter().flatten() {
        let id = item
            .as_str()
            .map(str::to_string)
            .or_else(|| item.get("id").and_then(Value::as_str).map(str::to_string))
            .or_else(|| item.get("name").and_then(Value::as_str).map(str::to_string));
        let Some(id) = id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let efforts_value = item
            .pointer("/capabilities/reasoning/effort")
            .or_else(|| item.pointer("/reasoning/effort"))
            .or_else(|| item.get("efforts"));
        let efforts: Vec<String> = efforts_value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let default_effort = item
            .get("default_reasoning_effort")
            .or_else(|| item.pointer("/capabilities/reasoning/default"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if !models.iter().any(|m| m.id == id) {
            models.push(ModelInfo {
                id,
                efforts,
                default_effort,
            });
        }
    }
    if models.is_empty() {
        return Err("the provider returned no models".into());
    }
    Ok(models)
}

/// Sends a tiny prompt to check the URL, token and model.
pub fn test_connection(connector: &Connector, session_id: &str) -> Result<String, String> {
    connector.validate()?;
    let agent = agent(TEST_TIMEOUT);
    let (endpoint, payload) = match connector.protocol {
        Protocol::OpenAi => {
            let mut payload = json!({
                "model": connector.model.trim(),
                "stream": false,
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "ping" }],
            });
            if !connector.effort.trim().is_empty() {
                payload["reasoning_effort"] = json!(connector.effort.trim());
            }
            (connector.endpoint("chat/completions"), payload)
        }
        Protocol::Anthropic => {
            let mut payload = json!({
                "model": connector.model.trim(),
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "ping" }],
            });
            if !connector.effort.trim().is_empty() {
                payload["output_config"] = json!({ "effort": connector.effort.trim() });
            }
            (connector.endpoint("messages"), payload)
        }
    };
    let mut response = send_request(&agent, connector, &endpoint, &payload, false, session_id)?;
    if !response.status().is_success() {
        return Err(failure(&mut response));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("reading response: {e}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("invalid response: {e}"))?;
    let reply = match connector.protocol {
        Protocol::OpenAi => value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string(),
        Protocol::Anthropic => value
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string(),
    };
    if reply.is_empty() {
        Ok("OK".into())
    } else {
        Ok(format!("OK — {}", truncate(&reply, 80)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    fn connector(base_url: &str) -> Connector {
        Connector {
            id: "test".into(),
            name: "Test".into(),
            protocol: Protocol::OpenAi,
            base_url: base_url.into(),
            model: "mock-model".into(),
            api_key: "sk-test".into(),
            effort: String::new(),
            session_header: false,
        }
    }

    /// Reads one HTTP request, sends its raw text through the channel and writes a canned response.
    fn serve_once_capture(
        response: String,
    ) -> (String, Receiver<String>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            let header_end = loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0, "connection closed before headers");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            while buf.len() < header_end + length {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
        });
        (format!("http://{addr}/v1"), rx, handle)
    }

    /// Reads one HTTP request and writes a canned response.
    fn serve_once(response: String) -> (String, std::thread::JoinHandle<()>) {
        let (base, _rx, handle) = serve_once_capture(response);
        (base, handle)
    }

    #[test]
    fn streams_openai_compatible_deltas() {
        let body = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hola \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"mundo\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let (base, server) = serve_once(body.into());
        let conn = connector(&base);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut events = Vec::new();
        stream_chat(
            &conn,
            &[ChatMessage::user("Hola")],
            "ses_test",
            cancel,
            |ev| events.push(ev),
        );
        server.join().unwrap();
        assert_eq!(
            events,
            vec![
                StreamEvent::Delta("Hola ".into()),
                StreamEvent::Delta("mundo".into()),
                StreamEvent::Done
            ]
        );
    }

    #[test]
    fn parses_anthropic_text_deltas() {
        let mut events = Vec::new();
        let mut emit = |ev| events.push(ev);
        let mut tools = ToolAccum::default();
        assert!(
            !handle_sse(
                Protocol::Anthropic,
                "content_block_delta",
                r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hola"}}"#,
                &mut emit,
                &mut tools
            )
            .unwrap()
        );
        assert!(
            handle_sse(
                Protocol::Anthropic,
                "message_stop",
                r#"{"type":"message_stop"}"#,
                &mut emit,
                &mut tools
            )
            .unwrap()
        );
        assert_eq!(events, vec![StreamEvent::Delta("Hola".into())]);
    }

    #[test]
    fn test_connection_reads_the_reply() {
        let body = "{\"choices\":[{\"message\":{\"content\":\"pong\"}}]}";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (base, server) = serve_once(response);
        let conn = connector(&base);
        let result = test_connection(&conn, "ses_test").unwrap();
        server.join().unwrap();
        assert!(result.contains("OK"));
        assert!(result.contains("pong"));
    }

    #[test]
    fn models_endpoint_uses_the_opencode_go_root() {
        let mut conn = connector("https://opencode.ai/inference/go/openai/v1");
        conn.model.clear();
        assert_eq!(
            models_endpoint(&conn),
            "https://opencode.ai/inference/go/v1/models"
        );
        let openai = connector("https://api.openai.com/v1");
        assert_eq!(models_endpoint(&openai), "https://api.openai.com/v1/models");
    }

    #[test]
    fn list_model_info_reads_reasoning_efforts() {
        let body = r#"{"data":[{"id":"m1","capabilities":{"reasoning":{"supported":true,"effort":["low","medium","high","max"]}}},{"id":"m2","capabilities":{"reasoning":{"supported":false}}}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (base, server) = serve_once(response);
        let conn = connector(&base);
        let info = list_model_info(&conn, "ses_test").unwrap();
        server.join().unwrap();
        assert_eq!(info[0].id, "m1");
        assert_eq!(info[0].efforts, vec!["low", "medium", "high", "max"]);
        assert!(info[1].efforts.is_empty());
    }

    #[test]
    fn list_models_parses_the_provider_list() {
        let body = r#"{"data":[{"id":"gpt-a"},{"id":"gpt-b"},{"id":"gpt-a"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (base, server) = serve_once(response);
        let conn = connector(&base);
        let models = list_models(&conn, "ses_test").unwrap();
        server.join().unwrap();
        assert_eq!(models, vec!["gpt-a".to_string(), "gpt-b".to_string()]);
    }

    #[test]
    fn streams_openai_tool_calls() {
        let body = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n\r\n",
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"parts","arguments":"{\"x\":"}}]}}]}"#,
            "\n\n",
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"1}"}}]}}]}"#,
            "\n\n",
            "data: [DONE]\n\n"
        );
        let (base, server) = serve_once(body.into());
        let conn = connector(&base);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut events = Vec::new();
        stream_chat_tools(
            &conn,
            &[ChatMessage::user("lista")],
            &[ToolDefinition {
                name: "parts".into(),
                description: "list parts".into(),
                parameters: json!({"type":"object"}),
            }],
            "ses_test",
            cancel,
            |ev| events.push(ev),
        );
        server.join().unwrap();
        assert!(events.iter().any(|ev| matches!(
            ev,
            StreamEvent::ToolCalls(calls) if calls.len() == 1 && calls[0].id == "call_1" && calls[0].name == "parts"
        )));
        assert!(events.iter().any(|ev| matches!(ev, StreamEvent::Done)));
    }

    #[test]
    fn sends_effort_and_tools_to_openai() {
        let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: [DONE]\n\n".to_string();
        let (base, rx, server) = serve_once_capture(response);
        let mut conn = connector(&base);
        conn.effort = "high".into();
        let cancel = Arc::new(AtomicBool::new(false));
        stream_chat_tools(
            &conn,
            &[ChatMessage::user("hola")],
            &[ToolDefinition {
                name: "parts".into(),
                description: "list parts".into(),
                parameters: json!({"type": "object"}),
            }],
            "ses_test",
            cancel,
            |_| {},
        );
        server.join().unwrap();
        let raw = rx.recv().unwrap();
        let body = raw.split("\r\n\r\n").nth(1).unwrap_or_default();
        let request: Value = serde_json::from_str(body).unwrap();
        assert_eq!(request["reasoning_effort"], "high");
        assert_eq!(request["tools"][0]["function"]["name"], "parts");
    }

    #[test]
    fn sends_effort_and_tools_to_anthropic() {
        let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_string();
        let (base, rx, server) = serve_once_capture(response);
        let mut conn = connector(&base);
        conn.protocol = Protocol::Anthropic;
        conn.effort = "max".into();
        let cancel = Arc::new(AtomicBool::new(false));
        stream_chat_tools(
            &conn,
            &[ChatMessage::user("hola")],
            &[ToolDefinition {
                name: "parts".into(),
                description: "list parts".into(),
                parameters: json!({"type": "object"}),
            }],
            "ses_test",
            cancel,
            |_| {},
        );
        server.join().unwrap();
        let raw = rx.recv().unwrap();
        let body = raw.split("\r\n\r\n").nth(1).unwrap_or_default();
        let request: Value = serde_json::from_str(body).unwrap();
        assert_eq!(request["output_config"]["effort"], "max");
        assert_eq!(request["tools"][0]["name"], "parts");
        assert_eq!(request["tools"][0]["input_schema"]["type"], "object");
    }

    #[test]
    fn reports_http_errors_with_the_provider_message() {
        let body = "{\"error\":{\"message\":\"invalid token\"}}";
        let response = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (base, server) = serve_once(response);
        let conn = connector(&base);
        let error = test_connection(&conn, "ses_test").unwrap_err();
        server.join().unwrap();
        assert!(error.contains("401"), "{error}");
        assert!(error.contains("invalid token"), "{error}");
    }

    fn jpeg_attachment() -> Attachment {
        Attachment::from_bytes("image/jpeg", &[0xff, 0xd8, 0xff, 0xd9])
    }

    #[test]
    fn base64_round_trips_image_bytes() {
        assert_eq!(b64_encode(b""), "");
        assert_eq!(b64_encode(b"f"), "Zg==");
        assert_eq!(b64_encode(b"fo"), "Zm8=");
        assert_eq!(b64_encode(b"foo"), "Zm9v");
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        let all: Vec<u8> = (0..=255).collect();
        let attachment = Attachment::from_bytes("image/png", &all);
        assert_eq!(attachment.bytes().unwrap(), all);
        assert_eq!(
            attachment.data_url(),
            format!("data:image/png;base64,{}", attachment.data)
        );
        assert!(b64_decode("not base64!").is_err());
    }

    #[test]
    fn openai_request_encodes_image_attachments() {
        let messages = vec![
            ChatMessage::user("hola"),
            ChatMessage::user_with_attachments("usá esta foto", vec![jpeg_attachment()]),
        ];
        let out = openai_request_messages(&normalized(&messages));
        assert_eq!(
            out.len(),
            2,
            "an image message is not merged with a text one"
        );
        assert_eq!(
            out[0]["content"], "hola",
            "plain messages keep string content"
        );
        let parts = out[1]["content"].as_array().expect("content parts");
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "usá esta foto");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], jpeg_attachment().data_url());
    }

    #[test]
    fn anthropic_request_encodes_image_attachments() {
        let messages = vec![ChatMessage::user_with_attachments(
            "referencia",
            vec![jpeg_attachment()],
        )];
        let out = anthropic_request_messages(&normalized(&messages));
        let blocks = out[0]["content"].as_array().expect("content blocks");
        assert_eq!(blocks[0]["type"], "image");
        assert_eq!(blocks[0]["source"]["type"], "base64");
        assert_eq!(blocks[0]["source"]["media_type"], "image/jpeg");
        assert_eq!(blocks[0]["source"]["data"], jpeg_attachment().data);
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[1]["text"], "referencia");
    }

    #[test]
    fn plain_user_messages_keep_string_content_in_both_protocols() {
        let messages = normalized(&[ChatMessage::user("hola")]);
        assert_eq!(openai_request_messages(&messages)[0]["content"], "hola");
        assert_eq!(anthropic_request_messages(&messages)[0]["content"], "hola");
    }

    #[test]
    fn image_only_message_survives_normalization() {
        let messages = normalized(&[ChatMessage::user_with_attachments(
            "",
            vec![jpeg_attachment()],
        )]);
        assert_eq!(messages.len(), 1);
        let parts = openai_request_messages(&messages)[0]["content"]
            .as_array()
            .cloned()
            .unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["type"], "image_url");
    }
}
