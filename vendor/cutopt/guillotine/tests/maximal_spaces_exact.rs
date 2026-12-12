//! Tests of the exact maximal-spaces tree search.

use std::path::PathBuf;

use guillotine::maximal_spaces_tree::{
    tree_search_maximal_spaces_exact, TreeSearchMaximalSpacesParameters,
};
use guillotine::{InstanceBuilder, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn matches_reference_profit() {
    for name in [
        "knapsack_unlimited_stages_soft_trims",
        "knapsack_unlimited_stages_hard_resource",
        "knapsack_unlimited_stages_hard_resource_copies",
        "knapsack_unlimited_stages_penalized_resource",
        "knapsack_unlimited_stages_resource_schedule",
    ] {
        let directory = repo_root()
            .join("packingsolver/data/rectangleguillotine/tests")
            .join(name);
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
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();

        let output = tree_search_maximal_spaces_exact(
            &instance,
            &TreeSearchMaximalSpacesParameters::default(),
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible());
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn bin_packing_matches_reference_bins() {
    use guillotine::maximal_spaces_tree::tree_search_maximal_spaces_bin_packing;
    for name in [
        "bin_packing_ur_cut_thickness_small_gap",
        "bin_packing_unlimited_stages_hard_trims",
    ] {
        let directory = repo_root()
            .join("packingsolver/data/rectangleguillotine/tests")
            .join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();

        let output = tree_search_maximal_spaces_bin_packing(
            &instance,
            &TreeSearchMaximalSpacesParameters::default(),
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        assert_eq!(
            solution.number_of_bins(),
            reference.number_of_bins(),
            "{}: bins",
            name
        );
    }
}

#[test]
fn sequential_feasibility_with_maximal_spaces() {
    use guillotine::sequential_feasibility::sequential_feasibility_with_solver;
    let name = "bin_packing_unlimited_stages_hard_trims";
    let directory = repo_root()
        .join("packingsolver/data/rectangleguillotine/tests")
        .join(name);
    let mut builder = InstanceBuilder::new();
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder
        .read_parameters(directory.join("parameters.csv"))
        .unwrap();
    let instance = builder.build().unwrap();
    let mut reference_builder = SolutionBuilder::new(&instance);
    reference_builder
        .read_file(directory.join("solution.csv"))
        .unwrap();
    let reference = reference_builder.build().unwrap();
    let parameters = TreeSearchMaximalSpacesParameters::default();
    let output = sequential_feasibility_with_solver(
        &instance,
        |sub_instance| {
            let output = tree_search_maximal_spaces_exact(sub_instance, &parameters)?;
            let best = output.solution_pool.best();
            if best.feasible() {
                Ok(Some(best.clone()))
            } else {
                Ok(None)
            }
        },
        &guillotine::sequential_feasibility::SequentialFeasibilityParameters::default(),
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_bins(), reference.number_of_bins());
}
