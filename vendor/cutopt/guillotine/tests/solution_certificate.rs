//! Certificate round-trips and solution indicators.

use std::fs;
use std::path::{Path, PathBuf};

use guillotine::{CutOrientation, Instance, InstanceBuilder, Solution, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn read_solution<'a>(instance: &'a Instance, directory: &Path) -> Solution<'a> {
    let mut builder = SolutionBuilder::new(instance);
    builder.read_file(directory.join("solution.csv")).unwrap();
    builder.build().unwrap()
}

fn round_trip(directory: &Path) -> (Instance, String) {
    let instance = build_instance(directory);
    let solution = read_solution(&instance, directory);
    assert!(
        solution.feasible(),
        "solution in {:?} is not feasible",
        directory
    );
    let written = solution.write_certificate();
    (instance, written)
}

#[test]
fn certificate_round_trip_two_items() {
    let directory = repo_root().join(
        "packingsolver/data/rectangleguillotine/tests/bin_packing_lift_item_dimensions_both_axes",
    );
    let (instance, written) = round_trip(&directory);
    let original = fs::read_to_string(directory.join("solution.csv")).unwrap();
    assert_eq!(written, original);

    let solution = read_solution(&instance, &directory);
    assert_eq!(solution.number_of_bins(), 2);
    assert_eq!(solution.number_of_items(), 2);
    assert_eq!(solution.item_area(), 62);
    assert_eq!(solution.full_area(), 200);
}

#[test]
fn certificate_round_trip_knapsack_with_defects() {
    let directory =
        repo_root().join("packingsolver/data/rectangleguillotine/tests/knapsack_2nvo_defects_2");
    let (instance, written) = round_trip(&directory);
    let original = fs::read_to_string(directory.join("solution.csv")).unwrap();

    let solution = read_solution(&instance, &directory);
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 3);
    assert_eq!(solution.item_area(), 975);
    assert_eq!(solution.full_area(), 1200);

    // The reference file predates the COPIES column; our output must still be
    // readable and carry the same solution.
    if original.contains("COPIES") {
        assert_eq!(written, original);
    } else {
        assert!(written.starts_with("PLATE_ID,COPIES,NODE_ID"));
        let mut builder = SolutionBuilder::new(&instance);
        builder.read(&written).unwrap();
        let reparsed = builder.build().unwrap();
        assert_eq!(reparsed.number_of_bins(), solution.number_of_bins());
        assert_eq!(reparsed.number_of_items(), solution.number_of_items());
        assert_eq!(reparsed.item_area(), solution.item_area());
    }
}

#[test]
fn certificate_round_trip_knapsack_max_cuts() {
    let directory =
        repo_root().join("packingsolver/data/rectangleguillotine/tests/knapsack_2evo_max1cut");
    let (_instance, written) = round_trip(&directory);
    let original = fs::read_to_string(directory.join("solution.csv")).unwrap();
    assert_eq!(written, original);
}

#[test]
fn handcrafted_certificate() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    let instance = builder.build().unwrap();

    let mut solution_builder = SolutionBuilder::new(&instance);
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 5).unwrap();
    solution_builder.add_node(2, 5).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let solution = solution_builder.build().unwrap();

    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 1);
    assert_eq!(solution.item_area(), 25);
    assert_eq!(solution.full_area(), 100);
    // The plate after the last 1-cut is the residual, excluded from `area`.
    assert_eq!(solution.area(), 50);
    assert_eq!(solution.waste(), 25);

    let certificate = solution.write_certificate();
    assert!(certificate.starts_with("PLATE_ID,COPIES,NODE_ID,X,Y,WIDTH,HEIGHT,TYPE,CUT,PARENT\n"));
    assert!(certificate.contains("0,1,0,0,0,10,10,0,0,\n"));
    assert!(certificate.contains("0,1,1,0,0,5,10,-2,1,0\n"));
    assert!(certificate.contains("0,1,2,0,0,5,5,0,2,1\n"));
}

#[test]
fn rejects_wrong_item_dimensions() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    let instance = builder.build().unwrap();

    let mut solution_builder = SolutionBuilder::new(&instance);
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 4).unwrap();
    assert!(solution_builder.set_last_node_item(0).is_err());
}

#[test]
fn all_upstream_csv_certificates_build_feasible() {
    let tests_directory = repo_root().join("packingsolver/data/rectangleguillotine/tests");
    let mut checked = 0;
    for entry in fs::read_dir(&tests_directory).unwrap() {
        let directory = entry.unwrap().path();
        if !directory.is_dir()
            || !directory.join("items.csv").exists()
            || !directory.join("bins.csv").exists()
            || !directory.join("solution.csv").exists()
        {
            continue;
        }
        let instance = build_instance(&directory);
        let solution = read_solution(&instance, &directory);
        assert!(
            solution.feasible(),
            "infeasible solution in {:?}",
            directory
        );
        assert!(
            solution.number_of_items() <= instance.number_of_items(),
            "too many items in {:?}",
            directory
        );
        if !guillotine::is_knapsack(instance.objective()) {
            assert!(solution.full(), "incomplete solution in {:?}", directory);
        }
        checked += 1;
    }
    assert!(checked >= 20, "only {} certificates checked", checked);
}

#[test]
fn write_alias_writes_the_certificate() {
    let mut builder = guillotine::InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(guillotine::CutOrientation::Vertical);
    let instance = builder.build().unwrap();
    let mut solution_builder = guillotine::SolutionBuilder::new(&instance);
    solution_builder
        .add_bin(0, 1, guillotine::CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 5).unwrap();
    solution_builder.add_node(2, 5).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let solution = solution_builder.build().unwrap();

    let path = std::env::temp_dir().join(format!(
        "guillotine-certificate-alias-{}.csv",
        std::process::id()
    ));
    solution.write(&path).unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.starts_with("PLATE_ID"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn total_leftover_value_is_positive() {
    let mut builder = guillotine::InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(guillotine::CutOrientation::Vertical);
    let instance = builder.build().unwrap();
    let mut solution_builder = guillotine::SolutionBuilder::new(&instance);
    solution_builder
        .add_bin(0, 1, guillotine::CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 5).unwrap();
    solution_builder.add_node(2, 5).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let solution = solution_builder.build().unwrap();
    assert!(solution.total_leftover_value() > 0.0);
    assert!(solution.total_leftover_value() <= 100.0 * 100.0);
}

#[test]
fn generated_certificates_round_trip() {
    let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let mut builder = guillotine::InstanceBuilder::new();
    builder
        .read_item_types(fixtures.join("synth_kitchen_items.csv"))
        .unwrap();
    builder
        .read_bin_types(fixtures.join("synth_kitchen_bins.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output =
        guillotine::optimize(&instance, &guillotine::OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    let path =
        std::env::temp_dir().join(format!("guillotine-generated-{}.csv", std::process::id()));
    solution.write_certificate_file(&path).unwrap();

    let mut second_builder = guillotine::SolutionBuilder::new(&instance);
    second_builder.read_file(&path).unwrap();
    let second = second_builder.build().unwrap();
    assert_eq!(solution.to_json(), second.to_json());
    let _ = std::fs::remove_file(path);
}

#[test]
fn grouped_certificates_round_trip() {
    let mut builder = guillotine::InstanceBuilder::new();
    builder.set_objective(guillotine::Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(guillotine::CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output =
        guillotine::optimize(&instance, &guillotine::OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert_eq!(solution.number_of_different_bins(), 1);
    assert_eq!(solution.bin(0).copies, 2);

    let path = std::env::temp_dir().join(format!("guillotine-grouped-{}.csv", std::process::id()));
    solution.write_certificate_file(&path).unwrap();
    let mut second_builder = guillotine::SolutionBuilder::new(&instance);
    second_builder.read_file(&path).unwrap();
    let second = second_builder.build().unwrap();
    assert_eq!(solution.to_json(), second.to_json());
    let _ = std::fs::remove_file(path);
}

#[test]
fn trimmed_certificates_round_trip() {
    let directory = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(
            "packingsolver/data/rectangleguillotine/tests/bin_packing_unlimited_stages_hard_trims",
        );
    let mut builder = guillotine::InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output =
        guillotine::optimize(&instance, &guillotine::OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());

    let certificate =
        std::env::temp_dir().join(format!("guillotine-trimmed-{}.csv", std::process::id()));
    solution.write_certificate_file(&certificate).unwrap();
    let mut second_builder = guillotine::SolutionBuilder::new(&instance);
    second_builder.read_file(&certificate).unwrap();
    let second = second_builder.build().unwrap();
    assert_eq!(solution.to_json(), second.to_json());
    let _ = std::fs::remove_file(certificate);
}

#[test]
fn defect_certificates_round_trip() {
    let directory = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("packingsolver/data/rectangleguillotine/tests/knapsack_2nvo_defects_5");
    let mut builder = guillotine::InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder.read_defects(directory.join("defects.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    let output =
        guillotine::optimize(&instance, &guillotine::OptimizeParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());

    let certificate =
        std::env::temp_dir().join(format!("guillotine-defect-{}.csv", std::process::id()));
    solution.write_certificate_file(&certificate).unwrap();
    let content = std::fs::read_to_string(&certificate).unwrap();
    assert!(content.contains("-4"));
    let mut second_builder = guillotine::SolutionBuilder::new(&instance);
    second_builder.read_file(&certificate).unwrap();
    let second = second_builder.build().unwrap();
    assert_eq!(solution.to_json(), second.to_json());
    let _ = std::fs::remove_file(certificate);
}
