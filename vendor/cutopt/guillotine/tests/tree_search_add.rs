//! Ports of upstream `tree_search/add_test.cpp`.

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

#[test]
fn apply_insertion_1() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.add_item_type(200, 300, false).unwrap();
    builder.add_item_type(300, 400, false).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(root.number_of_bins, 0);
    assert_eq!(root.number_of_items, 0);
    assert_eq!(root.waste, 0);

    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 300, 200, 300, 3500, 3210, 0, 0));
    assert_eq!(node_1.z1, 0);
    assert_eq!(node_1.z2, 0);
    assert_eq!(node_1.x1_max, 3500);
    assert_eq!(node_1.y2_max, 3210);
    assert_eq!(node_1.number_of_bins, 1);
    assert_eq!(node_1.number_of_items, 1);
    assert_eq!(node_1.waste, 0);

    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 0, 700, 300, 700, 3800, 3210, 0, 0));
    assert_eq!(node_2.z1, 0);
    assert_eq!(node_2.z2, 0);
    assert_eq!(node_2.x1_max, 3800);
    assert_eq!(node_2.y2_max, 3210);
    assert_eq!(node_2.number_of_bins, 1);
    assert_eq!(node_2.number_of_items, 2);
    assert_eq!(node_2.waste, 3210 * 700 - 200 * 300 - 300 * 400);
}

#[test]
fn apply_insertion_2() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.add_item_type(500, 600, false).unwrap();
    builder.add_item_type(200, 300, false).unwrap();
    builder.add_item_type(100, 400, false).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(1, -1, -1, 300, 200, 300, 3500, 3210, 0, 0));
    let node_2 = scheme.child_tmp(&node_1, &ins(2, -1, 2, 700, 200, 700, 3500, 3210, 0, 0));
    assert_eq!(node_2.z1, 0);
    assert_eq!(node_2.z2, 0);
    assert_eq!(node_2.x1_max, 3500);
    assert_eq!(node_2.y2_max, 3210);
    assert_eq!(node_2.number_of_bins, 1);
    assert_eq!(node_2.number_of_items, 2);
    assert_eq!(node_2.waste, 100 * 400);

    let node_3 = scheme.child_tmp(&node_2, &ins(0, -1, 1, 700, 800, 500, 3500, 3210, 0, 0));
    assert_eq!(node_3.z1, 0);
    assert_eq!(node_3.z2, 0);
    assert_eq!(node_3.x1_max, 3500);
    assert_eq!(node_3.y2_max, 3210);
    assert_eq!(node_3.number_of_bins, 1);
    assert_eq!(node_3.number_of_items, 3);
    assert_eq!(node_3.x1_curr, 700);
    assert_eq!(node_3.current_area, 700 * 3210);
    assert_eq!(node_3.item_area, 300 * 200 + 100 * 400 + 500 * 600);
    assert_eq!(node_3.waste, 700 * 3210 - 300 * 200 - 100 * 400 - 500 * 600);
}

#[test]
fn node_hash_follows_pos_stack() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.set_number_of_stages(3);
    builder.set_cut_type(guillotine::types::CutType::NonExact);
    for (width, height) in [(300, 200), (250, 400), (500, 150)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_copies(item_type_id, 2).unwrap();
    }
    builder.add_bin_type(2000, 1000).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let mut nodes = vec![scheme.root()];
    let mut level = nodes.clone();
    for _ in 0..3 {
        let mut next = Vec::new();
        for node in &level {
            for child in scheme.children(node) {
                next.push(child);
            }
        }
        nodes.extend(next.iter().cloned());
        level = next;
    }
    let mut same_pos_stack_pairs = 0;
    let mut different_pos_stack_pairs = 0;
    for i in 0..nodes.len() {
        for j in i + 1..nodes.len() {
            let same_pos_stack = nodes[i].pos_stack == nodes[j].pos_stack;
            let same_hash = nodes[i].pos_stack_hash == nodes[j].pos_stack_hash;
            if same_pos_stack {
                same_pos_stack_pairs += 1;
                assert!(
                    same_hash,
                    "nodes {} and {} share pos_stack but not hash",
                    i, j
                );
            } else {
                different_pos_stack_pairs += 1;
                assert!(
                    !same_hash,
                    "nodes {} and {} share hash but not pos_stack",
                    i, j
                );
            }
        }
    }
    assert!(same_pos_stack_pairs > 0);
    assert!(different_pos_stack_pairs > 0);
}

#[test]
fn waste_1() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 500), (300, 300), (400, 400)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 500, 500, 500, 3500, 3210, 0, 0));
    assert_eq!(node_1.waste, 0);
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 2, 800, 500, 800, 3500, 3210, 0, 0));
    assert_eq!(node_2.waste, 200 * 300);
}

#[test]
fn waste_2() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(500, 500), (300, 300), (100, 500), (100, 500)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 500, 500, 500, 3500, 3210, 0, 0));
    assert_eq!(node_1.item_area, 500 * 500);
    assert_eq!(node_1.current_area, 500 * 500);
    assert_eq!(node_1.waste, 0);
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 1, 500, 800, 300, 3500, 3210, 0, 0));
    assert_eq!(node_2.item_area, 500 * 500 + 300 * 300);
    assert_eq!(node_2.current_area, 500 * 500 + 300 * 300);
    assert_eq!(node_2.waste, 0);
    let node_3 = scheme.child_tmp(&node_2, &ins(2, -1, 1, 500, 900, 500, 3500, 3210, 0, 0));
    assert_eq!(node_3.waste, 300 * 200);
}

#[test]
fn waste_4() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [
        (1578, 758),
        (738, 1550),
        (581, 276),
        (781, 276),
        (1426, 648),
    ] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 758, 1578, 758, 3500, 3210, 0, 0));
    assert_eq!(node_1.waste, 0);
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 0, 2308, 738, 2308, 4258, 3210, 0, 0));
    assert_eq!(node_2.waste, 758 * (3210 - 1578));
}

#[test]
fn waste_5() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [
        (1578, 758),
        (738, 1550),
        (581, 276),
        (781, 1396),
        (1426, 648),
    ] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 758, 1578, 758, 3500, 3210, 0, 0));
    assert_eq!(node_1.waste, 0);
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 1, 758, 3128, 738, 3500, 3210, 0, 0));
    assert_eq!(node_2.waste, 0);
    let node_3 = scheme.child_tmp(&node_2, &ins(2, -1, 0, 1339, 276, 1339, 4258, 3210, 0, 0));
    assert_eq!(node_3.waste, 20 * 1550 + (3210 - 3128) * 758);
    let node_4 = scheme.child_tmp(&node_3, &ins(3, -1, 1, 1539, 1672, 1539, 4258, 3210, 0, 0));
    assert_eq!(
        node_4.waste,
        20 * 1550 + (3210 - 3128) * 758 + (781 - 581) * 276
    );
    let node_5 = scheme.child_tmp(&node_4, &ins(4, -1, 1, 1539, 3098, 1406, 4258, 3210, 0, 0));
    assert_eq!(node_5.waste, 425486);
}

#[test]
fn waste_3() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    for (width, height) in [(200, 500), (200, 400), (200, 500), (600, 100), (600, 100)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 200, 500, 200, 3500, 3210, 0, 0));
    assert_eq!(node_1.waste, 0);
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 2, 400, 500, 400, 3500, 3210, 0, 0));
    assert_eq!(node_2.waste, 20000);
    let node_3 = scheme.child_tmp(&node_2, &ins(2, -1, 2, 600, 500, 600, 3500, 3210, 0, 0));
    assert_eq!(node_3.waste, 20000);
    let node_4 = scheme.child_tmp(&node_3, &ins(3, -1, 1, 600, 600, 600, 3500, 3210, 0, 0));
    assert_eq!(node_4.waste, 20000);
}

#[test]
fn waste_6() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    builder.add_item_type(1500, 2000, false).unwrap();
    builder.add_item_type(1710, 1995, false).unwrap();
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 2000, 1500, 2000, 3500, 3210, 0, 0));
    let node_2 = scheme.child_tmp(&node_1, &ins(1, -1, 1, 2020, 3210, 1995, 3500, 3210, 1, 0));
    assert_eq!(node_2.waste, 20 * 1500 + 25 * 1710);
}

#[test]
fn cut_thickness_1() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    for (width, height) in [(500, 500), (1000, 1000)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 500, 500, 500, 6000, 3210, 1, 1));
    let actual = scheme.insertions(&scheme.children(&node_1));
    assert_eq!(
        actual,
        vec![
            ins(1, -1, 2, 1520, 1000, 1520, 6000, 3210, 1, 1),
            ins(1, -1, 1, 1000, 1520, 1000, 6000, 3210, 1, 1),
        ]
    );
}

#[test]
fn cut_thickness_2() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    for (width, height) in [(3000, 500), (2970, 3210)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 500, 3000, 6000, 3210, 1, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![ins(1, -1, 0, 5990, 3210, 5990, 6000, 3210, 1, 1)]
    );
}

#[test]
fn cut_thickness_3() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_minimum_waste_length(10);
    for (width, height) in [(3000, 500), (2970, 3210)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 500, 3000, 6000, 3210, 0, 0));
    assert!(scheme.insertions(&scheme.children(&node_1)).is_empty());
}

#[test]
fn cut_thickness_4() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    for (width, height) in [(3000, 1000), (6000, 2180)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 1000, 3000, 6000, 3210, 1, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![ins(1, -1, 1, 6000, 3200, 6000, 6000, 3210, 1, 1)]
    );
}

#[test]
fn cut_thickness_5() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_minimum_waste_length(10);
    for (width, height) in [(3000, 1000), (6000, 2180)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 1000, 3000, 6000, 3210, 0, 0));
    assert!(scheme.insertions(&scheme.children(&node_1)).is_empty());
}

#[test]
fn cut_thickness_6() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_cut_through_defects(false);
    for (width, height) in [(3000, 1000), (3500, 2190)] {
        let item_type_id = builder.add_item_type(width, height, false).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 4000, 1000, 20, 20).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 1000, 3000, 6000, 3210, 1, 1));
    for c in scheme.children(&node_1) {
        eprintln!(
            "child i1 {} i2 {} df {} x1prev {} y2prev {} x1 {} y2 {} x1max {}",
            c.item_type_id_1,
            c.item_type_id_2,
            c.df,
            c.x1_prev,
            c.y2_prev,
            c.x1_curr,
            c.y2_curr,
            c.x1_max
        );
    }
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![ins(1, -1, 1, 3500, 3210, 3500, 3980, 3210, 1, 1)]
    );
}

#[test]
fn cut_thickness_7() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_cut_through_defects(false);
    for (width, height) in [(3000, 1500), (1000, 2000)] {
        let item_type_id = builder.add_item_type(width, height, true).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 3000, 2500, 20, 20).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3020, 1500, 3000, 6000, 2480, 1, 1));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![ins(1, -1, 2, 4020, 2000, 4020, 6000, 2480, 1, 1)]
    );
}

#[test]
fn cut_thickness_8() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_cut_through_defects(false);
    let item_type_id = builder.add_item_type(3000, 1000, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder.add_defect(bin_type_id, 3005, 500, 10, 10).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![ins(0, -1, 1, 3015, 1530, 3000, 6000, 3210, 1, 1)]
    );
}

#[test]
fn cut_thickness_9() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_cut_thickness(20);
    builder.set_minimum_waste_length(30);
    for (width, height) in [(3000, 1000), (3010, 2190)] {
        let item_type_id = builder.add_item_type(width, height, true).unwrap();
        builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    }
    builder.add_bin_type(6000, 3210).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    let node_1 = scheme.child_tmp(&root, &ins(0, -1, -1, 3000, 1000, 3000, 6000, 3210, 0, 0));
    assert_eq!(
        scheme.insertions(&scheme.children(&node_1)),
        vec![ins(1, -1, 1, 3060, 3210, 3010, 6000, 3210, 1, 0)]
    );
}

fn trim_instance(bottom_trim_type: guillotine::types::TrimType) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder
        .add_trims(
            bin_type_id,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
            20,
            bottom_trim_type,
            0,
            guillotine::types::TrimType::Soft,
        )
        .unwrap();
    builder.add_defect(bin_type_id, 495, 25, 5, 5).unwrap();
    let item_type_id = builder.add_item_type(1000, 500, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.build().unwrap()
}

#[test]
fn bottom_trim_soft() {
    let instance = trim_instance(guillotine::types::TrimType::Soft);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 1000, 530, 1000, 3500, 3210, 0, 1),
            ins(0, -1, 2, 1500, 520, 1500, 3500, 3210, 0, 0),
        ]
    );
}

#[test]
fn bottom_trim_hard() {
    let instance = trim_instance(guillotine::types::TrimType::Hard);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 1000, 540, 1000, 3500, 3210, 0, 1),
            ins(0, -1, 2, 1500, 520, 1500, 3500, 3210, 0, 0),
        ]
    );
}

fn left_trim_instance(left_trim_type: guillotine::types::TrimType) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder
        .add_trims(
            bin_type_id,
            20,
            left_trim_type,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
        )
        .unwrap();
    builder.add_defect(bin_type_id, 25, 495, 5, 5).unwrap();
    let item_type_id = builder.add_item_type(500, 1000, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.build().unwrap()
}

#[test]
fn left_trim_soft() {
    let instance = left_trim_instance(guillotine::types::TrimType::Soft);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 520, 1500, 520, 3520, 3210, 0, 1),
            ins(0, -1, 2, 530, 1000, 530, 3520, 3210, 0, 0),
        ]
    );
}

#[test]
fn left_trim_hard() {
    let instance = left_trim_instance(guillotine::types::TrimType::Hard);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(-1, 0, -1, 520, 1500, 520, 3520, 3210, 0, 1),
            ins(0, -1, 2, 540, 1000, 540, 3520, 3210, 0, 0),
        ]
    );
}

#[test]
fn top_trim_soft() {
    let instance = top_trim_instance(guillotine::types::TrimType::Soft);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![ins(0, -1, -1, 1000, 3180, 1000, 3500, 3210, 0, 0)]
    );
}

#[test]
fn top_trim_hard() {
    let instance = top_trim_instance(guillotine::types::TrimType::Hard);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert!(scheme.insertions(&scheme.children(&root)).is_empty());
}

fn top_trim_instance(top_trim_type: guillotine::types::TrimType) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let bin_type_id = builder.add_bin_type(6000, 3210).unwrap();
    builder
        .add_trims(
            bin_type_id,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
            20,
            top_trim_type,
        )
        .unwrap();
    let item_type_id = builder.add_item_type(1000, 3180, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.build().unwrap()
}

fn right_trim_instance(right_trim_type: guillotine::types::TrimType) -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_roadef2018();
    let bin_type_id = builder.add_bin_type(3000, 3210).unwrap();
    builder
        .add_trims(
            bin_type_id,
            0,
            guillotine::types::TrimType::Soft,
            20,
            right_trim_type,
            0,
            guillotine::types::TrimType::Soft,
            0,
            guillotine::types::TrimType::Soft,
        )
        .unwrap();
    let item_type_id = builder.add_item_type(2970, 500, true).unwrap();
    builder.set_item_type_stack_id(item_type_id, 0).unwrap();
    builder.build().unwrap()
}

#[test]
fn right_trim_soft() {
    let instance = right_trim_instance(guillotine::types::TrimType::Soft);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![ins(0, -1, -1, 2970, 500, 2970, 3000, 3210, 0, 0)]
    );
}

#[test]
fn right_trim_hard() {
    let instance = right_trim_instance(guillotine::types::TrimType::Hard);
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert!(scheme.insertions(&scheme.children(&root)).is_empty());
}

#[test]
fn trim_and_defect() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_predefined("3EVR").unwrap();
    builder.set_cut_through_defects(true);
    builder.set_minimum_waste_length(10);
    builder.set_minimum_distance_1_cuts(10);
    builder.set_maximum_distance_1_cuts(3210);
    builder.set_cut_thickness(3);
    builder.set_cut_through_defects(false);
    let bin_type_id = builder.add_bin_type(3210, 2250).unwrap();
    builder
        .add_trims(
            bin_type_id,
            10,
            guillotine::types::TrimType::Soft,
            10,
            guillotine::types::TrimType::Hard,
            10,
            guillotine::types::TrimType::Soft,
            10,
            guillotine::types::TrimType::Soft,
        )
        .unwrap();
    builder.add_defect(bin_type_id, 12, 9, 300, 54).unwrap();
    builder.add_item_type(910, 846, false).unwrap();
    let instance = builder.build().unwrap();
    let scheme = scheme(&instance);
    let root = scheme.root();
    assert_eq!(
        scheme.insertions(&scheme.children(&root)),
        vec![
            ins(0, -1, 2, 1225, 859, 1225, 3200, 2250, 0, 2),
            ins(0, -1, 2, 1161, 923, 1161, 3200, 2250, 0, 2),
            ins(0, -1, 1, 923, 912, 923, 3200, 2250, 0, 2),
            ins(0, -1, 1, 859, 976, 859, 3200, 2250, 0, 2),
        ]
    );
}
