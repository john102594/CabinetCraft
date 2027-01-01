//! Shared flow for CLI and window: open a model (Bazis `.b3d`, our `.cabprt`, legacy `.dcraft` or a
//! `.cabprj` project), nest by material and build documents.

use std::collections::BTreeMap;
use std::path::Path;

use crate::design::{self, Part, Project};
use crate::nest::{Engine, Item, Layout, Params};
use crate::panel::{self, Panel, Side, material_name};
use crate::report::{self, Card, Label};

/// Opened model.
#[derive(Clone)]
pub struct Job {
    /// Order name (from the file name).
    pub name: String,
    pub panels: Vec<Panel>,
    /// Bazis panels with an unparsed contour.
    pub skipped: Vec<String>,
    /// Hardware from the Bazis model: (name, quantity).
    pub hardware: Vec<(String, usize)>,
    /// Fastener holes of the Bazis model that landed in no panel.
    pub holes_lost: usize,
    /// Our own part, if a `.cabprt` (or legacy `.dcraft`) is open: sheet sizes and coefficients come from it.
    pub project: Option<Project>,
    /// The project document when the job came from a `.cabprj`: instances, walls and floors keep
    /// their identity for exports even though `project` is the flattened cut/part view.
    pub assembly: Option<crate::assembly::Assembly>,
    /// Bazis model blocks and each panel's block (in `panels` order) — for import into our project.
    pub blocks: Vec<panel::BlockInfo>,
    pub panel_block: Vec<Option<usize>>,
}

impl Job {
    pub fn open(path: &Path) -> Result<Job, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if crate::design::is_part_file(path) {
            let text =
                String::from_utf8(data).map_err(|_| format!("{}: not UTF-8", path.display()))?;
            Ok(Job::from_project(Project::load(&text)?))
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(crate::design::PROJECT_EXT))
        {
            let text =
                String::from_utf8(data).map_err(|_| format!("{}: not UTF-8", path.display()))?;
            let mut assembly = crate::assembly::Assembly::load(&text)?;
            assembly.set_base_dir(path.parent().map(std::path::Path::to_path_buf));
            let part_name = if assembly.name.is_empty() {
                name
            } else {
                assembly.name.clone()
            };
            let mut job = Job::from_project(assembly.to_part_project(&part_name)?);
            job.assembly = Some(assembly);
            Ok(job)
        } else {
            let file = crate::b3d::parse(&data).map_err(|e| format!("{}: {e}", path.display()))?;
            let ex = panel::panels(&file);
            Ok(Job {
                name,
                panels: ex.panels,
                skipped: ex.skipped,
                hardware: panel::hardware(&file),
                holes_lost: ex.holes_lost,
                project: None,
                assembly: None,
                blocks: ex.blocks,
                panel_block: ex.panel_block,
            })
        }
    }

    pub fn from_project(p: Project) -> Job {
        let panels = design::build(&p)
            .map(|parts| parts.into_iter().map(|x| x.panel).collect())
            .unwrap_or_default();
        let hardware = design::hardware(&p).unwrap_or_default();
        Job {
            name: p.name.clone(),
            panels,
            skipped: Vec::new(),
            hardware,
            holes_lost: 0,
            project: Some(p),
            assembly: None,
            blocks: Vec::new(),
            panel_block: Vec::new(),
        }
    }

    /// Job for a project document: the flattened part view plus the assembly for exports.
    pub fn from_assembly(assembly: crate::assembly::Assembly) -> Result<Job, String> {
        let name = if assembly.name.is_empty() {
            "Project".to_string()
        } else {
            assembly.name.clone()
        };
        let mut job = Job::from_project(assembly.to_part_project(&name)?);
        job.assembly = Some(assembly);
        Ok(job)
    }

    /// Bazis model as our project: panels with exact placement, Bazis blocks as blocks.
    pub fn import(&self) -> Project {
        design::import(&self.name, &self.panels, &self.blocks, &self.panel_block)
    }

    fn material(&self, full: &str) -> Option<&design::Material> {
        let name = material_name(full);
        self.project
            .as_ref()?
            .materials
            .iter()
            .find(|m| m.name == name)
    }

    /// Sheet size: from the project material, otherwise `default`.
    pub fn sheet(&self, full: &str, default: (f64, f64)) -> (f64, f64) {
        self.material(full).map_or(default, |m| m.sheet)
    }

    /// Material nesting parameters: the material library wins when it has the material,
    /// otherwise the project's own copy; `default` fills whatever is left unset.
    pub fn params(&self, full: &str, default: Params) -> Params {
        match self.material(full) {
            Some(m) => crate::cut::params_for(m, &crate::cut::library_sheets(default), default),
            None => default,
        }
    }

    /// Usage coefficient: from the project material, otherwise `default`.
    pub fn coef(&self, full: &str, default: f64) -> f64 {
        self.material(full).map_or(default, |m| m.coef)
    }

    /// Cost estimate: panels and edge banding with coefficients (`default` if the project has none), then hardware in pieces.
    pub fn estimate(&self, default: f64) -> Vec<panel::MaterialRow> {
        self.estimate_by(|m| self.coef(m, default))
    }

    /// The estimate with a factor per material (the CLI's `--coef` overrides the project's).
    pub fn estimate_by(&self, coef: impl Fn(&str) -> f64) -> Vec<panel::MaterialRow> {
        let mut rows = panel::materials(&self.panels, coef);
        rows.extend(self.hardware.iter().map(|(n, q)| panel::MaterialRow {
            material: n.clone(),
            unit: "pcs",
            coef: 1.0,
            qty: *q as f64,
            net: *q as f64,
            price: 0.0,
            weight: 0.0,
        }));
        // Prices and weights come from our own project (a Bazis model has none).
        if let Some(p) = &self.project {
            for r in &mut rows {
                match r.unit {
                    "m²" => {
                        if let Some(m) = p
                            .materials
                            .iter()
                            .find(|m| design::full(&m.name, &m.article) == r.material)
                        {
                            r.price = m.price;
                            r.weight = r.net * m.weight;
                        }
                    }
                    "m" => {
                        if let Some(e) = p
                            .edges
                            .iter()
                            .find(|e| design::full(&e.name, &e.article) == r.material)
                        {
                            r.price = e.price;
                        }
                    }
                    "pcs" => {
                        r.price = p.def(&r.material).map_or_else(
                            |_| design::hardware_catalog::price_for(&r.material),
                            |d| d.price,
                        )
                    }
                    _ => r.price = p.def(&r.material).map_or(0.0, |d| d.price),
                }
            }
        }
        rows
    }

    /// Part number: position from the model, or the sequence number if there is none.
    pub fn number(&self, i: usize) -> String {
        let pos = self.panels[i].pos.trim();
        if pos.is_empty() {
            (i + 1).to_string()
        } else {
            pos.to_string()
        }
    }
}

/// Parts placed in space — for the front view.
/// Our own project is rebuilt; for a Bazis model the panel bounding boxes are used.
pub fn parts(job: &Job) -> Result<Vec<Part>, String> {
    if let Some(p) = &job.project {
        return design::build(p);
    }
    Ok(job
        .panels
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let (lo, hi) = p.bounds()?;
            // Imported Bazis boards are addressed by their own position number (ArtPos).
            let key = format!(
                "bazis:{}",
                if p.pos.is_empty() {
                    (i + 1).to_string()
                } else {
                    p.pos.clone()
                }
            );
            Some(Part {
                owner: 0,
                id: 0,
                key,
                kind: design::guess_kind(p),
                panel: p.clone(),
                origin: lo,
                size: std::array::from_fn(|i| hi[i] - lo[i]),
            })
        })
        .collect())
}

/// Nesting of one material.
pub struct MaterialCut {
    pub material: String,
    pub params: Params,
    pub layout: Layout,
    /// Engine that produced the layout.
    pub engine: Engine,
}

/// Nesting separately per material and thickness. `params` — parameters for a material.
pub fn cut(job: &Job, params: impl Fn(&str) -> Params) -> Vec<MaterialCut> {
    cut_with(Engine::default(), job, params)
}

/// Nesting separately per material and thickness with `engine`.
pub fn cut_with(engine: Engine, job: &Job, params: impl Fn(&str) -> Params) -> Vec<MaterialCut> {
    let mut groups: BTreeMap<(String, i64), Vec<usize>> = BTreeMap::new();
    for (i, p) in job.panels.iter().enumerate() {
        groups
            .entry((p.material.clone(), (p.thickness * 100.0).round() as i64))
            .or_default()
            .push(i);
    }
    groups
        .into_iter()
        .map(|((material, _), ids)| {
            let items: Vec<Item> = ids
                .iter()
                .map(|&i| {
                    let p = &job.panels[i];
                    let (length, width) = p.cut_size();
                    Item {
                        id: i,
                        length,
                        width,
                        grain: p.grain(),
                    }
                })
                .collect();
            let params = params(&material);
            let nested = crate::nest_opt::nest_with(engine, &items, &params);
            MaterialCut {
                material,
                params,
                layout: nested.layout,
                engine: nested.engine,
            }
        })
        .collect()
}

pub fn label(job: &Job, id: usize) -> Label {
    let p = &job.panels[id];
    let has = |sd| p.edges.iter().any(|e| p.side(e) == sd && e.thickness > 0.0);
    Label {
        num: job.number(id),
        // The model keeps the part name; the map shows it in the language of the document.
        name: crate::i18n::t(&p.name),
        size: p.cut_size(),
        edges: [has(Side::L1), has(Side::L2), has(Side::W1), has(Side::W2)],
    }
}

/// Cutting maps for all materials (SVG pages).
pub fn cards(job: &Job, cuts: &[MaterialCut]) -> Vec<String> {
    let mut out = Vec::new();
    for c in cuts {
        let title = material_name(&c.material);
        for (k, s) in c.layout.sheets.iter().enumerate() {
            let card = Card {
                order: &job.name,
                material: title,
                index: k + 1,
                total: c.layout.sheets.len(),
            };
            out.push(report::card_svg(&card, s, &c.params, |id| label(job, id)));
        }
    }
    out
}

/// Document for printing: maps and “Panels for production”.
pub fn document(job: &Job, cuts: &[MaterialCut]) -> String {
    let rows = panel::spec(&job.panels);
    let prod = report::production_html(&job.name, &rows, |r| {
        job.panels
            .iter()
            .position(|p| p == &r.panel)
            .map(|i| job.number(i))
            .unwrap_or_default()
    });
    report::document_html(&job.name, &cards(job, cuts), &prod)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn open_reads_an_assembly_project() {
        let dir = std::env::temp_dir().join(format!("cabinetcraft-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let part_path = dir.join("base.cabprt");
        let mut s = design::Session::new(Project::new("Base"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Board"}),
        )
        .unwrap();
        crate::write(&part_path, s.project.save()).unwrap();

        let mut assembly = crate::assembly::Assembly::new("Kitchen", "Test");
        assembly
            .add(&part_path, Some("Base"), [0.0; 3], 0.0)
            .unwrap();
        let project_path = dir.join("kitchen.cabprj");
        crate::write(&project_path, assembly.save()).unwrap();

        let job = Job::open(&project_path).unwrap();
        assert_eq!(job.name, "Kitchen");
        assert!(!job.panels.is_empty());
        assert!(job.project.is_some());

        // The commands behind spec, smeta, cut, raskroy, check, obj and drawings all read this job.
        assert!(
            panel::spec(&job.panels)
                .iter()
                .any(|r| r.panel.name == crate::i18n::t("Left side")),
            "spec and raskroy see the built panels"
        );
        assert!(!job.estimate(1.2).is_empty(), "smeta has rows");
        assert!(
            !parts(&job).unwrap().is_empty(),
            "check and obj build the parts"
        );
        let cuts = cut(&job, |m| {
            job.params(
                m,
                Params {
                    sheet: (2800.0, 2070.0),
                    kerf: 4.0,
                    trim: 10.0,
                },
            )
        });
        assert!(
            !cuts.is_empty() && cuts.iter().all(|c| !c.layout.sheets.is_empty()),
            "cut nests the project"
        );
        assert!(
            !cards(&job, &cuts).is_empty(),
            "drawings and cut PDFs have pages"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn material_cut_params_override_defaults() {
        let mut s = design::Session::new(Project::new("t"));
        s.execute(
            "material.add",
            &json!({"name": "Countertop", "thickness": 38, "sheet": [3050, 600], "trim": 0}),
        )
        .unwrap();
        s.execute(
            "material.add",
            &json!({"name": "Chipboard", "thickness": 16}),
        )
        .unwrap();
        s.execute(
            "countertop.add",
            &json!({"material": "Countertop", "length": 1400, "depth": 600}),
        )
        .unwrap();
        let job = Job::from_project(s.project);
        let d = Params {
            sheet: (2800.0, 2070.0),
            kerf: 4.0,
            trim: 10.0,
        };
        assert_eq!(
            job.params("Countertop", d),
            Params {
                sheet: (3050.0, 600.0),
                kerf: 4.0,
                trim: 0.0
            }
        );
        assert_eq!(job.params("Chipboard", d), d);
        // A countertop spanning the full sheet width fits, since there is no trim.
        let cuts = cut(&job, |m| job.params(m, d));
        assert!(cuts[0].layout.too_big.is_empty());
    }
}
