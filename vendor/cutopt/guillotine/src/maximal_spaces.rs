//! Maximal empty-space search over guillotine blocks.
//!
//! First Rust adaptation of `BranchingSchemeMaximalSpaces`: it selects the
//! smallest free space, inserts a block at its bottom-left corner, splits the
//! space with a guillotine cut and keeps a beam of the best partial bins.
//! Blocks come from the ported `block` module and the cut tree is rebuilt by
//! the ported post-process.

use std::collections::HashSet;

use crate::block::{compute_blocks, Block, BlockParameters};
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::post_process::{build_guillotine_solution, ItemPlacement};
use crate::solution::Solution;
use crate::types::{Area, BinTypeId, CutOrientation, Depth, ItemPos, Length, Objective, Profit};

#[derive(Clone, Copy, Debug)]
struct Space {
    l: Length,
    b: Length,
    w: Length,
    h: Length,
    depth: Depth,
    orientation: CutOrientation,
}

impl Space {
    fn area(&self) -> Area {
        self.w * self.h
    }
}

#[derive(Clone, Copy, Debug)]
struct PlacedBlock {
    block_id: ItemPos,
    l: Length,
    b: Length,
}

#[derive(Clone)]
struct State<'a> {
    blocks: &'a [Block],
    block_depths: Vec<Depth>,
    spaces: Vec<Space>,
    placed: Vec<PlacedBlock>,
    remaining: Vec<ItemPos>,
    item_copies_in_bin: Vec<ItemPos>,
    resource_consumption: Vec<f64>,
    item_area: Area,
    profit: Profit,
    number_of_items: ItemPos,
}

/// Parameters of the maximal-spaces search.
#[derive(Clone, Debug)]
pub struct MaximalSpacesParameters {
    /// Number of states kept at each level.
    pub beam_width: usize,
    /// Maximum number of blocks generated per bin type.
    pub maximum_number_of_blocks: ItemPos,
    /// Time limit in seconds.
    pub time_limit: f64,
}

impl Default for MaximalSpacesParameters {
    fn default() -> Self {
        MaximalSpacesParameters {
            beam_width: 16,
            maximum_number_of_blocks: 500,
            time_limit: 10.0,
        }
    }
}

/// Optimize an instance with the maximal-spaces search.
pub fn optimize_maximal_spaces<'a>(
    instance: &'a Instance,
    parameters: &MaximalSpacesParameters,
) -> Result<Solution<'a>> {
    match instance.objective() {
        Objective::BinPacking
        | Objective::BinPackingWithLeftovers
        | Objective::BinPackingCuttingCost
        | Objective::Knapsack
        | Objective::KnapsackWithLeftovers
        | Objective::VariableSizedBinPacking
        | Objective::VariableSizedBinPackingWithLeftovers
        | Objective::VariableSizedBinPackingCuttingCost
        | Objective::Feasibility => {}
        objective => {
            return Err(Error::unsupported(format!(
                "maximal-spaces search does not support objective \"{}\"",
                objective
            )))
        }
    }
    let bin_type = instance.bin_type(0);
    let orientation = instance.parameters().first_stage_orientation;
    let variant_count = partition_variants(instance, bin_type, orientation, 128)
        .len()
        .max(1);
    let mut best: Option<Solution<'a>> = None;
    let mut last_error: Option<Error> = None;
    for variant in 0..variant_count {
        match optimize_with_variant(instance, parameters, variant) {
            Ok(solution) => {
                if best
                    .as_ref()
                    .map(|best| best.worse_than(&solution))
                    .unwrap_or(true)
                {
                    best = Some(solution);
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    best.ok_or_else(|| last_error.unwrap_or_else(|| Error::invalid("no feasible solution")))
}

fn optimize_with_variant<'a>(
    instance: &'a Instance,
    parameters: &MaximalSpacesParameters,
    variant: usize,
) -> Result<Solution<'a>> {
    let block_parameters = BlockParameters {
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
    };
    let blocks_per_bin = compute_blocks(instance, &block_parameters);

    let mut remaining: Vec<ItemPos> = instance
        .item_types()
        .iter()
        .map(|item_type| item_type.copies)
        .collect();
    let mut result = Solution::new(instance);

    let mut bin_type_order: Vec<BinTypeId> = (0..instance.number_of_bin_types()).collect();
    if matches!(
        instance.objective(),
        Objective::VariableSizedBinPacking | Objective::VariableSizedBinPackingWithLeftovers
    ) {
        bin_type_order.sort_by(|bin_type_id_1, bin_type_id_2| {
            let bin_type_1 = instance.bin_type(*bin_type_id_1);
            let bin_type_2 = instance.bin_type(*bin_type_id_2);
            let density_1 = bin_type_1.cost / bin_type_1.area() as f64;
            let density_2 = bin_type_2.cost / bin_type_2.area() as f64;
            density_1
                .partial_cmp(&density_2)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    for bin_type_id in bin_type_order {
        let blocks = &blocks_per_bin[bin_type_id as usize];
        let orientation = instance.parameters().first_stage_orientation;
        let variants =
            partition_variants(instance, instance.bin_type(bin_type_id), orientation, 128);
        let spaces = variants
            .get(variant)
            .or_else(|| variants.first())
            .cloned()
            .unwrap_or_default();
        for _ in 0..instance.bin_type(bin_type_id).copies {
            if remaining.iter().all(|&copies| copies == 0) {
                break;
            }
            let Some(state) = search_bin(
                instance,
                bin_type_id,
                blocks,
                &remaining,
                parameters,
                &spaces,
            ) else {
                break;
            };
            if state.placed.is_empty() {
                break;
            }

            let mut placements = Vec::new();
            for placed in &state.placed {
                expand_block(
                    instance,
                    blocks,
                    placed.block_id,
                    placed.l,
                    placed.b,
                    &mut placements,
                );
            }
            let bin_solution = build_guillotine_solution(instance, bin_type_id, &placements);
            let bin_solution = crate::post_process::minimize_number_of_stages(&bin_solution);
            if bin_solution.number_of_different_bins() == 0 {
                return Err(Error::invalid(
                    "maximal-spaces placements could not be rebuilt as a guillotine tree",
                ));
            }
            result.append_bin(&bin_solution, 0, 1);
            remaining = state.remaining;
        }
    }

    if !result.feasible() {
        // The placement rebuild can exceed the stage budget even when a
        // feasible guillotine tree exists. Fall back to the strip packing
        // heuristic, which builds a valid tree directly.
        let mut fallback: Option<Solution<'a>> = None;
        if let Ok(Some(strip_solution)) = crate::strip_packing::pack_strips(instance) {
            if strip_solution.feasible() && strip_solution.full() {
                fallback = Some(strip_solution);
            }
        }
        if let Ok(greedy_solution) = crate::heuristic::optimize_greedy(instance) {
            if greedy_solution.feasible() {
                let replace = fallback
                    .as_ref()
                    .map(|current| current.worse_than(&greedy_solution))
                    .unwrap_or(true);
                if replace {
                    fallback = Some(greedy_solution);
                }
            }
        }
        if let Some(fallback) = fallback {
            return Ok(fallback);
        }
        return Err(Error::invalid(
            "maximal-spaces search could not build a feasible solution",
        ));
    }
    Ok(result)
}

fn search_bin<'a>(
    instance: &Instance,
    bin_type_id: BinTypeId,
    blocks: &'a [Block],
    remaining: &[ItemPos],
    parameters: &MaximalSpacesParameters,
    spaces: &[Space],
) -> Option<State<'a>> {
    let bin_type = instance.bin_type(bin_type_id);
    let x_start = instance.x_start(bin_type);
    let y_start = instance.y_start(bin_type);
    let width = bin_type.rect.w - bin_type.right_trim - x_start;
    let height = bin_type.rect.h - bin_type.top_trim - y_start;
    if width <= 0 || height <= 0 {
        return None;
    }

    let block_depths: Vec<Depth> = (0..blocks.len())
        .map(|block_id| block_depth(instance, blocks, block_id as ItemPos))
        .collect();

    let root = State {
        blocks,
        block_depths,
        spaces: spaces.to_vec(),
        placed: Vec::new(),
        remaining: remaining.to_vec(),
        item_copies_in_bin: vec![0; instance.number_of_item_types() as usize],
        resource_consumption: vec![0.0; bin_type.number_of_resources() as usize],
        item_area: 0,
        profit: 0.0,
        number_of_items: 0,
    };

    let start = std::time::Instant::now();
    let mut beam = vec![root];
    let mut best: Option<State> = None;
    let mut seen: HashSet<Vec<ItemPos>> = HashSet::new();

    for _ in 0..256 {
        if start.elapsed().as_secs_f64() > parameters.time_limit {
            break;
        }
        let mut next = Vec::new();
        for state in &beam {
            if best
                .as_ref()
                .map(|current| score(state, instance) > score(current, instance))
                .unwrap_or(true)
            {
                best = Some(state.clone());
            }
            let children = expand(instance, bin_type_id, state);
            for child in &children {
                if best
                    .as_ref()
                    .map(|current| score(child, instance) > score(current, instance))
                    .unwrap_or(true)
                {
                    best = Some(child.clone());
                }
            }
            if !children.is_empty() {
                next.extend(children);
            }
        }
        if next.is_empty() {
            break;
        }
        next.sort_by(|state_1, state_2| {
            score(state_2, instance)
                .partial_cmp(&score(state_1, instance))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        next.retain(|state| seen.insert(state.remaining.clone()));
        next.truncate(parameters.beam_width);
        beam = next;
    }

    if best.is_none() {
        let mut fallback: Option<&State> = None;
        for state in &beam {
            if fallback
                .map(|current| score(state, instance) > score(current, instance))
                .unwrap_or(true)
            {
                fallback = Some(state);
            }
        }
        best = fallback.cloned();
    }
    best
}

/// Lexicographic score: packed area or profit first, then the value of the
/// leftover spaces for the leftover objectives.
fn score(state: &State, instance: &Instance) -> (Area, f64) {
    match instance.objective() {
        Objective::Knapsack => (0, state.profit),
        Objective::BinPackingWithLeftovers | Objective::VariableSizedBinPackingWithLeftovers => {
            let mut leftover_value = 0.0;
            for space in &state.spaces {
                leftover_value +=
                    crate::leftover::box_leftover_value([space.w as f64, space.h as f64]);
            }
            (state.item_area, leftover_value)
        }
        Objective::BinPackingCuttingCost | Objective::VariableSizedBinPackingCuttingCost => {
            (state.item_area, -(state.spaces.len() as f64))
        }
        _ => (state.item_area, 0.0),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Rect {
    l: Length,
    b: Length,
    r: Length,
    t: Length,
}

fn rect_intersects_defect(rect: Rect, defect: &crate::instance::Defect) -> bool {
    defect.left() < rect.r
        && rect.l < defect.right()
        && defect.bottom() < rect.t
        && rect.b < defect.top()
}

fn rect_split_choices(rect: Rect, bin_type: &crate::instance::BinType) -> Vec<[Rect; 2]> {
    let Some(defect) = bin_type
        .defects
        .iter()
        .find(|defect| rect_intersects_defect(rect, defect))
    else {
        return Vec::new();
    };
    let covered = defect.left() <= rect.l
        && defect.right() >= rect.r
        && defect.bottom() <= rect.b
        && defect.top() >= rect.t;
    if covered {
        return Vec::new();
    }
    let mut choices = Vec::new();
    if defect.left() > rect.l && defect.left() < rect.r {
        choices.push([
            Rect {
                l: rect.l,
                b: rect.b,
                r: defect.left(),
                t: rect.t,
            },
            Rect {
                l: defect.left(),
                b: rect.b,
                r: rect.r,
                t: rect.t,
            },
        ]);
    }
    if defect.right() > rect.l && defect.right() < rect.r {
        choices.push([
            Rect {
                l: rect.l,
                b: rect.b,
                r: defect.right(),
                t: rect.t,
            },
            Rect {
                l: defect.right(),
                b: rect.b,
                r: rect.r,
                t: rect.t,
            },
        ]);
    }
    if defect.bottom() > rect.b && defect.bottom() < rect.t {
        choices.push([
            Rect {
                l: rect.l,
                b: rect.b,
                r: rect.r,
                t: defect.bottom(),
            },
            Rect {
                l: rect.l,
                b: defect.bottom(),
                r: rect.r,
                t: rect.t,
            },
        ]);
    }
    if defect.top() > rect.b && defect.top() < rect.t {
        choices.push([
            Rect {
                l: rect.l,
                b: rect.b,
                r: rect.r,
                t: defect.top(),
            },
            Rect {
                l: rect.l,
                b: defect.top(),
                r: rect.r,
                t: rect.t,
            },
        ]);
    }
    choices
}

fn enumerate_partitions(
    rects: Vec<Rect>,
    bin_type: &crate::instance::BinType,
    variants: &mut Vec<Vec<Rect>>,
    seen: &mut std::collections::HashSet<Vec<Rect>>,
    limit: usize,
) {
    if variants.len() >= limit {
        return;
    }
    let Some(index) = rects.iter().position(|rect| {
        bin_type
            .defects
            .iter()
            .any(|defect| rect_intersects_defect(*rect, defect))
    }) else {
        let mut key = rects.clone();
        key.sort();
        if seen.insert(key) {
            variants.push(rects);
        }
        return;
    };
    let rect = rects[index];
    let choices = rect_split_choices(rect, bin_type);
    if choices.is_empty() {
        // The rectangle is entirely covered by a defect: drop it.
        let mut next = rects.clone();
        next.remove(index);
        enumerate_partitions(next, bin_type, variants, seen, limit);
        return;
    }
    for pair in choices {
        let mut next = rects.clone();
        next.remove(index);
        next.push(pair[0]);
        next.push(pair[1]);
        enumerate_partitions(next, bin_type, variants, seen, limit);
    }
}

fn partition_variants(
    instance: &Instance,
    bin_type: &crate::instance::BinType,
    orientation: CutOrientation,
    limit: usize,
) -> Vec<Vec<Space>> {
    let root = Rect {
        l: instance.x_start(bin_type),
        b: instance.y_start(bin_type),
        r: bin_type.rect.w - bin_type.right_trim,
        t: bin_type.rect.h - bin_type.top_trim,
    };
    let mut variants = Vec::new();
    let mut seen = std::collections::HashSet::new();
    enumerate_partitions(vec![root], bin_type, &mut variants, &mut seen, limit);
    variants
        .into_iter()
        .map(|rects| {
            rects
                .into_iter()
                .map(|rect| Space {
                    l: rect.l,
                    b: rect.b,
                    w: rect.r - rect.l,
                    h: rect.t - rect.b,
                    depth: 0,
                    orientation,
                })
                .collect()
        })
        .collect()
}

fn cut_is_vertical(depth: Depth, orientation: CutOrientation) -> bool {
    if orientation == CutOrientation::Horizontal {
        depth % 2 == 1
    } else {
        depth % 2 == 0
    }
}

fn expand<'a>(instance: &Instance, bin_type_id: BinTypeId, state: &State<'a>) -> Vec<State<'a>> {
    let cut_thickness = instance.parameters().cut_thickness;

    let mut selected: Option<usize> = None;
    let mut selected_area = Area::MAX;
    for (space_index, space) in state.spaces.iter().enumerate() {
        if space.area() >= selected_area {
            continue;
        }
        if state.blocks.iter().enumerate().any(|(block_id, block)| {
            block_fits(instance, bin_type_id, state, block, block_id, space)
        }) {
            selected = Some(space_index);
            selected_area = space.area();
        }
    }
    let Some(space_index) = selected else {
        return Vec::new();
    };
    let space = state.spaces[space_index];

    let generate_both = space.orientation == CutOrientation::Any;
    let generate_flipped =
        !generate_both && (space.depth as i64 + 3) <= instance.parameters().number_of_stages;

    let mut cut_orientations: Vec<(CutOrientation, bool)> = Vec::new();
    if generate_both {
        cut_orientations.push((CutOrientation::Vertical, false));
        cut_orientations.push((CutOrientation::Horizontal, false));
    } else {
        cut_orientations.push((space.orientation, false));
        if generate_flipped {
            cut_orientations.push((space.orientation, true));
        }
    }

    let mut children = Vec::new();
    for (block_id, block) in state.blocks.iter().enumerate() {
        if !block_fits(instance, bin_type_id, state, block, block_id, &space) {
            continue;
        }
        let insertion_consumption = insertion_consumption(instance, bin_type_id, state, block);
        for &(orientation, flip_first_cut) in &cut_orientations {
            let depth = space.depth + if flip_first_cut { 1 } else { 0 };
            let vertical_cut = cut_is_vertical(depth, orientation);

            let mut child = state.clone();
            child.spaces.swap_remove(space_index);
            child.placed.push(PlacedBlock {
                block_id: block_id as ItemPos,
                l: space.l,
                b: space.b,
            });
            for (item_type_id, copies) in &block.item_copies {
                child.remaining[*item_type_id as usize] -= copies;
            }
            let previous_consumption = child.resource_consumption.clone();
            for (resource_id, value) in insertion_consumption.iter().enumerate() {
                child.resource_consumption[resource_id] += value;
            }
            for (item_type_id, copies) in &block.item_copies {
                child.item_copies_in_bin[*item_type_id as usize] += copies;
            }
            child.item_area += block.item_area;
            let mut insertion_profit = block.item_profit;
            let bin_type = instance.bin_type(bin_type_id);
            for resource_id in 0..bin_type.number_of_resources() {
                let resource = bin_type.resource(resource_id);
                if resource.penalize
                    && !crate::types::strictly_greater_resource(
                        previous_consumption[resource_id as usize],
                        resource.capacity,
                        resource.tolerance,
                    )
                    && crate::types::strictly_greater_resource(
                        child.resource_consumption[resource_id as usize],
                        resource.capacity,
                        resource.tolerance,
                    )
                {
                    insertion_profit -= resource.penalty;
                }
            }
            child.profit += insertion_profit;
            child.number_of_items += block.number_of_items;

            let right_width = space.w - block.rect.w - cut_thickness;
            let top_height = space.h - block.rect.h - cut_thickness;
            if vertical_cut {
                if right_width > 0 {
                    child.spaces.push(Space {
                        l: space.l + block.rect.w + cut_thickness,
                        b: space.b,
                        w: right_width,
                        h: space.h,
                        depth: depth + 1,
                        orientation,
                    });
                }
                if top_height > 0 {
                    child.spaces.push(Space {
                        l: space.l,
                        b: space.b + block.rect.h + cut_thickness,
                        w: block.rect.w,
                        h: top_height,
                        depth: depth + 2,
                        orientation,
                    });
                }
            } else {
                if top_height > 0 {
                    child.spaces.push(Space {
                        l: space.l,
                        b: space.b + block.rect.h + cut_thickness,
                        w: space.w,
                        h: top_height,
                        depth: depth + 1,
                        orientation,
                    });
                }
                if right_width > 0 {
                    child.spaces.push(Space {
                        l: space.l + block.rect.w + cut_thickness,
                        b: space.b,
                        w: right_width,
                        h: block.rect.h,
                        depth: depth + 2,
                        orientation,
                    });
                }
            }
            children.push(child);
        }
    }
    children
}

fn block_fits(
    instance: &Instance,
    bin_type_id: BinTypeId,
    state: &State,
    block: &Block,
    block_id: usize,
    space: &Space,
) -> bool {
    if block.rect.w > space.w || block.rect.h > space.h {
        return false;
    }
    if !block
        .item_copies
        .iter()
        .all(|(item_type_id, copies)| state.remaining[*item_type_id as usize] >= *copies)
    {
        return false;
    }
    if !block_stack_ready(instance, state, block) {
        return false;
    }
    let parameters = instance.parameters();
    let allowed_stages = if parameters.cut_type == crate::types::CutType::NonExact
        || parameters.cut_type == crate::types::CutType::Roadef2018
    {
        parameters.number_of_stages + 1
    } else {
        parameters.number_of_stages
    };
    if space.depth as i64 + state.block_depths[block_id] as i64 > allowed_stages {
        return false;
    }
    let bin_type = instance.bin_type(bin_type_id);
    let insertion = insertion_consumption(instance, bin_type_id, state, block);
    (0..bin_type.number_of_resources()).all(|resource_id| {
        let resource = bin_type.resource(resource_id);
        resource.penalize
            || !crate::types::strictly_greater_resource(
                state.resource_consumption[resource_id as usize] + insertion[resource_id as usize],
                resource.capacity,
                resource.tolerance,
            )
    })
}

fn insertion_consumption(
    instance: &Instance,
    bin_type_id: BinTypeId,
    state: &State,
    block: &Block,
) -> Vec<f64> {
    let bin_type = instance.bin_type(bin_type_id);
    let mut consumption = vec![0.0; bin_type.number_of_resources() as usize];
    for (item_type_id, copies) in &block.item_copies {
        let item_type = instance.item_type(*item_type_id);
        for entry in &item_type.resources[0] {
            let schedule =
                &bin_type.resource(entry.resource_id).item_consumptions[entry.consumption_pos].1;
            if schedule.is_empty() {
                continue;
            }
            let start = state.item_copies_in_bin[*item_type_id as usize];
            for copy in 0..*copies {
                consumption[entry.resource_id as usize] +=
                    crate::types::schedule_consumption(schedule, start + copy);
            }
        }
    }
    consumption
}

/// Return `true` iff the block doesn't disturb the order of a stack.
fn block_stack_ready(instance: &Instance, state: &State, block: &Block) -> bool {
    let mut stacks: Vec<crate::types::StackId> = Vec::new();
    for (item_type_id, _) in &block.item_copies {
        let item_type = instance.item_type(*item_type_id);
        if stacks.contains(&item_type.stack_id) {
            // Several item types of the same stack in one block: the order of
            // their cut nodes isn't guaranteed, so keep the block out.
            return false;
        }
        stacks.push(item_type.stack_id);
        if item_type.stack_pos > 0 {
            let predecessor = instance.item(item_type.stack_id, item_type.stack_pos - 1);
            if state.remaining[predecessor as usize] > 0 {
                return false;
            }
        }
    }
    true
}

pub(crate) fn block_depth(instance: &Instance, blocks: &[Block], block_id: ItemPos) -> Depth {
    let block = &blocks[block_id as usize];
    if block.is_simple {
        let item_type = instance.item_type(block.item_type_id);
        let cut_thickness = instance.parameters().cut_thickness;
        let width = item_type.width(block.rotate);
        let height = item_type.height(block.rotate);
        let columns = (block.rect.w + cut_thickness) / (width + cut_thickness);
        let rows = (block.rect.h + cut_thickness) / (height + cut_thickness);
        return (columns > 1) as Depth + (rows > 1) as Depth;
    }
    let child_1 = block_depth(instance, blocks, block.child_1_id);
    let child_2 = block_depth(instance, blocks, block.child_2_id);
    1 + child_1.max(child_2)
}

pub(crate) fn expand_block(
    instance: &Instance,
    blocks: &[Block],
    block_id: ItemPos,
    x: Length,
    y: Length,
    placements: &mut Vec<ItemPlacement>,
) {
    let block = &blocks[block_id as usize];
    let cut_thickness = instance.parameters().cut_thickness;
    if block.is_simple {
        let item_type = instance.item_type(block.item_type_id);
        let width = item_type.width(block.rotate);
        let height = item_type.height(block.rotate);
        let columns = (block.rect.w + cut_thickness) / (width + cut_thickness);
        let rows = (block.rect.h + cut_thickness) / (height + cut_thickness);
        for row in 0..rows {
            for column in 0..columns {
                let l = x + column * (width + cut_thickness);
                let b = y + row * (height + cut_thickness);
                placements.push(ItemPlacement {
                    item_type_id: block.item_type_id,
                    l,
                    r: l + width,
                    b,
                    t: b + height,
                });
            }
        }
        return;
    }

    let child_1 = &blocks[block.child_1_id as usize];
    if block.cut_is_vertical {
        expand_block(instance, blocks, block.child_1_id, x, y, placements);
        expand_block(
            instance,
            blocks,
            block.child_2_id,
            x + child_1.rect.w + cut_thickness,
            y,
            placements,
        );
    } else {
        expand_block(instance, blocks, block.child_1_id, x, y, placements);
        expand_block(
            instance,
            blocks,
            block.child_2_id,
            x,
            y + child_1.rect.h + cut_thickness,
            placements,
        );
    }
}
