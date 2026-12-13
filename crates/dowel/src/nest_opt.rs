//! Cutting optimizer adapter.
//!
//! [`crate::nest`] nests with a greedy guillotine heuristic; this module runs the vendored
//! `guillotine` optimizer on the same parts and converts its cut tree back into a [`Layout`],
//! keeping every convention of the greedy engine: coordinates are absolute on the sheet (the
//! trim margin included), [`Placed::rotated`] tells whether the part length runs across the
//! sheet width, and parts that do not fit a clean sheet are reported in [`Layout::too_big`].
//!
//! The engine works with integer lengths, so sizes are rounded to whole millimetres: parts and
//! the kerf round up, the sheet and its trim round down, which never gives a part more room
//! than it really has.

use guillotine::{
    CutOrientation, CutType, InstanceBuilder, LeftoverRules, Objective, OptimizationMode,
    OptimizeParameters, TrimType,
};

use crate::nest::{Cut, Engine, Item, Layout, Params, Placed, Rect, Sheet, nest};

/// Wall-clock budget, in seconds.
///
/// The deterministic mode finishes as soon as its queue is exhausted; this cap only stops the
/// pathological instance that would otherwise keep a core busy for minutes. It is not the effort
/// knob — the queue size is.
pub const TIME_LIMIT: f64 = 10.0;

/// Tree-search queue: the effort knob. The engine default is 2048; see the note in `optimize`.
pub const QUEUE_SIZE: i64 = 64;

/// Reusable-leftover rules of the shop: a long strip and a square panel are worth keeping.
///
/// The same rules the manual CutOptimazing runs pass with `--leftover-rules`.
pub const LEFTOVER_RULES: &str = r#"{
  "rules": [
    {"name": "tira larga", "min_width": 70, "min_length": 1000, "value_per_m2": 1.0},
    {"name": "cuadro", "min_width": 250, "min_length": 250, "value_per_m2": 0.8}
  ]
}"#;

/// Nests `items` on sheets of `p` with the optimizer.
///
/// Fails when the engine cannot place every part; the caller decides whether to fall back to
/// the greedy engine. Parts that do not fit a clean sheet are never handed to the engine: it
/// rejects an instance with an unplaceable part as a whole.
pub fn optimize(items: &[Item], p: &Params) -> Result<Layout, String> {
    if !p.is_valid() {
        return Err(
            "the sheet must have a positive size and the kerf and trim cannot be negative"
                .to_string(),
        );
    }
    let sheet = (down(p.sheet.0), down(p.sheet.1));
    let trim = up(p.trim);
    let kerf = up(p.kerf);
    let usable = (sheet.0 - 2 * trim, sheet.1 - 2 * trim);

    let mut too_big = Vec::new();
    // (index in `items`, length, width, grain)
    let mut kept: Vec<(usize, i64, i64, bool)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let (w, h) = (up(it.length), up(it.width));
        // A part without a size cannot be cut, and the engine would reject the whole board.
        let fits = w > 0
            && h > 0
            && usable.0 > 0
            && usable.1 > 0
            && if it.grain {
                w <= usable.0 && h <= usable.1
            } else {
                (w <= usable.0 && h <= usable.1) || (h <= usable.0 && w <= usable.1)
            };
        if fits {
            kept.push((i, w, h, it.grain));
        } else {
            too_big.push(it.id);
        }
    }

    let mut layout = Layout {
        sheets: Vec::new(),
        too_big,
    };
    if kept.is_empty() {
        return Ok(layout);
    }

    let mut builder = InstanceBuilder::new();
    // The same setup as the manual CutOptimazing runs: pack on the fewest sheets, then value the
    // offcuts by depth with the shop's reusable-leftover rules.
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_leftover_value_type(guillotine::LeftoverValueType::Depth);
    match LeftoverRules::from_json_str(LEFTOVER_RULES) {
        Ok(rules) => builder.set_leftover_rules(Some(rules)),
        Err(e) => return Err(e.to_string()),
    }
    builder.set_number_of_stages(3);
    builder.set_cut_type(CutType::NonExact);
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let bin = builder
        .add_bin_type(sheet.0, sheet.1)
        .map_err(|e| e.to_string())?;
    // `-1` — as many sheets as the parts need.
    builder
        .set_bin_type_copies(bin, -1)
        .map_err(|e| e.to_string())?;
    builder
        .add_trims(
            bin,
            trim,
            TrimType::Hard,
            trim,
            TrimType::Hard,
            trim,
            TrimType::Hard,
            trim,
            TrimType::Hard,
        )
        .map_err(|e| e.to_string())?;
    builder.set_cut_thickness(kerf);
    for &(_, w, h, oriented) in &kept {
        builder
            .add_item_type(w, h, oriented)
            .map_err(|e| e.to_string())?;
    }
    let instance = builder.build().map_err(|e| e.to_string())?;

    // Tree search only, like `--algorithm tree-search`: the other algorithms are slower and the
    // manual runs showed no better sheets. The engine's anytime mode keeps the queue growing
    // until the wall clock runs out — 30 s of work for a 36-part cabinet — so the deterministic
    // mode is used with a fixed queue: it stops as soon as the work is done.
    let parameters = OptimizeParameters {
        optimization_mode: OptimizationMode::NotAnytimeDeterministic,
        time_limit: TIME_LIMIT,
        verbosity_level: 0,
        use_tree_search: true,
        use_maximal_spaces: false,
        use_greedy: false,
        use_dp: false,
        use_lp: false,
        use_sequential_strips: false,
        use_svc: false,
        use_hypergraph: false,
        use_dichotomic_search: false,
        not_anytime_tree_search_queue_size: QUEUE_SIZE,
        ..Default::default()
    };

    let output = guillotine::optimize(&instance, &parameters).map_err(|e| e.to_string())?;
    if output.is_proven_infeasible {
        return Err("the engine proved the instance infeasible".to_string());
    }
    let solution = output.solution_pool.best();
    if !solution.feasible() {
        return Err("the engine returned an infeasible solution".to_string());
    }

    let mut seen = vec![false; kept.len()];
    for bin in solution.bins() {
        let mut parts = Vec::new();
        let mut free = Vec::new();
        let cuts = cuts_of(bin);
        for node in &bin.nodes {
            if node.f == -1 {
                continue; // The sheet itself.
            }
            if node.item_type_id >= 0 {
                let Some(&(i, w, h, oriented)) = kept.get(node.item_type_id as usize) else {
                    return Err(format!(
                        "the engine placed an unknown part type {}",
                        node.item_type_id
                    ));
                };
                seen[node.item_type_id as usize] = true;
                let (nw, nh) = (node.r - node.l, node.t - node.b);
                let rotated = if nw == w && nh == h {
                    false
                } else if !oriented && nw == h && nh == w {
                    true
                } else {
                    return Err(format!(
                        "part {} was placed as {nw}x{nh}, which is neither {w}x{h} nor rotated",
                        items[i].id
                    ));
                };
                parts.push(Placed {
                    id: items[i].id,
                    x: node.l as f64,
                    y: node.b as f64,
                    w: nw as f64,
                    h: nh as f64,
                    rotated,
                });
            } else if node.children.is_empty()
                && (node.item_type_id == -1 || node.item_type_id == -3)
            {
                // A waste or residual leaf. The hard trims are waste nodes in the margins, so
                // the rectangle is clipped to the usable area.
                let (x, y) = (node.l.max(trim), node.b.max(trim));
                let (r, t) = (node.r.min(sheet.0 - trim), node.t.min(sheet.1 - trim));
                if r > x && t > y {
                    free.push(Rect {
                        x: x as f64,
                        y: y as f64,
                        w: (r - x) as f64,
                        h: (t - y) as f64,
                    });
                }
            }
        }
        for _ in 0..bin.copies {
            layout.sheets.push(Sheet {
                parts: parts.clone(),
                free: free.clone(),
                cuts: cuts.clone(),
            });
        }
    }

    if let Some(i) = seen.iter().position(|&s| !s) {
        return Err(format!(
            "the engine did not place part {}",
            items[kept[i].0].id
        ));
    }
    Ok(layout)
}

/// A layout together with the engine that produced it.
#[derive(Debug, Clone, PartialEq)]
pub struct Nested {
    pub layout: Layout,
    pub engine: Engine,
}

/// Guillotine cuts of a solved bin, in cutting order.
///
/// A cut node (`item_type_id == -2`) is a strip or a block whose children are laid along one
/// axis: every boundary between two consecutive children is one cut, drawn in the middle of the
/// kerf that separates them. The walk is depth first — a region is cut before the strips it
/// produces — so the order is the order a shop follows at the saw.
fn cuts_of(bin: &guillotine::SolutionBin) -> Vec<Cut> {
    let mut out: Vec<Cut> = Vec::new();
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        let Some(node) = bin.nodes.get(i) else {
            continue;
        };
        if node.item_type_id == -2 && node.children.len() >= 2 {
            let kids: Vec<&guillotine::SolutionNode> = node
                .children
                .iter()
                .filter_map(|&c| bin.nodes.get(c as usize))
                .collect();
            for pair in kids.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if a.l == b.l && a.r == b.r {
                    // Stacked children: a horizontal cut between them.
                    let y = (a.t + b.b) as f64 / 2.0;
                    out.push(Cut {
                        x1: a.l as f64,
                        y1: y,
                        x2: a.r as f64,
                        y2: y,
                        order: 0,
                    });
                } else if a.b == b.b && a.t == b.t {
                    // Side-by-side children: a vertical cut between them.
                    let x = (a.r + b.l) as f64 / 2.0;
                    out.push(Cut {
                        x1: x,
                        y1: a.b as f64,
                        x2: x,
                        y2: a.t as f64,
                        order: 0,
                    });
                }
            }
        }
        // Depth first, children in order: push them reversed for the stack.
        for &c in node.children.iter().rev() {
            stack.push(c as usize);
        }
    }
    for (i, cut) in out.iter_mut().enumerate() {
        cut.order = i as u32 + 1;
    }
    out
}

/// Nests `items` with `engine`.
///
/// The optimizer is the method; the greedy heuristic is only the fallback when the optimizer
/// cannot place every part, so a part is never lost. [`Nested::engine`] reports which engine
/// produced the layout that was kept.
pub fn nest_with(engine: Engine, items: &[Item], p: &Params) -> Nested {
    // A negative kerf or trim — a bad stored material, a caller that did not validate — would
    // make either engine overlap parts or place them outside the sheet.
    let p = &Params {
        sheet: (p.sheet.0.max(0.0), p.sheet.1.max(0.0)),
        kerf: p.kerf.max(0.0),
        trim: p.trim.max(0.0),
    };
    if engine == Engine::Optimizer
        && let Ok(layout) = optimize(items, p)
    {
        return Nested {
            layout,
            engine: Engine::Optimizer,
        };
    }
    Nested {
        layout: nest(items, p),
        engine: Engine::Greedy,
    }
}

/// Millimetres, rounded up — a part or a kerf never gets less room than it needs.
fn up(v: f64) -> i64 {
    let r = v.round();
    if (v - r).abs() < 1e-6 {
        r as i64
    } else {
        v.ceil() as i64
    }
}

/// Millimetres, rounded down — a sheet or a trim never offers more room than it has.
fn down(v: f64) -> i64 {
    let r = v.round();
    if (v - r).abs() < 1e-6 {
        r as i64
    } else {
        v.floor() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nest::nest;

    const P: Params = Params {
        sheet: (2800.0, 2070.0),
        kerf: 4.0,
        trim: 10.0,
    };

    fn item(id: usize, l: f64, w: f64, grain: bool) -> Item {
        Item {
            id,
            length: l,
            width: w,
            grain,
        }
    }

    fn check(items: &[Item], lay: &Layout, p: &Params) {
        let placed: usize = lay.sheets.iter().map(|s| s.parts.len()).sum();
        assert_eq!(
            placed + lay.too_big.len(),
            items.len(),
            "every part is either placed or in too_big"
        );
        for s in &lay.sheets {
            for (i, a) in s.parts.iter().enumerate() {
                assert!(a.x >= p.trim - 1e-9 && a.y >= p.trim - 1e-9);
                assert!(
                    a.x + a.w <= p.sheet.0 - p.trim + 1e-9
                        && a.y + a.h <= p.sheet.1 - p.trim + 1e-9
                );
                let it = items.iter().find(|it| it.id == a.id).unwrap();
                if it.grain {
                    assert!(!a.rotated, "a part with grain is rotated");
                }
                for b in &s.parts[i + 1..] {
                    let apart = a.x + a.w + p.kerf <= b.x + 1e-9
                        || b.x + b.w + p.kerf <= a.x + 1e-9
                        || a.y + a.h + p.kerf <= b.y + 1e-9
                        || b.y + b.h + p.kerf <= a.y + 1e-9;
                    assert!(
                        apart,
                        "parts {} and {} are closer than the kerf",
                        a.id, b.id
                    );
                }
            }
            for f in &s.free {
                assert!(f.w > 0.0 && f.h > 0.0);
                assert!(f.x >= p.trim - 1e-9 && f.y >= p.trim - 1e-9);
                assert!(
                    f.x + f.w <= p.sheet.0 - p.trim + 1e-9
                        && f.y + f.h <= p.sheet.1 - p.trim + 1e-9
                );
            }
            // Cuts are drawn inside the usable area, one axis each, numbered 1..N in order.
            for (i, c) in s.cuts.iter().enumerate() {
                assert_eq!(c.order, i as u32 + 1);
                assert!(
                    c.x1 == c.x2 || c.y1 == c.y2,
                    "a cut is horizontal or vertical"
                );
                assert!(c.x1.min(c.x2) >= p.trim - 1e-9 && c.y1.min(c.y2) >= p.trim - 1e-9);
                assert!(
                    c.x1.max(c.x2) <= p.sheet.0 - p.trim + 1e-9
                        && c.y1.max(c.y2) <= p.sheet.1 - p.trim + 1e-9
                );
            }
        }
    }

    fn wardrobe() -> Vec<Item> {
        [
            (1868.0, 513.0, true),
            (1868.0, 513.0, true),
            (1868.0, 513.0, true),
            (1868.0, 513.0, true),
            (1075.0, 513.0, true),
            (1075.0, 513.0, true),
            (337.0, 513.0, false),
            (337.0, 513.0, false),
            (484.0, 153.0, false),
            (484.0, 153.0, false),
            (279.0, 153.0, false),
            (279.0, 153.0, false),
        ]
        .iter()
        .enumerate()
        .map(|(i, &(l, w, g))| item(i, l, w, g))
        .collect()
    }

    #[test]
    fn wardrobe_parts() {
        let items = wardrobe();
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert!(lay.too_big.is_empty());
        assert!(
            lay.sheets.len() <= nest(&items, &P).sheets.len(),
            "the optimizer is worse than the greedy engine"
        );
        // The cut sequence is what the shop follows at the saw.
        assert!(lay.sheets.iter().all(|s| !s.cuts.is_empty()));
    }

    #[test]
    fn oversize_is_reported_not_lost() {
        let items = [
            item(0, 3000.0, 100.0, true),
            item(1, 100.0, 2790.0, true),
            item(2, 2000.0, 100.0, false),
        ];
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert_eq!(lay.too_big, vec![0, 1]);
    }

    #[test]
    fn grain_blocks_rotation() {
        // 2060 is wider than the usable width (2050): the part fits only turned by 90°.
        let items = [item(0, 100.0, 2060.0, true)];
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert_eq!(lay.too_big, vec![0]);

        let items = [item(0, 100.0, 2060.0, false)];
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert!(lay.sheets[0].parts[0].rotated);
    }

    #[test]
    fn a_negative_kerf_or_trim_never_overlaps_or_leaves_the_sheet() {
        let items = [item(0, 400.0, 400.0, false), item(1, 400.0, 400.0, false)];
        for bad in [
            Params {
                sheet: (1000.0, 1000.0),
                kerf: -50.0,
                trim: 10.0,
            },
            Params {
                sheet: (1000.0, 1000.0),
                kerf: 4.0,
                trim: -20.0,
            },
            Params {
                sheet: (0.0, 1000.0),
                kerf: 4.0,
                trim: 10.0,
            },
        ] {
            assert!(optimize(&items, &bad).is_err());
            let clean = Params {
                sheet: (bad.sheet.0.max(0.0), bad.sheet.1.max(0.0)),
                kerf: bad.kerf.max(0.0),
                trim: bad.trim.max(0.0),
            };
            let nested = nest_with(Engine::Optimizer, &items, &bad);
            check(&items, &nested.layout, &clean);
        }
    }

    #[test]
    fn a_part_without_a_size_is_reported_not_lost() {
        let items = [item(0, 400.0, 400.0, false), item(1, 0.0, 300.0, false)];
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert_eq!(lay.too_big, vec![1]);
    }

    #[test]
    fn no_parts_is_an_empty_layout() {
        let lay = optimize(&[], &P).unwrap();
        assert!(lay.sheets.is_empty() && lay.too_big.is_empty());
    }

    #[test]
    fn the_engine_choice_is_honoured() {
        let items = wardrobe();
        let greedy = nest_with(Engine::Greedy, &items, &P);
        assert_eq!(greedy.engine, Engine::Greedy);
        assert_eq!(greedy.layout, nest(&items, &P));

        let best = nest_with(Engine::Optimizer, &items, &P);
        check(&items, &best.layout, &P);
        assert_eq!(best.engine, Engine::Optimizer);
    }

    #[test]
    fn the_same_input_gives_the_same_layout() {
        let items = wardrobe();
        assert_eq!(optimize(&items, &P).unwrap(), optimize(&items, &P).unwrap());
    }

    #[test]
    fn many_parts_spill_to_new_sheets() {
        let items: Vec<_> = (0..40).map(|i| item(i, 700.0, 500.0, i % 2 == 0)).collect();
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        assert!(
            lay.sheets.len() <= nest(&items, &P).sheets.len(),
            "the optimizer is worse than the greedy engine"
        );
    }

    #[test]
    fn fractional_sizes_round_up() {
        let items = [item(0, 440.5, 100.25, false)];
        let lay = optimize(&items, &P).unwrap();
        check(&items, &lay, &P);
        let placed = &lay.sheets[0].parts[0];
        let (l, w) = if placed.rotated {
            (placed.h, placed.w)
        } else {
            (placed.w, placed.h)
        };
        assert!(l >= 440.5 && w >= 100.25, "{l}x{w}");
    }
}
