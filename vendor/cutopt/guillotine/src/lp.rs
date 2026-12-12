//! Linear-programming abstraction backed by HiGHS.
//!
//! Enabled with the `lp` feature. It is the base for the column-generation
//! and MILP algorithms of the module.

use std::ops::Bound;

use highs::{HighsModelStatus, RowProblem, Sense};

/// A variable of a [`LinearProgram`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LpVariable(usize);

impl LpVariable {
    pub fn index(self) -> usize {
        self.0
    }
}

/// Status of a solved linear program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LpStatus {
    Optimal,
    Infeasible,
    Unbounded,
    TimeLimit,
    Error,
}

/// Solution of a linear program.
#[derive(Clone, Debug)]
pub struct LpSolution {
    pub status: LpStatus,
    pub objective: f64,
    pub values: Vec<f64>,
    pub duals: Vec<f64>,
}

type Row = (f64, f64, Vec<(usize, f64)>);

/// A linear program built variable by variable.
#[derive(Clone, Debug, Default)]
pub struct LinearProgram {
    objectives: Vec<f64>,
    lower: Vec<f64>,
    upper: Vec<f64>,
    integer: Vec<bool>,
    rows: Vec<Row>,
}

impl LinearProgram {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a continuous variable with its objective coefficient and bounds.
    pub fn add_variable(&mut self, objective: f64, lower: f64, upper: f64) -> LpVariable {
        self.objectives.push(objective);
        self.lower.push(lower);
        self.upper.push(upper);
        self.integer.push(false);
        LpVariable(self.objectives.len() - 1)
    }

    /// Add an integer variable.
    pub fn add_integer_variable(&mut self, objective: f64, lower: f64, upper: f64) -> LpVariable {
        let variable = self.add_variable(objective, lower, upper);
        self.integer[variable.0] = true;
        variable
    }

    /// Add a row `lower <= sum(coeff * var) <= upper`.
    pub fn add_constraint(&mut self, coefficients: &[(LpVariable, f64)], lower: f64, upper: f64) {
        self.rows.push((
            lower,
            upper,
            coefficients
                .iter()
                .map(|(variable, coefficient)| (variable.0, *coefficient))
                .collect(),
        ));
    }

    pub fn number_of_variables(&self) -> usize {
        self.objectives.len()
    }

    /// Solve the program with HiGHS.
    pub fn solve(&self, maximize: bool, time_limit: Option<f64>) -> LpSolution {
        let mut problem = RowProblem::new();
        let columns: Vec<highs::Col> = (0..self.objectives.len())
            .map(|index| {
                let bounds = make_bounds(self.lower[index], self.upper[index]);
                if self.integer[index] {
                    problem.add_integer_column(self.objectives[index], bounds)
                } else {
                    problem.add_column(self.objectives[index], bounds)
                }
            })
            .collect();
        for (lower, upper, coefficients) in &self.rows {
            let factors: Vec<(highs::Col, f64)> = coefficients
                .iter()
                .map(|(index, coefficient)| (columns[*index], *coefficient))
                .collect();
            problem.add_row(make_bounds(*lower, *upper), factors);
        }

        let mut model = problem.optimise(if maximize {
            Sense::Maximise
        } else {
            Sense::Minimise
        });
        if let Some(time_limit) = time_limit {
            model.set_option("time_limit", time_limit);
        }
        let solved = model.solve();
        let status = match solved.status() {
            HighsModelStatus::Optimal => LpStatus::Optimal,
            HighsModelStatus::Infeasible => LpStatus::Infeasible,
            HighsModelStatus::Unbounded | HighsModelStatus::UnboundedOrInfeasible => {
                LpStatus::Unbounded
            }
            HighsModelStatus::ReachedTimeLimit => LpStatus::TimeLimit,
            _ => LpStatus::Error,
        };
        if status != LpStatus::Optimal {
            return LpSolution {
                status,
                objective: f64::NAN,
                values: Vec::new(),
                duals: Vec::new(),
            };
        }
        let objective = solved.objective_value();
        let solution = solved.get_solution();
        LpSolution {
            status,
            objective,
            values: solution.columns().to_vec(),
            duals: solution.dual_rows().to_vec(),
        }
    }
}

fn make_bounds(lower: f64, upper: f64) -> (Bound<f64>, Bound<f64>) {
    let lower_bound = if lower.is_finite() {
        Bound::Included(lower)
    } else {
        Bound::Unbounded
    };
    let upper_bound = if upper.is_finite() {
        Bound::Included(upper)
    } else {
        Bound::Unbounded
    };
    (lower_bound, upper_bound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_a_small_lp_with_duals() {
        let mut lp = LinearProgram::new();
        let x = lp.add_variable(1.0, 0.0, f64::INFINITY);
        let y = lp.add_variable(2.0, 0.0, f64::INFINITY);
        lp.add_constraint(&[(x, 1.0), (y, 1.0)], f64::NEG_INFINITY, 4.0);
        lp.add_constraint(&[(x, 1.0)], f64::NEG_INFINITY, 2.0);
        lp.add_constraint(&[(y, 1.0)], f64::NEG_INFINITY, 3.0);

        let solution = lp.solve(true, None);
        assert_eq!(solution.status, LpStatus::Optimal);
        assert!((solution.objective - 7.0).abs() < 1e-9);
        assert!((solution.values[0] - 1.0).abs() < 1e-9);
        assert!((solution.values[1] - 3.0).abs() < 1e-9);
        assert_eq!(solution.duals.len(), 3);
    }

    #[test]
    fn detects_infeasible_programs() {
        let mut lp = LinearProgram::new();
        let x = lp.add_variable(1.0, 0.0, f64::INFINITY);
        lp.add_constraint(&[(x, 1.0)], 5.0, 10.0);
        lp.add_constraint(&[(x, 1.0)], 0.0, 3.0);
        let solution = lp.solve(true, None);
        assert_eq!(solution.status, LpStatus::Infeasible);
    }
}
