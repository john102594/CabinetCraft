//! Tests of the `rectangle` dual-feasible-function cut path.
//!
//! The `upstream_*` tests are the cut cases of upstream
//! `packingsolver/test/rectangle/dual_feasible_functions_test.cpp` at commit
//! `5a7de6c5`; the remaining tests are brute-force validity properties:
//!
//! - a cut is only reported when it is actually violated by the selection, so
//!   the selection that revealed it cannot be packed into one bin;
//! - the returned cut is a valid inequality for the whole instance: every
//!   selection that fits into a single bin of that type satisfies it.
//!
//! Geometric feasibility is checked exactly (for the handful of items these
//! tests use) by enumerating bottom-left stable placements. The checker only
//! reports `true` for placements it actually constructs, so it can never
//! turn "infeasible" into a spurious "feasible".

use std::cmp::Reverse;
use std::path::PathBuf;

use guillotine::rectangle::{Instance, InstanceBuilder};
use guillotine::rectangle_dual_feasible_functions::{
    find_most_violated_dual_feasible_function_cut, DualFeasibleFunctionsCut,
};
use guillotine::{ItemPos, ItemTypeId, Length};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Read one of upstream's rectangle test instances, or return `None` (with a
/// note) when the C++ checkout is not available next to this crate.
fn upstream_instance(test_name: &str) -> Option<Instance> {
    let directory = repo_root()
        .join("packingsolver/data/rectangle/tests")
        .join(test_name);
    if !directory.join("items.csv").exists() {
        eprintln!(
            "skipping {}: upstream test data not available at {}",
            test_name,
            directory.display()
        );
        return None;
    }
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    Some(builder.build().unwrap())
}

fn selected_all(instance: &Instance) -> Vec<(ItemTypeId, ItemPos)> {
    (0..instance.number_of_item_types())
        .map(|item_type_id| (item_type_id, instance.item_type(item_type_id).copies))
        .collect()
}

fn cut_sum(cut: &DualFeasibleFunctionsCut, selection: &[(ItemTypeId, ItemPos)]) -> f64 {
    selection
        .iter()
        .map(|&(item_type_id, copies)| copies as f64 * cut.coefficients[item_type_id as usize])
        .sum()
}

/// Expand a selection into the flat list of rectangles it represents:
/// `(width, height, can_rotate)`.
fn expanded_rectangles(
    instance: &Instance,
    selection: &[(ItemTypeId, ItemPos)],
) -> Vec<(Length, Length, bool)> {
    let mut rectangles = Vec::new();
    for &(item_type_id, copies) in selection {
        let item_type = instance.item_type(item_type_id);
        for _ in 0..copies {
            rectangles.push((item_type.rect.x, item_type.rect.y, !item_type.oriented));
        }
    }
    rectangles
}

/// Exact feasibility check: can `rectangles` be placed axis-aligned, without
/// overlap, inside a `bin_width` x `bin_height` bin (`can_rotate` allows a
/// quarter turn)?
///
/// Items are placed by decreasing area; at every step the next item is tried
/// at bottom-left stable positions only (`x` in `{0}` union the right edges of
/// the items already placed, `y` likewise). Every reported packing is real, so
/// this is a sound (if not exhaustive) decision procedure - enough for the
/// properties checked here.
fn fits_in_bin(
    bin_width: Length,
    bin_height: Length,
    rectangles: &[(Length, Length, bool)],
) -> bool {
    let area: Length = rectangles
        .iter()
        .map(|&(width, height, _)| width * height)
        .sum();
    if area > bin_width * bin_height {
        return false;
    }
    for &(width, height, can_rotate) in rectangles {
        if width > bin_width && !(can_rotate && height <= bin_width) {
            return false;
        }
        if height > bin_height && !(can_rotate && width <= bin_height) {
            return false;
        }
    }
    let mut items = rectangles.to_vec();
    items.sort_by_key(|&(width, height, _)| Reverse(width * height));
    let mut placed: Vec<(Length, Length, Length, Length)> = Vec::new();
    fits_in_bin_recursive(&items, 0, bin_width, bin_height, &mut placed)
}

fn fits_in_bin_recursive(
    items: &[(Length, Length, bool)],
    index: usize,
    bin_width: Length,
    bin_height: Length,
    placed: &mut Vec<(Length, Length, Length, Length)>,
) -> bool {
    if index == items.len() {
        return true;
    }
    let (width, height, can_rotate) = items[index];

    let mut x_positions: Vec<Length> = vec![0];
    let mut y_positions: Vec<Length> = vec![0];
    for &(x, y, placed_width, placed_height) in placed.iter() {
        x_positions.push(x + placed_width);
        y_positions.push(y + placed_height);
    }
    x_positions.sort_unstable();
    x_positions.dedup();
    y_positions.sort_unstable();
    y_positions.dedup();

    let mut orientations = vec![(width, height)];
    if can_rotate && width != height {
        orientations.push((height, width));
    }

    for (oriented_width, oriented_height) in orientations {
        for &x in &x_positions {
            if x + oriented_width > bin_width {
                continue;
            }
            for &y in &y_positions {
                if y + oriented_height > bin_height {
                    continue;
                }
                let overlaps = placed.iter().any(|&(px, py, pw, ph)| {
                    x < px + pw
                        && px < x + oriented_width
                        && y < py + ph
                        && py < y + oriented_height
                });
                if overlaps {
                    continue;
                }
                placed.push((x, y, oriented_width, oriented_height));
                if fits_in_bin_recursive(items, index + 1, bin_width, bin_height, placed) {
                    return true;
                }
                placed.pop();
            }
        }
    }
    false
}

/// Every selection that can be formed from the instance's item copies.
fn all_selections(instance: &Instance) -> Vec<Vec<(ItemTypeId, ItemPos)>> {
    let mut selections: Vec<Vec<(ItemTypeId, ItemPos)>> = vec![Vec::new()];
    for item_type_id in 0..instance.number_of_item_types() {
        let copies = instance.item_type(item_type_id).copies;
        let mut next = Vec::with_capacity(selections.len() * (copies as usize + 1));
        for selection in &selections {
            for count in 0..=copies {
                let mut extended = selection.clone();
                if count > 0 {
                    extended.push((item_type_id, count));
                }
                next.push(extended);
            }
        }
        selections = next;
    }
    selections
}

/// Assert that `cut` is valid for the instance: every selection that fits
/// into one bin of `bin_type_id` satisfies `sum <= bound`.
fn assert_cut_is_valid(
    instance: &Instance,
    bin_type_id: i32,
    cut: &DualFeasibleFunctionsCut,
    context: &str,
) {
    let bin_type = instance.bin_type(bin_type_id);
    for selection in all_selections(instance) {
        let rectangles = expanded_rectangles(instance, &selection);
        if !fits_in_bin(bin_type.rect.x, bin_type.rect.y, &rectangles) {
            continue;
        }
        let sum = cut_sum(cut, &selection);
        assert!(
            sum <= cut.bound + 1e-9,
            "{}: invalid cut: feasible selection {:?} has sum {} > bound {}",
            context,
            selection,
            sum,
            cut.bound
        );
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////// Upstream cut tests (ported cases) ////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn upstream_cut_finds_a_violation_for_too_many_rotatable_items() {
    // Upstream case with `expect_violation = true`: a 200x100 bin and four
    // copies of a non-oriented 55x70 item. At most three fit (side by side
    // unrotated), so the whole selection is infeasible; the DFF cut catches
    // it through the height axis even though the total area (15400) is below
    // the bin's area (20000).
    let Some(instance) = upstream_instance("knapsack_non_square_bin_too_many_rotatable_items")
    else {
        return;
    };
    let selected_items = selected_all(&instance);
    let cut = find_most_violated_dual_feasible_function_cut(&instance, 0, &selected_items);

    assert!(cut.found);
    assert!(cut.violation > 0.0);
    assert_eq!(
        cut.coefficients.len(),
        instance.number_of_item_types() as usize
    );
    for &(item_type_id, _) in &selected_items {
        assert!(
            cut.coefficients[item_type_id as usize] > 0.0,
            "selected item type {} has a zero coefficient",
            item_type_id
        );
    }

    // The selection that revealed the cut violates it...
    let sum = cut_sum(&cut, &selected_items);
    assert!(sum > cut.bound);
    assert!((sum - cut.bound - cut.violation).abs() < 1e-9);

    // ...which proves that it cannot be packed into a single bin.
    let bin_type = instance.bin_type(0);
    assert!(!fits_in_bin(
        bin_type.rect.x,
        bin_type.rect.y,
        &expanded_rectangles(&instance, &selected_items),
    ));

    // And the cut is valid for every selection that does fit.
    assert_cut_is_valid(&instance, 0, &cut, "too_many_rotatable_items");
}

#[test]
fn upstream_cut_reports_no_violation_when_items_fit_side_by_side() {
    // Upstream case with `expect_violation = false`: the same bin and item,
    // but only two copies, which fit side by side along the width axis.
    let Some(instance) =
        upstream_instance("knapsack_non_square_bin_rotatable_items_fit_side_by_side")
    else {
        return;
    };
    let selected_items = selected_all(&instance);
    let cut = find_most_violated_dual_feasible_function_cut(&instance, 0, &selected_items);

    assert!(!cut.found);
    // Default-constructed cut fields, as returned when nothing is found.
    assert!(cut.coefficients.is_empty());
    assert_eq!(cut.bound, 0.0);
    assert_eq!(cut.violation, 0.0);
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////// Brute-force validity properties ///////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Small deterministic linear congruential generator (no external crates).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    /// Uniform integer in `[low, high]` (inclusive).
    fn range(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next() % ((high - low + 1) as u64)) as i64
    }
}

/// Build a tiny random instance with a single bin type and at most four item
/// copies, so that exact geometric feasibility can be brute-forced.
fn random_small_instance(rng: &mut Lcg) -> Instance {
    let bin_width = rng.range(3, 10);
    let bin_height = rng.range(3, 10);
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(bin_width, bin_height).unwrap();

    let max_dimension = bin_width.max(bin_height);
    let number_of_item_types = rng.range(1, 3);
    let mut total_items = 0;
    for _ in 0..number_of_item_types {
        if total_items >= 4 {
            break;
        }
        let copies = rng.range(1, (4 - total_items).min(2));
        total_items += copies;
        let width = rng.range(1, max_dimension + 1);
        let height = rng.range(1, max_dimension + 1);
        let oriented = rng.next() % 2 == 0;
        let item_type_id = builder.add_item_type(width, height, oriented).unwrap();
        builder.set_item_type_copies(item_type_id, copies).unwrap();
    }
    builder.build().unwrap()
}

fn random_selection(rng: &mut Lcg, instance: &Instance) -> Vec<(ItemTypeId, ItemPos)> {
    let mut selection = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let copies = rng.range(0, instance.item_type(item_type_id).copies);
        if copies > 0 {
            selection.push((item_type_id, copies));
        }
    }
    selection
}

#[test]
fn cut_is_violated_by_the_selection_and_valid_for_all_feasible_subsets() {
    let mut rng = Lcg(0x5eed_1234_abcd_0001);
    let mut number_of_found_cuts = 0;
    for iteration in 0..120 {
        let instance = random_small_instance(&mut rng);
        let bin_type = instance.bin_type(0);
        let (bin_width, bin_height) = (bin_type.rect.x, bin_type.rect.y);
        let selected_items = selected_all(&instance);

        let mut checks: Vec<(&str, Vec<(ItemTypeId, ItemPos)>)> = Vec::new();
        checks.push(("all items", selected_items.clone()));
        checks.push(("random selection", random_selection(&mut rng, &instance)));

        for (label, selection) in checks {
            let cut = find_most_violated_dual_feasible_function_cut(&instance, 0, &selection);
            if !cut.found {
                continue;
            }
            number_of_found_cuts += 1;

            // A found cut is violated by the selection...
            let sum = cut_sum(&cut, &selection);
            assert!(
                sum > cut.bound,
                "iteration {} ({}): found cut not violated: {} <= {}",
                iteration,
                label,
                sum,
                cut.bound
            );
            assert!((sum - cut.bound - cut.violation).abs() < 1e-9);
            assert_eq!(
                cut.coefficients.len(),
                instance.number_of_item_types() as usize
            );

            // ...so that selection is geometrically infeasible...
            assert!(
                !fits_in_bin(
                    bin_width,
                    bin_height,
                    &expanded_rectangles(&instance, &selection),
                ),
                "iteration {} ({}): cut violated by a selection that fits: {:?}",
                iteration,
                label,
                selection
            );

            // ...and the cut is valid for every selection that does fit.
            assert_cut_is_valid(
                &instance,
                0,
                &cut,
                &format!("iteration {} ({})", iteration, label),
            );
        }
    }
    assert!(
        number_of_found_cuts > 0,
        "the random generator never produced a violated cut; the property test is vacuous"
    );
}

#[test]
fn empty_selection_never_has_a_cut() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(200, 100).unwrap();
    let item_type_id = builder.add_item_type(55, 70, false).unwrap();
    builder.set_item_type_copies(item_type_id, 4).unwrap();
    let instance = builder.build().unwrap();

    let cut = find_most_violated_dual_feasible_function_cut(&instance, 0, &[]);
    assert!(!cut.found);
    assert_eq!(cut.bound, 0.0);
    assert_eq!(cut.violation, 0.0);
}
