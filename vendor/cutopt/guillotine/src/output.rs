//! Output and solution pool shared by the algorithms.
//!
//! Port of the `rectangleguillotine::Output` structure and of
//! `packingsolver::SolutionPool`.

use crate::instance::Instance;
use crate::solution::Solution;
use serde_json::json;

use crate::types::{
    equal_cost, equal_profit, strictly_greater_profit, strictly_lesser_cost, BinPos, Counter,
    Length, Objective, Profit,
};

impl Solution<'_> {
    /// `true` iff `self` is strictly worse than `other`.
    ///
    /// Mirrors `Solution::operator<`: the pool orders solutions by putting the
    /// best one first, with `a < b` meaning "a is worse than b".
    pub fn worse_than(&self, other: &Solution) -> bool {
        if !other.feasible() {
            return false;
        }
        if !self.feasible() {
            return true;
        }
        match self.instance().objective() {
            Objective::BinPacking => other.number_of_bins() < self.number_of_bins(),
            Objective::BinPackingWithLeftovers => {
                if self.instance().parameters().leftover_rules.is_some() {
                    // Custom shop rules: first compare the whole unused area
                    // (so an extra sheet is never rewarded), then prefer the
                    // solution whose reusable rectangles score higher.
                    if other.full_waste() != self.full_waste() {
                        other.full_waste() < self.full_waste()
                    } else {
                        other.leftover_reuse_score() > self.leftover_reuse_score()
                    }
                } else if other.waste() != self.waste() {
                    other.waste() < self.waste()
                } else {
                    other.second_leftover_value() > self.second_leftover_value()
                }
            }
            Objective::OpenDimensionX => other.width() < self.width(),
            Objective::OpenDimensionY => other.height() < self.height(),
            Objective::BinPackingCuttingCost => other.cutting_cost() < self.cutting_cost(),
            Objective::Knapsack | Objective::Feasibility => {
                strictly_greater_profit(other.profit(), self.profit())
            }
            Objective::VariableSizedBinPacking => strictly_lesser_cost(other.cost(), self.cost()),
            Objective::VariableSizedBinPackingWithLeftovers => {
                strictly_lesser_cost(other.net_cost(), self.net_cost())
            }
            _ => false,
        }
    }
}

/// A pool of the best solutions found by an algorithm.
#[derive(Clone)]
pub struct SolutionPool<'a> {
    size_max: Counter,
    solutions: Vec<(Solution<'a>, String)>,
}

impl<'a> SolutionPool<'a> {
    /// Create a pool seeded with the empty solution.
    pub fn new(instance: &'a Instance, size_max: Counter) -> Self {
        let mut pool = SolutionPool {
            size_max,
            solutions: Vec::new(),
        };
        pool.solutions
            .push((Solution::new(instance), String::new()));
        pool
    }

    pub fn best(&self) -> &Solution<'a> {
        &self.solutions[0].0
    }

    pub fn best_label(&self) -> &str {
        &self.solutions[0].1
    }

    pub fn worst(&self) -> &Solution<'a> {
        &self.solutions[self.solutions.len() - 1].0
    }

    pub fn solutions(&self) -> &[(Solution<'a>, String)] {
        &self.solutions
    }

    /// Add a solution to the pool.
    ///
    /// Returns `-1` if it is not added, `1` if it is the new best, `0`
    /// otherwise.
    pub fn add(&mut self, solution: Solution<'a>, label: &str) -> i32 {
        if self.solutions.len() as Counter >= self.size_max && !self.worst().worse_than(&solution) {
            return -1;
        }

        let position = self.position(&solution);
        if position.is_none() {
            return -1;
        }
        let position = position.unwrap();
        self.solutions
            .insert(position, (solution, label.to_string()));
        if self.solutions.len() as Counter > self.size_max {
            self.solutions.pop();
        }
        if position == 0 {
            1
        } else {
            0
        }
    }

    /// Replace the best solution by an equivalent one with the same value.
    pub fn replace_best(&mut self, solution: Solution<'a>, label: &str) -> bool {
        if solution.worse_than(self.best()) || self.best().worse_than(&solution) {
            return false;
        }
        self.solutions[0] = (solution, label.to_string());
        true
    }

    /// `None` if an equivalent entry already exists; otherwise the insertion
    /// position keeping the best solution first.
    fn position(&self, solution: &Solution<'a>) -> Option<usize> {
        let mut position = 0;
        while position < self.solutions.len() {
            let existing = &self.solutions[position].0;
            if solution.worse_than(existing) {
                position += 1;
                continue;
            }
            if existing.worse_than(solution) {
                return Some(position);
            }
            for item_type_id in 0..existing.instance().number_of_item_types() {
                let copies = solution.item_copies(item_type_id);
                let existing_copies = existing.item_copies(item_type_id);
                if copies != existing_copies {
                    return if copies < existing_copies {
                        Some(position)
                    } else {
                        None
                    };
                }
            }
            return None;
        }
        Some(position)
    }
}

/// Output of the optimization algorithms.
pub struct Output<'a> {
    pub solution_pool: SolutionPool<'a>,
    pub time: f64,
    pub knapsack_bound: Profit,
    pub bin_packing_bound: BinPos,
    pub variable_sized_bin_packing_bound: Profit,
    pub cutting_cost_bound: Profit,
    pub open_dimension_x_bound: Length,
    pub open_dimension_y_bound: Length,
    pub is_proven_infeasible: bool,
}

impl<'a> Output<'a> {
    /// Formatted output summary (time, infeasibility flag and bounds).
    pub fn format(&self, verbosity_level: i32) -> String {
        if verbosity_level < 1 {
            return String::new();
        }
        let width = 23;
        let mut output = format!("{:<width$}{}\n", "Time (s): ", self.time);
        output.push_str(&format!(
            "{:<width$}{}\n",
            "Is proven infeasible: ", self.is_proven_infeasible
        ));
        let best = self.solution_pool.best();
        let bounds = match best.instance().objective() {
            crate::types::Objective::Knapsack => Some((best.profit(), self.knapsack_bound)),
            crate::types::Objective::BinPacking => {
                Some((best.number_of_bins() as f64, self.bin_packing_bound as f64))
            }
            crate::types::Objective::VariableSizedBinPacking
            | crate::types::Objective::VariableSizedBinPackingWithLeftovers => {
                Some((best.cost(), self.variable_sized_bin_packing_bound))
            }
            crate::types::Objective::OpenDimensionX => {
                Some((best.width() as f64, self.open_dimension_x_bound as f64))
            }
            crate::types::Objective::OpenDimensionY => {
                Some((best.height() as f64, self.open_dimension_y_bound as f64))
            }
            _ => None,
        };
        if let Some((primal_bound, dual_bound)) = bounds {
            output.push_str(&format!(
                "{:<width$}{}\n{:<width$}{}\n",
                "Primal bound: ", primal_bound, "Dual bound: ", dual_bound
            ));
            let gap = if primal_bound != 0.0 {
                100.0 * (primal_bound - dual_bound).abs() / primal_bound.abs()
            } else if dual_bound != 0.0 {
                100.0
            } else {
                0.0
            };
            output.push_str(&format!("{:<width$}{}%\n", "Gap: ", gap));
        }
        output
    }

    /// JSON summary of the best solution and the bounds, matching the
    /// upstream `{"Solution": ..., "Time": ..., <bounds>}` structure.
    pub fn to_json(&self) -> serde_json::Value {
        let mut object = serde_json::Map::new();
        object.insert("Solution".to_string(), self.solution_pool.best().to_json());
        // Full cut tree for external visualizers / API clients.  Kept
        // alongside the certificate CSV; it is the JSON counterpart of it.
        object.insert(
            "Layout".to_string(),
            self.solution_pool.best().to_layout_json(),
        );
        object.insert("Time".to_string(), json!(self.time));
        object.insert("BinPackingBound".to_string(), json!(self.bin_packing_bound));
        object.insert("KnapsackBound".to_string(), json!(self.knapsack_bound));
        object.insert(
            "VariableSizedBinPackingBound".to_string(),
            json!(self.variable_sized_bin_packing_bound),
        );
        object.insert(
            "OpenDimensionXBound".to_string(),
            json!(self.open_dimension_x_bound),
        );
        object.insert(
            "OpenDimensionYBound".to_string(),
            json!(self.open_dimension_y_bound),
        );
        object.insert(
            "IsProvenInfeasible".to_string(),
            json!(self.is_proven_infeasible),
        );
        serde_json::Value::Object(object)
    }

    /// Write the JSON summary (upstream name).
    pub fn write_json_output(&self, path: impl AsRef<std::path::Path>) -> crate::error::Result<()> {
        self.write_json_file(path)
    }

    /// Write the JSON summary.
    pub fn write_json_file(&self, path: impl AsRef<std::path::Path>) -> crate::error::Result<()> {
        let content = serde_json::to_string_pretty(&self.to_json())
            .map_err(|error| crate::error::Error::invalid(error.to_string()))?;
        std::fs::write(path, content).map_err(|error| crate::error::Error::Io {
            path: None,
            source: error,
        })
    }

    pub fn new(instance: &'a Instance) -> Self {
        Output {
            solution_pool: SolutionPool::new(instance, 1),
            time: 0.0,
            knapsack_bound: f64::INFINITY,
            bin_packing_bound: 0,
            variable_sized_bin_packing_bound: 0.0,
            cutting_cost_bound: 0.0,
            open_dimension_x_bound: 0,
            open_dimension_y_bound: 0,
            is_proven_infeasible: false,
        }
    }

    /// `true` iff the current bounds prove the best solution optimal.
    pub fn is_proven_optimal(&self) -> bool {
        if self.is_proven_infeasible {
            return true;
        }
        let instance = self.solution_pool.best().instance();
        match instance.objective() {
            Objective::Knapsack => {
                if self.knapsack_bound < instance.knapsack_cutoff() {
                    return true;
                }
                self.solution_pool.best().feasible()
                    && (equal_profit(self.knapsack_bound, self.solution_pool.best().profit())
                        || self.solution_pool.best().profit() >= instance.knapsack_goal())
            }
            Objective::BinPacking => {
                self.solution_pool.best().feasible()
                    && self.bin_packing_bound == self.solution_pool.best().number_of_bins()
            }
            Objective::VariableSizedBinPacking => {
                self.solution_pool.best().feasible()
                    && equal_cost(
                        self.variable_sized_bin_packing_bound,
                        self.solution_pool.best().cost(),
                    )
            }
            Objective::VariableSizedBinPackingWithLeftovers => false,
            Objective::OpenDimensionX => {
                self.solution_pool.best().feasible()
                    && self.open_dimension_x_bound == self.solution_pool.best().width()
            }
            Objective::OpenDimensionY => {
                self.solution_pool.best().feasible()
                    && self.open_dimension_y_bound == self.solution_pool.best().height()
            }
            Objective::Feasibility => self.solution_pool.best().feasible(),
            _ => false,
        }
    }

    /// Tighten the bounds with the ones of another output.
    pub fn update_bounds(&mut self, output: &Output) {
        if output.is_proven_infeasible {
            self.is_proven_infeasible = true;
        }
        match self.solution_pool.best().instance().objective() {
            Objective::Knapsack => {
                self.knapsack_bound = self.knapsack_bound.min(output.knapsack_bound);
            }
            Objective::BinPacking => {
                self.bin_packing_bound = self.bin_packing_bound.max(output.bin_packing_bound);
            }
            Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers => {
                self.variable_sized_bin_packing_bound = self
                    .variable_sized_bin_packing_bound
                    .max(output.variable_sized_bin_packing_bound);
            }
            Objective::OpenDimensionX => {
                self.open_dimension_x_bound = self
                    .open_dimension_x_bound
                    .max(output.open_dimension_x_bound);
            }
            Objective::OpenDimensionY => {
                self.open_dimension_y_bound = self
                    .open_dimension_y_bound
                    .max(output.open_dimension_y_bound);
            }
            _ => {}
        }
    }
}
