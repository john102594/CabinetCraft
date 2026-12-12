//! Master problem of the `rectangle` Benders decomposition.
//!
//! Port of the master problem of `packingsolver/src/rectangle/
//! benders_decomposition.cpp`: upstream builds, at each Benders iteration, a
//! *onedimensional* master instance out of the rectangle instance (a bin
//! instance's capacity is its **area** and an item type's length is its
//! area, since the 2D geometry is left to the feasibility subproblem) and
//! solves it with `onedimensional::milp_assignment`'s assignment MILP. This
//! module keeps the exact semantics of that model -
//! `milp_assignment.cpp`'s `build_milp_model` (`:552-1185`) and
//! `retrieve_solution` (`:1187-1268`) - but builds it directly with
//! [`crate::lp::LinearProgram`] on the original
//! [`crate::rectangle::Instance`], instead of porting the whole
//! `onedimensional` problem module and its instance builder.
//!
//! # Model
//!
//! For each bin type `t`, `bin_type_upper_bounds[t]` candidate bin instances
//! `k` are modelled (at most one physical bin each; see
//! [`MasterParameters::bin_type_upper_bounds`]).
//!
//! Variables:
//! - `y_{t,k}` (binary): bin instance `k` of bin type `t` is used. Only for
//!   the bin-packing (`min number of bins`) and variable-sized-bin-packing
//!   (`min bin cost`) objectives; the `knapsack` and `feasibility` objectives
//!   work on the instance's fixed, already available bins, exactly like
//!   upstream (no activation decision).
//! - `x_{i,t,k,c}` (binary): at least `c + 1` copies of item type `i` are
//!   packed in bin instance `k` of bin type `t` (capped by the number of
//!   copies that could ever fit by area, and by the pigeonhole symmetry
//!   breaking bound). Created only when item type `i` fits bin type `t`
//!   (2D dimensions and eligibility, see
//!   [`Instance::item_type_fits_bin_type`]).
//!
//! Constraints:
//! - dominated copies: `x_{i,t,k,c} >= x_{i,t,k,c+1}`, so the number of
//!   copies of item type `i` in a bin is the number of non-zero `x` in its
//!   slot list;
//! - demand: `copies_min_i <= sum_{t,k,c} x_{i,t,k,c} <= copies_i` (for
//!   every objective but `knapsack`, the instance model guarantees
//!   `copies_min_i == copies_i`, i.e. every item is packed);
//! - capacity (area): `sum_{i,c} area_i * x_{i,t,k,c} <= area_t * y_{t,k}`
//!   (or `<= area_t` without a `y` variable);
//! - resources: for every non-`penalize` (user-defined or cut) resource,
//!   `sum_{i,c} consumption_i(c) * x_{i,t,k,c} <= capacity * y_{t,k}` (or
//!   `<= capacity` without a `y` variable). The per-copy schedule of a
//!   resource is replayed exactly like `rectangle::Resource`'s
//!   `item_consumptions`: the
//!   last entry repeats for every copy beyond the schedule's end. A Benders
//!   cut is encoded as such a resource: `threshold_schedule(N)` (defined by
//!   `rectangle_benders`, one `1.0` per copy up to `N` then a trailing `0.0`)
//!   makes an item type's contribution `min(copies_in_bin, N)`;
//! - penalized resources (`Knapsack` objective only): a `penalize` resource
//!   with a non-negative integer capacity and `threshold_schedule(N)`
//!   consumptions subtracts its penalty once per bin instance whose
//!   consumption reaches `capacity + 1`, through one binary `psi_k` per bin
//!   instance and one row per size-`(capacity + 1)` subset `S` of the
//!   presence units, `sum_{u in S} x_u - psi_k <= capacity`
//!   (`psi_k` is only forced to 1 when some subset is fully present, and the
//!   maximized objective costs it `-penalty`). `penalize` resources with
//!   another shape, and `penalize` resources of the other objectives, are
//!   ignored: they never constrain feasibility, exactly like upstream's
//!   `add_penalize_resource_constraints`;
//! - precedences: for each `(dominated, dominating)` pair, a binary `z` with
//!   `sum x_dominating >= copies_dominating * z` and
//!   `sum x_dominated <= copies_dominated * z` (no unit of the dominated
//!   item type may be used unless every copy of the dominating item type is
//!   used - see `milp_assignment.cpp`'s "Constraints: item type precedence");
//! - bin type usage order (`BinPacking` only): `y_{t,k} >= y_{t,k+1}` over
//!   the flat sequence of bin instances (all instances of a type are used
//!   before any instance of the next type);
//! - symmetry breaking (`VariableSizedBinPacking` only): `y_{t,k} >=
//!   y_{t,k+1}` within each bin type.
//!
//! This is exactly the master problem upstream solves at each Benders
//! iteration: it is a relaxation of the rectangle problem on the area /
//! assignment side (2D geometry is only checked by the feasibility
//! subproblem), so its optimal value and its infeasibility are the bounds and
//! the infeasibility proof the Benders decomposition is built on, exactly
//! like upstream.
//!
//! # Not modelled (left to the feasibility subproblem)
//!
//! The master only knows about areas: 2D geometry (defects, spacing, fixed
//! items, unloading constraints, truck axle weights) is checked by the
//! subproblem. Following upstream's master instance, weights are not part of
//! the master either: the `maximum_weight` constraint of a bin type is not
//! modelled (it is a property of a *packing*, so adding it would only
//! strengthen the relaxation; upstream keeps the master weight-free and the
//! subproblem checks it). `penalize` resources never constrain feasibility:
//! they are modelled only through their objective term, for the `Knapsack`
//! objective and only in the supported threshold shape (see above), and
//! ignored otherwise. `fixed items`, `defects` and `item/item minimum
//! spacing` are ignored as well.
//!
//! # Fidelity notes
//!
//! Behaviour-preserving deviations from `milp_assignment.cpp`:
//! - the integer variables are added through [`crate::lp`]'s wrapper, which
//!   exposes no MIP warm start or MIP gap option: the incumbent of a
//!   [`MasterModel::build`] call is not provided to HiGHS, and a
//!   [`MasterOutput`] only reports a bound when the solve is proven optimal
//!   (HiGHS' status, not a separately tracked dual bound);
//! - upstream's `compute_bin_instance_upper_bound` (a recursive
//!   `optimize` call per bin type used to tighten the
//!   `VariableSizedBinPacking` bounds) is replaced by a cheap
//!   first-fit-decreasing area heuristic (see
//!   [`MasterParameters::bin_type_upper_bounds`]); callers that need tighter
//!   bounds can pass them explicitly;
//! - the single-bin specialization of the precedence constraint (which reuses
//!   the dominating item type's last achievable slot as `z`) is not
//!   implemented; the general auxiliary-`z` formulation is used in every
//!   case, which is equivalent;
//! - the `penalize` resources are modelled like upstream's
//!   `add_penalize_resource_constraints`, but a `penalize` resource with a
//!   shape the master does not support is ignored instead of making the whole
//!   model fail (upstream throws). The encoding assumes a non-negative
//!   penalty, like upstream: with a negative penalty `psi_k` could be set to
//!   1 without any threshold being reached, which is not filtered here;
//! - area/per-copy objective coefficients are scaled by powers of two for
//!   numerical conditioning exactly like upstream (`multiplier_length` is
//!   `multiplier_area` here); the reported objective is always recomputed
//!   from the retrieved solution, so the scaling never leaks out.
//! - the bin type usage order of the `BinPacking` objective is applied
//!   exactly like upstream's onedimensional master: the used bin instances
//!   form a prefix of the flat bin sequence. This is the upstream master's
//!   own modelling convention (a later bin type can only be used after every
//!   instance of the earlier ones, possibly empty); single-bin-type instances
//!   are unaffected, and it is not applied to the other objectives.

use crate::error::{Error, Result};
use crate::lp::{LinearProgram, LpSolution, LpStatus, LpVariable};
use crate::rectangle::{
    Area, BinPos, BinType, BinTypeId, Instance, ItemPos, ItemTypeId, Objective, Profit, Resource,
};
use crate::types::{
    compute_resource_tolerance, largest_power_of_two_lesser_or_equal, schedule_consumption,
    strictly_greater, strictly_greater_resource,
};

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Objective ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Objective of the master problem.
///
/// [`Objective::VariableSizedBinPackingWithLeftovers`] and
/// [`Objective::VariableSizedBinPackingCuttingCost`] are mapped to
/// [`MasterObjective::BinCost`], and [`Objective::KnapsackWithLeftovers`] to
/// [`MasterObjective::ItemProfit`], like upstream's
/// `onedimensional_subproblem_objective`; the leftover value is a tie-breaker
/// of the rectangle subproblem, not a master objective.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterObjective {
    /// Minimize the number of bins (`BinPacking`).
    NumberOfBins,
    /// Minimize the total cost of the bins (`VariableSizedBinPacking`).
    BinCost,
    /// Maximize the total profit of the packed items minus the penalties of
    /// the supported `penalize` resources (`Knapsack`).
    ItemProfit,
    /// No objective: only find a feasible assignment (`Feasibility`).
    Feasibility,
}

impl MasterObjective {
    /// Master objective corresponding to an instance objective, if the master
    /// problem supports it.
    pub fn from_instance_objective(objective: Objective) -> Option<Self> {
        match objective {
            // The leftover-value objectives map to their primary objective:
            // the leftover value is only a tie-breaker of the rectangle
            // subproblem, not a master objective. `BinPackingCuttingCost` is
            // not mapped (its cutting cost is not a function of the bin
            // assignment the master decides), matching upstream's
            // `onedimensional::milp_assignment`, which does not support it.
            Objective::BinPacking | Objective::BinPackingWithLeftovers => {
                Some(MasterObjective::NumberOfBins)
            }
            Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost => Some(MasterObjective::BinCost),
            Objective::Knapsack | Objective::KnapsackWithLeftovers => {
                Some(MasterObjective::ItemProfit)
            }
            Objective::Feasibility => Some(MasterObjective::Feasibility),
            _ => None,
        }
    }

    /// Whether the model needs a `y_{t,k}` activation variable per bin
    /// instance.
    fn uses_y(self) -> bool {
        matches!(
            self,
            MasterObjective::NumberOfBins | MasterObjective::BinCost
        )
    }

    /// Whether the objective is maximized (only [`MasterObjective::ItemProfit`]).
    fn is_maximized(self) -> bool {
        self == MasterObjective::ItemProfit
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Resources ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A resource of the master problem: a capacity on the per-copy consumptions
/// of the item types packed together in one bin instance.
///
/// This is the master-side counterpart of upstream's `rectangle::ResourceCut`:
/// user-defined resources are read from the bin types of the instance, and
/// the cuts of the Benders decomposition (dual-feasible-function cuts,
/// no-good cuts and pairwise/triplet-incompatibility cuts) are passed through
/// [`MasterParameters::extra_resources`]. Every item type involved in a cut
/// appears in [`Self::consumption`] with a per-copy schedule; for the
/// "at least `N`" cuts, `threshold_schedule(N)` - `N` ones followed by a
/// trailing zero - makes that item type contribute `min(copies_in_bin, N)`.
#[derive(Clone, Debug, PartialEq)]
pub struct MasterResource {
    /// Maximum consumption allowed in a single bin instance.
    pub capacity: f64,
    /// Per item type, the consumption of each copy (the last entry repeats).
    pub consumption: Vec<(ItemTypeId, Vec<f64>)>,
}

impl MasterResource {
    /// Empty resource with the given capacity.
    pub fn new(capacity: f64) -> Self {
        MasterResource {
            capacity,
            consumption: Vec::new(),
        }
    }

    /// Builder-style variant of [`Self::add_consumption`].
    pub fn with_consumption(mut self, item_type_id: ItemTypeId, schedule: Vec<f64>) -> Self {
        self.add_consumption(item_type_id, schedule);
        self
    }

    /// Add the per-copy consumption schedule of an item type.
    pub fn add_consumption(&mut self, item_type_id: ItemTypeId, schedule: Vec<f64>) {
        self.consumption.push((item_type_id, schedule));
    }

    /// Total consumption of `copies` copies of an item type, replaying
    /// `schedule` like `Resource::item_consumptions` (the last entry repeats).
    pub fn consumption_of(schedule: &[f64], copies: ItemPos) -> f64 {
        let mut consumption = 0.0;
        for copy in 0..copies {
            consumption += schedule_consumption(schedule, copy);
        }
        consumption
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////// Penalized (penalize) resources //////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A `penalize` resource of a bin type in the `threshold_schedule(N)` shape
/// supported by the master.
///
/// This is the shape upstream's `add_penalize_resource_constraints`
/// (`onedimensional/milp_assignment.cpp:408-530`) accepts: a non-negative
/// integer capacity and, for every item type involved, a per-copy schedule
/// `[1, ..., 1, 0]` (`N` ones then a trailing zero), so that the item type
/// contributes `min(copies_in_bin, N)`. The penalty applies once per bin
/// instance whose total consumption reaches `capacity + 1`.
struct SupportedPenalizeResource {
    /// Capacity of the resource (a non-negative integer).
    capacity: f64,
    /// Penalty subtracted from the objective when the capacity is exceeded.
    penalty: f64,
    /// Per item type, its threshold `N`.
    thresholds: Vec<(ItemTypeId, ItemPos)>,
}

/// The `penalize` resources of a bin type which the master models, in the
/// supported `threshold_schedule(N)` shape; resources with any other shape are
/// ignored (upstream's `milp_assignment` throws on them instead).
fn supported_penalize_resources(
    instance: &Instance,
    bin_type_id: BinTypeId,
) -> Vec<SupportedPenalizeResource> {
    let bin_type = instance.bin_type(bin_type_id);
    let mut resources = Vec::new();
    for resource in &bin_type.resources {
        if !resource.penalize {
            continue;
        }
        if let Some(supported) = supported_penalize_resource(instance, resource) {
            resources.push(supported);
        }
    }
    resources
}

/// Whether the master models this `penalize` resource: a non-negative integer
/// capacity and a `threshold_schedule(N)` consumption for every item type
/// involved (the shape upstream's `add_penalize_resource_constraints` accepts).
///
/// A `penalize` resource which is not supported is ignored by the master - the
/// penalty term is then a relaxation of the real objective, not an error
/// (upstream's `milp_assignment` throws instead). A driver which needs the
/// penalty to be exact should check this first. Note that `penalize` resources
/// are only modelled for the `Knapsack` objective: the other objectives ignore
/// them whether they are supported or not (they never constrain feasibility).
pub fn penalize_resource_supported(instance: &Instance, resource: &Resource) -> bool {
    supported_penalize_resource(instance, resource).is_some()
}

/// The supported shape of one `penalize` resource, or `None` when it cannot be
/// modelled (see [`supported_penalize_resources`]).
fn supported_penalize_resource(
    instance: &Instance,
    resource: &Resource,
) -> Option<SupportedPenalizeResource> {
    // Only a non-negative integer capacity gives a well-defined threshold
    // ('capacity + 1' units).
    if resource.capacity < 0.0 || resource.capacity.is_nan() {
        return None;
    }
    let rounded_capacity = resource.capacity.round();
    if (resource.capacity - rounded_capacity).abs() > 1e-6 {
        return None;
    }
    let mut thresholds = Vec::new();
    for (item_type_id, schedule) in &resource.item_consumptions {
        // An item type with no consumption never contributes.
        if schedule_consumption(schedule, 0) == 0.0 {
            continue;
        }
        // The schedule must be `N` ones followed by a zero (the last entry
        // repeats for every copy past the end, so a shorter schedule cannot
        // fall back to zero).
        let copies_bound = instance.item_type(*item_type_id).copies;
        let mut threshold: ItemPos = 0;
        while threshold <= copies_bound && schedule_consumption(schedule, threshold) == 1.0 {
            threshold += 1;
        }
        if schedule_consumption(schedule, threshold) != 0.0 {
            return None;
        }
        thresholds.push((*item_type_id, threshold));
    }
    Some(SupportedPenalizeResource {
        capacity: resource.capacity,
        penalty: resource.penalty,
        thresholds,
    })
}

/// Penalty of a bin under the supported `penalize` resources of its bin type.
fn supported_penalize_bin_penalty(
    resources: &[SupportedPenalizeResource],
    item_counts: &[ItemPos],
) -> Profit {
    let mut penalty = 0.0;
    for resource in resources {
        let mut consumption = 0.0;
        for (item_type_id, threshold) in &resource.thresholds {
            consumption += item_counts[*item_type_id as usize].min(*threshold) as f64;
        }
        // The consumption of a supported resource is an integer and its
        // capacity is an integer, so this is exactly the MILP's
        // 'consumption >= capacity + 1' threshold (no tolerance is involved,
        // unlike the capacity constraints of the non-`penalize` resources).
        if strictly_greater(consumption, resource.capacity) {
            penalty += resource.penalty;
        }
    }
    penalty
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Parameters ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Parameters of the master problem.
#[derive(Clone, Debug, Default)]
pub struct MasterParameters {
    /// Time limit of the MILP solve, in seconds (`None`: no limit).
    pub time_limit: Option<f64>,

    /// Upper bounds on the number of bin instances modelled for each bin
    /// type, indexed by bin type id. Empty: computed by
    /// [`MasterModel::build`].
    ///
    /// A bound `b_t` means "no optimal solution uses more than `b_t` bin
    /// instances of bin type `t`", so it must be at least the bin type's
    /// `copies_min` and at most its `copies`. The default bound is `copies`
    /// for the `Knapsack` and `Feasibility` objectives (whose bins are the
    /// instance's fixed, already available bins), and is tightened by cheap
    /// first-fit-decreasing area packings for the other two objectives (see
    /// the internal `compute_bin_type_upper_bounds`); those defaults are
    /// valid but not necessarily tight, so a driver with a better incumbent
    /// (upstream computes the bounds from a tree-search sub-solve) can pass
    /// its own tighter bounds here.
    pub bin_type_upper_bounds: Vec<BinPos>,

    /// Extra resources (the Benders cuts), indexed by bin type id: the
    /// resources of `extra_resources[t]` are added to the user-defined
    /// resources of bin type `t`. Empty (`vec![]`) means "no extra
    /// resource"; otherwise the vector must have one entry per bin type.
    pub extra_resources: Vec<Vec<MasterResource>>,

    /// Item type precedence pairs `(dominated, dominating)`: no unit of the
    /// dominated item type may be used unless every copy of the dominating
    /// item type is used.
    ///
    /// The master does not compute these pairs itself (upstream's
    /// `compute_item_type_precedences` is part of the Benders driver): the
    /// caller passes the pairs that are valid for the instance, typically
    /// only for the `knapsack` objective.
    pub precedences: Vec<(ItemTypeId, ItemTypeId)>,
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// MasterSolution ////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A bin of a [`MasterSolution`]: its bin type and the number of copies of
/// each item type assigned to it (one physical bin instance).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterBin {
    /// Bin type of the bin.
    pub bin_type_id: BinTypeId,
    /// Number of copies assigned to the bin, per item type (sorted by item
    /// type id; item types with no copy are absent).
    pub items: Vec<(ItemTypeId, ItemPos)>,
}

impl MasterBin {
    /// Number of copies of an item type in the bin.
    pub fn item_copies(&self, item_type_id: ItemTypeId) -> ItemPos {
        self.items
            .iter()
            .find(|(id, _)| *id == item_type_id)
            .map(|(_, copies)| *copies)
            .unwrap_or(0)
    }

    /// Total number of items in the bin.
    pub fn number_of_items(&self) -> ItemPos {
        self.items.iter().map(|(_, copies)| *copies).sum()
    }
}

/// A solution of the master problem: an assignment of item copies to bin
/// instances, with no 2D positions (the master only decides areas).
///
/// A bin with no item can appear for two reasons, both meaningful for the
/// master objective: it is a mandatory bin instance (`copies_min`), or the
/// solver left it activated because its cost is zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MasterSolution {
    /// The used bin instances (in bin type/instance order).
    pub bins: Vec<MasterBin>,
}

impl MasterSolution {
    /// Number of used bin instances.
    pub fn number_of_bins(&self) -> BinPos {
        self.bins.len() as BinPos
    }

    /// Total number of packed item copies.
    pub fn number_of_items(&self) -> ItemPos {
        self.bins.iter().map(MasterBin::number_of_items).sum()
    }

    /// Number of packed copies of an item type.
    pub fn item_copies(&self, item_type_id: ItemTypeId) -> ItemPos {
        self.bins
            .iter()
            .map(|bin| bin.item_copies(item_type_id))
            .sum()
    }

    /// Number of used bin instances of a bin type.
    pub fn bin_copies(&self, bin_type_id: BinTypeId) -> BinPos {
        self.bins
            .iter()
            .filter(|bin| bin.bin_type_id == bin_type_id)
            .count() as BinPos
    }

    /// Total cost of the used bin instances (`BinCost` objective).
    pub fn cost(&self, instance: &Instance) -> Profit {
        self.bins
            .iter()
            .map(|bin| instance.bin_type(bin.bin_type_id).cost)
            .sum()
    }

    /// Total profit of the packed item copies, before the penalties of the
    /// `penalize` resources (see [`Self::net_profit`]).
    pub fn profit(&self, instance: &Instance) -> Profit {
        let mut profit = 0.0;
        for bin in &self.bins {
            for (item_type_id, copies) in &bin.items {
                profit += *copies as Profit * instance.item_type(*item_type_id).profit;
            }
        }
        profit
    }

    /// Profit of the `ItemProfit` master objective: [`Self::profit`] minus the
    /// penalty of every supported `penalize` resource whose threshold
    /// (`capacity + 1` units) is reached in a bin.
    ///
    /// `penalize` resources with an unsupported shape are ignored, exactly
    /// like the MILP ignores them.
    pub fn net_profit(&self, instance: &Instance) -> Profit {
        let number_of_item_types = instance.number_of_item_types() as usize;
        let number_of_bin_types = instance.number_of_bin_types() as usize;
        // Supported penalized resources, per bin type.
        let mut penalize_resources: Vec<Vec<SupportedPenalizeResource>> =
            Vec::with_capacity(number_of_bin_types);
        let mut any_penalize_resource = false;
        for bin_type_id in 0..instance.number_of_bin_types() {
            let resources = supported_penalize_resources(instance, bin_type_id);
            any_penalize_resource |= !resources.is_empty();
            penalize_resources.push(resources);
        }
        let mut profit = self.profit(instance);
        if !any_penalize_resource {
            return profit;
        }
        for bin in &self.bins {
            let mut item_counts = vec![0 as ItemPos; number_of_item_types];
            for (item_type_id, copies) in &bin.items {
                item_counts[*item_type_id as usize] += copies;
            }
            profit -= supported_penalize_bin_penalty(
                &penalize_resources[bin.bin_type_id as usize],
                &item_counts,
            );
        }
        profit
    }

    /// Value of the master objective for this solution.
    pub fn objective(&self, instance: &Instance, objective: MasterObjective) -> f64 {
        match objective {
            MasterObjective::NumberOfBins => self.number_of_bins() as f64,
            MasterObjective::BinCost => self.cost(instance),
            MasterObjective::ItemProfit => self.net_profit(instance),
            MasterObjective::Feasibility => 0.0,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Output //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Status of a master solve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterStatus {
    /// The master was solved to proven optimality.
    Optimal,
    /// The master is proven infeasible (so is the rectangle problem).
    Infeasible,
    /// The time limit was reached before the solve could finish.
    TimeLimit,
}

/// Output of [`solve_master`].
#[derive(Clone, Debug)]
pub struct MasterOutput {
    /// Status of the solve.
    pub status: MasterStatus,
    /// Objective of the master problem, recomputed from
    /// [`Self::solution`] (not from the solver's scaled coefficients):
    /// number of bins, total bin cost, net item profit (item profits minus the
    /// supported penalized-resource penalties), or `0` for the feasibility
    /// objective. `NaN` when no solution is available.
    pub objective: f64,
    /// Which quantity [`Self::objective`] is.
    pub objective_kind: MasterObjective,
    /// Master solution (empty when the master is infeasible, or when the
    /// time limit was reached before an optimal solution was proven).
    pub solution: MasterSolution,
    /// Bin instance upper bounds of the model (see
    /// [`MasterParameters::bin_type_upper_bounds`]).
    pub bin_type_upper_bounds: Vec<BinPos>,
    /// Number of variables of the MILP.
    pub number_of_variables: usize,
    /// Number of constraints of the MILP.
    pub number_of_constraints: usize,
}

impl MasterOutput {
    /// Whether the master was solved to proven optimality.
    pub fn is_proven_optimal(&self) -> bool {
        self.status == MasterStatus::Optimal
    }

    /// Whether the master (and therefore the rectangle problem) is proven
    /// infeasible.
    pub fn is_proven_infeasible(&self) -> bool {
        self.status == MasterStatus::Infeasible
    }

    /// Bound on the minimum number of bins, if the master is proven optimal
    /// for the [`MasterObjective::NumberOfBins`] objective.
    pub fn bin_packing_bound(&self) -> Option<BinPos> {
        if self.is_proven_optimal() && self.objective_kind == MasterObjective::NumberOfBins {
            Some(self.objective.round() as BinPos)
        } else {
            None
        }
    }

    /// Bound on the maximum profit, if the master is proven optimal for the
    /// [`MasterObjective::ItemProfit`] objective.
    pub fn knapsack_bound(&self) -> Option<Profit> {
        if self.is_proven_optimal() && self.objective_kind == MasterObjective::ItemProfit {
            Some(self.objective)
        } else {
            None
        }
    }

    /// Bound on the minimum bin cost, if the master is proven optimal for the
    /// [`MasterObjective::BinCost`] objective.
    pub fn variable_sized_bin_packing_bound(&self) -> Option<Profit> {
        if self.is_proven_optimal() && self.objective_kind == MasterObjective::BinCost {
            Some(self.objective)
        } else {
            None
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////// Add a row, handling trivially (in)feasible empty rows ///////////
////////////////////////////////////////////////////////////////////////////////

/// Add a row `lower <= sum(coefficients) <= upper` to `lp`, keeping track of
/// the number of constraints and of rows which are trivially infeasible.
///
/// A row with no coefficient is `0` in `[lower, upper]`: either it is
/// trivially satisfied (nothing to add) or it proves the whole model
/// infeasible on its own. HiGHS does not accept empty rows, so these are
/// resolved here instead.
fn add_row(
    lp: &mut LinearProgram,
    number_of_constraints: &mut usize,
    trivially_infeasible: &mut bool,
    coefficients: Vec<(LpVariable, f64)>,
    lower: f64,
    upper: f64,
) {
    if coefficients.is_empty() {
        if !(lower <= 0.0 && 0.0 <= upper) {
            *trivially_infeasible = true;
        }
        return;
    }
    lp.add_constraint(&coefficients, lower, upper);
    *number_of_constraints += 1;
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// MasterModel ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// The assignment MILP of the master problem.
///
/// Built by [`MasterModel::build`], solved by [`MasterModel::solve`] and
/// decoded by [`MasterModel::retrieve_solution`]; [`solve_master`] chains the
/// three steps.
pub struct MasterModel {
    objective: MasterObjective,
    bin_type_upper_bounds: Vec<BinPos>,
    /// `y[t][k]`: activation variable of bin instance `k` of bin type `t`, or
    /// `None` for the objectives without activation decision.
    y: Vec<Vec<Option<LpVariable>>>,
    /// `x[i][t][k][c]`: dominated copies of item type `i` in bin instance `k`
    /// of bin type `t`. `x[i][t]` is empty when item type `i` does not fit
    /// bin type `t`.
    x: Vec<Vec<Vec<Vec<LpVariable>>>>,
    /// Single-row (non-`penalize`) resources of the model: user-defined
    /// resources of the instance (with `penalize` ones left to the objective
    /// term) plus the extra resources of
    /// [`MasterParameters::extra_resources`].
    resources: Vec<Vec<MasterResource>>,
    precedences: Vec<(ItemTypeId, ItemTypeId)>,
    lp: LinearProgram,
    number_of_constraints: usize,
    trivially_infeasible: bool,
}

impl MasterModel {
    /// Build the master MILP of an instance.
    pub fn build(instance: &Instance, parameters: &MasterParameters) -> Result<MasterModel> {
        let objective =
            MasterObjective::from_instance_objective(instance.objective()).ok_or_else(|| {
                Error::unsupported(format!(
                    "the master problem does not support the objective '{}'",
                    instance.objective()
                ))
            })?;

        let number_of_bin_types = instance.number_of_bin_types() as usize;
        let number_of_item_types = instance.number_of_item_types() as usize;

        // Extra resources must be indexed by bin type when provided.
        if !parameters.extra_resources.is_empty()
            && parameters.extra_resources.len() != number_of_bin_types
        {
            return Err(Error::invalid(format!(
                "invalid 'extra_resources'; expected one entry per bin type or no entry at all; \
                 entries: {}; number of bin types: {}.",
                parameters.extra_resources.len(),
                number_of_bin_types
            )));
        }

        // Precedences.
        for &(dominated_item_type_id, dominating_item_type_id) in &parameters.precedences {
            for item_type_id in [dominated_item_type_id, dominating_item_type_id] {
                if item_type_id < 0 || item_type_id >= instance.number_of_item_types() {
                    return Err(Error::invalid(format!(
                        "invalid item type {} in a master precedence.",
                        item_type_id
                    )));
                }
            }
        }

        // Bin instance upper bounds.
        let bin_type_upper_bounds = if parameters.bin_type_upper_bounds.is_empty() {
            compute_bin_type_upper_bounds(instance, objective, parameters)
        } else {
            parameters.bin_type_upper_bounds.clone()
        };
        if bin_type_upper_bounds.len() != number_of_bin_types {
            return Err(Error::invalid(format!(
                "invalid 'bin_type_upper_bounds'; expected one entry per bin type; entries: {}; \
                 number of bin types: {}.",
                bin_type_upper_bounds.len(),
                number_of_bin_types
            )));
        }
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let bound = bin_type_upper_bounds[bin_type_id as usize];
            if bound < bin_type.copies_min || bound > bin_type.copies {
                return Err(Error::invalid(format!(
                    "invalid master bin type upper bound {} for bin type {}; it must be in \
                     [{}, {}] ('copies_min' .. 'copies').",
                    bound, bin_type_id, bin_type.copies_min, bin_type.copies
                )));
            }
        }

        // Numerical conditioning (power-of-two coefficient scaling only; it
        // does not change the optimal assignment).
        let mut largest_bin_area: i64 = 0;
        for bin_type in instance.bin_types() {
            largest_bin_area = largest_bin_area.max(bin_type.area());
        }
        let multiplier_area = largest_power_of_two_lesser_or_equal(largest_bin_area as f64);
        let multiplier_profit =
            largest_power_of_two_lesser_or_equal(instance.largest_item_profit());

        // Resources constraining a bin ('penalize' resources never do: they
        // are handled as an objective term below): user-defined resources plus
        // the extra ones of the parameters, for every bin type.
        let mut resources: Vec<Vec<MasterResource>> = Vec::with_capacity(number_of_bin_types);
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let mut bin_type_resources: Vec<MasterResource> = bin_type
                .resources
                .iter()
                .filter(|resource| !resource.penalize)
                .map(|resource| MasterResource {
                    capacity: resource.capacity,
                    consumption: resource.item_consumptions.clone(),
                })
                .collect();
            if !parameters.extra_resources.is_empty() {
                bin_type_resources.extend(
                    parameters.extra_resources[bin_type_id as usize]
                        .iter()
                        .cloned(),
                );
            }
            for resource in &bin_type_resources {
                for (item_type_id, _) in &resource.consumption {
                    if *item_type_id < 0 || *item_type_id >= instance.number_of_item_types() {
                        return Err(Error::invalid(format!(
                            "invalid item type {} in a resource of bin type {}.",
                            item_type_id, bin_type_id
                        )));
                    }
                }
            }
            resources.push(bin_type_resources);
        }

        let mut lp = LinearProgram::new();
        let mut number_of_constraints = 0usize;
        let mut trivially_infeasible = false;

        // Variables: y_{t,k}.
        let mut y: Vec<Vec<Option<LpVariable>>> = Vec::with_capacity(number_of_bin_types);
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
            let mut bin_type_y: Vec<Option<LpVariable>> =
                vec![None; number_of_bin_instances as usize];
            if objective.uses_y() {
                let objective_coefficient = match objective {
                    MasterObjective::NumberOfBins => 1.0,
                    MasterObjective::BinCost => bin_type.cost,
                    _ => 0.0,
                };
                for bin_instance_pos in 0..number_of_bin_instances {
                    let mandatory = bin_instance_pos < bin_type.copies_min;
                    bin_type_y[bin_instance_pos as usize] = Some(lp.add_integer_variable(
                        objective_coefficient,
                        if mandatory { 1.0 } else { 0.0 },
                        1.0,
                    ));
                }
            }
            y.push(bin_type_y);
        }

        // Item types sorted by ascending number of copies (ties broken by
        // item type id): the global labeling order used by the pigeonhole
        // symmetry breaking below.
        let mut item_type_order: Vec<ItemTypeId> = (0..instance.number_of_item_types()).collect();
        item_type_order
            .sort_by_key(|item_type_id| (instance.item_type(*item_type_id).copies, *item_type_id));
        let mut cumulative_supply: Vec<Vec<ItemPos>> =
            vec![vec![0; number_of_bin_types]; number_of_item_types];
        for bin_type_id in 0..instance.number_of_bin_types() {
            let mut cumulative: ItemPos = 0;
            for item_type_id in &item_type_order {
                if !instance.item_type_fits_bin_type(*item_type_id, bin_type_id) {
                    continue;
                }
                cumulative += instance.item_type(*item_type_id).copies;
                cumulative_supply[*item_type_id as usize][bin_type_id as usize] = cumulative;
            }
        }

        // Maximum number of copies of an item type that could ever fit in a
        // bin instance, by area alone.
        let mut copies_bound: Vec<Vec<ItemPos>> =
            vec![vec![0; number_of_bin_types]; number_of_item_types];
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            for bin_type_id in 0..instance.number_of_bin_types() {
                if !instance.item_type_fits_bin_type(item_type_id, bin_type_id) {
                    continue;
                }
                let bin_type = instance.bin_type(bin_type_id);
                let by_area = bin_type.area() / item_type.area();
                copies_bound[item_type_id as usize][bin_type_id as usize] =
                    item_type.copies.min(by_area);
            }
        }

        // Variables: x_{i,t,k,c}.
        let is_knapsack_objective = objective == MasterObjective::ItemProfit;
        let mut x: Vec<Vec<Vec<Vec<LpVariable>>>> =
            vec![vec![Vec::new(); number_of_bin_types]; number_of_item_types];
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            let objective_coefficient = if is_knapsack_objective {
                item_type.profit / multiplier_profit
            } else {
                0.0
            };
            for bin_type_id in 0..instance.number_of_bin_types() {
                if !instance.item_type_fits_bin_type(item_type_id, bin_type_id) {
                    continue;
                }
                let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
                let bound = copies_bound[item_type_id as usize][bin_type_id as usize];
                let cumulative = cumulative_supply[item_type_id as usize][bin_type_id as usize];
                let mut bin_type_x: Vec<Vec<LpVariable>> =
                    Vec::with_capacity(number_of_bin_instances as usize);
                for bin_instance_pos in 0..number_of_bin_instances {
                    // Pigeonhole symmetry breaking: relabeling the bin
                    // instances of a bin type by increasing smallest global
                    // item label (bin instances of a type are
                    // interchangeable), bin instance `k` only ever contains
                    // labels >= k + 1, so it holds at most
                    // `cumulative - k` copies of the item type.
                    let pigeonhole = (cumulative - bin_instance_pos).max(0);
                    let number_of_slots = bound.min(pigeonhole);
                    let mut slots: Vec<LpVariable> = Vec::with_capacity(number_of_slots as usize);
                    for _ in 0..number_of_slots {
                        slots.push(lp.add_integer_variable(objective_coefficient, 0.0, 1.0));
                    }
                    bin_type_x.push(slots);
                }
                x[item_type_id as usize][bin_type_id as usize] = bin_type_x;
            }
        }

        // Constraints: dominated copies.
        // x_{i,t,k,c+1} <= x_{i,t,k,c} <=> 0 <= x_{i,t,k,c} - x_{i,t,k,c+1}.
        for item_type_id in 0..instance.number_of_item_types() {
            for bin_type_id in 0..instance.number_of_bin_types() {
                if x[item_type_id as usize][bin_type_id as usize].is_empty() {
                    continue;
                }
                let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
                for bin_instance_pos in 0..number_of_bin_instances {
                    let slots =
                        &x[item_type_id as usize][bin_type_id as usize][bin_instance_pos as usize];
                    for copy in 0..slots.len().saturating_sub(1) {
                        lp.add_constraint(
                            &[(slots[copy], 1.0), (slots[copy + 1], -1.0)],
                            0.0,
                            f64::INFINITY,
                        );
                        number_of_constraints += 1;
                    }
                }
            }
        }

        // Constraints: demand.
        // copies_min_i <= sum_{t,k,c} x_{i,t,k,c} <= copies_i
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            let mut coefficients: Vec<(LpVariable, f64)> = Vec::new();
            for bin_type_id in 0..instance.number_of_bin_types() {
                for slots in &x[item_type_id as usize][bin_type_id as usize] {
                    for variable in slots {
                        coefficients.push((*variable, 1.0));
                    }
                }
            }
            add_row(
                &mut lp,
                &mut number_of_constraints,
                &mut trivially_infeasible,
                coefficients,
                item_type.copies_min as f64,
                item_type.copies as f64,
            );
        }

        // Constraints: area capacity.
        // With a y variable:
        //     sum_{i,c} area_i * x_{i,t,k,c} <= area_t * y_{t,k}
        // Without: sum_{i,c} area_i * x_{i,t,k,c} <= area_t.
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
            let bin_area = bin_type.area() as f64 / multiplier_area;
            for bin_instance_pos in 0..number_of_bin_instances {
                let mut coefficients: Vec<(LpVariable, f64)> = Vec::new();
                for item_type_id in 0..instance.number_of_item_types() {
                    if x[item_type_id as usize][bin_type_id as usize].is_empty() {
                        continue;
                    }
                    let item_area =
                        instance.item_type(item_type_id).area() as f64 / multiplier_area;
                    for variable in
                        &x[item_type_id as usize][bin_type_id as usize][bin_instance_pos as usize]
                    {
                        coefficients.push((*variable, item_area));
                    }
                }
                match y[bin_type_id as usize][bin_instance_pos as usize] {
                    Some(y_variable) => {
                        coefficients.push((y_variable, -bin_area));
                        add_row(
                            &mut lp,
                            &mut number_of_constraints,
                            &mut trivially_infeasible,
                            coefficients,
                            f64::NEG_INFINITY,
                            0.0,
                        );
                    }
                    None => {
                        add_row(
                            &mut lp,
                            &mut number_of_constraints,
                            &mut trivially_infeasible,
                            coefficients,
                            f64::NEG_INFINITY,
                            bin_area,
                        );
                    }
                }
            }
        }

        // Constraints: resource capacity.
        // With a y variable:
        //     sum_{i,c} consumption_{i,r}(c) * x_{i,t,k,c} <= capacity_{t,r} * y_{t,k}
        // Without: sum_{i,c} consumption_{i,r}(c) * x_{i,t,k,c} <= capacity_{t,r}.
        for bin_type_id in 0..instance.number_of_bin_types() {
            let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
            for resource in &resources[bin_type_id as usize] {
                for bin_instance_pos in 0..number_of_bin_instances {
                    let mut coefficients: Vec<(LpVariable, f64)> = Vec::new();
                    for (item_type_id, schedule) in &resource.consumption {
                        if x[*item_type_id as usize][bin_type_id as usize].is_empty() {
                            continue;
                        }
                        let slots = &x[*item_type_id as usize][bin_type_id as usize]
                            [bin_instance_pos as usize];
                        for (copy, variable) in slots.iter().enumerate() {
                            let consumption = schedule_consumption(schedule, copy as ItemPos);
                            if consumption != 0.0 {
                                coefficients.push((*variable, consumption));
                            }
                        }
                    }
                    match y[bin_type_id as usize][bin_instance_pos as usize] {
                        Some(y_variable) => {
                            coefficients.push((y_variable, -resource.capacity));
                            add_row(
                                &mut lp,
                                &mut number_of_constraints,
                                &mut trivially_infeasible,
                                coefficients,
                                f64::NEG_INFINITY,
                                0.0,
                            );
                        }
                        None => {
                            add_row(
                                &mut lp,
                                &mut number_of_constraints,
                                &mut trivially_infeasible,
                                coefficients,
                                f64::NEG_INFINITY,
                                resource.capacity,
                            );
                        }
                    }
                }
            }
        }

        // Constraints: penalized resources ('Knapsack' objective only).
        //
        // Port of 'add_penalize_resource_constraints'
        // ('onedimensional/milp_assignment.cpp:408-530'). A 'penalize'
        // resource never constrains feasibility: it only subtracts its
        // penalty from the objective whenever its threshold is reached. Only
        // the 'threshold_schedule(N)' shape is modelled: one binary 'psi_k'
        // per bin instance, 1 iff at least 'capacity + 1' of the involved
        // item copies are packed together, forced by one row per
        // size-'threshold' subset S of the presence units (the first 'N'
        // copies of every involved item type)
        //     sum_{u in S} x_u - psi_k <= threshold - 1,
        // and costed by '-penalty / multiplier_profit': the objective is
        // maximized for 'Knapsack', so a positive coefficient would rather
        // leave 'psi_k' at 0 and the penalty is only subtracted when the row
        // forces it. Resources with another shape, and 'penalize' resources of
        // the other objectives, are ignored (they never constrain
        // feasibility, and upstream only ever models them through this
        // function, for 'Knapsack').
        if is_knapsack_objective {
            for bin_type_id in 0..instance.number_of_bin_types() {
                let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
                for resource in supported_penalize_resources(instance, bin_type_id) {
                    let threshold = resource.capacity.round() as ItemPos + 1;
                    // Flattened presence units of the resource: the first 'N'
                    // copies of every involved item type.
                    let mut units: Vec<(ItemTypeId, ItemPos)> = Vec::new();
                    for (item_type_id, item_type_threshold) in &resource.thresholds {
                        for copy in 0..*item_type_threshold {
                            units.push((*item_type_id, copy));
                        }
                    }
                    if (units.len() as ItemPos) < threshold {
                        // No bin instance can ever reach the threshold.
                        continue;
                    }
                    for bin_instance_pos in 0..number_of_bin_instances {
                        // Presence variables which actually exist in this bin
                        // instance (a copy index past its slot list can never
                        // be packed there).
                        let mut presence_variables: Vec<LpVariable> = Vec::new();
                        for (item_type_id, copy) in &units {
                            if x[*item_type_id as usize][bin_type_id as usize].is_empty() {
                                continue;
                            }
                            let slots = &x[*item_type_id as usize][bin_type_id as usize]
                                [bin_instance_pos as usize];
                            if (*copy as usize) < slots.len() {
                                presence_variables.push(slots[*copy as usize]);
                            }
                        }
                        if (presence_variables.len() as ItemPos) < threshold {
                            // Fewer units than the threshold: no subset of the
                            // required size exists, so 'psi_k' could never be
                            // forced to 1. It is not created at all (upstream
                            // skips it too: it would stay free for a negative
                            // penalty).
                            continue;
                        }
                        let psi_variable = lp.add_integer_variable(
                            -resource.penalty / multiplier_profit,
                            0.0,
                            1.0,
                        );
                        // One row per size-'threshold' subset of the presence
                        // variables, enumerated with the standard combination
                        // odometer.
                        let mut combination: Vec<usize> = (0..threshold as usize).collect();
                        loop {
                            let mut coefficients: Vec<(LpVariable, f64)> =
                                Vec::with_capacity(combination.len() + 1);
                            for index in &combination {
                                coefficients.push((presence_variables[*index], 1.0));
                            }
                            coefficients.push((psi_variable, -1.0));
                            add_row(
                                &mut lp,
                                &mut number_of_constraints,
                                &mut trivially_infeasible,
                                coefficients,
                                f64::NEG_INFINITY,
                                (threshold - 1) as f64,
                            );
                            // Advance to the next combination, or stop once
                            // none is left.
                            let mut position = combination.len() as isize - 1;
                            while position >= 0 {
                                let position_usize = position as usize;
                                if combination[position_usize]
                                    != presence_variables.len() - combination.len() + position_usize
                                {
                                    break;
                                }
                                position -= 1;
                            }
                            if position < 0 {
                                break;
                            }
                            let position_usize = position as usize;
                            combination[position_usize] += 1;
                            for next_position in (position_usize + 1)..combination.len() {
                                combination[next_position] = combination[next_position - 1] + 1;
                            }
                        }
                    }
                }
            }
        }

        // Constraints: item type precedence.
        //
        // A unit of the dominated item type may only be used if every copy of
        // the dominating item type is used: with an auxiliary binary `z`,
        //     sum(all dominating copies) >= copies_dominating * z
        //     sum(all dominated copies)  <= copies_dominated * z.
        // The auxiliary `z` is only needed to express "all copies, anywhere";
        // it is not tied to a specific bin.
        for &(dominated_item_type_id, dominating_item_type_id) in &parameters.precedences {
            if dominated_item_type_id == dominating_item_type_id {
                // A precedence of an item type with itself is vacuous.
                continue;
            }
            let dominated_item_type = instance.item_type(dominated_item_type_id);
            let dominating_item_type = instance.item_type(dominating_item_type_id);
            let z_variable = lp.add_integer_variable(0.0, 0.0, 1.0);

            // sum(all dominating copies) - copies_dominating * z >= 0
            let mut coefficients: Vec<(LpVariable, f64)> = Vec::new();
            for bin_type_id in 0..instance.number_of_bin_types() {
                for slots in &x[dominating_item_type_id as usize][bin_type_id as usize] {
                    for variable in slots {
                        coefficients.push((*variable, 1.0));
                    }
                }
            }
            coefficients.push((z_variable, -(dominating_item_type.copies as f64)));
            add_row(
                &mut lp,
                &mut number_of_constraints,
                &mut trivially_infeasible,
                coefficients,
                0.0,
                f64::INFINITY,
            );

            // sum(all dominated copies) - copies_dominated * z <= 0
            let mut coefficients: Vec<(LpVariable, f64)> = Vec::new();
            for bin_type_id in 0..instance.number_of_bin_types() {
                for slots in &x[dominated_item_type_id as usize][bin_type_id as usize] {
                    for variable in slots {
                        coefficients.push((*variable, 1.0));
                    }
                }
            }
            coefficients.push((z_variable, -(dominated_item_type.copies as f64)));
            add_row(
                &mut lp,
                &mut number_of_constraints,
                &mut trivially_infeasible,
                coefficients,
                f64::NEG_INFINITY,
                0.0,
            );
        }

        // Constraints: bin type usage order (BinPacking): a single chain over
        // the whole flat sequence of bin instances - all instances of a type
        // are used before any instance of the next type. The chain also
        // subsumes the plain within-type ordering.
        // Symmetry breaking (VariableSizedBinPacking): y_{t,k} >= y_{t,k+1}
        // within each bin type only.
        match objective {
            MasterObjective::NumberOfBins => {
                let mut previous_y_variable: Option<LpVariable> = None;
                for bin_type_id in 0..instance.number_of_bin_types() {
                    let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
                    for bin_instance_pos in 0..number_of_bin_instances {
                        let y_variable = y[bin_type_id as usize][bin_instance_pos as usize];
                        if let Some(y_variable) = y_variable {
                            if let Some(previous_y_variable) = previous_y_variable {
                                lp.add_constraint(
                                    &[(previous_y_variable, 1.0), (y_variable, -1.0)],
                                    0.0,
                                    f64::INFINITY,
                                );
                                number_of_constraints += 1;
                            }
                            previous_y_variable = Some(y_variable);
                        }
                    }
                }
            }
            MasterObjective::BinCost => {
                for bin_type_id in 0..instance.number_of_bin_types() {
                    let number_of_bin_instances = bin_type_upper_bounds[bin_type_id as usize];
                    for bin_instance_pos in 0..number_of_bin_instances.saturating_sub(1) {
                        let y_variable = y[bin_type_id as usize][bin_instance_pos as usize];
                        let next_y_variable =
                            y[bin_type_id as usize][(bin_instance_pos + 1) as usize];
                        if let (Some(y_variable), Some(next_y_variable)) =
                            (y_variable, next_y_variable)
                        {
                            lp.add_constraint(
                                &[(y_variable, 1.0), (next_y_variable, -1.0)],
                                0.0,
                                f64::INFINITY,
                            );
                            number_of_constraints += 1;
                        }
                    }
                }
            }
            _ => {}
        }

        Ok(MasterModel {
            objective,
            bin_type_upper_bounds,
            y,
            x,
            resources,
            precedences: parameters.precedences.clone(),
            lp,
            number_of_constraints,
            trivially_infeasible,
        })
    }

    /// Objective of the master problem.
    pub fn objective(&self) -> MasterObjective {
        self.objective
    }

    /// Bin instance upper bounds of the model.
    pub fn bin_type_upper_bounds(&self) -> &[BinPos] {
        &self.bin_type_upper_bounds
    }

    /// Number of variables of the MILP.
    pub fn number_of_variables(&self) -> usize {
        self.lp.number_of_variables()
    }

    /// Number of constraints of the MILP (rows with at least one variable).
    pub fn number_of_constraints(&self) -> usize {
        self.number_of_constraints
    }

    /// Whether the model is infeasible without even calling the solver (a
    /// row with no variable, e.g. an item type which fits no bin type while
    /// being mandatory).
    pub fn is_trivially_infeasible(&self) -> bool {
        self.trivially_infeasible
    }

    /// Solve the MILP.
    pub fn solve(&self, time_limit: Option<f64>) -> LpSolution {
        if self.trivially_infeasible {
            return LpSolution {
                status: LpStatus::Infeasible,
                objective: f64::NAN,
                values: Vec::new(),
                duals: Vec::new(),
            };
        }
        self.lp.solve(self.objective.is_maximized(), time_limit)
    }

    /// Build a master solution from the values of a MILP solution.
    pub fn retrieve_solution(&self, instance: &Instance, values: &[f64]) -> Result<MasterSolution> {
        let number_of_bin_types = instance.number_of_bin_types() as usize;
        let mut solution = MasterSolution::default();
        for bin_type_id in 0..number_of_bin_types {
            let number_of_bin_instances = self.bin_type_upper_bounds[bin_type_id];
            for bin_instance_pos in 0..number_of_bin_instances {
                let y_value = self.y[bin_type_id][bin_instance_pos as usize]
                    .map(|variable| values[variable.index()]);
                if let Some(y_value) = y_value {
                    // The bin instance is not used.
                    if y_value < 0.5 {
                        continue;
                    }
                }
                let mut items: Vec<(ItemTypeId, ItemPos)> = Vec::new();
                for (item_type_id, item_type_x) in self.x.iter().enumerate() {
                    if item_type_x[bin_type_id].is_empty() {
                        continue;
                    }
                    let slots = &item_type_x[bin_type_id][bin_instance_pos as usize];
                    let mut copies: ItemPos = 0;
                    for variable in slots {
                        if values[variable.index()] > 0.5 {
                            copies += 1;
                        }
                    }
                    if copies > 0 {
                        items.push((item_type_id as ItemTypeId, copies));
                    }
                }
                // Without a `y` variable, the bin instance is simply
                // available: only the non-empty ones are part of the
                // solution.
                if y_value.is_none() && items.is_empty() {
                    continue;
                }
                solution.bins.push(MasterBin {
                    bin_type_id: bin_type_id as BinTypeId,
                    items,
                });
            }
        }
        self.validate_solution(instance, &solution)?;
        Ok(solution)
    }

    /// Objective value of a master solution (recomputed from the instance,
    /// so the solver's coefficient scaling cannot leak out).
    pub fn objective_value(&self, instance: &Instance, solution: &MasterSolution) -> f64 {
        solution.objective(instance, self.objective)
    }

    /// Check that a retrieved assignment satisfies every constraint modelled
    /// by the MILP, and the part of the instance model the MILP is allowed to
    /// relax (2D geometry, weights, defects, ...) is deliberately not checked
    /// here.
    fn validate_solution(&self, instance: &Instance, solution: &MasterSolution) -> Result<()> {
        let number_of_item_types = instance.number_of_item_types() as usize;
        let mut item_copies = vec![0 as ItemPos; number_of_item_types];
        for bin in &solution.bins {
            if bin.bin_type_id < 0 || bin.bin_type_id >= instance.number_of_bin_types() {
                return Err(Error::invalid(format!(
                    "master solution has an invalid bin type {}.",
                    bin.bin_type_id
                )));
            }
            let bin_type = instance.bin_type(bin.bin_type_id);
            let mut area: i64 = 0;
            let mut bin_item_copies = vec![0 as ItemPos; number_of_item_types];
            for (item_type_id, copies) in &bin.items {
                if *item_type_id < 0 || *item_type_id >= instance.number_of_item_types() {
                    return Err(Error::invalid(format!(
                        "master solution has an invalid item type {}.",
                        item_type_id
                    )));
                }
                if *copies <= 0 {
                    return Err(Error::invalid(format!(
                        "master solution has {} copies of item type {}.",
                        copies, item_type_id
                    )));
                }
                if !instance.item_type_fits_bin_type(*item_type_id, bin.bin_type_id) {
                    return Err(Error::invalid(format!(
                        "master solution packs item type {} in bin type {} although it does \
                         not fit.",
                        item_type_id, bin.bin_type_id
                    )));
                }
                let item_type = instance.item_type(*item_type_id);
                item_copies[*item_type_id as usize] += copies;
                bin_item_copies[*item_type_id as usize] += copies;
                area += copies * item_type.area();
            }
            if area > bin_type.area() {
                return Err(Error::invalid(format!(
                    "master solution packs an area of {} in bin type {} whose area is {}.",
                    area,
                    bin.bin_type_id,
                    bin_type.area()
                )));
            }
            // Resources (with their tolerance: the retrieved binaries are
            // within HiGHS' integrality tolerance, and the schedules may be
            // floating-point).
            for resource in &self.resources[bin.bin_type_id as usize] {
                let mut consumption = 0.0;
                for (item_type_id, schedule) in &resource.consumption {
                    consumption += MasterResource::consumption_of(
                        schedule,
                        bin_item_copies[*item_type_id as usize],
                    );
                }
                if strictly_greater_resource(
                    consumption,
                    resource.capacity,
                    compute_resource_tolerance(resource.capacity),
                ) {
                    return Err(Error::invalid(format!(
                        "master solution has a consumption of {} in a bin type {} resource whose \
                         capacity is {}.",
                        consumption, bin.bin_type_id, resource.capacity
                    )));
                }
            }
        }

        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            if item_copies[item_type_id as usize] > item_type.copies {
                return Err(Error::invalid(format!(
                    "master solution packs {} copies of item type {} but only {} are \
                     available.",
                    item_copies[item_type_id as usize], item_type_id, item_type.copies
                )));
            }
            if item_copies[item_type_id as usize] < item_type.copies_min {
                return Err(Error::invalid(format!(
                    "master solution packs {} copies of item type {} but at least {} are \
                     required.",
                    item_copies[item_type_id as usize], item_type_id, item_type.copies_min
                )));
            }
        }

        for &(dominated_item_type_id, dominating_item_type_id) in &self.precedences {
            if dominated_item_type_id == dominating_item_type_id {
                continue;
            }
            let dominated_copies = item_copies[dominated_item_type_id as usize];
            let dominating_copies = item_copies[dominating_item_type_id as usize];
            if dominated_copies > 0
                && dominating_copies != instance.item_type(dominating_item_type_id).copies
            {
                return Err(Error::invalid(format!(
                    "master solution packs {} copies of item type {} without packing every copy \
                     of the dominating item type {} as required by a precedence.",
                    dominated_copies, dominated_item_type_id, dominating_item_type_id
                )));
            }
        }

        // Bin type usage order (`BinPacking`): the used bins must be a prefix
        // of the flat sequence.
        if self.objective == MasterObjective::NumberOfBins {
            let mut previous_bin_type_id: BinTypeId = -1;
            for bin in &solution.bins {
                if bin.bin_type_id < previous_bin_type_id {
                    return Err(Error::invalid(
                        "master solution does not use the bin types in order.",
                    ));
                }
                previous_bin_type_id = bin.bin_type_id;
            }
            let mut prefix_complete = true;
            for bin_type_id in 0..instance.number_of_bin_types() {
                let used = solution.bin_copies(bin_type_id);
                let bound = self.bin_type_upper_bounds[bin_type_id as usize];
                if !prefix_complete && used > 0 {
                    return Err(Error::invalid(
                        "master solution does not use the bin instances in order.",
                    ));
                }
                if used < bound {
                    prefix_complete = false;
                }
            }
        }

        Ok(())
    }
}

/// Compute the default bin instance upper bounds of a master problem.
///
/// Every bound is a valid upper bound on the number of bin instances of the
/// bin type used by an optimal master solution, so that the MILP can be built
/// on a prefix of the available bin instances without cutting off an optimum.
/// The base bound is the number of copies of the bin type (`copies`); it is
/// tightened:
///
/// - for `BinPacking`, by packing every item copy with a
///   first-fit-decreasing area heuristic into the flat sequence of bin
///   instances (a feasible area assignment, so its prefix length bounds the
///   optimum; upstream does the same from a tree-search solution);
/// - for `VariableSizedBinPacking` with non-negative bin costs, by the
///   first-fit-decreasing number of bins of that type needed to pack every
///   item copy that fits it alone (an optimal solution never uses more bins of
///   a non-negative-cost type than the standalone packing of everything it
///   could hold: re-packing those items into fewer bins never increases the
///   cost). When resources constrain the bin type, the heuristic is not run
///   (it only checks areas) and the bound falls back to
///   `max(copies_min, total copies of the item types that fit the type)`,
///   which stays valid because every non-mandatory used bin holds at least one
///   item and dropping an empty non-mandatory bin never worsens a
///   non-negative cost.
///
/// When the heuristic does not manage to pack everything within the available
/// bin copies, the plain bound is kept. The bounds are only a performance
/// knob: any valid explicit bound may be passed in
/// [`MasterParameters::bin_type_upper_bounds`] instead.
fn compute_bin_type_upper_bounds(
    instance: &Instance,
    objective: MasterObjective,
    parameters: &MasterParameters,
) -> Vec<BinPos> {
    match objective {
        MasterObjective::NumberOfBins => {
            compute_bin_type_upper_bounds_bin_packing(instance, parameters)
        }
        MasterObjective::BinCost => {
            compute_bin_type_upper_bounds_variable_sized_bin_packing(instance, parameters)
        }
        _ => {
            let mut bin_type_upper_bounds =
                Vec::with_capacity(instance.number_of_bin_types() as usize);
            for bin_type in instance.bin_types() {
                bin_type_upper_bounds.push(bin_type.copies);
            }
            bin_type_upper_bounds
        }
    }
}

/// Whether a bin type has a resource which actually constrains the master
/// (a `penalize` resource never constrains feasibility).
fn bin_type_has_constraining_resource(bin_type: &BinType) -> bool {
    bin_type.resources.iter().any(|resource| !resource.penalize)
}

/// First-fit-decreasing area packing of every item copy into the flat sequence
/// of the instance's bin instances; returns the number of bin instances of the
/// prefix needed, or `None` when not everything could be packed.
///
/// The packing respects the part of the instance model the master models
/// (area capacities, 2D fit and eligibility); items are packed in the flat bin
/// order, so the used instances are always a prefix.
fn first_fit_decreasing_prefix(instance: &Instance) -> Option<BinPos> {
    let mut item_type_order: Vec<ItemTypeId> = (0..instance.number_of_item_types()).collect();
    item_type_order.sort_by_key(|item_type_id| {
        (
            std::cmp::Reverse(instance.item_type(*item_type_id).area()),
            *item_type_id,
        )
    });
    let mut remaining: Vec<ItemPos> = instance
        .item_types()
        .iter()
        .map(|item_type| item_type.copies)
        .collect();
    let mut remaining_total: ItemPos = remaining.iter().sum();
    let mut used_bins: BinPos = 0;
    for bin_pos in 0..instance.number_of_bins() {
        if remaining_total == 0 {
            break;
        }
        let bin_type_id = instance.bin_type_id(bin_pos);
        let mut capacity = instance.bin_type(bin_type_id).area();
        used_bins = bin_pos + 1;
        loop {
            let mut placed = false;
            for item_type_id in &item_type_order {
                let index = *item_type_id as usize;
                if remaining[index] == 0 {
                    continue;
                }
                if !instance.item_type_fits_bin_type(*item_type_id, bin_type_id) {
                    continue;
                }
                let area = instance.item_type(*item_type_id).area();
                if area <= capacity {
                    capacity -= area;
                    remaining[index] -= 1;
                    remaining_total -= 1;
                    placed = true;
                    break;
                }
            }
            if !placed {
                break;
            }
        }
    }
    if remaining_total == 0 {
        Some(used_bins)
    } else {
        None
    }
}

/// Upper bounds of the `BinPacking` objective.
fn compute_bin_type_upper_bounds_bin_packing(
    instance: &Instance,
    parameters: &MasterParameters,
) -> Vec<BinPos> {
    let mut bin_type_upper_bounds: Vec<BinPos> = instance
        .bin_types()
        .iter()
        .map(|bin_type| bin_type.copies)
        .collect();
    // The area-only heuristic ignores the resources, which may force more
    // bins: it is only a valid witness when there is none.
    let has_resource = instance
        .bin_types()
        .iter()
        .any(bin_type_has_constraining_resource);
    if has_resource || !parameters.extra_resources.is_empty() {
        return bin_type_upper_bounds;
    }
    let Some(used_bins) = first_fit_decreasing_prefix(instance) else {
        return bin_type_upper_bounds;
    };
    // The flat prefix must also contain the mandatory ('copies_min') bins.
    let mut required_prefix = used_bins;
    let mut start: BinPos = 0;
    for bin_type in instance.bin_types() {
        required_prefix = required_prefix.max(start + bin_type.copies_min);
        start += bin_type.copies;
    }
    let mut start: BinPos = 0;
    for (bin_type_pos, bin_type) in instance.bin_types().iter().enumerate() {
        bin_type_upper_bounds[bin_type_pos] = (required_prefix - start).clamp(0, bin_type.copies);
        start += bin_type.copies;
    }
    bin_type_upper_bounds
}

/// First-fit-decreasing number of bin instances of a bin type needed to pack
/// every copy of every item type that fits it (area capacities only).
fn first_fit_bin_count(instance: &Instance, bin_type_id: BinTypeId) -> ItemPos {
    let capacity = instance.bin_type(bin_type_id).area();
    let mut item_type_order: Vec<ItemTypeId> = (0..instance.number_of_item_types())
        .filter(|item_type_id| instance.item_type_fits_bin_type(*item_type_id, bin_type_id))
        .collect();
    item_type_order.sort_by_key(|item_type_id| {
        (
            std::cmp::Reverse(instance.item_type(*item_type_id).area()),
            *item_type_id,
        )
    });
    let mut loads: Vec<Area> = Vec::new();
    for item_type_id in item_type_order {
        let item_type = instance.item_type(item_type_id);
        for _ in 0..item_type.copies {
            match loads
                .iter_mut()
                .find(|load| **load + item_type.area() <= capacity)
            {
                Some(load) => *load += item_type.area(),
                None => loads.push(item_type.area()),
            }
        }
    }
    loads.len() as ItemPos
}

/// Upper bounds of the `VariableSizedBinPacking` objective.
fn compute_bin_type_upper_bounds_variable_sized_bin_packing(
    instance: &Instance,
    parameters: &MasterParameters,
) -> Vec<BinPos> {
    let mut bin_type_upper_bounds = Vec::with_capacity(instance.number_of_bin_types() as usize);
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let mut bound = bin_type.copies;
        if bin_type.cost >= 0.0 {
            let mut total_item_type_copies: ItemPos = 0;
            for item_type_id in 0..instance.number_of_item_types() {
                if instance.item_type_fits_bin_type(item_type_id, bin_type_id) {
                    total_item_type_copies += instance.item_type(item_type_id).copies;
                }
            }
            let has_resource = bin_type_has_constraining_resource(bin_type)
                || parameters
                    .extra_resources
                    .get(bin_type_id as usize)
                    .is_some_and(|resources| !resources.is_empty());
            let standalone_bins = if has_resource {
                total_item_type_copies
            } else {
                first_fit_bin_count(instance, bin_type_id)
            };
            bound = bin_type
                .copies
                .min(bin_type.copies_min.max(standalone_bins));
        }
        bin_type_upper_bounds.push(bound);
    }
    bin_type_upper_bounds
}

/// Solve the master problem of the rectangle Benders decomposition.
///
/// Builds the MILP of [`MasterModel::build`], solves it, and returns the
/// assignment it found together with the objective and status. A
/// proven-optimal result is a valid bound for the rectangle problem; a
/// proven-infeasible result proves the rectangle problem infeasible. In the
/// other cases the time limit was reached and no solution is reported (the
/// [`crate::lp`] wrapper does not expose the solver's incumbent on a
/// timeout).
pub fn solve_master(instance: &Instance, parameters: &MasterParameters) -> Result<MasterOutput> {
    let model = MasterModel::build(instance, parameters)?;

    if model.is_trivially_infeasible() {
        return Ok(MasterOutput {
            status: MasterStatus::Infeasible,
            objective: f64::NAN,
            objective_kind: model.objective,
            solution: MasterSolution::default(),
            bin_type_upper_bounds: model.bin_type_upper_bounds.clone(),
            number_of_variables: model.number_of_variables(),
            number_of_constraints: model.number_of_constraints(),
        });
    }

    // No variable at all: nothing to decide, and every constraint is a
    // trivially satisfied empty row (the trivially infeasible ones were
    // handled above), so the empty assignment is optimal.
    if model.number_of_variables() == 0 {
        return Ok(MasterOutput {
            status: MasterStatus::Optimal,
            objective: 0.0,
            objective_kind: model.objective,
            solution: MasterSolution::default(),
            bin_type_upper_bounds: model.bin_type_upper_bounds.clone(),
            number_of_variables: 0,
            number_of_constraints: model.number_of_constraints(),
        });
    }

    let lp_solution = model.solve(parameters.time_limit);
    match lp_solution.status {
        LpStatus::Optimal => {
            let solution = model.retrieve_solution(instance, &lp_solution.values)?;
            let objective = model.objective_value(instance, &solution);
            Ok(MasterOutput {
                status: MasterStatus::Optimal,
                objective,
                objective_kind: model.objective,
                solution,
                bin_type_upper_bounds: model.bin_type_upper_bounds.clone(),
                number_of_variables: model.number_of_variables(),
                number_of_constraints: model.number_of_constraints(),
            })
        }
        LpStatus::Infeasible => Ok(MasterOutput {
            status: MasterStatus::Infeasible,
            objective: f64::NAN,
            objective_kind: model.objective,
            solution: MasterSolution::default(),
            bin_type_upper_bounds: model.bin_type_upper_bounds.clone(),
            number_of_variables: model.number_of_variables(),
            number_of_constraints: model.number_of_constraints(),
        }),
        LpStatus::TimeLimit => Ok(MasterOutput {
            status: MasterStatus::TimeLimit,
            objective: f64::NAN,
            objective_kind: model.objective,
            solution: MasterSolution::default(),
            bin_type_upper_bounds: model.bin_type_upper_bounds.clone(),
            number_of_variables: model.number_of_variables(),
            number_of_constraints: model.number_of_constraints(),
        }),
        LpStatus::Unbounded => Err(Error::invalid(
            "the rectangle Benders master problem is unbounded.",
        )),
        LpStatus::Error => Err(Error::invalid(
            "the rectangle Benders master problem MILP failed.",
        )),
    }
}
