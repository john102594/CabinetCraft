#![cfg(feature = "lp")]
// The Benders decomposition requires the MILP master problem.

//! Port of `packingsolver/test/rectangleguillotine/benders_decomposition_test.cpp`.
//!
//! The upstream test runs `optimize(..., use_benders_decomposition=true,
//! optimization_mode=Exact)` on 25 instances and compares the best solution
//! with the reference certificate; a separate test checks that a penalized
//! resource is not supported.
//!
//! The driver itself (without the historical pipeline of [`optimize`]) is
//! validated by `tests/benders_decomposition.rs`; this harness keeps the
//! upstream entry point.

use std::path::PathBuf;

use guillotine::benders_decomposition::benders_decomposition_supported;
use guillotine::optimize::{optimize, OptimizeParameters};
use guillotine::{InstanceBuilder, OptimizationMode, SolutionBuilder};

fn tests_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packingsolver/data/rectangleguillotine/tests")
}

fn names() -> Vec<&'static str> {
    vec![
        "knapsack_uo",
        "knapsack_uo_x",
        "knapsack_uo_y",
        "knapsack_uo_cut_thickness",
        "knapsack_ur",
        "knapsack_uo_trims",
        "knapsack_uo_bounded_copies",
        "knapsack_ur_pinwheel",
        "knapsack_2nvo",
        "knapsack_2evo",
        "knapsack_2evo_three_items",
        "knapsack_2evr",
        "knapsack_2nho",
        "knapsack_2rvo",
        "knapsack_3evo",
        "knapsack_3evo_three_items",
        "knapsack_3nvr",
        "knapsack_4eho",
        "knapsack_2nvo_defects_2",
        "knapsack_unlimited_stages_hard_resource",
        "bin_packing_3nvo",
        "bin_packing_3nvr",
        "bin_packing_unlimited_stages_hard_trims",
        "bin_packing_ur_pinwheel",
        "variable_sized_bin_packing_unlimited_stages_single_bin",
    ]
}

fn build_instance(directory: &std::path::Path) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    if directory.join("instance.json").exists() {
        builder
            .read_json_file(directory.join("instance.json"))
            .unwrap();
    } else {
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
    }
    builder.build().unwrap()
}

#[test]
fn matches_upstream_benders_decomposition_references() {
    for name in names() {
        let directory = tests_directory().join(name);
        let instance = build_instance(&directory);
        assert!(
            benders_decomposition_supported(&instance),
            "{}: the Benders decomposition should support the instance",
            name
        );
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                optimization_mode: OptimizationMode::Exact,
                use_benders_decomposition: true,
                reduce: false,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(
            !solution.worse_than(&reference) && !reference.worse_than(solution),
            "{}: {} vs {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

/// Port of the upstream `PenalizedResourceNotSupported` test: a penalized
/// resource whose consumptions do not count the copies up to a threshold is not
/// supported by the master problem.
#[test]
fn penalized_resource_not_supported() {
    let directory = tests_directory().join("knapsack_unlimited_stages_penalized_resource");
    let instance = build_instance(&directory);
    assert!(!benders_decomposition_supported(&instance));
}
