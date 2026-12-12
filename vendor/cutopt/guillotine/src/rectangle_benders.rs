//! Benders decomposition data types and helpers of the `rectangle` problem.
//!
//! Partial port of `packingsolver/src/rectangle/benders_decomposition.{hpp,
//! cpp}`, phase F7.2 of the Benders port: only the data types and the helpers
//! which the Benders decomposition of the guillotine problem needs. The
//! decomposition driver, the dual-feasible-function cuts, the
//! incompatible-triplet cuts, the no-good cuts and their lifting are ported in
//! later phases (F7.3-F7.7).
//!
//! Ported here:
//! - [`ResourceCut`] (`benders_decomposition.hpp:28-32`);
//! - [`threshold_schedule`] (`benders_decomposition.hpp:34-44` and
//!   `benders_decomposition.cpp:728-733`);
//! - [`BendersDecompositionParameters`] (`benders_decomposition.hpp:139-230`);
//! - [`lift_no_good_cut`] (`benders_decomposition.hpp:230-286` and
//!   `benders_decomposition.cpp:735-831`), the sequential Balas/Wolsey lifting
//!   of a no-good cut, using the bar relaxation as the 2D knapsack solver (see
//!   its own documentation for the fidelity notes).
//!
//! Not ported yet (deliberate gaps of this phase):
//! - `BendersDecompositionOutput`: its fields are counters and timings which
//!   only make sense once the driver exists (F7.3+), and the crate has no
//!   `rectangle` algorithm output yet;
//! - the solver names of the upstream parameters (`mathoptsolverscmake::
//!   SolverName` and `columngenerationsolver::SolverName`): the Rust port does
//!   not depend on those solver crates;
//! - the base `optimizationtools::Parameters` fields: only the time limit,
//!   flattened as [`BendersDecompositionParameters::time_limit`] like in the
//!   other Rust parameter structs, is kept.

use crate::rectangle::{BinTypeId, Instance, ItemTypeId};
use crate::types::{Counter, ItemPos, NodeId, OptimizationMode};

#[cfg(feature = "lp")]
use std::time::Instant;

#[cfg(feature = "lp")]
use crate::rectangle::{InstanceBuilder, Objective};
#[cfg(feature = "lp")]
use crate::rectangle_bar_relaxation::{bar_relaxation, BarRelaxationParameters};

/// A cut (dual-feasible-function cut, no-good cut, pairwise-incompatibility
/// cut, or triplet-incompatibility cut) turned into a onedimensional resource
/// on a specific bin type.
///
/// A per-item-type consumption is a per-copy schedule (see
/// [`crate::types::Resource::item_consumptions`]), not a single scalar: a
/// dual-feasible-function cut is a plain linear inequality on item counts, so
/// a uniform (length-1) schedule is exact for it; a no-good cut,
/// pairwise-incompatibility cut, or triplet-incompatibility cut instead needs
/// "at least N copies of this item type", which a uniform per-unit consumption
/// cannot express (it would only cap the *combined* total of the item types
/// involved, wrongly excluding unrelated combinations using more of one item
/// type and none of another) - achieved exactly via [`threshold_schedule`].
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceCut {
    /// Capacity of the resource created by the cut.
    pub capacity: f64,
    /// Per item type (`ItemTypeId`) in the cut, the per-copy consumption
    /// schedule.
    pub consumption: Vec<(ItemTypeId, Vec<f64>)>,
}

/// Per-copy consumption schedule making an item type's contribution to a
/// resource's total equal to `min(count, threshold)`: `threshold` ones
/// followed by a single trailing zero.
///
/// Contribution keeps growing only while `count < threshold`, and never grows
/// past it - so summing this schedule's contribution over every item type in a
/// selection, and setting the resource's capacity to `(sum of thresholds) - 1`,
/// forbids exactly the selection (and any selection using at least as many
/// copies of every item type in it), without excluding anything else.
///
/// Port of `threshold_schedule` (`benders_decomposition.cpp:728-733`). A
/// negative threshold, which upstream would turn into an invalid vector size,
/// is clamped to `0` here (the schedule is then just the trailing zero).
pub fn threshold_schedule(threshold: ItemPos) -> Vec<f64> {
    let mut schedule = vec![1.0; threshold.max(0) as usize];
    schedule.push(0.0);
    schedule
}

/// Parameters of the Benders decomposition of the `rectangle` problem.
///
/// Port of `rectangle::BendersDecompositionParameters`
/// (`benders_decomposition.hpp:139-230`). See the module documentation for the
/// fields which are not ported.
#[derive(Clone, Debug, PartialEq)]
pub struct BendersDecompositionParameters {
    /// Maximum total running time of the decomposition, in seconds.
    ///
    /// Flattened from the timer of the upstream base
    /// `optimizationtools::Parameters` (not part of upstream's own field list),
    /// like in the other Rust parameter structs of the crate.
    pub time_limit: f64,

    /// Optimization mode.
    pub optimization_mode: OptimizationMode,

    /// Use the tree search algorithm to solve the master problem.
    ///
    /// If neither `master_problem_use_tree_search` nor
    /// `master_problem_use_milp_assignment` is set, the algorithms solving the
    /// master problem are selected automatically.
    pub master_problem_use_tree_search: bool,

    /// Use the MILP assignment algorithm to solve the master problem.
    pub master_problem_use_milp_assignment: bool,

    /// Use the contiguity-master Benders decomposition to solve the
    /// feasibility subproblems.
    ///
    /// If neither this nor `subproblem_use_tree_search_packing_classes` is set,
    /// the algorithms solving the subproblems are selected automatically.
    /// Otherwise, the subproblems are solved by the tree search, to find the
    /// packings of the feasible subproblems, and by the selected algorithms.
    pub subproblem_use_benders_decomposition_contiguity: bool,

    /// Use the tree search on packing classes to solve the feasibility
    /// subproblems; see `subproblem_use_benders_decomposition_contiguity`.
    pub subproblem_use_tree_search_packing_classes: bool,

    /// Maximum number of iterations, in non-`Anytime` optimization modes only
    /// (`-1`: unlimited). `Anytime` mode instead relies on the timer (or full
    /// convergence, i.e. every bin of the master's candidate found
    /// geometrically feasible) to stop, since it is expected to keep improving
    /// for as long as it is given to run.
    pub not_anytime_maximum_number_of_iterations: Counter,

    /// Maximum number of iterations that actually solve at least one
    /// feasibility subproblem, in non-`Anytime` optimization modes only (`-1`:
    /// unlimited). Unlike `not_anytime_maximum_number_of_iterations`, an
    /// iteration whose master candidate is cut by a dual-feasible-function
    /// inequality before any subproblem is solved doesn't count towards this
    /// limit, since it never actually pays for a subproblem solve.
    pub not_anytime_maximum_number_of_subproblem_solves: Counter,

    /// Size of the queue for the knapsack subproblem.
    pub subproblem_queue_size: NodeId,

    /// Maximum number of minimal-infeasible-subset no-good cuts to generate per
    /// infeasible bin found; bounds how much the search for additional cuts can
    /// cost per Benders iteration.
    pub maximum_number_of_no_good_cuts_per_bin: Counter,
}

impl Default for BendersDecompositionParameters {
    fn default() -> Self {
        BendersDecompositionParameters {
            time_limit: 10.0,
            optimization_mode: OptimizationMode::Anytime,
            master_problem_use_tree_search: false,
            master_problem_use_milp_assignment: false,
            subproblem_use_benders_decomposition_contiguity: false,
            subproblem_use_tree_search_packing_classes: false,
            not_anytime_maximum_number_of_iterations: -1,
            not_anytime_maximum_number_of_subproblem_solves: 100,
            subproblem_queue_size: 512,
            maximum_number_of_no_good_cuts_per_bin: 8,
        }
    }
}

/// Lift a no-good cut via the sequential lifting procedure of Balas (1975) and
/// Wolsey (1975), as adapted by Côté, Haouari & Iori (2021), Section 7.3
/// ("Lifting the Cut", their Algorithm 2).
///
/// Starting from `S := C` (the original cut's item types, each worth profit 1
/// per copy up to its threshold), every item type which is not already in the
/// cut is visited in id order, and the number of "covering units" it is worth
/// is computed by solving a 2D knapsack that forces one copy of it into the bin
/// alongside the best achievable selection from `S`. The paper solves that
/// knapsack exactly (2D-KP); this uses the bar relaxation
/// ([`crate::rectangle_bar_relaxation::bar_relaxation`], Scheithauer 1999)
/// instead, the same substitution the paper itself makes for the same reason
/// (2D-KP is NP-hard, the bar relaxation is not) via its "2D-UKP".
///
/// Concretely, for candidate `j*`: let `cover_size` be `|C|` in the paper's own
/// notation - the *original* cover's size, a fixed constant for the whole
/// procedure, never updated as more items get lifted (only `S` itself grows -
/// see `cover_size`'s own comment below for why getting this backwards is a
/// real, previously-shipped bug: it compounds without bound). Solve a Knapsack
/// instance on this bin type with every item type in `S` at its tracked
/// `(copies, profit)` - profit 1 per copy for the original cut's items, or a
/// lifted item's own coefficient for exactly 1 copy (see below) - plus `j*`
/// forced into exactly 1 copy via `copies_min` (a hard bound, not a profit
/// incentive: the bar relaxation is only a linear relaxation, so a sufficiently
/// high profit only guarantees that `j*` wins the *aggregate* trade-off against
/// everything `S` could contribute in total - it says nothing about the
/// *marginal*, per-unit-of-shared-capacity trade-off the LP actually optimizes
/// over, which a single very dense item already in `S`, e.g. a previously
/// lifted one with a large coefficient on a small footprint, could still win,
/// leaving `j*` selected fractionally below 1 - so `copies_min` is the only
/// mechanism that actually guarantees `j*`'s quantity reaches 1 at the
/// optimum), at profit 0 (`j*`'s own real profit is irrelevant here - only
/// `S`'s achievable profit alongside its forced presence matters). The reported
/// bound is then exactly `S`'s contribution alongside that forced copy - a
/// valid (since the bar relaxation is itself a relaxation) upper bound on the
/// exact 2D-KP value the paper calls for. The lift coefficient is then
/// `alpha = max(0, cover_size - 1 - that bound)`, floored to the nearest
/// integer below it (never above: the true, exact-2D-KP-based coefficient is
/// itself an integer at least as large as any valid upper-bound-based estimate
/// of it, so rounding down can only make this estimate more conservative, never
/// unsound). If `alpha > 0`, `j*` joins `S` - contributing exactly 1 copy at
/// profit `alpha` to every future candidate's knapsack (not `alpha` copies at
/// profit 1: unlike the original cut's items, which really do represent that
/// many physical units, `j*` is a single physical item whose *equivalent
/// covering worth* happens to be `alpha`) - and is appended to the same, single
/// cut being built: its first copy consumes `alpha` and its other copies
/// nothing, so that its row contribution is `alpha` as soon as it is in the bin
/// (a [`threshold_schedule`] of `alpha` would instead only reach `alpha` with
/// `alpha` copies of it).
///
/// Unlike a purely geometric domination check (fits within the footprint of
/// some subset of `S`, therefore forces at least that much room), this needs no
/// notion of "dominates": the relaxation bound already accounts for every item
/// type in `S` at once, so nothing here is unsound the way merging several
/// independently-computed dominators into one shared row would be. It also
/// generalizes cleanly to non-geometric infeasibility (e.g. a weight or
/// axle-load limit the original cut's infeasibility proof actually turned on):
/// the bar relaxation is a valid upper bound on the exact 2D knapsack value
/// regardless of which other constraints made `C` infeasible in the first
/// place, since dropping constraints from a relaxation can only raise that
/// bound, never lower it below the truth.
///
/// # Fidelity notes
///
/// Behaviour-preserving deviations from `benders_decomposition.cpp:735-831`:
/// - the shared upstream timer is a plain `time_limit` here (the Rust port has
///   no `optimizationtools::Timer` in [`BendersDecompositionParameters`]): the
///   budget is measured from the entry of this call, and the remaining time is
///   forwarded to every bar-relaxation call. A non-finite time limit means "no
///   limit". A caller which owns a global deadline (e.g. the decomposition
///   driver, whose timer upstream *shares* with this function) must therefore
///   pass its **remaining** time in `parameters.time_limit`, not the total one;
/// - [`BarRelaxationParameters`] only exposes the time limit and the verbosity
///   level in this crate (no LP solver name nor optimization mode, HiGHS being
///   the only LP solver), so those upstream fields are simply not set;
/// - the sub-instance's bin type copies and copies-minimum are set in the order
///   `copies_min` then `copies` instead of upstream's `copies` then
///   `copies_min`: the Rust setters validate `copies_min <= copies` like
///   upstream's, and `add_bin_type_from` copies the original bin type's
///   `copies_min`, so the upstream order would reject a bin type whose original
///   `copies_min` is greater than 1. The final state (1 copy, minimum 0) is
///   identical;
/// - the cut is expected to be a no-good cut, i.e. every consumption must be a
///   [`threshold_schedule`] of at least one copy: invalid item type ids, empty
///   schedules and thresholds smaller than 1 are rejected with an `assert!`
///   standing in for upstream's `std::invalid_argument` (upstream would throw
///   from `InstanceBuilder::set_item_type_copies`, or index out of bounds for
///   an invalid item type id);
/// - if the bar relaxation reports a non-finite bound, lifting stops and the
///   cut built so far is returned. Upstream would carry that bound into a
///   floating-point-to-integer cast (undefined behaviour); the non-finite
///   bound only happens when the sub-instance relaxation is proven infeasible,
///   which the fit check and the forced candidate make unreachable.
///
/// Without the `lp` feature the bar relaxation (backed by HiGHS) is not
/// available: the function then returns the original cut unchanged. This is
/// sound (the original no-good cut remains valid) but weaker than the lifted
/// one.
#[cfg(feature = "lp")]
pub fn lift_no_good_cut(
    original_cut: &ResourceCut,
    instance: &Instance,
    bin_type_id: BinTypeId,
    parameters: &BendersDecompositionParameters,
) -> ResourceCut {
    /// An item type of the lifted subset `S`, with the number of copies it may
    /// contribute and the profit of each of them.
    struct SEntry {
        item_type_id: ItemTypeId,
        copies: ItemPos,
        profit: f64,
    }

    let number_of_item_types = instance.number_of_item_types();
    assert!(
        bin_type_id >= 0 && bin_type_id < instance.number_of_bin_types(),
        "rectangle::lift_no_good_cut: invalid 'bin_type_id'; bin_type_id: {}; \
         number of bin types: {}.",
        bin_type_id,
        instance.number_of_bin_types()
    );

    let mut in_cut = vec![false; number_of_item_types as usize];
    let mut s_entries: Vec<SEntry> = Vec::new();
    // '|C|' in the paper's own notation: the *original* cover's size, fixed for
    // the whole procedure - every candidate's alpha is measured against this
    // same constant, never against a running total that includes previously
    // lifted coefficients (Algorithm 2 always computes
    // 'alpha_j* := |C| - 1 - z(2D-KP(S, j*))', with '|C| - 1' unchanged
    // throughout the 'for each j*' loop; only 'S' itself grows). Getting this
    // wrong by re-deriving it from a growing running total instead compounds: a
    // larger total inflates the next alpha, which inflates the total further,
    // without bound.
    let cover_size = original_cut.capacity + 1.0;
    for (item_type_id, schedule) in &original_cut.consumption {
        assert!(
            *item_type_id >= 0 && *item_type_id < number_of_item_types,
            "rectangle::lift_no_good_cut: invalid item type id {} in the cut; \
             number of item types: {}.",
            item_type_id,
            number_of_item_types
        );
        assert!(
            !schedule.is_empty(),
            "rectangle::lift_no_good_cut: empty consumption schedule for item type {}.",
            item_type_id
        );
        let threshold = schedule.len() as ItemPos - 1;
        assert!(
            threshold >= 1,
            "rectangle::lift_no_good_cut: a no-good cut's consumption schedule must be a \
             'threshold_schedule' of at least one copy; item type {} has a schedule of \
             length {} (threshold {}).",
            item_type_id,
            schedule.len(),
            threshold
        );
        s_entries.push(SEntry {
            item_type_id: *item_type_id,
            copies: threshold,
            profit: 1.0,
        });
        in_cut[*item_type_id as usize] = true;
    }

    let mut lifted_cut = original_cut.clone();
    let timer = Timer::new(parameters.time_limit);
    for candidate_id in 0..number_of_item_types {
        if in_cut[candidate_id as usize] {
            continue;
        }
        if !instance.item_type_fits_bin_type(candidate_id, bin_type_id) {
            continue;
        }
        if timer.needs_to_end() {
            break;
        }

        let mut sub_instance_builder = InstanceBuilder::new();
        sub_instance_builder.set_objective(Objective::Knapsack);
        sub_instance_builder.set_parameters(instance.parameters().clone());
        let sub_bin_type_id = sub_instance_builder
            .add_bin_type_from(instance.bin_type(bin_type_id))
            .expect(
                "rectangle::lift_no_good_cut: failed to copy the bin type into the sub-instance",
            );
        // See the fidelity notes: 'copies_min' first, then 'copies'.
        sub_instance_builder
            .set_bin_type_copies_min(sub_bin_type_id, 0)
            .expect("rectangle::lift_no_good_cut: failed to set the sub-instance bin copies_min");
        sub_instance_builder
            .set_bin_type_copies(sub_bin_type_id, 1)
            .expect("rectangle::lift_no_good_cut: failed to set the sub-instance bin copies");
        let mut original_to_sub_bin_type_ids = vec![-1; instance.number_of_bin_types() as usize];
        original_to_sub_bin_type_ids[bin_type_id as usize] = sub_bin_type_id;
        for s_entry in &s_entries {
            let sub_item_type_id = sub_instance_builder
                .add_item_type_from(
                    instance,
                    s_entry.item_type_id,
                    &original_to_sub_bin_type_ids,
                )
                .expect("rectangle::lift_no_good_cut: failed to copy an item type into the sub-instance");
            sub_instance_builder
                .set_item_type_profit(sub_item_type_id, s_entry.profit)
                .expect("rectangle::lift_no_good_cut: failed to set a sub-instance item profit");
            sub_instance_builder
                .set_item_type_copies(sub_item_type_id, s_entry.copies)
                .expect("rectangle::lift_no_good_cut: failed to set a sub-instance item copies");
        }
        // j* forced into exactly 1 copy via 'copies_min', at profit 0 (see the
        // function documentation for why a profit incentive cannot substitute
        // for this).
        let sub_candidate_id = sub_instance_builder
            .add_item_type_from(instance, candidate_id, &original_to_sub_bin_type_ids)
            .expect(
                "rectangle::lift_no_good_cut: failed to copy the candidate into the sub-instance",
            );
        sub_instance_builder
            .set_item_type_profit(sub_candidate_id, 0.0)
            .expect("rectangle::lift_no_good_cut: failed to set the sub-instance candidate profit");
        sub_instance_builder
            .set_item_type_copies(sub_candidate_id, 1)
            .expect("rectangle::lift_no_good_cut: failed to set the sub-instance candidate copies");
        sub_instance_builder
            .set_item_type_copies_min(sub_candidate_id, 1)
            .expect(
                "rectangle::lift_no_good_cut: failed to set the sub-instance candidate copies_min",
            );
        let sub_instance = sub_instance_builder
            .build()
            .expect("rectangle::lift_no_good_cut: failed to build the sub-instance");

        let bar_relaxation_parameters = BarRelaxationParameters {
            time_limit: timer.remaining(),
            verbosity_level: 0,
        };
        let bar_relaxation_output = bar_relaxation(&sub_instance, &bar_relaxation_parameters)
            .expect("rectangle::lift_no_good_cut: the bar relaxation failed");

        // j* contributes 0 to the objective by construction, so the reported
        // bound is exactly 'S''s contribution alongside it - no arithmetic
        // needed to back a forced profit back out.
        let s_contribution = bar_relaxation_output.knapsack_bound;
        // See the fidelity notes: an infinite bound cannot produce a sound
        // finite coefficient, so stop lifting rather than cast it.
        if !s_contribution.is_finite() {
            break;
        }
        let alpha = cover_size - 1.0 - s_contribution;
        // '+ 1e-6' guards against floating-point noise from the LP solve
        // rounding an exact integer value down (e.g. 3 computed as
        // 2.9999999997): never enough to round a genuinely fractional value up
        // to the next integer, which would overstate alpha and make the cut
        // unsound.
        let alpha_rounded: ItemPos = if alpha > 0.0 {
            (alpha + 1e-6).floor() as ItemPos
        } else {
            0
        };

        if alpha_rounded > 0 {
            // The presence of j* in the bin is worth 'alpha_rounded': its first
            // copy consumes all of it, its other copies nothing.
            lifted_cut
                .consumption
                .push((candidate_id, vec![alpha_rounded as f64, 0.0]));
            s_entries.push(SEntry {
                item_type_id: candidate_id,
                copies: 1,
                profit: alpha_rounded as f64,
            });
        }
    }
    lifted_cut
}

/// Fallback of [`lift_no_good_cut`] without the `lp` feature: the bar
/// relaxation it needs is backed by HiGHS and therefore not compiled in, so the
/// original cut is returned unchanged. This is sound (the original no-good cut
/// remains valid) but weaker than the lifted one.
#[cfg(not(feature = "lp"))]
pub fn lift_no_good_cut(
    original_cut: &ResourceCut,
    _instance: &Instance,
    _bin_type_id: BinTypeId,
    _parameters: &BendersDecompositionParameters,
) -> ResourceCut {
    original_cut.clone()
}

/// Deadline of a [`lift_no_good_cut`] call.
///
/// Mirrors the role of `optimizationtools::Timer::needs_to_end` in the upstream
/// implementation (whose shared timer is replaced by
/// [`BendersDecompositionParameters::time_limit`] in this crate). A non-finite
/// time limit means "no limit".
#[cfg(feature = "lp")]
#[derive(Clone, Copy, Debug)]
struct Timer {
    start: Instant,
    time_limit: f64,
}

#[cfg(feature = "lp")]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "lp"))]
    use crate::rectangle::{InstanceBuilder, Objective};
    use crate::types::{schedule_consumption, strictly_greater};

    #[test]
    fn threshold_schedule_contribution_is_min_count_threshold() {
        assert_eq!(threshold_schedule(0), vec![0.0]);
        assert_eq!(threshold_schedule(1), vec![1.0, 0.0]);
        assert_eq!(threshold_schedule(3), vec![1.0, 1.0, 1.0, 0.0]);
        // A negative threshold is clamped to 0 instead of building a vector
        // with a negative size (undefined behaviour upstream).
        assert_eq!(threshold_schedule(-2), vec![0.0]);

        let schedule = threshold_schedule(3);
        for count in 0..=5 {
            let contribution: f64 = (0..count)
                .map(|copy| schedule_consumption(&schedule, copy))
                .sum();
            assert_eq!(contribution, count.min(3) as f64);
        }
    }

    #[test]
    fn resource_cut_forbids_exactly_the_cover() {
        // Three item types with thresholds 2, 1 and 3: the capacity is
        // (sum of thresholds) - 1 = 5.
        let cut = ResourceCut {
            capacity: 2.0 + 1.0 + 3.0 - 1.0,
            consumption: vec![
                (0, threshold_schedule(2)),
                (1, threshold_schedule(1)),
                (2, threshold_schedule(3)),
            ],
        };
        let consumption = |counts: [ItemPos; 3]| -> f64 {
            cut.consumption
                .iter()
                .zip(counts)
                .map(|((_, schedule), count)| {
                    (0..count)
                        .map(|copy| schedule_consumption(schedule, copy))
                        .sum::<f64>()
                })
                .sum()
        };

        // The cover itself reaches 2 + 1 + 3 = 6 > 5: it violates the cut.
        assert!(strictly_greater(consumption([2, 1, 3]), cut.capacity));
        // Any selection using at least as many copies of every item type of
        // the cover violates the cut as well.
        assert!(strictly_greater(consumption([2, 2, 3]), cut.capacity));
        assert!(strictly_greater(consumption([3, 1, 4]), cut.capacity));
        // A selection with fewer copies of one item type is not excluded.
        assert!(!strictly_greater(consumption([1, 1, 3]), cut.capacity));
        assert!(!strictly_greater(consumption([2, 1, 2]), cut.capacity));
        // The empty selection is trivially feasible.
        assert!(!strictly_greater(consumption([0, 0, 0]), cut.capacity));
    }

    #[test]
    fn benders_decomposition_parameters_default_matches_upstream() {
        let parameters = BendersDecompositionParameters::default();
        assert_eq!(parameters.optimization_mode, OptimizationMode::Anytime);
        assert!(!parameters.master_problem_use_tree_search);
        assert!(!parameters.master_problem_use_milp_assignment);
        assert!(!parameters.subproblem_use_benders_decomposition_contiguity);
        assert!(!parameters.subproblem_use_tree_search_packing_classes);
        assert_eq!(parameters.not_anytime_maximum_number_of_iterations, -1);
        assert_eq!(
            parameters.not_anytime_maximum_number_of_subproblem_solves,
            100
        );
        assert_eq!(parameters.subproblem_queue_size, 512);
        assert_eq!(parameters.maximum_number_of_no_good_cuts_per_bin, 8);
    }

    #[cfg(not(feature = "lp"))]
    #[test]
    fn lift_no_good_cut_without_lp_returns_the_original_cut() {
        // Without the bar relaxation there is no way to compute a lift
        // coefficient: the fallback must return the (sound) original cut.
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Knapsack);
        let bin_type_id = builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, false).unwrap();
        let instance = builder.build().unwrap();

        let cut = ResourceCut {
            capacity: 1.0,
            consumption: vec![(0, threshold_schedule(2))],
        };
        let lifted = lift_no_good_cut(
            &cut,
            &instance,
            bin_type_id,
            &BendersDecompositionParameters::default(),
        );
        assert_eq!(lifted, cut);
    }
}
