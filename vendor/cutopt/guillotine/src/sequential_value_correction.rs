//! Sequential value correction algorithm.
//!
//! Faithful port of the generic driver
//! `packingsolver/src/algorithms/sequential_value_correction.hpp` (981 lines),
//! specialized like `optimize_sequential_value_correction` in
//! `packingsolver/src/rectangleguillotine/optimize.cpp`: the knapsack
//! subproblems are solved by the rectangleguillotine optimizer.
//!
//! The algorithm solves a single knapsack subproblem for each bin until either
//! all items are packed, or there is no bin left. Then it restarts but
//! increases the profits of the items that were packed in bins with high
//! waste, such that they get packed earlier and hopefully generate less
//! waste.
//!
//! The upstream 981-line driver has no problem-type-specific counterpart: the
//! rectangleguillotine specialization is only the `kp_solve` callback and the
//! parameters of `optimize_sequential_value_correction`, both ported here.
//! Compared to the upstream generic template, this port:
//! - exposes [`sequential_value_correction_with_solver`], the generic driver
//!   taking a [`SequentialValueCorrectionSolver`] (the counterpart of the
//!   upstream `SequentialValueCorrectionFunction` parameter; the trait is
//!   blanket-implemented for `for<'s> Fn(&'s Instance) -> Result<Output<'s>>`
//!   functions);
//! - exposes [`sequential_value_correction_output`], the driver with the
//!   rectangleguillotine subproblem solver, returning the whole output
//!   (number of iterations, all the patterns generated);
//! - keeps the historical Rust entry point
//!   [`sequential_value_correction`], which returns the best solution, so that
//!   `optimize.rs` and the existing tests do not change.
//!
//! The legacy [`SequentialValueCorrectionParameters::iterations`] field is
//! kept as the effective iteration cap when the upstream
//! [`SequentialValueCorrectionParameters::maximum_number_of_iterations`] is
//! left at `-1`, preserving the historical behavior of the entry point.
//!
//! Other adaptations, chosen for the Rust model:
//! - `SequentialValueCorrectionOutput` does not extend the algorithm `Output`
//!   (no bounds are computed by the heuristic upstream either); it carries the
//!   solution pool, the iteration counter and the generated patterns.
//! - the upstream `new_solution_callback(const Output&)` is exposed as
//!   `Option<Rc<dyn Fn(&Solution)>>` to keep the output type simple.
//! - `Solution::append_bin(..., bin_type_ids, item_type_ids)` is implemented
//!   by rebuilding the bin with the solution builder
//!   ([`mapped_bin_solution`]), like the other sub-instance transfers of the
//!   crate; the synthetic residual nodes are rebuilt by the builder and the
//!   defect nodes are skipped, as upstream.
//! - the BinPackingWithLeftovers re-optimization of the last bin skips the
//!   item types whose recomputed number of copies is 0, because this port's
//!   `InstanceBuilder` rejects zero-copy item types (upstream adds them).
//!   When the knapsack pattern uses such an item type, the re-optimization is
//!   skipped and the knapsack pattern is kept.
//! - the fixed items of the bin types are accounted for exactly as upstream,
//!   but neither this port nor the upstream rectangleguillotine
//!   `InstanceBuilder` exposes a way to add fixed items, so that path is dead
//!   code in practice.
//!
//! # Knapsack subproblem solver
//!
//! Upstream `optimize_sequential_value_correction` builds its `kp_solve`
//! callback from `optimize(kp_instance, kp_parameters)`, leaving the algorithm
//! flags at their defaults so that the upstream automatic selection picks the
//! algorithm of the single-bin `Knapsack` (or `BinPackingWithLeftovers`)
//! sub-instance. The rectangleguillotine subproblem solver of this port does
//! the same through [`crate::optimize::optimize`]: it disables the historical
//! Rust algorithm flags (which this port's `OptimizeParameters::default`
//! enables for backward compatibility) so that the upstream automatic
//! selection runs, with the non-anytime subproblem queue sizes of the upstream
//! wrapper parameters. The historical Rust post-processes are disabled for the
//! subproblems, as in upstream `optimize`.
//!
//! The `Output::is_proven_optimal()` of the subproblem output plays the role
//! of the upstream `kp_output.is_proven_optimal()`: as long as a subproblem
//! is not proven optimal, a greater effort can still change its solution, so
//! the driver does not stop when it wants to increase the effort.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::time::Instant;

use crate::builder::InstanceBuilder;
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::optimize::OptimizeParameters;
use crate::output::{Output, SolutionPool};
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    BinPos, BinTypeId, Counter, CutOrientation, ItemPos, ItemTypeId, Objective, OptimizationMode,
    Profit,
};

/// Solver of the knapsack subproblems of
/// [`sequential_value_correction_with_solver`].
///
/// Port of the upstream `SequentialValueCorrectionFunction<Instance, Output>`
/// parameter. The upstream driver receives a callable returning an algorithm
/// `Output`; in Rust a trait is used so that the solver can be a stateful
/// structure (the wrapper knapsack solver keeps the escalated effort of the
/// `increase_subproblem_effort` callback). Blanket-implemented for
/// `for<'s> Fn(&'s Instance) -> Result<Output<'s>>`.
pub trait SequentialValueCorrectionSolver {
    /// Solve the knapsack subproblem `instance`.
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>>;
}

impl<F> SequentialValueCorrectionSolver for F
where
    F: for<'s> Fn(&'s Instance) -> Result<Output<'s>>,
{
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>> {
        self(instance)
    }
}

/// Callback called when a new best solution is found, the port of the upstream
/// `new_solution_callback`.
pub type NewSolutionCallback = Rc<dyn for<'s> Fn(&Solution<'s>)>;

/// Parameters of the sequential value correction heuristic.
///
/// Port of `SequentialValueCorrectionParameters` (the generic driver) and of
/// the knapsack subproblem effort parameters of the rectangleguillotine
/// wrapper.
#[derive(Clone)]
pub struct SequentialValueCorrectionParameters {
    /// Maximum number of iterations of the algorithm.
    ///
    /// Historical Rust field, kept for API compatibility. It is used as the
    /// effective iteration cap when `maximum_number_of_iterations` is left at
    /// its default `-1` (upstream: no cap). Use a very large value (upstream
    /// `-1`, i.e. no cap) or set `maximum_number_of_iterations` to control
    /// it explicitly.
    pub iterations: usize,

    /// Beam width used by the knapsack subproblem solvers
    /// (`OptimizeParameters::beam_width`).
    pub beam_width: usize,

    /// Maximum number of blocks generated per bin type for the knapsack
    /// subproblem solvers (`OptimizeParameters::maximum_number_of_blocks`).
    pub maximum_number_of_blocks: i64,

    /// Time limit in seconds.
    pub time_limit: f64,

    /// Maximum number of iterations (upstream
    /// `maximum_number_of_iterations`); `-1` for no limit.
    pub maximum_number_of_iterations: Counter,

    /// If true, for VariableSizedBinPacking, at each step, the bin types tried
    /// are restricted to the ones in which the remaining item type which fits
    /// in the smallest number of available bins fits (ties broken by choosing
    /// the largest item type).
    pub restrict_bin_types: bool,

    /// For VariableSizedBinPacking, exponent of the factor applied to the
    /// initial profit of the item types which don't fit in all the bin types.
    pub scarce_item_types_profit_factor_exponent: f64,

    /// For the objectives other than `Knapsack` (which keeps the item's own
    /// profit), the initial profit of an item of space `s` is
    /// `s * (1 + factor * s / B)`, where `B` is the mean space of the bin
    /// types. `0` disables the factor.
    pub initial_profit_relative_space_factor: f64,

    /// Called when correcting the profits can't improve the solution anymore,
    /// to increase the effort of the subproblems. Returns false if the effort
    /// can't be increased.
    ///
    /// The algorithm stops if it is not set or if it returns false. It is not
    /// called, and the algorithm stops, if all the subproblems solved since
    /// the last increase have been solved to optimality.
    ///
    /// When the built-in rectangleguillotine subproblem solver is used
    /// ([`sequential_value_correction_output`]), a callback returning true
    /// also doubles the effort of that solver (beam widths, queue sizes and
    /// maximum number of blocks), since this port does not expose a custom
    /// subproblem solver in that entry point.
    pub increase_subproblem_effort: Option<Rc<dyn Fn() -> bool>>,

    /// If not negative, for the objectives other than `Knapsack`, the profits
    /// can't improve the solution anymore once the coefficient of variation
    /// of the fill rates of the bins (except the last one), weighted by the
    /// space of the items they contain, is smaller than this value.
    pub minimum_fill_rate_spread: f64,

    /// If not `-1`, the profits can't improve the solution anymore after this
    /// number of consecutive iterations without improvement with the current
    /// subproblem effort.
    pub maximum_number_of_iterations_without_improvement: Counter,

    /// If the objective is `BinPacking`, correcting the profits can't improve
    /// the solution anymore once a solution using this number of bins is found
    /// (at least 2). The algorithm stops once a solution using a single bin is
    /// found.
    pub bin_packing_goal: BinPos,

    /// Optimization mode of the knapsack subproblem solver.
    ///
    /// Port of the mode chosen by the upstream rectangleguillotine wrapper for
    /// its `kp_parameters.optimization_mode` (`NotAnytimeDeterministic` unless
    /// the parent solve runs sequentially).
    pub optimization_mode: OptimizationMode,

    /// Size of the queue of the tree search for the single knapsack
    /// subproblems, in the non-anytime modes (upstream
    /// `not_anytime_sequential_value_correction_subproblem_tree_search_queue_size`,
    /// default 128).
    pub subproblem_tree_search_queue_size: i64,

    /// Size of the queue of the tree search maximal spaces for the single
    /// knapsack subproblems, in the non-anytime modes (upstream
    /// `not_anytime_sequential_value_correction_subproblem_tree_search_maximal_spaces_queue_size`,
    /// default 16).
    pub subproblem_tree_search_maximal_spaces_queue_size: i64,

    /// Called each time a new best solution is found, the port of the
    /// upstream `new_solution_callback` (which receives the whole output
    /// upstream; here, the new best solution is given directly to keep the
    /// output type simple).
    pub new_solution_callback: Option<NewSolutionCallback>,
}

impl fmt::Debug for SequentialValueCorrectionParameters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SequentialValueCorrectionParameters")
            .field("iterations", &self.iterations)
            .field("beam_width", &self.beam_width)
            .field("maximum_number_of_blocks", &self.maximum_number_of_blocks)
            .field("time_limit", &self.time_limit)
            .field(
                "maximum_number_of_iterations",
                &self.maximum_number_of_iterations,
            )
            .field("restrict_bin_types", &self.restrict_bin_types)
            .field(
                "scarce_item_types_profit_factor_exponent",
                &self.scarce_item_types_profit_factor_exponent,
            )
            .field(
                "initial_profit_relative_space_factor",
                &self.initial_profit_relative_space_factor,
            )
            .field(
                "increase_subproblem_effort",
                &self.increase_subproblem_effort.as_ref().map(|_| "Some(_)"),
            )
            .field("minimum_fill_rate_spread", &self.minimum_fill_rate_spread)
            .field(
                "maximum_number_of_iterations_without_improvement",
                &self.maximum_number_of_iterations_without_improvement,
            )
            .field("bin_packing_goal", &self.bin_packing_goal)
            .field("optimization_mode", &self.optimization_mode)
            .field(
                "subproblem_tree_search_queue_size",
                &self.subproblem_tree_search_queue_size,
            )
            .field(
                "subproblem_tree_search_maximal_spaces_queue_size",
                &self.subproblem_tree_search_maximal_spaces_queue_size,
            )
            .field(
                "new_solution_callback",
                &self.new_solution_callback.as_ref().map(|_| "Some(_)"),
            )
            .finish()
    }
}

impl Default for SequentialValueCorrectionParameters {
    fn default() -> Self {
        SequentialValueCorrectionParameters {
            iterations: 10,
            beam_width: 8,
            maximum_number_of_blocks: 200,
            time_limit: 10.0,
            maximum_number_of_iterations: -1,
            restrict_bin_types: true,
            scarce_item_types_profit_factor_exponent: 1.0,
            initial_profit_relative_space_factor: 0.0,
            increase_subproblem_effort: None,
            minimum_fill_rate_spread: -1.0,
            maximum_number_of_iterations_without_improvement: -1,
            bin_packing_goal: 2,
            optimization_mode: OptimizationMode::NotAnytimeDeterministic,
            subproblem_tree_search_queue_size: 128,
            subproblem_tree_search_maximal_spaces_queue_size: 16,
            new_solution_callback: None,
        }
    }
}

/// Output of the sequential value correction heuristic.
///
/// Port of `SequentialValueCorrectionOutput` (which extends the algorithm
/// `Output` upstream; the solution pool and the bound fields are the only
/// parts the driver uses).
pub struct SequentialValueCorrectionOutput<'a> {
    /// Best solutions found by the algorithm.
    pub solution_pool: SolutionPool<'a>,
    /// Number of iterations.
    pub number_of_iterations: Counter,
    /// List of all the patterns generated during the algorithm.
    pub all_patterns: Vec<Solution<'a>>,
    /// Time spent, in seconds.
    pub time: f64,
}

impl<'a> SequentialValueCorrectionOutput<'a> {
    /// Best solution found.
    pub fn best(&self) -> &Solution<'a> {
        self.solution_pool.best()
    }
}

/// Return true iff the objective is optimized as variable-sized bin packing.
fn is_variable_sized_bin_packing(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost
    )
}

/// Return the largest space of the bin types (upstream `largest_bin_space`).
fn largest_bin_space(instance: &Instance) -> f64 {
    let mut space_max = 0.0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        let space = instance.bin_type(bin_type_id).space();
        if space_max < space as f64 {
            space_max = space as f64;
        }
    }
    space_max
}

/// Return true iff the objective is supported by the algorithm.
///
/// Upstream, the rectangleguillotine `optimize` only dispatches to the
/// sequential value correction for these objectives.
fn supported_objective(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::Feasibility
            | Objective::Knapsack
            | Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost
    )
}

/// Copy a bin of a solution of a sub-instance into a new single-bin solution
/// of `instance`, mapping the bin type and the item types.
///
/// Port of `Solution::append_bin(solution, bin_pos, copies, bin_type_ids,
/// item_type_ids)` (rectangleguillotine/solution.cpp) restricted to a single
/// bin, and implemented through the certificate builder like the other
/// sub-instance transfers of the crate (`sequential_feasibility::transfer`,
/// `instance_flipper::unflip_solution`).
fn mapped_bin_solution<'a>(
    instance: &'a Instance,
    source: &Solution,
    source_bin_pos: BinPos,
    copies: BinPos,
    bin_type_id: BinTypeId,
    item_type_ids: &[ItemTypeId],
) -> Result<Solution<'a>> {
    let source_bin = source.bin(source_bin_pos);
    let mut builder = SolutionBuilder::new(instance);
    builder.add_bin(bin_type_id, copies, source_bin.first_cut_orientation)?;
    for node in &source_bin.nodes {
        // Upstream skips the defect nodes (`t == -4`).
        if node.t == -4 {
            continue;
        }
        // The synthetic residual nodes (`-3`) and the root and trim waste
        // nodes are rebuilt by the solution builder.
        if node.item_type_id == -3 {
            continue;
        }
        if node.d <= 0 {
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
                    "sequential value correction: item type of a knapsack sub-solution \
                     cannot be mapped to the original instance",
                ));
            }
            builder.set_last_node_item(mapped)?;
        }
    }
    builder.build()
}

/// Append `copies` empty bins of bin type `bin_type_id` to `solution`.
///
/// Port of `Solution::append_empty_bin`.
fn append_empty_bin<'a>(
    solution: &mut Solution<'a>,
    instance: &'a Instance,
    bin_type_id: BinTypeId,
    copies: BinPos,
) -> Result<()> {
    let first_cut_orientation =
        if instance.parameters().first_stage_orientation != CutOrientation::Any {
            instance.parameters().first_stage_orientation
        } else {
            CutOrientation::Vertical
        };
    let mut builder = SolutionBuilder::new(instance);
    builder.add_bin(bin_type_id, copies, first_cut_orientation)?;
    let empty_solution = builder.build()?;
    solution.append_bin(&empty_solution, 0, copies);
    Ok(())
}

/// Build the `Knapsack` sub-instance of a bin type, the port of the
/// `InstanceBuilder` sequence of the upstream driver.
///
/// `copies` gives the number of copies available for each original item type.
/// Return the sub-instance and the sub-instance to original item type mapping
/// (`kp2orig`).
fn build_knapsack_subinstance(
    instance: &Instance,
    bin_type_id: BinTypeId,
    profits: &[Profit],
    copies: &[ItemPos],
) -> Result<(Instance, Vec<ItemTypeId>)> {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.set_parameters(instance.parameters().clone());

    let mut orig_to_sub_bin_type = vec![-1; instance.number_of_bin_types() as usize];
    let kp_bin_type_id = builder.add_bin_type_from(instance.bin_type(bin_type_id))?;
    builder.set_bin_type_copies(kp_bin_type_id, 1)?;
    builder.set_bin_type_copies_min(kp_bin_type_id, 0)?;
    orig_to_sub_bin_type[bin_type_id as usize] = kp_bin_type_id;

    let mut kp2orig: Vec<ItemTypeId> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_copies = copies[item_type_id as usize];
        if item_copies <= 0 {
            continue;
        }
        let kp_item_type_id =
            builder.add_item_type_from(instance, item_type_id, &orig_to_sub_bin_type)?;
        builder.set_item_type_profit(kp_item_type_id, profits[item_type_id as usize])?;
        builder.set_item_type_copies(kp_item_type_id, item_copies)?;
        kp2orig.push(item_type_id);
    }
    Ok((builder.build()?, kp2orig))
}

/// Effort of the built-in knapsack subproblem solver.
///
/// It plays the role of the queue sizes captured by the `kp_solve` callback of
/// the upstream rectangleguillotine wrapper, which are increased by its
/// `increase_subproblem_effort` callback.
#[derive(Clone, Copy, Debug)]
struct SubproblemEffort {
    beam_width: usize,
    maximum_number_of_blocks: i64,
    tree_search_queue_size: i64,
    tree_search_maximal_spaces_queue_size: i64,
}

impl SubproblemEffort {
    fn from_parameters(parameters: &SequentialValueCorrectionParameters) -> Self {
        SubproblemEffort {
            beam_width: parameters.beam_width.max(1),
            maximum_number_of_blocks: parameters.maximum_number_of_blocks.max(1),
            tree_search_queue_size: parameters.subproblem_tree_search_queue_size.max(1),
            tree_search_maximal_spaces_queue_size: parameters
                .subproblem_tree_search_maximal_spaces_queue_size
                .max(1),
        }
    }

    /// Upstream wrapper: `growth_factor = max(growth_factor + 1,
    /// growth_factor * 2)` on each effort increase.
    fn grown(self) -> Self {
        SubproblemEffort {
            beam_width: self.beam_width.saturating_mul(2).min(1 << 20),
            maximum_number_of_blocks: self.maximum_number_of_blocks.saturating_mul(2).min(1 << 20),
            tree_search_queue_size: self.tree_search_queue_size.saturating_mul(2).min(1 << 20),
            tree_search_maximal_spaces_queue_size: self
                .tree_search_maximal_spaces_queue_size
                .saturating_mul(2)
                .min(1 << 20),
        }
    }
}

/// Solve a knapsack subproblem with the rectangleguillotine optimizer.
///
/// Port of the `kp_solve` callback of
/// `optimize_sequential_value_correction`: upstream builds
/// `OptimizeParameters kp_parameters` and calls
/// `optimize(kp_instance, kp_parameters)`, leaving every algorithm flag at its
/// default value so that the upstream automatic selection picks the algorithm
/// of the single-bin `Knapsack` / `BinPackingWithLeftovers` sub-instance
/// (maximal spaces, infinite-copies dynamic programming or tree search).
/// This port's `OptimizeParameters::default` enables the historical Rust
/// flags for backward compatibility, so they are disabled explicitly here to
/// reach the same automatic selection; the subproblem queue sizes and the
/// optimization mode are the ones captured by the upstream wrapper. The
/// subproblem output is used for its best solution and its
/// `is_proven_optimal()` flag only.
fn solve_subproblem<'s>(
    instance: &'s Instance,
    remaining_time: f64,
    effort: SubproblemEffort,
    optimization_mode: OptimizationMode,
) -> Result<Output<'s>> {
    let parameters = OptimizeParameters {
        time_limit: remaining_time.max(0.001),
        optimization_mode,
        // Upstream `kp_parameters`: automatic algorithm selection.
        reduce: true,
        use_tree_search: false,
        use_maximal_spaces: false,
        use_greedy: false,
        use_dp: false,
        use_lp: false,
        use_sequential_strips: false,
        use_svc: false,
        use_hypergraph: false,
        use_dichotomic_search: false,
        use_tree_search_maximal_spaces: false,
        use_tree_search_hypergraph_infinite_copies: false,
        use_sequential_value_correction: false,
        use_column_generation_strips: false,
        use_sequential_strips_onedimensional: false,
        use_tree_search_hypergraph: false,
        use_column_generation: false,
        use_benders_decomposition: false,
        // The upstream wrapper queue sizes of the subproblems (see
        // `OptimizeParameters::not_anytime_sequential_value_correction_*`),
        // grown by `increase_subproblem_effort`.
        not_anytime_tree_search_queue_size: effort.tree_search_queue_size,
        not_anytime_tree_search_maximal_spaces_queue_size: effort
            .tree_search_maximal_spaces_queue_size,
        // Upstream `optimize` does not post-process; keep the subproblems free
        // of the historical Rust post-processes.
        post_process: false,
        minimize_number_of_stages: false,
        group_identical_bins: false,
        sort_subplates: false,
        // Kept for the Rust historical pipeline only (unused on the automatic
        // selection path).
        beam_width: effort.beam_width,
        maximum_number_of_blocks: effort.maximum_number_of_blocks,
        ..Default::default()
    };
    match crate::optimize::optimize(instance, &parameters) {
        Ok(output) => Ok(output),
        Err(_) => Ok(Output::new(instance)),
    }
}

/// Sequential value correction algorithm.
///
/// Generic driver, port of the 981-line
/// `packingsolver/src/algorithms/sequential_value_correction.hpp`. `solver`
/// solves the knapsack subproblem of a bin (the upstream
/// `SequentialValueCorrectionFunction` parameter).
pub fn sequential_value_correction_with_solver<'a, S>(
    instance: &'a Instance,
    solver: &S,
    parameters: &SequentialValueCorrectionParameters,
) -> Result<SequentialValueCorrectionOutput<'a>>
where
    S: SequentialValueCorrectionSolver + ?Sized,
{
    let start = Instant::now();
    let mut output = SequentialValueCorrectionOutput {
        solution_pool: SolutionPool::new(instance, 1),
        number_of_iterations: 0,
        all_patterns: Vec::new(),
        time: 0.0,
    };
    let time_is_up = || start.elapsed().as_secs_f64() >= parameters.time_limit;

    let objective = instance.objective();
    if !supported_objective(objective) {
        return Err(Error::unsupported(format!(
            "sequential value correction does not support objective \"{}\"",
            objective
        )));
    }
    if instance.number_of_item_types() == 0 {
        output.time = start.elapsed().as_secs_f64();
        return Ok(output);
    }
    if instance.number_of_bin_types() == 0 {
        return Err(Error::unsupported(
            "sequential value correction requires at least one bin type",
        ));
    }

    let is_knapsack_objective = objective == Objective::Knapsack;
    let variable_sized = is_variable_sized_bin_packing(objective);
    let number_of_item_types = instance.number_of_item_types();
    let number_of_bin_types = instance.number_of_bin_types();

    // Effective maximum number of iterations: upstream field if set, else the
    // historical Rust `iterations` cap.
    let maximum_number_of_iterations = if parameters.maximum_number_of_iterations >= 0 {
        parameters.maximum_number_of_iterations
    } else {
        parameters.iterations as Counter
    };

    // Initialize profits (upstream lines 204-228).
    let mut mean_bin_space = 0.0;
    for bin_type_id in 0..number_of_bin_types {
        mean_bin_space += instance.bin_type(bin_type_id).space() as f64;
    }
    mean_bin_space /= number_of_bin_types as f64;
    let mut profits: Vec<Profit> = Vec::with_capacity(number_of_item_types as usize);
    for item_type_id in 0..number_of_item_types {
        if is_knapsack_objective {
            profits.push(instance.item_type(item_type_id).profit);
        } else {
            let space = instance.item_type(item_type_id).space() as f64;
            profits.push(
                space
                    * (1.0
                        + parameters.initial_profit_relative_space_factor * space / mean_bin_space),
            );
        }
    }
    let lbs = largest_bin_space(instance);

    // Bin type of the bin at each position, in the order in which bins are
    // considered by the algorithm (upstream lines 230-254).
    let mut bin_type_id_order: Vec<BinTypeId> = (0..number_of_bin_types).collect();
    if is_knapsack_objective {
        bin_type_id_order.sort_by(|&bin_type_id_1, &bin_type_id_2| {
            instance
                .bin_type(bin_type_id_1)
                .space()
                .cmp(&instance.bin_type(bin_type_id_2).space())
        });
    }
    let mut bin_type_ids_by_position: Vec<BinTypeId> = Vec::new();
    for &bin_type_id in &bin_type_id_order {
        let copies = instance.bin_type(bin_type_id).copies;
        for _ in 0..copies {
            bin_type_ids_by_position.push(bin_type_id);
        }
    }

    // For VariableSizedBinPacking, item types sorted by decreasing space and
    // the bin types in which they fit (upstream lines 256-289).
    let mut item_type_ids_by_decreasing_space: Vec<ItemTypeId> = Vec::new();
    let mut item_type_fits_bin_type: Vec<Vec<bool>> = Vec::new();
    if variable_sized
        && (parameters.restrict_bin_types
            || parameters.scarce_item_types_profit_factor_exponent != 0.0)
    {
        item_type_ids_by_decreasing_space = (0..number_of_item_types).collect();
        item_type_ids_by_decreasing_space.sort_by(|&item_type_id_1, &item_type_id_2| {
            instance
                .item_type(item_type_id_2)
                .space()
                .cmp(&instance.item_type(item_type_id_1).space())
        });
        item_type_fits_bin_type =
            vec![vec![false; number_of_bin_types as usize]; number_of_item_types as usize];
        for item_type_id in 0..number_of_item_types {
            for bin_type_id in 0..number_of_bin_types {
                item_type_fits_bin_type[item_type_id as usize][bin_type_id as usize] =
                    instance.item_type_fits_bin_type(item_type_id, bin_type_id);
            }
        }

        if parameters.scarce_item_types_profit_factor_exponent != 0.0 {
            // Group the item types by the set of bin types in which they fit
            // (upstream lines 291-333).
            let mut item_space_by_bin_type_set: BTreeMap<Vec<bool>, f64> = BTreeMap::new();
            for item_type_id in 0..number_of_item_types {
                let item_type = instance.item_type(item_type_id);
                *item_space_by_bin_type_set
                    .entry(item_type_fits_bin_type[item_type_id as usize].clone())
                    .or_insert(0.0) += item_type.copies as f64 * item_type.space() as f64;
            }

            // Tightness of each set of bin types.
            let mut tightness_by_bin_type_set: BTreeMap<Vec<bool>, f64> = BTreeMap::new();
            for bin_type_set in item_space_by_bin_type_set.keys() {
                let mut bin_space = 0.0;
                for bin_type_id in 0..number_of_bin_types {
                    if bin_type_set[bin_type_id as usize] {
                        let bin_type = instance.bin_type(bin_type_id);
                        bin_space += bin_type.copies as f64 * bin_type.space() as f64;
                    }
                }
                if bin_space == 0.0 {
                    continue;
                }
                let mut item_space = 0.0;
                for (other_bin_type_set, &other_item_space) in &item_space_by_bin_type_set {
                    let included = (0..number_of_bin_types).all(|bin_type_id| {
                        !other_bin_type_set[bin_type_id as usize]
                            || bin_type_set[bin_type_id as usize]
                    });
                    if included {
                        item_space += other_item_space;
                    }
                }
                tightness_by_bin_type_set.insert(bin_type_set.clone(), item_space / bin_space);
            }

            // Tightness of all the bin types.
            let mut total_item_space = 0.0;
            for (bin_type_set, &item_space_of_set) in &item_space_by_bin_type_set {
                if tightness_by_bin_type_set.contains_key(bin_type_set) {
                    total_item_space += item_space_of_set;
                }
            }
            let mut total_bin_space = 0.0;
            for bin_type_id in 0..number_of_bin_types {
                let bin_type = instance.bin_type(bin_type_id);
                total_bin_space += bin_type.copies as f64 * bin_type.space() as f64;
            }
            let total_tightness = total_item_space / total_bin_space;

            // Update the initial profits.
            for item_type_id in 0..number_of_item_types {
                let tightness = match tightness_by_bin_type_set
                    .get(&item_type_fits_bin_type[item_type_id as usize])
                {
                    Some(tightness) => *tightness,
                    None => continue,
                };
                let factor = tightness / total_tightness;
                if factor <= 1.0 {
                    continue;
                }
                profits[item_type_id as usize] *=
                    factor.powf(parameters.scarce_item_types_profit_factor_exponent);
            }
        }
    }

    // Profits to start from after an increase of the subproblem effort, and
    // corrected profits to continue from after the first iteration following
    // an increase (upstream lines 367-371).
    let initial_profits = profits.clone();
    let mut corrected_profits: Option<Vec<Profit>> = None;

    // Best solution and smallest fill rate spread found with the current
    // subproblem effort (upstream lines 373-381).
    let mut effort_best_solution = Solution::new(instance);
    let mut effort_best_fill_rate_spread = f64::INFINITY;
    let mut number_of_iterations_without_improvement: Counter = 0;
    let mut effort_all_subproblems_proven_optimal = true;

    'iterations: loop {
        // Track fixed copies from bins added to the partial solution in this
        // iteration.
        let mut partial_fixed_copies: Vec<ItemPos> = vec![0; number_of_item_types as usize];
        // Space of the items and space of the bin of each bin appended to the
        // solution, with its number of copies, for
        // 'minimum_fill_rate_spread'.
        let mut bins_spaces: Vec<(f64, f64, BinPos)> = Vec::new();

        // Check maximum number of iterations (upstream lines 393-396).
        if maximum_number_of_iterations != -1
            && output.number_of_iterations == maximum_number_of_iterations
        {
            break 'iterations;
        }

        let mut solution = Solution::new(instance);
        let mut item_type_adjusted_space: Vec<f64> = vec![0.0; number_of_item_types as usize];

        // For the VariableSizedBinPacking objective, the solutions found for
        // each bin type at this iteration, to check whether they are still
        // feasible for the next bins (upstream lines 401-406).
        let mut solutions_cur: Vec<(Solution<'a>, Profit)> = (0..number_of_bin_types)
            .map(|_| (Solution::new(instance), 0.0))
            .collect();

        loop {
            // Check end.
            if time_is_up() {
                break 'iterations;
            }

            // Stop if all items have been packed.
            if solution.number_of_items() == instance.number_of_items() {
                break;
            }

            // Stop if all bins have been used.
            if solution.number_of_bins() == instance.number_of_bins() {
                break;
            }

            // Find bin types to try (upstream lines 422-498).
            let mut bin_type_ids: Vec<BinTypeId> = Vec::new();
            if variable_sized {
                // Start with mandatory bins (bin types with copies_min > 0).
                let mut smallest_mandatory_bin_type_id: BinTypeId = -1;
                for bin_type_id in 0..number_of_bin_types {
                    let bin_type = instance.bin_type(bin_type_id);
                    if solution.bin_copies(bin_type_id) >= bin_type.copies_min {
                        continue;
                    }
                    if smallest_mandatory_bin_type_id == -1
                        || bin_type.space()
                            < instance.bin_type(smallest_mandatory_bin_type_id).space()
                    {
                        smallest_mandatory_bin_type_id = bin_type_id;
                    }
                }

                if smallest_mandatory_bin_type_id != -1 {
                    bin_type_ids.push(smallest_mandatory_bin_type_id);
                } else {
                    for bin_type_id in 0..number_of_bin_types {
                        let bin_type = instance.bin_type(bin_type_id);
                        if solution.bin_copies(bin_type_id) == bin_type.copies {
                            continue;
                        }
                        bin_type_ids.push(bin_type_id);
                    }

                    if parameters.restrict_bin_types && !item_type_fits_bin_type.is_empty() {
                        // Restrict the bin types tried to the ones in which the
                        // remaining item type which fits in the smallest
                        // number of available bins fits. Ties are broken by
                        // choosing the largest item type.
                        let mut number_of_available_bins: BinPos = 0;
                        for &bin_type_id in &bin_type_ids {
                            number_of_available_bins += instance.bin_type(bin_type_id).copies
                                - solution.bin_copies(bin_type_id);
                        }
                        let mut selected_item_type_id: ItemTypeId = -1;
                        let mut selected_number_of_bins: BinPos = number_of_available_bins;
                        for &item_type_id in &item_type_ids_by_decreasing_space {
                            let item_type = instance.item_type(item_type_id);
                            let remaining_copies = item_type.copies
                                - item_type.copies_fixed
                                - (solution.item_copies(item_type_id)
                                    - partial_fixed_copies[item_type_id as usize]);
                            if remaining_copies <= 0 {
                                continue;
                            }
                            let mut number_of_bins: BinPos = 0;
                            for &bin_type_id in &bin_type_ids {
                                if item_type_fits_bin_type[item_type_id as usize]
                                    [bin_type_id as usize]
                                {
                                    number_of_bins += instance.bin_type(bin_type_id).copies
                                        - solution.bin_copies(bin_type_id);
                                }
                            }
                            // If the item type doesn't fit in any available
                            // bin, the current solution won't pack all the
                            // items anyway.
                            if number_of_bins == 0 {
                                continue;
                            }
                            if number_of_bins < selected_number_of_bins {
                                selected_item_type_id = item_type_id;
                                selected_number_of_bins = number_of_bins;
                            }
                        }
                        if selected_item_type_id != -1 {
                            let mut restricted_bin_type_ids: Vec<BinTypeId> = Vec::new();
                            for &bin_type_id in &bin_type_ids {
                                if item_type_fits_bin_type[selected_item_type_id as usize]
                                    [bin_type_id as usize]
                                {
                                    restricted_bin_type_ids.push(bin_type_id);
                                }
                            }
                            bin_type_ids = restricted_bin_type_ids;
                        }
                    }
                }
            } else {
                bin_type_ids.push(bin_type_ids_by_position[solution.number_of_bins() as usize]);
            }

            let mut bin_fixed_copies: Vec<ItemPos> = vec![0; number_of_item_types as usize];
            for &bin_type_id in &bin_type_ids {
                let bin_type = instance.bin_type(bin_type_id);

                // Compute k_i: fixed copies of each item type in this bin type.
                for fixed_item in &bin_type.fixed_items {
                    bin_fixed_copies[fixed_item.item_type_id as usize] += 1;
                }

                if variable_sized && solutions_cur[bin_type_id as usize].0.number_of_items() > 0 {
                    // Check if previous solution is still valid.
                    let mut valid = true;
                    for item_type_id in 0..number_of_item_types {
                        let item_type = instance.item_type(item_type_id);
                        let available = item_type.copies
                            - item_type.copies_fixed
                            - (solution.item_copies(item_type_id)
                                - partial_fixed_copies[item_type_id as usize])
                            + bin_fixed_copies[item_type_id as usize];
                        if available
                            < solutions_cur[bin_type_id as usize]
                                .0
                                .item_copies(item_type_id)
                        {
                            valid = false;
                            break;
                        }
                    }
                    if valid {
                        for fixed_item in &bin_type.fixed_items {
                            bin_fixed_copies[fixed_item.item_type_id as usize] -= 1;
                        }
                        continue;
                    }
                }

                // Build Knapsack subproblem instance.
                // Copies = k_orig - k_fixed - k_sol_free + k_i.
                let mut kp_copies: Vec<ItemPos> = vec![0; number_of_item_types as usize];
                for item_type_id in 0..number_of_item_types {
                    let item_type = instance.item_type(item_type_id);
                    kp_copies[item_type_id as usize] = item_type.copies
                        - item_type.copies_fixed
                        - (solution.item_copies(item_type_id)
                            - partial_fixed_copies[item_type_id as usize])
                        + bin_fixed_copies[item_type_id as usize];
                }
                let (kp_instance, kp2orig) =
                    build_knapsack_subinstance(instance, bin_type_id, &profits, &kp_copies)?;

                // Solve Knapsack subproblem instance.
                let kp_output = solver.solve(&kp_instance);
                if time_is_up() {
                    break 'iterations;
                }
                let kp_output = kp_output?;
                if !kp_output.is_proven_optimal() {
                    effort_all_subproblems_proven_optimal = false;
                }
                let kp_solution = kp_output.solution_pool.best();

                if kp_solution.number_of_different_bins() == 0 {
                    solutions_cur[bin_type_id as usize].0 = Solution::new(instance);
                    solutions_cur[bin_type_id as usize].1 = 0.0;
                    for fixed_item in &bin_type.fixed_items {
                        bin_fixed_copies[fixed_item.item_type_id as usize] -= 1;
                    }
                    continue;
                }

                // Compute the number of copies of the selected Knapsack
                // solution to add. Only free items limit number_of_copies;
                // fixed items are always present in the bin type.
                let mut number_of_copies = bin_type.copies - solution.bin_copies(bin_type_id);
                for (kp_item_type_id, &item_type_id) in kp2orig.iter().enumerate() {
                    let item_type = instance.item_type(item_type_id);
                    let free_remaining = item_type.copies
                        - item_type.copies_fixed
                        - (solution.item_copies(item_type_id)
                            - partial_fixed_copies[item_type_id as usize]);
                    let free_packed = kp_solution.item_copies(kp_item_type_id as ItemTypeId)
                        - bin_fixed_copies[item_type_id as usize];
                    if free_packed > 0 {
                        number_of_copies = number_of_copies.min(free_remaining / free_packed);
                    }
                }
                if number_of_copies < 1 {
                    return Err(Error::invalid(format!(
                        "sequential value correction: number_of_copies: {}.",
                        number_of_copies
                    )));
                }

                // If the objective is BinPackingWithLeftovers and this is the
                // last bin, then re-optimize it to maximize the leftover value
                // (upstream lines 602-641).
                let mut reoptimized_pattern: Option<(Solution<'a>, Profit)> = None;
                let reoptimize_last_bin = objective == Objective::BinPackingWithLeftovers
                    && solution.number_of_items()
                        + number_of_copies * kp_solution.number_of_items()
                        == instance.number_of_items();
                if reoptimize_last_bin {
                    // Build the BinPackingWithLeftovers sub-instance.
                    let mut bppl_builder = InstanceBuilder::new();
                    bppl_builder.set_objective(Objective::BinPackingWithLeftovers);
                    bppl_builder.set_parameters(instance.parameters().clone());
                    let mut orig_to_sub_bin_type =
                        vec![-1; instance.number_of_bin_types() as usize];
                    let bppl_bin_type_id =
                        bppl_builder.add_bin_type_from(instance.bin_type(bin_type_id))?;
                    bppl_builder.set_bin_type_copies(bppl_bin_type_id, 1)?;
                    bppl_builder.set_bin_type_copies_min(bppl_bin_type_id, 0)?;
                    orig_to_sub_bin_type[bin_type_id as usize] = bppl_bin_type_id;
                    // The builder of this port rejects item types with zero
                    // copies, while upstream adds them: skip them and keep the
                    // corresponding mappings.
                    let mut kp_to_bppl: Vec<ItemTypeId> = vec![-1; kp2orig.len()];
                    let mut bppl_to_orig: Vec<ItemTypeId> = Vec::new();
                    let mut skipped_item_type_used = false;
                    for (kp_item_type_id, &item_type_id) in kp2orig.iter().enumerate() {
                        let item_type = instance.item_type(item_type_id);
                        let free_copies = item_type.copies
                            - item_type.copies_fixed
                            - (solution.item_copies(item_type_id)
                                - partial_fixed_copies[item_type_id as usize]);
                        let copies = free_copies / number_of_copies
                            + bin_fixed_copies[item_type_id as usize];
                        if copies <= 0 {
                            if kp_solution.item_copies(kp_item_type_id as ItemTypeId) > 0 {
                                skipped_item_type_used = true;
                            }
                            continue;
                        }
                        let bppl_item_type_id = bppl_builder.add_item_type_from(
                            instance,
                            item_type_id,
                            &orig_to_sub_bin_type,
                        )?;
                        bppl_builder.set_item_type_profit(
                            bppl_item_type_id,
                            profits[item_type_id as usize],
                        )?;
                        bppl_builder.set_item_type_copies(bppl_item_type_id, copies)?;
                        kp_to_bppl[kp_item_type_id] = bppl_item_type_id;
                        bppl_to_orig.push(item_type_id);
                    }
                    let bppl_instance = bppl_builder.build()?;

                    let bppl_output = if skipped_item_type_used {
                        // The knapsack pattern uses an item type which cannot
                        // be represented in the leftover sub-instance: keep
                        // the knapsack pattern (upstream never faces this
                        // case, its builder accepts zero-copy item types).
                        None
                    } else {
                        let bppl_output = solver.solve(&bppl_instance);
                        if time_is_up() {
                            break 'iterations;
                        }
                        Some(bppl_output?)
                    };

                    if let Some(bppl_output) = bppl_output {
                        if !bppl_output.is_proven_optimal() {
                            effort_all_subproblems_proven_optimal = false;
                        }
                        let bppl_solution = bppl_output.solution_pool.best();
                        if bppl_solution.feasible() && bppl_solution.number_of_different_bins() > 0
                        {
                            if let Ok(kp_solution_bppl) = mapped_bin_solution(
                                &bppl_instance,
                                kp_solution,
                                0,
                                1,
                                0,
                                &kp_to_bppl,
                            ) {
                                if !bppl_solution.worse_than(&kp_solution_bppl) {
                                    reoptimized_pattern = Some((
                                        mapped_bin_solution(
                                            instance,
                                            bppl_solution,
                                            0,
                                            1,
                                            bin_type_id,
                                            &bppl_to_orig,
                                        )?,
                                        bppl_solution.profit(),
                                    ));
                                }
                            }
                        }
                    }
                }
                let (pattern_solution, pattern_profit) = match reoptimized_pattern {
                    Some(pattern) => pattern,
                    None => (
                        mapped_bin_solution(instance, kp_solution, 0, 1, bin_type_id, &kp2orig)?,
                        kp_solution.profit(),
                    ),
                };
                let kp_solution_orig = pattern_solution;

                solutions_cur[bin_type_id as usize].0 = kp_solution_orig.clone();
                solutions_cur[bin_type_id as usize].1 = pattern_profit;
                output.all_patterns.push(kp_solution_orig.clone());

                // If the objective is VariableSizedBinPacking and the current
                // solution is full, check if it is the new best solution
                // (upstream lines 649-668).
                if variable_sized
                    && solution.number_of_items() + number_of_copies * kp_solution.number_of_items()
                        == instance.number_of_items()
                {
                    let mut solution_tmp = solution.clone();
                    solution_tmp.append_bin(&kp_solution_orig, 0, number_of_copies);
                    let label = format!("iteration {}", output.number_of_iterations);
                    if output.solution_pool.add(solution_tmp, &label) == 1 {
                        if let Some(callback) = &parameters.new_solution_callback {
                            callback(output.solution_pool.best());
                        }
                    }
                }

                // Revert bin_fixed_copies for the next bin type.
                for fixed_item in &bin_type.fixed_items {
                    bin_fixed_copies[fixed_item.item_type_id as usize] -= 1;
                }
            }

            // Find best solution (upstream lines 675-693).
            let mut ratio_best = 0.0;
            let mut bin_type_id_best: BinTypeId = -1;
            for &bin_type_id in &bin_type_ids {
                let bin_type = instance.bin_type(bin_type_id);
                let ratio = solutions_cur[bin_type_id as usize].1 / bin_type.cost;
                if ratio_best < ratio {
                    ratio_best = ratio;
                    bin_type_id_best = bin_type_id;
                }
            }

            if bin_type_id_best == -1 {
                // Upstream: leave the position empty and move on to the next
                // position instead of giving up early, for every objective
                // handled by the fixed-position branch above; only
                // VariableSizedBinPacking genuinely has nothing left to try.
                if variable_sized {
                    break;
                }
                append_empty_bin(&mut solution, instance, bin_type_ids[0], 1)?;
                continue;
            }
            let bin_type_best = instance.bin_type(bin_type_id_best);
            let kp_solution_best = &solutions_cur[bin_type_id_best as usize].0;

            // Compute the number of copies of the selected Knapsack solution
            // to add. Only free items limit number_of_copies.
            for fixed_item in &bin_type_best.fixed_items {
                bin_fixed_copies[fixed_item.item_type_id as usize] += 1;
            }
            let mut number_of_copies = bin_type_best.copies - solution.bin_copies(bin_type_id_best);
            for item_type_id in 0..number_of_item_types {
                let item_type = instance.item_type(item_type_id);
                let free_remaining = item_type.copies
                    - item_type.copies_fixed
                    - (solution.item_copies(item_type_id)
                        - partial_fixed_copies[item_type_id as usize]);
                let free_packed = kp_solution_best.item_copies(item_type_id)
                    - bin_fixed_copies[item_type_id as usize];
                if free_packed > 0 {
                    number_of_copies = number_of_copies.min(free_remaining / free_packed);
                }
            }
            for fixed_item in &bin_type_best.fixed_items {
                bin_fixed_copies[fixed_item.item_type_id as usize] -= 1;
            }
            if number_of_copies < 1 {
                return Err(Error::invalid(format!(
                    "sequential value correction: number_of_copies: {}.",
                    number_of_copies
                )));
            }

            // Update ratio_sums (upstream lines 753-781).
            let mut item_space = 0.0;
            for item_type_id in 0..number_of_item_types {
                item_space += kp_solution_best.item_copies(item_type_id) as f64
                    * instance.item_type(item_type_id).space() as f64;
            }
            let waste = bin_type_best.space() as f64 - item_space;
            for item_type_id in 0..number_of_item_types {
                let item_type = instance.item_type(item_type_id);
                let copies = kp_solution_best.item_copies(item_type_id) as f64;
                let ratio = copies * item_type.space() as f64 / item_space;
                item_type_adjusted_space[item_type_id as usize] += number_of_copies as f64
                    * (copies * instance.item_type(item_type_id).space() as f64 + ratio * waste);
            }
            bins_spaces.push((item_space, bin_type_best.space() as f64, number_of_copies));

            // Update partial_fixed_copies, then current solution.
            for fixed_item in &bin_type_best.fixed_items {
                partial_fixed_copies[fixed_item.item_type_id as usize] += number_of_copies;
            }
            solution.append_bin(kp_solution_best, 0, number_of_copies);
        }

        // Compute the spread of the fill rates of the bins (upstream lines
        // 809-845).
        let all_items_packed = objective != Objective::Knapsack
            && solution.number_of_items() == instance.number_of_items()
            && !bins_spaces.is_empty();
        let mut fill_rate_spread = 0.0;
        if all_items_packed {
            // Exclude one copy of the last bin, which is usually not full,
            // even in an optimal solution. For variable-sized bin packing,
            // the type of the last bin is chosen like the others, so it is
            // kept.
            if !variable_sized {
                if let Some(last) = bins_spaces.last_mut() {
                    last.2 -= 1;
                }
            }
            let mut weight_sum = 0.0;
            let mut fill_rate_sum = 0.0;
            for &(item_space, bin_space, copies) in &bins_spaces {
                let fill_rate = item_space / bin_space;
                weight_sum += copies as f64 * item_space;
                fill_rate_sum += copies as f64 * item_space * fill_rate;
            }
            // With a single bin, the fill rates are uniform.
            if weight_sum > 0.0 {
                let fill_rate_mean = fill_rate_sum / weight_sum;
                let mut variance = 0.0;
                for &(item_space, bin_space, copies) in &bins_spaces {
                    let fill_rate = item_space / bin_space;
                    variance += copies as f64
                        * item_space
                        * (fill_rate - fill_rate_mean)
                        * (fill_rate - fill_rate_mean);
                }
                variance /= weight_sum;
                fill_rate_spread = variance.sqrt() / fill_rate_mean;
            }
        }

        // Update the number of iterations without improvement.
        let improved = if all_items_packed {
            fill_rate_spread < effort_best_fill_rate_spread
        } else {
            effort_best_solution.worse_than(&solution)
        };
        if effort_best_solution.worse_than(&solution) {
            effort_best_solution = solution.clone();
        }
        if all_items_packed && fill_rate_spread < effort_best_fill_rate_spread {
            effort_best_fill_rate_spread = fill_rate_spread;
        }
        if improved {
            number_of_iterations_without_improvement = 0;
        } else {
            number_of_iterations_without_improvement += 1;
        }

        // Update best solution (upstream lines 863-866).
        let label = format!("iteration {}", output.number_of_iterations);
        if output.solution_pool.add(solution.clone(), &label) == 1 {
            if let Some(callback) = &parameters.new_solution_callback {
                callback(output.solution_pool.best());
            }
        }

        // Check BinPacking goal (upstream lines 868-878).
        let mut bin_packing_goal_reached = false;
        if objective == Objective::BinPacking
            && output.solution_pool.best().number_of_items() == instance.number_of_items()
        {
            if output.solution_pool.best().number_of_bins() <= 1 {
                break 'iterations;
            }
            if output.solution_pool.best().number_of_bins() <= parameters.bin_packing_goal.max(2) {
                bin_packing_goal_reached = true;
            }
        }

        // If the objective is "Knapsack" and all items have been packed, stop.
        if objective == Objective::Knapsack
            && output.solution_pool.best().number_of_items() == instance.number_of_items()
        {
            break 'iterations;
        }

        // Update profits (upstream lines 885-931).
        for item_type_id in 0..number_of_item_types {
            let item_type = instance.item_type(item_type_id);
            let profit_new = if objective == Objective::Knapsack {
                if solution.item_copies(item_type_id) == 0 {
                    continue;
                }
                item_type.profit / item_type.space() as f64
                    * item_type_adjusted_space[item_type_id as usize]
                    / solution.item_copies(item_type_id) as f64
            } else {
                item_type_adjusted_space[item_type_id as usize] += 100.0
                    * lbs
                    * (item_type.copies
                        - item_type.copies_fixed
                        - (solution.item_copies(item_type_id)
                            - partial_fixed_copies[item_type_id as usize]))
                        as f64;
                item_type_adjusted_space[item_type_id as usize] / item_type.copies as f64
            };
            profits[item_type_id as usize] =
                0.5 * profits[item_type_id as usize] + 0.5 * profit_new;
        }

        // Check if correcting the profits can still improve the solution
        // (upstream lines 933-944).
        let mut increase_subproblem_effort = bin_packing_goal_reached;
        if parameters.maximum_number_of_iterations_without_improvement != -1
            && number_of_iterations_without_improvement
                >= parameters.maximum_number_of_iterations_without_improvement
        {
            increase_subproblem_effort = true;
        }
        if parameters.minimum_fill_rate_spread >= 0.0
            && all_items_packed
            && fill_rate_spread < parameters.minimum_fill_rate_spread
        {
            increase_subproblem_effort = true;
        }

        // After the first iteration following an increase of the subproblem
        // effort, continue from the corrected profits, unless correcting the
        // profits can't improve its solution either (upstream lines 946-954).
        if corrected_profits.is_some() && !increase_subproblem_effort {
            profits = corrected_profits.take().unwrap();
            output.number_of_iterations += 1;
            continue 'iterations;
        }

        // Increase the subproblem effort (upstream lines 956-974).
        if increase_subproblem_effort {
            // If all the subproblems have been solved to optimality, a
            // greater effort would give the same solutions.
            let can_increase = !effort_all_subproblems_proven_optimal
                && match &parameters.increase_subproblem_effort {
                    None => false,
                    Some(callback) => callback(),
                };
            if !can_increase {
                break 'iterations;
            }
            // Right after a previous increase, keep the corrected profits
            // carried from the previous efforts.
            if corrected_profits.is_none() {
                corrected_profits = Some(profits.clone());
            }
            profits = initial_profits.clone();
            effort_best_solution = Solution::new(instance);
            effort_best_fill_rate_spread = f64::INFINITY;
            number_of_iterations_without_improvement = 0;
            effort_all_subproblems_proven_optimal = true;
        }

        output.number_of_iterations += 1;
    }

    output.time = start.elapsed().as_secs_f64();
    Ok(output)
}

/// Built-in knapsack subproblem solver of the rectangleguillotine wrapper.
///
/// Holds the state that the upstream `kp_solve` callback captures: the shared
/// timer, the escalated effort and the optimization mode of the subproblems.
struct BuiltinSolver {
    start: Instant,
    time_limit: f64,
    effort: Rc<Cell<SubproblemEffort>>,
    optimization_mode: OptimizationMode,
}

impl SequentialValueCorrectionSolver for BuiltinSolver {
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>> {
        let remaining = (self.time_limit - self.start.elapsed().as_secs_f64()).max(0.001);
        solve_subproblem(
            instance,
            remaining,
            self.effort.get(),
            self.optimization_mode,
        )
    }
}

/// Sequential value correction with the rectangleguillotine knapsack
/// subproblem solver.
///
/// Returns the whole output of the algorithm (number of iterations and all the
/// patterns generated).
pub fn sequential_value_correction_output<'a>(
    instance: &'a Instance,
    parameters: &SequentialValueCorrectionParameters,
) -> Result<SequentialValueCorrectionOutput<'a>> {
    let start = Instant::now();
    let time_limit = parameters.time_limit;
    let optimization_mode = parameters.optimization_mode;
    let effort = Rc::new(Cell::new(SubproblemEffort::from_parameters(parameters)));

    // Adapt the upstream wrapper `increase_subproblem_effort` callback: the
    // built-in solver increases its effort, then the caller's callback (if
    // any) decides whether the search continues.
    let mut driver_parameters = parameters.clone();
    if let Some(user_callback) = &parameters.increase_subproblem_effort {
        let user_callback = user_callback.clone();
        let effort = effort.clone();
        driver_parameters.increase_subproblem_effort = Some(Rc::new(move || {
            effort.set(effort.get().grown());
            user_callback()
        }));
    }

    let solver = BuiltinSolver {
        start,
        time_limit,
        effort,
        optimization_mode,
    };
    sequential_value_correction_with_solver(instance, &solver, &driver_parameters)
}

/// Sequential value correction heuristic.
///
/// Historical Rust entry point: returns the best solution found. The instance
/// must have all its items packed (except for the `Knapsack` objective, where
/// packing only part of the items is expected).
pub fn sequential_value_correction<'a>(
    instance: &'a Instance,
    parameters: &SequentialValueCorrectionParameters,
) -> Result<Solution<'a>> {
    let output = sequential_value_correction_output(instance, parameters)?;
    let best = output.solution_pool.best();
    if !best.feasible() {
        return Err(Error::invalid(
            "sequential value correction found no feasible solution",
        ));
    }
    if instance.objective() != Objective::Knapsack && !best.full() {
        return Err(Error::invalid(
            "sequential value correction did not pack all the items",
        ));
    }
    Ok(best.clone())
}
