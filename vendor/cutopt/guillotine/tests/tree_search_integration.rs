//! Ports of upstream `tree_search/integration_test.cpp`.

use std::path::PathBuf;

use guillotine::tree_search::{tree_search, BranchingScheme, Parameters, TreeSearchParameters};
use guillotine::types::{CutOrientation, CutType, Objective};
use guillotine::InstanceBuilder;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scheme(instance: &guillotine::Instance, guide_id: i32) -> BranchingScheme<'_> {
    BranchingScheme::new(
        instance,
        Parameters {
            guide_id,
            first_stage_orientation: CutOrientation::Any,
            forbid_rotation: false,
        },
    )
    .unwrap()
}

fn best_solution(instance: &guillotine::Instance, guide_id: i32) -> guillotine::Solution<'_> {
    let output = tree_search(
        instance,
        &TreeSearchParameters {
            guides: vec![guide_id],
            time_limit: 30.0,
            ..Default::default()
        },
    )
    .unwrap();
    output.solution_pool.best().clone()
}

#[test]
fn conversion_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.set_number_of_stages(2);
    builder.set_minimum_distance_2_cuts(0);
    for (width, height, stack_id) in [(3000, 3210, 0), (3000, 500, 1)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder
            .set_item_type_stack_id(item_type_id, stack_id)
            .unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 3100, 600, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance, 0);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(
        &root,
        &guillotine::tree_search::Insertion {
            item_type_id_1: 0,
            item_type_id_2: -1,
            df: -2,
            x1: 3210,
            y2: 3000,
            x3: 3210,
            x1_max: 3210,
            y2_max: 3500,
            z1: 0,
            z2: 0,
        },
    );
    let node_2 = scheme.child_tmp(
        &node_1,
        &guillotine::tree_search::Insertion {
            item_type_id_1: 1,
            item_type_id_2: -1,
            df: 1,
            x1: 3210,
            y2: 6000,
            x3: 500,
            x1_max: 3210,
            y2_max: 6000,
            z1: 0,
            z2: 0,
        },
    );
    let arena = vec![root, node_1, node_2];
    let solution = scheme.to_solution(&arena, 2, false).unwrap();
    assert!(solution.feasible());
}

fn integration_instance(name: &str, cut_type: Option<CutType>) -> guillotine::Instance {
    let directory = repo_root()
        .join("packingsolver/data/rectangle/tests")
        .join(name);
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder
        .read_item_types(directory.join("items.csv"))
        .unwrap();
    builder.read_bin_types(directory.join("bins.csv")).unwrap();
    builder.read_defects(directory.join("defects.csv")).unwrap();
    builder.set_roadef2018();
    if let Some(cut_type) = cut_type {
        builder.set_cut_type(cut_type);
    }
    builder.build().unwrap()
}

#[test]
fn integration_c1() {
    let instance = integration_instance("C1", None);
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 0);
}

#[test]
fn integration_c2() {
    let instance = integration_instance("C2", None);
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 210 * 5700);
}

#[test]
fn integration_c3() {
    let instance = integration_instance("C3", None);
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 0);
}

#[test]
fn integration_c11() {
    let instance = integration_instance("C11", Some(CutType::Exact));
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 3210 * (6000 + 210) - instance.item_area());
}

fn synthetic_defect_instance(
    items: &[(i64, i64)],
    defects: &[(i64, i64, i64, i64)],
    cut_type: Option<CutType>,
) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    if let Some(cut_type) = cut_type {
        builder.set_cut_type(cut_type);
    }
    for (width, height) in items {
        let item_type_id = builder.add_item_type(*width, *height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    for (x, y, w, h) in defects {
        builder.add_defect(bin_type_id, *x, *y, *w, *h).unwrap();
    }
    builder.build().unwrap()
}

#[test]
fn integration_defect_1() {
    let instance =
        synthetic_defect_instance(&[(500, 1000), (1500, 1600)], &[(950, 950, 100, 100)], None);
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 3210 * 1500 - instance.item_area());
}

#[test]
fn integration_defect_2() {
    let instance = synthetic_defect_instance(
        &[(500, 1000), (500, 1500), (1500, 1600)],
        &[(950, 1250, 50, 50)],
        None,
    );
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 3210 * 1500 - instance.item_area());
}

#[test]
fn integration_defect_3() {
    let instance = synthetic_defect_instance(
        &[(500, 2900), (500, 2800), (2950, 3210)],
        &[(2950, 1500, 100, 100)],
        None,
    );
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 3210 * 6000 - instance.item_area());
}

#[test]
fn integration_defect_4() {
    let instance = synthetic_defect_instance(
        &[(1400, 1600), (1500, 1500), (1500, 3000)],
        &[(1000, 3100, 10, 10), (2000, 200, 10, 10)],
        Some(CutType::Exact),
    );
    let solution = best_solution(&instance, 6);
    assert!(solution.full());
    assert_eq!(solution.waste(), 3210 * 3000 - instance.item_area());
}
