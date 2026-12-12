//! Maximal-spaces search tests.

use std::path::PathBuf;

use guillotine::{
    optimize_maximal_spaces, CutOrientation, InstanceBuilder, MaximalSpacesParameters, Objective,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn small_parameters() -> MaximalSpacesParameters {
    MaximalSpacesParameters {
        beam_width: 8,
        maximum_number_of_blocks: 500,
        ..MaximalSpacesParameters::default()
    }
}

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

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 4);
    assert_eq!(solution.item_copies(0), 4);
    assert_eq!(solution.number_of_bins(), 1);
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

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.full());
    assert_eq!(solution.item_area(), instance.item_area());
    assert!(solution.number_of_bins() <= instance.number_of_bins());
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

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.item_copies(0), 2);
    assert_eq!(solution.item_copies(1), 0);
    assert!((solution.profit() - 20.0).abs() < 1e-9);
}

#[test]
fn respects_resource_capacity() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.resource_feasible());
    assert_eq!(solution.number_of_items(), 3);
    assert_eq!(solution.number_of_bins(), 3);
}

#[test]
fn flip_allows_a_vertical_first_cut() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(1, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Horizontal);
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn respects_stack_order() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.set_item_type_stack_id(0, 0).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.set_item_type_stack_id(1, 0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.stacks_feasible());
    assert_eq!(solution.item_copies(0), 1);
    assert_eq!(solution.item_copies(1), 1);
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn resource_instances_match_reference() {
    for name in [
        "knapsack_unlimited_stages_hard_resource",
        "knapsack_unlimited_stages_hard_resource_copies",
        "knapsack_unlimited_stages_penalized_resource",
        "knapsack_unlimited_stages_resource_schedule",
        "knapsack_penalize_resource",
    ] {
        let directory = repo_root()
            .join("packingsolver/data/rectangleguillotine/tests")
            .join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &small_parameters())
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        assert!(solution.feasible(), "{}: infeasible", name);

        let mut reference_builder = guillotine::SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn defect_instances_are_feasible() {
    for (name, minimum_profit) in [
        ("knapsack_2evo_defects_1", 600.0),
        ("knapsack_2nvo_defects_2", 675.0),
        ("knapsack_2nvo_defects_3", 675.0),
        ("knapsack_2nvo_defects_4", 800.0),
        ("knapsack_2nvo_defects_5", 800.0),
        ("knapsack_3nvo_defects_6", 1000.0),
        ("knapsack_3nvo_defects_7", 900.0),
    ] {
        let directory = repo_root()
            .join("packingsolver/data/rectangleguillotine/tests")
            .join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder.read_defects(directory.join("defects.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();

        // The defect partition is conservative: the solutions are feasible
        // but not always as good as the reference.
        let solution = optimize_maximal_spaces(&instance, &small_parameters())
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        assert!(solution.feasible(), "{}: infeasible", name);
        assert!(solution.defects_feasible(), "{}: defects", name);
        assert!(
            solution.profit() + 1e-6 >= minimum_profit,
            "{}: profit {} < {}",
            name,
            solution.profit(),
            minimum_profit
        );
    }
}

#[test]
fn supports_multiple_bin_types() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.add_item_type(15, 15, true).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 2);
    assert!(solution.number_of_bins() <= 2);
}

#[test]
fn supports_variable_sized_bin_packing() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.add_item_type(15, 15, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert!((solution.cost() - 15.0).abs() < 1e-9);
}

#[test]
fn supports_leftovers_objectives() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn supports_the_remaining_objectives() {
    for objective in [
        Objective::Feasibility,
        Objective::BinPackingCuttingCost,
        Objective::KnapsackWithLeftovers,
    ] {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(objective);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 2).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &small_parameters())
            .unwrap_or_else(|error| panic!("{:?}: {}", objective, error));
        assert!(solution.feasible(), "{:?}: infeasible", objective);
        assert!(solution.full(), "{:?}: not full", objective);
    }
}

#[test]
fn packs_many_item_types_in_few_bins() {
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

    let solution = optimize_maximal_spaces(&instance, &small_parameters()).unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 16);
    assert!(solution.number_of_bins() <= 4);
}
