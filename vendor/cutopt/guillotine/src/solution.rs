//! Solution model, certificate reading/writing and indicators.
//!
//! Port of `packingsolver/rectangleguillotine/solution.cpp` and
//! `solution_builder.cpp`.

use std::fmt::Write as _;
use std::path::Path;

use crate::csv_table::Table;
use crate::error::{Error, Result};
use crate::instance::{BinType, Instance};
use crate::leftover::leftover_value;
use crate::types::{
    schedule_consumption, strictly_greater_resource, Area, BinPos, BinTypeId, Counter, CutCost,
    CutOrientation, CutType, CuttingCost, Depth, ItemPos, ItemTypeId, LeftoverValueType, Length,
    Objective, Profit, SolutionNodeId, TrimType,
};

/// A node of the guillotine cut tree of a bin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolutionNode {
    /// Parent node id (`-1` for the root).
    pub f: SolutionNodeId,
    /// Depth: 0 = bin, 1 = 1-cut, 2 = 2-cut, ...
    pub d: Depth,
    pub l: Length,
    pub r: Length,
    pub b: Length,
    pub t: Length,
    pub children: Vec<SolutionNodeId>,
    /// Item type id for item nodes; `-1` waste, `-2` cut, `-3` residual,
    /// `-4` defect; for the root, the bin type id.
    pub item_type_id: ItemTypeId,
}

/// A bin of a solution (with its copies).
#[derive(Clone, Debug, PartialEq)]
pub struct SolutionBin {
    pub bin_type_id: BinTypeId,
    pub copies: BinPos,
    pub first_cut_orientation: CutOrientation,
    pub nodes: Vec<SolutionNode>,
    pub number_of_stages: Counter,
    pub number_of_stages_real: Counter,
    pub cut_type_is_non_exact: bool,
    pub cut_type_is_roadef2018: bool,
    pub resource_consumption: Vec<f64>,
    pub leftover_value: f64,
}

/// Value of a rectangular leftover, restricted to the part inside the trims.
fn rectangle_leftover_value(
    leftover_value_type: LeftoverValueType,
    bin_type: &BinType,
    l: Length,
    r: Length,
    b: Length,
    t: Length,
) -> f64 {
    let l = l.max(bin_type.left_trim);
    let r = r.min(bin_type.rect.w - bin_type.right_trim);
    let b = b.max(bin_type.bottom_trim);
    let t = t.min(bin_type.rect.h - bin_type.top_trim);
    if l >= r || b >= t {
        return 0.0;
    }
    leftover_value(
        leftover_value_type,
        [(r - l) as f64, (t - b) as f64],
        [0.0, 0.0],
        false,
    )
}

/// Value of a bin which is not used.
fn empty_bin_leftover_value(leftover_value_type: LeftoverValueType, bin_type: &BinType) -> f64 {
    rectangle_leftover_value(
        leftover_value_type,
        bin_type,
        0,
        bin_type.rect.w,
        0,
        bin_type.rect.h,
    )
}

fn unused_node(node: &SolutionNode) -> bool {
    node.children.is_empty() && (node.item_type_id == -1 || node.item_type_id == -3)
}

/// Value of the leftovers of a bin.
fn bin_leftover_value(
    leftover_value_type: LeftoverValueType,
    bin_type: &BinType,
    bin: &SolutionBin,
) -> f64 {
    if bin.nodes.is_empty() {
        return empty_bin_leftover_value(leftover_value_type, bin_type);
    }
    let root = &bin.nodes[0];
    if root.children.is_empty() {
        return if unused_node(root) {
            empty_bin_leftover_value(leftover_value_type, bin_type)
        } else {
            0.0
        };
    }
    let mut value = 0.0;
    let mut plate_pos = root.children.len() as i64 - 1;
    let last_plate = &bin.nodes[root.children[plate_pos as usize] as usize];
    if unused_node(last_plate) {
        value += rectangle_leftover_value(
            leftover_value_type,
            bin_type,
            last_plate.l,
            last_plate.r,
            last_plate.b,
            last_plate.t,
        );
        plate_pos -= 1;
    }
    if plate_pos >= 0 {
        let plate = &bin.nodes[root.children[plate_pos as usize] as usize];
        if plate.children.len() >= 2 {
            let sub_plate = &bin.nodes[*plate.children.last().unwrap() as usize];
            if unused_node(sub_plate) {
                value += rectangle_leftover_value(
                    leftover_value_type,
                    bin_type,
                    sub_plate.l,
                    sub_plate.r,
                    sub_plate.b,
                    sub_plate.t,
                );
            }
        }
    }
    value
}

/// A solution of a `rectangleguillotine` instance.
#[derive(Clone, Debug)]
pub struct Solution<'a> {
    instance: &'a Instance,
    bins: Vec<SolutionBin>,

    number_of_bins: BinPos,
    bin_copies: Vec<BinPos>,
    cost: Profit,
    cutting_cost: CuttingCost,

    number_of_items: ItemPos,
    item_copies: Vec<ItemPos>,
    number_of_infeasible_item_copies_min: ItemPos,
    item_area: Area,
    profit: Profit,

    number_of_stages: Counter,
    area: Area,
    full_area: Area,
    width: Length,
    height: Length,
    second_leftover_value: Area,
    leftover_value_loss: f64,
    net_cost: Profit,
    /// Number of nodes of each bin that must be written in the certificate
    /// (the synthetic trailing waste nodes are rebuilt on read).
    written_node_counts: Vec<usize>,

    number_of_stages_feasible: bool,
    minimum_waste_length_feasible: bool,
    minimum_distance_1_cuts_feasible: bool,
    maximum_distance_1_cuts_feasible: bool,
    minimum_distance_2_cuts_feasible: bool,
    maximum_distance_2_cuts_feasible: bool,
    maximum_number_1_cuts_feasible: bool,
    maximum_number_2_cuts_feasible: bool,
    stacks_feasible: bool,
    defects_feasible: bool,
    trims_feasible: bool,
    cut_through_defects_feasible: bool,
    item_copies_feasible: bool,
    resource_feasible: bool,
    feasible: bool,
}

impl<'a> Solution<'a> {
    /// Empty solution.
    pub fn new(instance: &'a Instance) -> Self {
        let mut number_of_infeasible_item_copies_min: ItemPos = 0;
        for item_type in instance.item_types() {
            if item_type.copies_min > 0 {
                number_of_infeasible_item_copies_min += 1;
            }
        }
        Solution {
            instance,
            bins: Vec::new(),
            number_of_bins: 0,
            bin_copies: vec![0; instance.number_of_bin_types() as usize],
            cost: 0.0,
            cutting_cost: 0,
            number_of_items: 0,
            item_copies: vec![0; instance.number_of_item_types() as usize],
            number_of_infeasible_item_copies_min,
            item_area: 0,
            profit: 0.0,
            number_of_stages: 0,
            area: 0,
            full_area: 0,
            width: 0,
            height: 0,
            second_leftover_value: 0,
            leftover_value_loss: 0.0,
            net_cost: 0.0,
            written_node_counts: Vec::new(),
            number_of_stages_feasible: true,
            minimum_waste_length_feasible: true,
            minimum_distance_1_cuts_feasible: true,
            maximum_distance_1_cuts_feasible: true,
            minimum_distance_2_cuts_feasible: true,
            maximum_distance_2_cuts_feasible: true,
            maximum_number_1_cuts_feasible: true,
            maximum_number_2_cuts_feasible: true,
            stacks_feasible: true,
            defects_feasible: true,
            trims_feasible: true,
            cut_through_defects_feasible: true,
            item_copies_feasible: true,
            resource_feasible: true,
            feasible: number_of_infeasible_item_copies_min == 0,
        }
    }

    pub fn instance(&self) -> &'a Instance {
        self.instance
    }

    pub fn number_of_bins(&self) -> BinPos {
        self.number_of_bins
    }

    pub fn number_of_different_bins(&self) -> BinPos {
        self.bins.len() as BinPos
    }

    pub fn bin(&self, bin_pos: BinPos) -> &SolutionBin {
        &self.bins[bin_pos as usize]
    }

    pub fn bins(&self) -> &[SolutionBin] {
        &self.bins
    }

    pub fn bin_copies(&self, bin_type_id: BinTypeId) -> BinPos {
        self.bin_copies[bin_type_id as usize]
    }

    pub fn cost(&self) -> Profit {
        self.cost
    }

    pub fn cutting_cost(&self) -> CuttingCost {
        self.cutting_cost
    }

    pub fn number_of_items(&self) -> ItemPos {
        self.number_of_items
    }

    pub fn full(&self) -> bool {
        self.number_of_items == self.instance.number_of_items()
    }

    pub fn item_area(&self) -> Area {
        self.item_area
    }

    pub fn profit(&self) -> Profit {
        self.profit
    }

    pub fn item_copies(&self, item_type_id: ItemTypeId) -> ItemPos {
        self.item_copies[item_type_id as usize]
    }

    pub fn number_of_infeasible_item_copies_min(&self) -> ItemPos {
        self.number_of_infeasible_item_copies_min
    }

    pub fn number_of_stages(&self) -> Counter {
        self.number_of_stages
    }

    pub fn width(&self) -> Length {
        self.width
    }

    pub fn height(&self) -> Length {
        self.height
    }

    pub fn area(&self) -> Area {
        self.area
    }

    pub fn full_area(&self) -> Area {
        self.full_area
    }

    pub fn waste(&self) -> Area {
        self.area - self.item_area
    }

    pub fn waste_percentage(&self) -> f64 {
        if self.area == 0 {
            0.0
        } else {
            self.waste() as f64 / self.area as f64
        }
    }

    pub fn full_waste(&self) -> Area {
        self.full_area - self.item_area
    }

    pub fn full_waste_percentage(&self) -> f64 {
        if self.full_area == 0 {
            0.0
        } else {
            self.full_waste() as f64 / self.full_area as f64
        }
    }

    pub fn second_leftover_value(&self) -> Area {
        self.second_leftover_value
    }

    /// Score of the reusable leftovers, using the optional shop-defined rules.
    ///
    /// Every unused rectangular leaf of the cut tree is evaluated on its own;
    /// a larger rectangle scores more under the same rule.  Unused bin copies
    /// are not counted (only bins actually present in the solution are), so
    /// the score cannot reward opening an extra sheet without using it.
    pub fn leftover_reuse_score(&self) -> f64 {
        let Some(rules) = self.instance.parameters().leftover_rules.as_ref() else {
            return 0.0;
        };
        let mut score = 0.0;
        for bin in &self.bins {
            let bin_type = self.instance.bin_type(bin.bin_type_id);
            for (index, node) in bin.nodes.iter().enumerate() {
                if index == 0
                    || !node.children.is_empty()
                    || (node.item_type_id != -1 && node.item_type_id != -3)
                {
                    continue;
                }
                let l = node.l.max(bin_type.left_trim);
                let r = node.r.min(bin_type.rect.w - bin_type.right_trim);
                let b = node.b.max(bin_type.bottom_trim);
                let t = node.t.min(bin_type.rect.h - bin_type.top_trim);
                if l >= r || b >= t {
                    continue;
                }
                score += bin.copies as f64 * rules.score_rectangle(r - l, t - b);
            }
        }
        score
    }

    /// Value of all the leftovers of the bins (used and unused).
    pub fn total_leftover_value(&self) -> f64 {
        let leftover_value_type = self.instance.parameters().leftover_value_type;
        let mut value = 0.0;
        for bin_type_id in 0..self.instance.number_of_bin_types() {
            let bin_type = self.instance.bin_type(bin_type_id);
            value +=
                bin_type.copies as f64 * empty_bin_leftover_value(leftover_value_type, bin_type);
        }
        value - self.leftover_value_loss
    }

    pub fn net_cost(&self) -> Profit {
        self.net_cost
    }

    pub fn feasible(&self) -> bool {
        self.feasible
    }

    pub fn number_of_stages_feasible(&self) -> bool {
        self.number_of_stages_feasible
    }

    pub fn minimum_waste_length_feasible(&self) -> bool {
        self.minimum_waste_length_feasible
    }

    pub fn minimum_distance_1_cuts_feasible(&self) -> bool {
        self.minimum_distance_1_cuts_feasible
    }

    pub fn maximum_distance_1_cuts_feasible(&self) -> bool {
        self.maximum_distance_1_cuts_feasible
    }

    pub fn minimum_distance_2_cuts_feasible(&self) -> bool {
        self.minimum_distance_2_cuts_feasible
    }

    pub fn maximum_distance_2_cuts_feasible(&self) -> bool {
        self.maximum_distance_2_cuts_feasible
    }

    pub fn maximum_number_1_cuts_feasible(&self) -> bool {
        self.maximum_number_1_cuts_feasible
    }

    pub fn maximum_number_2_cuts_feasible(&self) -> bool {
        self.maximum_number_2_cuts_feasible
    }

    pub fn stacks_feasible(&self) -> bool {
        self.stacks_feasible
    }

    pub fn defects_feasible(&self) -> bool {
        self.defects_feasible
    }

    pub fn trims_feasible(&self) -> bool {
        self.trims_feasible
    }

    pub fn cut_through_defects_feasible(&self) -> bool {
        self.cut_through_defects_feasible
    }

    pub fn item_copies_feasible(&self) -> bool {
        self.item_copies_feasible
    }

    pub fn resource_feasible(&self) -> bool {
        self.resource_feasible
    }

    /// Update the indicators after appending bin `bin_pos`.
    fn update_indicators(&mut self, bin_pos: usize) {
        let waste_before_bin = self.waste();
        let instance = self.instance;
        let bin = &mut self.bins[bin_pos];
        let bin_type = instance.bin_type(bin.bin_type_id);

        self.number_of_bins += bin.copies;
        self.bin_copies[bin.bin_type_id as usize] += bin.copies;
        self.cost += bin.copies as Profit * bin_type.cost;
        if instance.objective() == Objective::BinPackingCuttingCost {
            let bin_cutting_cost = instance
                .parameters()
                .cutting_costs
                .first()
                .copied()
                .unwrap_or_default();
            self.cutting_cost +=
                bin.copies * (bin_cutting_cost.fixed + bin_cutting_cost.variable * bin_type.area());
        }
        self.full_area += bin.copies * bin_type.area();
        self.area = self.full_area;
        self.second_leftover_value = 0;
        bin.resource_consumption = vec![0.0; bin_type.number_of_resources() as usize];

        self.width = 0;
        self.height = 0;
        let mut bincurr_number_of_1_cuts: Counter = 0;
        let bincurr_end = if bin.first_cut_orientation == CutOrientation::Vertical {
            if bin_type.right_trim_type == TrimType::Soft {
                bin_type.rect.w
            } else {
                bin_type.rect.w - bin_type.right_trim
            }
        } else if bin_type.top_trim_type == TrimType::Soft {
            bin_type.rect.h
        } else {
            bin_type.rect.h - bin_type.top_trim
        };
        let mut subplate1curr_number_of_2_cuts: Counter = 0;
        let mut subplate1curr_end: Length = -1;
        let mut item_type_copies_in_bin: Vec<ItemPos> =
            vec![0; instance.number_of_item_types() as usize];

        // Take the nodes out so that the bin can be mutated while iterating.
        let nodes = std::mem::take(&mut bin.nodes);
        for node in &nodes {
            if node.f != -1 && node.item_type_id >= 0 {
                self.number_of_items += bin.copies;
                self.item_area += bin.copies * instance.item_type(node.item_type_id).area();
                self.profit += bin.copies as Profit * instance.item_type(node.item_type_id).profit;
                self.item_copies[node.item_type_id as usize] += bin.copies;
                if self.item_copies[node.item_type_id as usize]
                    > instance.item_type(node.item_type_id).copies
                {
                    self.item_copies_feasible = false;
                }

                let item_type = instance.item_type(node.item_type_id);
                for consumption in &item_type.resources[bin.bin_type_id as usize] {
                    let resource_id = consumption.resource_id;
                    let resource = bin_type.resource(resource_id);
                    let schedule = &resource.item_consumptions[consumption.consumption_pos].1;
                    let previous_consumption = bin.resource_consumption[resource_id as usize];
                    bin.resource_consumption[resource_id as usize] += schedule_consumption(
                        schedule,
                        item_type_copies_in_bin[node.item_type_id as usize],
                    );
                    if strictly_greater_resource(
                        bin.resource_consumption[resource_id as usize],
                        resource.capacity,
                        resource.tolerance,
                    ) {
                        if resource.penalize {
                            if !strictly_greater_resource(
                                previous_consumption,
                                resource.capacity,
                                resource.tolerance,
                            ) {
                                self.profit -= resource.penalty;
                            }
                        } else {
                            self.resource_feasible = false;
                        }
                    }
                }
                item_type_copies_in_bin[node.item_type_id as usize] += 1;
            }

            // Subtract residual area, inside the trims only.
            if node.item_type_id == -3 {
                let l = node.l.max(bin_type.left_trim);
                let r = node.r.min(bin_type.rect.w - bin_type.right_trim);
                let b = node.b.max(bin_type.bottom_trim);
                let t = node.t.min(bin_type.rect.h - bin_type.top_trim);
                if l < r && b < t {
                    self.area -= (t - b) * (r - l);
                }
            }

            if node.d > 0 && node.item_type_id != -3 {
                self.width = self.width.max(node.r);
                self.height = self.height.max(node.t);
            }

            if node.d == 1 && node.item_type_id != -3 {
                self.second_leftover_value = 0;
            }
            if node.d == 2 && node.item_type_id != -1 {
                self.second_leftover_value = 0;
            }
            if node.d == 2 && node.item_type_id == -1 {
                self.second_leftover_value = (node.r - node.l) * (node.t - node.b);
            }

            // Minimum waste length.
            if node.d >= 1
                && node.item_type_id < 0
                && (node.r - node.l < instance.parameters().minimum_waste_length
                    || node.t - node.b < instance.parameters().minimum_waste_length)
            {
                self.minimum_waste_length_feasible = false;
            }

            // Minimum/maximum distance between 1-cuts.
            if node.d == 1
                && node.item_type_id == -2
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.r - node.l < instance.parameters().minimum_distance_1_cuts)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.t - node.b < instance.parameters().minimum_distance_1_cuts))
            {
                self.minimum_distance_1_cuts_feasible = false;
            }
            if instance.parameters().maximum_distance_1_cuts >= 0
                && node.d == 1
                && node.item_type_id == -2
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.r - node.l > instance.parameters().maximum_distance_1_cuts)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.t - node.b > instance.parameters().maximum_distance_1_cuts))
            {
                self.maximum_distance_1_cuts_feasible = false;
            }

            // Minimum/maximum distance between 2-cuts.
            if node.d == 2
                && node.item_type_id == -2
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.t - node.b < instance.parameters().minimum_distance_2_cuts)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.r - node.l < instance.parameters().minimum_distance_2_cuts))
            {
                self.minimum_distance_2_cuts_feasible = false;
            }
            if instance.parameters().maximum_distance_2_cuts >= 0
                && node.d == 2
                && node.item_type_id == -2
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.t - node.b > instance.parameters().maximum_distance_2_cuts)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.r - node.l > instance.parameters().maximum_distance_2_cuts))
            {
                self.maximum_distance_2_cuts_feasible = false;
            }

            // Maximum number of 1-cuts.
            if instance.parameters().maximum_number_1_cuts >= 0
                && node.d == 1
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.r != bincurr_end)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.t != bincurr_end))
            {
                bincurr_number_of_1_cuts += 1;
                if bincurr_number_of_1_cuts > instance.parameters().maximum_number_1_cuts {
                    self.maximum_number_1_cuts_feasible = false;
                }
            }

            // Maximum number of 2-cuts.
            if instance.parameters().maximum_number_2_cuts >= 0 && node.d == 1 {
                subplate1curr_end = if bin.first_cut_orientation == CutOrientation::Vertical {
                    node.t
                } else {
                    node.r
                };
                subplate1curr_number_of_2_cuts = 0;
            }
            if instance.parameters().maximum_number_2_cuts >= 0
                && node.d == 2
                && ((bin.first_cut_orientation == CutOrientation::Vertical
                    && node.t != subplate1curr_end)
                    || (bin.first_cut_orientation == CutOrientation::Horizontal
                        && node.r != subplate1curr_end))
            {
                subplate1curr_number_of_2_cuts += 1;
                if subplate1curr_number_of_2_cuts > instance.parameters().maximum_number_2_cuts {
                    self.maximum_number_2_cuts_feasible = false;
                }
            }

            // Cutting cost.
            if instance.objective() == Objective::BinPackingCuttingCost
                && node.d >= 1
                && node.d <= 4
            {
                let node_cutting_cost: CutCost = instance
                    .parameters()
                    .cutting_costs
                    .get(node.d as usize)
                    .copied()
                    .unwrap_or_default();
                let is_odd_depth = node.d % 2 == 1;
                let is_width_axis_cut = if bin.first_cut_orientation == CutOrientation::Vertical {
                    is_odd_depth
                } else {
                    !is_odd_depth
                };
                let parent = &nodes[node.f as usize];
                let is_real_cut = if is_width_axis_cut {
                    node.r != parent.r
                } else {
                    node.t != parent.t
                };
                if is_real_cut {
                    let length = if is_width_axis_cut {
                        node.t - node.b
                    } else {
                        node.r - node.l
                    };
                    self.cutting_cost += bin.copies
                        * (node_cutting_cost.fixed + node_cutting_cost.variable * length);
                }
            }

            // Stacks.
            if node.d >= 1 && node.item_type_id >= 0 {
                let item_type = instance.item_type(node.item_type_id);
                if item_type.stack_pos > 0 {
                    let item_type_id_pred =
                        instance.item(item_type.stack_id, item_type.stack_pos - 1);
                    let item_type_pred = instance.item_type(item_type_id_pred);
                    if self.item_copies[item_type_id_pred as usize] != item_type_pred.copies {
                        self.stacks_feasible = false;
                    }
                }
            }

            // Defects.
            if node.d >= 1 && node.item_type_id >= 0 {
                let k = instance.rect_intersects_defect(node.l, node.r, node.b, node.t, bin_type);
                if k != -1 {
                    self.defects_feasible = false;
                }
            }

            // Trims.
            if node.d >= 1
                && node.item_type_id >= 0
                && (node.l < bin_type.left_trim
                    || node.r > bin_type.rect.w - bin_type.right_trim
                    || node.b < bin_type.bottom_trim
                    || node.t > bin_type.rect.h - bin_type.top_trim)
            {
                self.trims_feasible = false;
            }

            // Cuts through defects.
            if !instance.parameters().cut_through_defects && node.d >= 1 {
                let kl = instance.x_intersects_defect(node.l, node.b, node.t, bin_type);
                let kr = instance.x_intersects_defect(node.r, node.b, node.t, bin_type);
                let kb = instance.y_intersects_defect(node.l, node.r, node.b, bin_type);
                let kt = instance.y_intersects_defect(node.l, node.r, node.t, bin_type);
                if kl != -1 || kr != -1 || kb != -1 || kt != -1 {
                    self.cut_through_defects_feasible = false;
                }
            }
        }
        bin.nodes = nodes;

        // Leftover values.
        let leftover_value_type = instance.parameters().leftover_value_type;
        bin.leftover_value = bin_leftover_value(leftover_value_type, bin_type, bin);
        self.leftover_value_loss += bin.copies as f64
            * (empty_bin_leftover_value(leftover_value_type, bin_type) - bin.leftover_value);
        self.net_cost += bin.copies as f64
            * (bin_type.cost - instance.leftover_refund(bin.bin_type_id, bin.leftover_value));

        // Staging analysis: maximum depth of any real cut.
        for (node_id, node) in bin.nodes.iter().enumerate() {
            if node.f != -1 {
                let parent = &bin.nodes[node.f as usize];
                if node.l == parent.l
                    && node.r == parent.r
                    && node.b == parent.b
                    && node.t == parent.t
                {
                    continue;
                }
            }
            let _ = node_id;
            bin.number_of_stages_real = bin.number_of_stages_real.max(node.d as Counter);
        }

        if bin.number_of_stages_real > 0 {
            let mut all_non_exact = true;
            let mut all_roadef2018_compatible = true;
            let mut any_roadef2018_style = false;
            let mut found = false;

            for node in &bin.nodes {
                if node.item_type_id != -2 || node.d != bin.number_of_stages_real as Depth - 1 {
                    continue;
                }
                found = true;
                let mut item_children: Counter = 0;
                let mut total_children: Counter = 0;
                for child_id in &node.children {
                    let child = &bin.nodes[*child_id as usize];
                    if child.item_type_id == -3 {
                        continue;
                    }
                    total_children += 1;
                    if child.item_type_id >= 0 {
                        item_children += 1;
                    }
                }
                if item_children == 1 && total_children <= 2 {
                    // Non-exact style.
                } else if item_children == 2 && total_children <= 3 {
                    any_roadef2018_style = true;
                    all_non_exact = false;
                } else {
                    all_non_exact = false;
                    all_roadef2018_compatible = false;
                }
            }

            if found {
                bin.cut_type_is_non_exact = all_non_exact;
                bin.cut_type_is_roadef2018 = all_roadef2018_compatible && any_roadef2018_style;
            }
        }

        let extra_cut_applies = (instance.parameters().cut_type == CutType::NonExact
            && bin.cut_type_is_non_exact)
            || (instance.parameters().cut_type == CutType::Roadef2018
                && (bin.cut_type_is_non_exact || bin.cut_type_is_roadef2018));
        bin.number_of_stages = if extra_cut_applies {
            bin.number_of_stages_real - 1
        } else {
            bin.number_of_stages_real
        };

        self.number_of_stages = self.number_of_stages.max(bin.number_of_stages);
        if self.number_of_stages > instance.parameters().number_of_stages {
            self.number_of_stages_feasible = false;
        }

        self.cutting_cost += instance.parameters().waste_cost * (self.waste() - waste_before_bin);

        self.number_of_infeasible_item_copies_min = 0;
        for item_type_id in 0..instance.number_of_item_types() {
            if self.item_copies[item_type_id as usize] < instance.item_type(item_type_id).copies_min
            {
                self.number_of_infeasible_item_copies_min += 1;
            }
        }

        self.feasible = self.number_of_stages_feasible
            && self.minimum_waste_length_feasible
            && self.minimum_distance_1_cuts_feasible
            && self.maximum_distance_1_cuts_feasible
            && self.minimum_distance_2_cuts_feasible
            && self.maximum_distance_2_cuts_feasible
            && self.maximum_number_1_cuts_feasible
            && self.maximum_number_2_cuts_feasible
            && self.stacks_feasible
            && self.defects_feasible
            && self.trims_feasible
            && self.cut_through_defects_feasible
            && self.item_copies_feasible
            && self.resource_feasible
            && self.number_of_infeasible_item_copies_min == 0;
    }

    /// Normalize the residual markers: only the last node of the whole
    /// solution is a residual (`TYPE=-3`), like upstream's `build()`.
    pub(crate) fn normalize_residual(&mut self) {
        let last_bin_index = self.bins.len().saturating_sub(1);
        let mut last_node_is_residual = false;
        if let Some(bin) = self.bins.get(last_bin_index) {
            if let Some(node) = bin.nodes.last() {
                last_node_is_residual = node.item_type_id == -3;
            }
        }
        for bin in &mut self.bins {
            for node in &mut bin.nodes {
                if node.item_type_id == -3 {
                    node.item_type_id = -1;
                }
            }
        }
        if last_node_is_residual {
            if let Some(bin) = self.bins.get_mut(last_bin_index) {
                if let Some(node) = bin.nodes.last_mut() {
                    node.item_type_id = -3;
                }
            }
        }
    }

    /// Write the solution as a certificate, in the upstream CSV format.
    pub fn write_certificate(&self) -> String {
        let mut output = String::new();
        output.push_str("PLATE_ID,COPIES,NODE_ID,X,Y,WIDTH,HEIGHT,TYPE,CUT,PARENT\n");
        let mut offset: SolutionNodeId = 0;
        for (bin_pos, solution_bin) in self.bins.iter().enumerate() {
            let bin_type = self.instance.bin_type(solution_bin.bin_type_id);
            let written = self
                .written_node_counts
                .get(bin_pos)
                .copied()
                .unwrap_or(solution_bin.nodes.len())
                .min(solution_bin.nodes.len());
            let mut node_ids = vec![None; solution_bin.nodes.len()];
            for (new_id, mapped) in node_ids.iter_mut().take(written).enumerate() {
                *mapped = Some(new_id as SolutionNodeId);
            }
            for (node_id, node) in solution_bin.nodes.iter().enumerate().take(written) {
                let node_id = node_ids[node_id].unwrap();
                write!(
                    output,
                    "{},{},{},{},{},{},{},{},{},",
                    bin_pos,
                    solution_bin.copies,
                    offset + node_id,
                    node.l,
                    node.b,
                    node.r - node.l,
                    node.t - node.b,
                    node.item_type_id,
                    node.d
                )
                .unwrap();
                if node.f != -1 {
                    let parent_id = node_ids[node.f as usize].unwrap_or(0);
                    write!(output, "{}", offset + parent_id).unwrap();
                }
                output.push('\n');
            }
            offset += written as SolutionNodeId;
            for defect in &bin_type.defects {
                writeln!(
                    output,
                    "{},{},-1,{},{},{},{},-4,-1,",
                    bin_pos,
                    solution_bin.copies,
                    defect.pos.x,
                    defect.pos.y,
                    defect.rect.w,
                    defect.rect.h
                )
                .unwrap();
            }
        }
        output
    }

    /// Write the certificate to a file.
    /// Write the certificate (upstream name).
    pub fn write(&self, path: impl AsRef<std::path::Path>) -> crate::Result<()> {
        self.write_certificate_file(path)
    }

    pub fn write_certificate_file(&self, path: impl AsRef<Path>) -> Result<()> {
        std::fs::write(path.as_ref(), self.write_certificate())
            .map_err(|error| Error::io(path.as_ref().to_path_buf(), error))
    }

    /// Append a bin of another solution of the same instance.
    pub fn append_bin(&mut self, other: &Solution<'a>, bin_pos: BinPos, copies: BinPos) {
        let mut bin = other.bins[bin_pos as usize].clone();
        bin.copies = copies;
        let written = other
            .written_node_counts
            .get(bin_pos as usize)
            .copied()
            .unwrap_or(bin.nodes.len());
        self.bins.push(bin);
        self.written_node_counts.push(written);
        let bin_pos = self.bins.len() - 1;
        self.update_indicators(bin_pos);
    }

    /// Append a bin of another solution of the same instance, remapping the
    /// bin type and the item types.
    ///
    /// Port of `Solution::append_bin(solution, bin_pos, copies, bin_type_ids,
    /// item_type_ids)` (`packingsolver/src/rectangleguillotine/solution.cpp`).
    /// An empty `bin_type_ids` or `item_type_ids` leaves the corresponding ids
    /// unchanged; the root node takes the id and the dimensions of the new bin
    /// type, and the residual node of the current last bin becomes ordinary
    /// waste (it was only marked as the residual because that bin was the last
    /// one of its solution).
    ///
    /// Upstream tests the defect sentinel on `node.t == -4` (the defect nodes
    /// are written with `TYPE=-4` in the certificate and `t = b + height`), and
    /// the Rust port keeps that condition as is for fidelity.
    ///
    /// Unlike upstream, which indexes the mapping vectors unchecked, invalid
    /// mappings are reported as [`Error`]s.
    pub fn append_bin_with_type_ids(
        &mut self,
        other: &Solution<'a>,
        bin_pos: BinPos,
        copies: BinPos,
        bin_type_ids: &[BinTypeId],
        item_type_ids: &[ItemTypeId],
    ) -> Result<()> {
        if bin_pos < 0 || bin_pos >= other.bins.len() as BinPos {
            return Err(Error::invalid(format!(
                "invalid 'bin_pos'; bin_pos: {}; number of different bins: {}.",
                bin_pos,
                other.bins.len()
            )));
        }

        // Upstream: the residual of the current last bin becomes ordinary
        // waste as soon as another bin is appended after it.
        if let Some(last_bin) = self.bins.last_mut() {
            if let Some(node) = last_bin.nodes.last_mut() {
                if node.item_type_id == -3 {
                    node.item_type_id = -1;
                    self.area -= (node.t - node.b) * (node.r - node.l);
                }
            }
        }

        let bin_old = &other.bins[bin_pos as usize];
        let bin_type_id = if bin_type_ids.is_empty() {
            bin_old.bin_type_id
        } else {
            *bin_type_ids
                .get(bin_old.bin_type_id as usize)
                .ok_or_else(|| {
                    Error::invalid(format!(
                        "missing bin type mapping for bin type {}.",
                        bin_old.bin_type_id
                    ))
                })?
        };
        if bin_type_id < 0 || bin_type_id >= self.instance.number_of_bin_types() {
            return Err(Error::invalid(format!(
                "invalid mapped 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id,
                self.instance.number_of_bin_types()
            )));
        }
        let new_bin_type = self.instance.bin_type(bin_type_id);
        let new_width = new_bin_type.rect.w;
        let new_height = new_bin_type.rect.h;

        // Upstream builds a fresh bin (the computed attributes are recomputed
        // by `update_indicators`).
        let mut bin = SolutionBin {
            bin_type_id,
            copies,
            first_cut_orientation: bin_old.first_cut_orientation,
            nodes: Vec::new(),
            number_of_stages: 0,
            number_of_stages_real: 0,
            cut_type_is_non_exact: false,
            cut_type_is_roadef2018: false,
            resource_consumption: Vec::new(),
            leftover_value: 0.0,
        };
        for node in &bin_old.nodes {
            let mut node = node.clone();
            if node.t == -4 {
                // Defect node (see the doc comment): left untouched.
            } else if node.f == -1 {
                node.item_type_id = bin_type_id;
                node.r = new_width;
                node.t = new_height;
            } else if node.item_type_id >= 0 {
                node.item_type_id = if item_type_ids.is_empty() {
                    node.item_type_id
                } else {
                    *item_type_ids
                        .get(node.item_type_id as usize)
                        .ok_or_else(|| {
                            Error::invalid(format!(
                                "missing item type mapping for item type {}.",
                                node.item_type_id
                            ))
                        })?
                };
                if node.item_type_id < 0
                    || node.item_type_id >= self.instance.number_of_item_types()
                {
                    return Err(Error::invalid(format!(
                        "invalid mapped 'item_type_id'; item_type_id: {}; number of item types: \
                         {}.",
                        node.item_type_id,
                        self.instance.number_of_item_types()
                    )));
                }
            }
            bin.nodes.push(node);
        }

        let written = other
            .written_node_counts
            .get(bin_pos as usize)
            .copied()
            .unwrap_or(bin.nodes.len());
        self.bins.push(bin);
        self.written_node_counts.push(written);
        let index = self.bins.len() - 1;
        self.update_indicators(index);
        Ok(())
    }
}

/// Builder of a [`Solution`], including the certificate reader.
pub struct SolutionBuilder<'a> {
    solution: Solution<'a>,
}

impl<'a> SolutionBuilder<'a> {
    pub fn new(instance: &'a Instance) -> Self {
        SolutionBuilder {
            solution: Solution::new(instance),
        }
    }

    pub fn instance(&self) -> &'a Instance {
        self.solution.instance
    }

    /// Add a bin with its root (and trim waste) nodes.
    pub fn add_bin(
        &mut self,
        bin_type_id: BinTypeId,
        copies: BinPos,
        first_cut_orientation: CutOrientation,
    ) -> Result<()> {
        let instance = self.solution.instance;
        if bin_type_id < 0 || bin_type_id >= instance.number_of_bin_types() {
            return Err(Error::invalid(format!(
                "invalid 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id,
                instance.number_of_bin_types()
            )));
        }

        let bin_type = instance.bin_type(bin_type_id);
        let mut bin = SolutionBin {
            bin_type_id,
            copies,
            first_cut_orientation,
            nodes: Vec::new(),
            number_of_stages: 0,
            number_of_stages_real: 0,
            cut_type_is_non_exact: false,
            cut_type_is_roadef2018: false,
            resource_consumption: Vec::new(),
            leftover_value: 0.0,
        };

        let root = SolutionNode {
            f: -1,
            d: 0,
            l: 0,
            r: bin_type.rect.w,
            b: 0,
            t: bin_type.rect.h,
            children: Vec::new(),
            item_type_id: bin_type_id,
        };
        bin.nodes.push(root);

        let left_trim = bin_type.left_trim_type == TrimType::Hard && bin_type.left_trim > 0;
        let right_trim = bin_type.right_trim_type == TrimType::Hard && bin_type.right_trim > 0;
        let bottom_trim = bin_type.bottom_trim_type == TrimType::Hard && bin_type.bottom_trim > 0;
        let top_trim = bin_type.top_trim_type == TrimType::Hard && bin_type.top_trim > 0;

        if left_trim || right_trim || bottom_trim || top_trim {
            let push_waste =
                |nodes: &mut Vec<SolutionNode>, l: Length, r: Length, b: Length, t: Length| {
                    let node = SolutionNode {
                        f: 0,
                        d: -1,
                        l,
                        r,
                        b,
                        t,
                        children: Vec::new(),
                        item_type_id: -1,
                    };
                    let id = nodes.len() as SolutionNodeId;
                    nodes.push(node);
                    nodes[0].children.push(id);
                };

            if left_trim && bottom_trim {
                push_waste(
                    &mut bin.nodes,
                    0,
                    bin_type.left_trim,
                    0,
                    bin_type.bottom_trim,
                );
            }
            if left_trim && top_trim {
                push_waste(
                    &mut bin.nodes,
                    0,
                    bin_type.left_trim,
                    bin_type.rect.h - bin_type.top_trim,
                    bin_type.rect.h,
                );
            }
            if right_trim && bottom_trim {
                push_waste(
                    &mut bin.nodes,
                    bin_type.rect.w - bin_type.right_trim,
                    bin_type.rect.w,
                    0,
                    bin_type.bottom_trim,
                );
            }
            if right_trim && bin_type.top_trim != 0 {
                push_waste(
                    &mut bin.nodes,
                    bin_type.rect.w - bin_type.right_trim,
                    bin_type.rect.w,
                    bin_type.rect.h - bin_type.top_trim,
                    bin_type.rect.h,
                );
            }
            if left_trim {
                push_waste(
                    &mut bin.nodes,
                    0,
                    bin_type.left_trim,
                    if !bottom_trim {
                        0
                    } else {
                        bin_type.bottom_trim
                    },
                    if !top_trim {
                        bin_type.rect.h
                    } else {
                        bin_type.rect.h - bin_type.top_trim
                    },
                );
            }
            if bottom_trim {
                push_waste(
                    &mut bin.nodes,
                    if !left_trim { 0 } else { bin_type.left_trim },
                    if !right_trim {
                        bin_type.rect.w
                    } else {
                        bin_type.rect.w - bin_type.right_trim
                    },
                    0,
                    bin_type.bottom_trim,
                );
            }
            if right_trim {
                push_waste(
                    &mut bin.nodes,
                    bin_type.rect.w - bin_type.right_trim,
                    bin_type.rect.w,
                    if !bottom_trim {
                        0
                    } else {
                        bin_type.bottom_trim
                    },
                    if !top_trim {
                        bin_type.rect.h
                    } else {
                        bin_type.rect.h - bin_type.top_trim
                    },
                );
            }
            if top_trim {
                push_waste(
                    &mut bin.nodes,
                    if !left_trim { 0 } else { bin_type.left_trim },
                    if !right_trim {
                        bin_type.rect.w
                    } else {
                        bin_type.rect.w - bin_type.right_trim
                    },
                    bin_type.rect.h - bin_type.top_trim,
                    bin_type.rect.h,
                );
            }

            // Node covering the trimmed area.
            let node = SolutionNode {
                f: 0,
                d: 0,
                l: if !left_trim { 0 } else { bin_type.left_trim },
                r: if !right_trim {
                    bin_type.rect.w
                } else {
                    bin_type.rect.w - bin_type.right_trim
                },
                b: if !bottom_trim {
                    0
                } else {
                    bin_type.bottom_trim
                },
                t: if !top_trim {
                    bin_type.rect.h
                } else {
                    bin_type.rect.h - bin_type.top_trim
                },
                children: Vec::new(),
                item_type_id: -1,
            };
            let id = bin.nodes.len() as SolutionNodeId;
            bin.nodes.push(node);
            bin.nodes[0].children.push(id);
        }

        self.solution.bins.push(bin);
        Ok(())
    }

    /// Add a cut node at `depth` ending at `cut_position`.
    pub fn add_node(&mut self, depth: Depth, cut_position: Length) -> Result<()> {
        let instance = self.solution.instance;
        let cut_thickness = instance.parameters().cut_thickness;
        if self.solution.bins.is_empty() {
            return Err(Error::invalid(
                "at least one bin must have been added to the solution.",
            ));
        }
        if depth < 1 {
            return Err(Error::invalid(format!("wrong 'depth'; depth: {}.", depth)));
        }

        let bin = self.solution.bins.last_mut().unwrap();
        let mut parent_id = bin.nodes.len() as SolutionNodeId - 1;
        if depth > bin.nodes[parent_id as usize].d + 1 {
            return Err(Error::invalid(format!(
                "wrong depth; depth: {}; parent.depth: {}.",
                depth, bin.nodes[parent_id as usize].d
            )));
        }

        while bin.nodes[parent_id as usize].d != depth - 1 {
            let parent = &bin.nodes[parent_id as usize];
            let parent_children_last = parent.children.last().copied();
            if let Some(brother_id) = parent_children_last {
                let brother = &bin.nodes[brother_id as usize];
                let parent_r = parent.r;
                let parent_t = parent.t;
                let parent_b = parent.b;
                let parent_l = parent.l;
                let parent_d = parent.d;
                let brother_r = brother.r;
                let brother_t = brother.t;
                let new_child = if parent_r > brother_r + cut_thickness {
                    Some(SolutionNode {
                        f: parent_id,
                        d: parent_d + 1,
                        l: brother_r + cut_thickness,
                        r: parent_r,
                        b: parent_b,
                        t: parent_t,
                        children: Vec::new(),
                        item_type_id: -1,
                    })
                } else if parent_t > brother_t + cut_thickness {
                    Some(SolutionNode {
                        f: parent_id,
                        d: parent_d + 1,
                        l: parent_l,
                        r: parent_r,
                        b: brother_t + cut_thickness,
                        t: parent_t,
                        children: Vec::new(),
                        item_type_id: -1,
                    })
                } else {
                    None
                };
                if let Some(child) = new_child {
                    let child_id = bin.nodes.len() as SolutionNodeId;
                    bin.nodes.push(child);
                    bin.nodes[parent_id as usize].children.push(child_id);
                }
            }
            parent_id = bin.nodes[parent_id as usize].f;
            if parent_id < 0 {
                break;
            }
        }

        if parent_id >= 0 && depth == 1 {
            let index = parent_id as usize;
            let parent = &bin.nodes[index];
            let first_cut_orientation = bin.first_cut_orientation;
            let vertical = (first_cut_orientation == CutOrientation::Vertical && depth % 2 == 1)
                || (first_cut_orientation == CutOrientation::Horizontal && depth % 2 == 0);
            let beyond = if vertical {
                cut_position > parent.r
            } else {
                cut_position > parent.t
            };
            if parent.f != -1 && beyond {
                let root = &bin.nodes[parent.f as usize];
                let gap = match root.children.last() {
                    Some(last) => {
                        let last = &bin.nodes[*last as usize];
                        if vertical {
                            cut_position > last.r + cut_thickness
                        } else {
                            cut_position > last.t + cut_thickness
                        }
                    }
                    None => true,
                };
                if gap {
                    parent_id = parent.f;
                }
            }
        }

        let parent_id = parent_id as usize;
        let parent_f = bin.nodes[parent_id].f;
        let parent_item_type_id = bin.nodes[parent_id].item_type_id;
        if parent_f != -1 && parent_item_type_id >= 0 {
            return Err(Error::invalid("cannot add a child to a node with an item."));
        }
        if parent_f != -1 {
            bin.nodes[parent_id].item_type_id = -2;
        }

        let parent = &bin.nodes[parent_id];
        let child_d = parent.d + 1;
        let first_cut_orientation = bin.first_cut_orientation;
        let last_child = parent.children.last().copied();
        let (child_l, child_r, child_b, child_t) =
            if (first_cut_orientation == CutOrientation::Vertical && depth % 2 == 1)
                || (first_cut_orientation == CutOrientation::Horizontal && depth % 2 == 0)
            {
                let l = match last_child {
                    Some(id) => bin.nodes[id as usize].r + cut_thickness,
                    None => parent.l,
                };
                let r = cut_position;
                if r <= l {
                    return Err(Error::invalid(format!(
                        "'cut_position' is too small; depth: {}; cut_position: {}; child.l: {}; \
                     child.r: {}.",
                        depth, cut_position, l, r
                    )));
                }
                if r > parent.r {
                    return Err(Error::invalid(format!(
                        "'cut_position' is too large; depth: {}; cut_position: {}; parent.r: {}; \
                     child.r: {}.",
                        depth, cut_position, parent.r, r
                    )));
                }
                (l, r, parent.b, parent.t)
            } else {
                let b = match last_child {
                    Some(id) => bin.nodes[id as usize].t + cut_thickness,
                    None => parent.b,
                };
                let t = cut_position;
                if t <= b {
                    return Err(Error::invalid(format!(
                        "'cut_position' is too small; depth: {}; cut_position: {}; child.b: {}; \
                     child.t: {}.",
                        depth, cut_position, b, t
                    )));
                }
                if t > parent.t {
                    return Err(Error::invalid(format!(
                        "'cut_position' is too large; depth: {}; cut_position: {}; parent.t: {}; \
                     child.t: {}.",
                        depth, cut_position, parent.t, t
                    )));
                }
                (parent.l, parent.r, b, t)
            };

        let child = SolutionNode {
            f: parent_id as SolutionNodeId,
            d: child_d,
            l: child_l,
            r: child_r,
            b: child_b,
            t: child_t,
            children: Vec::new(),
            item_type_id: -1,
        };
        let child_id = bin.nodes.len() as SolutionNodeId;
        bin.nodes.push(child);
        bin.nodes[parent_id].children.push(child_id);
        Ok(())
    }

    /// Set the item type of the last added node.
    pub fn set_last_node_item(&mut self, item_type_id: ItemTypeId) -> Result<()> {
        let instance = self.solution.instance;
        if self.solution.bins.is_empty() {
            return Err(Error::invalid(
                "at least one bin must have been added to the solution.",
            ));
        }
        if item_type_id < 0 || item_type_id >= instance.number_of_item_types() {
            return Err(Error::invalid(format!(
                "wrong 'item_type_id' value; item_type_id: {}; number of item types: {}.",
                item_type_id,
                instance.number_of_item_types()
            )));
        }
        let item_type = instance.item_type(item_type_id);
        let bin = self.solution.bins.last_mut().unwrap();
        let node = bin.nodes.last_mut().unwrap();
        let ok = (node.r - node.l == item_type.rect.w && node.t - node.b == item_type.rect.h)
            || (node.r - node.l == item_type.rect.h && node.t - node.b == item_type.rect.w);
        if !ok {
            return Err(Error::invalid(format!(
                "wrong item dimensions; item_type_id: {}; item: {}x{}; node: {}x{}.",
                item_type_id,
                item_type.rect.w,
                item_type.rect.h,
                node.r - node.l,
                node.t - node.b
            )));
        }
        node.item_type_id = item_type_id;
        Ok(())
    }

    /// Read a certificate from a file.
    pub fn read_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|error| Error::io(path.as_ref().to_path_buf(), error))?;
        self.read(&content)
    }

    /// Read a certificate from a string.
    pub fn read(&mut self, content: &str) -> Result<()> {
        let table = Table::parse(content, "certificate");
        if table.header.is_empty() {
            return Err(Error::invalid("empty certificate."));
        }

        let mut bins_nodes: Vec<Vec<SolutionNode>> = Vec::new();
        let mut bin_copies: Vec<BinPos> = Vec::new();
        let mut offset: SolutionNodeId = 0;

        for row in &table.rows {
            let mut node = SolutionNode {
                f: -1,
                d: 0,
                l: 0,
                r: 0,
                b: 0,
                t: 0,
                children: Vec::new(),
                item_type_id: -1,
            };
            let mut width: Length = -1;
            let mut height: Length = -1;
            let mut bin_pos: BinPos = -1;
            let mut copies: BinPos = 1;
            for (index, label) in table.header.iter().enumerate() {
                let value = row.get(index).map(|value| value.as_str()).unwrap_or("");
                match label.as_str() {
                    "NODE_ID" => {}
                    "PLATE_ID" => bin_pos = parse_value(value)?,
                    "COPIES" => copies = parse_value(value)?,
                    "X" => node.l = parse_value(value)?,
                    "Y" => node.b = parse_value(value)?,
                    "WIDTH" => width = parse_value(value)?,
                    "HEIGHT" => height = parse_value(value)?,
                    "TYPE" => node.item_type_id = parse_value(value)?,
                    "CUT" => node.d = parse_value(value)?,
                    "PARENT" => {
                        node.f = if value.is_empty() {
                            -1
                        } else {
                            parse_value::<i64>(value)? - offset
                        }
                    }
                    _ => {}
                }
            }
            node.r = node.l + width;
            node.t = node.b + height;

            if node.item_type_id == -4 {
                continue;
            }

            if bins_nodes.len() <= bin_pos as usize {
                if let Some(last) = bins_nodes.last() {
                    offset += last.len() as SolutionNodeId;
                }
                bins_nodes.push(Vec::new());
                bin_copies.push(copies);
            }
            bins_nodes[bin_pos as usize].push(node);
        }

        for (bin_pos, nodes) in bins_nodes.iter().enumerate() {
            let mut bin_type_id: BinTypeId = -1;
            let mut first_cut_orientation = CutOrientation::Any;
            for node in nodes {
                if node.f == -1 && bin_type_id < 0 {
                    bin_type_id = node.item_type_id;
                }
                if node.d >= 1 {
                    let parent = &nodes[node.f as usize];
                    let same_x = node.l == parent.l && node.r == parent.r;
                    let same_y = node.b == parent.b && node.t == parent.t;
                    if same_x && same_y {
                        continue;
                    }
                    let vertical = same_y;
                    if !same_x && !same_y {
                        return Err(Error::invalid(
                            "a cut node differs from its parent on both axes.",
                        ));
                    }
                    first_cut_orientation = if vertical == (node.d % 2 == 1) {
                        CutOrientation::Vertical
                    } else {
                        CutOrientation::Horizontal
                    };
                    break;
                }
            }
            if bin_type_id < 0 {
                bin_type_id = self.solution.instance.bin_type_id(bin_pos as BinPos);
            }
            self.add_bin(bin_type_id, bin_copies[bin_pos], first_cut_orientation)?;

            for node in nodes {
                if node.d <= 0 {
                    continue;
                }
                let cut_position = if (first_cut_orientation == CutOrientation::Vertical
                    && node.d % 2 == 1)
                    || (first_cut_orientation == CutOrientation::Horizontal && node.d % 2 == 0)
                {
                    node.r
                } else {
                    node.t
                };
                self.add_node(node.d, cut_position)?;
                if node.item_type_id >= 0 {
                    self.set_last_node_item(node.item_type_id)?;
                }
            }
        }

        Ok(())
    }

    /// Finish the bins, set the residual and compute the indicators.
    pub fn build(mut self) -> Result<Solution<'a>> {
        let cut_thickness = self.solution.instance.parameters().cut_thickness;
        for bin_pos in 0..self.solution.bins.len() {
            let mut parent_id = self.solution.bins[bin_pos].nodes.len() as SolutionNodeId - 1;
            while parent_id != -1 {
                let parent_idx = parent_id as usize;
                let last_child = self.solution.bins[bin_pos].nodes[parent_idx]
                    .children
                    .last()
                    .copied();
                if let Some(brother_id) = last_child {
                    let parent = &self.solution.bins[bin_pos].nodes[parent_idx];
                    let brother = &self.solution.bins[bin_pos].nodes[brother_id as usize];
                    let (parent_l, parent_r, parent_b, parent_t, parent_d) =
                        (parent.l, parent.r, parent.b, parent.t, parent.d);
                    let (brother_r, brother_t) = (brother.r, brother.t);
                    let child = if parent_r > brother_r + cut_thickness {
                        Some(SolutionNode {
                            f: parent_id,
                            d: parent_d + 1,
                            l: brother_r + cut_thickness,
                            r: parent_r,
                            b: parent_b,
                            t: parent_t,
                            children: Vec::new(),
                            item_type_id: -1,
                        })
                    } else if parent_t > brother_t + cut_thickness {
                        Some(SolutionNode {
                            f: parent_id,
                            d: parent_d + 1,
                            l: parent_l,
                            r: parent_r,
                            b: brother_t + cut_thickness,
                            t: parent_t,
                            children: Vec::new(),
                            item_type_id: -1,
                        })
                    } else {
                        None
                    };
                    if let Some(child) = child {
                        let child_id = self.solution.bins[bin_pos].nodes.len() as SolutionNodeId;
                        self.solution.bins[bin_pos].nodes.push(child);
                        self.solution.bins[bin_pos].nodes[parent_idx]
                            .children
                            .push(child_id);
                    }
                }
                parent_id = self.solution.bins[bin_pos].nodes[parent_idx].f;
            }
        }

        if let Some(bin) = self.solution.bins.last_mut() {
            if let Some(node) = bin.nodes.last_mut() {
                if node.item_type_id == -1 && node.d == 1 {
                    node.item_type_id = -3;
                }
            }
        }

        // Upstream writes every node, including the synthetic trailing waste
        // nodes created above.
        self.solution.written_node_counts = self
            .solution
            .bins
            .iter()
            .map(|bin| bin.nodes.len())
            .collect();
        for bin_pos in 0..self.solution.bins.len() {
            self.solution.update_indicators(bin_pos);
        }

        Ok(self.solution)
    }
}

fn parse_value<T: std::str::FromStr>(value: &str) -> Result<T> {
    value
        .parse::<T>()
        .map_err(|_| Error::invalid(format!("invalid certificate value \"{}\".", value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::InstanceBuilder;

    /// Instance with two bin types and two item types, all 10x10 or 20x20, so
    /// that the root node dimensions change when the bin type is remapped.
    fn instance_with_two_bin_and_item_types() -> Instance {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_bin_type(20, 20).unwrap();
        builder.add_item_type(10, 10, false).unwrap();
        builder.add_item_type(10, 10, false).unwrap();
        builder.build().unwrap()
    }

    /// Solution with one 10x10 bin containing one 10x10 item.
    fn solution_with_one_item<'a>(
        instance: &'a Instance,
        item_type_id: ItemTypeId,
    ) -> Solution<'a> {
        let mut builder = SolutionBuilder::new(instance);
        builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
        builder.add_node(1, 10).unwrap();
        builder.set_last_node_item(item_type_id).unwrap();
        builder.build().unwrap()
    }

    #[test]
    fn append_bin_with_type_ids_remaps_bin_and_item_types() {
        let instance = instance_with_two_bin_and_item_types();
        let source = solution_with_one_item(&instance, 0);

        let mut target = Solution::new(&instance);
        target
            .append_bin_with_type_ids(&source, 0, 1, &[1], &[1])
            .unwrap();

        assert_eq!(target.number_of_bins(), 1);
        assert_eq!(target.bin_copies(0), 0);
        assert_eq!(target.bin_copies(1), 1);
        assert_eq!(target.number_of_items(), 1);
        assert_eq!(target.item_copies(0), 0);
        assert_eq!(target.item_copies(1), 1);

        let bin = target.bin(0);
        assert_eq!(bin.bin_type_id, 1);
        // The root node takes the id and the dimensions of the new bin type.
        let root = &bin.nodes[0];
        assert_eq!(root.item_type_id, 1);
        assert_eq!((root.l, root.r, root.b, root.t), (0, 20, 0, 20));
        // The item node is remapped.
        let item_node = bin
            .nodes
            .iter()
            .find(|node| node.f != -1 && node.item_type_id >= 0)
            .unwrap();
        assert_eq!(item_node.item_type_id, 1);
        // The indicators are recomputed with the new bin type and item type.
        assert_eq!(target.cost(), 400.0);
        assert_eq!(target.profit(), 100.0);
        assert_eq!(target.full_area(), 400);
        assert_eq!(target.written_node_counts, vec![source.bin(0).nodes.len()]);
    }

    #[test]
    fn append_bin_with_type_ids_empty_mappings_keep_the_ids() {
        let instance = instance_with_two_bin_and_item_types();
        let source = solution_with_one_item(&instance, 0);
        let mut target = Solution::new(&instance);
        target
            .append_bin_with_type_ids(&source, 0, 1, &[], &[])
            .unwrap();
        assert_eq!(target.bin(0).bin_type_id, 0);
        assert_eq!(target.bin(0).nodes[0].item_type_id, 0);
        assert_eq!(
            (target.bin(0).nodes[0].r, target.bin(0).nodes[0].t),
            (10, 10)
        );
        // The bin type id and the item type ids of the source are unchanged.
        assert_eq!(source.bin(0).bin_type_id, 0);
        assert_eq!(source.bin(0).nodes[1].item_type_id, 0);
    }

    #[test]
    fn append_bin_with_type_ids_reverts_the_previous_residual() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(20, 20).unwrap();
        builder.add_item_type(10, 20, false).unwrap();
        let instance = builder.build().unwrap();

        let mut builder = SolutionBuilder::new(&instance);
        builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
        builder.add_node(1, 10).unwrap();
        builder.set_last_node_item(0).unwrap();
        let source = builder.build().unwrap();
        // `build` marks the trailing waste node of the last bin as residual.
        assert_eq!(source.bin(0).nodes.last().unwrap().item_type_id, -3);

        let mut target = Solution::new(&instance);
        target
            .append_bin_with_type_ids(&source, 0, 1, &[], &[])
            .unwrap();
        assert_eq!(target.bin(0).nodes.last().unwrap().item_type_id, -3);

        // Appending another bin first reverts the residual of the previous
        // last bin to ordinary waste.
        target
            .append_bin_with_type_ids(&source, 0, 1, &[], &[])
            .unwrap();
        assert_eq!(target.bin(0).nodes.last().unwrap().item_type_id, -1);
        assert_eq!(target.bin(1).nodes.last().unwrap().item_type_id, -3);
        assert_eq!(target.number_of_bins(), 2);
        assert_eq!(target.number_of_items(), 2);
    }

    #[test]
    fn append_bin_with_type_ids_transfers_a_sub_instance_solution() {
        // Original instance: one 20x20 bin type and one 10x10 item type.
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(20, 20).unwrap();
        builder.add_item_type(10, 10, false).unwrap();
        let instance = builder.build().unwrap();

        // Sub-instance of the original one, with the same ids.
        let mut sub_builder = InstanceBuilder::new();
        sub_builder.set_objective(Objective::BinPacking);
        let sub_bin_type_id = sub_builder.add_bin_type_from(instance.bin_type(0)).unwrap();
        let sub_item_type_id = sub_builder
            .add_item_type_from(&instance, 0, &[sub_bin_type_id])
            .unwrap();
        sub_builder
            .set_item_type_copies(sub_item_type_id, 1)
            .unwrap();
        let sub_instance = sub_builder.build().unwrap();

        // Solution of the sub-instance: one item at the bottom-left corner.
        let mut sub_solution_builder = SolutionBuilder::new(&sub_instance);
        sub_solution_builder
            .add_bin(0, 1, CutOrientation::Vertical)
            .unwrap();
        sub_solution_builder.add_node(1, 10).unwrap();
        sub_solution_builder.add_node(2, 10).unwrap();
        sub_solution_builder.set_last_node_item(0).unwrap();
        let sub_solution = sub_solution_builder.build().unwrap();

        // Transfer it to a solution of the original instance: the ids happen
        // to match, so the empty mappings keep them.
        let mut solution = Solution::new(&instance);
        solution
            .append_bin_with_type_ids(&sub_solution, 0, 1, &[], &[])
            .unwrap();
        assert_eq!(solution.bin(0).bin_type_id, 0);
        assert_eq!(solution.bin(0).nodes[0].item_type_id, 0);
        assert_eq!(solution.number_of_bins(), 1);
        assert_eq!(solution.number_of_items(), 1);
        assert_eq!(solution.item_copies(0), 1);
        assert_eq!(solution.item_area(), 100);
    }

    #[test]
    fn append_bin_with_type_ids_rejects_invalid_mappings() {
        let instance = instance_with_two_bin_and_item_types();
        let source = solution_with_one_item(&instance, 1);

        // No mapping for the source item type 1.
        let mut target = Solution::new(&instance);
        assert!(target
            .append_bin_with_type_ids(&source, 0, 1, &[], &[0])
            .is_err());
        assert_eq!(target.number_of_bins(), 0);

        // Item type mapped to an id which does not exist.
        let mut target = Solution::new(&instance);
        assert!(target
            .append_bin_with_type_ids(&source, 0, 1, &[], &[0, 5])
            .is_err());
        assert_eq!(target.number_of_bins(), 0);

        // Missing bin type mapping (the mapping is too short for bin type 1).
        let mut source_bin_type_1 = SolutionBuilder::new(&instance);
        source_bin_type_1
            .add_bin(1, 1, CutOrientation::Vertical)
            .unwrap();
        source_bin_type_1.add_node(1, 10).unwrap();
        source_bin_type_1.add_node(2, 10).unwrap();
        source_bin_type_1.set_last_node_item(0).unwrap();
        let source_bin_type_1 = source_bin_type_1.build().unwrap();
        let mut target = Solution::new(&instance);
        assert!(target
            .append_bin_with_type_ids(&source_bin_type_1, 0, 1, &[0], &[])
            .is_err());

        // Invalid bin position.
        let mut target = Solution::new(&instance);
        assert!(target
            .append_bin_with_type_ids(&source, 1, 1, &[], &[])
            .is_err());
    }
}
