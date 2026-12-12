//! Greedy packer tests.

use std::path::PathBuf;

use guillotine::{optimize_greedy, CutOrientation, InstanceBuilder, Objective};

#[test]
fn packs_four_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_greedy(&instance).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 4);
    assert_eq!(solution.item_copies(0), 4);
}

#[test]
fn kitchen_fixture_is_fully_packed() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let solution = optimize_greedy(&instance).unwrap();
    assert!(solution.full());
    assert_eq!(solution.item_area(), instance.item_area());
    assert!(solution.number_of_bins() <= instance.number_of_bins());
    for item_type_id in 0..instance.number_of_item_types() {
        assert_eq!(
            solution.item_copies(item_type_id),
            instance.item_type(item_type_id).copies
        );
    }
}

#[test]
fn knapsack_keeps_the_most_profitable_item() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_item_type_profit(0, 10.0).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(1, 1).unwrap();
    builder.set_item_type_profit(1, 1.0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_greedy(&instance).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.item_copies(0), 2);
    assert_eq!(solution.item_copies(1), 0);
    assert!((solution.profit() - 20.0).abs() < 1e-9);
}

#[test]
fn stacks_are_placed_in_order() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.set_item_type_stack_id(0, 0).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.set_item_type_stack_id(1, 0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_greedy(&instance).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.item_copies(0), 1);
    assert_eq!(solution.item_copies(1), 1);
}

#[test]
fn rejects_defects() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_defect(0, 0, 0, 2, 2).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(optimize_greedy(&instance).is_err());
}
