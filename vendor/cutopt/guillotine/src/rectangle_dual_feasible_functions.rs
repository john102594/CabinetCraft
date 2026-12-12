//! Dual feasible functions for the `rectangle` problem: cut path.
//!
//! Faithful port of `packingsolver/src/rectangle/dual_feasible_functions.{hpp,cpp}`
//! (upstream commit `5a7de6c5`), restricted to the dual-feasible-function cut
//! machinery used by the Benders decomposition (the "Pass 1" check of
//! `rectangle/benders_decomposition.cpp`):
//!
//! - the three CCM families of Carlier, Clautiaux & Moukrim (`f_ccm_0`,
//!   `f_ccm_1`, `f_ccm_2`), with their one-dimensional maximum-cardinality
//!   bookkeeping;
//! - the per-instance tables those families need, shared by every
//!   `(k, l, family_w, family_h)` combo of a sweep
//!   (`DualFeasibleFunctionsTables`);
//! - [`find_most_violated_dual_feasible_function_cut`] and
//!   [`DualFeasibleFunctionsCut`].
//!
//! The standalone `dual_feasible_functions()` driver of upstream is *not*
//! ported here yet: neither the bin-count/profit bound computation nor the
//! Clautiaux doubling fallback nor the Dantzig profit bound are needed by the
//! cut path. They can be added on top of the same tables when the
//! optimization driver is ported.
//!
//! References:
//! - Carlier, Clautiaux & Moukrim, "New reduction procedures and lower bounds
//!   for the two-dimensional bin packing problem with fixed orientation",
//!   Computers & Operations Research 34(8), 2007.
//! - Serairi & Haouari, "A theoretical and experimental study of fast lower
//!   bounds for the two-dimensional bin packing problem", RAIRO-Operations
//!   Research 52(2), 2018.
//! - Clautiaux, Alves & Valério de Carvalho, "A new lower bound for the
//!   non-oriented two-dimensional bin-packing problem", Operations Research
//!   Letters 35(6), 2007.
//!
//! Fidelity notes:
//! - [`crate::types::ItemPos`] is `i64` in this crate while upstream is
//!   `int32_t`; all arithmetic here is `i64`.
//! - The private helpers keep upstream's `-1` sentinel of
//!   `medium_pool_length` and the `assert!`s standing in for upstream's
//!   `std::invalid_argument`/`std::out_of_range` throws: they are internal
//!   invariant checks that valid tables never trigger.

use std::collections::BTreeMap;

use crate::rectangle::{BinType, Instance, ItemType};
use crate::types::{BinTypeId, ItemPos, ItemTypeId, Length};

/// `f_ccm_0`: first CCM dual feasible function (Carlier et al., 2007).
fn f_ccm_0(capacity: Length, k: Length, length: Length) -> Length {
    if length > capacity - k {
        capacity
    } else if length < k {
        0
    } else {
        length
    }
}

/// `f_ccm_1`: second CCM dual feasible function.
///
/// `value` is `MC(C, S) - MC(C - x, S)`, the "full minus excluded maximum
/// cardinality" term the big-item branch needs; computing it is the caller's
/// responsibility (see [`f_ccm_1_axis`]). Upstream throws
/// `std::invalid_argument` when it is negative, which here is an internal
/// invariant violation (the tables make it unreachable).
fn f_ccm_1(capacity: Length, k: Length, length: Length, value: ItemPos) -> Length {
    if length > capacity / 2 {
        // MC(C, S) − MC(C − x, S)
        assert!(
            value >= 0,
            "f_ccm_1: negative value ({}); capacity: {}; k: {}; length: {}.",
            value,
            capacity,
            k,
            length
        );
        value
    } else if length < k {
        0
    } else {
        1
    }
}

/// `f_ccm_2`: third CCM dual feasible function.
fn f_ccm_2(capacity: Length, k: Length, length: Length) -> Length {
    if length > capacity / 2 {
        2 * (capacity / k - (capacity - length) / k)
    } else if length == capacity / 2 && capacity % 2 == 0 {
        capacity / k
    } else {
        2 * (length / k)
    }
}

/// Greedy maximum cardinality: given a pool of piece lengths sorted ascending
/// (with multiplicities), greedily fill `capacity` and return how many pieces
/// were used.
///
/// Sorting ascending and greedily filling is optimal for maximizing the count
/// of pieces packed subject to a sum constraint.
fn greedy_maximum_cardinality(capacity: Length, sorted_pool: &[(Length, ItemPos)]) -> ItemPos {
    let mut used: Length = 0;
    let mut count: ItemPos = 0;
    for &(length, copies) in sorted_pool {
        if used + copies * length < capacity {
            used += copies * length;
            count += copies;
        } else {
            count += (capacity - used) / length;
            break;
        }
    }
    count
}

/// Length `item_type` effectively contributes to the "medium items" pool on
/// one axis (breakpoint `k`, `half_capacity` being half the bin's capacity on
/// that axis) - used only to upper-bound how many medium items can be packed
/// alongside a big item (`f_ccm_1`'s "MC(C, S) - MC(C - x, S)" term).
///
/// `own_dimension` is the item's dimension along this axis if it were oriented
/// that way (`rect.x` for width, `rect.y` for height); `other_dimension` is
/// its other dimension, only relevant if the item is not oriented.
///
/// For an unoriented item, either dimension could end up on this axis; using
/// whichever qualifying dimension is smallest can only overestimate - never
/// underestimate - the true achievable count, keeping the result a valid upper
/// bound regardless of which orientation actually ends up being used. Returns
/// `-1` if the item cannot be "medium" on this axis in any orientation.
fn medium_pool_length(
    item_type: &ItemType,
    own_dimension: Length,
    other_dimension: Length,
    k: Length,
    half_capacity: Length,
) -> Length {
    if item_type.oriented {
        if (k..=half_capacity).contains(&own_dimension) {
            return own_dimension;
        }
        return -1;
    }
    let lo = own_dimension.min(other_dimension);
    let hi = own_dimension.max(other_dimension);
    if (k..=half_capacity).contains(&lo) {
        return lo;
    }
    if (k..=half_capacity).contains(&hi) {
        return hi;
    }
    -1
}

/// `f_ccm_1` for a specific assumed length on one axis, looking up the
/// "maximum cardinality" value it needs only when it actually falls in the
/// "big item" branch (`length > capacity / 2`); `excluded_cardinality` must
/// have an entry for `length` whenever this branch is taken.
fn f_ccm_1_axis(
    capacity: Length,
    k: Length,
    length: Length,
    full_cardinality: ItemPos,
    excluded_cardinality: &BTreeMap<Length, ItemPos>,
) -> Length {
    if length > capacity / 2 {
        // Upstream `excluded_cardinality.at(length)` throws
        // `std::out_of_range` when the table is incomplete: internal
        // invariant violation.
        let excluded = *excluded_cardinality.get(&length).unwrap_or_else(|| {
            panic!(
                "f_ccm_1_axis: missing excluded cardinality for length {}.",
                length
            )
        });
        f_ccm_1(capacity, k, length, full_cardinality - excluded)
    } else {
        f_ccm_1(capacity, k, length, 0)
    }
}

/// Evaluate one CCM family (`0`: `f_ccm_0`, `1`: `f_ccm_1`, `2`: `f_ccm_2`)
/// for one axis.
fn eval_family(
    family: usize,
    capacity: Length,
    k: Length,
    length: Length,
    full_cardinality: ItemPos,
    excluded_cardinality: &BTreeMap<Length, ItemPos>,
) -> Length {
    match family {
        0 => f_ccm_0(capacity, k, length),
        1 => f_ccm_1_axis(capacity, k, length, full_cardinality, excluded_cardinality),
        _ => f_ccm_2(capacity, k, length),
    }
}

/// Coefficient of `item_type` for breakpoints `(k, l)` and DFF families
/// (`family_w`, `family_h` in `{0: f_ccm_0, 1: f_ccm_1, 2: f_ccm_2}`).
///
/// If the item is not oriented, its true contribution depends on an
/// orientation choice this per-item-type coefficient scheme doesn't track;
/// using the smaller of its two orientations' coefficients stays a valid
/// (safe) lower bound on the true contribution regardless of which orientation
/// actually ends up being used.
#[allow(clippy::too_many_arguments)]
fn item_coefficient(
    item_type: &ItemType,
    family_w: usize,
    family_h: usize,
    k: Length,
    l: Length,
    bin_w: Length,
    bin_h: Length,
    full_cardinality_w: ItemPos,
    excluded_cardinality_w: &BTreeMap<Length, ItemPos>,
    full_cardinality_h: ItemPos,
    excluded_cardinality_h: &BTreeMap<Length, ItemPos>,
) -> Length {
    let a = eval_family(
        family_w,
        bin_w,
        k,
        item_type.rect.x,
        full_cardinality_w,
        excluded_cardinality_w,
    ) * eval_family(
        family_h,
        bin_h,
        l,
        item_type.rect.y,
        full_cardinality_h,
        excluded_cardinality_h,
    );
    if item_type.oriented {
        return a;
    }
    let b = eval_family(
        family_w,
        bin_w,
        k,
        item_type.rect.y,
        full_cardinality_w,
        excluded_cardinality_w,
    ) * eval_family(
        family_h,
        bin_h,
        l,
        item_type.rect.x,
        full_cardinality_h,
        excluded_cardinality_h,
    );
    a.min(b)
}

/// Precomputed tables shared by every `(k, l, family_w, family_h)` combo of
/// the breakpoint sweep: candidate breakpoints on each axis, and the
/// "maximum cardinality" bookkeeping `f_ccm_1` needs.
///
/// These only depend on the instance and the bin type, not on any particular
/// candidate selection, so they are computed once and reused - both across
/// every combo of a single sweep, and across every call site that runs a sweep
/// over the same instance (the bin-count/profit bound of upstream, and the
/// Benders decomposition pre-subproblem cut checker).
#[derive(Clone, Debug, Default)]
struct DualFeasibleFunctionsTables {
    widths: Vec<Length>,
    heights: Vec<Length>,
    full_cardinality_w: Vec<ItemPos>,
    excluded_cardinality_w: Vec<BTreeMap<Length, ItemPos>>,
    full_cardinality_h: Vec<ItemPos>,
    excluded_cardinality_h: Vec<BTreeMap<Length, ItemPos>>,
}

/// Compute the [`DualFeasibleFunctionsTables`] of `bin_type` for `instance`.
fn compute_dual_feasible_functions_tables(
    instance: &Instance,
    bin_type: &BinType,
) -> DualFeasibleFunctionsTables {
    // Compute all distinct widths and heights. Both dimensions of every
    // non-oriented item type feed both axes: it may end up presenting either
    // side along the bin's width or its height, so a breakpoint that only
    // matters for one orientation should not be missed.
    let mut widths: Vec<Length> = Vec::new();
    let mut heights: Vec<Length> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let width_candidates: Vec<Length> = if item_type.oriented {
            vec![item_type.rect.x]
        } else {
            vec![item_type.rect.x, item_type.rect.y]
        };
        for d in width_candidates {
            // A dimension exceeding the bin's own capacity on this axis can
            // never be validly placed along it at all (this happens for a
            // non-oriented item whose *other* dimension - the one feeding
            // this axis's table only because rotation is allowed - is bigger
            // than the bin itself here), so folding it via 'capacity - d'
            // would produce a negative breakpoint, pushing k outside the CCM
            // functions' valid domain of [1, capacity/2] and corrupting the
            // bound. Simply skip it: the item's other, valid dimension still
            // contributes its own breakpoint normally.
            if d > bin_type.rect.x {
                continue;
            }
            if d == bin_type.rect.x {
                // Nothing to add.
            } else if d <= bin_type.rect.x / 2 {
                widths.push(d);
            } else {
                widths.push(bin_type.rect.x - d);
            }
        }
        let height_candidates: Vec<Length> = if item_type.oriented {
            vec![item_type.rect.y]
        } else {
            vec![item_type.rect.x, item_type.rect.y]
        };
        for d in height_candidates {
            if d > bin_type.rect.y {
                continue;
            }
            if d == bin_type.rect.y {
                // Nothing to add.
            } else if d <= bin_type.rect.y / 2 {
                heights.push(d);
            } else {
                heights.push(bin_type.rect.y - d);
            }
        }
    }
    // capacity / 2 is where f_ccm_0/f_ccm_2 themselves switch branch: it is
    // a meaningful breakpoint on its own, regardless of whether any item
    // dimension happens to fold onto it (this matters most for rotation:
    // e.g. an item that is "big" in both orientations, on both axes, needs
    // this breakpoint to be recognized as such if no item dimension is
    // exactly at half the bin's capacity).
    // A breakpoint of 0 is never valid (f_ccm_0/f_ccm_1/f_ccm_2 all divide
    // by k), which capacity / 2 degenerates to when capacity is 1.
    if bin_type.rect.x / 2 > 0 {
        widths.push(bin_type.rect.x / 2);
    }
    if bin_type.rect.y / 2 > 0 {
        heights.push(bin_type.rect.y / 2);
    }
    widths.sort_unstable();
    widths.dedup();
    heights.sort_unstable();
    heights.dedup();

    // Distinct "big" (> half the bin's capacity on that axis) dimension
    // values that some item type might present along each axis - these are
    // the only values f_ccm_1_axis will ever need an excluded-cardinality
    // entry for.
    let mut big_values_w: Vec<Length> = Vec::new();
    let mut big_values_h: Vec<Length> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        if item_type.rect.x > bin_type.rect.x / 2 {
            big_values_w.push(item_type.rect.x);
        }
        if !item_type.oriented && item_type.rect.y > bin_type.rect.x / 2 {
            big_values_w.push(item_type.rect.y);
        }
        if item_type.rect.y > bin_type.rect.y / 2 {
            big_values_h.push(item_type.rect.y);
        }
        if !item_type.oriented && item_type.rect.x > bin_type.rect.y / 2 {
            big_values_h.push(item_type.rect.x);
        }
    }
    big_values_w.sort_unstable();
    big_values_w.dedup();
    big_values_h.sort_unstable();
    big_values_h.dedup();

    // Compute maximum cardinalities.
    let mut full_cardinality_w: Vec<ItemPos> = Vec::with_capacity(widths.len());
    let mut excluded_cardinality_w: Vec<BTreeMap<Length, ItemPos>> =
        Vec::with_capacity(widths.len());
    for &k in &widths {
        let mut pool: Vec<(Length, ItemPos)> = Vec::new();
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            let length = medium_pool_length(
                item_type,
                item_type.rect.x,
                item_type.rect.y,
                k,
                bin_type.rect.x / 2,
            );
            if length >= 0 {
                pool.push((length, item_type.copies));
            }
        }
        pool.sort_unstable();
        full_cardinality_w.push(greedy_maximum_cardinality(bin_type.rect.x, &pool));
        let mut excluded: BTreeMap<Length, ItemPos> = BTreeMap::new();
        for &big_value in &big_values_w {
            excluded.insert(
                big_value,
                greedy_maximum_cardinality(bin_type.rect.x - big_value, &pool),
            );
        }
        excluded_cardinality_w.push(excluded);
    }

    let mut full_cardinality_h: Vec<ItemPos> = Vec::with_capacity(heights.len());
    let mut excluded_cardinality_h: Vec<BTreeMap<Length, ItemPos>> =
        Vec::with_capacity(heights.len());
    for &l in &heights {
        let mut pool: Vec<(Length, ItemPos)> = Vec::new();
        for item_type_id in 0..instance.number_of_item_types() {
            let item_type = instance.item_type(item_type_id);
            let length = medium_pool_length(
                item_type,
                item_type.rect.y,
                item_type.rect.x,
                l,
                bin_type.rect.y / 2,
            );
            if length >= 0 {
                pool.push((length, item_type.copies));
            }
        }
        pool.sort_unstable();
        full_cardinality_h.push(greedy_maximum_cardinality(bin_type.rect.y, &pool));
        let mut excluded: BTreeMap<Length, ItemPos> = BTreeMap::new();
        for &big_value in &big_values_h {
            excluded.insert(
                big_value,
                greedy_maximum_cardinality(bin_type.rect.y - big_value, &pool),
            );
        }
        excluded_cardinality_h.push(excluded);
    }

    DualFeasibleFunctionsTables {
        widths,
        heights,
        full_cardinality_w,
        excluded_cardinality_w,
        full_cardinality_h,
        excluded_cardinality_h,
    }
}

/// A violated dual-feasible-function inequality for a selection of items
/// assigned to a single bin of a given bin type.
///
/// Port of upstream `rectangle::DualFeasibleFunctionsCut`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DualFeasibleFunctionsCut {
    /// `true` if a violated dual-feasible-function inequality was found.
    pub found: bool,

    /// Coefficient of each item type in the cut (`0` for item types that do
    /// not appear in it), indexed by item type id.
    pub coefficients: Vec<f64>,

    /// Right-hand side of the cut.
    pub bound: f64,

    /// Amount by which the cut is violated by `selected_items` (sum of the
    /// coefficients over `selected_items` minus `bound`).
    ///
    /// Only meaningful if `found` is `true`; used to rank candidate cuts
    /// against each other.
    pub violation: f64,
}

/// Look for the most violated dual-feasible-function inequality for a given
/// selection of items assigned to a single bin of the given bin type.
///
/// The returned cut, if any, is valid for any selection of items from
/// `instance` assigned to a single bin of type `bin_type_id`, not only for
/// `selected_items` - so it may be added as a standalone, permanently reusable
/// constraint (e.g. in a Benders decomposition master problem), not just a
/// one-off no-good cut on this exact selection.
///
/// `found = false` does not prove that `selected_items` fits into the bin, only
/// that this necessary condition does not disprove it.
///
/// Port of upstream `find_most_violated_dual_feasible_function_cut`.
pub fn find_most_violated_dual_feasible_function_cut(
    instance: &Instance,
    bin_type_id: BinTypeId,
    selected_items: &[(ItemTypeId, ItemPos)],
) -> DualFeasibleFunctionsCut {
    let bin_type = instance.bin_type(bin_type_id);

    let tables = compute_dual_feasible_functions_tables(instance, bin_type);

    let mut best = DualFeasibleFunctionsCut::default();

    for (k_pos, &k) in tables.widths.iter().enumerate() {
        for (l_pos, &l) in tables.heights.iter().enumerate() {
            let f_w_bin = [
                f_ccm_0(bin_type.rect.x, k, bin_type.rect.x),
                f_ccm_1(
                    bin_type.rect.x,
                    k,
                    bin_type.rect.x,
                    tables.full_cardinality_w[k_pos],
                ),
                f_ccm_2(bin_type.rect.x, k, bin_type.rect.x),
            ];
            let f_h_bin = [
                f_ccm_0(bin_type.rect.y, l, bin_type.rect.y),
                f_ccm_1(
                    bin_type.rect.y,
                    l,
                    bin_type.rect.y,
                    tables.full_cardinality_h[l_pos],
                ),
                f_ccm_2(bin_type.rect.y, l, bin_type.rect.y),
            ];

            for (family_w, &f_w) in f_w_bin.iter().enumerate() {
                for (family_h, &f_h) in f_h_bin.iter().enumerate() {
                    let bin_coefficient = f_w * f_h;
                    if bin_coefficient <= 0 {
                        continue;
                    }

                    let mut sum = 0.0;
                    for &(item_type_id, copies) in selected_items {
                        let item_type = instance.item_type(item_type_id);
                        sum += (copies
                            * item_coefficient(
                                item_type,
                                family_w,
                                family_h,
                                k,
                                l,
                                bin_type.rect.x,
                                bin_type.rect.y,
                                tables.full_cardinality_w[k_pos],
                                &tables.excluded_cardinality_w[k_pos],
                                tables.full_cardinality_h[l_pos],
                                &tables.excluded_cardinality_h[l_pos],
                            )) as f64;
                    }

                    let violation = sum - bin_coefficient as f64;
                    if violation > best.violation {
                        best.found = true;
                        best.violation = violation;
                        best.bound = bin_coefficient as f64;
                        best.coefficients.clear();
                        best.coefficients
                            .reserve(instance.number_of_item_types() as usize);
                        for item_type_id in 0..instance.number_of_item_types() {
                            best.coefficients.push(item_coefficient(
                                instance.item_type(item_type_id),
                                family_w,
                                family_h,
                                k,
                                l,
                                bin_type.rect.x,
                                bin_type.rect.y,
                                tables.full_cardinality_w[k_pos],
                                &tables.excluded_cardinality_w[k_pos],
                                tables.full_cardinality_h[l_pos],
                                &tables.excluded_cardinality_h[l_pos],
                            ) as f64);
                        }
                    }
                }
            }
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rectangle::InstanceBuilder;

    /// Build the non-square-bin regression instance of upstream's test: a
    /// 200x100 bin and four copies of a non-oriented 55x70 item.
    fn non_square_bin_instance() -> Instance {
        let mut builder = InstanceBuilder::new();
        builder.add_bin_type(200, 100).unwrap();
        let item_type_id = builder.add_item_type(55, 70, false).unwrap();
        builder.set_item_type_copies(item_type_id, 4).unwrap();
        builder.build().unwrap()
    }

    #[test]
    fn ccm_functions_follow_their_branches() {
        // f_ccm_0: capacity - k = 70.
        assert_eq!(f_ccm_0(100, 30, 80), 100);
        assert_eq!(f_ccm_0(100, 30, 70), 70);
        assert_eq!(f_ccm_0(100, 30, 50), 50);
        assert_eq!(f_ccm_0(100, 30, 20), 0);

        // f_ccm_1: big branch takes the provided value, then k threshold.
        assert_eq!(f_ccm_1(100, 30, 80, 7), 7);
        assert_eq!(f_ccm_1(100, 30, 50, 7), 1);
        assert_eq!(f_ccm_1(100, 30, 30, 7), 1);
        assert_eq!(f_ccm_1(100, 30, 20, 7), 0);

        // f_ccm_2: big branch, exact-half branch and small branch.
        assert_eq!(f_ccm_2(100, 30, 80), 6);
        assert_eq!(f_ccm_2(100, 30, 50), 3);
        assert_eq!(f_ccm_2(100, 30, 29), 0);
        // Odd capacity: the exact-half branch does not apply, so the value is
        // 2 * (50 / 30) = 2 with integer division.
        assert_eq!(f_ccm_2(101, 30, 50), 2);
    }

    #[test]
    fn tables_match_the_hand_computed_regression_instance() {
        let instance = non_square_bin_instance();
        let tables = compute_dual_feasible_functions_tables(&instance, instance.bin_type(0));

        // Width axis: dims 55 and 70 are below half of 200, plus the
        // capacity/2 breakpoint 100.
        assert_eq!(tables.widths, vec![55, 70, 100]);
        // Height axis: 55 and 70 fold to 100 - 55 = 45 and 100 - 70 = 30,
        // plus the capacity/2 breakpoint 50.
        assert_eq!(tables.heights, vec![30, 45, 50]);

        // Maximum cardinality on the width axis: at most floor(200 / 55) = 3
        // items are "medium" for k = 55, floor(200 / 70) = 2 for k = 70, and
        // none for k = 100 (no dimension qualifies as medium).
        assert_eq!(tables.full_cardinality_w, vec![3, 2, 0]);
        // No dimension is medium on the height axis (both 55 and 70 exceed
        // half of the bin's height, 50).
        assert_eq!(tables.full_cardinality_h, vec![0, 0, 0]);

        // The only "big" dimensions are on the height axis: 55 and 70.
        assert!(tables.excluded_cardinality_w.iter().all(BTreeMap::is_empty));
        assert_eq!(
            tables.excluded_cardinality_h[0]
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            vec![55, 70]
        );
        assert!(tables
            .excluded_cardinality_h
            .iter()
            .all(|excluded| excluded.values().all(|&value| value == 0)));

        // f_ccm_0 x f_ccm_0 for (k, l) = (55, 50): 55 x 100 for the item's
        // nominal orientation, 70 x 100 for the rotated one; the minimum is
        // the coefficient of the non-oriented item type.
        let item_type = instance.item_type(0);
        assert_eq!(
            item_coefficient(
                item_type,
                0,
                0,
                55,
                50,
                instance.bin_type(0).rect.x,
                instance.bin_type(0).rect.y,
                tables.full_cardinality_w[0],
                &tables.excluded_cardinality_w[0],
                tables.full_cardinality_h[2],
                &tables.excluded_cardinality_h[2],
            ),
            5500
        );
    }

    /// Enumerate every non-decreasing multiset of positive lengths whose sum is
    /// at most `remaining`, starting with parts no larger than `max_part`.
    fn enumerate_multisets(
        max_part: Length,
        remaining: Length,
        current: &mut Vec<Length>,
        visit: &mut impl FnMut(&[Length]),
    ) {
        visit(current);
        for length in 1..=max_part.min(remaining) {
            current.push(length);
            enumerate_multisets(length, remaining - length, current, visit);
            current.pop();
        }
    }

    /// The three CCM families must be dual feasible functions: for any
    /// multiset of lengths that fits in a one-dimensional capacity `capacity`
    /// (i.e. whose sum is at most `capacity`), the sum of the coefficients
    /// must not exceed the coefficient of the capacity itself.
    ///
    /// This is the property the cut validity relies on. It exercises
    /// `f_ccm_1`'s excluded-cardinality bookkeeping through the same helpers
    /// the cut sweep uses (the multiset plays the role of the item types, one
    /// copy each, all of them square/oriented).
    #[test]
    fn ccm_families_are_dual_feasible_in_one_dimension() {
        for capacity in 2..=12 {
            for k in 1..=capacity / 2 {
                let mut current: Vec<Length> = Vec::new();
                enumerate_multisets(capacity, capacity, &mut current, &mut |lengths| {
                    let mut pool: Vec<(Length, ItemPos)> = Vec::new();
                    let mut big_values: Vec<Length> = Vec::new();
                    for &length in lengths {
                        if (k..=capacity / 2).contains(&length) {
                            pool.push((length, 1));
                        }
                        if length > capacity / 2 {
                            big_values.push(length);
                        }
                    }
                    pool.sort_unstable();
                    big_values.sort_unstable();
                    big_values.dedup();

                    let full_cardinality = greedy_maximum_cardinality(capacity, &pool);
                    let mut excluded_cardinality: BTreeMap<Length, ItemPos> = BTreeMap::new();
                    for &big_value in &big_values {
                        excluded_cardinality.insert(
                            big_value,
                            greedy_maximum_cardinality(capacity - big_value, &pool),
                        );
                    }
                    let f_bin = [
                        f_ccm_0(capacity, k, capacity),
                        f_ccm_1(capacity, k, capacity, full_cardinality),
                        f_ccm_2(capacity, k, capacity),
                    ];
                    let mut sums = [0i64; 3];
                    for &length in lengths {
                        for (family, sum) in sums.iter_mut().enumerate() {
                            *sum += eval_family(
                                family,
                                capacity,
                                k,
                                length,
                                full_cardinality,
                                &excluded_cardinality,
                            );
                        }
                    }
                    for (family, &sum) in sums.iter().enumerate() {
                        assert!(
                            sum <= f_bin[family],
                            "family {} is not dual feasible: capacity {}, k {}, lengths {:?}: \
                             {} > {}",
                            family,
                            capacity,
                            k,
                            lengths,
                            sum,
                            f_bin[family]
                        );
                    }
                });
            }
        }
    }

    #[test]
    fn finds_the_upstream_regression_cut() {
        let instance = non_square_bin_instance();
        let selected_items = vec![(0, instance.item_type(0).copies)];
        let cut = find_most_violated_dual_feasible_function_cut(&instance, 0, &selected_items);

        assert!(cut.found);
        assert!(cut.violation > 0.0);
        assert_eq!(
            cut.coefficients.len(),
            instance.number_of_item_types() as usize
        );
        // f_ccm_0 x f_ccm_0 at (k, l) = (55, 50): coefficient 5500 per copy,
        // bound 200 x 100 = 20000, sum 4 x 5500 = 22000.
        assert_eq!(cut.coefficients, vec![5500.0]);
        assert_eq!(cut.bound, 20000.0);
        assert_eq!(cut.violation, 2000.0);
    }
}
