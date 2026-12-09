//! PDF without a browser: A4 landscape pages from our SVG (cutting maps, drawings) with an embedded
//! TrueType font (Cyrillic). Font handling and PDF assembly are ported from QuadFurn (github.com/rbm13s/QuadFurn,
//! `src/export.rs`) with the author's permission; the SVG → PDF translation is our own, for the SVG subset
//! that `report` and `drawing` generate (rect, line, polyline, circle, text, g, hatching).
//!
//! Drawing sheets add layers and a title block, both inside that subset: a layer is a `g` flattened
//! in document order, and a hidden layer never reaches the SVG at all. Limitation: the page is always
//! A4 landscape, so a sheet print scale different from 1 scales the drawing about its top-left corner
//! and leaves the rest of the paper blank instead of changing the paper size.

use std::collections::BTreeMap;
use std::io::Write as _;

use ab_glyph::{Font, FontArc, GlyphId};

/// If given a TrueType Collection (`.ttc`, `ttcf` header), extracts the first face (face 0)
/// into a standalone TrueType (`.ttf`) buffer usable for `ab_glyph::FontArc`, `egui::FontData` and `/FontFile2` in PDF.
pub fn ensure_ttf_bytes(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() < 16 || &bytes[0..4] != b"ttcf" {
        return bytes;
    }
    let num_fonts = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if num_fonts == 0 {
        return bytes;
    }
    let face0_offset = u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if face0_offset + 12 > bytes.len() {
        return bytes;
    }
    let num_tables =
        u16::from_be_bytes([bytes[face0_offset + 4], bytes[face0_offset + 5]]) as usize;
    let dir_end = face0_offset + 12 + num_tables * 16;
    if dir_end > bytes.len() {
        return bytes;
    }

    let mut out = Vec::with_capacity(bytes.len() / 2);
    out.extend_from_slice(&bytes[face0_offset..face0_offset + 12]);
    let records_pos = out.len();
    out.resize(records_pos + num_tables * 16, 0);

    for i in 0..num_tables {
        let rec_src = face0_offset + 12 + i * 16;
        let tag = &bytes[rec_src..rec_src + 4];
        let checksum = &bytes[rec_src + 4..rec_src + 8];
        let orig_offset = u32::from_be_bytes([
            bytes[rec_src + 8],
            bytes[rec_src + 9],
            bytes[rec_src + 10],
            bytes[rec_src + 11],
        ]) as usize;
        let length = u32::from_be_bytes([
            bytes[rec_src + 12],
            bytes[rec_src + 13],
            bytes[rec_src + 14],
            bytes[rec_src + 15],
        ]) as usize;

        if orig_offset + length > bytes.len() {
            return bytes;
        }
        let new_offset = out.len() as u32;
        let rec_dst = records_pos + i * 16;
        out[rec_dst..rec_dst + 4].copy_from_slice(tag);
        out[rec_dst + 4..rec_dst + 8].copy_from_slice(checksum);
        out[rec_dst + 8..rec_dst + 12].copy_from_slice(&new_offset.to_be_bytes());
        out[rec_dst + 12..rec_dst + 16].copy_from_slice(&(length as u32).to_be_bytes());

        out.extend_from_slice(&bytes[orig_offset..orig_offset + length]);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

/// TrueType font for PDF: embedded whole, text is written as glyph numbers (Identity-H).
struct PdfTrueTypeFont {
    raw_bytes: Vec<u8>,
    font: FontArc,
    upm: f32,
    used_glyphs: BTreeMap<u16, (char, i32)>,
}

/// System fonts with Cyrillic: Windows, macOS, Linux.
const REGULAR: &[&str] = &[
    "C:\\Windows\\Fonts\\arial.ttf",
    "C:\\Windows\\Fonts\\segoeui.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
];
const BOLD: &[&str] = &[
    "C:\\Windows\\Fonts\\arialbd.ttf",
    "C:\\Windows\\Fonts\\segoeuib.ttf",
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
];

impl PdfTrueTypeFont {
    fn load(candidates: &[&str]) -> Result<Self, String> {
        for path in candidates {
            if let Ok(raw) = std::fs::read(path) {
                let bytes = ensure_ttf_bytes(raw);
                if let Ok(font) = FontArc::try_from_vec(bytes.clone()) {
                    let upm = font.units_per_em().unwrap_or(2048.0).max(1.0);
                    return Ok(Self {
                        raw_bytes: bytes,
                        font,
                        upm,
                        used_glyphs: BTreeMap::new(),
                    });
                }
            }
        }
        Err("No system TrueType font (Segoe UI / Arial) found for PDF export".to_string())
    }

    fn glyph_width_1000(&self, gid: GlyphId) -> i32 {
        ((self.font.h_advance_unscaled(gid) * 1000.0) / self.upm).round() as i32
    }

    /// Measures string width in points (pt) for the given font size
    fn measure_text_pt(&self, text: &str, font_size_pt: f32) -> f32 {
        let mut total_1000 = 0i32;
        for ch in text.chars() {
            let gid = self.font.glyph_id(ch);
            total_1000 += self.glyph_width_1000(gid);
        }
        (total_1000 as f32) * (font_size_pt / 1000.0)
    }

    /// Encodes a string as 16-bit hex Glyph IDs (`<001A002B...>`) for the PDF `Tj` operator
    /// and records used glyphs for the `/W` and `/ToUnicode` tables
    fn encode_hex_gids(&mut self, text: &str) -> String {
        let mut hex = String::with_capacity(text.len() * 4 + 2);
        hex.push('<');
        for ch in text.chars() {
            let gid = self.font.glyph_id(ch);
            let w1000 = self.glyph_width_1000(gid);
            self.used_glyphs.entry(gid.0).or_insert((ch, w1000));
            hex.push_str(&format!("{:04X}", gid.0));
        }
        hex.push('>');
        hex
    }

    /// Builds the glyph widths array `/W [ gid [w] ... ]` for the `/CIDFontType2` dictionary
    fn build_widths_array(&self) -> String {
        let mut out = String::from("[");
        for (&gid, &(_, w)) in &self.used_glyphs {
            out.push_str(&format!(" {} [{}]", gid, w));
        }
        out.push_str(" ]");
        out
    }

    /// Builds the `/ToUnicode` CMap stream for correct text copying and search in PDF
    fn build_tounicode_cmap(&self) -> Vec<u8> {
        let mut cmap = String::new();
        cmap.push_str("/CIDInit /ProcSet findresource begin\n");
        cmap.push_str("12 dict begin\n");
        cmap.push_str("begincmap\n");
        cmap.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
        cmap.push_str("/CMapName /Adobe-Identity-UCS def\n");
        cmap.push_str("/CMapType 2 def\n");
        cmap.push_str("1 begincodespacerange\n");
        cmap.push_str("<0000> <FFFF>\n");
        cmap.push_str("endcodespacerange\n");

        let entries: Vec<(u16, char)> = self
            .used_glyphs
            .iter()
            .map(|(&gid, &(ch, _))| (gid, ch))
            .collect();

        for chunk in entries.chunks(100) {
            cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for &(gid, ch) in chunk {
                let code = ch as u32;
                if code <= 0xFFFF {
                    cmap.push_str(&format!("<{:04X}> <{:04X}>\n", gid, code));
                } else {
                    let mut utf16 = [0u16; 2];
                    let encoded = ch.encode_utf16(&mut utf16);
                    if encoded.len() == 2 {
                        cmap.push_str(&format!(
                            "<{:04X}> <{:04X}{:04X}>\n",
                            gid, encoded[0], encoded[1]
                        ));
                    }
                }
            }
            cmap.push_str("endbfchar\n");
        }

        cmap.push_str("endcmap\n");
        cmap.push_str("CMapName currentdict /CMap defineresource pop\n");
        cmap.push_str("end\nend\n");
        cmap.into_bytes()
    }
}

/// Points per millimetre: the PDF user unit.
const PT_PER_MM: f32 = 72.0 / 25.4;

/// The sheet a page declares in its SVG root: width and height in millimetres.
fn sheet_mm(svg: &str) -> (f32, f32) {
    let Some(start) = svg.find("<svg") else {
        return (297.0, 210.0);
    };
    let Some(end) = svg[start..].find('>') else {
        return (297.0, 210.0);
    };
    let root = tag(&svg[start + 4..start + end]);
    let value = |key: &str| {
        root.attrs
            .get(key)
            .and_then(|v| v.trim_end_matches("mm").parse::<f32>().ok())
    };
    let w = value("width").filter(|w| *w > 0.0).unwrap_or(297.0);
    let h = value("height").filter(|h| *h > 0.0).unwrap_or(210.0);
    (w, h)
}

/// Width of the viewBox in SVG units: a print scale scales the drawing inside the sheet.
fn view_box_width(svg: &str) -> Option<f32> {
    let start = svg.find("<svg")?;
    let end = svg[start..].find('>')?;
    let root = tag(&svg[start + 4..start + end]);
    let vb = root
        .attrs
        .get("viewBox")?
        .split_whitespace()
        .nth(2)?
        .parse::<f32>()
        .ok()?;
    (vb > 0.0).then_some(vb)
}

/// Print scale of a sheet: the declared width over the viewBox it draws. Cutting maps and reports
/// declare both equal and keep 1; a drawing sheet's print scale shows up here. Invalid values print at 1.
fn sheet_scale(svg: &str) -> f32 {
    let (w, _) = sheet_mm(svg);
    match view_box_width(svg) {
        Some(vb) if (vb - w).abs() > 1e-3 => (w / vb).clamp(0.1, 10.0),
        _ => 1.0,
    }
}

/// SVG element: name, attributes, text (for `<text>`); closing tag — `close`.
struct Tag {
    name: String,
    attrs: BTreeMap<String, String>,
    close: bool,
    self_closing: bool,
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Parses a tag `<name a="v" …>` from the slice between `<` and `>`.
fn tag(body: &str) -> Tag {
    let close = body.starts_with('/');
    let self_closing = body.ends_with('/');
    let body = body.trim_start_matches('/').trim_end_matches('/');
    let name: String = body.chars().take_while(|c| !c.is_whitespace()).collect();
    let mut attrs = BTreeMap::new();
    let mut rest = &body[name.len()..];
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].trim().to_string();
        let after = &rest[eq + 2..];
        let Some(end) = after.find('"') else { break };
        attrs.insert(key, unescape(&after[..end]));
        rest = &after[end + 1..];
    }
    Tag {
        name,
        attrs,
        close,
        self_closing,
    }
}

fn color(v: &str) -> Option<[f32; 3]> {
    let h = v.strip_prefix('#')?;
    let p = |s: &str| u8::from_str_radix(s, 16).ok().map(|x| x as f32 / 255.0);
    match h.len() {
        3 => Some([
            p(&h[0..1].repeat(2))?,
            p(&h[1..2].repeat(2))?,
            p(&h[2..3].repeat(2))?,
        ]),
        6 => Some([p(&h[0..2])?, p(&h[2..4])?, p(&h[4..6])?]),
        _ => None,
    }
}

/// SVG page → PDF command stream. Fonts: /F1 regular, /F2 bold.
/// Base64 of a data URI: the standard alphabet, padding and line breaks ignored.
fn base64_decode(data: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in data.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// zlib-compressed bytes for an image stream with the FlateDecode filter.
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

/// One raster image a page draws, as an XObject.
struct PageImage {
    name: String,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

fn page(
    svg: &str,
    reg: &mut PdfTrueTypeFont,
    bold: &mut PdfTrueTypeFont,
) -> (String, Vec<PageImage>) {
    let (_, h_mm) = sheet_mm(svg);
    let k = PT_PER_MM;
    let page_h = h_mm * k;
    let mut images: Vec<PageImage> = Vec::new();
    let scale = sheet_scale(svg);
    let scaled = (scale - 1.0).abs() > 1e-4;
    let mut out = String::new();
    if scaled {
        // The page stays A4 landscape; the sheet is scaled about its top-left corner, as a browser
        // lays it out, so a 50 % print scale leaves the rest of the paper blank.
        out += &format!(
            "q {scale:.4} 0 0 {scale:.4} 0 {:.2} cm\n",
            page_h * (1.0 - scale)
        );
    }
    let px = |x: f32| x * k;
    let py = |y: f32| page_h - y * k;
    // Inherited group attributes (<svg>, <g>): bold, etc.
    let mut stack: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
    let mut in_defs = false;
    let mut i = 0;
    while let Some(start) = svg[i..].find('<') {
        let start = i + start;
        let Some(end) = svg[start..].find('>') else {
            break;
        };
        let end = start + end;
        let t = tag(&svg[start + 1..end]);
        i = end + 1;
        let inherited = |k: &str, t: &Tag, stack: &[BTreeMap<String, String>]| {
            t.attrs
                .get(k)
                .cloned()
                .or_else(|| stack.iter().rev().find_map(|m| m.get(k).cloned()))
        };
        let f = |k: &str| {
            t.attrs
                .get(k)
                .and_then(|v| v.trim_end_matches("mm").parse::<f32>().ok())
                .unwrap_or(0.0)
        };
        match (t.name.as_str(), t.close) {
            ("defs", false) => in_defs = !t.self_closing,
            ("defs", true) => in_defs = false,
            (_, _) if in_defs => {}
            ("g" | "svg", false) => {
                if !t.self_closing {
                    stack.push(t.attrs.clone());
                }
            }
            ("g" | "svg", true) => {
                stack.pop();
            }
            ("rect", false) => {
                let (x, y) = (f("x"), f("y"));
                let w = t
                    .attrs
                    .get("width")
                    .and_then(|v| v.trim_end_matches("mm").parse().ok())
                    .unwrap_or(297.0);
                let h = t
                    .attrs
                    .get("height")
                    .and_then(|v| v.trim_end_matches("mm").parse().ok())
                    .unwrap_or(210.0);
                let r = format!("{:.2} {:.2} {:.2} {:.2} re", px(x), py(y + h), w * k, h * k);
                let fill = t
                    .attrs
                    .get("fill")
                    .cloned()
                    .unwrap_or_else(|| "#000".into());
                if let Some(c) = color(&fill) {
                    out += &format!("{:.3} {:.3} {:.3} rg {r} f\n", c[0], c[1], c[2]);
                } else if fill.starts_with("url(#") {
                    // 45° hatching with 2 mm spacing, clipped to the rectangle (like a pattern in SVG).
                    let c = if fill.contains("offcut") {
                        [0.2, 0.2, 0.8]
                    } else {
                        [0.9, 0.2, 0.2]
                    };
                    out += &format!(
                        "q {r} W n {:.3} {:.3} {:.3} RG {:.2} w\n",
                        c[0],
                        c[1],
                        c[2],
                        0.25 * k
                    );
                    let mut s = -h;
                    while s < w {
                        out += &format!(
                            "{:.2} {:.2} m {:.2} {:.2} l\n",
                            px(x + s),
                            py(y + h),
                            px(x + s + h),
                            py(y)
                        );
                        s += 2.0 * std::f32::consts::SQRT_2;
                    }
                    out += "S Q\n";
                }
                if let Some(c) = t.attrs.get("stroke").and_then(|v| color(v)) {
                    out += &format!(
                        "{:.3} {:.3} {:.3} RG {:.2} w {r} S\n",
                        c[0],
                        c[1],
                        c[2],
                        f("stroke-width").max(0.1) * k
                    );
                }
            }
            ("line" | "polyline", false) => {
                let pts: Vec<(f32, f32)> = if t.name == "line" {
                    vec![(f("x1"), f("y1")), (f("x2"), f("y2"))]
                } else {
                    t.attrs
                        .get("points")
                        .map(|p| {
                            p.split_whitespace()
                                .filter_map(|xy| {
                                    let (a, b) = xy.split_once(',')?;
                                    Some((a.parse().ok()?, b.parse().ok()?))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let Some(c) = t.attrs.get("stroke").and_then(|v| color(v)) else {
                    continue;
                };
                if pts.len() < 2 {
                    continue;
                }
                let dash = t
                    .attrs
                    .get("stroke-dasharray")
                    .map(|d| {
                        format!(
                            "[{}] 0 d",
                            d.split_whitespace()
                                .map(|v| format!("{:.2}", v.parse::<f32>().unwrap_or(1.0) * k))
                                .collect::<Vec<_>>()
                                .join(" ")
                        )
                    })
                    .unwrap_or_else(|| "[] 0 d".into());
                out += &format!(
                    "{:.3} {:.3} {:.3} RG {:.2} w {dash}\n",
                    c[0],
                    c[1],
                    c[2],
                    f("stroke-width").max(0.1) * k
                );
                out += &format!("{:.2} {:.2} m", px(pts[0].0), py(pts[0].1));
                for p in &pts[1..] {
                    out += &format!(" {:.2} {:.2} l", px(p.0), py(p.1));
                }
                out += " S [] 0 d\n";
                // Dimension line arrows (marker-start / marker-end).
                let arrow = |tip: (f32, f32), from: (f32, f32)| {
                    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
                    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                    let (ux, uy) = (dx / l, dy / l);
                    let (bx, by) = (tip.0 - ux * 1.6, tip.1 - uy * 1.6);
                    format!(
                        "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l f\n",
                        px(tip.0),
                        py(tip.1),
                        px(bx - uy * 0.45),
                        py(by + ux * 0.45),
                        px(bx + uy * 0.45),
                        py(by - ux * 0.45)
                    )
                };
                out += &format!("{:.3} {:.3} {:.3} rg\n", c[0], c[1], c[2]);
                if t.attrs.contains_key("marker-start") {
                    out += &arrow(pts[0], pts[1]);
                }
                if t.attrs.contains_key("marker-end") {
                    out += &arrow(pts[pts.len() - 1], pts[pts.len() - 2]);
                }
            }
            ("circle", false) => {
                let (cx, cy, r) = (px(f("cx")), py(f("cy")), f("r") * k);
                let m = 0.5523 * r;
                let path = format!(
                    "{:.2} {cy:.2} m {:.2} {:.2} {:.2} {:.2} {cx:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {cy:.2} c {:.2} {:.2} {:.2} {:.2} {cx:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {cy:.2} c",
                    cx + r,
                    cx + r,
                    cy + m,
                    cx + m,
                    cy + r,
                    cy + r,
                    cx - m,
                    cy + r,
                    cx - r,
                    cy + m,
                    cx - r,
                    cx - r,
                    cy - m,
                    cx - m,
                    cy - r,
                    cy - r,
                    cx + m,
                    cy - r,
                    cx + r,
                    cy - m,
                    cx + r
                );
                if let Some(c) = t.attrs.get("fill").and_then(|v| color(v)) {
                    out += &format!("{:.3} {:.3} {:.3} rg {path} f\n", c[0], c[1], c[2]);
                }
                if let Some(c) = t.attrs.get("stroke").and_then(|v| color(v)) {
                    out += &format!(
                        "{:.3} {:.3} {:.3} RG {:.2} w {path} S\n",
                        c[0],
                        c[1],
                        c[2],
                        f("stroke-width").max(0.1) * k
                    );
                }
            }
            ("image", false) => {
                let href = t
                    .attrs
                    .get("href")
                    .or_else(|| t.attrs.get("xlink:href"))
                    .cloned()
                    .unwrap_or_default();
                let Some(b64) = href.strip_prefix("data:image/png;base64,") else {
                    continue;
                };
                let Some(bytes) = base64_decode(b64) else {
                    continue;
                };
                let Ok(image) = image::load_from_memory(&bytes) else {
                    continue;
                };
                let rgb = image.to_rgb8();
                let (iw, ih) = (rgb.width(), rgb.height());
                if iw == 0 || ih == 0 {
                    continue;
                }
                let name = format!("Im{}", images.len() + 1);
                images.push(PageImage {
                    name: name.clone(),
                    width: iw,
                    height: ih,
                    data: zlib(rgb.as_raw()),
                });
                let (x, y, w, h) = (f("x"), f("y"), f("width"), f("height"));
                out += &format!(
                    "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{name} Do Q\n",
                    w * k,
                    h * k,
                    px(x),
                    page_h - (y + h) * k
                );
            }
            ("text", false) if !t.self_closing => {
                let Some(close) = svg[i..].find("</text>") else {
                    continue;
                };
                let body = unescape(&svg[i..i + close]);
                i += close + "</text>".len();
                let size = f("font-size").max(0.5) * k;
                let is_bold = inherited("font-weight", &t, &stack).is_some_and(|w| w == "bold");
                let font = if is_bold { &mut *bold } else { &mut *reg };
                let width = font.measure_text_pt(&body, size);
                let shift = match inherited("text-anchor", &t, &stack).as_deref() {
                    Some("middle") => -width / 2.0,
                    Some("end") => -width,
                    _ => 0.0,
                };
                // dominant-baseline="middle": baseline is a third of the font size lower.
                let down = if t
                    .attrs
                    .get("dominant-baseline")
                    .is_some_and(|v| v == "middle")
                {
                    size * 0.35
                } else {
                    0.0
                };
                let fill = t
                    .attrs
                    .get("fill")
                    .and_then(|v| color(v))
                    .unwrap_or([0.0; 3]);
                let (x, y) = (px(f("x")), py(f("y")));
                // rotate(a cx cy): PDF Y axis points up — the angle flips sign.
                let angle = t
                    .attrs
                    .get("transform")
                    .and_then(|tr| tr.strip_prefix("rotate("))
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(|a| a.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let (s, c) = (-angle.to_radians()).sin_cos();
                let (ox, oy) = (x + c * shift + s * down, y + s * shift - c * down);
                let hex = font.encode_hex_gids(&body);
                out += &format!(
                    "BT /{} {size:.2} Tf {:.3} {:.3} {:.3} rg {c:.4} {s:.4} {:.4} {c:.4} {ox:.2} {oy:.2} Tm {hex} Tj ET\n",
                    if is_bold { "F2" } else { "F1" },
                    fill[0],
                    fill[1],
                    fill[2],
                    -s
                );
            }
            _ => {}
        }
    }
    if scaled {
        out += "Q\n";
    }
    (out, images)
}

/// SVG pages, each with the sheet its root declares (A4 landscape, A3, ...) -> one PDF with embedded
/// fonts and the PNG images the pages draw as data URIs.
pub fn from_svg_pages(pages: &[String]) -> Result<Vec<u8>, String> {
    let mut reg = PdfTrueTypeFont::load(REGULAR)?;
    let mut bold = PdfTrueTypeFont::load(BOLD).or_else(|_| PdfTrueTypeFont::load(REGULAR))?;
    let mut bodies: Vec<Vec<u8>> = Vec::new();
    fn add(bodies: &mut Vec<Vec<u8>>, body: Vec<u8>) -> usize {
        bodies.push(body);
        bodies.len()
    }
    fn add_stream(bodies: &mut Vec<Vec<u8>>, extra: &str, data: &[u8]) -> usize {
        let mut b = format!("<< /Length {} {extra} >>\nstream\n", data.len()).into_bytes();
        b.extend_from_slice(data);
        b.extend_from_slice(b"\nendstream");
        bodies.push(b);
        bodies.len()
    }
    fn font_family(bodies: &mut Vec<Vec<u8>>, font_name: &str, ttf: &PdfTrueTypeFont) -> usize {
        let base = bodies.len() + 1;
        let (cid, desc, touni, file) = (base + 1, base + 2, base + 3, base + 4);
        add(bodies, format!("<< /Type /Font /Subtype /Type0 /BaseFont /{font_name} /Encoding /Identity-H /DescendantFonts [ {cid} 0 R ] /ToUnicode {touni} 0 R >>").into_bytes());
        add(bodies, format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{font_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /CIDToGIDMap /Identity /DW 600 /W {} >>", ttf.build_widths_array()).into_bytes());
        add(bodies, format!("<< /Type /FontDescriptor /FontName /{font_name} /Flags 32 /FontBBox [-500 -300 1500 1000] /ItalicAngle 0 /Ascent 900 /Descent -250 /CapHeight 700 /StemV 80 /FontFile2 {file} 0 R >>").into_bytes());
        add_stream(bodies, "", &ttf.build_tounicode_cmap());
        add_stream(
            bodies,
            &format!("/Length1 {}", ttf.raw_bytes.len()),
            &ttf.raw_bytes,
        );
        base
    }
    add(&mut bodies, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    add(&mut bodies, Vec::new());
    // The page streams are built before the fonts: measuring the text fills the glyph widths the
    // font dictionary writes.
    let mut rendered: Vec<((f32, f32), String, Vec<PageImage>)> = Vec::new();
    for svg in pages {
        let sheet = sheet_mm(svg);
        let (content, images) = page(svg, &mut reg, &mut bold);
        rendered.push((sheet, content, images));
    }
    let f1 = font_family(&mut bodies, "DowelCraftRegular", &reg);
    let f2 = font_family(&mut bodies, "DowelCraftBold", &bold);
    let mut kids: Vec<usize> = Vec::new();
    for ((w_mm, h_mm), content, images) in rendered {
        let content_id = add_stream(&mut bodies, "", content.as_bytes());
        let mut xobjects = String::new();
        for im in &images {
            let dict = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
                im.width, im.height
            );
            let id = add_stream(&mut bodies, &dict, &im.data);
            xobjects.push_str(&format!("/{} {id} 0 R ", im.name));
        }
        let extra = if xobjects.is_empty() {
            String::new()
        } else {
            format!(" /XObject << {xobjects}>>")
        };
        let page_id = bodies.len() + 1;
        add(
            &mut bodies,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 {f1} 0 R /F2 {f2} 0 R >>{extra} >> /Contents {content_id} 0 R >>",
                w_mm * PT_PER_MM,
                h_mm * PT_PER_MM
            )
            .into_bytes(),
        );
        kids.push(page_id);
    }
    let total = bodies.len();
    let list: Vec<String> = kids.iter().map(|k| format!("{k} 0 R")).collect();
    bodies[1] = format!(
        "<< /Type /Pages /Kids [ {} ] /Count {} >>",
        list.join(" "),
        kids.len()
    )
    .into_bytes();
    let mut pdf: Vec<u8> = Vec::with_capacity(reg.raw_bytes.len() + bold.raw_bytes.len() + 98304);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = vec![0; total + 1];
    for (i, body) in bodies.iter().enumerate() {
        offsets[i + 1] = pdf.len();
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", total + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \r\n");
    for off in &offsets[1..=total] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \r\n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            total + 1
        )
        .as_bytes(),
    );
    Ok(pdf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_page_becomes_pdf() {
        // Cyrillic on purpose: checks that non-Latin glyphs are embedded.
        let svg = concat!(
            r##"<svg viewBox="0 0 297 210"><g font-weight="bold"><text x="10" y="12" font-size="6">"##,
            "\u{417}\u{430}\u{43a}\u{430}\u{437} \u{ab}1\u{bb}",
            r##"</text></g><rect x="10" y="20" width="50" height="30" fill="url(#waste)" stroke="#000" stroke-width="0.3"/><line x1="0" y1="0" x2="10" y2="0" stroke="#000" stroke-width="0.2" marker-end="url(#a)"/><circle cx="5" cy="5" r="2" fill="none" stroke="#000"/><text x="50" y="50" font-size="3" text-anchor="middle" transform="rotate(-90 50 50)">500</text></svg>"##
        );
        let Ok(pdf) = from_svg_pages(&[svg.to_string(), svg.to_string()]) else {
            return;
        }; // no system font — nothing to check
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let s = String::from_utf8_lossy(&pdf);
        assert!(
            s.contains("/Count 2") && s.contains("BT /F2 17.01 Tf") && s.contains(" re W n"),
            "bold text and hatching"
        );
    }

    #[test]
    fn drawing_layers_and_a_print_scale_reach_the_page() {
        // A drawing sheet: one visible layer group with a title block and a 50 % print scale.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="148.5mm" height="105mm" viewBox="0 0 297 210"><g id="layer-1" data-layer="Walls"><rect x="20" y="5" width="252" height="195" fill="none" stroke="#000" stroke-width="0.5"/><text x="110" y="20" font-size="5">CC-001</text></g></svg>"##;
        let Ok(pdf) = from_svg_pages(&[svg.to_string()]) else {
            return;
        }; // no system font — nothing to check
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            text.contains("q 0.5000 0 0 0.5000 0 148.82 cm"),
            "the sheet is scaled about its top-left corner: {:?}",
            text.lines()
                .filter(|l| l.starts_with("q ") || l.contains("MediaBox"))
                .collect::<Vec<_>>()
        );
        assert!(
            text.contains("MediaBox [0 0 420.94 297.64]"),
            "the page is the sheet the SVG declares"
        );
        assert!(text.contains("Q\n"), "the page state is restored");
        assert!(
            text.contains("BT /F1 14.17 Tf"),
            "the text inside the group is written, so the group is flattened in document order"
        );
        assert!(
            text.contains("1.42 w"),
            "the rect of the group keeps its scaled stroke"
        );
        // Cutting maps and reports declare A4 and stay at 1:1.
        assert_eq!(sheet_scale(svg), 0.5);
        assert_eq!(
            sheet_scale("<svg width=\"297mm\" viewBox=\"0 0 297 210\"></svg>"),
            1.0
        );
        assert_eq!(
            sheet_scale("<svg viewBox=\"0 0 297 210\"></svg>"),
            1.0,
            "an undeclared size prints at 1"
        );
    }
}
