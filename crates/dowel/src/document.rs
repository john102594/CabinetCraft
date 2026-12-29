//! The printable document of a model, in the order of the shop set: cover, views, front elevation,
//! side section with the gola detail, illustrated despiece, cut list and the cutting maps.
//! Every sheet is an SVG page; pdf::from_svg_pages lays each one out at the size its root declares.

use std::path::{Path, PathBuf};

use crate::job::{self, Job};
use crate::nest::Params;
use crate::panel::{Panel, Side};
use crate::units::cm;

/// Which optional sheets the document holds. The cutting maps are always printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pages {
    pub cover: bool,
    pub renders: bool,
    pub sheets: bool,
}

impl Default for Pages {
    fn default() -> Self {
        Pages {
            cover: true,
            renders: true,
            sheets: true,
        }
    }
}

impl Pages {
    /// Parses a comma separated list: portada, renders, planos. An empty list keeps everything.
    pub fn parse(list: &str) -> Result<Pages, String> {
        let mut pages = Pages {
            cover: false,
            renders: false,
            sheets: false,
        };
        for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            match name {
                "portada" | "cover" => pages.cover = true,
                "renders" | "vistas" => pages.renders = true,
                "planos" | "despiece" | "lista" | "sheets" => pages.sheets = true,
                "corte" | "cut" => {}
                other => {
                    return Err(format!(
                        "unknown sheet “{other}”: portada, renders, planos (corte is always printed)"
                    ));
                }
            }
        }
        Ok(pages)
    }
}

/// What the document takes from the caller.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Printed on the cover and in every title block.
    pub client: String,
    pub pages: Pages,
    /// Closed and open pictures for the views sheet, in that order.
    pub renders: Vec<PathBuf>,
}

/// A sheet being drawn: the title block needs to know where it sits in the set.
struct Sheet<'a> {
    job: &'a Job,
    title: &'a str,
    scale: &'a str,
    number: usize,
    total: usize,
    svg: String,
}

impl<'a> Sheet<'a> {
    fn new(job: &'a Job, title: &'a str, scale: &'a str, number: usize, total: usize) -> Self {
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="297mm" height="210mm" viewBox="0 0 297 210">"#,
        );
        svg.push_str(r##"<rect x="0" y="0" width="297" height="210" fill="#ffffff"/>"##);
        svg.push_str(r##"<rect x="8" y="8" width="281" height="194" fill="none" stroke="#000000" stroke-width="0.5"/>"##);
        svg.push_str(&text(12.0, 20.0, 4.4, title, true, 0));
        Sheet {
            job,
            title,
            scale,
            number,
            total,
            svg,
        }
    }
    fn push(&mut self, body: &str) {
        self.svg.push_str(body);
    }
}

impl Drop for Sheet<'_> {
    fn drop(&mut self) {
        let _ = &self.svg;
    }
}

/// The title block: project, sheet, scale, number and material.
fn title_block(job: &Job, title: &str, scale: &str, number: usize, total: usize) -> String {
    let mut s = String::new();
    let (x, y, w, h) = (180.0f32, 168.0, 109.0, 34.0);
    s.push_str(&format!(r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="none" stroke="#000000" stroke-width="0.4"/>"##));
    s.push_str(&format!(
        r##"<line x1="{x}" y1="{}" x2="{}" y2="{}" stroke="#000000" stroke-width="0.3"/>"##,
        y + 12.0,
        x + w,
        y + 12.0
    ));
    s.push_str(&format!(
        r##"<line x1="{x}" y1="{}" x2="{}" y2="{}" stroke="#000000" stroke-width="0.3"/>"##,
        y + 23.0,
        x + w,
        y + 23.0
    ));
    s.push_str(&format!(
        r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#000000" stroke-width="0.3"/>"##,
        x + 62.0,
        y + 23.0,
        x + 62.0,
        y + h
    ));
    s.push_str(&text(x + 2.0, y + 5.0, 3.0, &job.name, true, 0));
    s.push_str(&text(x + 2.0, y + 10.0, 2.5, title, false, 60));
    s.push_str(&text(
        x + 2.0,
        y + 16.5,
        2.4,
        &format!("Escala {scale}"),
        false,
        0,
    ));
    s.push_str(&text(x + 2.0, y + 21.0, 2.4, "Material", false, 60));
    s.push_str(&text(
        x + 2.0,
        y + 26.5,
        2.4,
        &format!("Hoja {number} de {total}"),
        false,
        0,
    ));
    s.push_str(&text(x + 65.0, y + 26.5, 2.4, "CabinetCraft", false, 60));
    let material = job
        .panels
        .first()
        .map(|p| crate::panel::material_name(&p.material).to_string())
        .unwrap_or_default();
    s.push_str(&text(x + 2.0, y + 31.0, 2.4, &material, false, 0));
    s
}

/// Closes a sheet: the title block and the SVG end.
fn finish(mut sheet: Sheet, body: &str) -> String {
    sheet.push(body);
    sheet.push(&title_block(
        sheet.job,
        sheet.title,
        sheet.scale,
        sheet.number,
        sheet.total,
    ));
    sheet.push("</svg>");
    std::mem::take(&mut sheet.svg)
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Base64 of an image file, for the data URI of an SVG image.
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn text(x: f32, y: f32, size: f32, body: &str, bold: bool, gray: u8) -> String {
    format!(
        r##"<text x="{x:.1}" y="{y:.1}" font-size="{size:.1}" fill="#{gray:02x}{gray:02x}{gray:02x}"{}>{}</text>"##,
        if bold { r#" font-weight="bold""# } else { "" },
        xml(body)
    )
}

/// A plain number for scales and counts, without a unit change: 8, 1,5.
fn num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    let r = if r == 0.0 { 0.0 } else { r };
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r:.1}").replace('.', ",")
    }
}

/// World box of a panel: the contour box turned by its frame and given its thickness.
fn bounds(p: &Panel) -> ([f64; 3], [f64; 3]) {
    let Some(frame) = &p.frame else {
        return ([0.0, 0.0, 0.0], [p.size.0, p.size.1, p.thickness]);
    };
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for u in [0.0, p.size.0] {
        for v in [0.0, p.size.1] {
            for w in [0.0, p.thickness] {
                let q = frame.apply([u, v, w]);
                for k in 0..3 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
    }
    (lo, hi)
}

/// Sorted distinct edge values of the panels that pass the filter.
fn edges(job: &Job, keep: impl Fn(&Panel, [f64; 3], [f64; 3]) -> bool, axis: usize) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for p in &job.panels {
        let (lo, hi) = bounds(p);
        if !keep(p, lo, hi) {
            continue;
        }
        for v in [lo[axis], hi[axis]] {
            if !out.iter().any(|e| (e - v).abs() < 0.25) {
                out.push(v);
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

fn name_has(p: &Panel, needle: &str) -> bool {
    p.name.to_lowercase().contains(needle)
}

/// Whether the name holds any of the words (Spanish or English part names).
fn named(p: &Panel, keys: &[&str]) -> bool {
    keys.iter().any(|k| name_has(p, k))
}

/// A part of a drawer: its box, its bottom, its front or its runners. Their names carry the same
/// words as the carcass boards ("side", "bottom"), so the chains must leave them out.
fn is_drawer(p: &Panel) -> bool {
    named(p, &["cajón", "cajon", "drawer", "caja"])
}

/// The largest standard scale (1:8 and down) at which a `w` × `h` view fits the drawing area.
fn sheet_scale(w: f64, h: f64, area_w: f64, area_h: f64) -> (&'static str, f64) {
    const SCALES: [(&str, f64); 10] = [
        ("1:8", 8.0),
        ("1:10", 10.0),
        ("1:12", 12.0),
        ("1:16", 16.0),
        ("1:20", 20.0),
        ("1:25", 25.0),
        ("1:30", 30.0),
        ("1:40", 40.0),
        ("1:50", 50.0),
        ("1:100", 100.0),
    ];
    for (label, divisor) in SCALES {
        if w / divisor <= area_w && h / divisor <= area_h {
            return (label, 1.0 / divisor);
        }
    }
    ("1:100", 1.0 / 100.0)
}

/// The front elevation: every board seen from the front, the widths and the heights chained.
fn front_sheet(job: &Job, number: usize, total: usize) -> String {
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &job.panels {
        let (lo, hi) = bounds(p);
        x0 = x0.min(lo[0]);
        x1 = x1.max(hi[0]);
        y0 = y0.min(lo[1]);
        y1 = y1.max(hi[1]);
    }
    if x0 == f64::MAX {
        x0 = 0.0;
        x1 = 0.0;
        y0 = 0.0;
        y1 = 0.0;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let (left, bottom, top_limit) = (38.0, 142.0, 30.0);
    let (label, scale) = sheet_scale(w, h, 232.0, bottom - top_limit);
    let sheet = Sheet::new(job, "Plano de armado - Frente", label, number, total);
    let sx = |x: f64| left + (x - x0) * scale;
    let sy = |y: f64| bottom - (y - y0) * scale;
    let mut body = String::new();
    for p in &job.panels {
        let (lo, hi) = bounds(p);
        if hi[2] - lo[2] < 0.5 && hi[1] - lo[1] < 0.5 {
            continue;
        }
        let (x, y) = (sx(lo[0]) as f32, sy(hi[1]) as f32);
        let (pw, ph) = ((hi[0] - lo[0]) * scale, (hi[1] - lo[1]) * scale);
        if pw < 0.2 || ph < 0.2 {
            continue;
        }
        body.push_str(&format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{pw:.2}" height="{ph:.2}" fill="none" stroke="#000000" stroke-width="0.22"/>"##));
    }
    // Bottom chain: the vertical boards (the sides and the partition).
    // Only the carcass sides and partitions: the sides of the drawer boxes carry "side" in their
    // name too, and their edges are not part of the elevation.
    let xs = edges(
        job,
        |p, _, _| {
            !is_drawer(p)
                && named(
                    p,
                    &[
                        "lateral",
                        "side",
                        "costado",
                        "división",
                        "division",
                        "partition",
                    ],
                )
        },
        0,
    );
    let y_chain = bottom + 10.0;
    for pair in xs.windows(2) {
        let (a, b) = (sx(pair[0]) as f32, sx(pair[1]) as f32);
        body.push_str(&dim_h(a, b, y_chain as f32, &cm(pair[1] - pair[0]), None));
    }
    body.push_str(&dim_h(
        sx(x0) as f32,
        sx(x1) as f32,
        (bottom + 18.0) as f32,
        &cm(w),
        None,
    ));
    // Left chain: the horizontal boards, the gola included.
    // The boards across the width: the bottom, the top, the shelves and the gola floor. The bottoms
    // and walls of the drawer boxes are narrow and must not add points to the chain.
    let ys = edges(
        job,
        |p, _, _| {
            !is_drawer(p)
                && named(
                    p,
                    &["piso", "bottom", "techo", "top", "gola", "estante", "shelf"],
                )
        },
        1,
    );
    for pair in ys.windows(2) {
        let (a, b) = (sy(pair[1]) as f32, sy(pair[0]) as f32);
        body.push_str(&dim_v(26.0, a, b, &cm(pair[1] - pair[0])));
    }
    // Right chain: the fronts, the reveal and the gola gap.
    let fronts = edges(
        job,
        |p, _, _| {
            p.name.to_lowercase().starts_with("frente")
                || p.name.to_lowercase().starts_with("front")
        },
        1,
    );
    let mut shown = fronts.clone();
    if !shown.is_empty() {
        shown.push(y0);
        shown.push(y1);
        shown.sort_by(f64::total_cmp);
        shown.dedup_by(|a, b| (*a - *b).abs() < 0.25);
        let right_chain = (sx(x1) + 10.0) as f32;
        for pair in shown.windows(2) {
            let (a, b) = (sy(pair[1]) as f32, sy(pair[0]) as f32);
            body.push_str(&dim_v(right_chain, a, b, &cm(pair[1] - pair[0])));
        }
    }
    body.push_str(&dim_v(14.0, sy(y1) as f32, sy(y0) as f32, &cm(h)));
    body.push_str(&text(
        14.0,
        196.0,
        2.4,
        "Cotas en cm. Línea de trazos: piezas ocultas detrás de los frentes.",
        false,
        110,
    ));
    finish(sheet, &body)
}

/// A horizontal dimension: the line, its ticks and the value above it.
fn dim_h(x1: f32, x2: f32, y: f32, label: &str, from: Option<f32>) -> String {
    let mut s = String::new();
    if let Some(from) = from {
        s.push_str(&format!(r##"<line x1="{x1:.1}" y1="{from:.1}" x2="{x1:.1}" y2="{:.1}" stroke="#999999" stroke-width="0.18"/>"##, y - 1.2));
        s.push_str(&format!(r##"<line x1="{x2:.1}" y1="{from:.1}" x2="{x2:.1}" y2="{:.1}" stroke="#999999" stroke-width="0.18"/>"##, y - 1.2));
    }
    s.push_str(&format!(r##"<line x1="{x1:.1}" y1="{y:.1}" x2="{x2:.1}" y2="{y:.1}" stroke="#000000" stroke-width="0.22"/>"##));
    for x in [x1, x2] {
        s.push_str(&format!(r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.22"/>"##, x - 0.5, y - 0.5, x + 0.5, y + 0.5));
    }
    let ly = if (x2 - x1).abs() < 9.0 {
        y - 4.2
    } else {
        y - 1.0
    };
    s.push_str(&text(
        (x1 + x2) / 2.0 - label.len() as f32 * 0.6,
        ly,
        2.4,
        label,
        false,
        0,
    ));
    s
}

/// A vertical dimension between two sheet heights.
fn dim_v(x: f32, y1: f32, y2: f32, label: &str) -> String {
    let mut s = format!(
        r##"<line x1="{x:.1}" y1="{y1:.1}" x2="{x:.1}" y2="{y2:.1}" stroke="#000000" stroke-width="0.22"/>"##
    );
    for y in [y1, y2] {
        s.push_str(&format!(r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.22"/>"##, x - 0.5, y - 0.5, x + 0.5, y + 0.5));
    }
    let (lx, ly) = if (y1 - y2).abs() < 9.0 {
        (x - 4.2, (y1 + y2) / 2.0 + 1.6)
    } else {
        (x - 1.0, (y1 + y2) / 2.0 + 1.6)
    };
    s.push_str(&format!(
        r##"<text x="{lx:.1}" y="{ly:.1}" font-size="2.4" fill="#000000" transform="rotate(-90 {lx:.1} {ly:.1})" text-anchor="middle">{}</text>"##,
        xml(label)
    ));
    s
}

/// The side section through the drawer zone: depth and heights chained, the gola detailed at 1:2.
fn section_sheet(job: &Job, number: usize, total: usize) -> String {
    let (mut z0, mut z1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &job.panels {
        let (lo, hi) = bounds(p);
        z0 = z0.min(lo[2]);
        z1 = z1.max(hi[2]);
        y0 = y0.min(lo[1]);
        y1 = y1.max(hi[1]);
    }
    if z0 == f64::MAX {
        z0 = 0.0;
        z1 = 0.0;
        y0 = 0.0;
        y1 = 0.0;
    }
    let has_gola = job.panels.iter().any(|p| name_has(p, "gola"));
    let (left, bottom, top_limit) = (38.0, 142.0, 30.0);
    let right_limit = if has_gola { 184.0 } else { 270.0 };
    let (w, h) = (z1 - z0, y1 - y0);
    let (label, scale) = sheet_scale(w, h, right_limit - left, bottom - top_limit);
    let sx = |z: f64| left + (z - z0) * scale;
    let sy = |y: f64| bottom - (y - y0) * scale;
    let mut body = String::new();
    let mut order: Vec<&Panel> = job.panels.iter().collect();
    order.sort_by(|a, b| bounds(a).0[2].total_cmp(&bounds(b).0[2]));
    for p in order {
        let (lo, hi) = bounds(p);
        let (x, y) = (sx(lo[2]) as f32, sy(hi[1]) as f32);
        let (pw, ph) = ((hi[2] - lo[2]) * scale, (hi[1] - lo[1]) * scale);
        if pw < 0.15 || ph < 0.15 {
            continue;
        }
        body.push_str(&format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{pw:.2}" height="{ph:.2}" fill="none" stroke="#000000" stroke-width="0.22"/>"##));
    }
    // Bottom chain: the depth, from the back to the fronts.
    let zs = edges(
        job,
        |p, _, _| {
            let n = p.name.to_lowercase();
            named(
                p,
                &[
                    "lateral",
                    "side",
                    "división",
                    "division",
                    "partition",
                    "fondo",
                    "bottom",
                ],
            ) || n.starts_with("frente")
                || n.starts_with("front")
        },
        2,
    );
    let y_chain = bottom + 10.0;
    for pair in zs.windows(2) {
        let (a, b) = (sx(pair[0]) as f32, sx(pair[1]) as f32);
        body.push_str(&dim_h(a, b, y_chain as f32, &cm(pair[1] - pair[0]), None));
    }
    body.push_str(&dim_h(
        sx(z0) as f32,
        sx(z1) as f32,
        (bottom + 18.0) as f32,
        &cm(w),
        None,
    ));
    // Left chain: the horizontal boards and the gola; right chain: the fronts.
    // The boards across the width: the bottom, the top, the shelves and the gola floor. The bottoms
    // and walls of the drawer boxes are narrow and must not add points to the chain.
    let ys = edges(
        job,
        |p, _, _| {
            !is_drawer(p)
                && named(
                    p,
                    &["piso", "bottom", "techo", "top", "gola", "estante", "shelf"],
                )
        },
        1,
    );
    for pair in ys.windows(2) {
        let (a, b) = (sy(pair[1]) as f32, sy(pair[0]) as f32);
        body.push_str(&dim_v(26.0, a, b, &cm(pair[1] - pair[0])));
    }
    let fronts = edges(
        job,
        |p, _, _| {
            p.name.to_lowercase().starts_with("frente")
                || p.name.to_lowercase().starts_with("front")
        },
        1,
    );
    let mut shown = fronts.clone();
    if !shown.is_empty() {
        shown.push(y0);
        shown.push(y1);
        shown.sort_by(f64::total_cmp);
        shown.dedup_by(|a, b| (*a - *b).abs() < 0.25);
        let right_chain = (sx(z1) + 10.0) as f32;
        for pair in shown.windows(2) {
            let (a, b) = (sy(pair[1]) as f32, sy(pair[0]) as f32);
            body.push_str(&dim_v(right_chain, a, b, &cm(pair[1] - pair[0])));
        }
    }
    body.push_str(&dim_v(14.0, sy(y1) as f32, sy(y0) as f32, &cm(h)));
    body.push_str(&text(
        14.0,
        188.0,
        2.4,
        "Corte por el sector de cajones; se omite el lateral derecho. Cotas en cm.",
        false,
        110,
    ));
    // The gola detail: one local gola cluster (its strips and nearby boards), at 1:2.
    if let Some(anchor) = job.panels.iter().find(|p| name_has(p, "gola")) {
        let (alo, ahi) = bounds(anchor);
        let cluster: Vec<&Panel> = job
            .panels
            .iter()
            .filter(|p| name_has(p, "gola"))
            .filter(|p| {
                let (a, b) = bounds(p);
                a[2] <= ahi[2] + 150.0
                    && b[2] >= alo[2] - 150.0
                    && a[1] <= ahi[1] + 150.0
                    && b[1] >= alo[1] - 150.0
            })
            .collect();
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in &cluster {
            let (a, b) = bounds(p);
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
        }
        let (win_z, win_y) = ((lo[2] - 35.0, hi[2] + 25.0), (lo[1] - 18.0, hi[1] + 18.0));
        let d = 1.0 / 2.0;
        let (dx, dy) = (204.0, 146.0);
        let dx_s = |z: f64| dx + (z - win_z.0) * d;
        let dy_s = |y: f64| dy - (y - win_y.0) * d;
        let (ww, wh) = ((win_z.1 - win_z.0) * d, (win_y.1 - win_y.0) * d);
        body.push_str(&format!(r##"<rect x="{dx}" y="{:.1}" width="{ww:.1}" height="{wh:.1}" fill="none" stroke="#000000" stroke-width="0.3"/>"##, dy - wh));
        for p in &job.panels {
            let (a, b) = bounds(p);
            if b[2] < win_z.0 || a[2] > win_z.1 || b[1] < win_y.0 || a[1] > win_y.1 {
                continue;
            }
            let (z0, z1) = (a[2].max(win_z.0), b[2].min(win_z.1));
            let (y0, y1) = (a[1].max(win_y.0), b[1].min(win_y.1));
            let (x, y) = (dx_s(z0) as f32, dy_s(y1) as f32);
            let (pw, ph) = ((z1 - z0) * d, (y1 - y0) * d);
            let fill = if name_has(p, "gola") { 0.9 } else { 0.97 };
            body.push_str(&format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{pw:.2}" height="{ph:.2}" fill="#{0:02x}{0:02x}{0:02x}" stroke="#000000" stroke-width="0.22"/>"##, (fill * 255.0) as u8));
        }
        body.push_str(&text(
            dx as f32,
            (dy + 4.0) as f32,
            2.6,
            "Detalle gola 1:2",
            false,
            0,
        ));
        // The gola's own sizes: thicknesses and the depth of the strips.
        let mut strip = cluster.clone();
        strip.sort_by(|a, b| bounds(a).0[1].total_cmp(&bounds(b).0[1]));
        if let Some(first) = strip.first() {
            let (a, b) = bounds(first);
            body.push_str(&dim_h(
                dx_s(a[2]) as f32,
                dx_s(b[2]) as f32,
                (dy + 10.0) as f32,
                &cm(b[2] - a[2]),
                None,
            ));
            body.push_str(&dim_v(
                (dx - 6.0) as f32,
                dy_s(b[1]) as f32,
                dy_s(a[1]) as f32,
                &cm(b[1] - a[1]),
            ));
        }
        if let Some(last) = strip.last() {
            let (a, b) = bounds(last);
            body.push_str(&dim_h(
                dx_s(a[2]) as f32,
                dx_s(b[2]) as f32,
                (dy + 16.0) as f32,
                &cm(b[2] - a[2]),
                None,
            ));
            body.push_str(&dim_v(
                (dx + ww + 8.0) as f32,
                dy_s(b[1]) as f32,
                dy_s(a[1]) as f32,
                &cm(b[1] - a[1]),
            ));
        }
    }
    finish(
        Sheet::new(job, "Plano de armado - Corte lateral", label, number, total),
        &body,
    )
}

/// Groups of the despiece and the cut list, by the name of the panel.
const GROUPS: [&str; 4] = [
    "CUERPO",
    "FRENTES Y GOLA",
    "CAJON INFERIOR",
    "CAJON SUPERIOR",
];

fn group_of(name: &str) -> usize {
    let n = name.to_lowercase();
    if n.starts_with("frente") || n.starts_with("gola") {
        1
    } else if n.contains("cajón sup") || n.contains("cajon sup") {
        3
    } else if n.contains("cajón inf") || n.contains("cajon inf") {
        2
    } else {
        0
    }
}

fn is_priority(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("lateral") || n.contains("side") || n.contains("costado") || n.contains(" lat.")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DespieceEntry {
    /// Group heading and its top coordinate on the sheet.
    Group(usize, f64),
    /// Panel index, left coordinate and top coordinate.
    Item(usize, f64, f64),
}

/// Number of every panel in the cut list: panels grouped into one cut row (same size, material,
/// edge banding and observation) share the same item number, in the order of the cut list.
fn item_numbers(lines: &[CutLine], panel_count: usize) -> Vec<usize> {
    let mut numbers = vec![0usize; panel_count];
    for (_, row) in lines {
        if let Some(row) = row {
            for &i in &row.members {
                if let Some(slot) = numbers.get_mut(i) {
                    *slot = row.number;
                }
            }
        }
    }
    numbers
}

/// Flows the boards of all groups across one or more sheets at `scale`.
fn despiece_layout(job: &Job, scale: f64, numbers: &[usize]) -> Vec<Vec<DespieceEntry>> {
    const LEFT: f64 = 14.0;
    const TOP: f64 = 34.0;
    const BOTTOM: f64 = 192.0;
    let mut pages: Vec<Vec<DespieceEntry>> = vec![Vec::new()];
    let mut top = TOP;
    for g in 0..4 {
        let idx: Vec<usize> = (0..job.panels.len())
            .filter(|&i| group_of(&job.panels[i].name) == g)
            .collect();
        if idx.is_empty() {
            continue;
        }
        if top + 11.0 > BOTTOM && !pages.last().is_some_and(Vec::is_empty) {
            pages.push(Vec::new());
            top = TOP;
        }
        pages
            .last_mut()
            .expect("a current page")
            .push(DespieceEntry::Group(g, top));
        top += 5.0;
        let mut x = LEFT;
        let mut row = 0.0f64;
        for &i in &idx {
            let p = &job.panels[i];
            let (w, h) = (p.size.0 * scale, p.size.1 * scale);
            let number = numbers.get(i).copied().unwrap_or(0);
            let label = format!(
                "{}  {}  {} x {}",
                number,
                crate::i18n::t(&p.name),
                cm(p.size.0),
                cm(p.size.1)
            );
            let need = (label.chars().count() as f64 * 1.15 + 2.0).max(w);
            let limit = if top + row.max(h + 3.5) > 148.0 {
                100.0
            } else {
                283.0
            };
            if x > LEFT && x + need > limit {
                top += row + 5.0;
                x = LEFT;
                row = 0.0;
            }
            if top + h + 4.5 > BOTTOM {
                pages.push(vec![DespieceEntry::Group(g, TOP)]);
                top = TOP + 5.0;
                x = LEFT;
                row = 0.0;
            }
            pages
                .last_mut()
                .expect("a current page")
                .push(DespieceEntry::Item(i, x, top));
            x += need + 6.0;
            row = row.max(h + 3.5);
        }
        top += row + 5.0;
    }
    if pages.len() > 1 && pages.last().is_some_and(Vec::is_empty) {
        pages.pop();
    }
    pages
}

/// Picks the largest standard despiece scale that fits one sheet; if even 1:30 needs more room,
/// keeps 1:30 and returns the automatic continuation sheets.
fn despiece_pages(job: &Job, numbers: &[usize]) -> (f64, Vec<Vec<DespieceEntry>>) {
    let scales = [
        1.0 / 15.0,
        1.0 / 18.0,
        1.0 / 20.0,
        1.0 / 25.0,
        1.0 / 30.0,
        1.0 / 40.0,
        1.0 / 50.0,
    ];
    let mut two_sheets: Option<(f64, Vec<Vec<DespieceEntry>>)> = None;
    let mut last = None;
    for scale in scales {
        let pages = despiece_layout(job, scale, numbers);
        if pages.len() <= 1 {
            return (scale, pages);
        }
        if two_sheets.is_none() && pages.len() <= 2 {
            two_sheets = Some((scale, pages.clone()));
        }
        last = Some((scale, pages));
    }
    two_sheets
        .or(last)
        .unwrap_or_else(|| (1.0 / 50.0, despiece_layout(job, 1.0 / 50.0, numbers)))
}

/// One sheet of the illustrated despiece; the same board group shares its cut-list item number.
fn despiece_page(
    job: &Job,
    entries: &[DespieceEntry],
    scale: f64,
    numbers: &[usize],
    number: usize,
    total: usize,
) -> String {
    let mut body = String::new();
    body.push_str(&text(
        14.0,
        28.0,
        2.6,
        &format!("Escala 1:{}", num(1.0 / scale)),
        false,
        120,
    ));
    for entry in entries {
        match *entry {
            DespieceEntry::Group(g, top) => {
                body.push_str(&text(14.0, (top + 3.0) as f32, 3.0, GROUPS[g], false, 90));
                body.push_str(&format!(
                    r##"<line x1="14" y1="{:.1}" x2="54" y2="{:.1}" stroke="#999999" stroke-width="0.2"/>"##,
                    top + 4.6,
                    top + 4.6
                ));
            }
            DespieceEntry::Item(i, x, y) => {
                let p = &job.panels[i];
                let (w, h) = (p.size.0 * scale, p.size.1 * scale);
                let item_no = numbers.get(i).copied().unwrap_or(0).to_string();
                let mut points = String::new();
                for seg in &p.segs {
                    for q in crate::contour::tessellate(seg, 0.5) {
                        points.push_str(&format!(
                            "{:.2},{:.2} ",
                            x + q[0] * scale,
                            y + h - q[1] * scale
                        ));
                    }
                }
                // A polyline does not stroke its closing segment: repeat the first point so the whole
                // contour is drawn, white boards included.
                let first = points.split(' ').next().unwrap_or("").to_string();
                if !first.is_empty() {
                    points.push_str(&first);
                }
                body.push_str(&format!(
                    r##"<polyline points="{}" fill="#f6f6f6" stroke="#000000" stroke-width="{}"/>"##,
                    points.trim(),
                    if is_priority(&p.name) { 0.45 } else { 0.25 }
                ));
                for groove in &p.grooves {
                    let width = (groove.across[1] - groove.across[0]).abs();
                    let (a, b) = (groove.path[0], groove.path[1]);
                    if a[1].abs() < 0.5 && b[1].abs() < 0.5 {
                        let yy = y + h - width * scale;
                        body.push_str(&format!(
                            r##"<line x1="{:.2}" y1="{yy:.2}" x2="{:.2}" y2="{yy:.2}" stroke="#555555" stroke-width="0.2" stroke-dasharray="0.8 0.6"/>"##,
                            x + a[0].min(b[0]) * scale,
                            x + a[0].max(b[0]) * scale
                        ));
                    }
                }
                if h >= 9.0 && w >= 9.0 {
                    body.push_str(&format!(r##"<circle cx="{:.2}" cy="{:.2}" r="2.7" fill="#ffffff" stroke="#000000" stroke-width="0.2"/>"##, x + 4.6, y + 4.8));
                    body.push_str(&text(
                        (x + 4.6) as f32,
                        (y + 5.7) as f32,
                        2.6,
                        &item_no,
                        false,
                        0,
                    ));
                } else {
                    body.push_str(&text(
                        (x + 1.5) as f32,
                        (y + 3.2) as f32,
                        2.4,
                        &item_no,
                        false,
                        0,
                    ));
                }
                if is_priority(&p.name) {
                    body.push_str(&format!(
                        r##"<rect x="{:.2}" y="{:.2}" width="3.6" height="3.6" fill="#000000"/>"##,
                        x + w - 4.4,
                        y + 0.7
                    ));
                    body.push_str(&text(
                        (x + w - 3.5) as f32,
                        (y + 3.3) as f32,
                        2.3,
                        "P",
                        false,
                        255,
                    ));
                }
                let label = format!("{}  {}", item_no, crate::i18n::t(&p.name));
                body.push_str(&text(x as f32, (y + h + 3.2) as f32, 2.4, &label, false, 0));
                let after = (label.chars().count() as f64 * 1.25) + 1.5;
                body.push_str(&text(
                    (x + after) as f32,
                    (y + h + 3.2) as f32,
                    2.4,
                    &format!("{} × {}", cm(p.size.0), cm(p.size.1)),
                    false,
                    128,
                ));
            }
        }
    }
    finish(
        Sheet::new(
            job,
            "Despiece ilustrado",
            &format!("1:{}", num(1.0 / scale)),
            number,
            total,
        ),
        &body,
    )
}

/// Edge banding of a panel in words: 4 lados, 1 largo, 1 ancho...
fn edges_text(p: &Panel) -> &'static str {
    let count = |side: [Side; 2]| p.edges.iter().filter(|e| side.contains(&p.side(e))).count();
    match (count([Side::L1, Side::L2]), count([Side::W1, Side::W2])) {
        (2, 2) => "4 lados",
        (2, 1) => "2 largos + 1 ancho",
        (2, 0) => "2 largos",
        (0, 2) => "2 anchos",
        (1, 1) => "1 largo + 1 ancho",
        (1, 0) => "1 largo",
        (0, 1) => "1 ancho",
        _ => "sin canto",
    }
}

/// One row of the cut list: identical panels grouped by size, material, edge banding and observation.
#[derive(Clone, Debug, PartialEq)]
struct CutRow {
    /// First panel of the group: its size, material, edge banding and observation describe the row.
    panel: usize,
    /// How many panels share the row.
    qty: usize,
    /// Distinct piece names in the group, in order of appearance.
    names: Vec<String>,
    /// Every panel index in the group; all share this row's item number in the drawing.
    members: Vec<usize>,
    /// Sequential item number shown in the cut list and on every matching board in the despiece.
    number: usize,
}

/// A line of the cut list: a group header (`None`) or a grouped row.
type CutLine = (usize, Option<CutRow>);

/// First and last row of a cut list page: the title block fills the bottom-right corner, so the rows
/// stop above it.
const CUT_TOP: f32 = 44.0;
const CUT_BOTTOM: f32 = 146.0;
const CUT_ROW: f32 = 4.6;
const CUT_GROUP: f32 = 7.0;

/// Height of a cut list line, mm.
fn cut_line_height(line: &CutLine) -> f32 {
    if line.1.is_none() { CUT_GROUP } else { CUT_ROW }
}

/// The piece names of a grouped row, joined and shortened to fit the column.
fn cut_row_name(row: &CutRow) -> String {
    let mut text = row
        .names
        .iter()
        .map(crate::i18n::t)
        .collect::<Vec<_>>()
        .join(" / ");
    if text.chars().count() > 48 {
        text = text.chars().take(47).collect::<String>() + "…";
    }
    text
}

/// Rows of the cut list in order: a group header before each group, then its size groups sorted by
/// material and size (largest first). Equal dimensions, material, edge banding and observation share
/// one row with their quantity.
fn cut_list_lines(job: &Job) -> Vec<CutLine> {
    let mut lines = Vec::new();
    let mut next_number = 1usize;
    for (g, _) in GROUPS.iter().enumerate() {
        let mut rows: Vec<CutRow> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for i in (0..job.panels.len()).filter(|&i| group_of(&job.panels[i].name) == g) {
            let p = &job.panels[i];
            let (l, w) = p.cut_size();
            let key = format!(
                "{}|{:.6}|{:.6}|{:.6}|{}|{}|{}",
                crate::panel::material_name(&p.material),
                l,
                w,
                p.thickness,
                edges_text(p),
                p.designation,
                p.grain()
            );
            if let Some(pos) = keys.iter().position(|k| k == &key) {
                rows[pos].qty += 1;
                rows[pos].members.push(i);
                if !rows[pos].names.contains(&p.name) {
                    rows[pos].names.push(p.name.clone());
                }
            } else {
                keys.push(key);
                rows.push(CutRow {
                    panel: i,
                    qty: 1,
                    names: vec![p.name.clone()],
                    members: vec![i],
                    number: 0,
                });
            }
        }
        if rows.is_empty() {
            continue;
        }
        rows.sort_by(|a, b| {
            let pa = &job.panels[a.panel];
            let pb = &job.panels[b.panel];
            let (la, wa) = pa.cut_size();
            let (lb, wb) = pb.cut_size();
            crate::panel::material_name(&pa.material)
                .cmp(crate::panel::material_name(&pb.material))
                .then(lb.total_cmp(&la))
                .then(wb.total_cmp(&wa))
                .then(pb.thickness.total_cmp(&pa.thickness))
                .then_with(|| cut_row_name(a).cmp(&cut_row_name(b)))
        });
        for row in &mut rows {
            row.number = next_number;
            next_number += 1;
        }
        lines.push((g, None));
        lines.extend(rows.into_iter().map(|row| (g, Some(row))));
    }
    lines
}

/// Splits the rows into pages that end above the title block; a group that runs over a page break
/// repeats its header on the next page.
fn cut_list_pages(lines: &[CutLine]) -> Vec<Vec<CutLine>> {
    let mut pages: Vec<Vec<CutLine>> = Vec::new();
    let mut page: Vec<CutLine> = Vec::new();
    let mut y = CUT_TOP;
    for line in lines {
        if !page.is_empty() && y + cut_line_height(line) > CUT_BOTTOM {
            pages.push(page);
            page = Vec::new();
            y = CUT_TOP;
            if let (g, Some(_)) = line {
                page.push((*g, None));
                y += CUT_GROUP;
            }
        }
        page.push(line.clone());
        y += cut_line_height(line);
    }
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}

/// The cut list: boards grouped by equal dimensions with their quantity, final size, edge banding
/// and observation, in the sections of the illustrated despiece. It takes as many sheets as it needs.
fn cut_list_page(job: &Job, lines: &[CutLine], number: usize, total: usize, last: bool) -> String {
    let mut body = String::new();
    let cols = [14.0f32, 27.0, 42.0, 96.0, 117.0, 139.0, 161.0, 197.0, 239.0];
    let heads = [
        "Nº",
        "Cant.",
        "Pieza",
        "Largo (cm)",
        "Ancho (cm)",
        "Esp. (cm)",
        "Cantos",
        "Material",
        "Observación",
    ];
    for (i, h) in heads.iter().enumerate() {
        body.push_str(&text(cols[i] + 1.0, 36.0, 2.6, h, false, 110));
    }
    body.push_str(
        r##"<line x1="14" y1="38" x2="283" y2="38" stroke="#000000" stroke-width="0.3"/>"##,
    );
    let mut y = CUT_TOP;
    for (g, part) in lines {
        match part {
            None => {
                body.push_str(&format!(
                    r##"<rect x="14" y="{:.1}" width="269" height="5.2" fill="#dddddd"/>"##,
                    y - 3.6
                ));
                body.push_str(&text(16.0, y, 2.6, GROUPS[*g], false, 0));
                y += CUT_GROUP;
            }
            Some(row) => {
                let p = &job.panels[row.panel];
                let (l, w) = p.cut_size();
                let values = [
                    row.number.to_string(),
                    row.qty.to_string(),
                    cut_row_name(row),
                    cm(l),
                    cm(w),
                    cm(p.thickness),
                    edges_text(p).to_string(),
                    crate::panel::material_name(&p.material).to_string(),
                    p.designation.clone(),
                ];
                for (k, value) in values.iter().enumerate() {
                    body.push_str(&text(
                        cols[k] + 1.0,
                        y,
                        2.5,
                        value,
                        false,
                        if k == 7 { 90 } else { 0 },
                    ));
                }
                y += CUT_ROW;
            }
        }
    }
    if last {
        body.push_str(&format!(
            r##"<line x1="14" y1="{:.1}" x2="283" y2="{:.1}" stroke="#000000" stroke-width="0.3"/>"##,
            y - 2.4,
            y - 2.4
        ));
        body.push_str(&text(
            14.0,
            y + 2.0,
            2.6,
            &format!("Total: {} piezas", job.panels.len()),
            false,
            0,
        ));
    }
    finish(
        Sheet::new(job, "Lista de cortes", "-", number, total),
        &body,
    )
}

/// The cover: order name, client and the size of the job.
fn cover(job: &Job, client: &str) -> String {
    let mut materials: Vec<String> = Vec::new();
    for p in &job.panels {
        let name = crate::panel::material_name(&p.material).to_string();
        if !materials.contains(&name) {
            materials.push(name);
        }
    }
    let mut s = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="297mm" height="210mm" viewBox="0 0 297 210">"#,
    );
    s.push_str(r##"<rect x="0" y="0" width="297" height="210" fill="#ffffff"/>"##);
    s.push_str(r##"<rect x="8" y="8" width="281" height="194" fill="none" stroke="#000000" stroke-width="0.5"/>"##);
    s.push_str(&text(16.0, 44.0, 13.0, &job.name, true, 0));
    s.push_str(&text(
        16.0,
        56.0,
        5.0,
        &format!("Cliente: {client}"),
        false,
        0,
    ));
    s.push_str(r##"<line x1="16" y1="62" x2="281" y2="62" stroke="#000000" stroke-width="0.4"/>"##);
    s.push_str(&text(
        16.0,
        76.0,
        4.2,
        &format!("Piezas: {}", job.panels.len()),
        false,
        0,
    ));
    s.push_str(&text(
        16.0,
        84.0,
        4.2,
        &format!("Materiales: {}", materials.len()),
        false,
        0,
    ));
    let mut y = 94.0;
    for name in materials.iter().take(8) {
        s.push_str(&text(22.0, y, 3.6, name, false, 90));
        y += 6.0;
    }
    s.push_str(&text(
        16.0,
        192.0,
        2.6,
        "Documento generado por CabinetCraft",
        false,
        120,
    ));
    s.push_str("</svg>");
    s
}

/// The two pictures on one sheet: the model closed and with its fronts open.
fn views(job: &Job, closed: &Path, open: &Path, number: usize, total: usize) -> String {
    let mut body = String::new();
    for (i, (path, caption)) in [(closed, "Cerrado"), (open, "Frentes abiertos")]
        .iter()
        .enumerate()
    {
        let x = 14.0 + i as f32 * 140.0;
        let Ok(data) = std::fs::read(path) else {
            continue;
        };
        body.push_str(&format!(
            r##"<image x="{x:.1}" y="34" width="135" height="84" href="data:image/png;base64,{}"/>"##,
            base64(&data)
        ));
        body.push_str(&text(x, 124.0, 3.4, caption, false, 0));
    }
    finish(Sheet::new(job, "Vistas", "-", number, total), &body)
}

/// The whole document as PDF bytes, in the order of the shop set.
pub fn pdf(job: &Job, options: &Options) -> Result<Vec<u8>, String> {
    let cuts = job::cut(job, |material| {
        job.params(
            material,
            Params {
                sheet: job.sheet(material, (2800.0, 2070.0)),
                kerf: 5.0,
                trim: 10.0,
            },
        )
    });
    let cards = job::cards(job, &cuts);
    let cut_lines = cut_list_lines(job);
    let numbers = item_numbers(&cut_lines, job.panels.len());
    let cut_pages = if options.pages.sheets {
        cut_list_pages(&cut_lines)
    } else {
        Vec::new()
    };
    let (despiece_scale, despieces) = if options.pages.sheets {
        despiece_pages(job, &numbers)
    } else {
        (1.0 / 30.0, Vec::new())
    };
    let sheets = if options.pages.sheets {
        2 + despieces.len() + cut_pages.len()
    } else {
        0
    };
    let total = usize::from(options.pages.cover)
        + usize::from(options.pages.renders)
        + sheets
        + cards.len();
    let mut pages: Vec<String> = Vec::new();
    let mut number = 1;
    if options.pages.cover {
        pages.push(cover(job, &options.client));
        number += 1;
    }
    if options.pages.renders && options.renders.len() >= 2 {
        pages.push(views(
            job,
            &options.renders[0],
            &options.renders[1],
            number,
            total,
        ));
        number += 1;
    }
    if options.pages.sheets {
        pages.push(front_sheet(job, number, total));
        pages.push(section_sheet(job, number + 1, total));
        let mut sheet_number = number + 2;
        for entries in &despieces {
            pages.push(despiece_page(
                job,
                entries,
                despiece_scale,
                &numbers,
                sheet_number,
                total,
            ));
            sheet_number += 1;
        }
        let last = cut_pages.len();
        for (k, lines) in cut_pages.iter().enumerate() {
            pages.push(cut_list_page(
                job,
                lines,
                sheet_number + k,
                total,
                k + 1 == last,
            ));
        }
    }
    pages.extend(cards);
    crate::pdf::from_svg_pages(&pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_parse_keeps_the_cut_maps_out_of_the_list() {
        assert_eq!(
            Pages::parse("portada,renders").unwrap(),
            Pages {
                cover: true,
                renders: true,
                sheets: false
            }
        );
        assert_eq!(
            Pages::parse("corte").unwrap(),
            Pages {
                cover: false,
                renders: false,
                sheets: false
            }
        );
        assert!(Pages::parse("otra").is_err());
    }

    #[test]
    fn groups_follow_the_panel_names() {
        assert_eq!(group_of("Lateral izq."), 0);
        assert_eq!(group_of("Frente cajón inf."), 1);
        assert_eq!(group_of("Gola piso"), 1);
        assert_eq!(group_of("Cajón inf. fondo"), 2);
        assert_eq!(group_of("Cajón sup. tras. izq."), 3);
        assert!(is_priority("Cajón sup. lat. izq."));
        assert!(!is_priority("Piso"));
    }

    #[test]
    fn the_cut_list_breaks_above_the_title_block() {
        let lines: Vec<CutLine> = (0..60)
            .map(|i| {
                (
                    0,
                    Some(CutRow {
                        panel: i,
                        qty: 1,
                        names: vec!["Door".into()],
                        members: vec![i],
                        number: 0,
                    }),
                )
            })
            .collect();
        let pages = cut_list_pages(&lines);
        assert!(pages.len() >= 2, "sixty rows need more than one sheet");
        for page in &pages {
            let h: f32 = page.iter().map(cut_line_height).sum();
            assert!(
                CUT_TOP + h <= CUT_BOTTOM + 1e-6,
                "a page runs into the title block: {} rows",
                page.len()
            );
        }
        assert_eq!(
            pages[1][0],
            (0, None),
            "a group cut by the page break repeats its header"
        );
    }

    /// The cut list merges equal dimensions (same material, banding and observation) into one row
    /// with the quantity, and the printed sheet carries the Cant. column.
    #[test]
    fn cut_list_groups_equal_dimensions_with_quantity() {
        let mut s = crate::design::Session::new(crate::design::Project::new("Grouped"));
        let material = serde_json::json!({"name": "Board 16", "thickness": 16});
        s.execute("material.add", &material).unwrap();
        s.execute(
            "cabinet.add",
            &serde_json::json!({
                "width": 600, "height": 720, "depth": 500, "material": "Board 16",
                "plinth": 0, "doors": 2
            }),
        )
        .unwrap();
        let job = Job::from_project(s.project);
        let lines = cut_list_lines(&job);
        let rows: Vec<&CutRow> = lines.iter().filter_map(|(_, row)| row.as_ref()).collect();
        assert_eq!(
            rows.iter().map(|r| r.qty).sum::<usize>(),
            job.panels.len(),
            "every panel belongs to exactly one row"
        );
        let doors = rows
            .iter()
            .find(|r| {
                let p = &job.panels[r.panel];
                p.name == "Door"
                    && (p.size.0 - 297.0).abs() < 1e-6
                    && (p.size.1 - 716.0).abs() < 1e-6
            })
            .expect("a row for the two doors");
        assert_eq!(doors.qty, 2, "the two equal doors are one row");
        assert!(doors.number >= 1, "every cut row carries an item number");
        assert_eq!(doors.members.len(), 2, "both doors belong to the row");
        let numbers = item_numbers(&lines, job.panels.len());
        for &member in &doors.members {
            assert_eq!(
                numbers[member], doors.number,
                "grouped boards share the cut-list item number"
            );
        }
        let sheet = cut_list_page(&job, &lines, 1, 1, true);
        assert!(sheet.contains("Nº"), "the item number column header");
        assert!(sheet.contains("Cant."), "the quantity column header");
        assert!(sheet.contains(">2<"), "quantity value");
        assert!(
            sheet.contains(&format!(">{}</text>", doors.number)),
            "the cut list prints the item number"
        );
    }

    /// A large despiece automatically continues on more sheets instead of running off the page.
    #[test]
    fn despiece_splits_into_continuation_sheets_when_needed() {
        let mut s = crate::design::Session::new(crate::design::Project::new("Many"));
        s.execute(
            "material.add",
            &serde_json::json!({"name": "Board 16", "thickness": 16}),
        )
        .unwrap();
        s.execute(
            "cabinet.add",
            &serde_json::json!({
                "width": 600, "height": 720, "depth": 500, "material": "Board 16",
                "plinth": 0, "doors": 0
            }),
        )
        .unwrap();
        let mut job = Job::from_project(s.project);
        let base = job.panels.clone();
        job.panels = (0..90)
            .map(|i| {
                let mut panel = base[i % base.len()].clone();
                panel.pos = (i + 1).to_string();
                panel.name = format!("Shelf {}", i + 1);
                panel
            })
            .collect();
        let lines = cut_list_lines(&job);
        let numbers = item_numbers(&lines, job.panels.len());
        let (scale, pages) = despiece_pages(&job, &numbers);
        assert!(pages.len() >= 2, "the boards need continuation sheets");
        let items = pages
            .iter()
            .flatten()
            .filter(|entry| matches!(entry, DespieceEntry::Item(..)))
            .count();
        assert_eq!(items, job.panels.len(), "every board is drawn exactly once");
        let first = despiece_page(&job, &pages[0], scale, &numbers, 1, pages.len() + 1);
        assert!(first.contains("Despiece ilustrado"));
        assert!(first.contains("Continuación") || first.contains("Hoja 1 de"));
    }

    /// A cabinet whose body extends to negative Z stays inside the side sheet.
    #[test]
    fn side_sheet_keeps_negative_depth_inside_the_page() {
        let mut s = crate::design::Session::new(crate::design::Project::new("Side"));
        s.execute(
            "material.add",
            &serde_json::json!({"name": "Board 16", "thickness": 16}),
        )
        .unwrap();
        s.execute(
            "cabinet.add",
            &serde_json::json!({
                "width": 600, "height": 720, "depth": 560, "material": "Board 16",
                "plinth": 0, "doors": 1
            }),
        )
        .unwrap();
        let job = Job::from_project(s.project);
        let svg = section_sheet(&job, 1, 1);
        assert!(
            !svg.contains("x=\"-") && !svg.contains("y=\"-"),
            "the side view and its dimensions must not be placed at negative coordinates"
        );
    }

    #[test]
    fn base64_matches_the_alphabet_and_padding() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
