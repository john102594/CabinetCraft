#![cfg(feature = "lp")]

//! Tests of the `rectangle` bar relaxation (port of
//! `packingsolver/test/rectangle/bar_relaxation_test.cpp`).

use std::path::PathBuf;

use guillotine::rectangle::{Instance, InstanceBuilder, Objective};
use guillotine::rectangle_bar_relaxation::{
    bar_relaxation, BarRelaxationOutput, BarRelaxationParameters,
};
use guillotine::types::{equal_cost, equal_profit};

/// Directory of the upstream rectangle test data.
///
/// The crate may be built from a copy of the repository (the data then lives
/// next to it), so the first ancestor of the manifest directory containing
/// `packingsolver/data/rectangle/tests` is used.
fn tests_directory() -> PathBuf {
    let manifest_directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for ancestor in manifest_directory.ancestors() {
        let candidate = ancestor.join("packingsolver/data/rectangle/tests");
        if candidate.is_dir() {
            return candidate;
        }
    }
    panic!(
        "unable to locate 'packingsolver/data/rectangle/tests' from '{}'",
        manifest_directory.display()
    );
}

fn run(instance: &Instance) -> BarRelaxationOutput {
    let parameters = BarRelaxationParameters::default();
    bar_relaxation(instance, &parameters).unwrap()
}

fn read_instance(name: &str) -> Instance {
    let directory = tests_directory().join(name);
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    if directory.join("parameters.csv").exists() {
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

/// Run the relaxation on an upstream data instance and check the expected
/// knapsack bound.
fn assert_knapsack_data_bound(name: &str, expected_knapsack_bound: f64) {
    let instance = read_instance(name);
    assert_eq!(
        instance.objective(),
        Objective::Knapsack,
        "{}: objective",
        name
    );
    let output = run(&instance);
    assert!(
        equal_profit(output.knapsack_bound, expected_knapsack_bound),
        "{}: knapsack bound {}, expected {}",
        name,
        output.knapsack_bound,
        expected_knapsack_bound
    );
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Unit tests /////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn unsupported_objective_is_an_error() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionX);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();

    let parameters = BarRelaxationParameters::default();
    assert!(bar_relaxation(&instance, &parameters).is_err());
}

#[test]
fn bin_packing_with_several_bin_types_is_an_error() {
    // The reported cost bound is converted to a bin *count* bound by dividing
    // by a single bin type's cost - not meaningful with several, differently
    // costed bin types.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type(6, 6).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();

    let parameters = BarRelaxationParameters::default();
    assert!(bar_relaxation(&instance, &parameters).is_err());
}

#[test]
fn defect_is_ignored_soundly() {
    // A defect only forbids a specific position within the bin, which the bar
    // relaxation cannot express (it only tracks bar counts, never positions) -
    // so it is simply not modeled at all, rather than rejected: dropping a
    // placement constraint can only relax the feasible region, so the bound
    // stays a valid upper bound on achievable profit. Checked here by
    // observing that adding a defect changes nothing about the computed bound,
    // since the model never looks at it: exactly the instance of
    // 'square_grid_bound_is_tight' plus one defect.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    builder.add_defect(bin_type_id, 0, 0, 1, 1).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(item_type_id, 1.0).unwrap();
    builder.set_item_type_copies(item_type_id, 10).unwrap();
    let instance = builder.build().unwrap();

    let output = run(&instance);
    assert!(equal_profit(output.knapsack_bound, 4.0));
}

#[test]
fn square_grid_bound_is_tight() {
    // Bin 10x10, item 5x5 (oriented, so orientation plays no role here): four
    // copies tile the bin exactly (two row-bars of two items each, matching two
    // column-bars of two items each), so the bar relaxation - which is exact
    // whenever a grid of bar patterns reconstructs an actual packing - should
    // find the true optimum of 4, not merely an over-estimate.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(item_type_id, 1.0).unwrap();
    builder.set_item_type_copies(item_type_id, 10).unwrap();
    let instance = builder.build().unwrap();

    let output = run(&instance);
    assert!(equal_profit(output.knapsack_bound, 4.0));
}

#[test]
fn two_bin_types() {
    // Two independent bin types. Bin type 0 (10x10) tiles 4 copies of the 5x5
    // item exactly, same as 'square_grid_bound_is_tight'. Bin type 1 (6x6) can
    // only ever fit a single real copy (two would need 10 > 6 along either
    // axis), but the relaxation cannot see that: capacity 6 along either bar
    // direction allows one 5-wide/tall item per bar, so the row-cap and
    // column-cap rows (<= 6 bars each) only bound it to 6/5 = 1.2 relaxed
    // copies. Total: 4 + 1.2 = 5.2.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type(6, 6).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(item_type_id, 1.0).unwrap();
    builder.set_item_type_copies(item_type_id, 10).unwrap();
    let instance = builder.build().unwrap();

    let output = run(&instance);
    assert!(equal_profit(output.knapsack_bound, 5.2));
}

#[test]
fn bin_packing_exact_tiling_is_tight() {
    // Same exact tiling as 'square_grid_bound_is_tight': 4 copies of the 5x5
    // item fit a single 10x10 bin exactly, so the true minimum is 1 bin - and,
    // since the relaxation is exact on this instance, that is also what it
    // should find. The bin cost (7, i.e. not 1) exercises that the cost bound
    // is correctly converted back to a bin *count* by dividing it out, not
    // just happening to equal the cost bound itself.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(bin_type_id, 7.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(item_type_id, 4).unwrap();
    let instance = builder.build().unwrap();

    let output = run(&instance);
    assert_eq!(output.bin_packing_bound, 1);
}

#[test]
fn variable_sized_bin_packing_prefers_cheaper_bin_type() {
    // Same two bin types as 'two_bin_types' (10x10 and 6x6), 5 copies of the
    // 5x5 item to pack in full (VariableSizedBinPacking, unlike Knapsack,
    // requires every copy to be packed). Bin type 0 relaxes to 4 items/10 cost
    // = 0.4 items per unit cost; bin type 1 (cost 1) relaxes to 1.2 items/1
    // cost = 1.2 items per unit cost - strictly better - so an
    // all-bin-type-1 solution is cheapest in the relaxation: covering all 5
    // copies needs k_1 = 5 / 1.2 = 25/6 (relaxed) bins, for a total cost of
    // 25/6.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    let bin_type_id_0 = builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(bin_type_id_0, 10.0).unwrap();
    builder.set_bin_type_copies(bin_type_id_0, -1).unwrap();
    let bin_type_id_1 = builder.add_bin_type(6, 6).unwrap();
    builder.set_bin_type_cost(bin_type_id_1, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id_1, -1).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(item_type_id, 5).unwrap();
    let instance = builder.build().unwrap();

    let output = run(&instance);
    assert!(equal_cost(
        output.variable_sized_bin_packing_bound,
        25.0 / 6.0
    ));
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////// Data (knapsack) tests /////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn knapsack_all_items_fit_exactly() {
    // Items 12x6, 8x3, 16x4, 4x7, 4x3 tile the 20x10 bin exactly (total area
    // 200 == bin area): the bar relaxation is exact whenever bar-patterns can
    // reconstruct an actual packing, so it finds the true optimum of 200 (the
    // sum of all item profits, which default to their area), not merely an
    // over-estimate.
    assert_knapsack_data_bound("knapsack_all_items_fit_exactly", 200.0);
}

#[test]
fn knapsack_area_domination_mismatch() {
    assert_knapsack_data_bound("knapsack_area_domination_mismatch", 25.0);
}

#[test]
fn knapsack_high_profit_item_unpacked() {
    // A loose bound (true optimum is 450, achieved by tree search): the bar
    // relaxation is generally not tight, this just pins down its actual value
    // on this instance.
    assert_knapsack_data_bound("knapsack_high_profit_item_unpacked", 1597.0 / 3.0);
}

#[test]
fn knapsack_incompatible_item_pair() {
    // Also loose (true optimum is 200): the two item types cannot both fit the
    // bin at once, a constraint the bar relaxation - which never tracks actual
    // positions - does not capture.
    assert_knapsack_data_bound("knapsack_incompatible_item_pair", 270.0);
}

#[test]
fn knapsack_non_square_bin_rotatable_items_fit_side_by_side() {
    assert_knapsack_data_bound(
        "knapsack_non_square_bin_rotatable_items_fit_side_by_side",
        2.0,
    );
}

#[test]
fn knapsack_non_square_bin_too_many_rotatable_items() {
    // Loose again (true optimum is 3, achieved by tree search): the bar
    // relaxation cannot see that a fourth copy would overlap the other three
    // once actually placed.
    assert_knapsack_data_bound(
        "knapsack_non_square_bin_too_many_rotatable_items",
        40.0 / 11.0,
    );
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////// Data (feasibility) tests ////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn feasibility_exact_tiling_feasible() {
    // Exact tiling (4 copies of a 5x5 item in a 10x10 bin, same as
    // 'square_grid_bound_is_tight'), genuinely feasible: the relaxation can
    // only ever prove infeasibility, never feasibility, so it must not raise a
    // false positive here.
    let instance = read_instance("feasibility_exact_tiling_feasible");
    assert_eq!(instance.objective(), Objective::Feasibility);

    let output = run(&instance);
    assert!(!output.is_proven_infeasible);
}

#[test]
fn feasibility_item_too_big_infeasible() {
    // The item (20x20) is wider and taller than the bin (10x10) in both
    // orientations, so it is not eligible for any bin type at all: its item row
    // (exact-match for Feasibility) can then only be satisfied by a dummy
    // column - a sound, easy-to-prove infeasibility.
    let instance = read_instance("feasibility_item_too_big_infeasible");
    assert_eq!(instance.objective(), Objective::Feasibility);

    let output = run(&instance);
    assert!(output.is_proven_infeasible);
}
