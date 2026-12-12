#![cfg(feature = "lp")]

//! Tests of the MILP strip repacking.

use guillotine::lp_strips::{optimize_lp_strips, LpStripsParameters};
use guillotine::{CutOrientation, InstanceBuilder, Objective};

#[test]
fn repacks_strips_into_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_lp_strips(&instance, &LpStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 4);
}

#[test]
fn uses_several_bins_when_needed() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_lp_strips(&instance, &LpStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 2);
}

#[test]
fn rejects_knapsack() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(optimize_lp_strips(&instance, &LpStripsParameters::default()).is_err());
}
