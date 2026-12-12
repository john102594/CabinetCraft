//! Optimization entry point: reduction, bounds, algorithm dispatch and
//! post-processing.
//!
//! Port of `packingsolver/src/rectangleguillotine/optimize.cpp` (1.407 lines)
//! and `include/packingsolver/rectangleguillotine/optimize.hpp` of upstream
//! commit `5a7de6c5`.
//!
//! The driver mirrors upstream:
//!
//! 1. [`AlgorithmFormatter::start`]/[`print_header`] and the cheap
//!    [`optimize_item_types_fit`] necessary condition.
//! 2. Instance reduction ([`crate::reduction`]) wrapping the whole dispatch:
//!    the reduced instance is optimized recursively and the solutions/bounds
//!    are translated back into the original coordinates.
//! 3. Trivial bounds ([`optimize_trivial_bound`]), the one-dimensional-area
//!    relaxation bound ([`optimize_onedimensional_bound`]) and the dual
//!    feasible functions bound ([`optimize_dual_feasible_functions`]).
//! 4. Algorithm selection by objective, size and flags
//!    ([`select_algorithms`]), then the selected algorithms in the upstream
//!    registration order.
//! 5. Post-processing (a legacy step of this Rust port, see
//!    [`post_process_output`]).
//!
//! # Deviations and gaps
//!
//! **Sequential dispatch.** Upstream runs the selected algorithms in parallel
//! (`run(tasks, ...)`), except in `NotAnytimeSequential` mode. The ported
//! algorithm modules do not expose the callbacks/end-boolean plumbing upstream
//! uses to share progress between threads, so the dispatcher runs them
//! sequentially in registration order. This is equivalent to the upstream
//! `NotAnytimeDeterministic` replay order (every algorithm reports into the
//! shared formatter after the previously started one), keeps runs
//! deterministic, and lets every algorithm run with the remaining time.
//! Consequences: algorithms do not see the solutions found concurrently by
//! the others while they run (the `tree_search_hypergraph` `best_known_profit`
//! callback is snapshotted when it starts), and the shared end flag is only
//! checked between algorithms, so an algorithm that becomes useless once
//! another one proves optimality is not preempted mid-run.
//!
//! **Memory limit.** `memory_limit_megabytes` is accepted but ignored: the
//! ported modules have no cooperative checkpoint where the RSS monitor of
//! `algorithms/thread_pool.hpp` could flip the end flag.
//!
//! **Algorithm errors.** The ported algorithm modules return `Err` where
//! upstream throws an exception from an algorithm task (for example a tree
//! search that finds no feasible solution before the time limit). The
//! dispatcher ignores the error and continues with the next algorithm instead
//! of aborting the whole optimization, so a partial port cannot fail a run
//! that another algorithm would complete.
//!
//! **Linear programming solver.** Upstream exposes
//! `linear_programming_solver_name` (CLP by default). The Rust port only links
//! HiGHS (optional `lp` feature), so the parameter is not exposed; the JSON
//! output and the CLI keep accepting the upstream option for compatibility.
//!
//! **`column_generation` (bin packing master/pricing).** The generic framework
//! is ported ([`crate::column_generation`]) but the `rectangleguillotine` model
//! of `algorithms/column_generation.hpp` is not; when the selection picks it,
//! the dispatcher falls back to the column generation over strips when that
//! algorithm supports the instance, and otherwise skips it (the automatic
//! selection always also selects a ported algorithm for those objectives).
//!
//! **`optimize_onedimensional_bound`.** Upstream solves the full
//! one-dimensional relaxation (with its own algorithm selection). The port
//! computes the same cheap bounds directly: the area/Dantzig continuous
//! bounds, the area bin packing bound, and the linear-relaxation bound of the
//! variable-sized bin packing over areas (solved in closed form, without a
//! linear programming solver). For instances with fewer than 100 item types,
//! upstream can find tighter bounds with the real one-dimensional solver;
//! every bound computed here is still valid.
//!
//! **`optimize_dual_feasible_functions`.** Upstream relaxes the instances to
//! `rectangle` and runs the two-dimensional dual feasible functions. The port
//! runs the ported *one-dimensional* dual feasible functions on the item/bin
//! areas, which is a valid (weaker) relaxation.
//!
//! **`request_blocks`.** Upstream precomputes the maximal-spaces blocks once on
//! the instance so that the subproblems reuse them. The ported block module is
//! stateless (`compute_blocks` is called by the algorithms), so the helper is
//! a no-op here.
//!
//! **Dichotomic search.** The ported [`crate::dichotomic_search`] is the
//! sequential-feasibility adaptation; its queue-size/waste-threshold loop is
//! not exposed, so it is called once per optimization.
//!
//! **Post-processing.** Upstream's `optimize` does not post-process: its
//! `main` applies `minimize_number_of_stages`, `group_identical_bins` and
//! `sort_subplates` to the best solution. The previous Rust pipeline did it
//! inside `optimize`, and the existing tests depend on it, so it is kept here
//! behind the historical `post_process`/`minimize_number_of_stages`/
//! `group_identical_bins`/`sort_subplates` parameters.
//!
//! **Historical pipeline.** The historical Rust `optimize` ran a fixed
//! candidate pipeline instead of the upstream automatic selection. To keep its
//! results (and every existing parity test) stable, the historical `use_*`
//! flags are preserved: when at least one of them is set (the
//! [`OptimizeParameters::default`] sets several), the driver runs the
//! historical pipeline with those flags as enable/disable switches; when none
//! is set (upstream's own default), the upstream automatic selection
//! ([`select_algorithms`]) drives the dispatch. The upstream-named flags
//! (`use_column_generation_strips`, `use_sequential_strips_onedimensional`,
//! `use_tree_search_hypergraph*`, `use_benders_decomposition`, ...) enable the
//! corresponding algorithms in both paths.
//!
//! **`NotAnytimeDeterministic`.** Implemented as the sequential dispatch (which
//! reports in the same fixed order the upstream replay uses) instead of
//! parallel local formatters replayed afterwards.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::algorithm_formatter::AlgorithmFormatter;
use crate::benders_decomposition::{benders_decomposition, BendersDecompositionParameters};
#[cfg(feature = "lp")]
use crate::column_generation_strips::{
    column_generation_strips_output, ColumnGenerationStripsParameters,
    OptimizationMode as ColumnGenerationOptimizationMode,
};
use crate::dichotomic_search::{dichotomic_search, DichotomicSearchParameters};
use crate::dual_feasible_functions::{bin_packing_bound, BinPackingInstance};
use crate::error::{Error, Result};
use crate::heuristic::optimize_greedy;
use crate::hypergraph_infinite_copies::{
    tree_search_hypergraph_infinite_copies, HypergraphInfiniteCopiesParameters,
};
use crate::instance::Instance;
use crate::maximal_spaces::{optimize_maximal_spaces, MaximalSpacesParameters};
use crate::maximal_spaces_tree::{
    tree_search_maximal_spaces_bin_packing, tree_search_maximal_spaces_exact,
    tree_search_maximal_spaces_open_dimension, TreeSearchMaximalSpacesParameters,
};
use crate::output::Output;
use crate::post_process::{group_identical_bins, minimize_number_of_stages, sort_subplates};
use crate::reduction::{Reduction, ReductionParameters};
#[cfg(feature = "lp")]
use crate::sequential_strips::{sequential_strips_onedimensional, SequentialStripsParameters};
use crate::sequential_value_correction::{
    sequential_value_correction_output, SequentialValueCorrectionParameters,
};
use crate::solution::Solution;
use crate::strip_packing::pack_strips;
use crate::tree_search::{tree_search, TreeSearchParameters};
#[cfg(feature = "lp")]
use crate::tree_search_hypergraph::{
    tree_search_hypergraph, tree_search_hypergraph_number_of_states,
    tree_search_hypergraph_supported, TreeSearchHypergraphParameters,
};
use crate::types::{
    is_knapsack, is_variable_sized_bin_packing, Area, BinPos, Counter, Objective, OptimizationMode,
    Profit,
};

#[cfg(feature = "lp")]
use crate::lp_blocks::{optimize_lp_blocks, LpBlocksParameters};
#[cfg(feature = "lp")]
use crate::lp_strips::{optimize_lp_strips, LpStripsParameters};

/// Callback called each time the formatter records a new best solution or a
/// tighter bound (upstream `new_solution_callback`).
///
/// It receives the output being built; the callback owns no reference to it
/// and must not keep it.
pub type OutputCallback = Arc<dyn for<'o> Fn(&Output<'o>) + Send + Sync>;

/// Wrapper with a manual [`fmt::Debug`] implementation, so that
/// [`OptimizeParameters`] can still derive `Debug`.
#[derive(Clone)]
pub struct NewSolutionCallback(pub OutputCallback);

impl NewSolutionCallback {
    /// Create a new new-solution callback from a closure or function.
    pub fn new<F>(callback: F) -> Self
    where
        F: for<'o> Fn(&Output<'o>) + Send + Sync + 'static,
    {
        NewSolutionCallback(Arc::new(callback))
    }
}

impl fmt::Debug for NewSolutionCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NewSolutionCallback(..)")
    }
}

/// Parameters of [`optimize`].
///
/// The `use_*` fields mirror the upstream `OptimizeParameters` flags. The
/// historical Rust aliases (`use_maximal_spaces`, `use_dp`, `use_lp`,
/// `use_sequential_strips`, `use_greedy`, `beam_width`,
/// `maximum_number_of_blocks`, `reduce`, `post_process`, ...) are kept for API
/// and test compatibility; see the module documentation for how the two sets
/// interact.
#[derive(Clone, Debug)]
pub struct OptimizeParameters {
    /*
     * Common parameters.
     */
    /// Time limit in seconds.
    pub time_limit: f64,
    /// Verbosity level of the formatter (0: no message).
    pub verbosity_level: i32,
    /// Optimization mode.
    pub optimization_mode: OptimizationMode,
    /// Memory limit in mebibytes (0: unlimited). Accepted but ignored, see the
    /// module documentation.
    pub memory_limit_megabytes: i64,
    /// Write the JSON output while the search progresses (upstream
    /// `write_json_output`).
    pub write_json_output: bool,
    /// Path the JSON output is written to on every update when
    /// [`Self::write_json_output`] is set (upstream `main.cpp` `-o`).
    pub output_json_path: Option<String>,
    /// Called on every new best solution/bound (upstream
    /// `new_solution_callback`).
    pub new_solution_callback: Option<NewSolutionCallback>,
    /// Path prefix of the JSON search tree output (tree search).
    pub json_search_tree_path: Option<String>,

    /*
     * Historical Rust parameters, kept for compatibility.
     */
    /// Enable the instance reduction.
    pub reduce: bool,
    /// Enable the greedy/strip-packing heuristic candidates.
    pub use_greedy: bool,
    /// Historical alias of [`Self::use_tree_search_maximal_spaces`].
    pub use_maximal_spaces: bool,
    /// Historical alias of
    /// [`Self::use_tree_search_hypergraph_infinite_copies`].
    pub use_dp: bool,
    /// Enable the legacy block/strip integer-programming candidates (they use
    /// the first bin types and at most four item types).
    pub use_lp: bool,
    /// Historical alias of [`Self::use_sequential_strips_onedimensional`].
    pub use_sequential_strips: bool,
    /// Historical alias of [`Self::use_sequential_value_correction`].
    pub use_svc: bool,
    /// Historical alias of [`Self::use_tree_search_hypergraph`].
    pub use_hypergraph: bool,
    /// Beam width of the beam-search based algorithms.
    pub beam_width: usize,
    /// Maximum number of blocks generated per bin type.
    pub maximum_number_of_blocks: i64,
    /// Run the post-processes at the end of the optimization (historical Rust
    /// step, see the module documentation).
    pub post_process: bool,
    /// Post-process: minimize the number of stages of the best solution.
    pub minimize_number_of_stages: bool,
    /// Post-process: group the identical bins of the best solution.
    pub group_identical_bins: bool,
    /// Post-process: sort the sub-plates of the best solution.
    pub sort_subplates: bool,

    /*
     * Upstream algorithm flags.
     */
    /// Use the tree search algorithm.
    pub use_tree_search: bool,
    /// Use the tree search with maximal spaces algorithm.
    pub use_tree_search_maximal_spaces: bool,
    /// Use the column generation over strips algorithm.
    pub use_column_generation_strips: bool,
    /// Use the sequential strips / one-dimensional algorithm.
    pub use_sequential_strips_onedimensional: bool,
    /// Use the tree search hypergraph (infinite copies) algorithm.
    pub use_tree_search_hypergraph_infinite_copies: bool,
    /// Use the tree search hypergraph algorithm.
    pub use_tree_search_hypergraph: bool,
    /// Use the sequential value correction algorithm.
    pub use_sequential_value_correction: bool,
    /// Use the (bin packing) column generation algorithm.
    pub use_column_generation: bool,
    /// Use the Benders decomposition algorithm.
    pub use_benders_decomposition: bool,
    /// Use the dichotomic search algorithm.
    pub use_dichotomic_search: bool,
    /// Force running the dual feasible functions bound even when the instance
    /// has more than 100 items.
    pub use_dual_feasible_functions: bool,
    /// Guides used by the tree search algorithm (upstream `GuideId`s).
    pub tree_search_guides: Vec<i32>,

    /*
     * Automatic-selection thresholds.
     */
    /// Threshold to consider that a bin contains "many" items.
    pub many_items_in_bins_threshold: Counter,
    /// Second threshold to consider that a bin contains "many" items.
    pub many_items_in_bins_threshold_2: Counter,
    /// Factor to consider that the number of copies of items is "high".
    pub many_item_type_copies_factor: Counter,
    /// Maximum bin area for the automatic selection of the
    /// infinite-copies hypergraph on single-bin knapsack instances.
    pub tree_search_hypergraph_infinite_copies_maximum_bin_area: Area,
    /// Maximum number of states of the hypergraph for its automatic selection.
    pub tree_search_hypergraph_maximum_number_of_states: Counter,

    /*
     * Sequential value correction parameters.
     */
    /// Restrict the bin types tried at each step (variable-sized bin packing).
    pub sequential_value_correction_restrict_bin_types: bool,
    /// Exponent of the scarce-item-types profit factor.
    pub sequential_value_correction_scarce_item_types_profit_factor_exponent: f64,
    /// Factor favoring the items which are large compared to the bins.
    pub sequential_value_correction_initial_profit_relative_space_factor: f64,
    /// Minimum fill-rate spread under which correcting the profits cannot
    /// improve the solution anymore.
    pub sequential_value_correction_minimum_fill_rate_spread: f64,
    /// Maximum number of iterations without improvement in anytime mode.
    pub sequential_value_correction_maximum_number_of_iterations_without_improvement: Counter,

    /*
     * Subproblem sizes.
     */
    /// Size of the tree search queue for the column generation pricing
    /// subproblems.
    pub column_generation_subproblem_tree_search_queue_size: i64,
    /// Size of the maximal-spaces queue for the column generation pricing
    /// subproblems.
    pub column_generation_subproblem_tree_search_maximal_spaces_queue_size: i64,
    /// Size of the tree search queue in the non-anytime modes.
    pub not_anytime_tree_search_queue_size: i64,
    /// Size of the maximal-spaces queue in the non-anytime modes.
    pub not_anytime_tree_search_maximal_spaces_queue_size: i64,
    /// Size of the tree search queue of the sequential value correction
    /// subproblems in the non-anytime modes.
    pub not_anytime_sequential_value_correction_subproblem_tree_search_queue_size: i64,
    /// Size of the maximal-spaces queue of the sequential value correction
    /// subproblems in the non-anytime modes.
    pub not_anytime_sequential_value_correction_subproblem_tree_search_maximal_spaces_queue_size:
        i64,
    /// Maximum number of iterations of the sequential value correction in the
    /// non-anytime modes.
    pub not_anytime_sequential_value_correction_number_of_iterations: Counter,
    /// Maximum array size of the infinite-copies hypergraph in the
    /// non-anytime modes.
    pub not_anytime_tree_search_hypergraph_infinite_copies_maximum_array_size: Counter,
    /// Maximum number of operations per item of the tree search hypergraph in
    /// the non-anytime modes.
    pub not_anytime_tree_search_hypergraph_number_of_operations_per_item: Counter,
    /// Size of the tree search queue of the dichotomic search subproblems in
    /// the non-anytime modes.
    pub not_anytime_dichotomic_search_subproblem_tree_search_queue_size: i64,

    /// Parameters of the instance reduction.
    pub reduction_parameters: ReductionParameters,
}

impl Default for OptimizeParameters {
    fn default() -> Self {
        OptimizeParameters {
            time_limit: 10.0,
            verbosity_level: 0,
            optimization_mode: OptimizationMode::Anytime,
            memory_limit_megabytes: 0,
            write_json_output: false,
            output_json_path: None,
            new_solution_callback: None,
            json_search_tree_path: None,

            reduce: true,
            use_greedy: true,
            use_maximal_spaces: true,
            use_dp: true,
            use_lp: true,
            use_sequential_strips: true,
            use_svc: false,
            use_hypergraph: false,
            beam_width: 16,
            maximum_number_of_blocks: 500,
            post_process: true,
            minimize_number_of_stages: true,
            group_identical_bins: true,
            sort_subplates: false,

            use_tree_search: true,
            use_tree_search_maximal_spaces: false,
            use_column_generation_strips: false,
            use_sequential_strips_onedimensional: false,
            use_tree_search_hypergraph_infinite_copies: false,
            use_tree_search_hypergraph: false,
            use_sequential_value_correction: false,
            use_column_generation: false,
            use_benders_decomposition: false,
            use_dichotomic_search: true,
            use_dual_feasible_functions: false,
            tree_search_guides: Vec::new(),

            many_items_in_bins_threshold: 16,
            many_items_in_bins_threshold_2: 64,
            many_item_type_copies_factor: 1,
            tree_search_hypergraph_infinite_copies_maximum_bin_area: 10_000_000,
            tree_search_hypergraph_maximum_number_of_states: 1 << 22,

            sequential_value_correction_restrict_bin_types: true,
            sequential_value_correction_scarce_item_types_profit_factor_exponent: 1.0,
            sequential_value_correction_initial_profit_relative_space_factor: 0.5,
            sequential_value_correction_minimum_fill_rate_spread: 0.05,
            sequential_value_correction_maximum_number_of_iterations_without_improvement: 2,

            column_generation_subproblem_tree_search_queue_size: 128,
            column_generation_subproblem_tree_search_maximal_spaces_queue_size: 16,
            not_anytime_tree_search_queue_size: 2048,
            not_anytime_tree_search_maximal_spaces_queue_size: 16,
            not_anytime_sequential_value_correction_subproblem_tree_search_queue_size: 128,
            not_anytime_sequential_value_correction_subproblem_tree_search_maximal_spaces_queue_size:
                16,
            not_anytime_sequential_value_correction_number_of_iterations: 32,
            not_anytime_tree_search_hypergraph_infinite_copies_maximum_array_size: 1_500_000,
            not_anytime_tree_search_hypergraph_number_of_operations_per_item: 10_000,
            not_anytime_dichotomic_search_subproblem_tree_search_queue_size: 128,

            reduction_parameters: ReductionParameters::default(),
        }
    }
}

impl OptimizeParameters {
    /// JSON representation of the parameters (upstream
    /// `Parameters::to_json`), stored in the `Parameters` field of the JSON
    /// output.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "TimeLimit": self.time_limit,
            "VerbosityLevel": self.verbosity_level,
            "OptimizationMode": self.optimization_mode.to_string(),
            "MemoryLimitMegabytes": self.memory_limit_megabytes,
            "WriteJsonOutput": self.write_json_output,
            "Algorithm": {
                "UseTreeSearch": self.use_tree_search,
                "UseTreeSearchMaximalSpaces": self.use_tree_search_maximal_spaces,
                "UseColumnGenerationStrips": self.use_column_generation_strips,
                "UseSequentialStripsOnedimensional": self.use_sequential_strips_onedimensional,
                "UseTreeSearchHypergraphInfiniteCopies":
                    self.use_tree_search_hypergraph_infinite_copies,
                "UseTreeSearchHypergraph": self.use_tree_search_hypergraph,
                "UseSequentialValueCorrection": self.use_sequential_value_correction,
                "UseColumnGeneration": self.use_column_generation,
                "UseBendersDecomposition": self.use_benders_decomposition,
                "UseDichotomicSearch": self.use_dichotomic_search,
                "UseDualFeasibleFunctions": self.use_dual_feasible_functions,
            },
            "TreeSearchGuides": self.tree_search_guides,
            "ManyItemsInBinsThreshold": self.many_items_in_bins_threshold,
            "ManyItemsInBinsThreshold2": self.many_items_in_bins_threshold_2,
            "ManyItemTypeCopiesFactor": self.many_item_type_copies_factor,
            "TreeSearchHypergraphInfiniteCopiesMaximumBinArea":
                self.tree_search_hypergraph_infinite_copies_maximum_bin_area,
            "TreeSearchHypergraphMaximumNumberOfStates":
                self.tree_search_hypergraph_maximum_number_of_states,
            "NotAnytimeTreeSearchQueueSize": self.not_anytime_tree_search_queue_size,
            "NotAnytimeTreeSearchMaximalSpacesQueueSize":
                self.not_anytime_tree_search_maximal_spaces_queue_size,
            "NotAnytimeSequentialValueCorrectionNumberOfIterations":
                self.not_anytime_sequential_value_correction_number_of_iterations,
            "Messages": {
                "FilePath": "",
                "NumberOfStreams": 0,
                "StandardOutput": self.verbosity_level > 0,
                "VerbosityLevel": self.verbosity_level,
            },
        })
    }
}

/// Objective support of the top-level [`optimize`] entry point.
fn supported_objective(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::BinPackingCuttingCost
            | Objective::Knapsack
            | Objective::KnapsackWithLeftovers
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost
            | Objective::Feasibility
            | Objective::OpenDimensionX
            | Objective::OpenDimensionY
    )
}

/// Optimize an instance.
///
/// Returns an error if the objective is not supported or if no feasible
/// solution was found (unless the instance was proven infeasible, in which case
/// the returned output has `is_proven_infeasible` set).
pub fn optimize<'a>(instance: &'a Instance, parameters: &OptimizeParameters) -> Result<Output<'a>> {
    if !supported_objective(instance.objective()) {
        return Err(Error::unsupported(format!(
            "optimize does not support objective \"{}\"",
            instance.objective()
        )));
    }
    let output = optimize_impl(instance, parameters)?;
    if !output.solution_pool.best().feasible() && !output.is_proven_infeasible {
        return Err(Error::invalid(
            "no feasible solution found for the instance",
        ));
    }
    Ok(output)
}

/// Optimization without the "no feasible solution" error, so that the
/// reduction wrapper can forward the (possibly empty) output of a reduced
/// instance.
fn optimize_impl<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
) -> Result<Output<'a>> {
    let output = Output::new(instance);
    let mut formatter = AlgorithmFormatter::new(instance, parameters, output);
    formatter.start();
    formatter.print_header();

    // Prove infeasibility when an item type fits in no bin type.
    optimize_item_types_fit(instance, &mut formatter);
    if formatter.output().is_proven_infeasible {
        formatter.end();
        return Ok(formatter.into_output());
    }

    // Instance reduction, wrapping the whole dispatch like upstream.
    if parameters.reduce && parameters.reduction_parameters.reduce {
        if let Ok(reduction) = build_reduction(instance, parameters) {
            if reduction.proven_infeasible() {
                formatter.update_is_proven_infeasible();
                formatter.end();
                return Ok(formatter.into_output());
            }
            let mut reduced_parameters = parameters.clone();
            reduced_parameters.verbosity_level = 0;
            reduced_parameters.write_json_output = false;
            reduced_parameters.output_json_path = None;
            reduced_parameters.new_solution_callback = None;
            reduced_parameters.reduce = false;
            reduced_parameters.reduction_parameters.reduce = false;
            reduced_parameters.post_process = false;
            reduced_parameters.minimize_number_of_stages = false;
            reduced_parameters.group_identical_bins = false;
            reduced_parameters.sort_subplates = false;
            reduced_parameters.time_limit = formatter.remaining_time();

            if let Ok(reduced_output) = optimize_impl(reduction.instance(), &reduced_parameters) {
                report_reduced_output(
                    instance,
                    parameters,
                    &reduction,
                    &reduced_output,
                    &mut formatter,
                );
            }

            post_process_output(instance, parameters, &mut formatter);
            formatter.end();
            return Ok(formatter.into_output());
        }
    }

    // Trivial bounds.
    optimize_trivial_bound(instance, &mut formatter);
    if matches!(
        instance.objective(),
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::Knapsack
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost
            | Objective::Feasibility
    ) {
        optimize_onedimensional_bound(instance, &mut formatter);
    }

    // Dual feasible functions bound (bin packing and feasibility, single bin
    // type, when the instance is small enough or forced).
    if matches!(
        instance.objective(),
        Objective::BinPacking | Objective::Feasibility
    ) && instance.number_of_bin_types() == 1
        && (parameters.use_dual_feasible_functions || instance.number_of_items() <= 100)
    {
        optimize_dual_feasible_functions(instance, &mut formatter);
    }

    if formatter.needs_to_end() {
        formatter.end();
        return Ok(formatter.into_output());
    }

    if has_historical_flags(parameters) {
        run_historical_pipeline(instance, parameters, &mut formatter)?;
    } else {
        let selection = select_algorithms(instance, parameters);
        run_selected_algorithms(instance, parameters, &selection, &mut formatter)?;
    }

    post_process_output(instance, parameters, &mut formatter);
    formatter.end();
    Ok(formatter.into_output())
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Reduction ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Build the reduced instance, if the reduction applies.
fn build_reduction<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
) -> Result<Reduction<'a>> {
    Reduction::new(instance, &parameters.reduction_parameters)
}

/// Forward a solution/bound found on the reduced instance to the formatter of
/// the original instance (upstream `report_reduced_output`).
fn report_reduced_output<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    reduction: &Reduction<'a>,
    reduced_output: &Output<'_>,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) {
    let _ = parameters;
    let reduced_solution = reduced_output.solution_pool.best();
    // Skip incomplete solutions: only a solution placing every item is
    // meaningful for the objectives other than knapsack.
    if matches!(
        instance.objective(),
        Objective::Knapsack | Objective::KnapsackWithLeftovers
    ) || reduced_solution.full()
    {
        if let Ok(solution) = reduction.unreduce_solution(reduced_solution) {
            let label = reduced_output.solution_pool.best_label().to_string();
            formatter.update_solution(&solution, &label);
        }
    }
    // Forward the bounds, adding back the dedicated bins left out of the
    // reduced instance (`BinPacking` only).
    let mut translated = Output::new(instance);
    translated.update_bounds(reduced_output);
    translated.bin_packing_bound += reduction.number_of_dedicated_bins();
    formatter.update_bounds(&translated);
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Cheap conditions /////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Prove the instance infeasible if an item type doesn't fit in any bin type
/// (upstream `optimize_item_types_fit`).
fn optimize_item_types_fit<'a>(instance: &'a Instance, formatter: &mut AlgorithmFormatter<'a, '_>) {
    if instance.objective() == Objective::Knapsack {
        return;
    }
    for item_type_id in 0..instance.number_of_item_types() {
        if instance.item_type(item_type_id).copies == 0 {
            continue;
        }
        if !instance.fits_some_bin(item_type_id) {
            formatter.update_is_proven_infeasible();
            return;
        }
    }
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

/// Continuous (Dantzig) relaxation of the knapsack problem over the areas:
/// sort the item types by decreasing profit/area ratio and fill the total bin
/// area, the last item type fractionally.
fn dantzig_knapsack_bound(instance: &Instance) -> Profit {
    let total_capacity: Area = (0..instance.number_of_bin_types())
        .map(|bin_type_id| {
            let bin_type = instance.bin_type(bin_type_id);
            bin_type.area() * bin_type.copies.max(0)
        })
        .sum();
    let mut item_types: Vec<i32> = (0..instance.number_of_item_types()).collect();
    item_types.sort_by(|&item_type_id_1, &item_type_id_2| {
        let item_type_1 = instance.item_type(item_type_id_1);
        let item_type_2 = instance.item_type(item_type_id_2);
        (item_type_2.profit * item_type_1.area() as f64)
            .partial_cmp(&(item_type_1.profit * item_type_2.area() as f64))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut bound = 0.0;
    let mut remaining_capacity = total_capacity;
    for item_type_id in item_types {
        if remaining_capacity <= 0 {
            break;
        }
        let item_type = instance.item_type(item_type_id);
        if item_type.area() <= 0 {
            continue;
        }
        let copies = item_type.copies.max(0);
        let item_total_area = item_type.area() * copies;
        if item_total_area <= remaining_capacity {
            bound += item_type.profit * copies as f64;
            remaining_capacity -= item_total_area;
        } else {
            bound += item_type.profit * (remaining_capacity as f64 / item_type.area() as f64);
            remaining_capacity = 0;
        }
    }
    bound + negative_penalty_sum(instance)
}

/// Number of bins needed to cover the item area, filling the bin types in the
/// order of the instance.
fn area_bin_packing_bound(instance: &Instance) -> BinPos {
    let mut remaining_area = instance.item_area();
    let mut bound = 0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        if remaining_area <= 0 {
            break;
        }
        let bin_type = instance.bin_type(bin_type_id);
        let area = bin_type.area();
        if area <= 0 {
            continue;
        }
        let bins_needed = (remaining_area + area - 1) / area;
        let bins_used = bins_needed.min(bin_type.copies.max(0));
        bound += bins_used;
        remaining_area -= bins_used * area;
    }
    bound
}

/// Lower bound on the cost of a variable-sized bin packing instance from the
/// linear relaxation of "select (fractional) bins covering the item area",
/// with unlimited copies of every bin type.
///
/// This is the closed-form solution of the upstream one-dimensional linear
/// relaxation: fill the bin types by increasing cost/area ratio.
fn variable_sized_bin_packing_lp_bound(instance: &Instance) -> Profit {
    let item_area = instance.item_area();
    if item_area <= 0 {
        return 0.0;
    }
    let mut bin_types: Vec<i32> = (0..instance.number_of_bin_types()).collect();
    bin_types.sort_by(|&bin_type_id_1, &bin_type_id_2| {
        let bin_type_1 = instance.bin_type(bin_type_id_1);
        let bin_type_2 = instance.bin_type(bin_type_id_2);
        let ratio_1 = bin_type_1.cost / bin_type_1.area().max(1) as f64;
        let ratio_2 = bin_type_2.cost / bin_type_2.area().max(1) as f64;
        ratio_1
            .partial_cmp(&ratio_2)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut bound = 0.0;
    let mut remaining_area = item_area;
    for bin_type_id in bin_types {
        if remaining_area <= 0 {
            break;
        }
        let bin_type = instance.bin_type(bin_type_id);
        let area = bin_type.area();
        if area <= 0 {
            continue;
        }
        if area <= remaining_area {
            bound += bin_type.cost;
            remaining_area -= area;
        } else {
            bound += bin_type.cost * (remaining_area as f64 / area as f64);
            remaining_area = 0;
        }
    }
    bound
}

/// Bound on the cutting cost of a variable-sized bin packing solution from a
/// bound on the cost of its bins (upstream
/// `variable_sized_bin_packing_cutting_cost_bound`).
fn variable_sized_bin_packing_cutting_cost_bound(
    instance: &Instance,
    bins_cost_bound: Profit,
) -> Profit {
    if instance.number_of_items() == 0 || instance.number_of_bin_types() == 0 {
        return bins_cost_bound;
    }
    let mut pattern_cost_bound = instance.bin_type(0).pattern_cost;
    for bin_type_id in 1..instance.number_of_bin_types() {
        pattern_cost_bound = pattern_cost_bound.min(instance.bin_type(bin_type_id).pattern_cost);
    }
    bins_cost_bound + pattern_cost_bound
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// Bounds ////////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Cheap bounds which don't require any search (upstream
/// `optimize_trivial_bound`).
fn optimize_trivial_bound<'a>(instance: &'a Instance, formatter: &mut AlgorithmFormatter<'a, '_>) {
    match instance.objective() {
        Objective::Knapsack => {
            formatter.update_knapsack_bound(dantzig_knapsack_bound(instance));
        }
        Objective::BinPacking => {
            formatter.update_bin_packing_bound(area_bin_packing_bound(instance));
        }
        Objective::OpenDimensionX | Objective::OpenDimensionY => {
            let bin_type = instance.bin_type(0);
            let fixed_dimension = if instance.objective() == Objective::OpenDimensionX {
                bin_type.rect.h
            } else {
                bin_type.rect.w
            };
            let mut bound = if fixed_dimension > 0 {
                (instance.item_area() + fixed_dimension - 1) / fixed_dimension
            } else {
                0
            };
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let mut item_min_extent = if instance.objective() == Objective::OpenDimensionX {
                    item_type.rect.w
                } else {
                    item_type.rect.h
                };
                if !item_type.oriented {
                    item_min_extent =
                        item_min_extent.min(if instance.objective() == Objective::OpenDimensionX {
                            item_type.rect.h
                        } else {
                            item_type.rect.w
                        });
                }
                bound = bound.max(item_min_extent);
            }
            if instance.objective() == Objective::OpenDimensionX {
                formatter.update_open_dimension_x_bound(bound);
            } else {
                formatter.update_open_dimension_y_bound(bound);
            }
        }
        _ => {}
    }
}

/// Bound from the one-dimensional relaxation of the instance
/// (upstream `optimize_onedimensional_bound`).
///
/// The relaxation only keeps the areas of the bins and of the items. It is a
/// valid relaxation: every solution of the original instance is a solution of
/// it with the same cost. This port computes the cheap bounds of that
/// relaxation directly instead of solving it with the (not ported)
/// `onedimensional` module, see the module documentation.
fn optimize_onedimensional_bound<'a>(
    instance: &'a Instance,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) {
    // The one-dimensional relaxation is a relaxation: if the total item area
    // exceeds the total bin area, the instance is infeasible (except for the
    // knapsack objective, where packing a subset of the items is expected).
    if !is_knapsack(instance.objective()) && instance.item_area() > instance.bin_area() {
        formatter.update_is_proven_infeasible();
        return;
    }

    match instance.objective() {
        Objective::BinPacking => {
            formatter.update_bin_packing_bound(area_bin_packing_bound(instance));
        }
        Objective::Knapsack => {
            // The one-dimensional continuous relaxation of the knapsack over
            // the areas is the same Dantzig bound as the trivial one.
            formatter.update_knapsack_bound(dantzig_knapsack_bound(instance));
        }
        Objective::VariableSizedBinPacking
        | Objective::VariableSizedBinPackingWithLeftovers
        | Objective::VariableSizedBinPackingCuttingCost => {
            let bound = variable_sized_bin_packing_lp_bound(instance);
            formatter.update_variable_sized_bin_packing_bound(bound);
            if instance.objective() == Objective::VariableSizedBinPackingCuttingCost {
                formatter.update_cutting_cost_bound(variable_sized_bin_packing_cutting_cost_bound(
                    instance, bound,
                ));
            }
        }
        // No bound for these objectives; only the infeasibility above.
        Objective::BinPackingWithLeftovers
        | Objective::KnapsackWithLeftovers
        | Objective::Feasibility => {}
        _ => {}
    }
}

/// Dual feasible functions bound (upstream
/// `optimize_dual_feasible_functions`).
///
/// Upstream relaxes the instance to `rectangle` and runs the
/// two-dimensional dual feasible functions. The port runs the ported
/// one-dimensional dual feasible functions on the item/bin areas, which is a
/// valid (weaker) relaxation of the same necessary condition. Only a single bin
/// type is handled, like the upstream call site.
fn optimize_dual_feasible_functions<'a>(
    instance: &'a Instance,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) {
    if instance.number_of_bin_types() != 1 {
        return;
    }
    let capacity = instance.bin_type(0).area();
    if capacity <= 0 {
        return;
    }
    let mut items: Vec<(i64, i64)> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        if item_type.area() <= 0 || item_type.copies <= 0 {
            continue;
        }
        // An item which doesn't fit in a bin by area makes the instance
        // infeasible for the objectives requiring every item to be packed;
        // ignoring it is still a valid relaxation for the bound.
        items.push((item_type.area(), item_type.copies));
    }
    let bound = bin_packing_bound(&BinPackingInstance::new(capacity, items));
    formatter.update_bin_packing_bound(bound);
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////// Algorithm selection ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Algorithms selected by [`select_algorithms`] (port of the `use_*` local
/// booleans of upstream `optimize`).
#[derive(Clone, Copy, Debug, Default)]
struct AlgorithmSelection {
    tree_search: bool,
    tree_search_maximal_spaces: bool,
    tree_search_hypergraph_infinite_copies: bool,
    benders_decomposition: bool,
    tree_search_hypergraph: bool,
    column_generation_strips: bool,
    sequential_strips_onedimensional: bool,
    sequential_value_correction: bool,
    dichotomic_search: bool,
    column_generation: bool,
}

/// `true` iff one of the historical Rust algorithm flags is enabled.
fn has_historical_flags(parameters: &OptimizeParameters) -> bool {
    parameters.use_tree_search
        || parameters.use_maximal_spaces
        || parameters.use_greedy
        || parameters.use_dp
        || parameters.use_lp
        || parameters.use_sequential_strips
        || parameters.use_svc
        || parameters.use_hypergraph
        || parameters.use_dichotomic_search
}

/// Largest `space()` of the bin types (upstream `largest_bin_space`).
fn largest_bin_space(instance: &Instance) -> f64 {
    let mut space_max = 0.0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        let space = instance.bin_type(bin_type_id).space() as f64;
        if space_max < space {
            space_max = space;
        }
    }
    space_max
}

/// Mean space of the items (upstream `mean_item_space`).
fn mean_item_space(instance: &Instance) -> f64 {
    if instance.number_of_items() <= 0 {
        return 0.0;
    }
    let mut space = 0.0;
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        space += item_type.copies.max(0) as f64 * item_type.space() as f64;
    }
    space / instance.number_of_items() as f64
}

/// Mean number of copies per item type (upstream `mean_item_type_copies`).
fn mean_item_type_copies(instance: &Instance) -> f64 {
    if instance.number_of_item_types() <= 0 {
        return 0.0;
    }
    let mut number_of_copies = 0.0;
    for item_type_id in 0..instance.number_of_item_types() {
        number_of_copies += instance.item_type(item_type_id).copies.max(0) as f64;
    }
    number_of_copies / instance.number_of_item_types() as f64
}

/// Mean number of items per bin (upstream
/// `largest_bin_space(instance) / mean_item_space(instance)`).
fn mean_items_in_bins(instance: &Instance) -> f64 {
    let mean = mean_item_space(instance);
    if mean <= 0.0 {
        f64::INFINITY
    } else {
        largest_bin_space(instance) / mean
    }
}

/// Return true iff the tree search maximal spaces supports the parameters of
/// `instance` (upstream `tree_search_maximal_spaces_supported`).
fn tree_search_maximal_spaces_supported(instance: &Instance) -> bool {
    let parameters = instance.parameters();
    instance.number_of_stages_unlimited()
        && instance.number_of_defects() == 0
        && instance.number_of_non_empty_stacks() == instance.number_of_item_types()
        && parameters.minimum_waste_length == 0
        && parameters.minimum_distance_1_cuts == 0
        && parameters.maximum_distance_1_cuts == -1
        && parameters.minimum_distance_2_cuts == 0
        && parameters.maximum_distance_2_cuts == -1
        && parameters.maximum_number_1_cuts == -1
        && parameters.maximum_number_2_cuts == -1
}

/// Port of the algorithm automatic selection of upstream `optimize`.
fn select_algorithms(instance: &Instance, parameters: &OptimizeParameters) -> AlgorithmSelection {
    let mut selection = AlgorithmSelection {
        tree_search: parameters.use_tree_search,
        tree_search_maximal_spaces: parameters.use_tree_search_maximal_spaces,
        tree_search_hypergraph_infinite_copies: parameters
            .use_tree_search_hypergraph_infinite_copies,
        benders_decomposition: parameters.use_benders_decomposition,
        tree_search_hypergraph: parameters.use_tree_search_hypergraph,
        column_generation_strips: parameters.use_column_generation_strips,
        sequential_strips_onedimensional: parameters.use_sequential_strips_onedimensional,
        sequential_value_correction: parameters.use_sequential_value_correction,
        dichotomic_search: parameters.use_dichotomic_search,
        column_generation: parameters.use_column_generation,
    };
    let objective = instance.objective();
    let mean_items_in_bins = mean_items_in_bins(instance);
    let mean_copies = mean_item_type_copies(instance);
    let many_copies =
        mean_copies > parameters.many_item_type_copies_factor as f64 * mean_items_in_bins;
    let stacks_match = instance.number_of_non_empty_stacks() == instance.number_of_item_types();

    if instance.number_of_bins() <= 1 {
        // Disable the algorithms which are not available for this objective.
        selection.sequential_value_correction = false;
        selection.dichotomic_search = false;
        selection.column_generation = false;
        selection.sequential_strips_onedimensional = false;

        // Automatic selection.
        if !selection.tree_search
            && !selection.tree_search_maximal_spaces
            && !selection.column_generation_strips
            && !selection.tree_search_hypergraph_infinite_copies
            && !selection.tree_search_hypergraph
            && !selection.benders_decomposition
        {
            // Knapsack with "high" numbers of copies: the dynamic programming
            // algorithm which ignores the copies.
            let mut bin_area: Area = 0;
            if instance.number_of_bin_types() == 1 {
                let bin_type = instance.bin_type(0);
                bin_area = (bin_type.rect.w - bin_type.left_trim - bin_type.right_trim)
                    * (bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim);
            }
            if objective == Objective::Knapsack
                && instance.number_of_bins() == 1
                && many_copies
                && bin_area <= parameters.tree_search_hypergraph_infinite_copies_maximum_bin_area
                && tree_search_maximal_spaces_supported(instance)
            {
                selection.tree_search_hypergraph_infinite_copies = true;
            } else if matches!(
                objective,
                Objective::Knapsack
                    | Objective::Feasibility
                    | Objective::BinPacking
                    | Objective::BinPackingWithLeftovers
                    | Objective::OpenDimensionX
                    | Objective::OpenDimensionY
            ) && tree_search_maximal_spaces_supported(instance)
            {
                selection.tree_search_maximal_spaces = true;
            } else if matches!(
                objective,
                Objective::Knapsack | Objective::OpenDimensionX | Objective::OpenDimensionY
            ) && (instance.parameters().number_of_stages <= 2
                || instance.parameters().number_of_stages == 3
                    && instance.parameters().cut_type == crate::types::CutType::Homogenous)
                && instance.number_of_defects() == 0
                && stacks_match
                && instance.parameters().minimum_waste_length == 0
                && instance.parameters().maximum_number_1_cuts == -1
                && instance.parameters().maximum_number_2_cuts == -1
                // 'column_generation_strips''s pricing solver falls back to
                // the expensive recursive generation whenever rotation is
                // allowed for these exact (number_of_stages, cut_type)
                // combinations: don't default into it.
                && !(instance.parameters().number_of_stages == 3
                    && instance.parameters().cut_type == crate::types::CutType::Homogenous
                    && !instance.all_item_types_oriented())
                && !(instance.parameters().number_of_stages == 2
                    && instance.parameters().cut_type == crate::types::CutType::Roadef2018
                    && !instance.all_item_types_oriented())
            {
                selection.column_generation_strips = true;
            } else {
                selection.tree_search = true;
            }
            // The finite tree search hypergraph proves optimality/infeasibility
            // quickly when the instance is supported and small enough.
            if automatic_tree_search_hypergraph(instance, parameters) {
                selection.tree_search_hypergraph = true;
            }
        }
    } else if matches!(objective, Objective::Feasibility | Objective::Knapsack) {
        // Disable the algorithms which are not available for this objective.
        selection.dichotomic_search = false;
        selection.column_generation_strips = false;
        selection.sequential_strips_onedimensional = false;

        // Automatic selection (upstream duplicates this branch for the
        // `Feasibility` and `Knapsack` objectives; both select the same
        // algorithms).
        if !selection.tree_search
            && !selection.sequential_value_correction
            && !selection.column_generation
            && !selection.benders_decomposition
        {
            if many_copies {
                selection.sequential_value_correction = true;
                selection.column_generation = true;
            } else {
                selection.tree_search = true;
                selection.column_generation = true;
            }
        }
    } else if matches!(
        objective,
        Objective::BinPacking | Objective::BinPackingWithLeftovers
    ) {
        // Disable the algorithms which are not available for this objective.
        selection.column_generation_strips = false;
        // 'column_generation' doesn't build item-type rows for
        // 'BinPackingWithLeftovers'; for 'BinPacking' with several bin types
        // it falls back to its sequential feasibility scheme.
        if objective == Objective::BinPackingWithLeftovers && instance.number_of_bin_types() > 1 {
            selection.column_generation = false;
        }
        if instance.number_of_bin_types() > 1 {
            selection.sequential_strips_onedimensional = false;
        }
        selection.dichotomic_search = false;

        // Automatic selection.
        if !selection.tree_search
            && !selection.sequential_value_correction
            && !selection.sequential_strips_onedimensional
            && !selection.column_generation
            && !selection.benders_decomposition
        {
            if many_copies {
                selection.sequential_value_correction = true;
                if objective == Objective::BinPacking && stacks_match {
                    selection.column_generation = true;
                }
            } else {
                selection.tree_search = true;
                selection.sequential_value_correction = true;
                if objective == Objective::BinPacking && stacks_match {
                    selection.column_generation = true;
                }
            }
            // In 'Exact' mode, also run the column generation, whose bound is
            // needed to prove optimality.
            if parameters.optimization_mode == OptimizationMode::Exact
                && objective == Objective::BinPacking
                && stacks_match
            {
                selection.column_generation = true;
            }
        }
    } else if is_variable_sized_bin_packing(objective) {
        // Disable the algorithms which are not available for this objective.
        selection.column_generation_strips = false;
        selection.sequential_strips_onedimensional = false;
        if instance.number_of_bin_types() == 1 {
            if selection.dichotomic_search {
                selection.dichotomic_search = false;
                selection.tree_search = true;
            }
        } else {
            selection.tree_search = false;
        }

        // Automatic selection.
        if !selection.tree_search
            && !selection.sequential_value_correction
            && !selection.dichotomic_search
            && !selection.column_generation
            && !selection.benders_decomposition
        {
            if many_copies {
                selection.sequential_value_correction = true;
                selection.column_generation = true;
            } else if mean_items_in_bins > parameters.many_items_in_bins_threshold as f64 {
                selection.sequential_value_correction = true;
                if instance.number_of_bin_types() > 1 {
                    selection.dichotomic_search = true;
                } else {
                    selection.tree_search = true;
                }
            } else {
                selection.sequential_value_correction = true;
                selection.column_generation = true;
            }
        }
    } else if objective == Objective::BinPackingCuttingCost {
        // Only the tree search supports this objective.
        selection.tree_search = true;
        selection.tree_search_maximal_spaces = false;
        selection.column_generation_strips = false;
        selection.sequential_strips_onedimensional = false;
        selection.tree_search_hypergraph_infinite_copies = false;
        selection.tree_search_hypergraph = false;
        selection.sequential_value_correction = false;
        selection.dichotomic_search = false;
        selection.column_generation = false;
        selection.benders_decomposition = false;
    }

    selection
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Dispatch ///////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Report the output of an algorithm into the formatter.
fn report_output<'a>(formatter: &mut AlgorithmFormatter<'a, '_>, output: &Output<'a>, label: &str) {
    let best = output.solution_pool.best();
    let best_label = output.solution_pool.best_label();
    let comment = if best_label.is_empty() {
        label.to_string()
    } else {
        format!("{} {}", label, best_label)
    };
    formatter.update_solution(best, &comment);
    formatter.update_bounds(output);
}

/// Run the algorithms selected by [`select_algorithms`], in the upstream
/// registration order.
fn run_selected_algorithms<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    selection: &AlgorithmSelection,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    // Tree search.
    if selection.tree_search && !formatter.needs_to_end() {
        let _ = optimize_tree_search(instance, parameters, formatter);
    }
    // Tree search maximal spaces.
    if selection.tree_search_maximal_spaces && !formatter.needs_to_end() {
        let _ = optimize_tree_search_maximal_spaces(instance, parameters, formatter);
    }
    // Tree search hypergraph (infinite copies).
    if selection.tree_search_hypergraph_infinite_copies && !formatter.needs_to_end() {
        let _ = optimize_tree_search_hypergraph_infinite_copies(instance, parameters, formatter);
    }
    // Benders decomposition.
    if selection.benders_decomposition && !formatter.needs_to_end() {
        let _ = optimize_benders_decomposition(instance, parameters, formatter);
    }
    // Tree search hypergraph.
    if selection.tree_search_hypergraph && !formatter.needs_to_end() {
        let _ = optimize_tree_search_hypergraph(instance, parameters, formatter);
    }
    // Column generation over strips.
    if selection.column_generation_strips && !formatter.needs_to_end() {
        let _ = optimize_column_generation_strips(instance, parameters, formatter);
    }
    // Sequential strips / one-dimensional.
    if selection.sequential_strips_onedimensional && !formatter.needs_to_end() {
        let _ = optimize_sequential_strips_onedimensional(instance, parameters, formatter);
    }
    // Sequential value correction.
    if selection.sequential_value_correction && !formatter.needs_to_end() {
        let _ = optimize_sequential_value_correction(instance, parameters, formatter);
    }
    // Dichotomic search.
    if selection.dichotomic_search && !formatter.needs_to_end() {
        let _ = optimize_dichotomic_search(instance, parameters, formatter);
    }
    // Column generation.
    if selection.column_generation && !formatter.needs_to_end() {
        let _ = optimize_column_generation(instance, parameters, formatter);
    }

    // The ported algorithms are a subset of upstream's: make sure the
    // automatic selection still returns a solution when one can be found.
    // (The knapsack objective accepts the empty solution as feasible, so
    // `feasible()` alone is not enough to detect a useful solution.)
    if instance.number_of_items() > 0 && !formatter.needs_to_end() {
        let has_solution = {
            let best = formatter.output().solution_pool.best();
            if is_knapsack(instance.objective()) {
                best.number_of_items() > 0
            } else {
                best.full()
            }
        };
        if !has_solution {
            let _ = optimize_greedy_candidates(instance, parameters, formatter);
            if !formatter.output().solution_pool.best().feasible() && !formatter.needs_to_end() {
                let _ = optimize_tree_search(instance, parameters, formatter);
            }
        }
    }
    Ok(())
}

/// Historical Rust pipeline, kept so that the existing `use_*` flags and their
/// results are stable (see the module documentation).
fn run_historical_pipeline<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let objective = instance.objective();

    // Historical `optimize` used the sequential feasibility (through the
    // dichotomic-search entry point) as the only algorithm for the open
    // dimension objectives.
    if parameters.use_dichotomic_search
        && matches!(
            objective,
            Objective::OpenDimensionX | Objective::OpenDimensionY
        )
    {
        let _ = optimize_dichotomic_search(instance, parameters, formatter);
        return Ok(());
    }

    // Tree search.
    if parameters.use_tree_search && tree_search_supported(objective) && !formatter.needs_to_end() {
        let _ = optimize_tree_search(instance, parameters, formatter);
    }

    // Tree search maximal spaces.
    if (parameters.use_maximal_spaces || parameters.use_tree_search_maximal_spaces)
        && !formatter.needs_to_end()
    {
        let _ = optimize_tree_search_maximal_spaces(instance, parameters, formatter);
    }

    // Greedy and strip-packing heuristics.
    if parameters.use_greedy && !formatter.needs_to_end() {
        let _ = optimize_greedy_candidates(instance, parameters, formatter);
    }

    // Legacy block/strip integer programming candidates.
    if parameters.use_lp && !formatter.needs_to_end() {
        let _ = optimize_lp_candidates(instance, parameters, formatter);
    }

    // New upstream algorithms enabled by their own flags.
    if parameters.use_benders_decomposition && !formatter.needs_to_end() {
        let _ = optimize_benders_decomposition(instance, parameters, formatter);
    }
    if parameters.use_tree_search_hypergraph && !formatter.needs_to_end() {
        let _ = optimize_tree_search_hypergraph(instance, parameters, formatter);
    }
    let use_column_generation_strips = parameters.use_column_generation_strips
        || (parameters.use_lp && column_generation_strips_supported(instance));
    if use_column_generation_strips && !formatter.needs_to_end() {
        let _ = optimize_column_generation_strips(instance, parameters, formatter);
    }

    // Sequential strips / one-dimensional.
    let historical_sequential_strips = parameters.use_sequential_strips
        && matches!(instance.objective(), Objective::BinPacking)
        && instance.number_of_bin_types() == 1;
    let upstream_sequential_strips =
        parameters.use_sequential_strips_onedimensional && sequential_strips_supported(instance);
    if (historical_sequential_strips || upstream_sequential_strips) && !formatter.needs_to_end() {
        let _ = optimize_sequential_strips_onedimensional(instance, parameters, formatter);
    }

    // Finite tree search hypergraph.
    if (parameters.use_hypergraph || parameters.use_tree_search_hypergraph)
        && !formatter.needs_to_end()
    {
        let _ = optimize_tree_search_hypergraph(instance, parameters, formatter);
    }

    // Sequential value correction.
    let historical_sequential_value_correction =
        parameters.use_svc && objective == Objective::BinPacking;
    let upstream_sequential_value_correction = parameters.use_sequential_value_correction
        && sequential_value_correction_supported(objective);
    if (historical_sequential_value_correction || upstream_sequential_value_correction)
        && !formatter.needs_to_end()
    {
        let _ = optimize_sequential_value_correction(instance, parameters, formatter);
    }

    // Infinite-copies dynamic programming for the single-bin knapsack
    // (historical pipeline: always run it for that objective).
    if (parameters.use_dp
        || parameters.use_tree_search_hypergraph_infinite_copies
        || objective == Objective::Knapsack)
        && objective == Objective::Knapsack
        && instance.number_of_bin_types() == 1
        && !formatter.needs_to_end()
    {
        let _ = optimize_tree_search_hypergraph_infinite_copies_historical(
            instance, parameters, formatter,
        );
    }

    // Benders decomposition (upstream flags).
    if parameters.use_column_generation && !formatter.needs_to_end() {
        let _ = optimize_column_generation(instance, parameters, formatter);
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Algorithms //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// `true` iff the tree search supports the objective.
fn tree_search_supported(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::BinPackingCuttingCost
            | Objective::Knapsack
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::Feasibility
            | Objective::OpenDimensionX
            | Objective::OpenDimensionY
    )
}

/// `true` iff the column generation over strips supports the instance.
#[cfg(feature = "lp")]
fn column_generation_strips_supported(instance: &Instance) -> bool {
    matches!(
        instance.objective(),
        Objective::Knapsack | Objective::OpenDimensionX | Objective::OpenDimensionY
    ) && instance.number_of_bin_types() == 1
        && instance.number_of_bins() == 1
}

/// Without the `lp` feature, `column_generation_strips` is not compiled.
#[cfg(not(feature = "lp"))]
fn column_generation_strips_supported(_instance: &Instance) -> bool {
    false
}

/// Automatic-selection predicate of the finite tree search hypergraph:
/// supported instance and small enough hypergraph.
#[cfg(feature = "lp")]
fn automatic_tree_search_hypergraph(instance: &Instance, parameters: &OptimizeParameters) -> bool {
    tree_search_hypergraph_supported(instance)
        && tree_search_hypergraph_number_of_states(instance)
            <= parameters.tree_search_hypergraph_maximum_number_of_states
}

/// Without the `lp` feature, `tree_search_hypergraph` is not compiled.
#[cfg(not(feature = "lp"))]
fn automatic_tree_search_hypergraph(
    _instance: &Instance,
    _parameters: &OptimizeParameters,
) -> bool {
    false
}

/// `true` iff the sequential strips / one-dimensional algorithm supports the
/// instance.
fn sequential_strips_supported(instance: &Instance) -> bool {
    matches!(
        instance.objective(),
        Objective::BinPacking | Objective::BinPackingWithLeftovers
    ) && instance.number_of_bin_types() == 1
}

/// `true` iff the sequential value correction supports the objective.
fn sequential_value_correction_supported(objective: Objective) -> bool {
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

#[cfg(feature = "lp")]
/// Map the optimization mode to the one of `column_generation_strips`.
fn column_generation_optimization_mode(
    optimization_mode: OptimizationMode,
) -> ColumnGenerationOptimizationMode {
    match optimization_mode {
        OptimizationMode::Anytime => ColumnGenerationOptimizationMode::Anytime,
        OptimizationMode::NotAnytime => ColumnGenerationOptimizationMode::NotAnytimeDeterministic,
        OptimizationMode::NotAnytimeDeterministic => {
            ColumnGenerationOptimizationMode::NotAnytimeDeterministic
        }
        OptimizationMode::NotAnytimeSequential => {
            ColumnGenerationOptimizationMode::NotAnytimeSequential
        }
        OptimizationMode::Exact => ColumnGenerationOptimizationMode::Exact,
    }
}

/// Optimization mode of the subproblems of the decomposition algorithms
/// (upstream: `NotAnytimeSequential` unless the parent runs in that mode).
fn subproblem_optimization_mode(optimization_mode: OptimizationMode) -> OptimizationMode {
    if optimization_mode == OptimizationMode::NotAnytimeSequential {
        OptimizationMode::NotAnytimeSequential
    } else {
        OptimizationMode::NotAnytimeDeterministic
    }
}

/// Port of upstream `optimize_tree_search`.
fn optimize_tree_search<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let tree_search_parameters = TreeSearchParameters {
        beam_width: parameters.beam_width,
        time_limit: formatter.remaining_time(),
        guides: parameters.tree_search_guides.clone(),
        optimization_mode: parameters.optimization_mode,
        not_anytime_tree_search_queue_size: parameters.not_anytime_tree_search_queue_size,
        json_search_tree_path: parameters.json_search_tree_path.clone(),
    };
    let output = tree_search(instance, &tree_search_parameters)?;
    report_output(formatter, &output, "TS");
    Ok(())
}

/// Port of upstream `optimize_tree_search_maximal_spaces`.
fn optimize_tree_search_maximal_spaces<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let exact_parameters = TreeSearchMaximalSpacesParameters {
        time_limit: formatter.remaining_time().max(0.001),
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
        optimization_mode: parameters.optimization_mode,
        not_anytime_tree_search_queue_size: parameters
            .not_anytime_tree_search_maximal_spaces_queue_size,
    };
    let adapted_parameters = MaximalSpacesParameters {
        beam_width: parameters.beam_width,
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
        time_limit: formatter.remaining_time().max(0.001),
    };

    let exact_solution: Option<Solution<'a>> = match instance.objective() {
        Objective::BinPacking if instance.number_of_bin_types() == 1 => {
            tree_search_maximal_spaces_bin_packing(instance, &exact_parameters)
                .ok()
                .map(|output| output.solution_pool.best().clone())
                .filter(|solution| solution.feasible())
        }
        Objective::Knapsack | Objective::Feasibility if instance.number_of_bins() <= 1 => {
            tree_search_maximal_spaces_exact(instance, &exact_parameters)
                .ok()
                .map(|output| output.solution_pool.best().clone())
                .filter(|solution| solution.feasible())
        }
        Objective::OpenDimensionX | Objective::OpenDimensionY if instance.number_of_bins() <= 1 => {
            tree_search_maximal_spaces_open_dimension(instance, &exact_parameters)
                .ok()
                .map(|output| output.solution_pool.best().clone())
                .filter(|solution| solution.feasible())
        }
        _ => None,
    };
    let adapted_solution: Option<Solution<'a>> = optimize_maximal_spaces(
        instance,
        &MaximalSpacesParameters {
            time_limit: formatter.remaining_time().max(0.001),
            ..adapted_parameters
        },
    )
    .ok();

    let solution = match (exact_solution, adapted_solution) {
        (Some(exact), Some(adapted)) => Some(if adapted.worse_than(&exact) {
            exact
        } else {
            adapted
        }),
        (Some(exact), None) => Some(exact),
        (None, adapted) => adapted,
    };
    if let Some(solution) = solution {
        formatter.update_solution(&solution, "TSMS");
    }
    Ok(())
}

/// Port of upstream `optimize_tree_search_hypergraph_infinite_copies`.
fn optimize_tree_search_hypergraph_infinite_copies<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    if !matches!(instance.objective(), Objective::Knapsack) {
        return Ok(());
    }
    let maximum_array_size = if !matches!(
        parameters.optimization_mode,
        OptimizationMode::Anytime | OptimizationMode::Exact
    ) {
        parameters.not_anytime_tree_search_hypergraph_infinite_copies_maximum_array_size
    } else {
        -1
    };
    let output = tree_search_hypergraph_infinite_copies(
        instance,
        &HypergraphInfiniteCopiesParameters {
            maximum_array_size,
            time_limit: formatter.remaining_time(),
        },
    )?;
    report_output(formatter, &output, "TSHIC");
    Ok(())
}

/// Historical pipeline variant: the previous Rust `optimize` used a fixed
/// `2^18` array bound for the infinite-copies dynamic program.
fn optimize_tree_search_hypergraph_infinite_copies_historical<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let output = tree_search_hypergraph_infinite_copies(
        instance,
        &HypergraphInfiniteCopiesParameters {
            maximum_array_size: 1 << 18,
            time_limit: formatter.remaining_time(),
        },
    )?;
    report_output(formatter, &output, "dp");
    let _ = parameters;
    Ok(())
}

/// Port of upstream `optimize_benders_decomposition`.
fn optimize_benders_decomposition<'a>(
    instance: &'a Instance,
    _parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let output = benders_decomposition(
        instance,
        &BendersDecompositionParameters {
            time_limit: formatter.remaining_time(),
        },
    )?;
    report_output(formatter, &output, "BD");
    Ok(())
}

#[cfg(feature = "lp")]
/// Port of upstream `optimize_tree_search_hypergraph`.
fn optimize_tree_search_hypergraph<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let maximum_number_of_operations =
        if !matches!(
            parameters.optimization_mode,
            OptimizationMode::Anytime | OptimizationMode::Exact
        ) && parameters.not_anytime_tree_search_hypergraph_number_of_operations_per_item >= 0
        {
            parameters.not_anytime_tree_search_hypergraph_number_of_operations_per_item
                * instance.number_of_items()
        } else {
            -1
        };
    // Snapshot of the best known profit: the dispatcher is sequential, so the
    // upstream live callback cannot see solutions found concurrently.
    let best_known_profit = formatter.best_solution_profit();
    let output = tree_search_hypergraph(
        instance,
        &TreeSearchHypergraphParameters {
            maximum_number_of_states: parameters.tree_search_hypergraph_maximum_number_of_states,
            maximum_number_of_operations,
            use_lagrangian_relaxation: true,
            best_known_profit: Box::new(move || best_known_profit),
            time_limit: formatter.remaining_time(),
            verbosity_level: 0,
        },
    )?;
    report_output(formatter, &(output.output), "TSH");
    Ok(())
}

#[cfg(not(feature = "lp"))]
fn optimize_tree_search_hypergraph<'a>(
    _instance: &'a Instance,
    _parameters: &OptimizeParameters,
    _formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    Ok(())
}

#[cfg(feature = "lp")]
/// Port of upstream `optimize_column_generation_strips`.
fn optimize_column_generation_strips<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    if !column_generation_strips_supported(instance) {
        return Ok(());
    }
    let output = column_generation_strips_output(
        instance,
        &ColumnGenerationStripsParameters {
            time_limit: formatter.remaining_time(),
            optimization_mode: column_generation_optimization_mode(parameters.optimization_mode),
            verbosity_level: 0,
        },
    )?;
    let best = output.output.solution_pool.best();
    let label = output.output.solution_pool.best_label();
    let comment = if label.is_empty() {
        "CGS".to_string()
    } else {
        format!("CGS {}", label)
    };
    formatter.update_solution(best, &comment);
    match instance.objective() {
        Objective::Knapsack => {
            formatter.update_knapsack_bound(output.output.knapsack_bound);
        }
        Objective::OpenDimensionX => {
            formatter.update_open_dimension_x_bound(output.output.open_dimension_x_bound);
        }
        Objective::OpenDimensionY => {
            formatter.update_open_dimension_y_bound(output.output.open_dimension_y_bound);
        }
        _ => {}
    }
    Ok(())
}

#[cfg(not(feature = "lp"))]
fn optimize_column_generation_strips<'a>(
    _instance: &'a Instance,
    _parameters: &OptimizeParameters,
    _formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    Ok(())
}

#[cfg(feature = "lp")]
/// Port of upstream `optimize_sequential_strips_onedimensional`.
fn optimize_sequential_strips_onedimensional<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let output = sequential_strips_onedimensional(
        instance,
        &SequentialStripsParameters {
            time_limit: formatter.remaining_time(),
            optimization_mode: parameters.optimization_mode,
            verbosity_level: 0,
        },
    )?;
    let best = output.solution_pool.best();
    let label = output.solution_pool.best_label();
    let comment = if label.is_empty() {
        "SSO".to_string()
    } else {
        format!("SSO {}", label)
    };
    formatter.update_solution(best, &comment);
    Ok(())
}

#[cfg(not(feature = "lp"))]
fn optimize_sequential_strips_onedimensional<'a>(
    _instance: &'a Instance,
    _parameters: &OptimizeParameters,
    _formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    Ok(())
}

/// Port of upstream `optimize_sequential_value_correction`.
fn optimize_sequential_value_correction<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let anytime = matches!(
        parameters.optimization_mode,
        OptimizationMode::Anytime | OptimizationMode::Exact
    );
    let mut svc_parameters = SequentialValueCorrectionParameters {
        time_limit: formatter.remaining_time(),
        optimization_mode: subproblem_optimization_mode(parameters.optimization_mode),
        restrict_bin_types: parameters.sequential_value_correction_restrict_bin_types,
        scarce_item_types_profit_factor_exponent: parameters
            .sequential_value_correction_scarce_item_types_profit_factor_exponent,
        initial_profit_relative_space_factor: parameters
            .sequential_value_correction_initial_profit_relative_space_factor,
        minimum_fill_rate_spread: parameters.sequential_value_correction_minimum_fill_rate_spread,
        maximum_number_of_iterations_without_improvement: parameters
            .sequential_value_correction_maximum_number_of_iterations_without_improvement,
        subproblem_tree_search_queue_size: parameters
            .not_anytime_sequential_value_correction_subproblem_tree_search_queue_size,
        subproblem_tree_search_maximal_spaces_queue_size: parameters
            .not_anytime_sequential_value_correction_subproblem_tree_search_maximal_spaces_queue_size,
        ..Default::default()
    };
    if anytime {
        svc_parameters.maximum_number_of_iterations = -1;
        // Grow the effort of the built-in subproblem solver each time
        // correcting the profits cannot improve the solution anymore.
        svc_parameters.increase_subproblem_effort = Some(Rc::new(|| true));
    } else {
        svc_parameters.maximum_number_of_iterations =
            parameters.not_anytime_sequential_value_correction_number_of_iterations;
        svc_parameters.maximum_number_of_iterations_without_improvement = -1;
        svc_parameters.increase_subproblem_effort = None;
    }
    let output = sequential_value_correction_output(instance, &svc_parameters)?;
    let best = output.solution_pool.best();
    formatter.update_solution(best, &format!("SVC it {}", output.number_of_iterations));
    Ok(())
}

/// Port of upstream `optimize_dichotomic_search` (sequential-feasibility
/// adaptation of the ported module).
fn optimize_dichotomic_search<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    let output = dichotomic_search(
        instance,
        &DichotomicSearchParameters {
            time_limit: formatter.remaining_time(),
        },
    )?;
    report_output(formatter, &output, "DS");
    let _ = parameters;
    Ok(())
}

/// Gap fallback of upstream `optimize_column_generation`: the
/// `rectangleguillotine` model of the generic column generation is not ported,
/// so use the column generation over strips when it supports the instance (see
/// the module documentation).
fn optimize_column_generation<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    if column_generation_strips_supported(instance) {
        return optimize_column_generation_strips(instance, parameters, formatter);
    }
    Ok(())
}

/// Historical greedy and strip-packing heuristic candidates.
fn optimize_greedy_candidates<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    if let Ok(solution) = optimize_greedy(instance) {
        if solution.feasible() {
            formatter.update_solution(&solution, "greedy");
        }
    }
    if let Ok(Some(solution)) = pack_strips(instance) {
        if solution.feasible() && solution.full() {
            formatter.update_solution(&solution, "strips");
        }
    }
    let _ = parameters;
    Ok(())
}

/// Historical block/strip integer-programming candidates (not part of
/// upstream's `optimize`; kept because the existing pipeline used them).
#[cfg(feature = "lp")]
fn optimize_lp_candidates<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    if matches!(
        instance.objective(),
        Objective::BinPacking | Objective::VariableSizedBinPacking | Objective::Knapsack
    ) {
        let lp_parameters = LpBlocksParameters {
            maximum_number_of_blocks: parameters.maximum_number_of_blocks,
            time_limit: formatter.remaining_time().max(0.001),
        };
        if let Ok(solution) = optimize_lp_blocks(instance, &lp_parameters) {
            if solution.feasible() {
                formatter.update_solution(&solution, "lp-blocks");
            }
        }
    }
    if instance.objective() == Objective::BinPacking && instance.number_of_bin_types() == 1 {
        let lp_parameters = LpStripsParameters {
            time_limit: formatter.remaining_time().max(0.001),
        };
        if let Ok(solution) = optimize_lp_strips(instance, &lp_parameters) {
            if solution.feasible() {
                formatter.update_solution(&solution, "lp-strips");
            }
        }
    }
    Ok(())
}

/// Without the `lp` feature there is nothing to run for the historical
/// integer-programming candidates.
#[cfg(not(feature = "lp"))]
fn optimize_lp_candidates<'a>(
    _instance: &'a Instance,
    _parameters: &OptimizeParameters,
    _formatter: &mut AlgorithmFormatter<'a, '_>,
) -> Result<()> {
    Ok(())
}

/// Apply the historical post-processes to the best solution.
fn post_process_output<'a>(
    instance: &'a Instance,
    parameters: &OptimizeParameters,
    formatter: &mut AlgorithmFormatter<'a, '_>,
) {
    let _ = instance;
    if parameters.post_process && formatter.output().solution_pool.best().feasible() {
        if parameters.minimize_number_of_stages {
            let best = formatter.output().solution_pool.best().clone();
            let minimized = minimize_number_of_stages(&best);
            if !minimized.worse_than(&best) && !best.worse_than(&minimized) {
                formatter
                    .output_mut()
                    .solution_pool
                    .replace_best(minimized, "post-process");
            }
        }
        if parameters.group_identical_bins {
            let current = formatter.output().solution_pool.best().clone();
            let grouped = group_identical_bins(&current);
            if !grouped.worse_than(&current) && !current.worse_than(&grouped) {
                formatter
                    .output_mut()
                    .solution_pool
                    .replace_best(grouped, "post-process");
            }
        }
    }
    if parameters.sort_subplates {
        let current = formatter.output().solution_pool.best().clone();
        if let Ok(sorted) = sort_subplates(&current, &[]) {
            if !sorted.worse_than(&current) && !current.worse_than(&sorted) {
                formatter
                    .output_mut()
                    .solution_pool
                    .replace_best(sorted, "sort-subplates");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CutOrientation, InstanceBuilder};

    #[test]
    fn parameters_to_json_contains_the_flags() {
        let parameters = OptimizeParameters::default();
        let json = parameters.to_json();
        assert_eq!(json["OptimizationMode"].as_str().unwrap(), "Anytime");
        assert!(json["Algorithm"]["UseTreeSearch"].as_bool().unwrap());
        assert!(json["Messages"]["VerbosityLevel"].is_i64());
    }

    #[test]
    fn mean_helpers_match_upstream_definitions() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 4).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();
        assert_eq!(largest_bin_space(&instance), 100.0);
        assert_eq!(mean_item_space(&instance), 25.0);
        assert_eq!(mean_item_type_copies(&instance), 4.0);
        assert_eq!(mean_items_in_bins(&instance), 4.0);
    }

    #[test]
    fn trivial_bounds() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.set_bin_type_copies(0, 3).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 8).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();
        // 8 items of area 25 in bins of area 100: 2 bins.
        assert_eq!(area_bin_packing_bound(&instance), 2);

        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Knapsack);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 100).unwrap();
        builder.set_item_type_profit(0, 1.0).unwrap();
        let instance = builder.build().unwrap();
        assert_eq!(dantzig_knapsack_bound(&instance), 4.0);
    }

    #[test]
    fn variable_sized_bin_packing_linear_relaxation() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::VariableSizedBinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.set_bin_type_cost(0, 10.0).unwrap();
        builder.add_bin_type(20, 20).unwrap();
        builder.set_bin_type_cost(1, 15.0).unwrap();
        builder.add_item_type(15, 15, true).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();
        // 100 x + 400 y >= 225, minimize 10 x + 15 y: 15 * 225 / 400.
        let bound = variable_sized_bin_packing_lp_bound(&instance);
        assert!((bound - 8.4375).abs() < 1e-9, "bound {}", bound);
    }

    #[test]
    fn automatic_selection_picks_a_supported_algorithm() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 4).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();
        let parameters = OptimizeParameters::default();
        let selection = select_algorithms(&instance, &parameters);
        assert!(
            selection.tree_search
                || selection.tree_search_maximal_spaces
                || selection.sequential_value_correction
                || selection.column_generation
        );
    }

    #[test]
    fn historical_flags_are_detected() {
        assert!(has_historical_flags(&OptimizeParameters::default()));
        let parameters = OptimizeParameters {
            use_tree_search: false,
            use_maximal_spaces: false,
            use_greedy: false,
            use_dp: false,
            use_lp: false,
            use_sequential_strips: false,
            use_svc: false,
            use_hypergraph: false,
            use_dichotomic_search: false,
            ..OptimizeParameters::default()
        };
        assert!(!has_historical_flags(&parameters));
    }
}
