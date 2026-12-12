//! Repack the strips of the strip-packing heuristic with a MILP.
//!
//! Phase 2 of the sequential-strips idea: the strips produced by
//! `pack_strips` become items of a one-dimensional bin packing model solved
//! by HiGHS, and each resulting bin is rebuilt as a guillotine tree.

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::lp::{LinearProgram, LpStatus};
use crate::post_process::{build_guillotine_solution, ItemPlacement};
use crate::solution::{Solution, SolutionNode};
use crate::strip_packing::pack_strips;
use crate::types::{CutOrientation, Length, Objective};

/// Parameters of the MILP strip repacking.
#[derive(Clone, Debug)]
pub struct LpStripsParameters {
    pub time_limit: f64,
}

impl Default for LpStripsParameters {
    fn default() -> Self {
        LpStripsParameters { time_limit: 10.0 }
    }
}

struct Strip {
    /// Extent along the first-stage axis.
    width: Length,
    /// Coordinate of the strip start along the first-stage axis.
    origin: Length,
    items: Vec<ItemPlacement>,
}

/// Repack the strips of `pack_strips` into fewer bins with a MILP.
pub fn optimize_lp_strips<'a>(
    instance: &'a Instance,
    parameters: &LpStripsParameters,
) -> Result<Solution<'a>> {
    if instance.objective() != Objective::BinPacking {
        return Err(Error::unsupported("lp-strips only supports bin packing"));
    }
    if instance.number_of_bin_types() != 1 {
        return Err(Error::unsupported("lp-strips only supports one bin type"));
    }
    let initial =
        pack_strips(instance)?.ok_or_else(|| Error::invalid("strip packing heuristic failed"))?;
    let bin_type = instance.bin_type(0);
    let orientation = initial.bin(0).first_cut_orientation;
    let vertical = orientation == CutOrientation::Vertical;
    let capacity = if vertical {
        bin_type.rect.w - bin_type.right_trim - instance.x_start(bin_type)
    } else {
        bin_type.rect.h - bin_type.top_trim - instance.y_start(bin_type)
    };
    let start = if vertical {
        instance.x_start(bin_type)
    } else {
        instance.y_start(bin_type)
    };
    let cut_thickness = instance.parameters().cut_thickness;

    let mut strips = Vec::new();
    for bin_pos in 0..initial.number_of_different_bins() {
        let bin = initial.bin(bin_pos);
        let content = bin
            .nodes
            .iter()
            .position(|node| node.d == 0 && node.f >= 0)
            .unwrap_or(0);
        for &child in &bin.nodes[content].children {
            let node = &bin.nodes[child as usize];
            if node.d != 1 {
                continue;
            }
            let mut items = Vec::new();
            collect_items(&bin.nodes, child, &mut items);
            if items.is_empty() {
                continue;
            }
            strips.push(Strip {
                width: if vertical {
                    node.r - node.l
                } else {
                    node.t - node.b
                },
                origin: if vertical { node.l } else { node.b },
                items,
            });
        }
    }
    if strips.is_empty() {
        return Err(Error::invalid("no strips to repack"));
    }

    let number_of_strips = strips.len();
    let maximum_number_of_bins = number_of_strips;
    let mut lp = LinearProgram::new();
    let bins: Vec<_> = (0..maximum_number_of_bins)
        .map(|_| lp.add_integer_variable(1.0, 0.0, 1.0))
        .collect();
    let assignments: Vec<Vec<_>> = (0..number_of_strips)
        .map(|_| {
            (0..maximum_number_of_bins)
                .map(|_| lp.add_integer_variable(0.0, 0.0, 1.0))
                .collect()
        })
        .collect();
    for assignment in &assignments {
        let coefficients: Vec<_> = assignment.iter().map(|variable| (*variable, 1.0)).collect();
        lp.add_constraint(&coefficients, 1.0, 1.0);
    }
    let padded_capacity = (capacity + cut_thickness) as f64;
    for bin_id in 0..maximum_number_of_bins {
        let mut coefficients = Vec::with_capacity(number_of_strips + 1);
        for (strip_id, strip) in strips.iter().enumerate() {
            coefficients.push((
                assignments[strip_id][bin_id],
                (strip.width + cut_thickness) as f64,
            ));
        }
        coefficients.push((bins[bin_id], -padded_capacity));
        lp.add_constraint(&coefficients, f64::NEG_INFINITY, 0.0);
    }

    let solution = lp.solve(false, Some(parameters.time_limit));
    if solution.status != LpStatus::Optimal {
        return Err(Error::invalid("strip repacking MILP has no solution"));
    }

    let mut result = Solution::new(instance);
    for bin_id in 0..maximum_number_of_bins {
        if solution.values[bins[bin_id].index()].round() < 0.5 {
            continue;
        }
        let mut offset = start;
        let mut placements = Vec::new();
        for (strip_id, strip) in strips.iter().enumerate() {
            if solution.values[assignments[strip_id][bin_id].index()].round() < 0.5 {
                continue;
            }
            let delta = offset - strip.origin;
            for item in &strip.items {
                placements.push(ItemPlacement {
                    item_type_id: item.item_type_id,
                    l: if vertical { item.l + delta } else { item.l },
                    r: if vertical { item.r + delta } else { item.r },
                    b: if vertical { item.b } else { item.b + delta },
                    t: if vertical { item.t } else { item.t + delta },
                });
            }
            offset += strip.width + cut_thickness;
        }
        if placements.is_empty() {
            continue;
        }
        let bin_solution = build_guillotine_solution(instance, 0, &placements);
        if bin_solution.number_of_different_bins() == 0 {
            return Err(Error::invalid(
                "repacked strips could not be rebuilt as a guillotine tree",
            ));
        }
        result.append_bin(&bin_solution, 0, 1);
    }
    if result.number_of_bins() == 0 || !result.full() || !result.feasible() {
        return Err(Error::invalid("repacked strips are not feasible"));
    }
    Ok(result)
}

fn collect_items(nodes: &[SolutionNode], node_id: i64, items: &mut Vec<ItemPlacement>) {
    let node = &nodes[node_id as usize];
    if node.item_type_id >= 0 {
        items.push(ItemPlacement {
            item_type_id: node.item_type_id,
            l: node.l,
            r: node.r,
            b: node.b,
            t: node.t,
        });
        return;
    }
    for &child in &node.children {
        collect_items(nodes, child, items);
    }
}
