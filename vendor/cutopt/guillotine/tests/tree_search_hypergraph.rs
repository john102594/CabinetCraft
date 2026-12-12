#![cfg(feature = "lp")]

//! Port of `packingsolver/test/rectangleguillotine/tree_search_hypergraph_test.cpp`.
//!
//! Every reference of `packingsolver/data/rectangleguillotine/tests` is solved
//! and compared to its `solution.csv` certificate, with the same "neither
//! solution is worse than the other" comparison as the upstream test. The
//! instances without certificate must be proven infeasible.
//!
//! The three unit tests at the end of the upstream file (sub-instance with an
//! empty stack, knapsack cutoff above and below the optimum) are ported too.

use std::path::{Path, PathBuf};

use guillotine::tree_search_hypergraph::{
    tree_search_hypergraph, tree_search_hypergraph_number_of_states,
    tree_search_hypergraph_supported, TreeSearchHypergraphParameters,
};
use guillotine::{InstanceBuilder, Objective, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tests_directory(name: &str) -> PathBuf {
    repo_root()
        .join("packingsolver/data/rectangleguillotine/tests")
        .join(name)
}

/// Load an instance from its directory: JSON when an `instance.json` file
/// exists, otherwise the upstream CSV triplet.
fn load_instance(directory: &Path) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    let instance_path = directory.join("instance.json");
    if instance_path.exists() {
        builder.read(&instance_path).unwrap();
    } else {
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

fn check_reference(name: &str) {
    check_reference_with(name, &TreeSearchHypergraphParameters::default());
}

fn check_reference_with(name: &str, parameters: &TreeSearchHypergraphParameters) {
    let directory = tests_directory(name);
    let instance = load_instance(&directory);
    assert!(
        tree_search_hypergraph_supported(&instance),
        "{}: the instance should be supported",
        name
    );
    let output = tree_search_hypergraph(&instance, parameters).unwrap();

    let certificate_path = directory.join("solution.csv");
    if !certificate_path.exists() {
        assert!(
            output.is_proven_infeasible,
            "{}: the instance should be proven infeasible",
            name
        );
        return;
    }

    let best = output.solution_pool.best();
    assert!(best.feasible(), "{}: the best solution is infeasible", name);
    assert!(
        output.is_proven_optimal(),
        "{}: the instance should be solved to proven optimality",
        name
    );
    assert!(output.number_of_searches >= 1, "{}: no search", name);

    let mut reference_builder = SolutionBuilder::new(&instance);
    reference_builder.read_file(&certificate_path).unwrap();
    let reference = reference_builder.build().unwrap();

    assert!(
        !reference.worse_than(best),
        "{}: reference solution {:?} worse than found solution {:?}",
        name,
        reference.profit(),
        best.profit()
    );
    assert!(
        !best.worse_than(&reference),
        "{}: found solution {:?} worse than reference solution {:?}",
        name,
        best.profit(),
        reference.profit()
    );
}

macro_rules! reference_tests {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                check_reference(stringify!($name));
            }
        )*
    };
}

reference_tests!(
    // Unlimited stages, oriented items.
    // Single item that exactly fills the bin (no cuts needed).
    knapsack_uo,
    // Two items placed side by side (x-split).
    knapsack_uo_x,
    // Two items stacked vertically (y-split).
    knapsack_uo_y,
    // Two items with cut thickness consuming one unit between them.
    knapsack_uo_cut_thickness,
    // Rotation allowed: item that fits only after a 90-degree rotation.
    knapsack_ur,
    // Oriented items, hard trims.
    knapsack_uo_trims,
    // Bounded item copies.
    knapsack_uo_bounded_copies,
    // Two stages, non-exact cut type.
    knapsack_2nvo,
    // Two stages, horizontal first stage.
    knapsack_2nho,
    // Two stages, exact cut type.
    knapsack_2evo,
    // Two stages, exact cut type, rotations.
    knapsack_2evr,
    // Two stages, non-exact cut type, rotations.
    knapsack_2nvr,
    // Two stages, roadef2018 cut type.
    knapsack_2rvo,
    // Two stages, roadef2018 cut type, cut thickness.
    knapsack_2rvo_cut_thickness,
    // Two stages, roadef2018 cut type: two items in a second-level sub-plate,
    // separated by the extra cut.
    knapsack_2rvo_two_items,
    // Two stages, roadef2018 cut type, rotations.
    knapsack_2rvr,
    // Two stages, hard trims.
    knapsack_2nvo_trims,
    // Three stages, exact cut type.
    knapsack_3evo,
    // Three stages, non-exact cut type, rotations.
    knapsack_3nvr,
    // Three stages, roadef2018 cut type, rotations.
    knapsack_3rvr,
    // Three stages, roadef2018 cut type, horizontal first stage: two items in
    // a third-level sub-plate.
    knapsack_3rho,
    // Four stages, exact cut type, horizontal first stage.
    knapsack_4eho,
    // Four stages, non-exact cut type, horizontal first stage.
    knapsack_4nho,
    // One stage, roadef2018 cut type.
    knapsack_1rvr,
    // Feasibility, unlimited stages.
    feasibility_unlimited_stages,
    // Feasibility, three stages, any first stage orientation, cut thickness.
    feasibility_3nao_cut_thickness,
    // Feasibility, two stages, any first stage orientation: infeasible.
    feasibility_2nao_infeasible,
    // A resource of capacity 1 consumed by item types 0 and 1.
    knapsack_unlimited_stages_hard_resource,
    // A resource of capacity 2 consumed by the 5 copies of item type 0.
    knapsack_unlimited_stages_hard_resource_copies,
    // The same resource as above, penalized with a penalty of 60.
    knapsack_unlimited_stages_penalized_resource,
    // A resource of capacity 1 with the consumption schedule [1, 0].
    knapsack_unlimited_stages_resource_schedule,
);

#[test]
fn sub_instance_empty_stacks() {
    // A sub-instance with item types 0 and 2 of an original instance: they
    // keep the ids of their stacks in the original instance, so the stack of
    // item type 1 is empty, but the stacks don't constrain the order of the
    // items.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Knapsack);
    instance_builder.add_bin_type(10, 10).unwrap();
    let item_type_id_0 = instance_builder.add_item_type(5, 10, true).unwrap();
    let item_type_id_1 = instance_builder.add_item_type(4, 10, true).unwrap();
    let item_type_id_2 = instance_builder.add_item_type(5, 5, true).unwrap();
    instance_builder
        .set_item_type_stack_id(item_type_id_0, 0)
        .unwrap();
    instance_builder
        .set_item_type_stack_id(item_type_id_1, 1)
        .unwrap();
    instance_builder
        .set_item_type_stack_id(item_type_id_2, 2)
        .unwrap();
    let instance = instance_builder.build().unwrap();

    let mut sub_instance_builder = InstanceBuilder::new();
    sub_instance_builder.set_objective(Objective::Knapsack);
    sub_instance_builder.set_parameters(instance.parameters().clone());
    sub_instance_builder
        .add_bin_type_from(instance.bin_type(0))
        .unwrap();
    sub_instance_builder
        .add_item_type_from(&instance, 0, &[0])
        .unwrap();
    sub_instance_builder
        .add_item_type_from(&instance, 2, &[0])
        .unwrap();
    let sub_instance = sub_instance_builder.build().unwrap();

    assert_eq!(sub_instance.number_of_stacks(), 3);
    assert_eq!(sub_instance.number_of_non_empty_stacks(), 2);
    assert!(tree_search_hypergraph_supported(&sub_instance));
}

/// Knapsack instance whose optimal solution packs item types 0 and 1 (profit
/// 190), with the given knapsack cutoff.
fn build_knapsack_cutoff_instance(knapsack_cutoff: f64) -> guillotine::Instance {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Knapsack);
    instance_builder.set_knapsack_cutoff(knapsack_cutoff);
    instance_builder.add_bin_type(10, 10).unwrap();
    let item_type_id_0 = instance_builder.add_item_type(5, 10, true).unwrap();
    instance_builder
        .set_item_type_profit(item_type_id_0, 100.0)
        .unwrap();
    let item_type_id_1 = instance_builder.add_item_type(5, 10, true).unwrap();
    instance_builder
        .set_item_type_profit(item_type_id_1, 90.0)
        .unwrap();
    let item_type_id_2 = instance_builder.add_item_type(5, 10, true).unwrap();
    instance_builder
        .set_item_type_profit(item_type_id_2, 50.0)
        .unwrap();
    instance_builder.build().unwrap()
}

#[test]
fn knapsack_cutoff_above_optimum() {
    // No solution reaches the cutoff: the search stops with a bound below it.
    let instance = build_knapsack_cutoff_instance(200.0);
    let output =
        tree_search_hypergraph(&instance, &TreeSearchHypergraphParameters::default()).unwrap();
    assert!(output.knapsack_bound < 200.0);
    assert!(output.knapsack_bound >= 190.0 - 1e-6);
    assert!(output.is_proven_optimal());
}

#[test]
fn knapsack_cutoff_below_optimum() {
    // The optimal solution reaches the cutoff: it is found and proven.
    let instance = build_knapsack_cutoff_instance(150.0);
    let output =
        tree_search_hypergraph(&instance, &TreeSearchHypergraphParameters::default()).unwrap();
    assert_eq!(output.solution_pool.best().profit(), 190.0);
    assert!((output.knapsack_bound - 190.0).abs() < 1e-6);
}

#[test]
fn without_lagrangian_relaxation() {
    // The bounds ignore the numbers of copies: the same optimal solution must
    // be found on a small instance.
    let parameters = TreeSearchHypergraphParameters {
        use_lagrangian_relaxation: false,
        ..Default::default()
    };
    check_reference_with("knapsack_2evo", &parameters);
}

fn number_of_states_builder() -> InstanceBuilder {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(guillotine::CutOrientation::Any);
    builder
}

#[test]
fn number_of_states() {
    // 3 stages (the default): 4 * (3 + 1) * 3 * 3 states, plus the meta state
    // gathering the two orientations of an `Any` first stage.
    let instance = number_of_states_builder().build().unwrap();
    assert_eq!(
        tree_search_hypergraph_number_of_states(&instance),
        4 * 4 * 9 + 1
    );

    // Unlimited stages: one state per cell of the position grid.
    let mut builder = number_of_states_builder();
    builder.set_number_of_stages_unlimited();
    let instance = builder.build().unwrap();
    assert_eq!(tree_search_hypergraph_number_of_states(&instance), 9);
}
