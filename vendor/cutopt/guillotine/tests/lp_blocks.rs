#![cfg(feature = "lp")]

//! Tests of the integer program over guillotine blocks.

use guillotine::lp_blocks::{optimize_lp_blocks, LpBlocksParameters};
use guillotine::{CutOrientation, InstanceBuilder, Objective};

#[test]
fn packs_four_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_lp_blocks(&instance, &LpBlocksParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 4);
}

#[test]
fn rejects_defects() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_defect(0, 0, 0, 2, 2).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(optimize_lp_blocks(&instance, &LpBlocksParameters::default()).is_err());
}

#[test]
fn knapsack_packs_a_subset() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_item_type_profit(0, 10.0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_lp_blocks(&instance, &LpBlocksParameters::default()).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 1);
    assert!((solution.profit() - 10.0).abs() < 1e-9);
}

#[test]
fn rejects_instances_with_many_item_types() {
    let dimensions = [(23, 17), (31, 19), (41, 13), (29, 27), (37, 21)];
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(100, 100).unwrap();
    for (width, height) in dimensions {
        let item_type_id = builder.add_item_type(width, height, true).unwrap();
        builder.set_item_type_copies(item_type_id, 1).unwrap();
    }
    let instance = builder.build().unwrap();
    assert!(optimize_lp_blocks(&instance, &LpBlocksParameters::default()).is_err());
}
