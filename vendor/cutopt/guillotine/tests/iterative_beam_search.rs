//! Tests of the iterative beam search port.

use guillotine::iterative_beam_search::{iterative_beam_search_2, IterativeBeamSearch2Parameters};
use guillotine::tree_search::{BranchingScheme, Parameters};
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
    let scheme = BranchingScheme::new(&instance, Parameters::default()).unwrap();
    let output = iterative_beam_search_2(
        &scheme,
        &IterativeBeamSearch2Parameters {
            maximum_size_of_the_queue: 1000,
            time_limit: 10.0,
            ..Default::default()
        },
    )
    .unwrap();
    let solution = scheme
        .to_solution(&output.arena, output.best_node, false)
        .unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}
