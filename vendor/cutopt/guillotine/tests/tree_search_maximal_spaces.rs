//! Tests of the tree search over maximal spaces.

use guillotine::tree_search_maximal_spaces::{
    tree_search_maximal_spaces, TreeSearchMaximalSpacesParameters,
};
use guillotine::{CutOrientation, InstanceBuilder, Objective};

#[test]
fn packs_four_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output =
        tree_search_maximal_spaces(&instance, &TreeSearchMaximalSpacesParameters::default())
            .unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}
