//! End-to-end optimization tests.

use std::path::PathBuf;
use std::time::Instant;

use guillotine::{optimize, CutOrientation, InstanceBuilder, Objective, OptimizeParameters};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn optimize_kitchen_fixture() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(solution.item_area(), instance.item_area());
    assert!(solution.number_of_bins() <= instance.number_of_bins());
    assert!(output.time >= 0.0);
}

#[test]
fn optimize_with_reduction_round_trips() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_merge_identical_items");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), instance.number_of_items());
}

#[test]
fn optimize_rejects_unsupported_objective() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionXY);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();
    assert!(optimize(&instance, &OptimizeParameters::default()).is_err());
}

#[test]
fn optimize_json_instance_with_resources() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.resource_feasible());
    assert_eq!(solution.number_of_items(), 3);
}

#[test]
fn optimize_groups_identical_bins() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.number_of_bins(), 2);
    assert_eq!(solution.number_of_different_bins(), 1);
    assert_eq!(solution.bin(0).copies, 2);
}

#[test]
fn optimize_open_dimension_y() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionY);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 3, true).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Horizontal);
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.height(), 6);
}

#[test]
fn optimize_variable_sized_bin_packing() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.add_item_type(15, 15, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!((solution.cost() - 15.0).abs() < 1e-9);
}

#[cfg(feature = "lp")]
#[test]
fn lp_area_bound_for_variable_sized_bin_packing() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.add_item_type(15, 15, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    // 100 * x + 400 * y >= 225, minimize 10 * x + 15 * y.
    assert!((output.variable_sized_bin_packing_bound - 8.4375).abs() < 1e-6);
}

#[test]
fn time_limit_is_respected() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let started = Instant::now();
    let _ = optimize(
        &instance,
        &OptimizeParameters {
            time_limit: 0.0001,
            ..OptimizeParameters::default()
        },
    );
    assert!(started.elapsed().as_secs_f64() < 2.0);
}

#[test]
fn optimize_can_use_svc() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(
        &instance,
        &OptimizeParameters {
            use_maximal_spaces: false,
            use_greedy: false,
            use_dp: false,
            use_svc: true,
            ..OptimizeParameters::default()
        },
    )
    .unwrap();
    assert!(output.solution_pool.best().feasible());
    assert_eq!(output.solution_pool.best().number_of_bins(), 1);
}

#[test]
fn optimize_handles_many_item_types() {
    let dimensions = [
        (23, 17),
        (31, 19),
        (41, 13),
        (29, 27),
        (37, 21),
        (19, 11),
        (43, 23),
        (33, 29),
    ];
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_copies(0, 10).unwrap();
    for (width, height) in dimensions {
        let item_type_id = builder.add_item_type(width, height, true).unwrap();
        builder.set_item_type_copies(item_type_id, 2).unwrap();
    }
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 16);
    assert!(solution.number_of_bins() <= 4);
}

#[test]
fn optimize_can_use_tree_search() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(
        &instance,
        &OptimizeParameters {
            use_maximal_spaces: false,
            use_greedy: false,
            use_dp: false,
            use_svc: false,
            use_tree_search: true,
            ..OptimizeParameters::default()
        },
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn optimize_can_use_hypergraph() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 100).unwrap();
    builder.set_item_type_profit(0, 1.0).unwrap();
    let instance = builder.build().unwrap();

    let output = optimize(
        &instance,
        &OptimizeParameters {
            use_maximal_spaces: false,
            use_greedy: false,
            use_dp: false,
            use_svc: false,
            use_tree_search: false,
            use_hypergraph: true,
            ..OptimizeParameters::default()
        },
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!((solution.profit() - 4.0).abs() < 1e-9);
}

#[test]
fn optimize_supports_not_anytime_mode() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = optimize(
        &instance,
        &OptimizeParameters {
            optimization_mode: guillotine::OptimizationMode::NotAnytimeSequential,
            not_anytime_tree_search_queue_size: 8,
            ..OptimizeParameters::default()
        },
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn svc_finds_full_bin_packing_solution() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(item_type_id, 4).unwrap();
    let instance = builder.build().unwrap();
    let solution = guillotine::sequential_value_correction(
        &instance,
        &guillotine::SequentialValueCorrectionParameters::default(),
    )
    .unwrap();
    assert!(solution.full());
    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), 1);
}
