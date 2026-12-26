# AI assistant

CabinetCraft includes an in-app AI chat panel on the right side of the window. It is bound to the
active document: a part (`.cabprt`, a mueble) or a project (`.cabprj`). Each document keeps its own
conversation history, so switching tabs or reopening a file restores the chat that belongs to it.

The chat covers connectors, streaming chat, reasoning effort, per-document memory and tool calling
over the open document. It does not spawn the external MCP server process: the same CabinetCraft
commands, catalog and skill are wired directly as chat tools that run on the GUI thread in the
active tab, with undo, document refresh and the window's “*” dirty mark.

## Connectors and tokens

Open **AI settings** from the gear in the chat panel or from **Settings → AI assistant**. The list of
known providers comes from `cabinetcraft_assistant::config::presets`:

- OpenAI (Chat Completions)
- OpenCode Go (`https://opencode.ai/inference/go/openai/v1`, personal API key from the OpenCode
  Console, optional `x-opencode-session` header with a stable conversation session id)
- Anthropic (Claude, Messages API; the Anthropic wire protocol)
- Google Gemini (OpenAI-compatible endpoint)
- OpenRouter, DeepSeek, Groq, Mistral, xAI, Ollama (local) and a custom OpenAI-compatible connector

Every connector stores a name, wire protocol (`openai` compatible or `anthropic`), base URL, model,
reasoning effort and API token. Preset models are editable defaults. The `Effort` selector in the chat
header and in AI settings lists `Default` (empty: provider decides) plus the levels the provider
advertises for that model (`capabilities.reasoning.effort` from `/models`, falling back to
`low/medium/high` for OpenAI-compatible connectors and `low/medium/high/xhigh/max` for Anthropic).
Changing it in the chat saves it to `ai.json` for that connector; switching to a model whose metadata
lists other levels clears an effort that is no longer offered. The add-connector list is inline in the left column
(no popup that can grow with the window size); adding a preset selects it, warns while the token is
missing and focuses the **API token** field. Remote connectors need a token before the chat can send;
local endpoints (`localhost`, `127.0.0.1`, `[::1]`, `0.0.0.0`) do not. **Load models** (or leaving
the token field) asks the provider's `/models` endpoint and fills a **Models** selector while keeping
the manual model field; OpenCode Go uses `https://opencode.ai/inference/go/v1/models`.
**Test connection** sends a tiny request to check the URL, token and model, and reports the provider
error when it fails. Each connector row has a `×` delete button and the editor has **Remove connector**;
both ask for confirmation inline.

Configuration is saved to `~/.config/cabinetcraft/ai.json` (on Windows under `%APPDATA%\cabinetcraft`).
On Unix the file is written with `0600` permissions (owner only). Tokens are never stored inside
`.cabprt` or `.cabprj` files and are masked in the interface. Each request goes only to the base URL
configured for the active connector.

Streaming uses Server-Sent Events for both wire protocols:

- OpenAI-compatible: `POST {base}/chat/completions` with `stream: true`; deltas come from
  `choices[0].delta.content`, tool calls from `choices[0].delta.tool_calls` and the stream ends with
  `data: [DONE]`. A non-empty effort is sent as `reasoning_effort`.
- Anthropic: `POST {base}/messages` with `stream: true`, `x-api-key` and
  `anthropic-version: 2023-06-01`; deltas come from `content_block_delta` events with
  `delta.type = "text_delta"`, tool calls from `content_block_start` (`tool_use`) and
  `input_json_delta` events. A non-empty effort is sent as `output_config: { "effort": "..." }`.

## Chat panel

- The top bar **AI** button shows or hides the right-side panel.
- The header shows the connector/model selector (the model list is loaded from the provider and can
  be refreshed with `↻`), the `Effort` selector, the gear for AI settings and the document memory label.
- Messages stream live; **Stop** cancels the request (the partial answer, if any, stays in the
  conversation). `Enter` sends and `Shift+Enter` inserts a new line; the send button is an arrow icon.
- **New chat** clears only the conversation of the active document after an inline confirmation.
- The request includes the full real panel/part list of the active document (name, position,
  designation, cut size, thickness, material, edges, holes and grooves; for projects every resolved
  part with owner and origin) plus counts, materials and cabinet/instance lists, followed by the most
  most recent `HISTORY_LIMIT` (32) messages before the active turn plus the whole active turn (from
  the last user message on, including every tool call and tool result), so a long tool loop keeps
  the user's request; orphan tool results without their call are never sent.

## Tools and design skill

With every chat request the assistant receives five function tools (OpenAI `tools` /
Anthropic `tools`):

| Tool | What it does |
| --- | --- |
| `parts` | Structured list of the built panels/parts of the open document (part or project) |
| `help` | Command names by scope or the parameters of one command (`command`, `scope`) |
| `catalog` | Materials, edge bandings, hardware, methods, mounts and templates in one call |
| `command` | Runs one design/assembly command on the open document with undo and refresh |
| `skill` | Returns the installed `cabinetcraft` skill file (`~/.config/opencode/skills/cabinetcraft/SKILL.md`, project `.opencode/skills/...` or other standard skill folders) |

The stream finishes with the tool calls, the GUI executes them on the UI thread, appends the results
as `tool` / `tool_result` messages and sends the conversation back to the model until it answers
without tool calls. One user message allows at most 32 tool rounds. Read-only Bazis models can use
`parts`, `help`, `catalog` and `skill`; `command` refuses edits on them and on drawing/render tabs.
In the conversation UI tool results are hidden and tool-only assistant steps show as a compact
`🔧 tool` line.

## Memory per mueble or proyecto

Document keys are:

| Document | Key |
| --- | --- |
| Saved part `.cabprt` | `part:<canonical absolute path>` |
| Saved project `.cabprj` | `project:<canonical absolute path>` |
| Unsaved part tab | `part-unsaved:<tab slot>` |

Conversations are stored as JSON in `~/.config/cabinetcraft/chats/<hash>.json`, where the file name is
a 64-bit FNV-1a hash of the key (owner-only permissions on Unix). Each conversation stores its key,
a stable session id, the messages and the update timestamp. When an unsaved part is saved or
“Save as” moves it to a new path, the conversation is migrated from the old key to the new one.
Drawing and render documents do not show the chat panel in this phase.

## Layout

```
crates/assistant        cabinetcraft-assistant: config, provider streaming, conversation store
  src/config.rs         connector profiles, presets, ai.json load/save (0600)
  src/chat.rs           OpenAI-compatible and Anthropic SSE clients, test_connection
  src/store.rs          per-document conversations, hashing, migration
apps/gui/src/assistant.rs  right-side panel, AI settings window, document keys and summaries
```

The crate is independent of egui/CLI/MCP and depends only on `cabinetcraft-core` (for the config
folder and atomic writes), `serde`, `serde_json` and `ureq` (rustls).

## Checks

```sh
cargo test -p cabinetcraft-assistant
cargo test --workspace --exclude guillotine
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```
