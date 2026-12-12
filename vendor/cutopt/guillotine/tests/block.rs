//! Block generation tests.

use guillotine::{
    compute_blocks, compute_simple_blocks, BlockParameters, InstanceBuilder, Objective,
};

#[test]
fn simple_blocks_of_an_oriented_item() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_copies(0, 10).unwrap();
    let instance = builder.build().unwrap();

    let blocks = compute_simple_blocks(&instance, 0, 0);
    let mut shapes: Vec<(i64, i64, i64)> = blocks
        .iter()
        .map(|block| (block.rect.w, block.rect.h, block.number_of_items))
        .collect();
    shapes.sort_unstable();
    assert_eq!(shapes, vec![(4, 4, 1), (4, 8, 2), (8, 4, 2), (8, 8, 4)]);
    for block in &blocks {
        assert!(block.is_simple);
        assert_eq!(block.item_type_id, 0);
        assert_eq!(block.item_copies, vec![(0, block.number_of_items)]);
        assert!((block.fill_rate() - 1.0).abs() < 1e-12);
    }
}

#[test]
fn simple_blocks_consider_rotations() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 6, false).unwrap();
    builder.set_item_type_copies(0, 10).unwrap();
    let instance = builder.build().unwrap();

    let blocks = compute_simple_blocks(&instance, 0, 0);
    let mut shapes: Vec<(i64, i64, bool)> = blocks
        .iter()
        .map(|block| (block.rect.w, block.rect.h, block.rotate))
        .collect();
    shapes.sort_unstable();
    assert_eq!(
        shapes,
        vec![(4, 6, false), (6, 4, true), (6, 8, true), (8, 6, false)]
    );
}

#[test]
fn simple_blocks_respect_resources() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_copies(0, 10).unwrap();
    let resource_id = builder.add_bin_type_resource(0, 4.0, false, 0.0).unwrap();
    builder
        .add_resource_consumption(0, resource_id, 0, vec![1.0])
        .unwrap();
    let instance = builder.build().unwrap();

    let blocks = compute_simple_blocks(&instance, 0, 0);
    assert!(!blocks.is_empty());
    for block in &blocks {
        assert!(block.number_of_items <= 4);
        assert_eq!(
            block.resource_consumption,
            vec![block.number_of_items as f64]
        );
        assert_eq!(block.resource_ids, vec![0]);
    }
    assert!(blocks.iter().any(|block| block.number_of_items == 4));
    assert!(!blocks.iter().any(|block| block.number_of_items == 8));
}

#[test]
fn combined_blocks_keep_valid_children() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 4, true).unwrap();
    builder.add_item_type(3, 3, true).unwrap();
    builder.add_item_type(1, 1, true).unwrap();
    builder.add_item_type(2, 2, true).unwrap();
    for item_type_id in 0..4 {
        builder.set_item_type_copies(item_type_id, 4).unwrap();
    }
    let instance = builder.build().unwrap();

    let blocks_per_bin = compute_blocks(&instance, &BlockParameters::default());
    let blocks = &blocks_per_bin[0];
    assert!(!blocks.is_empty());

    let mut found_pair = false;
    for (block_id, block) in blocks.iter().enumerate() {
        if !block.is_simple {
            assert!(block.child_1_id >= 0 && (block.child_1_id as usize) < block_id);
            assert!(block.child_2_id >= 0 && (block.child_2_id as usize) < block_id);
        }
        if block.item_copies == vec![(0, 1), (1, 1)]
            && block.rect == (guillotine::Rectangle { w: 7, h: 4 })
        {
            found_pair = true;
        }
    }
    assert!(found_pair, "combined 4x4 + 3x3 block not generated");
}

#[test]
fn block_cap_is_respected() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(3, 3, true).unwrap();
    builder.add_item_type(2, 4, true).unwrap();
    builder.add_item_type(1, 2, true).unwrap();
    builder.add_item_type(2, 2, true).unwrap();
    for item_type_id in 0..4 {
        builder.set_item_type_copies(item_type_id, 5).unwrap();
    }
    let instance = builder.build().unwrap();

    let parameters = BlockParameters {
        maximum_number_of_blocks: 2,
    };
    let blocks = compute_blocks(&instance, &parameters);
    for bin_blocks in &blocks {
        assert!(bin_blocks.len() <= 2);
    }
}
