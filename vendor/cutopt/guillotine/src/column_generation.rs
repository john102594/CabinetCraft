//! Port of the core of [`fontanf/columngenerationsolver`] to Rust.
//!
//! Upstream commit: `c2f2cedf1a4959fd95f0c14ad6f79178e18d2ce3`.
//!
//! The module keeps the upstream data model and contracts (`Column`, `Row`,
//! `Cut`, `BranchingDecision`, `PricingSolver`, `Model`, `Solution`,
//! `SolutionBuilder`, the content-based `ColumnHasher`, `Output` and
//! `Parameters`) and the two-phase column-generation loop with its cutting
//! plane wrapper. The linear master is solved through the HiGHS wrapper
//! already present in [`crate::lp`]; the upstream `LinearProgrammingSolver`
//! backends (CLP/CPLEX/Xpress/Knitro) are intentionally not ported.
//!
//! # Ported
//!
//! * `commons.hpp`: `VariableType`, `LinearTerm`, `Column`, `Row`, `Cut`,
//!   `BranchingDecision`, `PricingSolver` (with the full `solve_pricing`
//!   contract: `PricingOutput::overcost` three-way convention,
//!   `lagrangian_column_values`, `PricingType::{Primal, Dual}`,
//!   `infeasible_columns`, `has_pricing_bound`, `separate_cuts`,
//!   `coefficient`, `equal_extra`, `hash_extra`, `compute_reduced_cost`),
//!   `Model`, `ColumnMap`, `Solution`, `SolutionBuilder`, `ColumnHasher`
//!   semantics (`hash_column` / `columns_equal` / `ColumnPool`), `Output`,
//!   `Activation`, `Parameters`.
//! * `algorithms/column_generation.hpp` + `src/algorithms/column_generation.cpp`:
//!   residual rows from fixed columns, dummy artificial columns, the
//!   feasibility phase (Phase 1, zeroed real objective, fixed dummy weight)
//!   and optimality phase (Phase 2), column pool search + deduplication,
//!   exact pricing loop with the mispricing loop, static Wentges smoothing,
//!   self-adjusting Wentges smoothing, directional smoothing (`beta`,
//!   automatic or static), Lagrangian bound / rigorous infeasibility proof
//!   from `overcost`, `PricingType::Dual` escalation (at most twice per
//!   call), `objective_cutoff` early exits, the `internal_diving`
//!   fix/price/fix completion loop, the inline `rounding_heuristic`,
//!   cutting planes (`separate_cuts`, `coefficient`, cut rows in the master,
//!   robust/non-robust selection, pending separated cuts, slack-based cut
//!   removal with the monotone-progress guard, `initial_cuts`), warm starts
//!   between phases/rounds, and the iteration/phase/cutting-plane callbacks
//!   plus the `new_solution_callback` / `new_bound_callback` stream.
//! * `src/algorithm_formatter.cpp`: folded into the printing helpers and
//!   `Output::{update_solution, update_bound}` (Rust has no class hierarchy
//!   to justify a separate formatter object); same verbosity levels, same
//!   table layout, same "strictly better" update rules.
//! * `algorithms/limited_discrepancy_search.hpp` +
//!   `src/algorithms/limited_discrepancy_search.cpp`: the best-first tree
//!   search with the upstream node comparator (discrepancy, secondary
//!   discrepancy, depth), incremental fixed-column/tabu reconstruction,
//!   `skip_relaxation` nodes, per-node `column_generation` with node-local
//!   `fixed_columns`/`tabu`/`initial_columns`/`initial_cuts`/`objective_cutoff`,
//!   `node_activation` for internal diving / cutting planes / rounding,
//!   floored and rounded incumbent attempts, discrepancy limit, automatic
//!   stop, `bound` pruning, root relaxation/cuts reporting and the
//!   `LimitedDiscrepancySearchOutput` statistics.
//!
//! # Deliberately not ported (out of scope of this file)
//!
//! * `algorithms/branch_and_price.*`, `algorithms/greedy.*` and
//!   `BranchingCandidate` / `compute_branching_candidates`: not ported.
//! * `format`/`to_json` of `Parameters`: only the subset needed by the
//!   `Output` JSON is implemented (the exact upstream key set is not
//!   replicated).
//! * CLP/CPLEX/Xpress/Knitro master solvers: only HiGHS.
//!
//! # Known deviations / adaptations
//!
//! These are deliberate Rust-ification choices; the observable contract of the
//! algorithm (data model, phases, pricing contract, defaults) is preserved.
//!
//! * **Master LP rebuild.** Upstream keeps an incremental
//!   `LinearProgrammingSolver` and adds columns one by one. The port stores the
//!   LP column list (`SolverColumn`) and rebuilds a fresh HiGHS model on every
//!   iteration with the same rows/bounds/objective. Semantics are identical,
//!   only performance differs (fine for the model sizes this module targets).
//! * **Timer.** Upstream shares a `Timer` object through `Parameters`. The port
//!   exposes a plain `time_limit` (seconds) in [`Parameters`] and each entry
//!   point measures its own elapsed time; `limited_discrepancy_search` passes
//!   its remaining time down to every `column_generation` call, and its
//!   `time_column_generation` is measured by the caller.
//! * **Callbacks.** `NewSolutionCallback`/`NewBoundCallback` are
//!   `Arc<dyn Fn(&Output)>`, which lets `Parameters` be `Clone` (the upstream
//!   formatter object is shared/borrowed instead).
//! * **`Solution` is self-contained** (it copies the row bounds) instead of
//!   holding a pointer to the model, so it can be moved into callbacks and
//!   returned to the user.
//! * **LDS callback folding.** `limited_discrepancy_search` runs its nested
//!   column generations with verbosity 0 and folds each node's final
//!   solution/bound into the search output once the node is solved (upstream
//!   streams every intermediate update through callbacks).
//! * **Infeasible master LP.** Upstream never checks the status of the master
//!   LP (it assumes dummy columns always make it feasible). The port checks it:
//!   an infeasible feasibility-phase LP is reported as proven infeasibility
//!   (sense-aware infinite `bound`, no relaxation solution), and an infeasible
//!   optimality-phase LP is an error.
//! * **Internal diving with unbounded rows.** The port keeps the upstream
//!   greedy fixing formula, which assumes finite row bounds; with an infinite
//!   upper bound the fixing value is infinite (upstream has the same
//!   limitation). Use `internal_diving` for packing/scheduling-style models.
//!
//! # Contract notes
//!
//! * Columns generated by a pricing solver must have a zero lower bound, an
//!   infinite upper bound and valid row indices; this is checked
//!   (`Model::check_generated_column`) exactly like upstream.
//! * The master LP is a pure relaxation: column integrality is only used by
//!   `SolutionBuilder` (`feasible` vs `feasible_relaxation`), never to force
//!   integral master variables.
//! * `PricingOutput::overcost` defaults to `+inf`, the upstream "no bound"
//!   sentinel; `apply_overcost` ignores both infinities.
//!
//! [`fontanf/columngenerationsolver`]: https://github.com/fontanf/columngenerationsolver

use std::any::Any;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Instant;

use crate::error::{Error, Result};
use crate::lp::{LinearProgram, LpStatus, LpVariable};

/// Tolerance of the upstream framework (`FFOT_TOL` in `optimizationtools`).
pub const FFOT_TOL: f64 = 1e-6;

/// Tolerance used by `SolutionBuilder` when checking feasibility.
pub const SOLUTION_FEASIBILITY_TOLERANCE: f64 = 1e-4;

/// Value type of the framework.
pub type Value = f64;
/// Counter type of the framework.
pub type Counter = i64;
/// Row index type of the framework.
pub type RowIdx = i64;
/// Column index type of the framework.
pub type ColIdx = i64;
/// Cut index type of the framework.
pub type CutIdx = i64;

/// Shared column, standing in for upstream's `std::shared_ptr<const Column>`.
pub type ColumnRef = Arc<Column>;
/// Shared cut, standing in for upstream's `std::shared_ptr<const Cut>`.
pub type CutRef = Arc<Cut>;
/// Shared branching decision.
pub type BranchingDecisionRef = Arc<BranchingDecision>;
/// Problem-specific payload (`Column::extra`, `Cut::extra`, ...).
pub type Extra = Arc<dyn Any + Send + Sync>;

/// Type of a column, as in upstream `VariableType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VariableType {
    /// Continuous variable.
    Continuous,
    /// Integer variable (upstream's `VariableType::Integer`, the default).
    #[default]
    Integer,
}

/// A row coefficient.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinearTerm {
    /// Row index.
    pub row: RowIdx,
    /// Coefficient.
    pub coefficient: Value,
}

impl LinearTerm {
    pub fn new(row: RowIdx, coefficient: Value) -> Self {
        LinearTerm { row, coefficient }
    }
}

/// A column of the master problem.
///
/// Mirrors upstream `columngenerationsolver::Column`, including the
/// `extra` payload used to recover the problem-specific object a column
/// stands for.
#[derive(Clone)]
pub struct Column {
    /// Column name.
    pub name: String,
    /// Variable type.
    pub variable_type: VariableType,
    /// Lower bound.
    pub lower_bound: Value,
    /// Upper bound.
    pub upper_bound: Value,
    /// Coefficient in the objective.
    pub objective_coefficient: Value,
    /// Row coefficients.
    pub elements: Vec<LinearTerm>,
    /// Branching priority.
    pub branching_priority: Value,
    /// Extra problem-specific information.
    pub extra: Option<Extra>,
}

impl Default for Column {
    fn default() -> Self {
        Column {
            name: String::new(),
            // Upstream default: `VariableType::Integer`.
            variable_type: VariableType::Integer,
            lower_bound: 0.0,
            upper_bound: f64::INFINITY,
            objective_coefficient: 0.0,
            elements: Vec::new(),
            branching_priority: 0.0,
            extra: None,
        }
    }
}

impl fmt::Debug for Column {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Column")
            .field("name", &self.name)
            .field("variable_type", &self.variable_type)
            .field("lower_bound", &self.lower_bound)
            .field("upper_bound", &self.upper_bound)
            .field("objective_coefficient", &self.objective_coefficient)
            .field("elements", &self.elements)
            .field("branching_priority", &self.branching_priority)
            .finish()
    }
}

impl Column {
    /// Create a column with the given objective coefficient and upstream
    /// defaults (integer, bounds `[0, +inf)`).
    pub fn new(objective_coefficient: Value) -> Self {
        Column {
            objective_coefficient,
            ..Default::default()
        }
    }

    /// Create a continuous column with the given objective coefficient.
    pub fn new_continuous(objective_coefficient: Value) -> Self {
        Column {
            objective_coefficient,
            variable_type: VariableType::Continuous,
            ..Default::default()
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_type(mut self, variable_type: VariableType) -> Self {
        self.variable_type = variable_type;
        self
    }

    pub fn with_bounds(mut self, lower_bound: Value, upper_bound: Value) -> Self {
        self.lower_bound = lower_bound;
        self.upper_bound = upper_bound;
        self
    }

    pub fn with_branching_priority(mut self, branching_priority: Value) -> Self {
        self.branching_priority = branching_priority;
        self
    }

    pub fn with_extra(mut self, extra: Extra) -> Self {
        self.extra = Some(extra);
        self
    }

    /// Add a `(row, coefficient)` element.
    pub fn add_element(&mut self, row: RowIdx, coefficient: Value) {
        self.elements.push(LinearTerm::new(row, coefficient));
    }

    /// Alias of [`Column::add_element`], matching the previous API of this
    /// module.
    pub fn add_row_coefficient(&mut self, row: RowIdx, coefficient: Value) {
        self.add_element(row, coefficient);
    }

    /// Builder-style [`Column::add_element`].
    pub fn with_element(mut self, row: RowIdx, coefficient: Value) -> Self {
        self.add_element(row, coefficient);
        self
    }

    /// Turn the column into a shared [`ColumnRef`].
    pub fn into_ref(self) -> ColumnRef {
        Arc::new(self)
    }
}

/// A row of the master problem.
#[derive(Clone)]
pub struct Row {
    /// Row name.
    pub name: String,
    /// Lower bound of the constraint.
    pub lower_bound: Value,
    /// Upper bound of the constraint.
    pub upper_bound: Value,
    /// Lower bound of the coefficients of generated columns.
    pub coefficient_lower_bound: Value,
    /// Upper bound of the coefficients of generated columns.
    pub coefficient_upper_bound: Value,
    /// Tolerance used when checking whether the row is already satisfied by
    /// fixed columns.
    pub feasibility_tolerance: Value,
}

impl Default for Row {
    fn default() -> Self {
        Row {
            name: String::new(),
            lower_bound: 0.0,
            upper_bound: 0.0,
            coefficient_lower_bound: 0.0,
            coefficient_upper_bound: 1.0,
            feasibility_tolerance: 0.0,
        }
    }
}

impl fmt::Debug for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Row")
            .field("name", &self.name)
            .field("lower_bound", &self.lower_bound)
            .field("upper_bound", &self.upper_bound)
            .field("coefficient_lower_bound", &self.coefficient_lower_bound)
            .field("coefficient_upper_bound", &self.coefficient_upper_bound)
            .field("feasibility_tolerance", &self.feasibility_tolerance)
            .finish()
    }
}

impl Row {
    /// Create a row with bounds `[lower_bound, upper_bound]` and upstream
    /// defaults for the generated-coefficient bounds and tolerances.
    pub fn new(lower_bound: Value, upper_bound: Value) -> Self {
        Row {
            lower_bound,
            upper_bound,
            ..Default::default()
        }
    }

    /// Create an equality row.
    pub fn equality(value: Value) -> Self {
        Row::new(value, value)
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_coefficient_bounds(mut self, lower: Value, upper: Value) -> Self {
        self.coefficient_lower_bound = lower;
        self.coefficient_upper_bound = upper;
        self
    }

    pub fn with_feasibility_tolerance(mut self, tolerance: Value) -> Self {
        self.feasibility_tolerance = tolerance;
        self
    }
}

/// A cutting plane.
///
/// Unlike [`Row`], a cut's coefficient on a column is not decomposable from
/// static per-column data: it is computed by
/// [`PricingSolver::coefficient`]. A cut family stores whatever data it
/// needs in [`Cut::extra`].
#[derive(Clone)]
pub struct Cut {
    /// Cut name.
    pub name: String,
    /// Lower bound.
    pub lower_bound: Value,
    /// Upper bound.
    pub upper_bound: Value,
    /// True if the cut is robust (activating several at once does not make
    /// the pricing problem harder).
    pub robust: bool,
    /// Tolerance used when checking whether the cut is still active.
    pub feasibility_tolerance: Value,
    /// Extra problem-specific information.
    pub extra: Option<Extra>,
}

impl Default for Cut {
    fn default() -> Self {
        Cut {
            name: String::new(),
            lower_bound: f64::NEG_INFINITY,
            upper_bound: 0.0,
            robust: false,
            feasibility_tolerance: 1e-3,
            extra: None,
        }
    }
}

impl fmt::Debug for Cut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cut")
            .field("name", &self.name)
            .field("lower_bound", &self.lower_bound)
            .field("upper_bound", &self.upper_bound)
            .field("robust", &self.robust)
            .field("feasibility_tolerance", &self.feasibility_tolerance)
            .finish()
    }
}

impl Cut {
    /// Create a cut with bounds `[lower_bound, upper_bound]` and upstream
    /// defaults (non-robust, `feasibility_tolerance = 1e-3`).
    pub fn new(lower_bound: Value, upper_bound: Value) -> Self {
        Cut {
            lower_bound,
            upper_bound,
            ..Default::default()
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_robust(mut self, robust: bool) -> Self {
        self.robust = robust;
        self
    }

    pub fn with_feasibility_tolerance(mut self, tolerance: Value) -> Self {
        self.feasibility_tolerance = tolerance;
        self
    }

    pub fn with_extra(mut self, extra: Extra) -> Self {
        self.extra = Some(extra);
        self
    }

    /// Turn the cut into a shared [`CutRef`].
    pub fn into_ref(self) -> CutRef {
        Arc::new(self)
    }
}

/// A branching decision, for branch-and-price.
///
/// Concrete and non-polymorphic like upstream: the framework only threads it
/// through to the pricing solver.
#[derive(Clone, Default)]
pub struct BranchingDecision {
    /// Branching decision name.
    pub name: String,
    /// Branching-decision-family-specific data.
    pub extra: Option<Extra>,
}

impl fmt::Debug for BranchingDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BranchingDecision")
            .field("name", &self.name)
            .finish()
    }
}

impl BranchingDecision {
    pub fn new(name: impl Into<String>) -> Self {
        BranchingDecision {
            name: name.into(),
            extra: None,
        }
    }

    pub fn with_extra(mut self, extra: Extra) -> Self {
        self.extra = Some(extra);
        self
    }

    pub fn into_ref(self) -> BranchingDecisionRef {
        Arc::new(self)
    }
}

/// Objective direction, as upstream `optimizationtools::ObjectiveDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ObjectiveDirection {
    /// Minimization.
    #[default]
    Minimize,
    /// Maximization.
    Maximize,
}

impl ObjectiveDirection {
    pub fn is_minimize(self) -> bool {
        self == ObjectiveDirection::Minimize
    }

    pub fn is_maximize(self) -> bool {
        self == ObjectiveDirection::Maximize
    }

    /// Sense-aware `+inf`: `+inf` when minimizing, `-inf` when maximizing.
    ///
    /// This is the value upstream reports for an infeasible problem, and the
    /// value `bound` takes once infeasibility is proven.
    pub fn infinity(self) -> Value {
        if self.is_minimize() {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        }
    }

    /// Sense-aware vacuous bound: `-inf` when minimizing, `+inf` when
    /// maximizing. This is the initial value of `Output::bound`.
    pub fn default_bound(self) -> Value {
        if self.is_minimize() {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }
    }

    /// Whether `new_bound` is strictly better than `cur_bound`
    /// (`optimizationtools::is_bound_strictly_better`).
    pub fn is_bound_strictly_better(self, cur_bound: Value, new_bound: Value) -> bool {
        if self.is_minimize() {
            new_bound > cur_bound
        } else {
            new_bound < cur_bound
        }
    }

    /// Whether a solution is strictly better
    /// (`optimizationtools::is_solution_strictly_better`).
    pub fn is_solution_strictly_better(
        self,
        cur_feasible: bool,
        cur_value: Value,
        new_feasible: bool,
        new_value: Value,
    ) -> bool {
        if !new_feasible {
            return false;
        }
        if !cur_feasible {
            return true;
        }
        if self.is_minimize() {
            new_value < cur_value
        } else {
            new_value > cur_value
        }
    }
}

/// Pointer identity of a shared column.
#[inline]
pub fn column_ptr(column: &ColumnRef) -> usize {
    Arc::as_ptr(column) as usize
}

/// Pointer identity of a shared cut.
#[inline]
pub fn cut_ptr(cut: &CutRef) -> usize {
    Arc::as_ptr(cut) as usize
}

/// Whether two shared columns are the same object (upstream
/// `shared_ptr::get()` equality).
#[inline]
pub fn same_column(column_1: &ColumnRef, column_2: &ColumnRef) -> bool {
    Arc::ptr_eq(column_1, column_2)
}

/// Hash of a `f64` consistent with `==` (`-0.0` and `0.0` hash the same).
#[inline]
fn hash_value(value: Value) -> u64 {
    if value == 0.0 {
        0
    } else {
        value.to_bits()
    }
}

#[inline]
fn hash_combine(hash_1: u64, hash_2: u64) -> u64 {
    hash_1
        ^ hash_2
            .wrapping_add(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(hash_1 << 6)
            .wrapping_add(hash_1 >> 2)
}

/// Content hash of a column, the Rust equivalent of upstream
/// `ColumnHasher::operator()`.
pub fn hash_column(pricing_solver: Option<&dyn PricingSolver>, column: &Column) -> u64 {
    let mut hash = hash_value(column.objective_coefficient);
    let mut hash_tmp: u64 = 0;
    for element in &column.elements {
        let row_hash = hash_combine(element.row as u64, hash_value(element.coefficient));
        hash_tmp = hash_tmp.wrapping_add(row_hash);
    }
    hash = hash_combine(hash, hash_tmp);
    if let Some(pricing_solver) = pricing_solver {
        let hash_extra = pricing_solver.hash_extra(column);
        if hash_extra != 0 {
            hash = hash_combine(hash, hash_extra);
        }
    }
    hash
}

/// Content equality of two columns, the Rust equivalent of upstream
/// `ColumnHasher::operator()`.
///
/// Two columns are equal when they have the same objective coefficient, the
/// same multiset of `(row, coefficient)` elements, and are found equal by
/// [`PricingSolver::equal_extra`] (always, by default). Bounds and variable
/// type are not compared, exactly like upstream.
pub fn columns_equal(
    pricing_solver: Option<&dyn PricingSolver>,
    column_1: &Column,
    column_2: &Column,
) -> bool {
    if column_1.objective_coefficient != column_2.objective_coefficient {
        return false;
    }
    let mut elements_tmp: HashMap<RowIdx, Value> = HashMap::new();
    for element in &column_1.elements {
        elements_tmp.insert(element.row, element.coefficient);
    }
    for element in &column_2.elements {
        if elements_tmp.get(&element.row).copied().unwrap_or(0.0) != element.coefficient {
            return false;
        }
    }
    elements_tmp.clear();
    for element in &column_2.elements {
        elements_tmp.insert(element.row, element.coefficient);
    }
    for element in &column_1.elements {
        if elements_tmp.get(&element.row).copied().unwrap_or(0.0) != element.coefficient {
            return false;
        }
    }
    if let Some(pricing_solver) = pricing_solver {
        if !pricing_solver.equal_extra(column_1, column_2) {
            return false;
        }
    }
    true
}

/// A set of columns compared by pointer identity, standing in for upstream's
/// `std::unordered_set<std::shared_ptr<const Column>>` (whose hash and
/// equality are also pointer-based).
#[derive(Clone, Debug, Default)]
pub struct ColumnPtrSet {
    set: HashSet<usize>,
}

impl ColumnPtrSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        ColumnPtrSet {
            set: HashSet::with_capacity(capacity),
        }
    }

    pub fn insert(&mut self, column: &ColumnRef) -> bool {
        self.set.insert(column_ptr(column))
    }

    pub fn contains(&self, column: &ColumnRef) -> bool {
        self.set.contains(&column_ptr(column))
    }

    pub fn remove(&mut self, column: &ColumnRef) -> bool {
        self.set.remove(&column_ptr(column))
    }

    pub fn len(&self) -> usize {
        self.set.len()
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub fn clear(&mut self) {
        self.set.clear();
    }
}

impl<'a> IntoIterator for &'a ColumnPtrSet {
    type Item = &'a usize;
    type IntoIter = std::collections::hash_set::Iter<'a, usize>;

    fn into_iter(self) -> Self::IntoIter {
        self.set.iter()
    }
}

/// Set of generated columns with content-based deduplication, the Rust
/// equivalent of upstream's `ColumnPool` (`unordered_set` with `ColumnHasher`).
///
/// Removed entries are tombstoned so that indices stay valid.
#[derive(Clone, Debug, Default)]
pub struct ColumnPool {
    columns: Vec<Option<ColumnRef>>,
    buckets: HashMap<u64, Vec<usize>>,
    len: usize,
}

impl ColumnPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        ColumnPool {
            columns: Vec::with_capacity(capacity),
            buckets: HashMap::new(),
            len: 0,
        }
    }

    fn find_position(
        &self,
        pricing_solver: Option<&dyn PricingSolver>,
        column: &ColumnRef,
    ) -> Option<usize> {
        let hash = hash_column(pricing_solver, column);
        let bucket = self.buckets.get(&hash)?;
        for &position in bucket {
            if let Some(candidate) = &self.columns[position] {
                if columns_equal(pricing_solver, candidate, column) {
                    return Some(position);
                }
            }
        }
        None
    }

    /// Insert a column if no equal column is already present. Returns `true`
    /// iff the column was inserted.
    pub fn insert(
        &mut self,
        pricing_solver: Option<&dyn PricingSolver>,
        column: ColumnRef,
    ) -> bool {
        if self.find_position(pricing_solver, &column).is_some() {
            return false;
        }
        let hash = hash_column(pricing_solver, &column);
        let position = self.columns.len();
        self.columns.push(Some(column));
        self.buckets.entry(hash).or_default().push(position);
        self.len += 1;
        true
    }

    /// Whether an equal column is present.
    pub fn contains(&self, pricing_solver: Option<&dyn PricingSolver>, column: &ColumnRef) -> bool {
        self.find_position(pricing_solver, column).is_some()
    }

    /// Remove a column by pointer identity (used by `infeasible_columns`),
    /// like upstream's "find then compare `get()`" check.
    pub fn remove_pointer(&mut self, column: &ColumnRef) -> bool {
        for position in 0..self.columns.len() {
            if let Some(candidate) = &self.columns[position] {
                if same_column(candidate, column) {
                    self.columns[position] = None;
                    self.len -= 1;
                    return true;
                }
            }
        }
        false
    }

    pub fn iter(&self) -> impl Iterator<Item = &ColumnRef> {
        self.columns.iter().filter_map(|column| column.as_ref())
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// The (exponential) model, as upstream `columngenerationsolver::Model`.
pub struct Model {
    /// Objective sense.
    pub objective_sense: ObjectiveDirection,
    /// Constraints.
    pub rows: Vec<Row>,
    /// Columns which are not dynamically generated.
    pub static_columns: Vec<ColumnRef>,
    pricing_solver: Option<Box<dyn PricingSolver>>,
}

impl Model {
    pub fn new(objective_sense: ObjectiveDirection) -> Self {
        Model {
            objective_sense,
            rows: Vec::new(),
            static_columns: Vec::new(),
            pricing_solver: None,
        }
    }

    pub fn add_row(&mut self, row: Row) -> RowIdx {
        self.rows.push(row);
        self.rows.len() as RowIdx - 1
    }

    pub fn add_static_column(&mut self, column: Column) -> ColIdx {
        self.static_columns.push(Arc::new(column));
        self.static_columns.len() as ColIdx - 1
    }

    pub fn add_static_column_ref(&mut self, column: ColumnRef) -> ColIdx {
        self.static_columns.push(column);
        self.static_columns.len() as ColIdx - 1
    }

    pub fn set_pricing_solver(&mut self, pricing_solver: Box<dyn PricingSolver>) {
        self.pricing_solver = Some(pricing_solver);
    }

    pub fn pricing_solver(&self) -> Option<&dyn PricingSolver> {
        self.pricing_solver.as_deref()
    }

    pub fn pricing_solver_mut(&mut self) -> Option<&mut (dyn PricingSolver + 'static)> {
        match self.pricing_solver.as_mut() {
            Some(solver) => Some(&mut **solver),
            None => None,
        }
    }

    pub fn take_pricing_solver(&mut self) -> Option<Box<dyn PricingSolver>> {
        self.pricing_solver.take()
    }

    pub fn number_of_rows(&self) -> usize {
        self.rows.len()
    }

    pub fn number_of_static_columns(&self) -> usize {
        self.static_columns.len()
    }

    /// Check that a static column only references valid rows.
    pub fn check_column(&self, column: &Column) -> Result<()> {
        for element in &column.elements {
            if element.row < 0 || element.row as usize >= self.rows.len() {
                return Err(Error::invalid(format!(
                    "column check failed: invalid row index {} in column {:?}",
                    element.row, column
                )));
            }
        }
        Ok(())
    }

    /// Check that a generated column has a zero lower bound, an infinite upper
    /// bound, and valid row indices.
    pub fn check_generated_column(&self, column: &Column) -> Result<()> {
        if column.lower_bound != 0.0 {
            return Err(Error::invalid(format!(
                "generated column check failed: a generated column must have a zero lower bound: {:?}",
                column
            )));
        }
        if column.upper_bound != f64::INFINITY {
            return Err(Error::invalid(format!(
                "generated column check failed: a generated column must have an infinite upper bound: {:?}",
                column
            )));
        }
        self.check_column(column)
    }

    /// Reduced cost of `column` given `duals` and (optionally) `cut_duals`,
    /// through the model's pricing solver.
    pub fn compute_reduced_cost(
        &self,
        solve_feasibility: bool,
        column: &Column,
        duals: &[Value],
        cut_duals: &[(CutRef, Value)],
    ) -> Result<Value> {
        match &self.pricing_solver {
            Some(pricing_solver) => compute_reduced_cost(
                &**pricing_solver,
                solve_feasibility,
                column,
                duals,
                cut_duals,
            ),
            None => Err(Error::invalid(
                "model has no pricing solver; cannot compute a reduced cost",
            )),
        }
    }

    /// Print the model (upstream `Model::format`).
    pub fn format(&self, verbosity_level: i64) {
        if verbosity_level >= 1 {
            println!(
                "Objective sense:           {}",
                if self.objective_sense.is_minimize() {
                    "Minimize"
                } else {
                    "Maximize"
                }
            );
            println!("Number of constraints:     {}", self.rows.len());
            println!("Number of static columns:  {}", self.static_columns.len());
        }
        if verbosity_level >= 2 {
            println!();
            println!(
                "{:>12} {:>36} {:>12} {:>12}",
                "Row", "Name", "Lower", "Upper"
            );
            println!(
                "{:>12} {:>36} {:>12} {:>12}",
                "---", "----", "-----", "-----"
            );
            for (row_id, row) in self.rows.iter().enumerate() {
                println!(
                    "{:>12} {:>36} {:>12} {:>12}",
                    row_id, row.name, row.lower_bound, row.upper_bound
                );
            }
        }
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("objective_sense", &self.objective_sense)
            .field("rows", &self.rows)
            .field("static_columns", &self.static_columns)
            .finish()
    }
}

/// Map of columns to values, as upstream `ColumnMap` (pointer-identity keys).
#[derive(Clone, Debug, Default)]
pub struct ColumnMap {
    columns: Vec<(ColumnRef, Value)>,
    positions: HashMap<usize, usize>,
}

impl ColumnMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn columns(&self) -> &[(ColumnRef, Value)] {
        &self.columns
    }

    pub fn contains(&self, column: &ColumnRef) -> bool {
        self.positions.contains_key(&column_ptr(column))
    }

    pub fn get_column_value(&self, column: &ColumnRef, default_value: Value) -> Value {
        match self.positions.get(&column_ptr(column)) {
            Some(position) => self.columns[*position].1,
            None => default_value,
        }
    }

    pub fn set_column_value(&mut self, column: ColumnRef, value: Value) {
        match self.positions.get(&column_ptr(&column)) {
            Some(position) => self.columns[*position].1 = value,
            None => {
                self.positions
                    .insert(column_ptr(&column), self.columns.len());
                self.columns.push((column, value));
            }
        }
    }

    pub fn max_column_value(&mut self, column: ColumnRef, value: Value) {
        match self.positions.get(&column_ptr(&column)) {
            Some(position) => {
                if self.columns[*position].1 < value {
                    self.columns[*position].1 = value;
                }
            }
            None => {
                self.positions
                    .insert(column_ptr(&column), self.columns.len());
                self.columns.push((column, value));
            }
        }
    }
}

/// Solution of the column-generation model, as upstream `Solution`.
///
/// The row bounds are copied so that a solution stays self-contained (the
/// upstream version keeps a pointer to the model; Rust solutions can outlive
/// a borrow of it in callbacks).
#[derive(Clone, Debug, Default)]
pub struct Solution {
    objective_sense: ObjectiveDirection,
    feasible: bool,
    feasible_relaxation: bool,
    objective_value: Value,
    row_lower_bounds: Vec<Value>,
    row_upper_bounds: Vec<Value>,
    row_values: Vec<Value>,
    columns: Vec<(ColumnRef, Value)>,
}

impl Solution {
    /// Empty solution for a model with the given row bounds.
    pub fn empty(
        objective_sense: ObjectiveDirection,
        row_lower_bounds: Vec<Value>,
        row_upper_bounds: Vec<Value>,
    ) -> Self {
        SolutionBuilder::new(objective_sense, row_lower_bounds, row_upper_bounds).build()
    }

    pub fn objective_sense(&self) -> ObjectiveDirection {
        self.objective_sense
    }

    pub fn feasible(&self) -> bool {
        self.feasible
    }

    pub fn feasible_relaxation(&self) -> bool {
        self.feasible_relaxation
    }

    pub fn objective_value(&self) -> Value {
        self.objective_value
    }

    pub fn columns(&self) -> &[(ColumnRef, Value)] {
        &self.columns
    }

    pub fn row_values(&self) -> &[Value] {
        &self.row_values
    }

    pub fn row_lower_bounds(&self) -> &[Value] {
        &self.row_lower_bounds
    }

    pub fn row_upper_bounds(&self) -> &[Value] {
        &self.row_upper_bounds
    }

    /// Value of a column in the solution (pointer identity), 0 if absent.
    pub fn column_value(&self, column: &ColumnRef) -> Value {
        self.columns
            .iter()
            .find(|(candidate, _)| same_column(candidate, column))
            .map(|(_, value)| *value)
            .unwrap_or(0.0)
    }

    /// Print the solution (upstream `Solution::format`).
    pub fn format(&self, verbosity_level: i64) {
        if verbosity_level >= 1 {
            println!("Feasible:           {}", self.feasible());
            println!("Value:              {}", self.objective_value());
            println!("Number of columns:  {}", self.columns.len());
        }
        if verbosity_level >= 2 {
            println!(
                "{:>36} {:>8} {:>12} {:>12}",
                "Name", "Type", "Value", "Integral"
            );
            println!(
                "{:>36} {:>8} {:>12} {:>12}",
                "----", "----", "-----", "--------"
            );
            for (column, value) in &self.columns {
                let fractionality = (value - value.round()).abs();
                let integral = column.variable_type == VariableType::Continuous
                    || fractionality <= SOLUTION_FEASIBILITY_TOLERANCE
                    || fractionality.is_nan();
                println!(
                    "{:>36} {:>8} {:>12} {:>12}",
                    column.name,
                    if column.variable_type == VariableType::Continuous {
                        "C"
                    } else {
                        "I"
                    },
                    value,
                    integral
                );
            }
        }
    }
}

/// Builder of [`Solution`], as upstream `SolutionBuilder`.
#[derive(Clone, Debug)]
pub struct SolutionBuilder {
    objective_sense: ObjectiveDirection,
    row_lower_bounds: Vec<Value>,
    row_upper_bounds: Vec<Value>,
    columns: Vec<(ColumnRef, Value)>,
    positions: HashMap<usize, usize>,
}

impl SolutionBuilder {
    pub fn new(
        objective_sense: ObjectiveDirection,
        row_lower_bounds: Vec<Value>,
        row_upper_bounds: Vec<Value>,
    ) -> Self {
        SolutionBuilder {
            objective_sense,
            row_lower_bounds,
            row_upper_bounds,
            columns: Vec::new(),
            positions: HashMap::new(),
        }
    }

    /// Builder over the row bounds of `model`.
    pub fn for_model(model: &Model) -> Self {
        SolutionBuilder::new(
            model.objective_sense,
            model.rows.iter().map(|row| row.lower_bound).collect(),
            model.rows.iter().map(|row| row.upper_bound).collect(),
        )
    }

    /// Add `value` copies of `column` (values add up for the same column).
    pub fn add_column(&mut self, column: ColumnRef, value: Value) {
        if value == 0.0 {
            return;
        }
        match self.positions.get(&column_ptr(&column)) {
            Some(position) => self.columns[*position].1 += value,
            None => {
                self.positions
                    .insert(column_ptr(&column), self.columns.len());
                self.columns.push((column, value));
            }
        }
    }

    fn compute_feasible(&self) -> (Vec<Value>, bool, bool) {
        let tolerance = SOLUTION_FEASIBILITY_TOLERANCE;
        let mut row_values = vec![0.0; self.row_lower_bounds.len()];
        for (column, value) in &self.columns {
            for element in &column.elements {
                row_values[element.row as usize] += value * element.coefficient;
            }
        }
        let mut feasible = true;
        let mut feasible_relaxation = true;
        for (row, &row_value) in row_values.iter().enumerate() {
            if row_value > self.row_upper_bounds[row] + tolerance {
                feasible = false;
                feasible_relaxation = false;
            }
            if row_value < self.row_lower_bounds[row] - tolerance {
                feasible = false;
                feasible_relaxation = false;
            }
        }
        for (column, value) in &self.columns {
            if column.variable_type == VariableType::Integer {
                let fractionality = (value - value.round()).abs();
                if fractionality > tolerance {
                    feasible = false;
                }
            }
        }
        (row_values, feasible, feasible_relaxation)
    }

    fn compute_objective_value(&self) -> Value {
        let mut objective_value = 0.0;
        for (column, value) in &self.columns {
            objective_value += column.objective_coefficient * value;
        }
        objective_value
    }

    /// Build the solution, computing its feasibility and objective value.
    pub fn build(&self) -> Solution {
        let (row_values, feasible, feasible_relaxation) = self.compute_feasible();
        Solution {
            objective_sense: self.objective_sense,
            feasible,
            feasible_relaxation,
            objective_value: self.compute_objective_value(),
            row_lower_bounds: self.row_lower_bounds.clone(),
            row_upper_bounds: self.row_upper_bounds.clone(),
            row_values,
            columns: self.columns.clone(),
        }
    }
}

/// Which role a [`PricingSolver::solve_pricing`] call is playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingType {
    /// Cheap, primal-oriented: called every column generation iteration.
    Primal,
    /// Expensive, dual-oriented: called at most twice per column generation
    /// call, only to prove a bound.
    Dual,
}

/// Result of a pricing call, as upstream `PricingSolver::PricingOutput`.
#[derive(Clone, Debug)]
pub struct PricingOutput {
    /// Newly-found columns.
    pub columns: Vec<ColumnRef>,
    /// Bound on the best possible reduced cost among all columns of the
    /// pricing subproblem, not just the returned ones.
    ///
    /// Three valid behaviors, in increasing order of usefulness:
    /// exact (`overcost` is the true optimal reduced cost), heuristic without
    /// a bound (left at its `+inf` default), heuristic with a bound.
    /// When `solve_feasibility` is `true`, the same contract applies against
    /// the zeroed objective.
    pub overcost: Value,
    /// Aggregate column contributions `Σ_k A·z*_k` across all subproblems,
    /// used to compute the subgradient for Wentges/directional smoothing.
    pub lagrangian_column_values: Vec<Value>,
}

impl Default for PricingOutput {
    fn default() -> Self {
        PricingOutput {
            columns: Vec::new(),
            overcost: f64::INFINITY,
            lagrangian_column_values: Vec::new(),
        }
    }
}

impl PricingOutput {
    pub fn new(columns: Vec<ColumnRef>) -> Self {
        PricingOutput {
            columns,
            ..Default::default()
        }
    }

    pub fn with_overcost(mut self, overcost: Value) -> Self {
        self.overcost = overcost;
        self
    }

    pub fn with_lagrangian_column_values(mut self, values: Vec<Value>) -> Self {
        self.lagrangian_column_values = values;
        self
    }
}

/// Arguments of [`PricingSolver::solve_pricing`], mirroring the upstream
/// positional contract with named fields.
pub struct PricingInput<'a> {
    /// `true` when searching for columns that improve feasibility only: the
    /// pricing search must optimize `duals·column` and ignore each candidate's
    /// real objective coefficient.
    pub solve_feasibility: bool,
    /// Columns currently fixed to a value.
    pub fixed_columns: &'a [(ColumnRef, Value)],
    /// Branching decisions of the current node.
    pub branching_decisions: &'a [BranchingDecisionRef],
    /// Columns that must not be generated again.
    pub tabu: &'a ColumnPtrSet,
    /// Dual values of the master rows.
    pub duals: &'a [Value],
    /// Active cuts paired with their dual values.
    pub cut_duals: &'a [(CutRef, Value)],
    /// Role of this call.
    pub pricing_type: PricingType,
    /// The `overcost` that would be enough for the call to be useful without
    /// any column (sense-aware infinity when there is no goal).
    pub overcost_goal: Value,
}

/// Interface for the pricing problem solver, as upstream `PricingSolver`.
pub trait PricingSolver {
    /// Solve the pricing subproblem.
    fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput>;

    /// Which of `columns` the current fixed columns or branching decisions
    /// rule out. Called once per column-generation attempt.
    fn infeasible_columns(
        &self,
        columns: &[ColumnRef],
        fixed_columns: &[(ColumnRef, Value)],
        branching_decisions: &[BranchingDecisionRef],
    ) -> Vec<ColumnRef> {
        let _ = (columns, fixed_columns, branching_decisions);
        Vec::new()
    }

    /// Whether this solver has a genuinely useful `PricingType::Dual`
    /// implementation. Default `false`.
    fn has_pricing_bound(&self) -> bool {
        false
    }

    /// Separate cutting planes from the current relaxation solution.
    fn separate_cuts(&mut self, solution: &Solution) -> Vec<CutRef> {
        let _ = solution;
        Vec::new()
    }

    /// Coefficient of a column in a cut. Only called for cuts that are part
    /// of the active set.
    fn coefficient(&self, cut: &Cut, column: &Column) -> Result<Value> {
        let _ = (cut, column);
        Err(Error::invalid(
            "PricingSolver::coefficient: not implemented",
        ))
    }

    /// Whether two columns with the same objective coefficient and the same
    /// row coefficients are the same column. `true` by default.
    fn equal_extra(&self, column_1: &Column, column_2: &Column) -> bool {
        let _ = (column_1, column_2);
        true
    }

    /// Hash of the part of a column compared by [`PricingSolver::equal_extra`].
    /// A zero hash leaves the column hash unchanged.
    fn hash_extra(&self, column: &Column) -> u64 {
        let _ = column;
        0
    }

    /// Reduced cost of `column` given `duals` and (optionally) `cut_duals`.
    ///
    /// When `solve_feasibility` is `true`, the value is computed against the
    /// zeroed objective.
    fn compute_reduced_cost(
        &self,
        solve_feasibility: bool,
        column: &Column,
        duals: &[Value],
        cut_duals: &[(CutRef, Value)],
    ) -> Result<Value>
    where
        Self: Sized,
    {
        compute_reduced_cost(self, solve_feasibility, column, duals, cut_duals)
    }
}

/// Free-function form of [`PricingSolver::compute_reduced_cost`].
pub fn compute_reduced_cost(
    pricing_solver: &dyn PricingSolver,
    solve_feasibility: bool,
    column: &Column,
    duals: &[Value],
    cut_duals: &[(CutRef, Value)],
) -> Result<Value> {
    let mut reduced_cost = if solve_feasibility {
        0.0
    } else {
        column.objective_coefficient
    };
    for element in &column.elements {
        let row = element.row;
        if row < 0 || row as usize >= duals.len() {
            return Err(Error::invalid(format!(
                "compute_reduced_cost: invalid row index {}",
                row
            )));
        }
        reduced_cost -= duals[row as usize] * element.coefficient;
    }
    for (cut, dual) in cut_duals {
        reduced_cost -= dual * pricing_solver.coefficient(cut, column)?;
    }
    Ok(reduced_cost)
}

/// How much a node/round-based algorithm feature is enabled, as upstream
/// `Activation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Activation {
    /// Not enabled at all.
    #[default]
    Never,
    /// Enabled only for the very first opportunity.
    Initial,
    /// Enabled at every opportunity.
    Always,
}

/// Resolve a search-wide [`Activation`] down to whether one specific node
/// should have the feature enabled (upstream `node_activation`).
pub fn node_activation(search_wide_activation: Activation, is_root_node: bool) -> Activation {
    match search_wide_activation {
        Activation::Always => Activation::Always,
        Activation::Initial => {
            if is_root_node {
                Activation::Initial
            } else {
                Activation::Never
            }
        }
        Activation::Never => Activation::Never,
    }
}

/// Callback called when a new best solution is found.
pub type NewSolutionCallback = Arc<dyn Fn(&Output)>;
/// Callback called when a new best bound is found.
pub type NewBoundCallback = Arc<dyn Fn(&Output)>;

/// Output of the column-generation framework, as upstream `Output`.
#[derive(Clone, Debug)]
pub struct Output {
    /// Objective sense of the model.
    pub objective_sense: ObjectiveDirection,
    /// Best solution found.
    pub solution: Solution,
    /// Bound on the optimal objective value.
    pub bound: Value,
    /// Elapsed time.
    pub time: f64,
    /// Time spent solving the LP subproblems.
    pub time_lpsolve: f64,
    /// Time spent solving the pricing subproblems (all of it).
    pub time_pricing: f64,
    /// Portion of `time_pricing` spent in `PricingType::Dual` calls.
    pub time_dual_pricing: f64,
    /// Time spent scanning the column pool.
    pub time_column_pool_search: f64,
    /// Time spent separating cuts.
    pub time_separation: f64,
    /// Time spent in the rounding heuristic.
    pub time_rounding_heuristic: f64,
    /// Total time spent inside `column_generation` calls (set by callers that
    /// wrap several calls, e.g. a tree search).
    pub time_column_generation: f64,
    /// Time spent building each attempt's master LP.
    pub time_lp_construction: f64,
    /// Time spent re-verifying a "no dummy column" verdict.
    pub time_dummy_free_verification: f64,
    /// Number of column generation iterations.
    pub number_of_column_generation_iterations: Counter,
    /// Columns generated during the algorithm.
    pub columns: Vec<ColumnRef>,
    /// Solution of the relaxation (may contain dummy columns, or be partial).
    pub relaxation_solution: Solution,
}

impl Output {
    /// Output for a model.
    pub fn for_model(model: &Model) -> Self {
        Output::new(
            model.objective_sense,
            model.rows.iter().map(|row| row.lower_bound).collect(),
            model.rows.iter().map(|row| row.upper_bound).collect(),
        )
    }

    /// Output for a model with the given row bounds.
    pub fn new(
        objective_sense: ObjectiveDirection,
        row_lower_bounds: Vec<Value>,
        row_upper_bounds: Vec<Value>,
    ) -> Self {
        let empty_solution = Solution::empty(
            objective_sense,
            row_lower_bounds.clone(),
            row_upper_bounds.clone(),
        );
        Output {
            objective_sense,
            solution: empty_solution.clone(),
            bound: objective_sense.default_bound(),
            time: 0.0,
            time_lpsolve: 0.0,
            time_pricing: 0.0,
            time_dual_pricing: 0.0,
            time_column_pool_search: 0.0,
            time_separation: 0.0,
            time_rounding_heuristic: 0.0,
            time_column_generation: 0.0,
            time_lp_construction: 0.0,
            time_dummy_free_verification: 0.0,
            number_of_column_generation_iterations: 0,
            columns: Vec::new(),
            relaxation_solution: empty_solution,
        }
    }

    /// Upstream `solution_value()`: the objective value, or `inf`/`-inf` when
    /// the solution is infeasible.
    pub fn solution_value_string(&self) -> String {
        if !self.solution.feasible() {
            return if self.objective_sense.is_minimize() {
                "inf".to_string()
            } else {
                "-inf".to_string()
            };
        }
        format!("{}", self.solution.objective_value())
    }

    /// String representation of [`Output::bound`] (JSON has no infinity).
    pub fn bound_string(&self) -> String {
        format!("{}", self.bound)
    }

    /// Upstream `absolute_optimality_gap`.
    pub fn absolute_optimality_gap(&self) -> Value {
        if !self.solution.feasible() {
            return f64::INFINITY;
        }
        if self.objective_sense.is_minimize() {
            self.solution.objective_value() - self.bound
        } else {
            self.bound - self.solution.objective_value()
        }
    }

    /// Upstream `relative_optimality_gap`.
    pub fn relative_optimality_gap(&self) -> Value {
        if !self.solution.feasible() || self.bound == 0.0 {
            return f64::INFINITY;
        }
        self.absolute_optimality_gap() / self.bound
    }

    /// `true` iff nothing further the algorithm could find would change the
    /// outcome. See upstream `Output::optimal`.
    pub fn optimal(&self) -> bool {
        if !self.solution.feasible() {
            return self.bound == self.objective_sense.infinity();
        }
        if self.objective_sense.is_minimize() {
            self.solution.objective_value() <= self.bound + FFOT_TOL
        } else {
            self.solution.objective_value() >= self.bound - FFOT_TOL
        }
    }

    /// Update the incumbent if `solution` is strictly better.
    pub fn update_solution(
        &mut self,
        callback: &NewSolutionCallback,
        solution: Solution,
        time: f64,
    ) {
        if self.objective_sense.is_solution_strictly_better(
            self.solution.feasible(),
            self.solution.objective_value(),
            solution.feasible(),
            solution.objective_value(),
        ) {
            self.time = time;
            self.solution = solution;
            callback.as_ref()(self);
        }
    }

    /// Update the bound if `bound` is strictly better.
    pub fn update_bound(&mut self, callback: &NewBoundCallback, bound: Value, time: f64) {
        if self
            .objective_sense
            .is_bound_strictly_better(self.bound, bound)
        {
            self.time = time;
            self.bound = bound;
            callback.as_ref()(self);
        }
    }

    /// Print the output (upstream `Output::format`).
    pub fn format(&self, verbosity_level: i64) {
        let width = 30;
        if verbosity_level == 0 {
            return;
        }
        println!(
            "{:width$} {}",
            "Value:",
            self.solution_value_string(),
            width = width
        );
        println!("{:width$} {}", "Bound:", self.bound, width = width);
        println!(
            "{:width$} {}",
            "Absolute optimality gap:",
            self.absolute_optimality_gap(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Relative optimality gap (%):",
            self.relative_optimality_gap() * 100.0,
            width = width
        );
        println!("{:width$} {}", "Time:", self.time, width = width);
        println!(
            "{:width$} {}",
            "Column generation time:",
            self.time_column_generation,
            width = width
        );
        println!(
            "{:width$} {}",
            "Pricing time:",
            self.time_pricing,
            width = width
        );
        println!(
            "{:width$} {}",
            "Dual pricing time:",
            self.time_dual_pricing,
            width = width
        );
        println!(
            "{:width$} {}",
            "Column pool search time:",
            self.time_column_pool_search,
            width = width
        );
        println!(
            "{:width$} {}",
            "Separation time:",
            self.time_separation,
            width = width
        );
        println!(
            "{:width$} {}",
            "Linear programming time:",
            self.time_lpsolve,
            width = width
        );
        println!(
            "{:width$} {}",
            "Rounding heuristic time:",
            self.time_rounding_heuristic,
            width = width
        );
        println!(
            "{:width$} {}",
            "Dummy-free verification time:",
            self.time_dummy_free_verification,
            width = width
        );
        println!(
            "{:width$} {}",
            "LP construction time:",
            self.time_lp_construction,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of CG iterations:",
            self.number_of_column_generation_iterations,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of new columns:",
            self.columns.len(),
            width = width
        );
    }

    /// Export the output to a JSON structure (subset of upstream `to_json`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "Value": self.solution_value_string(),
            "Bound": self.bound_string(),
            "AbsoluteOptimalityGap": self.absolute_optimality_gap(),
            "RelativeOptimalityGap": self.relative_optimality_gap(),
            "Time": self.time,
            "ColumnGenerationTime": self.time_column_generation,
            "PricingTime": self.time_pricing,
            "DualPricingTime": self.time_dual_pricing,
            "ColumnPoolSearchTime": self.time_column_pool_search,
            "SeparationTime": self.time_separation,
            "LpTime": self.time_lpsolve,
            "RoundingHeuristicTime": self.time_rounding_heuristic,
            "DummyFreeVerificationTime": self.time_dummy_free_verification,
            "LpConstructionTime": self.time_lp_construction,
            "NumberOfColumnGenerationIterations": self.number_of_column_generation_iterations,
        })
    }
}

/// Shared parameters of the framework algorithms, as upstream `Parameters`.
#[derive(Clone)]
pub struct Parameters {
    /// Called when a new best solution is found.
    pub new_solution_callback: NewSolutionCallback,
    /// Called when a new best bound is found.
    pub new_bound_callback: NewBoundCallback,
    /// Column pool carried into the algorithm.
    pub column_pool: Vec<ColumnRef>,
    /// Initial columns.
    pub initial_columns: Vec<ColumnRef>,
    /// Fixed columns.
    pub fixed_columns: Vec<(ColumnRef, Value)>,
    /// Branching decisions of the current node.
    pub branching_decisions: Vec<BranchingDecisionRef>,
    /// Cuts to seed the active cut set with.
    pub initial_cuts: Vec<CutRef>,
    /// Enable internal diving.
    pub internal_diving: Activation,
    /// Enable cutting planes.
    pub cutting_planes: Activation,
    /// Enable the inline rounding heuristic.
    pub rounding_heuristic: Activation,
    /// Verbosity level.
    pub verbosity_level: i64,
    /// Time limit, in seconds (`f64::INFINITY` for no limit).
    pub time_limit: f64,
}

impl Default for Parameters {
    fn default() -> Self {
        Parameters {
            new_solution_callback: Arc::new(|_| {}),
            new_bound_callback: Arc::new(|_| {}),
            column_pool: Vec::new(),
            initial_columns: Vec::new(),
            fixed_columns: Vec::new(),
            branching_decisions: Vec::new(),
            initial_cuts: Vec::new(),
            internal_diving: Activation::Never,
            cutting_planes: Activation::Never,
            rounding_heuristic: Activation::Never,
            verbosity_level: 1,
            time_limit: f64::INFINITY,
        }
    }
}

impl Parameters {
    /// Print the parameters (upstream `Parameters::format`).
    pub fn format(&self, verbosity_level: i64) {
        let width = 41;
        if verbosity_level == 0 {
            return;
        }
        println!(
            "{:width$} {}",
            "Number of columns in the column pool:",
            self.column_pool.len(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of initial columns:",
            self.initial_columns.len(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of fixed columns:",
            self.fixed_columns.len(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of branching decisions:",
            self.branching_decisions.len(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of initial cuts:",
            self.initial_cuts.len(),
            width = width
        );
        println!(
            "{:width$} {}",
            "Internal diving:",
            activation_name(self.internal_diving),
            width = width
        );
        println!(
            "{:width$} {}",
            "Cutting planes:",
            activation_name(self.cutting_planes),
            width = width
        );
        println!(
            "{:width$} {}",
            "Rounding heuristic:",
            activation_name(self.rounding_heuristic),
            width = width
        );
        println!(
            "{:width$} {}",
            "Time limit:",
            self.time_limit,
            width = width
        );
    }
}

fn activation_name(activation: Activation) -> &'static str {
    match activation {
        Activation::Never => "Never",
        Activation::Initial => "Initial",
        Activation::Always => "Always",
    }
}

/// Callback called at each column generation iteration.
pub type ColumnGenerationIterationCallback = Arc<dyn Fn(&ColumnGenerationOutput)>;
/// Callback called at the start of each phase within a cutting-plane round
/// (`true` for the feasibility phase).
pub type ColumnGenerationPhaseCallback = Arc<dyn Fn(bool)>;
/// Callback called at the start of each cutting-plane round.
pub type ColumnGenerationCuttingPlaneCallback = Arc<dyn Fn(Counter)>;

/// Output of the `column_generation` algorithm, as upstream
/// `ColumnGenerationOutput`.
#[derive(Clone, Debug)]
pub struct ColumnGenerationOutput {
    /// Output of the framework.
    pub output: Output,
    /// Value of the relaxation solution (with dummy columns).
    pub relaxation_solution_value: Value,
    /// `true` iff column generation converged to a relaxation solution
    /// containing no dummy column.
    pub relaxation_solution_is_feasible: bool,
    /// Number of columns in the linear subproblem.
    pub number_of_columns_in_linear_subproblem: ColIdx,
    /// Number of times the pricing algorithm has been called.
    pub number_of_pricings: Counter,
    /// Number of first-try pricings.
    pub number_of_first_try_pricings: Counter,
    /// Number of mispricings.
    pub number_of_mispricings: Counter,
    /// Number of pricings made without stabilization.
    pub number_of_no_stab_pricings: Counter,
    /// Number of `PricingType::Dual` pricings.
    pub number_of_dual_pricings: Counter,
    /// Number of cutting-plane iterations.
    pub number_of_cutting_plane_iterations: Counter,
    /// The full set of cuts active at the end of the call.
    pub cuts: Vec<CutRef>,
}

impl ColumnGenerationOutput {
    /// Output for a model.
    pub fn for_model(model: &Model) -> Self {
        ColumnGenerationOutput {
            output: Output::for_model(model),
            relaxation_solution_value: 0.0,
            relaxation_solution_is_feasible: false,
            number_of_columns_in_linear_subproblem: 0,
            number_of_pricings: 0,
            number_of_first_try_pricings: 0,
            number_of_mispricings: 0,
            number_of_no_stab_pricings: 0,
            number_of_dual_pricings: 0,
            number_of_cutting_plane_iterations: 0,
            cuts: Vec::new(),
        }
    }

    /// Print the output (upstream `ColumnGenerationOutput::format`).
    pub fn format(&self, verbosity_level: i64) {
        let width = 37;
        self.output.format(verbosity_level);
        if verbosity_level == 0 {
            return;
        }
        println!(
            "{:width$} {}",
            "Relaxation solution is feasible:",
            self.relaxation_solution_is_feasible,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of pricings:",
            self.number_of_pricings,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of first-try pricings:",
            self.number_of_first_try_pricings,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of mispricings:",
            self.number_of_mispricings,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of no-stab pricings:",
            self.number_of_no_stab_pricings,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of dual pricings:",
            self.number_of_dual_pricings,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of cutting-plane iterations:",
            self.number_of_cutting_plane_iterations,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of cuts:",
            self.cuts.len(),
            width = width
        );
    }

    /// Export the output to JSON (subset of upstream `to_json`).
    pub fn to_json(&self) -> serde_json::Value {
        let mut json = self.output.to_json();
        if let Some(object) = json.as_object_mut() {
            object.insert(
                "RelaxationSolutionIsFeasible".to_string(),
                serde_json::json!(self.relaxation_solution_is_feasible),
            );
            object.insert(
                "NumberOfPricings".to_string(),
                serde_json::json!(self.number_of_pricings),
            );
            object.insert(
                "NumberOfFirstTryPricings".to_string(),
                serde_json::json!(self.number_of_first_try_pricings),
            );
            object.insert(
                "NumberOfMispricings".to_string(),
                serde_json::json!(self.number_of_mispricings),
            );
            object.insert(
                "NumberOfNoStabPricings".to_string(),
                serde_json::json!(self.number_of_no_stab_pricings),
            );
            object.insert(
                "NumberOfDualPricings".to_string(),
                serde_json::json!(self.number_of_dual_pricings),
            );
            object.insert(
                "NumberOfCuttingPlaneIterations".to_string(),
                serde_json::json!(self.number_of_cutting_plane_iterations),
            );
            object.insert(
                "NumberOfCuts".to_string(),
                serde_json::json!(self.cuts.len()),
            );
        }
        json
    }
}

impl Deref for ColumnGenerationOutput {
    type Target = Output;

    fn deref(&self) -> &Output {
        &self.output
    }
}

impl DerefMut for ColumnGenerationOutput {
    fn deref_mut(&mut self) -> &mut Output {
        &mut self.output
    }
}

/// Parameters of the `column_generation` algorithm, as upstream
/// `ColumnGenerationParameters` (which inherits upstream `Parameters`; the
/// base fields are available through `Deref`).
#[derive(Clone)]
pub struct ColumnGenerationParameters {
    /// Shared framework parameters.
    pub base: Parameters,
    /// Maximum number of iterations (shared across both phases).
    pub maximum_number_of_iterations: Counter,
    /// Maximum number of cutting-plane iterations.
    pub maximum_number_of_cutting_plane_iterations: Counter,
    /// Maximum number of robust cuts activated at each cutting-plane round.
    pub maximum_number_of_robust_cuts_per_round: Counter,
    /// Objective cutoff (sense-aware; `+inf` means no cutoff).
    pub objective_cutoff: Value,
    /// Tolerance for the reduced cost optimality check.
    pub optimality_tolerance: Value,
    /// Callback called at each column generation iteration.
    pub iteration_callback: ColumnGenerationIterationCallback,
    /// Callback called at the start of each phase.
    pub phase_callback: ColumnGenerationPhaseCallback,
    /// Callback called at the start of each cutting-plane round.
    pub cutting_plane_callback: ColumnGenerationCuttingPlaneCallback,
    /// Static Wentges smoothing parameter (alpha).
    pub static_wentges_smoothing_parameter: Value,
    /// Enable self-adjusting Wentges smoothing.
    pub self_adjusting_wentges_smoothing: bool,
    /// Stability center: the duals of the best Lagrangian bound of the
    /// attempt, instead of the duals of the previous pricing call.
    pub wentges_smoothing_best_bound_center: bool,
    /// Static directional smoothing parameter (beta).
    pub static_directional_smoothing_parameter: Value,
    /// Enable automatic directional smoothing.
    pub automatic_directional_smoothing: bool,
    /// Tabu columns: never added to the LP solver.
    pub tabu: ColumnPtrSet,
    /// Fraction of the starting infeasibility that must remain before the
    /// rounding heuristic's greedy fixing phase stops.
    pub rounding_heuristic_infeasibility_threshold: Value,
}

impl Default for ColumnGenerationParameters {
    fn default() -> Self {
        ColumnGenerationParameters {
            base: Parameters::default(),
            maximum_number_of_iterations: -1,
            maximum_number_of_cutting_plane_iterations: -1,
            maximum_number_of_robust_cuts_per_round: 50,
            objective_cutoff: f64::INFINITY,
            optimality_tolerance: 0.0,
            iteration_callback: Arc::new(|_| {}),
            phase_callback: Arc::new(|_| {}),
            cutting_plane_callback: Arc::new(|_| {}),
            static_wentges_smoothing_parameter: 0.0,
            self_adjusting_wentges_smoothing: false,
            wentges_smoothing_best_bound_center: false,
            static_directional_smoothing_parameter: 0.0,
            automatic_directional_smoothing: false,
            tabu: ColumnPtrSet::new(),
            rounding_heuristic_infeasibility_threshold: 0.2,
        }
    }
}

impl Deref for ColumnGenerationParameters {
    type Target = Parameters;

    fn deref(&self) -> &Parameters {
        &self.base
    }
}

impl DerefMut for ColumnGenerationParameters {
    fn deref_mut(&mut self) -> &mut Parameters {
        &mut self.base
    }
}

/// Elapsed-time timer with an optional limit (upstream `optimizationtools::Timer`
/// usage inside the algorithms).
#[derive(Clone, Copy, Debug)]
struct Timer {
    start: Instant,
    time_limit: f64,
}

impl Timer {
    fn new(time_limit: f64) -> Self {
        Timer {
            start: Instant::now(),
            time_limit,
        }
    }

    fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn remaining(&self) -> f64 {
        if self.time_limit.is_finite() {
            (self.time_limit - self.elapsed()).max(0.0)
        } else {
            f64::INFINITY
        }
    }

    fn needs_to_end(&self) -> bool {
        self.time_limit.is_finite() && self.elapsed() > self.time_limit
    }
}

/*
 * Printing (upstream `AlgorithmFormatter`).
 */

fn print_algorithm_start(model: &Model, parameters: &Parameters, algorithm_name: &str) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!("==========================================");
    println!("          ColumnGenerationSolver          ");
    println!("==========================================");
    println!();
    println!("Model");
    println!("-----");
    model.format(parameters.verbosity_level);
    println!();
    println!("Algorithm");
    println!("---------");
    println!("{}", algorithm_name);
    println!();
    println!("Parameters");
    println!("----------");
    parameters.format(parameters.verbosity_level);
}

fn print_column_generation_header(parameters: &Parameters) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!();
    println!("Column generation");
    println!("-----------------");
}

fn print_column_generation_table_header(parameters: &Parameters) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!();
    println!(
        "{:>12} {:>8} {:>8} {:>13} {:>13} {:>13}",
        "Time", "Iter", "# col", "Value", "Relaxation", "Bound"
    );
    println!(
        "{:>12} {:>8} {:>8} {:>13} {:>13} {:>13}",
        "----", "----", "-----", "-----", "----------", "-----"
    );
}

fn print_column_generation_phase_header(parameters: &Parameters, solve_feasibility: bool) {
    if parameters.verbosity_level == 0 {
        return;
    }
    let title = if solve_feasibility {
        "Phase 1 (feasibility)"
    } else {
        "Phase 2 (optimality)"
    };
    println!();
    println!("{}", title);
    println!("{}", "-".repeat(title.len()));
    print_column_generation_table_header(parameters);
}

fn print_column_generation_cutting_plane_header(parameters: &Parameters, iteration: Counter) {
    if parameters.verbosity_level == 0 {
        return;
    }
    let title = format!("Cutting plane {}", iteration);
    println!();
    println!("{}", title);
    println!("{}", "-".repeat(title.len()));
}

fn print_column_generation_iteration(
    parameters: &Parameters,
    iteration: Counter,
    number_of_columns: ColIdx,
    output: &ColumnGenerationOutput,
) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!(
        "{:>12.3} {:>8} {:>8} {:>13} {:>13} {:>13}",
        output.time,
        iteration,
        number_of_columns,
        output.solution_value_string(),
        output.relaxation_solution_value,
        output.bound
    );
}

fn print_end_with(parameters: &Parameters, output: &Output, format: impl Fn(i64)) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!();
    println!("Final statistics");
    println!("----------------");
    format(parameters.verbosity_level);
    println!();
    println!("Solution");
    println!("--------");
    output.solution.format(parameters.verbosity_level);
}

/*
 * Small helpers of the column-generation loop.
 */

fn no_overcost_goal(sense: ObjectiveDirection) -> Value {
    if sense.is_minimize() {
        f64::INFINITY
    } else {
        f64::NEG_INFINITY
    }
}

/// Whether `value` is already no better than `objective_cutoff`.
fn cutoff_reached(sense: ObjectiveDirection, objective_cutoff: Value, value: Value) -> bool {
    if objective_cutoff == f64::INFINITY {
        return false;
    }
    if sense.is_minimize() {
        value >= objective_cutoff - FFOT_TOL
    } else {
        value <= objective_cutoff + FFOT_TOL
    }
}

fn norm_rows(new_rows: &[usize], vector: &[Value]) -> Value {
    let mut result = 0.0;
    for &row in new_rows {
        result += vector[row] * vector[row];
    }
    result.sqrt()
}

fn norm_rows_between(new_rows: &[usize], vector_1: &[Value], vector_2: &[Value]) -> Value {
    let mut result = 0.0;
    for &row in new_rows {
        let difference = vector_2[row] - vector_1[row];
        result += difference * difference;
    }
    result.sqrt()
}

fn rounding_heuristic_violation(lower_bound: Value, upper_bound: Value, value: Value) -> Value {
    (lower_bound - value).max(0.0) + (value - upper_bound).max(0.0)
}

fn rounding_heuristic_infeasibility_contribution(
    lower_bound: Value,
    upper_bound: Value,
    value: Value,
    violation_start: Value,
) -> Value {
    if violation_start <= 0.0 {
        0.0
    } else {
        rounding_heuristic_violation(lower_bound, upper_bound, value) / violation_start
    }
}

/// A row's (or the objective's) contribution to the Lagrangian bound, or
/// `None` when the term is unbounded.
fn bound_row_term(
    dual: Value,
    lower_bound: Value,
    upper_bound: Value,
    minimize: bool,
) -> Option<Value> {
    if dual == 0.0 {
        return Some(0.0);
    }
    let rhs = if (dual > 0.0) == minimize {
        lower_bound
    } else {
        upper_bound
    };
    if !rhs.is_finite() {
        return None;
    }
    Some(dual * rhs)
}

/// Value of a cut at a solution.
fn cut_value(pricing_solver: &dyn PricingSolver, cut: &Cut, solution: &Solution) -> Result<Value> {
    let mut value = 0.0;
    for (column, column_value) in solution.columns() {
        value += column_value * pricing_solver.coefficient(cut, column)?;
    }
    Ok(value)
}

/// Whether a cut is genuinely violated by a solution.
fn cut_is_violated(
    pricing_solver: &dyn PricingSolver,
    cut: &Cut,
    solution: &Solution,
) -> Result<bool> {
    let value = cut_value(pricing_solver, cut, solution)?;
    Ok(value < cut.lower_bound - cut.feasibility_tolerance
        || value > cut.upper_bound + cut.feasibility_tolerance)
}

/// How far a cut's value falls outside its bounds.
fn cut_violation(
    pricing_solver: &dyn PricingSolver,
    cut: &Cut,
    solution: &Solution,
) -> Result<Value> {
    let value = cut_value(pricing_solver, cut, solution)?;
    Ok((cut.lower_bound - value).max(0.0) + (value - cut.upper_bound).max(0.0))
}

/// Select the cuts to activate among violated candidates: the most violated
/// robust cuts (at most `maximum_number_of_robust_cuts_per_round`), or, if
/// none is robust, the single most violated non-robust cut.
fn select_cuts(
    parameters: &ColumnGenerationParameters,
    violated_cuts: &mut [(CutRef, Value)],
) -> Vec<CutRef> {
    violated_cuts.sort_by(|cut_1, cut_2| cut_2.1.partial_cmp(&cut_1.1).unwrap_or(Ordering::Equal));
    let mut selected_cuts: Vec<CutRef> = Vec::new();
    for (cut, _) in violated_cuts.iter() {
        if !cut.robust {
            continue;
        }
        if parameters.maximum_number_of_robust_cuts_per_round >= 0
            && (selected_cuts.len() as Counter)
                >= parameters.maximum_number_of_robust_cuts_per_round
        {
            break;
        }
        selected_cuts.push(cut.clone());
    }
    if selected_cuts.is_empty() && !violated_cuts.is_empty() {
        selected_cuts.push(violated_cuts[0].0.clone());
    }
    selected_cuts
}

/*
 * Master LP.
 */

/// A variable of the master LP: either a real column or an artificial
/// (dummy) column used by the feasibility phase.
#[derive(Clone, Debug)]
enum SolverColumn {
    /// Artificial column covering one row/cut (feasibility phase only).
    Dummy {
        row: usize,
        coefficient: Value,
        objective: Value,
    },
    /// Real column (static or generated).
    Real {
        column: ColumnRef,
        /// Generated columns are added with bounds `[0, +inf)`.
        generated: bool,
    },
}

/// Solution of one master LP solve.
#[derive(Clone, Debug)]
struct MasterSolution {
    status: LpStatus,
    objective: Value,
    values: Vec<Value>,
    duals: Vec<Value>,
}

/// Build and solve the master LP.
///
/// Upstream keeps an incremental linear-programming solver and adds columns
/// one by one; the port rebuilds the HiGHS model from `solver_columns` at
/// every iteration instead, which keeps the same LP semantics (all variables
/// continuous, dummy columns only in the feasibility phase, cut rows after
/// the model rows).
#[allow(clippy::too_many_arguments)]
fn solve_master_lp(
    sense: ObjectiveDirection,
    solve_feasibility: bool,
    solver_columns: &[SolverColumn],
    lp_row_lower_bounds: &[Value],
    lp_row_upper_bounds: &[Value],
    new_row_indices: &[RowIdx],
    new_number_of_rows: usize,
    solver_cuts: &[(CutRef, Value)],
    pricing_solver: &dyn PricingSolver,
    time_limit: Option<Value>,
) -> Result<MasterSolution> {
    let mut lp = LinearProgram::new();
    let mut variables = Vec::with_capacity(solver_columns.len());
    for solver_column in solver_columns {
        match solver_column {
            SolverColumn::Dummy { objective, .. } => {
                variables.push(lp.add_variable(*objective, 0.0, f64::INFINITY));
            }
            SolverColumn::Real { column, generated } => {
                let objective = if solve_feasibility {
                    0.0
                } else {
                    column.objective_coefficient
                };
                let (lower_bound, upper_bound) = if *generated {
                    (0.0, f64::INFINITY)
                } else {
                    (column.lower_bound, column.upper_bound)
                };
                variables.push(lp.add_variable(objective, lower_bound, upper_bound));
            }
        }
    }
    for row_pos in 0..lp_row_lower_bounds.len() {
        let mut coefficients: Vec<(LpVariable, Value)> = Vec::new();
        for (column_id, solver_column) in solver_columns.iter().enumerate() {
            match solver_column {
                SolverColumn::Dummy {
                    row, coefficient, ..
                } => {
                    if *row == row_pos {
                        coefficients.push((variables[column_id], *coefficient));
                    }
                }
                SolverColumn::Real { column, .. } => {
                    for element in &column.elements {
                        if element.row < 0 || element.row as usize >= new_row_indices.len() {
                            return Err(Error::invalid(format!(
                                "column generation: invalid row index {} in column {:?}",
                                element.row, column
                            )));
                        }
                        if new_row_indices[element.row as usize] == row_pos as RowIdx {
                            coefficients.push((variables[column_id], element.coefficient));
                        }
                    }
                    if row_pos >= new_number_of_rows {
                        let cut_pos = row_pos - new_number_of_rows;
                        let coefficient =
                            pricing_solver.coefficient(&solver_cuts[cut_pos].0, column)?;
                        if coefficient != 0.0 {
                            coefficients.push((variables[column_id], coefficient));
                        }
                    }
                }
            }
        }
        lp.add_constraint(
            &coefficients,
            lp_row_lower_bounds[row_pos],
            lp_row_upper_bounds[row_pos],
        );
    }
    let solution = lp.solve(sense.is_maximize(), time_limit);
    Ok(MasterSolution {
        status: solution.status,
        objective: solution.objective,
        values: solution.values,
        duals: solution.duals,
    })
}

/// Verify that `nonzero_real_columns` can satisfy every row on their own, by
/// building a small LP restricted to exactly those columns (zero objective)
/// and solving it. Returns the verdict and the elapsed time.
#[allow(clippy::too_many_arguments)]
fn verify_dummy_free(
    sense: ObjectiveDirection,
    pricing_solver: &dyn PricingSolver,
    nonzero_real_columns: &[ColumnRef],
    solver_generated: &HashSet<usize>,
    new_row_indices: &[RowIdx],
    new_number_of_rows: usize,
    solver_cuts: &[(CutRef, Value)],
    lp_row_lower_bounds: &[Value],
    lp_row_upper_bounds: &[Value],
) -> Result<(bool, Value)> {
    let start = Instant::now();
    if nonzero_real_columns.is_empty() {
        // Without columns, the rows are satisfied iff they contain 0.
        let mut ok = true;
        for row in 0..lp_row_lower_bounds.len() {
            if lp_row_lower_bounds[row] > FFOT_TOL || lp_row_upper_bounds[row] < -FFOT_TOL {
                ok = false;
                break;
            }
        }
        return Ok((ok, start.elapsed().as_secs_f64()));
    }
    let mut lp = LinearProgram::new();
    let mut variables = Vec::with_capacity(nonzero_real_columns.len());
    for column in nonzero_real_columns {
        // Static columns keep their own bounds; generated columns are added
        // with `[0, +inf)`, matching the main master LP.
        let is_static = !solver_generated.contains(&column_ptr(column));
        let (lower_bound, upper_bound) = if is_static {
            (column.lower_bound, column.upper_bound)
        } else {
            (0.0, f64::INFINITY)
        };
        variables.push(lp.add_variable(0.0, lower_bound, upper_bound));
    }
    for row_pos in 0..lp_row_lower_bounds.len() {
        let mut coefficients: Vec<(LpVariable, Value)> = Vec::new();
        for (column_id, column) in nonzero_real_columns.iter().enumerate() {
            for element in &column.elements {
                if element.row < 0 || element.row as usize >= new_row_indices.len() {
                    return Err(Error::invalid(format!(
                        "column generation: invalid row index {}",
                        element.row
                    )));
                }
                if new_row_indices[element.row as usize] == row_pos as RowIdx {
                    coefficients.push((variables[column_id], element.coefficient));
                }
            }
            if row_pos >= new_number_of_rows {
                let cut_pos = row_pos - new_number_of_rows;
                let coefficient = pricing_solver.coefficient(&solver_cuts[cut_pos].0, column)?;
                if coefficient != 0.0 {
                    coefficients.push((variables[column_id], coefficient));
                }
            }
        }
        lp.add_constraint(
            &coefficients,
            lp_row_lower_bounds[row_pos],
            lp_row_upper_bounds[row_pos],
        );
    }
    let solution = lp.solve(sense.is_maximize(), None);
    Ok((
        solution.status == LpStatus::Optimal,
        start.elapsed().as_secs_f64(),
    ))
}

/*
 * Column-generation attempt.
 */

/// Read-only input of [`run_column_generation_attempt`].
struct AttemptContext<'a> {
    model: &'a Model,
    parameters: &'a ColumnGenerationParameters,
    number_of_rows: usize,
    row_values: &'a [Value],
    c0: Value,
    new_row_indices: &'a [RowIdx],
    new_rows: &'a [usize],
    new_number_of_rows: usize,
    new_row_lower_bounds: &'a [Value],
    new_row_upper_bounds: &'a [Value],
    solver_cuts: &'a [(CutRef, Value)],
    new_cut_lower_bounds: &'a [Value],
    new_cut_upper_bounds: &'a [Value],
    initial_columns: &'a [ColumnRef],
    solve_feasibility: bool,
    cutting_plane_iteration: Counter,
    previous_cutting_plane_relaxation_value: Value,
}

impl<'a> AttemptContext<'a> {
    /// Lagrangian bound at `duals` given the `overcost` of a pricing call at
    /// these duals.
    fn lagrangian_bound(
        &self,
        pricing_solver: &dyn PricingSolver,
        solver_columns: &[SolverColumn],
        duals: &[Value],
        cut_duals: &[(CutRef, Value)],
        overcost: Value,
    ) -> Result<Value> {
        let minimize = self.model.objective_sense.is_minimize();
        let no_bound = if minimize {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
        let mut bound = self.c0 + overcost;
        for row_pos in 0..self.new_number_of_rows {
            let row_id = self.new_rows[row_pos];
            match bound_row_term(
                duals[row_id],
                self.new_row_lower_bounds[row_pos],
                self.new_row_upper_bounds[row_pos],
                minimize,
            ) {
                Some(term) => bound += term,
                None => return Ok(no_bound),
            }
        }
        for (cut_pos, cut_dual) in cut_duals.iter().enumerate() {
            match bound_row_term(
                cut_dual.1,
                self.new_cut_lower_bounds[cut_pos],
                self.new_cut_upper_bounds[cut_pos],
                minimize,
            ) {
                Some(term) => bound += term,
                None => return Ok(no_bound),
            }
        }
        for solver_column in solver_columns {
            match solver_column {
                // Dummy column (feasibility phase): not part of the problem.
                SolverColumn::Dummy { .. } => return Ok(no_bound),
                SolverColumn::Real { column, generated } => {
                    if *generated {
                        continue;
                    }
                    let reduced_cost =
                        compute_reduced_cost(pricing_solver, false, column, duals, cut_duals)?;
                    if reduced_cost == 0.0 {
                        continue;
                    }
                    let value = if (reduced_cost > 0.0) == minimize {
                        column.lower_bound
                    } else {
                        column.upper_bound
                    };
                    if !value.is_finite() {
                        return Ok(no_bound);
                    }
                    bound += reduced_cost * value;
                }
            }
        }
        Ok(bound)
    }
}

/// State of the best Lagrangian bound of an attempt, used by
/// `wentges_smoothing_best_bound_center`.
struct BoundState {
    has_best_bound_duals: bool,
    best_bound: Value,
    best_bound_duals: Vec<Value>,
}

impl BoundState {
    fn new(number_of_rows: usize) -> Self {
        BoundState {
            has_best_bound_duals: false,
            best_bound: 0.0,
            best_bound_duals: vec![0.0; number_of_rows],
        }
    }
}

/// Feed a pricing call's `overcost` into `output.bound`, and track the best
/// Lagrangian bound of the attempt.
#[allow(clippy::too_many_arguments)]
fn apply_overcost(
    ctx: &AttemptContext<'_>,
    pricing_solver: &dyn PricingSolver,
    solver_columns: &[SolverColumn],
    solver_objective: Value,
    overcost: Value,
    output: &mut ColumnGenerationOutput,
    duals: &[Value],
    duals_out: &[Value],
    cut_duals: &[(CutRef, Value)],
    bound_state: &mut BoundState,
    time: Value,
) -> Result<()> {
    if overcost.is_infinite() {
        return Ok(());
    }
    // Whether `overcost` was computed at the optimal duals of the current
    // master solve (not the case with Wentges/directional smoothing).
    let mut at_lp_duals = true;
    for &row_id in ctx.new_rows {
        if duals[row_id] != duals_out[row_id] {
            at_lp_duals = false;
            break;
        }
    }
    if !ctx.solve_feasibility {
        let bound = if at_lp_duals {
            output.relaxation_solution_value + overcost
        } else {
            ctx.lagrangian_bound(pricing_solver, solver_columns, duals, cut_duals, overcost)?
        };
        output.update_bound(&ctx.parameters.new_bound_callback, bound, time);
        if bound.is_finite()
            && (!bound_state.has_best_bound_duals
                || ctx
                    .model
                    .objective_sense
                    .is_bound_strictly_better(bound_state.best_bound, bound))
        {
            bound_state.has_best_bound_duals = true;
            bound_state.best_bound = bound;
            bound_state.best_bound_duals = duals.to_vec();
        }
    } else if at_lp_duals {
        // Feasibility phase: the only sound claim is a rigorous infeasibility
        // proof from `solver objective + overcost` (sign convention matches
        // the dummy column cost).
        let phase_1_bound = solver_objective + overcost;
        let proven_infeasible = if ctx.model.objective_sense.is_minimize() {
            phase_1_bound > FFOT_TOL
        } else {
            phase_1_bound < -FFOT_TOL
        };
        if proven_infeasible {
            output.update_bound(
                &ctx.parameters.new_bound_callback,
                ctx.model.objective_sense.infinity(),
                time,
            );
        }
    }
    Ok(())
}

/// Whether a column can be added to the master LP given the current fixed
/// columns, the skipped rows, and (for integer columns) the row capacity.
fn column_is_addable(ctx: &AttemptContext<'_>, column: &Column) -> Result<bool> {
    for element in &column.elements {
        if element.row < 0 || element.row as usize >= ctx.number_of_rows {
            return Err(Error::invalid(format!(
                "column generation: invalid row index {} in column {:?}",
                element.row, column
            )));
        }
        let row = element.row as usize;
        let model_row = &ctx.model.rows[row];
        if model_row.coefficient_lower_bound >= 0.0
            && column.variable_type == VariableType::Integer
            && ctx.row_values[row] > 0.0
            && ctx.row_values[row] + element.coefficient > model_row.upper_bound
        {
            return Ok(false);
        }
        if ctx.new_row_indices[row] < 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Add newly found columns to the master LP.
fn add_columns_to_solver(
    ctx: &AttemptContext<'_>,
    solver_columns: &mut Vec<SolverColumn>,
    solver_generated: &mut HashSet<usize>,
    columns: &[ColumnRef],
    output: &mut ColumnGenerationOutput,
) -> Result<()> {
    for column in columns {
        for element in &column.elements {
            if element.row < 0
                || element.row as usize >= ctx.new_row_indices.len()
                || ctx.new_row_indices[element.row as usize] < 0
            {
                return Err(Error::invalid(format!(
                    "column generation: generated column references a skipped row: {:?}",
                    column
                )));
            }
        }
        solver_columns.push(SolverColumn::Real {
            column: column.clone(),
            generated: true,
        });
        solver_generated.insert(column_ptr(column));
        output.number_of_columns_in_linear_subproblem += 1;
    }
    Ok(())
}

/// Filter a `PricingType::Dual` pricing call's columns down to genuinely new
/// ones with the correct-sign reduced cost (single pass).
#[allow(clippy::too_many_arguments)]
fn filter_new_columns(
    ctx: &AttemptContext<'_>,
    pricing_solver: &mut dyn PricingSolver,
    column_pool: &mut ColumnPool,
    output: &mut ColumnGenerationOutput,
    columns: &[ColumnRef],
    duals_out: &[Value],
    cut_duals: &[(CutRef, Value)],
) -> Result<Vec<ColumnRef>> {
    let mut new_columns = Vec::new();
    for column in columns {
        if column_pool.contains(Some(&*pricing_solver), column) {
            continue;
        }
        column_pool.insert(Some(&*pricing_solver), column.clone());
        output.columns.push(column.clone());
        let reduced_cost = compute_reduced_cost(
            &*pricing_solver,
            ctx.solve_feasibility,
            column,
            duals_out,
            cut_duals,
        )?;
        if ctx.model.objective_sense.is_minimize() {
            if reduced_cost < -ctx.parameters.optimality_tolerance {
                new_columns.push(column.clone());
            }
        } else if reduced_cost > ctx.parameters.optimality_tolerance {
            new_columns.push(column.clone());
        }
    }
    Ok(new_columns)
}

/*
 * Rounding heuristic (upstream `run_rounding_heuristic`).
 */

/// Highest value `column` can be fixed to without increasing any row's or the
/// objective's infeasibility.
#[allow(clippy::too_many_arguments)]
fn rounding_heuristic_max_value(
    model: &Model,
    has_incumbent: bool,
    objective_lower_bound: Value,
    objective_upper_bound: Value,
    column: &Column,
    row_values_tmp: &[Value],
    c0_tmp: Value,
) -> Value {
    let mut value = column.upper_bound;
    for element in &column.elements {
        if element.coefficient > 0.0 {
            let v = (model.rows[element.row as usize].upper_bound
                - row_values_tmp[element.row as usize])
                / element.coefficient;
            value = value.min(v);
        } else if element.coefficient < 0.0 {
            let v = (row_values_tmp[element.row as usize]
                - model.rows[element.row as usize].lower_bound)
                / (-element.coefficient);
            value = value.min(v);
        }
    }
    if has_incumbent {
        if column.objective_coefficient > 0.0 && objective_upper_bound != f64::INFINITY {
            let v = (objective_upper_bound - c0_tmp) / column.objective_coefficient;
            value = value.min(v);
        } else if column.objective_coefficient < 0.0 && objective_lower_bound != f64::NEG_INFINITY {
            let v = (objective_lower_bound - c0_tmp) / column.objective_coefficient;
            value = value.min(v);
        }
    }
    if column.variable_type == VariableType::Integer {
        value = value.floor();
    }
    value.max(0.0)
}

/// Fix `column` at `value`, updating the row/objective values and the running
/// infeasibility incrementally.
#[allow(clippy::too_many_arguments)]
fn rounding_heuristic_fix_column(
    model: &Model,
    column: &Column,
    value: Value,
    row_values_tmp: &mut [Value],
    c0_tmp: &mut Value,
    infeasibility: &mut Value,
    row_violation_start: &[Value],
    objective_lower_bound: Value,
    objective_upper_bound: Value,
    objective_violation_start: Value,
) {
    for element in &column.elements {
        let row = element.row as usize;
        *infeasibility -= rounding_heuristic_infeasibility_contribution(
            model.rows[row].lower_bound,
            model.rows[row].upper_bound,
            row_values_tmp[row],
            row_violation_start[row],
        );
        row_values_tmp[row] += value * element.coefficient;
        *infeasibility += rounding_heuristic_infeasibility_contribution(
            model.rows[row].lower_bound,
            model.rows[row].upper_bound,
            row_values_tmp[row],
            row_violation_start[row],
        );
    }
    *infeasibility -= rounding_heuristic_infeasibility_contribution(
        objective_lower_bound,
        objective_upper_bound,
        *c0_tmp,
        objective_violation_start,
    );
    *c0_tmp += value * column.objective_coefficient;
    *infeasibility += rounding_heuristic_infeasibility_contribution(
        objective_lower_bound,
        objective_upper_bound,
        *c0_tmp,
        objective_violation_start,
    );
}

/// Run the inline rounding heuristic (upstream `run_rounding_heuristic`).
#[allow(clippy::too_many_arguments)]
fn run_rounding_heuristic(
    ctx: &AttemptContext<'_>,
    pricing_solver: &mut dyn PricingSolver,
    solver_columns: &[SolverColumn],
    solver_values: &[Value],
    duals_out: &[Value],
    cut_duals: &[(CutRef, Value)],
    column_pool: &mut ColumnPool,
    output: &mut ColumnGenerationOutput,
    timer: &Timer,
) -> Result<()> {
    let start = Instant::now();
    let model = ctx.model;
    let sense = model.objective_sense;
    let minimize = sense.is_minimize();
    let has_incumbent = output.solution.feasible();
    let incumbent = if has_incumbent {
        output.solution.objective_value()
    } else {
        0.0
    };
    let objective_lower_bound = if minimize {
        f64::NEG_INFINITY
    } else {
        incumbent
    };
    let objective_upper_bound = if minimize { incumbent } else { f64::INFINITY };

    let number_of_rows = ctx.number_of_rows;
    let mut row_violation_start = vec![0.0; number_of_rows];
    for (row_id, violation_start) in row_violation_start.iter_mut().enumerate() {
        *violation_start = rounding_heuristic_violation(
            model.rows[row_id].lower_bound,
            model.rows[row_id].upper_bound,
            ctx.row_values[row_id],
        );
    }
    let objective_violation_start = if has_incumbent {
        rounding_heuristic_violation(objective_lower_bound, objective_upper_bound, ctx.c0)
    } else {
        0.0
    };
    let mut initial_infeasibility = 0.0;
    for (row_id, row) in model.rows.iter().enumerate() {
        initial_infeasibility += rounding_heuristic_infeasibility_contribution(
            row.lower_bound,
            row.upper_bound,
            ctx.row_values[row_id],
            row_violation_start[row_id],
        );
    }
    initial_infeasibility += rounding_heuristic_infeasibility_contribution(
        objective_lower_bound,
        objective_upper_bound,
        ctx.c0,
        objective_violation_start,
    );

    if initial_infeasibility > 0.0 {
        let mut rh_row_values = ctx.row_values.to_vec();
        let mut rh_c0 = ctx.c0;
        let mut fixed_columns: Vec<(ColumnRef, Value)> = Vec::new();

        // Phase 1: greedily fix the current relaxation's own columns, by
        // decreasing value. No relaxation re-solve, no pricing call.
        let mut relaxation_columns: Vec<(ColumnRef, Value)> = Vec::new();
        for (column_id, solver_column) in solver_columns.iter().enumerate() {
            let column = match solver_column {
                SolverColumn::Real { column, .. } => column,
                SolverColumn::Dummy { .. } => continue,
            };
            let value = solver_values.get(column_id).copied().unwrap_or(0.0);
            if value.abs() < FFOT_TOL {
                continue;
            }
            relaxation_columns.push((column.clone(), value));
        }
        relaxation_columns.sort_by(|column_1, column_2| {
            column_2
                .1
                .partial_cmp(&column_1.1)
                .unwrap_or(Ordering::Equal)
        });

        let mut infeasibility = initial_infeasibility;
        let mut threshold_reached = false;
        // Estimate how many more columns would still be needed to resolve the
        // remaining infeasibility, from the marginal rate of a small trailing
        // window (not the average since the start of Phase 1).
        const RATE_WINDOW_SIZE: usize = 10;
        let mut window_start_infeasibility = initial_infeasibility;
        let mut window_start_columns: usize = 0;
        for (column, _) in &relaxation_columns {
            let value = rounding_heuristic_max_value(
                model,
                has_incumbent,
                objective_lower_bound,
                objective_upper_bound,
                column,
                &rh_row_values,
                rh_c0,
            );
            if value <= 0.0 {
                continue;
            }
            rounding_heuristic_fix_column(
                model,
                column,
                value,
                &mut rh_row_values,
                &mut rh_c0,
                &mut infeasibility,
                &row_violation_start,
                objective_lower_bound,
                objective_upper_bound,
                objective_violation_start,
            );
            fixed_columns.push((column.clone(), value));

            let window_columns = fixed_columns.len() - window_start_columns;
            let window_infeasibility_resolved = window_start_infeasibility - infeasibility;
            if window_infeasibility_resolved > 0.0 {
                let average_infeasibility_per_column =
                    window_infeasibility_resolved / window_columns as f64;
                let estimated_remaining_columns = infeasibility / average_infeasibility_per_column;
                if estimated_remaining_columns < 2.0 {
                    threshold_reached = true;
                    break;
                }
            }
            if window_columns >= RATE_WINDOW_SIZE {
                window_start_infeasibility = infeasibility;
                window_start_columns = fixed_columns.len();
            }
        }
        // Phase 1 has fixed every relaxation column it had to offer (no more
        // candidates left) but infeasibility remains: fall through to Phase 2.
        if !threshold_reached && infeasibility > 0.0 {
            threshold_reached = true;
        }

        if threshold_reached {
            // Phase 2: complete the solution with a fix/price/fix loop.
            if infeasibility > 0.0 {
                loop {
                    let pricing_output = pricing_solver.solve_pricing(PricingInput {
                        solve_feasibility: false,
                        fixed_columns: &fixed_columns,
                        branching_decisions: &ctx.parameters.branching_decisions,
                        tabu: &ctx.parameters.tabu,
                        duals: duals_out,
                        cut_duals,
                        pricing_type: PricingType::Primal,
                        overcost_goal: no_overcost_goal(sense),
                    })?;
                    let mut new_columns: Vec<ColumnRef> = Vec::new();
                    for column in pricing_output.columns {
                        if column.elements.is_empty() {
                            continue;
                        }
                        column_pool.insert(Some(&*pricing_solver), column.clone());
                        output.columns.push(column.clone());
                        // The pricing solver may still return tabu columns;
                        // filter them here since the greedy fixing below has
                        // no other check.
                        if ctx.parameters.tabu.contains(&column) {
                            continue;
                        }
                        new_columns.push(column);
                    }
                    if new_columns.is_empty() {
                        break;
                    }
                    // Sort new columns by reduced cost, using the real duals.
                    let mut keyed_columns: Vec<(ColumnRef, Value)> =
                        Vec::with_capacity(new_columns.len());
                    for column in new_columns {
                        let reduced_cost = compute_reduced_cost(
                            &*pricing_solver,
                            false,
                            &column,
                            duals_out,
                            cut_duals,
                        )?;
                        keyed_columns.push((column, reduced_cost));
                    }
                    keyed_columns.sort_by(|column_1, column_2| {
                        if minimize {
                            column_1
                                .1
                                .partial_cmp(&column_2.1)
                                .unwrap_or(Ordering::Equal)
                        } else {
                            column_2
                                .1
                                .partial_cmp(&column_1.1)
                                .unwrap_or(Ordering::Equal)
                        }
                    });
                    let mut has_fixed = false;
                    for (column, _) in &keyed_columns {
                        let value = rounding_heuristic_max_value(
                            model,
                            has_incumbent,
                            objective_lower_bound,
                            objective_upper_bound,
                            column,
                            &rh_row_values,
                            rh_c0,
                        );
                        if value <= 0.0 {
                            continue;
                        }
                        rounding_heuristic_fix_column(
                            model,
                            column,
                            value,
                            &mut rh_row_values,
                            &mut rh_c0,
                            &mut infeasibility,
                            &row_violation_start,
                            objective_lower_bound,
                            objective_upper_bound,
                            objective_violation_start,
                        );
                        fixed_columns.push((column.clone(), value));
                        has_fixed = true;
                        if infeasibility <= 0.0 {
                            break;
                        }
                    }
                    if !has_fixed || infeasibility <= 0.0 {
                        break;
                    }
                }
            }

            // Build and check the candidate solution; `Solution::feasible` is
            // the sole authority on whether it is reported.
            let mut solution_builder = SolutionBuilder::for_model(model);
            for (column, value) in &ctx.parameters.fixed_columns {
                solution_builder.add_column(column.clone(), *value);
            }
            for (column, value) in &fixed_columns {
                solution_builder.add_column(column.clone(), *value);
            }
            let solution = solution_builder.build();
            if solution.feasible() {
                output.update_solution(
                    &ctx.parameters.new_solution_callback,
                    solution,
                    timer.elapsed(),
                );
            }
        }
    }

    output.time_rounding_heuristic += start.elapsed().as_secs_f64();
    Ok(())
}

/// Result of one column-generation attempt.
struct AttemptResult {
    /// `true` iff the relaxation still needs dummy columns.
    has_dummy_column: bool,
    /// `true` iff the timer or the iteration limit fired mid-attempt.
    stop_now: bool,
}

/// Build a master LP from `ctx.initial_columns` (plus static/fixed columns and
/// dummy columns for any row/cut fixed/initial columns alone can't satisfy),
/// run column generation on it to convergence, and report whether the result
/// still needs dummy columns.
#[allow(clippy::too_many_arguments)]
fn run_column_generation_attempt(
    ctx: &AttemptContext<'_>,
    pricing_solver: &mut dyn PricingSolver,
    number_of_dual_pricing_calls: &mut Counter,
    column_pool: &mut ColumnPool,
    output: &mut ColumnGenerationOutput,
    timer: &Timer,
) -> Result<AttemptResult> {
    let sense = ctx.model.objective_sense;
    let minimize = sense.is_minimize();
    let mut result = AttemptResult {
        has_dummy_column: false,
        stop_now: false,
    };

    // LP rows: residual model rows followed by the active cut rows.
    let mut lp_row_lower_bounds: Vec<Value> = ctx.new_row_lower_bounds.to_vec();
    lp_row_lower_bounds.extend_from_slice(ctx.new_cut_lower_bounds);
    let mut lp_row_upper_bounds: Vec<Value> = ctx.new_row_upper_bounds.to_vec();
    lp_row_upper_bounds.extend_from_slice(ctx.new_cut_upper_bounds);

    // Bound on the best possible reduced cost over the whole attempt.
    #[allow(unused_assignments)]
    let mut overcost: Value = if minimize {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };

    let start_lp_construction = Instant::now();
    output.number_of_columns_in_linear_subproblem = 0;

    // Columns ruled out by `infeasible_columns`: excluded from the LP and
    // removed from the pool (if still present by identity).
    let mut candidate_columns: Vec<ColumnRef> = ctx.model.static_columns.clone();
    candidate_columns.extend(ctx.initial_columns.iter().cloned());
    candidate_columns.extend(column_pool.iter().cloned());
    let infeasible_columns_vector = pricing_solver.infeasible_columns(
        &candidate_columns,
        &ctx.parameters.fixed_columns,
        &ctx.parameters.branching_decisions,
    );
    let mut infeasible_columns = ColumnPtrSet::with_capacity(infeasible_columns_vector.len());
    for column in &infeasible_columns_vector {
        infeasible_columns.insert(column);
    }
    for column in &infeasible_columns_vector {
        column_pool.remove_pointer(column);
    }

    let mut solver_columns: Vec<SolverColumn> = Vec::new();
    let mut solver_generated: HashSet<usize> = HashSet::new();

    // Dummy columns (feasibility phase only).
    if ctx.solve_feasibility {
        let dummy_objective = if minimize { 1.0 } else { -1.0 };
        for row_id in 0..ctx.new_number_of_rows {
            if ctx.new_row_lower_bounds[row_id] > 0.0 {
                solver_columns.push(SolverColumn::Dummy {
                    row: row_id,
                    coefficient: ctx.new_row_lower_bounds[row_id],
                    objective: dummy_objective,
                });
                output.number_of_columns_in_linear_subproblem += 1;
            }
            if ctx.new_row_upper_bounds[row_id] < 0.0 {
                solver_columns.push(SolverColumn::Dummy {
                    row: row_id,
                    coefficient: ctx.new_row_upper_bounds[row_id],
                    objective: dummy_objective,
                });
                output.number_of_columns_in_linear_subproblem += 1;
            }
        }
        for cut_pos in 0..ctx.solver_cuts.len() {
            let cut_row_id = ctx.new_number_of_rows + cut_pos;
            if ctx.new_cut_lower_bounds[cut_pos] > 0.0 {
                solver_columns.push(SolverColumn::Dummy {
                    row: cut_row_id,
                    coefficient: ctx.new_cut_lower_bounds[cut_pos],
                    objective: dummy_objective,
                });
                output.number_of_columns_in_linear_subproblem += 1;
            }
            if ctx.new_cut_upper_bounds[cut_pos] < 0.0 {
                solver_columns.push(SolverColumn::Dummy {
                    row: cut_row_id,
                    coefficient: ctx.new_cut_upper_bounds[cut_pos],
                    objective: dummy_objective,
                });
                output.number_of_columns_in_linear_subproblem += 1;
            }
        }
    }

    // Static columns.
    for column in &ctx.model.static_columns {
        ctx.model.check_column(column)?;
        let mut is_fixed = false;
        for (fixed_column, _) in &ctx.parameters.fixed_columns {
            if same_column(fixed_column, column) {
                is_fixed = true;
                break;
            }
        }
        if is_fixed {
            continue;
        }
        if infeasible_columns.contains(column) {
            continue;
        }
        if !column_is_addable(ctx, column)? {
            continue;
        }
        solver_columns.push(SolverColumn::Real {
            column: column.clone(),
            generated: false,
        });
        output.number_of_columns_in_linear_subproblem += 1;
    }

    // Initial columns (all at once).
    for column in ctx.initial_columns {
        ctx.model.check_generated_column(column)?;
        if infeasible_columns.contains(column) {
            continue;
        }
        if ctx.parameters.tabu.contains(column) {
            continue;
        }
        if !column_is_addable(ctx, column)? {
            continue;
        }
        solver_columns.push(SolverColumn::Real {
            column: column.clone(),
            generated: true,
        });
        solver_generated.insert(column_ptr(column));
        output.number_of_columns_in_linear_subproblem += 1;
    }
    output.time_lp_construction += start_lp_construction.elapsed().as_secs_f64();

    // Duals given to the pricing solver. All vectors are indexed by model row.
    let mut duals_sep = vec![0.0; ctx.number_of_rows];
    let mut duals_in = vec![0.0; ctx.number_of_rows];
    let mut duals_out = vec![0.0; ctx.number_of_rows];
    let mut duals_tilde = vec![0.0; ctx.number_of_rows];
    let mut duals_g = vec![0.0; ctx.number_of_rows];
    let mut rho = vec![0.0; ctx.number_of_rows];
    let mut lagrangian_constraint_values = vec![0.0; ctx.number_of_rows];
    let mut subgradient = vec![0.0; ctx.number_of_rows];
    let mut cut_duals: Vec<(CutRef, Value)> = ctx
        .solver_cuts
        .iter()
        .map(|(cut, _)| (cut.clone(), 0.0))
        .collect();
    let mut alpha = ctx.parameters.static_wentges_smoothing_parameter;
    let mut bound_state = BoundState::new(ctx.number_of_rows);

    // Whether the previous iteration had to call the pricing solver (as
    // opposed to finding enough columns from the column pool alone). Gates the
    // rounding heuristic.
    let mut pricing_called_previous_iteration = true;

    // Last successful master solve, used to build the relaxation solution.
    #[allow(unused_assignments)]
    let mut master: Option<MasterSolution> = None;

    'outer: loop {
        let mut cg_iteration: Counter = 1;
        loop {
            // Solve the master LP.
            let time_limit = {
                let remaining = timer.remaining();
                if remaining.is_finite() {
                    Some(remaining.max(0.001))
                } else {
                    None
                }
            };
            let start_lpsolve = Instant::now();
            let solved = solve_master_lp(
                sense,
                ctx.solve_feasibility,
                &solver_columns,
                &lp_row_lower_bounds,
                &lp_row_upper_bounds,
                ctx.new_row_indices,
                ctx.new_number_of_rows,
                ctx.solver_cuts,
                pricing_solver,
                time_limit,
            )?;
            output.time_lpsolve += start_lpsolve.elapsed().as_secs_f64();
            match solved.status {
                LpStatus::Optimal => {}
                LpStatus::Infeasible => {
                    if ctx.solve_feasibility {
                        // Even the relaxation with dummy columns is
                        // infeasible: the original problem is infeasible.
                        output.update_bound(
                            &ctx.parameters.new_bound_callback,
                            sense.infinity(),
                            timer.elapsed(),
                        );
                        output.relaxation_solution_is_feasible = false;
                        result.stop_now = true;
                        return Ok(result);
                    }
                    return Err(Error::invalid(
                        "column generation: optimality-phase master LP infeasible",
                    ));
                }
                _ => {
                    // Time limit or solver error: no primal solution can be
                    // trusted.
                    let mut solution_builder = SolutionBuilder::for_model(ctx.model);
                    for (column, value) in &ctx.parameters.fixed_columns {
                        solution_builder.add_column(column.clone(), *value);
                    }
                    output.relaxation_solution = solution_builder.build();
                    result.stop_now = true;
                    return Ok(result);
                }
            }
            output.relaxation_solution_value = ctx.c0 + solved.objective;
            let solver_objective = solved.objective;
            master = Some(solved);
            output.number_of_column_generation_iterations += 1;

            if timer.needs_to_end() {
                break;
            }
            if ctx.parameters.maximum_number_of_iterations != -1
                && output.number_of_column_generation_iterations
                    >= ctx.parameters.maximum_number_of_iterations
            {
                break;
            }

            // Zero-pricing-calls short circuit: if this is Phase 1's very
            // first LP solve (built only from already-known columns) and it is
            // already dummy-free, stop right here.
            if ctx.solve_feasibility && cg_iteration == 1 {
                let master_values = &master.as_ref().expect("master solution").values;
                let mut has_dummy_column_now = false;
                let mut nonzero_real_columns_now: Vec<ColumnRef> = Vec::new();
                for (column_id, solver_column) in solver_columns.iter().enumerate() {
                    if master_values.get(column_id).copied().unwrap_or(0.0).abs() < FFOT_TOL {
                        continue;
                    }
                    match solver_column {
                        SolverColumn::Dummy { .. } => {
                            has_dummy_column_now = true;
                            break;
                        }
                        SolverColumn::Real { column, .. } => {
                            nonzero_real_columns_now.push(column.clone())
                        }
                    }
                }
                if !has_dummy_column_now {
                    let (ok, elapsed) = verify_dummy_free(
                        sense,
                        pricing_solver,
                        &nonzero_real_columns_now,
                        &solver_generated,
                        ctx.new_row_indices,
                        ctx.new_number_of_rows,
                        ctx.solver_cuts,
                        &lp_row_lower_bounds,
                        &lp_row_upper_bounds,
                    )?;
                    output.time_dummy_free_verification += elapsed;
                    if ok {
                        break;
                    }
                }
            }

            // Retrieve duals from the master solve.
            {
                let master_solution = master.as_ref().expect("master solution");
                for row_pos in 0..ctx.new_number_of_rows {
                    duals_out[ctx.new_rows[row_pos]] = master_solution.duals[row_pos];
                }
                for (cut_pos, cut_dual) in cut_duals.iter_mut().enumerate() {
                    cut_dual.1 = master_solution.duals[ctx.new_number_of_rows + cut_pos];
                }
            }

            if !ctx.solve_feasibility
                && ctx.parameters.rounding_heuristic != Activation::Never
                && pricing_called_previous_iteration
            {
                let values = master.as_ref().expect("master solution").values.clone();
                run_rounding_heuristic(
                    ctx,
                    pricing_solver,
                    &solver_columns,
                    &values,
                    &duals_out,
                    &cut_duals,
                    column_pool,
                    output,
                    timer,
                )?;
            }

            let mut new_columns: Vec<ColumnRef> = Vec::new();
            let mut pricing_lagrangian_column_values: Vec<Value> = Vec::new();

            // Search for new columns from the column pool.
            let start_column_pool_search = Instant::now();
            for column in column_pool.iter() {
                if solver_generated.contains(&column_ptr(column)) {
                    continue;
                }
                if ctx.parameters.tabu.contains(column) {
                    continue;
                }
                let reduced_cost = compute_reduced_cost(
                    &*pricing_solver,
                    ctx.solve_feasibility,
                    column,
                    &duals_out,
                    &cut_duals,
                )?;
                if minimize && reduced_cost < -ctx.parameters.optimality_tolerance {
                    new_columns.push(column.clone());
                }
                if !minimize && reduced_cost > ctx.parameters.optimality_tolerance {
                    new_columns.push(column.clone());
                }
            }
            output.time_column_pool_search += start_column_pool_search.elapsed().as_secs_f64();

            // Whether the current LP value already matches the previous
            // cutting-plane round's optimal value (then pricing may be
            // skipped).
            let already_matches_previous_cutting_plane_round = !ctx.solve_feasibility
                && ctx.previous_cutting_plane_relaxation_value.is_finite()
                && if minimize {
                    output.relaxation_solution_value <= ctx.previous_cutting_plane_relaxation_value
                } else {
                    output.relaxation_solution_value >= ctx.previous_cutting_plane_relaxation_value
                };

            let call_pricing =
                new_columns.is_empty() && !already_matches_previous_cutting_plane_round;
            pricing_called_previous_iteration = call_pricing;

            if call_pricing {
                if ctx.parameters.wentges_smoothing_best_bound_center
                    && bound_state.has_best_bound_duals
                {
                    duals_in.copy_from_slice(&bound_state.best_bound_duals);
                } else {
                    duals_in.copy_from_slice(&duals_sep);
                }

                let mut k: Counter = 1;
                loop {
                    if k > 1 {
                        output.number_of_mispricings += 1;
                    }
                    let alpha_cur = (1.0 - (k as f64) * (1.0 - alpha) - FFOT_TOL).max(0.0);
                    let mut beta = ctx.parameters.static_directional_smoothing_parameter;
                    if cg_iteration == 1
                        || norm_rows(ctx.new_rows, &subgradient) == 0.0
                        || norm_rows_between(ctx.new_rows, &duals_in, &duals_out) == 0.0
                        || k > 1
                        || (!ctx.parameters.automatic_directional_smoothing && beta == 0.0)
                    {
                        for &row_id in ctx.new_rows {
                            duals_sep[row_id] = alpha_cur * duals_in[row_id]
                                + (1.0 - alpha_cur) * duals_out[row_id];
                        }
                    } else {
                        // Directional smoothing.
                        for &row_id in ctx.new_rows {
                            duals_tilde[row_id] = alpha_cur * duals_in[row_id]
                                + (1.0 - alpha_cur) * duals_out[row_id];
                        }
                        let coef_g = norm_rows_between(ctx.new_rows, &duals_in, &duals_out)
                            / norm_rows(ctx.new_rows, &subgradient);
                        for &row_id in ctx.new_rows {
                            duals_g[row_id] = duals_in[row_id] + coef_g * subgradient[row_id];
                        }
                        if ctx.parameters.automatic_directional_smoothing {
                            let mut dot_product = 0.0;
                            for &row_id in ctx.new_rows {
                                dot_product += (duals_out[row_id] - duals_in[row_id])
                                    * (duals_g[row_id] - duals_in[row_id]);
                            }
                            beta = dot_product
                                / norm_rows_between(ctx.new_rows, &duals_in, &duals_out)
                                / norm_rows_between(ctx.new_rows, &duals_in, &duals_g);
                            beta = beta.clamp(0.0, 1.0);
                        }
                        for &row_id in ctx.new_rows {
                            rho[row_id] = beta * duals_g[row_id] + (1.0 - beta) * duals_out[row_id];
                        }
                        let norm_rho = norm_rows_between(ctx.new_rows, &duals_in, &rho);
                        if norm_rho < FFOT_TOL {
                            // rho ~ duals_in: fall back to plain Wentges.
                            for &row_id in ctx.new_rows {
                                duals_sep[row_id] = duals_tilde[row_id];
                            }
                        } else {
                            let coef_sep =
                                norm_rows_between(ctx.new_rows, &duals_in, &duals_tilde) / norm_rho;
                            for &row_id in ctx.new_rows {
                                duals_sep[row_id] =
                                    duals_in[row_id] + coef_sep * (rho[row_id] - duals_in[row_id]);
                            }
                        }
                    }

                    // Call the pricing solver on the separation point.
                    let start_pricing = Instant::now();
                    let mut all_columns: Vec<ColumnRef> = Vec::new();
                    let use_internal_diving = ctx.parameters.internal_diving == Activation::Always
                        || (ctx.parameters.internal_diving == Activation::Initial
                            && ctx.cutting_plane_iteration == 0);
                    if !use_internal_diving {
                        let pricing_output = pricing_solver.solve_pricing(PricingInput {
                            solve_feasibility: ctx.solve_feasibility,
                            fixed_columns: &ctx.parameters.fixed_columns,
                            branching_decisions: &ctx.parameters.branching_decisions,
                            tabu: &ctx.parameters.tabu,
                            duals: &duals_sep,
                            cut_duals: &cut_duals,
                            pricing_type: PricingType::Primal,
                            overcost_goal: no_overcost_goal(sense),
                        })?;
                        all_columns = pricing_output.columns;
                        overcost = pricing_output.overcost;
                        apply_overcost(
                            ctx,
                            pricing_solver,
                            &solver_columns,
                            solver_objective,
                            overcost,
                            output,
                            &duals_sep,
                            &duals_out,
                            &cut_duals,
                            &mut bound_state,
                            timer.elapsed(),
                        )?;
                        pricing_lagrangian_column_values = pricing_output.lagrangian_column_values;
                        for column in &all_columns {
                            ctx.model.check_generated_column(column)?;
                        }
                    } else {
                        // Internal diving: call the pricing solver repeatedly
                        // to greedily fix columns as it goes.
                        let mut row_values_tmp = ctx.row_values.to_vec();
                        let mut fixed_columns_tmp = ctx.parameters.fixed_columns.clone();
                        let mut first_pricing_call = true;
                        loop {
                            let pricing_output = pricing_solver.solve_pricing(PricingInput {
                                solve_feasibility: ctx.solve_feasibility,
                                fixed_columns: &fixed_columns_tmp,
                                branching_decisions: &ctx.parameters.branching_decisions,
                                tabu: &ctx.parameters.tabu,
                                duals: &duals_sep,
                                cut_duals: &cut_duals,
                                pricing_type: PricingType::Primal,
                                overcost_goal: no_overcost_goal(sense),
                            })?;
                            let pricing_columns = pricing_output.columns;
                            if first_pricing_call {
                                overcost = pricing_output.overcost;
                                apply_overcost(
                                    ctx,
                                    pricing_solver,
                                    &solver_columns,
                                    solver_objective,
                                    overcost,
                                    output,
                                    &duals_sep,
                                    &duals_out,
                                    &cut_duals,
                                    &mut bound_state,
                                    timer.elapsed(),
                                )?;
                                pricing_lagrangian_column_values =
                                    pricing_output.lagrangian_column_values;
                                first_pricing_call = false;
                            }
                            for column in &pricing_columns {
                                ctx.model.check_generated_column(column)?;
                            }
                            let mut candidates: Vec<ColumnRef> = Vec::new();
                            for column in pricing_columns {
                                if column.elements.is_empty() {
                                    continue;
                                }
                                all_columns.push(column.clone());
                                // Tabu columns are harmless in `all_columns`
                                // (the pool-membership check skips them), but
                                // must not be greedily fixed below.
                                if ctx.parameters.tabu.contains(&column) {
                                    continue;
                                }
                                candidates.push(column);
                            }
                            if candidates.is_empty() {
                                break;
                            }
                            // Sort new columns by reduced cost.
                            let mut keyed_columns: Vec<(ColumnRef, Value)> =
                                Vec::with_capacity(candidates.len());
                            for column in candidates {
                                let reduced_cost = compute_reduced_cost(
                                    &*pricing_solver,
                                    ctx.solve_feasibility,
                                    &column,
                                    &duals_out,
                                    &cut_duals,
                                )?;
                                keyed_columns.push((column, reduced_cost));
                            }
                            keyed_columns.sort_by(|column_1, column_2| {
                                if minimize {
                                    column_1
                                        .1
                                        .partial_cmp(&column_2.1)
                                        .unwrap_or(Ordering::Equal)
                                } else {
                                    column_2
                                        .1
                                        .partial_cmp(&column_1.1)
                                        .unwrap_or(Ordering::Equal)
                                }
                            });
                            let mut has_fixed = false;
                            for (column, _) in &keyed_columns {
                                let mut value = f64::INFINITY;
                                for element in &column.elements {
                                    let row = &ctx.model.rows[element.row as usize];
                                    let v = if element.coefficient > 0.0 {
                                        (row.upper_bound - row_values_tmp[element.row as usize])
                                            / element.coefficient
                                    } else {
                                        (row_values_tmp[element.row as usize] - row.lower_bound)
                                            / (-element.coefficient)
                                    };
                                    value = value.min(v.floor());
                                }
                                if value > 0.0 {
                                    for element in &column.elements {
                                        row_values_tmp[element.row as usize] +=
                                            value * element.coefficient;
                                    }
                                    fixed_columns_tmp.push((column.clone(), value));
                                    has_fixed = true;
                                }
                            }
                            if !has_fixed {
                                break;
                            }
                        }
                    }
                    output.time_pricing += start_pricing.elapsed().as_secs_f64();
                    output.number_of_pricings += 1;
                    if alpha_cur == 0.0 && beta == 0.0 {
                        output.number_of_no_stab_pricings += 1;
                    }

                    // Look for negative-reduced-cost columns.
                    for column in all_columns {
                        if column_pool.contains(Some(&*pricing_solver), &column) {
                            continue;
                        }
                        column_pool.insert(Some(&*pricing_solver), column.clone());
                        output.columns.push(column.clone());
                        let reduced_cost = compute_reduced_cost(
                            &*pricing_solver,
                            ctx.solve_feasibility,
                            &column,
                            &duals_out,
                            &cut_duals,
                        )?;
                        let is_improving = if minimize {
                            reduced_cost < -ctx.parameters.optimality_tolerance
                        } else {
                            reduced_cost > ctx.parameters.optimality_tolerance
                        };
                        if is_improving {
                            new_columns.push(column);
                        }
                    }

                    if !new_columns.is_empty() || (alpha_cur == 0.0 && beta == 0.0) {
                        if k == 1 {
                            output.number_of_first_try_pricings += 1;
                        }
                        break;
                    }
                    k += 1;
                }
            }

            output.time = timer.elapsed();
            print_column_generation_iteration(
                ctx.parameters,
                output.number_of_column_generation_iterations,
                output.number_of_columns_in_linear_subproblem,
                output,
            );
            ctx.parameters.iteration_callback.as_ref()(output);

            if output.optimal()
                || cutoff_reached(sense, ctx.parameters.objective_cutoff, output.bound)
            {
                break;
            }

            // Stop if no negative reduced cost column has been found.
            if new_columns.is_empty() {
                break;
            }

            // Lagrangian constraint values for the subgradient.
            lagrangian_constraint_values.fill(0.0);
            if pricing_lagrangian_column_values.len() == ctx.number_of_rows {
                lagrangian_constraint_values.copy_from_slice(&pricing_lagrangian_column_values);
            } else {
                for column in &new_columns {
                    for element in &column.elements {
                        lagrangian_constraint_values[element.row as usize] += element.coefficient;
                    }
                }
            }
            for row_pos in 0..ctx.new_number_of_rows {
                let row_id = ctx.new_rows[row_pos];
                subgradient[row_id] = (ctx.new_row_upper_bounds[row_pos]
                    - lagrangian_constraint_values[row_id])
                    .min(0.0)
                    + (ctx.new_row_lower_bounds[row_pos] - lagrangian_constraint_values[row_id])
                        .max(0.0);
            }

            // Adjust alpha.
            if ctx.parameters.self_adjusting_wentges_smoothing
                && norm_rows_between(ctx.new_rows, &duals_in, &duals_sep) != 0.0
            {
                let mut v = 0.0;
                for &row_id in ctx.new_rows {
                    v += subgradient[row_id] * (duals_out[row_id] - duals_in[row_id]);
                }
                if v > 0.0 {
                    alpha = (alpha - 0.1).max(0.0);
                } else {
                    alpha = (alpha + (1.0 - alpha) * 0.1).min(0.99);
                }
            }

            // Add new columns to the linear program.
            add_columns_to_solver(
                ctx,
                &mut solver_columns,
                &mut solver_generated,
                &new_columns,
                output,
            )?;

            cg_iteration += 1;
        }

        // Compute the relaxation solution.
        let master_solution = master.as_ref().expect("master solution");
        let values = master_solution.values.clone();
        let solver_objective = master_solution.objective;
        let mut solution_builder = SolutionBuilder::for_model(ctx.model);
        for (column, value) in &ctx.parameters.fixed_columns {
            solution_builder.add_column(column.clone(), *value);
        }
        let mut has_dummy_column = false;
        let mut nonzero_real_columns: Vec<ColumnRef> = Vec::new();
        for (column_id, solver_column) in solver_columns.iter().enumerate() {
            let value = values.get(column_id).copied().unwrap_or(0.0);
            if value.abs() < FFOT_TOL {
                continue;
            }
            match solver_column {
                SolverColumn::Dummy { .. } => has_dummy_column = true,
                SolverColumn::Real { column, .. } => {
                    if value > column.upper_bound + FFOT_TOL {
                        return Err(Error::invalid(format!(
                            "column generation: primal value {} exceeds the upper bound {} of column {:?}",
                            value, column.upper_bound, column
                        )));
                    }
                    solution_builder.add_column(column.clone(), value);
                    if ctx.solve_feasibility {
                        nonzero_real_columns.push(column.clone());
                    }
                }
            }
        }

        // The magnitude check above can under-report dummy-column usage:
        // confirm the dummy-free verdict before trusting it.
        if ctx.solve_feasibility && !has_dummy_column {
            let (ok, elapsed) = verify_dummy_free(
                sense,
                pricing_solver,
                &nonzero_real_columns,
                &solver_generated,
                ctx.new_row_indices,
                ctx.new_number_of_rows,
                ctx.solver_cuts,
                &lp_row_lower_bounds,
                &lp_row_upper_bounds,
            )?;
            output.time_dummy_free_verification += elapsed;
            if !ok {
                has_dummy_column = true;
            }
        }

        if timer.needs_to_end() {
            output.relaxation_solution = solution_builder.build();
            result.stop_now = true;
            return Ok(result);
        }
        if ctx.parameters.maximum_number_of_iterations != -1
            && output.number_of_column_generation_iterations
                > ctx.parameters.maximum_number_of_iterations
        {
            output.relaxation_solution = solution_builder.build();
            result.stop_now = true;
            return Ok(result);
        }

        output.relaxation_solution = solution_builder.build();
        output.relaxation_solution_is_feasible = !has_dummy_column;

        // Dual-oriented pricing escalation: worth trying only when succeeding
        // there could change the outcome for this node.
        let eligible_for_dual_pricing = if ctx.solve_feasibility {
            has_dummy_column
        } else {
            cutoff_reached(
                sense,
                ctx.parameters.objective_cutoff,
                output.relaxation_solution_value,
            )
        };
        if eligible_for_dual_pricing
            && pricing_solver.has_pricing_bound()
            && *number_of_dual_pricing_calls < 2
        {
            *number_of_dual_pricing_calls += 1;
            let dual_pricing_overcost_goal = if ctx.solve_feasibility {
                (if minimize { FFOT_TOL } else { -FFOT_TOL }) - solver_objective
            } else {
                ctx.parameters.objective_cutoff + (if minimize { -FFOT_TOL } else { FFOT_TOL })
                    - output.relaxation_solution_value
            };
            let start_pricing = Instant::now();
            let pricing_output = pricing_solver.solve_pricing(PricingInput {
                solve_feasibility: ctx.solve_feasibility,
                fixed_columns: &ctx.parameters.fixed_columns,
                branching_decisions: &ctx.parameters.branching_decisions,
                tabu: &ctx.parameters.tabu,
                duals: &duals_out,
                cut_duals: &cut_duals,
                pricing_type: PricingType::Dual,
                overcost_goal: dual_pricing_overcost_goal,
            })?;
            let dual_pricing_time = start_pricing.elapsed().as_secs_f64();
            output.time_pricing += dual_pricing_time;
            output.time_dual_pricing += dual_pricing_time;
            output.number_of_pricings += 1;
            output.number_of_dual_pricings += 1;
            for column in &pricing_output.columns {
                ctx.model.check_generated_column(column)?;
            }
            apply_overcost(
                ctx,
                pricing_solver,
                &solver_columns,
                solver_objective,
                pricing_output.overcost,
                output,
                &duals_out,
                &duals_out,
                &cut_duals,
                &mut bound_state,
                timer.elapsed(),
            )?;
            let dual_new_columns = filter_new_columns(
                ctx,
                pricing_solver,
                column_pool,
                output,
                &pricing_output.columns,
                &duals_out,
                &cut_duals,
            )?;
            if !dual_new_columns.is_empty() {
                add_columns_to_solver(
                    ctx,
                    &mut solver_columns,
                    &mut solver_generated,
                    &dual_new_columns,
                    output,
                )?;
                continue 'outer;
            }
        }

        // Only meaningful to check for Phase 2: guaranteed feasible by
        // construction.
        if !ctx.solve_feasibility && !output.relaxation_solution.feasible_relaxation() {
            return Err(Error::invalid(
                "column generation: infeasible relaxation solution",
            ));
        }

        result.has_dummy_column = has_dummy_column;
        break 'outer;
    }

    Ok(result)
}

/// Solve the column-generation model, as upstream `column_generation()`.
///
/// The pricing solver is taken out of `model` for the duration of the call (so
/// that the immutable model can be borrowed while the solver is mutated) and
/// put back before returning, including on error.
pub fn column_generation(
    model: &mut Model,
    parameters: &ColumnGenerationParameters,
) -> Result<ColumnGenerationOutput> {
    let mut pricing_solver = model
        .take_pricing_solver()
        .ok_or_else(|| Error::invalid("column_generation: the model has no pricing solver"))?;
    let result = column_generation_with(model, &mut *pricing_solver, parameters);
    model.set_pricing_solver(pricing_solver);
    result
}

/// Column generation over a model whose pricing solver is passed separately.
pub fn column_generation_with(
    model: &Model,
    pricing_solver: &mut dyn PricingSolver,
    parameters: &ColumnGenerationParameters,
) -> Result<ColumnGenerationOutput> {
    let timer = Timer::new(parameters.time_limit);
    let mut output = ColumnGenerationOutput::for_model(model);
    print_algorithm_start(model, parameters, "Column generation");
    print_column_generation_header(parameters);

    let number_of_rows = model.rows.len();

    // Compute row values of the fixed columns.
    let mut row_values = vec![0.0; number_of_rows];
    let mut c0 = 0.0;
    for (column, value) in &parameters.fixed_columns {
        for element in &column.elements {
            if element.row < 0 || element.row as usize >= number_of_rows {
                return Err(Error::invalid(format!(
                    "column generation: invalid row index {} in fixed column {:?}",
                    element.row, column
                )));
            }
            row_values[element.row as usize] += value * element.coefficient;
        }
        c0 += value * column.objective_coefficient;
    }

    // Compute the residual rows.
    let mut new_row_indices = vec![-1 as RowIdx; number_of_rows];
    let mut new_rows: Vec<usize> = Vec::new();
    for row_id in 0..number_of_rows {
        let row = &model.rows[row_id];
        if row.coefficient_lower_bound >= 0.0
            && row_values[row_id] > row.upper_bound + row.feasibility_tolerance
        {
            // Infeasible: the fixed columns alone already violate this row.
            output.update_bound(
                &parameters.new_bound_callback,
                model.objective_sense.infinity(),
                timer.elapsed(),
            );
            return Ok(output);
        }
        if row.coefficient_lower_bound >= 0.0
            && row_values[row_id] >= row.upper_bound - row.feasibility_tolerance
        {
            continue;
        }
        new_row_indices[row_id] = new_rows.len() as RowIdx;
        new_rows.push(row_id);
    }
    let new_number_of_rows = new_rows.len();
    if new_number_of_rows == 0 {
        return Ok(output);
    }

    // Compute the residual row bounds.
    let mut new_row_lower_bounds = vec![0.0; new_number_of_rows];
    let mut new_row_upper_bounds = vec![0.0; new_number_of_rows];
    for row_pos in 0..new_number_of_rows {
        let row_id = new_rows[row_pos];
        new_row_lower_bounds[row_pos] = model.rows[row_id].lower_bound - row_values[row_id];
        new_row_upper_bounds[row_pos] = model.rows[row_id].upper_bound - row_values[row_id];
    }

    // Column pool, deduplicated by content.
    let mut column_pool = ColumnPool::new();
    let mut infeasible_pool_columns = ColumnPtrSet::new();
    if !parameters.column_pool.is_empty() {
        for column in pricing_solver.infeasible_columns(
            &parameters.column_pool,
            &parameters.fixed_columns,
            &parameters.branching_decisions,
        ) {
            infeasible_pool_columns.insert(&column);
        }
    }
    for column in &parameters.column_pool {
        if infeasible_pool_columns.contains(column) {
            continue;
        }
        let mut ok = true;
        for element in &column.elements {
            if element.row < 0 || element.row as usize >= number_of_rows {
                ok = false;
                break;
            }
            let row = element.row as usize;
            if model.rows[row].coefficient_lower_bound >= 0.0
                && column.variable_type == VariableType::Integer
                && row_values[row] > 0.0
                && row_values[row] + element.coefficient > model.rows[row].upper_bound
            {
                ok = false;
                break;
            }
            if new_row_indices[row] < 0 {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        column_pool.insert(Some(&*pricing_solver), column.clone());
    }

    // Active cuts, each paired with the relaxation's objective value at the
    // point it joined.
    let mut solver_cuts: Vec<(CutRef, Value)> = parameters
        .initial_cuts
        .iter()
        .map(|cut| (cut.clone(), model.objective_sense.default_bound()))
        .collect();
    let mut pending_separated_cuts: Vec<CutRef> = Vec::new();
    let mut initial_columns: Vec<ColumnRef> = parameters.initial_columns.clone();

    let mut number_of_dual_pricing_calls: Counter = 0;
    let no_previous_cutting_plane_relaxation_value = if model.objective_sense.is_minimize() {
        f64::INFINITY
    } else {
        f64::NEG_INFINITY
    };
    let mut previous_cutting_plane_relaxation_value = no_previous_cutting_plane_relaxation_value;

    // Loop for cutting planes.
    let mut cutting_plane_iteration: Counter = 0;
    loop {
        let pricing_may_be_skipped =
            previous_cutting_plane_relaxation_value != no_previous_cutting_plane_relaxation_value;

        if cutting_plane_iteration > 0 {
            print_column_generation_cutting_plane_header(parameters, cutting_plane_iteration);
            parameters.cutting_plane_callback.as_ref()(cutting_plane_iteration);
        }

        // Residual cut bounds, after subtracting the fixed columns.
        let mut new_cut_lower_bounds = vec![0.0; solver_cuts.len()];
        let mut new_cut_upper_bounds = vec![0.0; solver_cuts.len()];
        for (cut_pos, (cut, _)) in solver_cuts.iter().enumerate() {
            let mut cut_fixed_value = 0.0;
            for (column, value) in &parameters.fixed_columns {
                cut_fixed_value += value * pricing_solver.coefficient(cut, column)?;
            }
            new_cut_lower_bounds[cut_pos] = cut.lower_bound - cut_fixed_value;
            new_cut_upper_bounds[cut_pos] = cut.upper_bound - cut_fixed_value;
        }

        // Two-phase method.
        for solve_feasibility in [true, false] {
            print_column_generation_phase_header(parameters, solve_feasibility);
            parameters.phase_callback.as_ref()(solve_feasibility);

            let attempt_result = {
                let attempt_context = AttemptContext {
                    model,
                    parameters,
                    number_of_rows,
                    row_values: &row_values,
                    c0,
                    new_row_indices: &new_row_indices,
                    new_rows: &new_rows,
                    new_number_of_rows,
                    new_row_lower_bounds: &new_row_lower_bounds,
                    new_row_upper_bounds: &new_row_upper_bounds,
                    solver_cuts: &solver_cuts,
                    new_cut_lower_bounds: &new_cut_lower_bounds,
                    new_cut_upper_bounds: &new_cut_upper_bounds,
                    initial_columns: &initial_columns,
                    solve_feasibility,
                    cutting_plane_iteration,
                    previous_cutting_plane_relaxation_value,
                };
                run_column_generation_attempt(
                    &attempt_context,
                    pricing_solver,
                    &mut number_of_dual_pricing_calls,
                    &mut column_pool,
                    &mut output,
                    &timer,
                )?
            };

            if attempt_result.stop_now {
                output.cuts = solver_cuts.iter().map(|(cut, _)| cut.clone()).collect();
                print_end_with(parameters, &output, |level| output.format(level));
                return Ok(output);
            }

            // Warm-start columns for whichever attempt runs next: this
            // attempt's own real columns.
            initial_columns = parameters.initial_columns.clone();
            for (column, _) in output.relaxation_solution.columns() {
                if column_pool.contains(Some(&*pricing_solver), column) {
                    initial_columns.push(column.clone());
                }
            }

            if solve_feasibility {
                if !attempt_result.has_dummy_column {
                    // Phase 1 converged without needing any dummy column.
                    continue;
                }
                // Dummy columns persist: Phase 2 needs Phase 1 to succeed.
                break;
            }
        }

        if output.relaxation_solution_is_feasible {
            previous_cutting_plane_relaxation_value = output.relaxation_solution_value;
        }

        if output.optimal()
            || cutoff_reached(
                model.objective_sense,
                parameters.objective_cutoff,
                output.bound,
            )
        {
            break;
        }

        let try_cutting_planes = (parameters.cutting_planes != Activation::Never)
            && (parameters.maximum_number_of_cutting_plane_iterations == -1
                || cutting_plane_iteration < parameters.maximum_number_of_cutting_plane_iterations);
        if !try_cutting_planes && output.relaxation_solution_is_feasible {
            break;
        }

        let mut new_cuts: Vec<CutRef> = Vec::new();
        let mut last_round_with_pricing = false;

        if try_cutting_planes {
            // Look for a still-violated cut among the pending separated cuts
            // before calling the separation routine again.
            {
                let mut violated_cuts: Vec<(CutRef, Value)> = Vec::new();
                for cut in &pending_separated_cuts {
                    let already_active = solver_cuts
                        .iter()
                        .any(|(active_cut, _)| Arc::ptr_eq(active_cut, cut));
                    if already_active {
                        continue;
                    }
                    if !cut_is_violated(pricing_solver, cut, &output.relaxation_solution)? {
                        continue;
                    }
                    violated_cuts.push((
                        cut.clone(),
                        cut_violation(pricing_solver, cut, &output.relaxation_solution)?,
                    ));
                }
                new_cuts = select_cuts(parameters, &mut violated_cuts);
            }

            // Only once that has nothing to offer, separate cuts from the
            // current relaxation solution.
            if new_cuts.is_empty() {
                let start_separation = Instant::now();
                let separated_cuts = pricing_solver.separate_cuts(&output.relaxation_solution);
                output.time_separation += start_separation.elapsed().as_secs_f64();
                // Never trust a pricing solver's own notion of "violated".
                pending_separated_cuts.clear();
                let mut violated_cuts: Vec<(CutRef, Value)> = Vec::new();
                for cut in separated_cuts {
                    if !cut_is_violated(pricing_solver, &cut, &output.relaxation_solution)? {
                        continue;
                    }
                    pending_separated_cuts.push(cut.clone());
                    violated_cuts.push((
                        cut.clone(),
                        cut_violation(pricing_solver, &cut, &output.relaxation_solution)?,
                    ));
                }
                new_cuts = select_cuts(parameters, &mut violated_cuts);
            }

            last_round_with_pricing = new_cuts.is_empty()
                && pricing_may_be_skipped
                && output.relaxation_solution_is_feasible
                && !timer.needs_to_end();
        }

        if try_cutting_planes && !last_round_with_pricing {
            // Remove cuts that are no longer active.
            let minimize = model.objective_sense.is_minimize();
            let current_value = output.relaxation_solution.objective_value();
            let no_baseline_sentinel = if minimize {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
            let mut still_solver_cuts: Vec<(CutRef, Value)> = Vec::new();
            for (cut, value_at_addition) in &solver_cuts {
                let value = cut_value(pricing_solver, cut, &output.relaxation_solution)?;
                let has_slack_below = value > cut.lower_bound + cut.feasibility_tolerance;
                let has_slack_above = value < cut.upper_bound - cut.feasibility_tolerance;
                let mut eligible_for_removal = has_slack_below && has_slack_above;
                if eligible_for_removal
                    && !new_cuts.is_empty()
                    && *value_at_addition != no_baseline_sentinel
                {
                    let progress = if minimize {
                        current_value - value_at_addition
                    } else {
                        value_at_addition - current_value
                    };
                    let progress_threshold = 0.0001 * value_at_addition.abs() + FFOT_TOL;
                    eligible_for_removal = progress > progress_threshold;
                }
                if !eligible_for_removal {
                    still_solver_cuts.push((cut.clone(), *value_at_addition));
                }
            }
            solver_cuts = still_solver_cuts;
        }

        if last_round_with_pricing {
            previous_cutting_plane_relaxation_value = no_previous_cutting_plane_relaxation_value;
            cutting_plane_iteration += 1;
            continue;
        } else if new_cuts.is_empty() {
            break;
        } else {
            // Baseline each newly-activated cut against this round's own
            // converged relaxation value.
            let new_cut_baseline_value = output.relaxation_solution.objective_value();
            for cut in new_cuts {
                solver_cuts.push((cut, new_cut_baseline_value));
            }
            output.number_of_cutting_plane_iterations += 1;
        }

        cutting_plane_iteration += 1;
    }

    output.cuts = solver_cuts.iter().map(|(cut, _)| cut.clone()).collect();
    print_end_with(parameters, &output, |level| output.format(level));
    Ok(output)
}

/*
 * Limited discrepancy search (upstream `limited_discrepancy_search`).
 *
 * A best-first tree search over integer column values: each node runs
 * `column_generation` on a relaxation where the columns of its ancestors are
 * fixed, then branches on the highest-priority fractional column. Nodes are
 * ordered by (discrepancy, secondary discrepancy, depth) exactly like upstream.
 */

/// A node of the limited-discrepancy-search tree.
struct LdsNode {
    parent: Option<Arc<LdsNode>>,
    relaxation_solution: Option<Solution>,
    cuts: Vec<CutRef>,
    skip_relaxation: bool,
    column: Option<ColumnRef>,
    value: Value,
    tabu: bool,
    discrepancy: Value,
    discrepancy_2: Value,
    depth: ColIdx,
}

/// Heap wrapper implementing upstream's node ordering (`BinaryHeap` pops the
/// greatest, so the comparison is inverted).
struct LdsQueueNode(Arc<LdsNode>);

/// Upstream node comparator: `true` iff `node_1` comes before `node_2`.
fn lds_node_less(node_1: &LdsNode, node_2: &LdsNode) -> bool {
    if node_1.discrepancy <= 1.5 {
        if node_2.discrepancy <= 1.5 {
            if node_1.discrepancy != node_2.discrepancy {
                return node_1.discrepancy < node_2.discrepancy;
            }
        } else {
            return true;
        }
    } else if node_2.discrepancy <= 1.5 {
        return false;
    } else if node_1.discrepancy_2 != node_2.discrepancy_2 {
        return node_1.discrepancy_2 < node_2.discrepancy_2;
    }
    node_1.depth > node_2.depth
}

impl PartialEq for LdsQueueNode {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LdsQueueNode {}

impl Ord for LdsQueueNode {
    fn cmp(&self, other: &Self) -> Ordering {
        let node_1 = &*self.0;
        let node_2 = &*other.0;
        if lds_node_less(node_1, node_2) {
            Ordering::Greater
        } else if lds_node_less(node_2, node_1) {
            Ordering::Less
        } else {
            (Arc::as_ptr(&self.0) as usize).cmp(&(Arc::as_ptr(&other.0) as usize))
        }
    }
}

impl PartialOrd for LdsQueueNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[allow(clippy::too_many_arguments)]
fn make_lds_child(
    parent: Arc<LdsNode>,
    column: ColumnRef,
    value: Value,
    tabu: bool,
    skip_relaxation: bool,
    discrepancy: Value,
    discrepancy_2: Value,
    depth: ColIdx,
) -> Arc<LdsNode> {
    Arc::new(LdsNode {
        parent: Some(parent),
        relaxation_solution: None,
        cuts: Vec::new(),
        skip_relaxation,
        column: Some(column),
        value,
        tabu,
        discrepancy,
        discrepancy_2,
        depth,
    })
}

/// Parameters of the limited discrepancy search, as upstream
/// `LimitedDiscrepancySearchParameters`.
#[derive(Clone)]
pub struct LimitedDiscrepancySearchParameters {
    /// Shared framework parameters.
    pub base: Parameters,
    /// Maximum discrepancy.
    pub discrepancy_limit: Value,
    /// Automatic stop: if finite, stop once at least
    /// `automatic_stop_minimum_number_of_nodes` nodes have been explored and
    /// more than `automatic_stop_factor` times the maximum depth.
    pub automatic_stop_factor: Value,
    /// Minimum number of nodes before the automatic stop.
    pub automatic_stop_minimum_number_of_nodes: Counter,
    /// Continue until a feasible solution is found, regardless of the
    /// discrepancy limit.
    pub continue_until_feasible: bool,
    /// Prune the nodes whose relaxation is no better than the best solution.
    pub bound: bool,
    /// Objective cutoff.
    pub objective_cutoff: Value,
    /// Parameters of the column-generation sub-problems.
    pub column_generation_parameters: ColumnGenerationParameters,
}

impl Default for LimitedDiscrepancySearchParameters {
    fn default() -> Self {
        LimitedDiscrepancySearchParameters {
            base: Parameters::default(),
            discrepancy_limit: f64::INFINITY,
            automatic_stop_factor: f64::INFINITY,
            automatic_stop_minimum_number_of_nodes: 64,
            continue_until_feasible: false,
            bound: false,
            objective_cutoff: f64::INFINITY,
            column_generation_parameters: ColumnGenerationParameters::default(),
        }
    }
}

impl Deref for LimitedDiscrepancySearchParameters {
    type Target = Parameters;

    fn deref(&self) -> &Parameters {
        &self.base
    }
}

impl DerefMut for LimitedDiscrepancySearchParameters {
    fn deref_mut(&mut self) -> &mut Parameters {
        &mut self.base
    }
}

/// Output of the limited discrepancy search, as upstream
/// `LimitedDiscrepancySearchOutput`.
#[derive(Clone, Debug)]
pub struct LimitedDiscrepancySearchOutput {
    /// Output of the framework.
    pub output: Output,
    /// Number of nodes explored.
    pub number_of_nodes: Counter,
    /// Maximum depth reached (depth minus discrepancy).
    pub maximum_depth: ColIdx,
    /// Maximum discrepancy reached.
    pub maximum_discrepancy: Value,
    /// Relaxation solution of the root node.
    pub root_relaxation_solution: Solution,
    /// Cuts still active at the end of the root node's relaxation.
    pub root_cuts: Vec<CutRef>,
}

impl LimitedDiscrepancySearchOutput {
    pub fn for_model(model: &Model) -> Self {
        LimitedDiscrepancySearchOutput {
            output: Output::for_model(model),
            number_of_nodes: 0,
            maximum_depth: 0,
            maximum_discrepancy: -1.0,
            root_relaxation_solution: Solution::default(),
            root_cuts: Vec::new(),
        }
    }

    /// Print the output (upstream `LimitedDiscrepancySearchOutput::format`).
    pub fn format(&self, verbosity_level: i64) {
        let width = 30;
        self.output.format(verbosity_level);
        if verbosity_level == 0 {
            return;
        }
        println!(
            "{:width$} {}",
            "Number of nodes:",
            self.number_of_nodes,
            width = width
        );
        println!(
            "{:width$} {}",
            "Maximum depth:",
            self.maximum_depth,
            width = width
        );
        println!(
            "{:width$} {}",
            "Maximum discrepancy:",
            self.maximum_discrepancy,
            width = width
        );
        println!(
            "{:width$} {}",
            "Number of root cuts:",
            self.root_cuts.len(),
            width = width
        );
    }

    /// Export the output to JSON (subset of upstream `to_json`).
    pub fn to_json(&self) -> serde_json::Value {
        let mut json = self.output.to_json();
        if let Some(object) = json.as_object_mut() {
            object.insert(
                "NumberOfNodes".to_string(),
                serde_json::json!(self.number_of_nodes),
            );
            object.insert(
                "MaximumDepth".to_string(),
                serde_json::json!(self.maximum_depth),
            );
            object.insert(
                "MaximumDiscrepancy".to_string(),
                serde_json::json!(self.maximum_discrepancy),
            );
            object.insert(
                "NumberOfRootCuts".to_string(),
                serde_json::json!(self.root_cuts.len()),
            );
        }
        json
    }
}

impl Deref for LimitedDiscrepancySearchOutput {
    type Target = Output;

    fn deref(&self) -> &Output {
        &self.output
    }
}

impl DerefMut for LimitedDiscrepancySearchOutput {
    fn deref_mut(&mut self) -> &mut Output {
        &mut self.output
    }
}

fn print_limited_discrepancy_search_header(parameters: &Parameters) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!();
    println!("Tree search");
    println!("-----------");
    println!();
    println!(
        "{:>12} {:>8} {:>8} {:>6} {:>12} {:>12} {:>12} {:>10} {:>5}",
        "Time", "Node", "Depth", "Disc", "Value", "Relaxation", "Bound", "Gap", "(%)"
    );
    println!(
        "{:>12} {:>8} {:>8} {:>6} {:>12} {:>12} {:>12} {:>10} {:>5}",
        "----", "----", "-----", "----", "-----", "----------", "-----", "---", "---"
    );
}

fn print_limited_discrepancy_search_iteration(
    parameters: &Parameters,
    node: Counter,
    depth: ColIdx,
    discrepancy: Value,
    relaxation: Value,
    output: &LimitedDiscrepancySearchOutput,
) {
    if parameters.verbosity_level == 0 {
        return;
    }
    println!(
        "{:>12.3} {:>8} {:>8} {:>6} {:>12} {:>12} {:>12} {:>10.3} {:>5.2}",
        output.time,
        node,
        depth,
        discrepancy,
        output.solution_value_string(),
        relaxation,
        output.bound,
        output.absolute_optimality_gap(),
        output.relative_optimality_gap() * 100.0
    );
}

/// Solve the model with a limited discrepancy search, as upstream
/// `limited_discrepancy_search()`.
///
/// Deviation from upstream: `column_generation` sub-calls are run with
/// verbosity 0 and their final solution/bound are folded into the search output
/// once per node (upstream streams every intermediate update through
/// callbacks); the search-level callbacks are called with each node's updates.
pub fn limited_discrepancy_search(
    model: &mut Model,
    parameters: &LimitedDiscrepancySearchParameters,
) -> Result<LimitedDiscrepancySearchOutput> {
    let mut pricing_solver = model.take_pricing_solver().ok_or_else(|| {
        Error::invalid("limited_discrepancy_search: the model has no pricing solver")
    })?;
    let result = limited_discrepancy_search_with(model, &mut *pricing_solver, parameters);
    model.set_pricing_solver(pricing_solver);
    result
}

/// Limited discrepancy search over a model whose pricing solver is passed
/// separately.
pub fn limited_discrepancy_search_with(
    model: &Model,
    pricing_solver: &mut dyn PricingSolver,
    parameters: &LimitedDiscrepancySearchParameters,
) -> Result<LimitedDiscrepancySearchOutput> {
    let timer = Timer::new(parameters.time_limit);
    let mut output = LimitedDiscrepancySearchOutput::for_model(model);
    print_algorithm_start(model, parameters, "Limited discrepancy search");

    let mut column_pool: Vec<ColumnRef> = parameters.column_pool.clone();

    let root = Arc::new(LdsNode {
        parent: None,
        relaxation_solution: None,
        cuts: Vec::new(),
        skip_relaxation: false,
        column: None,
        value: 0.0,
        tabu: false,
        discrepancy: 0.0,
        discrepancy_2: 0.0,
        depth: 0,
    });
    let mut nodes: std::collections::BinaryHeap<LdsQueueNode> = std::collections::BinaryHeap::new();
    nodes.push(LdsQueueNode(root));

    let mut previous_node: Option<Arc<LdsNode>> = None;
    let mut fixed_columns = ColumnMap::new();
    let mut tabu = ColumnPtrSet::new();

    while let Some(queue_node) = nodes.pop() {
        if timer.needs_to_end() {
            break;
        }
        if output.optimal() {
            break;
        }
        let mut current = queue_node.0;

        // Check the discrepancy limit.
        if (!parameters.continue_until_feasible || output.solution.columns().is_empty())
            && current.discrepancy > parameters.discrepancy_limit
        {
            break;
        }
        let depth_without_discrepancy = current.depth as f64 - current.discrepancy;
        if (output.maximum_depth as f64) < depth_without_discrepancy {
            output.maximum_depth = depth_without_discrepancy as ColIdx;
        }
        if parameters.automatic_stop_factor.is_finite()
            && output.number_of_nodes >= parameters.automatic_stop_minimum_number_of_nodes
            && (output.number_of_nodes as f64)
                > parameters.automatic_stop_factor * (output.maximum_depth as f64)
        {
            break;
        }

        // Compute fixed columns and tabu set.
        let reuse = match (&current.parent, &previous_node) {
            (Some(parent), Some(previous)) => Arc::ptr_eq(parent, previous),
            _ => false,
        };
        if reuse {
            if let Some(column) = &current.column {
                fixed_columns.max_column_value(column.clone(), current.value);
                if current.tabu {
                    tabu.insert(column);
                }
            }
        } else {
            fixed_columns = ColumnMap::new();
            tabu.clear();
            let mut cursor = current.clone();
            while let Some(parent) = &cursor.parent {
                if let Some(column) = &cursor.column {
                    fixed_columns.max_column_value(column.clone(), cursor.value);
                    if cursor.tabu {
                        tabu.insert(column);
                    }
                }
                cursor = parent.clone();
            }
        }

        // Update statistics.
        output.number_of_nodes += 1;
        output.maximum_discrepancy = output.maximum_discrepancy.max(current.discrepancy);

        if current.skip_relaxation {
            // Reuse the parent's relaxation, which the skip check proved
            // compatible with this node's fixed columns.
            let parent = current
                .parent
                .clone()
                .ok_or_else(|| Error::invalid("LDS: skip_relaxation node without parent"))?;
            let parent_solution = parent.relaxation_solution.clone();
            let parent_cuts = parent.cuts.clone();
            match Arc::get_mut(&mut current) {
                Some(node) => {
                    node.relaxation_solution = parent_solution;
                    node.cuts = parent_cuts;
                }
                None => {
                    return Err(Error::invalid(
                        "LDS: a node with a skipped relaxation is still shared",
                    ))
                }
            }
        } else {
            // Build the node's column-generation parameters.
            let mut column_generation_parameters = parameters.column_generation_parameters.clone();
            column_generation_parameters.base.verbosity_level = 0;
            column_generation_parameters.base.time_limit = timer.remaining();
            column_generation_parameters.base.new_solution_callback = Arc::new(|_| {});
            column_generation_parameters.base.new_bound_callback = Arc::new(|_| {});
            column_generation_parameters.base.column_pool = column_pool.clone();
            column_generation_parameters.base.initial_cuts = if current.depth == 0 {
                parameters.initial_cuts.clone()
            } else {
                current
                    .parent
                    .as_ref()
                    .map(|parent| parent.cuts.clone())
                    .unwrap_or_default()
            };
            column_generation_parameters.base.initial_columns = if current.depth == 0 {
                parameters.initial_columns.clone()
            } else {
                let mut initial_columns: Vec<ColumnRef> = Vec::new();
                if let Some(parent_solution) = current
                    .parent
                    .as_ref()
                    .and_then(|parent| parent.relaxation_solution.as_ref())
                {
                    for (column, _) in parent_solution.columns() {
                        let mut is_static = false;
                        for static_column in &model.static_columns {
                            if same_column(static_column, column) {
                                is_static = true;
                                break;
                            }
                        }
                        if is_static {
                            continue;
                        }
                        initial_columns.push(column.clone());
                    }
                }
                initial_columns
            };
            column_generation_parameters.base.fixed_columns = fixed_columns.columns().to_vec();
            column_generation_parameters.tabu = tabu.clone();
            column_generation_parameters.base.internal_diving =
                node_activation(parameters.internal_diving, current.depth == 0);
            column_generation_parameters.base.cutting_planes =
                node_activation(parameters.cutting_planes, current.depth == 0);
            column_generation_parameters.base.rounding_heuristic =
                node_activation(parameters.rounding_heuristic, current.depth == 0);

            // Objective cutoff of the node.
            let mut node_objective_cutoff = parameters.objective_cutoff;
            if parameters.bound && output.solution.feasible() {
                let value = output.solution.objective_value();
                if node_objective_cutoff == f64::INFINITY {
                    node_objective_cutoff = value;
                } else if model.objective_sense.is_minimize() {
                    node_objective_cutoff = node_objective_cutoff.min(value);
                } else {
                    node_objective_cutoff = node_objective_cutoff.max(value);
                }
            }
            column_generation_parameters.objective_cutoff = node_objective_cutoff;

            // Solve the node.
            let start_column_generation = Instant::now();
            let column_generation_output =
                column_generation_with(model, pricing_solver, &column_generation_parameters)?;
            output.time_column_generation += start_column_generation.elapsed().as_secs_f64();
            output.time_lpsolve += column_generation_output.time_lpsolve;
            output.time_pricing += column_generation_output.time_pricing;
            output.time_dual_pricing += column_generation_output.time_dual_pricing;
            output.time_column_pool_search += column_generation_output.time_column_pool_search;
            output.time_lp_construction += column_generation_output.time_lp_construction;
            output.time_dummy_free_verification +=
                column_generation_output.time_dummy_free_verification;
            output.time_separation += column_generation_output.time_separation;
            output.time_rounding_heuristic += column_generation_output.time_rounding_heuristic;
            output.number_of_column_generation_iterations +=
                column_generation_output.number_of_column_generation_iterations;
            output
                .columns
                .extend(column_generation_output.columns.iter().cloned());
            column_pool.extend(column_generation_output.columns.iter().cloned());
            output.update_bound(
                &parameters.new_bound_callback,
                column_generation_output.bound,
                timer.elapsed(),
            );
            output.update_solution(
                &parameters.new_solution_callback,
                column_generation_output.solution.clone(),
                timer.elapsed(),
            );

            let relaxation_solution = column_generation_output.relaxation_solution.clone();
            let relaxation_solution_value = column_generation_output.relaxation_solution_value;
            let relaxation_solution_is_feasible =
                column_generation_output.relaxation_solution_is_feasible;
            let node_bound = column_generation_output.bound;
            let node_cuts = column_generation_output.cuts.clone();
            match Arc::get_mut(&mut current) {
                Some(node) => {
                    node.cuts = node_cuts.clone();
                }
                None => {
                    return Err(Error::invalid(
                        "LDS: a node is still shared after its column generation",
                    ))
                }
            }

            if timer.needs_to_end() {
                break;
            }

            if current.depth == 0 {
                print_limited_discrepancy_search_header(parameters);
                output.relaxation_solution = relaxation_solution.clone();
                output.root_relaxation_solution = relaxation_solution.clone();
                output.root_cuts = node_cuts;
            }
            if !relaxation_solution_is_feasible {
                let none_value = if model.objective_sense.is_minimize() {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                };
                print_limited_discrepancy_search_iteration(
                    parameters,
                    output.number_of_nodes,
                    current.depth,
                    current.discrepancy,
                    none_value,
                    &output,
                );
                previous_node = Some(current);
                continue;
            }

            // Check the bound.
            if node_objective_cutoff != f64::INFINITY {
                if model.objective_sense.is_minimize()
                    && (node_objective_cutoff <= relaxation_solution_value + FFOT_TOL
                        || node_objective_cutoff <= node_bound + FFOT_TOL)
                {
                    previous_node = Some(current);
                    continue;
                }
                if model.objective_sense.is_maximize()
                    && (node_objective_cutoff >= relaxation_solution_value - FFOT_TOL
                        || node_objective_cutoff >= node_bound - FFOT_TOL)
                {
                    previous_node = Some(current);
                    continue;
                }
            }

            // Store the node's relaxation solution for its children.
            match Arc::get_mut(&mut current) {
                Some(node) => node.relaxation_solution = Some(relaxation_solution.clone()),
                None => {
                    return Err(Error::invalid(
                        "LDS: a node is still shared after its column generation",
                    ))
                }
            }

            // If the relaxation is integer feasible, record it and stop.
            if relaxation_solution.feasible() {
                output.update_solution(
                    &parameters.new_solution_callback,
                    relaxation_solution.clone(),
                    timer.elapsed(),
                );
                print_limited_discrepancy_search_iteration(
                    parameters,
                    output.number_of_nodes,
                    current.depth,
                    current.discrepancy,
                    relaxation_solution.objective_value(),
                    &output,
                );
                previous_node = Some(current);
                continue;
            }

            // Try the floored solution.
            let mut floored_builder = SolutionBuilder::for_model(model);
            for (column, value) in relaxation_solution.columns() {
                if column.variable_type == VariableType::Continuous {
                    floored_builder.add_column(column.clone(), *value);
                } else {
                    let value = (value + 1e-6).floor();
                    if value != 0.0 {
                        floored_builder.add_column(column.clone(), value);
                    }
                }
            }
            let floored_solution = floored_builder.build();
            if floored_solution.feasible() {
                output.update_solution(
                    &parameters.new_solution_callback,
                    floored_solution,
                    timer.elapsed(),
                );
            }

            // Try the rounded solution.
            let mut rounded_builder = SolutionBuilder::for_model(model);
            for (column, value) in relaxation_solution.columns() {
                if column.variable_type == VariableType::Continuous {
                    rounded_builder.add_column(column.clone(), *value);
                } else {
                    let value = value.round();
                    if value != 0.0 {
                        rounded_builder.add_column(column.clone(), value);
                    }
                }
            }
            let rounded_solution = rounded_builder.build();
            if rounded_solution.feasible() {
                output.update_solution(
                    &parameters.new_solution_callback,
                    rounded_solution,
                    timer.elapsed(),
                );
            }
        }

        output.time = timer.elapsed();
        print_limited_discrepancy_search_iteration(
            parameters,
            output.number_of_nodes,
            current.depth,
            current.discrepancy,
            current
                .relaxation_solution
                .as_ref()
                .map(|solution| solution.objective_value())
                .unwrap_or(0.0),
            &output,
        );

        // Compute the next column to branch on.
        let relaxation_solution = match &current.relaxation_solution {
            Some(relaxation_solution) => relaxation_solution.clone(),
            None => {
                previous_node = Some(current);
                continue;
            }
        };
        let mut column_best: Option<ColumnRef> = None;
        let mut value_best = -1.0;
        let mut value_frac_best = -1.0;
        let mut diff_best = -1.0;
        let mut n: ColIdx = 0;
        for (column, value) in relaxation_solution.columns() {
            if column.variable_type == VariableType::Continuous {
                continue;
            }
            if tabu.contains(column) {
                continue;
            }
            let fixed_value = fixed_columns.get_column_value(column, 0.0);
            if *value <= fixed_value + FFOT_TOL {
                continue;
            }
            let mut main_branch_value = value.floor();
            if main_branch_value <= fixed_value {
                main_branch_value = fixed_value + 1.0;
            } else {
                n += 1;
            }
            let diff = main_branch_value - *value;
            let better = match &column_best {
                None => true,
                Some(best) => {
                    best.branching_priority < column.branching_priority
                        || (best.branching_priority == column.branching_priority
                            && diff_best > diff)
                }
            };
            if better {
                column_best = Some(column.clone());
                value_best = main_branch_value;
                value_frac_best = *value;
                diff_best = diff;
            }
        }
        let column_best = match column_best {
            Some(column_best) => column_best,
            None => {
                previous_node = Some(current);
                continue;
            }
        };

        // Whether fixing `column_best` to `value_best` still leaves room for
        // at least one copy of every column currently in the relaxation.
        let mut skip_relaxation_ok = n >= 2;
        if skip_relaxation_ok {
            let mut hypothetical_row_values = vec![0.0; model.rows.len()];
            let mut column_best_already_fixed = false;
            for (column, value) in fixed_columns.columns() {
                if same_column(column, &column_best) {
                    column_best_already_fixed = true;
                }
                let value = if same_column(column, &column_best) {
                    value_best
                } else {
                    *value
                };
                for element in &column.elements {
                    hypothetical_row_values[element.row as usize] += value * element.coefficient;
                }
            }
            if !column_best_already_fixed {
                for element in &column_best.elements {
                    hypothetical_row_values[element.row as usize] +=
                        value_best * element.coefficient;
                }
            }
            for (row_id, row) in model.rows.iter().enumerate() {
                if row.coefficient_lower_bound >= 0.0
                    && hypothetical_row_values[row_id] > row.upper_bound + FFOT_TOL
                {
                    skip_relaxation_ok = false;
                    break;
                }
            }
            if skip_relaxation_ok {
                for (column, value) in relaxation_solution.columns() {
                    if (value.round() - value).abs() < 1e-6 {
                        continue;
                    }
                    for element in &column.elements {
                        let row = element.row as usize;
                        if model.rows[row].coefficient_lower_bound >= 0.0
                            && hypothetical_row_values[row] + element.coefficient
                                > model.rows[row].upper_bound + FFOT_TOL
                        {
                            skip_relaxation_ok = false;
                            break;
                        }
                    }
                    if !skip_relaxation_ok {
                        break;
                    }
                }
            }
        }

        // Create the children.
        let node_discrepancy = current.discrepancy;
        let node_discrepancy_2 = current.discrepancy_2;
        let node_depth = current.depth;
        let fixed_value_best = fixed_columns.get_column_value(&column_best, 0.0);

        let mut child_discrepancy_2 = node_discrepancy_2;
        if value_best > value_frac_best {
            child_discrepancy_2 += value_best - value_frac_best;
        }
        nodes.push(LdsQueueNode(make_lds_child(
            current.clone(),
            column_best.clone(),
            value_best,
            false,
            skip_relaxation_ok,
            node_discrepancy,
            child_discrepancy_2,
            node_depth + 1,
        )));

        let child_2_value = value_best - 1.0;
        nodes.push(LdsQueueNode(make_lds_child(
            current.clone(),
            column_best.clone(),
            child_2_value,
            true,
            false,
            node_discrepancy + 1.0,
            node_discrepancy_2 + (value_frac_best - child_2_value),
            node_depth + 1,
        )));

        if value_best - 2.0 >= fixed_value_best {
            let child_value = value_best - 2.0;
            nodes.push(LdsQueueNode(make_lds_child(
                current.clone(),
                column_best.clone(),
                child_value,
                true,
                false,
                node_discrepancy + 2.0,
                node_discrepancy_2 + (value_frac_best - child_value),
                node_depth + 1,
            )));
        }
        if value_best - 3.0 >= fixed_value_best {
            let child_value = value_best - 3.0;
            nodes.push(LdsQueueNode(make_lds_child(
                current.clone(),
                column_best,
                child_value,
                true,
                false,
                node_discrepancy + 3.0,
                node_discrepancy_2 + (value_frac_best - child_value),
                node_depth + 1,
            )));
        }

        previous_node = Some(current);
    }

    output.time = timer.elapsed();
    print_end_with(parameters, &output, |level| output.format(level));
    Ok(output)
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    fn quiet_parameters() -> ColumnGenerationParameters {
        let mut parameters = ColumnGenerationParameters::default();
        parameters.base.verbosity_level = 0;
        parameters.base.time_limit = 10.0;
        parameters.maximum_number_of_iterations = 100;
        parameters
    }

    /// Pricing solver that returns one pre-built column once, on the first
    /// pricings call of each phase (`solve_feasibility` selects the phase).
    struct SingleColumnPricing {
        column: ColumnRef,
        feasibility_column_added: bool,
        optimality_column_added: bool,
        feasibility_calls: Arc<AtomicUsize>,
        pricing_calls: Arc<AtomicUsize>,
    }

    impl SingleColumnPricing {
        fn new(column: ColumnRef) -> Self {
            SingleColumnPricing {
                column,
                feasibility_column_added: false,
                optimality_column_added: false,
                feasibility_calls: Arc::new(AtomicUsize::new(0)),
                pricing_calls: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl PricingSolver for SingleColumnPricing {
        fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput> {
            self.pricing_calls.fetch_add(1, AtomicOrdering::Relaxed);
            if input.solve_feasibility {
                self.feasibility_calls.fetch_add(1, AtomicOrdering::Relaxed);
                if self.feasibility_column_added {
                    return Ok(PricingOutput::default());
                }
                self.feasibility_column_added = true;
                return Ok(PricingOutput::new(vec![self.column.clone()]));
            }
            if self.optimality_column_added {
                return Ok(PricingOutput::default());
            }
            self.optimality_column_added = true;
            Ok(PricingOutput::new(vec![self.column.clone()]))
        }
    }

    /// Exact pricing over a fixed candidate set: returns every candidate with
    /// an improving reduced cost, and reports the true best reduced cost as
    /// `overcost`.
    struct ExactPricing {
        candidates: Vec<ColumnRef>,
        minimize: bool,
        separate_cut: Option<CutRef>,
    }

    impl ExactPricing {
        fn new(candidates: Vec<ColumnRef>, minimize: bool) -> Self {
            ExactPricing {
                candidates,
                minimize,
                separate_cut: None,
            }
        }
    }

    impl PricingSolver for ExactPricing {
        fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput> {
            let mut columns: Vec<ColumnRef> = Vec::new();
            let mut best_reduced_cost = if self.minimize {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            let mut overcost = f64::INFINITY;
            for candidate in &self.candidates {
                let reduced_cost = compute_reduced_cost(
                    &*self,
                    input.solve_feasibility,
                    candidate,
                    input.duals,
                    input.cut_duals,
                )?;
                if self.minimize {
                    best_reduced_cost = best_reduced_cost.min(reduced_cost);
                    if reduced_cost < -FFOT_TOL {
                        columns.push(candidate.clone());
                    }
                } else {
                    best_reduced_cost = best_reduced_cost.max(reduced_cost);
                    if reduced_cost > FFOT_TOL {
                        columns.push(candidate.clone());
                    }
                }
            }
            if best_reduced_cost.is_finite() {
                overcost = best_reduced_cost;
            }
            Ok(PricingOutput {
                columns,
                overcost,
                lagrangian_column_values: Vec::new(),
            })
        }

        fn separate_cuts(&mut self, _solution: &Solution) -> Vec<CutRef> {
            match &self.separate_cut {
                Some(cut) => vec![cut.clone()],
                None => Vec::new(),
            }
        }

        fn coefficient(&self, _cut: &Cut, column: &Column) -> Result<Value> {
            // Every column of the test covers exactly two rows; the cut says
            // that at least two of them are needed.
            Ok(if column.elements.len() == 2 { 1.0 } else { 0.0 })
        }
    }

    fn relaxation_objective(output: &ColumnGenerationOutput) -> Value {
        output.relaxation_solution.objective_value()
    }

    #[test]
    fn minimization_pricing_adds_better_column() {
        let mut model = Model::new(ObjectiveDirection::Minimize);
        model.add_row(Row::new(1.0, f64::INFINITY));
        model.add_static_column(
            Column::new(2.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0),
        );
        let new_column = Column::new(1.0)
            .with_type(VariableType::Continuous)
            .with_element(0, 1.0)
            .into_ref();
        let pricing = SingleColumnPricing::new(new_column);
        let pricing_calls = pricing.pricing_calls.clone();
        model.set_pricing_solver(Box::new(pricing));

        let parameters = quiet_parameters();
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!((output.relaxation_solution_value - 1.0).abs() < 1e-6);
        assert!(output.relaxation_solution_is_feasible);
        assert!((relaxation_objective(&output) - 1.0).abs() < 1e-6);
        assert_eq!(model.number_of_static_columns(), 1);
        // The generated column lives in the column pool / output, not in the
        // static columns of the model.
        assert!(output
            .columns
            .iter()
            .any(|column| (column.objective_coefficient - 1.0).abs() < 1e-9));
        assert!(pricing_calls.load(AtomicOrdering::Relaxed) >= 1);
    }

    #[test]
    fn feasibility_phase_adds_generated_columns_and_converges() {
        let mut model = Model::new(ObjectiveDirection::Minimize);
        model.add_row(Row::new(1.0, f64::INFINITY));
        let new_column = Column::new(1.0)
            .with_type(VariableType::Continuous)
            .with_element(0, 1.0)
            .into_ref();
        let pricing = SingleColumnPricing::new(new_column);
        let feasibility_calls = pricing.feasibility_calls.clone();
        model.set_pricing_solver(Box::new(pricing));

        let parameters = quiet_parameters();
        let output = column_generation(&mut model, &parameters).unwrap();

        // The feasibility phase had to price at least once (there was no
        // static column), then reached a dummy-free relaxation.
        assert!(feasibility_calls.load(AtomicOrdering::Relaxed) >= 1);
        assert!(output.relaxation_solution_is_feasible);
        assert!((output.relaxation_solution_value - 1.0).abs() < 1e-6);
        assert!((relaxation_objective(&output) - 1.0).abs() < 1e-6);
        assert_eq!(output.relaxation_solution.columns().len(), 1);
    }

    #[test]
    fn maximization_pricing_adds_better_column() {
        let mut model = Model::new(ObjectiveDirection::Maximize);
        model.add_row(Row::new(f64::NEG_INFINITY, 1.0));
        model.add_static_column(
            Column::new(2.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0),
        );
        let new_column = Column::new(3.0)
            .with_type(VariableType::Continuous)
            .with_element(0, 1.0)
            .into_ref();
        let pricing = SingleColumnPricing::new(new_column);
        let pricing_calls = pricing.pricing_calls.clone();
        model.set_pricing_solver(Box::new(pricing));

        let parameters = quiet_parameters();
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!((output.relaxation_solution_value - 3.0).abs() < 1e-6);
        assert!(output.relaxation_solution_is_feasible);
        assert!(pricing_calls.load(AtomicOrdering::Relaxed) >= 1);
    }

    #[test]
    fn small_set_covering_lp_is_solved_optimally() {
        // min 1.5 y + 0.7 a + 0.7 b
        // s.t. y + a >= 1, y + b >= 1, y, a, b >= 0  ->  optimum 1.4.
        let mut model = Model::new(ObjectiveDirection::Minimize);
        model.add_row(Row::new(1.0, f64::INFINITY));
        model.add_row(Row::new(1.0, f64::INFINITY));
        model.add_static_column(
            Column::new(1.5)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .with_element(1, 1.0),
        );
        let candidates = vec![
            Column::new(0.7)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .into_ref(),
            Column::new(0.7)
                .with_type(VariableType::Continuous)
                .with_element(1, 1.0)
                .into_ref(),
            Column::new(1.5)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .with_element(1, 1.0)
                .into_ref(),
        ];
        model.set_pricing_solver(Box::new(ExactPricing::new(candidates, true)));

        let parameters = quiet_parameters();
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!(output.relaxation_solution_is_feasible);
        assert!((output.relaxation_solution_value - 1.4).abs() < 1e-6);
        assert!((output.bound - 1.4).abs() < 1e-6);
    }

    #[test]
    fn maximization_knapsack_relaxation_is_solved() {
        // max profit s.t. 10 weight units.
        let mut model = Model::new(ObjectiveDirection::Maximize);
        model.add_row(Row::new(f64::NEG_INFINITY, 10.0));
        model.add_static_column(
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 10.0),
        );
        let candidates = vec![
            Column::new(3.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 3.0)
                .into_ref(),
            Column::new(4.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 4.0)
                .into_ref(),
            Column::new(5.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 5.0)
                .into_ref(),
        ];
        model.set_pricing_solver(Box::new(ExactPricing::new(candidates, false)));

        let parameters = quiet_parameters();
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!(output.relaxation_solution_is_feasible);
        assert!((output.relaxation_solution_value - 10.0).abs() < 1e-6);
    }

    #[test]
    fn internal_diving_reaches_the_same_optimum() {
        let mut model = Model::new(ObjectiveDirection::Maximize);
        model.add_row(Row::new(f64::NEG_INFINITY, 10.0));
        model.add_static_column(
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 10.0),
        );
        let candidates = vec![
            Column::new(3.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 3.0)
                .into_ref(),
            Column::new(4.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 4.0)
                .into_ref(),
            Column::new(5.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 5.0)
                .into_ref(),
        ];
        model.set_pricing_solver(Box::new(ExactPricing::new(candidates, false)));

        let mut parameters = quiet_parameters();
        parameters.internal_diving = Activation::Always;
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!(output.relaxation_solution_is_feasible);
        assert!((output.relaxation_solution_value - 10.0).abs() < 1e-6);
        assert!(output.number_of_pricings > 1);
    }

    #[test]
    fn limited_discrepancy_search_finds_integer_solution() {
        // Same 3-row covering model as the cutting-plane test, but the
        // columns are integer: the LDS must branch and find the integer
        // optimum 2 (root relaxation 1.5).
        let mut model = Model::new(ObjectiveDirection::Minimize);
        for _ in 0..3 {
            model.add_row(Row::new(1.0, f64::INFINITY));
        }
        model.add_static_column(Column::new(1.0).with_element(0, 1.0).with_element(1, 1.0));
        let candidates = vec![
            Column::new(1.0)
                .with_element(0, 1.0)
                .with_element(1, 1.0)
                .into_ref(),
            Column::new(1.0)
                .with_element(1, 1.0)
                .with_element(2, 1.0)
                .into_ref(),
            Column::new(1.0)
                .with_element(0, 1.0)
                .with_element(2, 1.0)
                .into_ref(),
        ];
        model.set_pricing_solver(Box::new(ExactPricing::new(candidates, true)));

        let mut parameters = LimitedDiscrepancySearchParameters::default();
        parameters.base.verbosity_level = 0;
        parameters.base.time_limit = 10.0;
        parameters.bound = true;
        parameters.column_generation_parameters.base.verbosity_level = 0;
        parameters
            .column_generation_parameters
            .maximum_number_of_iterations = 100;
        let output = limited_discrepancy_search(&mut model, &parameters).unwrap();

        assert!(output.solution.feasible());
        assert!((output.solution.objective_value() - 2.0).abs() < 1e-6);
        assert!(output.number_of_nodes >= 2);
        assert!((output.root_relaxation_solution.objective_value() - 1.5).abs() < 1e-6);
        assert_eq!(output.root_cuts.len(), 0);
    }

    #[test]
    fn cutting_planes_improve_the_relaxation() {
        // 3 covering rows, columns covering 2 rows each, unit cost:
        // LP optimum 1.5, integer optimum 2, valid cut "sum x >= 2".
        let mut model = Model::new(ObjectiveDirection::Minimize);
        for _ in 0..3 {
            model.add_row(Row::new(1.0, f64::INFINITY));
        }
        model.add_static_column(
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .with_element(1, 1.0),
        );
        let candidates = vec![
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .with_element(1, 1.0)
                .into_ref(),
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(1, 1.0)
                .with_element(2, 1.0)
                .into_ref(),
            Column::new(1.0)
                .with_type(VariableType::Continuous)
                .with_element(0, 1.0)
                .with_element(2, 1.0)
                .into_ref(),
        ];
        let cut = Cut::new(2.0, f64::INFINITY).with_name("at least two columns");
        let mut pricing = ExactPricing::new(candidates, true);
        pricing.separate_cut = Some(cut.into_ref());
        model.set_pricing_solver(Box::new(pricing));

        let mut parameters = quiet_parameters();
        parameters.cutting_planes = Activation::Always;
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!(output.relaxation_solution_is_feasible);
        assert!((output.relaxation_solution_value - 2.0).abs() < 1e-6);
        assert_eq!(output.cuts.len(), 1);
        assert_eq!(output.number_of_cutting_plane_iterations, 1);
    }

    #[test]
    fn rounding_heuristic_completes_a_fixed_solution() {
        // 3 equality rows; one item is already covered by a fixed column.
        let mut model = Model::new(ObjectiveDirection::Minimize);
        for _ in 0..3 {
            model.add_row(Row::equality(1.0));
        }
        let fixed_column = Column::new(1.0)
            .with_type(VariableType::Continuous)
            .with_element(0, 1.0)
            .into_ref();
        model.add_static_column(
            Column::new(1.5)
                .with_type(VariableType::Continuous)
                .with_element(1, 1.0)
                .with_element(2, 1.0),
        );
        model.set_pricing_solver(Box::new(ExactPricing::new(Vec::new(), true)));

        let mut parameters = quiet_parameters();
        parameters.fixed_columns.push((fixed_column, 1.0));
        parameters.rounding_heuristic = Activation::Always;
        let output = column_generation(&mut model, &parameters).unwrap();

        assert!(output.solution.feasible());
        assert!((output.solution.objective_value() - 2.5).abs() < 1e-6);
        // The relaxation value includes the contribution of the fixed column.
        assert!((output.relaxation_solution_value - 2.5).abs() < 1e-6);
    }

    #[test]
    fn column_pool_deduplicates_equal_columns() {
        let column_1 = Column::new(1.0).with_element(0, 1.0).into_ref();
        let column_2 = Column::new(1.0).with_element(0, 1.0).into_ref();
        let column_3 = Column::new(1.0).with_element(0, 2.0).into_ref();

        assert!(columns_equal(None, &column_1, &column_2));
        assert_eq!(hash_column(None, &column_1), hash_column(None, &column_2));
        assert!(!columns_equal(None, &column_1, &column_3));

        let mut column_pool = ColumnPool::new();
        assert!(column_pool.insert(None, column_1.clone()));
        assert!(!column_pool.insert(None, column_2));
        assert!(column_pool.insert(None, column_3));
        assert_eq!(column_pool.len(), 2);
        assert!(column_pool.contains(None, &column_1));
        assert!(column_pool.remove_pointer(&column_1));
        assert!(!column_pool.contains(None, &column_1));
    }

    #[test]
    fn solution_builder_checks_feasibility_and_integrality() {
        let mut model = Model::new(ObjectiveDirection::Minimize);
        model.add_row(Row::new(1.0, f64::INFINITY));
        let continuous = Column::new(1.0)
            .with_type(VariableType::Continuous)
            .with_element(0, 1.0)
            .into_ref();

        // Row below its lower bound.
        let mut builder = SolutionBuilder::for_model(&model);
        builder.add_column(continuous.clone(), 0.5);
        let solution = builder.build();
        assert!(!solution.feasible());
        assert!(!solution.feasible_relaxation());

        // Feasible relaxation but fractional integer column.
        let integer = Column::new(1.0).with_element(0, 2.0).into_ref();
        let mut builder = SolutionBuilder::for_model(&model);
        builder.add_column(integer, 0.5);
        let solution = builder.build();
        assert!(solution.feasible_relaxation());
        assert!(!solution.feasible());

        // Feasible solution.
        let mut builder = SolutionBuilder::for_model(&model);
        builder.add_column(continuous, 1.5);
        let solution = builder.build();
        assert!(solution.feasible());
        assert!((solution.objective_value() - 1.5).abs() < 1e-9);
        assert!((solution.row_values()[0] - 1.5).abs() < 1e-9);
    }

    #[test]
    fn model_rejects_invalid_generated_columns() {
        let mut model = Model::new(ObjectiveDirection::Minimize);
        model.add_row(Row::new(1.0, f64::INFINITY));
        let bad_row = Column::new(1.0).with_element(7, 1.0);
        assert!(model.check_generated_column(&bad_row).is_err());
        let bad_lower_bound = Column::new(1.0)
            .with_bounds(1.0, f64::INFINITY)
            .with_element(0, 1.0);
        assert!(model.check_generated_column(&bad_lower_bound).is_err());
        let ok = Column::new(1.0).with_element(0, 1.0);
        assert!(model.check_generated_column(&ok).is_ok());
    }
}
