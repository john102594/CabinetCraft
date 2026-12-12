#![cfg(feature = "lp")]
//! Upstream `sequential_strips_onedimensional` references.
//!
//! Port of `packingsolver/test/rectangleguillotine/sequential_strips_onedimensional_test.cpp`:
//! for each reference instance the algorithm must produce a solution whose
//! objective is exactly the one of the reference certificate (upstream
//! compares `!(output.solution < reference)` and `!(reference < output.solution)`,
//! i.e. equality of the objective value).

use std::path::PathBuf;

use guillotine::sequential_strips::{
    sequential_strips_exact, sequential_strips_onedimensional, SequentialStripsParameters,
};
use guillotine::{Instance, InstanceBuilder, Solution, SolutionBuilder};

/// Reference instances of the upstream test, with the upstream comments.
const REFERENCE_INSTANCES: &[(&str, &str)] = &[
    (
        "bin_packing_3nvr",
        "50 items 10x50 packed in 100x50 bins: the strips give 5 bins.",
    ),
    (
        "bin_packing_3nvo",
        "3 item types (1x10x20, 2x5x10, 1x10x10) that tile a 20x20 bin exactly, \
         but only with a genuine 3-stage guillotine cut (a 2-stage pattern needs \
         2 bins instead of 1).",
    ),
    (
        "sequential_strips_hard_left_trim",
        "The strips didn't start after the left trim.",
    ),
    (
        "sequential_strips_soft_left_trim",
        "The waste of the soft left trim wasn't cut off.",
    ),
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reference_directory(name: &str) -> PathBuf {
    repo_root()
        .join("packingsolver/data/rectangleguillotine/tests")
        .join(name)
}

fn build_instance(directory: &std::path::Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    builder.build().unwrap()
}

fn build_reference<'a>(instance: &'a Instance, directory: &std::path::Path) -> Solution<'a> {
    let mut reference_builder = SolutionBuilder::new(instance);
    reference_builder
        .read_file(directory.join("solution.csv"))
        .unwrap();
    reference_builder.build().unwrap()
}

fn assert_matches_reference(solution: &Solution, reference: &Solution, name: &str) {
    assert!(solution.feasible(), "{}: infeasible", name);
    assert!(solution.full(), "{}: not full", name);
    assert_eq!(
        solution.number_of_bins(),
        reference.number_of_bins(),
        "{}: different number of bins",
        name
    );
    assert!(
        !solution.worse_than(reference) && !reference.worse_than(solution),
        "{}: objective differs from the reference (bins {} vs {}, waste {} vs {})",
        name,
        solution.number_of_bins(),
        reference.number_of_bins(),
        solution.waste(),
        reference.waste()
    );
}

#[test]
fn matches_reference_solutions() {
    for (name, _) in REFERENCE_INSTANCES {
        let directory = reference_directory(name);
        let instance = build_instance(&directory);
        let reference = build_reference(&instance, &directory);
        assert!(reference.feasible(), "{}: infeasible reference", name);

        let output = sequential_strips_exact(&instance, 30.0).unwrap();
        let solution = output.solution_pool.best();
        eprintln!(
            "{}: bins={} (reference {})",
            name,
            solution.number_of_bins(),
            reference.number_of_bins()
        );
        assert_matches_reference(solution, &reference, name);
    }
}

#[test]
fn parameterized_entry_point_matches_reference_solutions() {
    // Same references through the parameterized entry point (upstream's
    // `SequentialStripsOnedimensionalParameters` default: `Anytime`).
    for (name, _) in REFERENCE_INSTANCES {
        let directory = reference_directory(name);
        let instance = build_instance(&directory);
        let reference = build_reference(&instance, &directory);
        let output =
            sequential_strips_onedimensional(&instance, &SequentialStripsParameters::default())
                .unwrap();
        assert_matches_reference(output.solution_pool.best(), &reference, name);
    }
}

/// The two trim references specifically exercise the placement of the strips
/// with respect to the left trim; check the geometry, not only the objective.
#[test]
fn strips_respect_the_left_trim() {
    // Hard left trim: the items start after the trim.
    let directory = reference_directory("sequential_strips_hard_left_trim");
    let instance = build_instance(&directory);
    let output = sequential_strips_exact(&instance, 30.0).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible() && solution.full());
    let left_trim = instance.bin_type(0).left_trim;
    assert!(left_trim > 0);
    for bin in solution.bins() {
        for node in &bin.nodes {
            // The root node carries the bin type id as `item_type_id`.
            if node.f != -1 && node.item_type_id >= 0 {
                assert!(
                    node.l >= left_trim,
                    "an item starts inside the hard left trim: {} < {}",
                    node.l,
                    left_trim
                );
            }
        }
    }

    // Soft left trim: the waste of the trim is cut off with a 1-cut.
    let directory = reference_directory("sequential_strips_soft_left_trim");
    let instance = build_instance(&directory);
    let bin_type = instance.bin_type(0);
    let expected_waste_width = instance.x_start(bin_type) - instance.parameters().cut_thickness;
    assert!(bin_type.left_trim_type == guillotine::TrimType::Soft);
    let output = sequential_strips_exact(&instance, 30.0).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible() && solution.full());
    for bin in solution.bins() {
        assert!(
            bin.nodes.iter().any(|node| node.d == 1
                && node.item_type_id < 0
                && node.l == 0
                && node.r == expected_waste_width),
            "the waste of the soft left trim is not cut off at {}",
            expected_waste_width
        );
    }
}
