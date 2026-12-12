//! Tests of the `rectangle` module: instance model, builder, CSV/JSON I/O and
//! solution.
//!
//! The ROADEF 2018 tests read `packingsolver/data/rectangle/roadef2018`, which
//! lives in the C++ upstream checkout next to this Rust crate (see
//! `rust/FIDELITY.md`); they skip themselves when it is not present so the
//! crate can be built standalone.

use std::path::{Path, PathBuf};

use guillotine::rectangle::{
    leftover_value, rect_intersection, staircase_leftover_value, Direction, InstanceBuilder,
    LeftoverMode, LeftoverValueType, Objective, Point, Rectangle, SemiTrailerTruckData,
    SolutionBuilder, Staircase2D, UnloadingConstraint,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn roadef2018_directory() -> PathBuf {
    repo_root().join("packingsolver/data/rectangle/roadef2018")
}

fn temporary_base(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "guillotine-rectangle-{}-{}",
        std::process::id(),
        name
    ))
}

fn suffixed_path(base: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{}", base.display(), suffix))
}

fn remove_if_exists(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[test]
fn enums_parse_like_upstream() {
    assert_eq!("x".parse::<Direction>().unwrap(), Direction::X);
    assert_eq!("Any".parse::<Direction>().unwrap(), Direction::Any);
    assert!("nope".parse::<Direction>().is_err());
    assert_eq!(
        "AreaCut".parse::<LeftoverMode>().unwrap(),
        LeftoverMode::AreaCut
    );
    assert_eq!(
        "staircase".parse::<LeftoverMode>().unwrap(),
        LeftoverMode::Staircase
    );
    assert_eq!(
        "ONLY_X_MOVEMENTS".parse::<UnloadingConstraint>().unwrap(),
        UnloadingConstraint::OnlyXMovements
    );
    assert_eq!(UnloadingConstraint::IncreasingY.to_string(), "IncreasingY");
}

#[test]
fn geometry_and_leftover_helpers() {
    let r1 = Rectangle::new(3, 4);
    assert_eq!(r1.area(), 12);
    assert_eq!(r1.max(), 4);
    assert_eq!(r1.min(), 3);
    assert!(rect_intersection(
        Point::new(0, 0),
        r1,
        Point::new(2, 2),
        Rectangle::new(2, 2)
    ));
    // Touching edges do not intersect with a positive area.
    assert!(!rect_intersection(
        Point::new(0, 0),
        r1,
        Point::new(3, 0),
        Rectangle::new(1, 1)
    ));

    // Empty 10x10 bin: the leftover is the whole bin, area^2.
    assert_eq!(
        leftover_value(
            LeftoverValueType::SquaredArea,
            LeftoverMode::Area,
            10,
            10,
            0,
            0
        ),
        10_000.0
    );
    // A 5x5 item in the corner of a 10x10 bin: leftover area 75.
    assert_eq!(
        leftover_value(
            LeftoverValueType::SquaredArea,
            LeftoverMode::Area,
            10,
            10,
            5,
            5
        ),
        5_625.0
    );
    // `AreaCut` cuts the L-shape into 5x10 + 5x5 rectangles: 50^2 + 25^2.
    assert_eq!(
        leftover_value(
            LeftoverValueType::SquaredArea,
            LeftoverMode::AreaCut,
            10,
            10,
            5,
            5
        ),
        3_125.0
    );
    // `Depth` on the same L-shape: integral of the shrunk area, 250 / 3.
    let depth = leftover_value(LeftoverValueType::Depth, LeftoverMode::Area, 10, 10, 5, 5);
    assert!((depth - 250.0 / 3.0).abs() < 1e-9, "depth: {depth}");
    // `Depth` of the `AreaCut` L-shape: (5x10) + (5x5) rectangles, each
    // h^2 (3w - h) / 12 with h <= w, i.e. 625/12 + 250/12.
    let cut_depth = leftover_value(
        LeftoverValueType::Depth,
        LeftoverMode::AreaCut,
        10,
        10,
        5,
        5,
    );
    assert!(
        (cut_depth - 875.0 / 12.0).abs() < 1e-9,
        "cut depth: {cut_depth}"
    );

    // Staircase union of [0,5]x[0,5] and [0,10]x[0,2] is 35: leftover 65.
    assert_eq!(
        staircase_leftover_value(LeftoverValueType::SquaredArea, 10, 10, &[[5, 5], [10, 2]]),
        65.0 * 65.0
    );
    let mut staircase = Staircase2D::new();
    staircase.add(5, 5);
    staircase.add(10, 2);
    assert_eq!(staircase.area(), 35);
    assert_eq!(staircase.extents(), &[[10, 2], [5, 5]]);
}

/// Union area of `[0, x] x [0, y]` rectangles, in `f64`, by sorting on `y`.
fn union_area_numeric(extents: &[[f64; 2]]) -> f64 {
    let mut sorted = extents.to_vec();
    sorted.sort_by(|a, b| b[1].total_cmp(&a[1]));
    let mut area = 0.0;
    let mut max_x: f64 = 0.0;
    for (pos, extent) in sorted.iter().enumerate() {
        max_x = max_x.max(extent[0]);
        let next_y = if pos + 1 < sorted.len() {
            sorted[pos + 1][1]
        } else {
            0.0
        };
        let height = extent[1] - next_y;
        if height > 0.0 {
            area += max_x * height;
        }
    }
    area
}

/// Numerical integration of the staircase leftover value of `Depth` type:
/// the integral over `t` of the area of the leftover shrunk by `t`.
fn staircase_depth_numeric(bin_x: f64, bin_y: f64, extents: &[[i64; 2]]) -> f64 {
    let steps = 20_000;
    let t_max = (bin_x / 2.0).min(bin_y / 2.0);
    let dt = t_max / steps as f64;
    let mut value = 0.0;
    for step in 0..steps {
        let t = (step as f64 + 0.5) * dt;
        let shrunk_x = (bin_x - 2.0 * t).max(0.0);
        let shrunk_y = (bin_y - 2.0 * t).max(0.0);
        let clipped: Vec<[f64; 2]> = extents
            .iter()
            .map(|extent| {
                [
                    (extent[0] as f64).max(0.0).min(shrunk_x),
                    (extent[1] as f64).max(0.0).min(shrunk_y),
                ]
            })
            .collect();
        value += (shrunk_x * shrunk_y - union_area_numeric(&clipped)).max(0.0) * dt;
    }
    value
}

#[test]
fn staircase_depth_matches_numerical_integration() {
    let extents = [[3_i64, 4_i64], [7, 2], [5, 9], [9, 1]];
    let exact = staircase_leftover_value(LeftoverValueType::Depth, 10, 10, &extents);
    let numeric = staircase_depth_numeric(10.0, 10.0, &extents);
    assert!(
        (exact - numeric).abs() < 1e-2,
        "staircase depth: exact {exact}, numeric {numeric}"
    );
    // A staircase equal to the whole bin has no leftover.
    assert_eq!(
        staircase_leftover_value(LeftoverValueType::SquaredArea, 10, 10, &[[10, 10]]),
        0.0
    );
    assert_eq!(
        staircase_leftover_value(LeftoverValueType::Depth, 10, 10, &[[10, 10]]),
        0.0
    );
}

#[test]
fn build_programmatic_instance() {
    let mut builder = InstanceBuilder::new();
    assert_eq!(builder.add_bin_type(100, 80).unwrap(), 0);
    assert_eq!(builder.add_bin_type(60, 60).unwrap(), 1);
    builder.set_bin_type_copies(0, 3).unwrap();
    builder.set_bin_type_copies(1, 2).unwrap();
    builder.set_bin_type_cost(0, 50.0).unwrap();

    assert_eq!(builder.add_item_type(30, 20, false).unwrap(), 0);
    assert_eq!(builder.add_item_type(25, 25, true).unwrap(), 1);
    assert_eq!(builder.add_item_type(10, 40, false).unwrap(), 2);
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_item_type_copies(1, 2).unwrap();
    builder.set_item_type_copies(2, 1).unwrap();
    builder.set_item_type_profit(0, 7.0).unwrap();
    builder.set_item_type_weight(2, 3.5).unwrap();
    builder.set_item_type_group(2, 1).unwrap();
    builder.set_item_type_copies_min(1, -1).unwrap();

    let instance = builder.build().unwrap();
    assert_eq!(instance.objective(), Objective::BinPacking);
    assert_eq!(instance.number_of_bin_types(), 2);
    assert_eq!(instance.number_of_bins(), 5);
    assert_eq!(instance.bin_area(), 3 * 8_000 + 2 * 3_600);
    assert_eq!(instance.number_of_item_types(), 3);
    assert_eq!(instance.number_of_items(), 7);
    assert_eq!(instance.item_area(), 4 * 600 + 2 * 625 + 400);
    assert_eq!(instance.item_profit(), 4.0 * 7.0 + 2.0 * 625.0 + 400.0);
    assert_eq!(instance.item_weight(), 3.5);
    assert_eq!(instance.mean_area(), 4_050 / 7);
    assert_eq!(instance.largest_item_profit(), 625.0);
    assert_eq!(instance.largest_item_copies(), 4);
    assert_eq!(instance.largest_bin_cost(), 3_600.0);
    assert_eq!(instance.smallest_item_width(), 10);
    assert_eq!(instance.smallest_item_height(), 10);
    assert_eq!(instance.largest_efficiency_item_type_id(), 1);
    assert!(!instance.unbounded_knapsack());
    assert!(!instance.all_item_types_oriented());
    assert_eq!(instance.number_of_groups(), 2);
    assert_eq!(instance.group_size(0), 6);
    assert_eq!(instance.group_size(1), 1);
    assert_eq!(instance.group(1).item_types, vec![2]);
    assert_eq!(instance.number_of_defects(), 0);

    // Every item is packed with the default (non-knapsack) objectives.
    assert_eq!(instance.item_type(0).copies_min, 4);
    assert_eq!(instance.item_type(1).copies_min, 2);
    assert_eq!(instance.item_type(2).copies_min, 1);

    assert_eq!(instance.previous_bin_area(0), 0);
    assert_eq!(instance.previous_bin_area(1), 8_000);
    assert_eq!(instance.previous_bin_area(2), 16_000);
    assert_eq!(instance.previous_bin_area(3), 24_000);
    assert_eq!(instance.previous_bin_area(4), 27_600);
    assert_eq!(instance.bin_type_id(0), 0);
    assert_eq!(instance.bin_type_id(4), 1);

    // No eligibility: every item type is eligible for every bin type.
    assert_eq!(instance.bin_type(0).item_type_ids, vec![0, 1, 2]);
    assert_eq!(instance.number_of_bins(), 5);
    assert_eq!(instance.bin_type(0).cost, 50.0);
    assert_eq!(instance.bin_type(1).cost, 3_600.0);

    assert!(instance.item_type_fits_bin_type(0, 0));
    assert!(instance.item_type_fits_bin_type(0, 1));
    assert!(instance.fits_some_bin(2));
    assert!((instance.weight_tolerance() - 1e-9).abs() < 1e-15);
    assert!((instance.leftover_value_factor() - 8_000.0 / 64_000_000.0).abs() < 1e-15);

    let formatted = instance.format(1);
    assert!(formatted.contains("Objective:             BinPacking"));
    assert!(formatted.contains("Number of items:       7"));
    assert!(instance.format(2).contains("Bin type"));
}

#[test]
fn builder_rejects_invalid_values() {
    let mut builder = InstanceBuilder::new();
    assert!(builder.add_bin_type(0, 10).is_err());
    assert!(builder.add_item_type(-1, 10, false).is_err());
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(5, 5, false).unwrap();
    assert!(builder.set_bin_type_cost(bin_type_id, -2.0).is_err());
    assert!(builder.set_bin_type_copies(bin_type_id, 0).is_err());
    assert!(builder.set_bin_type_copies_min(bin_type_id, -1).is_err());
    assert!(builder.set_item_type_copies(item_type_id, 0).is_err());
    assert!(builder.set_item_type_copies_min(item_type_id, -2).is_err());
    assert!(builder.set_item_item_minimum_spacing(-1).is_err());
    assert!(builder.set_group_weight_constraints(-1, true).is_err());
    assert!(builder.add_defect(9, 0, 0, 1, 1).is_err());
    assert!(builder.add_bin_type_resource(9, 1.0, false, 0.0).is_err());
    assert!(builder
        .set_bin_type_resource_tolerance(bin_type_id, 0, 1.0)
        .is_err());

    // Copies min greater than copies is rejected in `build`.
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(1, 1, false).unwrap();
    builder.set_item_type_copies_min(item_type_id, 2).unwrap();
    assert!(builder.build().is_err());

    // Unlimited copies are only allowed with the Knapsack objective.
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(1, 1, false).unwrap();
    builder.set_item_type_copies(item_type_id, -1).unwrap();
    assert!(builder.build().is_err());
}

#[test]
fn builder_rejects_invalid_objectives_and_bins() {
    // Not available for the rectangle problem.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPackingCuttingCost);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    assert!(builder.build().is_err());

    // OpenDimensionX requires exactly one bin.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionX);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    assert!(builder.build().is_err());

    // A bin type with fixed items must be mandatory.
    let mut builder = InstanceBuilder::new();
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let item_type_id = builder.add_item_type(1, 1, false).unwrap();
    builder
        .add_fixed_item(bin_type_id, item_type_id, Point::new(0, 0), false)
        .unwrap();
    assert!(builder.build().is_err());

    // A resource may have at most one consumption entry per item type.
    let mut builder = InstanceBuilder::new();
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    let resource_id = builder
        .add_bin_type_resource(bin_type_id, 10.0, false, 0.0)
        .unwrap();
    let item_type_id = builder.add_item_type(1, 1, false).unwrap();
    builder
        .add_resource_consumption(bin_type_id, resource_id, item_type_id, vec![1.0])
        .unwrap();
    builder
        .add_resource_consumption(bin_type_id, resource_id, item_type_id, vec![2.0])
        .unwrap();
    assert!(builder.build().is_err());
}

#[test]
fn fixed_items_and_copies_fixed() {
    let mut builder = InstanceBuilder::new();
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(bin_type_id, 2).unwrap();
    builder.set_bin_type_copies_min(bin_type_id, 2).unwrap();
    let item_type_id = builder.add_item_type(2, 2, false).unwrap();
    builder
        .add_fixed_item(bin_type_id, item_type_id, Point::new(0, 0), false)
        .unwrap();
    let instance = builder.build().unwrap();
    assert_eq!(instance.item_type(item_type_id).copies_fixed, 2);
    assert_eq!(instance.number_of_bins(), 2);
}

#[test]
fn knapsack_unlimited_copies_are_bounded_by_bin_area() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    let item_type_id = builder.add_item_type(3, 3, false).unwrap();
    builder.set_item_type_copies(item_type_id, -1).unwrap();
    let instance = builder.build().unwrap();
    // (200 - 1) / 9 + 1 = 23 copies.
    assert_eq!(instance.item_type(item_type_id).copies, 23);
    assert_eq!(instance.item_type(item_type_id).copies_min, 0);
    assert_eq!(instance.number_of_items(), 23);
}

#[test]
fn read_roadef2018_a10_csv() {
    let directory = roadef2018_directory();
    if !directory.join("A10_bins.csv").exists() {
        eprintln!(
            "skipping: {} not found (the C++ upstream checkout is required)",
            directory.display()
        );
        return;
    }

    let mut builder = InstanceBuilder::new();
    builder
        .read_bin_types(directory.join("A10_bins.csv"))
        .unwrap();
    builder
        .read_item_types(directory.join("A10_items.csv"))
        .unwrap();
    builder
        .read_defects(directory.join("A10_defects.csv"))
        .unwrap();
    builder.read_parameters("").unwrap();
    let instance = builder.build().unwrap();

    assert_eq!(instance.objective(), Objective::BinPacking);
    assert_eq!(instance.unloading_constraint(), UnloadingConstraint::None);
    assert_eq!(instance.number_of_bin_types(), 100);
    assert_eq!(instance.number_of_bins(), 100);
    assert_eq!(instance.number_of_item_types(), 86);
    assert_eq!(instance.number_of_items(), 86);
    assert_eq!(instance.number_of_defects(), 211);
    assert_eq!(instance.item_area(), 71_100_239);
    assert_eq!(instance.bin_area(), 1_926_000_000);
    assert_eq!(instance.bin_type(0).rect, Rectangle::new(6_000, 3_210));
    assert_eq!(instance.item_type(0).rect, Rectangle::new(752, 1_730));
    // The RGB/ROADEF items file has no PROFIT column: profit defaults to area.
    assert_eq!(instance.item_type(0).profit, 752.0 * 1_730.0);
    assert_eq!(instance.item_type(0).copies, 1);
    assert_eq!(instance.item_type(0).copies_min, 1);
    assert_eq!(instance.item_type(0).group_id, 0);
    assert!(instance
        .item_type(0)
        .resources
        .iter()
        .all(|consumptions| consumptions.is_empty()));
    assert_eq!(instance.bin_type(0).cost, 6_000.0 * 3_210.0);
    assert!((instance.weight_tolerance() - 1e-9).abs() < 1e-15);
    assert_eq!(instance.number_of_groups(), 1);
    assert_eq!(instance.group_size(0), 86);
    assert_eq!(instance.bin_type(0).item_type_ids.len(), 86);

    // Every item of the instance fits in a bin.
    for item_type_id in 0..instance.number_of_item_types() {
        assert!(
            instance.fits_some_bin(item_type_id),
            "item type {} does not fit any bin type",
            item_type_id
        );
    }

    // The instance can be written back as CSV and rebuilt unchanged.
    let base = temporary_base("a10");
    instance.write_json(suffixed_path(&base, ".json")).unwrap();
    let mut builder = InstanceBuilder::new();
    builder
        .read_json_file(suffixed_path(&base, ".json"))
        .unwrap();
    let rebuilt = builder.build().unwrap();
    assert_eq!(rebuilt.format(1), instance.format(1));
    remove_if_exists(&suffixed_path(&base, ".json"));
}

#[test]
fn read_roadef2018_a11_csv() {
    let directory = roadef2018_directory();
    if !directory.join("A11_bins.csv").exists() {
        eprintln!(
            "skipping: {} not found (the C++ upstream checkout is required)",
            directory.display()
        );
        return;
    }

    let mut builder = InstanceBuilder::new();
    builder
        .read_bin_types(directory.join("A11_bins.csv"))
        .unwrap();
    builder
        .read_item_types(directory.join("A11_items.csv"))
        .unwrap();
    builder
        .read_defects(directory.join("A11_defects.csv"))
        .unwrap();
    let instance = builder.build().unwrap();

    assert_eq!(instance.number_of_bin_types(), 100);
    assert_eq!(instance.number_of_item_types(), 86);
    assert_eq!(instance.number_of_items(), 86);
    assert_eq!(instance.item_area(), 64_444_211);
    assert_eq!(instance.number_of_defects(), 458);
}

#[test]
fn csv_round_trip() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_unloading_constraint(UnloadingConstraint::OnlyYMovements);
    builder.set_item_item_minimum_spacing(2).unwrap();
    builder.set_leftover_mode(LeftoverMode::AreaCut);
    builder.set_leftover_value_type(LeftoverValueType::Depth);
    builder.set_leftover_all_bins(false);
    builder.set_knapsack_goal(10.0);
    builder.add_bin_type(10, 8).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.set_bin_type_maximum_weight(0, 12.5).unwrap();
    builder.add_defect(0, 1, 1, 2, 2).unwrap();
    builder.add_item_type(3, 2, false).unwrap();
    builder.add_item_type(2, 2, true).unwrap();
    builder.set_item_type_weight(0, 1.5).unwrap();
    builder.set_item_type_group(1, 2).unwrap();
    builder.set_item_type_profit(0, 4.0).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    let instance = builder.build().unwrap();

    let base = temporary_base("csv");
    instance.write_csv(&base).unwrap();

    let mut rebuilt_builder = InstanceBuilder::new();
    rebuilt_builder
        .read_item_types(suffixed_path(&base, "_items.csv"))
        .unwrap();
    rebuilt_builder
        .read_bin_types(suffixed_path(&base, "_bins.csv"))
        .unwrap();
    rebuilt_builder
        .read_defects(suffixed_path(&base, "_defects.csv"))
        .unwrap();
    rebuilt_builder
        .read_parameters(suffixed_path(&base, "_parameters.csv"))
        .unwrap();
    let rebuilt = rebuilt_builder.build().unwrap();

    assert_eq!(rebuilt.format(2), instance.format(2));
    assert_eq!(rebuilt.to_json(), instance.to_json());
    assert_eq!(rebuilt.objective(), Objective::BinPackingWithLeftovers);
    assert_eq!(
        rebuilt.unloading_constraint(),
        UnloadingConstraint::OnlyYMovements
    );
    assert_eq!(rebuilt.parameters().leftover_mode, LeftoverMode::AreaCut);
    assert_eq!(
        rebuilt.parameters().leftover_value_type,
        LeftoverValueType::Depth
    );
    assert!(!rebuilt.parameters().leftover_all_bins);
    assert_eq!(rebuilt.item_item_minimum_spacing(), 2);
    assert_eq!(rebuilt.knapsack_goal(), 10.0);

    for suffix in ["_items.csv", "_bins.csv", "_defects.csv", "_parameters.csv"] {
        remove_if_exists(&suffixed_path(&base, suffix));
    }
}

#[test]
fn json_round_trip_with_resources_and_eligibility() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPackingWithLeftovers);
    builder.set_item_item_minimum_spacing(1).unwrap();
    builder.set_leftover_mode(LeftoverMode::Staircase);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.set_bin_type_maximum_weight(0, 12.0).unwrap();
    builder.add_bin_type_eligibility(0, 7).unwrap();
    builder.add_defect(0, 1, 1, 2, 3).unwrap();
    let resource_id = builder.add_bin_type_resource(0, 10.0, true, 3.5).unwrap();
    let item0 = builder.add_item_type(3, 3, false).unwrap();
    let item1 = builder.add_item_type(2, 2, true).unwrap();
    builder
        .add_resource_consumption(0, resource_id, item0, vec![1.0, 2.0])
        .unwrap();
    builder
        .add_resource_consumption(0, resource_id, item1, vec![4.0])
        .unwrap();
    builder.set_item_type_eligibility(item0, 7).unwrap();
    builder.set_item_type_eligibility(item1, 9).unwrap();
    builder.set_item_type_weight(item1, 2.5).unwrap();
    builder.set_item_type_group(item1, 1).unwrap();
    builder.set_item_type_copies(item0, 2).unwrap();
    let instance = builder.build().unwrap();
    assert_eq!(instance.item_type(item0).eligibility_id, 7);
    assert_eq!(instance.bin_type(0).eligibility_ids, vec![7]);
    // Only the eligible item type is listed as eligible for the bin type.
    assert_eq!(instance.bin_type(0).item_type_ids, vec![item0]);
    assert!(!instance.item_type_fits_bin_type(item1, 0));
    assert!(instance.item_type_fits_bin_type(item0, 0));
    assert!(instance.resources_matter());
    assert!((instance.bin_type(0).resource(resource_id).tolerance - 1e-8).abs() < 1e-15);

    let base = temporary_base("json");
    let path = suffixed_path(&base, ".json");
    instance.write_json(&path).unwrap();
    let mut rebuilt_builder = InstanceBuilder::new();
    rebuilt_builder.read_json_file(&path).unwrap();
    let rebuilt = rebuilt_builder.build().unwrap();
    assert_eq!(rebuilt.format(2), instance.format(2));
    assert_eq!(rebuilt.to_json(), instance.to_json());
    remove_if_exists(&path);
}

#[test]
fn json_reader_rejects_incomplete_instances() {
    let mut builder = InstanceBuilder::new();
    assert!(builder.read_json("{}").is_err());
    assert!(builder.read_json(r#"{"objective": "BinPacking"}"#).is_err());
    assert!(builder
        .read_json(r#"{"objective": "Nope", "bin_types": [], "item_types": []}"#)
        .is_err());
    // A valid, empty instance is accepted.
    let mut builder = InstanceBuilder::new();
    builder
        .read_json(r#"{"objective": "BinPacking", "bin_types": [], "item_types": []}"#)
        .unwrap();
    let instance = builder.build().unwrap();
    assert_eq!(instance.number_of_bin_types(), 0);
    assert_eq!(instance.number_of_item_types(), 0);
}

#[test]
fn read_parameters_csv() {
    let path = temporary_base("parameters.csv");
    std::fs::write(
        &path,
        "NAME,VALUE\n\
         objective,Knapsack\n\
         unloading_constraint,OnlyXMovements\n\
         item_item_minimum_spacing,3\n\
         leftover_mode,AreaCut\n\
         leftover_value_type,Depth\n\
         leftover_all_bins,0\n\
         knapsack_goal,12.5\n\
         knapsack_cutoff,-2.5\n",
    )
    .unwrap();

    let mut builder = InstanceBuilder::new();
    builder.read_parameters(&path).unwrap();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    let parameters = builder.parameters().clone();
    assert_eq!(
        parameters.unloading_constraint,
        UnloadingConstraint::OnlyXMovements
    );
    assert_eq!(parameters.item_item_minimum_spacing, 3);
    assert_eq!(parameters.leftover_mode, LeftoverMode::AreaCut);
    assert_eq!(parameters.leftover_value_type, LeftoverValueType::Depth);
    assert!(!parameters.leftover_all_bins);
    let instance = builder.build().unwrap();
    assert_eq!(instance.objective(), Objective::Knapsack);
    assert_eq!(instance.knapsack_goal(), 12.5);
    assert_eq!(instance.knapsack_cutoff(), -2.5);
    remove_if_exists(&path);
}

#[test]
fn crop_bin_type_cuts_defects() {
    let mut builder = InstanceBuilder::new();
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    builder.add_defect(bin_type_id, 3, 3, 5, 5).unwrap();
    builder.add_defect(bin_type_id, 8, 0, 5, 5).unwrap();
    builder.add_defect(bin_type_id, 0, 9, 2, 2).unwrap();
    builder.crop_bin_type(bin_type_id, 9, 9).unwrap();
    let instance = builder.build().unwrap();
    let bin_type = instance.bin_type(bin_type_id);
    assert_eq!(bin_type.rect, Rectangle::new(9, 9));
    assert_eq!(instance.number_of_defects(), 2);
    assert_eq!(bin_type.defects[0].rect, Rectangle::new(5, 5));
    assert_eq!(bin_type.defects[1].rect, Rectangle::new(1, 5));
    assert_eq!(bin_type.defects[1].pos, Point::new(8, 0));
}

#[test]
fn weight_and_resources_matter() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_maximum_weight(0, 10.0).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    builder.set_item_type_weight(0, 2.0).unwrap();
    let instance = builder.build().unwrap();
    assert!(instance.weight_matters());
    assert!(!instance.resources_matter());

    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    let instance = builder.build().unwrap();
    assert!(!instance.weight_matters());

    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_maximum_weight(0, 10.0).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    builder.set_item_type_weight(0, 2.0).unwrap();
    let instance = builder.build().unwrap();
    assert!(!instance.weight_matters());

    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type_resource(0, 3.0, false, 0.0).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    let instance = builder.build().unwrap();
    assert!(instance.resources_matter());
}

#[test]
fn semi_trailer_truck_axle_weights() {
    let data = SemiTrailerTruckData {
        is: true,
        tractor_weight: 100.0,
        front_axle_middle_axle_distance: 2,
        front_axle_tractor_gravity_center_distance: 1,
        front_axle_harness_distance: 3,
        empty_trailer_weight: 50.0,
        harness_rear_axle_distance: 4,
        trailer_gravity_center_rear_axle_distance: 1,
        trailer_start_harness_distance: 5,
        ..SemiTrailerTruckData::default()
    };
    let (middle, rear) = data.compute_axle_weights(10.0, 5.0);
    assert!((middle - 81.875).abs() < 1e-9, "middle: {middle}");
    assert!((rear - 33.75).abs() < 1e-9, "rear: {rear}");
    data.check().unwrap();
    // A non-truck bin type ignores the data.
    let other = SemiTrailerTruckData {
        is: false,
        harness_rear_axle_distance: 0,
        ..Default::default()
    };
    assert_eq!(other.compute_axle_weights(10.0, 5.0), (0.0, 0.0));
    other.check().unwrap();

    // Inconsistent truck data is rejected by `build`.
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder
        .set_bin_type_semi_trailer_truck_parameters(
            0,
            SemiTrailerTruckData {
                is: true,
                ..SemiTrailerTruckData::default()
            },
        )
        .unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    assert!(builder.build().is_err());
}

fn simple_instance() -> guillotine::rectangle::Instance {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, false).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.build().unwrap()
}

#[test]
fn solution_metrics_and_feasibility() {
    let instance = simple_instance();
    let mut builder = SolutionBuilder::new(&instance);
    let bin_pos = builder.add_bin(0, 1).unwrap();
    assert_eq!(bin_pos, 0);
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let solution = builder.build();

    assert!(solution.feasible());
    assert!(solution.geometry_feasible());
    assert!(solution.check().is_ok());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_different_bins(), 1);
    assert_eq!(solution.bin_copies(0), 1);
    assert_eq!(solution.number_of_items(), 2);
    assert_eq!(solution.item_copies(0), 2);
    assert_eq!(solution.item_area(), 50);
    assert_eq!(solution.bin_area(), 100);
    assert_eq!(solution.bin_weight(), f64::INFINITY);
    assert_eq!(solution.cost(), 100.0);
    assert_eq!(solution.area(), 50);
    assert_eq!(solution.waste(), 0);
    assert_eq!(solution.waste_percentage(), 0.0);
    assert_eq!(solution.full_waste(), 50);
    assert!((solution.full_waste_percentage() - 0.5).abs() < 1e-12);
    assert!((solution.area_load() - 0.5).abs() < 1e-12);
    assert_eq!(solution.weight_load(), 0.0);
    assert_eq!(solution.x_max(), 10);
    assert_eq!(solution.y_max(), 5);
    assert_eq!(solution.leftover_value(), 2_500.0);
    assert_eq!(solution.staircase_leftover_value(), 50);
    assert_eq!(solution.total_leftover_value(), 2_500.0);
    assert_eq!(solution.total_staircase_leftover_value(), 50);
    assert!((solution.least_load() - 0.5).abs() < 1e-12);
    assert!((solution.adjusted_number_of_bins() - 0.5).abs() < 1e-12);
    assert_eq!(solution.number_of_infeasible_item_copies_min(), 0);
    assert!(solution
        .format(1)
        .contains("Number of items:                 2/2"));
    assert!(solution.format(2).contains("Bin"));

    let certificate = solution.write_certificate();
    assert!(certificate.starts_with("TYPE,ID,COPIES,BIN,X,Y,LX,LY,GROUP_ID"));
    assert!(certificate.contains("BIN,0,1,0,0,0,10,10,"));
    assert!(certificate.contains("ITEM,0,1,0,0,0,5,5,0"));
}

#[test]
fn solution_certificate_round_trip() {
    let instance = simple_instance();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let solution = builder.build();
    let certificate = solution.write_certificate();

    let mut rebuilt_builder = SolutionBuilder::new(&instance);
    rebuilt_builder.read(&certificate).unwrap();
    let rebuilt = rebuilt_builder.build();
    assert_eq!(rebuilt.write_certificate(), certificate);
    assert_eq!(rebuilt.format(2), solution.format(2));
    assert_eq!(rebuilt.to_json(), solution.to_json());
}

#[test]
fn solution_check_rejects_geometry_errors() {
    // Overlap.
    let instance = simple_instance();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_err());
    assert!(!solution.geometry_feasible());

    // Out of bounds.
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(7, 7), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_err());

    // Intersecting a defect.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_defect(0, 0, 0, 5, 5).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_err());

    // Rotation of an oriented item is rejected by the builder.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(5, 7, true).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    assert!(builder.add_item(0, 0, Point::new(0, 0), true).is_err());

    // Minimum spacing between items.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(12, 10).unwrap();
    instance_builder.set_item_item_minimum_spacing(1).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_err());
    // Moving the second item 1 unit further right leaves enough spacing.
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(6, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_ok());

    // Too many copies of an item type.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(1, 1, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(2, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(4, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.check().is_err());
}

#[test]
fn solution_resources_and_penalties() {
    // Hard resource: packing two items exceeds the capacity.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    let resource_id = instance_builder
        .add_bin_type_resource(0, 10.0, false, 0.0)
        .unwrap();
    instance_builder.add_item_type(1, 1, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    instance_builder
        .add_resource_consumption(0, resource_id, 0, vec![6.0])
        .unwrap();
    let instance = instance_builder.build().unwrap();

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(2, 0), false).unwrap();
    let solution = builder.build();
    assert!(!solution.resource_feasible());
    assert!(!solution.feasible());
    assert!(solution.check().is_err());

    // Penalized resource: the penalty is charged once per bin.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    let resource_id = instance_builder
        .add_bin_type_resource(0, 10.0, true, 4.0)
        .unwrap();
    instance_builder.add_item_type(1, 1, false).unwrap();
    instance_builder.set_item_type_profit(0, 10.0).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    instance_builder
        .add_resource_consumption(0, resource_id, 0, vec![6.0])
        .unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(2, 0), false).unwrap();
    let solution = builder.build();
    assert!(solution.resource_feasible());
    assert!(solution.feasible());
    assert_eq!(solution.profit(), 20.0 - 4.0);
    assert!(solution.check().is_ok());

    // Per-copy consumption schedule: the second copy consumes 100.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder
        .add_bin_type_resource(0, 5.0, false, 0.0)
        .unwrap();
    instance_builder.add_item_type(1, 1, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    instance_builder
        .add_resource_consumption(0, 0, 0, vec![1.0, 100.0])
        .unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(2, 0), false).unwrap();
    let solution = builder.build();
    assert!(!solution.resource_feasible());
}

#[test]
fn solution_weight_constraints() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder
        .set_bin_type_maximum_weight(0, 10.0)
        .unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    instance_builder.set_item_type_weight(0, 6.0).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    let instance = instance_builder.build().unwrap();
    assert!(instance.weight_matters());
    assert!((instance.weight_tolerance() - 1e-8).abs() < 1e-18);

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let solution = builder.build();
    // Upstream's `Solution::feasible` does not check the bin weight (the
    // algorithms do); `check` does.
    assert!(solution.feasible());
    assert_eq!(solution.item_weight(), 12.0);
    assert!(solution.check().is_err());
}

#[test]
fn solution_bin_packing_and_knapsack_comparison() {
    // BinPacking: fewer bins is better.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.set_bin_type_copies(0, 2).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    let instance = instance_builder.build().unwrap();

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let one_bin = builder.build();

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_bin(0, 1).unwrap();
    builder.add_item(1, 0, Point::new(0, 0), false).unwrap();
    let two_bins = builder.build();

    assert!(one_bin.feasible() && two_bins.feasible());
    // Upstream `operator<` is a "worse than" ordering.
    assert!(two_bins.is_worse_than(&one_bin));
    assert!(!one_bin.is_worse_than(&two_bins));

    // Knapsack: larger profit is better.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::Knapsack);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    instance_builder.set_item_type_copies(0, 2).unwrap();
    let instance = instance_builder.build().unwrap();

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let both = builder.build();

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    let one = builder.build();

    assert!(both.feasible() && one.feasible());
    assert_eq!(both.profit(), 50.0);
    assert_eq!(one.profit(), 25.0);
    assert!(one.is_worse_than(&both));
    assert!(!both.is_worse_than(&one));
}

#[test]
fn solution_append_and_empty_bins() {
    let instance = simple_instance();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 0, Point::new(5, 0), false).unwrap();
    let solution = builder.build();

    let mut merged = guillotine::rectangle::Solution::new(&instance);
    // A mapping shorter than the instance's type ids is rejected.
    assert!(merged.append_bins(&solution, None, Some(&[])).is_err());
    merged.append_bins(&solution, None, None).unwrap();
    assert_eq!(merged.number_of_bins(), solution.number_of_bins());
    assert_eq!(merged.number_of_items(), solution.number_of_items());
    assert_eq!(merged.to_json(), solution.to_json());

    merged.append_empty_bin(0, 2).unwrap();
    assert_eq!(merged.number_of_different_bins(), 2);
    assert_eq!(merged.number_of_bins(), 3);
    assert_eq!(merged.bin_copies(0), 3);
    // The two empty bins do not change the item indicators.
    assert_eq!(merged.number_of_items(), 2);
    assert_eq!(merged.item_area(), 50);
}

#[test]
fn solution_leftover_objective_values() {
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::BinPackingWithLeftovers);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    let instance = instance_builder.build().unwrap();
    assert_eq!(instance.parameters().leftover_mode, LeftoverMode::Area);
    assert!((instance.leftover_value_factor() - 0.01).abs() < 1e-15);

    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    let solution = builder.build();
    assert_eq!(solution.bin(0).leftover_value, 5_625.0);
    assert_eq!(solution.bin(0).staircase_leftover_value, 75);
    assert_eq!(solution.leftover_value(), 5_625.0);
    assert_eq!(solution.total_leftover_value(), 5_625.0);
    assert_eq!(solution.total_staircase_leftover_value(), 75);
    // Net cost: bin cost 100 minus the leftover refund 100/100 * 0.01 * 5625.
    assert_eq!(solution.net_cost(), 100.0 - 56.25);

    // `AreaCut`: 50^2 + 25^2.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::BinPackingWithLeftovers);
    instance_builder.set_leftover_mode(LeftoverMode::AreaCut);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    let solution = builder.build();
    assert_eq!(solution.bin(0).leftover_value, 3_125.0);

    // `Staircase` mode values the staircase leftover instead of the L-shape.
    let mut instance_builder = InstanceBuilder::new();
    instance_builder.set_objective(Objective::BinPackingWithLeftovers);
    instance_builder.set_leftover_mode(LeftoverMode::Staircase);
    instance_builder.add_bin_type(10, 10).unwrap();
    instance_builder.add_item_type(5, 5, false).unwrap();
    instance_builder.add_item_type(10, 2, false).unwrap();
    let instance = instance_builder.build().unwrap();
    let mut builder = SolutionBuilder::new(&instance);
    builder.add_bin(0, 1).unwrap();
    builder.add_item(0, 0, Point::new(0, 0), false).unwrap();
    builder.add_item(0, 1, Point::new(0, 5), false).unwrap();
    let solution = builder.build();
    // Staircase extents: (5,5) then (10,7), which dominates it; union area
    // 10*7 = 70, so the leftover is 30.
    assert_eq!(solution.bin(0).staircase_leftover_value, 30);
    assert_eq!(solution.bin(0).leftover_value, 30.0 * 30.0);
}

#[test]
fn csv_writer_rejects_unrepresentable_features() {
    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type_eligibility(0, 3).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    let instance = builder.build().unwrap();
    let base = temporary_base("unrepresentable");
    assert!(instance.write_csv(&base).is_err());

    let mut builder = InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_bin_type_resource(0, 1.0, false, 0.0).unwrap();
    builder.add_item_type(1, 1, false).unwrap();
    let instance = builder.build().unwrap();
    assert!(instance.write_csv(&base).is_err());
}
