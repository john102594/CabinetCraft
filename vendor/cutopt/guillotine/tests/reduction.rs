//! Reduction parity against the upstream fixtures.

use std::path::{Path, PathBuf};

use guillotine::{
    CutOrientation, Instance, InstanceBuilder, Objective, Reduction, ReductionParameters,
    SolutionBuilder,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tests_directory() -> PathBuf {
    repo_root().join("packingsolver/data/rectangleguillotine/tests")
}

fn build_instance(directory: &Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    if directory.join("defects.csv").exists() {
        builder.read_defects(directory.join("defects.csv")).unwrap();
    }
    if directory.join("parameters.csv").exists() {
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

fn build_reduced(directory: &Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("reduced_items.csv"))
        .unwrap();
    builder
        .read_bin_types(directory.join("reduced_bins.csv"))
        .unwrap();
    if directory.join("parameters.csv").exists() {
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

fn parameters_without_dedicated_bins() -> ReductionParameters {
    ReductionParameters {
        reduce_full_bin_items: false,
        reduce_perfect_pairs: false,
        ..ReductionParameters::default()
    }
}

fn assert_same(actual: &Instance, expected: &Instance, name: &str) {
    assert_eq!(
        actual.number_of_bin_types(),
        expected.number_of_bin_types(),
        "{}: bin type count",
        name
    );
    for bin_type_id in 0..expected.number_of_bin_types() {
        let actual_bin = actual.bin_type(bin_type_id);
        let expected_bin = expected.bin_type(bin_type_id);
        assert_eq!(
            actual_bin.rect.w, expected_bin.rect.w,
            "{}: bin width",
            name
        );
        assert_eq!(
            actual_bin.rect.h, expected_bin.rect.h,
            "{}: bin height",
            name
        );
        assert_eq!(
            actual_bin.copies, expected_bin.copies,
            "{}: bin copies",
            name
        );
        assert_eq!(
            actual_bin.copies_min, expected_bin.copies_min,
            "{}: bin copies_min",
            name
        );
    }

    assert_eq!(
        actual.number_of_item_types(),
        expected.number_of_item_types(),
        "{}: item type count",
        name
    );
    for item_type_id in 0..expected.number_of_item_types() {
        let actual_item = actual.item_type(item_type_id);
        let expected_item = expected.item_type(item_type_id);
        assert_eq!(
            actual_item.rect.w, expected_item.rect.w,
            "{}: item {} width",
            name, item_type_id
        );
        assert_eq!(
            actual_item.rect.h, expected_item.rect.h,
            "{}: item {} height",
            name, item_type_id
        );
        assert_eq!(
            actual_item.oriented, expected_item.oriented,
            "{}: item {} oriented",
            name, item_type_id
        );
        assert_eq!(
            actual_item.copies, expected_item.copies,
            "{}: item {} copies",
            name, item_type_id
        );
        assert_eq!(
            actual_item.copies_min, expected_item.copies_min,
            "{}: item {} copies_min",
            name, item_type_id
        );
        assert!(
            (actual_item.profit - expected_item.profit).abs() < 1e-9,
            "{}: item {} profit",
            name,
            item_type_id
        );
        assert_eq!(
            actual_item.stack_id, expected_item.stack_id,
            "{}: item {} stack",
            name, item_type_id
        );
    }
    assert_eq!(
        actual.number_of_stacks(),
        expected.number_of_stacks(),
        "{}: stack count",
        name
    );
}

fn check(name: &str, parameters: &ReductionParameters) {
    let directory = tests_directory().join(name);
    let original = build_instance(&directory);
    let reduction = Reduction::new(&original, parameters).unwrap();
    let expected = build_reduced(&directory);
    assert_same(reduction.instance(), &expected, name);
}

#[test]
fn merge_identical_items() {
    check(
        "bin_packing_merge_identical_items",
        &ReductionParameters::default(),
    );
    check(
        "bin_packing_merge_identical_items_different_profit_still_merges",
        &ReductionParameters::default(),
    );
    check(
        "bin_packing_merge_identical_items_alone_in_stack_with_multiple_copies",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_merge_identical_items_not_applied_when_sharing_stack",
        &ReductionParameters::default(),
    );
    check(
        "bin_packing_merge_identical_items_after_removing_redundant_rotations",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_merge_identical_items_unreduce_solution_round_trip",
        &parameters_without_dedicated_bins(),
    );
    check(
        "knapsack_merge_identical_items_requires_matching_profit",
        &ReductionParameters::default(),
    );
}

#[test]
fn remove_negative_profit_items() {
    check(
        "knapsack_remove_negative_profit_items_fully_optional",
        &ReductionParameters::default(),
    );
    check(
        "knapsack_remove_negative_profit_items_trims_to_minimum",
        &ReductionParameters::default(),
    );
    check(
        "knapsack_remove_negative_profit_items_skipped_when_sharing_stack",
        &ReductionParameters::default(),
    );
}

#[test]
fn remove_redundant_rotations() {
    check(
        "remove_redundant_rotations_square_item",
        &ReductionParameters::default(),
    );
    check(
        "remove_redundant_rotations_rotation_fits_no_bin",
        &parameters_without_dedicated_bins(),
    );
}

#[test]
fn lift_item_dimensions() {
    check(
        "bin_packing_lift_item_dimensions",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_lift_item_dimensions_both_axes",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_lift_item_dimensions_exact",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_lift_item_dimensions_cut_thickness",
        &parameters_without_dedicated_bins(),
    );
    check(
        "bin_packing_lift_item_dimensions_skipped_with_minimum_waste",
        &ReductionParameters::default(),
    );
    check(
        "bin_packing_lift_item_dimensions_maximum_distance_1_cuts",
        &ReductionParameters::default(),
    );
}

#[test]
fn dominated_items() {
    check(
        "knapsack_remove_dominated_items_removed",
        &ReductionParameters::default(),
    );
    check(
        "knapsack_remove_dominated_items_not_removed_with_several_bins",
        &ReductionParameters::default(),
    );
}

#[test]
fn dominated_bin_types() {
    check(
        "variable_sized_bin_packing_remove_dominated_bin_types",
        &ReductionParameters::default(),
    );
}

#[test]
fn dedicated_bins() {
    check(
        "bin_packing_full_bin_items",
        &ReductionParameters::default(),
    );
    check("bin_packing_perfect_pairs", &ReductionParameters::default());
    check(
        "bin_packing_perfect_pairs_cut_thickness",
        &ReductionParameters::default(),
    );
}

#[test]
fn unreduce_shrinks_lifted_item() {
    let directory = tests_directory().join("bin_packing_lift_item_dimensions");
    let original = build_instance(&directory);
    let reduction = Reduction::new(&original, &parameters_without_dedicated_bins()).unwrap();
    assert_eq!(reduction.instance().number_of_item_types(), 1);
    assert_eq!(reduction.instance().item_type(0).copies, 2);

    let mut solution_builder = SolutionBuilder::new(reduction.instance());
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 7).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 7).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let reduced_solution = solution_builder.build().unwrap();

    let solution = reduction.unreduce_solution(&reduced_solution).unwrap();
    assert_eq!(solution.number_of_items(), 2);
    assert_eq!(solution.item_copies(0), 1);
    assert_eq!(solution.item_copies(1), 1);
    assert!(solution.feasible());
}

#[test]
fn unreduce_adds_full_bin_dedicated_bins() {
    let directory = tests_directory().join("bin_packing_full_bin_items");
    let original = build_instance(&directory);
    let reduction = Reduction::new(&original, &ReductionParameters::default()).unwrap();
    assert_eq!(reduction.number_of_dedicated_bins(), 2);
    assert_eq!(reduction.instance().number_of_bin_types(), 1);
    assert_eq!(reduction.instance().bin_type(0).copies, 3);
    assert_eq!(reduction.instance().number_of_item_types(), 1);
    assert_eq!(reduction.instance().item_type(0).copies, 3);

    let mut solution_builder = SolutionBuilder::new(reduction.instance());
    solution_builder
        .add_bin(0, 3, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 5).unwrap();
    solution_builder.add_node(2, 5).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let reduced_solution = solution_builder.build().unwrap();

    let solution = reduction.unreduce_solution(&reduced_solution).unwrap();
    assert_eq!(solution.number_of_bins(), 5);
    assert_eq!(solution.item_copies(0), 2);
    assert_eq!(solution.item_copies(1), 3);
    assert!(solution.feasible());
}

#[test]
fn unreduce_adds_perfect_pair_dedicated_bins() {
    let directory = tests_directory().join("bin_packing_perfect_pairs");
    let original = build_instance(&directory);
    let reduction = Reduction::new(&original, &ReductionParameters::default()).unwrap();
    assert_eq!(reduction.number_of_dedicated_bins(), 2);
    assert_eq!(reduction.instance().bin_type(0).copies, 3);
    assert_eq!(reduction.instance().number_of_item_types(), 1);

    let mut solution_builder = SolutionBuilder::new(reduction.instance());
    solution_builder
        .add_bin(0, 2, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 3).unwrap();
    solution_builder.add_node(2, 3).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let reduced_solution = solution_builder.build().unwrap();

    let solution = reduction.unreduce_solution(&reduced_solution).unwrap();
    assert_eq!(solution.number_of_bins(), 4);
    assert_eq!(solution.item_copies(0), 2);
    assert_eq!(solution.item_copies(1), 2);
    assert_eq!(solution.item_copies(2), 2);

    let mut pair_bins = 0;
    for bin_pos in 0..solution.number_of_different_bins() {
        let bin = solution.bin(bin_pos);
        let mut items: Vec<i32> = bin
            .nodes
            .iter()
            .filter(|node| node.d >= 1 && node.item_type_id >= 0)
            .map(|node| node.item_type_id)
            .collect();
        items.sort_unstable();
        if items == vec![0, 1] {
            pair_bins += bin.copies;
        }
    }
    assert_eq!(pair_bins, 2);
    assert!(solution.feasible());
}

#[test]
fn merge_identical_items_respects_resources() {
    let directory = tests_directory().join("bin_packing_merge_identical_items_respects_resources");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let original = builder.build().unwrap();

    let reduction = Reduction::new(&original, &ReductionParameters::default()).unwrap();

    let mut expected_builder = InstanceBuilder::new();
    expected_builder
        .read_json_file(directory.join("reduced_instance.json"))
        .unwrap();
    let expected = expected_builder.build().unwrap();

    assert_same(reduction.instance(), &expected, "resources");
}

#[test]
fn unreduce_groups_merged_copies() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(4, 4).unwrap();
    builder.set_bin_type_copies(0, 50).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_copies(0, 30).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_copies(1, 20).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let original = builder.build().unwrap();

    let reduction = Reduction::new(&original, &parameters_without_dedicated_bins()).unwrap();
    assert_eq!(reduction.instance().number_of_item_types(), 1);
    assert_eq!(reduction.instance().item_type(0).copies, 50);

    let mut solution_builder = SolutionBuilder::new(reduction.instance());
    solution_builder
        .add_bin(0, 50, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 4).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let reduced_solution = solution_builder.build().unwrap();

    let solution = reduction.unreduce_solution(&reduced_solution).unwrap();
    assert_eq!(solution.number_of_different_bins(), 2);

    let mut copies_0 = 0;
    let mut copies_1 = 0;
    for bin_pos in 0..solution.number_of_different_bins() {
        let bin = solution.bin(bin_pos);
        let placed = bin
            .nodes
            .iter()
            .filter(|node| node.d >= 1 && node.item_type_id >= 0)
            .map(|node| node.item_type_id)
            .next()
            .unwrap();
        if placed == 0 {
            copies_0 += bin.copies;
        } else if placed == 1 {
            copies_1 += bin.copies;
        }
    }
    assert_eq!(copies_0, 30);
    assert_eq!(copies_1, 20);
}

#[test]
fn unreduce_restores_both_original_item_types() {
    let directory =
        tests_directory().join("bin_packing_merge_identical_items_unreduce_solution_round_trip");
    let original = build_instance(&directory);
    let reduction = Reduction::new(&original, &parameters_without_dedicated_bins()).unwrap();
    assert_eq!(reduction.instance().number_of_item_types(), 1);
    assert_eq!(reduction.instance().item_type(0).copies, 2);

    let mut solution_builder = SolutionBuilder::new(reduction.instance());
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 10).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    solution_builder.add_node(1, 20).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let reduced_solution = solution_builder.build().unwrap();

    let solution = reduction.unreduce_solution(&reduced_solution).unwrap();
    assert_eq!(solution.number_of_different_bins(), 1);
    assert_eq!(solution.number_of_items(), 2);
    assert_eq!(solution.item_copies(0), 1);
    assert_eq!(solution.item_copies(1), 1);
    assert!(solution.feasible());
}

#[test]
fn disabled_reduction_is_identity() {
    let directory = tests_directory().join("bin_packing_merge_identical_items");
    let original = build_instance(&directory);
    let parameters = ReductionParameters {
        reduce: false,
        ..ReductionParameters::default()
    };
    let reduction = Reduction::new(&original, &parameters).unwrap();
    assert_same(reduction.instance(), &original, "identity");
}
