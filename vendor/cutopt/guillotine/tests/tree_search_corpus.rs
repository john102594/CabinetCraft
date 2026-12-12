//! Additional upstream tree-search corpus references.

use std::path::PathBuf;

use guillotine::tree_search::{tree_search, TreeSearchParameters};
use guillotine::{InstanceBuilder, SolutionBuilder};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn check(name: &str) {
    let directory = repo_root().join(name);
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
    let instance = builder.build().unwrap();
    let mut reference_builder = SolutionBuilder::new(&instance);
    reference_builder
        .read_file(directory.join("solution.csv"))
        .unwrap();
    let reference = reference_builder.build().unwrap();
    let output = tree_search(
        &instance,
        &TreeSearchParameters {
            time_limit: 60.0,
            ..Default::default()
        },
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(
        !solution.worse_than(&reference) && !reference.worse_than(solution),
        "{}: {:.6} vs {:.6}",
        name,
        solution.profit(),
        reference.profit()
    );
}

#[test]
fn users_and_soft_trims() {
    for directory in [
        "packingsolver/data/rectangleguillotine/tests/knapsack_2nvo_soft_trims",
        "packingsolver/data/rectangleguillotine/tests/knapsack_3evo_soft_trims",
        "packingsolver/data/rectangleguillotine/tests/knapsack_3evo_soft_trims_cut_thickness",
        "packingsolver/data/rectangleguillotine/tests/soft_trims_horizontal",
        "packingsolver/data/rectangleguillotine/tests/soft_trims_two_stages",
    ] {
        check(directory);
    }
}

fn roadef_fixed_stack(name: &str) {
    use guillotine::optimize::{optimize, OptimizeParameters};
    use guillotine::types::Objective;
    let base = repo_root().join("packingsolver/data/rectangle");
    let mut builder0 = InstanceBuilder::new();
    builder0.set_objective(Objective::BinPackingWithLeftovers);
    builder0
        .read_bin_types(base.join("roadef2018").join(format!("{}_bins.csv", name)))
        .unwrap();
    builder0
        .read_defects(
            base.join("roadef2018")
                .join(format!("{}_defects.csv", name)),
        )
        .unwrap();
    builder0
        .read_item_types(base.join("roadef2018").join(format!("{}_items.csv", name)))
        .unwrap();
    builder0.set_roadef2018();
    let instance0 = builder0.build().unwrap();
    let mut reference_builder = SolutionBuilder::new(&instance0);
    reference_builder
        .read_file(
            base.join("..")
                .join("rectangle_solutions/roadef2018")
                .join(format!("{}_solution.csv", name)),
        )
        .unwrap();
    let reference = reference_builder.build().unwrap();

    let mut positions = vec![-1i32; instance0.number_of_item_types() as usize];
    let mut pos = 0i32;
    for bin_pos in 0..reference.number_of_different_bins() {
        let bin = reference.bin(bin_pos);
        for _ in 0..bin.copies {
            for node in &bin.nodes {
                if node.f == -1 || node.item_type_id < 0 {
                    continue;
                }
                if positions[node.item_type_id as usize] == -1 {
                    positions[node.item_type_id as usize] = pos;
                    pos += 1;
                }
            }
        }
    }
    let mut order: Vec<i32> = (0..instance0.number_of_item_types()).collect();
    order.sort_by_key(|&item_type_id| positions[item_type_id as usize]);

    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_parameters(instance0.parameters().clone());
    for bin_type_id in 0..instance0.number_of_bin_types() {
        builder
            .add_bin_type_from(instance0.bin_type(bin_type_id))
            .unwrap();
    }
    for &item_type_id in &order {
        let item_type = instance0.item_type(item_type_id);
        let new_item_type_id = builder
            .add_item_type(item_type.rect.w, item_type.rect.h, item_type.oriented)
            .unwrap();
        builder.set_item_type_stack_id(new_item_type_id, 0).unwrap();
        builder
            .set_item_type_profit(new_item_type_id, item_type.profit)
            .unwrap();
        builder
            .set_item_type_copies(new_item_type_id, item_type.copies)
            .unwrap();
    }
    let instance = builder.build().unwrap();

    let output = optimize(
        &instance,
        &OptimizeParameters {
            optimization_mode: guillotine::OptimizationMode::NotAnytimeSequential,
            not_anytime_tree_search_queue_size: 10_000_000,
            time_limit: 120.0,
            use_maximal_spaces: false,
            use_greedy: false,
            use_dp: false,
            use_lp: false,
            use_svc: false,
            use_tree_search: true,
            use_hypergraph: false,
            use_dichotomic_search: false,
            ..Default::default()
        },
    )
    .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(
        !solution.worse_than(&reference) && !reference.worse_than(solution),
        "roadef {}: {:.6} vs {:.6}",
        name,
        solution.waste(),
        reference.waste()
    );
}

#[test]
fn roadef_fixed_stack_cases() {
    for name in [
        "A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "A9", "B1", "B3",
    ] {
        roadef_fixed_stack(name);
    }
}

/// Cases B2 and B4 used to be known gaps (B2 timed out and B4 returned a
/// suboptimal waste). They are now exact, see the `x1` strictness fix in
/// `BranchingScheme::update`.
#[test]
fn roadef_fixed_stack_known_gaps() {
    for name in ["B2", "B4"] {
        roadef_fixed_stack(name);
    }
}
