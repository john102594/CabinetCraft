#![cfg(feature = "lp")]

//! Tests of the simplified column generation over strips.

use guillotine::column_generation_strips::{
    column_generation_strips, ColumnGenerationStripsParameters,
};
use guillotine::{CutOrientation, CutType, InstanceBuilder, Objective, Parameters};

#[test]
fn packs_four_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        column_generation_strips(&instance, &ColumnGenerationStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn packs_strips_in_five_bins() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(100, 50).unwrap();
    builder.set_bin_type_copies(0, 50).unwrap();
    let item_type_id = builder.add_item_type(10, 50, false).unwrap();
    builder.set_item_type_copies(item_type_id, 50).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        column_generation_strips(&instance, &ColumnGenerationStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 50);
    assert_eq!(solution.number_of_bins(), 5);
}

#[test]
fn variable_sized_bin_packing() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.add_item_type(15, 15, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        column_generation_strips(&instance, &ColumnGenerationStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert!((solution.cost() - 15.0).abs() < 1e-9);
}

#[test]
fn knapsack_with_mixed_rows_packs_fourteen_items() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(23, 12).unwrap();
    let first = builder.add_item_type(4, 13, false).unwrap();
    builder.set_item_type_copies(first, 3).unwrap();
    let second = builder.add_item_type(5, 2, true).unwrap();
    builder.set_item_type_copies(second, 2).unwrap();
    let third = builder.add_item_type(2, 5, true).unwrap();
    builder.set_item_type_copies(third, 9).unwrap();
    builder.set_parameters(Parameters {
        number_of_stages: 3,
        cut_type: CutType::Exact,
        ..Default::default()
    });
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        column_generation_strips(&instance, &ColumnGenerationStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 14);
    assert!((solution.profit() - 266.0).abs() < 1e-6);
}

#[test]
fn packs_two_stage_instance_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(40, 30).unwrap();
    builder.add_item_type(30, 20, true).unwrap();
    builder.set_parameters(Parameters {
        number_of_stages: 2,
        cut_type: CutType::Exact,
        ..Default::default()
    });
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        column_generation_strips(&instance, &ColumnGenerationStripsParameters::default()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

/// Instances whose (unlimited) number of stages is resolved to
/// `bin.w + bin.h` recurse deeper than the documented
/// `MAX_RECURSION_DEPTH` limit of the lower-stage pricing generator, because
/// the port has no shared "end" flag letting nested searches stop as soon as
/// the enclosing search is proven optimal (see the module documentation).
/// They are reported as errors instead of hanging/overflowing the stack; the
/// knapsack parity test skips errors. TODO: remove this test once the shared
/// end flag is ported.
#[test]
fn unlimited_stages_instances_report_the_recursion_depth_limit() {
    use std::path::PathBuf;
    fn tests_directory() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packingsolver/data/rectangleguillotine/tests")
    }
    for name in [
        "knapsack_uo",
        "knapsack_uo_trims",
        "knapsack_ur",
        "knapsack_ur_pinwheel",
        "knapsack_unlimited_stages_soft_trims",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let result =
            column_generation_strips(&instance, &ColumnGenerationStripsParameters::default());
        assert!(
            result.is_err(),
            "{}: expected the recursion depth limit error",
            name
        );
    }
}

#[test]
fn matches_upstream_column_generation_strips_references() {
    use guillotine::column_generation_strips::column_generation_strips_output;
    use guillotine::SolutionBuilder;
    use std::path::PathBuf;

    fn tests_directory() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packingsolver/data/rectangleguillotine/tests")
    }

    let names = [
        "knapsack_2nvo",
        "knapsack_2nho",
        "knapsack_2nvo_trims",
        "knapsack_1rvr",
        "knapsack_2hvr",
        "knapsack_2rvo",
        "knapsack_3hvo",
        "knapsack_1rvr_cut_thickness",
        "knapsack_2hvr_cut_thickness",
        "knapsack_2rvo_cut_thickness",
        "knapsack_3hvo_cut_thickness",
        "knapsack_2evo",
        "knapsack_2evo_min1cut",
        "knapsack_2evo_max1cut",
        "knapsack_2evr",
        "knapsack_2evr_min1cut",
        "knapsack_2evr_max1cut",
        "knapsack_2hvo",
        "knapsack_2hvo_min1cut",
        "knapsack_2hvo_max1cut",
        "knapsack_2hvr_min1cut",
        "knapsack_2hvr_max1cut",
        "knapsack_2nvo_min1cut",
        "knapsack_2nvo_max1cut",
        "knapsack_2nvr",
        "knapsack_2nvr_min1cut",
        "knapsack_2nvr_max1cut",
        "knapsack_2rvo_min1cut",
        "knapsack_2rvo_max1cut",
        "knapsack_2rvr",
        "knapsack_2rvr_min1cut",
        "knapsack_2rvr_max1cut",
        "knapsack_3evo",
        "knapsack_3evo_min1cut",
        "knapsack_3evo_max1cut",
        "knapsack_3evr",
        "knapsack_3evr_min1cut",
        "knapsack_3evr_max1cut",
        "knapsack_3hvo_min1cut",
        "knapsack_3hvo_max1cut",
        "knapsack_3hvo_max2cut",
        "knapsack_3hvr",
        "knapsack_3hvr_min1cut",
        "knapsack_3hvr_max1cut",
        "knapsack_3hvr_max2cut",
        "knapsack_3nvo",
        "knapsack_3nvo_min1cut",
        "knapsack_3nvo_max1cut",
        "knapsack_3nvr",
        "knapsack_3nvr_min1cut",
        "knapsack_3nvr_max1cut",
        "knapsack_3rvo",
        "knapsack_3rvo_min1cut",
        "knapsack_3rvo_max1cut",
        "knapsack_3rvr",
        "knapsack_3rvr_min1cut",
        "knapsack_3rvr_max1cut",
        "knapsack_2nho_2",
        "open_dimension_y_column_generation_strips_minimum_waste_length",
    ];
    for name in names {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("defects.csv").exists() {
            builder.read_defects(directory.join("defects.csv")).unwrap();
        }
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        let output = column_generation_strips_output(
            &instance,
            &ColumnGenerationStripsParameters {
                optimization_mode:
                    guillotine::column_generation_strips::OptimizationMode::NotAnytimeSequential,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        assert!(
            !solution.worse_than(&reference) && !reference.worse_than(solution),
            "{}: {} vs {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}
