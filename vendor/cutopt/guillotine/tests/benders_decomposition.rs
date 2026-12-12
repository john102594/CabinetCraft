#![cfg(feature = "lp")]
// The Benders decomposition requires the MILP master problem.

//! Tests of the Benders decomposition.
//!
//! Validation of the port of `packingsolver/src/rectangleguillotine/
//! benders_decomposition.cpp` (phase F7.8): the driver is exercised directly,
//! not only through [`guillotine::optimize::optimize`] (whose historical
//! pipeline runs other algorithms too), on the instances of the upstream
//! reference test `test/rectangleguillotine/benders_decomposition_test.cpp`.

use std::path::PathBuf;

use guillotine::benders_decomposition::{
    benders_decomposition, benders_decomposition_supported, benders_decomposition_with_parameters,
    BendersDecompositionParameters,
};
use guillotine::rectangle_benders::BendersDecompositionParameters as DetailedParameters;
use guillotine::{
    CutOrientation, Instance, InstanceBuilder, Objective, OptimizationMode, Solution,
    SolutionBuilder,
};

fn tests_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packingsolver/data/rectangleguillotine/tests")
}

/// The instances of the upstream Benders decomposition test which the
/// algorithm supports, with the reference certificate of an optimal solution.
fn supported_names() -> Vec<&'static str> {
    vec![
        // Unlimited stages, oriented items.
        "knapsack_uo",
        "knapsack_uo_x",
        "knapsack_uo_y",
        "knapsack_uo_cut_thickness",
        // Unlimited stages, rotations.
        "knapsack_ur",
        // Unlimited stages, trims.
        "knapsack_uo_trims",
        // A bounded number of copies.
        "knapsack_uo_bounded_copies",
        // Unlimited stages, rotations, pinwheel (needs a non-guillotine cut).
        "knapsack_ur_pinwheel",
        // Two stages, non-exact cut type, vertical first stage.
        "knapsack_2nvo",
        // Two stages, exact cut type, vertical first stage.
        "knapsack_2evo",
        "knapsack_2evo_three_items",
        // Two stages, exact cut type, rotations.
        "knapsack_2evr",
        // Two stages, non-exact cut type, horizontal first stage.
        "knapsack_2nho",
        // Two stages, roadef2018 cut type, vertical first stage.
        "knapsack_2rvo",
        // Three stages, exact cut type, vertical first stage.
        "knapsack_3evo",
        "knapsack_3evo_three_items",
        // Three stages, non-exact cut type, rotations.
        "knapsack_3nvr",
        // Four stages, exact cut type, horizontal first stage.
        "knapsack_4eho",
        // Two stages, defects: the relaxation ignores the defects.
        "knapsack_2nvo_defects_2",
        // A hard resource of capacity 1 consumed by item types 0 and 1.
        "knapsack_unlimited_stages_hard_resource",
        // Bin packing, three stages, non-exact cut type.
        "bin_packing_3nvo",
        // Bin packing, three stages, non-exact cut type, rotations.
        "bin_packing_3nvr",
        // Bin packing, unlimited stages, hard trims.
        "bin_packing_unlimited_stages_hard_trims",
        // Bin packing, pinwheel: the four items need 2 guillotine bins.
        "bin_packing_ur_pinwheel",
        // Variable-sized bin packing, unlimited stages.
        "variable_sized_bin_packing_unlimited_stages_single_bin",
    ]
}

fn build_instance(directory: &std::path::Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    if directory.join("instance.json").exists() {
        builder
            .read_json_file(directory.join("instance.json"))
            .unwrap();
    } else {
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("defects.csv").exists() {
            builder.read_defects(directory.join("defects.csv")).unwrap();
        }
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

fn reference_solution<'a>(instance: &'a Instance, directory: &std::path::Path) -> Solution<'a> {
    let mut reference_builder = SolutionBuilder::new(instance);
    reference_builder
        .read_file(directory.join("solution.csv"))
        .unwrap();
    reference_builder.build().unwrap()
}

/// `true` iff two solutions have the same value for the objective of their
/// instance (the comparison of the upstream test:
/// `!(a < b) && !(b < a)`).
fn same_value(solution: &Solution, reference: &Solution) -> bool {
    !solution.worse_than(reference) && !reference.worse_than(solution)
}

/// Port of the parameterized test of the upstream
/// `benders_decomposition_test.cpp`: on an instance it supports, the algorithm
/// finds a solution as good as the reference optimal one, in `Exact` mode.
#[test]
fn matches_upstream_references() {
    for name in supported_names() {
        let directory = tests_directory().join(name);
        let instance = build_instance(&directory);
        let reference = reference_solution(&instance, &directory);
        assert!(
            benders_decomposition_supported(&instance),
            "{}: the Benders decomposition should support the instance",
            name
        );

        let parameters = DetailedParameters {
            optimization_mode: OptimizationMode::Exact,
            ..Default::default()
        };
        let output = benders_decomposition_with_parameters(&instance, &parameters).unwrap();
        let solution = output.solution_pool().best();
        assert!(
            solution.feasible(),
            "{}: the Benders decomposition found no feasible solution",
            name
        );
        assert!(
            same_value(solution, &reference),
            "{}: the Benders decomposition found a solution of value {} instead of the \
             reference optimum {} ({} iterations)",
            name,
            solution.profit(),
            reference.profit(),
            output.number_of_iterations,
        );
    }
}

/// Port of the `PenalizedResourceNotSupported` test of the upstream
/// `benders_decomposition_test.cpp`: a penalized resource whose per-copy
/// consumptions are not a `threshold_schedule(N)` (here a uniform `1` per copy,
/// which never falls back to `0`) is not supported by the master problem, and
/// the algorithm returns immediately.
#[test]
fn penalized_resource_not_supported() {
    let directory = tests_directory().join("knapsack_unlimited_stages_penalized_resource");
    let instance = build_instance(&directory);
    assert!(!benders_decomposition_supported(&instance));

    let parameters = DetailedParameters {
        optimization_mode: OptimizationMode::Exact,
        ..Default::default()
    };
    let output = benders_decomposition_with_parameters(&instance, &parameters).unwrap();
    // The empty solution is feasible for the `Knapsack` objective: the
    // algorithm returns without packing anything.
    assert_eq!(output.solution_pool().best().number_of_bins(), 0);
    assert_eq!(output.number_of_iterations, 0);
}

/// The [`benders_decomposition`] adapter used by [`guillotine::optimize`]
/// returns the best solution of the decomposition.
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
        benders_decomposition(&instance, &BendersDecompositionParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

/// A `Knapsack` instance packing two `5x10` items (profit `100` each) side by
/// side in a `10x10` bin, with a supported penalized resource: capacity `1`
/// with `threshold_schedule(1)` consumptions, so packing both items reaches the
/// threshold (`2 >= capacity + 1`) and pays `penalty` once.
fn penalized_knapsack_instance(penalty: f64) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    let bin_type_id = builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.add_item_type(5, 10, true).unwrap();
    builder.set_item_type_profit(0, 100.0).unwrap();
    builder.set_item_type_profit(1, 100.0).unwrap();
    builder.set_item_type_copies(0, 1).unwrap();
    builder.set_item_type_copies(1, 1).unwrap();
    let resource_id = builder
        .add_bin_type_resource(bin_type_id, 1.0, true, penalty)
        .unwrap();
    builder
        .add_resource_consumption(bin_type_id, resource_id, 0, vec![1.0, 0.0])
        .unwrap();
    builder
        .add_resource_consumption(bin_type_id, resource_id, 1, vec![1.0, 0.0])
        .unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    builder.build().unwrap()
}

/// A penalized resource in the `threshold_schedule(N)` shape (the shape
/// upstream's `penalized_resource_supported` accepts) is supported, and the
/// master problem models its penalty in the `Knapsack` objective: the penalty
/// must change the decomposition's optimum exactly like it changes the
/// original problem's one, and must not be counted twice.
#[test]
fn supported_penalized_resource_is_modelled_by_the_master() {
    let parameters = DetailedParameters {
        optimization_mode: OptimizationMode::Exact,
        time_limit: 10.0,
        ..Default::default()
    };

    // Penalty 120: packing both items pays 200 - 120 = 80, less than a single
    // item's 100. A master ignoring the penalty would settle on both items.
    let instance = penalized_knapsack_instance(120.0);
    assert!(benders_decomposition_supported(&instance));
    let output = benders_decomposition_with_parameters(&instance, &parameters).unwrap();
    let solution = output.solution_pool().best();
    assert!(solution.feasible());
    assert_eq!(solution.profit(), 100.0);
    assert_eq!(solution.number_of_items(), 1);

    // Penalty 60: both items are still worth 200 - 60 = 140 > 100, so the
    // penalty must not be over-counted either.
    let instance = penalized_knapsack_instance(60.0);
    assert!(benders_decomposition_supported(&instance));
    let output = benders_decomposition_with_parameters(&instance, &parameters).unwrap();
    let solution = output.solution_pool().best();
    assert!(solution.feasible());
    assert_eq!(solution.profit(), 140.0);
    assert_eq!(solution.number_of_items(), 2);
}

/// The decomposition only supports the `Knapsack`, `BinPacking` and
/// `VariableSizedBinPacking` objectives (port of upstream
/// `benders_decomposition_supported`).
#[test]
fn unsupported_objective_is_rejected() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Feasibility);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(!benders_decomposition_supported(&instance));
}

/// A guillotine solution can only contain items which fit: the subproblem
/// catches an assignment that is feasible by area alone (`2 x 6x6` in a
/// `10x10` bin) and the no-good cut makes the master converge without it.
#[test]
fn geometric_infeasibility_is_cut_off() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_item_type_copies(1, 1).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();
    assert!(benders_decomposition_supported(&instance));

    let parameters = DetailedParameters {
        optimization_mode: OptimizationMode::Exact,
        time_limit: 10.0,
        ..Default::default()
    };
    let output = benders_decomposition_with_parameters(&instance, &parameters).unwrap();
    let solution = output.solution_pool().best();
    assert!(solution.feasible());
    // Two 6x6 items cannot fit in a 10x10 bin, so the solution packs the 5x5
    // item instead (the empty selection is also allowed for the knapsack
    // objective).
    assert!(solution.profit() >= 25.0);
    assert_eq!(
        solution.item_copies(0) + solution.item_copies(1),
        solution.number_of_items()
    );
}
