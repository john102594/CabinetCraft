//! Output and solution-pool tests.

use guillotine::{
    build_guillotine_solution, CutOrientation, Instance, InstanceBuilder, ItemPlacement, Objective,
    Output, Solution, SolutionBuilder, SolutionPool,
};

fn placement(item_type_id: i32, l: i64, r: i64, b: i64, t: i64) -> ItemPlacement {
    ItemPlacement {
        item_type_id,
        l,
        r,
        b,
        t,
    }
}

fn bin_solution<'a>(instance: &'a Instance, placements: &[ItemPlacement]) -> Solution<'a> {
    build_guillotine_solution(instance, 0, placements)
}

fn solution_from_bins<'a>(instance: &'a Instance, bins: &[Solution<'a>]) -> Solution<'a> {
    let mut solution = Solution::new(instance);
    for bin in bins {
        solution.append_bin(bin, 0, 1);
    }
    solution
}

fn bin_packing_instance() -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.set_bin_type_copies(0, 5).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_item_type_copies(0, 5).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    builder.build().unwrap()
}

#[test]
fn pool_orders_by_number_of_bins() {
    let instance = bin_packing_instance();

    let full_bin = bin_solution(
        &instance,
        &[
            placement(0, 0, 5, 0, 5),
            placement(0, 5, 10, 0, 5),
            placement(0, 0, 5, 5, 10),
            placement(0, 5, 10, 5, 10),
        ],
    );
    let single = bin_solution(&instance, &[placement(0, 0, 5, 0, 5)]);
    let pair = bin_solution(
        &instance,
        &[placement(0, 0, 5, 0, 5), placement(0, 5, 10, 0, 5)],
    );

    let good = solution_from_bins(&instance, &[full_bin, single.clone()]);
    let bad = solution_from_bins(&instance, &[pair.clone(), pair, single]);
    assert_eq!(good.number_of_bins(), 2);
    assert_eq!(bad.number_of_bins(), 3);
    assert!(good.feasible() && bad.feasible());

    let mut pool = SolutionPool::new(&instance, 2);
    assert_eq!(pool.add(bad, "bad"), 1);
    assert_eq!(pool.add(good, "good"), 1);
    assert_eq!(pool.best().number_of_bins(), 2);
    assert_eq!(pool.worst().number_of_bins(), 3);
    assert_eq!(pool.best_label(), "good");

    // A duplicate of the best solution is not added.
    let duplicate = pool.best().clone();
    assert_eq!(pool.add(duplicate, "duplicate"), -1);
    assert_eq!(pool.solutions().len(), 2);
}

#[test]
fn pool_orders_knapsack_by_profit() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Knapsack);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_profit(0, 10.0).unwrap();
    builder.add_item_type(10, 10, true).unwrap();
    builder.set_item_type_profit(1, 5.0).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let high = bin_solution(&instance, &[placement(0, 0, 10, 0, 10)]);
    let low = bin_solution(&instance, &[placement(1, 0, 10, 0, 10)]);

    let mut pool = SolutionPool::new(&instance, 2);
    pool.add(low, "low");
    pool.add(high, "high");
    assert!((pool.best().profit() - 10.0).abs() < 1e-9);
}

#[test]
fn proven_optimal_bin_packing() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    builder.set_first_stage_orientation(CutOrientation::Vertical);
    let instance = builder.build().unwrap();

    let mut solution_builder = SolutionBuilder::new(&instance);
    solution_builder
        .add_bin(0, 1, CutOrientation::Vertical)
        .unwrap();
    solution_builder.add_node(1, 5).unwrap();
    solution_builder.add_node(2, 5).unwrap();
    solution_builder.set_last_node_item(0).unwrap();
    let solution = solution_builder.build().unwrap();

    let mut output = Output::new(&instance);
    output.solution_pool.add(solution, "one");
    output.bin_packing_bound = 1;
    assert!(output.is_proven_optimal());

    output.bin_packing_bound = 2;
    assert!(!output.is_proven_optimal());
}

#[test]
fn update_bounds_tightens() {
    let instance = bin_packing_instance();
    let mut output = Output::new(&instance);
    output.bin_packing_bound = 2;

    let mut other = Output::new(&instance);
    other.bin_packing_bound = 3;
    output.update_bounds(&other);
    assert_eq!(output.bin_packing_bound, 3);

    other.bin_packing_bound = 1;
    output.update_bounds(&other);
    assert_eq!(output.bin_packing_bound, 3);
}

#[test]
fn write_json_output_alias_writes_the_summary() {
    let mut builder = guillotine::InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    let output = guillotine::Output::new(&instance);
    let path = std::env::temp_dir().join(format!(
        "guillotine-output-alias-{}.json",
        std::process::id()
    ));
    output.write_json_output(&path).unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("\"Solution\""));
    assert!(content.contains("BinPackingBound"));
    assert!(content.contains("NumberOfItems"));
    let value: serde_json::Value = serde_json::from_str(&content).unwrap();
    let object = value.as_object().unwrap();
    let mut keys: Vec<&str> = object.keys().map(|key| key.as_str()).collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "BinPackingBound",
            "IsProvenInfeasible",
            "KnapsackBound",
            "Layout",
            "OpenDimensionXBound",
            "OpenDimensionYBound",
            "Solution",
            "Time",
            "VariableSizedBinPackingBound",
        ]
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn format_prints_the_bounds() {
    let mut builder = guillotine::InstanceBuilder::new();
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    let mut output = guillotine::Output::new(&instance);
    output.bin_packing_bound = 1;
    let text = output.format(1);
    assert!(text.contains("Time (s):"));
    assert!(text.contains("Primal bound:"));
    assert!(text.contains("Dual bound:"));
    assert!(text.contains("Gap:"));
    assert!(output.format(0).is_empty());
}
