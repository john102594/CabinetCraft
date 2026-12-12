//! Dichotomic search for variable-sized bin packing.
//!
//! Port of the generic `packingsolver/src/algorithms/dichotomic_search.hpp`
//! (291 lines) together with its `rectangleguillotine` specialization from
//! `packingsolver/src/rectangleguillotine/optimize.cpp:620-665`
//! (`optimize_dichotomic_search`, which builds the `bpp_solve` callback from
//! `optimize` with `use_tree_search = true`).
//!
//! # Algorithm
//!
//! The algorithm estimates the waste of a solution and deduces how many bins
//! are needed to reach that waste. It then solves a Bin Packing subproblem
//! with the selected bins. If the subproblem packs every item in at most the
//! selected number of bins, the waste estimate is lowered; otherwise it is
//! raised. The estimate is binary-searched between a lower and an upper bound
//! (with a `1e-5` stop gap).
//!
//! Faithful port of the upstream loop:
//!
//! 1. `item_space`, `bin_min_space` (`copies_min` weighted) and `bin_space`
//!    (all `copies` weighted) are computed on the original instance.
//! 2. The threshold `w` is initialized to `initial_waste_percentage` when no
//!    bound is known, doubled from the lower bound when the upper bound is
//!    infinite, and bisected otherwise.
//! 3. A bounded knapsack instance is built: one 0-1 item per *optional* bin
//!    copy (`copies_min..copies`), with the bin cost as profit and the bin
//!    space as weight, and capacity
//!    `bin_space - max(bin_min_space, item_space * (1 + w))` (clamped to 0).
//!    It is solved with the ported primal-dual dynamic programming
//!    ([`crate::knapsack::solve_primal_dual_with_parameters`], maximum number
//!    of states from the parameters). The bins *not* selected by the knapsack
//!    are the ones assumed used: `bin_copies = copies_min + not selected`.
//! 4. When `bin_copies` is new, a Bin Packing subproblem is built with one sub
//!    bin type per (selected copies) group and per remaining group, in the
//!    order of increasing bin space (upstream `sorted_bin_types`), plus every
//!    item type of the original instance. The subproblem is solved by the
//!    injected solver and the selected number of bins is
//!    `sum(bin_copies)`.
//! 5. The subproblem solution is transferred to the original instance
//!    ([`SolutionBuilder`], port of upstream `Solution::append_bins`) and
//!    added to the output pool.
//! 6. If all items are packed in at most the selected number of bins, the
//!    threshold becomes the new upper bound; otherwise it becomes the new
//!    lower bound and the loop stops when the knapsack selected every optional
//!    bin (upstream: `kp_output.solution.number_of_items() ==
//!    instance.number_of_bins()`; mapped here to
//!    `knapsack::Solution::number_of_copies()`, the port's equivalent).
//!    Results are cached by `bin_copies` in a `BTreeMap` (upstream
//!    `std::map<std::vector<BinTypeId>, bool>`), so repeated threshold
//!    selections are not solved again.
//!
//! # Specialization
//!
//! * `VariableSizedBinPacking` / `VariableSizedBinPackingWithLeftovers` (and,
//!   although upstream never enables it there, `BinPacking` /
//!   `BinPackingWithLeftovers`): the generic algorithm above, with the
//!   Bin Packing subproblems solved by the tree search, the upstream
//!   `bpp_solve` of `rectangleguillotine/optimize.cpp` (`optimize` with
//!   `use_tree_search = true`, non-anytime mode and
//!   `not_anytime_tree_search_queue_size = queue_size`). The default queue
//!   size is the upstream default `128`; a subproblem for which the tree
//!   search finds no feasible solution is treated as infeasible (upstream's
//!   `bpp_output.solution_pool.best()` is the empty solution in that case).
//! * `OpenDimensionX` / `OpenDimensionY`: the generic algorithm does not apply
//!   (upstream never runs the dichotomic search on these objectives); the
//!   module keeps the historical Rust adaptation of this entry point and
//!   delegates to [`crate::sequential_feasibility::sequential_feasibility`].
//! * Every other objective is rejected with [`Error::Unsupported`].
//!
//! # Equivalences and gaps
//!
//! * **Knapsack solver.** Upstream uses
//!   `knapsacksolver::dynamic_programming_primal_dual` with `int64_t` profits
//!   (after the `f64 -> int64_t` scaling of
//!   `InstanceFromFloatProfitsBuilder`). The port uses the already ported
//!   [`crate::knapsack`] module, whose profits are `f64`; same algorithm,
//!   same parameters (`pairing = false`, `partial_solution_size = 64`,
//!   `maximum_number_of_states` forwarded), no scaling.
//! * **Subproblem pipeline.** Upstream solves each Bin Packing subproblem with
//!   a full `optimize` call (reduction, bound computations, tree search).
//!   Here the subproblem is solved by the tree search alone, which is the
//!   algorithm selected by those `optimize` calls; the surrounding pipeline
//!   is not reproduced.
//! * **Outer queue-size loop.** Upstream `optimize_dichotomic_search` wraps
//!   this module in a loop that grows the subproblem tree search queue
//!   (`1, 2, 4, ...`) and re-runs the search with the best lower/upper bounds.
//!   That loop lives in `optimize.cpp` and is not part of this module; the
//!   Rust caller in [`crate::optimize`] performs a single call, so the outer
//!   growth loop remains a gap of the port (the queue size is fixed to the
//!   upstream default `128`).
//! * **`DichotomicSearchParameters` compatibility.** The historical Rust
//!   parameter struct only exposes `time_limit` and is kept as is (the
//!   optimization driver builds it with a struct literal). The upstream
//!   parameters (`initial_waste_percentage`,
//!   `initial_waste_percentage_upper_bound`, `knapsack_maximum_number_of_states`)
//!   are exposed by [`DichotomicSearchGenericParameters`], used by the generic
//!   driver [`dichotomic_search_with_solver`].
//! * **Solver injection.** Upstream takes a `DichotomicSearchFunction`
//!   callback returning a `SolutionPool`. The port expresses it as the
//!   [`DichotomicSearchSolver`] trait (same pattern as
//!   `SequentialValueCorrectionSolver`), with a blanket implementation for
//!   `Fn(&Instance) -> Result<Output>` closures.
//! * **Solution transfer.** Upstream `Solution::append_bins` remaps bin and
//!   item type ids. Since the subproblem adds its item types in the original
//!   order, the item mapping is the identity here; the bin type mapping is
//!   applied through [`SolutionBuilder`] (same reconstruction as the port of
//!   `sequential_feasibility`). Fixed items are not copied to the subproblem,
//!   exactly like upstream `add_bin_type_from_original_instance`.
//! * **Arithmetic.** The capacity cast
//!   `(Weight)(item_space * (1 + w))` is reproduced with Rust saturating casts
//!   and `saturating_sub`, so a huge threshold cannot overflow (the upstream
//!   C++ cast would be undefined behavior).
//! * **Diagnostics.** [`DichotomicSearchOutput`] exposes the upstream
//!   `waste_percentage_lower_bound` / `waste_percentage` /
//!   `waste_percentage_upper_bound` fields; it additionally exposes
//!   `number_of_iterations` and `evaluated_waste_percentages`, which are
//!   Rust-only diagnostics (not part of upstream's output).
//! * [`mean_item_space`] and [`mean_item_type_copies`] are part of the
//!   upstream header and are provided here for parity; `optimize.rs` keeps its
//!   own private copies (this file cannot modify it).

use std::collections::BTreeMap;
use std::time::Instant;

use crate::builder::InstanceBuilder;
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::knapsack::{self, Item as KnapsackItem, PrimalDualParameters};
use crate::output::Output;
use crate::sequential_feasibility::{sequential_feasibility, SequentialFeasibilityParameters};
use crate::solution::{Solution, SolutionBuilder};
use crate::tree_search::{tree_search, TreeSearchParameters};
use crate::types::{Area, BinPos, BinTypeId, Counter, CutOrientation, Objective, OptimizationMode};

/// Stop gap of the binary search (upstream `0.00001`).
const WASTE_PERCENTAGE_GAP: f64 = 0.00001;

/// Queue size used by the default solver for the tree search of the Bin
/// Packing subproblems (upstream
/// `not_anytime_dichotomic_search_subproblem_tree_search_queue_size = 128`).
const BPP_TREE_SEARCH_QUEUE_SIZE: i64 = 128;

/// Parameters of the historical Rust entry point [`dichotomic_search`].
///
/// Kept as the single-field struct it always was: the optimization driver
/// builds it with a struct literal. The upstream parameters are exposed by
/// [`DichotomicSearchGenericParameters`].
#[derive(Clone, Debug)]
pub struct DichotomicSearchParameters {
    pub time_limit: f64,
}

impl Default for DichotomicSearchParameters {
    fn default() -> Self {
        DichotomicSearchParameters { time_limit: 10.0 }
    }
}

/// Parameters of the generic dichotomic search
/// (port of upstream `DichotomicSearchParameters`).
#[derive(Clone, Debug)]
pub struct DichotomicSearchGenericParameters {
    /// Time limit in seconds.
    pub time_limit: f64,
    /// Initial waste percentage, used when no bound is known yet.
    pub initial_waste_percentage: f64,
    /// Initial upper bound on the waste percentage (`infinity` when unknown).
    pub initial_waste_percentage_upper_bound: f64,
    /// Maximum number of states of the knapsack dynamic programming (`-1`:
    /// unlimited).
    pub knapsack_maximum_number_of_states: i64,
}

impl Default for DichotomicSearchGenericParameters {
    fn default() -> Self {
        DichotomicSearchGenericParameters {
            time_limit: 10.0,
            initial_waste_percentage: 0.1,
            initial_waste_percentage_upper_bound: f64::INFINITY,
            knapsack_maximum_number_of_states: 1 << 20,
        }
    }
}

/// Output of the generic dichotomic search.
///
/// Upstream `DichotomicSearchOutput` extends the algorithm `Output`; here the
/// base output is embedded in [`Self::output`] and the waste percentage bounds
/// (the fields the algorithm itself maintains) are exposed next to it.
pub struct DichotomicSearchOutput<'a> {
    /// Base output (solution pool, time and bounds).
    pub output: Output<'a>,
    /// Lower bound on the waste percentage.
    pub waste_percentage_lower_bound: f64,
    /// Last evaluated waste percentage (`0` when the loop did not run).
    pub waste_percentage: f64,
    /// Upper bound on the waste percentage.
    pub waste_percentage_upper_bound: f64,
    /// Number of evaluated waste percentages (Rust-only diagnostic).
    pub number_of_iterations: Counter,
    /// Evaluated waste percentages, in order (Rust-only diagnostic).
    pub evaluated_waste_percentages: Vec<f64>,
}

impl<'a> DichotomicSearchOutput<'a> {
    /// Best solution found.
    pub fn best(&self) -> &Solution<'a> {
        self.output.solution_pool.best()
    }

    /// Consume the output and return the base [`Output`].
    pub fn into_output(self) -> Output<'a> {
        self.output
    }
}

/// Solver of the Bin Packing subproblems of the dichotomic search.
///
/// Port of upstream `DichotomicSearchFunction`: it receives the Bin Packing
/// sub-instance built by the algorithm and returns the algorithm output (whose
/// best solution is used).
pub trait DichotomicSearchSolver {
    /// Solve the Bin Packing subproblem `instance`.
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>>;
}

impl<F> DichotomicSearchSolver for F
where
    F: for<'s> Fn(&'s Instance) -> Result<Output<'s>>,
{
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>> {
        self(instance)
    }
}

/// `true` iff the generic algorithm supports `objective`.
fn supported_objective(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
    )
}

/// Mean space of one item (upstream `mean_item_space`).
pub fn mean_item_space(instance: &Instance) -> f64 {
    if instance.number_of_items() <= 0 {
        return 0.0;
    }
    let mut space: f64 = 0.0;
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        space += item_type.copies as f64 * item_type.space() as f64;
    }
    space / instance.number_of_items() as f64
}

/// Mean number of copies per item type (upstream `mean_item_type_copies`).
pub fn mean_item_type_copies(instance: &Instance) -> f64 {
    if instance.number_of_item_types() <= 0 {
        return 0.0;
    }
    let mut number_of_copies = 0;
    for item_type_id in 0..instance.number_of_item_types() {
        number_of_copies += instance.item_type(item_type_id).copies;
    }
    number_of_copies as f64 / instance.number_of_item_types() as f64
}

/// Run the dichotomic search.
///
/// Dispatch of the port:
/// * `OpenDimensionX` / `OpenDimensionY`: historical Rust adaptation, the
///   sequential feasibility (upstream does not use the dichotomic search on
///   these objectives).
/// * bin packing objectives (see [`supported_objective`]): generic dichotomic
///   search with the tree search as Bin Packing subproblem solver.
/// * otherwise: [`Error::Unsupported`].
pub fn dichotomic_search<'a>(
    instance: &'a Instance,
    parameters: &DichotomicSearchParameters,
) -> Result<Output<'a>> {
    match instance.objective() {
        Objective::OpenDimensionX | Objective::OpenDimensionY => sequential_feasibility(
            instance,
            &SequentialFeasibilityParameters {
                time_limit: parameters.time_limit,
            },
        ),
        objective if supported_objective(objective) => {
            let generic_parameters = DichotomicSearchGenericParameters {
                time_limit: parameters.time_limit,
                ..DichotomicSearchGenericParameters::default()
            };
            let solver = BuiltinBppSolver::new(parameters.time_limit);
            dichotomic_search_with_solver(instance, &solver, &generic_parameters)
                .map(DichotomicSearchOutput::into_output)
        }
        objective => Err(Error::unsupported(format!(
            "dichotomic search does not support objective \"{}\"",
            objective
        ))),
    }
}

/// Generic dichotomic search (port of upstream `dichotomic_search`).
///
/// `solver` solves the Bin Packing subproblems built by the algorithm.
pub fn dichotomic_search_with_solver<'a, S>(
    instance: &'a Instance,
    solver: &S,
    parameters: &DichotomicSearchGenericParameters,
) -> Result<DichotomicSearchOutput<'a>>
where
    S: DichotomicSearchSolver + ?Sized,
{
    let start = Instant::now();
    let mut output = Output::new(instance);
    let mut waste_percentage_lower_bound = 0.0;
    let mut waste_percentage = 0.0;
    let mut waste_percentage_upper_bound = parameters.initial_waste_percentage_upper_bound;
    let mut number_of_iterations: Counter = 0;
    let mut evaluated_waste_percentages: Vec<f64> = Vec::new();

    if !supported_objective(instance.objective()) {
        return Err(Error::unsupported(format!(
            "dichotomic search does not support objective \"{}\"",
            instance.objective()
        )));
    }
    if instance.number_of_bin_types() == 0 {
        return Err(Error::unsupported(
            "dichotomic search requires at least one bin type",
        ));
    }

    // Upstream: nothing to search without item types.
    if instance.number_of_item_types() > 0 {
        // Compute item_space, bin_min_space and bin_space (upstream lines
        // 105-126).
        let mut item_space: Area = 0;
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            item_space += item_type.copies * item_type.space();
        }
        let mut bin_min_space: Area = 0;
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            bin_min_space += bin_type.copies_min * bin_type.space();
        }
        let mut bin_space: Area = 0;
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            bin_space += bin_type.copies * bin_type.space();
        }

        // Bin types sorted by increasing space (upstream `sorted_bin_types`).
        // Upstream `std::sort` does not define the order of equal spaces; the
        // stable Rust sort keeps the original order for ties.
        let mut sorted_bin_types: Vec<BinTypeId> = (0..instance.number_of_bin_types()).collect();
        sorted_bin_types.sort_by_key(|&bin_type_id| instance.bin_type(bin_type_id).space());

        // Upstream `memory`: bin copies selection -> subproblem result.
        let mut memory: BTreeMap<Vec<BinPos>, bool> = BTreeMap::new();

        while waste_percentage_upper_bound - waste_percentage_lower_bound > WASTE_PERCENTAGE_GAP {
            // New waste percentage estimate (upstream lines 142-153).
            waste_percentage = if waste_percentage_upper_bound == f64::INFINITY {
                if waste_percentage_lower_bound == 0.0 {
                    parameters.initial_waste_percentage
                } else {
                    waste_percentage_lower_bound * 2.0
                }
            } else {
                (waste_percentage_lower_bound + waste_percentage_upper_bound) / 2.0
            };
            evaluated_waste_percentages.push(waste_percentage);
            number_of_iterations += 1;

            if start.elapsed().as_secs_f64() > parameters.time_limit {
                break;
            }

            // Build and solve the knapsack instance selecting the bins left
            // unused (upstream lines 158-199). The needed space cast is
            // saturating here (upstream relies on a C++ cast of a value that
            // cannot overflow during a normal run).
            let needed_item_space = (item_space as f64 * (1.0 + waste_percentage)) as i64;
            let kp_capacity = bin_space
                .saturating_sub(bin_min_space.max(needed_item_space))
                .max(0);
            let mut kp_items: Vec<KnapsackItem> = Vec::new();
            let mut kp2ps: Vec<BinTypeId> = Vec::new();
            for bin_type_id in 0..instance.number_of_bin_types() {
                let bin_type = instance.bin_type(bin_type_id);
                if bin_type.space() > kp_capacity {
                    continue;
                }
                for _ in bin_type.copies_min..bin_type.copies {
                    kp_items.push(KnapsackItem::new(bin_type.space(), bin_type.cost, 1));
                    kp2ps.push(bin_type_id);
                }
            }
            let kp_instance = knapsack::Instance::new(kp_capacity, kp_items);
            let kp_parameters = PrimalDualParameters {
                maximum_number_of_states: parameters.knapsack_maximum_number_of_states,
                ..Default::default()
            };
            let kp_solution =
                knapsack::solve_primal_dual_with_parameters(&kp_instance, &kp_parameters)
                    .map_err(Error::invalid)?;

            // Bins used: mandatory ones plus the optional ones the knapsack
            // did not leave unused (upstream lines 201-227).
            let mut bin_copies: Vec<BinPos> = (0..instance.number_of_bin_types())
                .map(|bin_type_id| instance.bin_type(bin_type_id).copies_min)
                .collect();
            for (kp_item_id, &bin_type_id) in kp2ps.iter().enumerate() {
                if !kp_solution.contains(kp_item_id as i64) {
                    bin_copies[bin_type_id as usize] += 1;
                }
            }
            let number_of_bins: BinPos = bin_copies.iter().sum();

            // Solve the subproblem only for a new bins selection (upstream
            // `memory`, lines 228-275).
            let success = if let Some(&success) = memory.get(&bin_copies) {
                success
            } else {
                let (bpp_instance, bin_types_bpp2ps) =
                    build_bpp_instance(instance, &bin_copies, &sorted_bin_types)?;
                let bpp_output = solver.solve(&bpp_instance)?;
                let bpp_solution = bpp_output.solution_pool.best();
                let success = bpp_solution.number_of_items() == instance.number_of_items()
                    && bpp_solution.number_of_bins() <= number_of_bins;
                let solution = transfer_bpp_solution(instance, bpp_solution, &bin_types_bpp2ps)?;
                let label = format!("waste percentage {}", waste_percentage);
                output.solution_pool.add(solution, &label);
                memory.insert(bin_copies.clone(), success);
                success
            };

            // Update the waste percentage bounds (upstream lines 277-284).
            if success {
                waste_percentage_upper_bound = waste_percentage;
            } else {
                waste_percentage_lower_bound = waste_percentage;
                // Every optional bin is used: raising the estimate further
                // cannot change the selection anymore.
                if kp_solution.number_of_copies() == instance.number_of_bins() {
                    break;
                }
            }
        }
    }

    output.time = start.elapsed().as_secs_f64();
    Ok(DichotomicSearchOutput {
        output,
        waste_percentage_lower_bound,
        waste_percentage,
        waste_percentage_upper_bound,
        number_of_iterations,
        evaluated_waste_percentages,
    })
}

/// Build the Bin Packing subproblem of the dichotomic search (upstream lines
/// 201-253) and the mapping from its bin types to the original bin types.
fn build_bpp_instance(
    instance: &Instance,
    bin_copies: &[BinPos],
    sorted_bin_types: &[BinTypeId],
) -> Result<(Instance, Vec<BinTypeId>)> {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.set_parameters(instance.parameters().clone());

    let mut original_to_sub_bin_type: Vec<BinTypeId> =
        vec![-1; instance.number_of_bin_types() as usize];
    let mut bin_types_bpp2ps: Vec<BinTypeId> = Vec::new();

    // First the bins assumed used, then the remaining ones (upstream adds the
    // two groups in this order).
    for &bin_type_id in sorted_bin_types {
        let copies = bin_copies[bin_type_id as usize];
        if copies <= 0 {
            continue;
        }
        let sub_bin_type_id = builder.add_bin_type_from(instance.bin_type(bin_type_id))?;
        builder.set_bin_type_copies(sub_bin_type_id, copies)?;
        builder.set_bin_type_copies_min(sub_bin_type_id, 0)?;
        original_to_sub_bin_type[bin_type_id as usize] = sub_bin_type_id;
        bin_types_bpp2ps.push(bin_type_id);
    }
    for &bin_type_id in sorted_bin_types {
        let copies = instance.bin_type(bin_type_id).copies - bin_copies[bin_type_id as usize];
        if copies <= 0 {
            continue;
        }
        let sub_bin_type_id = builder.add_bin_type_from(instance.bin_type(bin_type_id))?;
        builder.set_bin_type_copies(sub_bin_type_id, copies)?;
        builder.set_bin_type_copies_min(sub_bin_type_id, 0)?;
        original_to_sub_bin_type[bin_type_id as usize] = sub_bin_type_id;
        bin_types_bpp2ps.push(bin_type_id);
    }

    // All the item types, added in the original order so that the item type
    // mapping is the identity (upstream `item_types_bpp2ps`).
    for item_type_id in 0..instance.number_of_item_types() {
        let sub_item_type_id =
            builder.add_item_type_from(instance, item_type_id, &original_to_sub_bin_type)?;
        builder.set_item_type_copies(sub_item_type_id, instance.item_type(item_type_id).copies)?;
    }

    let bpp_instance = builder.build()?;
    Ok((bpp_instance, bin_types_bpp2ps))
}

/// Transfer a Bin Packing subproblem solution to the original instance.
///
/// Port of upstream `Solution::append_bins(bpp_solution, bin_types_bpp2ps,
/// item_types_bpp2ps)` (the item type mapping is the identity here). The nodes
/// are reconstructed from their depth and cut position with
/// [`SolutionBuilder`], like the port of `sequential_feasibility`, and the
/// item type ids are kept as is.
fn transfer_bpp_solution<'a>(
    instance: &'a Instance,
    bpp_solution: &Solution<'_>,
    bin_types_bpp2ps: &[BinTypeId],
) -> Result<Solution<'a>> {
    let mut builder = SolutionBuilder::new(instance);
    for bin_pos in 0..bpp_solution.number_of_different_bins() {
        let bin = bpp_solution.bin(bin_pos);
        let original_bin_type_id =
            *bin_types_bpp2ps
                .get(bin.bin_type_id as usize)
                .ok_or_else(|| {
                    Error::invalid(format!(
                        "missing bin type mapping for bin type {}.",
                        bin.bin_type_id
                    ))
                })?;
        builder.add_bin(original_bin_type_id, bin.copies, bin.first_cut_orientation)?;
        for node in &bin.nodes {
            if node.d <= 0 {
                continue;
            }
            let along_x = (bin.first_cut_orientation == CutOrientation::Vertical
                && node.d % 2 == 1)
                || (bin.first_cut_orientation == CutOrientation::Horizontal && node.d % 2 == 0);
            let cut_position = if along_x { node.r } else { node.t };
            builder.add_node(node.d, cut_position)?;
            if node.item_type_id >= 0 {
                builder.set_last_node_item(node.item_type_id)?;
            }
        }
    }
    builder.build()
}

/// Default Bin Packing subproblem solver: the tree search (upstream
/// `bpp_solve` of `rectangleguillotine/optimize.cpp`, i.e. `optimize` with
/// `use_tree_search = true` and the subproblem queue size).
struct BuiltinBppSolver {
    time_limit: f64,
    start: Instant,
}

impl BuiltinBppSolver {
    fn new(time_limit: f64) -> Self {
        BuiltinBppSolver {
            time_limit,
            start: Instant::now(),
        }
    }
}

impl DichotomicSearchSolver for BuiltinBppSolver {
    fn solve<'s>(&self, instance: &'s Instance) -> Result<Output<'s>> {
        let remaining_time = (self.time_limit - self.start.elapsed().as_secs_f64()).max(0.0);
        if remaining_time <= 0.0 {
            return Ok(Output::new(instance));
        }
        let parameters = TreeSearchParameters {
            time_limit: remaining_time,
            optimization_mode: OptimizationMode::NotAnytimeDeterministic,
            not_anytime_tree_search_queue_size: BPP_TREE_SEARCH_QUEUE_SIZE,
            ..Default::default()
        };
        // The tree search returns an error when it found no feasible solution
        // before its time limit; upstream `bpp_solve` then returns an empty
        // solution pool, which the caller reads as "subproblem infeasible".
        match tree_search(instance, &parameters) {
            Ok(output) => Ok(output),
            Err(_) => Ok(Output::new(instance)),
        }
    }
}
