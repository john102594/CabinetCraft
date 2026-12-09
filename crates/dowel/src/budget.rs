//! Estimate (budget) workspace: board, edge banding and hardware quantities with editable prices.
//!
//! It is a view over the built parts, not a document of its own. Prices are kept per document
//! under stable keys (`board:Name`, `edge:Name`, `hardware:Name`); a missing price falls back
//! to the material copy embedded in the part.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::contour;
use crate::design::{EdgeMaterial, Material, Part};
use crate::panel::{Edge, Panel, material_name};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Board,
    Edge,
    Hardware,
    Cut,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub article: String,
    /// m², m or pcs.
    pub unit: String,
    pub qty: f64,
    pub price: f64,
    pub total: f64,
    /// kg; 0 when unknown.
    pub weight: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Budget {
    pub rows: Vec<Row>,
    pub total: f64,
    pub weight: f64,
}

impl Budget {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Price key for a board, edge banding or hardware item.
pub fn key(kind: Kind, name: &str) -> String {
    let k = match kind {
        Kind::Board => "board",
        Kind::Edge => "edge",
        Kind::Hardware => "hardware",
        Kind::Cut => "cut",
    };
    format!("{k}:{name}")
}

/// Area of a part, m².
fn area(p: &Panel) -> f64 {
    let (l, w) = p.cut_size();
    l * w / 1e6
}

/// Length of one edge-banded segment, including the band allowance, m.
fn edge_len(p: &Panel, e: &Edge) -> f64 {
    let Some(seg) = p.segs.get(e.segment) else {
        return 0.0;
    };
    let mut pts = contour::tessellate(seg, 0.05);
    pts.push(contour::ends(seg).1);
    let len: f64 = pts
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum();
    (len + e.allowance) / 1000.0
}

/// Board price per m²: a per-sheet price is converted with the material's sheet size.
fn board_price(m: &Material) -> f64 {
    if m.price_per_sheet {
        let sheet = m.sheet.0 * m.sheet.1 / 1e6;
        if sheet > 0.0 { m.price / sheet } else { 0.0 }
    } else {
        m.price
    }
}

/// Builds the estimate from parts, the document's material copies and hardware counts.
pub fn build(
    parts: &[Part],
    materials: &[Material],
    edges: &[EdgeMaterial],
    hardware: &[(String, usize)],
    sheets: usize,
    prices: &BTreeMap<String, f64>,
) -> Budget {
    let mut boards: Vec<(Material, f64)> = Vec::new();
    let mut bands: Vec<(String, f64)> = Vec::new();
    let mut rows = Vec::new();
    for part in parts {
        let p = &part.panel;
        let name = material_name(&p.material).to_string();
        let a = area(p);
        if let Some(m) = materials.iter().find(|m| m.name == name) {
            match boards.iter_mut().find(|(b, _)| b.name == name) {
                Some((_, sum)) => *sum += a,
                None => boards.push((m.clone(), a)),
            }
        } else {
            match boards.iter_mut().find(|(b, _)| b.name == name) {
                Some((_, sum)) => *sum += a,
                None => boards.push((empty_material(&name), a)),
            }
        }
        for e in &p.edges {
            let band = material_name(&e.material).to_string();
            let len = edge_len(p, e);
            match bands.iter_mut().find(|(b, _)| *b == band) {
                Some((_, sum)) => *sum += len,
                None => bands.push((band, len)),
            }
        }
    }
    boards.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    for (m, qty) in boards {
        let price = prices
            .get(&key(Kind::Board, &m.name))
            .copied()
            .unwrap_or_else(|| board_price(&m));
        rows.push(Row {
            kind: Kind::Board,
            name: m.name.clone(),
            article: m.article.clone(),
            unit: "m²".into(),
            qty,
            price,
            total: qty * price,
            weight: qty * m.weight,
        });
    }
    bands.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, qty) in bands {
        let e = edges.iter().find(|e| e.name == name);
        let price = prices
            .get(&key(Kind::Edge, &name))
            .copied()
            .unwrap_or_else(|| e.map_or(0.0, |e| e.price));
        rows.push(Row {
            kind: Kind::Edge,
            name: name.clone(),
            article: e.map(|e| e.article.clone()).unwrap_or_default(),
            unit: "m".into(),
            qty,
            price,
            total: qty * price,
            weight: 0.0,
        });
    }
    let mut hw: Vec<(String, usize)> = Vec::new();
    for (name, n) in hardware {
        match hw.iter_mut().find(|(h, _)| h == name) {
            Some((_, sum)) => *sum += n,
            None => hw.push((name.clone(), *n)),
        }
    }
    hw.sort_by(|a, b| a.0.cmp(&b.0));
    let library = crate::design::hardware_catalog::load();
    for (name, n) in hw {
        let entry = crate::design::hardware_catalog::find(&library, &name);
        let price = prices
            .get(&key(Kind::Hardware, &name))
            .copied()
            .unwrap_or_else(|| entry.map_or(0.0, |h| h.price));
        rows.push(Row {
            kind: Kind::Hardware,
            name,
            article: entry.map_or_else(String::new, |h| h.article.clone()),
            unit: "pcs".into(),
            qty: n as f64,
            price,
            total: n as f64 * price,
            weight: 0.0,
        });
    }
    if sheets > 0 {
        let name = "Cutting".to_string();
        let price = prices.get(&key(Kind::Cut, &name)).copied().unwrap_or(0.0);
        let total = sheets as f64 * price;
        rows.push(Row {
            kind: Kind::Cut,
            name,
            article: String::new(),
            unit: "sheets".into(),
            qty: sheets as f64,
            price,
            total,
            weight: 0.0,
        });
    }
    let total = rows.iter().map(|r| (r.total * 100.0).round() / 100.0).sum();
    let weight = rows
        .iter()
        .map(|r| (r.weight * 100.0).round() / 100.0)
        .sum();
    Budget {
        rows,
        total,
        weight,
    }
}

fn empty_material(name: &str) -> Material {
    Material {
        name: name.into(),
        article: String::new(),
        thickness: 0.0,
        sheet: (2800.0, 2070.0),
        coef: 1.0,
        trim: None,
        kerf: None,
        texture: None,
        texture_size: None,
        price: 0.0,
        price_per_sheet: false,
        weight: 0.0,
        description: String::new(),
        grain: false,
        color: None,
        transparency: 0.0,
        gloss: 0.0,
    }
}
