//! Ports of upstream `tree_search/insertion_test.cpp` (first cases).

use guillotine::tree_search::{BranchingScheme, Insertion, Parameters};
use guillotine::types::{CutOrientation, Objective};
use guillotine::InstanceBuilder;

#[allow(clippy::too_many_arguments)]
fn insertion(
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

#[test]
fn insertion_df_m1_i() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let item_type_id = builder.add_item_type(500, 1000, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let insertions = scheme.insertions(&scheme.children(&root));
    assert_eq!(
        insertions,
        vec![
            insertion(0, -1, -1, 1000, 500, 1000, 3500, 3210, 0, 0),
            insertion(0, -1, -1, 500, 1000, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_0() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let item_type_id = builder.add_item_type(1000, 3210, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let item_type_id = builder.add_item_type(1000, 1500, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let i0 = insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0);
    let insertions = scheme.insertions(&scheme.children(&root));
    assert!(insertions.contains(&i0));
    let node_1 = scheme.child_tmp(&root, &i0);
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![
            insertion(1, -1, 0, 2500, 1000, 2500, 4500, 3210, 0, 0),
            insertion(1, -1, 0, 2000, 1500, 2000, 4500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_1_i() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(1000, 3210), (1000, 3000), (1100, 2000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let i0 = insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0);
    let node_1 = scheme.child_tmp(&root, &i0);
    let i1 = insertion(1, -1, 0, 4000, 1000, 4000, 4500, 3210, 0, 0);
    let node_2 = scheme.child_tmp(&node_1, &i1);
    assert_eq!(
        scheme.insertions(&scheme.children(&node_2)),
        vec![
            insertion(2, -1, 1, 4000, 2100, 3000, 4500, 3210, 0, 0),
            insertion(2, -1, 1, 4000, 3000, 2100, 4500, 3210, 0, 0),
        ]
    );
}

fn df1_case(widths: [(i64, i64); 3], expected: Vec<Insertion>) {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in widths {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let i0 = insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0);
    let node_1 = scheme.child_tmp(&root, &i0);
    let i1 = insertion(1, -1, 0, 4000, 1000, 4000, 4500, 3210, 0, 0);
    let node_2 = scheme.child_tmp(&node_1, &i1);
    assert_eq!(scheme.insertions(&scheme.children(&node_2)), expected);
}

#[test]
fn insertion_df_1_ii() {
    df1_case(
        [(1000, 3210), (1000, 3000), (1100, 2990)],
        vec![
            insertion(2, -1, 1, 4020, 2100, 3990, 4500, 3210, 1, 0),
            insertion(2, -1, 0, 5100, 2990, 5100, 6000, 3210, 0, 0),
        ],
    );
}

#[test]
fn insertion_df_1_iii() {
    df1_case(
        [(1000, 3210), (1000, 3000), (1100, 3010)],
        vec![
            insertion(2, -1, 1, 4030, 2100, 4010, 4500, 3210, 1, 0),
            insertion(2, -1, 0, 5100, 3010, 5100, 6000, 3210, 0, 0),
        ],
    );
}

#[test]
fn insertion_df_1_iv() {
    df1_case(
        [(1000, 3210), (1000, 3000), (1100, 3020)],
        vec![
            insertion(2, -1, 1, 4020, 2100, 4020, 4500, 3210, 0, 0),
            insertion(2, -1, 0, 5100, 3020, 5100, 6000, 3210, 0, 0),
        ],
    );
}

fn chain(widths: &[(i64, i64)], chain: &[Insertion]) -> Vec<Insertion> {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in widths {
        let item_type_id = builder.add_item_type(*width, *height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let mut node = scheme.root();
    for ins in chain {
        let children = scheme.children(&node);
        assert!(
            scheme.insertions(&children).contains(ins),
            "step insertion not generated"
        );
        node = scheme.child_tmp(&node, ins);
    }
    scheme.insertions(&scheme.children(&node))
}

#[test]
fn insertion_df_1_v() {
    let widths = [(1000, 3210), (1000, 3000), (1100, 3010), (1110, 3050)];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 4000, 1000, 4000, 4500, 3210, 0, 0),
        insertion(2, -1, 1, 4030, 2100, 4010, 4500, 3210, 1, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(3, -1, 1, 4050, 3210, 4050, 4500, 3210, 0, 0),
            insertion(3, -1, 0, 5140, 3050, 5140, 6000, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_1_min_waste_i() {
    let widths = [(1500, 2000), (1000, 1500), (1010, 1500), (1000, 1500)];
    let steps = [
        insertion(0, -1, -1, 2000, 1500, 2000, 3500, 3210, 0, 0),
        insertion(1, -1, 1, 2000, 3000, 1000, 3500, 3210, 0, 0),
        insertion(2, -1, 2, 2030, 3000, 2010, 3500, 3210, 1, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(3, -1, 2, 3010, 3000, 3010, 3500, 3210, 0, 0),
            insertion(3, -1, 0, 3530, 1000, 3530, 5530, 3210, 0, 0),
            insertion(3, -1, 0, 3030, 1500, 3030, 5530, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_1_min_waste_ii() {
    let widths = [(1000, 2000), (1010, 2005), (1200, 2010)];
    let steps = [
        insertion(0, -1, -1, 2000, 1000, 2000, 3500, 3210, 0, 0),
        insertion(1, -1, 1, 2025, 2010, 2005, 3500, 3210, 1, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(2, -1, 2, 3205, 3010, 3205, 3500, 3210, 0, 0),
            insertion(2, -1, 1, 2030, 3210, 2010, 3500, 3210, 1, 0),
            insertion(2, -1, 0, 4035, 1200, 4035, 5525, 3210, 0, 0),
            insertion(2, -1, 0, 3225, 2010, 3225, 5525, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_2_i() {
    let widths = [(1000, 3210), (1000, 2000), (500, 2210), (700, 1010)];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 3000, 1000, 3000, 4500, 3210, 0, 0),
        insertion(2, -1, 1, 3000, 3210, 1500, 4500, 3210, 0, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![insertion(3, -1, 2, 3000, 3210, 2200, 4500, 3210, 0, 0)]
    );
}

#[test]
fn insertion_df_2_ii() {
    let widths = [(1000, 3210), (1000, 2000), (500, 1010), (700, 1000)];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 3000, 1000, 3000, 4500, 3210, 0, 0),
        insertion(2, -1, 1, 3000, 2010, 1500, 4500, 3210, 0, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(3, -1, 2, 3000, 2010, 2500, 4500, 3210, 0, 0),
            insertion(3, -1, 2, 3000, 2030, 2200, 4500, 3210, 0, 1),
        ]
    );
}

#[test]
fn insertion_df_2_iii() {
    let widths = [(1000, 3210), (1000, 2000), (500, 1000), (700, 1010)];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 3000, 1000, 3000, 4500, 3210, 0, 0),
        insertion(2, -1, 1, 3000, 2000, 1500, 4500, 3210, 0, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(3, -1, 2, 3000, 2000, 2510, 4500, 3210, 0, 0),
            insertion(3, -1, 2, 3000, 2030, 2200, 4500, 3210, 0, 1),
        ]
    );
}

#[test]
fn insertion_df_2_iv() {
    let widths = [(1000, 3210), (1000, 2000), (1000, 1500), (1000, 2000)];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 3000, 1000, 3000, 4500, 3210, 0, 0),
        insertion(2, -1, 1, 3000, 2500, 2000, 4500, 3210, 0, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(3, -1, 2, 4000, 2500, 4000, 4500, 3210, 0, 0),
            insertion(3, -1, 2, 3000, 3000, 3000, 4500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_df_2_v() {
    let widths = [(1000, 1500), (500, 1000), (500, 1500)];
    let steps = [
        insertion(0, -1, -1, 1000, 1500, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 1, 1000, 2500, 500, 3500, 3210, 0, 0),
    ];
    assert_eq!(
        chain(&widths, &steps),
        vec![
            insertion(2, -1, 2, 2000, 2500, 2000, 3500, 3210, 0, 0),
            insertion(2, -1, 2, 1000, 3000, 1000, 3500, 3210, 0, 0),
        ]
    );
}

fn chain_stacks(widths: &[(i64, i64)], stacks: &[i32], steps: &[Insertion]) -> Vec<Insertion> {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for ((width, height), stack_id) in widths.iter().zip(stacks) {
        let item_type_id = builder.add_item_type(*width, *height, false).unwrap();
        builder
            .set_item_type_stack_id(item_type_id, *stack_id)
            .unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let mut node = scheme.root();
    for ins in steps {
        let children = scheme.children(&node);
        assert!(
            scheme.insertions(&children).contains(ins),
            "step insertion not generated"
        );
        node = scheme.child_tmp(&node, ins);
    }
    scheme.insertions(&scheme.children(&node))
}

#[test]
fn insertion_x_1() {
    let widths = [(500, 980), (500, 990), (500, 1000)];
    let stacks = [0, 1, 2];
    let steps = [
        insertion(0, -1, -1, 980, 500, 980, 3500, 3210, 0, 0),
        insertion(1, -1, 1, 1010, 1000, 990, 3500, 3210, 1, 0),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![
            insertion(2, -1, 2, 1990, 1000, 1990, 3500, 3210, 0, 0),
            insertion(2, -1, 2, 1490, 1500, 1490, 3500, 3210, 0, 0),
            insertion(2, -1, 1, 1020, 1500, 1000, 3500, 3210, 1, 0),
            insertion(2, -1, 1, 1010, 2000, 500, 3500, 3210, 1, 0),
        ]
    );
}

#[test]
fn insertion_x_2() {
    let widths = [
        (431, 658),
        (431, 1170),
        (303, 1054),
        (568, 1399),
        (545, 872),
    ];
    let stacks = [0, 1, 2, 3, 4];
    let steps = [
        insertion(0, -1, -1, 431, 658, 431, 3500, 3210, 0, 0),
        insertion(1, -1, 2, 862, 1170, 862, 3500, 3210, 0, 0),
        insertion(2, -1, 1, 862, 2224, 303, 3500, 3210, 0, 0),
        insertion(3, -1, 2, 891, 2569, 871, 3500, 3210, 1, 0),
        insertion(4, -1, 1, 892, 3114, 872, 3500, 3210, 1, 0),
    ];
    let _ = chain_stacks(&widths, &stacks, &steps);
}

#[test]
fn insertion_x_3() {
    let widths = [(3000, 3210), (1000, 2960), (1000, 2970)];
    let stacks = [0, 1, 2];
    let steps = [
        insertion(0, -1, -1, 3000, 3210, 3000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 5960, 1000, 5960, 6000, 3210, 0, 0),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![insertion(2, -1, 1, 6000, 2000, 5970, 6000, 3210, 0, 0)]
    );
}

#[test]
fn insertion_y_1() {
    let widths = [(500, 980), (500, 990), (500, 1000)];
    let stacks = [0, 1, 2];
    let steps = [
        insertion(0, -1, -1, 500, 980, 500, 3500, 3210, 0, 0),
        insertion(1, -1, 2, 1000, 1010, 1000, 3500, 3210, 0, 1),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![
            insertion(2, -1, 2, 2000, 1010, 2000, 3500, 3210, 0, 1),
            insertion(2, -1, 2, 1500, 1020, 1500, 3500, 3210, 0, 1),
            insertion(2, -1, 1, 1000, 1510, 1000, 3500, 3210, 0, 0),
            insertion(2, -1, 1, 1000, 2010, 500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_y_2() {
    let widths = [(1000, 3000), (1000, 3200)];
    let stacks = [0, 1];
    let steps = [insertion(0, -1, -1, 1000, 3000, 1000, 3500, 3210, 0, 0)];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![insertion(1, -1, 0, 4200, 1000, 4200, 4500, 3210, 0, 0)]
    );
}

#[test]
fn insertion_4_cut_df_m1() {
    let widths = [
        (400, 1000),
        (500, 1001),
        (700, 1002),
        (200, 1000),
        (590, 1003),
    ];
    let stacks = [0, 0, 0, 1, 1];
    let steps = [insertion(0, 3, -1, 1000, 600, 1000, 3500, 3210, 0, 2)];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![
            insertion(1, -1, 2, 2001, 600, 2001, 3500, 3210, 0, 2),
            insertion(1, -1, 1, 1021, 1100, 1001, 3500, 3210, 1, 0),
            insertion(1, -1, 1, 1000, 1601, 500, 3500, 3210, 0, 0),
            insertion(4, -1, 1, 1023, 1190, 1003, 3500, 3210, 1, 0),
            insertion(4, -1, 1, 1000, 1603, 590, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_df_0() {
    let widths = [
        (400, 1000),
        (500, 1001),
        (700, 1002),
        (200, 1000),
        (590, 1003),
        (1000, 3210),
    ];
    let stacks = [0, 0, 0, 1, 1, 2];
    let steps = [
        insertion(5, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(0, 3, 0, 2000, 600, 2000, 4500, 3210, 0, 2),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![
            insertion(1, -1, 2, 3001, 600, 3001, 4500, 3210, 0, 2),
            insertion(1, -1, 1, 2021, 1100, 2001, 4500, 3210, 1, 0),
            insertion(1, -1, 1, 2000, 1601, 1500, 4500, 3210, 0, 0),
            insertion(4, -1, 1, 2023, 1190, 2003, 4500, 3210, 1, 0),
            insertion(4, -1, 1, 2000, 1603, 1590, 4500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_df_1() {
    let widths = [
        (3210, 1000),
        (1000, 2000),
        (400, 1000),
        (500, 1001),
        (700, 1002),
        (200, 1000),
        (590, 1003),
    ];
    let stacks = [0, 1, 2, 2, 2, 3, 3];
    let steps = [
        insertion(0, -1, -1, 1000, 3210, 1000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 3000, 1000, 3000, 4500, 3210, 0, 0),
        insertion(2, 5, 1, 3000, 1600, 2000, 4500, 3210, 0, 2),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![
            insertion(3, -1, 2, 3021, 1600, 3001, 4500, 3210, 1, 2),
            insertion(3, -1, 1, 3000, 2100, 2001, 4500, 3210, 0, 0),
            insertion(3, -1, 1, 3000, 2601, 1500, 4500, 3210, 0, 0),
            insertion(6, -1, 1, 3000, 2190, 2003, 4500, 3210, 0, 0),
            insertion(6, -1, 1, 3000, 2603, 1590, 4500, 3210, 0, 0),
        ]
    );
}

#[test]
fn insertion_4_cut_df_2() {
    let widths = [
        (3000, 3210),
        (2000, 3000),
        (500, 1000),
        (400, 1000),
        (500, 1000),
        (700, 1000),
        (200, 1000),
        (590, 1000),
    ];
    let stacks = [0, 1, 2, 3, 3, 3, 4, 4];
    let steps = [
        insertion(0, -1, -1, 3000, 3210, 3000, 3500, 3210, 0, 0),
        insertion(1, -1, 0, 6000, 2000, 6000, 6000, 3210, 0, 0),
        insertion(2, -1, 1, 6000, 2500, 4000, 6000, 3210, 0, 0),
        insertion(3, 6, 2, 6000, 2600, 5000, 6000, 3210, 0, 2),
    ];
    assert_eq!(
        chain_stacks(&widths, &stacks, &steps),
        vec![insertion(4, -1, 2, 6000, 2600, 6000, 6000, 3210, 0, 2)]
    );
}

fn chain_builder(builder: InstanceBuilder, steps: &[Insertion]) -> Vec<Insertion> {
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let mut node = scheme.root();
    for ins in steps {
        let children = scheme.children(&node);
        assert!(
            scheme.insertions(&children).contains(ins),
            "step insertion not generated"
        );
        node = scheme.child_tmp(&node, ins);
    }
    scheme.insertions(&scheme.children(&node))
}

#[test]
fn plate_rotation_i() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.set_first_stage_orientation(CutOrientation::Horizontal);
    let item_type_id = builder.add_item_type(500, 1000, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    assert_eq!(
        chain_builder(builder, &[]),
        vec![insertion(0, -1, -2, 1000, 500, 1000, 3210, 6000, 0, 0)]
    );
}

#[test]
fn insertion_symmetry() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    builder.set_item_types_oriented(true);
    for (width, height) in [(70, 100), (40, 80), (40, 80)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(100, 200).unwrap();
    let steps = [
        insertion(0, -1, -1, 70, 100, 70, 100, 200, 1, 1),
        insertion(1, -1, 1, 70, 180, 40, 100, 200, 1, 1),
    ];
    assert_eq!(
        chain_builder(builder, &steps),
        vec![insertion(2, -1, 2, 80, 180, 80, 100, 200, 1, 1)]
    );
}

#[test]
fn insertion_two_staged_min_waste_i() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.set_number_of_stages(2);
    builder.set_minimum_distance_2_cuts(0);
    for _ in 0..2 {
        let item_type_id = builder.add_item_type(500, 3200, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    assert_eq!(
        chain_builder(builder, &[]),
        vec![insertion(0, -1, -2, 3210, 3200, 500, 3210, 3500, 0, 0)]
    );
}

#[test]
fn insertion_two_staged_min_waste_ii() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.set_number_of_stages(2);
    builder.set_minimum_distance_2_cuts(0);
    let item_type_id = builder.add_item_type(250, 3200, false).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 240, 3190, 10, 10).unwrap();
    assert_eq!(
        chain_builder(builder, &[]),
        vec![insertion(0, -1, -2, 3210, 3200, 250, 3210, 3500, 0, 0)]
    );
}

#[test]
fn insertion_update() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(3000, 1500), (3050, 1500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 3005, 1590, 10, 10).unwrap();
    let steps = [insertion(0, -1, -1, 3000, 1500, 3000, 3500, 3210, 0, 0)];
    assert_eq!(
        chain_builder(builder, &steps),
        vec![
            insertion(-1, 1, 1, 3050, 3100, 3050, 3500, 3210, 0, 1),
            insertion(1, -1, 2, 4520, 3050, 4520, 6000, 3210, 0, 0),
        ]
    );
}
