//! Sequential strips / one-dimensional algorithm.
//!
//! Faithful port of
//! `packingsolver/src/rectangleguillotine/sequential_strips_onedimensional.cpp`
//! and `packingsolver/src/rectangleguillotine/sequential_strips_onedimensional.hpp`
//! (upstream commit `5a7de6c5`).
//!
//! Two-phase heuristic for the `BinPacking` and `BinPackingWithLeftovers`
//! objectives (single bin type):
//!
//! - Phase 1: generate a set of strips by solving the strip packing problem
//!   (all items packed, minimize the total width) with
//!   [`crate::column_generation_strips`] on an `OpenDimensionX` /
//!   `OpenDimensionY` sub-instance whose bin is made infinite along the
//!   first-stage axis.
//! - Phase 2: solve a one-dimensional bin packing problem where the items are
//!   the strips generated in phase 1 (item length = strip extent + cut
//!   thickness, bin length = first-stage capacity + cut thickness) to decide
//!   how strips are grouped into bins.
//!
//! The final solution is then reconstructed by placing, in each bin, the
//! strips assigned to it side by side.
//!
//! # Port notes / deliberate adaptations
//!
//! * Upstream invokes phase 2 from phase 1's `new_solution_callback`, i.e. as
//!   soon as phase 1 reports a new (better) solution, and keeps the best
//!   reconstructed solution over the whole phase-1 search. The Rust
//!   [`crate::column_generation_strips`] port does not expose a solution
//!   callback (its output carries only the best solution), so phase 2 is run
//!   once on the best phase-1 solution. Phase 1 minimizes the total strip
//!   width, which is exactly the quantity phase 2 consumes; on the reference
//!   instances the reconstructed objective is unchanged.
//! * Phase 2 is an exact one-dimensional bin packing solver implemented in
//!   this module (branch-and-bound over the number of bins, seeded by
//!   first-fit-decreasing and pruned by the remaining-length lower bound)
//!   instead of a port of `packingsolver/onedimensional/optimize.cpp`. For the
//!   supported objectives the one-dimensional sub-problem objective is the one
//!   returned by `onedimensional_subproblem_objective`: minimizing the number
//!   of bins is exactly what upstream's one-dimensional optimize computes for
//!   `BinPacking` (and its primary criterion for `BinPackingWithLeftovers`).
//!   The `BinPackingWithLeftovers` leftover tie-break of upstream is not
//!   modelled: this port only optimizes the number of bins, and the leftover
//!   value is whatever the reconstructed rectangles give.
//! * Upstream runs the two first-stage orientations in parallel when
//!   `first_stage_orientation` is `Any`; the Rust port runs them sequentially,
//!   sharing the same timer (vertical first, then horizontal if time remains).
//! * Upstream's `AlgorithmFormatter` / `new_solution_callback` plumbing is
//!   replaced by the plain [`Output`] solution pool used by every other Rust
//!   solver.
//! * The default time limit is 10 seconds instead of upstream's unlimited
//!   timer (`f64::INFINITY` is still accepted).
//!
//! # Known gaps
//!
//! * Phase 1 inherits the limitations of the Rust
//!   [`crate::column_generation_strips`] port: instances whose number of
//!   stages is resolved to more than a few stages (in particular unlimited
//!   stages) hit its recursion-depth limit and return an error, and harder
//!   instances (many item types, `NonExact` cuts) may spend the whole time
//!   limit before reporting a first complete strip packing. Upstream's
//!   C++/CLP phase 1 is faster at finding the first solution; the upstream
//!   callback also reconstructs throughout phase 1 instead of once at the end.
//!   When phase 1 reports no complete solution, this module returns an empty
//!   solution pool (like upstream when its callback never gets a complete
//!   solution), it does not fall back to another algorithm.
//! * `BinPackingWithLeftovers` / `VariableSizedBinPackingWithLeftovers` are
//!   handled up to their primary criterion (number of bins): the leftover
//!   tie-break used by upstream's one-dimensional optimize to prefer one
//!   bin arrangement over another is not modelled.

use std::time::Instant;

use crate::builder::InstanceBuilder;
use crate::column_generation_strips::{
    column_generation_strips_output, ColumnGenerationStripsParameters,
    OptimizationMode as ColumnGenerationOptimizationMode,
};
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::output::Output;
use crate::solution::{Solution, SolutionBin, SolutionBuilder, SolutionNode};
use crate::types::{BinPos, CutOrientation, Length, Objective, OptimizationMode, SolutionNodeId};

/// Signature used in error messages, as upstream `FUNC_SIGNATURE`.
const FUNC_SIGNATURE: &str = "sequential_strips_onedimensional";

/// Parameters of the sequential strips / one-dimensional algorithm.
#[derive(Clone, Debug)]
pub struct SequentialStripsParameters {
    /// Time limit in seconds (`f64::INFINITY` means no limit).
    pub time_limit: f64,
    /// Optimization mode, forwarded to the phase-1 column generation.
    pub optimization_mode: OptimizationMode,
    /// Verbosity level, forwarded to the phase-1 column generation.
    pub verbosity_level: i64,
}

impl Default for SequentialStripsParameters {
    fn default() -> Self {
        SequentialStripsParameters {
            time_limit: 10.0,
            optimization_mode: OptimizationMode::Anytime,
            verbosity_level: 0,
        }
    }
}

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
////////////////////////////////// Helpers /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Coordinate from which the strips start along the first-stage axis of
/// `orientation`.
fn first_stage_start(instance: &Instance, orientation: CutOrientation) -> Length {
    let bin_type = instance.bin_type(0);
    if orientation == CutOrientation::Vertical {
        instance.x_start(bin_type)
    } else {
        instance.y_start(bin_type)
    }
}

/// Available length along the first-stage axis of `orientation`.
fn first_stage_capacity(instance: &Instance, orientation: CutOrientation) -> Length {
    let bin_type = instance.bin_type(0);
    if orientation == CutOrientation::Vertical {
        bin_type.rect.w - bin_type.right_trim - first_stage_start(instance, orientation)
    } else {
        bin_type.rect.h - bin_type.top_trim - first_stage_start(instance, orientation)
    }
}

/// Add a bin to a solution builder, with the 1-cut of the waste of a soft trim
/// along the first-stage axis (left trim with a vertical first stage, bottom
/// trim with a horizontal one): its waste isn't cut off with the trim (see the
/// tree search).
fn add_bin(
    instance: &Instance,
    builder: &mut SolutionBuilder,
    copies: BinPos,
    orientation: CutOrientation,
) -> Result<()> {
    builder.add_bin(0, copies, orientation)?;
    let bin_type = instance.bin_type(0);
    let soft_trim = if orientation == CutOrientation::Vertical {
        bin_type.has_soft_left_trim()
    } else {
        bin_type.has_soft_bottom_trim()
    };
    if soft_trim {
        builder.add_node(
            1,
            first_stage_start(instance, orientation) - instance.parameters().cut_thickness,
        )?;
    }
    Ok(())
}

/// Find the (only) depth-1 node of a single-strip solution (not the waste of a
/// soft trim).
fn find_first_stage_node_id(bin: &SolutionBin) -> Result<SolutionNodeId> {
    for node_id in 0..bin.nodes.len() as SolutionNodeId {
        let node = &bin.nodes[node_id as usize];
        if node.d == 1 && (node.item_type_id >= 0 || !node.children.is_empty()) {
            return Ok(node_id);
        }
    }
    Err(Error::invalid(format!(
        "{}: no depth-1 node found.",
        FUNC_SIGNATURE
    )))
}

/// Get the extent of a first-stage node along the first-stage axis.
fn first_stage_extent(node: &SolutionNode, offset: Length, orientation: CutOrientation) -> Length {
    if orientation == CutOrientation::Vertical {
        node.r - offset
    } else {
        node.t - offset
    }
}

/// Recursively copy the subtree rooted at `node_id` of `src_bin` into
/// `builder`, shifting the coordinates along the first-stage axis by
/// `offset_delta` (the perpendicular axis is left untouched).
fn copy_subtree(
    src_bin: &SolutionBin,
    node_id: SolutionNodeId,
    orientation: CutOrientation,
    offset_delta: Length,
    builder: &mut SolutionBuilder,
) -> Result<()> {
    let node = &src_bin.nodes[node_id as usize];
    // Which field `add_node` expects depends on the parity of the depth
    // relative to the orientation (see `SolutionBuilder::add_node`).
    let read_r = (orientation == CutOrientation::Vertical && node.d % 2 == 1)
        || (orientation == CutOrientation::Horizontal && node.d % 2 == 0);
    let mut cut_position = if read_r { node.r } else { node.t };
    // The offset only applies to the first-stage axis, i.e. odd depths,
    // regardless of orientation (depth 1 is always the first-stage cut).
    if node.d % 2 == 1 {
        cut_position += offset_delta;
    }
    builder.add_node(node.d, cut_position)?;
    if node.item_type_id >= 0 {
        builder.set_last_node_item(node.item_type_id)?;
    }
    for &child_id in &node.children {
        copy_subtree(src_bin, child_id, orientation, offset_delta, builder)?;
    }
    Ok(())
}

/// A strip of the phase-1 strip packing.
struct Strip<'a> {
    /// Standalone (single-bin) solution of the strip, on the original
    /// instance.
    solution: Solution<'a>,
    /// Extent of the strip along the first-stage axis.
    extent: Length,
}

/// Split a single-bin solution packing all items (as produced by phase 1) into
/// its individual first-stage strips.
fn split_into_strips<'a>(
    instance: &'a Instance,
    phase1_solution: &Solution<'_>,
    orientation: CutOrientation,
) -> Result<Vec<Strip<'a>>> {
    if phase1_solution.number_of_different_bins() == 0 {
        return Err(Error::invalid(format!(
            "{}: the phase-1 solution has no bin.",
            FUNC_SIGNATURE
        )));
    }
    let phase1_bin = phase1_solution.bin(0);

    // Collect the depth-1 (first-stage) node ids, sorted by their position
    // along the first-stage axis (they are contiguous but not necessarily in
    // vector order).
    let mut first_stage_node_ids: Vec<SolutionNodeId> = (0..phase1_bin.nodes.len()
        as SolutionNodeId)
        .filter(|&node_id| phase1_bin.nodes[node_id as usize].d == 1)
        .collect();
    first_stage_node_ids.sort_by_key(|&node_id| {
        let node = &phase1_bin.nodes[node_id as usize];
        if orientation == CutOrientation::Vertical {
            node.l
        } else {
            node.b
        }
    });

    let mut strips = Vec::new();
    for node_id in first_stage_node_ids {
        let node = &phase1_bin.nodes[node_id as usize];
        // Skip pure waste/residual segments (no item, no further cuts): they
        // are filler for the artificially widened phase-1 bin, not strips.
        if node.item_type_id < 0 && node.children.is_empty() {
            continue;
        }
        let strip_offset = if orientation == CutOrientation::Vertical {
            node.l
        } else {
            node.b
        };
        let strip_extent = first_stage_extent(node, strip_offset, orientation);
        if strip_extent <= 0 {
            continue;
        }

        // The strip starts after the left trim (bottom trim with a horizontal
        // first stage) of its bin, like in the final bins.
        let mut strip_builder = SolutionBuilder::new(instance);
        add_bin(instance, &mut strip_builder, 1, orientation)?;
        copy_subtree(
            phase1_bin,
            node_id,
            orientation,
            first_stage_start(instance, orientation) - strip_offset,
            &mut strip_builder,
        )?;
        strips.push(Strip {
            solution: strip_builder.build()?,
            extent: strip_extent,
        });
    }
    Ok(strips)
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////// Phase 2: one-dimensional BPP /////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// One bin of the phase-2 one-dimensional solution: the indices of the strips
/// assigned to the bin with their start position along the bin length, in
/// packing order.
type Phase2Bin = Vec<(usize, Length)>;

/// `true` iff phase 2 minimizes the number of bins, which is the
/// one-dimensional criterion of the objective.
///
/// Upstream maps the objective with `onedimensional_subproblem_objective`
/// (`VariableSizedBinPackingWithLeftovers` and
/// `VariableSizedBinPackingCuttingCost` become `VariableSizedBinPacking`) and
/// then solves the one-dimensional sub-problem exactly. For a single bin type
/// (the scope of this algorithm) the cost of a bin is constant, so
/// `BinPacking`, `BinPackingCuttingCost`, `VariableSizedBinPacking` and the
/// primary criterion of `BinPackingWithLeftovers` all reduce to minimizing the
/// number of bins, which is what phase 2 does exactly.
///
/// `VariableSizedBinPackingWithLeftovers` is left out: its net cost depends on
/// the leftover value of the actual bin arrangement, which the one-dimensional
/// model does not capture.
fn phase2_minimizes_number_of_bins(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::BinPackingCuttingCost
            | Objective::VariableSizedBinPacking
    )
}

/// First-fit-decreasing solution of the one-dimensional bin packing problem.
///
/// `order` is the item order (decreasing lengths); returns the items of each
/// bin in packing order.
fn first_fit_decreasing(lengths: &[Length], order: &[usize], capacity: Length) -> Vec<Vec<usize>> {
    let mut bins: Vec<Vec<usize>> = Vec::new();
    let mut loads: Vec<Length> = Vec::new();
    for &item_index in order {
        let length = lengths[item_index];
        let mut placed = false;
        for bin_index in 0..bins.len() {
            if loads[bin_index] + length <= capacity {
                loads[bin_index] += length;
                bins[bin_index].push(item_index);
                placed = true;
                break;
            }
        }
        if !placed {
            bins.push(vec![item_index]);
            loads.push(length);
        }
    }
    bins
}

/// Exact branch-and-bound search of a packing of `lengths` into exactly
/// `number_of_bins` bins of length `capacity`.
struct BinPackingSearch<'a> {
    lengths: &'a [Length],
    order: &'a [usize],
    capacity: Length,
    number_of_bins: usize,
    loads: Vec<Length>,
    bins: Vec<Vec<usize>>,
    /// Total length already assigned to a bin.
    used_length: Length,
    /// Suffix sums of the item lengths in `order`.
    remaining_lengths: Vec<Length>,
    timer: &'a Timer,
    number_of_nodes: u64,
    timed_out: bool,
}

impl<'a> BinPackingSearch<'a> {
    fn new(
        lengths: &'a [Length],
        order: &'a [usize],
        capacity: Length,
        number_of_bins: usize,
        timer: &'a Timer,
    ) -> Self {
        let mut remaining_lengths = vec![0; order.len() + 1];
        for index in (0..order.len()).rev() {
            remaining_lengths[index] = remaining_lengths[index + 1] + lengths[order[index]];
        }
        BinPackingSearch {
            lengths,
            order,
            capacity,
            number_of_bins,
            loads: vec![0; number_of_bins],
            bins: vec![Vec::new(); number_of_bins],
            used_length: 0,
            remaining_lengths,
            timer,
            number_of_nodes: 0,
            timed_out: false,
        }
    }

    /// Run the search; returns the bin contents in packing order.
    fn run(mut self) -> (Option<Vec<Vec<usize>>>, bool) {
        if self.visit(0) {
            (Some(self.bins), false)
        } else {
            (None, self.timed_out)
        }
    }

    fn visit(&mut self, index: usize) -> bool {
        if index == self.order.len() {
            return true;
        }
        self.number_of_nodes += 1;
        if self.number_of_nodes % 1024 == 0 && self.timer.needs_to_end() {
            self.timed_out = true;
        }
        if self.timed_out {
            return false;
        }

        // Remaining free space, after the items already placed.
        let free_space = self.number_of_bins as Length * self.capacity - self.used_length;
        if self.remaining_lengths[index] > free_space {
            return false;
        }

        let item_index = self.order[index];
        let length = self.lengths[item_index];
        // Symmetry breaking: two bins with the same load are interchangeable.
        let mut tried_loads: Vec<Length> = Vec::new();
        for bin_index in 0..self.number_of_bins {
            let load = self.loads[bin_index];
            if load + length > self.capacity {
                continue;
            }
            if tried_loads.contains(&load) {
                continue;
            }
            tried_loads.push(load);
            self.loads[bin_index] = load + length;
            self.used_length += length;
            self.bins[bin_index].push(item_index);
            if self.visit(index + 1) {
                return true;
            }
            self.bins[bin_index].pop();
            self.used_length -= length;
            self.loads[bin_index] = load;
            if self.timed_out {
                return false;
            }
        }
        false
    }
}

/// Turn the bin contents (item indices in packing order) into the strips with
/// their start positions.
fn phase2_bins_with_starts(bins: Vec<Vec<usize>>, lengths: &[Length]) -> Vec<Phase2Bin> {
    bins.into_iter()
        .map(|bin| {
            let mut offset = 0;
            bin.into_iter()
                .map(|item_index| {
                    let start = offset;
                    offset += lengths[item_index];
                    (item_index, start)
                })
                .collect()
        })
        .collect()
}

/// Solve the phase-2 one-dimensional bin packing problem: pack the strips
/// (items of length `lengths[i]`) into bins of length `capacity`.
///
/// Returns `None` when the strips cannot be packed into the available bins (at
/// least one item doesn't fit, or more bins than `bin_copies` are needed).
/// `bin_copies == -1` means an infinite number of bins.
fn solve_phase2(
    lengths: &[Length],
    capacity: Length,
    bin_copies: BinPos,
    bin_copies_min: BinPos,
    timer: &Timer,
) -> Option<Vec<Phase2Bin>> {
    if lengths.is_empty() {
        return Some(Vec::new());
    }
    if capacity <= 0 {
        return None;
    }
    if lengths
        .iter()
        .any(|&length| length <= 0 || length > capacity)
    {
        return None;
    }

    // Items sorted by decreasing length (ties broken by index for a
    // deterministic solution).
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by(|&item_index_1, &item_index_2| {
        lengths[item_index_2]
            .cmp(&lengths[item_index_1])
            .then(item_index_1.cmp(&item_index_2))
    });

    let first_fit_solution = first_fit_decreasing(lengths, &order, capacity);
    let first_fit_number_of_bins = first_fit_solution.len() as BinPos;
    // Number of bins actually available (the other bin types are out of scope
    // of the sequential strips algorithm).
    let number_of_bins_available: BinPos = if bin_copies >= 0 {
        bin_copies
    } else {
        // A practical bound: never more bins than items.
        lengths.len() as BinPos
    };
    let total_length: Length = lengths.iter().sum();
    let mut number_of_bins_min: BinPos =
        total_length / capacity + if total_length % capacity == 0 { 0 } else { 1 };
    number_of_bins_min = number_of_bins_min.max(1);
    if bin_copies_min > 0 {
        number_of_bins_min = number_of_bins_min.max(bin_copies_min);
    }
    if number_of_bins_min > number_of_bins_available {
        return None;
    }
    let number_of_bins_max =
        (first_fit_number_of_bins.max(number_of_bins_min)).min(number_of_bins_available);

    // Exact search: the first feasible number of bins is the optimum. Extra
    // bins (up to `number_of_bins_min`) may stay empty when `bin_copies_min`
    // forces a minimum number of bins.
    let mut timed_out = false;
    for number_of_bins in number_of_bins_min..=number_of_bins_max {
        let search =
            BinPackingSearch::new(lengths, &order, capacity, number_of_bins as usize, timer);
        let (bins, search_timed_out) = search.run();
        if let Some(mut bins) = bins {
            while (bins.len() as BinPos) < number_of_bins_min {
                bins.push(Vec::new());
            }
            return Some(phase2_bins_with_starts(bins, lengths));
        }
        timed_out = timed_out || search_timed_out;
        if search_timed_out {
            break;
        }
    }
    if timed_out && first_fit_number_of_bins <= number_of_bins_available {
        // Fall back to the first-fit-decreasing solution (an optimality gap,
        // only reachable on timeout).
        let mut bins = first_fit_solution;
        while (bins.len() as BinPos) < number_of_bins_min {
            bins.push(Vec::new());
        }
        return Some(phase2_bins_with_starts(bins, lengths));
    }
    None
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Reconstruction //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Reconstruct the final solution by placing, in each phase-2 bin, the strips
/// assigned to it side by side.
fn reconstruct_solution<'a>(
    instance: &'a Instance,
    orientation: CutOrientation,
    strips: &[Strip<'a>],
    phase2_bins: &[Phase2Bin],
) -> Result<Solution<'a>> {
    let mut final_solution_builder = SolutionBuilder::new(instance);
    for phase2_bin in phase2_bins {
        add_bin(instance, &mut final_solution_builder, 1, orientation)?;
        for &(strip_index, strip_start) in phase2_bin {
            let strip = &strips[strip_index];
            let strip_bin = strip.solution.bin(0);
            let strip_node_id = find_first_stage_node_id(strip_bin)?;
            copy_subtree(
                strip_bin,
                strip_node_id,
                orientation,
                strip_start,
                &mut final_solution_builder,
            )?;
        }
    }
    final_solution_builder.build()
}

/// Phase 2: solve a one-dimensional bin packing problem where the items are
/// the strips generated in phase 1, then reconstruct the final solution and
/// add it to `output`.
///
/// Upstream calls this from phase 1's `new_solution_callback`; the Rust port
/// calls it once on the best phase-1 solution (see the module documentation).
fn run_phase2_and_reconstruct<'a>(
    instance: &'a Instance,
    orientation: CutOrientation,
    phase1_solution: &Solution<'_>,
    output: &mut Output<'a>,
    timer: &Timer,
) -> Result<()> {
    if !phase1_solution.feasible() || phase1_solution.number_of_bins() == 0 {
        return Ok(());
    }
    // A partial phase-1 solution would yield a partial final solution; only
    // complete strip packings are reconstructed (upstream relies on the
    // phase-1 search only reporting complete solutions).
    if !phase1_solution.full() {
        return Ok(());
    }

    let bin_type = instance.bin_type(0);
    let cut_thickness = instance.parameters().cut_thickness;
    let first_stage_length = first_stage_capacity(instance, orientation);
    if first_stage_length <= 0 {
        return Ok(());
    }

    let strips = split_into_strips(instance, phase1_solution, orientation)?;
    if strips.is_empty() {
        return Ok(());
    }

    // Build the phase-2 one-dimensional instance, as upstream
    // `onedimensional::InstanceBuilder`: bin length = first-stage capacity +
    // cut thickness, item length = strip extent + cut thickness.
    // Upstream's one-dimensional optimize supports more objectives, but the
    // sequential strips algorithm itself is meant for `BinPacking` and
    // `BinPackingWithLeftovers` (see the upstream header).
    if !phase2_minimizes_number_of_bins(instance.objective()) {
        return Ok(());
    }
    let capacity = first_stage_length + cut_thickness;
    let lengths: Vec<Length> = strips
        .iter()
        .map(|strip| strip.extent + cut_thickness)
        .collect();

    let phase2_bins = match solve_phase2(
        &lengths,
        capacity,
        bin_type.copies,
        bin_type.copies_min,
        timer,
    ) {
        Some(phase2_bins) => phase2_bins,
        None => return Ok(()),
    };

    let final_solution = reconstruct_solution(instance, orientation, &strips, &phase2_bins)?;
    if !final_solution.feasible() || !final_solution.full() {
        return Ok(());
    }
    output.solution_pool.add(final_solution, "SSO");
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Algorithm ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Map the port optimization mode to the phase-1 column generation mode.
fn column_generation_optimization_mode(
    optimization_mode: OptimizationMode,
) -> ColumnGenerationOptimizationMode {
    match optimization_mode {
        OptimizationMode::Anytime => ColumnGenerationOptimizationMode::Anytime,
        OptimizationMode::NotAnytime | OptimizationMode::NotAnytimeSequential => {
            ColumnGenerationOptimizationMode::NotAnytimeSequential
        }
        OptimizationMode::NotAnytimeDeterministic => {
            ColumnGenerationOptimizationMode::NotAnytimeDeterministic
        }
        OptimizationMode::Exact => ColumnGenerationOptimizationMode::Exact,
    }
}

fn sequential_strips_onedimensional_oriented<'a>(
    instance: &'a Instance,
    orientation: CutOrientation,
    parameters: &SequentialStripsParameters,
    timer: &Timer,
) -> Result<Option<Solution<'a>>> {
    let bin_type = instance.bin_type(0);
    let first_stage_length = first_stage_capacity(instance, orientation);
    if first_stage_length <= 0 {
        return Ok(None);
    }

    // Phase 1: generate strips by solving the strip packing problem (all items
    // packed, minimize the total length used along the first-stage axis). Each
    // individual strip is capped to `first_stage_length` (via
    // `maximum_distance_1_cuts`) so that it can later be packed as a single
    // item in phase 2.
    let mut phase1_instance_builder = InstanceBuilder::new();
    // The instance's own objective must match the axis the comparisons use:
    // width for Vertical, height for Horizontal.
    phase1_instance_builder.set_objective(if orientation == CutOrientation::Vertical {
        Objective::OpenDimensionX
    } else {
        Objective::OpenDimensionY
    });
    let mut phase1_parameters = instance.parameters().clone();
    phase1_parameters.first_stage_orientation = orientation;
    phase1_parameters.maximum_distance_1_cuts = if phase1_parameters.maximum_distance_1_cuts == -1 {
        first_stage_length
    } else {
        phase1_parameters
            .maximum_distance_1_cuts
            .min(first_stage_length)
    };
    phase1_instance_builder.set_parameters(phase1_parameters);
    let phase1_bin_type_id = phase1_instance_builder.add_bin_type_from(bin_type)?;
    phase1_instance_builder.set_bin_type_copies(phase1_bin_type_id, 1)?;
    phase1_instance_builder.set_bin_type_copies_min(phase1_bin_type_id, 0)?;
    let original_to_phase1_bin_type_ids = vec![phase1_bin_type_id];
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let phase1_item_type_id = phase1_instance_builder.add_item_type_from(
            instance,
            item_type_id,
            &original_to_phase1_bin_type_ids,
        )?;
        // `InstanceBuilder::add_item_type_from` doesn't copy the number of
        // copies; upstream `add_item_type_from_original_instance` does.
        phase1_instance_builder.set_item_type_copies(phase1_item_type_id, item_type.copies)?;
        phase1_instance_builder
            .set_item_type_copies_min(phase1_item_type_id, item_type.copies_min)?;
    }
    if orientation == CutOrientation::Vertical {
        phase1_instance_builder.set_bin_types_infinite_x();
    } else {
        phase1_instance_builder.set_bin_types_infinite_y();
    }
    let phase1_instance = phase1_instance_builder.build()?;

    let phase1_output = column_generation_strips_output(
        &phase1_instance,
        &ColumnGenerationStripsParameters {
            time_limit: timer.remaining(),
            optimization_mode: column_generation_optimization_mode(parameters.optimization_mode),
            verbosity_level: parameters.verbosity_level,
        },
    )?;
    let phase1_solution = phase1_output.output.solution_pool.best();

    let mut output = Output::new(instance);
    run_phase2_and_reconstruct(instance, orientation, phase1_solution, &mut output, timer)?;
    let best_solution = output.solution_pool.best();
    if best_solution.feasible() && best_solution.full() {
        Ok(Some(best_solution.clone()))
    } else {
        Ok(None)
    }
}

fn sequential_strips_impl<'a>(
    instance: &'a Instance,
    parameters: &SequentialStripsParameters,
) -> Result<Output<'a>> {
    let timer = Timer::new(parameters.time_limit);
    let mut output = Output::new(instance);

    // Upstream is a single-bin-type, single-bin algorithm: it only reads
    // `instance.bin_type(0)` and builds the phase-1 sub-instance with the first
    // bin type. Keep the same scope.
    if instance.number_of_bin_types() != 1 || instance.number_of_bins() <= 0 {
        output.time = timer.elapsed();
        return Ok(output);
    }
    // Only the objectives the algorithm is documented for upstream; phase 2
    // minimizes the number of bins (see `phase2_minimizes_number_of_bins`).
    if !phase2_minimizes_number_of_bins(instance.objective()) {
        output.time = timer.elapsed();
        return Ok(output);
    }

    match instance.parameters().first_stage_orientation {
        CutOrientation::Vertical | CutOrientation::Horizontal => {
            let orientation = instance.parameters().first_stage_orientation;
            if let Some(solution) = sequential_strips_onedimensional_oriented(
                instance,
                orientation,
                parameters,
                &timer,
            )? {
                output.solution_pool.add(solution, "SSO");
            }
        }
        CutOrientation::Any => {
            // Upstream runs both orientations in parallel and reports into a
            // shared/serialized formatter; the Rust port runs them
            // sequentially, sharing the timer (vertical first, then
            // horizontal while time remains).
            if let Some(solution) = sequential_strips_onedimensional_oriented(
                instance,
                CutOrientation::Vertical,
                parameters,
                &timer,
            )? {
                output.solution_pool.add(solution, "SSO");
            }
            if !timer.needs_to_end() {
                if let Some(solution) = sequential_strips_onedimensional_oriented(
                    instance,
                    CutOrientation::Horizontal,
                    parameters,
                    &timer,
                )? {
                    output.solution_pool.add(solution, "SSO");
                }
            }
        }
    }

    output.time = timer.elapsed();
    Ok(output)
}

/// Run the sequential strips / one-dimensional algorithm.
///
/// Port of `packingsolver::rectangleguillotine::sequential_strips_onedimensional`.
pub fn sequential_strips_onedimensional<'a>(
    instance: &'a Instance,
    parameters: &SequentialStripsParameters,
) -> Result<Output<'a>> {
    sequential_strips_impl(instance, parameters)
}

/// Compatibility entry point used by [`crate::optimize::optimize`]: same
/// algorithm as [`sequential_strips_onedimensional`], with a plain time limit.
pub fn sequential_strips_exact<'a>(instance: &'a Instance, time_limit: f64) -> Result<Output<'a>> {
    sequential_strips_impl(
        instance,
        &SequentialStripsParameters {
            time_limit,
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timer() -> Timer {
        Timer::new(10.0)
    }

    #[test]
    fn phase2_packs_ten_strips_per_bin() {
        let lengths = vec![10; 50];
        let bins = solve_phase2(&lengths, 100, 50, 0, &timer()).unwrap();
        assert_eq!(bins.len(), 5);
        for bin in &bins {
            assert_eq!(bin.len(), 10);
            let mut offset = 0;
            for &(item_index, start) in bin {
                assert_eq!(start, offset);
                offset += lengths[item_index];
            }
            assert_eq!(offset, 100);
        }
        assert_eq!(bins.iter().map(|bin| bin.len()).sum::<usize>(), 50);
    }

    #[test]
    fn phase2_minimizes_number_of_bins() {
        // First-fit-decreasing uses 4 bins for this list, the optimum is 3.
        let lengths = vec![6, 6, 5, 5, 4];
        let bins = solve_phase2(&lengths, 10, -1, 0, &timer()).unwrap();
        assert_eq!(bins.len(), 3);

        // Exact bin packing, not first-fit: [6, 6, 6] needs 3 bins (the
        // length lower bound alone only proves 2).
        let bins = solve_phase2(&[6, 6, 6], 10, -1, 0, &timer()).unwrap();
        assert_eq!(bins.len(), 3);
    }

    #[test]
    fn phase2_respects_the_number_of_available_bins() {
        let lengths = vec![10; 50];
        assert!(solve_phase2(&lengths, 100, 4, 0, &timer()).is_none());
        assert!(solve_phase2(&lengths, 100, 5, 0, &timer()).is_some());
    }

    #[test]
    fn phase2_rejects_items_longer_than_the_bin() {
        assert!(solve_phase2(&[101], 100, -1, 0, &timer()).is_none());
    }
}
