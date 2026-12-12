//! Algorithm formatter: messages, solution/bound reporting and JSON output.
//!
//! Port of `packingsolver/src/rectangleguillotine/algorithm_formatter.cpp` and
//! `include/packingsolver/rectangleguillotine/algorithm_formatter.hpp`
//! (commit `5a7de6c5`).
//!
//! The formatter is the single place where the optimization algorithms report
//! progress:
//!
//! * [`AlgorithmFormatter::start`] prints the header (verbosity level > 0) and
//!   stores the parameters in the JSON document (`write_json_output`).
//! * [`AlgorithmFormatter::print_header`] prints the columns of the objective.
//! * [`AlgorithmFormatter::update_solution`] adds a solution to the output's
//!   solution pool; when it becomes the new best, it prints a row, pushes an
//!   intermediary output to the JSON document, calls the `-o` style callback
//!   and stops the search if the new best solution is proven optimal.
//! * The `update_*_bound` methods tighten the bounds with the same
//!   intermediary JSON/callback/stop behavior.
//! * [`AlgorithmFormatter::end`] stores the final output in the JSON document
//!   and prints the final statistics and solution.
//!
//! # Deviations from upstream
//!
//! * **Messages.** Upstream writes through an `optimizationtools::ComposeStream`
//!   (stdout and/or log files). The port has no logging layer: messages go to
//!   stdout when `OptimizeParameters::verbosity_level > 0`.
//! * **Timer.** Upstream reads the timer from
//!   `optimizationtools::Parameters::timer`. The formatter owns the start
//!   instant and reads `OptimizeParameters::time_limit` instead; algorithms get
//!   the remaining time when they are started, which is equivalent for the
//!   sequential dispatcher of [`crate::optimize::optimize`].
//! * **Concurrency.** Upstream guards the output with a `std::mutex` because the
//!   algorithms run in parallel. [`crate::optimize::optimize`] runs them
//!   sequentially (see its module documentation), so no mutex is needed; the
//!   shared end flag stays an [`AtomicBool`] so that an algorithm spawning
//!   threads can still stop early.
//! * **Constructor.** Upstream sets the end flag when the initial output is
//!   already proven optimal. A fresh [`Output`] contains the empty solution,
//!   which trivially satisfies `is_proven_optimal()` for most objectives; the
//!   port therefore starts with the end flag unset and performs the same check
//!   after each update, which is the behavior the upstream searches rely on.
//! * **JSON output path.** Upstream's `main` installs a `new_solution_callback`
//!   writing `output.write_json_output(-o path)`. The formatter can replicate
//!   it through `OptimizeParameters::output_json_path`; the JSON document keeps
//!   the upstream layout `{"Parameters": ..., "IntermediaryOutputs": [...],
//!   "Output": ...}`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::optimize::OptimizeParameters;
use crate::output::Output;
use crate::solution::Solution;
use crate::types::{BinPos, Length, Objective, Profit};

/// Formatter of the optimization algorithms.
///
/// The `'a` lifetime is the lifetime of the instance borrowed by the output and
/// its solutions; `'p` is the lifetime of the [`OptimizeParameters`].
pub struct AlgorithmFormatter<'a, 'p> {
    /// Instance being solved.
    instance: &'a Instance,
    /// Parameters of the optimization.
    parameters: &'p OptimizeParameters,
    /// Output being filled (solution pool, bounds, infeasibility flag).
    output: Output<'a>,
    /// Start instant of the optimization (upstream `parameters.timer`).
    start: Instant,
    /// Set to `true` when the algorithms need to stop.
    end: AtomicBool,
    /// JSON document (upstream `output_.json`).
    json: serde_json::Map<String, serde_json::Value>,
}

impl<'a, 'p> AlgorithmFormatter<'a, 'p> {
    /// Create a formatter for `output`.
    pub fn new(
        instance: &'a Instance,
        parameters: &'p OptimizeParameters,
        output: Output<'a>,
    ) -> Self {
        AlgorithmFormatter {
            instance,
            parameters,
            output,
            start: Instant::now(),
            end: AtomicBool::new(false),
            json: serde_json::Map::new(),
        }
    }

    /// Instance being solved.
    pub fn instance(&self) -> &'a Instance {
        self.instance
    }

    /// Optimization parameters.
    pub fn parameters(&self) -> &'p OptimizeParameters {
        self.parameters
    }

    /// Output being filled.
    pub fn output(&self) -> &Output<'a> {
        &self.output
    }

    /// Mutable access to the output, for the post-processes that replace the
    /// best solution in place (see `replace_best`).
    pub fn output_mut(&mut self) -> &mut Output<'a> {
        &mut self.output
    }

    /// Consume the formatter and return the output.
    pub fn into_output(self) -> Output<'a> {
        self.output
    }

    /// Shared end flag (upstream `end_boolean()`).
    pub fn end_boolean(&self) -> &AtomicBool {
        &self.end
    }

    /// Elapsed time since the creation of the formatter, in seconds.
    pub fn elapsed_time(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Remaining time before the time limit, in seconds.
    pub fn remaining_time(&self) -> f64 {
        if self.parameters.time_limit.is_finite() {
            (self.parameters.time_limit - self.elapsed_time()).max(0.0)
        } else {
            f64::INFINITY
        }
    }

    /// `true` iff the time limit is reached.
    pub fn time_is_up(&self) -> bool {
        self.parameters.time_limit.is_finite() && self.elapsed_time() >= self.parameters.time_limit
    }

    /// `true` iff the algorithms must stop: either the end flag is set (proven
    /// optimality/infeasibility) or the time limit is reached.
    pub fn needs_to_end(&self) -> bool {
        self.end.load(Ordering::Relaxed) || self.time_is_up()
    }

    /// Profit of the best solution found so far, which may be read by other
    /// threads (upstream `best_solution_profit`).
    pub fn best_solution_profit(&self) -> Profit {
        self.output.solution_pool.best().profit()
    }

    /// Print the header (upstream `start`).
    pub fn start(&mut self) {
        if self.parameters.write_json_output {
            self.json
                .insert("Parameters".to_string(), self.parameters.to_json());
        }

        if self.parameters.verbosity_level == 0 {
            return;
        }
        println!("=================================");
        println!("          PackingSolver          ");
        println!("=================================");
        println!();
        println!("Problem type");
        println!("------------");
        println!("RectangleGuillotine");
        println!();
        println!("Instance");
        println!("--------");
        print!(
            "{}",
            self.output
                .solution_pool
                .best()
                .instance()
                .format(self.parameters.verbosity_level)
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// Print the columns of the objective (upstream `print_header`).
    pub fn print_header(&mut self) {
        if self.parameters.verbosity_level == 0 {
            return;
        }
        println!();
        match self.instance.objective() {
            Objective::BinPacking => {
                println!(
                    "{:>12}{:>8}{:>16}{:>32}",
                    "Time", "Bins", "Full waste (%)", "Comment"
                );
                println!(
                    "{:>12}{:>8}{:>16}{:>32}",
                    "----", "----", "--------------", "-------"
                );
            }
            Objective::BinPackingWithLeftovers => {
                println!(
                    "{:>12}{:>12}{:>12}{:>12}{:>32}",
                    "Time", "# bins", "Waste", "Waste (%)", "Comment"
                );
                println!(
                    "{:>12}{:>12}{:>12}{:>12}{:>32}",
                    "----", "------", "-----", "---------", "-------"
                );
            }
            Objective::BinPackingCuttingCost => {
                println!(
                    "{:>12}{:>8}{:>14}{:>32}",
                    "Time", "Bins", "Cutting cost", "Comment"
                );
                println!(
                    "{:>12}{:>8}{:>14}{:>32}",
                    "----", "----", "------------", "-------"
                );
            }
            Objective::OpenDimensionX => {
                println!("{:>12}{:>12}{:>32}", "Time", "X", "Comment");
                println!("{:>12}{:>12}{:>32}", "----", "-", "-------");
            }
            Objective::OpenDimensionY => {
                println!("{:>12}{:>12}{:>32}", "Time", "Y", "Comment");
                println!("{:>12}{:>12}{:>32}", "----", "-", "-------");
            }
            Objective::Knapsack | Objective::Feasibility => {
                println!(
                    "{:>12}{:>14}{:>10}{:>32}",
                    "Time", "Profit", "# items", "Comment"
                );
                println!(
                    "{:>12}{:>14}{:>10}{:>32}",
                    "----", "------", "-------", "-------"
                );
            }
            Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost => {
                println!(
                    "{:>12}{:>14}{:>8}{:>16}{:>32}",
                    "Time", "Cost", "# bins", "Full waste (%)", "Comment"
                );
                println!(
                    "{:>12}{:>14}{:>8}{:>16}{:>32}",
                    "----", "----", "------", "--------------", "-------"
                );
            }
            objective => {
                eprintln!(
                    "algorithm_formatter: problem type 'RectangleGuillotine' does not support objective \"{}\"",
                    objective
                );
            }
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// Print the current state of the output (upstream `print`).
    pub fn print(&mut self, comment: &str) {
        if self.parameters.verbosity_level == 0 {
            return;
        }
        let time = self.output.time;
        let best = self.output.solution_pool.best();
        match self.instance.objective() {
            Objective::BinPacking => {
                println!(
                    "{:>12.3}{:>8}{:>16.2}{:>32}",
                    time,
                    best.number_of_bins(),
                    100.0 * best.full_waste_percentage(),
                    comment
                );
            }
            Objective::BinPackingWithLeftovers => {
                println!(
                    "{:>12.3}{:>12}{:>12}{:>12.2}{:>32}",
                    time,
                    best.number_of_bins(),
                    best.waste(),
                    100.0 * best.waste_percentage(),
                    comment
                );
            }
            Objective::BinPackingCuttingCost => {
                println!(
                    "{:>12.3}{:>8}{:>14}{:>32}",
                    time,
                    best.number_of_bins(),
                    best.cutting_cost(),
                    comment
                );
            }
            Objective::OpenDimensionX => {
                println!("{:>12.3}{:>12}{:>32}", time, best.width(), comment);
            }
            Objective::OpenDimensionY => {
                println!("{:>12.3}{:>12}{:>32}", time, best.height(), comment);
            }
            Objective::Knapsack | Objective::Feasibility => {
                println!(
                    "{:>12.3}{:>14}{:>10}{:>32}",
                    time,
                    best.profit(),
                    best.number_of_items(),
                    comment
                );
            }
            Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost => {
                println!(
                    "{:>12.3}{:>14}{:>8}{:>16.2}{:>32}",
                    time,
                    best.cost(),
                    best.number_of_bins(),
                    100.0 * best.full_waste_percentage(),
                    comment
                );
            }
            objective => {
                eprintln!(
                    "algorithm_formatter: problem type 'RectangleGuillotine' does not support objective \"{}\"",
                    objective
                );
            }
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// Update the solution pool with `solution` (upstream `update_solution`).
    ///
    /// When it becomes the new best solution, print it, record an intermediary
    /// output, call the new-solution callback and stop the search if the
    /// solution is proven optimal.
    pub fn update_solution(&mut self, solution: &Solution<'a>, label: &str) {
        self.output.time = self.elapsed_time();
        let new_best = self.output.solution_pool.add(solution.clone(), label);
        if new_best != 1 {
            return;
        }
        self.print(label);
        self.push_intermediary_output();
        self.call_new_solution_callback();
        if self.output.is_proven_optimal() {
            self.end.store(true, Ordering::Relaxed);
        }
    }

    /// Mark the instance as proven infeasible (upstream
    /// `update_is_proven_infeasible`).
    pub fn update_is_proven_infeasible(&mut self) {
        if self.output.is_proven_infeasible {
            return;
        }
        self.output.is_proven_infeasible = true;
        self.push_intermediary_output();
        self.call_new_solution_callback();
        self.end.store(true, Ordering::Relaxed);
    }

    /// Update the knapsack bound (upstream `update_knapsack_bound`).
    pub fn update_knapsack_bound(&mut self, profit: Profit) {
        if profit < self.output.knapsack_bound {
            self.output.knapsack_bound = profit;
            self.push_intermediary_output();
            self.call_new_solution_callback();
            if self.output.is_proven_optimal() {
                self.end.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Update the bin packing bound (upstream `update_bin_packing_bound`).
    pub fn update_bin_packing_bound(&mut self, number_of_bins: BinPos) {
        if number_of_bins <= self.output.bin_packing_bound {
            return;
        }
        self.output.bin_packing_bound = number_of_bins;
        // A proven bound above the number of bins actually available means no
        // feasible solution exists.
        if self.output.bin_packing_bound > self.instance.number_of_bins() {
            self.output.is_proven_infeasible = true;
        }
        self.push_intermediary_output();
        self.call_new_solution_callback();
        if self.output.is_proven_optimal() {
            self.end.store(true, Ordering::Relaxed);
        }
    }

    /// Update the cutting cost bound, for the
    /// `VariableSizedBinPackingCuttingCost` objective (upstream
    /// `update_cutting_cost_bound`).
    pub fn update_cutting_cost_bound(&mut self, cutting_cost: Profit) {
        if cutting_cost > self.output.cutting_cost_bound {
            self.output.cutting_cost_bound = cutting_cost;
            self.push_intermediary_output();
            self.call_new_solution_callback();
            if self.output.is_proven_optimal() {
                self.end.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Update the variable-sized bin packing bound (upstream
    /// `update_variable_sized_bin_packing_bound`).
    pub fn update_variable_sized_bin_packing_bound(&mut self, cost: Profit) {
        if cost > self.output.variable_sized_bin_packing_bound {
            self.output.variable_sized_bin_packing_bound = cost;
            self.push_intermediary_output();
            self.call_new_solution_callback();
            if self.output.is_proven_optimal() {
                self.end.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Update the open dimension X bound (upstream
    /// `update_open_dimension_x_bound`).
    pub fn update_open_dimension_x_bound(&mut self, width: Length) {
        if width > self.output.open_dimension_x_bound {
            self.output.open_dimension_x_bound = width;
            self.push_intermediary_output();
            self.call_new_solution_callback();
            if self.output.is_proven_optimal() {
                self.end.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Update the open dimension Y bound (upstream
    /// `update_open_dimension_y_bound`).
    pub fn update_open_dimension_y_bound(&mut self, height: Length) {
        if height > self.output.open_dimension_y_bound {
            self.output.open_dimension_y_bound = height;
            self.push_intermediary_output();
            self.call_new_solution_callback();
            if self.output.is_proven_optimal() {
                self.end.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Tighten every applicable bound with the ones of `output` (upstream
    /// `update_bounds`).
    pub fn update_bounds(&mut self, output: &Output<'a>) {
        if output.is_proven_infeasible {
            self.update_is_proven_infeasible();
        }
        match self.instance.objective() {
            Objective::Knapsack => self.update_knapsack_bound(output.knapsack_bound),
            Objective::BinPacking => self.update_bin_packing_bound(output.bin_packing_bound),
            Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers => self
                .update_variable_sized_bin_packing_bound(output.variable_sized_bin_packing_bound),
            Objective::VariableSizedBinPackingCuttingCost => {
                // See `variable_sized_bin_packing_cutting_cost_bound`: the
                // cutting cost is the cost of the bins plus at least one
                // pattern cost.
                let bound = if self.instance.number_of_items() == 0
                    || self.instance.number_of_bin_types() == 0
                {
                    output.variable_sized_bin_packing_bound
                } else {
                    let mut pattern_cost_bound = self.instance.bin_type(0).pattern_cost;
                    for bin_type_id in 1..self.instance.number_of_bin_types() {
                        pattern_cost_bound = pattern_cost_bound
                            .min(self.instance.bin_type(bin_type_id).pattern_cost);
                    }
                    output.variable_sized_bin_packing_bound + pattern_cost_bound
                };
                self.update_cutting_cost_bound(bound);
            }
            Objective::OpenDimensionX => {
                self.update_open_dimension_x_bound(output.open_dimension_x_bound)
            }
            Objective::OpenDimensionY => {
                self.update_open_dimension_y_bound(output.open_dimension_y_bound)
            }
            _ => {}
        }
    }

    /// Finalize the output (upstream `end`).
    pub fn end(&mut self) {
        self.output.time = self.elapsed_time();
        if self.parameters.write_json_output {
            self.json
                .insert("Output".to_string(), self.output.to_json());
            if let Some(path) = &self.parameters.output_json_path {
                if let Err(error) = self.write_json_output(path) {
                    eprintln!("algorithm_formatter: cannot write \"{}\": {}", path, error);
                }
            }
        }
        if self.parameters.verbosity_level == 0 {
            return;
        }
        println!();
        println!("Final statistics");
        println!("----------------");
        print!("{}", self.output.format(self.parameters.verbosity_level));
        println!();
        println!("Solution");
        println!("--------");
        print!(
            "{}",
            self.output
                .solution_pool
                .best()
                .format(self.parameters.verbosity_level)
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// JSON document built so far, with the upstream layout
    /// (`Parameters`, `IntermediaryOutputs`, `Output`).
    pub fn json_document(&self) -> serde_json::Value {
        serde_json::Value::Object(self.json.clone())
    }

    /// Write the JSON document to `path`.
    pub fn write_json_output(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let content = serde_json::to_string_pretty(&self.json_document())
            .map_err(|error| Error::invalid(error.to_string()))?;
        std::fs::write(path, content).map_err(|error| Error::io(path.to_path_buf(), error))
    }

    /// Record an intermediary output and write it to the output path when
    /// requested (upstream `output_.json["IntermediaryOutputs"].push_back(...)`
    /// plus the `-o` file write of `main.cpp`).
    fn push_intermediary_output(&mut self) {
        if !self.parameters.write_json_output {
            return;
        }
        let value = self.output.to_json();
        let intermediary = self
            .json
            .entry("IntermediaryOutputs".to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let serde_json::Value::Array(values) = intermediary {
            values.push(value);
        }
        if let Some(path) = &self.parameters.output_json_path {
            if let Err(error) = self.write_json_output(path) {
                eprintln!("algorithm_formatter: cannot write \"{}\": {}", path, error);
            }
        }
    }

    /// Call the `new_solution_callback` parameter, if any.
    fn call_new_solution_callback(&mut self) {
        if let Some(callback) = &self.parameters.new_solution_callback {
            (callback.0)(&self.output);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CutOrientation, InstanceBuilder, Objective};

    fn bin_packing_instance() -> crate::Instance {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 4).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        builder.build().unwrap()
    }

    fn empty_parameters() -> OptimizeParameters {
        OptimizeParameters {
            verbosity_level: 0,
            ..Default::default()
        }
    }

    #[test]
    fn update_solution_and_bounds() {
        let instance = bin_packing_instance();
        let parameters = empty_parameters();
        let mut formatter = AlgorithmFormatter::new(&instance, &parameters, Output::new(&instance));

        // The seeded empty solution is the best one at the beginning.
        assert!(!formatter.end_boolean().load(Ordering::Relaxed));
        formatter.update_bin_packing_bound(2);
        assert_eq!(formatter.output().bin_packing_bound, 2);
        // A worse bound is ignored.
        formatter.update_bin_packing_bound(1);
        assert_eq!(formatter.output().bin_packing_bound, 2);

        // A feasible solution built by the greedy heuristic.
        let solution = crate::heuristic::optimize_greedy(&instance).unwrap();
        assert!(solution.feasible());
        formatter.update_solution(&solution, "unit-test");
        assert_eq!(formatter.output().solution_pool.best_label(), "unit-test");
    }

    #[test]
    fn json_document_matches_upstream_layout() {
        let instance = bin_packing_instance();
        let mut parameters = empty_parameters();
        parameters.write_json_output = true;
        parameters.verbosity_level = 0;
        let mut formatter = AlgorithmFormatter::new(&instance, &parameters, Output::new(&instance));
        formatter.start();
        formatter.update_bin_packing_bound(3);
        formatter.end();

        let json = formatter.json_document();
        assert!(json.get("Parameters").is_some());
        assert!(json.get("Output").is_some());
        let intermediary = json
            .get("IntermediaryOutputs")
            .and_then(|value| value.as_array())
            .unwrap();
        assert!(!intermediary.is_empty());
        assert_eq!(json["Output"]["BinPackingBound"].as_i64().unwrap(), 3);
    }

    #[test]
    fn end_flag_set_when_proven_optimal() {
        let instance = bin_packing_instance();
        let parameters = empty_parameters();
        let mut formatter = AlgorithmFormatter::new(&instance, &parameters, Output::new(&instance));

        // The greedy heuristic packs the four items in a single bin.
        let solution = crate::heuristic::optimize_greedy(&instance).unwrap();
        assert!(solution.feasible());
        formatter.update_bin_packing_bound(1);
        formatter.update_solution(&solution, "optimal");
        assert!(formatter.end_boolean().load(Ordering::Relaxed));
        assert!(formatter.output().is_proven_optimal());
    }

    #[test]
    fn infeasibility_stops_the_search() {
        let instance = bin_packing_instance();
        let parameters = empty_parameters();
        let mut formatter = AlgorithmFormatter::new(&instance, &parameters, Output::new(&instance));
        // A valid bound above the number of available bins proves infeasibility.
        formatter.update_bin_packing_bound(instance.number_of_bins() + 1);
        assert!(formatter.output().is_proven_infeasible);
        assert!(formatter.end_boolean().load(Ordering::Relaxed));
    }

    #[test]
    fn knapsack_bound_is_minimized() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Knapsack);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_item_type_copies(0, 100).unwrap();
        builder.set_item_type_profit(0, 1.0).unwrap();
        let instance = builder.build().unwrap();
        let parameters = empty_parameters();
        let mut formatter = AlgorithmFormatter::new(&instance, &parameters, Output::new(&instance));
        formatter.update_knapsack_bound(8.0);
        formatter.update_knapsack_bound(9.0);
        assert_eq!(formatter.output().knapsack_bound, 8.0);
        formatter.update_knapsack_bound(4.0);
        assert_eq!(formatter.output().knapsack_bound, 4.0);

        // The greedy knapsack heuristic packs four items (profit 4): with the
        // matching bound, the solution is proven optimal and the search stops.
        let solution = crate::heuristic::optimize_greedy(&instance).unwrap();
        formatter.update_solution(&solution, "optimal");
        assert!(formatter.output().is_proven_optimal());
        assert!(formatter.end_boolean().load(Ordering::Relaxed));
    }
}
