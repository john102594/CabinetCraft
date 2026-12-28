# AI assistant

CabinetCraft includes an in-app AI chat panel on the right side of the window. It is bound to the
active document: a part (`.cabprt`, a mueble) or a project (`.cabprj`). Each document keeps its own
conversation history, so switching tabs or reopening a file restores the chat that belongs to it.

The chat covers connectors, streaming chat, reasoning effort, per-document memory, reference
images and tool calling over the open document. It does not spawn the external MCP server process:
the same CabinetCraft commands and catalog are wired directly as chat tools that run on the GUI
thread in the active tab, with undo, document refresh and the window's “*” dirty mark. The full CLI
reference and shop guide are compiled into the binary and included in the system prompt.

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
- Messages stream live; assistant messages render Markdown (headings, bold/italic, inline code,
  fenced code blocks, bullet and numbered lists, links and real tables with header, rows and inline
  formatting inside the cells) inside the bubble, while user messages stay plain text. **Stop**
  cancels the request (the partial answer, if any, stays in the conversation). `Enter` sends and
  `Shift+Enter` inserts a new line; the send button is an arrow icon.
- The composer's larger paperclip button (tooltip **Attach images**) opens a multi-select PNG/JPEG
  picker. Each image is normalized to JPEG (quality 85, longest edge at most 1568 px); files over
  25 MB or broken images show an inline error and are not attached. Pending images appear as
  thumbnails with `×` (**Remove image**) above the input, and a message can be sent with images and
  no text. Attached images show as thumbnails in the user bubble too.
- **New chat** clears only the conversation of the active document after an inline confirmation.
- Each request starts with the full real panel/part list of the active document (name, position,
  designation, cut size, thickness, material, edges, holes and grooves; for projects every resolved
  part with owner and origin) plus counts, materials and cabinet/instance lists, injected as a
  document snapshot into the active user message (it is sent with the request and never stored).
  In the part editor (`.cabprt`) each part also carries its stable `key` and edge banding per
  segment; projects keep the list above without keys or per-segment edges.
  The rest of the request is the most recent `HISTORY_LIMIT` (32) messages before the active turn
  plus the whole active turn (from the last user message on, including every tool call and tool
  result), so a long tool loop keeps the user's request; orphan tool results without their call are
  never sent.
- Images are re-sent to the model only in the active user turn and the previous two user turns
  (three user turns total); older attachments are replaced by a short text note in the request,
  while the stored message keeps its images. Tool results from earlier turns are truncated to 1500
  characters when the context is resent; the active turn keeps them complete.

## Commenting on a part

In the part editor, right-click a piece or panel in the 3D viewport or in the model structure tree
and choose **Comment with the chat…**. A dialog shows the selected part and a field for the request
(for example “change the material to taupe 15” or “change the edge banding to 1”). Sending it opens
the chat panel and posts a message with the selected part's context — exact key, name, material,
thickness, cut size and current edge banding per segment — plus the user request; the usual tool
loop then runs.

The assistant uses the part's exact key with `part.set` to change its material or edge banding.
`part.set` replaces the part's whole edge banding with the listed segments — unlisted segments lose
their banding, so the prompt asks for every segment to keep; `material.use` and `edge.use` copy the
library entries into the project first. In the part editor, the `parts` tool and the document
context sent with every request include each part's stable `key` and edge banding per segment;
projects keep their existing list without keys or per-segment edges.

## Tools and built-in reference

With every chat request the assistant receives three function tools (OpenAI `tools` /
Anthropic `tools`):

| Tool | What it does |
| --- | --- |
| `parts` | Structured list of the built panels/parts of the open document (part or project); part-editor parts include their stable `key` and edge banding per segment |
| `catalog` | Materials, edge bandings, hardware, methods, mounts and templates in one call |
| `command` | Runs one design/assembly command on the open document with undo and refresh |

There is no `help` or `skill` tool and no external `SKILL.md` is read. The full CLI usage, every
design, assembly, drawing and render command with its parameters, and the shop guide (units,
vocabulary, construction rules, method and material choices and workflow) are compiled into the
binary from `cabinetcraft_cli::USAGE`, the core `COMMANDS` tables and a constant guide
(`apps/gui/src/assistant_docs.rs`), then included in the fixed system prompt. The prompt is static
and cacheable; only the active user message changes per request.

The assistant asks a short question and waits for the answer before modifying anything when in
doubt or when data needed for a change is missing or ambiguous: which cabinet or part, dimensions
(width × height × depth in mm; per module in a kitchen), material, door/front style and opening
(gola, tirador or push), carcass priority (laterales corridos `sides` or superior e inferior
corridos `top-bottom`), or whether to replace or remove something. Read-only checks are allowed
while waiting; it never guesses when a wrong assumption would change the furniture. Attached images
are treated as visual references (style, layout, proportions, openings) combined with the
measurements and choices from the chat.

The stream finishes with the tool calls, the GUI executes them on the UI thread, appends the results
as `tool` / `tool_result` messages and sends the conversation back to the model until it answers
without tool calls. There is no fixed tool-round limit; **Stop** cancels the loop. Read-only Bazis
models can use `parts` and `catalog`; `command` refuses edits on them and on drawing/render tabs.

Modifying commands automatically switch the central view to the 3D model (for projects, the
instances view), refit the camera so the change is visible and repaint; read-only commands do not
move the view. This is how the chat interacts with the open document and 3D view.

In the conversation UI each tool call renders in execution order as an expandable step card built
from the persisted `tool_calls` and `tool` messages (completed steps show the action alone,
pending steps a `…` prefix and failed steps a `×` prefix in red). The
header shows a friendly action label translated to the interface language (for example
**Agregando tabla** in Spanish or **Adding panel** in English) instead of the raw JSON arguments;
known actions use the translation keys in `crates/dowel/lang/es.tsv` and `ru.tsv`, and unmapped
commands fall back to the raw command name. Expanding the card shows the full raw arguments and the
result or error (truncated to 4000 characters in the view, or **No result yet** while pending).
Cards stay visible after reopening the chat and alongside assistant text.

## Memory per mueble or proyecto

Document keys are:

| Document | Key |
| --- | --- |
| Saved part `.cabprt` | `part:<canonical absolute path>` |
| Saved project `.cabprj` | `project:<canonical absolute path>` |
| Unsaved part | `part-unsaved:<instance id>` |

Unsaved parts key their chat by a non-recycled per-document instance id, so closing a tab and reusing
its slot (or restarting the app) never inherits an old conversation. Closing a saved part or project
tab keeps its stored chat, and reopening the file restores it. Saving to the same path keeps the
conversation; “Save as” to another path moves the current conversation to the new key and replaces
any chat previously stored at the target path, even when the source has no stored chat. Creating a
part or project with the new-document wizard discards any chat stored at the target path; for a
project this happens only if the created project actually opens (a dirty current project keeps its
chat). Making a read-only Bazis model editable with “Make editable” discards the chat stored under
the model's `part:<canonical path>` key and starts a fresh unsaved conversation.

Conversations are stored as JSON in `~/.config/cabinetcraft/chats/<hash>.json`, where the file name is
a 64-bit FNV-1a hash of the key (owner-only permissions on Unix). Each conversation stores its key,
a stable session id, the messages and the update timestamp. User messages can carry image
attachments as MIME type plus base64 data, so they survive reloads and older chats load unchanged.
Requests send attached images in OpenAI-compatible format as content parts (`text` if present,
then `image_url` with a `data:<mime>;base64,...` URL) and in Anthropic format as `image` blocks
(`source.type = "base64"`, `media_type`, `data`) plus a `text` block if present; messages without
attachments keep a plain string content. Drawing and render documents do not show the chat panel in
this phase.

## Layout

```
crates/assistant        cabinetcraft-assistant: config, provider streaming, conversation store
  src/config.rs         connector profiles, presets, ai.json load/save (0600)
  src/chat.rs           OpenAI-compatible and Anthropic SSE clients, test_connection
  src/store.rs          per-document conversations, hashing, migration
apps/gui/src/assistant.rs  right-side panel, AI settings window, document keys and summaries
apps/gui/src/assistant_docs.rs  built-in CLI reference and shop guide for the system prompt
apps/gui/src/markdown.rs  chat Markdown parser/renderer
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
