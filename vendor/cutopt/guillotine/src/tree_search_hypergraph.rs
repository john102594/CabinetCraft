//! Bidirectional labeling in the decision hypergraph of the guillotine
//! knapsack problem with a single bin.
//!
//! Port of `packingsolver/rectangleguillotine/tree_search_hypergraph.cpp` and
//! `tree_search_hypergraph.hpp` (Léonard and Clautiaux, 2026).
//!
//! The states of the hypergraph are the sub-plates of the patterns (with
//! their stage), and its hyperarcs are the guillotine cuts. A label of a state
//! is the vector of numbers of copies of each item type of a pattern of the
//! state. A complete pattern is a forward label of the bin, or the merge of
//! the forward labels of the sources of a hyperarc with a backward label of
//! its target.
//!
//! The module reuses the framework of [`crate::column_generation`] to compute
//! the multipliers of the Lagrangian relaxation of the numbers of copies: the
//! pricing problem is the dynamic program computing the best reduced profit of
//! a pattern of the bin, and the multipliers of the best bound found are kept.
//!
//! # Known deviations / adaptations
//!
//! * **Precomputed adjacency.** The hyperarcs and leaves of every state are
//!   generated once, when the [`Hypergraph`] is built, instead of on the fly on
//!   every call as upstream. The generation order (and therefore the indices
//!   used by [`Pred`]) is identical; this is a memory/speed trade-off.
//!   `tree_search_hypergraph_number_of_states` builds the axes only, so that
//!   counting the states stays as cheap as upstream.
//! * **Timer.** Upstream shares an `optimizationtools::Timer` through the
//!   parameters; the port exposes a plain `time_limit` in seconds and
//!   [`TreeSearchHypergraphParameters`] is a value type.
//! * **Linear-programming solver.** The upstream
//!   `linear_programming_solver_name` parameter (CLP by default) is not ported:
//!   the column-generation framework only supports HiGHS here.
//! * **No printing / JSON.** The upstream `AlgorithmFormatter` (messages,
//!   JSON output, `new_solution_callback`, `maximum_size_of_the_solution_pool`,
//!   memory limit, `write_json_output`, ...) is not ported; `verbosity_level`
//!   is accepted and ignored. The bounds, solution pool and infeasibility flag
//!   are updated exactly like the upstream formatter does.
//! * **Resource helpers.** `negative_penalty_sum` and `resource_penalty` are
//!   implemented here since `crate::block` only exposes
//!   `compute_resource_consumption` and `resource_feasible`.
//! * **`compute_copies`.** A zero item area yields a zero number of copies
//!   instead of a division by zero (upstream would have undefined behavior).

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use crate::block::{compute_resource_consumption, resource_feasible};
use crate::column_generation::{
    column_generation, Column, ColumnGenerationParameters, LinearTerm, Model, ObjectiveDirection,
    PricingInput, PricingOutput, PricingSolver, Row,
};
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::normal_positions::{compute_normal_positions, compute_raster_points};
use crate::output::Output;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    strictly_greater_resource, Area, BinTypeId, Counter, CutOrientation, CutType, Depth, ItemPos,
    ItemTypeId, Length, Objective, Profit, TrimType,
};

/// Identifier of a state of the hypergraph.
type StateId = i64;

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Parameters //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Parameters of [`tree_search_hypergraph`].
pub struct TreeSearchHypergraphParameters {
    /// Maximum number of states of the hypergraph; the algorithm stops
    /// immediately if the hypergraph has more (negative: no maximum).
    pub maximum_number_of_states: Counter,
    /// Maximum number of elementary operations (negative: no maximum).
    pub maximum_number_of_operations: Counter,
    /// Use the Lagrangian relaxation of the numbers of copies of the item
    /// types for the bounds, with the multipliers of the linear relaxation of
    /// the flow formulation (computed by column generation).
    pub use_lagrangian_relaxation: bool,
    /// Function returning the profit of the best solution known, for example
    /// found by other algorithms running in parallel.
    pub best_known_profit: Box<dyn Fn() -> Profit>,
    /// Time limit in seconds (`f64::INFINITY`: no limit).
    pub time_limit: f64,
    /// Verbosity level.
    pub verbosity_level: i64,
}

impl Default for TreeSearchHypergraphParameters {
    fn default() -> Self {
        TreeSearchHypergraphParameters {
            maximum_number_of_states: -1,
            maximum_number_of_operations: -1,
            use_lagrangian_relaxation: true,
            best_known_profit: Box::new(|| 0.0),
            time_limit: f64::INFINITY,
            verbosity_level: 0,
        }
    }
}

/// Output of [`tree_search_hypergraph`].
pub struct TreeSearchHypergraphOutput<'a> {
    /// Output of the algorithm (solution pool, bounds, ...).
    pub output: Output<'a>,
    /// Number of searches (one for each threshold).
    pub number_of_searches: Counter,
    /// Number of forward labels kept by the last search.
    pub number_of_forward_labels: Counter,
    /// Number of backward labels kept by the last search.
    pub number_of_backward_labels: Counter,
    /// Number of elementary operations.
    pub number_of_operations: Counter,
}

impl<'a> TreeSearchHypergraphOutput<'a> {
    pub fn new(instance: &'a Instance) -> Self {
        TreeSearchHypergraphOutput {
            output: Output::new(instance),
            number_of_searches: 0,
            number_of_forward_labels: 0,
            number_of_backward_labels: 0,
            number_of_operations: 0,
        }
    }
}

impl<'a> Deref for TreeSearchHypergraphOutput<'a> {
    type Target = Output<'a>;

    fn deref(&self) -> &Output<'a> {
        &self.output
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////// Timer ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Elapsed-time timer with an optional limit (upstream
/// `optimizationtools::Timer`).
#[derive(Clone, Copy, Debug)]
struct Timer {
    start: Instant,
    time_limit: f64,
}

impl Timer {
    fn new(time_limit: f64) -> Self {
        Timer {
            start: Instant::now(),
            time_limit,
        }
    }

    fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn remaining(&self) -> f64 {
        if self.time_limit.is_finite() {
            (self.time_limit - self.elapsed()).max(0.0)
        } else {
            f64::INFINITY
        }
    }

    fn needs_to_end(&self) -> bool {
        self.time_limit.is_finite() && self.elapsed() > self.time_limit
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Support ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Return `true` iff the tree search hypergraph algorithm supports the
/// instance: it then finds an optimal solution, and proves it.
///
/// Port of `tree_search_hypergraph_supported`.
pub fn tree_search_hypergraph_supported(instance: &Instance) -> bool {
    if instance.objective() != Objective::Knapsack && instance.objective() != Objective::Feasibility
    {
        return false;
    }
    if instance.number_of_bin_types() != 1 || instance.number_of_bins() != 1 {
        return false;
    }
    let bin_type = instance.bin_type(0);
    if !bin_type.defects.is_empty()
        || !bin_type.fixed_items.is_empty()
        || bin_type.has_soft_left_trim()
        || bin_type.has_soft_bottom_trim()
    {
        return false;
    }
    if instance.number_of_non_empty_stacks() != instance.number_of_item_types() {
        return false;
    }
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        if instance.objective() == Objective::Knapsack && item_type.copies_min > 0 {
            return false;
        }
    }
    let parameters = instance.parameters();
    if parameters.minimum_waste_length != 0
        || parameters.minimum_distance_1_cuts != 0
        || parameters.maximum_distance_1_cuts != -1
        || parameters.minimum_distance_2_cuts != 0
        || parameters.maximum_distance_2_cuts != -1
        || parameters.maximum_number_1_cuts != -1
        || parameters.maximum_number_2_cuts != -1
    {
        return false;
    }
    if !instance.number_of_stages_unlimited() && parameters.cut_type == CutType::Homogenous {
        return false;
    }
    true
}

/// Numbers of copies of the item types, at most the number of copies which fit
/// in the bin; 0 for the item types of non-positive profit with the
/// `Knapsack` objective.
fn compute_copies(instance: &Instance) -> Vec<ItemPos> {
    let bin_type = instance.bin_type(0);
    let usable_width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
    let usable_height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;
    let usable_area = usable_width * usable_height;
    let mut copies = vec![0 as ItemPos; instance.number_of_item_types() as usize];
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let fits = (item_type.rect.w <= usable_width && item_type.rect.h <= usable_height)
            || (!item_type.oriented
                && item_type.rect.h <= usable_width
                && item_type.rect.w <= usable_height);
        let area = item_type.area();
        let maximum_copies = if fits && area > 0 {
            usable_area / area
        } else {
            0
        };
        copies[item_type_id as usize] = item_type.copies.min(maximum_copies).max(0);
        if instance.objective() == Objective::Knapsack && item_type.profit <= 0.0 {
            copies[item_type_id as usize] = 0;
        }
    }
    copies
}

/// Sum, over the bin types, of the magnitude of the negative penalties of
/// their penalized resources (upstream `negative_penalty_sum(instance)`).
fn negative_penalty_sum(instance: &Instance) -> Profit {
    let mut sum = 0.0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let per_bin: Profit = bin_type
            .resources
            .iter()
            .filter(|resource| resource.penalize && resource.penalty < 0.0)
            .map(|resource| -resource.penalty)
            .sum();
        sum += bin_type.copies.max(0) as f64 * per_bin;
    }
    sum
}

/// Penalty of adding `added_consumption` to `consumption` (upstream
/// `resource_penalty`): the sum of the penalties of the penalized resources
/// whose capacity is exceeded for the first time.
fn resource_penalty(
    instance: &Instance,
    bin_type_id: BinTypeId,
    consumption: &[f64],
    added_consumption: &[f64],
) -> Profit {
    let bin_type = instance.bin_type(bin_type_id);
    let mut penalty = 0.0;
    for resource_id in 0..bin_type.number_of_resources() {
        let resource = bin_type.resource(resource_id);
        if !resource.penalize {
            continue;
        }
        let previous_consumption = if consumption.is_empty() {
            0.0
        } else {
            consumption[resource_id as usize]
        };
        if !strictly_greater_resource(previous_consumption, resource.capacity, resource.tolerance)
            && strictly_greater_resource(
                previous_consumption + added_consumption[resource_id as usize],
                resource.capacity,
                resource.tolerance,
            )
        {
            penalty += resource.penalty;
        }
    }
    penalty
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Hypergraph //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// The positions along a dimension of the bin.
#[derive(Clone, Debug, Default)]
struct Axis {
    /// Lengths of the positions, increasing; `real[0]` is 0.
    real: Vec<Length>,
    /// Lengths in which the items can be packed: the real length, except for
    /// the dimension of the bin with a soft trim at its end.
    usable: Vec<Length>,
    /// For each length `l` between 0 and the usable length of the bin, the
    /// index of the largest position not larger than `l`.
    floor: Vec<Counter>,
    /// Index of the dimension of the bin.
    bin: usize,
    /// For each position, the item types (and their rotation) whose dimension
    /// along this axis is this position.
    item_types: Vec<Vec<(ItemTypeId, bool)>>,
}

/// A pattern of a state without cut of the hypergraph: waste, or items.
///
/// With a limited number of stages, a leaf is either a single item filling the
/// state exactly, or, at the last stage, the items separated by the extra cut
/// of the `NonExact` (one item and a waste) and `Roadef2018` (one or two
/// items, and a waste) cut types. With an unlimited number of stages, a leaf
/// is a single item in the bottom left corner of the state, the rest being
/// waste.
#[derive(Clone, Copy, Debug, Default)]
struct Leaf {
    number_of_items: usize,
    item_type_ids: [ItemTypeId; 2],
    rotate: [bool; 2],
}

/// Information about a state of the hypergraph.
#[derive(Clone, Copy, Debug)]
struct StateInfo {
    /// `true` iff the state is the goal gathering the two orientations of the
    /// bin.
    meta: bool,
    /// `true` iff the state is a sub-plate (`N`, or `P` with an unlimited
    /// number of stages).
    node: bool,
    /// Orientation of the cuts of the state (0: vertical, 1: horizontal).
    orientation: usize,
    /// Number of stages left.
    stages: Counter,
    ix: usize,
    iy: usize,
}

impl Default for StateInfo {
    fn default() -> Self {
        StateInfo {
            meta: false,
            node: true,
            orientation: 0,
            stages: 0,
            ix: 0,
            iy: 0,
        }
    }
}

/// Compute the axis of a dimension from the dimensions of the items.
fn compute_axis(
    dimensions: &[Length],
    real_length: Length,
    usable_length: Length,
    cut_thickness: Length,
    staged: bool,
) -> Axis {
    let mut normal_positions = compute_normal_positions(dimensions, usable_length, cut_thickness);
    if !staged {
        normal_positions = compute_raster_points(&normal_positions, usable_length, cut_thickness);
    }
    let positions = normal_positions.positions;
    let floor = normal_positions.floor;
    let mut axis = Axis {
        real: positions.clone(),
        usable: positions,
        bin: floor[usable_length as usize] as usize,
        floor,
        item_types: Vec::new(),
    };
    // With a limited number of stages, the dimension of the bin isn't rounded
    // down.
    if staged && axis.real[axis.bin] != real_length {
        axis.real.push(real_length);
        axis.usable.push(usable_length);
        axis.bin = axis.real.len() - 1;
    }
    axis
}

/// The decision hypergraph of the instance.
struct Hypergraph {
    instance: Instance,
    copies: Vec<ItemPos>,
    cut_thickness: Length,
    staged: bool,
    number_of_stages: Counter,
    cut_type: CutType,
    first_orientation: CutOrientation,
    x_offset: Length,
    y_offset: Length,
    x: Axis,
    y: Axis,
    number_of_cells: StateId,
    number_of_states: StateId,
    goal: StateId,
    hyperarc_sets: Vec<Vec<(StateId, StateId)>>,
    leaf_sets: Vec<Vec<Leaf>>,
}

impl Hypergraph {
    fn new(instance: &Instance, copies: &[ItemPos]) -> Self {
        Hypergraph::new_with_adjacency(instance, copies, true)
    }

    fn new_with_adjacency(instance: &Instance, copies: &[ItemPos], build_adjacency: bool) -> Self {
        let bin_type = instance.bin_type(0);
        let parameters = instance.parameters();
        let cut_thickness = parameters.cut_thickness;
        let staged = !instance.number_of_stages_unlimited();
        let number_of_stages = parameters.number_of_stages;
        let cut_type = parameters.cut_type;

        // The hard trims are cut, the soft trims aren't.
        let x_offset = if bin_type.left_trim_type == TrimType::Hard {
            bin_type.left_trim
        } else {
            0
        };
        let y_offset = if bin_type.bottom_trim_type == TrimType::Hard {
            bin_type.bottom_trim
        } else {
            0
        };
        let real_width = bin_type.rect.w
            - x_offset
            - if bin_type.right_trim_type == TrimType::Hard {
                bin_type.right_trim
            } else {
                0
            };
        let real_height = bin_type.rect.h
            - y_offset
            - if bin_type.top_trim_type == TrimType::Hard {
                bin_type.top_trim
            } else {
                0
            };
        let usable_width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
        let usable_height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;

        let mut widths = Vec::new();
        let mut heights = Vec::new();
        for item_type_id in 0..instance.number_of_item_types() {
            if copies[item_type_id as usize] == 0 {
                continue;
            }
            let item_type = instance.item_type(item_type_id);
            widths.push(item_type.rect.w);
            heights.push(item_type.rect.h);
            if !item_type.oriented {
                widths.push(item_type.rect.h);
                heights.push(item_type.rect.w);
            }
        }
        let mut x = compute_axis(&widths, real_width, usable_width, cut_thickness, staged);
        let mut y = compute_axis(&heights, real_height, usable_height, cut_thickness, staged);

        // The item types of each position.
        x.item_types = vec![Vec::new(); x.real.len()];
        y.item_types = vec![Vec::new(); y.real.len()];
        for item_type_id in 0..instance.number_of_item_types() {
            if copies[item_type_id as usize] == 0 {
                continue;
            }
            let item_type = instance.item_type(item_type_id);
            for rotation in 0..2 {
                let rotate = rotation == 1;
                if rotate && (item_type.oriented || item_type.rect.w == item_type.rect.h) {
                    continue;
                }
                let width = item_type.width(rotate);
                let height = item_type.height(rotate);
                if width > usable_width || height > usable_height {
                    continue;
                }
                let ix = x.floor[width as usize] as usize;
                if x.real[ix] == width {
                    x.item_types[ix].push((item_type_id, rotate));
                }
                let iy = y.floor[height as usize] as usize;
                if y.real[iy] == height {
                    y.item_types[iy].push((item_type_id, rotate));
                }
            }
        }

        let number_of_cells = x.real.len() as StateId * y.real.len() as StateId;
        let (number_of_states, goal, first_orientation) = if staged {
            let first_orientation = parameters.first_stage_orientation;
            let mut number_of_states = 4 * (number_of_stages + 1) * number_of_cells;
            let goal = if first_orientation == CutOrientation::Any {
                let goal = number_of_states;
                number_of_states += 1;
                goal
            } else {
                let orientation = if first_orientation == CutOrientation::Vertical {
                    0
                } else {
                    1
                };
                state_id(
                    true,
                    orientation,
                    number_of_stages,
                    x.bin,
                    y.bin,
                    number_of_cells,
                    x.real.len(),
                )
            };
            (number_of_states, goal, first_orientation)
        } else {
            let number_of_states = number_of_cells;
            let goal = cell_id(x.bin, y.bin, x.real.len());
            (number_of_states, goal, CutOrientation::Vertical)
        };

        let mut hypergraph = Hypergraph {
            instance: instance.clone(),
            copies: copies.to_vec(),
            cut_thickness,
            staged,
            number_of_stages,
            cut_type,
            first_orientation,
            x_offset,
            y_offset,
            x,
            y,
            number_of_cells,
            number_of_states,
            goal,
            hyperarc_sets: Vec::new(),
            leaf_sets: Vec::new(),
        };
        if build_adjacency {
            hypergraph.hyperarc_sets = (0..number_of_states)
                .map(|state_id| hypergraph.compute_hyperarcs(state_id))
                .collect();
            hypergraph.leaf_sets = (0..number_of_states)
                .map(|state_id| hypergraph.compute_leaves(state_id))
                .collect();
        }
        hypergraph
    }

    fn instance(&self) -> &Instance {
        &self.instance
    }

    fn copies(&self) -> &[ItemPos] {
        &self.copies
    }

    fn number_of_states(&self) -> StateId {
        self.number_of_states
    }

    fn goal(&self) -> StateId {
        self.goal
    }

    fn staged(&self) -> bool {
        self.staged
    }

    fn cut_thickness(&self) -> Length {
        self.cut_thickness
    }

    fn x_offset(&self) -> Length {
        self.x_offset
    }

    fn y_offset(&self) -> Length {
        self.y_offset
    }

    fn x(&self) -> &Axis {
        &self.x
    }

    fn y(&self) -> &Axis {
        &self.y
    }

    fn info(&self, state_id: StateId) -> StateInfo {
        let mut info = StateInfo::default();
        if self.staged
            && state_id == self.number_of_states - 1
            && self.first_orientation == CutOrientation::Any
        {
            info.meta = true;
            return info;
        }
        let cell = state_id % self.number_of_cells;
        info.ix = (cell % self.x.real.len() as StateId) as usize;
        info.iy = (cell / self.x.real.len() as StateId) as usize;
        if self.staged {
            let rest = state_id / self.number_of_cells;
            info.orientation = (rest % 2) as usize;
            info.node = ((rest / 2) % 2) == 1;
            info.stages = rest / 4;
        }
        info
    }

    fn cell_id(&self, ix: usize, iy: usize) -> StateId {
        cell_id(ix, iy, self.x.real.len())
    }

    fn id(&self, node: bool, orientation: usize, stages: Counter, ix: usize, iy: usize) -> StateId {
        state_id(
            node,
            orientation,
            stages,
            ix,
            iy,
            self.number_of_cells,
            self.x.real.len(),
        )
    }

    /// Get the hyperarcs of `state_id`, in the order upstream indexes them.
    fn hyperarcs(&self, state_id: StateId) -> &[(StateId, StateId)] {
        &self.hyperarc_sets[state_id as usize]
    }

    /// Get the hyperarc `k` of `state_id`.
    fn hyperarc(&self, state_id: StateId, k: usize) -> (StateId, StateId) {
        self.hyperarc_sets[state_id as usize][k]
    }

    /// Get the leaves of `state_id`, in the order upstream indexes them; the
    /// first one is the waste.
    fn leaves(&self, state_id: StateId) -> &[Leaf] {
        &self.leaf_sets[state_id as usize]
    }

    /// Get the leaf `k` of `state_id`.
    fn leaf(&self, state_id: StateId, k: usize) -> Leaf {
        self.leaf_sets[state_id as usize][k]
    }

    fn compute_hyperarcs(&self, state_id: StateId) -> Vec<(StateId, StateId)> {
        let mut hyperarcs = Vec::new();
        let info = self.info(state_id);
        if info.meta {
            hyperarcs.push((
                self.id(true, 0, self.number_of_stages, self.x.bin, self.y.bin),
                -1,
            ));
            hyperarcs.push((
                self.id(true, 1, self.number_of_stages, self.x.bin, self.y.bin),
                -1,
            ));
            return hyperarcs;
        }
        if !self.staged {
            // A cut whose first part is larger than the rest is dominated by
            // the cut at the rest, whose rest is at least the first part: a
            // larger rectangle has more patterns.
            // Vertical cuts.
            let width = self.x.usable[info.ix];
            for ic in 1..self.x.real.len() {
                let rest = width - self.x.real[ic] - self.cut_thickness;
                if rest <= 0 {
                    break;
                }
                let irest = self.x.floor[rest as usize] as usize;
                if self.x.real[ic] > self.x.real[irest] {
                    break;
                }
                hyperarcs.push((self.cell_id(ic, info.iy), self.cell_id(irest, info.iy)));
            }
            // Horizontal cuts.
            let height = self.y.usable[info.iy];
            for ic in 1..self.y.real.len() {
                let rest = height - self.y.real[ic] - self.cut_thickness;
                if rest <= 0 {
                    break;
                }
                let irest = self.y.floor[rest as usize] as usize;
                if self.y.real[ic] > self.y.real[irest] {
                    break;
                }
                hyperarcs.push((self.cell_id(info.ix, ic), self.cell_id(info.ix, irest)));
            }
            return hyperarcs;
        }
        if info.stages == 0 {
            return hyperarcs;
        }
        if info.node {
            hyperarcs.push((
                self.id(false, info.orientation, info.stages, info.ix, info.iy),
                -1,
            ));
            return hyperarcs;
        }
        // The strips of a part of a sub-plate.
        let (axis, index) = if info.orientation == 0 {
            (&self.x, info.ix)
        } else {
            (&self.y, info.iy)
        };
        let length = axis.usable[index];
        let ic_max = axis.floor[length as usize] as usize;
        for ic in 1..=ic_max {
            // With any orientation of the first stage, a vertical first stage
            // with a single strip identical to the bin is dominated by the
            // horizontal first stage, which saves a stage (the horizontal
            // first stage keeps it, for an item identical to the bin).
            if self.first_orientation == CutOrientation::Any
                && info.orientation == 0
                && info.stages == self.number_of_stages
                && index == axis.bin
                && axis.real[ic] == axis.real[index]
            {
                continue;
            }
            let strip_id = if info.orientation == 0 {
                self.id(true, 1, info.stages - 1, ic, info.iy)
            } else {
                self.id(true, 0, info.stages - 1, info.ix, ic)
            };
            let rest = length - axis.real[ic] - self.cut_thickness;
            let irest = if rest > 0 {
                axis.floor[rest as usize] as usize
            } else {
                0
            };
            if irest == 0 {
                hyperarcs.push((strip_id, -1));
            } else {
                let rest_id = if info.orientation == 0 {
                    self.id(false, 0, info.stages, irest, info.iy)
                } else {
                    self.id(false, 1, info.stages, info.ix, irest)
                };
                hyperarcs.push((strip_id, rest_id));
            }
        }
        hyperarcs
    }

    fn compute_leaves(&self, state_id: StateId) -> Vec<Leaf> {
        let mut leaves = Vec::new();
        let info = self.info(state_id);
        if info.meta {
            return leaves;
        }
        leaves.push(Leaf::default());
        if !self.staged {
            let width = self.x.usable[info.ix];
            let height = self.y.usable[info.iy];
            for item_type_id in 0..self.instance.number_of_item_types() {
                if self.copies[item_type_id as usize] == 0 {
                    continue;
                }
                let item_type = self.instance.item_type(item_type_id);
                for rotation in 0..2 {
                    let rotate = rotation == 1;
                    if rotate && item_type.oriented {
                        continue;
                    }
                    if item_type.width(rotate) <= width && item_type.height(rotate) <= height {
                        leaves.push(Leaf {
                            number_of_items: 1,
                            item_type_ids: [item_type_id, 0],
                            rotate: [rotate, false],
                        });
                        break;
                    }
                }
            }
            return leaves;
        }
        if !info.node {
            return leaves;
        }
        let width = self.x.real[info.ix];
        let height = self.y.real[info.iy];
        // An item filling the sub-plate exactly. The bin itself isn't an item.
        if info.stages < self.number_of_stages {
            for &(item_type_id, rotate) in &self.x.item_types[info.ix] {
                if self.instance.item_type(item_type_id).height(rotate) != height {
                    continue;
                }
                leaves.push(Leaf {
                    number_of_items: 1,
                    item_type_ids: [item_type_id, 0],
                    rotate: [rotate, false],
                });
            }
        }
        // The items separated by the extra cut.
        if info.stages == 0
            && (self.cut_type == CutType::NonExact || self.cut_type == CutType::Roadef2018)
        {
            // The items whose dimension along the other orientation is the
            // dimension of the sub-plate.
            let vertical = info.orientation == 0;
            let items = if vertical {
                &self.y.item_types[info.iy]
            } else {
                &self.x.item_types[info.ix]
            };
            let length = if vertical { width } else { height };
            let usable = if vertical {
                self.x.usable[info.ix]
            } else {
                self.y.usable[info.iy]
            };
            let item_length = |item: &(ItemTypeId, bool)| -> Length {
                let item_type = self.instance.item_type(item.0);
                if vertical {
                    item_type.width(item.1)
                } else {
                    item_type.height(item.1)
                }
            };
            for pos_1 in 0..items.len() {
                let length_1 = item_length(&items[pos_1]);
                if length_1 >= length || length_1 > usable {
                    continue;
                }
                leaves.push(Leaf {
                    number_of_items: 1,
                    item_type_ids: [items[pos_1].0, 0],
                    rotate: [items[pos_1].1, false],
                });
                if self.cut_type != CutType::Roadef2018 {
                    continue;
                }
                for pos_2 in pos_1..items.len() {
                    let length_2 = length_1 + self.cut_thickness + item_length(&items[pos_2]);
                    if length_2 > usable {
                        continue;
                    }
                    leaves.push(Leaf {
                        number_of_items: 2,
                        item_type_ids: [items[pos_1].0, items[pos_2].0],
                        rotate: [items[pos_1].1, items[pos_2].1],
                    });
                }
            }
        }
        leaves
    }
}

fn state_id(
    node: bool,
    orientation: usize,
    stages: Counter,
    ix: usize,
    iy: usize,
    number_of_cells: StateId,
    number_of_x_positions: usize,
) -> StateId {
    ((stages * 4 + (if node { 2 } else { 0 }) + orientation as Counter) * number_of_cells)
        + cell_id(ix, iy, number_of_x_positions)
}

fn cell_id(ix: usize, iy: usize, number_of_x_positions: usize) -> StateId {
    ix as StateId + number_of_x_positions as StateId * iy as StateId
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////// Labels ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// The labels are vectors of numbers of copies of the item types, packed into
/// 64-bit words, with one more bit than needed for the number of copies of
/// each item type. The sum of two labels is computed with an addition of the
/// words, and it is feasible iff adding the complement of the numbers of
/// copies doesn't set any of these extra bits.
struct Encoder {
    words: Vec<usize>,
    shifts: Vec<u32>,
    bits: Vec<u32>,
    remainders: Vec<u64>,
    masks: Vec<u64>,
}

impl Encoder {
    fn new(copies: &[ItemPos]) -> Self {
        let mut encoder = Encoder {
            words: Vec::new(),
            shifts: Vec::new(),
            bits: Vec::new(),
            remainders: Vec::new(),
            masks: Vec::new(),
        };
        let mut offset: u32 = 64;
        for &item_copies in copies {
            let mut bits: u32 = 1;
            while bits < 63 && (1u64 << bits) <= item_copies as u64 {
                bits += 1;
            }
            if offset + bits + 1 > 64 {
                encoder.remainders.push(0);
                encoder.masks.push(0);
                offset = 0;
            }
            let word = encoder.remainders.len() - 1;
            encoder.words.push(word);
            encoder.shifts.push(offset);
            encoder.bits.push(bits);
            encoder.remainders[word] |=
                (((1u64 << bits) - 1).wrapping_sub(item_copies as u64)) << offset;
            encoder.masks[word] |= 1u64 << (offset + bits);
            offset += bits + 1;
        }
        if encoder.remainders.is_empty() {
            encoder.remainders.push(0);
            encoder.masks.push(0);
        }
        encoder
    }

    fn number_of_words(&self) -> usize {
        self.remainders.len()
    }

    /// Add item type `item_type_id` to a label; return `false` if infeasible.
    fn add_item(&self, label: &mut [u64], item_type_id: ItemTypeId) -> bool {
        let word = self.words[item_type_id as usize];
        let value = label[word] + (1u64 << self.shifts[item_type_id as usize]);
        if (value + self.remainders[word]) & self.masks[word] != 0 {
            return false;
        }
        label[word] = value;
        true
    }

    /// `out = label_1 + label_2`; return `false` if infeasible.
    fn add(&self, label_1: &[u64], label_2: &[u64], out: &mut [u64]) -> bool {
        for word in 0..self.number_of_words() {
            let value = label_1[word] + label_2[word];
            if (value + self.remainders[word]) & self.masks[word] != 0 {
                return false;
            }
            out[word] = value;
        }
        true
    }

    fn get(&self, label: &[u64], item_type_id: ItemTypeId) -> ItemPos {
        let word = self.words[item_type_id as usize];
        let shift = self.shifts[item_type_id as usize];
        let bits = self.bits[item_type_id as usize];
        ((label[word] >> shift) & ((1u64 << bits) - 1)) as ItemPos
    }
}

/// The origin of a label.
///
/// For a forward label: `a` is the index of the hyperarc (`a >= 0`) or of the
/// leaf (`-1 - a`) which produced it, `b` and `c` the indices of the labels of
/// its sources.
///
/// For a backward label: `a` is the target of the hyperarc which produced it
/// (`-1` for the empty backward label of the goal), `b` the index of the
/// hyperarc among the hyperarcs of `a`, `c` the position of the state among
/// the sources of the hyperarc, `d` the index of the backward label of the
/// target and `e` the index of the forward label of the other source (`-1`
/// for a hyperarc with a single source).
#[derive(Clone, Copy, Debug)]
struct Pred {
    a: i32,
    b: i32,
    c: i32,
    d: i32,
    e: i32,
}

impl Default for Pred {
    fn default() -> Self {
        Pred {
            a: -1,
            b: -1,
            c: -1,
            d: -1,
            e: -1,
        }
    }
}

/// Labels sorted by decreasing profit.
#[derive(Clone, Debug, Default)]
struct LabelSet {
    number_of_words: usize,
    words: Vec<u64>,
    profits: Vec<Profit>,
    preds: Vec<Pred>,
}

impl LabelSet {
    fn size(&self) -> usize {
        self.profits.len()
    }

    fn label(&self, pos: usize) -> &[u64] {
        let start = pos * self.number_of_words;
        &self.words[start..start + self.number_of_words]
    }
}

/// A set of labels without duplicates.
struct LabelTable {
    number_of_words: usize,
    words: Vec<u64>,
    profits: Vec<Profit>,
    preds: Vec<Pred>,
    buckets: Vec<i32>,
}

impl LabelTable {
    fn new(number_of_words: usize) -> Self {
        LabelTable {
            number_of_words,
            words: Vec::new(),
            profits: Vec::new(),
            preds: Vec::new(),
            buckets: vec![-1; 16],
        }
    }

    fn size(&self) -> usize {
        self.profits.len()
    }

    /// Insert a label; return `false` if it was already in the table.
    fn insert(&mut self, label: &[u64], profit: Profit, pred: Pred) -> bool {
        if 2 * (self.size() + 1) > self.buckets.len() {
            self.rehash(2 * self.buckets.len());
        }
        let mask = self.buckets.len() as u64 - 1;
        let mut bucket = (self.hash(label) & mask) as usize;
        loop {
            let pos = self.buckets[bucket];
            if pos == -1 {
                break;
            }
            let start = pos as usize * self.number_of_words;
            if self.words[start..start + self.number_of_words] == *label {
                return false;
            }
            bucket = (bucket + 1) & mask as usize;
        }
        let pos = self.size();
        self.buckets[bucket] = pos as i32;
        self.words.extend_from_slice(label);
        self.profits.push(profit);
        self.preds.push(pred);
        true
    }

    /// Return the labels sorted by decreasing profit, and clear the table.
    fn extract(&mut self) -> LabelSet {
        let mut order: Vec<usize> = (0..self.size()).collect();
        order.sort_unstable_by(|&pos_1, &pos_2| {
            self.profits[pos_2]
                .partial_cmp(&self.profits[pos_1])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut label_set = LabelSet {
            number_of_words: self.number_of_words,
            words: Vec::with_capacity(self.words.len()),
            profits: Vec::with_capacity(self.size()),
            preds: Vec::with_capacity(self.size()),
        };
        for pos in order {
            let start = pos * self.number_of_words;
            label_set
                .words
                .extend_from_slice(&self.words[start..start + self.number_of_words]);
            label_set.profits.push(self.profits[pos]);
            label_set.preds.push(self.preds[pos]);
        }
        self.clear();
        label_set
    }

    fn clear(&mut self) {
        self.words.clear();
        self.profits.clear();
        self.preds.clear();
        if self.buckets.len() > 16 {
            self.buckets = vec![-1; 16];
        } else {
            self.buckets.fill(-1);
        }
    }

    fn hash(&self, label: &[u64]) -> u64 {
        let mut h: u64 = 0x9E37_79B9_7F4A_7C15;
        for &word in label {
            let mut z = word.wrapping_add(h);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            h = z ^ (z >> 31);
        }
        h
    }

    fn rehash(&mut self, number_of_buckets: usize) {
        self.buckets = vec![-1; number_of_buckets];
        let mask = number_of_buckets as u64 - 1;
        for pos in 0..self.size() {
            let start = pos * self.number_of_words;
            let mut bucket =
                (self.hash(&self.words[start..start + self.number_of_words]) & mask) as usize;
            while self.buckets[bucket] != -1 {
                bucket = (bucket + 1) & mask as usize;
            }
            self.buckets[bucket] = pos as i32;
        }
    }
}

/// Work of the algorithm: its number of elementary operations, the pairs of
/// labels considered by `merge` (for each label of the first set, the number
/// of labels of the second set) and the leaves and hyperarcs considered by the
/// dynamic programming algorithms computing the bounds.
#[derive(Clone)]
struct Work {
    number_of_operations: Rc<Cell<Counter>>,
    maximum_number_of_operations: Counter,
}

impl Work {
    fn new() -> Self {
        Work {
            number_of_operations: Rc::new(Cell::new(0)),
            maximum_number_of_operations: -1,
        }
    }

    fn add(&self, number_of_operations: Counter) {
        self.number_of_operations
            .set(self.number_of_operations.get() + number_of_operations);
    }

    fn value(&self) -> Counter {
        self.number_of_operations.get()
    }

    fn exceeded(&self) -> bool {
        self.maximum_number_of_operations >= 0
            && self.number_of_operations.get() > self.maximum_number_of_operations
    }
}

/// Call `function(pos_1, pos_2, profit, out)` for each pair of labels of
/// `label_set_1` and `label_set_2` whose sum is feasible and whose profit is
/// at least `threshold`; the sum is written in `out`.
///
/// Return `false` if interrupted by the timer or by the maximum work.
#[allow(clippy::too_many_arguments)]
fn merge<Function>(
    encoder: &Encoder,
    work: &Work,
    label_set_1: &LabelSet,
    label_set_2: &LabelSet,
    threshold: Profit,
    out: &mut [u64],
    timer: &Timer,
    mut function: Function,
) -> bool
where
    Function: FnMut(usize, usize, Profit, &[u64]),
{
    if label_set_1.size() == 0 || label_set_2.size() == 0 {
        return true;
    }
    let profit_2_max = label_set_2.profits[0];
    // Number of pairs enumerated since the last timer check: the timer is
    // checked inside the inner loop, since a single label set can be large
    // enough for one inner loop to last seconds.
    let mut number_of_pairs = 0usize;
    for pos_1 in 0..label_set_1.size() {
        let profit_1 = label_set_1.profits[pos_1];
        if profit_1 + profit_2_max < threshold {
            break;
        }
        let label_1 = label_set_1.label(pos_1);
        for pos_2 in 0..label_set_2.size() {
            let profit = profit_1 + label_set_2.profits[pos_2];
            if profit < threshold {
                break;
            }
            if encoder.add(label_1, label_set_2.label(pos_2), out) {
                function(pos_1, pos_2, profit, out);
            }
            number_of_pairs += 1;
            if number_of_pairs >= (1 << 16) {
                if timer.needs_to_end() {
                    return false;
                }
                number_of_pairs = 0;
            }
        }
        work.add(label_set_2.size() as Counter);
        if work.exceeded() {
            return false;
        }
    }
    true
}
////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Dynamic programs ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Profit of a leaf, with the reduced profits of the item types.
fn leaf_profit(reduced_profits: &[Profit], leaf: &Leaf) -> Profit {
    let mut profit = 0.0;
    for &item_type_id in &leaf.item_type_ids[..leaf.number_of_items] {
        profit += reduced_profits[item_type_id as usize];
    }
    profit
}

fn encode_leaf(encoder: &Encoder, leaf: &Leaf, label: &mut [u64]) -> bool {
    label.fill(0);
    for &item_type_id in &leaf.item_type_ids[..leaf.number_of_items] {
        if !encoder.add_item(label, item_type_id) {
            return false;
        }
    }
    true
}

/// Compute the best reduced profit of a pattern of each state, the numbers of
/// copies of the item types being ignored.
///
/// Return `false` if interrupted.
fn compute_dp(
    hypergraph: &Hypergraph,
    reduced_profits: &[Profit],
    dp: &mut Vec<Profit>,
    work: &Work,
    timer: &Timer,
) -> bool {
    let number_of_states = hypergraph.number_of_states();
    *dp = vec![0.0; number_of_states as usize];
    let mut number_of_operations: Counter = 0;
    for state_id in 0..number_of_states {
        if state_id % 1024 == 0 {
            work.add(number_of_operations);
            number_of_operations = 0;
            if work.exceeded() || timer.needs_to_end() {
                return false;
            }
        }
        let mut value: Profit = 0.0;
        for leaf in hypergraph.leaves(state_id) {
            value = value.max(leaf_profit(reduced_profits, leaf));
            number_of_operations += 1;
        }
        for &(s1, s2) in hypergraph.hyperarcs(state_id) {
            value = value.max(dp[s1 as usize] + if s2 >= 0 { dp[s2 as usize] } else { 0.0 });
            number_of_operations += 1;
        }
        dp[state_id as usize] = value;
    }
    work.add(number_of_operations);
    !work.exceeded()
}

/// Compute the best reduced profit of a completion of a pattern of each
/// state into a pattern of the bin, once `dp` is computed.
///
/// Return `false` if interrupted.
fn compute_rdp(
    hypergraph: &Hypergraph,
    dp: &[Profit],
    rdp: &mut Vec<Profit>,
    work: &Work,
    timer: &Timer,
) -> bool {
    let number_of_states = hypergraph.number_of_states();
    *rdp = vec![f64::NEG_INFINITY; number_of_states as usize];
    rdp[hypergraph.goal() as usize] = 0.0;
    let mut number_of_operations: Counter = 0;
    for state_id in (0..number_of_states).rev() {
        if state_id % 1024 == 0 {
            work.add(number_of_operations);
            number_of_operations = 0;
            if work.exceeded() || timer.needs_to_end() {
                return false;
            }
        }
        let value = rdp[state_id as usize];
        if value == f64::NEG_INFINITY {
            continue;
        }
        for &(s1, s2) in hypergraph.hyperarcs(state_id) {
            rdp[s1 as usize] =
                rdp[s1 as usize].max(value + if s2 >= 0 { dp[s2 as usize] } else { 0.0 });
            if s2 >= 0 {
                rdp[s2 as usize] = rdp[s2 as usize].max(value + dp[s1 as usize]);
            }
            number_of_operations += 1;
        }
    }
    work.add(number_of_operations);
    !work.exceeded()
}

/// The numbers of copies of the item types of a pattern of the bin whose
/// reduced profit is `dp` of the goal (the numbers of copies of the item types
/// being ignored).
fn compute_dp_pattern(
    hypergraph: &Hypergraph,
    reduced_profits: &[Profit],
    dp: &[Profit],
) -> Vec<ItemPos> {
    let number_of_item_types = hypergraph.instance().number_of_item_types() as usize;
    let mut pattern = vec![0 as ItemPos; number_of_item_types];
    let mut stack = vec![hypergraph.goal()];
    while let Some(state_id) = stack.pop() {
        let value = dp[state_id as usize];
        let mut found = false;
        for leaf in hypergraph.leaves(state_id) {
            if found {
                break;
            }
            if leaf_profit(reduced_profits, leaf) != value {
                continue;
            }
            for pos in 0..leaf.number_of_items {
                pattern[leaf.item_type_ids[pos] as usize] += 1;
            }
            found = true;
        }
        if found {
            continue;
        }
        for &(s1, s2) in hypergraph.hyperarcs(state_id) {
            if found {
                break;
            }
            if (dp[s1 as usize] + if s2 >= 0 { dp[s2 as usize] } else { 0.0 }) != value {
                continue;
            }
            stack.push(s1);
            if s2 >= 0 {
                stack.push(s2);
            }
            found = true;
        }
    }
    pattern
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////// Data /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

struct TreeSearchHypergraphData {
    hypergraph: Rc<Hypergraph>,
    /// Work of the algorithm, see `Work`.
    work: Work,
    /// `true` iff the resources of the bin are taken into account in the
    /// profits of the patterns, see `update_best`.
    use_resources: bool,
    /// `true` iff the penalties of the penalized resources are subtracted from
    /// the profits of the patterns.
    use_penalties: bool,
    /// Maximum increase of the profit of a pattern by the penalized resources
    /// with a negative penalty.
    negative_penalties: Profit,
    encoder: Encoder,
    /// Profits of the item types.
    profits: Vec<Profit>,
    /// Reduced profits of the item types: their profits minus the multipliers
    /// of the Lagrangian relaxation of their numbers of copies.
    reduced_profits: Vec<Profit>,
    /// Constant of the Lagrangian relaxation.
    lagrangian_constant: Profit,
    /// For each state, the best reduced profit of a pattern of the state.
    dp: Vec<Profit>,
    /// For each state, the best reduced profit of a completion of a pattern of
    /// the state into a pattern of the bin.
    rdp: Vec<Profit>,
    /// For each state, the index of its set of forward labels (-1 if empty).
    forward: Vec<i32>,
    /// For each state, the index of its set of backward labels (-1 if empty).
    backward: Vec<i32>,
    forward_sets: Vec<LabelSet>,
    backward_sets: Vec<LabelSet>,
    /// The set containing only the empty label.
    zero: LabelSet,
    /// The empty set.
    empty: LabelSet,
}

impl TreeSearchHypergraphData {
    fn new(hypergraph: Rc<Hypergraph>, profits: Vec<Profit>) -> Self {
        let encoder = Encoder::new(hypergraph.copies());
        let number_of_words = encoder.number_of_words();
        let number_of_states = hypergraph.number_of_states() as usize;
        let zero = LabelSet {
            number_of_words,
            words: vec![0; number_of_words],
            profits: vec![0.0],
            preds: vec![Pred::default()],
        };
        let reduced_profits = profits.clone();
        TreeSearchHypergraphData {
            hypergraph,
            work: Work::new(),
            use_resources: false,
            use_penalties: false,
            negative_penalties: 0.0,
            encoder,
            profits,
            reduced_profits,
            lagrangian_constant: 0.0,
            dp: vec![0.0; number_of_states],
            rdp: vec![f64::NEG_INFINITY; number_of_states],
            forward: vec![-1; number_of_states],
            backward: vec![-1; number_of_states],
            forward_sets: Vec::new(),
            backward_sets: Vec::new(),
            zero,
            empty: LabelSet::default(),
        }
    }

    fn copies(&self) -> &[ItemPos] {
        self.hypergraph.copies()
    }
}

fn forward_set(data: &TreeSearchHypergraphData, state_id: StateId) -> &LabelSet {
    let index = data.forward[state_id as usize];
    if index == -1 {
        &data.empty
    } else {
        &data.forward_sets[index as usize]
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////// Lagrangian multipliers /////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Result of the pricing solver, shared with the caller of the column
/// generation.
struct PricingState {
    /// Best bound found.
    bound: Profit,
    /// Multipliers of the best bound found (empty if none).
    multipliers: Vec<Profit>,
}

/// Pricing solver of the linear relaxation of the flow formulation of the
/// hypergraph (Léonard and Clautiaux, 2026):
///   max sum_p profit(p) x_p
///   sum_p n_i(p) x_p <= copies_i    for each item type i (dual: lambda_i)
///   sum_p x_p <= 1                                       (dual: mu)
/// where `p` ranges over the patterns of the bin with any number of copies of
/// the item types. The pricing problem is the dynamic program `dp` with the
/// reduced profits `profit_i - lambda_i`.
struct TreeSearchHypergraphPricingSolver {
    hypergraph: Rc<Hypergraph>,
    profits: Vec<Profit>,
    reduced_profits: Vec<Profit>,
    dp: Vec<Profit>,
    work: Work,
    timer: Timer,
    state: Rc<RefCell<PricingState>>,
}

impl PricingSolver for TreeSearchHypergraphPricingSolver {
    fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput> {
        let number_of_item_types = self.hypergraph.instance().number_of_item_types() as usize;
        let mut output = PricingOutput::default();
        let mut multipliers = vec![0.0; number_of_item_types];
        let mut lagrangian_constant = 0.0;
        for (item_type_id, multiplier) in multipliers.iter_mut().enumerate() {
            *multiplier = input.duals[item_type_id].max(0.0);
            self.reduced_profits[item_type_id] = (if input.solve_feasibility {
                0.0
            } else {
                self.profits[item_type_id]
            }) - *multiplier;
            lagrangian_constant += *multiplier * self.hypergraph.copies()[item_type_id] as f64;
        }
        if !compute_dp(
            &self.hypergraph,
            &self.reduced_profits,
            &mut self.dp,
            &self.work,
            &self.timer,
        ) {
            return Ok(output);
        }
        let goal = self.hypergraph.goal();
        let value = self.dp[goal as usize];
        output.overcost = value - input.duals[number_of_item_types];
        {
            let mut state = self.state.borrow_mut();
            if !input.solve_feasibility && value + lagrangian_constant < state.bound {
                state.bound = value + lagrangian_constant;
                state.multipliers = multipliers.clone();
            }
        }
        if output.overcost <= 1e-9 * value.abs().max(1.0) {
            return Ok(output);
        }

        let pattern = compute_dp_pattern(&self.hypergraph, &self.reduced_profits, &self.dp);
        let mut column = Column::new_continuous(0.0);
        for (item_type_id, &count) in pattern.iter().enumerate() {
            if count == 0 {
                continue;
            }
            column.objective_coefficient += count as f64 * self.profits[item_type_id];
            column
                .elements
                .push(LinearTerm::new(item_type_id as i64, count as f64));
        }
        column
            .elements
            .push(LinearTerm::new(number_of_item_types as i64, 1.0));
        output.columns.push(Arc::new(column));
        Ok(output)
    }
}

/// Compute the multipliers of the Lagrangian relaxation of the numbers of
/// copies from the linear relaxation of the flow formulation, and set the
/// reduced profits and the Lagrangian constant accordingly. Without
/// multipliers (if interrupted), the reduced profits are the profits.
fn compute_multipliers(data: &mut TreeSearchHypergraphData, timer: &Timer) -> Result<()> {
    let number_of_item_types = data.hypergraph.instance().number_of_item_types() as usize;
    let bin_type = data.hypergraph.instance().bin_type(0);
    let area = (bin_type.rect.w - bin_type.left_trim - bin_type.right_trim) as Area
        * (bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim) as Area;

    let mut model = Model::new(ObjectiveDirection::Maximize);
    for item_type_id in 0..number_of_item_types {
        let item_area = data
            .hypergraph
            .instance()
            .item_type(item_type_id as ItemTypeId)
            .area();
        let coefficient_upper_bound = if item_area > 0 {
            (area / item_area) as f64
        } else {
            0.0
        };
        model.add_row(
            Row::new(0.0, data.copies()[item_type_id] as f64)
                .with_coefficient_bounds(0.0, coefficient_upper_bound),
        );
    }
    model.add_row(Row::new(0.0, 1.0).with_coefficient_bounds(0.0, 1.0));

    let state = Rc::new(RefCell::new(PricingState {
        bound: f64::INFINITY,
        multipliers: Vec::new(),
    }));
    let pricing_solver = TreeSearchHypergraphPricingSolver {
        hypergraph: data.hypergraph.clone(),
        profits: data.profits.clone(),
        reduced_profits: data.profits.clone(),
        dp: vec![0.0; data.hypergraph.number_of_states() as usize],
        work: data.work.clone(),
        timer: *timer,
        state: state.clone(),
    };
    model.set_pricing_solver(Box::new(pricing_solver));

    let mut parameters = ColumnGenerationParameters::default();
    parameters.base.verbosity_level = 0;
    parameters.base.time_limit = timer.remaining();
    let _ = column_generation(&mut model, &parameters)?;

    data.lagrangian_constant = 0.0;
    let state = state.borrow();
    if state.multipliers.is_empty() {
        data.reduced_profits = data.profits.clone();
        return Ok(());
    }
    data.reduced_profits = vec![0.0; number_of_item_types];
    for item_type_id in 0..number_of_item_types {
        let multiplier = state.multipliers[item_type_id];
        data.reduced_profits[item_type_id] = data.profits[item_type_id] - multiplier;
        data.lagrangian_constant += multiplier * data.copies()[item_type_id] as f64;
    }
    Ok(())
}
////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// Bidirectional search //////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A node of the tree of a pattern: a state, and the hyperarc (`choice >= 0`)
/// or the leaf (`-1 - choice`) which decomposes it.
#[derive(Clone, Copy, Debug)]
struct TreeNode {
    state_id: StateId,
    choice: i32,
    children: [i32; 2],
}

impl Default for TreeNode {
    fn default() -> Self {
        TreeNode {
            state_id: 0,
            choice: -1,
            children: [-1, -1],
        }
    }
}

/// The best pattern found by the merge phase.
struct Best {
    /// Target of the hyperarc, or state of the leaf.
    state_id: StateId,
    /// Hyperarc (`choice >= 0`) or leaf (`-1 - choice`).
    choice: i32,
    /// Indices of the forward labels of the sources of the hyperarc.
    forward_pos_1: i32,
    forward_pos_2: i32,
    /// Index of the backward label of the state.
    backward_pos: i32,
    /// Profit (not reduced).
    profit: Profit,
}

impl Default for Best {
    fn default() -> Self {
        Best {
            state_id: -1,
            choice: -1,
            forward_pos_1: -1,
            forward_pos_2: -1,
            backward_pos: -1,
            profit: f64::NEG_INFINITY,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_best(
    data: &TreeSearchHypergraphData,
    best: &mut Best,
    label: &[u64],
    state_id: StateId,
    choice: i32,
    forward_pos_1: i32,
    forward_pos_2: i32,
    backward_pos: i32,
) {
    let number_of_item_types = data.hypergraph.instance().number_of_item_types();
    let mut profit = 0.0;
    for item_type_id in 0..number_of_item_types {
        profit +=
            data.encoder.get(label, item_type_id) as f64 * data.profits[item_type_id as usize];
    }
    if profit + data.negative_penalties <= best.profit {
        return;
    }
    if data.use_resources {
        // The patterns which exceed the capacity of a resource which is not
        // penalized are skipped, and the penalties of the penalized ones are
        // subtracted from the profit, as in the solutions.
        let mut item_copies: Vec<(ItemTypeId, ItemPos)> = Vec::new();
        for item_type_id in 0..number_of_item_types {
            let number_of_copies = data.encoder.get(label, item_type_id);
            if number_of_copies > 0 {
                item_copies.push((item_type_id, number_of_copies));
            }
        }
        let instance = data.hypergraph.instance();
        let resource_consumption = compute_resource_consumption(instance, 0, &item_copies);
        if !resource_feasible(instance, 0, &[], &resource_consumption) {
            return;
        }
        if data.use_penalties {
            profit -= resource_penalty(instance, 0, &[], &resource_consumption);
            if profit <= best.profit {
                return;
            }
        }
    }
    best.state_id = state_id;
    best.choice = choice;
    best.forward_pos_1 = forward_pos_1;
    best.forward_pos_2 = forward_pos_2;
    best.backward_pos = backward_pos;
    best.profit = profit;
}

/// Add the tree of a forward label; return its root.
fn expand_forward(
    data: &TreeSearchHypergraphData,
    tree: &mut Vec<TreeNode>,
    state_id: StateId,
    pos: i32,
) -> i32 {
    let pred = data.forward_sets[data.forward[state_id as usize] as usize].preds[pos as usize];
    let mut node = TreeNode {
        state_id,
        choice: pred.a,
        children: [-1, -1],
    };
    if pred.a >= 0 {
        let (s1, s2) = data.hypergraph.hyperarc(state_id, pred.a as usize);
        node.children[0] = expand_forward(data, tree, s1, pred.b);
        if s2 >= 0 {
            node.children[1] = expand_forward(data, tree, s2, pred.c);
        }
    }
    let node_id = tree.len() as i32;
    tree.push(node);
    node_id
}

/// Add the tree of a backward label; return its root and the node of the state
/// of the label (the hole of the tree).
fn expand_backward(
    data: &TreeSearchHypergraphData,
    tree: &mut Vec<TreeNode>,
    state_id: StateId,
    pos: i32,
) -> (i32, i32) {
    let pred = data.backward_sets[data.backward[state_id as usize] as usize].preds[pos as usize];
    if pred.a == -1 {
        let node_id = tree.len() as i32;
        tree.push(TreeNode {
            state_id,
            choice: -1,
            children: [-1, -1],
        });
        return (node_id, node_id);
    }
    let target_id = pred.a as StateId;
    let (root, target_node_id) = expand_backward(data, tree, target_id, pred.d);
    tree[target_node_id as usize].choice = pred.b;
    let (s1, s2) = data.hypergraph.hyperarc(target_id, pred.b as usize);
    let node_id = tree.len() as i32;
    tree.push(TreeNode {
        state_id,
        choice: -1,
        children: [-1, -1],
    });
    tree[target_node_id as usize].children[pred.c as usize] = node_id;
    if pred.e >= 0 {
        let other = if pred.c == 0 { s2 } else { s1 };
        let other_node_id = expand_forward(data, tree, other, pred.e);
        tree[target_node_id as usize].children[1 - pred.c as usize] = other_node_id;
    }
    (root, node_id)
}

#[derive(Default)]
struct SearchOutput {
    /// `true` iff the search was interrupted by the time limit.
    interrupted: bool,
    /// `true` iff a pattern was found.
    found: bool,
    /// Profit (not reduced) of the best pattern found.
    profit: Profit,
    /// Tree of the best pattern found; its root is the first node.
    tree: Vec<TreeNode>,
    number_of_forward_labels: Counter,
    number_of_backward_labels: Counter,
}

/// Forward pass: the forward labels of the states, in topological order, with
/// a reduced profit at least `(threshold + dp - rdp) / 2`.
///
/// Return `false` if interrupted.
fn forward_pass(
    data: &mut TreeSearchHypergraphData,
    threshold: Profit,
    timer: &Timer,
    output: &mut SearchOutput,
) -> bool {
    let number_of_states = data.hypergraph.number_of_states();
    let number_of_words = data.encoder.number_of_words();
    let mut buffer = vec![0u64; number_of_words];
    let mut table = LabelTable::new(number_of_words);
    for state_id in 0..number_of_states {
        if state_id % 64 == 0 && timer.needs_to_end() {
            return false;
        }
        if data.rdp[state_id as usize] == f64::NEG_INFINITY
            || data.dp[state_id as usize] + data.rdp[state_id as usize] < threshold
        {
            continue;
        }
        let state_threshold =
            (threshold + data.dp[state_id as usize] - data.rdp[state_id as usize]) / 2.0;
        for (k, leaf) in data.hypergraph.leaves(state_id).iter().enumerate() {
            if !encode_leaf(&data.encoder, leaf, &mut buffer) {
                continue;
            }
            let profit = leaf_profit(&data.reduced_profits, leaf);
            if profit < state_threshold {
                continue;
            }
            table.insert(
                &buffer,
                profit,
                Pred {
                    a: -1 - k as i32,
                    ..Default::default()
                },
            );
        }
        let mut interrupted = false;
        for (k, &(s1, s2)) in data.hypergraph.hyperarcs(state_id).iter().enumerate() {
            if interrupted
                || (data.dp[s1 as usize] + if s2 >= 0 { data.dp[s2 as usize] } else { 0.0 })
                    < state_threshold
            {
                continue;
            }
            let set_1 = forward_set(data, s1);
            let set_2 = if s2 >= 0 {
                forward_set(data, s2)
            } else {
                &data.zero
            };
            let ok = merge(
                &data.encoder,
                &data.work,
                set_1,
                set_2,
                state_threshold,
                &mut buffer,
                timer,
                |pos_1, pos_2, profit, label| {
                    table.insert(
                        label,
                        profit,
                        Pred {
                            a: k as i32,
                            b: pos_1 as i32,
                            c: pos_2 as i32,
                            d: -1,
                            e: -1,
                        },
                    );
                },
            );
            interrupted = !ok;
        }
        if interrupted {
            return false;
        }
        if table.size() > 0 {
            output.number_of_forward_labels += table.size() as Counter;
            data.forward[state_id as usize] = data.forward_sets.len() as i32;
            data.forward_sets.push(table.extract());
        }
    }
    true
}

/// Backward pass: the backward labels of the states, in reverse topological
/// order, with a reduced profit at least `(threshold + rdp - dp) / 2`. The
/// backward labels of a state are pushed when the targets of its hyperarcs are
/// processed, so they are complete when it is processed.
///
/// Return `false` if interrupted.
fn backward_pass(
    data: &mut TreeSearchHypergraphData,
    threshold: Profit,
    timer: &Timer,
    output: &mut SearchOutput,
) -> bool {
    let number_of_states = data.hypergraph.number_of_states();
    let number_of_words = data.encoder.number_of_words();
    let mut buffer = vec![0u64; number_of_words];
    let mut tables = vec![-1i32; number_of_states as usize];
    let mut table_pool: Vec<LabelTable> = Vec::new();
    let mut free_tables: Vec<i32> = Vec::new();
    let goal = data.hypergraph.goal();
    if (threshold + data.rdp[goal as usize] - data.dp[goal as usize]) / 2.0 <= 0.0 {
        data.backward[goal as usize] = data.backward_sets.len() as i32;
        data.backward_sets.push(data.zero.clone());
    }
    for state_id in (0..number_of_states).rev() {
        if state_id % 64 == 0 && timer.needs_to_end() {
            return false;
        }
        if tables[state_id as usize] != -1 {
            let table_id = tables[state_id as usize] as usize;
            if table_pool[table_id].size() > 0 {
                output.number_of_backward_labels += table_pool[table_id].size() as Counter;
                data.backward[state_id as usize] = data.backward_sets.len() as i32;
                data.backward_sets.push(table_pool[table_id].extract());
            }
            free_tables.push(tables[state_id as usize]);
            tables[state_id as usize] = -1;
        }
        if data.backward[state_id as usize] == -1 {
            continue;
        }
        let backward_labels = &data.backward_sets[data.backward[state_id as usize] as usize];
        let rdp_target = data.rdp[state_id as usize];
        let mut interrupted = false;
        for (k, &(s1, s2)) in data.hypergraph.hyperarcs(state_id).iter().enumerate() {
            for pos in 0..2usize {
                if interrupted {
                    break;
                }
                let source = if pos == 0 { s1 } else { s2 };
                let other = if pos == 0 { s2 } else { s1 };
                if source < 0 || (pos == 1 && s1 == s2) {
                    continue;
                }
                let source_threshold =
                    (threshold + data.rdp[source as usize] - data.dp[source as usize]) / 2.0;
                if (rdp_target
                    + if other >= 0 {
                        data.dp[other as usize]
                    } else {
                        0.0
                    })
                    < source_threshold
                {
                    continue;
                }
                let other_labels = if other >= 0 {
                    forward_set(data, other)
                } else {
                    &data.zero
                };
                if other_labels.size() == 0 {
                    continue;
                }
                if tables[source as usize] == -1 {
                    if free_tables.is_empty() {
                        tables[source as usize] = table_pool.len() as i32;
                        table_pool.push(LabelTable::new(number_of_words));
                    } else {
                        tables[source as usize] = free_tables.pop().unwrap();
                    }
                }
                let table_id = tables[source as usize] as usize;
                let source_table = &mut table_pool[table_id];
                let ok = merge(
                    &data.encoder,
                    &data.work,
                    backward_labels,
                    other_labels,
                    source_threshold,
                    &mut buffer,
                    timer,
                    |pos_1, pos_2, profit, label| {
                        source_table.insert(
                            label,
                            profit,
                            Pred {
                                a: state_id as i32,
                                b: k as i32,
                                c: pos as i32,
                                d: pos_1 as i32,
                                e: if other >= 0 { pos_2 as i32 } else { -1 },
                            },
                        );
                    },
                );
                interrupted = !ok;
            }
        }
        if interrupted {
            return false;
        }
    }
    true
}

/// The set of labels merged last at a hyperarc: the largest one among the
/// forward labels of its sources and the backward labels of its target (0 and
/// 1: the sources, 2: the target).
fn last_set(
    forward_set_1: &LabelSet,
    forward_set_2: &LabelSet,
    backward_labels: &LabelSet,
) -> usize {
    if backward_labels.size() >= forward_set_1.size()
        && backward_labels.size() >= forward_set_2.size()
    {
        return 2;
    }
    if forward_set_1.size() >= forward_set_2.size() {
        0
    } else {
        1
    }
}

/// Merge phase: for each hyperarc, the forward labels of its sources and the
/// backward labels of its target; for each leaf, the backward labels of its
/// state.
///
/// Return `false` if interrupted.
fn merge_phase(
    data: &TreeSearchHypergraphData,
    threshold: Profit,
    timer: &Timer,
    best: &mut Best,
) -> bool {
    let number_of_states = data.hypergraph.number_of_states();
    let number_of_words = data.encoder.number_of_words();
    let mut buffer = vec![0u64; number_of_words];
    let mut leaf_label = vec![0u64; number_of_words];
    let mut target_table = LabelTable::new(number_of_words);
    let mut tables = vec![-1i32; number_of_states as usize];
    let mut table_pool: Vec<LabelTable> = Vec::new();
    let mut free_tables: Vec<i32> = Vec::new();
    for state_id in (0..number_of_states).rev() {
        if state_id % 64 == 0 && timer.needs_to_end() {
            return false;
        }

        // The hyperarcs whose largest set is the set of forward labels of this
        // state.
        if tables[state_id as usize] != -1 {
            let table_id = tables[state_id as usize] as usize;
            let source_labels = table_pool[table_id].extract();
            free_tables.push(tables[state_id as usize]);
            tables[state_id as usize] = -1;
            let forward_labels = forward_set(data, state_id);
            let ok = merge(
                &data.encoder,
                &data.work,
                &source_labels,
                forward_labels,
                threshold,
                &mut buffer,
                timer,
                |pos_1, pos_2, _profit, label| {
                    let pred = source_labels.preds[pos_1];
                    let pos_other = pred.e;
                    update_best(
                        data,
                        best,
                        label,
                        pred.a as StateId,
                        pred.b,
                        if pred.c == 0 { pos_2 as i32 } else { pos_other },
                        if pred.c == 0 { pos_other } else { pos_2 as i32 },
                        pred.d,
                    );
                },
            );
            if !ok {
                return false;
            }
        }

        if data.backward[state_id as usize] == -1 {
            continue;
        }
        let backward_labels = &data.backward_sets[data.backward[state_id as usize] as usize];
        let backward_profit_max = backward_labels.profits[0];

        // The leaves.
        for (k, leaf) in data.hypergraph.leaves(state_id).iter().enumerate() {
            if !encode_leaf(&data.encoder, leaf, &mut leaf_label) {
                continue;
            }
            let profit = leaf_profit(&data.reduced_profits, leaf);
            for pos in 0..backward_labels.size() {
                if profit + backward_labels.profits[pos] < threshold {
                    break;
                }
                if !data
                    .encoder
                    .add(&leaf_label, backward_labels.label(pos), &mut buffer)
                {
                    continue;
                }
                update_best(
                    data,
                    best,
                    &buffer,
                    state_id,
                    -1 - k as i32,
                    -1,
                    -1,
                    pos as i32,
                );
            }
        }

        let mut interrupted = false;
        for (k, &(s1, s2)) in data.hypergraph.hyperarcs(state_id).iter().enumerate() {
            if interrupted {
                continue;
            }
            let forward_labels_1 = forward_set(data, s1);
            let forward_labels_2 = if s2 >= 0 {
                forward_set(data, s2)
            } else {
                &data.zero
            };
            if forward_labels_1.size() == 0 || forward_labels_2.size() == 0 {
                continue;
            }
            if forward_labels_1.profits[0] + forward_labels_2.profits[0] + backward_profit_max
                < threshold
            {
                continue;
            }
            let last = last_set(forward_labels_1, forward_labels_2, backward_labels);
            if last == 2 {
                // Gathered for this target.
                let ok = merge(
                    &data.encoder,
                    &data.work,
                    forward_labels_1,
                    forward_labels_2,
                    threshold - backward_profit_max,
                    &mut buffer,
                    timer,
                    |pos_1, pos_2, profit, label| {
                        target_table.insert(
                            label,
                            profit,
                            Pred {
                                a: k as i32,
                                b: pos_1 as i32,
                                c: if s2 >= 0 { pos_2 as i32 } else { -1 },
                                d: -1,
                                e: -1,
                            },
                        );
                    },
                );
                interrupted = !ok;
                continue;
            }
            // Gathered for the source whose forward labels are merged last.
            let source = if last == 0 { s1 } else { s2 };
            let other = if last == 0 { s2 } else { s1 };
            let source_labels = if last == 0 {
                forward_labels_1
            } else {
                forward_labels_2
            };
            let other_labels = if last == 0 {
                forward_labels_2
            } else {
                forward_labels_1
            };
            if tables[source as usize] == -1 {
                if free_tables.is_empty() {
                    tables[source as usize] = table_pool.len() as i32;
                    table_pool.push(LabelTable::new(number_of_words));
                } else {
                    tables[source as usize] = free_tables.pop().unwrap();
                }
            }
            let table_id = tables[source as usize] as usize;
            let source_table = &mut table_pool[table_id];
            let ok = merge(
                &data.encoder,
                &data.work,
                backward_labels,
                other_labels,
                threshold - source_labels.profits[0],
                &mut buffer,
                timer,
                |pos_1, pos_2, profit, label| {
                    source_table.insert(
                        label,
                        profit,
                        Pred {
                            a: state_id as i32,
                            b: k as i32,
                            c: last as i32,
                            d: pos_1 as i32,
                            e: if other >= 0 { pos_2 as i32 } else { -1 },
                        },
                    );
                },
            );
            interrupted = !ok;
        }
        if interrupted {
            return false;
        }

        let target_labels = target_table.extract();
        let ok = merge(
            &data.encoder,
            &data.work,
            &target_labels,
            backward_labels,
            threshold,
            &mut buffer,
            timer,
            |pos_1, pos_2, _profit, label| {
                let pred = target_labels.preds[pos_1];
                update_best(
                    data,
                    best,
                    label,
                    state_id,
                    pred.a,
                    pred.b,
                    pred.c,
                    pos_2 as i32,
                );
            },
        );
        if !ok {
            return false;
        }
    }
    true
}

/// Search all the patterns of reduced profit at least `threshold`, and return
/// the best one.
fn search(
    data: &mut TreeSearchHypergraphData,
    threshold: Profit,
    timer: &Timer,
) -> Result<SearchOutput> {
    let number_of_states = data.hypergraph.number_of_states() as usize;
    data.forward = vec![-1; number_of_states];
    data.backward = vec![-1; number_of_states];
    data.forward_sets.clear();
    data.backward_sets.clear();

    let mut output = SearchOutput::default();
    let mut best = Best::default();
    if !forward_pass(data, threshold, timer, &mut output)
        || !backward_pass(data, threshold, timer, &mut output)
        || !merge_phase(data, threshold, timer, &mut best)
    {
        output.interrupted = true;
        return Ok(output);
    }
    if best.state_id == -1 {
        return Ok(output);
    }
    output.found = true;
    output.profit = best.profit;

    // Build the tree of the best pattern.
    let (root, hole) = expand_backward(data, &mut output.tree, best.state_id, best.backward_pos);
    output.tree[hole as usize].choice = best.choice;
    if best.choice >= 0 {
        let (s1, s2) = data
            .hypergraph
            .hyperarc(best.state_id, best.choice as usize);
        let child_1 = expand_forward(data, &mut output.tree, s1, best.forward_pos_1);
        output.tree[hole as usize].children[0] = child_1;
        if s2 >= 0 {
            let child_2 = expand_forward(data, &mut output.tree, s2, best.forward_pos_2);
            output.tree[hole as usize].children[1] = child_2;
        }
    }
    if root != 0 {
        return Err(Error::invalid(
            "tree search hypergraph: wrong root of the tree of the best pattern.",
        ));
    }
    Ok(output)
}
////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// Solution building /////////////////////////////
////////////////////////////////////////////////////////////////////////////////

struct SolutionBuildingData<'a, 'b> {
    instance: &'a Instance,
    hypergraph: &'b Hypergraph,
    tree: &'b [TreeNode],
    builder: SolutionBuilder<'a>,
    first_orientation: CutOrientation,
}

/// Orientation of the cuts of depth `depth` (`true` iff vertical).
fn vertical(data: &SolutionBuildingData<'_, '_>, depth: Depth) -> bool {
    (data.first_orientation == CutOrientation::Vertical) == (depth % 2 == 1)
}

fn length(data: &SolutionBuildingData<'_, '_>, info: &StateInfo, vertical: bool) -> Length {
    if vertical {
        data.hypergraph.x().real[info.ix]
    } else {
        data.hypergraph.y().real[info.iy]
    }
}

fn place_node(
    data: &mut SolutionBuildingData<'_, '_>,
    node_id: i32,
    x: Length,
    y: Length,
    depth: Depth,
) -> Result<()> {
    let node = data.tree[node_id as usize];
    let info = data.hypergraph.info(node.state_id);
    if node.choice >= 0 {
        return place_part(data, node.children[0], x, y, depth);
    }
    let leaf = data
        .hypergraph
        .leaf(node.state_id, (-1 - node.choice) as usize);
    if leaf.number_of_items == 0 {
        return Ok(());
    }
    let item_type = data.instance.item_type(leaf.item_type_ids[0]);
    if leaf.number_of_items == 1
        && item_type.width(leaf.rotate[0]) == length(data, &info, true)
        && item_type.height(leaf.rotate[0]) == length(data, &info, false)
    {
        return data.builder.set_last_node_item(leaf.item_type_ids[0]);
    }
    // The items separated by the extra cut.
    let is_vertical = info.orientation == 0;
    let mut position = if is_vertical { x } else { y };
    for pos in 0..leaf.number_of_items {
        let item_type = data.instance.item_type(leaf.item_type_ids[pos]);
        let item_length = if is_vertical {
            item_type.width(leaf.rotate[pos])
        } else {
            item_type.height(leaf.rotate[pos])
        };
        data.builder.add_node(depth + 1, position + item_length)?;
        data.builder.set_last_node_item(leaf.item_type_ids[pos])?;
        position += item_length + data.hypergraph.cut_thickness();
    }
    Ok(())
}

/// Place a part S of a sub-plate of depth `depth`, starting at `(x, y)`: its
/// strips are of depth `depth + 1`.
fn place_part(
    data: &mut SolutionBuildingData<'_, '_>,
    mut node_id: i32,
    mut x: Length,
    mut y: Length,
    depth: Depth,
) -> Result<()> {
    loop {
        let node = data.tree[node_id as usize];
        if node.choice < 0 {
            return Ok(());
        }
        let info = data.hypergraph.info(node.state_id);
        let is_vertical = info.orientation == 0;
        let strip_id = node.children[0];
        let strip_length = length(
            data,
            &data.hypergraph.info(data.tree[strip_id as usize].state_id),
            is_vertical,
        );
        data.builder
            .add_node(depth + 1, (if is_vertical { x } else { y }) + strip_length)?;
        place_node(data, strip_id, x, y, depth + 1)?;
        if node.children[1] == -1 {
            return Ok(());
        }
        if is_vertical {
            x += strip_length + data.hypergraph.cut_thickness();
        } else {
            y += strip_length + data.hypergraph.cut_thickness();
        }
        node_id = node.children[1];
    }
}

fn cut_is_vertical(data: &SolutionBuildingData<'_, '_>, node: &TreeNode) -> bool {
    let info = data.hypergraph.info(node.state_id);
    let info_1 = data
        .hypergraph
        .info(data.tree[node.children[0] as usize].state_id);
    info_1.ix != info.ix
}

/// Collect the sub-rectangles obtained by the consecutive cuts of orientation
/// `cut_vertical` of a sub-rectangle P.
fn collect_pieces(
    data: &SolutionBuildingData<'_, '_>,
    node_id: i32,
    cut_vertical: bool,
    start: Length,
    piece_length: Length,
    pieces: &mut Vec<(i32, Length, Length)>,
) {
    let node = data.tree[node_id as usize];
    if node.choice < 0 || cut_is_vertical(data, &node) != cut_vertical {
        pieces.push((node_id, start, piece_length));
        return;
    }
    let info_1 = data
        .hypergraph
        .info(data.tree[node.children[0] as usize].state_id);
    let cut = length(data, &info_1, cut_vertical);
    collect_pieces(data, node.children[0], cut_vertical, start, cut, pieces);
    collect_pieces(
        data,
        node.children[1],
        cut_vertical,
        start + cut + data.hypergraph.cut_thickness(),
        piece_length - cut - data.hypergraph.cut_thickness(),
        pieces,
    );
}

/// Place the pattern of a sub-rectangle P, with an unlimited number of stages,
/// in the sub-plate of depth `depth` at `(x, y)` of dimensions `width x
/// height`.
fn place_rectangle(
    data: &mut SolutionBuildingData<'_, '_>,
    node_id: i32,
    x: Length,
    y: Length,
    width: Length,
    height: Length,
    depth: Depth,
) -> Result<()> {
    let node = data.tree[node_id as usize];
    if node.choice < 0 {
        let leaf = data
            .hypergraph
            .leaf(node.state_id, (-1 - node.choice) as usize);
        if leaf.number_of_items == 0 {
            return Ok(());
        }
        let item_type_id = leaf.item_type_ids[0];
        let item_type = data.instance.item_type(item_type_id);
        let item_width = item_type.width(leaf.rotate[0]);
        let item_height = item_type.height(leaf.rotate[0]);
        if depth >= 1 && item_width == width && item_height == height {
            return data.builder.set_last_node_item(item_type_id);
        }
        // A sub-plate with the dimension of the item along the cuts of the
        // next depth, then the item.
        if vertical(data, depth + 1) {
            data.builder.add_node(depth + 1, x + item_width)?;
            if item_height < height {
                data.builder.add_node(depth + 2, y + item_height)?;
            }
        } else {
            data.builder.add_node(depth + 1, y + item_height)?;
            if item_width < width {
                data.builder.add_node(depth + 2, x + item_width)?;
            }
        }
        return data.builder.set_last_node_item(item_type_id);
    }

    let cut_vertical = cut_is_vertical(data, &node);
    if cut_vertical != vertical(data, depth + 1) {
        // A sub-plate identical to the current one, cut along the other
        // orientation.
        data.builder.add_node(
            depth + 1,
            if vertical(data, depth + 1) {
                x + width
            } else {
                y + height
            },
        )?;
        return place_rectangle(data, node_id, x, y, width, height, depth + 1);
    }
    // The consecutive cuts of the same orientation produce sub-plates of the
    // same depth.
    let mut pieces = Vec::new();
    collect_pieces(
        data,
        node_id,
        cut_vertical,
        if cut_vertical { x } else { y },
        if cut_vertical { width } else { height },
        &mut pieces,
    );
    for (piece_id, start, piece_length) in pieces {
        data.builder.add_node(depth + 1, start + piece_length)?;
        if cut_vertical {
            place_rectangle(data, piece_id, start, y, piece_length, height, depth + 1)?;
        } else {
            place_rectangle(data, piece_id, x, start, width, piece_length, depth + 1)?;
        }
    }
    Ok(())
}

fn build_solution<'a>(
    instance: &'a Instance,
    hypergraph: &Hypergraph,
    tree: &[TreeNode],
) -> Result<Solution<'a>> {
    let mut data = SolutionBuildingData {
        instance,
        hypergraph,
        tree,
        builder: SolutionBuilder::new(instance),
        first_orientation: CutOrientation::Vertical,
    };
    let bin_type = instance.bin_type(0);
    let x = hypergraph.x_offset();
    let y = hypergraph.y_offset();
    let width = bin_type.rect.w
        - x
        - if bin_type.right_trim_type == TrimType::Hard {
            bin_type.right_trim
        } else {
            0
        };
    let height = bin_type.rect.h
        - y
        - if bin_type.top_trim_type == TrimType::Hard {
            bin_type.top_trim
        } else {
            0
        };
    if hypergraph.staged() {
        let mut root = 0usize;
        let mut info = hypergraph.info(tree[root].state_id);
        if info.meta {
            root = tree[root].children[0] as usize;
            info = hypergraph.info(tree[root].state_id);
        }
        data.first_orientation = if info.orientation == 0 {
            CutOrientation::Vertical
        } else {
            CutOrientation::Horizontal
        };
        data.builder.add_bin(0, 1, data.first_orientation)?;
        place_node(&mut data, root as i32, x, y, 0)?;
    } else {
        data.first_orientation = instance.parameters().first_stage_orientation;
        if data.first_orientation == CutOrientation::Any {
            data.first_orientation = CutOrientation::Vertical;
        }
        data.builder.add_bin(0, 1, data.first_orientation)?;
        place_rectangle(&mut data, 0, x, y, width, height, 0)?;
    }
    data.builder.build()
}

/// Get the number of states of the hypergraph of an instance supported by the
/// tree search hypergraph algorithm.
pub fn tree_search_hypergraph_number_of_states(instance: &Instance) -> Counter {
    let copies = compute_copies(instance);
    Hypergraph::new_with_adjacency(instance, &copies, false).number_of_states()
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Main function //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

fn update_knapsack_bound(output: &mut Output, profit: Profit) {
    if profit < output.knapsack_bound {
        output.knapsack_bound = profit;
    }
}

/// Tree search hypergraph algorithm for the guillotine 2-dimensional knapsack
/// problem with a single bin.
///
/// Bidirectional labeling algorithm in a decision hypergraph, with the
/// b-value as resource (Léonard and Clautiaux, 2026).
pub fn tree_search_hypergraph<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchHypergraphParameters,
) -> Result<TreeSearchHypergraphOutput<'a>> {
    let timer = Timer::new(parameters.time_limit);
    let mut output = TreeSearchHypergraphOutput::new(instance);

    // The features of the instance which the hypergraph doesn't take into
    // account (see `tree_search_hypergraph_supported`) are ignored: the
    // solutions which don't satisfy them are not reported. They only restrict
    // the patterns, so the bounds remain valid, except the other bins: the
    // bounds and the infeasibility are only proven with a single bin. The
    // resources are taken into account in the profits of the patterns (see
    // `update_best`), but not in the bounds, which remain valid, except the
    // negative penalties of the penalized resources, which may increase the
    // profit.
    let proofs = instance.number_of_bins() == 1;
    let penalties = negative_penalty_sum(instance);

    // With an objective other than `Knapsack`, a pattern with all the items is
    // searched.
    let feasibility = instance.objective() != Objective::Knapsack;

    // The numbers of copies of the item types, at most the number of copies
    // which fit in the bin.
    let copies = compute_copies(instance);
    // The profits: with an objective other than `Knapsack`, the area of the
    // items, so that the patterns with all the items are the patterns of
    // maximum profit.
    let number_of_item_types = instance.number_of_item_types();
    let mut profits = vec![0.0; number_of_item_types as usize];
    let mut total_profit = 0.0;
    let mut all_items_fit = true;
    for item_type_id in 0..number_of_item_types {
        let item_type = instance.item_type(item_type_id);
        profits[item_type_id as usize] = if feasibility {
            item_type.area() as f64
        } else {
            item_type.profit
        };
        total_profit += profits[item_type_id as usize] * item_type.copies as f64;
        if copies[item_type_id as usize] < item_type.copies {
            all_items_fit = false;
        }
    }
    if feasibility && !all_items_fit {
        if proofs {
            output.output.is_proven_infeasible = true;
        }
        output.output.time = timer.elapsed();
        return Ok(output);
    }

    let hypergraph = Rc::new(Hypergraph::new(instance, &copies));
    if parameters.maximum_number_of_states >= 0
        && hypergraph.number_of_states() > parameters.maximum_number_of_states
    {
        output.output.time = timer.elapsed();
        return Ok(output);
    }

    let mut data = TreeSearchHypergraphData::new(hypergraph, profits);
    data.work.maximum_number_of_operations = parameters.maximum_number_of_operations;
    data.use_resources = instance.bin_type(0).number_of_resources() > 0;
    if !feasibility {
        data.use_penalties = true;
        data.negative_penalties = negative_penalty_sum(instance);
    }
    if parameters.use_lagrangian_relaxation {
        compute_multipliers(&mut data, &timer)?;
    }
    let lagrangian_constant = data.lagrangian_constant;
    if !compute_dp(
        &data.hypergraph,
        &data.reduced_profits,
        &mut data.dp,
        &data.work,
        &timer,
    ) || !compute_rdp(
        &data.hypergraph,
        &data.dp,
        &mut data.rdp,
        &data.work,
        &timer,
    ) {
        output.output.time = timer.elapsed();
        return Ok(output);
    }
    let goal = data.hypergraph.goal();
    let bound = data.dp[goal as usize] + lagrangian_constant;
    let tolerance = 1e-9 * bound.abs().max(1.0);
    if feasibility {
        if bound < total_profit - tolerance {
            if proofs {
                output.output.is_proven_infeasible = true;
            }
            output.output.time = timer.elapsed();
            return Ok(output);
        }
    } else if proofs {
        update_knapsack_bound(&mut output.output, bound + penalties);
        if output.output.is_proven_optimal() {
            output.output.time = timer.elapsed();
            return Ok(output);
        }
    }

    // Decreasing thresholds, starting from the bound.
    let mut threshold = if feasibility {
        total_profit - lagrangian_constant
    } else {
        data.dp[goal as usize]
    };
    let step = 1e-3 * bound.abs().max(1.0);
    // The patterns below the knapsack cutoff are not useful (see
    // `Instance::knapsack_cutoff`): the thresholds don't decrease below it.
    // The last one is slightly below it, so that the bound of its search
    // proves that no pattern reaches it.
    let mut threshold_minimum = f64::NEG_INFINITY;
    if !feasibility && instance.knapsack_cutoff().is_finite() {
        threshold_minimum = instance.knapsack_cutoff() - lagrangian_constant - tolerance;
    }
    loop {
        // The best solution known, possibly found by other algorithms.
        let mut best_profit = (parameters.best_known_profit)().max(
            if output.output.solution_pool.best().number_of_items() > 0 {
                output.output.solution_pool.best().profit()
            } else {
                0.0
            },
        );
        if !feasibility {
            threshold = threshold.max(best_profit - lagrangian_constant);
        }
        threshold = threshold.max(threshold_minimum);

        let result = search(&mut data, threshold - tolerance, &timer)?;
        if result.interrupted {
            break;
        }
        output.number_of_searches += 1;
        output.number_of_forward_labels = result.number_of_forward_labels;
        output.number_of_backward_labels = result.number_of_backward_labels;

        // A pattern which doesn't satisfy the features of the instance which
        // the hypergraph doesn't take into account is not reported.
        if result.found {
            let solution = build_solution(instance, &data.hypergraph, &result.tree)?;
            let found_feasible = solution.feasible()
                && (!feasibility || solution.number_of_items() == instance.number_of_items());
            if found_feasible && solution.number_of_items() > 0 {
                output
                    .output
                    .solution_pool
                    .add(solution, &format!("S{}", output.number_of_searches));
            }
            if found_feasible {
                best_profit = best_profit.max(result.profit);
            }
        }

        if feasibility {
            // All the patterns with all the items have been searched: if the
            // best pattern found doesn't have all the items, there is none.
            if proofs && (!result.found || result.profit < total_profit - tolerance) {
                output.output.is_proven_infeasible = true;
            }
            break;
        }

        // All the patterns of profit at least
        // `threshold + lagrangian_constant` have been searched: the best one is
        // the best pattern found, even if it doesn't satisfy the features of
        // the instance which the hypergraph doesn't take into account.
        let mut search_bound = threshold + lagrangian_constant;
        if result.found {
            search_bound = search_bound.max(result.profit);
        }
        if proofs {
            update_knapsack_bound(&mut output.output, search_bound + penalties);
        }
        if best_profit >= search_bound - tolerance {
            break;
        }
        // The thresholds can't decrease below the best solution known.
        if threshold + lagrangian_constant <= best_profit + tolerance {
            break;
        }
        // The thresholds can't decrease below the knapsack cutoff.
        if threshold <= threshold_minimum {
            break;
        }
        if output.output.is_proven_optimal() || timer.needs_to_end() {
            break;
        }
        threshold -= step;
    }

    output.number_of_operations = data.work.value();
    output.output.time = timer.elapsed();
    Ok(output)
}
