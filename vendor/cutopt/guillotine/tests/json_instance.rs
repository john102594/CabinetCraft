//! JSON instance reading and resource wiring.

use std::fs;
use std::path::PathBuf;

use guillotine::{InstanceBuilder, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn json_instance_with_resource() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();

    assert_eq!(instance.number_of_item_types(), 1);
    assert_eq!(instance.number_of_items(), 3);
    assert_eq!(instance.number_of_bin_types(), 1);
    assert_eq!(instance.number_of_bins(), 10);
    assert_eq!(instance.bin_type(0).copies, 10);
    assert_eq!(instance.bin_type(0).number_of_resources(), 1);

    let resource = instance.bin_type(0).resource(0);
    assert_eq!(resource.capacity, 1.0);
    assert!(!resource.penalize);
    assert_eq!(resource.item_consumptions.len(), 1);
    assert_eq!(resource.item_consumptions[0].0, 0);
    assert_eq!(resource.item_consumptions[0].1, vec![1.0]);

    assert_eq!(instance.item_type(0).resources[0].len(), 1);
    let consumption = instance.item_type(0).resources[0][0];
    assert_eq!(consumption.resource_id, 0);
    assert_eq!(consumption.consumption_pos, 0);
}

#[test]
fn json_instance_certificate_round_trip() {
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin");
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(directory.join("instance.json"))
        .unwrap();
    let instance = builder.build().unwrap();

    let mut solution_builder = SolutionBuilder::new(&instance);
    solution_builder
        .read_file(directory.join("solution.csv"))
        .unwrap();
    let solution = solution_builder.build().unwrap();

    assert!(solution.feasible());
    assert!(solution.resource_feasible());
    assert_eq!(solution.number_of_items(), 3);
    assert_eq!(solution.number_of_bins(), 3);

    let written = solution.write_certificate();
    let original = fs::read_to_string(directory.join("solution.csv")).unwrap();
    assert_eq!(written, original);
}

#[test]
fn rejects_invalid_json() {
    let mut builder = InstanceBuilder::new();
    assert!(builder.read_json_str("{").is_err());
    assert!(builder.read_json_str("{}").is_err());
    assert!(builder
        .read_json_str(r#"{"objective": "bin-packing"}"#)
        .is_err());
}
