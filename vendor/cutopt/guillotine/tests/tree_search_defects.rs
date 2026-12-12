//! Ports of upstream `tree_search/defect_test.cpp` (first cases).

use guillotine::tree_search::{BranchingScheme, Insertion, Parameters};
use guillotine::types::{CutOrientation, Objective};
use guillotine::InstanceBuilder;

fn scheme(instance: &guillotine::Instance) -> BranchingScheme<'_> {
    BranchingScheme::new(
        instance,
        Parameters {
            guide_id: 0,
            first_stage_orientation: CutOrientation::Vertical,
            forbid_rotation: false,
        },
    )
    .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn ins(
    item_type_id_1: i32,
    item_type_id_2: i32,
    df: i16,
    x1: i64,
    y2: i64,
    x3: i64,
    x1_max: i64,
    y2_max: i64,
    z1: i64,
    z2: i64,
) -> Insertion {
    Insertion {
        item_type_id_1,
        item_type_id_2,
        df,
        x1,
        y2,
        x3,
        x1_max,
        y2_max,
        z1,
        z2,
    }
}

fn chain(builder: InstanceBuilder, steps: &[Insertion]) -> Vec<Insertion> {
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let mut node = scheme.root();
    for insertion in steps {
        let children = scheme.children(&node);
        assert!(
            scheme.insertions(&children).contains(insertion),
            "step insertion not generated"
        );
        node = scheme.child_tmp(&node, insertion);
    }
    scheme.insertions(&scheme.children(&node))
}

#[test]
fn insertion_no_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let item_type_id = builder.add_item_type(500, 1000, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 2000, 1500, 2, 2).unwrap();
    assert_eq!(
        chain(builder, &[]),
        vec![
            ins(0, -1, -1, 1000, 500, 1000, 3500, 3210, 0, 0),
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_1() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (700, 1000), (1700, 2000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 500, 248, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 1000, 750, 1000, 3500, 3210, 0, 1),
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
            ins(0, -1, 2, 1502, 500, 1502, 3500, 3210, 0, 0),
            ins(0, 1, 2, 1502, 1200, 1502, 3500, 3210, 0, 2),
            ins(0, 1, 1, 1000, 1450, 1000, 3500, 3210, 0, 2),
        ]
    );
    let node_1 = scheme.child_tmp(&root, &ins(-1, 0, -1, 1000, 750, 1000, 3500, 3210, 0, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(1, -1, 2, 2000, 750, 2000, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1700, 1000, 1700, 3500, 3210, 0, 0),
            ins(1, -1, 1, 1000, 1450, 1000, 3500, 3210, 0, 0),
            ins(1, -1, 1, 1000, 1750, 700, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_2() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (700, 1000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 500, 298, 2, 2).unwrap();
    builder.add_defect(bin_type_id, 500, 898, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 1000, 800, 1000, 3500, 3210, 0, 1),
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
            ins(0, -1, 2, 1502, 500, 1502, 3500, 3210, 0, 0),
            ins(0, 1, 2, 1502, 1200, 1502, 3500, 3210, 0, 2),
            ins(0, 1, 1, 1000, 2100, 1000, 3500, 3210, 0, 2),
        ]
    );
    let node_1 = scheme.child_tmp(&root, &ins(-1, 0, -1, 1000, 800, 1000, 3500, 3210, 0, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(1, -1, 2, 2000, 800, 2000, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1700, 1400, 1700, 3500, 3210, 0, 1),
            ins(-1, 1, 1, 1000, 1600, 1000, 3500, 3210, 0, 1),
            ins(-1, 1, 1, 1000, 1900, 700, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1502, 1500, 1502, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_4() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (500, 1500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 1000, 248, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(-1, 1, 2, 2000, 1000, 2000, 3500, 3210, 0, 0),
            ins(1, -1, 2, 1000, 1500, 1000, 3500, 3210, 0, 0),
            ins(1, -1, 1, 500, 2500, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_5() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (500, 1500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 1000, 248, 2, 2).unwrap();
    builder.add_defect(bin_type_id, 1000, 798, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(-1, 1, 2, 2000, 1300, 2000, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1000, 1500, 1000, 3500, 3210, 0, 0),
            ins(1, -1, 2, 2502, 1000, 2502, 3500, 3210, 0, 0),
            ins(1, -1, 1, 500, 2500, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_3() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (700, 1000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 500, 298, 2, 2).unwrap();
    builder.add_defect(bin_type_id, 500, 898, 2, 2).unwrap();
    builder.add_defect(bin_type_id, 500, 1298, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 1000, 800, 1000, 3500, 3210, 0, 1),
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
            ins(0, -1, 2, 1502, 500, 1502, 3500, 3210, 0, 0),
            ins(0, 1, 2, 1502, 1200, 1502, 3500, 3210, 0, 2),
            ins(0, 1, 1, 1000, 2500, 1000, 3500, 3210, 0, 2),
        ]
    );
    let node_1 = scheme.child_tmp(&root, &ins(-1, 0, -1, 1000, 800, 1000, 3500, 3210, 0, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(1, -1, 2, 2000, 800, 2000, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1700, 1800, 1700, 3500, 3210, 0, 1),
            ins(-1, 1, 1, 1000, 2000, 1000, 3500, 3210, 0, 1),
            ins(-1, 1, 1, 1000, 2300, 700, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1502, 1500, 1502, 3500, 3210, 0, 0),
            ins(1, -1, 2, 1202, 1800, 1202, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_6() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (500, 1000), (500, 1500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 1250, 748, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, 1, -1, 1000, 1000, 1000, 3500, 3210, 0, 2));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(2, -1, 2, 2500, 1000, 2500, 3500, 3210, 0, 2),
            ins(2, -1, 1, 1500, 1500, 1500, 3500, 3210, 0, 0),
            ins(2, -1, 1, 1000, 2500, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_7() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let item_type_id = builder.add_item_type(500, 1000, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 248, 8, 2, 2).unwrap();
    assert_eq!(
        chain(builder, &[]),
        vec![
            ins(-1, 0, -1, 1000, 520, 1000, 3500, 3210, 0, 1),
            ins(-1, 0, -1, 500, 1020, 500, 3500, 3210, 0, 1),
            ins(0, -1, 2, 1250, 500, 1250, 3500, 3210, 0, 0),
            ins(0, -1, 2, 750, 1000, 750, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_defect_8() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (200, 3170), (200, 3180)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 498, 248, 2, 2).unwrap();
    builder.add_defect(bin_type_id, 498, 3205, 2, 2).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(-1, 0, -1, 1000, 750, 1000, 3500, 3210, 0, 1));
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 2, 1200, 3170, 1200, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_2)),
        vec![
            ins(2, -1, 0, 4380, 200, 4380, 4700, 3210, 0, 0),
            ins(2, -1, 0, 1400, 3180, 1400, 4700, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(2000, 1000), (3000, 1000), (3000, 1000), (3000, 3210)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 2490, 1200, 10, 10).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 2000, 1000, 2000, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(1, -1, 2, 3500, 3000, 3500, 3500, 3210, 0, 0),
            ins(1, -1, 0, 5000, 1000, 5000, 5500, 3210, 0, 0),
            ins(1, 2, 1, 3000, 3210, 3000, 3500, 3210, 0, 2),
            ins(-1, 1, 1, 3000, 2210, 3000, 3500, 3210, 0, 1),
            ins(1, 2, 2, 5500, 2000, 5500, 5500, 3210, 0, 2),
            ins(1, 2, 1, 5000, 3210, 5000, 5500, 3210, 0, 2),
        ]
    );
}

#[test]
fn insertion_cut_on_defect_1() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (1000, 1000), (200, 3180)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 500, 995, 10, 10).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 1000, 500, 1000, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(1, -1, 2, 2000, 1020, 2000, 3500, 3210, 0, 1),
            ins(-1, 1, 1, 1000, 2005, 1000, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1510, 1500, 1510, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_on_defect_4() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let item_type_id = builder.add_item_type(500, 1000, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 990, 0, 20, 20).unwrap();
    assert_eq!(
        chain(builder, &[]),
        vec![
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
            ins(0, -1, 2, 2010, 500, 2010, 3500, 3210, 0, 0),
            ins(0, -1, 1, 1020, 520, 1000, 3500, 3210, 1, 0),
        ]
    );
}

#[test]
fn insertion_x_max_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 1000), (510, 1500), (520, 2500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 2000, 495, 10, 10).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 1000, 500, 1000, 3500, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            ins(-1, 1, 2, 2500, 1015, 2500, 3500, 3210, 0, 1),
            ins(1, -1, 2, 1510, 1500, 1510, 3500, 3210, 0, 0),
            ins(1, -1, 1, 1500, 1010, 1500, 2000, 3210, 0, 0),
            ins(1, -1, 1, 1000, 2000, 510, 2000, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_y_max_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(1000, 500), (1010, 400), (1020, 1000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 995, 900, 10, 10).unwrap();
    assert_eq!(
        chain(builder, &[]),
        vec![
            ins(0, -1, -1, 1020, 500, 1000, 3500, 900, 1, 0),
            ins(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
        ]
    );
}

fn optimize_cutting_cost(instance: &guillotine::Instance) -> guillotine::Solution<'_> {
    use guillotine::tree_search::{tree_search, TreeSearchParameters};
    tree_search(instance, &TreeSearchParameters::default())
        .unwrap()
        .solution_pool
        .best()
        .clone()
}

#[test]
fn cutting_cost_single_item() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    builder.set_fixed_cutting_cost(0, 10);
    builder.set_variable_cutting_cost(0, 1);
    for stage_id in 1..=4 {
        builder.set_fixed_cutting_cost(stage_id, 5);
        builder.set_variable_cutting_cost(stage_id, 1);
    }
    let instance = builder.build().unwrap();
    let solution = optimize_cutting_cost(&instance);
    assert!(solution.full());
    assert_eq!(solution.cutting_cost(), 10 + 100 * 100);
}

#[test]
fn cutting_cost_two_columns() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.set_item_type_copies(item_type_id, 2).unwrap();
    let bin_type_id = builder.add_bin_type(200, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    builder.set_fixed_cutting_cost(0, 10);
    builder.set_variable_cutting_cost(0, 1);
    builder.set_fixed_cutting_cost(1, 5);
    builder.set_variable_cutting_cost(1, 1);
    for stage_id in 2..=4 {
        builder.set_fixed_cutting_cost(stage_id, 5);
        builder.set_variable_cutting_cost(stage_id, 1);
    }
    let instance = builder.build().unwrap();
    let solution = optimize_cutting_cost(&instance);
    assert!(solution.full());
    assert_eq!(solution.cutting_cost(), 10 + 200 * 100 + 5 + 100);
}

#[test]
fn cutting_cost_unset_is_zero() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    let instance = builder.build().unwrap();
    let solution = optimize_cutting_cost(&instance);
    assert!(solution.full());
    assert_eq!(solution.cutting_cost(), 0);
}

#[test]
fn cutting_cost_waste_cost() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.set_item_type_copies(item_type_id, 2).unwrap();
    let bin_type_id = builder.add_bin_type(150, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    builder.set_waste_cost(2);
    let instance = builder.build().unwrap();
    let solution = optimize_cutting_cost(&instance);
    assert!(solution.full());
    assert_eq!(solution.cutting_cost(), 10000);
}

#[test]
fn cutting_cost_too_many_at_build() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::Exact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    for stage_id in 0..=4 {
        builder.set_fixed_cutting_cost(stage_id, 5);
    }
    assert!(builder.build().is_err());
}

#[test]
fn cutting_cost_round_trip() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingCuttingCost);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::Exact);
    let item_type_id = builder.add_item_type(100, 100, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(100, 100).unwrap();
    builder.set_bin_type_cost(bin_type_id, 1.0).unwrap();
    builder.set_bin_type_copies(bin_type_id, -1).unwrap();
    builder.set_fixed_cutting_cost(0, 10);
    builder.set_variable_cutting_cost(0, 1);
    for stage_id in 1..=3 {
        builder.set_fixed_cutting_cost(stage_id, 5);
        builder.set_variable_cutting_cost(stage_id, 1);
    }
    let instance = builder.build().unwrap();
    let path = std::env::temp_dir().join(format!(
        "guillotine_cutting_cost_roundtrip_{}.json",
        std::process::id()
    ));
    instance.write(&path).unwrap();
    let mut read_builder = InstanceBuilder::new();
    read_builder.read_json_file(&path).unwrap();
    let read_instance = read_builder.build().unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(read_instance.objective(), instance.objective());
    assert_eq!(
        read_instance.parameters().number_of_stages,
        instance.parameters().number_of_stages
    );
    assert_eq!(
        read_instance.parameters().cut_type,
        instance.parameters().cut_type
    );
    assert_eq!(
        read_instance.parameters().cutting_costs.len(),
        instance.parameters().cutting_costs.len()
    );
    for (read_cost, cost) in read_instance
        .parameters()
        .cutting_costs
        .iter()
        .zip(&instance.parameters().cutting_costs)
    {
        assert_eq!(read_cost.fixed, cost.fixed);
        assert_eq!(read_cost.variable, cost.variable);
    }
}
