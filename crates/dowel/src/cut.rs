//! Cut workspace data: one consolidated cut list per document and a history of nesting runs.
//!
//! The list is derived from the built parts (so instance overrides are already applied) and is
//! nested per material: each board gets its own sheet size, kerf and trim. A run keeps all boards,
//! so a kitchen with different carcass and door materials is optimised in one action.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::design::Part;
use crate::nest::{self, Engine, Layout, Params};
use crate::panel::material_name;

/// Runs saved before the optimizer existed were nested by the greedy heuristic.
fn greedy_engine() -> Engine {
    Engine::Greedy
}

/// One repeated cut size in the consolidated list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    /// Index in the list; nesting item ids point here.
    pub id: usize,
    pub name: String,
    /// Material as shown (name without the article number).
    pub material: String,
    pub thickness: f64,
    /// Cut length and width, mm.
    pub length: f64,
    pub width: f64,
    pub grain: bool,
    pub qty: usize,
}

/// The material library keyed by name: sheet size, kerf and trim of every material on this
/// machine, with `default` filling the fields a library material leaves unset.
pub fn library_sheets(default: Params) -> BTreeMap<String, Params> {
    crate::design::catalog::load_materials()
        .into_iter()
        .map(|m| {
            (
                m.name,
                Params {
                    sheet: m.sheet,
                    kerf: m.kerf.unwrap_or(default.kerf),
                    trim: m.trim.unwrap_or(default.trim),
                },
            )
        })
        .collect()
}

/// Nesting parameters of a material: the material library wins when it has the material, so
/// editing the library updates every document that uses it; otherwise the document's own copy
/// is used, which is what keeps an old file cutting the same on another machine.
pub fn params_for(
    material: &crate::design::Material,
    library: &BTreeMap<String, Params>,
    default: Params,
) -> Params {
    library.get(&material.name).copied().unwrap_or(Params {
        sheet: material.sheet,
        kerf: material.kerf.unwrap_or(default.kerf),
        trim: material.trim.unwrap_or(default.trim),
    })
}

/// Sheet size, kerf and trim per material, falling back to the default for every field the
/// material leaves unset. The material library wins over the document's copy.
pub fn sheet_map(
    materials: &[crate::design::Material],
    default: Params,
) -> BTreeMap<String, Params> {
    let library = library_sheets(default);
    materials
        .iter()
        .map(|m| (m.name.clone(), params_for(m, &library, default)))
        .collect()
}

/// Consolidated list: identical parts are grouped and counted.
pub fn consolidated(parts: &[Part]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for p in parts {
        let panel = &p.panel;
        let (length, width) = panel.cut_size();
        if length <= 0.0 || width <= 0.0 {
            continue;
        }
        let material = material_name(&panel.material).to_string();
        let grain = panel.grain();
        if let Some(g) = groups.iter_mut().find(|g| {
            g.material == material
                && (g.thickness - panel.thickness).abs() < 1e-9
                && (g.length - length).abs() < 1e-6
                && (g.width - width).abs() < 1e-6
                && g.grain == grain
        }) {
            g.qty += 1;
        } else {
            groups.push(Group {
                id: groups.len(),
                name: panel.name.clone(),
                material,
                thickness: panel.thickness,
                length,
                width,
                grain,
                qty: 1,
            });
        }
    }
    groups.sort_by(|a, b| {
        a.material
            .cmp(&b.material)
            .then(b.length.total_cmp(&a.length))
            .then(b.width.total_cmp(&a.width))
            .then(a.name.cmp(&b.name))
    });
    for (i, g) in groups.iter_mut().enumerate() {
        g.id = i;
    }
    groups
}

/// One material nested on its own sheets.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BoardRun {
    pub material: String,
    pub thickness: f64,
    pub params: Params,
    pub groups: Vec<Group>,
    pub layout: Layout,
    /// Engine that produced the layout.
    #[serde(default = "greedy_engine")]
    pub engine: Engine,
}

impl BoardRun {
    pub fn parts(&self) -> usize {
        self.groups.iter().map(|g| g.qty).sum()
    }

    pub fn sheets(&self) -> usize {
        self.layout.sheets.len()
    }

    /// Area of the parts, m².
    pub fn part_area(&self) -> f64 {
        self.groups
            .iter()
            .map(|g| g.length * g.width * g.qty as f64)
            .sum::<f64>()
            / 1e6
    }

    /// Sheet area, m².
    pub fn sheet_area(&self) -> f64 {
        self.params.sheet.0 * self.params.sheet.1 / 1e6 * self.sheets() as f64
    }

    pub fn usage(&self) -> f64 {
        let s = self.sheet_area();
        if s <= 0.0 { 0.0 } else { self.part_area() / s }
    }

    /// Parts that do not fit on a clean sheet: (name, size, material).
    pub fn too_big(&self) -> Vec<(String, (f64, f64), String)> {
        let mut out: Vec<(String, (f64, f64), String)> = self
            .layout
            .too_big
            .iter()
            .filter_map(|&id| self.groups.get(id))
            .map(|g| (g.name.clone(), (g.length, g.width), self.material.clone()))
            .collect();
        out.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.0.total_cmp(&b.1.0))
                .then(a.1.1.total_cmp(&b.1.1))
                .then(a.2.cmp(&b.2))
        });
        out.dedup();
        out
    }
}

/// One optimisation run: the materials it was made from, its settings and the result.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Run {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Default settings recorded for the history; each board stores its own.
    pub params: Params,
    /// Engine asked for; each board records the one that actually produced its layout.
    #[serde(default = "greedy_engine")]
    pub engine: Engine,
    #[serde(default)]
    pub boards: Vec<BoardRun>,
}

impl Run {
    /// Nests every material on its own sheets. The map overrides the sheet size, kerf and trim
    /// per material; materials missing from the map use the default.
    pub fn create(
        groups: &[Group],
        default: Params,
        sheets: &BTreeMap<String, Params>,
        name: &str,
    ) -> Self {
        Self::create_with(Engine::default(), groups, default, sheets, name)
    }

    /// Nests every material on its own sheets with `engine`. The map overrides the sheet size,
    /// kerf and trim per material; materials missing from the map use the default.
    pub fn create_with(
        engine: Engine,
        groups: &[Group],
        default: Params,
        sheets: &BTreeMap<String, Params>,
        name: &str,
    ) -> Self {
        let mut boards: Vec<BoardRun> = Vec::new();
        for g in groups {
            let idx = boards.iter().position(|b: &BoardRun| {
                b.material == g.material && (b.thickness - g.thickness).abs() < 1e-9
            });
            let idx = match idx {
                Some(i) => i,
                None => {
                    boards.push(BoardRun {
                        material: g.material.clone(),
                        thickness: g.thickness,
                        params: sheets.get(&g.material).copied().unwrap_or(default),
                        groups: Vec::new(),
                        layout: Layout::default(),
                        engine,
                    });
                    boards.len() - 1
                }
            };
            let local = boards[idx].groups.len();
            match boards[idx].groups.iter_mut().find(|x| {
                x.name == g.name
                    && (x.length - g.length).abs() < 1e-6
                    && (x.width - g.width).abs() < 1e-6
                    && x.grain == g.grain
            }) {
                Some(x) => x.qty += g.qty,
                None => boards[idx].groups.push(Group {
                    id: local,
                    ..g.clone()
                }),
            }
        }
        for board in &mut boards {
            let mut items = Vec::new();
            for g in &board.groups {
                for _ in 0..g.qty {
                    items.push(nest::Item {
                        id: g.id,
                        length: g.length,
                        width: g.width,
                        grain: g.grain,
                    });
                }
            }
            let nested = crate::nest_opt::nest_with(engine, &items, &board.params);
            board.layout = nested.layout;
            board.engine = nested.engine;
        }
        Run {
            id: 0,
            name: name.into(),
            params: default,
            engine,
            boards,
        }
    }

    pub fn parts(&self) -> usize {
        self.boards.iter().map(BoardRun::parts).sum()
    }

    pub fn sheets(&self) -> usize {
        self.boards.iter().map(BoardRun::sheets).sum()
    }

    /// Area of the parts, m².
    pub fn part_area(&self) -> f64 {
        self.boards.iter().map(BoardRun::part_area).sum()
    }

    /// Sheet area, m².
    pub fn sheet_area(&self) -> f64 {
        self.boards.iter().map(BoardRun::sheet_area).sum()
    }

    /// Share of the sheets covered by parts, 0…1.
    pub fn usage(&self) -> f64 {
        let s = self.sheet_area();
        if s <= 0.0 { 0.0 } else { self.part_area() / s }
    }

    /// Parts that do not fit a clean sheet of their material.
    pub fn too_big(&self) -> Vec<(String, (f64, f64), String)> {
        self.boards.iter().flat_map(BoardRun::too_big).collect()
    }

    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "sheets": self.sheets(),
            "parts": self.parts(),
            "usage": self.usage(),
            "part_area": self.part_area(),
            "sheet_area": self.sheet_area(),
            "too_big": self.too_big().into_iter().map(|(n, (l, w), m)| serde_json::json!({"name": n, "length": l, "width": w, "material": m})).collect::<Vec<_>>(),
            "params": self.params,
            "engine": self.engine,
            "boards": self.boards.iter().map(|b| serde_json::json!({
                "material": b.material,
                "thickness": b.thickness,
                "sheets": b.sheets(),
                "usage": b.usage(),
                "part_area": b.part_area(),
                "sheet_area": b.sheet_area(),
                "params": b.params,
                "engine": b.engine,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Runs kept in the document, with the one chosen for export.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct History {
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<u32>,
    #[serde(default)]
    next: u32,
}

impl History {
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Adds a run and makes it the selected one.
    pub fn add(&mut self, mut run: Run) -> u32 {
        self.next = self.next.max(run.id).saturating_add(1).max(1);
        run.id = self.next;
        let id = run.id;
        self.runs.push(run);
        self.selected = Some(id);
        id
    }

    pub fn get(&self, id: u32) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id)
    }

    pub fn select(&mut self, id: u32) -> Result<(), String> {
        if !self.runs.iter().any(|r| r.id == id) {
            return Err(format!("no cut run {id}"));
        }
        self.selected = Some(id);
        Ok(())
    }

    pub fn selected_run(&self) -> Option<&Run> {
        self.selected.and_then(|id| self.get(id))
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.runs.len();
        self.runs.retain(|r| r.id != id);
        if self.selected == Some(id) {
            self.selected = self.runs.last().map(|r| r.id);
        }
        self.runs.len() != n
    }

    /// Re-nests every kept run against a new list (after parts changed), keeping the settings.
    pub fn refresh(&mut self, groups: &[Group], sheets: &BTreeMap<String, Params>) {
        for run in &mut self.runs {
            let fresh = Run::create_with(run.engine, groups, run.params, sheets, &run.name);
            run.boards = fresh.boards;
        }
    }
}

/// Runs a new optimisation and records it in the document history.
pub fn run(
    history: &mut History,
    groups: &[Group],
    params: Params,
    sheets: &BTreeMap<String, Params>,
    name: &str,
) -> u32 {
    run_with(Engine::default(), history, groups, params, sheets, name)
}

/// Runs a new optimisation with `engine` and records it in the document history.
pub fn run_with(
    engine: Engine,
    history: &mut History,
    groups: &[Group],
    params: Params,
    sheets: &BTreeMap<String, Params>,
    name: &str,
) -> u32 {
    history.add(Run::create_with(engine, groups, params, sheets, name))
}

/// Reads the `engine` argument of a cut command: `"optimizer"` or `"greedy"`.
pub fn engine_arg(v: &serde_json::Value) -> Result<Engine, String> {
    match v.get("engine").and_then(serde_json::Value::as_str) {
        None => Ok(Engine::default()),
        Some("optimizer") => Ok(Engine::Optimizer),
        Some("greedy") => Ok(Engine::Greedy),
        Some(other) => Err(format!(
            "unknown cut engine '{other}': use \"optimizer\" or \"greedy\""
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Params = Params {
        sheet: (2800.0, 2070.0),
        kerf: 4.0,
        trim: 10.0,
    };

    fn group(name: &str, length: f64, width: f64, grain: bool, qty: usize) -> Group {
        Group {
            id: 0,
            name: name.into(),
            material: "Board".into(),
            thickness: 18.0,
            length,
            width,
            grain,
            qty,
        }
    }

    #[test]
    fn a_run_records_the_engine_it_used() {
        let groups = vec![group("Side", 1868.0, 513.0, true, 4)];
        let sheets = BTreeMap::new();
        let greedy = Run::create_with(Engine::Greedy, &groups, P, &sheets, "fast");
        assert_eq!(greedy.engine, Engine::Greedy);
        assert!(greedy.boards.iter().all(|b| b.engine == Engine::Greedy));

        let best = Run::create_with(Engine::Optimizer, &groups, P, &sheets, "best");
        // The run remembers what was asked; each board records the layout that was kept, which
        // is the greedy one when the optimizer only ties.
        assert_eq!(best.engine, Engine::Optimizer);
        assert!(
            best.boards
                .iter()
                .all(|b| matches!(b.engine, Engine::Optimizer | Engine::Greedy))
        );
        assert!(best.sheets() <= greedy.sheets());
    }

    #[test]
    fn refresh_keeps_the_engine_of_every_run() {
        let groups = vec![group("Side", 1868.0, 513.0, true, 4)];
        let sheets = BTreeMap::new();
        let mut history = History::default();
        run_with(Engine::Greedy, &mut history, &groups, P, &sheets, "fast");
        run_with(Engine::Optimizer, &mut history, &groups, P, &sheets, "best");
        history.refresh(&groups, &sheets);
        assert_eq!(history.runs[0].engine, Engine::Greedy);
        assert_eq!(history.runs[1].engine, Engine::Optimizer);
        assert!(
            history.runs[0]
                .boards
                .iter()
                .all(|b| b.engine == Engine::Greedy)
        );
        assert!(
            history.runs[1]
                .boards
                .iter()
                .all(|b| matches!(b.engine, Engine::Optimizer | Engine::Greedy))
        );
    }

    #[test]
    fn a_run_saved_before_the_optimizer_loads_as_greedy() {
        let run: Run = serde_json::from_str(
            r#"{"id":1,"name":"old","params":{"sheet":[2800.0,2070.0],"kerf":4.0,"trim":10.0},
                "boards":[{"material":"Board","thickness":18.0,
                           "params":{"sheet":[2800.0,2070.0],"kerf":4.0,"trim":10.0},
                           "groups":[],"layout":{"sheets":[],"too_big":[]}}]}"#,
        )
        .unwrap();
        assert_eq!(run.engine, Engine::Greedy);
        assert_eq!(run.boards[0].engine, Engine::Greedy);
    }

    #[test]
    fn the_material_library_wins_at_nesting_time() {
        let m: crate::design::Material = serde_json::from_str(
            r#"{"name":"Blanco 15","thickness":15.0,"sheet":[2440.0,2150.0],"kerf":4.0,"trim":10.0}"#,
        )
        .unwrap();
        let own = Params {
            sheet: (2440.0, 2150.0),
            kerf: 4.0,
            trim: 10.0,
        };
        // Without the material in the library the document's own copy is used.
        assert_eq!(params_for(&m, &BTreeMap::new(), P), own);
        // With it in the library, the library wins.
        let mut library = BTreeMap::new();
        library.insert(
            m.name.clone(),
            Params {
                sheet: (2150.0, 2440.0),
                kerf: 5.0,
                trim: 12.0,
            },
        );
        assert_eq!(
            params_for(&m, &library, P),
            Params {
                sheet: (2150.0, 2440.0),
                kerf: 5.0,
                trim: 12.0,
            }
        );
    }

    #[test]
    fn the_engine_argument_is_read_and_rejected() {
        assert_eq!(
            engine_arg(&serde_json::json!({})).unwrap(),
            Engine::Optimizer
        );
        assert_eq!(
            engine_arg(&serde_json::json!({"engine": "greedy"})).unwrap(),
            Engine::Greedy
        );
        assert_eq!(
            engine_arg(&serde_json::json!({"engine": "optimizer"})).unwrap(),
            Engine::Optimizer
        );
        assert!(engine_arg(&serde_json::json!({"engine": "nope"})).is_err());
    }
}
