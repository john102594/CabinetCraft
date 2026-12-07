//! Drawing document `.cabdraw`: sheets with orthographic views of a part or project, dimensions,
//! notes, an editable title block and an optional bill of materials. The SVG is generated from the
//! built geometry; the document keeps the choices, not a bitmap.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::assembly::Assembly;
use crate::design::{self, Part, Project};
use crate::panel::material_name;
use crate::view::{FrontContour, front_contours};

pub const FORMAT: &str = "cabinetcraft-drawing/1";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ViewKind {
    Front,
    Top,
    Side,
    Isometric,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct View {
    pub id: u32,
    pub kind: ViewKind,
    #[serde(default)]
    pub label: String,
    /// Top-left corner of the view area on the sheet, mm.
    pub position: [f64; 2],
    /// Width of the view area, mm; the height is derived from the source proportions.
    #[serde(default = "default_view_width")]
    pub width: f64,
    /// Empty — every instance/part; otherwise only that instance id (projects) or owner id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u32>,
}

fn default_view_width() -> f64 {
    100.0
}

/// What a dimension measures. Older drawings have no field and load as `aligned`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DimensionKind {
    /// Straight between the two points.
    #[default]
    Aligned,
    /// Along X: the value is the horizontal distance.
    Horizontal,
    /// Along Y: the value is the vertical distance.
    Vertical,
    /// The radius of the circle centred at `from` and passing through `to`.
    Radial,
    /// The diameter of that circle.
    Diametral,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Dimension {
    pub id: u32,
    /// What the two points measure.
    #[serde(default)]
    pub kind: DimensionKind,
    /// Sheet coordinates, mm. For radial and diametral dimensions `from` is the centre and `to`
    /// a point on the circle.
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// Offset of the dimension line from the measured line, mm; the linear kinds only.
    #[serde(default)]
    pub offset: f64,
    /// Override text; empty — the measured value, `R…` or `Ø…` for a circle.
    #[serde(default)]
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sheet {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Sheet size, mm (A4 landscape by default).
    #[serde(default = "default_sheet")]
    pub size: (f64, f64),
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub designation: String,
    #[serde(default)]
    pub material: String,
    #[serde(default)]
    pub order: String,
    #[serde(default = "default_scale")]
    pub scale: String,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    #[serde(default)]
    pub notes: Vec<String>,
    /// Print the bill of materials (grouped source parts) on the sheet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bom: bool,
}

/// One row of the sheet bill of materials: identical source parts grouped.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BomRow {
    pub name: String,
    /// Material as stored, `Name\rArticle`.
    pub material: String,
    /// Width × height × thickness, mm.
    pub size: [f64; 3],
    pub qty: usize,
}

fn default_sheet() -> (f64, f64) {
    (297.0, 210.0)
}
fn default_scale() -> String {
    "1:10".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Drawing {
    pub format: String,
    pub name: String,
    #[serde(default)]
    pub client: String,
    /// Source `.cabprt` or `.cabprj` file.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub sheets: Vec<Sheet>,
}

impl Drawing {
    pub fn new(name: &str, source: &str) -> Self {
        Drawing { format: FORMAT.into(), name: name.into(), client: String::new(), source: source.into(), sheets: Vec::new() }
    }

    pub fn load(json: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("drawing: {e}"))?;
        let format = v.get("format").and_then(Value::as_str).unwrap_or_default();
        if format != FORMAT {
            return Err(format!("drawing: unknown format “{format}”"));
        }
        let mut d: Drawing = serde_json::from_value(v).map_err(|e| format!("drawing: {e}"))?;
        d.format = FORMAT.into();
        Ok(d)
    }

    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).expect("the drawing serialises")
    }

    pub fn next_id(&self) -> u32 {
        self.sheets
            .iter()
            .flat_map(|s| std::iter::once(s.id).chain(s.views.iter().map(|v| v.id)).chain(s.dimensions.iter().map(|d| d.id)))
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn sheet(&self, id: u32) -> Result<&Sheet, String> {
        self.sheets.iter().find(|s| s.id == id).ok_or_else(|| format!("no sheet {id}"))
    }

    pub fn sheet_mut(&mut self, id: u32) -> Result<&mut Sheet, String> {
        self.sheets.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("no sheet {id}"))
    }

    /// Source parts for the views.
    pub fn source_parts(&self) -> Result<Vec<Part>, String> {
        let path = Path::new(&self.source);
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if ext == design::PROJECT_EXT {
            Assembly::load(&text)?.parts()
        } else {
            let p = Project::load(&text)?;
            design::build(&p)
        }
    }

    /// Source parts grouped for the sheet bill of materials.
    pub fn bom(&self) -> Result<Vec<BomRow>, String> {
        Ok(bom_rows(&self.source_parts()?))
    }

    /// SVG of one sheet, A4 landscape unless the sheet says otherwise.
    pub fn svg(&self, sheet_id: u32) -> Result<String, String> {
        let sheet = self.sheet(sheet_id)?;
        let parts = self.source_parts()?;
        Ok(sheet_svg(sheet, &self.name, &self.client, &parts))
    }

    /// Printable HTML with one SVG per sheet.
    pub fn html(&self) -> Result<String, String> {
        let mut pages = String::new();
        for s in &self.sheets {
            pages.push_str(&self.svg(s.id)?);
            pages.push_str("\n<hr>\n");
        }
        Ok(format!("<!doctype html><meta charset=\"utf-8\"><title>{}</title><style>body{{background:#888;margin:0}}svg{{display:block;margin:12px auto;background:#fff;box-shadow:0 2px 8px #0006}}</style>{pages}", xml(&self.name)))
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn n(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r:.1}") }
}

/// Projected box of one part in the view plane: (x, y, width, height).
fn project(kind: ViewKind, p: &Part) -> (f64, f64, f64, f64) {
    let [x, y, z] = p.origin;
    let [w, h, d] = p.size;
    match kind {
        ViewKind::Front => (x, y, w, h),
        ViewKind::Top => (x, z, w, d),
        // Seen from the right: depth to the left, height up.
        ViewKind::Side => (z, y, d, h),
        ViewKind::Isometric => {
            let c = 0.866;
            let (px, py) = (x * c - z * c, y + (x + z) * 0.5);
            (px, py, (w + d) * c, h + (w + d) * 0.5)
        }
    }
}

/// Source parts grouped by name, material and size (rounded to 0.1 mm).
fn bom_rows(parts: &[Part]) -> Vec<BomRow> {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut rows: Vec<BomRow> = Vec::new();
    for p in parts {
        let size = [round(p.panel.size.0), round(p.panel.size.1), round(p.panel.thickness)];
        let same = |r: &BomRow| r.name == p.panel.name && r.material == p.panel.material && r.size == size;
        match rows.iter_mut().find(|r| same(r)) {
            Some(r) => r.qty += 1,
            None => rows.push(BomRow { name: p.panel.name.clone(), material: p.panel.material.clone(), size, qty: 1 }),
        }
    }
    rows.sort_by(|a, b| {
        a.material
            .cmp(&b.material)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.size[0].total_cmp(&b.size[0]))
            .then_with(|| a.size[1].total_cmp(&b.size[1]))
            .then_with(|| a.size[2].total_cmp(&b.size[2]))
    });
    rows
}

fn sheet_svg(sheet: &Sheet, project_name: &str, client: &str, parts: &[Part]) -> String {
    let (sw, sh) = sheet.size;
    let mut s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{sw}mm" height="{sh}mm" viewBox="0 0 {sw} {sh}">"#);
    s.push_str(r##"<rect width="100%" height="100%" fill='#fff'/>"##);
    s.push_str(&format!(r#"<rect x="20" y="5" width="{}" height="{}" fill="none" stroke='#000' stroke-width="0.5"/>"#, sw - 45.0, sh - 15.0));
    // Title block in the bottom-right corner.
    let (x0, y0) = (sw - 190.0, sh - 60.0);
    s.push_str(&format!(r#"<rect x="{x0}" y="{y0}" width="185" height="55" fill="none" stroke='#000' stroke-width="0.5"/>"#));
    for (x1, y1, x2, y2) in [(x0, y0 + 15.0, x0 + 185.0, y0 + 15.0), (x0, y0 + 35.0, x0 + 185.0, y0 + 35.0), (x0 + 120.0, y0 + 15.0, x0 + 120.0, y0 + 55.0)] {
        s.push_str(&format!(r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke='#000' stroke-width="0.3"/>"#));
    }
    let text = |x: f64, y: f64, size: f64, t: &str| format!(r#"<text x="{x}" y="{y}" font-size="{size}" font-family="Arial, sans-serif">{}</text>"#, xml(t));
    s.push_str(&text(x0 + 3.0, y0 + 10.0, 5.0, if sheet.designation.is_empty() { &sheet.title } else { &sheet.designation }));
    s.push_str(&text(x0 + 3.0, y0 + 26.0, 4.0, &sheet.title));
    s.push_str(&text(x0 + 3.0, y0 + 46.0, 3.2, &format!("{} · {}", project_name, client)));
    s.push_str(&text(x0 + 122.0, y0 + 10.0, 3.0, &format!("Scale {}", sheet.scale)));
    s.push_str(&text(x0 + 122.0, y0 + 30.0, 3.0, &format!("Sheet {}", sheet.id)));

    // Front views use the real panel contours; the other views keep the projected boxes.
    let fronts = if sheet.views.iter().any(|v| v.kind == ViewKind::Front) { front_contours(parts, true) } else { Vec::new() };
    for v in &sheet.views {
        let selected: Vec<&Part> = parts.iter().filter(|p| v.instance.is_none_or(|id| p.owner == id)).collect();
        if selected.is_empty() {
            continue;
        }
        let fit = |minx: f64, miny: f64, maxx: f64, maxy: f64| {
            let (bw, bh) = ((maxx - minx).max(1.0), (maxy - miny).max(1.0));
            let k = (v.width / bw).min(60.0 / bh).min(10.0);
            let ox = v.position[0] + (v.width - bw * k) / 2.0 - minx * k;
            let oy = v.position[1] + 60.0 + (60.0 - bh * k) / 2.0 + miny * k;
            (k, ox, oy)
        };
        let contours: Vec<&FrontContour> = if v.kind == ViewKind::Front {
            fronts.iter().filter(|c| v.instance.is_none_or(|id| parts[c.part].owner == id)).collect()
        } else {
            Vec::new()
        };
        let contour_bounds = contours.iter().filter_map(|c| c.bounds()).fold(None, |acc, (lo, hi)| {
            let (alo, ahi) = acc.unwrap_or(([f64::MAX; 2], [f64::MIN; 2]));
            Some(([alo[0].min(lo[0]), alo[1].min(lo[1])], [ahi[0].max(hi[0]), ahi[1].max(hi[1])]))
        });
        let factor;
        if let Some((lo, hi)) = contour_bounds {
            let (k, ox, oy) = fit(lo[0], lo[1], hi[0], hi[1]);
            factor = k;
            for c in &contours {
                let mut d = String::new();
                for lp in c.loops.iter().filter(|lp| lp.len() >= 2) {
                    for (i, p) in lp.iter().enumerate() {
                        let x = ox + p[0] * k;
                        let y = oy - p[1] * k;
                        d.push_str(if i == 0 { "M" } else { "L" });
                        d.push_str(&format!("{x:.2} {y:.2} "));
                    }
                    d.push_str("Z ");
                }
                if !d.is_empty() {
                    s.push_str(&format!(r#"<path d="{}" fill="none" stroke='#000' stroke-width="0.25"/>"#, d.trim_end()));
                }
            }
        } else {
            let boxes: Vec<(f64, f64, f64, f64)> = selected.iter().map(|p| project(v.kind, p)).collect();
            let minx = boxes.iter().map(|b| b.0).fold(f64::MAX, f64::min);
            let miny = boxes.iter().map(|b| b.1).fold(f64::MAX, f64::min);
            let maxx = boxes.iter().map(|b| b.0 + b.2).fold(f64::MIN, f64::max);
            let maxy = boxes.iter().map(|b| b.1 + b.3).fold(f64::MIN, f64::max);
            let (k, ox, oy) = fit(minx, miny, maxx, maxy);
            factor = k;
            for (x, y, w, h) in boxes {
                let (px, py) = (ox + x * k, oy - (y + h) * k);
                s.push_str(&format!(r#"<rect x="{px:.2}" y="{py:.2}" width="{:.2}" height="{:.2}" fill="none" stroke='#000' stroke-width="0.25"/>"#, w * k, h * k));
            }
        }
        let label = if v.label.is_empty() { format!("{:?}", v.kind) } else { v.label.clone() };
        s.push_str(&text(v.position[0], v.position[1] + 66.0, 3.5, &format!("{label}  1:{:.1}", 1.0 / factor)));
    }

    for d in &sheet.dimensions {
        if matches!(d.kind, DimensionKind::Radial | DimensionKind::Diametral) {
            let radial = d.kind == DimensionKind::Radial;
            let (dx, dy) = (d.to[0] - d.from[0], d.to[1] - d.from[1]);
            let radius = dx.hypot(dy).max(1e-9);
            let (ux, uy) = (dx / radius, dy / radius);
            // A diameter spans the circle: the leader starts opposite the rim point, through the centre.
            let tail = if radial { d.from } else { [d.from[0] - ux * radius, d.from[1] - uy * radius] };
            s.push_str(&svg_line(tail, d.to, 0.25));
            arrow_head(&mut s, d.to, [ux, uy]);
            if radial {
                // The centre of a radius.
                s.push_str(&format!(r#"<circle cx="{:.2}" cy="{:.2}" r="0.6" fill='#000'/>"#, d.from[0], d.from[1]));
            } else {
                arrow_head(&mut s, tail, [-ux, -uy]);
            }
            let measured = if radial { radius } else { radius * 2.0 };
            let value = if d.text.is_empty() {
                format!("{}{}", if radial { "R" } else { "Ø" }, n(measured))
            } else {
                d.text.clone()
            };
            // Beside the middle of the leader, clear of the line.
            let mid = [(tail[0] + d.to[0]) / 2.0, (tail[1] + d.to[1]) / 2.0];
            s.push_str(&text(mid[0] - uy * 2.5 - 3.0, mid[1] + ux * 2.5 - 1.5, 3.0, &value));
            continue;
        }
        let (dx, dy) = (d.to[0] - d.from[0], d.to[1] - d.from[1]);
        let len = dx.hypot(dy).max(1e-9);
        let (nx, ny) = (-dy / len, dx / len);
        let (ax, ay) = (d.from[0] + nx * d.offset, d.from[1] + ny * d.offset);
        let (bx, by) = (d.to[0] + nx * d.offset, d.to[1] + ny * d.offset);
        s.push_str(&format!(r#"<line x1="{ax:.2}" y1="{ay:.2}" x2="{bx:.2}" y2="{by:.2}" stroke='#000' stroke-width="0.25"/>"#));
        for (px, py) in [(d.from[0], d.from[1]), (d.to[0], d.to[1])] {
            s.push_str(&format!(r#"<line x1="{px:.2}" y1="{py:.2}" x2="{ax:.2}" y2="{ay:.2}" stroke='#000' stroke-width="0.15"/>"#));
        }
        let measured = (dx * dx + dy * dy).sqrt();
        let label = if d.text.is_empty() { n(measured) } else { d.text.clone() };
        s.push_str(&text((ax + bx) / 2.0 - 8.0, (ay + by) / 2.0 - 1.5, 3.0, &label));
    }

    if sheet.bom {
        let rows = bom_rows(parts);
        if !rows.is_empty() {
            // Just above the title block, in its width.
            let (bx, bw) = (sw - 190.0, 185.0);
            let row_h = 4.0;
            let extra = usize::from(rows.len() > 20);
            let shown = rows.len().min(20);
            let height = (shown + 1 + extra) as f64 * row_h;
            let top = y0 - 3.0 - height;
            s.push_str(&format!(r#"<rect x="{bx}" y="{top:.2}" width="{bw}" height="{height:.2}" fill="none" stroke='#000' stroke-width="0.3"/>"#));
            for cx in [bx + 52.0, bx + 104.0, bx + 160.0] {
                s.push_str(&format!(r#"<line x1="{cx}" y1="{top:.2}" x2="{cx}" y2="{:.2}" stroke='#000' stroke-width="0.2"/>"#, top + height));
            }
            s.push_str(&format!(
                r#"<line x1="{bx}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke='#000' stroke-width="0.2"/>"#,
                top + row_h,
                bx + bw,
                top + row_h
            ));
            let head = top + row_h - 1.3;
            s.push_str(&text(bx + 2.0, head, 2.8, &crate::i18n::t("Name")));
            s.push_str(&text(bx + 54.0, head, 2.8, &crate::i18n::t("Material")));
            s.push_str(&text(bx + 106.0, head, 2.8, &crate::i18n::t("Size")));
            s.push_str(&text(bx + 162.0, head, 2.8, &crate::i18n::t("Qty")));
            for (i, r) in rows.iter().take(shown).enumerate() {
                let ry = top + (i + 2) as f64 * row_h - 1.3;
                let size = format!("{} × {} × {}", n(r.size[0]), n(r.size[1]), n(r.size[2]));
                s.push_str(&text(bx + 2.0, ry, 2.8, &r.name));
                s.push_str(&text(bx + 54.0, ry, 2.8, material_name(&r.material)));
                s.push_str(&text(bx + 106.0, ry, 2.8, &size));
                s.push_str(&text(bx + 162.0, ry, 2.8, &r.qty.to_string()));
            }
            if extra == 1 {
                s.push_str(&text(bx + 2.0, top + (shown + 2) as f64 * row_h - 1.3, 2.5, &format!("… {} more", rows.len() - shown)));
            }
        }
    }

    let mut y = sh - 30.0;
    for note in &sheet.notes {
        s.push_str(&text(24.0, y, 3.2, note));
        y -= 4.0;
    }
    s.push_str("</svg>");
    s
}

/// Commands of a drawing document.
pub fn execute(d: &mut Drawing, command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "drawing.get" => serde_json::to_value(d).map_err(|e| e.to_string()),
        "drawing.set" => {
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                d.name = v.into();
            }
            if let Some(v) = args.get("client").and_then(Value::as_str) {
                d.client = v.into();
            }
            if let Some(v) = args.get("source").and_then(Value::as_str) {
                d.source = v.into();
            }
            let mut sheet_bom = None;
            if let Some(v) = args.get("bom") {
                let bom = v.as_bool().ok_or("bom must be true or false")?;
                let id = match args.get("sheet").and_then(Value::as_u64) {
                    Some(id) => id as u32,
                    None if d.sheets.len() == 1 => d.sheets[0].id,
                    None if d.sheets.is_empty() => return Err("bom: the drawing has no sheets".into()),
                    None => return Err("bom: pass the sheet id".into()),
                };
                d.sheet_mut(id)?.bom = bom;
                sheet_bom = Some((id, bom));
            }
            let mut out = json!({"name": d.name, "client": d.client, "source": d.source});
            if let Some((id, bom)) = sheet_bom {
                out["sheet"] = json!(id);
                out["bom"] = json!(bom);
            }
            Ok(out)
        }
        "sheet.add" => {
            let id = d.next_id();
            d.sheets.push(Sheet {
                id,
                name: args.get("name").and_then(Value::as_str).unwrap_or_default().into(),
                size: args.get("size").and_then(Value::as_array).and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))).unwrap_or(default_sheet()),
                title: args.get("title").and_then(Value::as_str).unwrap_or_default().into(),
                designation: args.get("designation").and_then(Value::as_str).unwrap_or_default().into(),
                material: args.get("material").and_then(Value::as_str).unwrap_or_default().into(),
                order: args.get("order").and_then(Value::as_str).unwrap_or_default().into(),
                scale: args.get("scale").and_then(Value::as_str).map(str::to_string).unwrap_or_else(default_scale),
                views: Vec::new(),
                dimensions: Vec::new(),
                notes: Vec::new(),
                bom: false,
            });
            Ok(json!({"id": id}))
        }
        "sheet.set" => {
            let id = u32_arg(args, "id")?;
            let s = d.sheet_mut(id)?;
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                s.name = v.into();
            }
            if let Some(v) = args.get("title").and_then(Value::as_str) {
                s.title = v.into();
            }
            if let Some(v) = args.get("designation").and_then(Value::as_str) {
                s.designation = v.into();
            }
            if let Some(v) = args.get("material").and_then(Value::as_str) {
                s.material = v.into();
            }
            if let Some(v) = args.get("order").and_then(Value::as_str) {
                s.order = v.into();
            }
            if let Some(v) = args.get("scale").and_then(Value::as_str) {
                s.scale = v.into();
            }
            Ok(json!({"id": id}))
        }
        "sheet.remove" => {
            let id = u32_arg(args, "id")?;
            let n = d.sheets.len();
            d.sheets.retain(|s| s.id != id);
            if d.sheets.len() == n {
                return Err(format!("no sheet {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "view.add" => {
            let sheet = u32_arg(args, "sheet")?;
            let kind = match args.get("kind").and_then(Value::as_str) {
                Some("front") => ViewKind::Front,
                Some("top") => ViewKind::Top,
                Some("side") => ViewKind::Side,
                Some("isometric" | "iso") => ViewKind::Isometric,
                _ => return Err("kind must be front, top, side or isometric".into()),
            };
            let id = d.next_id();
            let position = point2(args.get("position")).unwrap_or([26.0, 24.0]);
            let s = d.sheet_mut(sheet)?;
            s.views.push(View { id, kind, label: args.get("label").and_then(Value::as_str).unwrap_or_default().into(), position, width: args.get("width").and_then(Value::as_f64).unwrap_or(100.0), instance: args.get("instance").and_then(Value::as_u64).map(|v| v as u32) });
            Ok(json!({"id": id}))
        }
        "view.remove" => {
            let sheet = u32_arg(args, "sheet")?;
            let id = u32_arg(args, "id")?;
            let s = d.sheet_mut(sheet)?;
            let n = s.views.len();
            s.views.retain(|v| v.id != id);
            if s.views.len() == n {
                return Err(format!("no view {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "dimension.add" => {
            let sheet = u32_arg(args, "sheet")?;
            let kind = dimension_kind(args.get("kind"))?;
            let from = point2(args.get("from")).ok_or("from must be [x, y]")?;
            let to = point2(args.get("to")).ok_or("to must be [x, y]")?;
            if (to[0] - from[0]).hypot(to[1] - from[1]) < 1e-6 {
                return Err(if matches!(kind, DimensionKind::Radial | DimensionKind::Diametral) {
                    "radial and diametral: from is the centre and to a point on the circle; they must differ".into()
                } else {
                    "from and to must differ".into()
                });
            }
            let id = d.next_id();
            let s = d.sheet_mut(sheet)?;
            s.dimensions.push(Dimension { id, kind, from, to, offset: args.get("offset").and_then(Value::as_f64).unwrap_or(6.0), text: args.get("text").and_then(Value::as_str).unwrap_or_default().into() });
            Ok(json!({"id": id}))
        }
        "dimension.remove" => {
            let sheet = u32_arg(args, "sheet")?;
            let id = u32_arg(args, "id")?;
            let s = d.sheet_mut(sheet)?;
            let n = s.dimensions.len();
            s.dimensions.retain(|x| x.id != id);
            if s.dimensions.len() == n {
                return Err(format!("no dimension {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "note.add" => {
            let sheet = u32_arg(args, "sheet")?;
            let text = args.get("text").and_then(Value::as_str).ok_or("text is required")?;
            d.sheet_mut(sheet)?.notes.push(text.into());
            Ok(json!({"notes": d.sheet(sheet)?.notes.len()}))
        }
        "drawing.bom" => Ok(json!({"rows": d.bom()?})),
        "drawing.svg" => {
            let sheet = u32_arg(args, "sheet")?;
            Ok(json!({"svg": d.svg(sheet)?}))
        }
        "drawing.html" => Ok(json!({"html": d.html()?})),
        _ => Err(format!("unknown drawing command “{command}”")),
    }
}

fn u32_arg(v: &Value, key: &str) -> Result<u32, String> {
    v.get(key).and_then(Value::as_u64).map(|x| x as u32).ok_or_else(|| format!("{key} is required"))
}

fn point2(v: Option<&Value>) -> Option<[f64; 2]> {
    let a = v?.as_array()?;
    if a.len() != 2 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?])
}

fn dimension_kind(v: Option<&Value>) -> Result<DimensionKind, String> {
    let Some(v) = v else { return Ok(DimensionKind::default()) };
    match v.as_str() {
        Some("aligned") => Ok(DimensionKind::Aligned),
        Some("horizontal") => Ok(DimensionKind::Horizontal),
        Some("vertical") => Ok(DimensionKind::Vertical),
        Some("radial") => Ok(DimensionKind::Radial),
        Some("diametral") => Ok(DimensionKind::Diametral),
        _ => Err("kind must be aligned, horizontal, vertical, radial or diametral".into()),
    }
}

/// One stroked line of the drawing, in sheet millimetres.
fn svg_line(a: [f64; 2], b: [f64; 2], width: f64) -> String {
    format!(r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke='#000' stroke-width="{width}"/>"#, a[0], a[1], b[0], b[1])
}

/// Arrowhead of a radial or diametral dimension: two strokes opening back from `tip`, which
/// `dir` points at.
fn arrow_head(s: &mut String, tip: [f64; 2], dir: [f64; 2]) {
    let (length, spread) = (2.5, 0.35_f64);
    let (c, sn) = (spread.cos(), spread.sin());
    for sign in [1.0_f64, -1.0] {
        // `dir` rotated by ±spread and reversed, so both strokes run back from the tip.
        let (rx, ry) = (dir[0] * c - dir[1] * sn * sign, dir[0] * sn * sign + dir[1] * c);
        s.push_str(&svg_line(tip, [tip[0] - rx * length, tip[1] - ry * length], 0.25));
    }
}

pub const COMMANDS: &[(&str, &str)] = &[
    ("drawing.get", "the whole drawing as JSON"),
    ("drawing.set", "{name?, client?, source?, sheet?, bom?} — title, source; bom prints the bill of materials on a sheet"),
    ("sheet.add", "{name?, size?: [w,h], title?, designation?, material?, order?, scale?} → {id}"),
    ("sheet.set", "{id, ...fields}"),
    ("sheet.remove", "{id}"),
    ("view.add", "{sheet, kind: front|top|side|isometric, position?: [x,y], width?, label?, instance?} → {id}"),
    ("view.remove", "{sheet, id}"),
    ("dimension.add", "{sheet, from: [x,y], to: [x,y], kind?: aligned|horizontal|vertical|radial|diametral, offset?, text?} → {id}; radial and diametral take the centre and a point on the circle"),
    ("dimension.remove", "{sheet, id}"),
    ("note.add", "{sheet, text}"),
    ("drawing.bom", "source parts grouped as [{name, material, size: [w,h,t], qty}]"),
    ("drawing.svg", "{sheet} → {svg}"),
    ("drawing.html", "all sheets → {html}"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cabinetcraft-draw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn produces_a_sheet_with_views_and_dimensions() {
        let dir = scratch("sheet");
        let mut s = design::Session::new(Project::new("Base"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0})).unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1})).unwrap();
        let part = dir.join("base.cabprt");
        crate::write(&part, s.project.save()).unwrap();
        let mut d = Drawing::new("Base drawing", part.to_str().unwrap());
        let sheet = execute(&mut d, "sheet.add", &json!({"title": "Base 600", "designation": "CC-001"})).unwrap()["id"].as_u64().unwrap() as u32;
        execute(&mut d, "view.add", &json!({"sheet": sheet, "kind": "front", "label": "Front"})).unwrap();
        execute(&mut d, "dimension.add", &json!({"sheet": sheet, "from": [26, 100], "to": [126, 100], "text": "600"})).unwrap();
        execute(&mut d, "note.add", &json!({"sheet": sheet, "text": "18 mm board"})).unwrap();
        let svg = d.svg(sheet).unwrap();
        assert!(svg.contains("<svg") && svg.contains("CC-001") && svg.contains("600"));
        assert!(svg.matches("<path").count() >= 1, "the front view uses the panel contour");
        assert!(svg.matches("<rect").count() >= 3);
        let html = d.html().unwrap();
        assert!(html.contains("<svg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dimensions_carry_their_kind_and_default_to_aligned() {
        // A file written before `kind` existed: the field is absent and the dimension is aligned.
        let old: Dimension = serde_json::from_value(json!({"id": 1, "from": [0.0, 0.0], "to": [10.0, 0.0]})).unwrap();
        assert_eq!(old.kind, DimensionKind::Aligned);

        let mut d = Drawing::new("Kinds", "base.cabprt");
        let sheet = execute(&mut d, "sheet.add", &json!({})).unwrap()["id"].as_u64().unwrap() as u32;
        execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "radial", "from": [10, 10], "to": [40, 50]})).unwrap();
        execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "diametral", "from": [10, 10], "to": [40, 50]})).unwrap();
        assert_eq!(
            d.sheets[0].dimensions.iter().map(|x| x.kind).collect::<Vec<_>>(),
            [DimensionKind::Radial, DimensionKind::Diametral]
        );
        // The linear kinds keep their names.
        for (name, kind) in [("aligned", DimensionKind::Aligned), ("horizontal", DimensionKind::Horizontal), ("vertical", DimensionKind::Vertical)] {
            execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": name, "from": [0, 0], "to": [10, 10]})).unwrap();
            assert_eq!(d.sheets[0].dimensions.last().unwrap().kind, kind);
        }
        // A zero-length circle has no radius.
        let zero = execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "radial", "from": [5, 5], "to": [5, 5]}));
        assert!(zero.unwrap_err().contains("differ"));
        let unknown = execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "angular", "from": [0, 0], "to": [1, 1]}));
        assert!(unknown.unwrap_err().contains("kind must be"));
        assert_eq!(d.sheets[0].dimensions.len(), 5, "a refused dimension leaves no trace");
        assert_eq!(Drawing::load(&d.save()).unwrap(), d, "the kinds survive save/load");
    }
}
