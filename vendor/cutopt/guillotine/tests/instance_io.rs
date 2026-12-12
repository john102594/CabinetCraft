//! Instance writer round-trips.

use std::path::{Path, PathBuf};

use guillotine::{CutType, Instance, InstanceBuilder, Objective, TrimType};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temporary_directory(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("guillotine-io-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn build_kitchen() -> Instance {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    builder.build().unwrap()
}

fn assert_same_instance(actual: &Instance, expected: &Instance) {
    assert_eq!(actual.number_of_bin_types(), expected.number_of_bin_types());
    for bin_type_id in 0..expected.number_of_bin_types() {
        let actual_bin = actual.bin_type(bin_type_id);
        let expected_bin = expected.bin_type(bin_type_id);
        assert_eq!(actual_bin.rect, expected_bin.rect);
        assert_eq!(actual_bin.copies, expected_bin.copies);
        assert_eq!(actual_bin.copies_min, expected_bin.copies_min);
        assert!((actual_bin.cost - expected_bin.cost).abs() < 1e-9);
        assert_eq!(actual_bin.left_trim, expected_bin.left_trim);
        assert_eq!(actual_bin.right_trim, expected_bin.right_trim);
        assert_eq!(actual_bin.bottom_trim, expected_bin.bottom_trim);
        assert_eq!(actual_bin.top_trim, expected_bin.top_trim);
        assert_eq!(actual_bin.left_trim_type, expected_bin.left_trim_type);
        assert_eq!(actual_bin.right_trim_type, expected_bin.right_trim_type);
    }

    assert_eq!(
        actual.number_of_item_types(),
        expected.number_of_item_types()
    );
    for item_type_id in 0..expected.number_of_item_types() {
        let actual_item = actual.item_type(item_type_id);
        let expected_item = expected.item_type(item_type_id);
        assert_eq!(actual_item.rect, expected_item.rect);
        assert_eq!(actual_item.oriented, expected_item.oriented);
        assert_eq!(actual_item.copies, expected_item.copies);
        assert_eq!(actual_item.copies_min, expected_item.copies_min);
        assert_eq!(actual_item.stack_id, expected_item.stack_id);
        assert!((actual_item.profit - expected_item.profit).abs() < 1e-9);
    }

    assert_eq!(actual.objective(), expected.objective());
    assert_eq!(
        actual.parameters().number_of_stages,
        expected.parameters().number_of_stages
    );
    assert_eq!(actual.parameters().cut_type, expected.parameters().cut_type);
    assert_eq!(
        actual.parameters().first_stage_orientation,
        expected.parameters().first_stage_orientation
    );
}

#[test]
fn csv_round_trip() {
    let directory = temporary_directory("csv");
    let base = directory.join("instance");
    let instance = build_kitchen();
    instance.write_csv(&base).unwrap();

    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(Path::new(&format!("{}_items.csv", base.display())))
        .unwrap();
    builder
        .read_bin_types(Path::new(&format!("{}_bins.csv", base.display())))
        .unwrap();
    builder
        .read_parameters(Path::new(&format!("{}_parameters.csv", base.display())))
        .unwrap();
    let round_tripped = builder.build().unwrap();

    assert_same_instance(&round_tripped, &instance);
    assert_eq!(round_tripped.item_area(), instance.item_area());
    assert_eq!(round_tripped.bin_area(), instance.bin_area());

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn json_round_trip() {
    let directory = temporary_directory("json");
    let path = directory.join("instance.json");
    let instance = build_kitchen();
    instance.write_json(&path).unwrap();

    let mut builder = InstanceBuilder::new();
    builder.read_json_file(&path).unwrap();
    let round_tripped = builder.build().unwrap();

    assert_same_instance(&round_tripped, &instance);
    assert_eq!(round_tripped.item_area(), instance.item_area());

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn json_round_trip_with_resources() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output_path = temporary_directory("resources").join("instance.json");
    instance.write_json(&output_path).unwrap();

    let mut reloaded_builder = InstanceBuilder::new();
    reloaded_builder.read_json_file(&output_path).unwrap();
    let reloaded = reloaded_builder.build().unwrap();

    assert_eq!(reloaded.bin_type(0).number_of_resources(), 1);
    let resource = reloaded.bin_type(0).resource(0);
    assert_eq!(resource.capacity, 1.0);
    assert_eq!(resource.item_consumptions[0].0, 0);
    assert_eq!(resource.item_consumptions[0].1, vec![1.0]);

    let _ = std::fs::remove_dir_all(output_path.parent().unwrap());
}

#[test]
fn csv_rejects_resources() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();
    let temporary = temporary_directory("resources-csv");
    assert!(instance.write_csv(temporary.join("instance")).is_err());
    let _ = std::fs::remove_dir_all(temporary);
}

#[test]
fn defaults_are_preserved() {
    let instance = build_kitchen();
    assert_eq!(instance.parameters().cut_type, CutType::NonExact);
    assert_eq!(instance.bin_type(0).left_trim_type, TrimType::Hard);
    assert_eq!(instance.objective(), Objective::BinPacking);
}

#[test]
fn write_dispatches_on_the_extension() {
    let directory = temporary_directory("dispatch");
    let instance = build_kitchen();

    let json_path = directory.join("instance.json");
    instance.write(&json_path).unwrap();
    assert!(json_path.exists());

    let csv_base = directory.join("instance");
    instance.write(&csv_base).unwrap();
    assert!(directory.join("instance_items.csv").exists());
    assert!(directory.join("instance_bins.csv").exists());

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn builder_read_alias_reads_a_json_instance() {
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin/instance.json");
    let mut builder = guillotine::InstanceBuilder::new();
    builder.read(&fixture).unwrap();
    let instance = builder.build().unwrap();
    assert_eq!(instance.number_of_item_types(), 1);
    assert_eq!(instance.number_of_items(), 3);
}

#[test]
fn write_with_format_selects_the_format() {
    let directory = temporary_directory("format");
    let instance = build_kitchen();
    let json_path = directory.join("instance.json");
    instance
        .write_with_format(&json_path, guillotine::InstanceFormat::Json)
        .unwrap();
    assert!(json_path.exists());
    let csv_base = directory.join("instance");
    instance
        .write_with_format(&csv_base, guillotine::InstanceFormat::Csv)
        .unwrap();
    assert!(directory.join("instance_items.csv").exists());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn instance_json_has_the_upstream_keys() {
    let directory = temporary_directory("keys");
    let instance = build_kitchen();
    let path = directory.join("instance.json");
    instance.write_json(&path).unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    let value: serde_json::Value = serde_json::from_str(&content).unwrap();
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(|key| key.as_str())
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "bin_types",
            "cut_thickness",
            "cut_through_defects",
            "cut_type",
            "cutting_costs",
            "first_stage_orientation",
            "item_types",
            "leftover_value_type",
            "maximum_distance_1_cuts",
            "maximum_distance_2_cuts",
            "maximum_number_1_cuts",
            "maximum_number_2_cuts",
            "minimum_distance_1_cuts",
            "minimum_distance_2_cuts",
            "minimum_waste_length",
            "number_of_stages",
            "objective",
        ]
    );
    let bin_type = value["bin_types"][0].as_object().unwrap();
    assert!(bin_type.contains_key("width"));
    assert!(bin_type.contains_key("right_trim_type"));
    let item_type = value["item_types"][0].as_object().unwrap();
    assert!(item_type.contains_key("copies_min"));
    assert!(item_type.contains_key("stack_id"));
    let _ = std::fs::remove_dir_all(directory);
}
