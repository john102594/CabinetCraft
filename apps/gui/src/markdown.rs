//! Small self-contained Markdown parser and egui renderer for the AI chat bubbles.
//!
//! No external crates: it covers what assistant replies use in practice — paragraphs, headings,
//! lists, fenced code, rules, inline emphasis/code/links and pipe tables — and never panics on
//! malformed or half-streamed input (unparsed markers stay literal).

use eframe::egui::{self, Color32};

/// Inline text style; flags combine (bold inline code, bold italic, links with emphasis…).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    code: bool,
    link: Option<String>,
}

/// A piece of inline text with one style.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    text: String,
    style: InlineStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Table {
    headers: Vec<Vec<Span>>,
    aligns: Vec<Align>,
    /// Always padded/truncated to `headers.len()` cells.
    rows: Vec<Vec<Vec<Span>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListItem {
    /// Nesting level (0 = top level).
    indent: usize,
    /// Bullet or number with its punctuation ("•", "1.").
    marker: String,
    spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Block {
    /// One paragraph; each entry is one explicit line break.
    Paragraph(Vec<Vec<Span>>),
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    List(Vec<ListItem>),
    Code {
        lang: String,
        lines: Vec<String>,
    },
    Rule,
    Table(Table),
}

/// Parses an inline fragment into styled spans; malformed markers stay as literal text.
fn parse_inline(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    parse_inline_into(text, &InlineStyle::default(), &mut out);
    merge_spans(out)
}

fn merge_spans(spans: Vec<Span>) -> Vec<Span> {
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && last.style == span.style
        {
            last.text.push_str(&span.text);
            continue;
        }
        merged.push(span);
    }
    merged
}

fn push_span(out: &mut Vec<Span>, span: Span) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.style == span.style
    {
        last.text.push_str(&span.text);
        return;
    }
    out.push(span);
}

fn flush_plain(buf: &mut String, style: &InlineStyle, out: &mut Vec<Span>) {
    if buf.is_empty() {
        return;
    }
    let text = std::mem::take(buf);
    push_span(
        out,
        Span {
            text,
            style: style.clone(),
        },
    );
}

fn parse_inline_into(text: &str, base: &InlineStyle, out: &mut Vec<Span>) {
    let mut plain = String::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().expect("i is on a char boundary");

        // Backslash escapes of markup characters.
        if ch == '\\'
            && let Some(next) = rest[1..].chars().next()
        {
            if matches!(
                next,
                '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '|' | '#'
            ) {
                plain.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
            plain.push('\\');
            i += 1;
            continue;
        }

        // Inline code: content is literal, backticks may form a longer fence.
        if ch == '`' {
            let ticks = rest.chars().take_while(|&c| c == '`').count();
            let opener = &rest[..ticks];
            let after_open = &rest[ticks..];
            if let Some(close) = after_open.find(opener) {
                let code = &after_open[..close];
                if !code.is_empty() {
                    flush_plain(&mut plain, base, out);
                    let mut style = base.clone();
                    style.code = true;
                    push_span(
                        out,
                        Span {
                            text: code.to_string(),
                            style,
                        },
                    );
                    i += ticks + close + ticks;
                    continue;
                }
            }
            plain.push_str(opener);
            i += ticks;
            continue;
        }

        // [label](url)
        if ch == '['
            && let Some((label, url, consumed)) = parse_link(rest)
        {
            flush_plain(&mut plain, base, out);
            let mut style = base.clone();
            style.link = Some(url.to_string());
            let mut inner = Vec::new();
            parse_inline_into(label, &style, &mut inner);
            out.extend(inner);
            i += consumed;
            continue;
        }

        // Bold + italic: ***text*** / ___text___.
        if rest.starts_with("***") || rest.starts_with("___") {
            let delim = &rest[..3];
            if can_open_underscore(text, i, delim)
                && let Some(end) = find_closing(text, i + 3, delim, delim.starts_with('_'))
            {
                let inner = &text[i + 3..end];
                if has_content(inner) {
                    flush_plain(&mut plain, base, out);
                    let mut style = base.clone();
                    style.bold = true;
                    style.italic = true;
                    parse_inline_into(inner, &style, out);
                    i = end + 3;
                    continue;
                }
            }
        }

        // Bold: **text** / __text__.
        if rest.starts_with("**") || rest.starts_with("__") {
            let delim = &rest[..2];
            let underscore = delim.starts_with('_');
            if (!underscore || can_open_underscore(text, i, delim))
                && let Some(end) = find_closing(text, i + 2, delim, underscore)
            {
                let inner = &text[i + 2..end];
                if has_content(inner) {
                    flush_plain(&mut plain, base, out);
                    let mut style = base.clone();
                    style.bold = true;
                    parse_inline_into(inner, &style, out);
                    i = end + 2;
                    continue;
                }
            }
        }

        // Italic: *text* / _text_.
        if ch == '*' || ch == '_' {
            let delim = if ch == '*' { "*" } else { "_" };
            if (ch == '*' || can_open_underscore(text, i, delim))
                && let Some(end) = find_closing(text, i + 1, delim, ch == '_')
            {
                let inner = &text[i + 1..end];
                if has_content(inner) {
                    flush_plain(&mut plain, base, out);
                    let mut style = base.clone();
                    style.italic = true;
                    parse_inline_into(inner, &style, out);
                    i = end + 1;
                    continue;
                }
            }
            plain.push(ch);
            i += ch.len_utf8();
            continue;
        }

        plain.push(ch);
        i += ch.len_utf8();
    }
    flush_plain(&mut plain, base, out);
}

fn has_content(inner: &str) -> bool {
    !inner.is_empty() && inner.chars().any(|c| !c.is_whitespace())
}

/// Underscore emphasis does not start inside a word (`snake_case` stays literal).
fn can_open_underscore(text: &str, at: usize, delim: &str) -> bool {
    if !delim.starts_with('_') {
        return true;
    }
    let before = text[..at].chars().next_back();
    let after = text[at + delim.len()..].chars().next();
    before.is_none_or(|c| !c.is_alphanumeric()) && after.is_some_and(|c| !c.is_whitespace())
}

/// Finds the next closing delimiter, skipping escapes and inline code spans.
fn find_closing(text: &str, from: usize, delim: &str, underscore: bool) -> Option<usize> {
    let mut i = from;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next()?;
        if ch == '\\' {
            let next = rest[1..].chars().next()?;
            i += 1 + next.len_utf8();
            continue;
        }
        if ch == '`' {
            let ticks = rest.chars().take_while(|&c| c == '`').count();
            let opener = &rest[..ticks];
            if let Some(close) = rest[ticks..].find(opener) {
                i += ticks + close + ticks;
            } else {
                i += ticks;
            }
            continue;
        }
        // Single-char delimiters must not match the first half of a double delimiter.
        if delim.len() == 1 && (rest.starts_with("**") || rest.starts_with("__")) {
            i += 2;
            continue;
        }
        if rest.starts_with(delim) {
            let after = i + delim.len();
            let boundary = !underscore
                || text[after..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric());
            if boundary {
                return Some(i);
            }
        }
        i += ch.len_utf8();
    }
    None
}

/// Parses `[label](url)` at the start of `rest`; returns label, url and consumed bytes.
fn parse_link(rest: &str) -> Option<(&str, &str, usize)> {
    let label_len = rest[1..].find(']')?;
    let label_end = 1 + label_len;
    let after_label = &rest[label_end + 1..];
    let url_body = after_label.strip_prefix('(')?;
    let close = url_body.find(')')?;
    let label = &rest[1..label_end];
    let url = url_body[..close].trim();
    if label.trim().is_empty() || url.is_empty() {
        return None;
    }
    Some((label, url, label_end + 1 + 1 + close + 1))
}

/// Parses the whole document into blocks.
fn parse(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if let Some((fence_char, fence_len, lang)) = code_fence(line) {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                if is_closing_fence(lines[i], fence_char, fence_len) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i].to_string());
                i += 1;
            }
            blocks.push(Block::Code {
                lang: lang.to_string(),
                lines: code_lines,
            });
            continue;
        }
        if let Some((level, content)) = heading(line) {
            blocks.push(Block::Heading {
                level,
                spans: parse_inline(content),
            });
            i += 1;
            continue;
        }
        if is_rule(line) {
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if starts_table(&lines, i) {
            let (table, next) = parse_table(&lines, i);
            blocks.push(Block::Table(table));
            i = next;
            continue;
        }
        if list_item(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len()
                && let Some((indent, marker, content)) = list_item(lines[i])
            {
                items.push(ListItem {
                    indent,
                    marker,
                    spans: parse_inline(content),
                });
                i += 1;
            }
            blocks.push(Block::List(items));
            continue;
        }
        let mut paragraph = Vec::new();
        while i < lines.len() {
            let current = lines[i];
            if current.trim().is_empty()
                || code_fence(current).is_some()
                || heading(current).is_some()
                || is_rule(current)
                || starts_table(&lines, i)
                || list_item(current).is_some()
            {
                break;
            }
            paragraph.push(parse_inline(current.trim_end()));
            i += 1;
        }
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(paragraph));
        } else {
            // Safety valve: never stall on an unrecognized line.
            blocks.push(Block::Paragraph(vec![parse_inline(line)]));
            i += 1;
        }
    }
    blocks
}

/// Opening fence: three or more backticks or tildes, with an optional language.
fn code_fence(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line.trim_start();
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    if count < 3 {
        return None;
    }
    Some((ch, count, trimmed[count..].trim()))
}

fn is_closing_fence(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    Some((hashes as u8, rest.trim()))
}

fn is_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 3 {
        return false;
    }
    let first = compact.chars().next().expect("non-empty");
    matches!(first, '-' | '*' | '_') && compact.chars().all(|c| c == first)
}

/// List item: indentation level, marker ("•" or "1.") and content.
fn list_item(line: &str) -> Option<(usize, String, &str)> {
    let mut columns = 0usize;
    let mut offset = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => columns += 1,
            '\t' => columns += 4,
            _ => break,
        }
        offset += ch.len_utf8();
    }
    let rest = &line[offset..];
    let indent = (columns / 2).min(6);
    for marker in ["- ", "* ", "+ "] {
        if let Some(content) = rest.strip_prefix(marker) {
            return Some((indent, "•".to_string(), content.trim_end()));
        }
    }
    let digits_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits_end == 0 {
        return None;
    }
    let after = &rest[digits_end..];
    let punct = after.chars().next()?;
    if punct != '.' && punct != ')' {
        return None;
    }
    let content = after[1..].strip_prefix(' ')?;
    let marker = rest[..digits_end + 1].to_string();
    Some((indent, marker, content.trim_end()))
}

fn starts_table(lines: &[&str], index: usize) -> bool {
    let Some(header) = lines.get(index) else {
        return false;
    };
    if !header.trim_start().starts_with('|') {
        return false;
    }
    lines
        .get(index + 1)
        .is_some_and(|separator| separator_aligns(separator).is_some())
}

fn separator_aligns(line: &str) -> Option<Vec<Align>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') {
        return None;
    }
    let cells = split_cells(trimmed);
    if cells.is_empty() {
        return None;
    }
    cells.iter().map(|cell| parse_align(cell)).collect()
}

fn parse_align(cell: &str) -> Option<Align> {
    let cell = cell.trim();
    if cell.is_empty() {
        return None;
    }
    let left = cell.starts_with(':');
    let right = cell.ends_with(':');
    let middle = cell.strip_prefix(':').unwrap_or(cell);
    let middle = middle.strip_suffix(':').unwrap_or(middle);
    if middle.is_empty() || !middle.chars().all(|c| c == '-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => Align::Center,
        (false, true) => Align::Right,
        _ => Align::Left,
    })
}

/// Splits a table row into trimmed cells on unescaped `|`; `\|` stays in the cell.
fn split_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let mut body = trimmed.strip_prefix('|').unwrap_or(trimmed);
    if body.ends_with('|') && !ends_with_escaped_pipe(body) {
        body = &body[..body.len() - 1];
    }
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.as_str().chars().next() {
                Some('|') => {
                    chars.next();
                    cell.push('|');
                }
                Some('\\') => {
                    chars.next();
                    cell.push('\\');
                }
                _ => cell.push('\\'),
            }
        } else if c == '|' {
            cells.push(cell.trim().to_string());
            cell.clear();
        } else {
            cell.push(c);
        }
    }
    cells.push(cell.trim().to_string());
    cells
}

fn ends_with_escaped_pipe(s: &str) -> bool {
    if !s.ends_with('|') {
        return false;
    }
    let backslashes = s[..s.len() - 1]
        .chars()
        .rev()
        .take_while(|&c| c == '\\')
        .count();
    backslashes % 2 == 1
}

fn parse_table(lines: &[&str], start: usize) -> (Table, usize) {
    let header_cells = split_cells(lines[start]);
    let columns = header_cells.len().max(1);
    let headers = header_cells.iter().map(|cell| parse_inline(cell)).collect();
    let mut aligns = separator_aligns(lines[start + 1]).unwrap_or_default();
    aligns.resize(columns, Align::Left);
    let mut rows = Vec::new();
    let mut i = start + 2;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() || !trimmed.starts_with('|') {
            break;
        }
        let mut cells = split_cells(lines[i]);
        cells.resize(columns, String::new());
        rows.push(cells.iter().map(|cell| parse_inline(cell)).collect());
        i += 1;
    }
    (
        Table {
            headers,
            aligns,
            rows,
        },
        i,
    )
}

// ---------------------------------------------------------------------------
// egui rendering
// ---------------------------------------------------------------------------

fn stable_hash(text: &str, index: usize) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ index as u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn span_format(
    ui: &egui::Ui,
    style: &InlineStyle,
    size: f32,
    strong: bool,
    accent: Color32,
) -> egui::TextFormat {
    let visuals = ui.visuals();
    let bold = strong || style.bold;
    let mut color = if bold {
        visuals.strong_text_color()
    } else {
        visuals.text_color()
    };
    if style.link.is_some() {
        color = accent;
    }
    let font_id = if style.code {
        egui::FontId::monospace((size * 0.94).max(9.0))
    } else {
        egui::FontId::proportional(size)
    };
    let background = if style.code {
        visuals.code_bg_color
    } else {
        Color32::TRANSPARENT
    };
    egui::TextFormat {
        font_id,
        color,
        background,
        expand_bg: if style.code { 1.5 } else { 1.0 },
        italics: style.italic,
        underline: if style.link.is_some() {
            egui::Stroke::new(1.0, color)
        } else {
            egui::Stroke::NONE
        },
        ..Default::default()
    }
}

/// Splits a span into word-sized chunks (whitespace attached to the preceding word), breaking
/// over-long words so one unbreakable token cannot overflow the chat bubble.
fn inline_chunks(text: &str) -> Vec<&str> {
    const MAX_CHARS: usize = 28;
    let mut chunks = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let start = i;
        let first = text[i..].chars().next().expect("char boundary");
        if first.is_whitespace() {
            while let Some(c) = text[i..].chars().next() {
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            chunks.push(&text[start..i]);
            continue;
        }
        let mut count = 0usize;
        while let Some(c) = text[i..].chars().next() {
            if c.is_whitespace() || count >= MAX_CHARS {
                break;
            }
            i += c.len_utf8();
            count += 1;
        }
        while let Some(c) = text[i..].chars().next() {
            if !c.is_whitespace() {
                break;
            }
            i += c.len_utf8();
        }
        chunks.push(&text[start..i]);
    }
    chunks
}

fn inline_job(text: &str, format: egui::TextFormat) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, format);
    job.wrap.max_width = f32::INFINITY;
    job
}

/// Renders inline spans with wrapping; whole chunks stay together and links are clickable.
fn render_inline(ui: &mut egui::Ui, spans: &[Span], size: f32, strong: bool, accent: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
        for span in spans {
            if span.text.is_empty() {
                continue;
            }
            let format = span_format(ui, &span.style, size, strong, accent);
            for chunk in inline_chunks(&span.text) {
                let job = inline_job(chunk, format.clone());
                let label = egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend);
                if let Some(url) = &span.style.link {
                    let response = ui
                        .add(label.sense(egui::Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(url);
                    if response.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                } else {
                    ui.add(label);
                }
            }
        }
    });
}

fn render_list_item(ui: &mut egui::Ui, item: &ListItem, accent: Color32) {
    let indent = item.indent as f32 * 14.0;
    let base = ui.style().text_styles[&egui::TextStyle::Body].size;
    ui.horizontal_top(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        ui.label(
            egui::RichText::new(&item.marker)
                .size(base)
                .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(4.0);
        render_inline(ui, &item.spans, base, false, accent);
    });
}

fn render_code_block(ui: &mut egui::Ui, id_salt: u64, lang: &str, lines: &[String]) {
    let visuals = ui.visuals().clone();
    egui::Frame::new()
        .fill(visuals.code_bg_color.gamma_multiply(0.55))
        .stroke(egui::Stroke::new(
            1.0,
            visuals.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !lang.is_empty() {
                ui.label(
                    egui::RichText::new(lang)
                        .small()
                        .color(visuals.weak_text_color()),
                );
            }
            let code = lines.join("\n");
            let mut job = egui::text::LayoutJob::default();
            job.append(
                &code,
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::monospace(12.0),
                    color: visuals.text_color(),
                    ..Default::default()
                },
            );
            job.wrap.max_width = f32::INFINITY;
            egui::ScrollArea::horizontal()
                .id_salt(("assistant_markdown_code", id_salt))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(egui::Label::new(job).extend());
                });
        });
}

fn render_table(
    ui: &mut egui::Ui,
    id_salt: u64,
    header_ui_id: u64,
    table: &Table,
    accent: Color32,
) {
    if table.headers.is_empty() {
        return;
    }
    let columns = table.headers.len();
    let gap = 8.0;
    let available = ui.available_width();
    // Equal bounded column widths: alignment is relative to the column width, and wide tables
    // keep readable cells and scroll horizontally.
    let column_width = ((available - 12.0 - gap * columns.saturating_sub(1) as f32)
        / columns as f32)
        .clamp(60.0, 180.0);
    let visuals = ui.visuals().clone();
    let base = ui.style().text_styles[&egui::TextStyle::Body]
        .size
        .min(12.5);

    let frame = egui::Frame::new()
        .fill(visuals.extreme_bg_color.gamma_multiply(0.45))
        .stroke(egui::Stroke::new(
            1.0,
            visuals.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(6, 4));
    frame.show(ui, |ui| {
        egui::ScrollArea::horizontal()
            .id_salt(("assistant_markdown_table_scroll", id_salt))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new(("assistant_markdown_table", header_ui_id, id_salt))
                    .striped(true)
                    .num_columns(columns)
                    .max_col_width(column_width)
                    .spacing(egui::vec2(gap, 4.0))
                    .show(ui, |ui| {
                        for (column, cell) in table.headers.iter().enumerate() {
                            let align = table.aligns.get(column).copied().unwrap_or(Align::Left);
                            let job = cell_job(ui, cell, base, true, accent, align, column_width);
                            align_cell(ui, job, align, column_width);
                        }
                        ui.end_row();
                        for row in &table.rows {
                            for (column, align) in table.aligns.iter().enumerate() {
                                let cell: &[Span] =
                                    row.get(column).map(Vec::as_slice).unwrap_or(&[]);
                                let job =
                                    cell_job(ui, cell, base, false, accent, *align, column_width);
                                align_cell(ui, job, *align, column_width);
                            }
                            ui.end_row();
                        }
                    });
            });
    });
}

/// Renders one table cell in a child UI with the wanted horizontal alignment. `egui::Label`
/// forces `Align::LEFT` when added directly to a `Grid`; a fresh child layout is not a grid,
/// so the text wraps at the column width and is really left/center/right aligned.
fn align_cell(ui: &mut egui::Ui, job: egui::text::LayoutJob, align: Align, width: f32) {
    let layout = egui::Layout::top_down(match align {
        Align::Left => egui::Align::LEFT,
        Align::Center => egui::Align::Center,
        Align::Right => egui::Align::RIGHT,
    })
    .with_cross_justify(true);
    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), layout, |ui| {
        ui.add(egui::Label::new(job).wrap());
    });
}

fn cell_job(
    ui: &egui::Ui,
    spans: &[Span],
    size: f32,
    strong: bool,
    accent: Color32,
    align: Align,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        job.append(
            &span.text,
            0.0,
            span_format(ui, &span.style, size, strong, accent),
        );
    }
    job.wrap.max_width = wrap_width.max(24.0);
    job.halign = match align {
        Align::Left => egui::Align::LEFT,
        Align::Center => egui::Align::Center,
        Align::Right => egui::Align::RIGHT,
    };
    job
}

/// Renders assistant Markdown inside the current chat bubble (respects `ui.available_width()`).
pub(crate) fn render(ui: &mut egui::Ui, text: &str, accent: Color32) {
    let blocks = parse(text);
    render_blocks(ui, text, &blocks, accent);
}

fn render_blocks(ui: &mut egui::Ui, source: &str, blocks: &[Block], accent: Color32) {
    let base_size = ui.style().text_styles[&egui::TextStyle::Body]
        .size
        .min(13.5);
    let base_id = ui.id().value();
    for (index, block) in blocks.iter().enumerate() {
        match block {
            Block::Paragraph(lines) => {
                for (line_index, spans) in lines.iter().enumerate() {
                    if line_index > 0 {
                        ui.add_space(1.0);
                    }
                    render_inline(ui, spans, base_size, false, accent);
                }
                ui.add_space(6.0);
            }
            Block::Heading { level, spans } => {
                let size = match level {
                    1 => 18.0,
                    2 => 16.0,
                    3 => 14.5,
                    _ => base_size + 0.5,
                };
                ui.add_space(2.0);
                render_inline(ui, spans, size, true, accent);
                ui.add_space(3.0);
            }
            Block::List(items) => {
                for item in items {
                    render_list_item(ui, item, accent);
                    ui.add_space(2.0);
                }
                ui.add_space(4.0);
            }
            Block::Code { lang, lines } => {
                let id_salt = stable_hash(source, index);
                render_code_block(ui, id_salt, lang, lines);
                ui.add_space(6.0);
            }
            Block::Rule => {
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
            }
            Block::Table(table) => {
                let id_salt = stable_hash(source, index);
                render_table(ui, id_salt, base_id, table, accent);
                ui.add_space(6.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(bold: bool, italic: bool, code: bool) -> InlineStyle {
        InlineStyle {
            bold,
            italic,
            code,
            link: None,
        }
    }

    #[test]
    fn parses_table_alignment_and_inline_cells() {
        let source = "| Pieza | Cantidad | Precio |\n|:---|:---:|---:|\n| **Método `Gola 35`** | 2 | 120 |\n| Fondo | 1 |\n| A | B | C | D |\n";
        let blocks = parse(source);
        assert_eq!(blocks.len(), 1);
        let Block::Table(table) = &blocks[0] else {
            panic!("expected a table, got {blocks:?}");
        };
        assert_eq!(
            table.headers,
            vec![
                parse_inline("Pieza"),
                parse_inline("Cantidad"),
                parse_inline("Precio"),
            ]
        );
        assert_eq!(table.aligns, vec![Align::Left, Align::Center, Align::Right]);
        assert_eq!(table.rows.len(), 3);
        for row in &table.rows {
            assert_eq!(row.len(), 3);
        }
        let cell = &table.rows[0][0];
        assert_eq!(cell.len(), 2);
        assert_eq!(cell[0].text, "Método ");
        assert_eq!(cell[0].style, style(true, false, false));
        assert_eq!(cell[1].text, "Gola 35");
        assert_eq!(cell[1].style, style(true, false, true));
        assert_eq!(table.rows[0][2], parse_inline("120"));
        // Short rows are padded, long rows truncated to the header width.
        assert_eq!(table.rows[1][2], Vec::new());
        assert_eq!(table.rows[2][2], parse_inline("C"));
    }

    #[test]
    fn parses_inline_spans() {
        assert_eq!(
            parse_inline("hola *mundo* y __fuerte__"),
            vec![
                Span {
                    text: "hola ".into(),
                    style: style(false, false, false),
                },
                Span {
                    text: "mundo".into(),
                    style: style(false, true, false),
                },
                Span {
                    text: " y ".into(),
                    style: style(false, false, false),
                },
                Span {
                    text: "fuerte".into(),
                    style: style(true, false, false),
                },
            ]
        );
        assert_eq!(
            parse_inline("un `código` y **`mixto`**"),
            vec![
                Span {
                    text: "un ".into(),
                    style: style(false, false, false),
                },
                Span {
                    text: "código".into(),
                    style: style(false, false, true),
                },
                Span {
                    text: " y ".into(),
                    style: style(false, false, false),
                },
                Span {
                    text: "mixto".into(),
                    style: style(true, false, true),
                },
            ]
        );
        // snake_case is not emphasis; unmatched markers stay literal
        assert_eq!(
            parse_inline("snake_case_name"),
            vec![Span {
                text: "snake_case_name".into(),
                style: style(false, false, false),
            }]
        );
        let literal: String = parse_inline("**roto `sin cerrar")
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(literal, "**roto `sin cerrar");
        let link = parse_inline("ver [la guía](https://example.com/guia) ya");
        assert_eq!(link.len(), 3);
        assert_eq!(link[1].text, "la guía");
        assert_eq!(
            link[1].style.link.as_deref(),
            Some("https://example.com/guia")
        );
        assert_eq!(link[1].style, {
            let mut s = style(false, false, false);
            s.link = Some("https://example.com/guia".into());
            s
        });
    }

    #[test]
    fn parses_headings_lists_code_and_rules() {
        let source = "# Cocina\n\n## Módulos\n\n- Tabla\n  - Fondo *fino*\n* Laterales\n\n1. Primero\n2. Segundo\n\n```json\n{\n  \"a\": 1\n}\n```\n\n---\n\ntexto uno\ntexto dos\n";
        let blocks = parse(source);
        assert!(matches!(
            &blocks[0],
            Block::Heading { level: 1, spans } if spans == &parse_inline("Cocina")
        ));
        assert!(matches!(
            &blocks[1],
            Block::Heading { level: 2, spans } if spans == &parse_inline("Módulos")
        ));
        let Block::List(bullets) = &blocks[2] else {
            panic!("expected bullet list, got {:?}", blocks[2]);
        };
        assert_eq!(bullets.len(), 3);
        assert_eq!(bullets[0].indent, 0);
        assert_eq!(bullets[0].marker, "•");
        assert_eq!(bullets[0].spans, parse_inline("Tabla"));
        assert_eq!(bullets[1].indent, 1);
        assert_eq!(bullets[1].spans, parse_inline("Fondo *fino*"));
        assert_eq!(bullets[2].indent, 0);
        let Block::List(numbers) = &blocks[3] else {
            panic!("expected numbered list, got {:?}", blocks[3]);
        };
        assert_eq!(numbers.len(), 2);
        assert_eq!(numbers[0].marker, "1.");
        assert_eq!(numbers[1].marker, "2.");
        assert_eq!(numbers[0].spans, parse_inline("Primero"));
        let Block::Code { lang, lines } = &blocks[4] else {
            panic!("expected code block, got {:?}", blocks[4]);
        };
        assert_eq!(lang, "json");
        assert_eq!(
            lines,
            &vec!["{".to_string(), "  \"a\": 1".into(), "}".into()]
        );
        assert_eq!(blocks[5], Block::Rule);
        let Block::Paragraph(lines) = &blocks[6] else {
            panic!("expected paragraph, got {:?}", blocks[6]);
        };
        assert_eq!(
            lines,
            &vec![parse_inline("texto uno"), parse_inline("texto dos")]
        );
    }

    #[test]
    fn escaped_pipes_and_malformed_blocks_never_panic() {
        let blocks = parse("| Expresión | Valor |\n|---|---|\n| `a \\| b` | **1** |\n");
        let Block::Table(table) = &blocks[0] else {
            panic!("expected a table, got {blocks:?}");
        };
        assert_eq!(table.rows[0].len(), 2);
        assert_eq!(table.rows[0][0], parse_inline("`a | b`"));
        assert_eq!(table.rows[0][1], parse_inline("**1**"));

        for input in [
            "| a | b |",
            "| a | b |\n|---|",
            "|||",
            "|",
            "**",
            "__",
            "_",
            "`",
            "[x](",
            "##",
            "- ",
            "1. ",
            "```\nunclosed",
            "a\u{0301} `é` **ñ**",
        ] {
            let _ = parse(input);
            let _ = parse_inline(input);
        }

        let blocks = parse("```rust\nfn main() {}\n");
        assert!(matches!(
            &blocks[0],
            Block::Code { lang, lines } if lang == "rust" && lines == &vec!["fn main() {}".to_string()]
        ));
        let blocks = parse("| a | b |\n|---|");
        assert!(matches!(
            &blocks[0],
            Block::Table(table) if table.headers.len() == 2 && table.rows.is_empty()
        ));
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                let mut bounds = egui::Rect::NOTHING;
                for row in &text.galley.rows {
                    bounds |= row.rect().translate(text.pos.to_vec2());
                }
                out.push((text.galley.text().trim().to_string(), bounds));
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_texts(shape, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn aligns_table_cells_visually() {
        let ctx = egui::Context::default();
        // The Grid needs one frame to measure its columns; the second frame is what the user sees.
        let run = || {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(330.0, 600.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                render(
                    ui,
                    "| Left | Center | Right |\n|:---|:---:|---:|\n| L | C | R |",
                    Color32::from_rgb(120, 170, 255),
                );
            });
            out.textures_delta.clear();
            out
        };
        let _ = run();
        let out = run();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        let bounds = |label: &str| {
            texts
                .iter()
                .find(|(text, _)| text == label)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("missing text {label}: {texts:?}"))
        };
        let gap: f32 = 8.0;
        let column = ((330.0 - 12.0 - gap * 2.0) / 3.0).clamp(60.0, 180.0);
        let left = 6.0;
        let center = left + column + gap + column / 2.0;
        let right = left + 2.0 * (column + gap) + column;
        for label in ["Left", "L"] {
            let rect = bounds(label);
            assert!(
                (rect.min.x - left).abs() < 2.0,
                "{label} should be left aligned: {rect:?}"
            );
        }
        for label in ["Center", "C"] {
            let rect = bounds(label);
            assert!(
                (rect.center().x - center).abs() < 2.0,
                "{label} should be centered: {rect:?} vs {center}"
            );
        }
        for label in ["Right", "R"] {
            let rect = bounds(label);
            assert!(
                (rect.max.x - right).abs() < 2.0,
                "{label} should be right aligned: {rect:?} vs {right}"
            );
        }
    }

    #[test]
    fn renders_markdown_blocks_without_panicking() {
        let source = "# Título\n\nTexto **negrita** y `código` y [enlace](https://example.com).\n\n- uno\n  - dos\n1. tres\n\n```rust\nfn main() {}\n```\n\n| A | B | C | D | E | F | G |\n|---|---|---|---|---|---|---|\n| 1 | 2 | | | | | 7 |\n\n---\n";
        egui::__run_test_ui(|ui| {
            ui.set_max_width(330.0);
            render(ui, source, Color32::from_rgb(120, 170, 255));
        });
        egui::__run_test_ui(|ui| {
            ui.set_max_width(330.0);
            render(ui, "| solo |\n|---|\n| a | b | c |", Color32::WHITE);
        });
    }
}
