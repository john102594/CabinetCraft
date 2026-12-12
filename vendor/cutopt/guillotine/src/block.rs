//! Guillotine blocks: rectangular envelopes filled by items packed with
//! guillotine cuts.
//!
//! Port of `rectangleguillotine/block.cpp`.

use std::collections::HashSet;

use crate::instance::Instance;
use crate::types::{
    strictly_greater_resource, Area, BinTypeId, ItemPos, ItemTypeId, Length, Profit, Rectangle,
    ResourceId,
};

/// A guillotine block.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub rect: Rectangle,
    pub item_area: Area,
    pub item_profit: Profit,
    pub number_of_items: ItemPos,
    pub item_copies: Vec<(ItemTypeId, ItemPos)>,
    pub resource_consumption: Vec<f64>,
    pub resource_ids: Vec<ResourceId>,

    pub is_simple: bool,
    pub item_type_id: ItemTypeId,
    pub rotate: bool,

    pub cut_is_vertical: bool,
    pub child_1_id: ItemPos,
    pub child_2_id: ItemPos,
}

impl Default for Block {
    fn default() -> Self {
        Block {
            rect: Rectangle::default(),
            item_area: 0,
            item_profit: 0.0,
            number_of_items: 0,
            item_copies: Vec::new(),
            resource_consumption: Vec::new(),
            resource_ids: Vec::new(),
            is_simple: false,
            item_type_id: -1,
            rotate: false,
            cut_is_vertical: false,
            child_1_id: -1,
            child_2_id: -1,
        }
    }
}

impl Block {
    pub fn fill_rate(&self) -> f64 {
        if self.rect.w > 0 && self.rect.h > 0 {
            self.item_area as f64 / (self.rect.w as f64 * self.rect.h as f64)
        } else {
            0.0
        }
    }

    pub fn efficiency(&self) -> f64 {
        if self.rect.w > 0 && self.rect.h > 0 {
            self.item_profit / (self.rect.w as f64 * self.rect.h as f64)
        } else {
            0.0
        }
    }
}

/// Parameters of [`compute_blocks`].
#[derive(Clone, Debug)]
pub struct BlockParameters {
    pub maximum_number_of_blocks: ItemPos,
}

impl Default for BlockParameters {
    fn default() -> Self {
        BlockParameters {
            maximum_number_of_blocks: 10000,
        }
    }
}

/// Consumption of each resource of `bin_type_id` by `item_copies` alone.
pub fn compute_resource_consumption(
    instance: &Instance,
    bin_type_id: BinTypeId,
    item_copies: &[(ItemTypeId, ItemPos)],
) -> Vec<f64> {
    let bin_type = instance.bin_type(bin_type_id);
    let mut consumption = vec![0.0; bin_type.number_of_resources() as usize];
    for (item_type_id, copies) in item_copies {
        let item_type = instance.item_type(*item_type_id);
        for entry in &item_type.resources[bin_type_id as usize] {
            let schedule =
                &bin_type.resource(entry.resource_id).item_consumptions[entry.consumption_pos].1;
            if schedule.is_empty() {
                continue;
            }
            let scheduled = (*copies).min(schedule.len() as ItemPos);
            for copy in 0..scheduled {
                consumption[entry.resource_id as usize] += schedule[copy as usize];
            }
            consumption[entry.resource_id as usize] +=
                (copies - scheduled) as f64 * schedule.last().unwrap();
        }
    }
    consumption
}

/// Ids of the resources consumed by the item types of `item_copies`, sorted.
pub fn compute_resource_ids(
    instance: &Instance,
    bin_type_id: BinTypeId,
    item_copies: &[(ItemTypeId, ItemPos)],
) -> Vec<ResourceId> {
    let mut resource_ids = Vec::new();
    for (item_type_id, _) in item_copies {
        let item_type = instance.item_type(*item_type_id);
        for entry in &item_type.resources[bin_type_id as usize] {
            resource_ids.push(entry.resource_id);
        }
    }
    resource_ids.sort_unstable();
    resource_ids.dedup();
    resource_ids
}

/// `true` iff adding `added_consumption` stays within every hard capacity.
pub fn resource_feasible(
    instance: &Instance,
    bin_type_id: BinTypeId,
    consumption: &[f64],
    added_consumption: &[f64],
) -> bool {
    let bin_type = instance.bin_type(bin_type_id);
    for resource_id in 0..bin_type.number_of_resources() {
        let resource = bin_type.resource(resource_id);
        if resource.penalize {
            continue;
        }
        let previous = if consumption.is_empty() {
            0.0
        } else {
            consumption[resource_id as usize]
        };
        if strictly_greater_resource(
            previous + added_consumption[resource_id as usize],
            resource.capacity,
            resource.tolerance,
        ) {
            return false;
        }
    }
    true
}

/// Simple blocks of an item type for a bin type: grids of copies which fit.
pub fn compute_simple_blocks(
    instance: &Instance,
    bin_type_id: BinTypeId,
    item_type_id: ItemTypeId,
) -> Vec<Block> {
    let bin_type = instance.bin_type(bin_type_id);
    let bin_w = bin_type.rect.w;
    let bin_h = bin_type.rect.h;
    let cut_thickness = instance.parameters().cut_thickness;
    let item_type = instance.item_type(item_type_id);

    let mut blocks = Vec::new();
    if item_type.copies < 1 {
        return blocks;
    }
    let number_of_rotations = if item_type.oriented { 1 } else { 2 };
    for rotation in 0..number_of_rotations {
        let rotate = rotation == 1;
        let width = item_type.width(rotate);
        let height = item_type.height(rotate);
        let copies_max_x = item_type
            .copies
            .min((bin_w + cut_thickness) / (width + cut_thickness));
        for cx in 1..=copies_max_x {
            let copies_max_y =
                (item_type.copies / cx).min((bin_h + cut_thickness) / (height + cut_thickness));
            for cy in 1..=copies_max_y {
                let mut block = Block {
                    is_simple: true,
                    item_type_id,
                    rotate,
                    rect: Rectangle {
                        w: cx * width + (cx - 1) * cut_thickness,
                        h: cy * height + (cy - 1) * cut_thickness,
                    },
                    item_area: cx * cy * item_type.area(),
                    item_profit: (cx * cy) as Profit * item_type.profit,
                    item_copies: vec![(item_type_id, cx * cy)],
                    number_of_items: cx * cy,
                    ..Block::default()
                };
                block.resource_consumption =
                    compute_resource_consumption(instance, bin_type_id, &block.item_copies);
                if !resource_feasible(instance, bin_type_id, &[], &block.resource_consumption) {
                    continue;
                }
                block.resource_ids =
                    compute_resource_ids(instance, bin_type_id, &block.item_copies);
                blocks.push(block);
            }
        }
    }
    blocks
}

/// `true` iff the merged copies of two blocks don't exceed the item copies.
fn is_valid_item_copies(
    item_copies_1: &[(ItemTypeId, ItemPos)],
    item_copies_2: &[(ItemTypeId, ItemPos)],
    instance: &Instance,
) -> bool {
    for (item_type_id, copies) in merge_item_copies(item_copies_1, item_copies_2) {
        if copies > instance.item_type(item_type_id).copies {
            return false;
        }
    }
    true
}

fn merge_item_copies(
    item_copies_1: &[(ItemTypeId, ItemPos)],
    item_copies_2: &[(ItemTypeId, ItemPos)],
) -> Vec<(ItemTypeId, ItemPos)> {
    let mut result = Vec::new();
    let mut index_1 = 0;
    let mut index_2 = 0;
    while index_1 < item_copies_1.len() || index_2 < item_copies_2.len() {
        let entry = if index_1 == item_copies_1.len() {
            let entry = item_copies_2[index_2];
            index_2 += 1;
            entry
        } else if index_2 == item_copies_2.len()
            || item_copies_1[index_1].0 < item_copies_2[index_2].0
        {
            let entry = item_copies_1[index_1];
            index_1 += 1;
            entry
        } else if item_copies_1[index_1].0 > item_copies_2[index_2].0 {
            let entry = item_copies_2[index_2];
            index_2 += 1;
            entry
        } else {
            let entry = (
                item_copies_1[index_1].0,
                item_copies_1[index_1].1 + item_copies_2[index_2].1,
            );
            index_1 += 1;
            index_2 += 1;
            entry
        };
        result.push(entry);
    }
    result
}

/// "Worse" ordering used by the block queue (see `BlockFillRateLess`).
fn block_less(block_1: &Block, block_2: &Block) -> bool {
    if block_1.number_of_items == 1 {
        if block_2.number_of_items != 1 {
            return false;
        }
    } else if block_2.number_of_items == 1 {
        return true;
    }
    if block_1.efficiency() != block_2.efficiency() {
        return block_1.efficiency() < block_2.efficiency();
    }
    block_1.number_of_items > block_2.number_of_items
}

type BlockKey = (Length, Length, Vec<(ItemTypeId, ItemPos)>);

fn make_key(block: &Block) -> BlockKey {
    (block.rect.w, block.rect.h, block.item_copies.clone())
}

fn enqueue(
    queue: &mut Vec<Block>,
    block: Block,
    parameters: &BlockParameters,
    seen: &mut HashSet<BlockKey>,
) {
    queue.push(block);
    if parameters.maximum_number_of_blocks != -1
        && queue.len() as ItemPos > parameters.maximum_number_of_blocks
    {
        let mut worst_index = 0;
        for index in 1..queue.len() {
            if block_less(&queue[index], &queue[worst_index]) {
                worst_index = index;
            }
        }
        let key = make_key(&queue[worst_index]);
        seen.remove(&key);
        queue.swap_remove(worst_index);
    }
}

fn compute_blocks_for_bin(
    instance: &Instance,
    bin_type_id: BinTypeId,
    parameters: &BlockParameters,
    include_waste: bool,
) -> Vec<Block> {
    let bin_type = instance.bin_type(bin_type_id);
    let bin_w = bin_type.rect.w;
    let bin_h = bin_type.rect.h;
    let cut_thickness = instance.parameters().cut_thickness;

    let mut blocks_to_process: Vec<Block> = Vec::new();
    let mut returned_blocks: Vec<Block> = Vec::new();
    let mut seen: HashSet<BlockKey> = HashSet::new();

    for item_type_id in 0..instance.number_of_item_types() {
        for block in compute_simple_blocks(instance, bin_type_id, item_type_id) {
            let key = make_key(&block);
            if seen.insert(key) {
                enqueue(&mut blocks_to_process, block, parameters, &mut seen);
            }
        }
    }

    while !blocks_to_process.is_empty() {
        if parameters.maximum_number_of_blocks != -1
            && returned_blocks.len() as ItemPos >= parameters.maximum_number_of_blocks
        {
            break;
        }

        // Pop the best block (the greatest for `block_less`).
        let mut best_index = 0;
        for index in 1..blocks_to_process.len() {
            if block_less(&blocks_to_process[best_index], &blocks_to_process[index]) {
                best_index = index;
            }
        }
        let block = blocks_to_process.swap_remove(best_index);

        if !include_waste && instance.number_of_item_types() <= 3 && block.fill_rate() != 1.0 {
            continue;
        }

        let current_block_id = returned_blocks.len() as ItemPos;

        for (existing_index, existing_block) in returned_blocks.iter().enumerate() {
            if !include_waste
                && block.is_simple
                && existing_block.is_simple
                && block.item_type_id == existing_block.item_type_id
                && block.rotate == existing_block.rotate
            {
                continue;
            }
            for direction in 0..=1 {
                let fits = if direction == 0 {
                    block.rect.w + existing_block.rect.w + cut_thickness <= bin_w
                } else {
                    block.rect.h + existing_block.rect.h + cut_thickness <= bin_h
                };
                if !fits {
                    continue;
                }

                let (combined_width, combined_height) = if direction == 0 {
                    (
                        block.rect.w + existing_block.rect.w + cut_thickness,
                        block.rect.h.max(existing_block.rect.h),
                    )
                } else {
                    (
                        block.rect.w.max(existing_block.rect.w),
                        block.rect.h + existing_block.rect.h + cut_thickness,
                    )
                };
                let combined_profit = block.item_profit + existing_block.item_profit;
                let combined_number_of_items =
                    block.number_of_items + existing_block.number_of_items;

                if parameters.maximum_number_of_blocks != -1
                    && blocks_to_process.len() as ItemPos >= parameters.maximum_number_of_blocks
                {
                    let mut worst_index = 0;
                    for index in 1..blocks_to_process.len() {
                        if block_less(&blocks_to_process[index], &blocks_to_process[worst_index]) {
                            worst_index = index;
                        }
                    }
                    let worst_block = &blocks_to_process[worst_index];
                    if worst_block.number_of_items == 1 {
                        continue;
                    }
                    let combined_efficiency =
                        combined_profit / (combined_width as f64 * combined_height as f64);
                    let worst_efficiency = worst_block.efficiency();
                    if combined_efficiency < worst_efficiency {
                        continue;
                    }
                    if combined_efficiency == worst_efficiency
                        && worst_block.number_of_items <= combined_number_of_items
                    {
                        continue;
                    }
                }

                if !is_valid_item_copies(&block.item_copies, &existing_block.item_copies, instance)
                {
                    continue;
                }

                let combined_item_copies =
                    merge_item_copies(&block.item_copies, &existing_block.item_copies);
                let key = (
                    combined_width,
                    combined_height,
                    combined_item_copies.clone(),
                );
                if seen.contains(&key) {
                    continue;
                }
                seen.insert(key);

                let mut combined = Block {
                    rect: Rectangle {
                        w: combined_width,
                        h: combined_height,
                    },
                    item_area: block.item_area + existing_block.item_area,
                    item_profit: combined_profit,
                    number_of_items: combined_number_of_items,
                    item_copies: combined_item_copies.clone(),
                    is_simple: false,
                    cut_is_vertical: direction == 0,
                    child_1_id: current_block_id,
                    child_2_id: existing_index as ItemPos,
                    ..Block::default()
                };

                if combined.item_copies.len()
                    == block.item_copies.len() + existing_block.item_copies.len()
                {
                    combined.resource_consumption = block.resource_consumption.clone();
                    for (resource_id, value) in combined.resource_consumption.iter_mut().enumerate()
                    {
                        *value += existing_block.resource_consumption[resource_id];
                    }
                } else {
                    combined.resource_consumption =
                        compute_resource_consumption(instance, bin_type_id, &combined.item_copies);
                }
                if !resource_feasible(instance, bin_type_id, &[], &combined.resource_consumption) {
                    continue;
                }
                combined.resource_ids =
                    union_sorted(&block.resource_ids, &existing_block.resource_ids);
                enqueue(&mut blocks_to_process, combined, parameters, &mut seen);
            }
        }

        returned_blocks.push(block);
    }

    returned_blocks
}

fn union_sorted(left: &[ResourceId], right: &[ResourceId]) -> Vec<ResourceId> {
    let mut result = Vec::with_capacity(left.len() + right.len());
    let mut index_1 = 0;
    let mut index_2 = 0;
    while index_1 < left.len() || index_2 < right.len() {
        let value = if index_1 == left.len() {
            let value = right[index_2];
            index_2 += 1;
            value
        } else if index_2 == right.len() || left[index_1] < right[index_2] {
            let value = left[index_1];
            index_1 += 1;
            value
        } else if left[index_1] > right[index_2] {
            let value = right[index_2];
            index_2 += 1;
            value
        } else {
            index_1 += 1;
            index_2 += 1;
            left[index_1 - 1]
        };
        if result.last() != Some(&value) {
            result.push(value);
        }
    }
    result
}

/// Generate the guillotine blocks of every bin type of the instance.
pub fn compute_blocks(instance: &Instance, parameters: &BlockParameters) -> Vec<Vec<Block>> {
    compute_blocks_with_waste(instance, parameters, false)
}

/// Like [`compute_blocks`], but keeps blocks whose fill rate is lower than 1
/// when the instance has few item types. Needed by the column-based ILP,
/// which may need patterns with waste to cover the item copies exactly.
#[cfg_attr(not(feature = "lp"), allow(dead_code))]
pub(crate) fn compute_all_blocks(
    instance: &Instance,
    parameters: &BlockParameters,
) -> Vec<Vec<Block>> {
    compute_blocks_with_waste(instance, parameters, true)
}

fn compute_blocks_with_waste(
    instance: &Instance,
    parameters: &BlockParameters,
    include_waste: bool,
) -> Vec<Vec<Block>> {
    let mut result = Vec::with_capacity(instance.number_of_bin_types() as usize);
    for bin_type_id in 0..instance.number_of_bin_types() {
        result.push(compute_blocks_for_bin(
            instance,
            bin_type_id,
            parameters,
            include_waste,
        ));
    }
    result
}
