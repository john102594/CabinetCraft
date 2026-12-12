//! Tests of the `rectangle` item subset incompatibility module.
//!
//! Ports `packingsolver/test/rectangle/item_subset_incompatibility_test.cpp`
//! (the five `RectangleTripletIncompatibility` tests) and adds an independent
//! brute-force reference: the 8 guillotine shapes of a triplet are enumerated
//! by recursively splitting the item set in two along either axis, instead of
//! with the closed-form row/column/pair-split formulas the port uses.
//!
//! The brute-force reference is checked against both public predicates:
//! - [`triplet_incompatible`] on exhaustive small domains and on random
//!   triplets (rotatable and non-rotatable item types);
//! - [`find_incompatible_triplets`] on random selections and on the upstream
//!   `data/rectangle/tests/knapsack_incompatible_item_pair` instance:
//!   every flagged triplet must fit in none of the 8 shapes, and every
//!   triplet which does fit in some shape must not be flagged.
//!
//! The reference expects three items, mirroring this phase's scope.

use std::path::PathBuf;

use guillotine::rectangle::{
    BinType, Instance, InstanceBuilder, ItemType, ItemTypeId, Length, Objective, Rectangle,
};
use guillotine::rectangle_item_subset_incompatibility::{
    find_incompatible_triplets, item_type_minimum_height, item_type_minimum_width,
    item_type_orientations, pair_split_fits, triplet_incompatible, IncompatibleTriplet,
};

/// One `(width, height)` pair.
type Dims = (Length, Length);

////////////////////////////////////////////////////////////////////////////////
// Helpers.
////////////////////////////////////////////////////////////////////////////////

/// The `(width, height)` pairs an item type may take on, computed
/// independently of the module under test.
fn reference_orientations(item_type: &ItemType) -> Vec<Dims> {
    let mut orientations = vec![(item_type.rect.x, item_type.rect.y)];
    if !item_type.oriented {
        orientations.push((item_type.rect.y, item_type.rect.x));
    }
    orientations
}

/// An item type's smallest possible width, computed independently of the
/// module under test.
fn reference_minimum_width(item_type: &ItemType) -> Length {
    if item_type.oriented {
        item_type.rect.x
    } else {
        item_type.rect.min()
    }
}

/// An item type's smallest possible height, computed independently of the
/// module under test.
fn reference_minimum_height(item_type: &ItemType) -> Length {
    if item_type.oriented {
        item_type.rect.y
    } else {
        item_type.rect.min()
    }
}

fn item_type(x: Length, y: Length, oriented: bool) -> ItemType {
    ItemType {
        rect: Rectangle::new(x, y),
        oriented,
        ..ItemType::default()
    }
}

/// Every bounding box reachable by a guillotine arrangement of `items` (one
/// entry per item, containing each orientation the item may take on).
///
/// Recursively splits the item set in two non-empty parts and combines the two
/// sub-bounding-boxes along either axis: `(wa + wb, max(ha, hb))` for a
/// left/right split and `(max(wa, wb), ha + hb)` for a bottom/top split. For
/// exactly three items this enumerates exactly the 8 guillotine shapes of the
/// module's top comment (the two row/column shapes plus the 3 choices of the
/// odd item out times 2 pair-internal orientations); unlike the module's
/// closed-form formulas, it never names those shapes explicitly.
fn guillotine_bounding_boxes(items: &[Vec<Dims>]) -> Vec<Dims> {
    let n = items.len();
    assert!(
        n <= 3,
        "the brute-force reference is written for at most 3 items"
    );
    let mut shapes: Vec<Vec<Dims>> = vec![Vec::new(); 1 << n];
    for (item_pos, orientations) in items.iter().enumerate() {
        shapes[1 << item_pos] = orientations.clone();
    }
    for mask in 1..(1usize << n) {
        if mask.count_ones() == 1 {
            continue;
        }
        let mut boxes = Vec::new();
        let mut sub: usize = (mask - 1) & mask;
        while sub != 0 {
            let other = mask ^ sub;
            // Each unordered split once; `sub` and `other` are both proper
            // subsets of `mask`, hence already computed.
            if sub < other {
                for &(width_a, height_a) in &shapes[sub] {
                    for &(width_b, height_b) in &shapes[other] {
                        boxes.push((width_a + width_b, height_a.max(height_b)));
                        boxes.push((width_a.max(width_b), height_a + height_b));
                    }
                }
            }
            sub = (sub - 1) & mask;
        }
        boxes.sort_unstable();
        boxes.dedup();
        shapes[mask] = boxes;
    }
    let full = (1 << n) - 1;
    shapes[full].clone()
}

/// `true` iff some guillotine arrangement of `items` fits in the bin.
fn brute_force_guillotine_fits(items: &[&ItemType], bin: Dims) -> bool {
    let orientations: Vec<Vec<Dims>> = items
        .iter()
        .map(|item| reference_orientations(item))
        .collect();
    guillotine_bounding_boxes(&orientations)
        .iter()
        .any(|&(width, height)| width <= bin.0 && height <= bin.1)
}

/// The triplet keys (`[item_type_ids; 3]`, sorted) of a ported result.
fn triplet_keys(triplets: &[IncompatibleTriplet]) -> Vec<[ItemTypeId; 3]> {
    triplets
        .iter()
        .map(|triplet| triplet.item_type_ids)
        .collect()
}

/// Aggregated `selected_items` of an instance: one entry per item type, with
/// the instance's own number of copies.
fn all_selected_items(instance: &Instance) -> Vec<(ItemTypeId, i64)> {
    (0..instance.number_of_item_types())
        .map(|item_type_id| (item_type_id, instance.item_type(item_type_id).copies))
        .collect()
}

/// Deterministic LCG so the randomized tests are reproducible without adding a
/// dependency.
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    /// Uniform value in `0..max_exclusive` (`max_exclusive > 0`).
    fn uniform(&mut self, max_exclusive: u64) -> u64 {
        assert!(max_exclusive > 0);
        self.next_u64() % max_exclusive
    }
}

////////////////////////////////////////////////////////////////////////////////
// Ported upstream tests.
////////////////////////////////////////////////////////////////////////////////

#[test]
fn three_equal_squares_too_big_for_the_bin() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    let instance = instance_builder.build().unwrap();

    let selected_items = [(0, 1), (1, 1), (2, 1)];
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    assert_eq!(triplets.len(), 1);
    assert_eq!(triplets[0].item_type_ids[0], 0);
    assert_eq!(triplets[0].item_type_ids[1], 1);
    assert_eq!(triplets[0].item_type_ids[2], 2);
}

#[test]
fn three_equal_squares_fit_via_pair_split() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(4, 4, true).unwrap();
    instance_builder.add_item_type(4, 4, true).unwrap();
    instance_builder.add_item_type(4, 4, true).unwrap();
    let instance = instance_builder.build().unwrap();

    let selected_items = [(0, 1), (1, 1), (2, 1)];
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    assert_eq!(triplets.len(), 0);
}

#[test]
fn pair_split_shapes_all_fail_despite_fitting_area() {
    // Area 36 + 24 + 24 = 84 <= 100 (the bin's own area), so this specifically
    // exercises the pair-split shapes failing, not just a trivial area/row/
    // column argument.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    instance_builder.add_item_type(6, 4, true).unwrap();
    instance_builder.add_item_type(6, 4, true).unwrap();
    let instance = instance_builder.build().unwrap();

    let selected_items = [(0, 1), (1, 1), (2, 1)];
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    assert_eq!(triplets.len(), 1);
    assert_eq!(triplets[0].item_type_ids[0], 0);
    assert_eq!(triplets[0].item_type_ids[1], 1);
    assert_eq!(triplets[0].item_type_ids[2], 2);
}

#[test]
fn extra_small_item_does_not_hide_the_violation_or_get_flagged_itself() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    instance_builder.add_item_type(6, 4, true).unwrap();
    instance_builder.add_item_type(6, 4, true).unwrap();
    instance_builder.add_item_type(1, 1, true).unwrap();
    let instance = instance_builder.build().unwrap();

    let selected_items = [(0, 1), (1, 1), (2, 1), (3, 1)];
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    let mut found_expected_triplet = false;
    for triplet in &triplets {
        if triplet.item_type_ids[0] == 0
            && triplet.item_type_ids[1] == 1
            && triplet.item_type_ids[2] == 2
        {
            found_expected_triplet = true;
        }
        assert_ne!(triplet.item_type_ids[0], 3);
        assert_ne!(triplet.item_type_ids[1], 3);
        assert_ne!(triplet.item_type_ids[2], 3);
    }
    assert!(found_expected_triplet);
}

#[test]
fn repeated_item_type() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(6, 6, true).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    instance_builder.add_item_type(6, 4, true).unwrap();
    let instance = instance_builder.build().unwrap();

    let selected_items = [(0, 2), (1, 1)];
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    assert_eq!(triplets.len(), 1);
    assert_eq!(triplets[0].item_type_ids[0], 0);
    assert_eq!(triplets[0].item_type_ids[1], 0);
    assert_eq!(triplets[0].item_type_ids[2], 1);
}

////////////////////////////////////////////////////////////////////////////////
// Orientation and helper tests.
////////////////////////////////////////////////////////////////////////////////

#[test]
fn helpers_expose_orientations_and_minimum_dimensions() {
    let oriented = item_type(6, 4, true);
    let rotatable = item_type(6, 4, false);

    assert_eq!(item_type_orientations(&oriented), vec![(6, 4)]);
    assert_eq!(item_type_orientations(&rotatable), vec![(6, 4), (4, 6)]);

    assert_eq!(item_type_minimum_width(&oriented), 6);
    assert_eq!(item_type_minimum_height(&oriented), 4);
    assert_eq!(item_type_minimum_width(&rotatable), 4);
    assert_eq!(item_type_minimum_height(&rotatable), 4);
}

#[test]
fn rotation_can_make_a_triplet_feasible() {
    // Three 6x4 rectangles in a 10x10 bin: stacking two of them vertically
    // gives a 6x8 block, and the third one rotated to 4x6 fits beside it
    // (10x8), so the rotatable triplet fits. With non-rotatable item types the
    // same triplet does not fit in any of the 8 shapes.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    for _ in 0..3 {
        instance_builder.add_item_type(6, 4, false).unwrap();
    }
    let instance = instance_builder.build().unwrap();
    let selected_items = [(0, 1), (1, 1), (2, 1)];
    assert_eq!(
        find_incompatible_triplets(&instance, 0, &selected_items),
        Vec::new(),
    );

    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Feasibility);
    instance_builder.add_bin_type(10, 10).unwrap();
    for _ in 0..3 {
        instance_builder.add_item_type(6, 4, true).unwrap();
    }
    let instance = instance_builder.build().unwrap();
    assert_eq!(
        find_incompatible_triplets(&instance, 0, &selected_items),
        vec![IncompatibleTriplet {
            item_type_ids: [0, 1, 2],
        }],
    );

    // The raw shape predicate agrees with the placement described above: a
    // vertical pair of 6x4 items plus a 4x6 item side by side fits.
    assert!(pair_split_fits(6, 4, 6, 4, 4, 6, instance.bin_type(0)));
    assert!(!pair_split_fits(6, 4, 6, 4, 6, 4, instance.bin_type(0)));
}

////////////////////////////////////////////////////////////////////////////////
// Brute-force reference checks.
////////////////////////////////////////////////////////////////////////////////

#[test]
fn triplet_incompatible_matches_brute_force_exhaustive() {
    // Exhaustive over every triplet (repetitions included) of item types with
    // both sides in 1..=4 and both orientations, for every bin in 1..=4 x
    // 1..=4.
    let mut item_types = Vec::new();
    for x in 1..=4 {
        for y in 1..=4 {
            for oriented in [false, true] {
                item_types.push(item_type(x, y, oriented));
            }
        }
    }
    assert_eq!(item_types.len(), 32);

    for bin_x in 1..=4 {
        for bin_y in 1..=4 {
            let bin_type = BinType::new(bin_x, bin_y);
            for item_type_1 in &item_types {
                for item_type_2 in &item_types {
                    for item_type_3 in &item_types {
                        let incompatible =
                            triplet_incompatible(item_type_1, item_type_2, item_type_3, &bin_type);
                        let items = [item_type_1, item_type_2, item_type_3];
                        let fits = brute_force_guillotine_fits(&items, (bin_x, bin_y));
                        assert_eq!(
                            incompatible, !fits,
                            "mismatch for items {item_type_1:?} / {item_type_2:?} / \
                             {item_type_3:?} in bin {bin_x}x{bin_y}",
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn triplet_incompatible_matches_brute_force_random() {
    let mut rng = Lcg::new(0x5eed_0074_7e57);
    for _ in 0..20_000 {
        let bin_x = 1 + rng.uniform(40) as Length;
        let bin_y = 1 + rng.uniform(40) as Length;
        let bin_type = BinType::new(bin_x, bin_y);

        let mut random_item_type = || {
            let max_side = bin_x.max(bin_y);
            let x = 1 + rng.uniform(max_side as u64) as Length;
            let y = 1 + rng.uniform(max_side as u64) as Length;
            let oriented = rng.uniform(2) == 0;
            item_type(x, y, oriented)
        };
        let item_type_1 = random_item_type();
        let item_type_2 = random_item_type();
        let item_type_3 = random_item_type();

        let incompatible =
            triplet_incompatible(&item_type_1, &item_type_2, &item_type_3, &bin_type);
        let items = [&item_type_1, &item_type_2, &item_type_3];
        let fits = brute_force_guillotine_fits(&items, (bin_x, bin_y));
        assert_eq!(
            incompatible, !fits,
            "mismatch for items {item_type_1:?} / {item_type_2:?} / {item_type_3:?} \
             in bin {bin_x}x{bin_y}",
        );
    }
}

/// Triple `(item_type_1, item_type_2)` of item types with repetition allowed,
/// plus the selection-bookkeeping needed by [`reference_expected_triplets`].
fn reference_expected_triplets(
    instance: &Instance,
    selected_items: &[(ItemTypeId, i64)],
) -> Vec<[ItemTypeId; 3]> {
    let bin_type = instance.bin_type(0);
    let bin = (bin_type.rect.x, bin_type.rect.y);
    let item_types = instance.item_types();
    let mut expected = Vec::new();

    // {a, a, a}: only when the selection holds at least 3 copies of a.
    for &(item_type_id, copies) in selected_items {
        if copies < 3 {
            continue;
        }
        let item = &item_types[item_type_id as usize];
        // The upward-filter used by the port (see the module's own doc
        // comment): a triplet clearing neither extent is not examined.
        let clears_a_threshold = !(3 * reference_minimum_width(item) <= bin.0
            && 3 * reference_minimum_height(item) <= bin.1);
        if clears_a_threshold && !brute_force_guillotine_fits(&[item, item, item], bin) {
            expected.push([item_type_id, item_type_id, item_type_id]);
        }
    }

    // {a, a, b}: only when the selection holds at least 2 copies of a.
    for &(doubled_item_type_id, copies) in selected_items {
        if copies < 2 {
            continue;
        }
        let doubled_item_type = &item_types[doubled_item_type_id as usize];
        for &(other_item_type_id, _) in selected_items {
            if other_item_type_id == doubled_item_type_id {
                continue;
            }
            let other_item_type = &item_types[other_item_type_id as usize];
            let clears_a_threshold = !(2 * reference_minimum_width(doubled_item_type)
                + reference_minimum_width(other_item_type)
                <= bin.0
                && 2 * reference_minimum_height(doubled_item_type)
                    + reference_minimum_height(other_item_type)
                    <= bin.1);
            if clears_a_threshold
                && !brute_force_guillotine_fits(
                    &[doubled_item_type, doubled_item_type, other_item_type],
                    bin,
                )
            {
                let mut item_type_ids = [
                    doubled_item_type_id,
                    doubled_item_type_id,
                    other_item_type_id,
                ];
                item_type_ids.sort();
                expected.push(item_type_ids);
            }
        }
    }

    // {a, b, c} distinct: only enumerated when the selection has >= 3 entries.
    if selected_items.len() >= 3 {
        for pos_1 in 0..selected_items.len() {
            for pos_2 in pos_1 + 1..selected_items.len() {
                for pos_3 in pos_2 + 1..selected_items.len() {
                    let item_type_ids = [
                        selected_items[pos_1].0,
                        selected_items[pos_2].0,
                        selected_items[pos_3].0,
                    ];
                    let items = [
                        &item_types[item_type_ids[0] as usize],
                        &item_types[item_type_ids[1] as usize],
                        &item_types[item_type_ids[2] as usize],
                    ];
                    let minimum_width_sum = items
                        .iter()
                        .map(|item| reference_minimum_width(item))
                        .sum::<Length>();
                    let minimum_height_sum = items
                        .iter()
                        .map(|item| reference_minimum_height(item))
                        .sum::<Length>();
                    let clears_a_threshold =
                        minimum_width_sum > bin.0 || minimum_height_sum > bin.1;
                    if clears_a_threshold && !brute_force_guillotine_fits(&items, bin) {
                        let mut item_type_ids = item_type_ids;
                        item_type_ids.sort();
                        expected.push(item_type_ids);
                    }
                }
            }
        }
    }

    expected.sort_unstable();
    expected
}

#[test]
fn find_incompatible_triplets_matches_brute_force_reference_random() {
    let mut rng = Lcg::new(0x1d1f_2026);
    for case in 0..200 {
        let bin_x = 4 + rng.uniform(27) as Length;
        let bin_y = 4 + rng.uniform(27) as Length;
        let mut instance_builder = InstanceBuilder::new();
        instance_builder.set_objective(Objective::Feasibility);
        instance_builder.add_bin_type(bin_x, bin_y).unwrap();

        let number_of_item_types = 2 + rng.uniform(4) as usize;
        let max_side = bin_x.min(bin_y);
        let mut item_type_ids = Vec::new();
        for _ in 0..number_of_item_types {
            // Every item type fits individually in the bin (the upstream
            // caller's invariant).
            let x = 1 + rng.uniform(max_side as u64) as Length;
            let y = 1 + rng.uniform(max_side as u64) as Length;
            let oriented = rng.uniform(2) == 0;
            item_type_ids.push(instance_builder.add_item_type(x, y, oriented).unwrap());
        }
        let instance = instance_builder.build().unwrap();

        // Random selection: random non-empty subset of the item types, with a
        // random number of copies in 1..=3.
        let mut selected_items: Vec<(ItemTypeId, i64)> = Vec::new();
        for &item_type_id in &item_type_ids {
            if rng.uniform(4) == 0 {
                continue;
            }
            selected_items.push((item_type_id, 1 + rng.uniform(3) as i64));
        }
        if selected_items.is_empty() {
            selected_items.push((item_type_ids[0], 1));
        }

        let triplets = find_incompatible_triplets(&instance, 0, &selected_items);
        let keys = triplet_keys(&triplets);
        for key in &keys {
            assert!(
                key[0] <= key[1] && key[1] <= key[2],
                "unsorted triplet: {key:?}"
            );
        }
        let mut sorted_keys = keys.clone();
        sorted_keys.sort_unstable();
        assert!(
            sorted_keys.windows(2).all(|window| window[0] < window[1]),
            "duplicate triplet in case {case}: {keys:?}",
        );

        let expected = reference_expected_triplets(&instance, &selected_items);
        assert_eq!(
            sorted_keys, expected,
            "case {case}: bin {bin_x}x{bin_y}, items {:?}, selection {selected_items:?}",
            item_type_ids,
        );
    }
}

////////////////////////////////////////////////////////////////////////////////
// Data-driven check against the upstream test data.
////////////////////////////////////////////////////////////////////////////////

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn test_data_directory() -> PathBuf {
    repo_root().join("packingsolver/data/rectangle/tests/knapsack_incompatible_item_pair")
}

#[test]
fn data_knapsack_incompatible_item_pair() {
    let directory = test_data_directory();
    if !directory.join("bins.csv").exists() {
        eprintln!(
            "skipping: {} not found (the C++ upstream checkout is required)",
            directory.display()
        );
        return;
    }

    let mut instance_builder = InstanceBuilder::new();
    instance_builder
        .read_bin_types(directory.join("bins.csv"))
        .unwrap();
    instance_builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    instance_builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    let instance = instance_builder.build().unwrap();

    assert_eq!(instance.number_of_bin_types(), 1);
    assert_eq!(instance.bin_type(0).rect, Rectangle::new(20, 10));
    assert_eq!(instance.number_of_item_types(), 2);

    let selected_items = all_selected_items(&instance);
    assert_eq!(selected_items, vec![(0, 4), (1, 1)]);
    let triplets = find_incompatible_triplets(&instance, 0, &selected_items);

    // Only {10x5, 10x5, 11x6} fails: {10x5, 10x5, 10x5} fits (two side by
    // side on the bottom, one above them), while no orientation combination
    // and no pair-split shape fits {10x5, 10x5, 11x6} in the 20x10 bin.
    assert_eq!(
        triplets,
        vec![IncompatibleTriplet {
            item_type_ids: [0, 0, 1],
        }],
    );

    let item_types = instance.item_types();
    let bin = (instance.bin_type(0).rect.x, instance.bin_type(0).rect.y);
    let selected_triplets = reference_expected_triplets(&instance, &selected_items);
    assert_eq!(triplet_keys(&triplets), selected_triplets);
    for key in &selected_triplets {
        let items = [
            &item_types[key[0] as usize],
            &item_types[key[1] as usize],
            &item_types[key[2] as usize],
        ];
        assert!(
            !brute_force_guillotine_fits(&items, bin),
            "flagged triplet {key:?} fits in some guillotine shape",
        );
    }
    // The triplet of three copies of the 10x5 item type is feasible (two side
    // by side on the bottom, one above them) and must not be flagged.
    let first_item = &item_types[0];
    assert!(brute_force_guillotine_fits(
        &[first_item, first_item, first_item],
        bin,
    ));
    assert!(!triplets
        .iter()
        .any(|triplet| triplet.item_type_ids == [0, 0, 0]));
}
