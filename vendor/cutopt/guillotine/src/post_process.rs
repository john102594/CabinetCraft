//! Post-processes of a solution: guillotine reconstruction, stage
//! minimization, subplate sorting and identical-bin grouping.
//!
//! Port of `rectangleguillotine/post_process.cpp`.

use std::cmp::Ordering;

use crate::error::Result;
use crate::instance::Instance;
use crate::solution::{Solution, SolutionBin, SolutionBuilder, SolutionNode};
use crate::types::{
    Area, BinPos, BinTypeId, CutOrientation, Depth, ItemTypeId, Length, NodeId, TrimType,
};

/// An item placed at a known position in a bin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemPlacement {
    pub item_type_id: ItemTypeId,
    pub l: Length,
    pub r: Length,
    pub b: Length,
    pub t: Length,
}

/// Criterion used to compare two subplates when sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortSubplatesCriterion {
    Length1,
    Length2,
    Waste,
    Density,
}

#[derive(Clone, Debug)]
struct CutGroup {
    cut_position: Length,
    items: Vec<ItemPlacement>,
}

/// Group identical bins of a solution together.
pub fn group_identical_bins<'a>(solution: &Solution<'a>) -> Solution<'a> {
    let instance = solution.instance();
    let mut result = Solution::new(instance);
    let mut groups: Vec<(BinPos, BinPos)> = Vec::new();

    for bin_pos in 0..solution.number_of_different_bins() {
        let bin = solution.bin(bin_pos);
        let mut found = false;
        for (group_pos, &(group_bin_pos, _)) in groups.iter().enumerate() {
            let group_bin = solution.bin(group_bin_pos);
            if group_bin.bin_type_id == bin.bin_type_id
                && group_bin.first_cut_orientation == bin.first_cut_orientation
                && group_bin.nodes == bin.nodes
            {
                groups[group_pos].1 += bin.copies;
                found = true;
                break;
            }
        }
        if !found {
            groups.push((bin_pos, bin.copies));
        }
    }

    for (bin_pos, copies) in groups {
        result.append_bin(solution, bin_pos, copies);
    }
    result
}

fn find_groups(items: &[ItemPlacement], is_vertical: bool, cut_thickness: Length) -> Vec<CutGroup> {
    let mut sorted_items = items.to_vec();
    if is_vertical {
        sorted_items.sort_by_key(|item_1| item_1.l);
    } else {
        sorted_items.sort_by_key(|item_1| item_1.b);
    }

    let mut groups: Vec<CutGroup> = Vec::new();
    let mut current_group = CutGroup {
        cut_position: -1,
        items: Vec::new(),
    };

    for item in sorted_items {
        let item_start = if is_vertical { item.l } else { item.b };
        let item_end = if is_vertical { item.r } else { item.t };

        if current_group.cut_position < 0 {
            current_group.items.push(item);
            current_group.cut_position = item_end;
        } else if item_start >= current_group.cut_position + cut_thickness {
            groups.push(current_group);
            current_group = CutGroup {
                cut_position: item_end,
                items: vec![item],
            };
        } else {
            current_group.items.push(item);
            if item_end > current_group.cut_position {
                current_group.cut_position = item_end;
            }
        }
    }

    if !current_group.items.is_empty() {
        groups.push(current_group);
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn build_region(
    instance: &Instance,
    l: Length,
    r: Length,
    b: Length,
    t: Length,
    items: &[ItemPlacement],
    depth: Depth,
    first_cut_orientation: CutOrientation,
    builder: &mut SolutionBuilder,
) -> Result<bool> {
    if items.is_empty() {
        return Ok(true);
    }

    if depth > 1 && items.len() == 1 {
        let item = &items[0];
        if item.l == l && item.r == r && item.b == b && item.t == t {
            builder.set_last_node_item(item.item_type_id)?;
            return Ok(true);
        }
    }

    let cut_thickness = instance.parameters().cut_thickness;
    let is_vertical = if first_cut_orientation == CutOrientation::Vertical {
        depth % 2 == 1
    } else {
        depth % 2 == 0
    };

    let mut groups = find_groups(items, is_vertical, cut_thickness);

    for group_pos in 0..groups.len().saturating_sub(1) {
        let next_group_start = if is_vertical {
            groups[group_pos + 1].items[0].l
        } else {
            groups[group_pos + 1].items[0].b
        };
        let gap = next_group_start - cut_thickness - groups[group_pos].cut_position;
        if gap > 0 && gap <= cut_thickness {
            groups[group_pos].cut_position = next_group_start - cut_thickness;
        }
    }

    let mut prev_pos = if is_vertical { l } else { b };

    for group in &groups {
        let group_start = if is_vertical {
            group.items[0].l
        } else {
            group.items[0].b
        };

        if group_start - cut_thickness > prev_pos {
            builder.add_node(depth, group_start - cut_thickness)?;
            prev_pos = group_start;
        }
        if group_start > prev_pos {
            return Ok(false);
        }

        builder.add_node(depth, group.cut_position)?;

        let (sub_l, sub_r, sub_b, sub_t) = if is_vertical {
            (prev_pos, group.cut_position, b, t)
        } else {
            (l, r, prev_pos, group.cut_position)
        };

        if !build_region(
            instance,
            sub_l,
            sub_r,
            sub_b,
            sub_t,
            &group.items,
            depth + 1,
            first_cut_orientation,
            builder,
        )? {
            return Ok(false);
        }

        prev_pos = group.cut_position + cut_thickness;
    }

    Ok(true)
}

fn try_build<'a>(
    instance: &'a Instance,
    bin_type_id: BinTypeId,
    item_placements: &[ItemPlacement],
    first_cut_orientation: CutOrientation,
) -> Result<Option<Solution<'a>>> {
    let bin_type = instance.bin_type(bin_type_id);

    let l = if bin_type.left_trim_type == TrimType::Hard {
        bin_type.left_trim
    } else {
        0
    };
    let r = bin_type.rect.w
        - if bin_type.right_trim_type == TrimType::Hard {
            bin_type.right_trim
        } else {
            0
        };
    let b = if bin_type.bottom_trim_type == TrimType::Hard {
        bin_type.bottom_trim
    } else {
        0
    };
    let t = bin_type.rect.h
        - if bin_type.top_trim_type == TrimType::Hard {
            bin_type.top_trim
        } else {
            0
        };

    let mut builder = SolutionBuilder::new(instance);
    builder.add_bin(bin_type_id, 1, first_cut_orientation)?;

    if !item_placements.is_empty()
        && !build_region(
            instance,
            l,
            r,
            b,
            t,
            item_placements,
            1,
            first_cut_orientation,
            &mut builder,
        )?
    {
        return Ok(None);
    }

    Ok(Some(builder.build()?))
}

/// Build every valid minimal-stage guillotine solution for the placements.
pub fn build_guillotine_solutions<'a>(
    instance: &'a Instance,
    bin_type_id: BinTypeId,
    item_placements: &[ItemPlacement],
) -> Vec<Solution<'a>> {
    let mut solutions = Vec::new();
    let first_stage_orientation = instance.parameters().first_stage_orientation;

    let mut try_orientation = |orientation: CutOrientation| {
        if let Ok(Some(solution)) = try_build(instance, bin_type_id, item_placements, orientation) {
            solutions.push(solution);
        }
    };

    match first_stage_orientation {
        CutOrientation::Vertical => try_orientation(CutOrientation::Vertical),
        CutOrientation::Horizontal => try_orientation(CutOrientation::Horizontal),
        CutOrientation::Any => {
            try_orientation(CutOrientation::Vertical);
            try_orientation(CutOrientation::Horizontal);
        }
    }

    solutions
}

/// Build the minimal-stage guillotine solution for the placements.
pub fn build_guillotine_solution<'a>(
    instance: &'a Instance,
    bin_type_id: BinTypeId,
    item_placements: &[ItemPlacement],
) -> Solution<'a> {
    let solutions = build_guillotine_solutions(instance, bin_type_id, item_placements);

    if solutions.is_empty() {
        return Solution::new(instance);
    }
    if solutions.len() == 1 {
        return solutions.into_iter().next().unwrap();
    }

    let stages_0 = solutions[0].number_of_stages();
    let stages_1 = solutions[1].number_of_stages();
    if stages_0 <= stages_1 {
        solutions.into_iter().next().unwrap()
    } else {
        solutions.into_iter().nth(1).unwrap()
    }
}

/// Recompute a solution with a minimum number of stages.
pub fn minimize_number_of_stages<'a>(solution: &Solution<'a>) -> Solution<'a> {
    let instance = solution.instance();
    let mut result = Solution::new(instance);

    for bin_pos in 0..solution.number_of_different_bins() {
        let bin = solution.bin(bin_pos);
        let mut item_placements = Vec::new();
        for node in &bin.nodes {
            if node.f != -1 && node.item_type_id >= 0 {
                item_placements.push(ItemPlacement {
                    item_type_id: node.item_type_id,
                    l: node.l,
                    r: node.r,
                    b: node.b,
                    t: node.t,
                });
            }
        }

        let bin_solution = build_guillotine_solution(instance, bin.bin_type_id, &item_placements);
        if bin_solution.number_of_different_bins() > 0 {
            result.append_bin(&bin_solution, 0, bin.copies);
        } else {
            result.append_bin(solution, bin_pos, bin.copies);
        }
    }

    result.normalize_residual();
    result
}

#[derive(Clone, Copy, Debug, Default)]
struct NodeLengths {
    length_1: Length,
    length_2: Length,
    waste: Area,
    area: Area,
}

fn compute_node_lengths(solution: &Solution, bin_pos: BinPos) -> Vec<NodeLengths> {
    let bin = solution.bin(bin_pos);
    let nodes = &bin.nodes;
    let mut result = vec![NodeLengths::default(); nodes.len()];
    let first_cut_orientation = bin.first_cut_orientation;

    for node_id in (0..nodes.len()).rev() {
        let node = &nodes[node_id];
        result[node_id].area = (node.r - node.l) * (node.t - node.b);

        let is_vertical = if first_cut_orientation == CutOrientation::Vertical {
            node.d % 2 == 1
        } else {
            node.d % 2 == 0
        };

        if node.item_type_id >= 0 {
            if is_vertical {
                result[node_id].length_1 = node.r - node.l;
                result[node_id].length_2 = node.t - node.b;
            } else {
                result[node_id].length_1 = node.t - node.b;
                result[node_id].length_2 = node.r - node.l;
            }
        } else if node.item_type_id == -2 {
            for &child_id in &node.children {
                result[node_id].length_1 = result[node_id]
                    .length_1
                    .max(result[child_id as usize].length_2);
                result[node_id].length_2 += result[child_id as usize].length_1;
                result[node_id].waste += result[child_id as usize].waste;
            }
        } else {
            result[node_id].waste = (node.r - node.l) * (node.t - node.b);
        }
    }

    result
}

fn mul_less(a: i64, b: i64, c: i64, d: i64) -> bool {
    (a as i128) * (b as i128) < (c as i128) * (d as i128)
}

fn sort_node_subtrees(
    node_id: NodeId,
    nodes: &[SolutionNode],
    children: &mut [Vec<NodeId>],
    node_lengths: &[NodeLengths],
    criteria: &[SortSubplatesCriterion],
) {
    let kids = std::mem::take(&mut children[node_id as usize]);
    let mut content_kids: Vec<NodeId> = kids
        .into_iter()
        .filter(|kid| {
            let item_type_id = nodes[*kid as usize].item_type_id;
            item_type_id != -1 && item_type_id != -3
        })
        .collect();

    if content_kids.len() >= 2 {
        content_kids.sort_by(|&a, &b| {
            let la = node_lengths[a as usize];
            let lb = node_lengths[b as usize];
            for criterion in criteria {
                match criterion {
                    SortSubplatesCriterion::Length1 => {
                        if la.length_1 != lb.length_1 {
                            return lb.length_1.cmp(&la.length_1);
                        }
                    }
                    SortSubplatesCriterion::Length2 => {
                        if la.length_2 != lb.length_2 {
                            return lb.length_2.cmp(&la.length_2);
                        }
                    }
                    SortSubplatesCriterion::Waste => {
                        if la.waste != lb.waste {
                            return la.waste.cmp(&lb.waste);
                        }
                    }
                    SortSubplatesCriterion::Density => {
                        if mul_less(la.waste, lb.area, lb.waste, la.area) {
                            return Ordering::Less;
                        }
                        if mul_less(lb.waste, la.area, la.waste, lb.area) {
                            return Ordering::Greater;
                        }
                    }
                }
            }
            Ordering::Equal
        });
    }

    children[node_id as usize] = content_kids.clone();

    for kid in content_kids {
        sort_node_subtrees(kid, nodes, children, node_lengths, criteria);
    }
}

#[allow(clippy::too_many_arguments)]
fn replay_group(
    siblings: &[NodeId],
    depth: Depth,
    cut_start: Length,
    perp_start: Length,
    nodes: &[SolutionNode],
    children: &[Vec<NodeId>],
    first_cut_orientation: CutOrientation,
    cut_thickness: Length,
    builder: &mut SolutionBuilder,
) -> Result<()> {
    let is_vertical_cut = if first_cut_orientation == CutOrientation::Vertical {
        depth % 2 == 1
    } else {
        depth % 2 == 0
    };

    let mut current = cut_start;
    for &kid in siblings {
        let node = &nodes[kid as usize];
        let span = if is_vertical_cut {
            node.r - node.l
        } else {
            node.t - node.b
        };
        let cut_pos = current + span;
        builder.add_node(depth, cut_pos)?;
        if node.item_type_id >= 0 {
            builder.set_last_node_item(node.item_type_id)?;
        }
        replay_group(
            &children[kid as usize],
            depth + 1,
            perp_start,
            current,
            nodes,
            children,
            first_cut_orientation,
            cut_thickness,
            builder,
        )?;
        current = cut_pos + cut_thickness;
    }
    Ok(())
}

/// Sort the children of each subplate in the cut tree by item-content size.
pub fn sort_subplates<'a>(
    solution: &Solution<'a>,
    criteria: &[SortSubplatesCriterion],
) -> Result<Solution<'a>> {
    let instance = solution.instance();
    let cut_thickness = instance.parameters().cut_thickness;
    let mut result = Solution::new(instance);

    for bin_pos in 0..solution.number_of_different_bins() {
        let bin: &SolutionBin = solution.bin(bin_pos);
        let nodes = &bin.nodes;
        let mut children: Vec<Vec<NodeId>> = vec![Vec::new(); nodes.len()];
        for node_id in 0..nodes.len() {
            if nodes[node_id].f >= 0 {
                children[nodes[node_id].f as usize].push(node_id as NodeId);
            }
        }

        let node_lengths = compute_node_lengths(solution, bin_pos);
        sort_node_subtrees(0, nodes, &mut children, &node_lengths, criteria);

        let effective_root_id = nodes
            .iter()
            .position(|node| node.d == 0 && node.f >= 0)
            .unwrap_or(0);
        let effective_root = &nodes[effective_root_id];
        let first_is_vertical = bin.first_cut_orientation == CutOrientation::Vertical;
        let cut_start = if first_is_vertical {
            effective_root.l
        } else {
            effective_root.b
        };
        let perp_start = if first_is_vertical {
            effective_root.b
        } else {
            effective_root.l
        };

        let mut builder = SolutionBuilder::new(instance);
        builder.add_bin(bin.bin_type_id, 1, bin.first_cut_orientation)?;
        replay_group(
            &children[effective_root_id],
            1,
            cut_start,
            perp_start,
            nodes,
            &children,
            bin.first_cut_orientation,
            cut_thickness,
            &mut builder,
        )?;
        let built = builder.build()?;
        result.append_bin(&built, 0, bin.copies);
    }

    Ok(result)
}
