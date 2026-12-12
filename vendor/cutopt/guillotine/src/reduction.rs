//! Instance reduction.
//!
//! Port of `packingsolver/rectangleguillotine/reduction.cpp`: redundant
//! rotations, negative-profit trimming, dominated item and bin types,
//! dimension lifting, dedicated bins (full-bin items and perfect pairs),
//! identical-item merging, the reduced-instance construction and
//! `unreduce_solution`.

use crate::builder::InstanceBuilder;
use crate::error::{Error, Result};
use crate::instance::{BinType, Instance, ItemType};
use crate::solution::{Solution, SolutionBuilder, SolutionNode};
use crate::types::{
    is_variable_sized_bin_packing, strictly_greater_resource, BinPos, BinTypeId, Counter,
    CutOrientation, CutType, Depth, ItemPos, ItemTypeId, Length, Objective, Profit, Rectangle,
    ResourceId, SolutionNodeId, StackId,
};

/// Parameters of the reduction.
#[derive(Clone, Debug)]
pub struct ReductionParameters {
    pub reduce: bool,
    pub remove_redundant_rotations: bool,
    pub remove_negative_profit_items: bool,
    pub merge_identical_items: bool,
    pub lift_item_dimensions: bool,
    pub remove_dominated_items: bool,
    pub remove_dominated_bin_types: bool,
    pub reduce_full_bin_items: bool,
    pub reduce_perfect_pairs: bool,
}

impl Default for ReductionParameters {
    fn default() -> Self {
        ReductionParameters {
            reduce: true,
            remove_redundant_rotations: true,
            remove_negative_profit_items: true,
            merge_identical_items: true,
            lift_item_dimensions: true,
            remove_dominated_items: true,
            remove_dominated_bin_types: true,
            reduce_full_bin_items: true,
            reduce_perfect_pairs: true,
        }
    }
}

#[derive(Clone, Debug)]
struct ReductionItemType {
    removed: bool,
    merged_into: ItemTypeId,
    rect: Rectangle,
    swapped: bool,
    oriented: bool,
    copies: ItemPos,
}

#[derive(Clone, Copy, Debug)]
struct OriginRun {
    item_type_id: ItemTypeId,
    count: ItemPos,
}

#[derive(Clone, Copy, Debug)]
struct FullBinItem {
    item_type_id: ItemTypeId,
    copies: ItemPos,
}

#[derive(Clone, Copy, Debug)]
struct PerfectPair {
    item_type_id_1: ItemTypeId,
    item_type_id_2: ItemTypeId,
    axis: i32,
    copies: ItemPos,
}

/// Reduced instance of a `rectangleguillotine` instance.
pub struct Reduction<'a> {
    original_instance: &'a Instance,
    instance: Instance,
    reduced_rects: Vec<Rectangle>,
    swapped_item_types: Vec<bool>,
    reduced_to_original_bin_type_id: Vec<BinTypeId>,
    full_bin_items: Vec<FullBinItem>,
    perfect_pairs: Vec<PerfectPair>,
    proven_infeasible: bool,
    reduced_item_origin_runs: Vec<Vec<OriginRun>>,
}

impl<'a> Reduction<'a> {
    /// Build the reduced instance.
    pub fn new(original: &'a Instance, parameters: &ReductionParameters) -> Result<Self> {
        let mut items: Vec<ReductionItemType> = original
            .item_types()
            .iter()
            .map(|item_type| ReductionItemType {
                removed: false,
                merged_into: -1,
                rect: item_type.rect,
                swapped: false,
                oriented: item_type.oriented,
                copies: item_type.copies,
            })
            .collect();

        let mut reduction = Reduction {
            original_instance: original,
            instance: original.clone(),
            reduced_rects: Vec::new(),
            swapped_item_types: Vec::new(),
            reduced_to_original_bin_type_id: Vec::new(),
            full_bin_items: Vec::new(),
            perfect_pairs: Vec::new(),
            proven_infeasible: false,
            reduced_item_origin_runs: Vec::new(),
        };

        if parameters.reduce {
            if parameters.remove_redundant_rotations {
                remove_redundant_rotations(original, &mut items);
            }
            if parameters.remove_negative_profit_items
                && remove_negative_profit_items_applies(original)
            {
                remove_negative_profit_items(original, &mut items);
            }
            if parameters.remove_dominated_items && remove_dominated_items_applies(original) {
                remove_dominated_items(original, &mut items);
            }
            if parameters.lift_item_dimensions && lift_item_dimensions_applies(original) {
                lift_item_dimensions(original, &mut items);
            }
            if full_bin_reduction_applies(original) {
                loop {
                    let mut found = false;
                    if parameters.reduce_full_bin_items {
                        found |= reduction.reduce_full_bin_items(&mut items);
                    }
                    if parameters.reduce_perfect_pairs {
                        found |= reduction.reduce_perfect_pairs(&mut items);
                    }
                    if !found {
                        break;
                    }
                }
            }
            if parameters.merge_identical_items {
                merge_identical_items(original, &mut items);
            }
        }

        reduction.reduced_rects = items.iter().map(|item| item.rect).collect();
        reduction.swapped_item_types = items.iter().map(|item| item.swapped).collect();

        let bin_type_removed = if parameters.reduce
            && parameters.remove_dominated_bin_types
            && remove_dominated_bin_types_applies(original)
        {
            compute_dominated_bin_types(original)
        } else {
            vec![false; original.number_of_bin_types() as usize]
        };

        reduction.instance = reduction.reduction_to_instance(&items, &bin_type_removed)?;
        Ok(reduction)
    }

    /// Reduced instance.
    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// Number of dedicated bins, left out of the reduced instance.
    pub fn number_of_dedicated_bins(&self) -> BinPos {
        let mut total = 0;
        for item in &self.full_bin_items {
            total += item.copies;
        }
        for pair in &self.perfect_pairs {
            total += pair.copies;
        }
        total
    }

    /// `true` iff the reduction itself proves the instance infeasible.
    pub fn proven_infeasible(&self) -> bool {
        self.proven_infeasible
    }

    fn effective_copies_min(
        &self,
        items: &[ReductionItemType],
        item_type_id: ItemTypeId,
    ) -> ItemPos {
        effective_copies_min(self.original_instance, items, item_type_id)
    }

    fn reduction_to_instance(
        &mut self,
        items: &[ReductionItemType],
        bin_type_removed: &[bool],
    ) -> Result<Instance> {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(self.original_instance.objective());
        builder.set_knapsack_goal(self.original_instance.knapsack_goal());
        builder.set_knapsack_cutoff(self.original_instance.knapsack_cutoff());
        builder.set_parameters(self.original_instance.parameters().clone());

        let mut original_to_reduced_bin_type_id: Vec<BinTypeId> =
            vec![-1; self.original_instance.number_of_bin_types() as usize];
        self.reduced_to_original_bin_type_id.clear();
        for bin_type_id in 0..self.original_instance.number_of_bin_types() {
            if bin_type_removed
                .get(bin_type_id as usize)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let bin_type = self.original_instance.bin_type(bin_type_id);
            let new_bin_type_id = builder.add_bin_type_from(bin_type)?;
            original_to_reduced_bin_type_id[bin_type_id as usize] = new_bin_type_id;
            self.reduced_to_original_bin_type_id.push(bin_type_id);

            let number_of_dedicated_bins = self.number_of_dedicated_bins();
            if number_of_dedicated_bins > 0 {
                let copies =
                    self.original_instance.bin_type(bin_type_id).copies - number_of_dedicated_bins;
                if copies > 0 {
                    builder.set_bin_type_copies(new_bin_type_id, copies)?;
                } else {
                    let remaining_items = items.iter().any(|item| item.copies > 0);
                    if remaining_items {
                        self.proven_infeasible = true;
                    }
                }
            }
        }

        // Renumber the remaining stacks consecutively.
        let mut stack_ids: Vec<StackId> =
            vec![-1; self.original_instance.number_of_stacks() as usize];
        let mut number_of_stacks: StackId = 0;
        for item_type_id in 0..self.original_instance.number_of_item_types() {
            if items[item_type_id as usize].removed {
                continue;
            }
            let stack_id = self.original_instance.item_type(item_type_id).stack_id;
            if stack_ids[stack_id as usize] == -1 {
                stack_ids[stack_id as usize] = number_of_stacks;
                number_of_stacks += 1;
            }
        }

        self.reduced_item_origin_runs.clear();
        for item_type_id in 0..self.original_instance.number_of_item_types() {
            let item = &items[item_type_id as usize];
            if item.removed {
                continue;
            }

            let mut origin_runs: Vec<OriginRun> = Vec::new();
            let mut total_copies = item.copies;
            let mut total_copies_min = self.effective_copies_min(items, item_type_id);
            if item.copies > 0 {
                origin_runs.push(OriginRun {
                    item_type_id,
                    count: item.copies,
                });
            }
            for other_item_type_id in 0..self.original_instance.number_of_item_types() {
                let other = &items[other_item_type_id as usize];
                if other.merged_into != item_type_id {
                    continue;
                }
                total_copies += other.copies;
                total_copies_min += self.effective_copies_min(items, other_item_type_id);
                if other.copies > 0 {
                    origin_runs.push(OriginRun {
                        item_type_id: other_item_type_id,
                        count: other.copies,
                    });
                }
            }

            let original_item_type = self.original_instance.item_type(item_type_id);
            let unchanged = item.rect == original_item_type.rect
                && item.oriented == original_item_type.oriented;
            let new_item_type_id = if unchanged {
                builder.add_item_type_from(
                    self.original_instance,
                    item_type_id,
                    &original_to_reduced_bin_type_id,
                )?
            } else {
                let new_item_type_id =
                    builder.add_item_type(item.rect.w, item.rect.h, item.oriented)?;
                builder.set_item_type_profit(new_item_type_id, original_item_type.profit)?;
                for (original_bin_type_id, new_bin_type_id) in
                    original_to_reduced_bin_type_id.iter().enumerate()
                {
                    if *new_bin_type_id < 0 {
                        continue;
                    }
                    for consumption in &original_item_type.resources[original_bin_type_id] {
                        let schedule = &self
                            .original_instance
                            .bin_type(original_bin_type_id as BinTypeId)
                            .resource(consumption.resource_id)
                            .item_consumptions[consumption.consumption_pos]
                            .1;
                        builder.add_resource_consumption(
                            *new_bin_type_id,
                            consumption.resource_id,
                            new_item_type_id,
                            schedule.clone(),
                        )?;
                    }
                }
                new_item_type_id
            };

            let original_stack_id = original_item_type.stack_id;
            builder
                .set_item_type_stack_id(new_item_type_id, stack_ids[original_stack_id as usize])?;
            builder.set_item_type_copies(new_item_type_id, total_copies)?;
            builder.set_item_type_copies_min(new_item_type_id, total_copies_min)?;
            self.reduced_item_origin_runs.push(origin_runs);
        }

        builder.build()
    }

    fn shrunk_bin(&self, items: &[ReductionItemType]) -> Rectangle {
        let bin_type = self.original_instance.bin_type(0);
        let cut_thickness = self.original_instance.parameters().cut_thickness;
        Rectangle {
            w: max_achievable_dimension_sum(
                self.original_instance,
                items,
                bin_type.rect.w + cut_thickness,
                0,
                cut_thickness,
                -1,
            ),
            h: max_achievable_dimension_sum(
                self.original_instance,
                items,
                bin_type.rect.h + cut_thickness,
                1,
                cut_thickness,
                -1,
            ),
        }
    }

    fn true_rect(&self, item_type_id: ItemTypeId) -> Rectangle {
        let mut rect = self.original_instance.item_type(item_type_id).rect;
        if self.swapped_item_types[item_type_id as usize] {
            std::mem::swap(&mut rect.w, &mut rect.h);
        }
        rect
    }

    fn reduce_full_bin_items(&mut self, items: &mut [ReductionItemType]) -> bool {
        let bin_type = self.original_instance.bin_type(0);
        let cut_thickness = self.original_instance.parameters().cut_thickness;
        let mut found = false;
        for item_type_id in 0..items.len() {
            let item = &items[item_type_id];
            if item.removed || item.copies == 0 {
                continue;
            }
            let original_item_type = self.original_instance.item_type(item_type_id as ItemTypeId);
            if original_item_type.copies_fixed > 0 {
                continue;
            }
            if self
                .original_instance
                .stack_size(original_item_type.stack_id)
                != original_item_type.copies
            {
                continue;
            }
            let bin = self.shrunk_bin(items);
            let matches = (item.rect.w + cut_thickness == bin.w
                && item.rect.h + cut_thickness == bin.h)
                || (!item.oriented
                    && item.rect.h + cut_thickness == bin.w
                    && item.rect.w + cut_thickness == bin.h);
            if !matches {
                continue;
            }
            if self.number_of_dedicated_bins() + item.copies > bin_type.copies {
                continue;
            }
            self.full_bin_items.push(FullBinItem {
                item_type_id: item_type_id as ItemTypeId,
                copies: item.copies,
            });
            items[item_type_id].copies = 0;
            items[item_type_id].removed = true;
            found = true;
        }
        found
    }

    fn reduce_perfect_pairs(&mut self, items: &mut [ReductionItemType]) -> bool {
        let bin_type = self.original_instance.bin_type(0);
        let parameters = self.original_instance.parameters();
        let cut_thickness = parameters.cut_thickness;
        let first_cut_orientation = if parameters.first_stage_orientation == CutOrientation::Any {
            CutOrientation::Vertical
        } else {
            parameters.first_stage_orientation
        };
        let maximum_depth: Depth = if parameters.cut_type == CutType::Exact {
            parameters.number_of_stages
        } else {
            parameters.number_of_stages + 1
        } as Depth;

        let item_ok = |items: &[ReductionItemType], item_type_id: ItemTypeId| -> bool {
            let item = &items[item_type_id as usize];
            let original_item_type = self.original_instance.item_type(item_type_id);
            !item.removed
                && item.copies > 0
                && item.oriented
                && original_item_type.copies_fixed == 0
                && self
                    .original_instance
                    .stack_size(original_item_type.stack_id)
                    == original_item_type.copies
        };

        let mut found = false;
        for item_type_id_1 in 0..items.len() {
            if !item_ok(items, item_type_id_1 as ItemTypeId) {
                continue;
            }
            for item_type_id_2 in item_type_id_1..items.len() {
                if !item_ok(items, item_type_id_2 as ItemTypeId) {
                    continue;
                }
                if item_type_id_2 == item_type_id_1 && items[item_type_id_1].copies < 2 {
                    continue;
                }

                let bin = self.shrunk_bin(items);
                let mut pair_axis: i32 = -1;
                let item_1 = &items[item_type_id_1];
                let item_2 = &items[item_type_id_2];
                if item_1.rect.h + cut_thickness == bin.h
                    && item_2.rect.h + cut_thickness == bin.h
                    && item_1.rect.w + cut_thickness + item_2.rect.w + cut_thickness == bin.w
                {
                    pair_axis = 0;
                } else if item_1.rect.w + cut_thickness == bin.w
                    && item_2.rect.w + cut_thickness == bin.w
                    && item_1.rect.h + cut_thickness + item_2.rect.h + cut_thickness == bin.h
                {
                    pair_axis = 1;
                }
                if pair_axis == -1 {
                    continue;
                }

                if delimited_along_x(first_cut_orientation, 1) != (pair_axis == 0) {
                    let mut rect_1 = self
                        .original_instance
                        .item_type(item_type_id_1 as ItemTypeId)
                        .rect;
                    let mut rect_2 = self
                        .original_instance
                        .item_type(item_type_id_2 as ItemTypeId)
                        .rect;
                    if item_1.swapped {
                        std::mem::swap(&mut rect_1.w, &mut rect_1.h);
                    }
                    if item_2.swapped {
                        std::mem::swap(&mut rect_2.w, &mut rect_2.h);
                    }
                    let length_1 = if pair_axis == 0 { rect_1.h } else { rect_1.w };
                    let length_2 = if pair_axis == 0 { rect_2.h } else { rect_2.w };
                    if length_1 != length_2 && maximum_depth < 3 {
                        continue;
                    }
                }

                let copies = if item_type_id_2 == item_type_id_1 {
                    items[item_type_id_1].copies / 2
                } else {
                    items[item_type_id_1]
                        .copies
                        .min(items[item_type_id_2].copies)
                };
                if self.number_of_dedicated_bins() + copies > bin_type.copies {
                    continue;
                }
                self.perfect_pairs.push(PerfectPair {
                    item_type_id_1: item_type_id_1 as ItemTypeId,
                    item_type_id_2: item_type_id_2 as ItemTypeId,
                    axis: pair_axis,
                    copies,
                });
                if item_type_id_2 == item_type_id_1 {
                    items[item_type_id_1].copies -= 2 * copies;
                } else {
                    items[item_type_id_1].copies -= copies;
                    items[item_type_id_2].copies -= copies;
                    if items[item_type_id_2].copies == 0 {
                        items[item_type_id_2].removed = true;
                    }
                }
                if items[item_type_id_1].copies == 0 {
                    items[item_type_id_1].removed = true;
                }
                found = true;
                if items[item_type_id_1].removed {
                    break;
                }
            }
        }
        found
    }

    /// Unreduce a solution of the reduced instance.
    pub fn unreduce_solution<'s>(&self, solution: &Solution<'s>) -> Result<Solution<'a>> {
        let mut builder = SolutionBuilder::new(self.original_instance);
        let parameters = self.original_instance.parameters();
        let maximum_depth: Depth = if parameters.cut_type == CutType::Exact
            || parameters.cut_type == CutType::Homogenous
        {
            parameters.number_of_stages
        } else {
            parameters.number_of_stages + 1
        } as Depth;

        let mut remaining_runs = self.reduced_item_origin_runs.clone();
        let number_of_item_types = self.instance.number_of_item_types() as usize;
        let mut slot_count: Vec<ItemPos> = vec![0; number_of_item_types];
        let mut touched_types: Vec<ItemTypeId> = Vec::new();

        for bin_pos in 0..solution.number_of_different_bins() {
            let solution_bin = solution.bin(bin_pos);

            touched_types.clear();
            for node in &solution_bin.nodes {
                if node.d <= 0 || node.item_type_id < 0 {
                    continue;
                }
                let item_type_id = node.item_type_id as usize;
                if slot_count[item_type_id] == 0 {
                    touched_types.push(node.item_type_id);
                }
                slot_count[item_type_id] += 1;
            }

            let mut remaining_bin_copies = solution_bin.copies;
            while remaining_bin_copies > 0 {
                let mut bin_fits_in_current_runs = true;
                for reduced_item_type_id in &touched_types {
                    let remaining = remaining_runs[*reduced_item_type_id as usize]
                        .last()
                        .map(|run| run.count)
                        .unwrap_or(0);
                    if remaining < slot_count[*reduced_item_type_id as usize] {
                        bin_fits_in_current_runs = false;
                        break;
                    }
                }

                let mut batch: BinPos = 1;
                if bin_fits_in_current_runs {
                    batch = remaining_bin_copies;
                    for reduced_item_type_id in &touched_types {
                        let slots = slot_count[*reduced_item_type_id as usize];
                        let remaining = remaining_runs[*reduced_item_type_id as usize]
                            .last()
                            .map(|run| run.count)
                            .unwrap_or(0);
                        batch = batch.min(remaining / slots);
                    }
                }

                let mut nodes: Vec<SolutionNode> = solution_bin.nodes.clone();
                for node in &mut nodes {
                    node.children.clear();
                }
                for node_id in 0..nodes.len() {
                    let parent = nodes[node_id].f;
                    if parent >= 0 {
                        nodes[parent as usize]
                            .children
                            .push(node_id as SolutionNodeId);
                    }
                    if nodes[node_id].d <= 0 || nodes[node_id].item_type_id < 0 {
                        continue;
                    }
                    let reduced_item_type_id = nodes[node_id].item_type_id;
                    let origin = if bin_fits_in_current_runs {
                        remaining_runs[reduced_item_type_id as usize]
                            .last()
                            .expect("origin runs exhausted")
                            .item_type_id
                    } else {
                        consume_one_origin(&mut remaining_runs[reduced_item_type_id as usize])
                    };
                    nodes[node_id].item_type_id = origin;
                }

                // Restore the true dimensions of the items enlarged by the
                // dimension lifting.
                let number_of_nodes = nodes.len() as SolutionNodeId;
                for node_id in 0..number_of_nodes {
                    if nodes[node_id as usize].d <= 0 || nodes[node_id as usize].item_type_id < 0 {
                        continue;
                    }
                    let item_type_id = nodes[node_id as usize].item_type_id;
                    let mut rect = self.original_instance.item_type(item_type_id).rect;
                    if self.swapped_item_types[item_type_id as usize] {
                        std::mem::swap(&mut rect.w, &mut rect.h);
                    }
                    let reduced_rect = self.reduced_rects[item_type_id as usize];
                    let node = &nodes[node_id as usize];
                    if node.r - node.l != reduced_rect.w || node.t - node.b != reduced_rect.h {
                        std::mem::swap(&mut rect.w, &mut rect.h);
                    }
                    let delta_x = (node.r - node.l) - rect.w;
                    let delta_y = (node.t - node.b) - rect.h;
                    if delta_x < 0 || delta_y < 0 {
                        return Err(Error::invalid(format!(
                            "item {} larger than its node.",
                            item_type_id
                        )));
                    }
                    let first_along_x =
                        delimited_along_x(solution_bin.first_cut_orientation, node.d);
                    let first_delta = if first_along_x { delta_x } else { delta_y };
                    let second_delta = if first_along_x { delta_y } else { delta_x };
                    let mut item_node_id = node_id;
                    if first_delta > 0 {
                        item_node_id = shrink_item_node(
                            &mut nodes,
                            item_node_id,
                            first_along_x,
                            first_delta,
                            maximum_depth,
                            solution_bin.first_cut_orientation,
                        )?;
                    }
                    if second_delta > 0 {
                        shrink_item_node(
                            &mut nodes,
                            item_node_id,
                            !first_along_x,
                            second_delta,
                            maximum_depth,
                            solution_bin.first_cut_orientation,
                        )?;
                    }
                }

                builder.add_bin(
                    self.reduced_to_original_bin_type_id[solution_bin.bin_type_id as usize],
                    batch,
                    solution_bin.first_cut_orientation,
                )?;
                let root_has_content = nodes.iter().any(|node| node.d == 0 && node.f >= 0);
                add_subtree(
                    &mut builder,
                    &nodes,
                    0,
                    solution_bin.first_cut_orientation,
                    root_has_content,
                )?;

                if bin_fits_in_current_runs {
                    for reduced_item_type_id in &touched_types {
                        let slots = slot_count[*reduced_item_type_id as usize];
                        let runs = &mut remaining_runs[*reduced_item_type_id as usize];
                        let run = runs.last_mut().expect("origin runs exhausted");
                        run.count -= slots * batch;
                        if run.count == 0 {
                            runs.pop();
                        }
                    }
                }
                remaining_bin_copies -= batch;
            }

            for reduced_item_type_id in &touched_types {
                slot_count[*reduced_item_type_id as usize] = 0;
            }
        }

        // Dedicated bins.
        if !self.full_bin_items.is_empty() || !self.perfect_pairs.is_empty() {
            for full_bin_item in &self.full_bin_items {
                add_dedicated_bin(
                    &mut builder,
                    self,
                    full_bin_item.copies,
                    &[full_bin_item.item_type_id],
                    0,
                )?;
            }
            for pair in &self.perfect_pairs {
                add_dedicated_bin(
                    &mut builder,
                    self,
                    pair.copies,
                    &[pair.item_type_id_1, pair.item_type_id_2],
                    pair.axis,
                )?;
            }
        }

        builder.build()
    }
}

fn effective_copies_min(
    instance: &Instance,
    items: &[ReductionItemType],
    item_type_id: ItemTypeId,
) -> ItemPos {
    let original_item_type = instance.item_type(item_type_id);
    if instance.objective() == Objective::Knapsack {
        original_item_type
            .copies_min
            .min(items[item_type_id as usize].copies)
    } else {
        let consumed = original_item_type.copies - items[item_type_id as usize].copies;
        (original_item_type.copies_min - consumed).max(0)
    }
}

fn remove_negative_profit_items_applies(instance: &Instance) -> bool {
    if instance.objective() != Objective::Knapsack {
        return false;
    }
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for resource in &bin_type.resources {
            if resource.penalize && resource.penalty < 0.0 {
                return false;
            }
        }
    }
    true
}

fn remove_redundant_rotations(instance: &Instance, items: &mut [ReductionItemType]) -> bool {
    let mut found = false;
    for (item_type_id, item) in items.iter_mut().enumerate() {
        let original_item_type = instance.item_type(item_type_id as ItemTypeId);
        if item.removed || item.oriented || original_item_type.copies_fixed > 0 {
            continue;
        }
        if item.rect.w == item.rect.h {
            item.oriented = true;
            found = true;
            continue;
        }
        let mut fits = false;
        let mut fits_rotated = false;
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
            let height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;
            if item.rect.w <= width && item.rect.h <= height {
                fits = true;
            }
            if item.rect.h <= width && item.rect.w <= height {
                fits_rotated = true;
            }
        }
        if fits && !fits_rotated {
            item.oriented = true;
            found = true;
        } else if !fits && fits_rotated {
            item.oriented = true;
            std::mem::swap(&mut item.rect.w, &mut item.rect.h);
            item.swapped = true;
            found = true;
        }
    }
    found
}

fn remove_negative_profit_items(instance: &Instance, items: &mut [ReductionItemType]) {
    for item_type_id in 0..items.len() {
        let original_item_type = instance.item_type(item_type_id as ItemTypeId);
        if items[item_type_id].removed {
            continue;
        }
        if original_item_type.profit >= 0.0 {
            continue;
        }
        if instance.stack_size(original_item_type.stack_id) != original_item_type.copies {
            continue;
        }
        let min_copies = effective_copies_min(instance, items, item_type_id as ItemTypeId);
        if items[item_type_id].copies <= min_copies {
            continue;
        }
        items[item_type_id].copies = min_copies;
        if items[item_type_id].copies == 0 {
            items[item_type_id].removed = true;
        }
    }
}

fn items_can_shrink(instance: &Instance) -> bool {
    let parameters = instance.parameters();
    if parameters.cut_type != CutType::NonExact
        && parameters.cut_type != CutType::Exact
        && parameters.cut_type != CutType::Roadef2018
    {
        return false;
    }
    if parameters.minimum_distance_1_cuts > 0
        || parameters.minimum_distance_2_cuts > 0
        || parameters.minimum_waste_length > 0
        || parameters.maximum_number_1_cuts >= 0
        || parameters.maximum_number_2_cuts >= 0
    {
        return false;
    }
    for bin_type_id in 0..instance.number_of_bin_types() {
        if !instance.bin_type(bin_type_id).defects.is_empty() {
            return false;
        }
    }
    true
}

fn items_can_shrink_along(instance: &Instance, axis: i32) -> bool {
    let along_x = axis == 0;
    let parameters = instance.parameters();
    if parameters.cut_type == CutType::NonExact {
        return true;
    }
    if parameters.first_stage_orientation == CutOrientation::Any {
        return false;
    }
    let depth: Depth = if parameters.cut_type == CutType::Exact {
        parameters.number_of_stages
    } else {
        parameters.number_of_stages + 1
    } as Depth;
    delimited_along_x(parameters.first_stage_orientation, depth) == along_x
}

fn fits_maximum_distances(instance: &Instance, rect: &Rectangle) -> bool {
    let parameters = instance.parameters();
    let first = parameters.first_stage_orientation;
    if parameters.maximum_distance_1_cuts >= 0
        && ((first != CutOrientation::Horizontal && rect.w > parameters.maximum_distance_1_cuts)
            || (first != CutOrientation::Vertical && rect.h > parameters.maximum_distance_1_cuts))
    {
        return false;
    }
    if parameters.maximum_distance_2_cuts >= 0
        && ((first != CutOrientation::Vertical && rect.w > parameters.maximum_distance_2_cuts)
            || (first != CutOrientation::Horizontal && rect.h > parameters.maximum_distance_2_cuts))
    {
        return false;
    }
    true
}

fn lift_item_dimensions_applies(instance: &Instance) -> bool {
    if instance.objective() != Objective::Knapsack
        && instance.objective() != Objective::BinPacking
        && !is_variable_sized_bin_packing(instance.objective())
        && instance.objective() != Objective::Feasibility
        && instance.objective() != Objective::OpenDimensionX
        && instance.objective() != Objective::OpenDimensionY
    {
        return false;
    }
    if instance.number_of_bin_types() != 1 {
        return false;
    }
    let bin_type = instance.bin_type(0);
    if !bin_type.fixed_items.is_empty() {
        return false;
    }
    if !items_can_shrink(instance) {
        return false;
    }
    let parameters = instance.parameters();
    !(parameters.cut_thickness > 0
        && (bin_type.left_trim > 0
            || bin_type.right_trim > 0
            || bin_type.bottom_trim > 0
            || bin_type.top_trim > 0))
}

fn lift_item_dimensions_applies_axis(instance: &Instance, axis: i32) -> bool {
    let along_x = axis == 0;
    if along_x && instance.objective() == Objective::OpenDimensionX {
        return false;
    }
    if !along_x && instance.objective() == Objective::OpenDimensionY {
        return false;
    }
    items_can_shrink_along(instance, axis)
}

fn remove_dominated_items_applies(instance: &Instance) -> bool {
    instance.objective() == Objective::Knapsack && items_can_shrink(instance)
}

fn remove_dominated_bin_types_applies(instance: &Instance) -> bool {
    if instance.objective() != Objective::Knapsack
        && instance.objective() != Objective::Feasibility
        && !is_variable_sized_bin_packing(instance.objective())
    {
        return false;
    }
    instance.number_of_bin_types() > 1
}

fn full_bin_reduction_applies(instance: &Instance) -> bool {
    if instance.objective() != Objective::BinPacking {
        return false;
    }
    if instance.number_of_bin_types() != 1 {
        return false;
    }
    let bin_type = instance.bin_type(0);
    if bin_type.left_trim != 0
        || bin_type.right_trim != 0
        || bin_type.bottom_trim != 0
        || bin_type.top_trim != 0
    {
        return false;
    }
    if !bin_type.fixed_items.is_empty() || bin_type.number_of_resources() > 0 {
        return false;
    }
    if !items_can_shrink(instance) {
        return false;
    }
    let parameters = instance.parameters();
    !(parameters.maximum_distance_1_cuts >= 0 || parameters.maximum_distance_2_cuts >= 0)
}

fn find_item_type_schedule<'b>(
    item_type: &'b ItemType,
    bin_type_id: BinTypeId,
    bin_type: &'b BinType,
    resource_id: ResourceId,
) -> Option<&'b [f64]> {
    for entry in &item_type.resources[bin_type_id as usize] {
        if entry.resource_id == resource_id {
            return Some(
                &bin_type.resource(resource_id).item_consumptions[entry.consumption_pos].1,
            );
        }
    }
    None
}

fn maximum_consumption(schedule: Option<&[f64]>) -> f64 {
    match schedule {
        None => 0.0,
        Some(values) => values.iter().copied().fold(0.0, f64::max),
    }
}

fn minimum_consumption(schedule: Option<&[f64]>) -> f64 {
    match schedule {
        None | Some([]) => 0.0,
        Some(values) => values.iter().copied().fold(f64::INFINITY, f64::min),
    }
}

fn orientations(rect: Rectangle, oriented: bool) -> Vec<Rectangle> {
    let mut rects = vec![rect];
    if !oriented && rect.w != rect.h {
        rects.push(Rectangle {
            w: rect.h,
            h: rect.w,
        });
    }
    rects
}

fn usable_width(bin_type: &BinType) -> Length {
    bin_type.rect.w - bin_type.left_trim - bin_type.right_trim
}

fn usable_height(bin_type: &BinType) -> Length {
    bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim
}

fn item_type_dominates(
    instance: &Instance,
    items: &[ReductionItemType],
    item_type_id_a: ItemTypeId,
    item_type_id_b: ItemTypeId,
) -> bool {
    if item_type_id_a == item_type_id_b {
        return false;
    }
    let item_type_a = instance.item_type(item_type_id_a);
    let item_type_b = instance.item_type(item_type_id_b);
    let item_a = &items[item_type_id_a as usize];
    let item_b = &items[item_type_id_b as usize];
    if item_type_a.profit < item_type_b.profit {
        return false;
    }
    if item_type_a.copies_fixed > 0 || item_type_b.copies_fixed > 0 {
        return false;
    }
    if instance.stack_size(item_type_a.stack_id) != item_type_a.copies
        || instance.stack_size(item_type_b.stack_id) != item_type_b.copies
    {
        return false;
    }

    let shrink_x = items_can_shrink_along(instance, 0);
    let shrink_y = items_can_shrink_along(instance, 1);
    for rect_b in orientations(item_b.rect, item_b.oriented) {
        if !fits_maximum_distances(instance, &rect_b) {
            return false;
        }
        let mut fits = false;
        for rect_a in orientations(item_a.rect, item_a.oriented) {
            if rect_a.w > rect_b.w || rect_a.h > rect_b.h {
                continue;
            }
            if !shrink_x && rect_a.w != rect_b.w {
                continue;
            }
            if !shrink_y && rect_a.h != rect_b.h {
                continue;
            }
            fits = true;
            break;
        }
        if !fits {
            return false;
        }
    }

    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for resource_id in 0..bin_type.number_of_resources() {
            let schedule_a =
                find_item_type_schedule(item_type_a, bin_type_id, bin_type, resource_id);
            let schedule_b =
                find_item_type_schedule(item_type_b, bin_type_id, bin_type, resource_id);
            if maximum_consumption(schedule_a) > minimum_consumption(schedule_b) {
                return false;
            }
        }
    }
    true
}

fn items_incompatible(
    instance: &Instance,
    items: &[ReductionItemType],
    item_type_id_1: ItemTypeId,
    item_type_id_2: ItemTypeId,
    bin_type_id: BinTypeId,
) -> bool {
    let item_type_1 = instance.item_type(item_type_id_1);
    let item_type_2 = instance.item_type(item_type_id_2);
    let bin_type = instance.bin_type(bin_type_id);
    let item_1 = &items[item_type_id_1 as usize];
    let item_2 = &items[item_type_id_2 as usize];
    let width = usable_width(bin_type);
    let height = usable_height(bin_type);
    let cut_thickness = instance.parameters().cut_thickness;

    for resource_id in 0..bin_type.number_of_resources() {
        let resource = bin_type.resource(resource_id);
        if resource.penalize {
            continue;
        }
        if strictly_greater_resource(
            minimum_consumption(find_item_type_schedule(
                item_type_1,
                bin_type_id,
                bin_type,
                resource_id,
            )) + minimum_consumption(find_item_type_schedule(
                item_type_2,
                bin_type_id,
                bin_type,
                resource_id,
            )),
            resource.capacity,
            resource.tolerance,
        ) {
            return true;
        }
    }

    for rect_1 in orientations(item_1.rect, item_1.oriented) {
        if rect_1.w > width || rect_1.h > height {
            continue;
        }
        for rect_2 in orientations(item_2.rect, item_2.oriented) {
            if rect_2.w > width || rect_2.h > height {
                continue;
            }
            if rect_1.w + cut_thickness + rect_2.w <= width
                || rect_1.h + cut_thickness + rect_2.h <= height
            {
                return false;
            }
        }
    }
    true
}

fn dominated_item_copies_bound(
    instance: &Instance,
    items: &[ReductionItemType],
    item_type_id_a: ItemTypeId,
    item_type_id_b: ItemTypeId,
) -> ItemPos {
    let item_a = &items[item_type_id_a as usize];
    let item_b = &items[item_type_id_b as usize];
    let mut bin_types = Vec::new();
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let width = usable_width(bin_type);
        let height = usable_height(bin_type);
        let fits = |item: &ReductionItemType| {
            orientations(item.rect, item.oriented)
                .iter()
                .any(|rect| rect.w <= width && rect.h <= height)
        };
        let fits_a = fits(item_a);
        let fits_b = fits(item_b);
        let mut maximum_number_of_copies_a = 0;
        let mut maximum_number_of_items = 0;
        let mut exclusive = false;
        if fits_a || fits_b {
            let maximum_number_of_items_local = (width * height) / (item_a.rect.w * item_a.rect.h);
            let incompatible_a_a =
                items_incompatible(instance, items, item_type_id_a, item_type_id_a, bin_type_id);
            exclusive =
                items_incompatible(instance, items, item_type_id_a, item_type_id_b, bin_type_id)
                    && items_incompatible(
                        instance,
                        items,
                        item_type_id_b,
                        item_type_id_b,
                        bin_type_id,
                    );
            maximum_number_of_copies_a = if !fits_a {
                0
            } else if incompatible_a_a {
                1
            } else {
                maximum_number_of_items_local
            };
            maximum_number_of_items = if incompatible_a_a && exclusive {
                1
            } else {
                maximum_number_of_items_local
            };
        }
        bin_types.push((
            bin_type.copies,
            fits_b,
            maximum_number_of_copies_a,
            maximum_number_of_items,
            exclusive,
        ));
    }

    let _ = item_a;
    dominated_bound(item_a.copies, item_b.copies, &bin_types)
}

fn dominated_bound(
    copies_a: Counter,
    copies_b: Counter,
    bin_types: &[(BinPos, bool, Counter, Counter, bool)],
) -> Counter {
    let mut number_of_items = 0;
    let mut number_of_bins = 0;
    let mut maximum_number_of_copies_a = 0;
    let mut exclusive = true;
    for &(copies, fits_b, max_copies_a, max_items, bin_exclusive) in bin_types {
        if max_items == 0 {
            continue;
        }
        number_of_items += copies * max_items;
        number_of_bins += copies;
        maximum_number_of_copies_a = maximum_number_of_copies_a.max(max_copies_a);
        if !fits_b || !bin_exclusive {
            exclusive = false;
        }
    }
    let mut bound = copies_b.min(number_of_items - copies_a);
    if exclusive && maximum_number_of_copies_a > 0 {
        let number_of_bins_a =
            (copies_a + maximum_number_of_copies_a - 1) / maximum_number_of_copies_a;
        bound = bound.min(number_of_bins - number_of_bins_a);
    }
    bound.max(0)
}

fn remove_dominated_items(instance: &Instance, items: &mut [ReductionItemType]) {
    for item_type_id_b in 0..items.len() {
        if items[item_type_id_b].removed {
            continue;
        }
        if effective_copies_min(instance, items, item_type_id_b as ItemTypeId) != 0 {
            continue;
        }
        for item_type_id_a in 0..items.len() {
            if item_type_id_a == item_type_id_b {
                continue;
            }
            if items[item_type_id_a].removed {
                continue;
            }
            if !item_type_dominates(
                instance,
                items,
                item_type_id_a as ItemTypeId,
                item_type_id_b as ItemTypeId,
            ) {
                continue;
            }
            let bound = dominated_item_copies_bound(
                instance,
                items,
                item_type_id_a as ItemTypeId,
                item_type_id_b as ItemTypeId,
            );
            if bound >= items[item_type_id_b].copies {
                continue;
            }
            items[item_type_id_b].copies = bound;
            if items[item_type_id_b].copies == 0 {
                items[item_type_id_b].removed = true;
                break;
            }
        }
    }
}

fn bin_type_dominates(
    instance: &Instance,
    bin_type_id_a: BinTypeId,
    bin_type_id_b: BinTypeId,
) -> bool {
    if bin_type_id_a == bin_type_id_b {
        return false;
    }
    let bin_type_a = instance.bin_type(bin_type_id_a);
    let bin_type_b = instance.bin_type(bin_type_id_b);
    let parameters = instance.parameters();

    if bin_type_a.rect.w < bin_type_b.rect.w || bin_type_a.rect.h < bin_type_b.rect.h {
        return false;
    }
    if (parameters.minimum_distance_1_cuts > 0
        || parameters.minimum_distance_2_cuts > 0
        || parameters.maximum_distance_1_cuts >= 0
        || parameters.maximum_distance_2_cuts >= 0
        || parameters.minimum_waste_length > 0
        || parameters.maximum_number_1_cuts >= 0
        || parameters.maximum_number_2_cuts >= 0)
        && (bin_type_a.rect.w != bin_type_b.rect.w || bin_type_a.rect.h != bin_type_b.rect.h)
    {
        return false;
    }
    if bin_type_a.left_trim != bin_type_b.left_trim
        || bin_type_a.right_trim != bin_type_b.right_trim
        || bin_type_a.bottom_trim != bin_type_b.bottom_trim
        || bin_type_a.top_trim != bin_type_b.top_trim
        || bin_type_a.left_trim_type != bin_type_b.left_trim_type
        || bin_type_a.right_trim_type != bin_type_b.right_trim_type
        || bin_type_a.bottom_trim_type != bin_type_b.bottom_trim_type
        || bin_type_a.top_trim_type != bin_type_b.top_trim_type
    {
        return false;
    }
    if bin_type_a.cost > bin_type_b.cost {
        return false;
    }
    if !bin_type_a.defects.is_empty() || !bin_type_b.defects.is_empty() {
        return false;
    }
    if !bin_type_a.fixed_items.is_empty() || !bin_type_b.fixed_items.is_empty() {
        return false;
    }
    if bin_type_a.number_of_resources() > 0 {
        return false;
    }
    for resource_id in 0..bin_type_b.number_of_resources() {
        let resource = bin_type_b.resource(resource_id);
        if resource.penalize && resource.penalty < 0.0 {
            return false;
        }
    }
    true
}

fn compute_dominated_bin_types(instance: &Instance) -> Vec<bool> {
    let mut dominated = vec![false; instance.number_of_bin_types() as usize];
    let number_of_items = instance.number_of_items();
    for bin_type_id_b in 0..instance.number_of_bin_types() {
        if instance.bin_type(bin_type_id_b).copies_min != 0 {
            continue;
        }
        for bin_type_id_a in 0..instance.number_of_bin_types() {
            if bin_type_id_a == bin_type_id_b {
                continue;
            }
            if dominated[bin_type_id_a as usize] {
                continue;
            }
            let bin_type_a = instance.bin_type(bin_type_id_a);
            if bin_type_a.copies < number_of_items + bin_type_a.copies_min {
                continue;
            }
            if !bin_type_dominates(instance, bin_type_id_a, bin_type_id_b) {
                continue;
            }
            dominated[bin_type_id_b as usize] = true;
            break;
        }
    }
    dominated
}

struct SubsetSumBoundItem {
    lengths: Vec<Length>,
    copies: ItemPos,
}

fn subset_sum_bound(items: &[SubsetSumBoundItem], capacity: Length) -> Length {
    if capacity <= 0 {
        return 0;
    }

    let mut length_sum: Length = 0;
    let mut groups: Vec<Vec<Length>> = Vec::new();
    for item in items {
        if item.copies <= 0 {
            continue;
        }
        let mut lengths: Vec<Length> = item
            .lengths
            .iter()
            .copied()
            .filter(|length| *length > 0 && *length <= capacity)
            .collect();
        lengths.sort_unstable();
        lengths.dedup();
        if lengths.is_empty() {
            continue;
        }
        let length_min = lengths[0];
        let length_max = *lengths.last().unwrap();
        let copies = item.copies.min(capacity / length_min);
        for _ in 0..copies {
            groups.push(lengths.clone());
        }
        length_sum += copies * length_max;
        if length_sum >= capacity {
            length_sum = capacity;
        }
    }

    if length_sum < capacity {
        return length_sum;
    }
    if capacity > 100_000_000 {
        return capacity;
    }

    let words = capacity as usize / 64 + 1;
    let mask_last = {
        let bit = capacity as usize % 64;
        if bit == 63 {
            u64::MAX
        } else {
            (1u64 << (bit + 1)) - 1
        }
    };
    let mut reachable = vec![0u64; words];
    reachable[0] = 1;
    for lengths in groups {
        // A copy may be left out of the subset.
        let mut next = reachable.clone();
        for length in lengths {
            let shift = length as usize;
            let word_shift = shift / 64;
            let bit_shift = shift % 64;
            for (index, word) in reachable.iter().enumerate() {
                if *word == 0 {
                    continue;
                }
                let target = index + word_shift;
                if target >= words {
                    continue;
                }
                next[target] |= word << bit_shift;
                if bit_shift > 0 && target + 1 < words {
                    next[target + 1] |= word >> (64 - bit_shift);
                }
            }
        }
        next[words - 1] &= mask_last;
        reachable = next;
    }

    for index in (0..words).rev() {
        let word = reachable[index];
        if word != 0 {
            return (index as Length) * 64 + (63 - word.leading_zeros() as Length);
        }
    }
    0
}

fn max_achievable_dimension_sum(
    instance: &Instance,
    items: &[ReductionItemType],
    capacity: Length,
    axis: i32,
    offset: Length,
    excluded_item_type_id: ItemTypeId,
) -> Length {
    let mut subset_items = Vec::new();
    for (item_type_id, item) in items.iter().enumerate() {
        if item.removed {
            continue;
        }
        let mut copies = item.copies;
        if item_type_id as ItemTypeId == excluded_item_type_id {
            copies -= 1;
        }
        let mut lengths = vec![(if axis == 0 { item.rect.w } else { item.rect.h }) + offset];
        if !item.oriented {
            lengths.push((if axis == 0 { item.rect.h } else { item.rect.w }) + offset);
        }
        subset_items.push(SubsetSumBoundItem { lengths, copies });
    }
    let _ = instance;
    subset_sum_bound(&subset_items, capacity)
}

fn lift_item_dimensions(instance: &Instance, items: &mut [ReductionItemType]) -> bool {
    let parameters = instance.parameters();
    let bin_type = instance.bin_type(0);
    let cut_thickness = parameters.cut_thickness;
    let first_stage_orientation = parameters.first_stage_orientation;

    let mut maximum_distances: Vec<(Length, bool, bool)> = Vec::new();
    if parameters.maximum_distance_1_cuts >= 0 {
        maximum_distances.push((
            parameters.maximum_distance_1_cuts,
            first_stage_orientation != CutOrientation::Horizontal,
            first_stage_orientation != CutOrientation::Vertical,
        ));
    }
    if parameters.maximum_distance_2_cuts >= 0 {
        maximum_distances.push((
            parameters.maximum_distance_2_cuts,
            first_stage_orientation != CutOrientation::Vertical,
            first_stage_orientation != CutOrientation::Horizontal,
        ));
    }

    let mut found = false;
    for axis in 0..2 {
        if !lift_item_dimensions_applies_axis(instance, axis) {
            continue;
        }
        let along_x = axis == 0;

        let mut capacities = vec![if along_x {
            bin_type.rect.w - bin_type.left_trim - bin_type.right_trim
        } else {
            bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim
        }];
        for &(distance, md_along_x, md_along_y) in &maximum_distances {
            if (along_x && md_along_x) || (!along_x && md_along_y) {
                capacities.push(distance);
            }
        }
        let shrunk_capacities: Vec<Length> = capacities
            .iter()
            .map(|capacity| {
                max_achievable_dimension_sum(
                    instance,
                    items,
                    capacity + cut_thickness,
                    axis,
                    cut_thickness,
                    -1,
                )
            })
            .collect();

        for item_type_id in 0..items.len() {
            let item = &items[item_type_id];
            if item.removed {
                continue;
            }
            if !item.oriented || item.copies != 1 {
                continue;
            }
            let original_item_type = instance.item_type(item_type_id as ItemTypeId);
            if original_item_type.copies_fixed > 0 {
                continue;
            }
            if instance.stack_size(original_item_type.stack_id) != 1 {
                continue;
            }
            if !fits_maximum_distances(instance, &item.rect) {
                continue;
            }

            let item_length = if along_x { item.rect.w } else { item.rect.h };
            let mut new_item_length: Length = -1;
            for &shrunk_capacity in &shrunk_capacities {
                let capacity = shrunk_capacity - (item_length + cut_thickness);
                let achievable_other = if capacity <= 0 {
                    0
                } else {
                    max_achievable_dimension_sum(
                        instance,
                        items,
                        capacity,
                        axis,
                        cut_thickness,
                        item_type_id as ItemTypeId,
                    )
                };
                let length = shrunk_capacity - achievable_other - cut_thickness;
                if new_item_length == -1 || new_item_length > length {
                    new_item_length = length;
                }
            }
            if new_item_length <= item_length {
                continue;
            }
            if along_x {
                items[item_type_id].rect.w = new_item_length;
            } else {
                items[item_type_id].rect.h = new_item_length;
            }
            found = true;
        }
    }
    found
}

fn items_mergeable(
    instance: &Instance,
    items: &[ReductionItemType],
    item_type_id_1: ItemTypeId,
    item_type_id_2: ItemTypeId,
) -> bool {
    let item_1 = instance.item_type(item_type_id_1);
    let item_2 = instance.item_type(item_type_id_2);
    let reduction_1 = &items[item_type_id_1 as usize];
    let reduction_2 = &items[item_type_id_2 as usize];

    if reduction_1.rect.w != reduction_2.rect.w || reduction_1.rect.h != reduction_2.rect.h {
        return false;
    }
    if reduction_1.oriented != reduction_2.oriented {
        return false;
    }
    if instance.objective() == Objective::Knapsack && item_1.profit != item_2.profit {
        return false;
    }
    if instance.stack_size(item_1.stack_id) != item_1.copies
        || instance.stack_size(item_2.stack_id) != item_2.copies
    {
        return false;
    }

    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for resource_id in 0..bin_type.number_of_resources() {
            let schedule_1 = find_item_type_schedule(item_1, bin_type_id, bin_type, resource_id);
            let schedule_2 = find_item_type_schedule(item_2, bin_type_id, bin_type, resource_id);
            let empty: &[f64] = &[];
            let schedule_1 = schedule_1.unwrap_or(empty);
            let schedule_2 = schedule_2.unwrap_or(empty);
            if schedule_1 != schedule_2 {
                return false;
            }
            if let Some(first) = schedule_1.first() {
                if schedule_1.iter().any(|value| value != first) {
                    return false;
                }
            }
        }
    }

    let min_1 = effective_copies_min(instance, items, item_type_id_1);
    let min_2 = effective_copies_min(instance, items, item_type_id_2);
    let mandatory_1 = min_1 == reduction_1.copies;
    let mandatory_2 = min_2 == reduction_2.copies;
    let optional_1 = min_1 == 0;
    let optional_2 = min_2 == 0;
    if !(mandatory_1 || optional_1) || !(mandatory_2 || optional_2) {
        return false;
    }
    if mandatory_1 != mandatory_2 {
        return false;
    }
    true
}

fn merge_identical_items(instance: &Instance, items: &mut [ReductionItemType]) {
    for item_type_id_1 in 0..items.len() {
        if items[item_type_id_1].removed {
            continue;
        }
        for item_type_id_2 in item_type_id_1 + 1..items.len() {
            if items[item_type_id_2].removed {
                continue;
            }
            if !items_mergeable(
                instance,
                items,
                item_type_id_1 as ItemTypeId,
                item_type_id_2 as ItemTypeId,
            ) {
                continue;
            }
            items[item_type_id_2].removed = true;
            items[item_type_id_2].merged_into = item_type_id_1 as ItemTypeId;
        }
    }
}

fn delimited_along_x(first_cut_orientation: CutOrientation, depth: Depth) -> bool {
    (first_cut_orientation == CutOrientation::Vertical && depth % 2 == 1)
        || (first_cut_orientation == CutOrientation::Horizontal && depth % 2 == 0)
}

fn consume_one_origin(runs: &mut Vec<OriginRun>) -> ItemTypeId {
    let origin = runs.last().expect("origin runs exhausted").item_type_id;
    let run = runs.last_mut().unwrap();
    run.count -= 1;
    if run.count == 0 {
        runs.pop();
    }
    origin
}

fn is_waste(node: &SolutionNode) -> bool {
    (node.item_type_id == -1 || node.item_type_id == -3) && node.children.is_empty()
}

fn node_start(node: &SolutionNode, along_x: bool) -> Length {
    if along_x {
        node.l
    } else {
        node.b
    }
}

fn node_end(node: &SolutionNode, along_x: bool) -> Length {
    if along_x {
        node.r
    } else {
        node.t
    }
}

fn set_node_start(node: &mut SolutionNode, along_x: bool, value: Length) {
    if along_x {
        node.l = value;
    } else {
        node.b = value;
    }
}

fn set_node_end(node: &mut SolutionNode, along_x: bool, value: Length) {
    if along_x {
        node.r = value;
    } else {
        node.t = value;
    }
}

fn shift_subtree(
    nodes: &mut [SolutionNode],
    node_id: SolutionNodeId,
    along_x: bool,
    delta: Length,
) {
    let start = node_start(&nodes[node_id as usize], along_x) + delta;
    let end = node_end(&nodes[node_id as usize], along_x) + delta;
    set_node_start(&mut nodes[node_id as usize], along_x, start);
    set_node_end(&mut nodes[node_id as usize], along_x, end);
    let children = nodes[node_id as usize].children.clone();
    for child_id in children {
        shift_subtree(nodes, child_id, along_x, delta);
    }
}

fn shrink_in_parent(
    nodes: &mut [SolutionNode],
    node_id: SolutionNodeId,
    along_x: bool,
    delta: Length,
) {
    let end = node_end(&nodes[node_id as usize], along_x) - delta;
    set_node_end(&mut nodes[node_id as usize], along_x, end);
    let depth = nodes[node_id as usize].d;
    let parent = nodes[node_id as usize].f;
    let siblings = nodes[parent as usize].children.clone();
    let mut after = false;
    for sibling_id in siblings {
        if sibling_id == node_id {
            after = true;
            continue;
        }
        if !after || nodes[sibling_id as usize].d != depth {
            continue;
        }
        if is_waste(&nodes[sibling_id as usize]) {
            let start = node_start(&nodes[sibling_id as usize], along_x) - delta;
            set_node_start(&mut nodes[sibling_id as usize], along_x, start);
            return;
        }
        shift_subtree(nodes, sibling_id, along_x, -delta);
    }
}

fn shrink_item_node(
    nodes: &mut Vec<SolutionNode>,
    node_id: SolutionNodeId,
    along_x: bool,
    delta: Length,
    maximum_depth: Depth,
    first_cut_orientation: CutOrientation,
) -> Result<SolutionNodeId> {
    let depth = nodes[node_id as usize].d;
    if delimited_along_x(first_cut_orientation, depth) == along_x {
        shrink_in_parent(nodes, node_id, along_x, delta);
        return Ok(node_id);
    }

    if depth < maximum_depth {
        let mut child = nodes[node_id as usize].clone();
        child.f = node_id;
        child.d = depth + 1;
        child.children.clear();
        let end = node_end(&child, along_x) - delta;
        set_node_end(&mut child, along_x, end);
        let child_id = nodes.len() as SolutionNodeId;
        nodes[node_id as usize].item_type_id = -2;
        nodes[node_id as usize].children = vec![child_id];
        nodes.push(child);
        return Ok(child_id);
    }

    let parent_id = nodes[node_id as usize].f;
    let mut parent_ok = nodes[parent_id as usize].d >= 1;
    let parent_children = nodes[parent_id as usize].children.clone();
    for child_id in parent_children {
        if child_id != node_id && !is_waste(&nodes[child_id as usize]) {
            parent_ok = false;
        }
    }
    if !parent_ok {
        return Err(Error::invalid(format!(
            "unable to shrink an enlarged item; depth: {}.",
            depth
        )));
    }
    let parent_children = nodes[parent_id as usize].children.clone();
    for child_id in parent_children {
        let end = node_end(&nodes[child_id as usize], along_x) - delta;
        set_node_end(&mut nodes[child_id as usize], along_x, end);
    }
    shrink_in_parent(nodes, parent_id, along_x, delta);
    Ok(node_id)
}

fn add_subtree(
    builder: &mut SolutionBuilder,
    nodes: &[SolutionNode],
    node_id: SolutionNodeId,
    first_cut_orientation: CutOrientation,
    root_has_content: bool,
) -> Result<()> {
    for child_id in &nodes[node_id as usize].children {
        let child = &nodes[*child_id as usize];
        if node_id == 0 && root_has_content && child.d >= 1 {
            continue;
        }
        if child.d <= 0 {
            add_subtree(builder, nodes, *child_id, first_cut_orientation, false)?;
            continue;
        }
        let cut_position = if delimited_along_x(first_cut_orientation, child.d) {
            child.r
        } else {
            child.t
        };
        builder.add_node(child.d, cut_position)?;
        if child.item_type_id >= 0 {
            builder.set_last_node_item(child.item_type_id)?;
        }
        add_subtree(builder, nodes, *child_id, first_cut_orientation, false)?;
    }
    Ok(())
}

fn add_dedicated_bin(
    builder: &mut SolutionBuilder,
    reduction: &Reduction,
    copies: BinPos,
    item_type_ids: &[ItemTypeId],
    axis: i32,
) -> Result<()> {
    let instance = reduction.original_instance;
    let bin_type = instance.bin_type(0);
    let parameters = instance.parameters();
    let cut_thickness = parameters.cut_thickness;
    let first_cut_orientation = if parameters.first_stage_orientation == CutOrientation::Any {
        CutOrientation::Vertical
    } else {
        parameters.first_stage_orientation
    };

    let along_x = axis == 0;
    builder.add_bin(0, copies, first_cut_orientation)?;
    let bin_other = if along_x {
        bin_type.rect.h
    } else {
        bin_type.rect.w
    };
    let mut items_other = 0;
    for item_type_id in item_type_ids {
        let rect = reduction.true_rect(*item_type_id);
        items_other = items_other.max(if along_x { rect.h } else { rect.w });
    }
    let first_stage = delimited_along_x(first_cut_orientation, 1) == along_x;
    let depth: Depth = if first_stage { 1 } else { 2 };
    let node_other = if first_stage { bin_other } else { items_other };
    if !first_stage {
        builder.add_node(1, items_other)?;
    }
    let mut start = 0;
    for item_type_id in item_type_ids {
        let rect = reduction.true_rect(*item_type_id);
        let length = if along_x { rect.w } else { rect.h };
        let other = if along_x { rect.h } else { rect.w };
        builder.add_node(depth, start + length)?;
        if other < node_other {
            builder.add_node(depth + 1, other)?;
        }
        builder.set_last_node_item(*item_type_id)?;
        start += length + cut_thickness;
    }
    Ok(())
}

#[allow(dead_code)]
fn _unused_profit(_profit: Profit) {}
