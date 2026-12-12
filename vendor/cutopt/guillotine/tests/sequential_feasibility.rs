//! Ports of upstream `sequential_feasibility` tests with a mock solver.

use std::cell::RefCell;

use guillotine::sequential_feasibility::{
    sequential_feasibility_with_solver, SequentialFeasibilityParameters,
};
use guillotine::types::{CutOrientation, Objective, TrimType};
use guillotine::InstanceBuilder;

#[test]
fn strip_packing_open_dimension_y() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionY);
    builder.set_first_stage_orientation(CutOrientation::Any);
    builder.add_bin_type(10, 100).unwrap();
    let item_type_id = builder.add_item_type(10, 10, false).unwrap();
    builder.set_item_type_copies(item_type_id, 3).unwrap();
    let instance = builder.build().unwrap();

    let calls = RefCell::new(Vec::new());
    let output = sequential_feasibility_with_solver(
        &instance,
        |sub_instance| {
            calls.borrow_mut().push((
                sub_instance.number_of_bins(),
                sub_instance
                    .bin_type(sub_instance.bin_type_id(sub_instance.number_of_bins() - 1))
                    .rect,
            ));
            Ok(None)
        },
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.height(), 30);
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(calls.borrow()[0].1.h, 29);
}

#[test]
fn strip_packing_bin_packing_hard_trims() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.set_number_of_stages_unlimited();
    builder.set_cut_thickness(2);
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_copies(bin_type_id, 2).unwrap();
    builder
        .add_trims(
            bin_type_id,
            5,
            TrimType::Hard,
            5,
            TrimType::Hard,
            5,
            TrimType::Hard,
            5,
            TrimType::Hard,
        )
        .unwrap();
    let item_type_id = builder.add_item_type(40, 30, false).unwrap();
    builder.set_item_type_copies(item_type_id, 4).unwrap();
    let instance = builder.build().unwrap();

    let calls = RefCell::new(0);
    let output = sequential_feasibility_with_solver(
        &instance,
        |_sub_instance| {
            *calls.borrow_mut() += 1;
            Ok(None)
        },
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.number_of_bins(), 1);
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(*calls.borrow(), 0);
}

#[test]
fn strip_packing_unsupported_uses_all_bins() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_copies(bin_type_id, 5).unwrap();
    builder.add_defect(bin_type_id, 50, 50, 10, 10).unwrap();
    builder.add_item_type(10, 10, false).unwrap();
    let instance = builder.build().unwrap();

    let calls = RefCell::new(Vec::new());
    let _ = sequential_feasibility_with_solver(
        &instance,
        |sub_instance| {
            calls.borrow_mut().push(sub_instance.number_of_bins());
            Ok(None)
        },
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    assert_eq!(calls.borrow().as_slice(), &[5]);
}

#[test]
fn strip_packing_third_stage() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionX);
    builder.add_bin_type(100, 40).unwrap();
    builder.add_item_type(10, 20, true).unwrap();
    builder.add_item_type(8, 20, true).unwrap();
    let instance = builder.build().unwrap();
    let output = sequential_feasibility_with_solver(
        &instance,
        |_sub_instance| Ok(None),
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.width(), 10);
    assert!(solution.full());
    assert!(solution.feasible());
}

#[test]
fn strip_packing_soft_trims_cut_thickness() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.set_number_of_stages_unlimited();
    builder.set_cut_thickness(2);
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_copies(bin_type_id, 2).unwrap();
    builder
        .add_trims(
            bin_type_id,
            5,
            TrimType::Soft,
            5,
            TrimType::Soft,
            5,
            TrimType::Soft,
            5,
            TrimType::Soft,
        )
        .unwrap();
    let item_type_id = builder.add_item_type(44, 44, false).unwrap();
    builder.set_item_type_copies(item_type_id, 4).unwrap();
    let instance = builder.build().unwrap();
    let output = sequential_feasibility_with_solver(
        &instance,
        |_sub_instance| Ok(None),
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.number_of_bins(), 1);
    assert!(solution.full());
    assert!(solution.feasible());
}

#[test]
fn strip_packing_bin_packing_with_leftovers() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.add_bin_type(300, 100).unwrap();
    let item_type_id = builder.add_item_type(10, 10, false).unwrap();
    builder.set_item_type_copies(item_type_id, 20).unwrap();
    let instance = builder.build().unwrap();

    let calls = RefCell::new(Vec::new());
    let output = sequential_feasibility_with_solver(
        &instance,
        |sub_instance| {
            calls.borrow_mut().push(
                sub_instance
                    .bin_type(sub_instance.bin_type_id(sub_instance.number_of_bins() - 1))
                    .rect,
            );
            Ok(None)
        },
        &SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.width(), 20);
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(calls.borrow()[0].w, 19);
}
