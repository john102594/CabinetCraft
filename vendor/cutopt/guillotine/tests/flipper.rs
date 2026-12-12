//! Instance flipper tests.

use guillotine::{
    CutOrientation, InstanceBuilder, InstanceFlipper, Objective, SolutionBuilder, TrimType,
};

#[test]
fn flips_dimensions_trims_and_defects() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionY);
    builder.add_bin_type(20, 10).unwrap();
    builder
        .add_trims(
            0,
            2,
            TrimType::Hard,
            3,
            TrimType::Soft,
            1,
            TrimType::Hard,
            4,
            TrimType::Soft,
        )
        .unwrap();
    builder.add_defect(0, 3, 4, 5, 6).unwrap();
    builder.add_item_type(4, 6, true).unwrap();
    builder.add_item_type(6, 4, false).unwrap();
    let instance = builder.build().unwrap();

    let flipper = InstanceFlipper::new(&instance).unwrap();
    let flipped = flipper.flipped_instance();

    assert_eq!(flipped.objective(), Objective::OpenDimensionX);
    assert_eq!(
        flipped.parameters().first_stage_orientation,
        CutOrientation::Vertical
    );
    let bin_type = flipped.bin_type(0);
    assert_eq!(bin_type.rect.w, 10);
    assert_eq!(bin_type.rect.h, 20);
    assert_eq!(bin_type.left_trim, 1);
    assert_eq!(bin_type.right_trim, 4);
    assert_eq!(bin_type.bottom_trim, 2);
    assert_eq!(bin_type.top_trim, 3);
    let defect = &bin_type.defects[0];
    assert_eq!(
        (defect.pos.x, defect.pos.y, defect.rect.w, defect.rect.h),
        (4, 3, 6, 5)
    );

    let item_0 = flipped.item_type(0);
    assert_eq!((item_0.rect.w, item_0.rect.h), (6, 4));
    assert!(item_0.oriented);
    let item_1 = flipped.item_type(1);
    assert_eq!((item_1.rect.w, item_1.rect.h), (4, 6));
    assert!(!item_1.oriented);
}

#[test]
fn flipping_twice_restores_the_instance() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(12, 7).unwrap();
    builder.add_item_type(3, 5, false).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    let instance = builder.build().unwrap();

    let once = InstanceFlipper::new(&instance).unwrap();
    let twice = InstanceFlipper::new(once.flipped_instance()).unwrap();
    let restored = twice.flipped_instance();
    assert_eq!(restored.bin_type(0).rect, instance.bin_type(0).rect);
    assert_eq!(restored.item_type(0).rect, instance.item_type(0).rect);
    assert_eq!(
        restored.parameters().first_stage_orientation,
        CutOrientation::Vertical
    );
}

#[test]
fn unflips_a_simple_solution() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    let instance = builder.build().unwrap();

    let flipper = InstanceFlipper::new(&instance).unwrap();
    let flipped = flipper.flipped_instance();
    let mut solution_builder = SolutionBuilder::new(flipped);
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 10).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let flipped_solution = solution_builder.build().unwrap();

    let solution = flipper.unflip_solution(&flipped_solution).unwrap();
    assert!(solution.feasible());
    assert_eq!(solution.number_of_items(), 1);
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.write_certificate().lines().count(), 3);
}
