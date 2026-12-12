//! Tree search tests.

use guillotine::tree_search::{tree_search, TreeSearchParameters};
use guillotine::{CutOrientation, CutType, InstanceBuilder, Objective};

#[test]
fn packs_four_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn chooses_the_most_profitable_item() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_profit(0, 10.0).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(1, 7.0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 1);
    assert!((solution.profit() - 10.0).abs() < 1e-9);
}

#[test]
fn packs_oriented_strips_in_five_bins() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(100, 50).unwrap();
    builder.set_bin_type_copies(0, 50).unwrap();
    let item_type_id = builder.add_item_type(10, 50, true).unwrap();
    builder.set_item_type_copies(item_type_id, 50).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 50);
    assert_eq!(solution.number_of_bins(), 5);
}

#[test]
fn packs_rotatable_items_without_rotation_in_five_bins() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(100, 50).unwrap();
    builder.set_bin_type_copies(0, 50).unwrap();
    let item_type_id = builder.add_item_type(10, 50, false).unwrap();
    builder.set_item_type_copies(item_type_id, 50).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 50);
    assert_eq!(solution.number_of_bins(), 5);
}

#[test]
fn packs_two_stage_instance_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(40, 30).unwrap();
    builder.add_item_type(30, 20, true).unwrap();
    builder.set_parameters(guillotine::Parameters {
        number_of_stages: 2,
        cut_type: CutType::Exact,
        ..Default::default()
    });
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn packs_four_items_in_two_stage_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_parameters(guillotine::Parameters {
        number_of_stages: 2,
        cut_type: CutType::Exact,
        ..Default::default()
    });
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = tree_search(&instance, &TreeSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}
