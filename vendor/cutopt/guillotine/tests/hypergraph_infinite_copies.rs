//! Upstream references of the hypergraph infinite-copies DP.

use std::path::PathBuf;

use guillotine::hypergraph_infinite_copies::{
    tree_search_hypergraph_infinite_copies, HypergraphInfiniteCopiesParameters,
};
use guillotine::{InstanceBuilder, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn matches_reference_solutions() {
    for name in [
        "knapsack_uo",
        "knapsack_uo_x",
        "knapsack_uo_y",
        "knapsack_uo_cut_thickness",
        "knapsack_ur",
        "knapsack_uo_trims",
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
        let output = tree_search_hypergraph_infinite_copies(
            &instance,
            &HypergraphInfiniteCopiesParameters::default(),
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        assert!(
            !reference.worse_than(solution) && !solution.worse_than(&reference),
            "{}: {:.6} vs {:.6}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}
