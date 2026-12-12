//! Branching scheme of `rectangleguillotine/tree_search`.
//!
//! Port in progress: the data structures and the constructor are ported;
//! the insertion generation and the beam search driver are being added
//! incrementally.

#![allow(dead_code)]

use crate::error::Result;
use crate::instance::Instance;
use crate::instance_flipper::InstanceFlipper;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    Area, BinPos, BinTypeId, Counter, CutCost, CutOrientation, CuttingCost, Depth, ItemPos,
    ItemTypeId, Length, Objective, OptimizationMode, Profit, StackId,
};

/// Guide id (upstream exposes several but the Rust port doesn't use them
/// yet).
pub type GuideId = i32;

/// Insertion of a third-level sub-plate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insertion {
    pub item_type_id_1: ItemTypeId,
    pub item_type_id_2: ItemTypeId,
    pub df: Depth,
    pub x1: Length,
    pub y2: Length,
    pub x3: Length,
    pub x1_max: Length,
    pub y2_max: Length,
    pub z1: Counter,
    pub z2: Counter,
}

/// Front (open sub-plates) of a node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Front {
    pub i: BinPos,
    pub o: CutOrientation,
    pub x1_prev: Length,
    pub x3_curr: Length,
    pub x1_curr: Length,
    pub y2_prev: Length,
    pub y2_curr: Length,
}

/// Items inserted above a defect in the current 2-level sub-plate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Jrx {
    pub item_type_id: ItemTypeId,
    pub rotate: bool,
    pub x: Length,
}

/// Node of the branching scheme.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: i64,
    /// Hidden nodes are intermediate defect nodes: kept in the arena for the
    /// parent chain, but never inserted in a queue or in the solution pool.
    pub hidden: bool,
    pub parent: Option<usize>,
    pub item_type_id_1: ItemTypeId,
    pub item_type_id_2: ItemTypeId,
    pub df: Depth,
    pub x1_curr: Length,
    pub x1_prev: Length,
    pub y2_curr: Length,
    pub y2_prev: Length,
    pub x3_curr: Length,
    pub x1_max: Length,
    pub y2_max: Length,
    pub z1: Counter,
    pub z2: Counter,
    pub pos_stack: Vec<ItemPos>,
    pub pos_stack_hash: u64,
    pub number_of_bins: BinPos,
    pub first_stage_orientation: CutOrientation,
    pub number_of_items: ItemPos,
    pub item_area: Area,
    pub current_area: Area,
    pub waste: Area,
    pub profit: Profit,
    pub bincurr_number_of_1_cuts: Counter,
    pub subplate1curr_number_of_2_cuts: Counter,
    pub cutting_cost: CuttingCost,
    pub number_of_cuts: [Counter; 5],
    pub length_of_cuts: [Length; 5],
    pub number_of_potential_cuts: [Counter; 5],
    pub length_of_potential_cuts: [Length; 5],
    pub subplate2curr_number_of_3_cuts: Counter,
    pub subplate2curr_items_above_defect: Vec<Jrx>,
    pub last_bin_item_number_of_copies: Vec<ItemPos>,
    pub last_bin_resource_consumption: Vec<f64>,
}

/// Parameters of the branching scheme.
#[derive(Clone, Copy, Debug)]
pub struct Parameters {
    pub guide_id: GuideId,
    pub first_stage_orientation: CutOrientation,
    /// Never rotate non-oriented item types (used as a second search).
    pub forbid_rotation: bool,
}

impl Default for Parameters {
    fn default() -> Self {
        Parameters {
            guide_id: 0,
            first_stage_orientation: CutOrientation::Any,
            forbid_rotation: false,
        }
    }
}

/// Open cuts of the current sub-plates.
#[derive(Clone, Copy, Debug, Default)]
struct OpenCuts {
    number: [Counter; 4],
    length: [Length; 4],
    last: [bool; 4],
}

/// Branching scheme of the tree search.
pub struct BranchingScheme<'a> {
    instance: &'a Instance,
    instance_flipper: InstanceFlipper<'a>,
    parameters: Parameters,

    pos_stack_hash_keys: Vec<Vec<u64>>,
    bin_type_ids: Vec<BinTypeId>,
    copy_dependent_resource_consumptions: Vec<Vec<bool>>,
    previous_bins_area: Vec<Area>,

    first_stage_orientation: CutOrientation,
    minimum_distance_1_cuts: Length,
    minimum_distance_2_cuts: Length,
    maximum_distance_1_cuts: Length,
    maximum_distance_2_cuts: Length,
    maximum_number_2_cuts: Counter,
    cutting_costs: [CutCost; 5],
    no_oriented_items: bool,
    stack_pred: Vec<StackId>,
    node_id: std::cell::Cell<i64>,
    expand_defects: std::cell::Cell<bool>,
    json_setup: std::cell::RefCell<Option<JsonSetup>>,
    json_counter: std::cell::Cell<Counter>,
    json_cuts_ids: std::cell::RefCell<std::collections::HashMap<(Length, Length), Counter>>,
}

struct JsonSetup {
    bins: Vec<Counter>,
    items: Vec<[Counter; 2]>,
}

impl<'a> BranchingScheme<'a> {
    pub fn new(instance: &'a Instance, parameters: Parameters) -> Result<Self> {
        let instance_flipper = InstanceFlipper::new(instance)?;
        let copy_dependent_resource_consumptions = copy_dependent_resource_consumptions(instance);

        // Deterministic pseudo-random keys for the stack positions.
        let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_key = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let mut pos_stack_hash_keys = Vec::with_capacity(instance.number_of_stacks() as usize);
        for stack_id in 0..instance.number_of_stacks() {
            let size = instance.stack_size(stack_id).max(0) as usize + 1;
            let mut keys = vec![0u64; size];
            for key in keys.iter_mut().take(size).skip(1) {
                *key = next_key();
            }
            pos_stack_hash_keys.push(keys);
        }

        // Bin order.
        let mut bin_type_id_order: Vec<BinTypeId> = (0..instance.number_of_bin_types()).collect();
        if instance.objective() == Objective::Knapsack {
            bin_type_id_order.sort_by_key(|bin_type_id| instance.bin_type(*bin_type_id).space());
        }
        let mut bin_type_ids = Vec::new();
        let mut previous_bins_area = Vec::new();
        let mut previous_bin_area: Area = 0;
        for bin_type_id in bin_type_id_order {
            let bin_type = instance.bin_type(bin_type_id);
            for _ in 0..bin_type.copies {
                bin_type_ids.push(bin_type_id);
                previous_bins_area.push(previous_bin_area);
                previous_bin_area += bin_type.area();
            }
        }

        // First-stage orientation.
        let requested_orientation =
            if instance.parameters().first_stage_orientation != CutOrientation::Any {
                instance.parameters().first_stage_orientation
            } else {
                parameters.first_stage_orientation
            };
        let first_stage_orientation = if instance.parameters().number_of_stages >= 3 {
            requested_orientation
        } else if instance.parameters().number_of_stages == 2 {
            match requested_orientation {
                CutOrientation::Horizontal => CutOrientation::Vertical,
                CutOrientation::Vertical => CutOrientation::Horizontal,
                CutOrientation::Any => CutOrientation::Any,
            }
        } else {
            requested_orientation
        };

        // Effective distances and maximum numbers of cuts.
        let two_stages = instance.parameters().number_of_stages == 2;
        let (
            minimum_distance_1_cuts,
            minimum_distance_2_cuts,
            maximum_distance_1_cuts,
            maximum_distance_2_cuts,
            maximum_number_2_cuts,
        ) = if two_stages {
            (
                0,
                instance.parameters().minimum_distance_1_cuts,
                -1,
                instance.parameters().maximum_distance_1_cuts,
                instance.parameters().maximum_number_1_cuts,
            )
        } else {
            (
                instance.parameters().minimum_distance_1_cuts,
                instance.parameters().minimum_distance_2_cuts,
                instance.parameters().maximum_distance_1_cuts,
                instance.parameters().maximum_distance_2_cuts,
                instance.parameters().maximum_number_2_cuts,
            )
        };

        // Cutting costs.
        let mut cutting_costs = [CutCost::default(); 5];
        if instance.objective() == Objective::BinPackingCuttingCost {
            let costs = &instance.parameters().cutting_costs;
            let cost = |stage_id: usize| costs.get(stage_id).copied().unwrap_or_default();
            cutting_costs[0] = cost(0);
            if two_stages {
                cutting_costs[1] = CutCost::default();
                cutting_costs[2] = cost(1);
                cutting_costs[3] = cost(2);
                cutting_costs[4] = cost(3);
            } else {
                for (stage_id, cost_slot) in cutting_costs.iter_mut().enumerate().take(5).skip(1) {
                    *cost_slot = cost(stage_id);
                }
            }
        }

        // Oriented items.
        let no_oriented_items = (0..instance.number_of_item_types())
            .all(|item_type_id| !instance.item_type(item_type_id).oriented);

        // Predecessor of identical stacks.
        let mut stack_pred = vec![-1; instance.number_of_stacks() as usize];
        for stack_id in 0..instance.number_of_stacks() {
            for previous in (0..stack_id).rev() {
                if stacks_equal(instance, stack_id, previous) {
                    stack_pred[stack_id as usize] = previous;
                    break;
                }
            }
        }

        let number_of_bins = bin_type_ids.len();
        let _ = number_of_bins;

        Ok(BranchingScheme {
            instance,
            instance_flipper,
            json_setup: std::cell::RefCell::new(None),
            json_counter: std::cell::Cell::new(0),
            json_cuts_ids: std::cell::RefCell::new(std::collections::HashMap::new()),
            parameters,
            pos_stack_hash_keys,
            bin_type_ids,
            copy_dependent_resource_consumptions,
            previous_bins_area,
            first_stage_orientation,
            minimum_distance_1_cuts,
            minimum_distance_2_cuts,
            maximum_distance_1_cuts,
            maximum_distance_2_cuts,
            maximum_number_2_cuts,
            cutting_costs,
            no_oriented_items,
            stack_pred,
            node_id: std::cell::Cell::new(0),
            expand_defects: std::cell::Cell::new(true),
        })
    }

    pub fn instance(&self) -> &'a Instance {
        self.instance
    }

    pub fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// Root node of the search.
    pub fn root(&self) -> Node {
        let id = self.node_id.get() + 1;
        self.node_id.set(id);
        Node {
            id,
            pos_stack: vec![0; self.instance.number_of_stacks().max(0) as usize],
            ..Node::default()
        }
    }

    /// Generate the children of a node.
    #[allow(clippy::if_same_then_else, clippy::needless_late_init)]
    /// Port of the upstream `children()`: child generation followed by the
    /// final dominance trimming.
    pub fn children(&self, parent: &Node) -> Vec<Node> {
        // Upstream `children()` replaces each defect node by its children
        // during generation (see `update()`). The beam driver performs that
        // replacement itself on `children_raw`, so this public wrapper does
        // it here to expose the exact list upstream returns.
        let mut children = self.children_raw(parent);
        let mut position = 0;
        while position < children.len() {
            if children[position].item_type_id_1 == -1 && children[position].item_type_id_2 == -1 {
                let defect_children = self.children(&children[position].clone());
                children.splice(position..=position, defect_children);
            } else {
                position += 1;
            }
        }
        for child in &mut children {
            if child.parent != Some((parent.id - 1).max(0) as usize) {
                child.parent = Some((parent.id - 1).max(0) as usize);
            }
        }
        self.trim_children(parent, &mut children);
        children
    }

    #[allow(clippy::needless_late_init)]
    pub fn children_raw(&self, parent: &Node) -> Vec<Node> {
        let mut children: Vec<Node> = Vec::new();
        let mut df_max: Depth = 2;
        if parent.parent.is_none() {
            df_max = -1;
        }
        let mut df = df_max;
        loop {
            let i = self.last_bin(parent, df);
            if i >= self.instance.number_of_bins() {
                break;
            }
            let o = self.last_bin_orientation(parent, df);
            if self.first_stage_orientation != CutOrientation::Any
                && o != self.first_stage_orientation
            {
                df -= 1;
                continue;
            }
            if parent.parent.is_some()
                && parent.item_type_id_1 == -1
                && parent.item_type_id_2 == -1
                && df < 0
            {
                break;
            }

            let instance = self.instance_for(self.first_stage_orientation);

            let mut stop = false;
            for child in &children {
                // Upstream `cs` never contains defect nodes: in the deferred
                // expansion mode they are still in this list, and must not
                // trigger the simple dominance rule.
                if child.item_type_id_1 == -1 && child.item_type_id_2 == -1 {
                    continue;
                }
                if (df == 1 && child.x1_curr == parent.x1_curr && child.y2_curr == parent.y2_curr)
                    || (df == 0 && child.x1_curr == parent.x1_curr)
                    || df < 0
                {
                    stop = true;
                    break;
                }
            }
            if stop {
                break;
            }

            let x = self.x3_prev(parent, df);
            let y = self.y2_prev(parent, df);

            for stack_id in 0..instance.number_of_stacks() {
                if parent.pos_stack[stack_id as usize] == instance.stack_size(stack_id) {
                    continue;
                }
                let stack_pred = self.stack_pred[stack_id as usize];
                if stack_pred != -1
                    && parent.pos_stack[stack_pred as usize] <= parent.pos_stack[stack_id as usize]
                {
                    continue;
                }
                let item_type_id = instance.item(stack_id, parent.pos_stack[stack_id as usize]);
                let item_type = instance.item_type(item_type_id);
                if !item_type.oriented && !self.parameters.forbid_rotation {
                    let b = item_type.rect.w > item_type.rect.h;
                    self.insertion_1_item(&mut children, parent, item_type_id, !b, df);
                    self.insertion_1_item(&mut children, parent, item_type_id, b, df);
                } else {
                    self.insertion_1_item(&mut children, parent, item_type_id, false, df);
                }

                if instance.parameters().cut_type == crate::types::CutType::Roadef2018 {
                    let wj = item_type.rect.w;
                    let wjr = item_type.rect.h;
                    for stack_id_2 in stack_id..instance.number_of_stacks() {
                        let item_type_id_2: ItemTypeId;
                        if stack_id_2 == stack_id {
                            if parent.pos_stack[stack_id_2 as usize] + 1
                                == instance.stack_size(stack_id_2)
                            {
                                continue;
                            }
                            let stack_pred_2 = self.stack_pred[stack_id_2 as usize];
                            if stack_pred_2 != -1
                                && parent.pos_stack[stack_pred_2 as usize]
                                    <= parent.pos_stack[stack_id_2 as usize]
                            {
                                continue;
                            }
                            item_type_id_2 = instance
                                .item(stack_id_2, parent.pos_stack[stack_id_2 as usize] + 1);
                        } else {
                            if parent.pos_stack[stack_id_2 as usize]
                                == instance.stack_size(stack_id_2)
                            {
                                continue;
                            }
                            let stack_pred_2 = self.stack_pred[stack_id_2 as usize];
                            if (stack_pred_2 == stack_id
                                && parent.pos_stack[stack_pred_2 as usize]
                                    < parent.pos_stack[stack_id_2 as usize])
                                || (stack_pred_2 != -1
                                    && stack_pred_2 != stack_id
                                    && parent.pos_stack[stack_pred_2 as usize]
                                        <= parent.pos_stack[stack_id_2 as usize])
                            {
                                continue;
                            }
                            item_type_id_2 =
                                instance.item(stack_id_2, parent.pos_stack[stack_id_2 as usize]);
                        }
                        let item_type_2 = instance.item_type(item_type_id_2);
                        let wj2 = item_type_2.rect.w;
                        let wj2r = item_type_2.rect.h;
                        if wj == wj2 {
                            self.insertion_2_items(
                                &mut children,
                                parent,
                                item_type_id,
                                false,
                                item_type_id_2,
                                false,
                                df,
                            );
                        }
                        if !item_type_2.oriented && !self.parameters.forbid_rotation && wj == wj2r {
                            self.insertion_2_items(
                                &mut children,
                                parent,
                                item_type_id,
                                false,
                                item_type_id_2,
                                true,
                                df,
                            );
                        }
                        if !item_type.oriented && !self.parameters.forbid_rotation {
                            if wjr == wj2 {
                                self.insertion_2_items(
                                    &mut children,
                                    parent,
                                    item_type_id,
                                    true,
                                    item_type_id_2,
                                    false,
                                    df,
                                );
                            }
                            if !item_type_2.oriented && wjr == wj2r {
                                self.insertion_2_items(
                                    &mut children,
                                    parent,
                                    item_type_id,
                                    true,
                                    item_type_id_2,
                                    true,
                                    df,
                                );
                            }
                        }
                    }
                }
            }

            let mut insert_defect = true;
            if parent.parent.is_some() && parent.item_type_id_1 == -1 && parent.item_type_id_2 == -1
            {
                if df == 2 {
                    insert_defect = false;
                }
                if parent.df >= df {
                    insert_defect = false;
                }
            }
            if insert_defect {
                let bin_type_id = self.bin_type_ids[i as usize];
                let bin_type = instance.bin_type(bin_type_id);
                for defect_id in 0..bin_type.defects.len() as crate::types::DefectId {
                    let defect = &bin_type.defects[defect_id as usize];
                    if defect.right() >= x && defect.top() >= y {
                        if !instance.parameters().cut_through_defects {
                            self.insertion_defect(&mut children, parent, defect_id, 0, df);
                        } else {
                            self.insertion_defect(&mut children, parent, defect_id, 1, df);
                            self.insertion_defect(&mut children, parent, defect_id, 2, df);
                        }
                    }
                }
            }

            df -= 1;
        }

        children
    }

    fn instance_for(&self, cut_orientation: CutOrientation) -> &Instance {
        if cut_orientation == CutOrientation::Vertical {
            self.instance
        } else {
            self.instance_flipper.flipped_instance()
        }
    }

    fn instance_for_df(&self, df: Depth) -> &Instance {
        if df.abs() % 2 == 0 {
            self.instance_flipper.flipped_instance()
        } else {
            self.instance
        }
    }

    /// Port of `BranchingScheme::full()`.
    pub fn full(&self, node: &Node) -> bool {
        node.number_of_items == self.instance.number_of_items()
    }

    fn width(&self, node: &Node) -> Length {
        if self.instance.parameters().number_of_stages == 3 {
            node.x1_curr
        } else {
            node.y2_curr
        }
    }

    fn height(&self, node: &Node) -> Length {
        if self.instance.parameters().number_of_stages == 3 {
            node.x1_curr
        } else {
            node.y2_curr
        }
    }

    fn second_leftover_value(&self, node: &Node) -> Area {
        let instance = self.instance_for(node.first_stage_orientation);
        let i = (node.number_of_bins - 1).max(0) as usize;
        let bin_type_id = self.bin_type_ids[i];
        let bin_type = instance.bin_type(bin_type_id);
        if self.instance.parameters().number_of_stages >= 3 {
            (node.x1_curr - node.x1_prev) * (bin_type.rect.h - bin_type.top_trim - node.y2_curr)
        } else {
            (node.y2_curr - node.y2_prev) * (bin_type.rect.w - bin_type.right_trim - node.x3_curr)
        }
    }

    fn ubkp(&self, node: &Node) -> Profit {
        let remaining_item_area = self.instance.item_area() - node.item_area;
        let remaining_packable_area = self.instance.bin_area() - node.current_area;
        if remaining_packable_area >= remaining_item_area {
            self.instance.item_profit()
        } else {
            let item_type_id = self.instance.largest_efficiency_item_type_id();
            let item_type = self.instance.item_type(item_type_id);
            let efficiency = item_type.profit / item_type.rect.area() as f64;
            node.profit + remaining_packable_area as f64 * efficiency
        }
    }

    /// Port of `BranchingScheme::comparable()`.
    pub fn comparable(&self, node: &Node) -> bool {
        !self.last_insertion_defect(node)
    }

    /// Port of `BranchingScheme::last_insertion_defect()`.
    pub fn is_defect_insertion(&self, node: &Node) -> bool {
        self.last_insertion_defect(node)
    }

    fn last_insertion_defect(&self, node: &Node) -> bool {
        node.number_of_bins > 0 && node.item_type_id_1 == -1 && node.item_type_id_2 == -1
    }

    fn last_bin(&self, node: &Node, df: Depth) -> BinPos {
        if df >= 0 {
            node.number_of_bins - 1
        } else {
            node.number_of_bins + ((-df - 1) as BinPos) / 2
        }
    }

    fn last_bin_orientation(&self, node: &Node, df: Depth) -> CutOrientation {
        if df >= 0 {
            node.first_stage_orientation
        } else if df.abs() % 2 == 0 {
            CutOrientation::Horizontal
        } else {
            CutOrientation::Vertical
        }
    }

    fn x1_prev(&self, node: &Node, df: Depth) -> Length {
        match df {
            0 => node.x1_curr + self.instance.parameters().cut_thickness,
            1 | 2 => node.x1_prev,
            _ => {
                let instance = self.instance_for_df(df);
                let bin_pos = node.number_of_bins + ((-df - 1) as BinPos) / 2;
                let bin_type_id = self.bin_type_ids[bin_pos as usize];
                instance.x_start(instance.bin_type(bin_type_id))
            }
        }
    }

    fn x3_prev(&self, node: &Node, df: Depth) -> Length {
        match df {
            0 => node.x1_curr + self.instance.parameters().cut_thickness,
            2 => node.x3_curr + self.instance.parameters().cut_thickness,
            1 => node.x1_prev,
            _ => {
                let instance = self.instance_for_df(df);
                let bin_pos = node.number_of_bins + ((-df - 1) as BinPos) / 2;
                let bin_type_id = self.bin_type_ids[bin_pos as usize];
                instance.x_start(instance.bin_type(bin_type_id))
            }
        }
    }

    fn y2_prev(&self, node: &Node, df: Depth) -> Length {
        match df {
            0 => {
                let instance = self.instance_for(node.first_stage_orientation);
                let bin_type_id = self.bin_type_ids[(node.number_of_bins - 1).max(0) as usize];
                instance.y_start(instance.bin_type(bin_type_id))
            }
            1 => node.y2_curr + self.instance.parameters().cut_thickness,
            2 => node.y2_prev,
            _ => {
                let instance = self.instance_for_df(df);
                let bin_pos = node.number_of_bins + ((-df - 1) as BinPos) / 2;
                let bin_type_id = self.bin_type_ids[bin_pos as usize];
                instance.y_start(instance.bin_type(bin_type_id))
            }
        }
    }

    fn front(&self, node: &Node) -> Front {
        Front {
            i: node.number_of_bins - 1,
            o: node.first_stage_orientation,
            x1_prev: node.x1_prev,
            x3_curr: node.x3_curr,
            x1_curr: node.x1_curr,
            y2_prev: node.y2_prev,
            y2_curr: node.y2_curr,
        }
    }

    fn front_insertion(&self, node: &Node, insertion: &Insertion) -> Front {
        let i = self.last_bin(node, insertion.df);
        let o = self.last_bin_orientation(node, insertion.df);
        match insertion.df {
            0 => Front {
                i,
                o,
                x1_prev: node.x1_curr,
                x3_curr: insertion.x3,
                x1_curr: insertion.x1,
                y2_prev: 0,
                y2_curr: insertion.y2,
            },
            1 => Front {
                i,
                o,
                x1_prev: node.x1_prev,
                x3_curr: insertion.x3,
                x1_curr: insertion.x1,
                y2_prev: node.y2_curr,
                y2_curr: insertion.y2,
            },
            2 => Front {
                i,
                o,
                x1_prev: node.x1_prev,
                x3_curr: insertion.x3,
                x1_curr: insertion.x1,
                y2_prev: node.y2_prev,
                y2_curr: insertion.y2,
            },
            _ => Front {
                i,
                o,
                x1_prev: 0,
                x3_curr: insertion.x3,
                x1_curr: insertion.x1,
                y2_prev: 0,
                y2_curr: insertion.y2,
            },
        }
    }

    fn waste(&self, node: &Node, insertion: &Insertion) -> Area {
        let i = self.last_bin(node, insertion.df);
        let o = self.last_bin_orientation(node, insertion.df);
        let instance = self.instance_for(o);
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let h = bin_type.rect.h;
        let front = self.front_insertion(node, insertion);
        let mut number_of_items = node.number_of_items;
        let mut item_area = node.item_area;
        if insertion.item_type_id_1 != -1 {
            number_of_items += 1;
            item_area += instance.item_type(insertion.item_type_id_1).area();
        }
        if insertion.item_type_id_2 != -1 {
            number_of_items += 1;
            item_area += instance.item_type(insertion.item_type_id_2).area();
        }
        let current_area = if number_of_items == instance.number_of_items() {
            self.previous_bins_area[i as usize] + front.x1_curr * h
        } else {
            self.previous_bins_area[i as usize]
                + front.x1_prev * h
                + (front.x1_curr - front.x1_prev) * front.y2_prev
                + (front.x3_curr - front.x1_prev) * (front.y2_curr - front.y2_prev)
        };
        current_area - item_area
    }

    fn x1_max(&self, node: &Node, df: Depth) -> Length {
        let (instance, bin_type_id) = match df {
            0 => {
                let instance = self.instance_for(node.first_stage_orientation);
                let bin_type_id = self.bin_type_ids[(node.number_of_bins - 1).max(0) as usize];
                (instance, bin_type_id)
            }
            1 => {
                let instance = self.instance_for(node.first_stage_orientation);
                let bin_type_id = self.bin_type_ids[(node.number_of_bins - 1).max(0) as usize];
                (instance, bin_type_id)
            }
            2 => return node.x1_max,
            _ => {
                let instance = self.instance_for_df(df);
                let bin_pos = node.number_of_bins + ((-df - 1) as BinPos) / 2;
                (instance, self.bin_type_ids[bin_pos as usize])
            }
        };
        let bin_type = instance.bin_type(bin_type_id);
        let mut x = if bin_type.right_trim_type == crate::types::TrimType::Hard {
            bin_type.rect.w - bin_type.right_trim
        } else {
            bin_type.rect.w
        };
        if df == 1 {
            x = node.x1_max;
            if !instance.parameters().cut_through_defects {
                for defect in &bin_type.defects {
                    if defect.bottom() < node.y2_curr + instance.parameters().cut_thickness
                        && defect.top() > node.y2_curr
                        && defect.left() > node.x1_prev
                        && x > defect.left() - instance.parameters().cut_thickness
                    {
                        x = defect.left() - instance.parameters().cut_thickness;
                    }
                }
            }
            return x;
        }
        if self.maximum_distance_1_cuts != -1
            && x > self.x1_prev(node, df) + self.maximum_distance_1_cuts
        {
            x = self.x1_prev(node, df) + self.maximum_distance_1_cuts;
        }
        x
    }

    fn y2_max(&self, node: &Node, df: Depth, x3: Length) -> Length {
        let o = self.last_bin_orientation(node, df);
        let i = self.last_bin(node, df);
        let instance = self.instance_for(o);
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let mut y = if df == 2 {
            node.y2_max
        } else if bin_type.top_trim_type == crate::types::TrimType::Hard {
            bin_type.rect.h - bin_type.top_trim
        } else {
            bin_type.rect.h
        };
        if !instance.parameters().cut_through_defects {
            for defect in &bin_type.defects {
                if defect.left() < x3 + instance.parameters().cut_thickness
                    && defect.right() > x3
                    && defect.bottom() >= self.y2_prev(node, df)
                    && y > defect.bottom() - instance.parameters().cut_thickness
                {
                    y = defect.bottom() - instance.parameters().cut_thickness;
                }
            }
        }
        if self.maximum_distance_2_cuts != -1
            && y > self.y2_prev(node, df) + self.maximum_distance_2_cuts
        {
            y = self.y2_prev(node, df) + self.maximum_distance_2_cuts;
        }
        y
    }

    fn dominates_front(&self, f1: &Front, f2: &Front) -> bool {
        if f1.i < f2.i {
            return true;
        }
        if f1.i == f2.i && f1.o == f2.o {
            let instance = self.instance_for(f1.o);
            if f1.x1_curr <= f2.x1_prev {
                return true;
            }
            if f1.x1_prev <= f2.x1_prev && f1.x1_curr <= f2.x1_curr && f1.y2_curr <= f2.y2_prev {
                return true;
            }
            let bin_type_id = self.bin_type_ids[f1.i as usize];
            let bin_type = instance.bin_type(bin_type_id);
            let h = bin_type.rect.h;
            if f1.y2_curr != h
                && f1.x1_prev <= f2.x1_prev
                && f1.x3_curr <= f2.x3_curr
                && f1.x1_curr <= f2.x1_curr
                && f1.y2_prev <= f2.y2_prev
                && f1.y2_curr <= f2.y2_curr
            {
                return true;
            }
            if f2.y2_curr == h
                && f1.x1_prev >= f2.x1_prev
                && f1.x3_curr <= f2.x3_curr
                && f1.x1_curr <= f2.x1_curr
                && f1.y2_prev <= f2.y2_prev
                && f1.y2_curr <= f2.y2_curr
            {
                return true;
            }
            if f1.y2_curr != h
                && f2.y2_curr == h
                && f1.x3_curr <= f2.x3_curr
                && f1.x1_curr <= f2.x1_curr
                && f1.y2_prev <= f2.y2_prev
                && f1.y2_curr <= f2.y2_curr
            {
                return true;
            }
        }
        false
    }

    fn increment_pos_stack(&self, node: &mut Node, stack_id: StackId) {
        let position = &mut node.pos_stack[stack_id as usize];
        let keys = &self.pos_stack_hash_keys[stack_id as usize];
        node.pos_stack_hash ^= keys[*position as usize] ^ keys[*position as usize + 1];
        *position += 1;
    }

    fn open_cuts(&self, node: &Node) -> OpenCuts {
        let instance = self.instance_for(node.first_stage_orientation);
        let bin_type =
            instance.bin_type(self.bin_type_ids[(node.number_of_bins - 1).max(0) as usize]);
        let borders = bin_borders(bin_type);
        let two_stages = instance.parameters().number_of_stages == 2;
        OpenCuts {
            number: [
                0,
                node.bincurr_number_of_1_cuts,
                node.subplate1curr_number_of_2_cuts,
                node.subplate2curr_number_of_3_cuts,
            ],
            length: [
                0,
                borders.h_1_cut,
                if two_stages && bin_type.left_trim_type == crate::types::TrimType::Soft {
                    node.x1_curr
                } else {
                    node.x1_curr - node.x1_prev
                },
                node.y2_curr - node.y2_prev,
            ],
            last: [
                false,
                node.x1_curr != borders.x_end,
                node.y2_curr != borders.y_end,
                node.x3_curr != node.x1_curr,
            ],
        }
    }

    /// Build the child node of `parent` for an insertion.
    pub fn child_tmp(&self, parent: &Node, insertion: &Insertion) -> Node {
        let mut node = Node::default();
        let id = self.node_id.get() + 1;
        self.node_id.set(id);
        node.id = id;
        node.parent = Some((parent.id - 1).max(0) as usize);
        node.item_type_id_1 = insertion.item_type_id_1;
        node.item_type_id_2 = insertion.item_type_id_2;
        node.df = insertion.df;
        node.x1_curr = insertion.x1;
        node.y2_curr = insertion.y2;
        node.x3_curr = insertion.x3;
        node.x1_max = insertion.x1_max;
        node.y2_max = insertion.y2_max;
        node.z1 = insertion.z1;
        node.z2 = insertion.z2;

        if insertion.df < 0 {
            node.first_stage_orientation = if insertion.df.abs() % 2 == 0 {
                CutOrientation::Horizontal
            } else {
                CutOrientation::Vertical
            };
            node.number_of_bins = parent.number_of_bins + ((-insertion.df - 1) as BinPos) / 2 + 1;
        } else {
            node.number_of_bins = parent.number_of_bins;
            node.first_stage_orientation = parent.first_stage_orientation;
        }
        let instance = self.instance_for(node.first_stage_orientation);

        let bin_pos = (node.number_of_bins - 1).max(0) as usize;
        let bin_type_id = self.bin_type_ids[bin_pos];
        let bin_type = instance.bin_type(bin_type_id);
        let h = bin_type.rect.h - bin_type.top_trim - bin_type.bottom_trim;
        let w = bin_type.rect.w - bin_type.right_trim - bin_type.left_trim;
        let borders = bin_borders(bin_type);
        let x_end = borders.x_end;
        let y_end = borders.y_end;
        let cut_thickness = instance.parameters().cut_thickness;

        match insertion.df {
            0 => {
                node.x1_prev = parent.x1_curr + cut_thickness;
                node.y2_prev = instance.y_start(bin_type);
            }
            1 => {
                node.x1_prev = parent.x1_prev;
                node.y2_prev = parent.y2_curr + cut_thickness;
            }
            2 => {
                node.x1_prev = parent.x1_prev;
                node.y2_prev = parent.y2_prev;
            }
            _ => {
                node.x1_prev = instance.x_start(bin_type);
                node.y2_prev = instance.y_start(bin_type);
            }
        }

        let w_j = node.x3_curr - self.x3_prev(parent, node.df);
        let rotate_j1 = if node.item_type_id_1 == -1 {
            false
        } else {
            instance.item_type(node.item_type_id_1).rect.h == w_j
        };
        let rotate_j2 = if node.item_type_id_2 == -1 {
            false
        } else {
            instance.item_type(node.item_type_id_2).rect.h == w_j
        };
        let h_j1 = if node.item_type_id_1 == -1 {
            -1
        } else {
            instance.item_type(node.item_type_id_1).height(rotate_j1)
        };

        if node.df == 2 {
            node.subplate2curr_items_above_defect = parent.subplate2curr_items_above_defect.clone();
        }
        if node.item_type_id_1 == -1 && node.item_type_id_2 != -1 {
            node.subplate2curr_items_above_defect.push(Jrx {
                item_type_id: insertion.item_type_id_2,
                rotate: rotate_j2,
                x: self.x3_prev(parent, node.df),
            });
        }

        node.pos_stack = parent.pos_stack.clone();
        node.pos_stack_hash = parent.pos_stack_hash;
        node.number_of_items = parent.number_of_items;
        node.item_area = parent.item_area;
        node.profit = parent.profit;
        for item_type_id in [insertion.item_type_id_1, insertion.item_type_id_2] {
            if item_type_id != -1 {
                let item_type = instance.item_type(item_type_id);
                self.increment_pos_stack(&mut node, item_type.stack_id);
                node.number_of_items += 1;
                node.item_area += item_type.area();
                node.profit += item_type.profit;
            }
        }

        if bin_type.number_of_resources() > 0 {
            if insertion.df < 0 {
                node.last_bin_item_number_of_copies =
                    vec![0; instance.number_of_item_types() as usize];
                node.last_bin_resource_consumption =
                    vec![0.0; bin_type.number_of_resources() as usize];
            } else {
                node.last_bin_item_number_of_copies = parent.last_bin_item_number_of_copies.clone();
                node.last_bin_resource_consumption = parent.last_bin_resource_consumption.clone();
            }
            for item_type_id in [insertion.item_type_id_1, insertion.item_type_id_2] {
                if item_type_id == -1 {
                    continue;
                }
                let item_type = instance.item_type(item_type_id);
                let item_copy = node.last_bin_item_number_of_copies[item_type_id as usize];
                for consumption in &item_type.resources[bin_type_id as usize] {
                    let resource = bin_type.resource(consumption.resource_id);
                    let schedule = &resource.item_consumptions[consumption.consumption_pos].1;
                    let previous =
                        node.last_bin_resource_consumption[consumption.resource_id as usize];
                    node.last_bin_resource_consumption[consumption.resource_id as usize] +=
                        crate::types::schedule_consumption(schedule, item_copy);
                    if resource.penalize
                        && crate::types::strictly_greater_resource(
                            node.last_bin_resource_consumption[consumption.resource_id as usize],
                            resource.capacity,
                            resource.tolerance,
                        )
                        && !crate::types::strictly_greater_resource(
                            previous,
                            resource.capacity,
                            resource.tolerance,
                        )
                    {
                        node.profit -= resource.penalty;
                    }
                }
                node.last_bin_item_number_of_copies[item_type_id as usize] += 1;
            }
        }

        let two_stages = instance.parameters().number_of_stages == 2;
        if node.df < 0 {
            node.bincurr_number_of_1_cuts =
                (!two_stages && bin_type.has_soft_left_trim()) as Counter;
            if node.x1_curr != x_end {
                node.bincurr_number_of_1_cuts += 1;
            }
        } else if node.df == 0 {
            node.bincurr_number_of_1_cuts = if node.x1_curr == x_end {
                parent.bincurr_number_of_1_cuts
            } else {
                parent.bincurr_number_of_1_cuts + 1
            };
        } else if node.x1_curr == x_end {
            node.bincurr_number_of_1_cuts = if parent.x1_curr == x_end {
                parent.bincurr_number_of_1_cuts
            } else {
                parent.bincurr_number_of_1_cuts - 1
            };
        } else {
            node.bincurr_number_of_1_cuts = parent.bincurr_number_of_1_cuts;
        }

        if node.df < 1 {
            node.subplate1curr_number_of_2_cuts = bin_type.has_soft_bottom_trim() as Counter;
            if node.y2_curr != y_end {
                node.subplate1curr_number_of_2_cuts += 1;
            }
        } else if node.df == 1 {
            node.subplate1curr_number_of_2_cuts = if node.y2_curr == y_end {
                parent.subplate1curr_number_of_2_cuts
            } else {
                parent.subplate1curr_number_of_2_cuts + 1
            };
        } else if node.y2_curr == y_end {
            node.subplate1curr_number_of_2_cuts = if parent.y2_curr == y_end {
                parent.subplate1curr_number_of_2_cuts
            } else {
                parent.subplate1curr_number_of_2_cuts - 1
            };
        } else {
            node.subplate1curr_number_of_2_cuts = parent.subplate1curr_number_of_2_cuts;
        }

        if node.df == 2 {
            node.subplate2curr_number_of_3_cuts = parent.subplate2curr_number_of_3_cuts;
            if parent.x3_curr == parent.x1_curr {
                node.subplate2curr_number_of_3_cuts += 1;
            }
        } else {
            node.subplate2curr_number_of_3_cuts =
                (two_stages && bin_type.has_soft_left_trim()) as Counter;
        }
        if node.x3_curr != node.x1_curr {
            node.subplate2curr_number_of_3_cuts += 1;
        }

        if instance.objective() == Objective::BinPackingCuttingCost {
            node.number_of_cuts = parent.number_of_cuts;
            node.length_of_cuts = parent.length_of_cuts;
            let parent_without_item = parent.item_type_id_1 == -1 && parent.item_type_id_2 == -1;
            let node_depth = node.df;
            let merged =
                |depth: Depth| parent_without_item && depth > parent.df && depth >= node_depth + 2;
            let add_cuts = |node: &mut Node, depth: usize, number: Counter, length: Length| {
                node.number_of_cuts[depth] += number;
                node.length_of_cuts[depth] += length;
            };
            if parent.number_of_bins > 0 {
                let parent_cuts = self.open_cuts(parent);
                if node.df <= 1 && !merged(2) {
                    let number = parent_cuts.number[3]
                        - if merged(3) {
                            parent_cuts.last[3] as Counter
                        } else {
                            0
                        };
                    add_cuts(&mut node, 3, number, number * parent_cuts.length[3]);
                }
                if node.df <= 0 && !merged(1) {
                    let number = parent_cuts.number[2]
                        - if merged(2) {
                            parent_cuts.last[2] as Counter
                        } else {
                            0
                        };
                    add_cuts(&mut node, 2, number, number * parent_cuts.length[2]);
                }
                if node.df < 0 {
                    let number = parent_cuts.number[1]
                        - if merged(1) {
                            parent_cuts.last[1] as Counter
                        } else {
                            0
                        };
                    add_cuts(&mut node, 1, number, number * parent_cuts.length[1]);
                }
            }

            if node.df >= 1 {
                node.number_of_potential_cuts[3] = parent.number_of_potential_cuts[3];
                node.length_of_potential_cuts[3] = parent.length_of_potential_cuts[3];
            }
            if node.df == 1 && parent.x3_curr == parent.x1_curr && !merged(3) {
                node.number_of_potential_cuts[3] += 1;
                node.length_of_potential_cuts[3] += parent.y2_curr - parent.y2_prev;
            }
            if node.df >= 1 && node.x1_curr > parent.x1_curr {
                let number = node.number_of_potential_cuts[3];
                let length = node.length_of_potential_cuts[3];
                add_cuts(&mut node, 3, number, length);
                node.number_of_potential_cuts[3] = 0;
                node.length_of_potential_cuts[3] = 0;
            }

            if node.df == 2 {
                node.number_of_potential_cuts[4] = parent.number_of_potential_cuts[4];
                node.length_of_potential_cuts[4] = parent.length_of_potential_cuts[4];
            }
            if node.df == 2 && node.y2_curr > parent.y2_curr {
                let number = node.number_of_potential_cuts[4];
                let length = node.length_of_potential_cuts[4];
                add_cuts(&mut node, 4, number, length);
                node.number_of_potential_cuts[4] = 0;
                node.length_of_potential_cuts[4] = 0;
            }
            if node.item_type_id_1 != -1
                && node.item_type_id_2 == -1
                && node.y2_curr == node.y2_prev + h_j1
            {
                node.number_of_potential_cuts[4] += 1;
                node.length_of_potential_cuts[4] += w_j;
            } else if node.item_type_id_1 != -1 || node.item_type_id_2 != -1 {
                add_cuts(&mut node, 4, 1, w_j);
            }

            let node_cuts = self.open_cuts(&node);
            node.cutting_cost = (self.cutting_costs[0].fixed as f64 * node.number_of_bins as f64
                + self.cutting_costs[0].variable as f64
                    * (self.previous_bins_area[bin_pos] + bin_type.area()) as f64
                + self.cutting_costs[1].fixed as f64
                    * (node.number_of_cuts[1] + node_cuts.number[1]) as f64
                + self.cutting_costs[1].variable as f64
                    * (node.length_of_cuts[1] + node_cuts.number[1] * node_cuts.length[1]) as f64
                + self.cutting_costs[2].fixed as f64
                    * (node.number_of_cuts[2] + node_cuts.number[2]) as f64
                + self.cutting_costs[2].variable as f64
                    * (node.length_of_cuts[2] + node_cuts.number[2] * node_cuts.length[2]) as f64
                + self.cutting_costs[3].fixed as f64
                    * (node.number_of_cuts[3] + node_cuts.number[3]) as f64
                + self.cutting_costs[3].variable as f64
                    * (node.length_of_cuts[3] + node_cuts.number[3] * node_cuts.length[3]) as f64
                + self.cutting_costs[4].fixed as f64 * node.number_of_cuts[4] as f64
                + self.cutting_costs[4].variable as f64 * node.length_of_cuts[4] as f64)
                as CuttingCost;
        }

        let x_max = bin_type.rect.w - bin_type.right_trim;
        let y_max = bin_type.rect.h - bin_type.top_trim;
        node.current_area = self.previous_bins_area[bin_pos];
        if self.full(&node) {
            node.current_area += if instance.parameters().number_of_stages >= 3 {
                ((node.x1_curr + cut_thickness).min(x_max) - bin_type.left_trim) * h
            } else {
                ((node.y2_curr + cut_thickness).min(y_max) - bin_type.bottom_trim) * w
            };
        } else {
            node.current_area += (node.x1_prev - bin_type.left_trim) * h
                + (node.x1_curr.min(x_max) - node.x1_prev) * (node.y2_prev - bin_type.bottom_trim)
                + (node.x3_curr.min(x_max) - node.x1_prev)
                    * (node.y2_curr.min(y_max) - node.y2_prev);
        }
        node.waste = node.current_area - node.item_area;
        if node.waste < 0 {
            node.waste = 0;
        }
        node.cutting_cost +=
            (instance.parameters().waste_cost as f64 * node.waste as f64) as CuttingCost;
        node
    }

    /// Port of the final dominance trimming of
    /// `BranchingScheme::children()` from upstream.
    ///
    /// Upstream applies it after replacing defect nodes by their children. In
    /// this port that replacement is performed by the beam driver, so the
    /// trimming is called there on the expanded list (hidden defect nodes are
    /// ignored by the rule).
    pub fn trim_children(&self, parent: &Node, children: &mut Vec<Node>) {
        if parent.item_type_id_1 == -1 && parent.item_type_id_2 == -1 {
            return;
        }
        let mut has_df_2 = false;
        let mut has_df_1 = false;
        let mut has_df_0 = false;
        for child in children.iter().filter(|child| !child.hidden) {
            if child.number_of_bins == parent.number_of_bins {
                has_df_0 = true;
            }
            if child.number_of_bins == parent.number_of_bins && child.x1_curr == parent.x1_curr {
                has_df_1 = true;
            }
            if child.number_of_bins == parent.number_of_bins
                && child.x1_curr == parent.x1_curr
                && child.y2_curr == parent.y2_curr
            {
                has_df_2 = true;
            }
        }
        children.retain(|child| {
            if child.hidden {
                return true;
            }
            let dominated = (has_df_2
                && (child.number_of_bins > parent.number_of_bins
                    || child.x1_prev >= parent.x1_curr
                    || child.y2_prev >= parent.y2_curr))
                || (has_df_1
                    && (child.number_of_bins > parent.number_of_bins
                        || child.x1_prev >= parent.x1_curr))
                || (has_df_0 && child.number_of_bins > parent.number_of_bins);
            !dominated
        });
    }

    /// Port of `BranchingScheme::bound()` from upstream.
    pub fn bound(&self, node_1: &Node, node_2: &Node) -> bool {
        match self.instance.objective() {
            Objective::BinPacking
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers => {
                if !self.full(node_2) {
                    return false;
                }
                let mut bin_pos: BinPos = -1;
                let mut area = self.instance.item_area() + node_1.waste;
                loop {
                    bin_pos += 1;
                    if bin_pos >= self.instance.number_of_bins() {
                        return true;
                    }
                    let bin_type_id = self.bin_type_ids[bin_pos as usize];
                    area -= self.instance.bin_type(bin_type_id).area();
                    if area <= 0 {
                        break;
                    }
                }
                bin_pos + 1 >= node_2.number_of_bins
            }
            Objective::BinPackingWithLeftovers => self.full(node_2) && node_1.waste > node_2.waste,
            Objective::Knapsack => self.ubkp(node_1) <= node_2.profit,
            Objective::Feasibility => self.full(node_2),
            Objective::OpenDimensionX => {
                if !self.full(node_2) {
                    return false;
                }
                let bound = self.width(node_1).max(
                    (node_1.waste + self.instance.item_area() - 1)
                        / self.instance.bin_type(0).rect.h
                        + 1,
                );
                bound >= self.width(node_2)
            }
            Objective::OpenDimensionY => {
                if !self.full(node_2) {
                    return false;
                }
                let bound = self.height(node_1).max(
                    (node_1.waste + self.instance.item_area() - 1)
                        / self.instance.bin_type(0).rect.w
                        + 1,
                );
                bound >= self.height(node_2)
            }
            Objective::BinPackingCuttingCost => {
                self.full(node_2) && node_1.cutting_cost >= node_2.cutting_cost
            }
            _ => false,
        }
    }

    /// Port of `BranchingScheme::better()` from upstream.
    pub fn better(&self, node_1: &Node, node_2: &Node) -> bool {
        match self.instance.objective() {
            Objective::BinPacking
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers => {
                if !self.full(node_1) {
                    return false;
                }
                if !self.full(node_2) {
                    return true;
                }
                node_2.number_of_bins > node_1.number_of_bins
            }
            Objective::BinPackingWithLeftovers => {
                if !self.full(node_1) {
                    return false;
                }
                if !self.full(node_2) {
                    return true;
                }
                if node_2.waste != node_1.waste {
                    return node_2.waste > node_1.waste;
                }
                self.second_leftover_value(node_2) < self.second_leftover_value(node_1)
            }
            Objective::OpenDimensionX => {
                if !self.full(node_1) {
                    return false;
                }
                if !self.full(node_2) {
                    return true;
                }
                self.width(node_2) > self.width(node_1)
            }
            Objective::OpenDimensionY => {
                if !self.full(node_1) {
                    return false;
                }
                if !self.full(node_2) {
                    return true;
                }
                self.height(node_2) > self.height(node_1)
            }
            Objective::Knapsack => node_2.profit < node_1.profit,
            Objective::Feasibility => node_2.profit < node_1.profit,
            Objective::BinPackingCuttingCost => {
                if !self.full(node_1) {
                    return false;
                }
                if !self.full(node_2) {
                    return true;
                }
                node_2.cutting_cost > node_1.cutting_cost
            }
            _ => false,
        }
    }

    /// Compare two nodes: `true` iff `node_1` is worse.
    ///
    /// Port of `BranchingScheme::operator()` from upstream.
    pub fn guide_less(&self, node_1: &Node, node_2: &Node) -> bool {
        match self.parameters.guide_id {
            0 => {
                let guide_1 = node_1.current_area as f64 / node_1.item_area as f64;
                let guide_2 = node_2.current_area as f64 / node_2.item_area as f64;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            1 => {
                let mut waste_rate_1 =
                    (node_1.current_area - node_1.item_area) as f64 / node_1.current_area as f64;
                let mut waste_rate_2 =
                    (node_2.current_area - node_2.item_area) as f64 / node_2.current_area as f64;
                if waste_rate_1 < 0.02 {
                    waste_rate_1 = 0.01 + waste_rate_1 / 2.0;
                }
                if waste_rate_2 < 0.02 {
                    waste_rate_2 = 0.01 + waste_rate_2 / 2.0;
                }
                let guide_1 =
                    waste_rate_1 / node_1.item_area as f64 * node_1.number_of_items as f64;
                let guide_2 =
                    waste_rate_2 / node_2.item_area as f64 * node_2.number_of_items as f64;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            4 => {
                let guide_1 = node_1.current_area as f64 / node_1.profit;
                let guide_2 = node_2.current_area as f64 / node_2.profit;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            5 => {
                let guide_1 = node_1.current_area as f64 / node_1.profit / node_1.item_area as f64
                    * node_1.number_of_items as f64;
                let guide_2 = node_2.current_area as f64 / node_2.profit / node_2.item_area as f64
                    * node_2.number_of_items as f64;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            6 => {
                if node_1.waste != node_2.waste {
                    return node_1.waste < node_2.waste;
                }
            }
            7 => {
                let bound_1 = self.ubkp(node_1);
                let bound_2 = self.ubkp(node_2);
                if bound_1 != bound_2 {
                    return bound_1 < bound_2;
                }
            }
            8 => {
                let bound_1 = self.ubkp(node_1);
                let bound_2 = self.ubkp(node_2);
                if bound_1 != bound_2 {
                    return bound_1 < bound_2;
                }
                if node_1.waste != node_2.waste {
                    return node_1.waste < node_2.waste;
                }
            }
            9 => {
                let guide_1 = node_1.cutting_cost as f64 / node_1.item_area as f64;
                let guide_2 = node_2.cutting_cost as f64 / node_2.item_area as f64;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            10 => {
                let cost_rate_1 = node_1.cutting_cost as f64 / node_1.item_area as f64;
                let cost_rate_2 = node_2.cutting_cost as f64 / node_2.item_area as f64;
                let guide_1 = cost_rate_1 / node_1.item_area as f64 * node_1.number_of_items as f64;
                let guide_2 = cost_rate_2 / node_2.item_area as f64 * node_2.number_of_items as f64;
                if guide_1 != guide_2 {
                    return guide_1 < guide_2;
                }
            }
            _ => {}
        }
        node_1.id < node_2.id
    }

    /// Return `true` iff `node_1` dominates `node_2`.
    pub fn dominates_node(&self, node_1: &Node, node_2: &Node) -> bool {
        if self.instance.objective() == Objective::BinPackingCuttingCost
            && node_1.cutting_cost > node_2.cutting_cost
        {
            return false;
        }
        if node_1.number_of_bins == node_2.number_of_bins {
            for resource_id in 0..node_1.last_bin_resource_consumption.len() {
                if node_1.last_bin_resource_consumption[resource_id]
                    > node_2.last_bin_resource_consumption[resource_id]
                {
                    return false;
                }
            }
            if node_1.number_of_bins > 0
                && !same_copy_dependent_last_bin_copies(
                    &self.copy_dependent_resource_consumptions
                        [self.bin_type_ids[(node_1.number_of_bins - 1) as usize] as usize],
                    &node_1.last_bin_item_number_of_copies,
                    &node_2.last_bin_item_number_of_copies,
                )
            {
                return false;
            }
        }
        if node_1.number_of_bins == 0 {
            return true;
        }
        self.dominates_front(&self.front(node_1), &self.front(node_2))
    }

    /// Insertions corresponding to a list of children.
    pub fn insertions(&self, children: &[Node]) -> Vec<Insertion> {
        children
            .iter()
            .map(|child| Insertion {
                df: child.df,
                item_type_id_1: child.item_type_id_1,
                item_type_id_2: child.item_type_id_2,
                x1: child.x1_curr,
                y2: child.y2_curr,
                x3: child.x3_curr,
                x1_max: child.x1_max,
                y2_max: child.y2_max,
                z1: child.z1,
                z2: child.z2,
            })
            .collect()
    }

    /// Build the solution of a node stored in the search arena.
    pub fn to_solution(
        &self,
        nodes: &[Node],
        node_pos: usize,
        only_last_bin: bool,
    ) -> crate::error::Result<Solution<'a>> {
        let node = &nodes[node_pos];
        let cut_thickness = self.instance.parameters().cut_thickness;

        let mut descendents: Vec<usize> = Vec::new();
        let mut current = Some(node_pos);
        while let Some(index) = current {
            let current_node = &nodes[index];
            if !only_last_bin {
                if current_node.parent.is_none() {
                    break;
                }
            } else if current_node.number_of_bins != node.number_of_bins {
                break;
            }
            descendents.push(index);
            current = current_node.parent;
        }
        descendents.reverse();

        let mut builder = SolutionBuilder::new(self.instance);
        let mut subplate2_curr_y2: Length = -1;
        let mut number_of_bins: BinPos = 0;
        for position in 0..descendents.len() {
            let current_node = &nodes[descendents[position]];
            let has_item = current_node.item_type_id_1 != -1 || current_node.item_type_id_2 != -1;
            let df_next = if position + 1 < descendents.len() {
                nodes[descendents[position + 1]].df
            } else {
                -1
            };

            while number_of_bins < current_node.number_of_bins {
                let cut_orientation = if (self.instance.parameters().number_of_stages >= 3
                    && current_node.first_stage_orientation == CutOrientation::Vertical)
                    || (self.instance.parameters().number_of_stages == 2
                        && current_node.first_stage_orientation == CutOrientation::Horizontal)
                {
                    CutOrientation::Vertical
                } else {
                    CutOrientation::Horizontal
                };
                if !only_last_bin {
                    number_of_bins += 1;
                } else {
                    number_of_bins = current_node.number_of_bins;
                }
                let bin_type_id = self.bin_type_ids[(number_of_bins - 1) as usize];
                builder.add_bin(bin_type_id, 1, cut_orientation)?;
                let bin_type = self
                    .instance_for(current_node.first_stage_orientation)
                    .bin_type(bin_type_id);
                if self.instance.parameters().number_of_stages >= 3 {
                    if bin_type.has_soft_left_trim() {
                        builder.add_node(
                            1,
                            self.instance_for(current_node.first_stage_orientation)
                                .x_start(bin_type)
                                - cut_thickness,
                        )?;
                    }
                } else if bin_type.has_soft_bottom_trim() {
                    builder.add_node(
                        1,
                        self.instance_for(current_node.first_stage_orientation)
                            .y_start(bin_type)
                            - cut_thickness,
                    )?;
                }
            }

            if df_next <= -1 && !has_item {
                continue;
            }
            if current_node.df < 1 && self.instance.parameters().number_of_stages >= 3 {
                let mut subplate1_curr_x1 = current_node.x1_curr;
                let mut next_position = position + 1;
                while next_position < descendents.len() && nodes[descendents[next_position]].df >= 1
                {
                    subplate1_curr_x1 = nodes[descendents[next_position]].x1_curr;
                    next_position += 1;
                }
                builder.add_node(1, subplate1_curr_x1)?;
                let bin_type_id = self.bin_type_ids[(number_of_bins - 1) as usize];
                let bin_type = self
                    .instance_for(current_node.first_stage_orientation)
                    .bin_type(bin_type_id);
                if bin_type.has_soft_bottom_trim() {
                    builder.add_node(
                        2,
                        self.instance_for(current_node.first_stage_orientation)
                            .y_start(bin_type)
                            - cut_thickness,
                    )?;
                }
            }

            if df_next <= 0 && !has_item {
                continue;
            }
            if current_node.df < 2 {
                let depth = if self.instance.parameters().number_of_stages != 2 {
                    2
                } else {
                    1
                };
                subplate2_curr_y2 = current_node.y2_curr;
                let mut next_position = position + 1;
                while next_position < descendents.len() && nodes[descendents[next_position]].df >= 2
                {
                    subplate2_curr_y2 = nodes[descendents[next_position]].y2_curr;
                    next_position += 1;
                }
                builder.add_node(depth, subplate2_curr_y2)?;
                if self.instance.parameters().number_of_stages == 2 {
                    let bin_type_id = self.bin_type_ids[(number_of_bins - 1) as usize];
                    let bin_type = self
                        .instance_for(current_node.first_stage_orientation)
                        .bin_type(bin_type_id);
                    if bin_type.has_soft_left_trim() {
                        builder.add_node(
                            2,
                            self.instance_for(current_node.first_stage_orientation)
                                .x_start(bin_type)
                                - cut_thickness,
                        )?;
                    }
                }
            }

            if df_next <= 1 && !has_item {
                continue;
            }
            let depth = if self.instance.parameters().number_of_stages != 2 {
                3
            } else {
                2
            };
            builder.add_node(depth, current_node.x3_curr)?;

            if !has_item {
                continue;
            }
            let depth = if self.instance.parameters().number_of_stages != 2 {
                4
            } else {
                3
            };
            let parent = current_node.parent.map(|parent_pos| &nodes[parent_pos]);
            let w_tmp = current_node.x3_curr
                - match parent {
                    Some(parent) => self.x3_prev(parent, current_node.df),
                    None => 0,
                };
            let mut cut_position: Length = -1;
            if current_node.item_type_id_1 != -1 {
                let item_type = self.instance.item_type(current_node.item_type_id_1);
                cut_position = current_node.y2_prev
                    + if w_tmp == item_type.rect.w {
                        item_type.rect.h
                    } else {
                        item_type.rect.w
                    };
            } else if current_node.item_type_id_2 != -1 {
                let item_type = self.instance.item_type(current_node.item_type_id_2);
                cut_position = subplate2_curr_y2
                    - if w_tmp == item_type.rect.w {
                        item_type.rect.h
                    } else {
                        item_type.rect.w
                    }
                    - cut_thickness;
            }
            if current_node.item_type_id_1 != -1
                && current_node.item_type_id_2 == -1
                && cut_position == subplate2_curr_y2
            {
                builder.set_last_node_item(current_node.item_type_id_1)?;
            } else {
                builder.add_node(depth, cut_position)?;
                if current_node.item_type_id_1 != -1 {
                    builder.set_last_node_item(current_node.item_type_id_1)?;
                }
                if current_node.item_type_id_2 != -1 {
                    builder.add_node(depth, subplate2_curr_y2)?;
                    builder.set_last_node_item(current_node.item_type_id_2)?;
                }
            }
        }

        let solution = builder.build()?;
        if !only_last_bin {
            if solution.profit() != node.profit {
                return Err(crate::error::Error::invalid(
                    "tree search: solution profit differs from node profit",
                ));
            }
            if solution.number_of_bins() != node.number_of_bins {
                return Err(crate::error::Error::invalid(
                    "tree search: solution number of bins differs from node",
                ));
            }
            if self.instance.objective() == Objective::BinPackingCuttingCost
                && solution.cutting_cost() != node.cutting_cost
            {
                return Err(crate::error::Error::invalid(
                    "tree search: solution cutting cost differs from node",
                ));
            }
        }
        if !solution.number_of_stages_feasible()
            || !solution.minimum_waste_length_feasible()
            || !solution.minimum_distance_1_cuts_feasible()
            || !solution.maximum_distance_1_cuts_feasible()
            || !solution.minimum_distance_2_cuts_feasible()
            || !solution.maximum_distance_2_cuts_feasible()
            || !solution.maximum_number_2_cuts_feasible()
            || !solution.stacks_feasible()
            || !solution.defects_feasible()
            || !solution.trims_feasible()
            || !solution.cut_through_defects_feasible()
            || !solution.item_copies_feasible()
        {
            return Err(crate::error::Error::invalid(
                "tree search: built solution is infeasible",
            ));
        }
        Ok(solution)
    }

    fn insertion_1_item(
        &self,
        children: &mut Vec<Node>,
        parent: &Node,
        item_type_id: ItemTypeId,
        rotate: bool,
        df: Depth,
    ) {
        let o = self.last_bin_orientation(parent, df);
        let i = self.last_bin(parent, df);
        let instance = self.instance_for(o);
        let item_type = instance.item_type(item_type_id);
        let x = self.x3_prev(parent, df) + item_type.width(rotate);
        let y = self.y2_prev(parent, df) + item_type.height(rotate);
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let w = bin_type.rect.w - bin_type.right_trim;
        let h = bin_type.rect.h - bin_type.top_trim;
        if x > w || y > h {
            return;
        }
        if df == 2
            && instance.parameters().cut_type == crate::types::CutType::Homogenous
            && parent.item_type_id_1 != item_type_id
        {
            return;
        }
        if std::env::var("DEBUG_INSERT").is_ok() && item_type_id == 2 {
            eprintln!(
                "insert item2 df {} x {} y {} w {} h {} x3prev {} y2prev {} parent items {}",
                df,
                x,
                y,
                w,
                h,
                self.x3_prev(parent, df),
                self.y2_prev(parent, df),
                parent.number_of_items
            );
        }
        let mut insertion = Insertion {
            item_type_id_1: item_type_id,
            item_type_id_2: -1,
            df,
            x1: x,
            y2: y,
            x3: x,
            x1_max: self.x1_max(parent, df),
            y2_max: self.y2_max(parent, df, x),
            z1: 0,
            z2: 0,
        };
        let mut defect_id = instance.item_intersects_defect(
            self.x3_prev(parent, df),
            self.y2_prev(parent, df),
            item_type,
            rotate,
            bin_type,
        );
        if defect_id < 0 && !instance.parameters().cut_through_defects {
            defect_id = instance.rect_intersects_defect(
                self.x3_prev(parent, df),
                x,
                y,
                y + instance.parameters().cut_thickness,
                bin_type,
            );
        }
        if std::env::var("DEBUG_INSERT").is_ok() && item_type_id == 2 {
            eprintln!(
                "  item2 defect_id {} x1max {:?}",
                defect_id, insertion.x1_max
            );
        }
        if defect_id >= 0 {
            if instance.parameters().cut_type == crate::types::CutType::Roadef2018
                || instance.parameters().cut_type == crate::types::CutType::NonExact
            {
                insertion.item_type_id_1 = -1;
                insertion.item_type_id_2 = item_type_id;
                let mut min_waste = instance.parameters().minimum_waste_length;
                if df <= 0 && bin_type.bottom_trim_type == crate::types::TrimType::Soft {
                    min_waste = (min_waste - bin_type.bottom_trim).max(0);
                }
                insertion.y2 += instance.parameters().cut_thickness + min_waste;
                insertion.z2 = 1;
            } else {
                return;
            }
        }
        if instance.parameters().cut_type == crate::types::CutType::Exact
            || instance.parameters().cut_type == crate::types::CutType::Homogenous
        {
            insertion.z2 = 2;
        }
        self.update(children, parent, &mut insertion);
    }

    #[allow(clippy::too_many_arguments)]
    fn insertion_2_items(
        &self,
        children: &mut Vec<Node>,
        parent: &Node,
        item_type_id_1: ItemTypeId,
        rotate1: bool,
        item_type_id_2: ItemTypeId,
        rotate2: bool,
        df: Depth,
    ) {
        let o = self.last_bin_orientation(parent, df);
        let i = self.last_bin(parent, df);
        let instance = self.instance_for(o);
        let item_type_1 = instance.item_type(item_type_id_1);
        let item_type_2 = instance.item_type(item_type_id_2);
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let w = bin_type.rect.w - bin_type.right_trim;
        let h = bin_type.rect.h - bin_type.top_trim;
        let h_j1 = item_type_1.height(rotate1);
        let x = self.x3_prev(parent, df) + item_type_1.width(rotate1);
        let y = self.y2_prev(parent, df)
            + h_j1
            + instance.parameters().cut_thickness
            + item_type_2.height(rotate2);
        if x > w || y > h {
            return;
        }
        if instance.item_intersects_defect(
            self.x3_prev(parent, df),
            self.y2_prev(parent, df),
            item_type_1,
            rotate1,
            bin_type,
        ) >= 0
            || instance.item_intersects_defect(
                self.x3_prev(parent, df),
                self.y2_prev(parent, df) + h_j1,
                item_type_2,
                rotate2,
                bin_type,
            ) >= 0
        {
            return;
        }
        let mut insertion = Insertion {
            item_type_id_1,
            item_type_id_2,
            df,
            x1: x,
            y2: y,
            x3: x,
            x1_max: self.x1_max(parent, df),
            y2_max: self.y2_max(parent, df, x),
            z1: 0,
            z2: 2,
        };
        self.update(children, parent, &mut insertion);
    }

    fn insertion_defect(
        &self,
        children: &mut Vec<Node>,
        parent: &Node,
        defect_id: crate::types::DefectId,
        mode: i32,
        df: Depth,
    ) {
        let o = self.last_bin_orientation(parent, df);
        let i = self.last_bin(parent, df);
        let instance = self.instance_for(o);
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let defect = &bin_type.defects[defect_id as usize];
        let _w = bin_type.rect.w - bin_type.right_trim;
        let _h = bin_type.rect.h - bin_type.top_trim;
        let min_waste = instance.parameters().minimum_waste_length;
        let mut x_min = self.x3_prev(parent, df) + min_waste;
        let mut y_min = self.y2_prev(parent, df) + min_waste;
        if df <= -1 && bin_type.left_trim_type == crate::types::TrimType::Soft {
            x_min = min_waste;
        }
        if df <= 0 && bin_type.bottom_trim_type == crate::types::TrimType::Soft {
            y_min = min_waste;
        }
        let x = if mode != 1 {
            defect.right().max(x_min)
        } else {
            (defect.left() + 1).max(x_min)
        };
        let y = if mode != 2 {
            defect.top().max(y_min)
        } else {
            (defect.bottom() + 1).max(y_min)
        };
        let mut insertion = Insertion {
            item_type_id_1: -1,
            item_type_id_2: -1,
            df,
            x1: x,
            y2: y,
            x3: x,
            x1_max: self.x1_max(parent, df),
            y2_max: self.y2_max(parent, df, x),
            z1: 1,
            z2: 1,
        };
        self.update(children, parent, &mut insertion);
    }

    /// Update an insertion (`x1`, `z1`, `y2`, `z2`) and add the child.
    fn update(&self, children: &mut Vec<Node>, parent: &Node, insertion: &mut Insertion) {
        let o = self.last_bin_orientation(parent, insertion.df);
        let i = self.last_bin(parent, insertion.df);
        let instance = self.instance_for(o);
        let min_waste = instance.parameters().minimum_waste_length;
        let cut_thickness = instance.parameters().cut_thickness;
        let bin_type_id = self.bin_type_ids[i as usize];
        let bin_type = instance.bin_type(bin_type_id);
        let w_orig = bin_type.rect.w;
        let h_orig = bin_type.rect.h;
        let w = w_orig - bin_type.right_trim;
        let h = h_orig - bin_type.top_trim;
        let w_physical = if bin_type.right_trim_type == crate::types::TrimType::Soft {
            w_orig
        } else {
            w
        };
        let h_physical = if bin_type.top_trim_type == crate::types::TrimType::Soft {
            h_orig
        } else {
            h
        };
        let has_item = insertion.item_type_id_1 != -1 || insertion.item_type_id_2 != -1;

        if min_waste <= 1 {
            if insertion.z1 == 0 {
                insertion.z1 = 1;
            }
            if insertion.z2 == 0 {
                insertion.z2 = 1;
            }
        }

        if has_item
            && insertion.x1 - self.x1_prev(parent, insertion.df) < self.minimum_distance_1_cuts
        {
            if insertion.z1 == 0 {
                insertion.x1 = (insertion.x1 + cut_thickness + min_waste)
                    .max(self.x1_prev(parent, insertion.df) + self.minimum_distance_1_cuts);
                insertion.z1 = 1;
            } else {
                insertion.x1 = self.x1_prev(parent, insertion.df) + self.minimum_distance_1_cuts;
            }
        }

        if has_item
            && insertion.y2 - self.y2_prev(parent, insertion.df) < self.minimum_distance_2_cuts
        {
            if insertion.z2 == 0 {
                insertion.y2 = (insertion.y2 + cut_thickness + min_waste)
                    .max(self.y2_prev(parent, insertion.df) + self.minimum_distance_2_cuts);
                insertion.z2 = 1;
            } else if insertion.z2 == 1 {
                insertion.y2 = self.y2_prev(parent, insertion.df) + self.minimum_distance_2_cuts;
            } else {
                return;
            }
        }

        let number_of_1_cuts = if insertion.df == 0 {
            parent.bincurr_number_of_1_cuts
        } else {
            (instance.parameters().number_of_stages >= 3 && bin_type.has_soft_left_trim())
                as Counter
        };
        if instance.parameters().maximum_number_1_cuts != -1
            && insertion.df <= 0
            && number_of_1_cuts == instance.parameters().maximum_number_1_cuts
            && insertion.x1 != w
        {
            if insertion.z1 == 0 {
                if insertion.x1 + cut_thickness + min_waste > w_physical {
                    return;
                }
                insertion.x1 = w_physical;
            } else {
                insertion.x1 = w_physical;
            }
        }

        let number_of_2_cuts = if insertion.df == 1 {
            parent.subplate1curr_number_of_2_cuts
        } else {
            bin_type.has_soft_bottom_trim() as Counter
        };
        if self.maximum_number_2_cuts != -1
            && insertion.df <= 1
            && number_of_2_cuts == self.maximum_number_2_cuts
            && insertion.y2 != h
        {
            if insertion.z2 == 0 {
                if insertion.y2 + cut_thickness + min_waste > h_physical {
                    return;
                }
                insertion.y2 = h_physical;
            } else if insertion.z2 == 1 {
                insertion.y2 = h_physical;
            } else {
                return;
            }
        }

        if instance.parameters().number_of_stages == 2 && insertion.x1 != w_physical {
            if insertion.z1 == 0 {
                if insertion.x1 + cut_thickness + min_waste > w_physical {
                    return;
                }
                insertion.x1 = w_physical;
            } else {
                insertion.x1 = w_physical;
            }
        }

        if insertion.df >= 1 {
            if insertion.z1 == 0 {
                if insertion.x1 + min_waste + cut_thickness <= parent.x1_curr {
                    insertion.x1 = parent.x1_curr;
                    insertion.z1 = parent.z1;
                } else if insertion.x1 < parent.x1_curr {
                    if parent.z1 == 0 {
                        insertion.x1 = parent.x1_curr + cut_thickness + min_waste;
                        insertion.z1 = 1;
                    } else {
                        insertion.x1 = insertion.x1 + cut_thickness + min_waste;
                        insertion.z1 = 1;
                    }
                } else if insertion.x1 > parent.x1_curr
                    && parent.z1 == 0
                    // Strict comparison, as upstream: when `x1` is exactly one
                    // `cut_thickness + minimum_waste_length` after the parent
                    // front, the cut is left untouched. Using `<=` here shifts
                    // the front by an extra minimum waste length and prunes
                    // valid packings (e.g. roadef2018 B4).
                    && insertion.x1 < parent.x1_curr + cut_thickness + min_waste
                {
                    insertion.x1 = insertion.x1 + cut_thickness + min_waste;
                    insertion.z1 = 1;
                }
            } else if insertion.x1 <= parent.x1_curr {
                insertion.x1 = parent.x1_curr;
                insertion.z1 = parent.z1;
            } else if parent.z1 == 0 && parent.x1_curr + cut_thickness + min_waste > insertion.x1 {
                insertion.x1 = parent.x1_curr + cut_thickness + min_waste;
            }
        }

        if insertion.df == 2 {
            self.update_y2(parent, insertion, cut_thickness, min_waste);
            if insertion.z2 == -1 {
                return;
            }
        }

        if !instance.parameters().cut_through_defects {
            loop {
                let defect_id = instance.rect_intersects_defect(
                    insertion.x1,
                    insertion.x1 + cut_thickness,
                    0,
                    h_orig,
                    bin_type,
                );
                if defect_id == -1 {
                    break;
                }
                let defect = &bin_type.defects[defect_id as usize];
                insertion.x1 = if insertion.z1 == 0 {
                    defect.right().max(insertion.x1 + cut_thickness + min_waste)
                } else {
                    defect.right()
                };
                insertion.z1 = 1;
            }
        }

        if insertion.x1 > w {
            if insertion.x1 == w_physical {
            } else if insertion.x1 < w_physical {
                if insertion.z1 == 1 || insertion.x1 + min_waste <= w_physical {
                    insertion.x1 = w_physical;
                } else {
                    return;
                }
            } else {
                return;
            }
        }

        if insertion.x1 < w_physical
            && min_waste > 0
            && insertion.x1 + cut_thickness + min_waste > w_physical
        {
            if insertion.z1 == 1 {
                insertion.x1 = w_physical;
                insertion.z1 = 0;
            } else {
                return;
            }
        }

        if insertion.x1 > insertion.x1_max {
            return;
        }

        let mut y2_fixed = insertion.z2 == 2 || (insertion.df == 2 && parent.z2 == 2);
        loop {
            let mut found = false;
            if !instance.parameters().cut_through_defects {
                let defect_id = instance.rect_intersects_defect(
                    self.x1_prev(parent, insertion.df),
                    insertion.x1,
                    insertion.y2,
                    insertion.y2 + cut_thickness,
                    bin_type,
                );
                if defect_id != -1 {
                    let defect = &bin_type.defects[defect_id as usize];
                    if y2_fixed {
                        return;
                    }
                    insertion.y2 = if insertion.z2 == 0 {
                        defect.top().max(insertion.y2 + cut_thickness + min_waste)
                    } else {
                        defect.top()
                    };
                    insertion.z2 = 1;
                    found = true;
                }
            }
            if insertion.df == 2 {
                for jrx in &parent.subplate2curr_items_above_defect {
                    let item_type = instance.item_type(jrx.item_type_id);
                    let h_j2 = item_type.height(jrx.rotate);
                    let defect_id = item_above_defect_intersects_defect(
                        instance,
                        jrx.x,
                        insertion.y2 - h_j2,
                        item_type,
                        jrx.rotate,
                        bin_type,
                    );
                    if defect_id >= 0 {
                        let defect = &bin_type.defects[defect_id as usize];
                        if y2_fixed {
                            return;
                        }
                        insertion.y2 = if insertion.z2 == 0 {
                            (defect.top() + cut_below_item_above_defect(instance) + h_j2)
                                .max(insertion.y2 + cut_thickness + min_waste)
                        } else {
                            defect.top() + cut_below_item_above_defect(instance) + h_j2
                        };
                        insertion.z2 = 1;
                        found = true;
                    }
                }
            }
            if insertion.item_type_id_1 == -1 && insertion.item_type_id_2 != -1 {
                let item_type = instance.item_type(insertion.item_type_id_2);
                let w_j = insertion.x3 - self.x3_prev(parent, insertion.df);
                let rotate_j2 = item_type.rect.h == w_j;
                let h_j2 = item_type.height(rotate_j2);
                let defect_id = item_above_defect_intersects_defect(
                    instance,
                    self.x3_prev(parent, insertion.df),
                    insertion.y2 - h_j2,
                    item_type,
                    rotate_j2,
                    bin_type,
                );
                if defect_id >= 0 {
                    let defect = &bin_type.defects[defect_id as usize];
                    if y2_fixed {
                        return;
                    }
                    insertion.y2 = if insertion.z2 == 0 {
                        (defect.top() + cut_below_item_above_defect(instance) + h_j2)
                            .max(insertion.y2 + cut_thickness + min_waste)
                    } else {
                        defect.top() + cut_below_item_above_defect(instance) + h_j2
                    };
                    insertion.z2 = 1;
                    found = true;
                }
            }
            if !found {
                break;
            }
            y2_fixed = insertion.z2 == 2 || (insertion.df == 2 && parent.z2 == 2);
        }

        let items_on_top = (insertion.item_type_id_1 == -1 && insertion.item_type_id_2 != -1)
            || (insertion.df == 2 && !parent.subplate2curr_items_above_defect.is_empty());

        if insertion.y2 > h && items_on_top {
            return;
        }
        if insertion.y2 > h {
            if insertion.y2 == h_physical {
            } else if insertion.y2 < h_physical {
                if insertion.z2 == 1 {
                    insertion.y2 = h_physical;
                } else if insertion.z2 == 0 {
                    if insertion.y2 + min_waste <= h_physical {
                        insertion.y2 = h_physical;
                    } else {
                        return;
                    }
                } else {
                    return;
                }
            } else {
                return;
            }
        }

        if insertion.y2 < h_physical
            && min_waste > 0
            && insertion.y2 + cut_thickness + min_waste > h_physical
        {
            if insertion.z2 == 1 {
                if h_physical > h && items_on_top {
                    return;
                }
                insertion.y2 = h_physical;
                insertion.z2 = 0;
                if insertion.df == 2 {
                    for jrx in &parent.subplate2curr_items_above_defect {
                        let item_type = instance.item_type(jrx.item_type_id);
                        let defect_id = item_above_defect_intersects_defect(
                            instance,
                            jrx.x,
                            insertion.y2 - item_type.height(jrx.rotate),
                            item_type,
                            jrx.rotate,
                            bin_type,
                        );
                        if defect_id >= 0 {
                            return;
                        }
                    }
                }
                if insertion.item_type_id_1 == -1 && insertion.item_type_id_2 != -1 {
                    let item_type = instance.item_type(insertion.item_type_id_2);
                    let w_j = insertion.x3 - self.x3_prev(parent, insertion.df);
                    let rotate_j2 = item_type.rect.h == w_j;
                    let defect_id = item_above_defect_intersects_defect(
                        instance,
                        self.x3_prev(parent, insertion.df),
                        insertion.y2 - item_type.height(rotate_j2),
                        item_type,
                        rotate_j2,
                        bin_type,
                    );
                    if defect_id >= 0 {
                        return;
                    }
                }
            } else {
                return;
            }
        }

        if insertion.y2 > insertion.y2_max {
            return;
        }

        if !instance.parameters().cut_through_defects && cut_thickness > 0 {
            let defect_id = instance.rect_intersects_defect(
                insertion.x3,
                insertion.x3 + cut_thickness,
                self.y2_prev(parent, insertion.df),
                insertion.y2,
                bin_type,
            );
            if defect_id != -1 {
                return;
            }
        }

        // Dominance.
        let insertion_front = self.front_insertion(parent, insertion);
        let defect_insertion = insertion.item_type_id_1 == -1 && insertion.item_type_id_2 == -1;
        let mut index = 0;
        while index < children.len() {
            let child = &children[index];
            let child_defect = child.item_type_id_1 == -1 && child.item_type_id_2 == -1;
            if defect_insertion
                && child_defect
                && insertion.df != -1
                && insertion.x1 == child.x1_curr
                && insertion.y2 == child.y2_curr
                && insertion.x3 == child.x3_curr
            {
                return;
            }
            let child_has_item = !child_defect;
            if child_has_item
                && (insertion.item_type_id_1 == -1
                    || insertion.item_type_id_1 == child.item_type_id_1
                    || insertion.item_type_id_1 == child.item_type_id_2)
                && (insertion.item_type_id_2 == -1
                    || insertion.item_type_id_2 == child.item_type_id_1
                    || insertion.item_type_id_2 == child.item_type_id_2)
                && self.dominates_front(&self.front(child), &insertion_front)
            {
                return;
            }
            if !defect_insertion
                && !child_defect
                && (child.item_type_id_1 == insertion.item_type_id_1
                    || child.item_type_id_1 == insertion.item_type_id_2)
                && (child.item_type_id_2 == insertion.item_type_id_2
                    || child.item_type_id_2 == insertion.item_type_id_1)
                && self.dominates_front(&insertion_front, &self.front(child))
            {
                children.swap_remove(index);
                continue;
            }
            index += 1;
        }

        if defect_insertion && !self.expand_defects.get() {
            children.push(self.child_tmp(parent, insertion));
            return;
        }
        if defect_insertion {
            // Upstream replaces the defect node by its children.
            let mut temporary = self.child_tmp(parent, insertion);
            temporary.hidden = true;
            let temporary_children = self.children(&temporary);
            for child in temporary_children {
                if child.item_type_id_1 == -1 && child.item_type_id_2 == -1 {
                    return;
                }
                let child_front = self.front(&child);
                let mut dominated = false;
                let mut index = 0;
                while index < children.len() {
                    if children[index].hidden {
                        index += 1;
                        continue;
                    }
                    let existing = &children[index];
                    let existing_has_item =
                        existing.item_type_id_1 != -1 || existing.item_type_id_2 != -1;
                    if existing_has_item
                        && (child.item_type_id_1 == -1
                            || child.item_type_id_1 == existing.item_type_id_1
                            || child.item_type_id_1 == existing.item_type_id_2)
                        && (child.item_type_id_2 == -1
                            || child.item_type_id_2 == existing.item_type_id_1
                            || child.item_type_id_2 == existing.item_type_id_2)
                        && self.dominates_front(&self.front(existing), &child_front)
                    {
                        dominated = true;
                        break;
                    }
                    let child_has_item = child.item_type_id_1 != -1 || child.item_type_id_2 != -1;
                    if child_has_item
                        && (existing.item_type_id_1 == child.item_type_id_1
                            || existing.item_type_id_1 == child.item_type_id_2)
                        && (existing.item_type_id_2 == child.item_type_id_2
                            || existing.item_type_id_2 == child.item_type_id_1)
                        && self.dominates_front(&child_front, &self.front(existing))
                    {
                        children.swap_remove(index);
                        continue;
                    }
                    index += 1;
                }
                if !dominated {
                    children.push(child);
                }
            }
            return;
        }

        if bin_type.number_of_resources() > 0 {
            let mut resource_consumption = if insertion.df < 0 {
                vec![0.0; bin_type.number_of_resources() as usize]
            } else {
                parent.last_bin_resource_consumption.clone()
            };
            let mut item_copies = if insertion.df < 0 {
                vec![0 as ItemPos; instance.number_of_item_types() as usize]
            } else {
                parent.last_bin_item_number_of_copies.clone()
            };
            for item_type_id in [insertion.item_type_id_1, insertion.item_type_id_2] {
                if item_type_id == -1 {
                    continue;
                }
                let item_type = instance.item_type(item_type_id);
                let item_copy = item_copies[item_type_id as usize];
                for consumption in &item_type.resources[bin_type_id as usize] {
                    let resource = bin_type.resource(consumption.resource_id);
                    if resource.penalize {
                        continue;
                    }
                    let schedule = &resource.item_consumptions[consumption.consumption_pos].1;
                    resource_consumption[consumption.resource_id as usize] +=
                        crate::types::schedule_consumption(schedule, item_copy);
                    if crate::types::strictly_greater_resource(
                        resource_consumption[consumption.resource_id as usize],
                        resource.capacity,
                        resource.tolerance,
                    ) {
                        return;
                    }
                }
                item_copies[item_type_id as usize] += 1;
            }
        }

        children.push(self.child_tmp(parent, insertion));
    }

    fn update_y2(
        &self,
        parent: &Node,
        insertion: &mut Insertion,
        cut_thickness: Length,
        min_waste: Length,
    ) {
        let mut failed = false;
        if insertion.z2 == 0 {
            if insertion.y2 + cut_thickness + min_waste <= parent.y2_curr {
                insertion.y2 = parent.y2_curr;
                insertion.z2 = parent.z2;
            } else if insertion.y2 < parent.y2_curr {
                if parent.z2 == 2 {
                    failed = true;
                } else if parent.z2 == 0 {
                    insertion.y2 = parent.y2_curr + cut_thickness + min_waste;
                    insertion.z2 = 1;
                } else {
                    insertion.y2 = insertion.y2 + cut_thickness + min_waste;
                    insertion.z2 = 1;
                }
            } else if insertion.y2 == parent.y2_curr {
                if parent.z2 == 2 {
                    insertion.z2 = 2;
                }
            } else if parent.y2_curr < insertion.y2
                && insertion.y2 < parent.y2_curr + cut_thickness + min_waste
            {
                if parent.z2 == 2 {
                    failed = true;
                } else if parent.z2 == 0 {
                    insertion.y2 = insertion.y2 + cut_thickness + min_waste;
                    insertion.z2 = 1;
                }
            } else if parent.z2 == 2 {
                failed = true;
            }
        } else if insertion.z2 == 1 {
            if insertion.y2 <= parent.y2_curr {
                insertion.y2 = parent.y2_curr;
                insertion.z2 = parent.z2;
            } else if parent.y2_curr < insertion.y2
                && insertion.y2 < parent.y2_curr + cut_thickness + min_waste
            {
                if parent.z2 == 2 {
                    failed = true;
                } else if parent.z2 == 0 {
                    insertion.y2 = parent.y2_curr + cut_thickness + min_waste;
                }
            } else if parent.z2 == 2 {
                failed = true;
            }
        } else if insertion.y2 < parent.y2_curr {
            failed = true;
        } else if insertion.y2 == parent.y2_curr {
        } else if parent.y2_curr < insertion.y2
            && insertion.y2 < parent.y2_curr + cut_thickness + min_waste
        {
            if parent.z2 == 2 || parent.z2 == 0 {
                failed = true;
            }
        } else if parent.z2 == 2 {
            failed = true;
        }
        if failed {
            insertion.z2 = -1;
        }
    }

    fn flipped_instance(&self, cut_orientation: CutOrientation) -> &Instance {
        if cut_orientation == CutOrientation::Vertical {
            self.instance
        } else {
            self.instance_flipper.flipped_instance()
        }
    }
}

fn stacks_equal(instance: &Instance, stack_id_1: StackId, stack_id_2: StackId) -> bool {
    if instance.stack_size(stack_id_1) != instance.stack_size(stack_id_2) {
        return false;
    }
    for position in 0..instance.stack_size(stack_id_1) {
        let item_type_id_1 = instance.item(stack_id_1, position);
        let item_type_id_2 = instance.item(stack_id_2, position);
        let item_type_1 = instance.item_type(item_type_id_1);
        let item_type_2 = instance.item_type(item_type_id_2);
        if item_type_1.oriented
            && item_type_2.oriented
            && item_type_1.rect.w == item_type_2.rect.w
            && item_type_1.rect.h == item_type_2.rect.h
            && item_type_1.profit == item_type_2.profit
            && item_type_1.copies == item_type_2.copies
        {
            continue;
        }
        if !item_type_1.oriented
            && !item_type_2.oriented
            && item_type_1.profit == item_type_2.profit
            && ((item_type_1.rect.w == item_type_2.rect.w
                && item_type_1.rect.h == item_type_2.rect.h)
                || (item_type_1.rect.w == item_type_2.rect.h
                    && item_type_1.rect.h == item_type_2.rect.w))
        {
            continue;
        }
        return false;
    }
    true
}

/// For each bin type and item type, true iff the consumption depends on the
/// number of copies already in the bin.
pub(crate) fn copy_dependent_resource_consumptions(instance: &Instance) -> Vec<Vec<bool>> {
    let mut output = vec![
        vec![false; instance.number_of_item_types() as usize];
        instance.number_of_bin_types() as usize
    ];
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for resource_id in 0..bin_type.number_of_resources() {
            let resource = bin_type.resource(resource_id);
            for (item_type_id, schedule) in &resource.item_consumptions {
                if let Some(first) = schedule.first() {
                    if schedule.iter().any(|value| value != first) {
                        output[bin_type_id as usize][*item_type_id as usize] = true;
                    }
                }
            }
        }
    }
    output
}

impl<'a> BranchingScheme<'a> {
    fn _silence(&self) {
        let _ = (
            &self.pos_stack_hash_keys,
            &self.copy_dependent_resource_consumptions,
            &self.previous_bins_area,
            self.minimum_distance_1_cuts,
            self.minimum_distance_2_cuts,
            self.maximum_distance_1_cuts,
            self.maximum_distance_2_cuts,
            self.maximum_number_2_cuts,
            self.cutting_costs,
            self.no_oriented_items,
            &self.stack_pred,
            &self.node_id,
        );
        let _ = OpenCuts::default();
        let _ = Insertion::default();
        let _ = Front::default();
        let _ = Jrx::default();
        let _ = self.flipped_instance(CutOrientation::Vertical);
        let _ = self.parameters.guide_id;
    }
}

struct BinBorders {
    x_end: Length,
    y_end: Length,
    h_1_cut: Length,
}

fn bin_borders(bin_type: &crate::instance::BinType) -> BinBorders {
    BinBorders {
        x_end: if bin_type.right_trim_type == crate::types::TrimType::Soft {
            bin_type.rect.w
        } else {
            bin_type.rect.w - bin_type.right_trim
        },
        y_end: if bin_type.top_trim_type == crate::types::TrimType::Soft {
            bin_type.rect.h
        } else {
            bin_type.rect.h - bin_type.top_trim
        },
        h_1_cut: {
            let y_end = if bin_type.top_trim_type == crate::types::TrimType::Soft {
                bin_type.rect.h
            } else {
                bin_type.rect.h - bin_type.top_trim
            };
            y_end
                - if bin_type.bottom_trim_type == crate::types::TrimType::Soft {
                    0
                } else {
                    bin_type.bottom_trim
                }
        },
    }
}

fn same_copy_dependent_last_bin_copies(
    copy_dependent: &[bool],
    copies_1: &[ItemPos],
    copies_2: &[ItemPos],
) -> bool {
    for (item_type_id, dependent) in copy_dependent.iter().enumerate() {
        if *dependent
            && copies_1.get(item_type_id).copied().unwrap_or(0)
                != copies_2.get(item_type_id).copied().unwrap_or(0)
        {
            return false;
        }
    }
    true
}

fn cut_below_item_above_defect(instance: &Instance) -> Length {
    if instance.parameters().cut_through_defects {
        0
    } else {
        instance.parameters().cut_thickness
    }
}

fn item_above_defect_intersects_defect(
    instance: &Instance,
    l: Length,
    b: Length,
    item_type: &crate::instance::ItemType,
    rotate: bool,
    bin_type: &crate::instance::BinType,
) -> crate::types::DefectId {
    instance.rect_intersects_defect(
        l,
        l + item_type.width(rotate),
        b - cut_below_item_above_defect(instance),
        b + item_type.height(rotate),
        bin_type,
    )
}

/// Parameters of the tree search.
#[derive(Clone, Debug)]
pub struct TreeSearchParameters {
    /// Kept for API compatibility; the exact iterative beam search grows the
    /// queue until it proves optimality or the time limit is reached.
    pub beam_width: usize,
    pub time_limit: f64,
    /// Guides to run. Empty means the upstream default per objective.
    pub guides: Vec<GuideId>,
    /// Optimization mode (the non-anytime modes use a fixed queue size).
    pub optimization_mode: OptimizationMode,
    /// Queue size used in the non-anytime modes.
    pub not_anytime_tree_search_queue_size: i64,
    /// Base path of the JSON search-tree output.
    pub json_search_tree_path: Option<String>,
}

impl Default for TreeSearchParameters {
    fn default() -> Self {
        TreeSearchParameters {
            beam_width: 16,
            time_limit: 10.0,
            guides: Vec::new(),
            optimization_mode: OptimizationMode::Anytime,
            not_anytime_tree_search_queue_size: 1,
            json_search_tree_path: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tree_scheme<'a>(
    instance: &'a Instance,
    guide_id: GuideId,
    first_stage_orientation: CutOrientation,
    growth_factor: f64,
    minimum_size_of_the_queue: usize,
    maximum_size_of_the_queue: usize,
    json_search_tree_path: Option<String>,
    time_limit: f64,
) -> crate::error::Result<Solution<'a>> {
    let scheme = BranchingScheme::new(
        instance,
        Parameters {
            guide_id,
            first_stage_orientation,
            forbid_rotation: false,
        },
    )?;
    let output = crate::iterative_beam_search::iterative_beam_search_2(
        &scheme,
        &crate::iterative_beam_search::IterativeBeamSearch2Parameters {
            growth_factor,
            minimum_size_of_the_queue,
            maximum_size_of_the_queue,
            maximum_number_of_nodes_expanded: usize::MAX,
            maximum_size_of_the_solution_pool: 10,
            global_history: false,
            json_search_tree_path,
            time_limit,
        },
    )?;
    scheme.to_solution(&output.arena, output.best_node, false)
}

/// Run the tree search (port of `rectangleguillotine::tree_search`).
pub fn tree_search<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchParameters,
) -> crate::error::Result<crate::output::Output<'a>> {
    use std::time::Instant;
    if !matches!(
        instance.objective(),
        Objective::BinPacking
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::Knapsack
            | Objective::Feasibility
            | Objective::OpenDimensionX
            | Objective::OpenDimensionY
            | Objective::BinPackingWithLeftovers
            | Objective::BinPackingCuttingCost
    ) {
        return Err(crate::error::Error::unsupported(
            "tree search does not support this objective",
        ));
    }
    let start = Instant::now();
    let guides = if parameters.guides.is_empty() {
        match instance.objective() {
            Objective::Knapsack => vec![4, 5],
            Objective::BinPackingCuttingCost => vec![9, 10],
            _ => vec![0, 1],
        }
    } else {
        parameters.guides.clone()
    };
    let mut first_stage_orientations = vec![instance.parameters().first_stage_orientation];
    if instance.number_of_bin_types() == 1
        && instance.parameters().first_stage_orientation == CutOrientation::Any
    {
        first_stage_orientations = vec![CutOrientation::Vertical, CutOrientation::Horizontal];
    }
    let mut beam_parameters: Vec<(f64, usize, usize)> = Vec::new();
    if matches!(
        parameters.optimization_mode,
        OptimizationMode::Anytime | OptimizationMode::Exact
    ) {
        let mut growth_factors = vec![1.5];
        if guides.len() * first_stage_orientations.len() * 2 <= 4 {
            growth_factors = vec![1.33, 1.5];
        }
        for growth_factor in growth_factors {
            beam_parameters.push((growth_factor, 1, 100_000_000));
        }
    } else {
        let queue_size = parameters.not_anytime_tree_search_queue_size.max(1) as usize;
        beam_parameters.push((queue_size as f64, 1, queue_size + 1));
    }
    let mut best: Option<Solution<'a>> = None;
    'outer: for (growth_factor, minimum_size, maximum_size) in beam_parameters {
        for guide_id in &guides {
            for first_stage_orientation in &first_stage_orientations {
                let remaining = (parameters.time_limit - start.elapsed().as_secs_f64()).max(0.0);
                if remaining <= 0.0 {
                    break 'outer;
                }
                if let Ok(solution) = run_tree_scheme(
                    instance,
                    *guide_id,
                    *first_stage_orientation,
                    growth_factor,
                    minimum_size,
                    maximum_size,
                    parameters.json_search_tree_path.as_ref().map(|path| {
                        format!(
                            "{}_guide_{}_d_{}",
                            path, *guide_id, *first_stage_orientation as i32
                        )
                    }),
                    remaining.max(0.001),
                ) {
                    if best
                        .as_ref()
                        .map(|current| current.worse_than(&solution))
                        .unwrap_or(true)
                    {
                        best = Some(solution);
                    }
                }
            }
        }
    }
    let solution =
        best.ok_or_else(|| crate::error::Error::invalid("tree search found no feasible solution"))?;
    let mut output = crate::output::Output::new(instance);
    output.solution_pool.add(solution, "tree-search");
    output.time = start.elapsed().as_secs_f64();
    Ok(output)
}

impl<'a> crate::iterative_beam_search::BeamSearchBranchingScheme for BranchingScheme<'a> {
    type Node = Node;

    fn root(&self) -> Self::Node {
        BranchingScheme::root(self)
    }

    fn children(&self, parent: &Self::Node) -> Vec<Self::Node> {
        let previous = self.expand_defects.replace(false);
        let children = BranchingScheme::children_raw(self, parent);
        self.expand_defects.set(previous);
        children
    }

    fn better(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        BranchingScheme::better(self, node_1, node_2)
    }

    fn bound(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        BranchingScheme::bound(self, node_1, node_2)
    }

    fn full(&self, node: &Self::Node) -> bool {
        BranchingScheme::full(self, node)
    }

    fn guide_less(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        BranchingScheme::guide_less(self, node_1, node_2)
    }

    fn comparable(&self, node: &Self::Node) -> bool {
        BranchingScheme::comparable(self, node)
    }

    fn dominates(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool {
        BranchingScheme::dominates_node(self, node_1, node_2)
    }

    fn is_defect_insertion(&self, node: &Self::Node) -> bool {
        BranchingScheme::is_defect_insertion(self, node)
    }

    fn trim_children(&self, parent: &Self::Node, children: &mut Vec<Self::Node>) {
        BranchingScheme::trim_children(self, parent, children)
    }

    fn parent(node: &Self::Node) -> Option<usize> {
        node.parent
    }

    fn set_parent(node: &mut Self::Node, parent: Option<usize>) {
        node.parent = parent;
    }

    fn id(node: &Self::Node) -> i64 {
        node.id
    }

    fn hidden(node: &Self::Node) -> bool {
        node.hidden
    }

    fn set_hidden(node: &mut Self::Node, hidden: bool) {
        node.hidden = hidden;
    }

    fn depth(node: &Self::Node) -> i64 {
        node.number_of_items
    }

    fn history_key(node: &Self::Node) -> Vec<crate::types::ItemPos> {
        node.pos_stack.clone()
    }

    fn json_export(&self, arena: &[Self::Node], node: usize) -> Option<serde_json::Value> {
        BranchingScheme::json_export(self, arena, node)
    }

    fn json_export_init(&self) -> Option<serde_json::Value> {
        Some(BranchingScheme::json_export_init(self))
    }
}

fn rectangle_elements(w: Length, h: Length) -> serde_json::Value {
    let points = [
        (0.0, 0.0, w as f64, 0.0),
        (w as f64, 0.0, w as f64, h as f64),
        (w as f64, h as f64, 0.0, h as f64),
        (0.0, h as f64, 0.0, 0.0),
    ];
    serde_json::Value::Array(
        points
            .iter()
            .map(|(x1, y1, x2, y2)| {
                serde_json::json!({
                    "type": "LineSegment",
                    "start": {"x": x1, "y": y1},
                    "end": {"x": x2, "y": y2},
                })
            })
            .collect(),
    )
}

impl<'a> BranchingScheme<'a> {
    fn json_export_setup(&self) -> JsonSetup {
        if let Some(setup) = self.json_setup.borrow().as_ref() {
            return JsonSetup {
                bins: setup.bins.clone(),
                items: setup.items.clone(),
            };
        }
        let mut setup = JsonSetup {
            bins: Vec::new(),
            items: Vec::new(),
        };
        for _ in 0..self.instance.number_of_bin_types() {
            setup.bins.push(self.json_counter.get());
            self.json_counter.set(self.json_counter.get() + 1);
        }
        for _ in 0..self.instance.number_of_item_types() {
            setup
                .items
                .push([self.json_counter.get(), self.json_counter.get() + 1]);
            self.json_counter.set(self.json_counter.get() + 2);
        }
        *self.json_setup.borrow_mut() = Some(JsonSetup {
            bins: setup.bins.clone(),
            items: setup.items.clone(),
        });
        setup
    }

    pub fn json_export_init(&self) -> serde_json::Value {
        let setup = self.json_export_setup();
        let mut json_init = serde_json::Map::new();
        for bin_type_id in 0..self.instance.number_of_bin_types() {
            let bin_type = self.instance.bin_type(bin_type_id);
            let counter = setup.bins[bin_type_id as usize];
            let mut shapes = vec![serde_json::json!({
                "Shape": rectangle_elements(bin_type.rect.w, bin_type.rect.h),
                "FillColor": "",
            })];
            for defect in &bin_type.defects {
                shapes.push(serde_json::json!({
                    "Shape": rectangle_elements_from(defect.rect.w, defect.rect.h, defect.pos.x, defect.pos.y),
                    "FillColor": "red",
                }));
            }
            json_init.insert(counter.to_string(), serde_json::Value::Array(shapes));
        }
        for item_type_id in 0..self.instance.number_of_item_types() {
            let item_type = self.instance.item_type(item_type_id);
            let ids = setup.items[item_type_id as usize];
            json_init.insert(
                ids[0].to_string(),
                serde_json::json!([{
                    "Shape": rectangle_elements(item_type.rect.w, item_type.rect.h),
                    "FillColor": "blue",
                }]),
            );
            json_init.insert(
                ids[1].to_string(),
                serde_json::json!([{
                    "Shape": rectangle_elements(item_type.rect.h, item_type.rect.w),
                    "FillColor": "blue",
                }]),
            );
        }
        for ((w, h), counter) in self.json_cuts_ids.borrow().iter() {
            json_init.insert(
                counter.to_string(),
                serde_json::json!([{
                    "Shape": rectangle_elements(*w, *h),
                    "FillColor": "",
                }]),
            );
        }
        serde_json::Value::Object(json_init)
    }

    pub fn json_export(&self, arena: &[Node], node_pos: usize) -> Option<serde_json::Value> {
        let setup = self.json_export_setup();
        let node = &arena[node_pos];
        if node.number_of_items == 0 {
            return Some(serde_json::json!({
                "Id": node.id,
                "ParentId": node.parent.map(|parent| arena[parent].id).unwrap_or(-1),
            }));
        }
        let mut parent_pos = node.parent;
        while let Some(parent) = parent_pos {
            let parent_node = &arena[parent];
            if parent_node.item_type_id_1 != -1
                || parent_node.item_type_id_2 != -1
                || parent_node.parent.is_none()
            {
                parent_pos = Some(parent);
                break;
            }
            parent_pos = parent_node.parent;
        }
        let parent_id = parent_pos.map(|parent| arena[parent].id).unwrap_or(-1);
        let solution = self.to_solution(arena, node_pos, true).ok()?;
        let mut json = serde_json::json!({
            "Id": node.id,
            "ParentId": parent_id,
            "Data": {
                "ItemTypeId1": node.item_type_id_1,
                "ItemTypeId2": node.item_type_id_2,
                "Depth": node.df,
                "X1Curr": node.x1_curr,
                "X1Prev": node.x1_prev,
                "Y2Curr": node.y2_curr,
                "Y2Prev": node.y2_prev,
                "X3Curr": node.x3_curr,
                "X1Max": node.x1_max,
                "Y2Max": node.y2_max,
                "Z1": node.z1,
                "Z2": node.z2,
                "NumberOfItems": node.number_of_items,
                "NumberOfBins": node.number_of_bins,
                "ItemArea": node.item_area,
                "Waste": node.waste,
                "Profit": node.profit,
            },
        });
        let mut plot = serde_json::Map::new();
        let mut index = 0;
        let bin_type_id = self.instance.bin_type_id(node.number_of_bins - 1);
        plot.insert(
            index.to_string(),
            serde_json::json!({
                "Id": setup.bins[bin_type_id as usize],
                "X": 0,
                "Y": 0,
            }),
        );
        index += 1;
        let mut last_item: Option<usize> = None;
        let bin = solution.bin(0);
        for solution_node in &bin.nodes {
            let w = solution_node.r - solution_node.l;
            let h = solution_node.t - solution_node.b;
            let mut cuts = self.json_cuts_ids.borrow_mut();
            let cut_id = if let Some(id) = cuts.get(&(w, h)) {
                *id
            } else {
                let id = self.json_counter.get();
                self.json_counter.set(id + 1);
                cuts.insert((w, h), id);
                id
            };
            drop(cuts);
            plot.insert(
                index.to_string(),
                serde_json::json!({
                    "Id": cut_id,
                    "X": solution_node.l,
                    "Y": solution_node.b,
                }),
            );
            index += 1;
            if solution_node.f != -1 && solution_node.item_type_id >= 0 {
                let item_type = self.instance.item_type(solution_node.item_type_id);
                let rotate = item_type.rect.w != w;
                last_item = Some(index);
                plot.insert(
                    index.to_string(),
                    serde_json::json!({
                        "Id": setup.items[solution_node.item_type_id as usize][usize::from(rotate)],
                        "X": solution_node.l,
                        "Y": solution_node.b,
                    }),
                );
                index += 1;
            }
        }
        if let Some(last_item) = last_item {
            if let Some(item) = plot.get_mut(&last_item.to_string()) {
                item["FillColor"] = serde_json::Value::String("green".to_string());
            }
        }
        json["Plot"] = serde_json::Value::Object(plot);
        Some(json)
    }
}

fn rectangle_elements_from(w: Length, h: Length, x: Length, y: Length) -> serde_json::Value {
    let elements = rectangle_elements(w, h);
    serde_json::Value::Array(
        elements
            .as_array()
            .unwrap()
            .iter()
            .map(|element| {
                let mut element = element.clone();
                for key in ["start", "end"] {
                    if let Some(point) = element.get_mut(key) {
                        if let Some(px) = point.get_mut("x") {
                            *px = serde_json::Value::from(px.as_f64().unwrap_or(0.0) + x as f64);
                        }
                        if let Some(py) = point.get_mut("y") {
                            *py = serde_json::Value::from(py.as_f64().unwrap_or(0.0) + y as f64);
                        }
                    }
                }
                element
            })
            .collect(),
    )
}
