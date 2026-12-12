//! Benders decomposition of the `rectangleguillotine` problem.
//!
//! Port of `packingsolver/src/rectangleguillotine/benders_decomposition.{hpp,
//! cpp}` at upstream commit `5a7de6c5` (phase F7.8 of the Benders port).
//!
//! The decomposition needs a MILP solver for its master problem, so the driver
//! is only available in builds with the crate's `lp` feature. Without it,
//! [`benders_decomposition`] falls back to the maximal-spaces heuristic (the
//! historical behaviour of the alternative implementation it replaces) and
//! [`benders_decomposition_supported`] returns `false`.
//!
//! The decomposition alternates between:
//! - a **master problem** over item *areas* (a relaxation of the 2D problem,
//!   solved with the assignment MILP of [`crate::rectangle_master`]); it
//!   decides which copies of which item types go into which bins;
//! - **cut passes** which test the master's candidate against the geometry it
//!   cannot see: dual-feasible-function inequalities
//!   ([`crate::rectangle_dual_feasible_functions`]), incompatible triplets
//!   ([`crate::rectangle_item_subset_incompatibility`]) and, for the bins which
//!   survive them, an actual guillotine feasibility subproblem solved with
//!   [`crate::optimize::optimize`]. Every infeasible bin yields one or more
//!   no-good cuts (on minimal infeasible subsets of its selection), lifted with
//!   [`crate::rectangle_benders::lift_no_good_cut`].
//!
//! Every cut is valid for any selection assigned to a bin of the same bin type,
//! so all of them are added as permanent resources of the master problem.
//! Infeasible-cut pairs are additionally computed once upfront
//! ([`compute_static_bin_type_resources`]), as are the item-type domination
//! precedences ([`compute_item_type_precedences`]).
//!
//! # Ported pieces and Rust adaptations
//!
//! The helpers of the anonymous namespace of `benders_decomposition.cpp` are
//! ported as private functions: `items_incompatible`,
//! `item_type_fits_footprint_of`, `subproblem_parameters`,
//! `selection_feasibility`, `aggregate_units`, `MinimalInfeasibleSubset` and its
//! DFS, `compute_static_bin_type_resources`,
//! `compute_item_type_precedences`, `build_relaxation`, `add_cut_as_resource`
//! (folded into the master-parameter construction), `build_master_instance`
//! (replaced by [`crate::rectangle_master::MasterParameters`]),
//! `aggregate_bin_items`, `resource_cut_consumption`, `cut_violates_solution`,
//! `check_cuts_against_best_solution` and `benders_decomposition_supported`.
//! The upstream `penalized_resource_supported` shape check is reused from the
//! master problem ([`crate::rectangle_master::penalize_resource_supported`])
//! instead of being duplicated.
//!
//! Adaptations (all documented at their definition site):
//! - the master problem is the ported [`crate::rectangle_master`] MILP, built
//!   directly on the non-guillotine relaxation; upstream builds an
//!   `onedimensional::Instance` and solves it with
//!   `onedimensional::milp_assignment`;
//! - [`crate::rectangle_master::MasterParameters`] has no
//!   `bin_packing_goal`/`knapsack_goal`/`variable_sized_bin_packing_goal`
//!   (upstream passes the best master bound so far as a target to its
//!   anytime master solver): those only help performance and the loop stops
//!   on the same conditions without them;
//! - `penalize` resources are supported in the `threshold_schedule(N)` shape
//!   upstream supports: [`crate::rectangle_master`] models their penalty in the
//!   `Knapsack` objective (and, like upstream's `milp_assignment`, ignores
//!   them for the other objectives, where they never constrain feasibility).
//!   [`benders_decomposition_supported`] keeps upstream's gate by asking the
//!   master's own [`crate::rectangle_master::penalize_resource_supported`] on
//!   the relaxation's resources, so it accepts the supported shapes and
//!   rejects the unsupported ones (a penalized resource with another shape is
//!   ignored by the master, which would make the `Knapsack` master objective a
//!   relaxation of the real net profit instead of the real one). Like upstream
//!   and the master's encoding, a non-negative penalty is assumed;
//! - [`crate::optimize::optimize`] does not expose a "proven infeasible" flag
//!   for every algorithm; [`selection_feasibility`] maps the
//!   `no feasible solution found` error of an *uninterrupted* sub-solve to
//!   [`SelectionFeasibility::ProvenInfeasible`] and falls back to
//!   [`SelectionFeasibility::Unknown`] on a timeout. This is the Rust
//!   equivalent of upstream's `Output::is_proven_infeasible` and preserves
//!   upstream's behaviour: an unknown infeasibility is still turned into a
//!   (speculative) cut, but taints `all_cuts_proven_infeasible` so that the
//!   master's bound is never trusted;
//! - the driver parameter struct of this phase keeps only `time_limit`,
//!   because [`crate::optimize::optimize_benders_decomposition`] builds it
//!   with a struct literal and does not forward the optimization mode or the
//!   `master_problem_use_*` flags; the full upstream parameter list is
//!   [`crate::rectangle_benders::BendersDecompositionParameters`], accepted by
//!   [`benders_decomposition_with_parameters`];
//! - the lifting of the no-good cuts uses
//!   [`crate::rectangle_benders::lift_no_good_cut`]; until its final body
//!   lands (F7.6) it returns the original cut, which is weaker but sound.
//! - the item-type domination precedences are only declared for resource-free
//!   instances: the domination exchange argument preserves the geometric
//!   relaxation but not a bin type's resource consumptions, so upstream's
//!   unconditional declaration can cut off resource-feasible selections (see
//!   [`compute_item_type_precedences`]); they are a pure pruning, so skipping
//!   them can never lose a feasible solution;
//! - an infeasible sub-solution with a non-empty solution pool (a partial
//!   packing found by a heuristic sub-solve) is not appended to the current
//!   iteration's solution: its bin is infeasible and the iteration adds a
//!   no-good cut for it anyway, so only the partial bins of an already
//!   discarded candidate differ from upstream.

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::output::{Output, SolutionPool};
use crate::types::Counter;

#[cfg(feature = "lp")]
use std::time::Instant;

#[cfg(feature = "lp")]
use crate::rectangle::{
    BinTypeId, Instance as RectangleInstance, InstanceBuilder as RectangleInstanceBuilder, ItemPos,
    ItemTypeId, Objective,
};
#[cfg(feature = "lp")]
use crate::rectangle_benders::{
    lift_no_good_cut, threshold_schedule, BendersDecompositionParameters as LiftingParameters,
    ResourceCut,
};
#[cfg(feature = "lp")]
use crate::rectangle_dual_feasible_functions::find_most_violated_dual_feasible_function_cut;
#[cfg(feature = "lp")]
use crate::rectangle_item_subset_incompatibility::find_incompatible_triplets;
#[cfg(feature = "lp")]
use crate::rectangle_master::{
    penalize_resource_supported, solve_master, MasterBin, MasterObjective, MasterParameters,
    MasterResource, MasterStatus,
};
#[cfg(feature = "lp")]
use crate::solution::{Solution, SolutionBuilder};
#[cfg(feature = "lp")]
use crate::types::{
    is_variable_sized_bin_packing, schedule_consumption, strictly_greater, BinPos, CutOrientation,
    OptimizationMode, TrimType,
};

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Parameters ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Parameters of the `rectangleguillotine` Benders decomposition.
///
/// See the module documentation for why this adapter struct only keeps the
/// time limit: [`crate::optimize::optimize`] builds it as
/// `BendersDecompositionParameters { time_limit }`. Call
/// [`benders_decomposition_with_parameters`] with
/// [`crate::rectangle_benders::BendersDecompositionParameters`] to control the
/// optimization mode and the other upstream parameters.
#[derive(Clone, Debug)]
pub struct BendersDecompositionParameters {
    /// Maximum total running time of the decomposition, in seconds.
    pub time_limit: f64,
}

impl Default for BendersDecompositionParameters {
    fn default() -> Self {
        BendersDecompositionParameters { time_limit: 10.0 }
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Output /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Output of the `rectangleguillotine` Benders decomposition.
///
/// Port of `rectangleguillotine::BendersDecompositionOutput`
/// (`benders_decomposition.hpp:10-101`): it extends the algorithm output with
/// the iteration counters and the per-pass timings, which the Rust
/// [`Output`] cannot be extended with, so the base output is a field.
pub struct BendersDecompositionOutput<'a> {
    /// Solutions and bounds of the decomposition.
    pub output: Output<'a>,

    /// Number of iterations.
    pub number_of_iterations: Counter,

    /// Number of iterations that stopped early because some bin of the
    /// master's candidate had a dual-feasible-function cut violation (Pass 1),
    /// skipping every later pass that iteration.
    pub number_of_dual_feasible_function_terminations: Counter,

    /// Number of iterations that stopped early because some bin of the
    /// master's candidate had an incompatible-triplet cut violation (Pass 1b),
    /// skipping the feasibility subproblem that iteration.
    pub number_of_triplet_terminations: Counter,

    /// Number of iterations where the feasibility subproblem found at least
    /// one infeasible bin (Pass 2), adding one or more no-good cuts instead of
    /// converging that iteration.
    pub number_of_subproblem_terminations: Counter,

    /// Total time spent building and solving the master problem.
    pub master_time: f64,

    /// Total time spent searching for dual-feasible-function cuts.
    pub dual_feasible_functions_time: f64,

    /// Total time spent searching for incompatible triplets.
    pub triplets_time: f64,

    /// Total time spent solving feasibility subproblems.
    pub subproblem_time: f64,

    /// Total time spent enumerating minimal infeasible subsets.
    pub minimal_infeasible_subsets_time: f64,

    /// Total time spent lifting no-good cuts.
    pub lifting_time: f64,
}

impl<'a> BendersDecompositionOutput<'a> {
    /// Build an empty output for `instance`.
    pub fn new(instance: &'a Instance) -> Self {
        BendersDecompositionOutput {
            output: Output::new(instance),
            number_of_iterations: 0,
            number_of_dual_feasible_function_terminations: 0,
            number_of_triplet_terminations: 0,
            number_of_subproblem_terminations: 0,
            master_time: 0.0,
            dual_feasible_functions_time: 0.0,
            triplets_time: 0.0,
            subproblem_time: 0.0,
            minimal_infeasible_subsets_time: 0.0,
            lifting_time: 0.0,
        }
    }

    /// Pool of the solutions found by the decomposition.
    pub fn solution_pool(&self) -> &SolutionPool<'a> {
        &self.output.solution_pool
    }

    /// Formatted output summary (the base output followed by the counters and
    /// timings of the decomposition).
    pub fn format(&self) -> String {
        let width = 48;
        let mut string = self.output.format(1);
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Number of iterations: ", self.number_of_iterations
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Number of dual feasible function terminations: ",
            self.number_of_dual_feasible_function_terminations
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Number of triplet terminations: ", self.number_of_triplet_terminations
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Number of subproblem terminations: ", self.number_of_subproblem_terminations
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Master time (s): ", self.master_time
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Dual feasible functions time (s): ", self.dual_feasible_functions_time
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Triplets time (s): ", self.triplets_time
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Subproblem time (s): ", self.subproblem_time
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Minimal infeasible subsets time (s): ", self.minimal_infeasible_subsets_time
        ));
        string.push_str(&format!(
            "{:<width$}{}\n",
            "Lifting time (s): ", self.lifting_time
        ));
        string
    }

    /// JSON representation of the output (base output fields plus the
    /// decomposition counters and timings).
    pub fn to_json(&self) -> serde_json::Value {
        let mut json = self.output.to_json();
        if let serde_json::Value::Object(object) = &mut json {
            object.insert(
                "NumberOfIterations".to_string(),
                serde_json::json!(self.number_of_iterations),
            );
            object.insert(
                "NumberOfDualFeasibleFunctionTerminations".to_string(),
                serde_json::json!(self.number_of_dual_feasible_function_terminations),
            );
            object.insert(
                "NumberOfTripletTerminations".to_string(),
                serde_json::json!(self.number_of_triplet_terminations),
            );
            object.insert(
                "NumberOfSubproblemTerminations".to_string(),
                serde_json::json!(self.number_of_subproblem_terminations),
            );
            object.insert(
                "MasterTime".to_string(),
                serde_json::json!(self.master_time),
            );
            object.insert(
                "DualFeasibleFunctionsTime".to_string(),
                serde_json::json!(self.dual_feasible_functions_time),
            );
            object.insert(
                "TripletsTime".to_string(),
                serde_json::json!(self.triplets_time),
            );
            object.insert(
                "SubproblemTime".to_string(),
                serde_json::json!(self.subproblem_time),
            );
            object.insert(
                "MinimalInfeasibleSubsetsTime".to_string(),
                serde_json::json!(self.minimal_infeasible_subsets_time),
            );
            object.insert(
                "LiftingTime".to_string(),
                serde_json::json!(self.lifting_time),
            );
        }
        json
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Deadline /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Time budget of one decomposition run.
#[cfg(feature = "lp")]
struct Deadline {
    start: Instant,
    time_limit: f64,
}

#[cfg(feature = "lp")]
impl Deadline {
    fn new(time_limit: f64) -> Self {
        Deadline {
            start: Instant::now(),
            time_limit,
        }
    }

    fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// `true` iff the time limit is reached (a non-finite limit never ends).
    fn needs_to_end(&self) -> bool {
        self.time_limit.is_finite() && self.elapsed() >= self.time_limit
    }

    /// Remaining time, in seconds (never negative).
    fn remaining(&self) -> f64 {
        if self.time_limit.is_finite() {
            (self.time_limit - self.elapsed()).max(0.0)
        } else {
            f64::INFINITY
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////// Helpers on the relaxation /////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// `true` iff two item types (possibly the same one twice) cannot both be
/// packed together in a single bin of the given type.
///
/// Port of `items_incompatible` (`benders_decomposition.cpp:32-54`): a direct
/// generalization of the single-item "self-incompatible" check.
#[cfg(feature = "lp")]
fn items_incompatible(
    item_type_1: &crate::rectangle::ItemType,
    item_type_2: &crate::rectangle::ItemType,
    bin_type: &crate::rectangle::BinType,
) -> bool {
    // `rectangle::Rectangle::min()` is the shortest side.
    let min_1 = item_type_1.rect.min();
    let min_2 = item_type_2.rect.min();
    (!item_type_1.oriented
        && !item_type_2.oriented
        && min_1 + min_2 > bin_type.rect.max())
        || (item_type_1.oriented
            && item_type_2.oriented
            && item_type_1.rect.x + item_type_2.rect.x > bin_type.rect.x
            && item_type_1.rect.y + item_type_2.rect.y > bin_type.rect.y)
        // A non-oriented item can be rotated to put its shortest side along the
        // axis the two items are side by side along.
        || (!item_type_1.oriented
            && item_type_2.oriented
            && min_1 + item_type_2.rect.x > bin_type.rect.x
            && min_1 + item_type_2.rect.y > bin_type.rect.y)
        || (item_type_1.oriented
            && !item_type_2.oriented
            && item_type_1.rect.x + min_2 > bin_type.rect.x
            && item_type_1.rect.y + min_2 > bin_type.rect.y)
}

/// `true` iff `item_type_2`, in some orientation it is allowed to use, fits
/// within the footprint of `item_type_1`, in *every* orientation
/// `item_type_1` is allowed to use - i.e. wherever `item_type_1` could validly
/// be placed, `item_type_2` could be placed there too.
///
/// Port of `item_type_fits_footprint_of`
/// (`benders_decomposition.cpp:67-86`).
#[cfg(feature = "lp")]
fn item_type_fits_footprint_of(
    item_type_2: &crate::rectangle::ItemType,
    item_type_1: &crate::rectangle::ItemType,
) -> bool {
    let mut footprints_1 = vec![(item_type_1.rect.x, item_type_1.rect.y)];
    if !item_type_1.oriented {
        footprints_1.push((item_type_1.rect.y, item_type_1.rect.x));
    }
    for (width, height) in footprints_1 {
        let fits = (item_type_2.rect.x <= width && item_type_2.rect.y <= height)
            || (!item_type_2.oriented
                && item_type_2.rect.y <= width
                && item_type_2.rect.x <= height);
        if !fits {
            return false;
        }
    }
    true
}

/// Result of checking whether a selection of items fits together in a single
/// bin of a given type.
///
/// Port of `SelectionFeasibility` (`benders_decomposition.cpp:95-100`):
/// `Unknown` means the feasibility subproblem neither found a complete packing
/// nor exhausted the search space within its budget - i.e. it is genuinely
/// inconclusive, not evidence of infeasibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "lp")]
enum SelectionFeasibility {
    Feasible,
    ProvenInfeasible,
    Unknown,
}

/// Parameters of the [`crate::optimize::optimize`] call solving a feasibility
/// subproblem.
///
/// Port of `subproblem_parameters` (`benders_decomposition.cpp:105-119`): the
/// optimization mode is mapped like upstream (`Exact`/`NotAnytimeSequential`
/// are kept, every anytime mode becomes `NotAnytimeDeterministic`).
#[cfg(feature = "lp")]
fn subproblem_parameters(
    parameters: &LiftingParameters,
    time_limit: f64,
) -> crate::optimize::OptimizeParameters {
    let optimization_mode = match parameters.optimization_mode {
        OptimizationMode::Exact => OptimizationMode::Exact,
        OptimizationMode::NotAnytimeSequential => OptimizationMode::NotAnytimeSequential,
        _ => OptimizationMode::NotAnytimeDeterministic,
    };
    crate::optimize::OptimizeParameters {
        time_limit,
        verbosity_level: 0,
        optimization_mode,
        ..Default::default()
    }
}

/// `true` iff `error` is the "no feasible solution found" error of
/// [`crate::optimize::optimize`] (raised when no algorithm found a feasible
/// solution and the instance was not proven infeasible).
///
/// Upstream has an `Output::is_proven_infeasible` flag on every output; the
/// Rust `Output` flag is only set by a few algorithms, so the failure of an
/// uninterrupted sub-solve is used as the port's proof of infeasibility (see
/// [`selection_feasibility`]).
#[cfg(feature = "lp")]
fn is_no_feasible_solution_error(error: &Error) -> bool {
    matches!(
        error,
        Error::Invalid(message) if message == "no feasible solution found for the instance"
    )
}

/// Build a `Feasibility` sub-instance containing a single bin of type
/// `bin_type_id` and the given selection of items.
///
/// Returns the sub-instance and, indexed by sub item type id, the original
/// item type id of each added item type.
#[cfg(feature = "lp")]
fn build_sub_instance(
    instance: &Instance,
    bin_type_id: BinTypeId,
    selected_items: &[(ItemTypeId, ItemPos)],
) -> Result<(Instance, Vec<ItemTypeId>)> {
    let mut sub_instance_builder = crate::builder::InstanceBuilder::new();
    sub_instance_builder.set_objective(Objective::Feasibility);
    sub_instance_builder.set_parameters(instance.parameters().clone());
    let sub_bin_type_id = sub_instance_builder.add_bin_type_from(instance.bin_type(bin_type_id))?;
    sub_instance_builder.set_bin_type_copies(sub_bin_type_id, 1)?;
    sub_instance_builder.set_bin_type_copies_min(sub_bin_type_id, 0)?;

    // Upstream uses the builder's original-instance cache; the Rust builder
    // takes the id mapping explicitly (`-1` for the bin types not added).
    let mut orig_to_new_bin_type = vec![-1; instance.number_of_bin_types() as usize];
    orig_to_new_bin_type[bin_type_id as usize] = sub_bin_type_id;

    let mut sub_to_orig = Vec::new();
    for &(item_type_id, copies) in selected_items {
        if copies <= 0 {
            continue;
        }
        let sub_item_type_id = sub_instance_builder.add_item_type_from(
            instance,
            item_type_id,
            &orig_to_new_bin_type,
        )?;
        sub_instance_builder.set_item_type_copies(sub_item_type_id, copies)?;
        sub_to_orig.push(item_type_id);
    }
    let sub_instance = sub_instance_builder.build()?;
    Ok((sub_instance, sub_to_orig))
}

/// Check whether `selected_items` (copies of item types, possibly zero for
/// some) all fit together in a guillotine packing in a single bin of the given
/// type; see [`SelectionFeasibility`].
///
/// Port of `selection_feasibility` (`benders_decomposition.cpp:126-158`).
#[cfg(feature = "lp")]
fn selection_feasibility(
    instance: &Instance,
    bin_type_id: BinTypeId,
    selected_items: &[(ItemTypeId, ItemPos)],
    parameters: &LiftingParameters,
    deadline: &Deadline,
) -> Result<SelectionFeasibility> {
    // Fast path: an empty selection is trivially feasible (upstream checks it
    // before building the sub-instance too).
    if selected_items.iter().all(|&(_, copies)| copies <= 0) {
        return Ok(SelectionFeasibility::Feasible);
    }

    let (sub_instance, _) = build_sub_instance(instance, bin_type_id, selected_items)?;
    let sub_time_limit = deadline.remaining();
    let sub_parameters = subproblem_parameters(parameters, sub_time_limit);
    let sub_begin = Instant::now();
    let sub_result = crate::optimize::optimize(&sub_instance, &sub_parameters);
    let sub_elapsed = sub_begin.elapsed().as_secs_f64();
    match sub_result {
        Ok(sub_output) => {
            if sub_output.solution_pool.best().feasible() {
                Ok(SelectionFeasibility::Feasible)
            } else if sub_output.is_proven_infeasible {
                Ok(SelectionFeasibility::ProvenInfeasible)
            } else {
                Ok(SelectionFeasibility::Unknown)
            }
        }
        // See the module documentation: the Rust `optimize` entry point does
        // not expose the completeness flag of every algorithm, so an
        // "no feasible solution found" error of an uninterrupted sub-solve is
        // the port's proof of infeasibility. A solve cut short by the time
        // limit stays inconclusive.
        Err(error) => {
            let timed_out =
                deadline.time_limit.is_finite() && sub_elapsed >= (sub_time_limit - 1e-9).max(0.0);
            if timed_out {
                Ok(SelectionFeasibility::Unknown)
            } else if is_no_feasible_solution_error(&error) {
                Ok(SelectionFeasibility::ProvenInfeasible)
            } else {
                Err(error)
            }
        }
    }
}

/// Aggregate a list of item units (flattened, one entry per copy) into
/// `(item_type_id, count)` pairs, skipping any unit marked `removed`.
///
/// Port of `aggregate_units` (`benders_decomposition.cpp:164-182`).
#[cfg(feature = "lp")]
fn aggregate_units(
    instance: &Instance,
    units: &[ItemTypeId],
    removed: &[bool],
) -> Vec<(ItemTypeId, ItemPos)> {
    let mut counts = vec![0 as ItemPos; instance.number_of_item_types() as usize];
    for (unit_pos, &unit) in units.iter().enumerate() {
        if !removed[unit_pos] {
            counts[unit as usize] += 1;
        }
    }
    let mut result = Vec::new();
    for (item_type_id, count) in counts.iter().enumerate() {
        if *count > 0 {
            result.push((item_type_id as ItemTypeId, *count));
        }
    }
    result
}

/// A minimal infeasible subset found by
/// [`enumerate_minimal_infeasible_subsets`], together with whether every
/// geometric feasibility check along its derivation was a genuine proof of
/// infeasibility rather than merely inconclusive.
///
/// Port of `MinimalInfeasibleSubset`
/// (`benders_decomposition.cpp:196-200`).
#[cfg(feature = "lp")]
struct MinimalInfeasibleSubset {
    items: Vec<(ItemTypeId, ItemPos)>,
    proven: bool,
}

/// DFS step of [`enumerate_minimal_infeasible_subsets`].
///
/// Port of `enumerate_minimal_infeasible_subsets_dfs`
/// (`benders_decomposition.cpp:225-264`). Unlike the rectangle Benders
/// decomposition, the selections of at most 3 items are checked too: a
/// selection of 3 items which fits without guillotine cuts may not fit with
/// them, for example with 2 stages.
#[allow(clippy::too_many_arguments)]
#[cfg(feature = "lp")]
fn enumerate_minimal_infeasible_subsets_dfs(
    instance: &Instance,
    bin_type_id: BinTypeId,
    units: &[ItemTypeId],
    removed: &mut [bool],
    remaining_count: usize,
    next_unit_pos: usize,
    path_proven: bool,
    parameters: &LiftingParameters,
    deadline: &Deadline,
    maximum_number_of_cuts: Counter,
    cuts: &mut Vec<MinimalInfeasibleSubset>,
) -> Result<()> {
    let mut any_child_infeasible = false;
    for unit_pos in next_unit_pos..units.len() {
        if cuts.len() as Counter >= maximum_number_of_cuts {
            break;
        }
        removed[unit_pos] = true;
        let child_remaining_count = remaining_count - 1;
        let child_feasibility = if child_remaining_count == 0 {
            SelectionFeasibility::Feasible
        } else {
            let child_selection = aggregate_units(instance, units, removed);
            selection_feasibility(
                instance,
                bin_type_id,
                &child_selection,
                parameters,
                deadline,
            )?
        };
        if child_feasibility != SelectionFeasibility::Feasible {
            any_child_infeasible = true;
            enumerate_minimal_infeasible_subsets_dfs(
                instance,
                bin_type_id,
                units,
                removed,
                child_remaining_count,
                unit_pos + 1,
                path_proven && (child_feasibility == SelectionFeasibility::ProvenInfeasible),
                parameters,
                deadline,
                maximum_number_of_cuts,
                cuts,
            )?;
        }
        removed[unit_pos] = false;
    }

    if !any_child_infeasible && (cuts.len() as Counter) < maximum_number_of_cuts {
        cuts.push(MinimalInfeasibleSubset {
            items: aggregate_units(instance, units, removed),
            proven: path_proven,
        });
    }
    Ok(())
}

/// Enumerate up to `maximum_number_of_cuts` minimal infeasible subsets of a
/// selection (items that do not all fit in a single bin of the given type).
///
/// Port of `enumerate_minimal_infeasible_subsets`
/// (`benders_decomposition.cpp:286-314`). Items are flattened into individual
/// units and sorted by increasing area first: trying to remove small items
/// before large ones tends to converge on minimal subsets built from the
/// largest ("most essential") items.
#[cfg(feature = "lp")]
fn enumerate_minimal_infeasible_subsets(
    instance: &Instance,
    bin_type_id: BinTypeId,
    selected_items: &[(ItemTypeId, ItemPos)],
    selection_proven_infeasible: bool,
    parameters: &LiftingParameters,
    deadline: &Deadline,
    maximum_number_of_cuts: Counter,
) -> Result<Vec<MinimalInfeasibleSubset>> {
    let mut units: Vec<ItemTypeId> = Vec::new();
    for &(item_type_id, copies) in selected_items {
        for _ in 0..copies.max(0) {
            units.push(item_type_id);
        }
    }
    units.sort_by_key(|&item_type_id| instance.item_type(item_type_id).rect.area());

    let mut removed = vec![false; units.len()];
    let mut cuts: Vec<MinimalInfeasibleSubset> = Vec::new();
    enumerate_minimal_infeasible_subsets_dfs(
        instance,
        bin_type_id,
        &units,
        &mut removed,
        units.len(),
        0,
        selection_proven_infeasible,
        parameters,
        deadline,
        maximum_number_of_cuts,
        &mut cuts,
    )?;
    Ok(cuts)
}

/// Per-bin-type resources capturing geometric information the master (which
/// only knows about item/bin area) cannot see on its own.
///
/// Port of `StaticBinTypeResources` (`benders_decomposition.cpp:329-337`).
#[cfg(feature = "lp")]
struct StaticBinTypeResources {
    /// Cuts forbidding pairs of item types that cannot coexist in a single bin
    /// instance of this type (`i == j` means at most one copy of that type fits
    /// alone).
    incompatible_pair_cuts: Vec<ResourceCut>,
}

/// Compute the static per-bin-type resources; port of
/// `compute_static_bin_type_resources` (`benders_decomposition.cpp:339-376`).
#[cfg(feature = "lp")]
fn compute_static_bin_type_resources(instance: &RectangleInstance) -> Vec<StaticBinTypeResources> {
    let mut resources: Vec<StaticBinTypeResources> = (0..instance.number_of_bin_types())
        .map(|_| StaticBinTypeResources {
            incompatible_pair_cuts: Vec::new(),
        })
        .collect();
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for item_type_id_1 in 0..instance.number_of_item_types() {
            let item_type_1 = instance.item_type(item_type_id_1);
            if !instance.item_type_fits_bin_type(item_type_id_1, bin_type_id) {
                continue;
            }
            for item_type_id_2 in item_type_id_1..instance.number_of_item_types() {
                let item_type_2 = instance.item_type(item_type_id_2);
                if !instance.item_type_fits_bin_type(item_type_id_2, bin_type_id) {
                    continue;
                }
                if !items_incompatible(item_type_1, item_type_2, bin_type) {
                    continue;
                }
                let cut = if item_type_id_2 == item_type_id_1 {
                    ResourceCut {
                        capacity: 1.0,
                        consumption: vec![(item_type_id_1, threshold_schedule(2))],
                    }
                } else {
                    ResourceCut {
                        capacity: 1.0,
                        consumption: vec![
                            (item_type_id_1, threshold_schedule(1)),
                            (item_type_id_2, threshold_schedule(1)),
                        ],
                    }
                };
                resources[bin_type_id as usize]
                    .incompatible_pair_cuts
                    .push(cut);
            }
        }
    }
    resources
}

/// Item type precedence pairs `(dominated_item_type_id,
/// dominating_item_type_id)` declared on the master via
/// [`MasterParameters::precedences`].
///
/// Port of `compute_item_type_precedences`
/// (`benders_decomposition.cpp:403-446`): `item_type_2` dominates
/// `item_type_1` when `profit_2 >= profit_1` and `item_type_2` fits the
/// footprint of `item_type_1`, *and* `item_type_2` is eligible for every bin
/// type `item_type_1` is eligible for. Not declared at all for non-`Knapsack`
/// objectives: the master's demand constraints already force every copy there.
///
/// Fidelity note (deliberate deviation from upstream): the domination exchange
/// argument only preserves the *geometric* feasibility of the master's
/// relaxation. It does not preserve a bin's resource consumptions (swapping a
/// dominated unit - which may consume nothing - for a dominating one - which
/// may consume a scarce resource - can turn a resource-feasible assignment
/// into an infeasible one, while the precedence declaration forbids the
/// resource-feasible selection), nor a penalized resource's penalty (the swap
/// can trigger the penalty and reduce the net profit). Upstream declares the
/// precedences regardless of the bin types' resources, which makes its master
/// problem exclude selections that are feasible for the original instance -
/// e.g. on
/// `knapsack_unlimited_stages_hard_resource`, where item type 0 (profit 100) and
/// item type 2 (profit 50) fit together (consumption 1 <= capacity 1) while the
/// dominating item type 1 (profit 90, consumption 1) cannot be added (2 > 1),
/// upstream's master would cap the solution at 100 instead of the optimum 150.
/// The precedences are therefore only declared for resource-free instances
/// here, which keeps the master a genuine relaxation; they are a pure pruning
/// of the master model, so skipping them can never lose a feasible solution.
#[cfg(feature = "lp")]
fn compute_item_type_precedences(instance: &RectangleInstance) -> Vec<(ItemTypeId, ItemTypeId)> {
    let mut precedences = Vec::new();
    if instance.objective() != Objective::Knapsack {
        return precedences;
    }
    // See the documentation above: the domination argument is not valid in the
    // presence of resources.
    if instance
        .bin_types()
        .iter()
        .any(|bin_type| !bin_type.resources.is_empty())
    {
        return precedences;
    }
    for item_type_id_1 in 0..instance.number_of_item_types() {
        let item_type_1 = instance.item_type(item_type_id_1);
        for item_type_id_2 in 0..instance.number_of_item_types() {
            if item_type_id_2 == item_type_id_1 {
                continue;
            }
            let item_type_2 = instance.item_type(item_type_id_2);
            if item_type_2.profit < item_type_1.profit {
                continue;
            }
            if !item_type_fits_footprint_of(item_type_2, item_type_1) {
                continue;
            }
            let fully_tied = item_type_2.profit == item_type_1.profit
                && item_type_fits_footprint_of(item_type_1, item_type_2);
            if fully_tied && item_type_id_2 >= item_type_id_1 {
                continue;
            }
            let mut item_1_fits_somewhere = false;
            let mut superset = true;
            for bin_type_id in 0..instance.number_of_bin_types() {
                if !instance.item_type_fits_bin_type(item_type_id_1, bin_type_id) {
                    continue;
                }
                item_1_fits_somewhere = true;
                if !instance.item_type_fits_bin_type(item_type_id_2, bin_type_id) {
                    superset = false;
                    break;
                }
            }
            if !item_1_fits_somewhere || !superset {
                continue;
            }
            precedences.push((item_type_id_1, item_type_id_2));
        }
    }
    precedences
}

/// Build the non-guillotine relaxation of an instance, on which the master
/// problem and the cuts are built.
///
/// Port of `build_relaxation` (`benders_decomposition.cpp:459-512`): the same
/// item types and bin types with the same ids, the bins without their hard
/// trims, and the same resources. Every guillotine packing of a selection of
/// items in a bin is a packing of this selection in the bin of the relaxation,
/// so the cuts found on it are valid. The other features of the instance (the
/// cut thickness, the soft trims, the defects and the guillotine constraints)
/// only restrict the packings, so they are left to the subproblems.
#[cfg(feature = "lp")]
fn build_relaxation(instance: &Instance) -> Result<RectangleInstance> {
    let mut relaxation_builder = RectangleInstanceBuilder::new();
    relaxation_builder.set_objective(instance.objective());
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let width = bin_type.rect.w
            - if bin_type.left_trim_type == TrimType::Hard {
                bin_type.left_trim
            } else {
                0
            }
            - if bin_type.right_trim_type == TrimType::Hard {
                bin_type.right_trim
            } else {
                0
            };
        let height = bin_type.rect.h
            - if bin_type.bottom_trim_type == TrimType::Hard {
                bin_type.bottom_trim
            } else {
                0
            }
            - if bin_type.top_trim_type == TrimType::Hard {
                bin_type.top_trim
            } else {
                0
            };
        let relaxation_bin_type_id = relaxation_builder.add_bin_type(width, height)?;
        relaxation_builder.set_bin_type_cost(relaxation_bin_type_id, bin_type.cost)?;
        relaxation_builder.set_bin_type_copies(relaxation_bin_type_id, bin_type.copies)?;
        relaxation_builder.set_bin_type_copies_min(relaxation_bin_type_id, bin_type.copies_min)?;
        for resource in &bin_type.resources {
            let relaxation_resource_id = relaxation_builder.add_bin_type_resource(
                relaxation_bin_type_id,
                resource.capacity,
                resource.penalize,
                resource.penalty,
            )?;
            relaxation_builder.set_bin_type_resource_tolerance(
                relaxation_bin_type_id,
                relaxation_resource_id,
                resource.tolerance,
            )?;
            for (item_type_id, schedule) in &resource.item_consumptions {
                relaxation_builder.add_resource_consumption(
                    relaxation_bin_type_id,
                    relaxation_resource_id,
                    *item_type_id,
                    schedule.clone(),
                )?;
            }
        }
    }
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let relaxation_item_type_id = relaxation_builder.add_item_type(
            item_type.rect.w,
            item_type.rect.h,
            item_type.oriented,
        )?;
        relaxation_builder.set_item_type_profit(relaxation_item_type_id, item_type.profit)?;
        relaxation_builder.set_item_type_copies(relaxation_item_type_id, item_type.copies)?;
        relaxation_builder
            .set_item_type_copies_min(relaxation_item_type_id, item_type.copies_min)?;
    }
    relaxation_builder.build()
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Cut consumption //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Total resource consumption a bin's item type counts (dense, indexed by item
/// type id) contribute to a cut, replaying its per-item-type, per-copy
/// consumption schedule (cumulative, not just the marginal contribution of the
/// last copy).
///
/// Port of `resource_cut_consumption`
/// (`benders_decomposition.cpp:686-700`).
#[cfg(feature = "lp")]
fn resource_cut_consumption(cut: &ResourceCut, item_type_counts: &[ItemPos]) -> f64 {
    let mut consumption = 0.0;
    for (item_type_id, schedule) in &cut.consumption {
        let count = item_type_counts
            .get(*item_type_id as usize)
            .copied()
            .unwrap_or(0);
        for copy in 0..count {
            consumption += schedule_consumption(schedule, copy);
        }
    }
    consumption
}

/// `true` iff `cut` (a resource on bin type `bin_type_id`) is violated by some
/// bin of that type in `solution`.
///
/// Port of `cut_violates_solution` (`benders_decomposition.cpp:706-728`).
#[cfg(feature = "lp")]
fn cut_violates_solution(
    instance: &Instance,
    solution: &Solution,
    bin_type_id: BinTypeId,
    cut: &ResourceCut,
) -> bool {
    for solution_bin_pos in 0..solution.number_of_different_bins() {
        let solution_bin = solution.bin(solution_bin_pos);
        if solution_bin.bin_type_id != bin_type_id {
            continue;
        }
        let mut item_type_counts = vec![0 as ItemPos; instance.number_of_item_types() as usize];
        for node in &solution_bin.nodes {
            // The item type of the root node is the bin type.
            if node.f != -1 && node.item_type_id >= 0 {
                item_type_counts[node.item_type_id as usize] += 1;
            }
        }
        if strictly_greater(
            resource_cut_consumption(cut, &item_type_counts),
            cut.capacity,
        ) {
            return true;
        }
    }
    false
}

/// Check that no accumulated cut excludes `solution` - the algorithm's own
/// current best known feasible solution to `instance` itself, not the master's
/// relaxation.
///
/// Port of `check_cuts_against_best_solution`
/// (`benders_decomposition.cpp:746-778`). Only called while every no-good cut
/// is backed by a genuine proof of infeasibility; a violation is therefore a
/// proof that some cut (or its lifting) is unsound.
#[cfg(feature = "lp")]
fn check_cuts_against_best_solution(
    instance: &Instance,
    solution: &Solution,
    dff_cuts_by_bin_type: &[Vec<ResourceCut>],
    triplet_cuts_by_bin_type: &[Vec<ResourceCut>],
    no_good_cuts_by_bin_type: &[Vec<ResourceCut>],
) -> Result<()> {
    for bin_type_id in 0..instance.number_of_bin_types() {
        for cut in &dff_cuts_by_bin_type[bin_type_id as usize] {
            if cut_violates_solution(instance, solution, bin_type_id, cut) {
                return Err(Error::invalid(
                    "benders decomposition: a dual-feasible-function cut excludes the \
                     current best solution.",
                ));
            }
        }
        for cut in &triplet_cuts_by_bin_type[bin_type_id as usize] {
            if cut_violates_solution(instance, solution, bin_type_id, cut) {
                return Err(Error::invalid(
                    "benders decomposition: a triplet-incompatibility cut excludes the \
                     current best solution.",
                ));
            }
        }
        for cut in &no_good_cuts_by_bin_type[bin_type_id as usize] {
            if cut_violates_solution(instance, solution, bin_type_id, cut) {
                return Err(Error::invalid(
                    "benders decomposition: a no-good cut excludes the current best \
                     solution.",
                ));
            }
        }
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Support //////////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Return `true` iff the Benders decomposition algorithm supports the
/// instance.
///
/// Port of `benders_decomposition_supported`
/// (`benders_decomposition.cpp:822-845`): the `Knapsack`, `BinPacking` and
/// `VariableSizedBinPacking` objectives, without stacks of several item types,
/// and with only the penalized resources the master problem models (the
/// `threshold_schedule(N)` shape of upstream's `penalized_resource_supported`,
/// checked with [`penalize_resource_supported`] on the master's relaxation; see
/// the module documentation).
pub fn benders_decomposition_supported(instance: &Instance) -> bool {
    #[cfg(feature = "lp")]
    {
        benders_decomposition_supported_by_lp(instance)
    }
    #[cfg(not(feature = "lp"))]
    {
        let _ = instance;
        false
    }
}

/// [`benders_decomposition_supported`] of the builds with the MILP feature.
#[cfg(feature = "lp")]
fn benders_decomposition_supported_by_lp(instance: &Instance) -> bool {
    if instance.objective() != Objective::Knapsack
        && instance.objective() != Objective::BinPacking
        && !is_variable_sized_bin_packing(instance.objective())
    {
        return false;
    }
    if instance.number_of_non_empty_stacks() != instance.number_of_item_types() {
        return false;
    }
    // The master models a `penalize` resource when it is in the supported
    // `threshold_schedule(N)` shape (and ignores the others): accept exactly
    // the instances whose penalized resources the master models. The check is
    // done on the non-guillotine relaxation, which is what the master is built
    // on and has the same resources and item copies as `instance`.
    let relaxation = match build_relaxation(instance) {
        Ok(relaxation) => relaxation,
        Err(_) => return false,
    };
    for bin_type_id in 0..relaxation.number_of_bin_types() {
        let bin_type = relaxation.bin_type(bin_type_id);
        for resource in &bin_type.resources {
            if resource.penalize && !penalize_resource_supported(&relaxation, resource) {
                return false;
            }
        }
    }
    true
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Master instance //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Convert a [`ResourceCut`] into the [`MasterResource`] of the master problem.
#[cfg(feature = "lp")]
fn master_resource_from_cut(cut: &ResourceCut) -> MasterResource {
    MasterResource {
        capacity: cut.capacity,
        consumption: cut.consumption.clone(),
    }
}

/// Build the parameters of the master MILP for the current iteration.
///
/// Rust replacement of `build_master_instance`
/// (`benders_decomposition.cpp:531-656`): upstream builds an
/// `onedimensional::Instance` out of the relaxation, adds the static and
/// dynamic cuts and the user-defined resources as resources of the master bin
/// types, and declares the item-type eligibility and precedences; the ported
/// [`crate::rectangle_master`] builds the same MILP directly from the
/// relaxation, so this function only gathers the resources, the precedences and
/// the time limit.
#[cfg(feature = "lp")]
fn master_parameters(
    static_resources: &[StaticBinTypeResources],
    item_type_precedences: &[(ItemTypeId, ItemTypeId)],
    dff_cuts_by_bin_type: &[Vec<ResourceCut>],
    triplet_cuts_by_bin_type: &[Vec<ResourceCut>],
    no_good_cuts_by_bin_type: &[Vec<ResourceCut>],
    time_limit: Option<f64>,
) -> MasterParameters {
    let number_of_bin_types = static_resources.len();
    let mut extra_resources: Vec<Vec<MasterResource>> = Vec::with_capacity(number_of_bin_types);
    for bin_type_id in 0..number_of_bin_types {
        let mut resources = Vec::new();
        for cut in &static_resources[bin_type_id].incompatible_pair_cuts {
            resources.push(master_resource_from_cut(cut));
        }
        for cut in &dff_cuts_by_bin_type[bin_type_id] {
            resources.push(master_resource_from_cut(cut));
        }
        for cut in &triplet_cuts_by_bin_type[bin_type_id] {
            resources.push(master_resource_from_cut(cut));
        }
        for cut in &no_good_cuts_by_bin_type[bin_type_id] {
            resources.push(master_resource_from_cut(cut));
        }
        extra_resources.push(resources);
    }
    MasterParameters {
        time_limit,
        bin_type_upper_bounds: Vec::new(),
        extra_resources,
        precedences: item_type_precedences.to_vec(),
    }
}

/// Aggregate a [`MasterBin`]'s flat item list into `(item_type_id, count)`
/// pairs (its items are already aggregated and sorted by item type id).
///
/// Rust counterpart of `aggregate_bin_items`
/// (`benders_decomposition.cpp:662-677`).
#[cfg(feature = "lp")]
fn aggregate_bin_items(bin: &MasterBin) -> Vec<(ItemTypeId, ItemPos)> {
    bin.items
        .iter()
        .copied()
        .filter(|(_, copies)| *copies > 0)
        .collect()
}

/// Copy the bin of a single-bin sub-solution into `builder`, mapping the bin
/// type and the item types back to the original instance.
///
/// Rust replacement of `Solution::append_bin(solution, bin_pos, copies,
/// bin_type_ids, item_type_ids)` for the Benders subproblems: the sub-instance
/// is owned by the caller (and its solution borrows it), so the bin is rebuilt
/// through the certificate builder like the other sub-instance transfers of
/// the crate (`sequential_value_correction::mapped_bin_solution`,
/// `sequential_feasibility::transfer`).
#[cfg(feature = "lp")]
fn append_sub_solution_bin<'a>(
    builder: &mut SolutionBuilder<'a>,
    sub_solution: &Solution,
    bin_type_id: BinTypeId,
    item_type_ids: &[ItemTypeId],
) -> Result<()> {
    let source_bin = sub_solution.bin(0);
    builder.add_bin(bin_type_id, 1, source_bin.first_cut_orientation)?;
    for node in &source_bin.nodes {
        // Upstream skips the defect nodes (`t == -4`), the synthetic residual
        // nodes (`-3`), the root and the trim waste nodes, which the solution
        // builder rebuilds.
        if node.t == -4 || node.item_type_id == -3 || node.d <= 0 {
            continue;
        }
        let along_x = (source_bin.first_cut_orientation == CutOrientation::Vertical
            && node.d % 2 == 1)
            || (source_bin.first_cut_orientation == CutOrientation::Horizontal && node.d % 2 == 0);
        let cut_position = if along_x { node.r } else { node.t };
        builder.add_node(node.d, cut_position)?;
        if node.item_type_id >= 0 {
            let mapped = item_type_ids
                .get(node.item_type_id as usize)
                .copied()
                .unwrap_or(-1);
            if mapped < 0 {
                return Err(Error::invalid(
                    "benders decomposition: item type of a sub-solution cannot be mapped \
                     back to the original instance.",
                ));
            }
            builder.set_last_node_item(mapped)?;
        }
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Driver /////////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Run the Benders decomposition with the given detailed parameters.
///
/// Port of `rectangleguillotine::benders_decomposition`
/// (`benders_decomposition.cpp:847-1293`). On an unsupported instance it
/// returns an empty output, like upstream.
#[cfg(feature = "lp")]
pub fn benders_decomposition_with_parameters<'a>(
    instance: &'a Instance,
    parameters: &LiftingParameters,
) -> Result<BendersDecompositionOutput<'a>> {
    let mut output = BendersDecompositionOutput::new(instance);
    let deadline = Deadline::new(parameters.time_limit);
    if !benders_decomposition_supported(instance) {
        output.output.time = deadline.elapsed();
        return Ok(output);
    }

    let relaxation = build_relaxation(instance)?;

    // Parameters of the lifting of the no-good cuts (see
    // `rectangle::lift_no_good_cut`).
    let lifting_parameters = LiftingParameters {
        time_limit: parameters.time_limit,
        optimization_mode: parameters.optimization_mode,
        ..Default::default()
    };

    let static_resources = compute_static_bin_type_resources(&relaxation);
    let item_type_precedences = compute_item_type_precedences(&relaxation);

    // Cuts accumulated so far, bucketed per bin type.
    let number_of_bin_types = instance.number_of_bin_types() as usize;
    let mut dff_cuts_by_bin_type: Vec<Vec<ResourceCut>> = vec![Vec::new(); number_of_bin_types];
    let mut triplet_cuts_by_bin_type: Vec<Vec<ResourceCut>> = vec![Vec::new(); number_of_bin_types];
    let mut no_good_cuts_by_bin_type: Vec<Vec<ResourceCut>> = vec![Vec::new(); number_of_bin_types];

    // `true` iff every cut added so far is backed by a proof of infeasibility
    // (a dual-feasible-function or triplet-incompatibility cut always is; a
    // no-good cut only is if its subproblem was proven infeasible). The
    // master's relaxation bound is only a valid bound as long as this holds.
    let mut all_cuts_proven_infeasible = true;

    // Number of iterations that actually solved at least one feasibility
    // subproblem so far.
    let mut number_of_subproblem_solves: Counter = 0;

    loop {
        // Check maximum number of iterations.
        if parameters.optimization_mode != OptimizationMode::Anytime
            && parameters.optimization_mode != OptimizationMode::Exact
            && parameters.not_anytime_maximum_number_of_iterations >= 0
            && output.number_of_iterations >= parameters.not_anytime_maximum_number_of_iterations
        {
            break;
        }

        // Build and solve the master problem.
        let master_begin = Instant::now();
        let master_time_limit = if deadline.time_limit.is_finite() {
            Some(deadline.remaining())
        } else {
            None
        };
        let master_output = solve_master(
            &relaxation,
            &master_parameters(
                &static_resources,
                &item_type_precedences,
                &dff_cuts_by_bin_type,
                &triplet_cuts_by_bin_type,
                &no_good_cuts_by_bin_type,
                master_time_limit,
            ),
        )?;
        output.master_time += master_begin.elapsed().as_secs_f64();

        // Check end.
        if deadline.needs_to_end() {
            break;
        }

        match master_output.status {
            // A proven-infeasible master proves the instance infeasible. The
            // upstream code updates the formatter and then fails its own
            // "the master problem should not be infeasible" assertion for the
            // objectives which must pack every item; reporting the proof
            // instead is the safe port of that situation.
            MasterStatus::Infeasible => {
                output.output.is_proven_infeasible = true;
                break;
            }
            // The master solver ran out of time before proving optimality: no
            // master solution is available (the ported LP wrapper does not
            // expose the incumbent of a timeout).
            MasterStatus::TimeLimit => break,
            MasterStatus::Optimal => {}
        }

        if all_cuts_proven_infeasible {
            // The master output is a different type from this output, so it
            // can't be forwarded via `Output::update_bounds` directly; the
            // bounds are copied by hand like upstream.
            match master_output.objective_kind {
                MasterObjective::ItemProfit => {
                    if let Some(bound) = master_output.knapsack_bound() {
                        output.output.knapsack_bound = output.output.knapsack_bound.min(bound);
                    }
                }
                MasterObjective::NumberOfBins => {
                    if let Some(bound) = master_output.bin_packing_bound() {
                        output.output.bin_packing_bound =
                            output.output.bin_packing_bound.max(bound);
                    }
                }
                MasterObjective::BinCost => {
                    if let Some(bound) = master_output.variable_sized_bin_packing_bound() {
                        output.output.variable_sized_bin_packing_bound =
                            output.output.variable_sized_bin_packing_bound.max(bound);
                    }
                }
                MasterObjective::Feasibility => {}
            }
        }

        // Check end.
        if deadline.needs_to_end() {
            break;
        }

        let master_solution = &master_output.solution;

        // For `Knapsack`, the master's demand constraint is `<=`, so the empty
        // selection is always feasible: the master can never itself be
        // infeasible. For `BinPacking` and `VariableSizedBinPacking`, the
        // demand constraint is an equality (every item must be packed), so a
        // master with too little bin supply genuinely can be infeasible -
        // which is handled above through `MasterStatus::Infeasible`.
        if master_solution.number_of_bins() == 0
            && instance.number_of_items() > 0
            && instance.objective() != Objective::Knapsack
        {
            return Err(Error::invalid(
                "benders decomposition: the master problem should not be infeasible.",
            ));
        }

        // Stop if this iteration's master candidate cannot possibly beat the
        // current best solution - comparing the master solution itself
        // directly, not its separately tracked bound.
        let best_is_feasible = output.output.solution_pool.best().feasible();
        if best_is_feasible {
            let best = output.output.solution_pool.best();
            let cannot_beat = match instance.objective() {
                // The master maximizes the *net* profit (packed item profit
                // minus the supported `penalize` resources' penalties), which
                // is exactly the profit of the assembled guillotine solution:
                // compare like with like.
                Objective::Knapsack => master_solution.net_profit(&relaxation) <= best.profit(),
                Objective::BinPacking => master_solution.number_of_bins() >= best.number_of_bins(),
                objective if is_variable_sized_bin_packing(objective) => {
                    master_solution.cost(&relaxation) >= best.cost()
                }
                _ => false,
            };
            if cannot_beat {
                break;
            }
        }

        // Pass 1: check every bin of the master's candidate for a violated
        // dual-feasible-function inequality before paying for the (potentially
        // expensive) feasibility subproblems.
        let mut dff_violation_found = false;
        let dff_begin = Instant::now();
        for master_bin in &master_solution.bins {
            let selected_items = aggregate_bin_items(master_bin);
            let dff_cut = find_most_violated_dual_feasible_function_cut(
                &relaxation,
                master_bin.bin_type_id,
                &selected_items,
            );
            if dff_cut.found {
                dff_violation_found = true;
                let mut resource_cut = ResourceCut {
                    capacity: dff_cut.bound,
                    consumption: Vec::new(),
                };
                for (item_type_id, coefficient) in dff_cut.coefficients.iter().enumerate() {
                    if *coefficient != 0.0 {
                        resource_cut
                            .consumption
                            .push((item_type_id as ItemTypeId, vec![*coefficient]));
                    }
                }
                dff_cuts_by_bin_type[master_bin.bin_type_id as usize].push(resource_cut);
            }
        }
        output.dual_feasible_functions_time += dff_begin.elapsed().as_secs_f64();
        if dff_violation_found {
            output.number_of_dual_feasible_function_terminations += 1;
            output.number_of_iterations += 1;
            continue;
        }

        // Pass 1b: no bin had a dual-feasible-function violation either; check
        // every bin of the master's candidate for an incompatible triplet
        // before paying for the (potentially expensive) feasibility
        // subproblems.
        let mut triplet_violation_found = false;
        let triplets_begin = Instant::now();
        for master_bin in &master_solution.bins {
            let selected_items = aggregate_bin_items(master_bin);
            let incompatible_triplets =
                find_incompatible_triplets(&relaxation, master_bin.bin_type_id, &selected_items);
            for triplet in &incompatible_triplets {
                triplet_violation_found = true;
                // `item_type_ids` is sorted, so equal ids are already adjacent:
                // group them into a single threshold-schedule entry per distinct
                // item type.
                let mut resource_cut = ResourceCut {
                    capacity: 2.0,
                    consumption: Vec::new(),
                };
                let mut group_item_type_id = triplet.item_type_ids[0];
                let mut group_count: ItemPos = 0;
                for item_type_id in triplet.item_type_ids {
                    if item_type_id != group_item_type_id {
                        resource_cut
                            .consumption
                            .push((group_item_type_id, threshold_schedule(group_count)));
                        group_item_type_id = item_type_id;
                        group_count = 0;
                    }
                    group_count += 1;
                }
                resource_cut
                    .consumption
                    .push((group_item_type_id, threshold_schedule(group_count)));
                triplet_cuts_by_bin_type[master_bin.bin_type_id as usize].push(resource_cut);
            }
        }
        output.triplets_time += triplets_begin.elapsed().as_secs_f64();
        if triplet_violation_found {
            output.number_of_triplet_terminations += 1;
            output.number_of_iterations += 1;
            continue;
        }

        // Check maximum number of subproblem solves. Checked here, not at the
        // top of the loop alongside the iteration cap, since only past this
        // point is it known that this iteration will actually solve at least
        // one subproblem below.
        if parameters.optimization_mode != OptimizationMode::Anytime
            && parameters.optimization_mode != OptimizationMode::Exact
            && parameters.not_anytime_maximum_number_of_subproblem_solves >= 0
            && number_of_subproblem_solves
                >= parameters.not_anytime_maximum_number_of_subproblem_solves
        {
            break;
        }
        number_of_subproblem_solves += 1;

        // Pass 2: run the actual geometric feasibility subproblem for every
        // bin, adding one no-good cut per infeasible bin found.
        let mut solution_builder = SolutionBuilder::new(instance);
        let mut number_of_solution_bins: BinPos = 0;
        let mut all_bins_feasible = true;
        let mut need_to_end = false;
        for master_bin in &master_solution.bins {
            let selected_items = aggregate_bin_items(master_bin);

            if selected_items.is_empty() {
                // A mandatory empty bin: there is nothing to pack, and
                // upstream does not append a solution bin for it either (its
                // empty sub-solution has no bin).
                continue;
            }

            let (sub_instance, sub_to_orig) =
                build_sub_instance(instance, master_bin.bin_type_id, &selected_items)?;
            let sub_time_limit = deadline.remaining();
            let sub_parameters = subproblem_parameters(parameters, sub_time_limit);
            let subproblem_begin = Instant::now();
            let sub_result = crate::optimize::optimize(&sub_instance, &sub_parameters);
            output.subproblem_time += subproblem_begin.elapsed().as_secs_f64();

            let sub_feasible;
            let sub_proven_infeasible;
            let mut sub_solution: Option<Solution> = None;
            match sub_result {
                Ok(sub_output) => {
                    let best = sub_output.solution_pool.best();
                    sub_feasible = best.feasible();
                    sub_proven_infeasible = sub_output.is_proven_infeasible;
                    if sub_feasible && best.number_of_bins() > 0 {
                        sub_solution = Some(best.clone());
                    }
                }
                Err(error) => {
                    // See `selection_feasibility`: an uninterrupted
                    // "no feasible solution found" is the port's proof of
                    // infeasibility.
                    sub_feasible = false;
                    let timed_out = deadline.time_limit.is_finite()
                        && subproblem_begin.elapsed().as_secs_f64()
                            >= (sub_time_limit - 1e-9).max(0.0);
                    sub_proven_infeasible = !timed_out;
                    if !timed_out && !is_no_feasible_solution_error(&error) {
                        return Err(error);
                    }
                }
            }

            if let Some(sub_solution) = &sub_solution {
                // Every physical bin instance of the master's candidate is a
                // separate bin here (the ported master solution has no
                // `copies` field), and the geometric check above verified one
                // representative.
                append_sub_solution_bin(
                    &mut solution_builder,
                    sub_solution,
                    master_bin.bin_type_id,
                    &sub_to_orig,
                )?;
                number_of_solution_bins += 1;
            }

            // Check end.
            if deadline.needs_to_end() {
                need_to_end = true;
                break;
            }

            if !sub_feasible {
                // Add a no-good cut for every minimal infeasible subset of the
                // selection found - each one strictly stronger than a single
                // cut built from the whole selection.
                all_bins_feasible = false;
                let minimal_infeasible_subsets_begin = Instant::now();
                let minimal_selections = enumerate_minimal_infeasible_subsets(
                    instance,
                    master_bin.bin_type_id,
                    &selected_items,
                    sub_proven_infeasible,
                    parameters,
                    &deadline,
                    parameters.maximum_number_of_no_good_cuts_per_bin,
                )?;
                output.minimal_infeasible_subsets_time +=
                    minimal_infeasible_subsets_begin.elapsed().as_secs_f64();
                for minimal_selection in &minimal_selections {
                    let mut resource_cut = ResourceCut {
                        capacity: 0.0,
                        consumption: Vec::new(),
                    };
                    let mut cut_size: ItemPos = 0;
                    for &(item_type_id, copies) in &minimal_selection.items {
                        cut_size += copies;
                        resource_cut
                            .consumption
                            .push((item_type_id, threshold_schedule(copies)));
                    }
                    resource_cut.capacity = cut_size as f64 - 1.0;

                    // Sequentially lifted into a single, stronger cut.
                    let lifting_begin = Instant::now();
                    let lifted_cut = lift_no_good_cut(
                        &resource_cut,
                        &relaxation,
                        master_bin.bin_type_id,
                        &lifting_parameters,
                    );
                    output.lifting_time += lifting_begin.elapsed().as_secs_f64();
                    no_good_cuts_by_bin_type[master_bin.bin_type_id as usize].push(lifted_cut);
                    all_cuts_proven_infeasible =
                        all_cuts_proven_infeasible && minimal_selection.proven;
                }
            }
        }

        // Update solution.
        if number_of_solution_bins > 0 {
            let solution = solution_builder.build()?;
            output
                .output
                .solution_pool
                .add(solution, &format!("BD it {}", output.number_of_iterations));
        }

        // Every feasibility subproblem encountered so far has been solved to
        // proven optimality: every cut accumulated so far is therefore sound,
        // so none of them should ever exclude the best solution found so far.
        if all_cuts_proven_infeasible {
            check_cuts_against_best_solution(
                instance,
                output.output.solution_pool.best(),
                &dff_cuts_by_bin_type,
                &triplet_cuts_by_bin_type,
                &no_good_cuts_by_bin_type,
            )?;
        }

        if need_to_end {
            break;
        }

        if all_bins_feasible {
            // Every bin of the master's candidate is geometrically feasible: it
            // is a complete, valid, optimal (given the cuts added so far)
            // solution. Stop.
            break;
        }
        output.number_of_subproblem_terminations += 1;
        output.number_of_iterations += 1;
    }

    output.output.time = deadline.elapsed();
    Ok(output)
}

/// Run the Benders decomposition.
///
/// Port of `rectangleguillotine::benders_decomposition`, with the reduced
/// parameter struct which [`crate::optimize::optimize`] can build; see
/// [`benders_decomposition_with_parameters`] for the full upstream parameters.
/// On an unsupported instance it returns an empty output (like upstream); the
/// caller can check [`benders_decomposition_supported`] beforehand.
///
/// The decomposition needs a MILP master problem, so it is only available in
/// builds with the `lp` feature. Without it, this adapter falls back to the
/// maximal-spaces heuristic (the historical Rust behaviour of the alternative
/// `benders_decomposition` implementation) and
/// [`benders_decomposition_supported`] returns `false`.
pub fn benders_decomposition<'a>(
    instance: &'a Instance,
    parameters: &BendersDecompositionParameters,
) -> Result<Output<'a>> {
    #[cfg(feature = "lp")]
    {
        let detailed_parameters = LiftingParameters {
            time_limit: parameters.time_limit,
            ..Default::default()
        };
        let output = benders_decomposition_with_parameters(instance, &detailed_parameters)?;
        Ok(output.output)
    }
    #[cfg(not(feature = "lp"))]
    {
        // Documented gap: without the MILP feature the master problem cannot be
        // built, so fall back to the maximal-spaces heuristic (which is what
        // this module used to do before the driver was ported).
        let maximal_spaces_parameters = crate::maximal_spaces::MaximalSpacesParameters {
            time_limit: parameters.time_limit,
            ..Default::default()
        };
        let solution =
            crate::maximal_spaces::optimize_maximal_spaces(instance, &maximal_spaces_parameters)?;
        if !solution.feasible() {
            return Err(Error::invalid(
                "benders decomposition produced an infeasible solution",
            ));
        }
        let mut output = Output::new(instance);
        output.solution_pool.add(solution, "benders");
        Ok(output)
    }
}
