#![cfg(feature = "lp")]

//! Tests of the `rectangle` Benders decomposition helpers
//! (`guillotine::rectangle_benders`), focused on the sequential lifting of
//! no-good cuts ([`lift_no_good_cut`]).
//!
//! - [`lift_coefficients_stay_bounded_by_cover_size`] and
//!   [`lifted_item_counts_for_its_coefficient_from_its_first_copy`] are ports
//!   of the upstream gtests
//!   (`packingsolver/test/rectangle/benders_decomposition_test.cpp`,
//!   `RectangleLiftNoGoodCut.*`), with the same expected coefficients.
//! - [`no_entry_is_added_when_the_lift_coefficient_is_zero`],
//!   [`zero_time_limit_returns_the_original_cut`],
//!   [`candidate_that_does_not_fit_the_bin_is_not_lifted`] and
//!   [`lifting_uses_only_the_requested_bin_type`] check the documented
//!   fallbacks and filters of the port.
//! - [`lifted_cuts_never_exclude_a_feasible_packing`] is a brute-force property
//!   test on a small instance: every count vector which fits the bin is
//!   enumerated with an exact 2D packability search, and for every infeasible
//!   selection (i.e. every cover, hence every valid original no-good cut) the
//!   lifted cut must not exclude any feasible packing, must keep the original
//!   entries unchanged, and must only add non-negative coefficients for item
//!   types which were not in the cut.

use guillotine::rectangle::{BinTypeId, Instance, InstanceBuilder, ItemPos, ItemTypeId, Objective};
use guillotine::rectangle_benders::{
    lift_no_good_cut, threshold_schedule, BendersDecompositionParameters, ResourceCut,
};
use guillotine::types::{schedule_consumption, strictly_greater, TOL};

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Helpers ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Parameters with no time limit.
///
/// Upstream's default timer has an infinite time limit, so its gtests lift every
/// candidate; the Rust [`BendersDecompositionParameters`] flattening defaults to
/// a finite one (10 seconds), which would make the tests timing-dependent.
fn unlimited_parameters() -> BendersDecompositionParameters {
    BendersDecompositionParameters {
        time_limit: f64::INFINITY,
        ..BendersDecompositionParameters::default()
    }
}

/// Coefficient of an item type in a cut: the consumption of its first copy;
/// `-1.0` if it isn't in the cut (upstream `lifted_coefficient`).
fn lifted_coefficient(cut: &ResourceCut, item_type_id: ItemTypeId) -> f64 {
    for (id, schedule) in &cut.consumption {
        if *id == item_type_id {
            return schedule.first().copied().unwrap_or(0.0);
        }
    }
    -1.0
}

/// Consumption schedule of an item type in a cut.
fn schedule_of(cut: &ResourceCut, item_type_id: ItemTypeId) -> Option<&[f64]> {
    cut.consumption
        .iter()
        .find(|(id, _)| *id == item_type_id)
        .map(|(_, schedule)| schedule.as_slice())
}

/// Total consumption of a cut for a selection of item copies.
fn row_contribution(cut: &ResourceCut, counts: &[ItemPos]) -> f64 {
    let mut sum = 0.0;
    for (item_type_id, schedule) in &cut.consumption {
        let count = counts.get(*item_type_id as usize).copied().unwrap_or(0);
        for copy in 0..count {
            sum += schedule_consumption(schedule, copy);
        }
    }
    sum
}

/// Minimal rectangle instance used by a test, with finite integer dimensions so
/// that packability can be brute-forced exactly.
struct PropertyInstance {
    bin: (i64, i64),
    /// `(x, y, oriented)` of every item type.
    items: Vec<(i64, i64, bool)>,
    /// Number of copies of every item type.
    copies: Vec<ItemPos>,
}

impl PropertyInstance {
    fn build(&self) -> (Instance, BinTypeId) {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Knapsack);
        let bin_type_id = builder.add_bin_type(self.bin.0, self.bin.1).unwrap();
        for (item_type_id, &(x, y, oriented)) in self.items.iter().enumerate() {
            let id = builder.add_item_type(x, y, oriented).unwrap();
            builder
                .set_item_type_copies(id, self.copies[item_type_id])
                .unwrap();
        }
        (builder.build().unwrap(), bin_type_id)
    }

    /// Every count vector from `0` to `copies` of every item type, in
    /// lexicographic order.
    fn count_vectors(&self) -> Vec<Vec<ItemPos>> {
        fn generate(
            index: usize,
            vector: &mut Vec<ItemPos>,
            copies: &[ItemPos],
            output: &mut Vec<Vec<ItemPos>>,
        ) {
            if index == vector.len() {
                output.push(vector.clone());
                return;
            }
            for count in 0..=copies[index] {
                vector[index] = count;
                generate(index + 1, vector, copies, output);
            }
        }
        let mut output = Vec::new();
        let mut vector = vec![0; self.copies.len()];
        generate(0, &mut vector, &self.copies, &mut output);
        output
    }

    /// `true` iff the selection of `counts` can be packed in the bin by an
    /// exact (non-guillotine) 2D packing search on the integer grid.
    ///
    /// The bin is small enough for an `u64` occupancy bitmap. Every item is
    /// placed in every position of its (one or two, depending on `oriented`)
    /// orientations, in decreasing-area order, with overlap checking by bit
    /// mask.
    fn packable(&self, counts: &[ItemPos]) -> bool {
        let (bin_x, bin_y) = self.bin;
        let number_of_cells = bin_x * bin_y;
        assert!(
            number_of_cells <= 64,
            "the brute-force packability check needs a bin of at most 64 cells"
        );

        let mut items: Vec<(i64, i64, bool)> = Vec::new();
        for (item_type_id, &count) in counts.iter().enumerate() {
            for _ in 0..count {
                items.push(self.items[item_type_id]);
            }
        }
        if items.iter().map(|(x, y, _)| x * y).sum::<i64>() > number_of_cells {
            return false;
        }
        // Decreasing area order prunes the search the most.
        items.sort_by_key(|(x, y, _)| std::cmp::Reverse(x * y));

        let mut placements: Vec<Vec<u64>> = Vec::with_capacity(items.len());
        for &(x, y, oriented) in &items {
            let mut masks: Vec<u64> = Vec::new();
            for rotation in 0..2 {
                if rotation == 1 && oriented {
                    continue;
                }
                let (width, height) = if rotation == 0 { (x, y) } else { (y, x) };
                if width > bin_x || height > bin_y {
                    continue;
                }
                for left in 0..=(bin_x - width) {
                    for bottom in 0..=(bin_y - height) {
                        let mut mask = 0u64;
                        for dx in 0..width {
                            for dy in 0..height {
                                mask |= 1u64 << ((bottom + dy) * bin_x + (left + dx));
                            }
                        }
                        if !masks.contains(&mask) {
                            masks.push(mask);
                        }
                    }
                }
            }
            if masks.is_empty() {
                return false;
            }
            placements.push(masks);
        }

        fn search(occupied: u64, index: usize, placements: &[Vec<u64>]) -> bool {
            if index == placements.len() {
                return true;
            }
            placements[index]
                .iter()
                .any(|mask| mask & occupied == 0 && search(occupied | mask, index + 1, placements))
        }
        search(0, 0, &placements)
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////// Upstream gtest ports (RectangleLiftNoGoodCut) ////////////
////////////////////////////////////////////////////////////////////////////////

/// Port of upstream
/// `RectangleLiftNoGoodCut.LiftCoefficientsStayBoundedByCoverSize`.
///
/// Regression test for a bug where `lift_no_good_cut` re-derived its `|C| - 1`
/// constant from a running total that grew with every previously lifted item's
/// own coefficient, instead of keeping it fixed for the whole procedure. That
/// made each lift coefficient inflate the next one, without bound.
#[test]
fn lift_coefficients_stay_bounded_by_cover_size() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(10, 10, true).unwrap();
    let item_type_b = builder.add_item_type(10, 10, true).unwrap();
    let candidate_0 = builder.add_item_type(10, 10, true).unwrap();
    let candidate_1 = builder.add_item_type(10, 10, true).unwrap();
    let candidate_2 = builder.add_item_type(10, 10, true).unwrap();
    let instance = builder.build().unwrap();

    // The original cut: 'A' and 'B' cannot both be packed. This cover is
    // fabricated, not derived from an actual geometric proof -
    // 'lift_no_good_cut' takes the cut's soundness for granted and only ever
    // tightens it further, so nothing here needs to actually be infeasible for
    // the lifting logic itself to be exercised.
    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };

    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );

    // Every item type is 10x10 and the bin is 10x10: forcing any candidate into
    // the feasibility subproblem leaves no bar capacity for anything else, so
    // the bar relaxation bound alongside it is always exactly 0 and, with
    // 'cover_size' correctly held fixed at 2, every candidate gets the same
    // coefficient ('cover_size - 1 - 0 == 1').
    assert_eq!(lifted_coefficient(&lifted_cut, candidate_0), 1.0);
    assert_eq!(lifted_coefficient(&lifted_cut, candidate_1), 1.0);
    assert_eq!(lifted_coefficient(&lifted_cut, candidate_2), 1.0);
}

/// Port of upstream
/// `RectangleLiftNoGoodCut.LiftedItemCountsForItsCoefficientFromItsFirstCopy`.
#[test]
fn lifted_item_counts_for_its_coefficient_from_its_first_copy() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(5, 10, true).unwrap();
    let item_type_b = builder.add_item_type(5, 10, true).unwrap();
    let item_type_c = builder.add_item_type(5, 10, true).unwrap();
    let item_type_d = builder.add_item_type(10, 10, true).unwrap();
    let instance = builder.build().unwrap();

    // The cover {A, B, C} (at most 2 of them in a bin) is lifted with D, which
    // fills the whole bin: forcing D into the bin leaves no room for the items
    // of the cover, so its coefficient is '3 - 1 - 0 = 2'.
    let original_cut = ResourceCut {
        capacity: 2.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
            (item_type_c, threshold_schedule(1)),
        ],
    };

    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );

    assert_eq!(lifted_coefficient(&lifted_cut, item_type_d), 2.0);
    // A single copy of D must count for 2 in the cut (its first copy consumes
    // the whole coefficient, its other copies nothing), so that D and any item
    // of the cover are forbidden together: a 'threshold_schedule(2)' would
    // instead need 2 copies of D to reach 2.
    let schedule = schedule_of(&lifted_cut, item_type_d).unwrap();
    assert_eq!(schedule, [2.0, 0.0]);
    assert_eq!(row_contribution(&lifted_cut, &[0, 0, 0, 1]), 2.0);
    assert_eq!(row_contribution(&lifted_cut, &[0, 0, 0, 2]), 2.0);
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Fallbacks and filters //////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn no_entry_is_added_when_the_lift_coefficient_is_zero() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(10, 10, true).unwrap();
    let _item_type_b = builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();

    // 'A' fills the bin and the cut forbids it: 'cover_size' is 1 and the
    // capacity is 0. Forcing the 5x5 item alongside the cover leaves no room
    // for 'A', so its bound is 0 and 'alpha = 1 - 1 - 0 = 0': it must not be
    // added, and the original cut must be returned unchanged.
    let original_cut = ResourceCut {
        capacity: 0.0,
        consumption: vec![(item_type_a, threshold_schedule(1))],
    };
    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_cut, original_cut);
}

#[test]
fn zero_time_limit_returns_the_original_cut() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(5, 10, true).unwrap();
    let item_type_b = builder.add_item_type(5, 10, true).unwrap();
    let item_type_c = builder.add_item_type(10, 10, true).unwrap();
    let instance = builder.build().unwrap();

    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };
    let parameters = BendersDecompositionParameters {
        time_limit: 0.0,
        ..BendersDecompositionParameters::default()
    };
    // The deadline is already reached before the first candidate: lifting is
    // skipped and the sound original cut is returned.
    let lifted_cut = lift_no_good_cut(&original_cut, &instance, bin_type_id, &parameters);
    assert_eq!(lifted_cut, original_cut);
    // 'C' would have been liftable with no time limit.
    let unlimited_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_coefficient(&unlimited_cut, item_type_c), 1.0);
}

#[test]
fn candidate_that_does_not_fit_the_bin_is_not_lifted() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(3, 2).unwrap();
    let item_type_a = builder.add_item_type(2, 2, true).unwrap();
    let item_type_b = builder.add_item_type(2, 2, true).unwrap();
    let item_type_too_large = builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();

    // The cover {A, B} cannot be packed in the 3x2 bin (two 2x2 items); the
    // 5x5 item does not fit the bin at all and must be skipped without even
    // being considered (in particular, no sub-instance is built for it).
    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };
    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_cut, original_cut);
    assert_eq!(lifted_coefficient(&lifted_cut, item_type_too_large), -1.0);
}

#[test]
fn lifting_uses_only_the_requested_bin_type() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let small_bin_type_id = builder.add_bin_type(4, 4).unwrap();
    let large_bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(10, 10, true).unwrap();
    let item_type_b = builder.add_item_type(10, 10, true).unwrap();
    let item_type_c = builder.add_item_type(10, 10, true).unwrap();
    let instance = builder.build().unwrap();

    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };

    // The 10x10 candidate only fits the large bin type, so nothing can be
    // lifted for the small one.
    let small_lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        small_bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(small_lifted_cut, original_cut);

    // For the 10x10 bin type, the candidate fills the bin, so nothing of the
    // cover can be packed alongside it: its coefficient is '|C| - 1 - 0 = 1'.
    let large_lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        large_bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_coefficient(&large_lifted_cut, item_type_c), 1.0);
}

/// The bar relaxation is a relaxation of the exact 2D knapsack the paper calls
/// for, so its (possibly fractional) bound can only make a lift coefficient
/// smaller than the exact one - never larger, which would make the cut
/// unsound. This pins the "never overstate" direction on a case where the
/// fractional bound is strictly between the exact value and the next integer.
#[test]
fn fractional_bar_relaxation_bound_never_overstates_a_lift_coefficient() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_a = builder.add_item_type(10, 10, true).unwrap();
    let item_type_b = builder.add_item_type(10, 10, true).unwrap();
    let item_type_c = builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();

    // Cover {A, B} (capacity 1): forcing the 5x5 candidate C into the bin
    // leaves no room for a 10x10 item, so the exact 2D-knapsack value of the
    // cover's items alongside C is 0 and the exact lift coefficient would be
    // '|C| - 1 - 0 = 1'. The bar relaxation instead reports a fractional bound
    // (0.5 here), a valid upper bound: 'alpha = 1 - 0.5 = 0.5' is floored to 0,
    // so C is conservatively *not* lifted.
    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };
    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_coefficient(&lifted_cut, item_type_c), -1.0);
    assert_eq!(lifted_cut, original_cut);
}

#[test]
fn candidate_that_only_fits_rotated_is_lifted() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(3, 2).unwrap();
    let item_type_a = builder.add_item_type(2, 2, true).unwrap();
    let item_type_b = builder.add_item_type(2, 2, true).unwrap();
    // 2x3 does not fit the 3x2 bin unrotated, but does in the rotated
    // orientation.
    let item_type_c = builder.add_item_type(2, 3, false).unwrap();
    let instance = builder.build().unwrap();

    // The cover {A, B} cannot be packed in the 3x2 bin. The candidate C fills
    // the bin when rotated, so nothing of the cover fits alongside it and its
    // coefficient is '|C| - 1 - 0 = 1'.
    let original_cut = ResourceCut {
        capacity: 1.0,
        consumption: vec![
            (item_type_a, threshold_schedule(1)),
            (item_type_b, threshold_schedule(1)),
        ],
    };
    let lifted_cut = lift_no_good_cut(
        &original_cut,
        &instance,
        bin_type_id,
        &unlimited_parameters(),
    );
    assert_eq!(lifted_coefficient(&lifted_cut, item_type_c), 1.0);
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Brute-force property ////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// On a small instance, every infeasible selection is a valid cover, hence
/// defines a valid original no-good cut: exhausting them checks that lifting
/// never makes a cut unsound.
///
/// The instance mixes item types that tile the 3x2 bin exactly, a 2x2 item, a
/// 2x3 item which only fits rotated (`oriented == false`), and enough copies to
/// produce covers both with and without room for the candidates.
#[test]
fn lifted_cuts_never_exclude_a_feasible_packing() {
    let specification = PropertyInstance {
        bin: (3, 2),
        items: vec![
            (2, 1, true),  // 0: 2x1
            (1, 1, true),  // 1: 1x1
            (1, 2, true),  // 2: 1x2
            (2, 2, true),  // 3: 2x2
            (2, 3, false), // 4: 2x3, fits only rotated (3x2)
        ],
        copies: vec![2, 4, 2, 1, 1],
    };
    let (instance, bin_type_id) = specification.build();
    let count_vectors = specification.count_vectors();
    let packable: Vec<bool> = count_vectors
        .iter()
        .map(|counts| specification.packable(counts))
        .collect();
    let number_of_item_types = specification.items.len() as ItemTypeId;
    let parameters = unlimited_parameters();

    let mut number_of_covers = 0;
    let mut number_of_lifted_items = 0;
    let mut number_of_covers_with_lift = 0;
    let mut largest_lift_coefficient = 0.0;

    for (cover_index, cover) in count_vectors.iter().enumerate() {
        // A cover must involve at least two copies (the cut's capacity is the
        // number of copies minus one) and must not be packable: an infeasible
        // selection always yields a valid no-good cut.
        let cover_item_type_ids: Vec<ItemTypeId> = (0..number_of_item_types)
            .filter(|item_type_id| cover[*item_type_id as usize] > 0)
            .collect();
        if cover_item_type_ids.len() < 2 || packable[cover_index] {
            continue;
        }
        number_of_covers += 1;

        let cut_size: ItemPos = cover.iter().sum();
        let original_cut = ResourceCut {
            capacity: (cut_size - 1) as f64,
            consumption: cover_item_type_ids
                .iter()
                .map(|item_type_id| {
                    (
                        *item_type_id,
                        threshold_schedule(cover[*item_type_id as usize]),
                    )
                })
                .collect(),
        };
        let lifted_cut = lift_no_good_cut(&original_cut, &instance, bin_type_id, &parameters);

        // The capacity is unchanged and the original entries keep their order
        // and schedules: lifting only appends consumptions.
        assert_eq!(
            lifted_cut.capacity, original_cut.capacity,
            "cover {:?}: capacity",
            cover
        );
        assert!(
            lifted_cut.consumption.len() >= original_cut.consumption.len(),
            "cover {:?}: the lifted cut dropped consumptions",
            cover
        );
        for (entry_index, (item_type_id, schedule)) in original_cut.consumption.iter().enumerate() {
            assert_eq!(
                lifted_cut.consumption[entry_index],
                (*item_type_id, schedule.clone()),
                "cover {:?}: the original consumption of item type {} changed",
                cover,
                item_type_id
            );
        }

        // New entries are only added for item types which were not in the cut,
        // with an integer coefficient consumed by their first copy only, and
        // no consumption is ever negative.
        for (item_type_id, schedule) in &lifted_cut.consumption[original_cut.consumption.len()..] {
            assert!(
                !cover_item_type_ids.contains(item_type_id),
                "cover {:?}: item type {} is in the cut and was also appended",
                cover,
                item_type_id
            );
            assert_eq!(
                schedule.len(),
                2,
                "cover {:?}: item type {}: lifted schedule {:?} is not '[alpha, 0]'",
                cover,
                item_type_id,
                schedule
            );
            let alpha = schedule[0];
            assert!(
                alpha > 0.0,
                "cover {:?}: item type {}: non-positive lift coefficient {}",
                cover,
                item_type_id,
                alpha
            );
            assert_eq!(
                alpha,
                alpha.floor(),
                "cover {:?}: item type {}: non-integer lift coefficient {}",
                cover,
                item_type_id,
                alpha
            );
            assert_eq!(
                schedule[1], 0.0,
                "cover {:?}: item type {}: trailing consumption {}",
                cover, item_type_id, schedule[1]
            );
            number_of_lifted_items += 1;
            if alpha > largest_lift_coefficient {
                largest_lift_coefficient = alpha;
            }
        }
        if lifted_cut.consumption.len() > original_cut.consumption.len() {
            number_of_covers_with_lift += 1;
        }
        for (_, schedule) in &lifted_cut.consumption {
            for &consumption in schedule {
                assert!(
                    consumption >= 0.0,
                    "cover {:?}: negative consumption {}",
                    cover,
                    consumption
                );
            }
        }

        // The cover itself still violates the lifted cut (which is therefore at
        // least as strong as the original one).
        assert!(
            strictly_greater(row_contribution(&lifted_cut, cover), lifted_cut.capacity),
            "cover {:?}: the lifted cut {:?} does not cut the cover anymore",
            cover,
            lifted_cut
        );

        // No feasible packing is excluded, and the row contribution never
        // decreases.
        for (candidate_index, counts) in count_vectors.iter().enumerate() {
            let lifted_contribution = row_contribution(&lifted_cut, counts);
            assert!(
                lifted_contribution >= row_contribution(&original_cut, counts) - TOL,
                "cover {:?}: the lifted cut {:?} does not dominate the original one on {:?}",
                cover,
                lifted_cut,
                counts
            );
            if packable[candidate_index] {
                assert!(
                    !strictly_greater(lifted_contribution, lifted_cut.capacity),
                    "cover {:?}: the lifted cut {:?} excludes the feasible selection {:?}",
                    cover,
                    lifted_cut,
                    counts
                );
            }
        }
    }

    // Sanity checks on the sweep itself: it must have exercised plenty of
    // covers, and some of them must have produced actual lifts (with a
    // coefficient greater than 1, so that the coefficient arithmetic is
    // exercised beyond the trivial 'cover_size - 1 - 0' case).
    assert!(
        number_of_covers >= 10,
        "only {} covers found",
        number_of_covers
    );
    assert!(
        number_of_covers_with_lift >= 2,
        "only {} of {} covers were actually lifted",
        number_of_covers_with_lift,
        number_of_covers
    );
    assert!(
        number_of_lifted_items >= 2,
        "only {} lifted items",
        number_of_lifted_items
    );
    assert!(
        largest_lift_coefficient >= 2.0,
        "largest lift coefficient: {}",
        largest_lift_coefficient
    );
}
