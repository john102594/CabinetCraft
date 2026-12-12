//! Tests of the dichotomic search.
//!
//! Covers the port of the generic binary-search loop with a scripted solver
//! mock (bounds, evaluated thresholds, iteration count and the knapsack
//! selection memory), the open-dimension adaptation against the sequential
//! feasibility, and an end-to-end variable-sized bin packing instance against
//! the reference `optimize`.

use std::cell::Cell;

use guillotine::dichotomic_search::{
    dichotomic_search, dichotomic_search_with_solver, DichotomicSearchGenericParameters,
    DichotomicSearchParameters, DichotomicSearchSolver,
};
use guillotine::{
    optimize, sequential_feasibility, CutOrientation, Instance, InstanceBuilder, Objective,
    OptimizeParameters, Output, SequentialFeasibilityParameters, Solution, SolutionBuilder,
};

fn open_dimension_instance() -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionY);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(4, 3, true).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Horizontal);
    builder.build().unwrap()
}

/// One `10x10` bin type with many copies and ten `10x10` items, so that a
/// feasible subproblem solution places each item in its own bin (`10` bins).
fn uniform_instance() -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.set_bin_type_copies(0, 15).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_copies(0, 10).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    builder.build().unwrap()
}

/// Place every item copy of `instance` in its own bin of bin type `0`.
fn one_item_per_bin_solution<'s>(instance: &'s Instance) -> guillotine::Result<Solution<'s>> {
    let mut builder = SolutionBuilder::new(instance);
    let bin_width = instance.bin_type(0).rect.w;
    for item_type_id in 0..instance.number_of_item_types() {
        for _ in 0..instance.item_type(item_type_id).copies {
            builder.add_bin(0, 1, CutOrientation::Vertical)?;
            builder.add_node(1, bin_width)?;
            builder.set_last_node_item(item_type_id)?;
        }
    }
    builder.build()
}

/// Solver mock returning a scripted sequence of feasibility, and recording the
/// number of calls. A `true` script entry returns a full solution (one bin per
/// item, `10` bins for [`uniform_instance`]); the script is exhausted with
/// `true`.
struct ScriptedSolver {
    script: Vec<bool>,
    calls: Cell<usize>,
}

impl ScriptedSolver {
    fn new(script: Vec<bool>) -> Self {
        ScriptedSolver {
            script,
            calls: Cell::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.get()
    }
}

impl DichotomicSearchSolver for ScriptedSolver {
    fn solve<'s>(&self, instance: &'s Instance) -> guillotine::Result<Output<'s>> {
        let call = self.calls.get();
        self.calls.set(call + 1);
        let mut output = Output::new(instance);
        if self.script.get(call).copied().unwrap_or(true) {
            output
                .solution_pool
                .add(one_item_per_bin_solution(instance)?, "mock");
        }
        Ok(output)
    }
}

#[test]
fn shrinks_an_open_dimension_instance() {
    let instance = open_dimension_instance();
    let output = dichotomic_search(&instance, &DichotomicSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.height(), 6);
}

#[test]
fn open_dimension_matches_sequential_feasibility() {
    let instance = open_dimension_instance();
    let search = dichotomic_search(&instance, &DichotomicSearchParameters::default()).unwrap();
    let reference =
        sequential_feasibility(&instance, &SequentialFeasibilityParameters::default()).unwrap();
    let best = search.solution_pool.best();
    let expected = reference.solution_pool.best();
    assert!(best.feasible());
    assert!(best.full());
    assert_eq!(best.height(), expected.height());
    assert_eq!(best.width(), expected.width());
    // The historical adaptation delegates to the sequential feasibility, so
    // the certificates must be identical.
    assert_eq!(best.write_certificate(), expected.write_certificate());
}

#[test]
fn binary_search_uses_the_cached_selection_and_converges() {
    let instance = uniform_instance();
    // First solve (threshold 0.1) is infeasible; the second one (threshold
    // 0.2) is feasible. Afterwards the loop only bisects between 0.1 and 0.2
    // and reuses the cached knapsack selections (a single solve each).
    let solver = ScriptedSolver::new(vec![false, true]);
    let output = dichotomic_search_with_solver(
        &instance,
        &solver,
        &DichotomicSearchGenericParameters::default(),
    )
    .unwrap();

    assert_eq!(solver.calls(), 2);
    assert_eq!(
        output.evaluated_waste_percentages.len(),
        output.number_of_iterations as usize
    );
    assert!(output.number_of_iterations >= 10);
    assert!((output.evaluated_waste_percentages[0] - 0.1).abs() < 1e-12);
    assert!((output.evaluated_waste_percentages[1] - 0.2).abs() < 1e-12);
    assert!((output.evaluated_waste_percentages[2] - 0.15).abs() < 1e-12);
    // The first infeasible threshold sets the lower bound; the feasible ones
    // stop the binary search 1e-5 above it. The knapsack capacity truncation
    // keeps the `11`-bins selection until ~0.101, so the lower bound
    // converges just below that.
    assert!(output.waste_percentage_lower_bound > 0.1);
    assert!(output.waste_percentage_lower_bound <= 0.101);
    assert!(
        output.waste_percentage_upper_bound - output.waste_percentage_lower_bound <= 1e-5 + 1e-12,
        "lower: {}, upper: {}",
        output.waste_percentage_lower_bound,
        output.waste_percentage_upper_bound
    );
    // `waste_percentage` is the last evaluated threshold.
    assert!(
        (output.waste_percentage
            - output.evaluated_waste_percentages[output.evaluated_waste_percentages.len() - 1])
            .abs()
            < 1e-12
    );
    let best = output.best();
    assert!(best.feasible());
    assert!(best.full());
    assert_eq!(best.number_of_bins(), 10);
    assert!((best.cost() - 100.0).abs() < 1e-9);
    assert!(output.output.time >= 0.0);
}

#[test]
fn binary_search_keeps_lowering_the_upper_bound() {
    let instance = uniform_instance();
    let solver = ScriptedSolver::new(Vec::new());
    let output = dichotomic_search_with_solver(
        &instance,
        &solver,
        &DichotomicSearchGenericParameters::default(),
    )
    .unwrap();

    // The thresholds 0.1 and below keep the `11`-bins selection (one solve);
    // only the tiny thresholds of the end of the bisection reach the `10`-bins
    // selection.
    assert_eq!(solver.calls(), 2);
    assert_eq!(output.waste_percentage_lower_bound, 0.0);
    assert!(output.waste_percentage_upper_bound <= 1e-5);
    assert!(output.number_of_iterations >= 10);
    assert!((output.evaluated_waste_percentages[0] - 0.1).abs() < 1e-12);
    assert!((output.evaluated_waste_percentages[1] - 0.05).abs() < 1e-12);
    assert!(output.best().full());
}

#[test]
fn binary_search_honors_the_initial_upper_bound() {
    let instance = uniform_instance();
    let solver = ScriptedSolver::new(Vec::new());
    let parameters = DichotomicSearchGenericParameters {
        initial_waste_percentage_upper_bound: 0.4,
        ..Default::default()
    };
    let output = dichotomic_search_with_solver(&instance, &solver, &parameters).unwrap();

    // The first threshold is (0 + 0.4) / 2 = 0.2; then 0.1 and below.
    assert_eq!(solver.calls(), 3);
    assert!((output.evaluated_waste_percentages[0] - 0.2).abs() < 1e-12);
    assert!((output.evaluated_waste_percentages[1] - 0.1).abs() < 1e-12);
    assert_eq!(output.waste_percentage_lower_bound, 0.0);
    assert!(output.waste_percentage_upper_bound <= 1e-5);
}

#[test]
fn binary_search_rejects_unsupported_objectives() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(0, 10.0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solver = ScriptedSolver::new(Vec::new());
    assert!(dichotomic_search_with_solver(
        &instance,
        &solver,
        &DichotomicSearchGenericParameters::default()
    )
    .is_err());
    assert!(dichotomic_search(&instance, &DichotomicSearchParameters::default()).is_err());
}

#[test]
fn variable_sized_bin_packing_end_to_end() {
    // The `5x5` item fits in the cheap `10x10` bin (cost 10); the `20x20` bin
    // (cost 15) is never needed.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.add_bin_type(20, 20).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let output = dichotomic_search(&instance, &DichotomicSearchParameters::default()).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert!((solution.cost() - 10.0).abs() < 1e-9);

    // Reference: the regular optimization entry point.
    let reference = optimize(&instance, &OptimizeParameters::default()).unwrap();
    let reference_solution = reference.solution_pool.best();
    assert!(reference_solution.feasible());
    assert!(reference_solution.full());
    assert!((reference_solution.cost() - solution.cost()).abs() < 1e-9);
}
