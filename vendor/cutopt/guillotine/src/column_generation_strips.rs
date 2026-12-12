//! Column generation over strips.
//!
//! Faithful port of `packingsolver/src/rectangleguillotine/column_generation_strips.cpp`
//! and `include/packingsolver/rectangleguillotine/column_generation_strips.hpp`
//! (upstream commit `5a7de6c5`).
//!
//! Algorithm for k-staged guillotine single knapsack and open dimension
//! problems (one bin type, one bin).
//!
//! The linear programming formulation of the knapsack rectangleguillotine
//! problem based on Dantzig-Wolfe decomposition:
//!
//! ```text
//! max  sum_k (sum_j p_j x_j^k) y^k
//!
//! sum_k (max_j w_j x_j^k) y^k <= W                            (dual: u)
//! 0 <= sum_k x_j^k y^k <= q_j      for all item types j        (dual: v_j)
//! ```
//!
//! The pricing problem is solved for each possible width with a
//! (k-1)-staged guillotine single knapsack subproblem. When k-staged is
//! 2-staged exact, 2-staged non-exact or 3-staged homogenous, solving the
//! pricing problem reduces to solving one-dimensional single knapsack
//! problems. Otherwise it is solved recursively.
//!
//! # Port notes / deliberate adaptations
//!
//! * The master solver is HiGHS through [`crate::lp`] instead of CLP/CPLEX.
//! * The upstream one-dimensional `optimize` sub-solver is replaced by the
//!   exact dynamic-programming [`crate::knapsack::solve`], which matches the
//!   upstream `NotAnytimeSequential` behavior used by the reference tests.
//! * Upstream owns an `AlgorithmFormatter` shared with the pricing solver and
//!   with the LDS callbacks; that object also carries the "end" boolean that
//!   stops the search (including the nested pricing sub-searches) as soon as
//!   the current best solution is proven optimal. The Rust framework has no
//!   such shared formatter, so the port records the LDS solution/bound
//!   callbacks and replays them (merging the columns into real solutions)
//!   once the search is over, and enables the LDS bound pruning of the
//!   top-level search so that the outer tree search doesn't run to
//!   exhaustion. The nested pricing sub-searches don't prune: their pricing
//!   is heuristic, so a node's relaxation value can still grow again in a
//!   descendant and pruning on it may discard the subtree holding the
//!   optimal column (see `column_generation_strips_vertical`).
//! * `ColumnGenerationStripsParameters::linear_programming_solver_name` is not
//!   exposed: HiGHS is the only master solver.
//! * `column_generation_strips` (the compatibility entry point used by
//!   `benders_decomposition`) returns the best [`Solution`]; the faithful
//!   [`ColumnGenerationStripsOutput`] is returned by
//!   [`column_generation_strips_output`].
//! * Objectives other than `Knapsack`, `OpenDimensionX` and `OpenDimensionY`
//!   are out of scope of the upstream algorithm (its `get_model` does not set
//!   an objective sense for them). For compatibility with the existing
//!   callers, those objectives are delegated to the maximal-spaces search.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::builder::InstanceBuilder;
use crate::column_generation::{
    limited_discrepancy_search, Activation, Column, ColumnRef, LimitedDiscrepancySearchParameters,
    Model, ObjectiveDirection, PricingInput, PricingOutput, PricingSolver, Row, Value,
    VariableType,
};
use crate::error::{Error, Result};
use crate::instance::{BinType, Instance};
use crate::instance_flipper::InstanceFlipper;
use crate::knapsack;
use crate::output::Output;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    strictly_greater, BinPos, BinTypeId, CutOrientation, CutType, Depth, ItemPos, ItemTypeId,
    Length, NodeId, Objective, Profit,
};

/// Signature used in error messages, as upstream `FUNC_SIGNATURE`.
const FUNC_SIGNATURE: &str = "column_generation_strips";

/// Maximum nesting depth of the recursive lower-stage pricing sub-problems.
///
/// Upstream shares an `AlgorithmFormatter` "end" boolean down the recursion
/// (see the module documentation), which lets every nested search stop as soon
/// as the enclosing search is proven optimal. The Rust port has no such shared
/// flag, so for instances with many stages — in particular unlimited stages,
/// whose stage count is resolved to `bin.w + bin.h` — the recursion would
/// otherwise have no built-in cut-off and each level would solve its
/// sub-problem to exhaustion, eventually overflowing the stack.
const MAX_RECURSION_DEPTH: i32 = 8;

thread_local! {
    /// Current nesting depth of [`column_generation_strips_output`].
    static RECURSION_DEPTH: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// RAII depth counter of the nested pricing sub-problems.
struct RecursionDepthGuard;

impl RecursionDepthGuard {
    fn enter() -> Result<Self> {
        RECURSION_DEPTH.with(|depth| {
            let current = depth.get();
            if current >= MAX_RECURSION_DEPTH {
                return Err(Error::invalid(format!(
                    "{}: recursion depth limit ({}) reached; the nested pricing sub-problems of \
                     this instance have too many stages for this port.",
                    FUNC_SIGNATURE, MAX_RECURSION_DEPTH,
                )));
            }
            depth.set(current + 1);
            Ok(RecursionDepthGuard)
        })
    }
}

impl Drop for RecursionDepthGuard {
    fn drop(&mut self) {
        RECURSION_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

/// Optimization mode, as upstream `packingsolver::OptimizationMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptimizationMode {
    /// Anytime: no automatic stop.
    #[default]
    Anytime,
    /// Not anytime, sequential: the sub-problems are solved to completion,
    /// and the limited discrepancy search uses an automatic stop.
    NotAnytimeSequential,
    /// Not anytime, deterministic: like [`OptimizationMode::NotAnytimeSequential`]
    /// but with a deterministic report order.
    NotAnytimeDeterministic,
    /// Exact.
    Exact,
}

/// Parameters of the column generation over strips.
#[derive(Clone, Debug)]
pub struct ColumnGenerationStripsParameters {
    /// Time limit in seconds (`f64::INFINITY` means no limit).
    pub time_limit: f64,
    /// Optimization mode.
    pub optimization_mode: OptimizationMode,
    /// Verbosity level.
    pub verbosity_level: i64,
}

impl Default for ColumnGenerationStripsParameters {
    fn default() -> Self {
        ColumnGenerationStripsParameters {
            time_limit: f64::INFINITY,
            optimization_mode: OptimizationMode::Anytime,
            verbosity_level: 0,
        }
    }
}

/// Output of the column generation over strips, as upstream
/// `ColumnGenerationStripsOutput`.
pub struct ColumnGenerationStripsOutput<'a> {
    /// Shared output (solution pool and bounds).
    pub output: Output<'a>,
    /// Orientation of the first stage of the best solution.
    pub best_solution_first_stage_orientation: CutOrientation,
    /// Number of nodes explored when the best solution was found.
    pub best_solution_number_of_nodes: NodeId,
}

/// Solve a single-bin k-staged guillotine knapsack / open-dimension instance
/// with column generation over strips.
///
/// Compatibility entry point: returns the best solution found (see
/// [`column_generation_strips_output`] for the full output).
pub fn column_generation_strips<'a>(
    instance: &'a Instance,
    parameters: &ColumnGenerationStripsParameters,
) -> Result<Solution<'a>> {
    let output = column_generation_strips_output(instance, parameters)?;
    Ok(output.output.solution_pool.best().clone())
}

/// Solve a single-bin k-staged guillotine knapsack / open-dimension instance
/// with column generation over strips, and return the full output.
pub fn column_generation_strips_output<'a>(
    instance: &'a Instance,
    parameters: &ColumnGenerationStripsParameters,
) -> Result<ColumnGenerationStripsOutput<'a>> {
    let _recursion_depth_guard = RecursionDepthGuard::enter()?;
    let timer = Timer::new(parameters.time_limit);
    if !matches!(
        instance.objective(),
        Objective::Knapsack | Objective::OpenDimensionX | Objective::OpenDimensionY
    ) {
        return fallback(instance, parameters);
    }
    if instance.number_of_bin_types() != 1 {
        // Upstream is a single-bin algorithm: `get_model` only reads
        // `instance.bin_type(0)`.
        return fallback(instance, parameters);
    }
    if instance.number_of_bins() != 1 {
        return fallback(instance, parameters);
    }
    let mut output = match instance.parameters().first_stage_orientation {
        CutOrientation::Vertical => {
            column_generation_strips_vertical(instance, parameters, &timer)?
        }
        CutOrientation::Horizontal => {
            column_generation_strips_horizontal(instance, parameters, &timer)?
        }
        CutOrientation::Any => {
            let vertical = column_generation_strips_vertical(instance, parameters, &timer)?;
            let horizontal = column_generation_strips_horizontal(instance, parameters, &timer)?;
            merge_outputs(instance, vertical, horizontal)?
        }
    };
    output.time = timer.elapsed();
    let best_solution_first_stage_orientation = instance.parameters().first_stage_orientation;
    Ok(ColumnGenerationStripsOutput {
        output,
        best_solution_first_stage_orientation,
        best_solution_number_of_nodes: 0,
    })
}

/// Objectives out of scope of the upstream algorithm: delegate to the
/// maximal-spaces search (documented adaptation, kept so that the existing
/// callers of this module keep working).
fn fallback<'a>(
    instance: &'a Instance,
    parameters: &ColumnGenerationStripsParameters,
) -> Result<ColumnGenerationStripsOutput<'a>> {
    let time_limit = if parameters.time_limit.is_finite() {
        parameters.time_limit
    } else {
        10.0
    };
    let maximal_spaces_parameters = crate::maximal_spaces::MaximalSpacesParameters {
        time_limit,
        ..Default::default()
    };
    let solution =
        crate::maximal_spaces::optimize_maximal_spaces(instance, &maximal_spaces_parameters)?;
    let mut output = Output::new(instance);
    output.solution_pool.add(solution, "maximal spaces");
    output.time = time_limit;
    Ok(ColumnGenerationStripsOutput {
        output,
        best_solution_first_stage_orientation: CutOrientation::Vertical,
        best_solution_number_of_nodes: 0,
    })
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////////// Timer /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Deadline helper mirroring the role of `optimizationtools::Timer` in
/// upstream (which also carries the shared "end" boolean).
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
        self.time_limit.is_finite() && self.elapsed() >= self.time_limit
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Helpers ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// `shape::largest_power_of_two_lesser_or_equal`.
fn largest_power_of_two_lesser_or_equal(value: f64) -> f64 {
    // Upstream loops forever for non-positive values; the algorithm never
    // calls it with one (profits are positive, widths positive).
    if value <= 0.0 || value.is_nan() {
        return 1.0;
    }
    let mut res = 1.0;
    if res > value {
        while res > value {
            res /= 2.0;
        }
    } else {
        while res * 2.0 <= value {
            res *= 2.0;
        }
    }
    res
}

/// `packingsolver::negative_penalty_sum(instance)`.
fn negative_penalty_sum(instance: &Instance) -> Profit {
    let mut sum = 0.0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let mut bin_sum = 0.0;
        for resource in &bin_type.resources {
            if resource.penalize && resource.penalty < 0.0 {
                bin_sum -= resource.penalty;
            }
        }
        sum += bin_type.copies as Profit * bin_sum;
    }
    sum
}

/// Check that a solution satisfies the constraints supported by
/// `column_generation_strips` (as upstream `check_feasibility`).
fn check_feasibility(solution: &Solution<'_>) -> Result<()> {
    if !solution.number_of_stages_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy number of stages.",
            FUNC_SIGNATURE
        )));
    }
    if !solution.minimum_distance_1_cuts_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy minimum distance between 1-cuts.",
            FUNC_SIGNATURE
        )));
    }
    if !solution.maximum_distance_1_cuts_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy maximum distance between 1-cuts.",
            FUNC_SIGNATURE
        )));
    }
    if !solution.minimum_distance_2_cuts_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy minimum distance between 2-cuts.",
            FUNC_SIGNATURE
        )));
    }
    if !solution.maximum_distance_2_cuts_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy maximum distance between 2-cuts.",
            FUNC_SIGNATURE
        )));
    }
    if !solution.item_copies_feasible() {
        return Err(Error::invalid(format!(
            "{}: solution doesn't satisfy item copies.",
            FUNC_SIGNATURE
        )));
    }
    Ok(())
}

/// Maximum width available for a single first-stage (1-cut) segment.
fn first_stage_available_width(
    instance: &Instance,
    bin_type: &BinType,
    filled_width: Length,
) -> Length {
    let mut width =
        bin_type.rect.w - instance.x_start(bin_type) - bin_type.right_trim - filled_width;
    let maximum_distance_1_cuts = instance.parameters().maximum_distance_1_cuts;
    if maximum_distance_1_cuts != -1 && maximum_distance_1_cuts < width {
        width = maximum_distance_1_cuts;
    }
    width
}

/// Width of a first-stage segment padded up to `minimum_distance_1_cuts`.
fn first_stage_padded_width(instance: &Instance, width: Length) -> Length {
    width.max(instance.parameters().minimum_distance_1_cuts)
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////// Strip reconstruction //////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// One call of the upstream `SolutionBuilder`, recorded so that a column's
/// "extra" (an upstream `Solution`) can be represented without borrowing the
/// instance.
#[derive(Clone, Copy, Debug)]
enum Call {
    Bin {
        bin_type_id: BinTypeId,
        copies: BinPos,
        first_cut_orientation: CutOrientation,
    },
    Node {
        depth: Depth,
        cut_position: Length,
    },
    Item(ItemTypeId),
}

/// Record `add_bin` (with the 1-cut of the waste of a soft left trim).
fn push_add_bin(calls: &mut Vec<Call>, instance: &Instance) {
    let bin_type = instance.bin_type(0);
    calls.push(Call::Bin {
        bin_type_id: 0,
        copies: 1,
        first_cut_orientation: CutOrientation::Vertical,
    });
    if bin_type.has_soft_left_trim() {
        calls.push(Call::Node {
            depth: 1,
            cut_position: instance.x_start(bin_type) - instance.parameters().cut_thickness,
        });
    }
}

/// Record `add_1_level_sub_plate` (with the 2-cut of the waste of a soft
/// bottom trim).
fn push_1_level_sub_plate(calls: &mut Vec<Call>, instance: &Instance, cut_position: Length) {
    let bin_type = instance.bin_type(0);
    calls.push(Call::Node {
        depth: 1,
        cut_position,
    });
    if bin_type.has_soft_bottom_trim() {
        calls.push(Call::Node {
            depth: 2,
            cut_position: instance.y_start(bin_type) - instance.parameters().cut_thickness,
        });
    }
}

/// Replay a recorded [`Call`] sequence into a real solution.
fn replay<'a>(instance: &'a Instance, calls: &[Call]) -> Result<Solution<'a>> {
    let mut builder = SolutionBuilder::new(instance);
    for call in calls {
        match *call {
            Call::Bin {
                bin_type_id,
                copies,
                first_cut_orientation,
            } => builder.add_bin(bin_type_id, copies, first_cut_orientation)?,
            Call::Node {
                depth,
                cut_position,
            } => builder.add_node(depth, cut_position)?,
            Call::Item(item_type_id) => builder.set_last_node_item(item_type_id)?,
        }
    }
    builder.build()
}

/// Build the column corresponding to a strip (upstream `solution_to_column`).
fn solution_to_column(instance: &Instance, calls: &[Call]) -> Result<ColumnRef> {
    let solution = replay(instance, calls)?;
    let bin_type = instance.bin_type(0);
    let multiplier_length = largest_power_of_two_lesser_or_equal(bin_type.rect.w as f64);
    let multiplier_profit = largest_power_of_two_lesser_or_equal(instance.largest_item_profit());
    let cut_thickness = instance.parameters().cut_thickness;

    let mut column = Column::default();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let copies = solution.item_copies(item_type_id);
        if copies == 0 {
            continue;
        }
        if instance.objective() == Objective::Knapsack {
            column.objective_coefficient += copies as f64 * item_type.profit / multiplier_profit;
        }
        column.add_element(item_type_id as i64, copies as f64);
    }
    let width = solution.width() - instance.x_start(bin_type);
    if instance.objective() == Objective::OpenDimensionX {
        column.objective_coefficient = (width + cut_thickness) as f64 / multiplier_length;
    } else {
        column.add_element(
            instance.number_of_item_types() as i64,
            (width + cut_thickness) as f64 / multiplier_length,
        );
    }
    // Upstream `column.extra = std::shared_ptr<void>(new Solution(solution))`:
    // the builders' call sequence is the Rust equivalent of that stored
    // solution (a `Solution` borrows the instance, a `Vec<Call>` doesn't), and
    // it is what the "V strip" callback / the LDS merge below replay.
    column.extra = Some(Arc::new(calls.to_vec()));
    Ok(Arc::new(column))
}

/// Insert the strip solution a column stands for into an output (upstream
/// `algorithm_formatter.update_solution(solution, "V strip")`).
fn update_solution_with_strip<'a>(
    instance: &'a Instance,
    output: &mut Output<'a>,
    column: &ColumnRef,
    label: &str,
) -> Result<()> {
    let Some(extra) = column.extra.as_ref() else {
        return Ok(());
    };
    let Some(calls) = extra.downcast_ref::<Vec<Call>>() else {
        return Ok(());
    };
    let solution = replay(instance, calls)?;
    check_feasibility(&solution)?;
    output.solution_pool.add(solution, label);
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Column generators ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Generate all columns for 1-staged roadef2018 patterns.
#[allow(clippy::needless_range_loop)]
fn generate_all_columns_1r_patterns(instance: &Instance) -> Result<Vec<ColumnRef>> {
    let bin_type = instance.bin_type(0);
    let available_width = first_stage_available_width(instance, bin_type, 0);
    let minimum_distance_1_cuts = instance.parameters().minimum_distance_1_cuts;
    let cut_thickness = instance.parameters().cut_thickness;

    let mut sorted_item_type_ids: Vec<(ItemTypeId, bool)> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        sorted_item_type_ids.push((item_type_id, false));
        if !item_type.oriented {
            sorted_item_type_ids.push((item_type_id, true));
        }
    }
    sorted_item_type_ids.sort_by_key(|&(item_type_id, rotate)| {
        let item_type = instance.item_type(item_type_id);
        if rotate {
            item_type.rect.h
        } else {
            item_type.rect.w
        }
    });

    let mut columns: Vec<ColumnRef> = Vec::new();
    for pos_1 in 0..sorted_item_type_ids.len() {
        let (item_type_id_1, rotated_1) = sorted_item_type_ids[pos_1];
        let item_type_1 = instance.item_type(item_type_id_1);
        let (width_1, height_1) = if rotated_1 {
            (item_type_1.rect.h, item_type_1.rect.w)
        } else {
            (item_type_1.rect.w, item_type_1.rect.h)
        };

        if height_1 > bin_type.rect.h {
            continue;
        }
        if width_1 > available_width {
            continue;
        }
        // No depth-3 narrowing cut is used here (the item is expected to span
        // the segment exactly), so a segment narrower than
        // `minimum_distance_1_cuts` can't be padded: skip it entirely.
        if width_1 < minimum_distance_1_cuts {
            continue;
        }

        // Single-item strip.
        let mut calls: Vec<Call> = Vec::new();
        push_add_bin(&mut calls, instance);
        push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width_1);
        calls.push(Call::Node {
            depth: 2,
            cut_position: instance.y_start(bin_type) + height_1,
        });
        calls.push(Call::Item(item_type_id_1));
        columns.push(solution_to_column(instance, &calls)?);

        for pos_2 in pos_1..sorted_item_type_ids.len() {
            let (item_type_id_2, rotated_2) = sorted_item_type_ids[pos_2];
            let item_type_2 = instance.item_type(item_type_id_2);
            let (width_2, height_2) = if rotated_2 {
                (item_type_2.rect.h, item_type_2.rect.w)
            } else {
                (item_type_2.rect.w, item_type_2.rect.h)
            };

            if width_1 != width_2 {
                break;
            }
            if item_type_id_1 == item_type_id_2 && item_type_1.copies == 1 {
                continue;
            }
            if instance.y_start(bin_type) + height_1 + cut_thickness + height_2 + bin_type.top_trim
                != bin_type.rect.h
            {
                continue;
            }

            let mut calls: Vec<Call> = Vec::new();
            push_add_bin(&mut calls, instance);
            push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width_1);
            calls.push(Call::Node {
                depth: 2,
                cut_position: instance.y_start(bin_type) + height_1,
            });
            calls.push(Call::Item(item_type_id_1));
            calls.push(Call::Node {
                depth: 2,
                cut_position: instance.y_start(bin_type) + height_1 + cut_thickness + height_2,
            });
            calls.push(Call::Item(item_type_id_2));
            columns.push(solution_to_column(instance, &calls)?);
        }
    }
    Ok(columns)
}

/// Generate all columns for 2-staged homogenous patterns.
fn generate_all_columns_2h_patterns(instance: &Instance) -> Result<Vec<ColumnRef>> {
    let bin_type = instance.bin_type(0);
    let available_width = first_stage_available_width(instance, bin_type, 0);
    let cut_thickness = instance.parameters().cut_thickness;
    let minimum_distance_1_cuts = instance.parameters().minimum_distance_1_cuts;
    let height_available =
        bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim + cut_thickness;

    let mut columns: Vec<ColumnRef> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);

        let mut copies_max = height_available / (item_type.rect.h + cut_thickness);
        copies_max = copies_max.min(item_type.copies);
        if item_type.rect.w <= available_width && item_type.rect.w >= minimum_distance_1_cuts {
            for copies in 1..=copies_max {
                let mut calls: Vec<Call> = Vec::new();
                push_add_bin(&mut calls, instance);
                push_1_level_sub_plate(
                    &mut calls,
                    instance,
                    instance.x_start(bin_type) + item_type.rect.w,
                );
                let mut cut_position = instance.y_start(bin_type);
                for _ in 0..copies {
                    cut_position += item_type.rect.h;
                    calls.push(Call::Node {
                        depth: 2,
                        cut_position,
                    });
                    calls.push(Call::Item(item_type_id));
                    cut_position += cut_thickness;
                }
                columns.push(solution_to_column(instance, &calls)?);
            }
        }

        if !item_type.oriented
            && item_type.rect.h <= available_width
            && item_type.rect.h >= minimum_distance_1_cuts
        {
            let mut copies_max = height_available / (item_type.rect.w + cut_thickness);
            copies_max = copies_max.min(item_type.copies);
            for copies in 1..=copies_max {
                let mut calls: Vec<Call> = Vec::new();
                push_add_bin(&mut calls, instance);
                push_1_level_sub_plate(
                    &mut calls,
                    instance,
                    instance.x_start(bin_type) + item_type.rect.h,
                );
                let mut cut_position = instance.y_start(bin_type);
                for _ in 0..copies {
                    cut_position += item_type.rect.w;
                    calls.push(Call::Node {
                        depth: 2,
                        cut_position,
                    });
                    calls.push(Call::Item(item_type_id));
                    cut_position += cut_thickness;
                }
                columns.push(solution_to_column(instance, &calls)?);
            }
        }
    }
    Ok(columns)
}

/// Generate all columns for 2-staged exact patterns (TODO upstream).
fn generate_all_columns_2e_patterns(_instance: &Instance) -> Vec<ColumnRef> {
    Vec::new()
}

/// Generate all columns for 2-staged non-exact patterns (TODO upstream).
fn generate_all_columns_2n_patterns(_instance: &Instance) -> Vec<ColumnRef> {
    Vec::new()
}

/// Generate all columns for 2-staged roadef2018 patterns (TODO upstream).
fn generate_all_columns_2r_patterns(_instance: &Instance) -> Vec<ColumnRef> {
    Vec::new()
}

/// Generate all columns for 3-staged homogenous patterns (TODO upstream).
fn generate_all_columns_3h_patterns(_instance: &Instance) -> Vec<ColumnRef> {
    Vec::new()
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Get model ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

struct GetModelOutput {
    model: Model,
    column_pool: Vec<ColumnRef>,
}

fn get_model(
    instance: &Instance,
    parameters: &ColumnGenerationStripsParameters,
    timer: Timer,
) -> Result<GetModelOutput> {
    let bin_type = instance.bin_type(0);
    let multiplier_length = largest_power_of_two_lesser_or_equal(bin_type.rect.w as f64);

    let mut output = GetModelOutput {
        model: Model::new(ObjectiveDirection::Minimize),
        column_pool: Vec::new(),
    };
    if instance.objective() == Objective::OpenDimensionX {
        output.model.objective_sense = ObjectiveDirection::Minimize;
    } else if instance.objective() == Objective::Knapsack {
        output.model.objective_sense = ObjectiveDirection::Maximize;
    }

    // The Rust master-LP builder cannot solve a model that has no column at
    // all (HiGHS reports an `Error` status), whereas upstream's LP solver
    // treats such a model as trivially optimal and goes on to the first
    // pricing call. The initial column pool can legitimately be empty: for
    // the 2-staged exact / non-exact / roadef2018 and 3-staged cases the
    // upstream `generate_all_columns_*` helpers are TODOs returning nothing.
    // Add a neutral static column fixed at zero so the LP always has at least
    // one variable; it contributes nothing to any row, so the LP is
    // semantically unchanged and it can never end up in a solution.
    let neutral_column = Column {
        name: "neutral".to_string(),
        variable_type: VariableType::Continuous,
        upper_bound: 0.0,
        ..Default::default()
    };
    output.model.add_static_column(neutral_column);

    // Row bounds.
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        output.model.add_row(Row {
            lower_bound: item_type.copies_min as Value,
            upper_bound: item_type.copies as Value,
            coefficient_lower_bound: 0.0,
            coefficient_upper_bound: item_type.copies as Value,
            ..Default::default()
        });
    }

    if instance.objective() == Objective::Knapsack {
        output.model.add_row(Row {
            lower_bound: 0.0,
            upper_bound: (bin_type.rect.w - instance.x_start(bin_type) - bin_type.right_trim
                + instance.parameters().cut_thickness) as Value
                / multiplier_length,
            coefficient_lower_bound: 0.0,
            coefficient_upper_bound: 1.0,
            ..Default::default()
        });
    }

    if instance.parameters().number_of_stages == 1
        && instance.parameters().cut_type == CutType::Roadef2018
    {
        output
            .column_pool
            .extend(generate_all_columns_1r_patterns(instance)?);
    }
    if instance.parameters().number_of_stages == 2
        && instance.parameters().cut_type == CutType::Homogenous
    {
        output
            .column_pool
            .extend(generate_all_columns_2h_patterns(instance)?);
    }

    // Pricing solver.
    let mut pricing_solver =
        ColumnGenerationPricingSolver::new(instance.clone(), parameters.clone(), timer);

    // Try to generate all columns.
    if (instance.parameters().number_of_stages == 2
        && matches!(
            instance.parameters().cut_type,
            CutType::Exact | CutType::NonExact | CutType::Roadef2018
        ))
        || instance.parameters().number_of_stages >= 3
    {
        let columns = generate_all_columns_2e_patterns(instance);
        if !columns.is_empty() {
            output.column_pool.extend(columns);
            pricing_solver.all_columns_2e_patterns_generated = true;
        }
    }

    if (instance.parameters().number_of_stages == 2
        && matches!(
            instance.parameters().cut_type,
            CutType::NonExact | CutType::Roadef2018
        ))
        || instance.parameters().number_of_stages >= 3
    {
        let columns = generate_all_columns_2n_patterns(instance);
        if !columns.is_empty() {
            output.column_pool.extend(columns);
            pricing_solver.all_columns_2n_patterns_generated = true;
        }
    }

    if instance.parameters().number_of_stages == 2
        && instance.parameters().cut_type == CutType::Roadef2018
        && instance.all_item_types_oriented()
    {
        let columns = generate_all_columns_2r_patterns(instance);
        if !columns.is_empty() {
            output.column_pool.extend(columns);
            pricing_solver.all_columns_2r_patterns_generated = true;
        }
    }

    if instance.parameters().number_of_stages >= 3 {
        let columns = generate_all_columns_3h_patterns(instance);
        if !columns.is_empty() {
            output.column_pool.extend(columns);
            pricing_solver.all_columns_3h_patterns_generated = true;
        }
    }

    output.model.set_pricing_solver(Box::new(pricing_solver));
    Ok(output)
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Pricing solver /////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

struct ColumnGenerationPricingSolver {
    instance: Instance,
    #[allow(dead_code)]
    parameters: ColumnGenerationStripsParameters,
    timer: Timer,

    filled_demands: Vec<ItemPos>,
    filled_width: Length,

    all_columns_2e_patterns_generated: bool,
    all_columns_2n_patterns_generated: bool,
    all_columns_2r_patterns_generated: bool,
    all_columns_3h_patterns_generated: bool,

    /// True from the start of a column generation attempt until the first
    /// `solve_pricing` call of that attempt has generated columns using zero
    /// duals (real profit instead of reduced profit).
    first_pricing: bool,

    /// `(column, fixed value)` pairs of `fixed_columns` as of the last
    /// `solve_pricing` call, used to detect the start of a new attempt.
    fixed_columns_signature: Vec<(ColumnRef, Value)>,
    fixed_columns_signature_initialized: bool,
}

impl ColumnGenerationPricingSolver {
    fn new(instance: Instance, parameters: ColumnGenerationStripsParameters, timer: Timer) -> Self {
        let number_of_item_types = instance.number_of_item_types();
        ColumnGenerationPricingSolver {
            instance,
            parameters,
            timer,
            filled_demands: vec![0; number_of_item_types as usize],
            filled_width: 0,
            all_columns_2e_patterns_generated: false,
            all_columns_2n_patterns_generated: false,
            all_columns_2r_patterns_generated: false,
            all_columns_3h_patterns_generated: false,
            first_pricing: true,
            fixed_columns_signature: Vec::new(),
            fixed_columns_signature_initialized: false,
        }
    }

    /// `largest_power_of_two_lesser_or_equal(instance.largest_item_profit())`.
    fn multiplier_profit(&self) -> Value {
        largest_power_of_two_lesser_or_equal(self.instance.largest_item_profit())
    }

    /// `largest_power_of_two_lesser_or_equal(bin_type.rect.w)`.`,
    fn multiplier_length(&self) -> Value {
        largest_power_of_two_lesser_or_equal(self.instance.bin_type(0).rect.w as f64)
    }

    /// Reduced profit of an item type for the pricing sub-problem.
    fn reduced_profit(
        &self,
        item_type_id: ItemTypeId,
        solve_feasibility: bool,
        duals: &[Value],
    ) -> Profit {
        let item_type = self.instance.item_type(item_type_id);
        if self.instance.objective() == Objective::OpenDimensionX {
            duals[item_type_id as usize]
        } else if self.instance.objective() == Objective::Knapsack {
            (if solve_feasibility {
                0.0
            } else {
                item_type.profit
            }) - duals[item_type_id as usize] * self.multiplier_profit()
        } else {
            0.0
        }
    }

    /// Remaining copies of an item type (copies minus the ones already fixed).
    #[allow(dead_code)]
    fn remaining_copies(&self, item_type_id: ItemTypeId) -> ItemPos {
        self.instance.item_type(item_type_id).copies - self.filled_demands[item_type_id as usize]
    }

    /// Accumulate the reduced cost of a generated column into
    /// `reduced_cost_bound`.
    ///
    /// Upstream implements this inline at every generation site, gated by an
    /// objective/cut-type condition: an improving column has `rc > 0` for a
    /// Maximize model (Knapsack) but `rc < 0` for a Minimize model
    /// (OpenDimensionX), so the bound is accumulated with `max` for the former
    /// and `min` for the latter, always tracking the most improving reduced
    /// cost found so far.
    fn reduced_cost_bound_update(
        &self,
        column: &Column,
        solve_feasibility: bool,
        duals: &[Value],
        bound: &mut Value,
    ) {
        let mut rc = if solve_feasibility {
            0.0
        } else {
            column.objective_coefficient
        };
        for element in &column.elements {
            rc -= duals[element.row as usize] * element.coefficient;
        }
        if self.instance.objective() == Objective::Knapsack {
            *bound = (*bound).max(rc);
        } else if self.instance.objective() == Objective::OpenDimensionX {
            *bound = (*bound).min(rc);
        }
    }

    /// Solve a one-dimensional bounded knapsack sub-problem with the exact DP,
    /// and return the number of selected copies of each item (in input order).
    ///
    /// Replaces upstream's `onedimensional::optimize`, which is used here in
    /// its `NotAnytimeSequential` (i.e. exact) configuration.
    fn solve_knapsack(
        &self,
        capacity: i64,
        items: &[(knapsack::Weight, knapsack::Profit, i64)],
    ) -> Result<Vec<i64>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let instance = knapsack::Instance::new(
            capacity,
            items
                .iter()
                .map(|&(weight, profit, copies)| knapsack::Item::new(weight, profit, copies))
                .collect(),
        );
        let solution = knapsack::solve(&instance, self.timer.remaining())
            .map_err(|error| Error::invalid(format!("{}: {}", FUNC_SIGNATURE, error)))?;
        Ok(solution.copies)
    }

    // --- Pattern generators (ported from the C++ member functions). ---

    fn generate_1e_patterns(
        &self,
        solve_feasibility: bool,
        duals: &[Value],
        output: &mut PricingOutput,
        reduced_cost_bound: &mut Value,
    ) -> Result<()> {
        let instance = &self.instance;
        let bin_type = instance.bin_type(0);
        let cut_thickness = instance.parameters().cut_thickness;
        let height = bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim;
        let mut width = first_stage_available_width(instance, bin_type, self.filled_width);
        loop {
            // Any pattern found below this point would be padded back up to
            // `minimum_distance_1_cuts` anyway, so it's not worth searching.
            if width < instance.parameters().minimum_distance_1_cuts {
                break;
            }
            let maximum_distance_2_cuts = instance.parameters().maximum_distance_2_cuts;

            // Build the one-dimensional knapsack instance.
            let mut kp_items: Vec<(knapsack::Weight, knapsack::Profit, i64)> = Vec::new();
            let mut kp2orig: Vec<ItemTypeId> = Vec::new();
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if profit <= 0.0 {
                    continue;
                }
                // A row's height (the distance between the 2-cuts bounding
                // it) is the item's own height in that orientation and can't
                // be shrunk, so an item taller than
                // `maximum_distance_2_cuts` must be excluded outright.
                if item_type.rect.w == width
                    && item_type.rect.h <= height
                    && (maximum_distance_2_cuts == -1
                        || item_type.rect.h <= maximum_distance_2_cuts)
                {
                    kp_items.push((item_type.rect.h + cut_thickness, profit, copies));
                    kp2orig.push(item_type_id);
                } else if !item_type.oriented
                    && item_type.rect.h == width
                    && item_type.rect.w <= height
                    && (maximum_distance_2_cuts == -1
                        || item_type.rect.w <= maximum_distance_2_cuts)
                {
                    kp_items.push((item_type.rect.w + cut_thickness, profit, copies));
                    kp2orig.push(item_type_id);
                }
            }

            if !kp_items.is_empty() {
                // Solve the one-dimensional knapsack problem.
                let copies = self.solve_knapsack(height + cut_thickness, &kp_items)?;
                if self.timer.needs_to_end() {
                    break;
                }

                // Retrieve the solution.
                let mut calls: Vec<Call> = Vec::new();
                push_add_bin(&mut calls, instance);
                push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width);
                let mut cut_position = instance.y_start(bin_type);
                for (kp_item_type_id, item_type_id) in kp2orig.iter().enumerate() {
                    let kp_copies = copies[kp_item_type_id];
                    if kp_copies == 0 {
                        continue;
                    }
                    let item_type = instance.item_type(*item_type_id);
                    let item_height = if item_type.rect.w == width {
                        item_type.rect.h
                    } else {
                        item_type.rect.w
                    };
                    for _ in 0..kp_copies {
                        cut_position += item_height;
                        calls.push(Call::Node {
                            depth: 2,
                            cut_position,
                        });
                        calls.push(Call::Item(*item_type_id));
                        cut_position += cut_thickness;
                    }
                }

                // Retrieve the column.
                let column = solution_to_column(instance, &calls)?;
                if instance.parameters().number_of_stages == 3
                    && instance.parameters().cut_type == CutType::Homogenous
                {
                    self.reduced_cost_bound_update(
                        &column,
                        solve_feasibility,
                        duals,
                        reduced_cost_bound,
                    );
                }
                output.columns.push(column);
            }

            // Find the largest width strictly smaller than the largest width
            // in the generated column.
            let mut width_new: Length = 0;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if profit <= 0.0 {
                    continue;
                }
                if item_type.rect.w < width
                    && item_type.rect.h <= height
                    && width_new < item_type.rect.w
                {
                    width_new = item_type.rect.w;
                }
                if !item_type.oriented
                    && item_type.rect.h < width
                    && item_type.rect.w <= height
                    && width_new < item_type.rect.h
                {
                    width_new = item_type.rect.h;
                }
            }
            if width_new == 0 {
                break;
            }
            width = width_new;
        }
        Ok(())
    }

    fn generate_1n_patterns(
        &self,
        solve_feasibility: bool,
        duals: &[Value],
        output: &mut PricingOutput,
        reduced_cost_bound: &mut Value,
    ) -> Result<()> {
        let instance = &self.instance;
        let bin_type = instance.bin_type(0);
        let cut_thickness = instance.parameters().cut_thickness;
        let height = bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim;
        let mut width = first_stage_available_width(instance, bin_type, self.filled_width);
        loop {
            // Any pattern found below this point would be padded back up to
            // `minimum_distance_1_cuts` anyway, so it's not worth searching.
            if width < instance.parameters().minimum_distance_1_cuts {
                break;
            }
            let maximum_distance_2_cuts = instance.parameters().maximum_distance_2_cuts;

            // Build the one-dimensional knapsack instance.
            let mut kp_items: Vec<(knapsack::Weight, knapsack::Profit, i64)> = Vec::new();
            let mut kp2orig: Vec<(ItemTypeId, Length)> = Vec::new();
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }

                let mut item_width = width + 1;
                let mut item_height = height + 1;
                if item_type.rect.w <= width && item_type.rect.h <= height {
                    item_width = item_type.rect.w;
                    item_height = item_type.rect.h;
                }
                if !item_type.oriented
                    && item_type.rect.h <= width
                    && item_type.rect.w <= height
                    && item_type.rect.w < item_height
                {
                    item_width = item_type.rect.h;
                    item_height = item_type.rect.w;
                }

                // A row's height (the distance between the 2-cuts bounding
                // it) is `item_height` in the chosen orientation and can't be
                // shrunk, so an item taller than `maximum_distance_2_cuts`
                // must be excluded outright.
                if item_width <= width
                    && (maximum_distance_2_cuts == -1 || item_height <= maximum_distance_2_cuts)
                {
                    kp_items.push((item_height + cut_thickness, profit, copies));
                    kp2orig.push((item_type_id, item_width));
                }
            }
            if kp_items.is_empty() {
                break;
            }

            // Solve the one-dimensional knapsack problem.
            let copies = self.solve_knapsack(height + cut_thickness, &kp_items)?;
            if self.timer.needs_to_end() {
                break;
            }

            // Retrieve `width_max`.
            let mut width_max: Length = 0;
            for (kp_item_type_id, &(_, item_width)) in kp2orig.iter().enumerate() {
                if copies[kp_item_type_id] == 0 {
                    continue;
                }
                if width_max < item_width {
                    width_max = item_width;
                }
            }
            // Pad up to `minimum_distance_1_cuts` *before* it is used below
            // to decide which items need a depth-3 narrowing cut: otherwise
            // an item exactly as wide as the original (unpadded) `width_max`
            // would wrongly be considered to span the (now wider) segment.
            width_max = width_max.max(instance.parameters().minimum_distance_1_cuts);

            // Retrieve the solution.
            let mut calls: Vec<Call> = Vec::new();
            push_add_bin(&mut calls, instance);
            push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width_max);
            let mut cut_position = instance.y_start(bin_type);
            for (kp_item_type_id, &(item_type_id, item_width)) in kp2orig.iter().enumerate() {
                let kp_copies = copies[kp_item_type_id];
                if kp_copies == 0 {
                    continue;
                }
                for _ in 0..kp_copies {
                    cut_position += kp_items[kp_item_type_id].0 - cut_thickness;
                    calls.push(Call::Node {
                        depth: 2,
                        cut_position,
                    });
                    if item_width < width_max {
                        calls.push(Call::Node {
                            depth: 3,
                            cut_position: instance.x_start(bin_type) + item_width,
                        });
                    }
                    calls.push(Call::Item(item_type_id));
                    cut_position += cut_thickness;
                }
            }

            // Retrieve the column.
            let column = solution_to_column(instance, &calls)?;
            if instance.parameters().number_of_stages == 2
                && instance.parameters().cut_type == CutType::Exact
            {
                self.reduced_cost_bound_update(
                    &column,
                    solve_feasibility,
                    duals,
                    reduced_cost_bound,
                );
            }
            output.columns.push(column);

            // Find the largest width strictly smaller than the largest width
            // in the generated column.
            let mut width_new: Length = 0;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }
                if item_type.rect.w < width_max
                    && item_type.rect.h <= height
                    && width_new < item_type.rect.w
                {
                    width_new = item_type.rect.w;
                }
                if !item_type.oriented
                    && item_type.rect.h < width_max
                    && item_type.rect.w <= height
                    && width_new < item_type.rect.h
                {
                    width_new = item_type.rect.h;
                }
            }
            if width_new == 0 {
                break;
            }
            width = width_new;
        }
        Ok(())
    }

    #[allow(clippy::needless_range_loop)]
    fn generate_1ro_patterns(
        &self,
        solve_feasibility: bool,
        duals: &[Value],
        output: &mut PricingOutput,
        reduced_cost_bound: &mut Value,
    ) -> Result<()> {
        let instance = &self.instance;
        let bin_type = instance.bin_type(0);
        let cut_thickness = instance.parameters().cut_thickness;
        let height = bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim;
        let mut width = first_stage_available_width(instance, bin_type, self.filled_width);

        // Sort item types by height.
        //
        // Upstream sorts by height and then by profit, but its comparator
        // takes `std::pair<ItemTypeId, bool>` while the vector holds
        // `std::pair<ItemTypeId, double>`: the implicit conversion makes
        // `second` always `true`, so the profit tie-break is a no-op and the
        // comparison reduces to "height ascending". A stable sort by height is
        // therefore what upstream actually computes for these small ranges.
        let mut sorted_item_type_ids: Vec<(ItemTypeId, Profit)> = Vec::new();
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            let copies = item_type.copies - self.filled_demands[item_type_id as usize];
            if copies == 0 {
                continue;
            }
            let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
            if !strictly_greater(profit, 0.0) {
                continue;
            }
            sorted_item_type_ids.push((item_type_id, profit));
        }
        sorted_item_type_ids.sort_by(|p1, p2| {
            instance
                .item_type(p1.0)
                .rect
                .h
                .cmp(&instance.item_type(p2.0).rect.h)
        });

        loop {
            // Any pattern found below this point would be padded back up to
            // `minimum_distance_1_cuts` anyway, so it's not worth searching.
            if width < instance.parameters().minimum_distance_1_cuts {
                break;
            }

            let mut remaining_copies: Vec<ItemPos> =
                vec![0; instance.number_of_item_types() as usize];
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                remaining_copies[item_type_id as usize] = copies;
            }

            // Build the one-dimensional knapsack instance.
            let mut kp_items: Vec<(knapsack::Weight, knapsack::Profit, i64)> = Vec::new();
            let mut kp2orig: Vec<(ItemTypeId, ItemTypeId)> = Vec::new();
            for item_type_pos_1 in 0..sorted_item_type_ids.len() {
                let (item_type_id_1, profit_1) = sorted_item_type_ids[item_type_pos_1];
                let item_type_1 = instance.item_type(item_type_id_1);
                if item_type_1.rect.h > height {
                    continue;
                }
                if item_type_1.rect.w > width {
                    continue;
                }

                for item_type_pos_2 in item_type_pos_1..sorted_item_type_ids.len() {
                    let (item_type_id_2, profit_2) = sorted_item_type_ids[item_type_pos_2];
                    let item_type_2 = instance.item_type(item_type_id_2);

                    // Items must be of the same height.
                    if item_type_2.rect.h != item_type_1.rect.h {
                        break;
                    }

                    // The sum of their widths must match the strip width.
                    if item_type_1.rect.w + cut_thickness + item_type_2.rect.w != width {
                        continue;
                    }

                    if item_type_id_1 == item_type_id_2
                        && remaining_copies[item_type_id_1 as usize] == 1
                    {
                        continue;
                    }

                    let copies = if item_type_id_1 == item_type_id_2 {
                        remaining_copies[item_type_id_1 as usize] / 2
                    } else {
                        remaining_copies[item_type_id_1 as usize]
                            .min(remaining_copies[item_type_id_2 as usize])
                    };
                    if copies == 0 {
                        continue;
                    }

                    kp_items.push((
                        item_type_1.rect.h + cut_thickness,
                        profit_1 + profit_2,
                        copies,
                    ));
                    kp2orig.push((item_type_id_1, item_type_id_2));

                    remaining_copies[item_type_id_1 as usize] -= copies;
                    remaining_copies[item_type_id_2 as usize] -= copies;
                }
                if remaining_copies[item_type_id_1 as usize] > 0 {
                    // A single item spanning the whole strip width: no 2-cut
                    // is needed, hence no `cut_thickness`.
                    kp_items.push((
                        item_type_1.rect.h,
                        profit_1,
                        remaining_copies[item_type_id_1 as usize],
                    ));
                    kp2orig.push((item_type_id_1, -1));
                }
            }
            if kp_items.is_empty() {
                break;
            }

            // Solve the one-dimensional knapsack problem.
            let copies = self.solve_knapsack(height + cut_thickness, &kp_items)?;
            if self.timer.needs_to_end() {
                break;
            }

            // Retrieve `width_max`.
            let mut width_max: Length = 0;
            for (kp_item_type_id, &(item_type_id_1, item_type_id_2)) in kp2orig.iter().enumerate() {
                if copies[kp_item_type_id] == 0 {
                    continue;
                }
                let item_type_1 = instance.item_type(item_type_id_1);
                let mut width_cur = item_type_1.rect.w;
                if item_type_id_2 != -1 {
                    width_cur += cut_thickness + instance.item_type(item_type_id_2).rect.w;
                }
                if width_max < width_cur {
                    width_max = width_cur;
                }
            }
            // Pad up to `minimum_distance_1_cuts` *before* it is used below
            // to decide which items need a depth-3 narrowing cut.
            width_max = width_max.max(instance.parameters().minimum_distance_1_cuts);

            // Build the extra solution.
            let mut calls: Vec<Call> = Vec::new();
            push_add_bin(&mut calls, instance);
            push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width_max);
            let mut cut_position = instance.y_start(bin_type);
            for (kp_item_type_id, &(item_type_id_1, item_type_id_2)) in kp2orig.iter().enumerate() {
                let kp_copies = copies[kp_item_type_id];
                if kp_copies == 0 {
                    continue;
                }
                let item_type_1 = instance.item_type(item_type_id_1);

                for _ in 0..kp_copies {
                    cut_position += item_type_1.rect.h;
                    calls.push(Call::Node {
                        depth: 2,
                        cut_position,
                    });

                    if item_type_1.rect.w < width_max {
                        calls.push(Call::Node {
                            depth: 3,
                            cut_position: instance.x_start(bin_type) + item_type_1.rect.w,
                        });
                    }
                    calls.push(Call::Item(item_type_id_1));

                    if item_type_id_2 != -1 {
                        let item_type_2 = instance.item_type(item_type_id_2);
                        calls.push(Call::Node {
                            depth: 3,
                            cut_position: instance.x_start(bin_type)
                                + item_type_1.rect.w
                                + cut_thickness
                                + item_type_2.rect.w,
                        });
                        calls.push(Call::Item(item_type_id_2));
                    }
                    cut_position += cut_thickness;
                }
            }

            // Retrieve the column.
            let column = solution_to_column(instance, &calls)?;
            if instance.parameters().number_of_stages == 3
                && instance.parameters().cut_type == CutType::Homogenous
                && instance.all_item_types_oriented()
            {
                self.reduced_cost_bound_update(
                    &column,
                    solve_feasibility,
                    duals,
                    reduced_cost_bound,
                );
            }
            output.columns.push(column);

            // Find the largest width strictly smaller than the largest width
            // in the generated column.
            //
            // If `width_max < width`, we may still need to try with a new
            // width of `width_max` since item pairs valid with width
            // `width_max` were not valid with width `width`.
            if width_max < width {
                width_max += 1;
            }
            let mut width_new: Length = 0;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }

                let number_of_copies_in_full_strip = (width_max - 1) / item_type.rect.w;
                if number_of_copies_in_full_strip == 0 {
                    continue;
                }
                if item_type.rect.h > height {
                    continue;
                }
                let number_of_full_strips = copies / number_of_copies_in_full_strip;
                let number_of_copies_in_last_strip = copies % number_of_copies_in_full_strip;
                let width_cur = if number_of_full_strips > 0 {
                    number_of_copies_in_full_strip * item_type.rect.w
                } else {
                    number_of_copies_in_last_strip * item_type.rect.w
                };

                if width_cur < width_max && width_new < width_cur {
                    width_new = width_cur;
                }
            }
            if width_new == 0 {
                break;
            }
            width = width_new;
        }
        Ok(())
    }

    fn generate_2ho_patterns(
        &self,
        solve_feasibility: bool,
        duals: &[Value],
        output: &mut PricingOutput,
        reduced_cost_bound: &mut Value,
    ) -> Result<()> {
        let instance = &self.instance;
        let bin_type = instance.bin_type(0);
        let cut_thickness = instance.parameters().cut_thickness;
        let height = bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim;
        let mut width = first_stage_available_width(instance, bin_type, self.filled_width);
        loop {
            // Any pattern found below this point would be padded back up to
            // `minimum_distance_1_cuts` anyway, so it's not worth searching.
            if width < instance.parameters().minimum_distance_1_cuts {
                break;
            }
            let maximum_distance_2_cuts = instance.parameters().maximum_distance_2_cuts;

            // Build the one-dimensional knapsack instance.
            let mut kp_items: Vec<(knapsack::Weight, knapsack::Profit, i64)> = Vec::new();
            let mut kp2orig: Vec<(ItemTypeId, ItemPos)> = Vec::new();
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }

                let number_of_copies_in_full_strip =
                    (width + cut_thickness) / (item_type.rect.w + cut_thickness);
                if number_of_copies_in_full_strip == 0 {
                    continue;
                }
                if item_type.rect.h > height {
                    continue;
                }
                // Each row is homogeneous in a single item type, so its
                // height (the distance between the 2-cuts bounding it) can't
                // be shrunk below the item's own height: an item taller than
                // `maximum_distance_2_cuts` can never appear in a 2ho
                // pattern.
                if maximum_distance_2_cuts != -1 && item_type.rect.h > maximum_distance_2_cuts {
                    continue;
                }
                let number_of_full_strips = copies / number_of_copies_in_full_strip;
                let number_of_copies_in_last_strip = copies % number_of_copies_in_full_strip;

                if number_of_full_strips > 0 {
                    kp_items.push((
                        item_type.rect.h + cut_thickness,
                        number_of_copies_in_full_strip as Profit * profit,
                        number_of_full_strips,
                    ));
                    kp2orig.push((item_type_id, number_of_copies_in_full_strip));
                }
                if number_of_copies_in_last_strip > 0 {
                    kp_items.push((
                        item_type.rect.h + cut_thickness,
                        number_of_copies_in_last_strip as Profit * profit,
                        1,
                    ));
                    kp2orig.push((item_type_id, number_of_copies_in_last_strip));
                }
            }
            if kp_items.is_empty() {
                break;
            }

            // Solve the one-dimensional knapsack problem.
            let copies = self.solve_knapsack(height + cut_thickness, &kp_items)?;
            if self.timer.needs_to_end() {
                break;
            }

            // Retrieve `width_max`.
            let mut width_max: Length = 0;
            for (kp_item_type_id, &(item_type_id, copies_per_strip)) in kp2orig.iter().enumerate() {
                if copies[kp_item_type_id] == 0 {
                    continue;
                }
                let item_type = instance.item_type(item_type_id);
                let width_cur =
                    item_type.rect.w * copies_per_strip + cut_thickness * (copies_per_strip - 1);
                if width_max < width_cur {
                    width_max = width_cur;
                }
            }
            // Pad up to `minimum_distance_1_cuts` *before* it is used below
            // to decide which items need a depth-3 narrowing cut.
            width_max = width_max.max(instance.parameters().minimum_distance_1_cuts);

            // Build the extra solution.
            let mut calls: Vec<Call> = Vec::new();
            push_add_bin(&mut calls, instance);
            push_1_level_sub_plate(&mut calls, instance, instance.x_start(bin_type) + width_max);
            let mut cut_position = instance.y_start(bin_type);
            for (kp_item_type_id, &(item_type_id, copies_per_strip)) in kp2orig.iter().enumerate() {
                let kp_copies = copies[kp_item_type_id];
                if kp_copies == 0 {
                    continue;
                }
                let item_type = instance.item_type(item_type_id);

                for _ in 0..kp_copies {
                    cut_position += kp_items[kp_item_type_id].0 - cut_thickness;
                    calls.push(Call::Node {
                        depth: 2,
                        cut_position,
                    });

                    let mut width_cur: Length = 0;
                    if copies_per_strip == 1 {
                        width_cur += item_type.rect.w;
                        if width_cur < width_max {
                            calls.push(Call::Node {
                                depth: 3,
                                cut_position: instance.x_start(bin_type) + width_cur,
                            });
                        }
                        calls.push(Call::Item(item_type_id));
                    } else {
                        for _ in 0..copies_per_strip {
                            width_cur += item_type.rect.w;
                            calls.push(Call::Node {
                                depth: 3,
                                cut_position: instance.x_start(bin_type) + width_cur,
                            });
                            calls.push(Call::Item(item_type_id));
                            width_cur += cut_thickness;
                        }
                    }
                    cut_position += cut_thickness;
                }
            }

            // Retrieve the column.
            let column = solution_to_column(instance, &calls)?;
            if instance.parameters().number_of_stages == 3
                && instance.parameters().cut_type == CutType::Homogenous
                && instance.all_item_types_oriented()
            {
                self.reduced_cost_bound_update(
                    &column,
                    solve_feasibility,
                    duals,
                    reduced_cost_bound,
                );
            }
            output.columns.push(column);

            // Find the largest width strictly smaller than the largest width
            // in the generated column.
            let mut width_new: Length = 0;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies == 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }

                let number_of_copies_in_full_strip =
                    (width_max - 1 + cut_thickness) / (item_type.rect.w + cut_thickness);
                if number_of_copies_in_full_strip == 0 {
                    continue;
                }
                if item_type.rect.h > height {
                    continue;
                }
                if maximum_distance_2_cuts != -1 && item_type.rect.h > maximum_distance_2_cuts {
                    continue;
                }
                let number_of_full_strips = copies / number_of_copies_in_full_strip;
                let number_of_copies_in_last_strip = copies % number_of_copies_in_full_strip;
                let width_cur = if number_of_full_strips > 0 {
                    number_of_copies_in_full_strip * item_type.rect.w
                        + (number_of_copies_in_full_strip - 1) * cut_thickness
                } else {
                    number_of_copies_in_last_strip * item_type.rect.w
                        + (number_of_copies_in_last_strip - 1) * cut_thickness
                };

                if width_new < width_cur {
                    width_new = width_cur;
                }
            }
            if width_new == 0 {
                break;
            }
            width = width_new;
        }
        Ok(())
    }

    fn generate_lower_stage_patterns(
        &self,
        solve_feasibility: bool,
        duals: &[Value],
        output: &mut PricingOutput,
        reduced_cost_bound: &mut Value,
    ) -> Result<()> {
        let instance = &self.instance;
        let bin_type = instance.bin_type(0);
        let multiplier_length = self.multiplier_length();
        let multiplier_profit = self.multiplier_profit();
        let cut_thickness = instance.parameters().cut_thickness;
        let available_width = first_stage_available_width(instance, bin_type, self.filled_width);
        let height = bin_type.rect.h - instance.y_start(bin_type) - bin_type.top_trim;

        // Hoist the width-constraint dual: constant across all iterations.
        //
        // For Knapsack, this is the dual of the shared width-capacity row.
        // OpenDimensionX has no such row (width is minimized directly as the
        // objective, not shared out via a row/dual), but the pre-filter below
        // only needs "the cost of one unit of width", which for OpenDimensionX
        // is a fixed, unscaled 1 (matching the `objective_coefficient`
        // assignment below, which uses
        // `(width + cut_thickness) / multiplier_length` with no dual scaling).
        let width_dual = if instance.objective() == Objective::Knapsack {
            duals[instance.number_of_item_types() as usize]
        } else if instance.objective() == Objective::OpenDimensionX {
            1.0
        } else {
            0.0
        };

        let mut width = available_width;
        loop {
            // Any pattern found below this point would be padded back up to
            // `minimum_distance_1_cuts` anyway, so it's not worth searching.
            if width < instance.parameters().minimum_distance_1_cuts {
                break;
            }

            // Phase 1 (cheap): identify eligible items and accumulate an
            // upper bound on the achievable sum of reduced profits for a
            // strip of this width. This avoids building the sub-instance and
            // solving when the bound is too low.
            let mut sub2orig: Vec<ItemTypeId> = Vec::new();
            let mut max_profit_sum: Value = 0.0;
            for item_type_id in 0..instance.number_of_item_types() {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                if copies <= 0 {
                    continue;
                }
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                if !strictly_greater(profit, 0.0) {
                    continue;
                }
                let fits = (item_type.rect.w <= width && item_type.rect.h <= height)
                    || (!item_type.oriented
                        && item_type.rect.h <= width
                        && item_type.rect.w <= height);
                if !fits {
                    continue;
                }

                // For Knapsack, `profit` above was already scaled by
                // `multiplier_profit` (it's a reduced profit:
                // `item_type.profit - duals * multiplier_profit`), so
                // dividing by `multiplier_profit` here keeps it in the same
                // units as the width term compared against it below. For
                // OpenDimensionX, `profit` is the raw dual (unscaled), so no
                // such division applies.
                if instance.objective() == Objective::Knapsack {
                    max_profit_sum += copies as Value * profit / multiplier_profit;
                } else if instance.objective() == Objective::OpenDimensionX {
                    max_profit_sum += copies as Value * profit;
                }
                sub2orig.push(item_type_id);
            }

            if sub2orig.is_empty() {
                break;
            }

            // Pre-filter: if the upper bound on the sum of reduced profits
            // does not exceed the width cost threshold, no packing in this
            // strip can yield a positive reduced cost. Jump directly to the
            // highest width where positive reduced cost is still
            // theoretically possible.
            if strictly_greater(width_dual, 0.0) {
                let threshold = (width + cut_thickness) as Value / multiplier_length * width_dual;
                if !strictly_greater(max_profit_sum, threshold) {
                    let bound = max_profit_sum * multiplier_length / width_dual
                        - cut_thickness as Value
                        - 1e-9;
                    if bound < 1.0 {
                        break;
                    }
                    // `max_profit_sum` may exceed the threshold by less than
                    // the tolerance of `strictly_greater`, and then `bound`
                    // isn't smaller than `width`: decrease it anyway,
                    // otherwise the loop never ends.
                    width = (width - 1).min(bound as Length);
                    continue;
                }
            }

            // Phase 2: build the sub-instance and solve.
            //
            // Sub-instance: strip of `width × height` with
            // `number_of_stages - 1` stages. The outer first stage is
            // vertical, so the sub-problem's first stage is horizontal.
            let mut sub_parameters = instance.parameters().clone();
            sub_parameters.number_of_stages = instance.parameters().number_of_stages - 1;
            sub_parameters.first_stage_orientation = CutOrientation::Horizontal;
            // The sub-instance's own 1-cuts are the outer instance's 2-cuts
            // (row divisions), so they inherit the outer's 2-cuts distance
            // constraint; its own 2-cuts are the outer's 3-cuts, which have no
            // distance constraint at the outer level, so that constraint is
            // not inherited.
            sub_parameters.minimum_distance_1_cuts = instance.parameters().minimum_distance_2_cuts;
            sub_parameters.maximum_distance_1_cuts = instance.parameters().maximum_distance_2_cuts;
            sub_parameters.minimum_distance_2_cuts = 0;
            sub_parameters.maximum_distance_2_cuts = -1;
            // Similarly, `maximum_number_2_cuts` bounds the number of the
            // outer instance's 2-cuts (rows) per column; the sub-instance's
            // own 2-cuts are the outer's 3-cuts, which have no such count
            // constraint at the outer level, so it is not inherited either.
            sub_parameters.maximum_number_2_cuts = -1;

            let mut sub_instance_builder = InstanceBuilder::new();
            sub_instance_builder.set_objective(Objective::Knapsack);
            sub_instance_builder.set_parameters(sub_parameters);
            sub_instance_builder.add_bin_type(width, height)?;

            for &item_type_id in &sub2orig {
                let item_type = instance.item_type(item_type_id);
                let copies = item_type.copies - self.filled_demands[item_type_id as usize];
                let profit = self.reduced_profit(item_type_id, solve_feasibility, duals);
                let sub_item_type_id = sub_instance_builder.add_item_type(
                    item_type.rect.w,
                    item_type.rect.h,
                    item_type.oriented,
                )?;
                sub_instance_builder.set_item_type_profit(sub_item_type_id, profit)?;
                sub_instance_builder.set_item_type_copies(sub_item_type_id, copies)?;
            }

            let sub_instance = sub_instance_builder.build()?;

            let sub_parameters = ColumnGenerationStripsParameters {
                time_limit: self.timer.remaining(),
                optimization_mode: OptimizationMode::NotAnytimeSequential,
                verbosity_level: 0,
            };
            let sub_output = column_generation_strips_output(&sub_instance, &sub_parameters)?;
            if self.timer.needs_to_end() {
                break;
            }

            let sub_solution = sub_output.output.solution_pool.best();
            if sub_solution.number_of_items() == 0 {
                break;
            }

            let sub_bin = sub_solution.bin(0);

            // Compute the actual used width: max node.r over depth-2 non-waste
            // nodes. Depth-2 is the first vertical-cut level in the
            // horizontal-first-stage sub-solution, so node.r is the right
            // edge of each vertical strip. Waste nodes (item_type_id == -1)
            // are excluded because auto-created waste always spans to the
            // parent's right edge (= sub-bin width), which would give
            // actual_used_width = width regardless of actual item placement.
            let mut actual_used_width: Length = 0;
            for sub_node in &sub_bin.nodes {
                if sub_node.d == 2 && sub_node.item_type_id != -1 {
                    actual_used_width = actual_used_width.max(sub_node.r);
                }
            }
            if actual_used_width == 0 {
                break;
            }
            // Pad up to `minimum_distance_1_cuts` so that the LP-facing width
            // cost below matches the depth-1 node built for reconstruction;
            // otherwise the LP underestimates the strip's true width and the
            // merge callback can concatenate strips past the outer bin's edge.
            let actual_used_width = first_stage_padded_width(instance, actual_used_width);

            // Build the column for the outer problem.
            let mut column = Column::default();

            // Item type elements.
            for sub_item_type_id in 0..sub_instance.number_of_item_types() {
                let copies = sub_solution.item_copies(sub_item_type_id);
                if copies == 0 {
                    continue;
                }
                let item_type_id = sub2orig[sub_item_type_id as usize];
                let item_type = instance.item_type(item_type_id);
                if instance.objective() == Objective::Knapsack {
                    column.objective_coefficient +=
                        copies as Value * item_type.profit / multiplier_profit;
                }
                column.add_element(item_type_id as i64, copies as Value);
            }

            // Width element: the strip claims `actual_used_width` units of the
            // outer bin.
            if instance.objective() == Objective::OpenDimensionX {
                column.objective_coefficient =
                    (actual_used_width + cut_thickness) as Value / multiplier_length;
            } else {
                column.add_element(
                    instance.number_of_item_types() as i64,
                    (actual_used_width + cut_thickness) as Value / multiplier_length,
                );
            }

            // Build the extra solution for callback reconstruction.
            //
            // The outer first stage is vertical (depth-1 nodes are vertical
            // cuts). The sub-solution has horizontal first stage, so:
            //   - sub odd depths (horizontal): add with depth+1 (outer even)
            //     using `bottom_trim + t`;
            //   - sub even depths (vertical): add with depth+1 (outer odd)
            //     using `left_trim + r`.
            // The outer depth-1 node uses `actual_used_width`, not the full
            // `width`.
            let mut calls: Vec<Call> = Vec::new();
            push_add_bin(&mut calls, instance);
            push_1_level_sub_plate(
                &mut calls,
                instance,
                instance.x_start(bin_type) + actual_used_width,
            );
            for sub_node in &sub_bin.nodes {
                if sub_node.d <= 0 {
                    continue;
                }
                if sub_node.d % 2 == 1 {
                    // Horizontal cut in the sub-solution (odd depth) maps to
                    // the outer even depth; `t` coordinate.
                    calls.push(Call::Node {
                        depth: sub_node.d + 1,
                        cut_position: instance.y_start(bin_type) + sub_node.t,
                    });
                } else {
                    // Vertical cut in the sub-solution (even depth) maps to
                    // the outer odd depth; `r` coordinate.
                    //
                    // Cap at `actual_used_width`: waste nodes that auto-fill
                    // to the sub-bin width must be resized to fit the
                    // narrower outer strip. Skip entirely when the node's `l`
                    // already meets or exceeds `actual_used_width` (capping
                    // would yield a zero or negative width).
                    if sub_node.l >= actual_used_width {
                        continue;
                    }
                    calls.push(Call::Node {
                        depth: sub_node.d + 1,
                        cut_position: instance.x_start(bin_type)
                            + sub_node.r.min(actual_used_width),
                    });
                }
                if sub_node.item_type_id >= 0 {
                    calls.push(Call::Item(sub2orig[sub_node.item_type_id as usize]));
                }
            }
            column.extra = Some(Arc::new(calls));

            // As above: rc > 0 is improving for Knapsack (Maximize), rc < 0
            // is improving for OpenDimensionX (Minimize). Unlike the other
            // sites, this bound is derived from `sub_output.knapsack_bound`
            // rather than the column's own reduced cost directly.
            if instance.objective() == Objective::Knapsack {
                let rc_bound = sub_output.output.knapsack_bound / multiplier_profit
                    - width_dual * actual_used_width as Value / multiplier_length;
                *reduced_cost_bound = (*reduced_cost_bound).max(rc_bound);
            } else if instance.objective() == Objective::OpenDimensionX {
                // The width term is this column's real objective (see
                // `column.objective_coefficient` above): zeroed during the
                // feasibility phase, same as everywhere else.
                let rc_bound = (if solve_feasibility {
                    0.0
                } else {
                    (actual_used_width + cut_thickness) as Value / multiplier_length
                }) - sub_output.output.knapsack_bound;
                *reduced_cost_bound = (*reduced_cost_bound).min(rc_bound);
            }

            // Compute the next width to try.
            //
            // Any strip of width w' <= actual_used_width can pack at most the
            // same sum of reduced profits as the current column. For a column
            // at w' to have positive reduced cost we therefore need:
            //
            //   sum_reduced_profit > (w' + cut_t) / multiplier_length * width_dual
            //   <=>  w' < actual_used_width + rc * multiplier_length / width_dual
            //
            // When rc <= 0 this gives a tighter upper bound than
            // `actual_used_width - 1` and lets us skip widths that provably
            // cannot yield a positive reduced cost.
            let mut width_next = actual_used_width - 1;
            if instance.objective() == Objective::Knapsack && strictly_greater(width_dual, 0.0) {
                let mut rc = if solve_feasibility {
                    0.0
                } else {
                    column.objective_coefficient
                };
                for element in &column.elements {
                    rc -= duals[element.row as usize] * element.coefficient;
                }
                if !strictly_greater(rc, 0.0) {
                    let bound =
                        actual_used_width as Value + rc * multiplier_length / width_dual - 1e-9;
                    if bound < 1.0 {
                        break;
                    }
                    width_next = width_next.min(bound as Length);
                }
            }

            output.columns.push(Arc::new(column));
            width = width_next;
        }
        Ok(())
    }

    fn generate_duals_zero(&self, output: &mut PricingOutput) -> Result<()> {
        let number_of_rows = if self.instance.objective() == Objective::Knapsack {
            self.instance.number_of_item_types() as usize + 1
        } else {
            self.instance.number_of_item_types() as usize
        };
        let duals = vec![0.0; number_of_rows];
        let mut reduced_cost_bound: Value = 0.0;
        let number_of_stages = self.instance.parameters().number_of_stages;
        let cut_type = self.instance.parameters().cut_type;
        if number_of_stages == 2 && cut_type == CutType::Exact {
            self.generate_1e_patterns(false, &duals, output, &mut reduced_cost_bound)?;
        } else if number_of_stages == 2 && cut_type == CutType::NonExact {
            self.generate_1n_patterns(false, &duals, output, &mut reduced_cost_bound)?;
        } else if number_of_stages == 2
            && cut_type == CutType::Roadef2018
            && self.instance.all_item_types_oriented()
        {
            self.generate_1ro_patterns(false, &duals, output, &mut reduced_cost_bound)?;
        } else if cut_type == CutType::Homogenous {
            self.generate_2ho_patterns(false, &duals, output, &mut reduced_cost_bound)?;
        } else {
            self.generate_lower_stage_patterns(false, &duals, output, &mut reduced_cost_bound)?;
        }
        Ok(())
    }
}

impl PricingSolver for ColumnGenerationPricingSolver {
    fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput> {
        let solve_feasibility = input.solve_feasibility;
        let fixed_columns = input.fixed_columns;
        let duals = input.duals;

        // Detect the start of a new column generation attempt (a different
        // search node) and recompute the fixed demands/width.
        let mut new_attempt = !self.fixed_columns_signature_initialized
            || fixed_columns.len() != self.fixed_columns_signature.len();
        if !new_attempt {
            for (pos, (column, value)) in fixed_columns.iter().enumerate() {
                let (signature_column, signature_value) = &self.fixed_columns_signature[pos];
                if !Arc::ptr_eq(column, signature_column) || value != signature_value {
                    new_attempt = true;
                    break;
                }
            }
        }
        if new_attempt {
            self.fixed_columns_signature_initialized = true;
            self.fixed_columns_signature = fixed_columns.to_vec();

            let fixed_bin_type = self.instance.bin_type(0);
            let multiplier_length =
                largest_power_of_two_lesser_or_equal(fixed_bin_type.rect.w as f64);
            self.filled_demands.fill(0);
            self.filled_width = 0;
            for (column, value) in fixed_columns {
                for element in &column.elements {
                    if element.row < self.instance.number_of_item_types() as i64 {
                        let item_type_id = element.row as ItemTypeId;
                        let copies = self.instance.item_type(item_type_id).copies;
                        self.filled_demands[item_type_id as usize] +=
                            value.round() as ItemPos * element.coefficient.round() as ItemPos;
                        if self.filled_demands[item_type_id as usize] > copies {
                            return Err(Error::invalid(format!(
                                "{}; item_type_id: {}; copies: {}; filled_demands: {}.",
                                FUNC_SIGNATURE,
                                item_type_id,
                                copies,
                                self.filled_demands[item_type_id as usize]
                            )));
                        }
                    } else {
                        self.filled_width +=
                            (value.round() * multiplier_length * element.coefficient) as Length;
                    }
                }
            }
            self.first_pricing = true;
        }

        let number_of_stages = self.instance.parameters().number_of_stages;
        let cut_type = self.instance.parameters().cut_type;

        let mut output = PricingOutput::default();
        let mut reduced_cost_bound: Value = 0.0;

        // If all columns have already been generated, stop.

        if number_of_stages == 1 && cut_type == CutType::Roadef2018 {
            return Ok(output);
        }
        if number_of_stages == 2 && cut_type == CutType::Homogenous {
            return Ok(output);
        }
        if self.all_columns_2e_patterns_generated
            && number_of_stages == 2
            && cut_type == CutType::Exact
        {
            return Ok(output);
        }
        if self.all_columns_2n_patterns_generated
            && number_of_stages == 2
            && cut_type == CutType::NonExact
        {
            return Ok(output);
        }
        if self.all_columns_2r_patterns_generated
            && number_of_stages == 2
            && cut_type == CutType::Roadef2018
        {
            return Ok(output);
        }
        if self.all_columns_3h_patterns_generated
            && number_of_stages == 3
            && cut_type == CutType::Homogenous
        {
            return Ok(output);
        }

        if self.first_pricing {
            // `generate_duals_zero` is meaningless during the feasibility
            // phase, where the real profit is zeroed anyway.
            if !solve_feasibility {
                // Uses `self` (not a fresh clone): the generators must see the
                // `filled_demands`/`filled_width` of the current attempt,
                // which were just recomputed above from `fixed_columns`.
                self.generate_duals_zero(&mut output)?;
            }
            self.first_pricing = false;
        }

        // Base cases.

        // Generate one-staged exact patterns.
        if !self.all_columns_2e_patterns_generated
            && ((number_of_stages == 2
                && matches!(
                    cut_type,
                    CutType::Exact | CutType::NonExact | CutType::Roadef2018
                ))
                || number_of_stages >= 3)
        {
            self.generate_1e_patterns(
                solve_feasibility,
                duals,
                &mut output,
                &mut reduced_cost_bound,
            )?;
        }

        // Generate one-staged non-exact patterns.
        if !self.all_columns_2n_patterns_generated
            && ((number_of_stages == 2
                && matches!(cut_type, CutType::NonExact | CutType::Roadef2018))
                || number_of_stages >= 3)
        {
            self.generate_1n_patterns(
                solve_feasibility,
                duals,
                &mut output,
                &mut reduced_cost_bound,
            )?;
        }

        // Generate one-staged roadef2018 oriented patterns.
        if !self.all_columns_2r_patterns_generated
            && number_of_stages == 2
            && cut_type == CutType::Roadef2018
            && self.instance.all_item_types_oriented()
        {
            self.generate_1ro_patterns(
                solve_feasibility,
                duals,
                &mut output,
                &mut reduced_cost_bound,
            )?;
        }

        // Generate two-staged homogenous patterns without rotations.
        if !self.all_columns_3h_patterns_generated && number_of_stages >= 3 {
            self.generate_2ho_patterns(
                solve_feasibility,
                duals,
                &mut output,
                &mut reduced_cost_bound,
            )?;
        }

        // An improving column has rc > 0 for a Maximize model (Knapsack) but
        // rc < 0 for a Minimize model (OpenDimensionX).
        let mut has_good_column = false;
        for column in &output.columns {
            let mut rc = if solve_feasibility {
                0.0
            } else {
                column.objective_coefficient
            };
            for element in &column.elements {
                rc -= duals[element.row as usize] * element.coefficient;
            }
            if self.instance.objective() == Objective::Knapsack {
                if strictly_greater(rc, 0.0) {
                    has_good_column = true;
                    break;
                }
            } else if self.instance.objective() == Objective::OpenDimensionX
                && strictly_greater(-rc, 0.0)
            {
                has_good_column = true;
                break;
            }
        }

        // Recursion.
        if !has_good_column {
            if (number_of_stages == 2
                && cut_type == CutType::Roadef2018
                && !self.instance.all_item_types_oriented())
                || (number_of_stages == 3
                    && cut_type == CutType::Homogenous
                    && !self.instance.all_item_types_oriented())
                || (number_of_stages == 3
                    && matches!(
                        cut_type,
                        CutType::Exact | CutType::NonExact | CutType::Roadef2018
                    ))
                || number_of_stages >= 4
            {
                self.generate_lower_stage_patterns(
                    solve_feasibility,
                    duals,
                    &mut output,
                    &mut reduced_cost_bound,
                )?;
            }
        } else {
            reduced_cost_bound = f64::INFINITY;
        }

        // The pattern generators stop early when the timer ends, leaving
        // `reduced_cost_bound` covering only the sub-problems solved so far.
        if self.timer.needs_to_end() {
            reduced_cost_bound = f64::INFINITY;
        }

        if self.instance.objective() == Objective::Knapsack {
            for column in &output.columns {
                update_solution_with_strip(
                    &self.instance,
                    &mut Output::new(&self.instance),
                    column,
                    "",
                )?;
            }
        }

        // The Rust LDS port forwards the column-generation bound of *every*
        // node to the search output, whereas upstream only forwards it for the
        // root node (the `new_bound_callback` is registered inside a
        // `node->depth == 0` guard in `columngenerationsolver`'s
        // `limited_discrepancy_search.cpp`). A child's bound only bounds its
        // own subtree, so letting it overwrite the global bound makes
        // `Output::optimal` fire in the middle of the tree and stops the
        // search on a suboptimal solution. Reproduce upstream's effective
        // behaviour from here: report a vacuous `overcost` (hence a vacuous
        // bound) for every non-root node. The root is exactly the pricing call
        // that has no fixed columns.
        output.overcost = if fixed_columns.is_empty() {
            self.instance.number_of_items() as Value * reduced_cost_bound
        } else {
            f64::INFINITY
        };
        Ok(output)
    }

    fn equal_extra(&self, _column_1: &Column, _column_2: &Column) -> bool {
        true
    }

    fn hash_extra(&self, _column: &Column) -> u64 {
        0
    }

    fn infeasible_columns(
        &self,
        _columns: &[ColumnRef],
        _fixed_columns: &[(ColumnRef, Value)],
        _branching_decisions: &[crate::column_generation::BranchingDecisionRef],
    ) -> Vec<ColumnRef> {
        Vec::new()
    }

    fn has_pricing_bound(&self) -> bool {
        false
    }

    fn separate_cuts(
        &mut self,
        _solution: &crate::column_generation::Solution,
    ) -> Vec<crate::column_generation::CutRef> {
        Vec::new()
    }

    fn coefficient(&self, _cut: &crate::column_generation::Cut, _column: &Column) -> Result<Value> {
        Err(Error::invalid(
            "ColumnGenerationPricingSolver::coefficient: not implemented",
        ))
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Drivers /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Merge two outputs (used by the `Any` first-stage orientation, where
/// upstream runs the vertical and horizontal searches).
fn merge_outputs<'a>(
    _instance: &'a Instance,
    mut first: Output<'a>,
    second: Output<'a>,
) -> Result<Output<'a>> {
    for (solution, label) in second.solution_pool.solutions() {
        first.solution_pool.add(solution.clone(), label);
    }
    first.update_bounds(&second);
    Ok(first)
}

/// Merge the columns of an LDS solution into a real guillotine solution
/// (upstream `new_solution_callback` of `column_generation_strips_vertical`).
fn merge_vertical_columns<'a>(
    instance: &'a Instance,
    columns: &[(ColumnRef, Value)],
) -> Result<Option<Solution<'a>>> {
    if columns.is_empty() {
        return Ok(None);
    }
    let bin_type = instance.bin_type(0);
    let cut_thickness = instance.parameters().cut_thickness;

    // With the open dimension objective, the model has no row for the width
    // of the bin, so the strips may not fit in it: such solutions are
    // skipped.
    let mut x = instance.x_start(bin_type) - cut_thickness;
    for (column, value) in columns {
        let Some(calls) = strip_calls(column) else {
            continue;
        };
        let strip = replay(instance, calls)?;
        let bin = strip.bin(0);
        for node in &bin.nodes {
            if node.d == 1 && !(node.l == 0 && bin_type.has_soft_left_trim()) {
                let copies = value.round() as Length;
                x += copies * (cut_thickness + node.r - node.l);
                break;
            }
        }
    }
    if x > bin_type.rect.w - bin_type.right_trim {
        return Ok(None);
    }

    let mut calls: Vec<Call> = Vec::new();
    push_add_bin(&mut calls, instance);
    let mut offset: Length = 0;
    for (column, value) in columns {
        let Some(strip_calls) = strip_calls(column) else {
            continue;
        };
        let strip = replay(instance, strip_calls)?;
        let bin = strip.bin(0);
        let copies = value.round() as BinPos;
        for _ in 0..copies {
            let mut first = true;
            let mut w_max: Length = 0;
            for node in &bin.nodes {
                if node.d <= 0 {
                    continue;
                }
                // The waste of the soft left trim, already in the bin.
                if node.d == 1 && node.l == 0 && bin_type.has_soft_left_trim() {
                    continue;
                }
                if node.d == 1 {
                    if !first {
                        break;
                    }
                    first = false;
                    w_max = w_max.max(node.r - node.l);
                }
                if node.d % 2 == 1 {
                    calls.push(Call::Node {
                        depth: node.d,
                        cut_position: offset + node.r,
                    });
                } else {
                    calls.push(Call::Node {
                        depth: node.d,
                        cut_position: node.t,
                    });
                }
                if node.item_type_id >= 0 {
                    calls.push(Call::Item(node.item_type_id));
                }
            }
            offset += w_max + cut_thickness;
        }
    }
    let solution = replay(instance, &calls)?;
    check_feasibility(&solution)?;
    Ok(Some(solution))
}

/// Upstream `solution->extra` cast: the recorded builder calls of a column.
fn strip_calls(column: &ColumnRef) -> Option<&Vec<Call>> {
    column
        .extra
        .as_ref()
        .and_then(|extra| extra.downcast_ref::<Vec<Call>>())
}

/// Recorded LDS callbacks, replayed once the search is over.
#[derive(Default)]
struct LdsSnapshots {
    solutions: Vec<(Vec<(ColumnRef, Value)>, bool)>,
    bounds: Vec<Value>,
}

fn column_generation_strips_vertical<'a>(
    instance: &'a Instance,
    parameters: &ColumnGenerationStripsParameters,
    timer: &Timer,
) -> Result<Output<'a>> {
    let GetModelOutput {
        mut model,
        column_pool,
    } = get_model(instance, parameters, *timer)?;

    let mut output = Output::new(instance);

    // Every generated strip is, on its own, already a complete single-bin
    // solution: consider each of the initially generated ones directly as a
    // candidate solution.
    if instance.objective() == Objective::Knapsack {
        for column in &column_pool {
            update_solution_with_strip(instance, &mut output, column, "V strip")?;
        }
    }

    let mut lds_parameters = LimitedDiscrepancySearchParameters::default();
    lds_parameters.base.column_pool = column_pool;
    lds_parameters.base.verbosity_level = 0;
    lds_parameters.base.time_limit = timer.remaining();
    lds_parameters.base.internal_diving = Activation::Never;
    // Prune the nodes of the top-level search whose column-generation
    // relaxation cannot improve the incumbent. Upstream defaults this to
    // `false`, but the Rust port has no shared `AlgorithmFormatter` "end"
    // boolean to stop the search (including the nested pricing
    // sub-searches) as soon as optimality is proven (see the module
    // documentation), so without pruning the outer tree search would run to
    // exhaustion.
    //
    // Nested pricing sub-searches must *not* use it: their pricing solver is
    // heuristic, and a node's relaxation value is only a valid upper bound
    // once pricing has generated every improving column. A later node can
    // generate a column that makes the LP value grow back above the
    // parent's, so pruning the parent on its relaxation value can discard
    // the subtree where the optimum column lives. That is exactly what hid
    // the width-8 "2x A + 5x C" column of `knapsack_3rvr_min1cut`: the node
    // that generates it was cut with a relaxation value below the incumbent
    // even though a descendant reached profit 226.
    lds_parameters.bound = RECURSION_DEPTH.with(|depth| depth.get()) == 1;
    if !matches!(
        parameters.optimization_mode,
        OptimizationMode::Anytime | OptimizationMode::Exact
    ) {
        lds_parameters.automatic_stop_factor = 4.0;
    }

    let snapshots = Arc::new(Mutex::new(LdsSnapshots::default()));
    {
        let snapshots = snapshots.clone();
        lds_parameters.base.new_solution_callback = Arc::new(move |lds_output| {
            let mut snapshots = snapshots.lock().unwrap();
            snapshots.solutions.push((
                lds_output.solution.columns().to_vec(),
                lds_output.solution.feasible(),
            ));
        });
    }
    {
        let snapshots = snapshots.clone();
        lds_parameters.base.new_bound_callback = Arc::new(move |lds_output| {
            let mut snapshots = snapshots.lock().unwrap();
            snapshots.bounds.push(lds_output.bound);
        });
    }

    let lds_output = limited_discrepancy_search(&mut model, &lds_parameters)?;

    // The strips generated during the search are also complete single-bin
    // solutions.
    if instance.objective() == Objective::Knapsack {
        for column in &lds_output.output.columns {
            update_solution_with_strip(instance, &mut output, column, "V strip")?;
        }
    }

    // Replay the LDS callbacks: merge their columns into real solutions.
    //
    // `lds_parameters` still holds a clone of the `Arc` (inside its
    // callbacks), so `Arc::try_unwrap` would always fail here; take the
    // recorded snapshots out of the mutex instead.
    let snapshots = std::mem::take(&mut *snapshots.lock().unwrap());
    for (columns, feasible) in &snapshots.solutions {
        if !feasible {
            continue;
        }
        if let Some(solution) = merge_vertical_columns(instance, columns)? {
            output
                .solution_pool
                .add(solution, &format!("V n {}", lds_output.number_of_nodes));
        }
    }

    // Bounds.
    if instance.objective() == Objective::Knapsack {
        if lds_output.output.bound == f64::NEG_INFINITY {
            output.is_proven_infeasible = true;
        } else {
            let multiplier_profit =
                largest_power_of_two_lesser_or_equal(instance.largest_item_profit());
            output.knapsack_bound =
                lds_output.output.bound * multiplier_profit + negative_penalty_sum(instance);
        }
    } else if instance.objective() == Objective::OpenDimensionX {
        let multiplier_length =
            largest_power_of_two_lesser_or_equal(instance.bin_type(0).rect.w as f64);
        output.open_dimension_x_bound = (lds_output.output.bound * multiplier_length) as Length;
    }

    output.time = timer.elapsed();
    Ok(output)
}

fn column_generation_strips_horizontal<'a>(
    instance: &'a Instance,
    parameters: &ColumnGenerationStripsParameters,
    timer: &Timer,
) -> Result<Output<'a>> {
    // Build flipped instance.
    let instance_flipper = InstanceFlipper::new(instance)?;
    let flipped_instance = instance_flipper.flipped_instance();

    let flipped_parameters = ColumnGenerationStripsParameters {
        verbosity_level: parameters.verbosity_level,
        ..parameters.clone()
    };
    let flipped_output =
        column_generation_strips_vertical(flipped_instance, &flipped_parameters, timer)?;

    let mut output = Output::new(instance);
    if flipped_output.is_proven_infeasible {
        output.is_proven_infeasible = true;
    }
    if flipped_output.solution_pool.best().feasible() {
        let mut label = flipped_output.solution_pool.best_label().to_string();
        if let Some(first) = label.get_mut(0..1) {
            if first == "V" {
                label.replace_range(0..1, "H");
            }
        }
        let solution = instance_flipper.unflip_solution(flipped_output.solution_pool.best())?;
        check_feasibility(&solution)?;
        output.solution_pool.add(solution, &label);
    }
    // `InstanceFlipper` turns OpenDimensionY into OpenDimensionX (and leaves
    // every other objective untouched), so the bounds must be routed back
    // according to the true (unflipped) objective.
    if instance.objective() == Objective::Knapsack {
        output.knapsack_bound = flipped_output.knapsack_bound;
    } else if instance.objective() == Objective::OpenDimensionX {
        output.open_dimension_x_bound = flipped_output.open_dimension_x_bound;
    } else if instance.objective() == Objective::OpenDimensionY {
        output.open_dimension_y_bound = flipped_output.open_dimension_x_bound;
    }
    output.time = timer.elapsed();
    Ok(output)
}
