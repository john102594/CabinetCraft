//! Post-process tests mirroring `post_process_test.cpp`.

use guillotine::{
    build_guillotine_solution, build_guillotine_solutions, group_identical_bins,
    minimize_number_of_stages, sort_subplates, CutOrientation, Instance, InstanceBuilder,
    ItemPlacement, Objective, Solution, SolutionBuilder, SortSubplatesCriterion,
};

struct ItemDef {
    w: i64,
    h: i64,
    profit: f64,
    copies: i64,
    oriented: bool,
}

fn build_instance(
    bin_width: i64,
    bin_height: i64,
    items: &[ItemDef],
    orientation: CutOrientation,
) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(bin_width, bin_height).unwrap();
    for item in items {
        let item_type_id = builder
            .add_item_type(item.w, item.h, item.oriented)
            .unwrap();
        builder
            .set_item_type_profit(item_type_id, item.profit)
            .unwrap();
        builder
            .set_item_type_copies(item_type_id, item.copies)
            .unwrap();
    }
    builder.set_first_stage_orientation(orientation);
    builder.build().unwrap()
}

fn placement(item_type_id: i32, l: i64, r: i64, b: i64, t: i64) -> ItemPlacement {
    ItemPlacement {
        item_type_id,
        l,
        r,
        b,
        t,
    }
}

fn assert_same_certificate(actual: &Solution, expected: &Solution) {
    assert_eq!(actual.write_certificate(), expected.write_certificate());
}

#[test]
fn single_item_whole_plate() {
    let instance = build_instance(
        10,
        5,
        &[ItemDef {
            w: 10,
            h: 5,
            profit: -1.0,
            copies: 1,
            oriented: true,
        }],
        CutOrientation::Vertical,
    );
    let actual = build_guillotine_solution(&instance, 0, &[placement(0, 0, 10, 0, 5)]);

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.set_last_node_item(0).unwrap();
    let expected = builder.build().unwrap();

    assert_same_certificate(&actual, &expected);
}

#[test]
fn leading_waste_on_all_sides() {
    let instance = build_instance(
        10,
        5,
        &[ItemDef {
            w: 4,
            h: 2,
            profit: -1.0,
            copies: 1,
            oriented: true,
        }],
        CutOrientation::Vertical,
    );
    let actual = build_guillotine_solution(&instance, 0, &[placement(0, 3, 7, 2, 4)]);

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 3).unwrap();
    builder.add_node(1, 7).unwrap();
    builder.add_node(2, 2).unwrap();
    builder.add_node(2, 4).unwrap();
    builder.set_last_node_item(0).unwrap();
    let expected = builder.build().unwrap();

    assert_same_certificate(&actual, &expected);
}

#[test]
fn forced_orientation_mismatch() {
    let instance = build_instance(
        10,
        10,
        &[
            ItemDef {
                w: 5,
                h: 10,
                profit: -1.0,
                copies: 1,
                oriented: true,
            },
            ItemDef {
                w: 5,
                h: 5,
                profit: -1.0,
                copies: 1,
                oriented: true,
            },
            ItemDef {
                w: 5,
                h: 5,
                profit: -1.0,
                copies: 1,
                oriented: true,
            },
        ],
        CutOrientation::Horizontal,
    );
    let actual = build_guillotine_solution(
        &instance,
        0,
        &[
            placement(0, 0, 5, 0, 10),
            placement(1, 5, 10, 0, 5),
            placement(2, 5, 10, 5, 10),
        ],
    );

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Horizontal).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.add_node(2, 5).unwrap();
    builder.set_last_node_item(0).unwrap();
    builder.add_node(2, 10).unwrap();
    builder.add_node(3, 5).unwrap();
    builder.set_last_node_item(1).unwrap();
    builder.add_node(3, 10).unwrap();
    builder.set_last_node_item(2).unwrap();
    let expected = builder.build().unwrap();

    assert_same_certificate(&actual, &expected);
}

#[test]
fn any_orientation_returns_both() {
    let instance = build_instance(
        10,
        5,
        &[ItemDef {
            w: 4,
            h: 2,
            profit: -1.0,
            copies: 1,
            oriented: true,
        }],
        CutOrientation::Any,
    );
    let solutions = build_guillotine_solutions(&instance, 0, &[placement(0, 3, 7, 2, 4)]);
    assert!(!solutions.is_empty());
    for solution in &solutions {
        assert_eq!(solution.number_of_items(), 1);
        assert!(solution.feasible());
    }
}

#[test]
fn minimize_stages_of_a_single_item() {
    let instance = build_instance(
        10,
        10,
        &[ItemDef {
            w: 10,
            h: 10,
            profit: -1.0,
            copies: 1,
            oriented: true,
        }],
        CutOrientation::Vertical,
    );

    // Two cuts to place a single item.
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.add_node(2, 10).unwrap();
    builder.set_last_node_item(0).unwrap();
    let solution = builder.build().unwrap();

    let minimized = minimize_number_of_stages(&solution);
    assert_eq!(minimized.number_of_items(), 1);
    assert!(minimized.feasible());
}

#[test]
fn group_identical_bins_merges_copies() {
    let instance = build_instance(
        10,
        10,
        &[ItemDef {
            w: 10,
            h: 10,
            profit: -1.0,
            copies: 2,
            oriented: true,
        }],
        CutOrientation::Vertical,
    );

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.set_last_node_item(0).unwrap();
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.set_last_node_item(0).unwrap();
    let solution = builder.build().unwrap();
    assert_eq!(solution.number_of_different_bins(), 2);

    let grouped = group_identical_bins(&solution);
    assert_eq!(grouped.number_of_different_bins(), 1);
    assert_eq!(grouped.bin(0).copies, 2);
    assert_eq!(grouped.number_of_bins(), 2);
}

#[test]
fn sort_subplates_keeps_the_items() {
    let instance = build_instance(
        10,
        10,
        &[
            ItemDef {
                w: 5,
                h: 10,
                profit: -1.0,
                copies: 1,
                oriented: true,
            },
            ItemDef {
                w: 5,
                h: 5,
                profit: -1.0,
                copies: 2,
                oriented: true,
            },
        ],
        CutOrientation::Vertical,
    );

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1, CutOrientation::Vertical).unwrap();
    builder.add_node(1, 5).unwrap();
    builder.set_last_node_item(0).unwrap();
    builder.add_node(1, 10).unwrap();
    builder.add_node(2, 5).unwrap();
    builder.set_last_node_item(1).unwrap();
    builder.add_node(2, 10).unwrap();
    builder.set_last_node_item(1).unwrap();
    let solution = builder.build().unwrap();

    let sorted = sort_subplates(
        &solution,
        &[
            SortSubplatesCriterion::Density,
            SortSubplatesCriterion::Length2,
            SortSubplatesCriterion::Length1,
        ],
    )
    .unwrap();
    assert_eq!(sorted.number_of_items(), solution.number_of_items());
    assert_eq!(sorted.item_copies(0), solution.item_copies(0));
    assert_eq!(sorted.item_copies(1), solution.item_copies(1));
    assert!(sorted.feasible());
}
