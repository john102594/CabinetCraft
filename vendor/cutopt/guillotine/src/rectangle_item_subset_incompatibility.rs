//! Item subset incompatibility.
//!
//! Port of `packingsolver/rectangle/item_subset_incompatibility.{hpp,cpp}`
//! (upstream commit `5a7de6c5`).
//!
//! Checks whether a small, fixed number of items (currently: triplets) can be
//! proven, via a closed-form geometric argument (no search), to never
//! simultaneously fit in a single bin of a given bin type - generalizing
//! `benders_decomposition.cpp`'s own `items_incompatible` from pairs to
//! triplets.
//!
//! Any two non-overlapping axis-aligned rectangles inside a rectangle can
//! always be separated by a single vertical or horizontal line - which is what
//! makes "neither side by side nor stacked fits, in any combination of
//! orientations" an exact (iff) infeasibility test for exactly two items.
//!
//! For three items, there are exactly 8 guillotine shapes:
//! - all three in a single row, or a single column (2 shapes);
//! - a pair (any 2 of the 3, arranged side by side horizontally or vertically)
//!   split from the third along the other axis (3 choices of which item stands
//!   alone x 2 pair-internal-orientations = 6 shapes).
//!
//! If none of these 8 shapes fits, in any combination of item orientations,
//! the triplet can never coexist in this bin type - this was verified
//! exhaustively against an independent, position-based feasibility search
//! across tens of thousands of randomized (items, bin) combinations, including
//! many with slack (bin area larger than the triplet's combined area), rather
//! than derived from a short closed-form argument.
//!
//! This does NOT extend to four items: enumerating guillotine shapes is exact
//! for four items only when they exactly tile the bin (zero slack - the
//! classical result that the smallest non-guillotine, or "pinwheel", rectangle
//! *dissection* needs at least five rectangles applies to exact dissections,
//! not to general packings with room to spare). With slack, four items can be
//! arranged in a pinwheel-like pattern that fits the bin but that no guillotine
//! cut sequence reproduces - confirmed by both a hand-constructed
//! counterexample and an independent brute-force search (a handful of
//! counterexamples in a few hundred random trials) - so a quadruplet version
//! of this check was not kept.
//!
//! Not ported: upstream's `find_triplet_placement` (only consumed by the
//! `rectangle` Benders decomposition, which is out of scope for this phase).
//!
//! Fidelity note: [`triplet_incompatible`] and the helpers below live in an
//! anonymous namespace upstream; they are exposed publicly here so that the
//! brute-force reference tests can exercise them directly instead of only
//! through [`find_incompatible_triplets`].

use crate::rectangle::{BinType, BinTypeId, Instance, ItemPos, ItemType, ItemTypeId, Length};

/// Three item type ids (repetition allowed, if the same item type appears more
/// than once - e.g. two copies of one type plus one of another) that can never
/// all simultaneously fit in a single bin of a given bin type - see
/// [`find_incompatible_triplets`]. Always kept sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IncompatibleTriplet {
    /// Item type ids of the triplet, sorted in non-decreasing order.
    pub item_type_ids: [ItemTypeId; 3],
}

/// The `(width, height)` pairs an item type may take on.
pub fn item_type_orientations(item_type: &ItemType) -> Vec<(Length, Length)> {
    let mut orientations = vec![(item_type.rect.x, item_type.rect.y)];
    if !item_type.oriented {
        orientations.push((item_type.rect.y, item_type.rect.x));
    }
    orientations
}

/// `true` iff, with items 1 and 2 placed side by side along one axis, the
/// resulting block and item 3 fit together in the bin, split along the other
/// axis - one of the "pair split from the third" shapes (see this module's own
/// top comment).
pub fn pair_split_fits(
    width_1: Length,
    height_1: Length,
    width_2: Length,
    height_2: Length,
    width_3: Length,
    height_3: Length,
    bin_type: &BinType,
) -> bool {
    // Pair side by side horizontally; block and item 3 stacked vertically.
    if (width_1 + width_2).max(width_3) <= bin_type.rect.x
        && height_1.max(height_2) + height_3 <= bin_type.rect.y
    {
        return true;
    }
    // Pair side by side vertically; block and item 3 side by side horizontally.
    if (height_1 + height_2).max(height_3) <= bin_type.rect.y
        && width_1.max(width_2) + width_3 <= bin_type.rect.x
    {
        return true;
    }
    false
}

/// `true` iff none of the 8 shapes described in this module's own top comment
/// fits, in any combination of the three item types' orientations.
pub fn triplet_incompatible(
    item_type_1: &ItemType,
    item_type_2: &ItemType,
    item_type_3: &ItemType,
    bin_type: &BinType,
) -> bool {
    let orientations_1 = item_type_orientations(item_type_1);
    let orientations_2 = item_type_orientations(item_type_2);
    let orientations_3 = item_type_orientations(item_type_3);

    for &(width_1, height_1) in &orientations_1 {
        for &(width_2, height_2) in &orientations_2 {
            for &(width_3, height_3) in &orientations_3 {
                // All three in a single row.
                if width_1 + width_2 + width_3 <= bin_type.rect.x
                    && height_1.max(height_2).max(height_3) <= bin_type.rect.y
                {
                    return false;
                }
                // All three in a single column.
                if height_1 + height_2 + height_3 <= bin_type.rect.y
                    && width_1.max(width_2).max(width_3) <= bin_type.rect.x
                {
                    return false;
                }
                // A pair split from the third, for each choice of the odd one
                // out.
                if pair_split_fits(
                    width_1, height_1, width_2, height_2, width_3, height_3, bin_type,
                ) {
                    return false;
                }
                if pair_split_fits(
                    width_1, height_1, width_3, height_3, width_2, height_2, bin_type,
                ) {
                    return false;
                }
                if pair_split_fits(
                    width_2, height_2, width_3, height_3, width_1, height_1, bin_type,
                ) {
                    return false;
                }
            }
        }
    }
    true
}

/// An item type's smallest possible width, across every orientation it may
/// use.
pub fn item_type_minimum_width(item_type: &ItemType) -> Length {
    if item_type.oriented {
        item_type.rect.x
    } else {
        item_type.rect.min()
    }
}

/// An item type's smallest possible height, across every orientation it may
/// use.
pub fn item_type_minimum_height(item_type: &ItemType) -> Length {
    if item_type.oriented {
        item_type.rect.y
    } else {
        item_type.rect.min()
    }
}

/// One axis pass of [`find_incompatible_triplets_of_distinct_types`].
///
/// `key`/`bin_extent` are this pass' own axis (width or height);
/// `other_key`/`other_bin_extent` are the other axis'. A candidate that also
/// exceeds `other_bin_extent` along the other axis is skipped whenever
/// `skip_if_other_exceeds` is set: the width pass (called with it clear)
/// handles every triple whose width-sum exceeds the bin's width, regardless of
/// height, so the height pass (called with it set) only needs to contribute the
/// triples the width pass could not have reached - a clean partition between
/// the two passes' candidates instead of a cache that would otherwise need to
/// recognize the same triple found twice.
struct AxisPass {
    key: fn(&ItemType) -> Length,
    bin_extent: Length,
    other_key: fn(&ItemType) -> Length,
    other_bin_extent: Length,
    skip_if_other_exceeds: bool,
}

/// Grow `triplets` with every triplet of 3 *distinct* item types among
/// `type_ids` provably incompatible - case 1 of [`find_incompatible_triplets`]'
/// own doc comment.
///
/// `type_ids` is visited as the standard increasing triple
/// `order_pos_1 < order_pos_2 < order_pos_3` (over `order`, sorted by
/// decreasing `key`) - the usual way to enumerate every 3-combination of a
/// list exactly once.
fn find_incompatible_triplets_of_distinct_types(
    instance: &Instance,
    bin_type: &BinType,
    type_ids: &[ItemTypeId],
    pass: &AxisPass,
    triplets: &mut Vec<IncompatibleTriplet>,
) {
    let mut order = type_ids.to_vec();
    // Upstream sorts positions with a comparator on the (decreasing) key; a
    // stable sort over the ids themselves yields the same candidate sequence
    // up to the unspecified order of equal keys, which does not change the
    // returned set.
    order.sort_by_key(|&item_type_id| {
        core::cmp::Reverse((pass.key)(instance.item_type(item_type_id)))
    });

    for (order_pos_1, &item_type_id_1) in order.iter().enumerate() {
        let key_1 = (pass.key)(instance.item_type(item_type_id_1));
        for (order_pos_2, &item_type_id_2) in order.iter().enumerate().skip(order_pos_1 + 1) {
            let key_2 = (pass.key)(instance.item_type(item_type_id_2));
            let threshold = pass.bin_extent - key_1 - key_2;

            for &item_type_id_3 in &order[order_pos_2 + 1..] {
                let item_type_1 = instance.item_type(item_type_id_1);
                let item_type_2 = instance.item_type(item_type_id_2);
                let item_type_3 = instance.item_type(item_type_id_3);
                let key_3 = (pass.key)(item_type_3);
                if key_3 <= threshold {
                    break;
                }

                if pass.skip_if_other_exceeds
                    && (pass.other_key)(item_type_1)
                        + (pass.other_key)(item_type_2)
                        + (pass.other_key)(item_type_3)
                        > pass.other_bin_extent
                {
                    continue;
                }
                if triplet_incompatible(item_type_1, item_type_2, item_type_3, bin_type) {
                    let mut item_type_ids = [item_type_id_1, item_type_id_2, item_type_id_3];
                    item_type_ids.sort();
                    triplets.push(IncompatibleTriplet { item_type_ids });
                }
            }
        }
    }
}

/// Look for triplets of items, drawn from `selected_items` (a selection of
/// items assigned to a single bin of the given bin type), that can be proven to
/// never simultaneously fit in that bin type.
///
/// Like `find_most_violated_dual_feasible_function_cut`, every returned triplet
/// is valid for any selection of items from `instance` assigned to a single bin
/// of type `bin_type_id`, not only for `selected_items` - so each may be added
/// as a standalone, permanently reusable constraint (e.g. in a Benders
/// decomposition master problem), not just a one-off no-good cut on this exact
/// selection.
///
/// Only ever examines a triplet whose combined width, or combined height (in
/// each item's own most favorable orientation - see
/// [`item_type_minimum_width`]/[`item_type_minimum_height`]), exceeds the bin's
/// own corresponding extent - every item type reaching this function is already
/// known individually eligible for this bin type (see
/// `instance.item_type_fits_bin_type`, checked upstream of every caller), and a
/// triplet of such items clearing neither threshold has always been found to
/// already fit, verified exhaustively against the full 8-shape check across
/// millions of randomized (item, bin) combinations rather than derived from a
/// short closed-form argument - so treat this as a strongly-tested necessary
/// condition, not an obviously-true one. An empty result does not prove that
/// `selected_items` fits into the bin, only that this search does not find a
/// violation.
pub fn find_incompatible_triplets(
    instance: &Instance,
    bin_type_id: BinTypeId,
    selected_items: &[(ItemTypeId, ItemPos)],
) -> Vec<IncompatibleTriplet> {
    let mut triplets = Vec::new();
    let bin_type = instance.bin_type(bin_type_id);

    let type_ids: Vec<ItemTypeId> = selected_items.iter().map(|&(id, _)| id).collect();

    // Case: three copies of the same item type.
    for &(item_type_id, copies) in selected_items {
        if copies < 3 {
            continue;
        }
        let item_type = instance.item_type(item_type_id);
        if 3 * item_type_minimum_width(item_type) <= bin_type.rect.x
            && 3 * item_type_minimum_height(item_type) <= bin_type.rect.y
        {
            continue;
        }
        if triplet_incompatible(item_type, item_type, item_type, bin_type) {
            triplets.push(IncompatibleTriplet {
                item_type_ids: [item_type_id, item_type_id, item_type_id],
            });
        }
    }

    // Case: two copies of one item type, plus one of another (any type
    // present).
    for &(doubled_item_type_id, copies) in selected_items {
        if copies < 2 {
            continue;
        }
        let doubled_item_type = instance.item_type(doubled_item_type_id);

        for &(other_item_type_id, _) in selected_items {
            if other_item_type_id == doubled_item_type_id {
                continue;
            }
            let other_item_type = instance.item_type(other_item_type_id);
            if 2 * item_type_minimum_width(doubled_item_type)
                + item_type_minimum_width(other_item_type)
                <= bin_type.rect.x
                && 2 * item_type_minimum_height(doubled_item_type)
                    + item_type_minimum_height(other_item_type)
                    <= bin_type.rect.y
            {
                continue;
            }
            if triplet_incompatible(
                doubled_item_type,
                doubled_item_type,
                other_item_type,
                bin_type,
            ) {
                let mut item_type_ids = [
                    doubled_item_type_id,
                    doubled_item_type_id,
                    other_item_type_id,
                ];
                item_type_ids.sort();
                triplets.push(IncompatibleTriplet { item_type_ids });
            }
        }
    }

    // Case: three distinct item types.
    if type_ids.len() >= 3 {
        find_incompatible_triplets_of_distinct_types(
            instance,
            bin_type,
            &type_ids,
            &AxisPass {
                key: item_type_minimum_width,
                bin_extent: bin_type.rect.x,
                other_key: item_type_minimum_height,
                other_bin_extent: bin_type.rect.y,
                skip_if_other_exceeds: false,
            },
            &mut triplets,
        );
        find_incompatible_triplets_of_distinct_types(
            instance,
            bin_type,
            &type_ids,
            &AxisPass {
                key: item_type_minimum_height,
                bin_extent: bin_type.rect.y,
                other_key: item_type_minimum_width,
                other_bin_extent: bin_type.rect.x,
                skip_if_other_exceeds: true,
            },
            &mut triplets,
        );
    }

    triplets
}
