//! Sequential value correction tests.
//!
//! Besides the historical smoke tests, checks the port against the reference
//! solutions of the rectangleguillotine instance corpus (the same
//! `solution.csv` certificates the other algorithms are compared to), on the
//! objectives the upstream `optimize` dispatches to the sequential value
//! correction: `BinPacking`, `BinPackingWithLeftovers`,
//! `VariableSizedBinPacking(-WithLeftovers)` and `Knapsack`, and exercises the
//! generic driver of `algorithms/sequential_value_correction.hpp` (custom
//! knapsack subproblem solver, effort increase callback, iteration caps).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use guillotine::sequential_value_correction::{
    sequential_value_correction_output, sequential_value_correction_with_solver,
    SequentialValueCorrectionSolver,
};
use guillotine::{
    sequential_value_correction, CutOrientation, Instance, InstanceBuilder, Objective,
    OptimizeParameters, Output, SequentialValueCorrectionParameters, SolutionBuilder,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tests_directory() -> PathBuf {
    repo_root().join("packingsolver/data/rectangleguillotine/tests")
}

fn read_instance(directory: &std::path::Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    if directory.join("items.csv").exists() {
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("defects.csv").exists() {
            builder.read_defects(directory.join("defects.csv")).unwrap();
        }
        if directory.join("parameters.csv").exists() {
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        }
    } else {
        builder
            .read_json_file(directory.join("instance.json"))
            .unwrap();
    }
    builder.build().unwrap()
}

fn read_reference<'a>(
    instance: &'a Instance,
    directory: &std::path::Path,
) -> guillotine::Solution<'a> {
    let mut builder = SolutionBuilder::new(instance);
    builder.read_file(directory.join("solution.csv")).unwrap();
    builder.build().unwrap()
}

#[test]
fn packs_small_items_in_one_bin() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        sequential_value_correction(&instance, &SequentialValueCorrectionParameters::default())
            .unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
    assert_eq!(solution.number_of_items(), 4);
}

#[test]
fn solves_knapsack_objective() {
    // Upstream supports the Knapsack objective: the items are not all
    // required to be packed, and the profit of the packed items is maximized.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    let a = builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_profit(a, 10.0).unwrap();
    let b = builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_profit(b, 9.0).unwrap();
    let c = builder.add_item_type(4, 4, true).unwrap();
    builder.set_item_type_profit(c, 1.0).unwrap();
    builder.set_item_type_copies(c, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        sequential_value_correction(&instance, &SequentialValueCorrectionParameters::default())
            .unwrap();
    assert!(solution.feasible());
    assert!(
        (solution.profit() - 13.0).abs() < 1e-9,
        "profit: {}",
        solution.profit()
    );
}

#[test]
fn solves_feasibility_objective() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Feasibility);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        sequential_value_correction(&instance, &SequentialValueCorrectionParameters::default())
            .unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
}

#[test]
fn solves_variable_sized_bin_packing_with_leftovers() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPackingWithLeftovers);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 10.0).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_bin_type(20, 10).unwrap();
    builder.set_bin_type_cost(1, 15.0).unwrap();
    builder.set_bin_type_copies(1, 2).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let solution =
        sequential_value_correction(&instance, &SequentialValueCorrectionParameters::default())
            .unwrap();
    assert!(solution.feasible());
    assert!(solution.full());
    // Two 20x10 bins hold the four 6x6 items for a cost of 30, cheaper than
    // the four 10x10 bins (cost 40) that could also hold them.
    assert!(
        (solution.cost() - 30.0).abs() < 1e-9,
        "cost: {}",
        solution.cost()
    );
    assert!(solution.net_cost() <= solution.cost());
}

#[test]
fn rejects_unsupported_objective() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionXY);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    assert!(sequential_value_correction(
        &instance,
        &SequentialValueCorrectionParameters::default()
    )
    .is_err());
}

/// Reference solutions of the corpus, on every objective the upstream
/// sequential value correction is dispatched to.
///
/// The comparisons mirror the upstream `sequential_value_correction_test.cpp`
/// files (`EXPECT_EQ(!(solution < output), true)`), through
/// `Solution::worse_than`.
#[test]
fn matches_rectangleguillotine_reference_solutions() {
    let instance_names = [
        // BinPacking.
        "bin_packing_3nvo",
        "bin_packing_3nvr",
        "bin_packing_full_bin_items",
        "bin_packing_lift_item_dimensions",
        "bin_packing_lift_item_dimensions_both_axes",
        "bin_packing_lift_item_dimensions_cut_thickness",
        "bin_packing_lift_item_dimensions_exact",
        "bin_packing_lift_item_dimensions_skipped_with_minimum_waste",
        "bin_packing_merge_identical_items",
        "bin_packing_merge_identical_items_after_removing_redundant_rotations",
        "bin_packing_merge_identical_items_different_profit_still_merges",
        "bin_packing_merge_identical_items_unreduce_solution_round_trip",
        "bin_packing_perfect_pairs",
        "bin_packing_perfect_pairs_cut_thickness",
        "bin_packing_unlimited_stages_hard_top_trim",
        "bin_packing_unlimited_stages_hard_trims",
        "bin_packing_ur_cut_thickness_small_gap",
        "bin_packing_ur_pinwheel",
        // BinPackingWithLeftovers.
        "bin_packing_with_leftovers_soft_left_trim",
        // VariableSizedBinPacking.
        "variable_sized_bin_packing_mandatory_bins",
        "variable_sized_bin_packing_remove_dominated_bin_types",
        "variable_sized_bin_packing_unlimited_stages_single_bin",
        // Knapsack.
        "knapsack_2nho",
        "knapsack_2nvo_trims",
        "knapsack_3nvo",
    ];

    for name in instance_names {
        let directory = tests_directory().join(name);
        let instance = read_instance(&directory);
        let reference = read_reference(&instance, &directory);
        assert!(reference.feasible(), "{}: reference infeasible", name);

        let output = sequential_value_correction_output(
            &instance,
            &SequentialValueCorrectionParameters::default(),
        )
        .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let solution = output.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        if instance.objective() != Objective::Knapsack {
            assert!(solution.full(), "{}: not full", name);
        }
        assert!(
            !solution.worse_than(&reference),
            "{}: solution worse than the reference ({} vs {})",
            name,
            match instance.objective() {
                Objective::BinPacking => solution.number_of_bins() as f64,
                Objective::Knapsack => solution.profit(),
                _ => solution.cost(),
            },
            match instance.objective() {
                Objective::BinPacking => reference.number_of_bins() as f64,
                Objective::Knapsack => reference.profit(),
                _ => reference.cost(),
            },
        );
        assert!(
            output.number_of_iterations >= 0,
            "{}: negative iteration count",
            name
        );
    }
}

/// Solver of the knapsack subproblems counting its calls, to check the
/// generic driver.
struct CountingSolver {
    calls: Rc<Cell<usize>>,
    time_limit: f64,
}

impl SequentialValueCorrectionSolver for CountingSolver {
    fn solve<'s>(&self, instance: &'s Instance) -> guillotine::Result<Output<'s>> {
        self.calls.set(self.calls.get() + 1);
        guillotine::optimize::optimize(
            instance,
            &OptimizeParameters {
                time_limit: self.time_limit,
                optimization_mode: guillotine::OptimizationMode::NotAnytimeDeterministic,
                ..Default::default()
            },
        )
    }
}

/// Subproblem solver wrapping [`guillotine::optimize::optimize`] whose
/// `is_proven_optimal()` flag is forced, to exercise the driver's
/// effort-increase logic deterministically (independently of the bounds the
/// optimizer happens to prove on a given subproblem).
struct FixedBoundSolver {
    proven_optimal: bool,
}

impl SequentialValueCorrectionSolver for FixedBoundSolver {
    fn solve<'s>(&self, instance: &'s Instance) -> guillotine::Result<Output<'s>> {
        let mut output = guillotine::optimize::optimize(
            instance,
            &OptimizeParameters {
                time_limit: 5.0,
                optimization_mode: guillotine::OptimizationMode::NotAnytimeDeterministic,
                ..Default::default()
            },
        )?;
        // For the `Knapsack` subproblem objective, `Output::is_proven_optimal`
        // compares this bound with the best profit.
        output.knapsack_bound = if self.proven_optimal {
            output.solution_pool.best().profit()
        } else {
            f64::INFINITY
        };
        Ok(output)
    }
}

#[test]
fn generic_driver_runs_and_calls_the_solver() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 4).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let calls = Rc::new(Cell::new(0));
    let callback_calls = Rc::new(Cell::new(0));
    let solver = CountingSolver {
        calls: calls.clone(),
        time_limit: 5.0,
    };
    let parameters = SequentialValueCorrectionParameters {
        maximum_number_of_iterations: 2,
        new_solution_callback: {
            let callback_calls = callback_calls.clone();
            Some(Rc::new(move |_solution: &guillotine::Solution| {
                callback_calls.set(callback_calls.get() + 1);
            }))
        },
        ..Default::default()
    };
    let output = sequential_value_correction_with_solver(&instance, &solver, &parameters).unwrap();

    assert!(calls.get() > 0, "the subproblem solver must be called");
    assert_eq!(output.number_of_iterations, 2, "iteration cap");
    assert!(output.best().feasible() && output.best().full());
    assert!(
        !output.all_patterns.is_empty(),
        "the patterns must be recorded"
    );
    assert!(
        callback_calls.get() > 0,
        "the new solution callback must fire"
    );
}

#[test]
fn increase_subproblem_effort_callback_is_used() {
    // The bins can't be filled in two bins or less, so the BinPacking goal
    // does not stop the search; the iteration budget and the effort increase
    // callback drive the termination.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 4).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let effort_increases = Rc::new(Cell::new(0));
    let effort_increases_callback = effort_increases.clone();
    let parameters = SequentialValueCorrectionParameters {
        iterations: 6,
        maximum_number_of_iterations_without_improvement: 1,
        increase_subproblem_effort: Some(Rc::new(move || {
            effort_increases_callback.set(effort_increases_callback.get() + 1);
            true
        })),
        ..Default::default()
    };
    let output = sequential_value_correction_with_solver(
        &instance,
        &FixedBoundSolver {
            proven_optimal: false,
        },
        &parameters,
    )
    .unwrap();
    assert!(output.best().feasible() && output.best().full());
    assert!(
        effort_increases.get() > 0,
        "the effort increase callback must be called"
    );
    assert_eq!(output.number_of_iterations, 6, "iteration cap");
}

#[test]
fn bin_packing_goal_triggers_the_effort_increase() {
    // A solution using two bins is the BinPacking goal of the heuristic: the
    // driver asks for a greater subproblem effort, and stops when the callback
    // says the effort can't be increased.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let effort_increases = Rc::new(Cell::new(0));
    let effort_increases_callback = effort_increases.clone();
    let parameters = SequentialValueCorrectionParameters {
        iterations: 10,
        increase_subproblem_effort: Some(Rc::new(move || {
            effort_increases_callback.set(effort_increases_callback.get() + 1);
            false
        })),
        ..Default::default()
    };
    let output = sequential_value_correction_with_solver(
        &instance,
        &FixedBoundSolver {
            proven_optimal: false,
        },
        &parameters,
    )
    .unwrap();
    assert!(output.best().feasible() && output.best().full());
    assert_eq!(effort_increases.get(), 1);
    assert_eq!(output.number_of_iterations, 0);
}

#[test]
fn minimum_fill_rate_spread_triggers_the_effort_increase() {
    // Two identically filled variable-sized bins: the fill rate spread is
    // zero, so the profits can't improve the solution anymore and the driver
    // asks for a greater subproblem effort.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 1.0).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let effort_increases = Rc::new(Cell::new(0));
    let effort_increases_callback = effort_increases.clone();
    let parameters = SequentialValueCorrectionParameters {
        iterations: 10,
        minimum_fill_rate_spread: 0.001,
        increase_subproblem_effort: Some(Rc::new(move || {
            effort_increases_callback.set(effort_increases_callback.get() + 1);
            false
        })),
        ..Default::default()
    };
    let output = sequential_value_correction_with_solver(
        &instance,
        &FixedBoundSolver {
            proven_optimal: false,
        },
        &parameters,
    )
    .unwrap();
    assert!(output.best().feasible() && output.best().full());
    assert_eq!(effort_increases.get(), 1);
}

#[test]
fn stops_before_increasing_the_effort_when_subproblems_are_proven_optimal() {
    // Every knapsack subproblem is solved to optimality: a greater effort
    // would give the same patterns, so the effort increase callback is not
    // called and the algorithm stops.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 1.0).unwrap();
    builder.set_bin_type_copies(0, 2).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 2).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let effort_increases = Rc::new(Cell::new(0));
    let effort_increases_callback = effort_increases.clone();
    let parameters = SequentialValueCorrectionParameters {
        iterations: 10,
        minimum_fill_rate_spread: 0.001,
        increase_subproblem_effort: Some(Rc::new(move || {
            effort_increases_callback.set(effort_increases_callback.get() + 1);
            true
        })),
        ..Default::default()
    };
    let output = sequential_value_correction_with_solver(
        &instance,
        &FixedBoundSolver {
            proven_optimal: true,
        },
        &parameters,
    )
    .unwrap();
    assert!(output.best().feasible() && output.best().full());
    assert_eq!(effort_increases.get(), 0);
    assert_eq!(output.number_of_iterations, 0);
}

#[test]
fn maximum_number_of_iterations_stops_the_search() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 4).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let parameters = SequentialValueCorrectionParameters {
        maximum_number_of_iterations: 3,
        iterations: 100,
        ..Default::default()
    };
    let output = sequential_value_correction_output(&instance, &parameters).unwrap();
    assert_eq!(output.number_of_iterations, 3);
    assert!(output.best().feasible() && output.best().full());
}

#[test]
fn it_records_patterns_and_solutions() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::VariableSizedBinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_cost(0, 1.0).unwrap();
    builder.set_bin_type_copies(0, 3).unwrap();
    builder.add_item_type(6, 6, true).unwrap();
    builder.set_item_type_copies(0, 3).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let parameters = SequentialValueCorrectionParameters {
        maximum_number_of_iterations: 3,
        ..Default::default()
    };
    let output = sequential_value_correction_output(&instance, &parameters).unwrap();
    assert!(output.best().feasible() && output.best().full());
    assert!(output.number_of_iterations <= 3);
    assert!(!output.all_patterns.is_empty());
    for pattern in &output.all_patterns {
        // The recorded patterns are single bins of the original instance,
        // not complete solutions: for the non-Knapsack objectives their
        // copies_min isn't met, so they are not "feasible" solutions.
        assert_eq!(pattern.number_of_different_bins(), 1);
        assert!(pattern.number_of_items() > 0);
    }
}

#[test]
fn new_solution_callback_via_legacy_entry_point() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let seen = Rc::new(RefCell::new(Vec::<i64>::new()));
    let seen_callback = seen.clone();
    let parameters = SequentialValueCorrectionParameters {
        new_solution_callback: Some(Rc::new(move |solution: &guillotine::Solution| {
            seen_callback.borrow_mut().push(solution.number_of_bins());
        })),
        ..Default::default()
    };
    let solution = sequential_value_correction(&instance, &parameters).unwrap();
    assert!(solution.full());
    assert!(!seen.borrow().is_empty());
}

/// The upstream profit initialization / bin type restriction parameters must
/// not prevent finding the reference solutions.
#[test]
fn parameter_variants_match_reference() {
    let instance_names = [
        "bin_packing_perfect_pairs",
        "variable_sized_bin_packing_mandatory_bins",
        "knapsack_3nvo",
    ];
    let variants = [
        SequentialValueCorrectionParameters {
            restrict_bin_types: false,
            scarce_item_types_profit_factor_exponent: 0.0,
            ..SequentialValueCorrectionParameters::default()
        },
        SequentialValueCorrectionParameters {
            initial_profit_relative_space_factor: 0.5,
            ..SequentialValueCorrectionParameters::default()
        },
        SequentialValueCorrectionParameters {
            scarce_item_types_profit_factor_exponent: 2.0,
            initial_profit_relative_space_factor: 1.0,
            ..SequentialValueCorrectionParameters::default()
        },
        SequentialValueCorrectionParameters {
            minimum_fill_rate_spread: 0.001,
            ..SequentialValueCorrectionParameters::default()
        },
    ];

    for name in instance_names {
        let directory = tests_directory().join(name);
        let instance = read_instance(&directory);
        let reference = read_reference(&instance, &directory);
        for (variant_id, parameters) in variants.iter().enumerate() {
            let output = sequential_value_correction_output(&instance, parameters)
                .unwrap_or_else(|error| panic!("{} v{}: {}", name, variant_id, error));
            let solution = output.best();
            assert!(solution.feasible(), "{} v{}: infeasible", name, variant_id);
            if instance.objective() != Objective::Knapsack {
                assert!(solution.full(), "{} v{}: not full", name, variant_id);
            }
            assert!(
                !solution.worse_than(&reference),
                "{} v{}: worse than the reference",
                name,
                variant_id
            );
        }
    }
}

#[test]
fn returns_an_error_when_no_solution_fits() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(20, 20, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();
    assert!(sequential_value_correction(
        &instance,
        &SequentialValueCorrectionParameters::default()
    )
    .is_err());
}
