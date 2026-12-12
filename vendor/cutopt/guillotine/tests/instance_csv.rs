//! Instance building from the CSV formats and from the builder API.

use std::path::PathBuf;

use guillotine::{CutOrientation, CutType, InstanceBuilder, Objective};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn kitchen_fixture_builds() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    assert_eq!(instance.number_of_item_types(), 10);
    assert_eq!(instance.number_of_bin_types(), 1);
    assert_eq!(instance.number_of_items(), 70);
    assert_eq!(instance.number_of_bins(), 70);
    assert_eq!(instance.item_area(), 25_271_100);
    assert_eq!(instance.bin_area(), 70 * 1220 * 2440);
    assert_eq!(instance.bin_type(0).copies, 70);
    assert_eq!(instance.bin_type(0).copies_min, 0);
    assert_eq!(instance.bin_type(0).cost, (1220 * 2440) as f64);
    assert_eq!(instance.number_of_defects(), 0);

    assert_eq!(instance.number_of_stacks(), 10);
    assert_eq!(instance.number_of_non_empty_stacks(), 10);
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        assert_eq!(item_type.copies_min, item_type.copies);
        assert_eq!(instance.stack_size(item_type.stack_id), item_type.copies);
        assert_eq!(instance.item(item_type.stack_id, 0), item_type_id);
    }

    assert_eq!(instance.objective(), Objective::BinPacking);
    assert_eq!(instance.parameters().number_of_stages, 3);
    assert_eq!(instance.parameters().cut_type, CutType::NonExact);
    assert_eq!(
        instance.parameters().first_stage_orientation,
        CutOrientation::Vertical
    );
    assert!(!instance.all_item_types_oriented());
    assert!(!instance.unbounded_knapsack());
}

#[test]
fn upstream_instance_with_parameters_file() {
    let directory = repo_root().join(
        "packingsolver/data/rectangleguillotine/tests/bin_packing_lift_item_dimensions_both_axes",
    );
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    assert_eq!(instance.number_of_item_types(), 2);
    assert_eq!(instance.number_of_items(), 2);
    assert_eq!(instance.number_of_bins(), 5);
    assert_eq!(instance.item_area(), 62);
    assert_eq!(instance.bin_area(), 500);
    assert_eq!(instance.bin_type(0).cost, 100.0);
    assert!(instance.all_item_types_oriented());
    assert_eq!(instance.parameters().number_of_stages, 3);
    assert_eq!(instance.parameters().cut_type, CutType::NonExact);
    assert_eq!(
        instance.parameters().first_stage_orientation,
        CutOrientation::Vertical
    );
}

#[test]
fn knapsack_instance_with_defects() {
    let directory =
        repo_root().join("packingsolver/data/rectangleguillotine/tests/knapsack_2nvo_defects_2");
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

    assert_eq!(instance.objective(), Objective::Knapsack);
    assert_eq!(instance.number_of_items(), 3);
    assert_eq!(instance.item_area(), 975);
    assert_eq!(instance.number_of_bins(), 1);
    assert_eq!(instance.bin_area(), 1200);
    assert_eq!(instance.number_of_defects(), 1);
    assert!(instance.parameters().cut_through_defects);
    assert_eq!(instance.parameters().number_of_stages, 2);

    for item_type_id in 0..instance.number_of_item_types() {
        assert_eq!(instance.item_type(item_type_id).copies_min, 0);
    }

    let defect = &instance.bin_type(0).defects[0];
    assert_eq!(defect.pos.x, 20);
    assert_eq!(defect.pos.y, 5);
    assert_eq!(defect.rect.w, 10);
    assert_eq!(defect.rect.h, 5);

    // The defect intersects (20, 5) but not (0, 0).
    let bin_type = instance.bin_type(0);
    assert_eq!(
        instance.item_intersects_defect(0, 20, instance.item_type(2), true, bin_type),
        -1
    );
    assert_eq!(
        instance.item_intersects_defect(20, 5, instance.item_type(2), false, bin_type),
        0
    );
}

#[test]
fn builder_api_trims_and_starts() {
    let mut builder = InstanceBuilder::new();
    builder.set_number_of_stages(2);
    builder.add_bin_type(1000, 600).unwrap();
    builder
        .add_trims(
            0,
            10,
            guillotine::TrimType::Hard,
            20,
            guillotine::TrimType::Soft,
            30,
            guillotine::TrimType::Hard,
            40,
            guillotine::TrimType::Soft,
        )
        .unwrap();
    builder.add_item_type(100, 50, false).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_item_type_profit(0, 500.0).unwrap();
    let instance = builder.build().unwrap();

    let bin_type = instance.bin_type(0);
    assert_eq!(bin_type.area(), (1000 - 10 - 20) * (600 - 30 - 40));
    // Hard trims start at the trim; soft ones leave room for the cut and the
    // minimum waste length.
    assert_eq!(instance.x_start(bin_type), 10);
    assert_eq!(instance.y_start(bin_type), 30);

    assert_eq!(instance.item_type(0).copies, 3);
    assert_eq!(instance.number_of_items(), 3);
    assert_eq!(instance.item_area(), 3 * 100 * 50);
    assert_eq!(instance.item_profit(), 3.0 * 500.0);
    assert_eq!(instance.number_of_bins(), 1);
}

#[test]
fn soft_trim_start_accounts_for_cut_thickness() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(100, 100).unwrap();
    builder.set_cut_thickness(2);
    builder.set_minimum_waste_length(5);
    builder
        .add_trims(
            0,
            3,
            guillotine::TrimType::Soft,
            0,
            guillotine::TrimType::Soft,
            0,
            guillotine::TrimType::Hard,
            0,
            guillotine::TrimType::Soft,
        )
        .unwrap();
    builder.add_item_type(10, 10, false).unwrap();
    let instance = builder.build().unwrap();
    let bin_type = instance.bin_type(0);
    assert_eq!(instance.x_start(bin_type), 7);
}

#[test]
fn unlimited_stages_are_resolved_from_bin_dimensions() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(30, 20).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    builder.set_number_of_stages_unlimited();
    let instance = builder.build().unwrap();

    assert_eq!(instance.parameters().number_of_stages, 50);
    assert_eq!(instance.parameters().cut_type, CutType::Exact);
    assert_eq!(
        instance.parameters().first_stage_orientation,
        CutOrientation::Any
    );
    assert!(instance.number_of_stages_unlimited());
}

#[test]
fn rejects_invalid_combinations() {
    // copies_min != copies outside Knapsack.
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_item_type_copies_min(0, 1).unwrap();
    assert!(builder.build().is_err());

    // Mixed named/unnamed stacks.
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    builder.add_item_type(4, 4, false).unwrap();
    builder.set_item_type_stack_id(0, 0).unwrap();
    assert!(builder.build().is_err());

    // Too many cutting costs.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    builder.set_number_of_stages(1);
    builder.set_fixed_cutting_cost(10, 1);
    assert!(builder.build().is_err());
}
