//! Port of `rectangleguillotine/tree_search_maximal_spaces`.
//!
//! Branching scheme over unused rectangular spaces (URS) and guillotine
//! blocks. The first part (structures and constructor) is ported; the
//! insertion generation and solution reconstruction are ported incrementally.

#![allow(dead_code)]

use crate::block::Block;
use crate::instance::Instance;
use crate::types::{
    Area, BinTypeId, Coord, CutOrientation, Depth, ItemPos, ItemTypeId, Length, Profit, Rectangle,
};

/// An unused rectangular space (URS).
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptySpace {
    pub bl_corner: Coord,
    pub width: Length,
    pub height: Length,
    pub depth: Depth,
    pub cut_orientation: CutOrientation,
}

impl EmptySpace {
    pub fn xs(&self) -> Length {
        self.bl_corner.x
    }
    pub fn ys(&self) -> Length {
        self.bl_corner.y
    }
    pub fn xe(&self) -> Length {
        self.bl_corner.x + self.width
    }
    pub fn ye(&self) -> Length {
        self.bl_corner.y + self.height
    }
    pub fn area(&self) -> Area {
        self.width * self.height
    }
}

/// Insertion of a block in a URS.
#[derive(Clone, Copy, Debug)]
pub struct Insertion {
    pub block_id: ItemPos,
    pub space_id: ItemPos,
    pub cut_orientation: CutOrientation,
    pub flip_first_cut: bool,
    pub guide: f64,
}

impl Default for Insertion {
    fn default() -> Self {
        Insertion {
            block_id: -1,
            space_id: -1,
            cut_orientation: CutOrientation::Vertical,
            flip_first_cut: false,
            guide: 0.0,
        }
    }
}

impl PartialEq for Insertion {
    fn eq(&self, other: &Self) -> bool {
        self.block_id == other.block_id
            && self.space_id == other.space_id
            && self.cut_orientation == other.cut_orientation
            && self.flip_first_cut == other.flip_first_cut
    }
}
impl Eq for Insertion {}

/// A placed block.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlacedBlock {
    pub block_id: ItemPos,
    pub bl_corner: Coord,
    pub cut_orientation: CutOrientation,
    pub flip_first_cut: bool,
}

/// Node of the maximal-spaces branching scheme.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: i64,
    pub placed_blocks: Vec<PlacedBlock>,
    pub empty_spaces: Vec<EmptySpace>,
    pub item_number_of_copies: Vec<ItemPos>,
    pub item_number_of_copies_hash: u64,
    pub resource_consumption: Vec<f64>,
    pub item_area: Area,
    pub profit: Profit,
    pub number_of_items: ItemPos,
    pub number_of_blocks: ItemPos,
    pub valid_block_ids: Vec<ItemPos>,
    pub greedy_value: Profit,
    pub cached_insertions: Vec<Insertion>,
    pub next_child_pos: i64,
}

/// Parameters of the maximal-spaces branching scheme.
#[derive(Clone, Debug)]
pub struct Parameters {
    pub first_cut_orientation: CutOrientation,
    pub use_loss_factor: bool,
    pub profit_density_exponent: f64,
    pub loss_factor_exponent: f64,
    pub number_of_items_exponent: f64,
}

impl Default for Parameters {
    fn default() -> Self {
        Parameters {
            first_cut_orientation: CutOrientation::Any,
            use_loss_factor: true,
            profit_density_exponent: 2.0,
            loss_factor_exponent: 2.6631,
            number_of_items_exponent: 0.3968,
        }
    }
}

/// Branching scheme for the 2D guillotine knapsack using maximal empty
/// spaces.
pub struct BranchingSchemeMaximalSpaces<'a, 'b> {
    instance: &'a Instance,
    blocks: &'b [Vec<Block>],
    parameters: Parameters,
    cut_thickness: Length,
    x_start: Length,
    y_start: Length,
    bin_rect: Rectangle,
    max_reachable_widths: Vec<Length>,
    max_reachable_heights: Vec<Length>,
    item_type_ids_by_efficiency: Vec<ItemTypeId>,
    knapsack_cutoff: std::cell::Cell<Profit>,
    best_profit: std::cell::Cell<Profit>,
    node_id: std::cell::Cell<i64>,
    insertions: std::cell::RefCell<Vec<Insertion>>,
    has_hard_resources: bool,
    copy_dependent_resource_consumptions: Vec<bool>,
    insertion_resource_consumption: std::cell::RefCell<Vec<f64>>,
    guide_upper_bounds: Vec<f64>,
    item_type_blocks: Vec<Vec<(ItemPos, ItemPos)>>,
    invalid_blocks: std::cell::RefCell<Vec<u8>>,
}

impl<'a, 'b> BranchingSchemeMaximalSpaces<'a, 'b> {
    pub fn new(instance: &'a Instance, blocks: &'b [Vec<Block>], parameters: Parameters) -> Self {
        let cut_thickness = instance.parameters().cut_thickness;
        let bin_type_id = instance.bin_type_id(0);
        let bin_type = instance.bin_type(bin_type_id);
        let x_start = instance.x_start(bin_type);
        let y_start = instance.y_start(bin_type);
        let bin_rect = Rectangle {
            w: bin_type.rect.w - bin_type.right_trim - x_start,
            h: bin_type.rect.h - bin_type.top_trim - y_start,
        };
        let mut has_hard_resources = false;
        for resource in &bin_type.resources {
            if !resource.penalize {
                has_hard_resources = true;
            }
        }
        let copy_dependent = crate::tree_search::copy_dependent_resource_consumptions(instance)
            [bin_type_id as usize]
            .clone();

        // Upper bounds of the guides.
        let mut guide_upper_bounds = Vec::new();
        let non_negative_penalties = bin_type
            .resources
            .iter()
            .all(|resource| !(resource.penalize && resource.penalty < 0.0));
        if parameters.use_loss_factor
            && parameters.profit_density_exponent > 0.0
            && parameters.loss_factor_exponent > 0.0
            && non_negative_penalties
        {
            guide_upper_bounds.resize(blocks[bin_type_id as usize].len(), 0.0);
            for (block_id, block) in blocks[bin_type_id as usize].iter().enumerate() {
                if block.item_profit <= 0.0 {
                    guide_upper_bounds[block_id] = 0.0;
                    continue;
                }
                let value = block.item_area as f64
                    * (block.item_profit / block.item_area as f64)
                        .powf(parameters.profit_density_exponent);
                guide_upper_bounds[block_id] = (1.0 + 1e-9)
                    * value
                    * (block.number_of_items as f64).powf(-parameters.number_of_items_exponent);
            }
        }

        // Blocks of each item type, by decreasing number of copies.
        let mut item_type_blocks: Vec<Vec<(ItemPos, ItemPos)>> =
            vec![Vec::new(); instance.number_of_item_types() as usize];
        for (block_id, block) in blocks[bin_type_id as usize].iter().enumerate() {
            for (item_type_id, copies) in &block.item_copies {
                item_type_blocks[*item_type_id as usize].push((*copies, block_id as ItemPos));
            }
        }
        for item_blocks in &mut item_type_blocks {
            item_blocks.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        }

        // Reachable lengths of rows/columns of items.
        let mut max_reachable_widths = Vec::new();
        let mut max_reachable_heights = Vec::new();
        for dimension in 0..2 {
            let bin_length = if dimension == 0 {
                bin_rect.w
            } else {
                bin_rect.h
            };
            let maximum_length = bin_length + cut_thickness;
            let mut reachable = vec![false; (maximum_length + 1).max(0) as usize];
            reachable[0] = true;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let number_of_rotations = if item_type.oriented { 1 } else { 2 };
                for rotation in 0..number_of_rotations {
                    let rotate = rotation == 1;
                    let item_length = cut_thickness
                        + if dimension == 0 {
                            item_type.width(rotate)
                        } else {
                            item_type.height(rotate)
                        };
                    if item_length > maximum_length {
                        continue;
                    }
                    let number_of_copies =
                        item_type.copies.min((maximum_length / item_length).max(0));
                    for _ in 0..number_of_copies {
                        let mut changed = false;
                        for length in (item_length..=maximum_length).rev() {
                            if !reachable[length as usize]
                                && reachable[(length - item_length) as usize]
                            {
                                reachable[length as usize] = true;
                                changed = true;
                            }
                        }
                        if !changed {
                            break;
                        }
                    }
                }
            }
            let max_reachable = if dimension == 0 {
                &mut max_reachable_widths
            } else {
                &mut max_reachable_heights
            };
            max_reachable.resize((bin_length + 1).max(0) as usize, 0);
            let mut last = 0;
            for length in 1..=bin_length {
                if reachable[(length + cut_thickness) as usize] {
                    last = length;
                }
                max_reachable[length as usize] = last;
            }
        }

        // Item types by decreasing efficiency.
        let mut item_type_ids_by_efficiency: Vec<ItemTypeId> = (0..instance.number_of_item_types())
            .filter(|item_type_id| instance.item_type(*item_type_id).profit > 0.0)
            .collect();
        item_type_ids_by_efficiency.sort_by(|&id_1, &id_2| {
            let type_1 = instance.item_type(id_1);
            let type_2 = instance.item_type(id_2);
            (type_2.profit / type_2.area() as f64)
                .partial_cmp(&(type_1.profit / type_1.area() as f64))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let knapsack_cutoff = instance.knapsack_cutoff();
        BranchingSchemeMaximalSpaces {
            instance,
            blocks,
            parameters,
            cut_thickness,
            x_start,
            y_start,
            bin_rect,
            max_reachable_widths,
            max_reachable_heights,
            item_type_ids_by_efficiency,
            knapsack_cutoff: std::cell::Cell::new(knapsack_cutoff),
            best_profit: std::cell::Cell::new(0.0),
            node_id: std::cell::Cell::new(0),
            insertions: std::cell::RefCell::new(Vec::new()),
            has_hard_resources,
            copy_dependent_resource_consumptions: copy_dependent,
            insertion_resource_consumption: std::cell::RefCell::new(Vec::new()),
            guide_upper_bounds,
            item_type_blocks,
            invalid_blocks: std::cell::RefCell::new(vec![0; blocks[bin_type_id as usize].len()]),
        }
    }

    pub fn instance(&self) -> &'a Instance {
        self.instance
    }

    pub fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    pub fn knapsack_cutoff(&self) -> Profit {
        self.knapsack_cutoff.get()
    }

    pub fn cut_is_vertical(&self, depth: Depth, cut_orientation: CutOrientation) -> bool {
        let even_depth = depth % 2 == 0;
        if cut_orientation == CutOrientation::Vertical {
            even_depth
        } else {
            !even_depth
        }
    }

    pub fn first_cut_can_be_flipped(&self, depth: Depth) -> bool {
        depth as i64 + 3 <= self.instance.parameters().number_of_stages
    }

    pub fn usable_area(&self, width: Length, height: Length) -> Area {
        if width <= 0 || height <= 0 {
            return 0;
        }
        let width = width.min(self.bin_rect.w);
        let height = height.min(self.bin_rect.h);
        self.max_reachable_widths[width as usize] * self.max_reachable_heights[height as usize]
    }

    pub fn insertion_loss_factor(
        &self,
        space: &EmptySpace,
        block: &Block,
        vertical_first: bool,
    ) -> f64 {
        let right_width = space.width - block.rect.w - self.cut_thickness;
        let above_height = space.height - block.rect.h - self.cut_thickness;
        let mut area = block.item_area;
        if vertical_first {
            area += self.usable_area(right_width, space.height);
            area += self.usable_area(block.rect.w, above_height);
        } else {
            area += self.usable_area(space.width, above_height);
            area += self.usable_area(right_width, block.rect.h);
        }
        area as f64 / space.area() as f64
    }

    pub fn find_best_space(&self, node: &Node) -> ItemPos {
        let mut best_id: ItemPos = -1;
        let mut best_area = Area::MAX;
        let mut best_distance = Length::MAX;
        for (space_id, space) in node.empty_spaces.iter().enumerate() {
            let area = space.area();
            let distance = space.bl_corner.x + space.bl_corner.y;
            if area < best_area || (area == best_area && distance < best_distance) {
                best_id = space_id as ItemPos;
                best_area = area;
                best_distance = distance;
            }
        }
        best_id
    }

    pub fn item_type_ids_by_efficiency(&self) -> &[ItemTypeId] {
        &self.item_type_ids_by_efficiency
    }

    pub fn cut_thickness(&self) -> Length {
        self.cut_thickness
    }

    pub fn x_start(&self) -> Length {
        self.x_start
    }

    pub fn y_start(&self) -> Length {
        self.y_start
    }

    pub fn bin_rect(&self) -> Rectangle {
        self.bin_rect
    }

    pub fn has_hard_resources(&self) -> bool {
        self.has_hard_resources
    }

    pub fn blocks(&self, bin_type_id: BinTypeId) -> &[Block] {
        &self.blocks[bin_type_id as usize]
    }

    pub fn item_type_blocks(&self, item_type_id: ItemTypeId) -> &[(ItemPos, ItemPos)] {
        &self.item_type_blocks[item_type_id as usize]
    }

    pub fn copy_dependent_resource_consumptions(&self) -> &[bool] {
        &self.copy_dependent_resource_consumptions
    }
}

impl<'a, 'b> BranchingSchemeMaximalSpaces<'a, 'b> {
    fn shifted_resource_consumption(&self, node: &Node, block: &Block) -> Vec<f64> {
        let bin_type_id = self.instance.bin_type_id(0);
        let mut shifted = false;
        for (item_type_id, _) in &block.item_copies {
            if self.copy_dependent_resource_consumptions[*item_type_id as usize]
                && node.item_number_of_copies[*item_type_id as usize] > 0
            {
                shifted = true;
                break;
            }
        }
        if !shifted {
            return block.resource_consumption.clone();
        }
        let bin_type = self.instance.bin_type(bin_type_id);
        let mut buffer = block.resource_consumption.clone();
        for (item_type_id, copies) in &block.item_copies {
            let number_in_bin = node.item_number_of_copies[*item_type_id as usize];
            if !self.copy_dependent_resource_consumptions[*item_type_id as usize]
                || number_in_bin == 0
            {
                continue;
            }
            let item_type = self.instance.item_type(*item_type_id);
            for consumption in &item_type.resources[bin_type_id as usize] {
                let resource = bin_type.resource(consumption.resource_id);
                let schedule = &resource.item_consumptions[consumption.consumption_pos].1;
                for copy in 0..*copies {
                    buffer[consumption.resource_id as usize] +=
                        crate::types::schedule_consumption(schedule, number_in_bin + copy)
                            - crate::types::schedule_consumption(schedule, copy);
                }
            }
        }
        buffer
    }

    fn block_resource_feasible(&self, node: &Node, block: &Block) -> bool {
        if !self.has_hard_resources {
            return true;
        }
        let bin_type_id = self.instance.bin_type_id(0);
        let bin_type = self.instance.bin_type(bin_type_id);
        let added = self.shifted_resource_consumption(node, block);
        for resource_id in 0..bin_type.number_of_resources() {
            let resource = bin_type.resource(resource_id);
            if resource.penalize {
                continue;
            }
            let previous = if node.resource_consumption.is_empty() {
                0.0
            } else {
                node.resource_consumption[resource_id as usize]
            };
            if crate::types::strictly_greater_resource(
                previous + added[resource_id as usize],
                resource.capacity,
                resource.tolerance,
            ) {
                return false;
            }
        }
        true
    }

    pub fn insertion_profit(&self, node: &Node, block: &Block) -> Profit {
        if node.resource_consumption.is_empty() {
            return block.item_profit;
        }
        let bin_type_id = self.instance.bin_type_id(0);
        let bin_type = self.instance.bin_type(bin_type_id);
        let added = self.shifted_resource_consumption(node, block);
        let mut penalty = 0.0;
        for resource_id in &block.resource_ids {
            let resource = bin_type.resource(*resource_id);
            if !resource.penalize {
                continue;
            }
            let previous = node.resource_consumption[*resource_id as usize];
            if !crate::types::strictly_greater_resource(
                previous,
                resource.capacity,
                resource.tolerance,
            ) && crate::types::strictly_greater_resource(
                previous + added[*resource_id as usize],
                resource.capacity,
                resource.tolerance,
            ) {
                penalty += resource.penalty;
            }
        }
        block.item_profit - penalty
    }

    pub fn upper_bound(&self, node: &Node) -> Profit {
        let mut capacity: Area = 0;
        for space in &node.empty_spaces {
            capacity += self.usable_area(space.width, space.height);
        }
        let mut bound = node.profit;
        for item_type_id in &self.item_type_ids_by_efficiency {
            if capacity <= 0 {
                break;
            }
            let item_type = self.instance.item_type(*item_type_id);
            let remaining_copies =
                item_type.copies - node.item_number_of_copies[*item_type_id as usize];
            if remaining_copies <= 0 {
                continue;
            }
            let mut fits = false;
            for space in &node.empty_spaces {
                let rotations = if item_type.oriented { 1 } else { 2 };
                for rotation in 0..rotations {
                    let rotate = rotation == 1;
                    if item_type.width(rotate) <= space.width
                        && item_type.height(rotate) <= space.height
                    {
                        fits = true;
                        break;
                    }
                }
                if fits {
                    break;
                }
            }
            if !fits {
                continue;
            }
            let area = capacity.min(remaining_copies as Area * item_type.area());
            bound += item_type.profit / item_type.area() as f64 * area as f64;
            capacity -= area;
        }
        bound
    }

    pub fn insertion_guide(
        &self,
        node: &Node,
        space: &EmptySpace,
        block: &Block,
        vertical_first: bool,
    ) -> f64 {
        let profit = self.insertion_profit(node, block);
        if !self.parameters.use_loss_factor {
            if profit <= 0.0 {
                return profit / block.rect.w as f64 * block.rect.h as f64;
            }
            return block.item_area as f64 / (block.rect.w * block.rect.h) as f64
                * (profit / block.item_area as f64).powf(self.parameters.profit_density_exponent);
        }
        let value = if profit > 0.0 {
            block.item_area as f64
                * (profit / block.item_area as f64).powf(self.parameters.profit_density_exponent)
        } else {
            profit
        };
        value
            * self
                .insertion_loss_factor(space, block, vertical_first)
                .powf(self.parameters.loss_factor_exponent)
            * (block.number_of_items as f64).powf(-self.parameters.number_of_items_exponent)
    }

    pub fn root(&self) -> Node {
        let mut node = Node {
            id: self.node_id.get(),
            item_number_of_copies: vec![0; self.instance.number_of_item_types() as usize],
            ..Node::default()
        };
        self.node_id.set(self.node_id.get() + 1);
        node.empty_spaces.push(EmptySpace {
            bl_corner: Coord {
                x: self.x_start,
                y: self.y_start,
            },
            width: self.bin_rect.w,
            height: self.bin_rect.h,
            depth: 0,
            cut_orientation: self.parameters.first_cut_orientation,
        });
        let bin_type = self.instance.bin_type(self.instance.bin_type_id(0));
        node.resource_consumption = vec![0.0; bin_type.number_of_resources() as usize];
        node.valid_block_ids =
            (0..self.blocks(self.instance.bin_type_id(0)).len() as ItemPos).collect();
        node
    }

    pub fn insertions(&self, parent: &Node) -> Vec<Insertion> {
        if parent.empty_spaces.is_empty() {
            return Vec::new();
        }
        let space_id = self.find_best_space(parent);
        let space = parent.empty_spaces[space_id as usize];
        let generate_both = space.cut_orientation == CutOrientation::Any;
        let generate_flipped = !generate_both && self.first_cut_can_be_flipped(space.depth);
        let bin_type_id = self.instance.bin_type_id(0);
        let mut insertions = Vec::new();
        let mut best_profit = Profit::NEG_INFINITY;
        let mut best_position: ItemPos = -1;
        for block_id in &parent.valid_block_ids {
            let block = &self.blocks(bin_type_id)[*block_id as usize];
            if block.rect.w > space.width || block.rect.h > space.height {
                continue;
            }
            let profit = parent.profit + self.insertion_profit(parent, block);
            if profit > best_profit {
                best_profit = profit;
                best_position = insertions.len() as ItemPos;
            }
            let orientation = if generate_both {
                CutOrientation::Vertical
            } else {
                space.cut_orientation
            };
            insertions.push(Insertion {
                block_id: *block_id,
                space_id,
                cut_orientation: orientation,
                flip_first_cut: false,
                guide: self.insertion_guide(
                    parent,
                    &space,
                    block,
                    self.cut_is_vertical(space.depth, orientation),
                ),
            });
            if generate_both {
                insertions.push(Insertion {
                    block_id: *block_id,
                    space_id,
                    cut_orientation: CutOrientation::Horizontal,
                    flip_first_cut: false,
                    guide: self.insertion_guide(
                        parent,
                        &space,
                        block,
                        self.cut_is_vertical(space.depth, CutOrientation::Horizontal),
                    ),
                });
            }
            if generate_flipped {
                insertions.push(Insertion {
                    block_id: *block_id,
                    space_id,
                    cut_orientation: space.cut_orientation,
                    flip_first_cut: true,
                    guide: self.insertion_guide(
                        parent,
                        &space,
                        block,
                        self.cut_is_vertical(space.depth + 1, space.cut_orientation),
                    ),
                });
            }
        }
        if best_position != -1 && best_profit > self.best_profit.get() {
            let mut node = parent.clone();
            self.apply_insertion(&mut node, &insertions[best_position as usize]);
            self.report_solution(&node);
        }
        insertions.sort_by(|ins_1, ins_2| {
            if ins_1.guide != ins_2.guide {
                return ins_2
                    .guide
                    .partial_cmp(&ins_1.guide)
                    .unwrap_or(std::cmp::Ordering::Equal);
            }
            let vertical_1 =
                self.cut_is_vertical(space.depth, ins_1.cut_orientation) != ins_1.flip_first_cut;
            let vertical_2 =
                self.cut_is_vertical(space.depth, ins_2.cut_orientation) != ins_2.flip_first_cut;
            vertical_2.cmp(&vertical_1)
        });
        insertions
    }

    pub fn best_insertion(&self, node: &Node) -> Insertion {
        if node.empty_spaces.is_empty() {
            return Insertion::default();
        }
        let space_id = self.find_best_space(node);
        let space = node.empty_spaces[space_id as usize];
        let orientation = if space.cut_orientation == CutOrientation::Any {
            CutOrientation::Vertical
        } else {
            space.cut_orientation
        };
        let bin_type_id = self.instance.bin_type_id(0);
        let mut best = Insertion {
            block_id: -1,
            ..Default::default()
        };
        let mut best_guide = -1.0;
        for block_id in &node.valid_block_ids {
            let block = &self.blocks(bin_type_id)[*block_id as usize];
            if block.rect.w > space.width || block.rect.h > space.height {
                continue;
            }
            if !self.guide_upper_bounds.is_empty()
                && self.guide_upper_bounds[*block_id as usize] <= best_guide
            {
                continue;
            }
            let guide = self.insertion_guide(
                node,
                &space,
                block,
                self.cut_is_vertical(space.depth, orientation),
            );
            if guide > best_guide {
                best_guide = guide;
                best.block_id = *block_id;
                best.space_id = space_id;
                best.cut_orientation = orientation;
                best.guide = guide;
            }
        }
        best
    }

    pub fn apply_insertion(&self, node: &mut Node, insertion: &Insertion) {
        let bin_type_id = self.instance.bin_type_id(0);
        let space = node.empty_spaces[insertion.space_id as usize];
        let block = &self.blocks(bin_type_id)[insertion.block_id as usize];
        let w_b = block.rect.w;
        let h_b = block.rect.h;
        let bl = space.bl_corner;
        let mut d = space.depth;
        let co = insertion.cut_orientation;
        if insertion.flip_first_cut {
            d += 1;
        }
        node.placed_blocks.push(PlacedBlock {
            block_id: insertion.block_id,
            bl_corner: bl,
            cut_orientation: co,
            flip_first_cut: insertion.flip_first_cut,
        });
        node.profit += self.insertion_profit(node, block);
        let block_consumption = self.shifted_resource_consumption(node, block);
        for (resource_id, consumption) in block_consumption.iter().enumerate() {
            node.resource_consumption[resource_id] += consumption;
        }
        for (item_type_id, copies) in &block.item_copies {
            node.item_number_of_copies[*item_type_id as usize] += copies;
        }
        node.item_area += block.item_area;
        node.number_of_items += block.number_of_items;
        node.number_of_blocks += 1;
        node.id = self.node_id.get();
        self.node_id.set(self.node_id.get() + 1);
        node.empty_spaces.remove(insertion.space_id as usize);
        let vertical_first = self.cut_is_vertical(d, co);
        if vertical_first {
            if space.xe() > bl.x + w_b + self.cut_thickness {
                node.empty_spaces.push(EmptySpace {
                    bl_corner: Coord {
                        x: bl.x + w_b + self.cut_thickness,
                        y: bl.y,
                    },
                    width: space.xe() - bl.x - w_b - self.cut_thickness,
                    height: space.height,
                    depth: d + 1,
                    cut_orientation: co,
                });
            }
            if space.ye() > bl.y + h_b + self.cut_thickness {
                node.empty_spaces.push(EmptySpace {
                    bl_corner: Coord {
                        x: bl.x,
                        y: bl.y + h_b + self.cut_thickness,
                    },
                    width: w_b,
                    height: space.ye() - bl.y - h_b - self.cut_thickness,
                    depth: d + 2,
                    cut_orientation: co,
                });
            }
        } else {
            if space.ye() > bl.y + h_b + self.cut_thickness {
                node.empty_spaces.push(EmptySpace {
                    bl_corner: Coord {
                        x: bl.x,
                        y: bl.y + h_b + self.cut_thickness,
                    },
                    width: space.width,
                    height: space.ye() - bl.y - h_b - self.cut_thickness,
                    depth: d + 1,
                    cut_orientation: co,
                });
            }
            if space.xe() > bl.x + w_b + self.cut_thickness {
                node.empty_spaces.push(EmptySpace {
                    bl_corner: Coord {
                        x: bl.x + w_b + self.cut_thickness,
                        y: bl.y,
                    },
                    width: space.xe() - bl.x - w_b - self.cut_thickness,
                    height: h_b,
                    depth: d + 2,
                    cut_orientation: co,
                });
            }
        }
        if self.has_hard_resources {
            let mut valid = Vec::new();
            for block_id in &node.valid_block_ids {
                let candidate = &self.blocks(bin_type_id)[*block_id as usize];
                let fits_copies = candidate.item_copies.iter().all(|(item_type_id, copies)| {
                    node.item_number_of_copies[*item_type_id as usize] + copies
                        <= self.instance.item_type(*item_type_id).copies
                });
                if fits_copies && self.block_resource_feasible(node, candidate) {
                    valid.push(*block_id);
                }
            }
            node.valid_block_ids = valid;
        } else {
            let mut has_invalid = false;
            for (item_type_id, _) in &block.item_copies {
                let remaining = self.instance.item_type(*item_type_id).copies
                    - node.item_number_of_copies[*item_type_id as usize];
                for (copies, block_id) in self.item_type_blocks(*item_type_id) {
                    if *copies <= remaining {
                        break;
                    }
                    self.invalid_blocks.borrow_mut()[*block_id as usize] = 1;
                    has_invalid = true;
                }
            }
            if has_invalid {
                let invalid = self.invalid_blocks.borrow();
                node.valid_block_ids
                    .retain(|block_id| invalid[*block_id as usize] == 0);
                drop(invalid);
                for (item_type_id, _) in &block.item_copies {
                    let remaining = self.instance.item_type(*item_type_id).copies
                        - node.item_number_of_copies[*item_type_id as usize];
                    for (copies, block_id) in self.item_type_blocks(*item_type_id) {
                        if *copies <= remaining {
                            break;
                        }
                        self.invalid_blocks.borrow_mut()[*block_id as usize] = 0;
                    }
                }
            }
        }
        let mut space_index = 0;
        while space_index < node.empty_spaces.len() {
            let space = node.empty_spaces[space_index];
            let has_fitting_block = node.valid_block_ids.iter().any(|block_id| {
                let candidate = &self.blocks(bin_type_id)[*block_id as usize];
                candidate.rect.w <= space.width && candidate.rect.h <= space.height
            });
            if !has_fitting_block {
                node.empty_spaces.swap_remove(space_index);
            } else {
                space_index += 1;
            }
        }
    }

    pub fn compute_guide_greedy(&self, node: &Node) -> Profit {
        let mut greedy = node.clone();
        loop {
            let insertion = self.best_insertion(&greedy);
            if insertion.block_id == -1 {
                break;
            }
            self.apply_insertion(&mut greedy, &insertion);
        }
        self.report_solution(&greedy);
        greedy.profit
    }

    fn report_solution(&self, node: &Node) {
        if node.profit <= self.best_profit.get() {
            return;
        }
        self.best_profit.set(node.profit);
        if self.instance.objective() == crate::types::Objective::Knapsack {
            self.knapsack_cutoff
                .set(self.knapsack_cutoff.get().max(node.profit));
        }
    }

    pub fn children(&self, parent: &Node) -> Vec<Node> {
        let insertions = self.insertions(parent);
        let mut children = Vec::with_capacity(insertions.len());
        for insertion in insertions {
            let mut node = parent.clone();
            node.cached_insertions.clear();
            node.next_child_pos = 0;
            self.apply_insertion(&mut node, &insertion);
            node.greedy_value = self.compute_guide_greedy(&node);
            children.push(node);
        }
        children
    }
}

impl<'a, 'b> BranchingSchemeMaximalSpaces<'a, 'b> {
    pub fn infertile(&self, node: &Node) -> bool {
        node.next_child_pos > 0 && node.next_child_pos >= node.cached_insertions.len() as i64
    }

    pub fn next_child(&self, node: &mut Node) -> Option<Node> {
        if node.next_child_pos == 0 {
            node.cached_insertions = self.insertions(node);
        }
        let position = node.next_child_pos;
        node.next_child_pos += 1;
        if position >= node.cached_insertions.len() as i64 {
            return None;
        }
        let insertion = node.cached_insertions[position as usize];
        let mut child = node.clone();
        child.cached_insertions.clear();
        child.next_child_pos = 0;
        self.apply_insertion(&mut child, &insertion);
        child.greedy_value = self.compute_guide_greedy(&child);
        Some(child)
    }
}

impl<'a, 'b> crate::iterative_beam_search::BeamSearchBranchingScheme
    for BranchingSchemeMaximalSpaces<'a, 'b>
{
    type Node = Node;

    fn root(&self) -> Self::Node {
        BranchingSchemeMaximalSpaces::root(self)
    }

    fn children(&self, parent: &Self::Node) -> Vec<Self::Node> {
        BranchingSchemeMaximalSpaces::children(self, parent)
    }

    fn better(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        match self.instance.objective() {
            crate::types::Objective::Knapsack | crate::types::Objective::Feasibility => {
                node_1.profit > node_2.profit
            }
            _ => false,
        }
    }

    fn bound(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        match self.instance.objective() {
            crate::types::Objective::Knapsack => {
                if self.full(node_2) {
                    return true;
                }
                let bound = self.upper_bound(node_1);
                bound < self.knapsack_cutoff() || bound <= node_2.profit
            }
            crate::types::Objective::Feasibility => self.full(node_2),
            _ => false,
        }
    }

    fn full(&self, node: &Self::Node) -> bool {
        node.number_of_items == self.instance.number_of_items()
    }

    fn guide_less(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        if node_1.number_of_blocks == 0 {
            return true;
        }
        if node_2.number_of_blocks == 0 {
            return false;
        }
        if node_1.greedy_value != node_2.greedy_value {
            return node_1.greedy_value > node_2.greedy_value;
        }
        if node_1.profit != node_2.profit {
            return node_1.profit > node_2.profit;
        }
        node_1.id > node_2.id
    }

    fn comparable(&self, _node: &Self::Node) -> bool {
        true
    }

    fn dominates(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        node_1.greedy_value >= node_2.greedy_value
    }

    fn parent(_node: &Self::Node) -> Option<usize> {
        None
    }

    fn set_parent(_node: &mut Self::Node, _parent: Option<usize>) {}

    fn id(node: &Self::Node) -> i64 {
        node.id
    }

    fn depth(node: &Self::Node) -> i64 {
        node.number_of_blocks
    }

    fn history_key(node: &Self::Node) -> Vec<crate::types::ItemPos> {
        node.item_number_of_copies.clone()
    }

    fn infertile(&self, node: &Self::Node) -> bool {
        BranchingSchemeMaximalSpaces::infertile(self, node)
    }

    fn next_child(&self, node: &mut Self::Node) -> Option<Self::Node> {
        BranchingSchemeMaximalSpaces::next_child(self, node)
    }
}

impl<'a, 'b> BranchingSchemeMaximalSpaces<'a, 'b> {
    fn expand_simple_block(
        &self,
        block: &Block,
        x: Length,
        y: Length,
        placements: &mut Vec<crate::post_process::ItemPlacement>,
    ) {
        let item_type = self.instance.item_type(block.item_type_id);
        let width = item_type.width(block.rotate);
        let height = item_type.height(block.rotate);
        let step_x = width + self.cut_thickness;
        let step_y = height + self.cut_thickness;
        let cx = if step_x > 0 {
            (block.rect.w + self.cut_thickness) / step_x
        } else {
            1
        };
        let cy = if step_y > 0 {
            (block.rect.h + self.cut_thickness) / step_y
        } else {
            1
        };
        for iy in 0..cy.max(1) {
            for ix in 0..cx.max(1) {
                let l = x + ix * step_x;
                let b = y + iy * step_y;
                placements.push(crate::post_process::ItemPlacement {
                    item_type_id: block.item_type_id,
                    l,
                    r: l + width,
                    b,
                    t: b + height,
                });
            }
        }
    }

    fn expand_block(
        &self,
        block_id: ItemPos,
        x: Length,
        y: Length,
        placements: &mut Vec<crate::post_process::ItemPlacement>,
    ) {
        let block = &self.blocks(self.instance.bin_type_id(0))[block_id as usize];
        if block.is_simple {
            self.expand_simple_block(block, x, y, placements);
            return;
        }
        let child_1 = &self.blocks(self.instance.bin_type_id(0))[block.child_1_id as usize];
        let child_2 = &self.blocks(self.instance.bin_type_id(0))[block.child_2_id as usize];
        self.expand_block(block.child_1_id, x, y, placements);
        if block.cut_is_vertical {
            self.expand_block(
                block.child_2_id,
                x + child_1.rect.w + self.cut_thickness,
                y,
                placements,
            );
        } else {
            self.expand_block(
                block.child_2_id,
                x,
                y + child_1.rect.h + self.cut_thickness,
                placements,
            );
        }
        let _ = child_2;
    }

    pub fn to_solution(&self, node: &Node) -> crate::solution::Solution<'a> {
        // Run greedy to completion, like upstream.
        let mut greedy = node.clone();
        loop {
            let insertion = self.best_insertion(&greedy);
            if insertion.block_id == -1 {
                break;
            }
            self.apply_insertion(&mut greedy, &insertion);
        }
        if let Some(solution) = self.node_to_solution_exact(&greedy) {
            return solution;
        }
        // Fallback: build a guillotine solution from the placements.
        let mut placements = Vec::new();
        for placed_block in &greedy.placed_blocks {
            self.expand_block(
                placed_block.block_id,
                placed_block.bl_corner.x,
                placed_block.bl_corner.y,
                &mut placements,
            );
        }
        let bin_type_id = self.instance.bin_type_id(0);
        let solution =
            crate::post_process::build_guillotine_solution(self.instance, bin_type_id, &placements);
        if solution.number_of_different_bins() == 0 {
            return crate::solution::Solution::new(self.instance);
        }
        solution
    }
}

/// Parameters of the exact maximal-spaces tree search.
#[derive(Clone, Debug)]
pub struct TreeSearchMaximalSpacesParameters {
    pub time_limit: f64,
    pub maximum_number_of_blocks: ItemPos,
    pub optimization_mode: crate::types::OptimizationMode,
    pub not_anytime_tree_search_queue_size: i64,
}

impl Default for TreeSearchMaximalSpacesParameters {
    fn default() -> Self {
        TreeSearchMaximalSpacesParameters {
            time_limit: 10.0,
            maximum_number_of_blocks: 10_000,
            optimization_mode: crate::types::OptimizationMode::Anytime,
            not_anytime_tree_search_queue_size: 1,
        }
    }
}

/// Run the exact maximal-spaces tree search (knapsack/feasibility for now).
pub fn tree_search_maximal_spaces_exact<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchMaximalSpacesParameters,
) -> crate::error::Result<crate::output::Output<'a>> {
    if instance.number_of_bins() > 1 {
        return Err(crate::error::Error::unsupported(
            "maximal spaces does not support more than one bin",
        ));
    }
    if !matches!(
        instance.objective(),
        crate::types::Objective::Knapsack | crate::types::Objective::Feasibility
    ) {
        return Err(crate::error::Error::unsupported(
            "maximal spaces exact only supports knapsack/feasibility yet",
        ));
    }
    let blocks = crate::block::compute_blocks(
        instance,
        &crate::block::BlockParameters {
            maximum_number_of_blocks: parameters.maximum_number_of_blocks,
        },
    );
    let scheme = BranchingSchemeMaximalSpaces::new(
        instance,
        &blocks,
        Parameters {
            first_cut_orientation: instance.parameters().first_stage_orientation,
            ..Default::default()
        },
    );
    let start = std::time::Instant::now();
    let (minimum_size, growth_factor, maximum_size) = if matches!(
        parameters.optimization_mode,
        crate::types::OptimizationMode::Anytime | crate::types::OptimizationMode::Exact
    ) {
        (1, 1.5, 100_000_000)
    } else {
        let queue_size = parameters.not_anytime_tree_search_queue_size.max(1) as usize;
        (1, queue_size as f64, queue_size)
    };
    let output = crate::iterative_beam_search::iterative_beam_search(
        &scheme,
        &crate::iterative_beam_search::IterativeBeamSearch2Parameters {
            growth_factor,
            minimum_size_of_the_queue: minimum_size,
            maximum_size_of_the_queue: maximum_size,
            maximum_number_of_nodes_expanded: usize::MAX,
            maximum_size_of_the_solution_pool: 10,
            global_history: true,
            json_search_tree_path: None,
            time_limit: parameters.time_limit,
        },
    )?;
    let solution = scheme.to_solution(&output.arena[output.best_node]);
    let mut output_solution = crate::output::Output::new(instance);
    if solution.feasible() {
        output_solution
            .solution_pool
            .add(solution, "maximal-spaces");
    }
    output_solution.time = start.elapsed().as_secs_f64();
    Ok(output_solution)
}

/// Port of `tree_search_maximal_spaces` for the BinPacking objective:
/// sequential feasibility around the exact maximal-spaces solver.
pub fn tree_search_maximal_spaces_bin_packing<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchMaximalSpacesParameters,
) -> crate::error::Result<crate::output::Output<'a>> {
    use crate::types::Objective;
    if instance.objective() != Objective::BinPacking {
        return Err(crate::error::Error::unsupported(
            "maximal spaces bin packing requires the bin packing objective",
        ));
    }
    let start = std::time::Instant::now();
    let sequential_parameters = crate::sequential_feasibility::SequentialFeasibilityParameters {
        time_limit: parameters.time_limit,
    };
    crate::sequential_feasibility::sequential_feasibility_with_solver(
        instance,
        |sub_instance| {
            let remaining = (parameters.time_limit - start.elapsed().as_secs_f64()).max(0.001);
            let sub_parameters = TreeSearchMaximalSpacesParameters {
                time_limit: remaining,
                ..parameters.clone()
            };
            let output = tree_search_maximal_spaces_exact(sub_instance, &sub_parameters)?;
            let best = output.solution_pool.best();
            if best.feasible() {
                Ok(Some(best.clone()))
            } else {
                Ok(None)
            }
        },
        &sequential_parameters,
    )
}

/// Cut-tree node used by the exact `node_to_solution`.
#[derive(Clone, Debug, Default)]
struct CutNode {
    depth: Depth,
    l: Length,
    r: Length,
    b: Length,
    t: Length,
    item_type_id: ItemTypeId,
    children: Vec<usize>,
}

impl<'a, 'b> BranchingSchemeMaximalSpaces<'a, 'b> {
    /// Convert a node into a solution, expanding its blocks into the exact
    /// guillotine cut tree of upstream.
    pub fn node_to_solution_exact(
        &self,
        packed_node: &Node,
    ) -> Option<crate::solution::Solution<'a>> {
        let bin_type_id = self.instance.bin_type_id(0);
        let bin_type = self.instance.bin_type(bin_type_id);
        let fco = packed_node
            .placed_blocks
            .first()
            .map(|block| block.cut_orientation)
            .unwrap_or(CutOrientation::Vertical);
        let mut tree = CutTreeBuilder {
            scheme: self,
            fco,
            cut_nodes: Vec::new(),
        };
        let root = CutNode {
            depth: 0,
            l: if bin_type.left_trim_type == crate::types::TrimType::Hard {
                bin_type.left_trim
            } else {
                0
            },
            r: bin_type.rect.w
                - if bin_type.right_trim_type == crate::types::TrimType::Hard {
                    bin_type.right_trim
                } else {
                    0
                },
            b: if bin_type.bottom_trim_type == crate::types::TrimType::Hard {
                bin_type.bottom_trim
            } else {
                0
            },
            t: bin_type.rect.h
                - if bin_type.top_trim_type == crate::types::TrimType::Hard {
                    bin_type.top_trim
                } else {
                    0
                },
            item_type_id: -1,
            children: Vec::new(),
        };
        tree.cut_nodes.push(root);
        let mut urs_list: Vec<(EmptySpace, usize)> = vec![(
            EmptySpace {
                bl_corner: Coord {
                    x: self.x_start,
                    y: self.y_start,
                },
                width: self.bin_rect.w,
                height: self.bin_rect.h,
                depth: 0,
                cut_orientation: self.parameters.first_cut_orientation,
            },
            0,
        )];
        for placed_block in &packed_node.placed_blocks {
            let best_idx = urs_list.iter().position(|(space, _)| {
                space.bl_corner.x == placed_block.bl_corner.x
                    && space.bl_corner.y == placed_block.bl_corner.y
            })?;
            let (urs, mut urs_node_idx) = urs_list[best_idx];
            let block = &self.blocks(bin_type_id)[placed_block.block_id as usize];
            let w_b = block.rect.w;
            let h_b = block.rect.h;
            let mut d = urs.depth;
            let co = placed_block.cut_orientation;
            if placed_block.flip_first_cut {
                let wrap_idx = tree.cut_nodes.len();
                tree.cut_nodes.push(CutNode {
                    depth: d + 1,
                    l: urs.xs(),
                    r: urs.xe(),
                    b: urs.ys(),
                    t: urs.ye(),
                    item_type_id: -1,
                    children: Vec::new(),
                });
                tree.cut_nodes[urs_node_idx].children.push(wrap_idx);
                urs_node_idx = wrap_idx;
                d += 1;
            }
            let vertical_first = self.cut_is_vertical(d, co);
            let mut new_urs: Vec<(EmptySpace, usize)> = Vec::new();
            let block_area_idx;
            if vertical_first {
                let strip_idx = tree.cut_nodes.len();
                tree.cut_nodes.push(CutNode {
                    depth: d + 1,
                    l: urs.xs(),
                    r: urs.xs() + w_b,
                    b: urs.ys(),
                    t: urs.ye(),
                    item_type_id: -1,
                    children: Vec::new(),
                });
                tree.cut_nodes[urs_node_idx].children.push(strip_idx);
                if urs.xe() > urs.xs() + w_b + self.cut_thickness {
                    let right_idx = tree.cut_nodes.len();
                    let rl = urs.xs() + w_b + self.cut_thickness;
                    tree.cut_nodes.push(CutNode {
                        depth: d + 1,
                        l: rl,
                        r: urs.xe(),
                        b: urs.ys(),
                        t: urs.ye(),
                        item_type_id: -1,
                        children: Vec::new(),
                    });
                    tree.cut_nodes[urs_node_idx].children.push(right_idx);
                    new_urs.push((
                        EmptySpace {
                            bl_corner: Coord { x: rl, y: urs.ys() },
                            width: urs.xe() - rl,
                            height: urs.height,
                            depth: d + 1,
                            cut_orientation: co,
                        },
                        right_idx,
                    ));
                }
                block_area_idx = tree.cut_nodes.len();
                tree.cut_nodes.push(CutNode {
                    depth: d + 2,
                    l: urs.xs(),
                    r: urs.xs() + w_b,
                    b: urs.ys(),
                    t: urs.ys() + h_b,
                    item_type_id: -1,
                    children: Vec::new(),
                });
                tree.cut_nodes[strip_idx].children.push(block_area_idx);
                if urs.ye() > urs.ys() + h_b + self.cut_thickness {
                    let above_idx = tree.cut_nodes.len();
                    let ab = urs.ys() + h_b + self.cut_thickness;
                    tree.cut_nodes.push(CutNode {
                        depth: d + 2,
                        l: urs.xs(),
                        r: urs.xs() + w_b,
                        b: ab,
                        t: urs.ye(),
                        item_type_id: -1,
                        children: Vec::new(),
                    });
                    tree.cut_nodes[strip_idx].children.push(above_idx);
                    new_urs.push((
                        EmptySpace {
                            bl_corner: Coord { x: urs.xs(), y: ab },
                            width: w_b,
                            height: urs.ye() - ab,
                            depth: d + 2,
                            cut_orientation: co,
                        },
                        above_idx,
                    ));
                }
            } else {
                let slab_idx = tree.cut_nodes.len();
                tree.cut_nodes.push(CutNode {
                    depth: d + 1,
                    l: urs.xs(),
                    r: urs.xe(),
                    b: urs.ys(),
                    t: urs.ys() + h_b,
                    item_type_id: -1,
                    children: Vec::new(),
                });
                tree.cut_nodes[urs_node_idx].children.push(slab_idx);
                if urs.ye() > urs.ys() + h_b + self.cut_thickness {
                    let above_idx = tree.cut_nodes.len();
                    let ab = urs.ys() + h_b + self.cut_thickness;
                    tree.cut_nodes.push(CutNode {
                        depth: d + 1,
                        l: urs.xs(),
                        r: urs.xe(),
                        b: ab,
                        t: urs.ye(),
                        item_type_id: -1,
                        children: Vec::new(),
                    });
                    tree.cut_nodes[urs_node_idx].children.push(above_idx);
                    new_urs.push((
                        EmptySpace {
                            bl_corner: Coord { x: urs.xs(), y: ab },
                            width: urs.width,
                            height: urs.ye() - ab,
                            depth: d + 1,
                            cut_orientation: co,
                        },
                        above_idx,
                    ));
                }
                block_area_idx = tree.cut_nodes.len();
                tree.cut_nodes.push(CutNode {
                    depth: d + 2,
                    l: urs.xs(),
                    r: urs.xs() + w_b,
                    b: urs.ys(),
                    t: urs.ys() + h_b,
                    item_type_id: -1,
                    children: Vec::new(),
                });
                tree.cut_nodes[slab_idx].children.push(block_area_idx);
                if urs.xe() > urs.xs() + w_b + self.cut_thickness {
                    let right_idx = tree.cut_nodes.len();
                    let rl = urs.xs() + w_b + self.cut_thickness;
                    tree.cut_nodes.push(CutNode {
                        depth: d + 2,
                        l: rl,
                        r: urs.xe(),
                        b: urs.ys(),
                        t: urs.ys() + h_b,
                        item_type_id: -1,
                        children: Vec::new(),
                    });
                    tree.cut_nodes[slab_idx].children.push(right_idx);
                    new_urs.push((
                        EmptySpace {
                            bl_corner: Coord { x: rl, y: urs.ys() },
                            width: urs.xe() - rl,
                            height: h_b,
                            depth: d + 2,
                            cut_orientation: co,
                        },
                        right_idx,
                    ));
                }
            }
            tree.place_block(
                block_area_idx,
                placed_block.block_id,
                d + 2,
                placed_block.bl_corner.x,
                placed_block.bl_corner.y,
                block.rect.w,
                block.rect.h,
            );
            urs_list.swap_remove(best_idx);
            urs_list.extend(new_urs);
        }
        tree.build_solution(bin_type_id)
    }
}

struct CutTreeBuilder<'s, 'a, 'b> {
    scheme: &'s BranchingSchemeMaximalSpaces<'a, 'b>,
    fco: CutOrientation,
    cut_nodes: Vec<CutNode>,
}

impl<'s, 'a, 'b> CutTreeBuilder<'s, 'a, 'b> {
    fn add_cut_node(
        &mut self,
        depth: Depth,
        l: Length,
        r: Length,
        b: Length,
        t: Length,
        item_type_id: ItemTypeId,
    ) -> usize {
        let index = self.cut_nodes.len();
        self.cut_nodes.push(CutNode {
            depth,
            l,
            r,
            b,
            t,
            item_type_id,
            children: Vec::new(),
        });
        index
    }

    fn place_simple_block(
        &mut self,
        parent_idx: usize,
        block: &Block,
        d_parent: Depth,
        bx0: Length,
        by0: Length,
    ) {
        let item_type = self.scheme.instance.item_type(block.item_type_id);
        let bw = item_type.width(block.rotate);
        let bh = item_type.height(block.rotate);
        let cx = if bw > 0 {
            (block.rect.w + self.scheme.cut_thickness) / (bw + self.scheme.cut_thickness)
        } else {
            1
        };
        let cy = if bh > 0 {
            (block.rect.h + self.scheme.cut_thickness) / (bh + self.scheme.cut_thickness)
        } else {
            1
        };
        if cx == 1 && cy == 1 {
            self.cut_nodes[parent_idx].item_type_id = block.item_type_id;
            return;
        }
        let required_vertical = self.scheme.cut_is_vertical(d_parent, self.fco);
        if cx == 1 {
            if required_vertical {
                let wrap_idx =
                    self.add_cut_node(d_parent + 1, bx0, bx0 + bw, by0, by0 + block.rect.h, -1);
                self.cut_nodes[parent_idx].children.push(wrap_idx);
                self.place_simple_block(wrap_idx, block, d_parent + 1, bx0, by0);
                return;
            }
            for ccy in 0..cy {
                let cell_b = by0 + ccy * (bh + self.scheme.cut_thickness);
                let child_idx = self.add_cut_node(
                    d_parent + 1,
                    bx0,
                    bx0 + bw,
                    cell_b,
                    cell_b + bh,
                    block.item_type_id,
                );
                self.cut_nodes[parent_idx].children.push(child_idx);
            }
            return;
        }
        if cy == 1 {
            if !required_vertical {
                let wrap_idx =
                    self.add_cut_node(d_parent + 1, bx0, bx0 + block.rect.w, by0, by0 + bh, -1);
                self.cut_nodes[parent_idx].children.push(wrap_idx);
                self.place_simple_block(wrap_idx, block, d_parent + 1, bx0, by0);
                return;
            }
            for ccx in 0..cx {
                let cell_l = bx0 + ccx * (bw + self.scheme.cut_thickness);
                let child_idx = self.add_cut_node(
                    d_parent + 1,
                    cell_l,
                    cell_l + bw,
                    by0,
                    by0 + bh,
                    block.item_type_id,
                );
                self.cut_nodes[parent_idx].children.push(child_idx);
            }
            return;
        }
        if required_vertical {
            for ccx in 0..cx {
                let col_l = bx0 + ccx * (bw + self.scheme.cut_thickness);
                let col_idx =
                    self.add_cut_node(d_parent + 1, col_l, col_l + bw, by0, by0 + block.rect.h, -1);
                self.cut_nodes[parent_idx].children.push(col_idx);
                for ccy in 0..cy {
                    let cell_b = by0 + ccy * (bh + self.scheme.cut_thickness);
                    let cell_idx = self.add_cut_node(
                        d_parent + 2,
                        col_l,
                        col_l + bw,
                        cell_b,
                        cell_b + bh,
                        block.item_type_id,
                    );
                    self.cut_nodes[col_idx].children.push(cell_idx);
                }
            }
        } else {
            for ccy in 0..cy {
                let row_b = by0 + ccy * (bh + self.scheme.cut_thickness);
                let row_idx =
                    self.add_cut_node(d_parent + 1, bx0, bx0 + block.rect.w, row_b, row_b + bh, -1);
                self.cut_nodes[parent_idx].children.push(row_idx);
                for ccx in 0..cx {
                    let cell_l = bx0 + ccx * (bw + self.scheme.cut_thickness);
                    let cell_idx = self.add_cut_node(
                        d_parent + 2,
                        cell_l,
                        cell_l + bw,
                        row_b,
                        row_b + bh,
                        block.item_type_id,
                    );
                    self.cut_nodes[row_idx].children.push(cell_idx);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_block(
        &mut self,
        parent_idx: usize,
        block_id: ItemPos,
        d_parent: Depth,
        bx0: Length,
        by0: Length,
        avail_w: Length,
        avail_h: Length,
    ) {
        let block =
            self.scheme.blocks(self.scheme.instance.bin_type_id(0))[block_id as usize].clone();
        let required_vertical = self.scheme.cut_is_vertical(d_parent, self.fco);
        if avail_w > block.rect.w {
            if !required_vertical {
                let wrap_idx =
                    self.add_cut_node(d_parent + 1, bx0, bx0 + avail_w, by0, by0 + avail_h, -1);
                self.cut_nodes[parent_idx].children.push(wrap_idx);
                self.place_block(wrap_idx, block_id, d_parent + 1, bx0, by0, avail_w, avail_h);
                return;
            }
            let left_idx = self.add_cut_node(
                d_parent + 1,
                bx0,
                bx0 + block.rect.w,
                by0,
                by0 + avail_h,
                -1,
            );
            self.cut_nodes[parent_idx].children.push(left_idx);
            if avail_w > block.rect.w + self.scheme.cut_thickness {
                let waste_idx = self.add_cut_node(
                    d_parent + 1,
                    bx0 + block.rect.w,
                    bx0 + avail_w,
                    by0,
                    by0 + avail_h,
                    -1,
                );
                self.cut_nodes[parent_idx].children.push(waste_idx);
            }
            self.place_block(
                left_idx,
                block_id,
                d_parent + 1,
                bx0,
                by0,
                block.rect.w,
                avail_h,
            );
            return;
        }
        if avail_h > block.rect.h {
            if required_vertical {
                let wrap_idx =
                    self.add_cut_node(d_parent + 1, bx0, bx0 + avail_w, by0, by0 + avail_h, -1);
                self.cut_nodes[parent_idx].children.push(wrap_idx);
                self.place_block(wrap_idx, block_id, d_parent + 1, bx0, by0, avail_w, avail_h);
                return;
            }
            let bottom_idx = self.add_cut_node(
                d_parent + 1,
                bx0,
                bx0 + avail_w,
                by0,
                by0 + block.rect.h,
                -1,
            );
            self.cut_nodes[parent_idx].children.push(bottom_idx);
            if avail_h > block.rect.h + self.scheme.cut_thickness {
                let waste_idx = self.add_cut_node(
                    d_parent + 1,
                    bx0,
                    bx0 + avail_w,
                    by0 + block.rect.h,
                    by0 + avail_h,
                    -1,
                );
                self.cut_nodes[parent_idx].children.push(waste_idx);
            }
            self.place_block(
                bottom_idx,
                block_id,
                d_parent + 1,
                bx0,
                by0,
                avail_w,
                block.rect.h,
            );
            return;
        }
        if block.is_simple {
            let simple = block;
            self.place_simple_block(parent_idx, &simple, d_parent, bx0, by0);
            return;
        }
        let child_1 = self.scheme.blocks(self.scheme.instance.bin_type_id(0))
            [block.child_1_id as usize]
            .clone();
        if block.cut_is_vertical != required_vertical {
            let wrap_idx = self.add_cut_node(
                d_parent + 1,
                bx0,
                bx0 + block.rect.w,
                by0,
                by0 + block.rect.h,
                -1,
            );
            self.cut_nodes[parent_idx].children.push(wrap_idx);
            self.place_block(
                wrap_idx,
                block_id,
                d_parent + 1,
                bx0,
                by0,
                block.rect.w,
                block.rect.h,
            );
            return;
        }
        if block.cut_is_vertical {
            let cut_x = bx0 + child_1.rect.w;
            let right_x = cut_x + self.scheme.cut_thickness;
            let left_idx = self.add_cut_node(d_parent + 1, bx0, cut_x, by0, by0 + block.rect.h, -1);
            self.cut_nodes[parent_idx].children.push(left_idx);
            let right_idx = self.add_cut_node(
                d_parent + 1,
                right_x,
                bx0 + block.rect.w,
                by0,
                by0 + block.rect.h,
                -1,
            );
            self.cut_nodes[parent_idx].children.push(right_idx);
            self.place_block(
                left_idx,
                block.child_1_id,
                d_parent + 1,
                bx0,
                by0,
                child_1.rect.w,
                block.rect.h,
            );
            self.place_block(
                right_idx,
                block.child_2_id,
                d_parent + 1,
                right_x,
                by0,
                block.rect.w - child_1.rect.w - self.scheme.cut_thickness,
                block.rect.h,
            );
        } else {
            let cut_y = by0 + child_1.rect.h;
            let top_y = cut_y + self.scheme.cut_thickness;
            let bottom_idx =
                self.add_cut_node(d_parent + 1, bx0, bx0 + block.rect.w, by0, cut_y, -1);
            self.cut_nodes[parent_idx].children.push(bottom_idx);
            let top_idx = self.add_cut_node(
                d_parent + 1,
                bx0,
                bx0 + block.rect.w,
                top_y,
                by0 + block.rect.h,
                -1,
            );
            self.cut_nodes[parent_idx].children.push(top_idx);
            self.place_block(
                bottom_idx,
                block.child_1_id,
                d_parent + 1,
                bx0,
                by0,
                block.rect.w,
                child_1.rect.h,
            );
            self.place_block(
                top_idx,
                block.child_2_id,
                d_parent + 1,
                bx0,
                top_y,
                block.rect.w,
                block.rect.h - child_1.rect.h - self.scheme.cut_thickness,
            );
        }
    }

    fn dfs(
        &mut self,
        node_idx: usize,
        l: Length,
        b: Length,
        builder: &mut crate::solution::SolutionBuilder,
    ) -> crate::error::Result<()> {
        let node = self.cut_nodes[node_idx].clone();
        if node.item_type_id >= 0 {
            builder.set_last_node_item(node.item_type_id)?;
            return Ok(());
        }
        let child_depth = node.depth + 1;
        let child_is_vertical = (self.fco == CutOrientation::Vertical && child_depth % 2 == 1)
            || (self.fco == CutOrientation::Horizontal && child_depth % 2 == 0);
        let mut position = if child_is_vertical { l } else { b };
        for child_idx in node.children {
            let child = self.cut_nodes[child_idx].clone();
            let child_start = if child_is_vertical { child.l } else { child.b };
            if child_start > position {
                if child_start - self.scheme.cut_thickness <= position {
                    return Err(crate::error::Error::invalid(
                        "gap too small for a waste node",
                    ));
                }
                builder.add_node(child_depth, child_start - self.scheme.cut_thickness)?;
            }
            let cut_pos = if child_is_vertical { child.r } else { child.t };
            builder.add_node(child_depth, cut_pos)?;
            if child_is_vertical {
                self.dfs(child_idx, child_start, b, builder)?;
            } else {
                self.dfs(child_idx, l, child_start, builder)?;
            }
            position = cut_pos + self.scheme.cut_thickness;
        }
        Ok(())
    }

    fn build_solution(&mut self, bin_type_id: BinTypeId) -> Option<crate::solution::Solution<'a>> {
        let mut builder = crate::solution::SolutionBuilder::new(self.scheme.instance);
        builder.add_bin(bin_type_id, 1, self.fco).ok()?;
        let (l, b) = (self.cut_nodes[0].l, self.cut_nodes[0].b);
        self.dfs(0, l, b, &mut builder).ok()?;
        let solution = builder.build().ok()?;
        if !solution.item_copies_feasible() {
            return None;
        }
        Some(solution)
    }
}

/// Port of `tree_search_maximal_spaces` for the OpenDimensionX/Y
/// objectives: sequential feasibility around the exact maximal-spaces
/// solver, shrinking the open dimension.
pub fn tree_search_maximal_spaces_open_dimension<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchMaximalSpacesParameters,
) -> crate::error::Result<crate::output::Output<'a>> {
    use crate::types::Objective;
    if !matches!(
        instance.objective(),
        Objective::OpenDimensionX | Objective::OpenDimensionY
    ) {
        return Err(crate::error::Error::unsupported(
            "maximal spaces open dimension requires an open dimension objective",
        ));
    }
    let start = std::time::Instant::now();
    let sequential_parameters = crate::sequential_feasibility::SequentialFeasibilityParameters {
        time_limit: parameters.time_limit,
    };
    crate::sequential_feasibility::sequential_feasibility_with_solver(
        instance,
        |sub_instance| {
            let remaining = (parameters.time_limit - start.elapsed().as_secs_f64()).max(0.001);
            let sub_parameters = TreeSearchMaximalSpacesParameters {
                time_limit: remaining,
                ..parameters.clone()
            };
            let output = tree_search_maximal_spaces_exact(sub_instance, &sub_parameters)?;
            let best = output.solution_pool.best();
            if best.feasible() {
                Ok(Some(best.clone()))
            } else {
                Ok(None)
            }
        },
        &sequential_parameters,
    )
}
