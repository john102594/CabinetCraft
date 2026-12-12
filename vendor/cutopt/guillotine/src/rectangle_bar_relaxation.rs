//! Bar relaxation of the `rectangle` problem: a column-generation bound for
//! knapsack / bin packing / variable-sized bin packing / feasibility.
//!
//! Faithful port of `packingsolver/src/rectangle/bar_relaxation.cpp` and
//! `packingsolver/include/packingsolver/rectangle/bar_relaxation.hpp`, at
//! upstream commit `5a7de6c5`.
//!
//! # Principle
//!
//! This is the *bar relaxation* of Scheithauer (1999), specialized to two
//! dimensions and generalized to several bin types. Instead of requiring an
//! actual two-dimensional placement, every bin is sliced into unit-thickness
//! *row-bars* (horizontal strips of capacity the bin width, filled by item
//! widths) and *column-bars* (vertical strips of capacity the bin height,
//! filled by item heights). A selected item only has to appear in enough
//! row-bars and column-bars to match its footprint (its height, resp. its
//! width, worth of bars). Positions are never tracked, only bar counts, so
//! the model is a genuine relaxation: it yields a bound, never a packing.
//!
//! For every bin type `t` (width `W_t`, height `H_t`, cost `c_t`, copies
//! bounded by `[copies_min_t, copies_t]`) and every item type `j` (split
//! into two *oriented variants* if it may rotate), the model is:
//!
//! ```text
//! max sum_i profit_i sum_t n_{i,t}       (Knapsack)
//! min sum_t cost_t k_t                   (BinPacking/VariableSizedBinPacking)
//! min 0                                  (Feasibility)
//!
//! sum_q a_iq y_q^t = height_i n_{i,t}    for all bin types t, variants i
//! sum_p b_ip x_p^t = width_i  n_{i,t}    for all bin types t, variants i
//! sum_q y_q^t <= H_t k_t
//! sum_p x_p^t <= W_t k_t
//! copies_min_t <= k_t <= copies_t
//! sum_t (n_{i,t} for i a variant of j) <= copies_j
//! ```
//!
//! `y_q^t` (resp. `x_p^t`) is the number of row-bars (resp. column-bars) of
//! bin type `t` filled with the pattern `q` (resp. `p`), and `a_iq` (resp.
//! `b_ip`) the number of copies of variant `i` in that pattern. Each pattern
//! is a bounded 1D knapsack over the oriented variants that fit the bin type:
//! capacity `W_t` (resp. `H_t`), weight the variant width (resp. height),
//! number of copies the item type copies, and profit the dual of the
//! corresponding linking constraint (variants with a non-positive profit are
//! left out).
//!
//! The bar relaxation is exact whenever bar patterns can be assembled into an
//! actual packing (for example a grid tiling), and only a bound otherwise.
//! Defects and fixed items are *not* modeled: dropping a placement
//! constraint can only relax the feasible region, so the bound stays valid
//! (if possibly looser on the instances where they matter).
//!
//! # Port notes / deliberate adaptations
//!
//! * Only the bound is ported: upstream `BarRelaxationOutput` derives from
//!   `rectangle::Output` and carries a solution pool and an
//!   `AlgorithmFormatter`. The Rust port returns [`BarRelaxationOutput`] with
//!   the bound fields only (no solution, no formatting), plus the raw
//!   relaxation value in [`BarRelaxationOutput::bound`].
//! * The master linear program is solved by HiGHS through
//!   [`crate::column_generation`] instead of CLP/CPLEX; the objective value of
//!   the relaxation (hence the bound at convergence) is solver-independent.
//! * The upstream one-dimensional `optimize` sub-solver (with
//!   `OptimizationMode::NotAnytime`) is replaced by the exact
//!   dynamic-programming [`crate::knapsack::solve`], which computes the same
//!   optimal pattern. Profit values are kept as `f64` (upstream scales them
//!   to `int64_t` internally), so no scaling rounding is introduced.
//! * [`BarRelaxationParameters::linear_programming_solver_name`] and
//!   `optimization_mode` are not exposed: HiGHS is the only master solver and
//!   the pricing knapsack is always solved exactly.
//! * The shared upstream timer is exposed as a plain `time_limit` (seconds).
//!   It is forwarded to the column-generation framework and to the exact
//!   knapsack pricing, which is given the remaining time. When the limit is
//!   reached, the pricing stops reporting a bound (`overcost = +inf`, i.e. the
//!   last bound stays valid but looser) and the returned bound is whatever the
//!   column generation proved before stopping.
//! * If a pricing knapsack capacity is too large for the exact DP memory
//!   budget (see [`crate::knapsack`]), that pricing call reports no bound
//!   instead of aborting: the relaxation bound stays valid, only weaker.
//! * `VariableSizedBinPackingWithLeftovers` is accepted (it shares the
//!   objective value of `VariableSizedBinPacking`); every other objective,
//!   and `BinPacking` with several bin types, is rejected with an error, as
//!   upstream throws `std::invalid_argument`.
//! * As upstream, a `Knapsack` bound ignores resources: a penalized resource
//!   with a negative penalty *increases* the reported profit when triggered,
//!   so the worst case (every such resource triggering at once) is added back
//!   to keep the bound valid.

use std::time::Instant;

use crate::column_generation::{
    column_generation, Column, ColumnGenerationParameters, ColumnRef, Model, ObjectiveDirection,
    Parameters as ColumnGenerationBaseParameters, PricingInput, PricingOutput, PricingSolver, Row,
    RowIdx, Value,
};
use crate::error::{Error, Result};
use crate::knapsack;
use crate::rectangle::Instance;
use crate::types::{
    is_variable_sized_bin_packing, BinPos, BinTypeId, ItemTypeId, Length, Objective, Profit,
};

/// Signature used in error messages, as upstream `FUNC_SIGNATURE`.
const FUNC_SIGNATURE: &str = "rectangle::bar_relaxation";

/// Identifier of an oriented variant (upstream `VariantId = int32_t`).
type VariantId = i32;

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Parameters ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Parameters of the bar relaxation.
#[derive(Clone, Debug)]
pub struct BarRelaxationParameters {
    /// Time limit in seconds (`f64::INFINITY` means no limit).
    pub time_limit: f64,
    /// Verbosity level forwarded to the column-generation framework.
    pub verbosity_level: i64,
}

impl Default for BarRelaxationParameters {
    fn default() -> Self {
        BarRelaxationParameters {
            time_limit: f64::INFINITY,
            verbosity_level: 0,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Output //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Output of the bar relaxation.
///
/// Mirrors the bound fields of upstream `rectangle::Output` (which
/// `BarRelaxationOutput` derives from), without the solution pool nor the
/// formatter. As upstream, the fields not relevant to the instance objective
/// keep their vacuous default: `knapsack_bound = +inf`,
/// `bin_packing_bound = 0`, `variable_sized_bin_packing_bound = 0`.
#[derive(Clone, Debug)]
pub struct BarRelaxationOutput {
    /// Elapsed time, in seconds.
    pub time: f64,
    /// Optimal value of the relaxation, before the objective-specific
    /// conversion: a profit upper bound for `Knapsack`, a cost lower bound for
    /// the cost-minimizing objectives. When the relaxation is proven
    /// infeasible it is the sense-aware infinity (`-inf` for `Knapsack`,
    /// `+inf` otherwise).
    pub bound: Profit,
    /// Profit bound for the `Knapsack` objective.
    pub knapsack_bound: Profit,
    /// Number-of-bins bound for the `BinPacking` objective.
    pub bin_packing_bound: BinPos,
    /// Cost bound for the `VariableSizedBinPacking` objective.
    pub variable_sized_bin_packing_bound: Profit,
    /// `true` iff the relaxation proves that the instance is infeasible.
    pub is_proven_infeasible: bool,
}

impl BarRelaxationOutput {
    fn new(bound: Value) -> Self {
        BarRelaxationOutput {
            time: 0.0,
            bound,
            knapsack_bound: f64::INFINITY,
            bin_packing_bound: 0,
            variable_sized_bin_packing_bound: 0.0,
            is_proven_infeasible: false,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Timer //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Deadline helper mirroring the role of `optimizationtools::Timer` upstream.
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
        self.time_limit.is_finite() && self.elapsed() >= self.time_limit
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Oriented variants //////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// An item type, possibly split into two "oriented variants" if it can
/// rotate: one variant per orientation the item may be packed in, each with
/// its own `(width, height)`.
#[derive(Clone, Copy, Debug)]
struct OrientedVariant {
    item_type_id: ItemTypeId,
    width: Length,
    height: Length,
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Pricing solver /////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Bar direction of a pricing problem: row-bars (filled by widths) or
/// column-bars (filled by heights).
#[derive(Clone, Copy)]
struct BarDirection {
    /// `true` for row patterns (knapsack weight is the variant width,
    /// capacity the bin width), `false` for column patterns.
    use_width: bool,
    /// Capacity of the one-dimensional knapsack: bin width for row patterns,
    /// bin height for column patterns.
    capacity: Length,
    /// Master row of the bar-count constraint.
    cap_row: RowIdx,
    /// Prefix of the generated column names.
    column_name_prefix: &'static str,
}

/// Result of one bar-direction pricing problem.
struct PriceBarsOutput {
    /// Reduced cost of the best pattern found (minus the cap-row dual).
    reduced_cost: Value,
    /// `true` iff the pricing knapsack was solved exactly (and its reduced
    /// cost is therefore a valid bound on the best reduced cost).
    exact: bool,
}

/// Pricing solver of the bar relaxation: one bounded 1D knapsack per bin type
/// and bar direction, solved exactly with [`crate::knapsack::solve`].
struct BarRelaxationPricingSolver {
    instance: Instance,
    variants: Vec<OrientedVariant>,
    /// For each bin type, the variants fitting it (and eligible for it).
    eligible_variants: Vec<Vec<VariantId>>,
    row_cap_row: Vec<RowIdx>,
    col_cap_row: Vec<RowIdx>,
    link1_row: Vec<Vec<RowIdx>>,
    link2_row: Vec<Vec<RowIdx>>,
    timer: Timer,
}

impl BarRelaxationPricingSolver {
    /// Profit of a variant in the pricing knapsack: the (signed) dual of its
    /// linking constraint. For a maximization model the knapsack maximizes
    /// `-dual`, for a minimization one it maximizes `dual`; this is the same
    /// sign convention as the upstream `column_generation` algorithm.
    fn variant_profit(
        objective: Objective,
        duals: &[Value],
        link_row: &[RowIdx],
        variant_id: VariantId,
    ) -> Value {
        let dual = duals[link_row[variant_id as usize] as usize];
        if objective == Objective::Knapsack {
            -dual
        } else {
            dual
        }
    }

    /// Solve the bounded 0-1 knapsack pricing problem of one bar direction for
    /// a single bin type, and append the best pattern column found to
    /// `columns`.
    ///
    /// The returned reduced cost is `achieved - duals[cap_row]` for a
    /// maximization model and `-achieved - duals[cap_row]` for a minimization
    /// one, where `achieved` is the profit of the selected pattern (0 when no
    /// variant has a positive profit).
    fn price_bars(
        &self,
        bin_type_id: BinTypeId,
        direction: &BarDirection,
        link_row: &[RowIdx],
        duals: &[Value],
        columns: &mut Vec<ColumnRef>,
    ) -> PriceBarsOutput {
        let objective = self.instance.objective();

        // Build the pricing knapsack. A zero or negative profit item can never
        // improve the knapsack objective whether selected or not, so it is
        // simply omitted (as upstream).
        let mut items: Vec<knapsack::Item> = Vec::new();
        let mut kp_to_variant: Vec<VariantId> = Vec::new();
        for &variant_id in &self.eligible_variants[bin_type_id as usize] {
            let profit = Self::variant_profit(objective, duals, link_row, variant_id);
            if profit <= 0.0 {
                continue;
            }
            let variant = self.variants[variant_id as usize];
            let length = if direction.use_width {
                variant.width
            } else {
                variant.height
            };
            let copies = self.instance.item_type(variant.item_type_id).copies;
            items.push(knapsack::Item::new(length, profit, copies));
            kp_to_variant.push(variant_id);
        }

        // Recompute the achieved value (and the per-variant selected copy
        // count) in our own precision, rather than trusting the knapsack
        // solve's own profit accounting.
        let mut selected_copies = vec![0_i64; self.variants.len()];
        let mut achieved = 0.0;
        let mut exact = true;
        if !items.is_empty() {
            if self.timer.needs_to_end() {
                // The time limit is reached: don't report a bound (the caller
                // converts a non-exact pricing into a vacuous overcost), and
                // don't add a stale column.
                return PriceBarsOutput {
                    reduced_cost: 0.0,
                    exact: false,
                };
            }
            let kp_instance = knapsack::Instance::new(direction.capacity, items);
            match knapsack::solve(&kp_instance, self.timer.remaining()) {
                Ok(solution) => {
                    exact = solution.optimal;
                    for (kp_item_type_id, &variant_id) in kp_to_variant.iter().enumerate() {
                        let copies = solution.copies[kp_item_type_id];
                        if copies <= 0 {
                            continue;
                        }
                        selected_copies[variant_id as usize] = copies;
                        let profit = Self::variant_profit(objective, duals, link_row, variant_id);
                        achieved += copies as Value * profit;
                    }
                }
                Err(_) => {
                    // Capacity too large for the exact DP memory budget: no
                    // pattern (and no bound) is reported for this direction.
                    return PriceBarsOutput {
                        reduced_cost: 0.0,
                        exact: false,
                    };
                }
            }
        }

        let reduced_cost = if objective == Objective::Knapsack {
            achieved - duals[direction.cap_row as usize]
        } else {
            -achieved - duals[direction.cap_row as usize]
        };

        let mut column = Column::new_continuous(0.0)
            .with_name(format!("{}{}", direction.column_name_prefix, bin_type_id))
            .with_bounds(0.0, f64::INFINITY);
        column.add_element(direction.cap_row, 1.0);
        for &variant_id in &kp_to_variant {
            let copies = selected_copies[variant_id as usize];
            if copies <= 0 {
                continue;
            }
            column.add_element(link_row[variant_id as usize], copies as Value);
        }
        columns.push(column.into_ref());

        PriceBarsOutput {
            reduced_cost,
            exact,
        }
    }
}

impl PricingSolver for BarRelaxationPricingSolver {
    fn solve_pricing(&mut self, input: PricingInput<'_>) -> Result<PricingOutput> {
        let duals = input.duals;
        let objective = self.instance.objective();
        let mut output = PricingOutput::default();
        let mut overcost = 0.0;
        let mut exact = true;

        for bin_type_id in 0..self.instance.number_of_bin_types() {
            let bin_type = self.instance.bin_type(bin_type_id);
            if bin_type.copies <= 0 || self.eligible_variants[bin_type_id as usize].is_empty() {
                continue;
            }

            // Row patterns: horizontal bars of capacity the bin width.
            let row_direction = BarDirection {
                use_width: true,
                capacity: bin_type.rect.x,
                cap_row: self.row_cap_row[bin_type_id as usize],
                column_name_prefix: "row_pattern_",
            };
            let row = self.price_bars(
                bin_type_id,
                &row_direction,
                &self.link1_row[bin_type_id as usize],
                duals,
                &mut output.columns,
            );
            // Any feasible LP solution has 'sum_q y_q^t <= H_t * copies_t'
            // (the row-cap row), so no single row-pattern column can ever be
            // worth more (Knapsack, Maximize) or cost less (Feasibility,
            // Minimize) than that, over the whole feasible region.
            if row.exact {
                overcost += if objective == Objective::Knapsack {
                    row.reduced_cost.max(0.0)
                } else {
                    row.reduced_cost.min(0.0)
                } * bin_type.rect.y as Value
                    * bin_type.copies as Value;
            } else {
                exact = false;
            }

            // Column patterns: vertical bars of capacity the bin height.
            let col_direction = BarDirection {
                use_width: false,
                capacity: bin_type.rect.y,
                cap_row: self.col_cap_row[bin_type_id as usize],
                column_name_prefix: "col_pattern_",
            };
            let col = self.price_bars(
                bin_type_id,
                &col_direction,
                &self.link2_row[bin_type_id as usize],
                duals,
                &mut output.columns,
            );
            if col.exact {
                overcost += if objective == Objective::Knapsack {
                    col.reduced_cost.max(0.0)
                } else {
                    col.reduced_cost.min(0.0)
                } * bin_type.rect.x as Value
                    * bin_type.copies as Value;
            } else {
                exact = false;
            }
        }

        output.overcost = if exact { overcost } else { f64::INFINITY };
        Ok(output)
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Helpers /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// `packingsolver::negative_penalty_sum(instance)`: worst-case profit
/// increase caused by resources with a negative penalty (see the module
/// documentation).
fn negative_penalty_sum(instance: &Instance) -> Profit {
    let mut sum = 0.0;
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let mut bin_sum = 0.0;
        for resource in &bin_type.resources {
            if resource.penalize && resource.penalty < 0.0 {
                bin_sum -= resource.penalty;
            }
        }
        sum += bin_type.copies as Profit * bin_sum;
    }
    sum
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Algorithm ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Compute the bar-relaxation bound of a `rectangle` instance.
///
/// Supported objectives, as upstream:
/// * `Knapsack`: sets [`BarRelaxationOutput::knapsack_bound`] (a profit
///   upper bound);
/// * `BinPacking`: requires exactly one bin type and sets
///   [`BarRelaxationOutput::bin_packing_bound`] (a bin-count lower bound);
/// * `VariableSizedBinPacking` / `VariableSizedBinPackingWithLeftovers`: sets
///   [`BarRelaxationOutput::variable_sized_bin_packing_bound`] (a cost lower
///   bound);
/// * `Feasibility`: sets [`BarRelaxationOutput::is_proven_infeasible`] when
///   the relaxation is infeasible.
///
/// The other objectives are rejected with an error.
pub fn bar_relaxation(
    instance: &Instance,
    parameters: &BarRelaxationParameters,
) -> Result<BarRelaxationOutput> {
    let timer = Timer::new(parameters.time_limit);
    let objective = instance.objective();
    let objective_supported = objective == Objective::Knapsack
        || objective == Objective::Feasibility
        || objective == Objective::BinPacking
        || is_variable_sized_bin_packing(objective);
    if !objective_supported {
        return Err(Error::invalid(format!(
            "{}: unsupported objective: {:?}.",
            FUNC_SIGNATURE, objective
        )));
    }
    // For 'BinPacking' with several bin types, the objective value (a total
    // cost) would no longer convert to a bin *count* by a single division:
    // that conversion relies on every bin costing the same amount.
    if objective == Objective::BinPacking && instance.number_of_bin_types() != 1 {
        return Err(Error::invalid(format!(
            "{}: the 'BinPacking' objective requires exactly one bin type; \
             number of bin types: {}.",
            FUNC_SIGNATURE,
            instance.number_of_bin_types()
        )));
    }

    let sense = if objective == Objective::Knapsack {
        ObjectiveDirection::Maximize
    } else {
        ObjectiveDirection::Minimize
    };

    let number_of_bin_types = instance.number_of_bin_types();
    let number_of_item_types = instance.number_of_item_types();

    // Build the oriented variants: one per item type, plus a second one for
    // item types that may rotate.
    let mut variants: Vec<OrientedVariant> = Vec::new();
    for item_type_id in 0..number_of_item_types {
        let item_type = instance.item_type(item_type_id);
        variants.push(OrientedVariant {
            item_type_id,
            width: item_type.rect.x,
            height: item_type.rect.y,
        });
        if !item_type.oriented {
            variants.push(OrientedVariant {
                item_type_id,
                width: item_type.rect.y,
                height: item_type.rect.x,
            });
        }
    }
    let number_of_variants = variants.len();

    // For each bin type, the variants that fit it (and are eligible for it).
    let mut eligible_variants: Vec<Vec<VariantId>> = vec![Vec::new(); number_of_bin_types as usize];
    for bin_type_id in 0..number_of_bin_types {
        let bin_type = instance.bin_type(bin_type_id);
        for (variant_id, variant) in variants.iter().enumerate() {
            if variant.width > bin_type.rect.x || variant.height > bin_type.rect.y {
                continue;
            }
            let item_type = instance.item_type(variant.item_type_id);
            if item_type.eligibility_id != -1
                && !bin_type.eligibility_ids.contains(&item_type.eligibility_id)
            {
                continue;
            }
            eligible_variants[bin_type_id as usize].push(variant_id as VariantId);
        }
    }

    let mut model = Model::new(sense);

    // Rows.
    let mut row_cap_row: Vec<RowIdx> = vec![0; number_of_bin_types as usize];
    let mut col_cap_row: Vec<RowIdx> = vec![0; number_of_bin_types as usize];
    let mut link1_row: Vec<Vec<RowIdx>> =
        vec![vec![-1; number_of_variants]; number_of_bin_types as usize];
    let mut link2_row: Vec<Vec<RowIdx>> =
        vec![vec![-1; number_of_variants]; number_of_bin_types as usize];
    let mut item_row: Vec<RowIdx> = vec![0; number_of_item_types as usize];

    for bin_type_id in 0..number_of_bin_types {
        // These rows mix a static column (the relaxed bin count, with a
        // negative coefficient) with generated bar-pattern columns (with a
        // positive coefficient): 'coefficient_lower_bound' is set to a
        // negative value to disable the column-generation solver's "row
        // already saturated by fixed columns" shortcut, which assumes a row
        // can only be driven towards its upper bound by generated columns.
        // This model never fixes any column anyway (no branch-and-price is
        // performed on it), so the shortcut would only ever misfire.
        row_cap_row[bin_type_id as usize] = model.add_row(Row {
            name: format!("row_cap_{}", bin_type_id),
            lower_bound: f64::NEG_INFINITY,
            upper_bound: 0.0,
            coefficient_lower_bound: -1.0,
            ..Row::default()
        });
        col_cap_row[bin_type_id as usize] = model.add_row(Row {
            name: format!("col_cap_{}", bin_type_id),
            lower_bound: f64::NEG_INFINITY,
            upper_bound: 0.0,
            coefficient_lower_bound: -1.0,
            ..Row::default()
        });
        for &variant_id in &eligible_variants[bin_type_id as usize] {
            let item_type = instance.item_type(variants[variant_id as usize].item_type_id);
            link1_row[bin_type_id as usize][variant_id as usize] = model.add_row(Row {
                name: format!("link1_{}_{}", bin_type_id, variant_id),
                lower_bound: 0.0,
                upper_bound: 0.0,
                coefficient_lower_bound: -1.0,
                coefficient_upper_bound: item_type.copies as Value,
                ..Row::default()
            });
            link2_row[bin_type_id as usize][variant_id as usize] = model.add_row(Row {
                name: format!("link2_{}_{}", bin_type_id, variant_id),
                lower_bound: 0.0,
                upper_bound: 0.0,
                coefficient_lower_bound: -1.0,
                coefficient_upper_bound: item_type.copies as Value,
                ..Row::default()
            });
        }
    }
    for item_type_id in 0..number_of_item_types {
        let item_type = instance.item_type(item_type_id);
        // Knapsack: at least 'copies_min' (0 unless explicitly forced) and at
        // most 'copies' (a subset may be left unpacked).
        // Feasibility/BinPacking/VariableSizedBinPacking: 'copies_min' equals
        // 'copies' (every item must be packed), so this is still exact.
        item_row[item_type_id as usize] = model.add_row(Row {
            name: format!("item_{}", item_type_id),
            lower_bound: item_type.copies_min as Value,
            upper_bound: item_type.copies as Value,
            coefficient_lower_bound: -1.0,
            coefficient_upper_bound: item_type.copies as Value,
            ..Row::default()
        });
    }

    // Static columns: the relaxed bin count 'k_t' for each bin type, and the
    // relaxed item-copies-assigned-to-bin-type 'n_{i,t}' for each bin type /
    // eligible variant pair.
    for bin_type_id in 0..number_of_bin_types {
        let bin_type = instance.bin_type(bin_type_id);

        let k_objective = match objective {
            Objective::Knapsack | Objective::Feasibility => 0.0,
            _ => bin_type.cost,
        };
        let mut k_column = Column::new_continuous(k_objective)
            .with_name(format!("k_{}", bin_type_id))
            .with_bounds(bin_type.copies_min as Value, bin_type.copies as Value);
        // A row-pattern (capacity = bin width) is a horizontal unit-height
        // strip: a bin holds as many of them as it is tall.
        k_column.add_element(
            row_cap_row[bin_type_id as usize],
            -(bin_type.rect.y as Value),
        );
        // Symmetrically, a column-pattern (capacity = bin height) is a
        // vertical unit-width strip: a bin holds as many of them as it is
        // wide.
        k_column.add_element(
            col_cap_row[bin_type_id as usize],
            -(bin_type.rect.x as Value),
        );
        model.add_static_column(k_column);

        for &variant_id in &eligible_variants[bin_type_id as usize] {
            let variant = variants[variant_id as usize];
            let item_type = instance.item_type(variant.item_type_id);
            let n_objective = if objective == Objective::Knapsack {
                item_type.profit
            } else {
                0.0
            };
            let mut n_column = Column::new_continuous(n_objective)
                .with_name(format!("n_{}_{}", bin_type_id, variant_id))
                .with_bounds(0.0, item_type.copies as Value);
            // A row-pattern is a horizontal unit-height strip, so a placed
            // copy of this variant spans as many of them as its height.
            n_column.add_element(
                link1_row[bin_type_id as usize][variant_id as usize],
                -(variant.height as Value),
            );
            // Symmetrically, a column-pattern is a vertical unit-width strip,
            // spanned as many times as this variant's width.
            n_column.add_element(
                link2_row[bin_type_id as usize][variant_id as usize],
                -(variant.width as Value),
            );
            n_column.add_element(item_row[variant.item_type_id as usize], 1.0);
            model.add_static_column(n_column);
        }
    }

    // The Rust master-LP builder cannot solve a model with no column at all
    // (HiGHS reports an error), whereas upstream's LP solver treats such a
    // model as trivially optimal. The model is empty when the instance has no
    // bin type; add a neutral column fixed at zero so the LP stays solvable.
    // It contributes nothing to any row, so it cannot end up in a solution.
    if model.number_of_static_columns() == 0 {
        model.add_static_column(
            Column::new_continuous(0.0)
                .with_name("neutral")
                .with_bounds(0.0, 0.0),
        );
    }

    // Pricing solver.
    model.set_pricing_solver(Box::new(BarRelaxationPricingSolver {
        instance: instance.clone(),
        variants,
        eligible_variants,
        row_cap_row,
        col_cap_row,
        link1_row,
        link2_row,
        timer,
    }));

    let cg_parameters = ColumnGenerationParameters {
        base: ColumnGenerationBaseParameters {
            verbosity_level: parameters.verbosity_level,
            time_limit: parameters.time_limit,
            ..ColumnGenerationBaseParameters::default()
        },
        ..ColumnGenerationParameters::default()
    };
    let cg_output = column_generation(&mut model, &cg_parameters)?;
    let bound = cg_output.bound;

    let mut output = BarRelaxationOutput::new(bound);
    output.time = timer.elapsed();

    // By the extended-reals convention, the optimal value of an infeasible
    // problem is +inf for a minimization objective and -inf for a
    // maximization one. This is checked before any objective-specific bound
    // conversion below (in particular before BinPacking's own, since
    // converting +inf would be undefined).
    if bound == sense.infinity() {
        output.is_proven_infeasible = true;
        return Ok(output);
    }

    match objective {
        Objective::Knapsack => {
            // This bound ignores resources entirely. A 'penalize' resource
            // with a negative penalty increases the reported profit when
            // triggered, so add back the worst case to keep the bound valid.
            if bound.is_finite() {
                output.knapsack_bound = bound + negative_penalty_sum(instance);
            }
        }
        Objective::Feasibility => {}
        Objective::BinPacking => {
            // A single bin type (enforced above), so the total-cost bound
            // converts to a bin-count bound by dividing by that one cost. The
            // '-0.001' guards against floating-point noise from the LP solve
            // nudging the ceiling up past the true value, which would make the
            // bound unsound.
            if bound.is_finite() {
                let cost = instance.bin_type(0).cost;
                output.bin_packing_bound = ((bound / cost - 0.001).ceil()) as BinPos;
            }
        }
        _ => {
            // VariableSizedBinPacking (with or without leftovers).
            if bound.is_finite() {
                output.variable_sized_bin_packing_bound = bound;
            }
        }
    }

    Ok(output)
}
