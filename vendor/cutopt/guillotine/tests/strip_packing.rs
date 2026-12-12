//! Strip packing heuristic tests.

use guillotine::{pack_strips, CutOrientation, InstanceBuilder, Objective};

#[test]
fn packs_open_dimension_y() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionY);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 3, false).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Horizontal);
    let instance = builder.build().unwrap();

    let solution = pack_strips(&instance).unwrap().expect("strip packing");
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 3);
    assert!(solution.height() <= 10);
}

#[test]
fn packs_bin_packing_in_strips() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(4, 10, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution = pack_strips(&instance).unwrap().expect("strip packing");
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 2);
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn rejects_defects() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_defect(0, 0, 0, 2, 2).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(pack_strips(&instance).unwrap().is_none());
}

#[test]
fn packs_two_stage_strips() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionX);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 4, true).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_parameters(guillotine::Parameters {
        number_of_stages: 2,
        ..Default::default()
    });
    let instance = builder.build().unwrap();

    let solution = pack_strips(&instance).unwrap().expect("strip packing");
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_items(), 3);
}
