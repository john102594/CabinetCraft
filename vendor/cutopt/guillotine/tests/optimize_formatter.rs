//! Tests of the algorithm formatter and of the upstream algorithm dispatch.
//!
//! These complement `tests/optimize.rs`: they cover the JSON output
//! (`-o`/`IntermediaryOutputs`), the new-solution callback, and the upstream
//! automatic algorithm selection (which the historical `use_*` defaults do not
//! exercise), see `guillotine::optimize` module documentation.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use guillotine::optimize::{NewSolutionCallback, OptimizeParameters};
use guillotine::{optimize, CutOrientation, InstanceBuilder, Objective, OptimizationMode};

fn temporary_directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "guillotine-optimize-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn bin_packing_instance() -> guillotine::Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    builder.build().unwrap()
}

/// Parameters with every historical algorithm flag disabled, so that the
/// upstream automatic selection (`select_algorithms`) drives the dispatch.
fn upstream_parameters() -> OptimizeParameters {
    OptimizeParameters {
        use_tree_search: false,
        use_maximal_spaces: false,
        use_greedy: false,
        use_dp: false,
        use_lp: false,
        use_sequential_strips: false,
        use_svc: false,
        use_hypergraph: false,
        use_dichotomic_search: false,
        ..OptimizeParameters::default()
    }
}

#[test]
fn automatic_selection_finds_a_solution() {
    let instance = bin_packing_instance();
    let parameters = OptimizeParameters {
        time_limit: 2.0,
        ..upstream_parameters()
    };
    let output = optimize(&instance, &parameters).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
    assert_eq!(solution.number_of_bins(), 1);
}

#[test]
fn automatic_selection_is_deterministic() {
    let instance = bin_packing_instance();
    let parameters = OptimizeParameters {
        time_limit: 2.0,
        optimization_mode: OptimizationMode::NotAnytimeDeterministic,
        ..upstream_parameters()
    };
    let first = optimize(&instance, &parameters).unwrap();
    let second = optimize(&instance, &parameters).unwrap();
    assert_eq!(
        first.solution_pool.best().number_of_bins(),
        second.solution_pool.best().number_of_bins()
    );
    assert_eq!(first.bin_packing_bound, second.bin_packing_bound);
}

#[test]
fn json_output_contains_the_parameters_intermediary_outputs_and_output() {
    let instance = bin_packing_instance();
    let directory = temporary_directory("json");
    let path = directory.join("output.json");
    let parameters = OptimizeParameters {
        time_limit: 2.0,
        write_json_output: true,
        output_json_path: Some(path.to_string_lossy().to_string()),
        ..OptimizeParameters::default()
    };
    let output = optimize(&instance, &parameters).unwrap();
    assert!(output.solution_pool.best().feasible());

    let content = std::fs::read_to_string(&path).unwrap();
    let json: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert!(json.get("Parameters").is_some());
    assert!(json.get("Output").is_some());
    assert!(json["Output"]["BinPackingBound"].is_i64());
    let intermediary = json["IntermediaryOutputs"].as_array().unwrap();
    assert!(
        !intermediary.is_empty(),
        "the formatter must record intermediary outputs"
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn new_solution_callback_is_called() {
    let instance = bin_packing_instance();
    let counter = Arc::new(AtomicUsize::new(0));
    let callback_counter = Arc::clone(&counter);
    let callback = NewSolutionCallback::new(move |_output: &guillotine::Output| {
        callback_counter.fetch_add(1, Ordering::Relaxed);
    });
    let parameters = OptimizeParameters {
        time_limit: 2.0,
        new_solution_callback: Some(callback),
        ..OptimizeParameters::default()
    };
    let output = optimize(&instance, &parameters).unwrap();
    assert!(output.solution_pool.best().feasible());
    assert!(
        counter.load(Ordering::Relaxed) > 0,
        "the new-solution callback must be called at least once"
    );
}

#[test]
fn column_generation_strips_flag_runs_the_ported_algorithm() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 100).unwrap();
    builder.set_item_type_profit(0, 1.0).unwrap();
    let instance = builder.build().unwrap();

    let parameters = OptimizeParameters {
        time_limit: 2.0,
        use_column_generation_strips: true,
        ..upstream_parameters()
    };
    let output = optimize(&instance, &parameters).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(
        (solution.profit() - 4.0).abs() < 1e-9,
        "profit {}",
        solution.profit()
    );
    // The knapsack dual bound of the algorithm can be forwarded by the
    // formatter.
    assert!(output.knapsack_bound.is_finite());
}

#[test]
fn sequential_strips_flag_runs_the_ported_algorithm() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    let instance = builder.build().unwrap();

    let parameters = OptimizeParameters {
        time_limit: 2.0,
        use_sequential_strips_onedimensional: true,
        ..upstream_parameters()
    };
    let output = optimize(&instance, &parameters).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(solution.full());
}

#[test]
fn benders_decomposition_flag_runs_the_ported_algorithm() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 4).unwrap();
    let instance = builder.build().unwrap();

    let parameters = OptimizeParameters {
        time_limit: 2.0,
        use_benders_decomposition: true,
        ..upstream_parameters()
    };
    let output = optimize(&instance, &parameters).unwrap();
    assert!(output.solution_pool.best().feasible());
}

#[test]
fn verbose_formatter_output_does_not_panic() {
    let instance = bin_packing_instance();
    let parameters = OptimizeParameters {
        time_limit: 2.0,
        verbosity_level: 1,
        ..OptimizeParameters::default()
    };
    let output = optimize(&instance, &parameters).unwrap();
    assert!(output.solution_pool.best().feasible());
}

#[cfg(feature = "lp")]
#[test]
fn tree_search_hypergraph_flag_runs_the_ported_algorithm() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 100).unwrap();
    builder.set_item_type_profit(0, 1.0).unwrap();
    let instance = builder.build().unwrap();

    let parameters = OptimizeParameters {
        time_limit: 2.0,
        use_tree_search_hypergraph: true,
        ..upstream_parameters()
    };
    let output = optimize(&instance, &parameters).unwrap();
    let solution = output.solution_pool.best();
    assert!(solution.feasible());
    assert!(
        (solution.profit() - 4.0).abs() < 1e-9,
        "profit {}",
        solution.profit()
    );
}
