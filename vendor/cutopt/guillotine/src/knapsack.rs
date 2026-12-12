//! Bounded one-dimensional knapsack solver.
//!
//! Base of the faithful Rust port of the 1D knapsack sub-solver that
//! PackingSolver uses in its column-generation pricing. The upstream library
//! is `fontanf/knapsacksolver`, pinned by PackingSolver in
//! `packingsolver/extern/CMakeLists.txt` at commit
//! `af3ed6894fe7235735ce98b69fc34dcebfbf6f23` ("Add a maximum number of states
//! to dynamic_programming_primal_dual").
//!
//! # Upstream model and adaptation to bounded multiplicities
//!
//! Upstream `knapsacksolver` models a **0-1 knapsack**: one `Item` per unit,
//! with `Weight = int64_t`, `Profit = int64_t`, plus the classes `Instance`,
//! `Solution`, `FullSort`/`PartialSort`, and the algorithms
//! `dynamic_programming_primal_dual`, `dynamic_programming_bellman_*`,
//! `greedy`, `upper_bound_dantzig`, `upper_bound`, `upper_bound_reverse`.
//!
//! PackingSolver works with *bounded* item types (a number of copies) and
//! floating-point profits. It bridges the two as follows (see
//! `packingsolver/src/onedimensional/dynamic_programming.cpp` and the pinned
//! `knapsacksolver/src/instance_builder.cpp`):
//!
//! * bounded multiplicities are encoded as 0-1 *chunks* by geometric
//!   decomposition (`copies = 1, 2, 4, ...`, each chunk carrying
//!   `chunk_copies * weight` and `chunk_copies * profit`, and chunks heavier
//!   than the capacity are dropped);
//! * floating-point profits are scaled to `int64_t` by
//!   `InstanceFromFloatProfitsBuilder` (a power-of-two multiplier, rounding,
//!   a minimum rounded profit of 1 and several overflow guards);
//! * the resulting 0-1 instance is solved exactly by
//!   `dynamic_programming_primal_dual`.
//!
//! This module exposes the bounded model directly (`Item::copies`), keeps
//! profits as `f64` (the crate's `Profit`) and keeps the parts of upstream
//! that are independent of the algorithm:
//!
//! | This module | Upstream `knapsacksolver` |
//! | --- | --- |
//! | [`Item`] | `Item` (+ `copies`, + no cached `efficiency` field) |
//! | [`Instance`] | `Instance` / `InstanceBuilder` (+ `copies`) |
//! | [`Solution`] | `Solution` (+ `optimal`/`bound`, see below) |
//! | [`decompose_copies`] | geometric decomposition from PackingSolver |
//! | [`greedy`] | `greedy` (`src/algorithms/greedy.cpp`) |
//! | [`dantzig_bound`] | `upper_bound_dantzig` (`src/algorithms/upper_bound_dantzig.cpp`) |
//! | [`upper_bound`] | `upper_bound` (`include/knapsacksolver/upper_bound.hpp`) |
//! | [`upper_bound_reverse`] | `upper_bound_reverse` (same header) |
//! | [`Instance::compute_sorted_items`] | `Instance::compute_sorted_items` |
//! | [`solve_primal_dual`] | `dynamic_programming_primal_dual` (`src/algorithms/dynamic_programming_primal_dual.cpp`) |
//! | [`PrimalDualParameters`] | `DynamicProgrammingPrimalDualParameters` |
//! | (internal) `PartialSort` | `PartialSort` (`src/sort.cpp`) |
//! | (internal) `PartialSetFactory` | `optimizationtools::PartialSetFactory` |
//!
//! # Algorithm of [`solve`]
//!
//! [`solve`] computes the **exact** optimum with a pseudo-polynomial dynamic
//! program over the capacity, i.e. the bounded analogue of upstream
//! `dynamic_programming_bellman_array_all` (which fills the whole
//! `(item, weight)` table and then reconstructs the solution). For one item
//! type the transition
//!
//! `next[w] = max_{0 <= k <= min(copies, w / weight)} dp[w - k * weight] + k * profit`
//!
//! is evaluated in `O(capacity)` with a monotone deque per residue class
//! modulo the item weight, so the whole DP is `O(number_of_items * capacity)`
//! **independently of the number of copies** (no chunk/0-1 explosion).
//! `dp[w]` is the best profit of a selection whose total weight is at most
//! `w` (`Solution` may leave capacity unused).
//!
//! Reconstruction uses a Hirschberg-style divide and conquer: split the items
//! in two halves, compute the DP arrays of both halves, choose the capacity
//! split that maximizes the sum, and recurse. This keeps the memory at
//! `O(capacity)` (two `f64` arrays). The total time stays `O(number_of_items *
//! capacity)` (the per-level workload halves: `2 * n * C`).
//!
//! Items with `weight == 0` and `profit > 0` are free profit: every copy is
//! taken. Items with `profit <= 0` are never taken (they cannot improve the
//! optimum and would only consume capacity), so they receive `0` copies.
//!
//! # Primal-dual algorithm of [`solve_primal_dual`]
//!
//! [`solve_primal_dual`] is the faithful port of upstream's default algorithm,
//! `dynamic_programming_primal_dual`:
//!
//! * `PartialSort` (`src/sort.cpp`) is ported as the internal `PartialSort`:
//!   partial quicksort by efficiency around the break item, break solution,
//!   mandatory items, lazy left/right interval sorting,
//!   `bound_item_left`/`bound_item_right`, `move_item_to_core` and `check`;
//! * a Pareto frontier of `(weight, profit)` states is grown from the Dantzig
//!   break solution, alternately adding the item at position `t` from the
//!   right (`add_item`) and removing the item at position `s` from the left
//!   (`remove_item`), with Dantzig-bound pruning, `pairing` (via
//!   `find_state`) and the `maximum_number_of_states` stop;
//! * the greedy incumbent and the Dantzig bound seed the output;
//! * when the state list is exhausted without closing the gap, the algorithm
//!   rebuilds the solution of the best state and recursively solves a reduced
//!   sub-instance built from the untracked core items (this is what makes
//!   `partial_solution_size` exact even when it is small);
//! * the bounded item types are encoded with the geometric decomposition of
//!   PackingSolver ([`decompose_copies`]) and the selected chunks are mapped
//!   back to copies.
//!
//! This is the algorithm PackingSolver's one-dimensional dynamic programming
//! uses for its pricing sub-problems (with `pairing = true` and a
//! `maximum_number_of_states` budget); [`solve`] (exact, `O(items *
//! capacity)`) is kept as an independent reference/oracle and as a fallback
//! for capacities that are small enough for the pseudo-polynomial DP.
//!
//! # Differences with upstream
//!
//! * **Float profits.** PackingSolver scales `f64` profits to `int64_t`
//!   through `InstanceFromFloatProfitsBuilder` before calling upstream; this
//!   module runs both algorithms directly on `f64`. For integer-valued profits
//!   within the exact `f64` range the result is identical; for arbitrary
//!   fractional profits the comparisons use ordinary `f64` rounding instead of
//!   the integer scaling (the selected selection is optimal up to
//!   ties/rounding).
//! * **Bounded copies.** Upstream only solves 0-1 instances; here
//!   `solve_primal_dual` builds the geometric chunk decomposition itself
//!   ([`decompose_copies`], same chunks as PackingSolver) and maps the selected
//!   chunks back to copies, while [`solve`] handles `copies` natively.
//! * **Default parameters.** [`solve_primal_dual`] uses the upstream library
//!   defaults (`pairing = false`, `partial_solution_size = 64`, no state
//!   limit). PackingSolver passes `pairing = true`: use
//!   [`solve_primal_dual_with_parameters`] to reproduce that configuration.
//! * **Timer / state limit.** Upstream checks an `optimizationtools::Timer`
//!   inside the algorithm and exposes `maximum_number_of_states`; here both
//!   are exposed through [`PrimalDualParameters`] and checked with the same
//!   placement (after each item, and between recursive calls). `time_limit <=
//!   0` or non-finite means "no limit".
//! * **Interrupted runs.** When the time limit or the state limit interrupts
//!   the primal-dual, the returned solution is the current greedy/incumbent
//!   solution with `optimal = false` and a valid upper bound, mirroring
//!   upstream's interrupted `Output` (feasible solution + valid bound).
//! * **Degenerate inputs.** Upstream `InstanceFromFloatProfitsBuilder`
//!   requires strictly positive weights and profits. This module accepts
//!   weights `>= 0` and copies `>= 0`, ignores items with `profit <= 0`, and
//!   takes all copies of zero-weight positive-profit items.
//! * **Efficiency comparisons.** Upstream sorts by cross-multiplication
//!   (`p1 * w2` vs `p2 * w1`); here chunks are sorted by the `f64` ratio to
//!   keep a valid total order. Ties keep the deterministic generation order
//!   (upstream tie order is unspecified).
//! * **`Solution::bound` and `Solution::optimal`.** Upstream `Output` has
//!   `value` and `bound`; `Solution` has neither. [`solve`] sets
//!   `optimal = true` and `bound = profit` on success; when the time limit
//!   interrupts the DP it returns the greedy incumbent with `optimal = false`
//!   and a valid Dantzig upper bound, mirroring upstream's interrupted output
//!   (feasible solution + valid bound, not proven optimal).
//! # API notes
//!
//! [`solve`] and [`solve_primal_dual`] return `Result<Solution, String>`:
//! `Err` is reserved for invalid instances (negative capacity/weight/copies,
//! non-finite profit) and, for [`solve`], for capacities too large for the
//! exact DP memory budget. All weight/profit arithmetic is checked or
//! saturating as documented in each function. Both solvers fill the same
//! [`Solution`] (`profit`, `weight`, `copies`, `optimal`, `bound`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Weight of an item, or capacity of the knapsack.
///
/// Mirrors `knapsacksolver::Weight` (`int64_t`).
pub type Weight = i64;

/// Profit of an item, or value of a solution.
///
/// Mirrors `knapsacksolver::Profit` for the value type; upstream uses
/// `int64_t` profits after the `f64 -> int64_t` scaling of PackingSolver (see
/// the module documentation).
pub type Profit = f64;

/// Identifier of an item: an index in [`Instance::items`].
///
/// Mirrors `knapsacksolver::ItemId` (`int64_t`).
pub type ItemId = i64;

/// Maximum amount of memory (in bytes) that the exact dynamic programming of
/// [`solve`] is allowed to allocate for its value arrays.
///
/// The DP keeps two `f64` arrays of `capacity + 1` elements, so the practical
/// capacity limit is around 130 million. Bigger instances return an error
/// instead of aborting or exhausting the machine.
const MAX_DP_MEMORY_BYTES: u128 = 2 * 1024 * 1024 * 1024;

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////////// Item //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// An item type with a bounded number of copies.
///
/// Upstream `knapsacksolver::Item` models a single 0-1 item (`weight`,
/// `profit`, and a computed `efficiency` field). Here one `Item` models an
/// item *type*: `copies` is the maximum number of units that can be selected.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Item {
    /// Weight of one copy. Must be `>= 0` (validated by the solvers).
    pub weight: Weight,
    /// Profit of one copy. Must be finite (validated by the solvers).
    pub profit: Profit,
    /// Number of available copies. Must be `>= 0` (validated by the solvers).
    pub copies: i64,
}

impl Item {
    /// Create a new item type.
    pub fn new(weight: Weight, profit: Profit, copies: i64) -> Self {
        Item {
            weight,
            profit,
            copies,
        }
    }

    /// Profit per unit of weight, as upstream's computed `Item::efficiency`.
    ///
    /// For a zero-weight item this is `+inf` (positive profit), `NaN` (zero
    /// profit) or `-inf` (negative profit); such items are handled separately
    /// by the solvers and never enter the efficiency-sorted chunk lists.
    pub fn efficiency(&self) -> Profit {
        self.profit / self.weight as Profit
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Instance ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A bounded 1D knapsack instance.
///
/// Mirrors `knapsacksolver::Instance` with the multiplicity of each item type
/// stored directly in the item instead of being encoded as repeated 0-1 items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    /// Capacity of the knapsack. Must be `>= 0` (validated by the solvers).
    pub capacity: Weight,
    /// Item types.
    pub items: Vec<Item>,
}

impl Instance {
    /// Create a new instance from an explicit list of item types.
    pub fn new(capacity: Weight, items: Vec<Item>) -> Self {
        Instance { capacity, items }
    }

    /// Number of item types (upstream `Instance::number_of_items`).
    pub fn number_of_items(&self) -> ItemId {
        self.items.len() as ItemId
    }

    /// Item type with identifier `item_id`.
    ///
    /// Panics if `item_id` is out of range, like indexing a slice.
    pub fn item(&self, item_id: ItemId) -> &Item {
        &self.items[item_id as usize]
    }

    /// Total number of copies over all item types.
    ///
    /// Upstream's 0-1 instance has one item per copy; this is the equivalent
    /// count. Saturates at `i64::MAX`.
    pub fn total_number_of_copies(&self) -> i64 {
        let mut total: i128 = 0;
        for item in &self.items {
            total += item.copies as i128;
        }
        total.min(i64::MAX as i128) as i64
    }

    /// Total weight over all copies (upstream's 0-1 `total_item_weight`).
    ///
    /// Saturates at `i64::MAX`.
    pub fn total_item_weight(&self) -> Weight {
        let mut total: i128 = 0;
        for item in &self.items {
            total += item.copies as i128 * item.weight as i128;
        }
        total.min(i64::MAX as i128) as Weight
    }

    /// Total profit over all copies (upstream's `total_item_profit`).
    pub fn total_item_profit(&self) -> Profit {
        let mut total = 0.0;
        for item in &self.items {
            total += item.copies as Profit * item.profit;
        }
        total
    }

    /// Highest item weight (upstream's `highest_item_weight`).
    pub fn highest_item_weight(&self) -> Weight {
        self.items.iter().map(|item| item.weight).max().unwrap_or(0)
    }

    /// Highest item profit (upstream's `highest_item_profit`).
    pub fn highest_item_profit(&self) -> Profit {
        self.items
            .iter()
            .map(|item| item.profit)
            .fold(0.0, Profit::max)
    }

    /// Item identifiers sorted by decreasing efficiency.
    ///
    /// Port of `Instance::compute_sorted_items`; upstream compares
    /// `profit * weight` products, this method compares `f64` efficiencies to
    /// keep a valid total order (see module documentation). Zero-weight items
    /// sort first when their profit is positive.
    pub fn compute_sorted_items(&self) -> Vec<ItemId> {
        let mut sorted_items: Vec<ItemId> = (0..self.items.len() as ItemId).collect();
        sorted_items.sort_by(|&item_id_1, &item_id_2| {
            let efficiency_2 = self.item(item_id_2).efficiency();
            efficiency_2.total_cmp(&self.item(item_id_1).efficiency())
        });
        sorted_items
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Solution ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A knapsack solution.
///
/// Mirrors `knapsacksolver::Solution` (`contains`, `weight`, `profit`,
/// `feasible`, ...) with the multiplicity of each item type and two
/// additional fields (`optimal`, `bound`) mirroring upstream's `Output`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solution {
    /// Profit of the selection, accumulated in item order.
    pub profit: Profit,
    /// Total weight of the selection.
    pub weight: Weight,
    /// Number of selected copies of each item type (`copies[item_id]`).
    pub copies: Vec<i64>,
    /// True iff the solution is proven optimal (upstream: `value == bound`).
    pub optimal: bool,
    /// Upper bound on the optimal profit known when the solution was built.
    /// Equal to `profit` when `optimal` is true.
    pub bound: Profit,
}

impl Solution {
    /// Empty solution (zero copies of every item type).
    pub fn new(instance: &Instance) -> Self {
        Solution {
            profit: 0.0,
            weight: 0,
            copies: vec![0; instance.items.len()],
            optimal: false,
            bound: Profit::INFINITY,
        }
    }

    /// True iff the solution contains at least one copy of `item_id`.
    ///
    /// Panics if `item_id` is out of range, like indexing a slice.
    pub fn contains(&self, item_id: ItemId) -> bool {
        self.copies[item_id as usize] > 0
    }

    /// Total number of selected copies.
    pub fn number_of_copies(&self) -> i64 {
        let mut total: i128 = 0;
        for &copies in &self.copies {
            total += copies as i128;
        }
        total.min(i64::MAX as i128) as i64
    }

    /// True iff the selection is feasible for `instance`.
    ///
    /// Checks the number of copies of each type and the capacity.
    pub fn feasible(&self, instance: &Instance) -> bool {
        if self.copies.len() != instance.items.len() {
            return false;
        }
        let mut weight: i128 = 0;
        for (item, &copies) in instance.items.iter().zip(self.copies.iter()) {
            if copies < 0 || copies > item.copies {
                return false;
            }
            weight += copies as i128 * item.weight as i128;
        }
        weight <= instance.capacity as i128
    }
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// Validation ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Check the domain restrictions of [`Item`] and [`Instance`].
fn validate(instance: &Instance) -> Result<(), String> {
    if instance.capacity < 0 {
        return Err(format!(
            "knapsack capacity must be non-negative, got {}",
            instance.capacity
        ));
    }
    for (item_id, item) in instance.items.iter().enumerate() {
        if item.weight < 0 {
            return Err(format!(
                "item {}: weight must be non-negative, got {}",
                item_id, item.weight
            ));
        }
        if item.copies < 0 {
            return Err(format!(
                "item {}: number of copies must be non-negative, got {}",
                item_id, item.copies
            ));
        }
        if item.profit.is_nan() {
            return Err(format!("item {}: profit must not be NaN", item_id));
        }
        if !item.profit.is_finite() {
            return Err(format!(
                "item {}: profit must be finite, got {}",
                item_id, item.profit
            ));
        }
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// Time limit /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Deadline of a solver run.
///
/// Mirrors the role of `optimizationtools::Timer::needs_to_end` in upstream.
/// A non-positive or non-finite time limit means "no limit".
#[derive(Clone, Copy, Debug)]
struct Deadline {
    end: Option<Instant>,
}

impl Deadline {
    fn new(time_limit: f64) -> Self {
        if time_limit.is_finite() && time_limit > 0.0 {
            Deadline {
                end: Instant::now().checked_add(Duration::from_secs_f64(time_limit)),
            }
        } else {
            Deadline { end: None }
        }
    }

    fn expired(&self) -> bool {
        match self.end {
            Some(end) => Instant::now() >= end,
            None => false,
        }
    }
}

/// Reason why the exact DP stopped early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DpError {
    /// The time limit expired.
    TimeLimit,
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Chunk encoding //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// 0-1 chunk of copies of an item type, as produced by PackingSolver's
/// geometric decomposition.
#[derive(Clone, Copy, Debug)]
struct Chunk {
    item_id: ItemId,
    copies: i64,
    weight: Weight,
    profit: Profit,
}

/// Geometric decomposition of the bounded item types into 0-1 chunks.
///
/// Faithful port of the loop of
/// `packingsolver/src/onedimensional/dynamic_programming.cpp`: for each item
/// type, chunks of `1, 2, 4, ...` copies are generated (the last one clamped
/// to the remaining number of copies) with
/// `weight = copies * item.weight` and `profit = copies * item.profit`.
/// As upstream, the decomposition of an item type stops at the first chunk
/// heavier than the capacity: any feasible selection uses at most
/// `capacity / weight` copies, which is representable with the chunks already
/// generated.
fn build_chunks(instance: &Instance) -> Vec<Chunk> {
    let capacity = instance.capacity as i128;
    let mut chunks = Vec::new();
    for (item_id, item) in instance.items.iter().enumerate() {
        if item.weight <= 0 || item.copies <= 0 {
            continue;
        }
        let weight = item.weight as i128;
        let copies = item.copies as i128;
        let mut total: i128 = 0;
        let mut chunk_copies: i128 = 1;
        while total < copies {
            let copies_cur = (copies - total).min(chunk_copies);
            let weight_cur = copies_cur * weight;
            if weight_cur > capacity {
                break;
            }
            chunks.push(Chunk {
                item_id: item_id as ItemId,
                copies: copies_cur as i64,
                weight: weight_cur as Weight,
                profit: copies_cur as Profit * item.profit,
            });
            total += copies_cur;
            chunk_copies *= 2;
        }
    }
    chunks
}

/// Chunks of the item types that can improve the optimum
/// (`weight > 0`, `profit > 0`).
fn useful_chunks(instance: &Instance) -> Vec<Chunk> {
    build_chunks(instance)
        .into_iter()
        .filter(|chunk| chunk.profit > 0.0)
        .collect()
}

/// Sort chunks by decreasing efficiency.
///
/// `f64` ratios + `total_cmp` are used instead of upstream's
/// `profit_1 * weight_2 > profit_2 * weight_1` comparison, so that the
/// comparator is a valid total order for `slice::sort_by`.
fn sort_chunks_by_efficiency(chunks: &mut [Chunk]) {
    chunks.sort_by(|chunk_1, chunk_2| {
        let efficiency_1 = chunk_1.profit / chunk_1.weight as Profit;
        let efficiency_2 = chunk_2.profit / chunk_2.weight as Profit;
        efficiency_2.total_cmp(&efficiency_1)
    });
}

/// Decompose the copies of each item type into 0-1 chunks.
///
/// This is a port of the geometric decomposition used by PackingSolver before
/// calling upstream `knapsacksolver` (which only accepts 0-1 instances), so
/// that a future port of `dynamic_programming_primal_dual` can build exactly
/// the same 0-1 instance upstream sees:
///
/// ```text
/// use guillotine::knapsack::{decompose_copies, Instance, Item};
/// let instance = Instance::new(10, vec![Item::new(2, 1.0, 5)]);
/// // Copies: 1, 2 and 2 (the last chunk is clamped).
/// let chunks = decompose_copies(&instance).unwrap();
/// assert_eq!(chunks, vec![(0, 1), (0, 2), (0, 2)]);
/// ```
///
/// The order of the returned pairs is the order in which the chunks would be
/// appended to the 0-1 `knapsacksolver::Instance`, and the item identifier is
/// the index of the bounded item type it comes from. Chunks heavier than the
/// capacity are omitted (as in PackingSolver), which still represents every
/// feasible selection. Item types with `weight <= 0` or `copies <= 0` produce
/// no chunks (PackingSolver's 0-1 encoding cannot represent zero-weight
/// items; they are handled separately by [`solve`]).
pub fn decompose_copies(instance: &Instance) -> Result<Vec<(ItemId, i64)>, String> {
    validate(instance)?;
    Ok(build_chunks(instance)
        .into_iter()
        .map(|chunk| (chunk.item_id, chunk.copies))
        .collect())
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Bounds ///////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Value of the solution if all the remaining capacity is filled with items
/// of the efficiency of `item_id`.
///
/// Port of the inline `knapsacksolver::upper_bound`
/// (`include/knapsacksolver/upper_bound.hpp`). Upstream is integral and
/// computes `current_profit + ((capacity - current_weight) * profit) / weight`
/// with integer division; this port keeps the real value
/// (`current_profit + (capacity - current_weight) * profit / weight`), which is
/// still a valid upper bound (fractional item allowed) and slightly tighter.
///
/// Panics if `current_weight > instance.capacity` (documented precondition of
/// the upstream function) or if `item_id` is out of range. `item_id == -1`
/// returns `current_profit`, as upstream.
pub fn upper_bound(
    instance: &Instance,
    current_profit: Profit,
    current_weight: Weight,
    item_id: ItemId,
) -> Profit {
    assert!(
        current_weight <= instance.capacity,
        "current_weight ({}) must be smaller than or equal to the capacity ({})",
        current_weight,
        instance.capacity
    );
    if item_id < 0 {
        return current_profit;
    }
    let item = instance.item(item_id);
    current_profit
        + (instance.capacity - current_weight) as Profit * item.profit / item.weight as Profit
}

/// Value of the solution if all the overcapacity is fixed by removing items
/// with the efficiency of `item_id`.
///
/// Port of the inline `knapsacksolver::upper_bound_reverse`
/// (`include/knapsacksolver/upper_bound.hpp`). Upstream is integral and
/// computes `current_profit + ((capacity - current_weight) * profit + 1) /
/// weight - 1` with truncating integer division; this port keeps the real
/// value `current_profit + (capacity - current_weight) * profit / weight`
/// (with `capacity - current_weight < 0`), which is a valid upper bound in real
/// arithmetic. Returns `Profit::NEG_INFINITY` for `item_id == -1`, where
/// upstream returns the `-1` sentinel (valid because upstream profits are
/// strictly positive).
///
/// Panics if `current_weight <= instance.capacity` (the upstream function
/// requires a strictly overweight state) or if `item_id` is out of range.
pub fn upper_bound_reverse(
    instance: &Instance,
    current_profit: Profit,
    current_weight: Weight,
    item_id: ItemId,
) -> Profit {
    assert!(
        current_weight > instance.capacity,
        "current_weight ({}) must be strictly greater than the capacity ({})",
        current_weight,
        instance.capacity
    );
    if item_id < 0 {
        return Profit::NEG_INFINITY;
    }
    let item = instance.item(item_id);
    current_profit
        + (instance.capacity - current_weight) as Profit * item.profit / item.weight as Profit
}

/// Dantzig upper bound of the bounded instance.
///
/// Port of `knapsacksolver::upper_bound_dantzig`
/// (`src/algorithms/upper_bound_dantzig.cpp`): compute the `FullSort` break
/// solution (greedy prefix in decreasing efficiency) and relax the
/// fractional break chunk. As in upstream, if all items fit the bound is the
/// total profit, and the profit of zero-weight positive-profit items (always
/// selected) is added. Items with `profit <= 0` never improve the optimum and
/// are ignored.
///
/// The returned value is a valid upper bound of the optimal profit (up to
/// `f64` rounding).
pub fn dantzig_bound(instance: &Instance) -> Result<Profit, String> {
    validate(instance)?;
    let mut chunks = useful_chunks(instance);
    sort_chunks_by_efficiency(&mut chunks);
    Ok(zero_weight_profit(instance) + dantzig_bound_sorted(instance, &chunks))
}

/// Dantzig bound of the sorted chunk list (without the zero-weight baseline).
fn dantzig_bound_sorted(instance: &Instance, chunks: &[Chunk]) -> Profit {
    let capacity = instance.capacity as i128;
    let mut weight: i128 = 0;
    let mut profit: Profit = 0.0;
    for chunk in chunks {
        let chunk_weight = chunk.weight as i128;
        if weight + chunk_weight > capacity {
            // Fractional relaxation of the break chunk.
            let remaining = (capacity - weight) as Profit;
            return profit + remaining * chunk.profit / chunk.weight as Profit;
        }
        weight += chunk_weight;
        profit += chunk.profit;
    }
    profit
}

/// Profit of the zero-weight items with positive profit (their copies are
/// always selected: they consume no capacity).
fn zero_weight_profit(instance: &Instance) -> Profit {
    let mut profit = 0.0;
    for item in &instance.items {
        if item.weight == 0 && item.profit > 0.0 {
            profit += item.copies as Profit * item.profit;
        }
    }
    profit
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Greedy //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Greedy solution, port of `knapsacksolver::greedy`
/// (`src/algorithms/greedy.cpp`) adapted to the bounded chunk instance.
///
/// The algorithm is the upstream one, applied to the geometric decomposition
/// of the bounded item types:
///
/// 1. sort the chunks by decreasing efficiency and take the `FullSort` break
///    solution (the longest prefix of chunks fitting in the capacity);
/// 2. forward candidate: break solution plus the highest-profit remaining
///    chunk that still fits;
/// 3. backward candidate: break solution plus the break chunk minus a chunk
///    whose removal makes it feasible (upstream compares profits the same
///    way);
/// 4. return the best of the candidates.
///
/// Zero-weight positive-profit copies are added to the returned solution
/// (they are always part of an optimal solution). The returned solution is
/// feasible and `optimal` is set when the break solution already contains
/// every representable chunk (all useful copies fit), in which case the greedy
/// solution is the optimum.
pub fn greedy(instance: &Instance) -> Result<Solution, String> {
    validate(instance)?;

    let capacity = instance.capacity as i128;
    let mut copies = zero_weight_copies(instance);
    let mut chunks = useful_chunks(instance);
    sort_chunks_by_efficiency(&mut chunks);

    // FullSort break solution: prefix of chunks that fits.
    let mut prefix_weight: i128 = 0;
    let mut prefix_profit: Profit = 0.0;
    let mut break_index = chunks.len();
    for (index, chunk) in chunks.iter().enumerate() {
        if prefix_weight + chunk.weight as i128 > capacity {
            break_index = index;
            break;
        }
        prefix_weight += chunk.weight as i128;
        prefix_profit += chunk.profit;
    }
    let all_chunks_fit = break_index == chunks.len();

    // Candidate 0: break solution.
    let mut best_indices: Vec<usize> = (0..break_index).collect();
    let mut best_profit = prefix_profit;

    if !all_chunks_fit {
        // Candidate 1: break solution + best forward chunk.
        let mut best_forward: Option<usize> = None;
        for index in break_index..chunks.len() {
            let chunk = &chunks[index];
            if prefix_weight + chunk.weight as i128 <= capacity {
                match best_forward {
                    None => best_forward = Some(index),
                    Some(forward) if chunk.profit > chunks[forward].profit => {
                        best_forward = Some(index)
                    }
                    _ => {}
                }
            }
        }
        if let Some(forward) = best_forward {
            let mut indices = best_indices.clone();
            indices.push(forward);
            let profit = prefix_profit + chunks[forward].profit;
            if profit > best_profit {
                best_profit = profit;
                best_indices = indices;
            }
        }

        // Candidate 2: backward solution (break solution + break chunk) minus
        // its lowest-profit chunk whose removal makes it feasible.
        let break_chunk = chunks[break_index];
        let backward_weight = prefix_weight + break_chunk.weight as i128;
        let mut best_removal: Option<usize> = None;
        for index in 0..=break_index {
            let chunk = &chunks[index];
            if backward_weight - chunk.weight as i128 <= capacity {
                match best_removal {
                    None => best_removal = Some(index),
                    Some(removal) if chunk.profit < chunks[removal].profit => {
                        best_removal = Some(index)
                    }
                    _ => {}
                }
            }
        }
        if let Some(removal) = best_removal {
            let indices: Vec<usize> = (0..=break_index)
                .filter(|&index| index != removal)
                .collect();
            let profit = prefix_profit + break_chunk.profit - chunks[removal].profit;
            if profit > best_profit {
                best_indices = indices;
            }
        }
    }

    for &index in &best_indices {
        copies[chunks[index].item_id as usize] += chunks[index].copies;
    }
    let mut solution = solution_from_copies(instance, copies);
    solution.optimal = all_chunks_fit;
    solution.bound = if all_chunks_fit {
        solution.profit
    } else {
        zero_weight_profit(instance) + dantzig_bound_sorted(instance, &chunks)
    };
    if solution.bound < solution.profit {
        solution.bound = solution.profit;
    }
    Ok(solution)
}

////////////////////////////////////////////////////////////////////////////////
////////////////////// Exact dynamic programming ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Value array of the bounded knapsack DP over `item_ids`.
///
/// `values[w]` is the maximum profit of a selection of the given items whose
/// total weight is **at most** `w`. The transition for one item type is
/// evaluated in `O(capacity)` with a monotone deque per residue class modulo
/// the item weight; every value is finite (`0.0` for the empty selection).
fn dp_values(
    instance: &Instance,
    item_ids: &[usize],
    capacity: usize,
    deadline: &Deadline,
) -> Result<Vec<Profit>, DpError> {
    let mut values = vec![0.0 as Profit; capacity + 1];
    let mut next = vec![0.0 as Profit; capacity + 1];
    for &item_id in item_ids {
        if deadline.expired() {
            return Err(DpError::TimeLimit);
        }
        let item = &instance.items[item_id];
        let weight = item.weight as u128;
        if item.profit <= 0.0 || item.copies <= 0 || weight == 0 || weight > capacity as u128 {
            // The item cannot change the values (never selected in the DP).
            continue;
        }
        let weight = weight as usize;
        let copies = (item.copies as u128).min((capacity / weight) as u128) as usize;
        let profit = item.profit;
        let mut deque: VecDeque<(usize, Profit)> = VecDeque::with_capacity(capacity / weight + 2);
        for residue in 0..weight {
            deque.clear();
            let mut position = residue;
            let mut step = 0usize;
            while position <= capacity {
                // Candidate value if this item contributes `k * profit`.
                let candidate = values[position] - step as Profit * profit;
                while let Some(&(_, back_value)) = deque.back() {
                    if back_value <= candidate {
                        deque.pop_back();
                    } else {
                        break;
                    }
                }
                deque.push_back((step, candidate));
                // Drop candidates using more than `copies` copies.
                while let Some(&(front_step, _)) = deque.front() {
                    if step - front_step > copies {
                        deque.pop_front();
                    } else {
                        break;
                    }
                }
                let (_, best) = *deque.front().expect("the deque is never empty");
                next[position] = best + step as Profit * profit;
                position += weight;
                step += 1;
            }
        }
        std::mem::swap(&mut values, &mut next);
    }
    Ok(values)
}

/// Reconstruct one optimal selection of `item_ids` for `capacity`.
///
/// Hirschberg-style divide and conquer: split the items in two halves,
/// compute both DP value arrays, pick the capacity split maximizing the sum of
/// both halves, and recurse. Every feasible selection can be split that way,
/// and both DP arrays are "weight at most" values, so the split is exact.
fn reconstruct(
    instance: &Instance,
    item_ids: &[usize],
    capacity: usize,
    copies: &mut [i64],
    deadline: &Deadline,
) -> Result<(), DpError> {
    if item_ids.is_empty() || capacity == 0 {
        return Ok(());
    }
    if item_ids.len() == 1 {
        let item = &instance.items[item_ids[0]];
        let max_by_capacity = (capacity / item.weight as usize) as i128;
        let selected = max_by_capacity.min(item.copies as i128);
        copies[item_ids[0]] = selected as i64;
        return Ok(());
    }

    let middle = item_ids.len() / 2;
    let left = dp_values(instance, &item_ids[..middle], capacity, deadline)?;
    let right = dp_values(instance, &item_ids[middle..], capacity, deadline)?;
    let mut best_weight = 0usize;
    let mut best_value = Profit::NEG_INFINITY;
    for weight in 0..=capacity {
        let value = left[weight] + right[capacity - weight];
        if value > best_value {
            best_value = value;
            best_weight = weight;
        }
    }
    reconstruct(instance, &item_ids[..middle], best_weight, copies, deadline)?;
    reconstruct(
        instance,
        &item_ids[middle..],
        capacity - best_weight,
        copies,
        deadline,
    )?;
    Ok(())
}

/// Copies of the zero-weight items with positive profit (all of them).
fn zero_weight_copies(instance: &Instance) -> Vec<i64> {
    let mut copies = vec![0; instance.items.len()];
    for (item_id, item) in instance.items.iter().enumerate() {
        if item.weight == 0 && item.profit > 0.0 {
            copies[item_id] = item.copies;
        }
    }
    copies
}

/// Total profit of a selection, accumulated in item order.
fn copies_profit(instance: &Instance, copies: &[i64]) -> Profit {
    let mut profit = 0.0;
    for (item, &item_copies) in instance.items.iter().zip(copies.iter()) {
        profit += item_copies as Profit * item.profit;
    }
    profit
}

/// Total weight of a selection.
fn copies_weight(instance: &Instance, copies: &[i64]) -> Weight {
    let mut weight: i128 = 0;
    for (item, &item_copies) in instance.items.iter().zip(copies.iter()) {
        weight += item_copies as i128 * item.weight as i128;
    }
    weight.clamp(i64::MIN as i128, i64::MAX as i128) as Weight
}

/// Build a [`Solution`] from a number of copies per item type.
fn solution_from_copies(instance: &Instance, copies: Vec<i64>) -> Solution {
    let profit = copies_profit(instance, &copies);
    let weight = copies_weight(instance, &copies);
    Solution {
        profit,
        weight,
        copies,
        optimal: false,
        bound: Profit::INFINITY,
    }
}

/// Solve a bounded 1D knapsack instance exactly.
///
/// Returns an optimal selection: `solution.optimal` is `true`,
/// `solution.bound == solution.profit`, and `solution.copies[item_id]` is the
/// number of selected copies of item type `item_id` (`0 <= copies <=
/// instance.items[item_id].copies`).
///
/// The algorithm is the pseudo-polynomial bounded knapsack DP described in the
/// module documentation: `O(number_of_items * capacity)` time and
/// `O(capacity)` memory. Capacities whose value arrays would exceed
/// [`MAX_DP_MEMORY_BYTES`] are rejected with an `Err`.
///
/// `time_limit` is in seconds. It is checked between DP items; when it
/// expires, the exact DP is abandoned and the greedy incumbent is returned
/// with `optimal = false` and a valid Dantzig upper bound in `bound` (as
/// upstream does when its timer expires). `time_limit <= 0` or a non-finite
/// value means "no time limit".
///
/// # Errors
///
/// Returns `Err` if the instance is invalid (negative capacity/weight/copies,
/// non-finite profit) or if the capacity is too large for the exact DP memory
/// budget.
pub fn solve(instance: &Instance, time_limit: f64) -> Result<Solution, String> {
    validate(instance)?;
    let deadline = Deadline::new(time_limit);

    // Zero-weight positive-profit copies are free profit.
    let mut copies = zero_weight_copies(instance);

    // Item types that can improve the objective and take capacity.
    let active_item_ids: Vec<usize> = instance
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.weight > 0 && item.profit > 0.0 && item.copies > 0)
        .map(|(item_id, _)| item_id)
        .collect();

    // Trivial case: all the useful copies fit at once. Keep the effective
    // number of copies per item (more copies would exceed the capacity even
    // alone), which is the optimum.
    let capacity = instance.capacity as i128;
    let mut total_effective_weight: i128 = 0;
    let mut effective_copies: Vec<(usize, i64)> = Vec::with_capacity(active_item_ids.len());
    for &item_id in &active_item_ids {
        let item = &instance.items[item_id];
        let max_by_capacity = instance.capacity / item.weight;
        let effective = item.copies.min(max_by_capacity);
        effective_copies.push((item_id, effective));
        total_effective_weight += effective as i128 * item.weight as i128;
    }
    if total_effective_weight <= capacity {
        for (item_id, effective) in effective_copies {
            copies[item_id] = effective;
        }
        let mut solution = solution_from_copies(instance, copies);
        solution.optimal = true;
        solution.bound = solution.profit;
        return Ok(solution);
    }

    // Memory guard: two f64 arrays of capacity + 1 elements.
    if instance.capacity as u128 > usize::MAX as u128 {
        return Err(format!(
            "capacity {} does not fit in usize",
            instance.capacity
        ));
    }
    let capacity_usize = instance.capacity as usize;
    let memory_bytes = (capacity_usize as u128 + 1) * 2 * std::mem::size_of::<Profit>() as u128;
    if memory_bytes > MAX_DP_MEMORY_BYTES {
        return Err(format!(
            "capacity {} needs {} bytes for the exact DP, more than the {} bytes budget",
            instance.capacity, memory_bytes, MAX_DP_MEMORY_BYTES
        ));
    }

    match reconstruct(
        instance,
        &active_item_ids,
        capacity_usize,
        &mut copies,
        &deadline,
    ) {
        Ok(()) => {
            let mut solution = solution_from_copies(instance, copies);
            solution.optimal = true;
            solution.bound = solution.profit;
            Ok(solution)
        }
        Err(DpError::TimeLimit) => {
            // Upstream semantics for an interrupted run: feasible incumbent +
            // valid bound, but not proven optimal.
            let mut solution = greedy(instance)?;
            solution.optimal = false;
            if solution.bound < solution.profit {
                solution.bound = solution.profit;
            }
            Ok(solution)
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////// Dynamic programming - primal-dual ////////////////////////
////////////////////////////////////////////////////////////////////////////////
//
// Faithful port of `knapsacksolver::dynamic_programming_primal_dual`
// (`/tmp/knapsacksolver` @ af3ed689), including:
//
// * `PartialSort` (`src/sort.cpp`, `include/knapsacksolver/sort.hpp`): partial
//   quicksort by efficiency, break solution, mandatory items, lazy left/right
//   interval sorting, `bound_item_left`/`bound_item_right`,
//   `move_item_to_core` and `check`;
// * `upper_bound` / `upper_bound_reverse` / `upper_bound_dantzig` (already
//   ported above, reused here with the 0-1 chunk instance);
// * `greedy` (`src/algorithms/greedy.cpp`), used to seed the incumbent;
// * the Pareto-frontier state list grown from the break solution
//   (`add_item` / `remove_item` / `find_state`), the Dantzig-bound pruning,
//   the `pairing` strategy and `maximum_number_of_states` stop;
// * the recursive completion on the reduced sub-instance built from the best
//   state's partial solution;
// * `optimizationtools::PartialSetFactory` for the partial solutions stored in
//   the states (up to `partial_solution_size` tracked items).
//
// The upstream algorithm solves a 0-1 instance. The public
// [`solve_primal_dual`] builds the 0-1 chunk instance of the bounded item
// types with [`decompose_copies`] (positive profit, positive weight, chunk
// weight <= capacity, as PackingSolver does), solves it with this port and
// maps the selected chunks back to copies. Items with `profit <= 0` are never
// selected (and are skipped), zero-weight positive-profit items are added as a
// constant baseline.
//
// Faithfulness notes:
// * profits are `f64` here while upstream uses `int64_t` after PackingSolver's
//   scaling step; all comparisons/bounds are the real-valued counterparts of
//   the upstream integer formulas;
// * efficiency comparisons use `f64` ratios + `total_cmp` instead of the
//   integer cross-multiplication (keeps a valid total order);
// * the upstream `Timer` checks are replaced by [`Deadline`]; `greedy` and the
//   Dantzig bound are fast enough to be run without time checks, as upstream
//   does at those sizes;
// * upstream's `-1` sentinels for `upper_bound_reverse` are reproduced with
//   `-1.0` (profits are strictly positive in the 0-1 sub-instance).

/// Parameters of the primal-dual dynamic programming.
///
/// Port of `knapsacksolver::DynamicProgrammingPrimalDualParameters`.
#[derive(Clone, Debug)]
pub struct PrimalDualParameters {
    /// Enable the `pairing` strategy (upstream default `false`;
    /// PackingSolver passes `true` when calling the algorithm).
    pub pairing: bool,
    /// Number of items whose membership is stored in each state
    /// (upstream `partial_solution_size`, default `64`).
    pub partial_solution_size: i64,
    /// Stop when the number of states exceeds this bound; `-1` disables it
    /// (upstream `maximum_number_of_states`).
    pub maximum_number_of_states: i64,
    /// Time limit in seconds (`<= 0` or non-finite means "no limit").
    pub time_limit: f64,
}

impl Default for PrimalDualParameters {
    fn default() -> Self {
        PrimalDualParameters {
            pairing: false,
            partial_solution_size: 64,
            maximum_number_of_states: -1,
            time_limit: f64::INFINITY,
        }
    }
}

/// 0-1 knapsack instance of the chunk decomposition.
///
/// Mirrors `knapsacksolver::Instance` (all items are 0-1: `copies` is ignored).
#[derive(Clone, Debug, Default)]
struct PdInstance {
    capacity: Weight,
    items: Vec<Item>,
}

impl PdInstance {
    fn number_of_items(&self) -> i64 {
        self.items.len() as i64
    }

    fn item(&self, item_id: i64) -> &Item {
        &self.items[item_id as usize]
    }

    fn total_item_weight(&self) -> Weight {
        let mut total: i128 = 0;
        for item in &self.items {
            total += item.weight as i128;
        }
        total.min(i64::MAX as i128) as Weight
    }

    fn total_item_profit(&self) -> Profit {
        let mut total = 0.0;
        for item in &self.items {
            total += item.profit;
        }
        total
    }
}

/// 0-1 solution over a [`PdInstance`], port of `knapsacksolver::Solution`.
#[derive(Clone, Debug)]
struct PdSolution {
    contains: Vec<bool>,
    weight: Weight,
    profit: Profit,
}

impl PdSolution {
    fn new(instance: &PdInstance) -> Self {
        PdSolution {
            contains: vec![false; instance.items.len()],
            weight: 0,
            profit: 0.0,
        }
    }

    fn contains(&self, item_id: i64) -> bool {
        self.contains[item_id as usize]
    }

    fn add(&mut self, item_id: i64, instance: &PdInstance) {
        debug_assert!(
            !self.contains(item_id),
            "the same 0-1 item is added twice to a solution"
        );
        self.contains[item_id as usize] = true;
        self.weight += instance.item(item_id).weight;
        self.profit += instance.item(item_id).profit;
    }

    fn remove(&mut self, item_id: i64, instance: &PdInstance) {
        debug_assert!(self.contains(item_id));
        self.contains[item_id as usize] = false;
        self.weight -= instance.item(item_id).weight;
        self.profit -= instance.item(item_id).profit;
    }

    fn fill(&mut self, instance: &PdInstance) {
        for item_id in 0..instance.number_of_items() {
            self.add(item_id, instance);
        }
    }

    fn feasible(&self, instance: &PdInstance) -> bool {
        self.weight <= instance.capacity
    }
}

/// Upper bound of upstream `upper_bound` for the 0-1 sub-instance.
fn pd_upper_bound(
    instance: &PdInstance,
    current_profit: Profit,
    current_weight: Weight,
    item_id: i64,
) -> Profit {
    if item_id == -1 {
        return current_profit;
    }
    let item = instance.item(item_id);
    current_profit
        + (instance.capacity - current_weight) as Profit * item.profit / item.weight as Profit
}

/// Upper bound of upstream `upper_bound_reverse` for the 0-1 sub-instance.
fn pd_upper_bound_reverse(
    instance: &PdInstance,
    current_profit: Profit,
    current_weight: Weight,
    item_id: i64,
) -> Profit {
    if item_id == -1 {
        // Upstream sentinel: profits are strictly positive.
        return -1.0;
    }
    let item = instance.item(item_id);
    current_profit
        + (instance.capacity - current_weight) as Profit * item.profit / item.weight as Profit
}

/// `optimizationtools::PartialSetFactory`.
///
/// Stores which items are tracked by the partial sets, with at most 64
/// tracked items (upstream `min(64, partial_solution_size)`).
#[derive(Clone, Debug)]
struct PartialSetFactory {
    positions: Vec<i64>,
    size: usize,
    current_position: usize,
}

impl PartialSetFactory {
    fn new(number_of_elements: i64, size: i64) -> Self {
        let size = size.clamp(0, 64) as usize;
        PartialSetFactory {
            positions: vec![-1; number_of_elements.max(0) as usize],
            size,
            current_position: 0,
        }
    }

    fn add_element_to_factory(&mut self, index: i64) {
        if self.current_position >= self.size {
            return;
        }
        self.positions[index as usize] = self.current_position as i64;
        self.current_position += 1;
    }

    fn is_tracked(&self, index: i64) -> bool {
        self.positions[index as usize] != -1
    }

    fn contains(&self, partial_set: u64, index: i64) -> bool {
        let position = self.positions[index as usize];
        if position == -1 {
            return false;
        }
        (partial_set >> position) & 1 == 1
    }

    fn add(&self, partial_set: u64, index: i64) -> u64 {
        let position = self.positions[index as usize];
        if position == -1 {
            partial_set
        } else {
            partial_set | (1u64 << position)
        }
    }

    fn remove(&self, partial_set: u64, index: i64) -> u64 {
        let position = self.positions[index as usize];
        if position == -1 {
            partial_set
        } else {
            partial_set & !(1u64 << position)
        }
    }
}

/// State of the primal-dual frontier, port of
/// `DynamicProgrammingPrimalDualState`.
#[derive(Clone, Copy, Debug, Default)]
struct PdState {
    weight: Weight,
    profit: Profit,
    partial_solution: u64,
}

/// Interval of the partial sort, port of `PartialSort::Interval`.
#[derive(Clone, Copy, Debug)]
struct Interval {
    first: i64,
    last: i64,
}

/// Partial sort, port of `knapsacksolver::PartialSort` (`src/sort.cpp`).
#[derive(Clone, Debug)]
struct PartialSort {
    sorted_items: Vec<i64>,
    break_solution: PdSolution,
    mandatory_items: PdSolution,
    break_item_id: i64,
    break_item_pos: i64,
    first_sorted_item_pos: i64,
    last_sorted_item_pos: i64,
    initial_core_first_item_pos: i64,
    initial_core_last_item_pos: i64,
    intervals_left: Vec<Interval>,
    intervals_right: Vec<Interval>,
}

impl PartialSort {
    fn new(instance: &PdInstance) -> Result<Self, String> {
        if instance.total_item_weight() <= instance.capacity {
            return Err(
                "PartialSort requires a total item weight greater than the capacity".to_string(),
            );
        }
        let number_of_items = instance.number_of_items();
        let mut partial_sort = PartialSort {
            sorted_items: (0..number_of_items).collect(),
            break_solution: PdSolution::new(instance),
            mandatory_items: PdSolution::new(instance),
            break_item_id: -1,
            break_item_pos: -1,
            first_sorted_item_pos: -1,
            last_sorted_item_pos: -1,
            initial_core_first_item_pos: -1,
            initial_core_last_item_pos: -1,
            intervals_left: Vec::new(),
            intervals_right: Vec::new(),
        };

        // Quick sort like algorithm.
        let mut first = 0;
        let mut last = number_of_items - 1;
        let mut capacity_cur = instance.capacity;
        while first < last {
            let (fl_first, fl_second) = partial_sort.partition(instance, first, last);
            let mut weight: i128 = 0;
            for item_pos in first..fl_first {
                weight += instance
                    .item(partial_sort.sorted_items[item_pos as usize])
                    .weight as i128;
            }
            if weight > capacity_cur as i128 {
                if fl_second < last {
                    partial_sort.intervals_right.push(Interval {
                        first: fl_second + 1,
                        last,
                    });
                }
                partial_sort.intervals_right.push(Interval {
                    first: fl_first,
                    last: fl_second,
                });
                last = fl_first - 1;
                continue;
            }

            for item_pos in fl_first..=fl_second {
                weight += instance
                    .item(partial_sort.sorted_items[item_pos as usize])
                    .weight as i128;
            }
            if weight > capacity_cur as i128 {
                break;
            } else {
                capacity_cur -= weight as Weight;
                if first < fl_first {
                    partial_sort.intervals_left.push(Interval {
                        first,
                        last: fl_first - 1,
                    });
                }
                partial_sort.intervals_left.push(Interval {
                    first: fl_first,
                    last: fl_second,
                });
                first = fl_second + 1;
            }
        }

        // Compute break item.
        partial_sort.compute_break_solution(instance);
        if first < partial_sort.break_item_pos {
            partial_sort.intervals_left.push(Interval {
                first,
                last: partial_sort.break_item_pos - 1,
            });
        }
        if last > partial_sort.break_item_pos {
            partial_sort.intervals_right.push(Interval {
                first: partial_sort.break_item_pos + 1,
                last,
            });
        }
        partial_sort.first_sorted_item_pos = partial_sort.break_item_pos;
        partial_sort.last_sorted_item_pos = partial_sort.break_item_pos;
        partial_sort.initial_core_first_item_pos = partial_sort.break_item_pos;
        partial_sort.initial_core_last_item_pos = partial_sort.break_item_pos;

        if !partial_sort.check(instance) {
            return Err("PartialSort consistency check failed".to_string());
        }
        Ok(partial_sort)
    }

    fn item_id(&self, item_pos: i64) -> i64 {
        self.sorted_items[item_pos as usize]
    }

    fn break_solution(&self) -> &PdSolution {
        &self.break_solution
    }

    fn mandatory_items(&self) -> &PdSolution {
        &self.mandatory_items
    }

    fn first_reduced_item_pos(&self) -> i64 {
        match self.intervals_left.last() {
            Some(interval) => interval.last + 1,
            None => 0,
        }
    }

    fn last_reduced_item_pos(&self) -> i64 {
        match self.intervals_right.last() {
            Some(interval) => interval.first - 1,
            None => self.sorted_items.len() as i64 - 1,
        }
    }

    fn is_intervals_left_empty(&self) -> bool {
        self.intervals_left.is_empty()
    }

    fn is_intervals_right_empty(&self) -> bool {
        self.intervals_right.is_empty()
    }

    /// Port of `PartialSort::compute_break_solution`.
    fn compute_break_solution(&mut self, instance: &PdInstance) {
        for item_pos in 0..instance.number_of_items() {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            if self.break_solution.weight + item.weight > instance.capacity {
                self.break_item_pos = item_pos;
                self.break_item_id = item_id;
                break;
            }
            self.break_solution.add(item_id, instance);
        }
    }

    /// Port of `PartialSort::partition`.
    fn partition(&mut self, instance: &PdInstance, first: i64, last: i64) -> (i64, i64) {
        // Select pivot.
        let pivot_item_pos = first + 1 + (last - first) / 2;
        let pivot_item_id = self.sorted_items[pivot_item_pos as usize];
        let pivot_item = *instance.item(pivot_item_id);

        // Partition.
        self.sorted_items
            .swap(pivot_item_pos as usize, last as usize);
        let mut first = first;
        let mut last = last;
        let mut item_pos = first;
        while item_pos <= last {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            let left = item.profit * pivot_item.weight as Profit;
            let right = pivot_item.profit * item.weight as Profit;
            if left > right {
                self.sorted_items.swap(item_pos as usize, first as usize);
                first += 1;
                item_pos += 1;
            } else if left < right {
                self.sorted_items.swap(item_pos as usize, last as usize);
                last -= 1;
            } else {
                item_pos += 1;
            }
        }
        (first, last)
    }

    /// Sort a slice of item identifiers by decreasing efficiency.
    fn sort_items_by_efficiency(&mut self, instance: &PdInstance, first: usize, last: usize) {
        self.sorted_items[first..last].sort_by(|&item_id_1, &item_id_2| {
            let efficiency_1 = instance.item(item_id_1).efficiency();
            let efficiency_2 = instance.item(item_id_2).efficiency();
            efficiency_2.total_cmp(&efficiency_1)
        });
    }

    /// Port of `PartialSort::sort_next_left_interval`.
    fn sort_next_left_interval(&mut self, instance: &PdInstance, lower_bound: Profit) {
        let interval = self
            .intervals_left
            .pop()
            .expect("intervals_left is not empty");
        let mut k = self.first_sorted_item_pos;
        let mut item_pos = interval.last;
        while item_pos >= interval.first {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            let profit = self.break_solution.profit - item.profit;
            let weight = self.break_solution.weight - item.weight;
            let upper_bound_curr = pd_upper_bound(instance, profit, weight, self.break_item_id);
            if upper_bound_curr > lower_bound {
                k -= 1;
                self.sorted_items.swap(k as usize, item_pos as usize);
            } else {
                self.mandatory_items.add(item_id, instance);
            }
            item_pos -= 1;
        }
        self.sort_items_by_efficiency(instance, k as usize, self.first_sorted_item_pos as usize);
        self.first_sorted_item_pos = k;
    }

    /// Port of `PartialSort::sort_next_right_interval`.
    fn sort_next_right_interval(&mut self, instance: &PdInstance, lower_bound: Profit) {
        let interval = self
            .intervals_right
            .pop()
            .expect("intervals_right is not empty");
        let mut k = self.last_sorted_item_pos;
        let break_item = *instance.item(self.break_item_id);
        let mut item_pos = interval.first;
        while item_pos <= interval.last {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            let profit = self.break_solution.profit + break_item.profit + item.profit;
            let weight = self.break_solution.weight + break_item.weight + item.weight;
            let upper_bound_curr =
                pd_upper_bound_reverse(instance, profit, weight, self.break_item_id);
            if upper_bound_curr > lower_bound {
                k += 1;
                self.sorted_items.swap(k as usize, item_pos as usize);
            }
            item_pos += 1;
        }
        self.sort_items_by_efficiency(
            instance,
            self.last_sorted_item_pos as usize + 1,
            k as usize + 1,
        );
        self.last_sorted_item_pos = k;
    }

    /// Port of `PartialSort::bound_item_left`.
    fn bound_item_left(
        &mut self,
        instance: &PdInstance,
        item_pos: i64,
        lower_bound: Profit,
    ) -> i64 {
        while item_pos < self.first_sorted_item_pos && !self.intervals_left.is_empty() {
            self.sort_next_left_interval(instance, lower_bound);
        }
        if item_pos < self.first_sorted_item_pos {
            -1
        } else if item_pos >= self.initial_core_first_item_pos {
            self.break_item_id
        } else {
            self.item_id(item_pos)
        }
    }

    /// Port of `PartialSort::bound_item_right`.
    fn bound_item_right(
        &mut self,
        instance: &PdInstance,
        item_pos: i64,
        lower_bound: Profit,
    ) -> i64 {
        while item_pos > self.last_sorted_item_pos && !self.intervals_right.is_empty() {
            self.sort_next_right_interval(instance, lower_bound);
        }
        if item_pos > self.last_sorted_item_pos {
            -1
        } else if item_pos <= self.initial_core_last_item_pos {
            self.break_item_id
        } else {
            self.item_id(item_pos)
        }
    }

    /// Port of `PartialSort::move_item_to_core`.
    fn move_item_to_core(&mut self, instance: &PdInstance, mut item_pos: i64, new_item_pos: i64) {
        if item_pos < self.break_item_pos && new_item_pos >= self.break_item_pos {
            panic!("invalid move_item_to_core left");
        }
        if item_pos > self.break_item_pos && new_item_pos <= self.break_item_pos {
            panic!("invalid move_item_to_core right");
        }
        if new_item_pos < self.first_sorted_item_pos {
            panic!("new_item_pos < first_sorted_item_pos");
        }
        if new_item_pos > self.last_sorted_item_pos {
            panic!("new_item_pos > last_sorted_item_pos");
        }
        let item_id = self.sorted_items[item_pos as usize];

        if item_pos < self.break_item_pos {
            if item_pos < self.first_reduced_item_pos() {
                let mut interval_index = 0;
                while interval_index < self.intervals_left.len() {
                    if self.intervals_left[interval_index].last < item_pos {
                        interval_index += 1;
                        continue;
                    }
                    let interval_last = self.intervals_left[interval_index].last;
                    self.sorted_items[item_pos as usize] =
                        self.sorted_items[interval_last as usize];
                    item_pos = interval_last;
                    self.intervals_left[interval_index].last -= 1;
                    if interval_index + 1 < self.intervals_left.len() {
                        self.intervals_left[interval_index + 1].first -= 1;
                    }
                    if self.intervals_left[interval_index].first
                        > self.intervals_left[interval_index].last
                    {
                        self.intervals_left.remove(interval_index);
                    } else {
                        interval_index += 1;
                    }
                }
                self.first_sorted_item_pos -= 1;
            }

            if item_pos < self.first_sorted_item_pos {
                self.sorted_items[item_pos as usize] =
                    self.sorted_items[self.first_sorted_item_pos as usize];
                item_pos = self.first_sorted_item_pos;
            }

            while item_pos != new_item_pos {
                self.sorted_items[item_pos as usize] = self.sorted_items[item_pos as usize + 1];
                item_pos += 1;
            }

            self.sorted_items[new_item_pos as usize] = item_id;
            self.initial_core_first_item_pos -= 1;
        } else {
            if item_pos > self.last_reduced_item_pos() {
                let mut interval_index = 0;
                while interval_index < self.intervals_right.len() {
                    if self.intervals_right[interval_index].first > item_pos {
                        interval_index += 1;
                        continue;
                    }
                    let interval_first = self.intervals_right[interval_index].first;
                    self.sorted_items[item_pos as usize] =
                        self.sorted_items[interval_first as usize];
                    item_pos = interval_first;
                    self.intervals_right[interval_index].first += 1;
                    if interval_index + 1 < self.intervals_right.len() {
                        self.intervals_right[interval_index + 1].last += 1;
                    }
                    if self.intervals_right[interval_index].first
                        > self.intervals_right[interval_index].last
                    {
                        self.intervals_right.remove(interval_index);
                    } else {
                        interval_index += 1;
                    }
                }
                self.last_sorted_item_pos += 1;
            }

            if item_pos > self.last_sorted_item_pos {
                self.sorted_items[item_pos as usize] =
                    self.sorted_items[self.last_sorted_item_pos as usize];
                item_pos = self.last_sorted_item_pos;
            }

            while item_pos != new_item_pos {
                self.sorted_items[item_pos as usize] = self.sorted_items[item_pos as usize - 1];
                item_pos -= 1;
            }

            self.sorted_items[new_item_pos as usize] = item_id;
            self.initial_core_last_item_pos += 1;
        }
        let _ = instance;
    }

    /// Port of `PartialSort::check`.
    fn check(&self, instance: &PdInstance) -> bool {
        if self.break_item_id < 0 {
            return false;
        }
        if self.break_item_id >= instance.number_of_items() {
            return false;
        }
        if self.break_solution.weight > instance.capacity {
            return false;
        }
        let break_item = *instance.item(self.break_item_id);
        if self.break_solution.weight + break_item.weight <= instance.capacity {
            return false;
        }
        for item_pos in 0..self.break_item_pos {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            if item.profit * (break_item.weight as Profit)
                < break_item.profit * (item.weight as Profit)
            {
                return false;
            }
        }
        for item_pos in self.break_item_pos + 1..instance.number_of_items() {
            let item_id = self.sorted_items[item_pos as usize];
            let item = *instance.item(item_id);
            if item.profit * (break_item.weight as Profit)
                > break_item.profit * (item.weight as Profit)
            {
                return false;
            }
        }

        if !self.intervals_left.is_empty() {
            if self.intervals_left.last().unwrap().last > self.first_sorted_item_pos - 1 {
                return false;
            }
            for index in 0..self.intervals_left.len().saturating_sub(1) {
                if self.intervals_left[index].last != self.intervals_left[index + 1].first - 1 {
                    return false;
                }
            }
            let mut emin_prev = f64::INFINITY;
            for interval in &self.intervals_left {
                if interval.first > interval.last {
                    return false;
                }
                let mut emax = 0.0f64;
                let mut emin = f64::INFINITY;
                for item_pos in interval.first..=interval.last {
                    let item_id = self.sorted_items[item_pos as usize];
                    let item = *instance.item(item_id);
                    let efficiency = item.efficiency();
                    if emax < efficiency {
                        emax = efficiency;
                    }
                    if emin > efficiency {
                        emin = efficiency;
                    }
                }
                if emax > emin_prev {
                    return false;
                }
                emin_prev = emin;
            }
        }

        if !self.intervals_right.is_empty() {
            if self.intervals_right.last().unwrap().first < self.last_sorted_item_pos + 1 {
                return false;
            }
            for index in 1..self.intervals_right.len() {
                if self.intervals_right[index].last != self.intervals_right[index - 1].first - 1 {
                    return false;
                }
            }
            let mut emax_prev = 0.0f64;
            for interval in &self.intervals_right {
                if interval.first > interval.last {
                    return false;
                }
                let mut emax = 0.0f64;
                let mut emin = f64::INFINITY;
                for item_pos in interval.first..=interval.last {
                    let item_id = self.sorted_items[item_pos as usize];
                    let item = *instance.item(item_id);
                    let efficiency = item.efficiency();
                    if emax < efficiency {
                        emax = efficiency;
                    }
                    if emin > efficiency {
                        emin = efficiency;
                    }
                }
                if emin < emax_prev {
                    return false;
                }
                emax_prev = emax;
            }
        }
        true
    }
}

/// Output of the primal-dual algorithm, port of
/// `DynamicProgrammingPrimalDualOutput`.
struct PdOutput {
    value: Profit,
    bound: Profit,
    solution: PdSolution,
    maximum_number_of_states_reached: bool,
    number_of_recursive_calls: i64,
}

impl PdOutput {
    fn new(instance: &PdInstance) -> Self {
        PdOutput {
            value: 0.0,
            bound: instance.total_item_profit(),
            solution: PdSolution::new(instance),
            maximum_number_of_states_reached: false,
            number_of_recursive_calls: 0,
        }
    }

    /// Upstream `Output::has_solution`.
    fn has_solution(&self, instance: &PdInstance) -> bool {
        self.solution.feasible(instance) && self.solution.profit == self.value
    }

    /// Upstream `AlgorithmFormatter::update_solution`.
    fn update_solution(&mut self, instance: &PdInstance, solution: &PdSolution) {
        if self.has_solution(instance) {
            if solution.feasible(instance) && solution.profit > self.value {
                self.solution = solution.clone();
                self.value = self.solution.profit;
            }
        } else if solution.feasible(instance) && solution.profit >= self.value {
            self.solution = solution.clone();
            self.value = self.solution.profit;
        }
    }

    /// Upstream `AlgorithmFormatter::update_value`.
    fn update_value(&mut self, value: Profit) {
        if value > self.value {
            self.value = value;
        }
    }

    /// Upstream `AlgorithmFormatter::update_bound`.
    fn update_bound(&mut self, bound: Profit) {
        if bound < self.bound {
            self.bound = bound;
        }
    }
}

/// Port of `knapsacksolver::greedy` (`src/algorithms/greedy.cpp`) applied to
/// the 0-1 chunk instance, using the partial sort break solution.
fn pd_greedy(instance: &PdInstance, partial_sort: &PartialSort) -> PdSolution {
    if instance.total_item_weight() <= instance.capacity {
        let mut solution = PdSolution::new(instance);
        solution.fill(instance);
        return solution;
    }

    let mut solution_forward = partial_sort.break_solution().clone();
    let mut solution_backward = partial_sort.break_solution().clone();
    solution_backward.add(partial_sort.break_item_id, instance);

    let mut item_id_best_forward: i64 = -1;
    let mut item_id_best_backward: i64 = -1;
    for item_id in 0..instance.number_of_items() {
        let item = *instance.item(item_id);
        // Forward.
        if !solution_forward.contains(item_id)
            && solution_forward.weight + item.weight <= instance.capacity
            && (item_id_best_forward == -1
                || instance.item(item_id_best_forward).profit < item.profit)
        {
            item_id_best_forward = item_id;
        }
        // Backward.
        if solution_backward.contains(item_id)
            && solution_forward.weight - item.weight <= instance.capacity
            && (item_id_best_backward == -1
                || instance.item(item_id_best_backward).profit > item.profit)
        {
            item_id_best_backward = item_id;
        }
    }

    if item_id_best_forward != -1 {
        solution_forward.add(item_id_best_forward, instance);
    }
    let mut best = solution_forward;
    if item_id_best_backward != -1 {
        solution_backward.remove(item_id_best_backward, instance);
        if solution_backward.feasible(instance) && solution_backward.profit > best.profit {
            best = solution_backward;
        }
    }
    best
}

/// Internal data of the primal-dual dynamic programming, port of
/// `DynamicProgrammingPrimalDualInternalData`.
struct PrimalDualData<'a> {
    instance: &'a PdInstance,
    parameters: &'a PrimalDualParameters,
    deadline: &'a Deadline,
    output: PdOutput,
    partial_sort: PartialSort,
    partial_solution_factory: PartialSetFactory,
    s: i64,
    t: i64,
    remaining_weight: Weight,
    l0: Vec<PdState>,
    l: Vec<PdState>,
    best_state: PdState,
}

impl<'a> PrimalDualData<'a> {
    fn new(
        instance: &'a PdInstance,
        parameters: &'a PrimalDualParameters,
        deadline: &'a Deadline,
    ) -> Result<Self, String> {
        Ok(PrimalDualData {
            instance,
            parameters,
            deadline,
            output: PdOutput::new(instance),
            partial_sort: PartialSort::new(instance)?,
            partial_solution_factory: PartialSetFactory::new(
                instance.number_of_items(),
                parameters.partial_solution_size,
            ),
            s: -1,
            t: -1,
            remaining_weight: 0,
            l0: Vec::new(),
            l: Vec::new(),
            best_state: PdState::default(),
        })
    }

    /// Upstream `needs_to_end` lambda.
    fn needs_to_end(&mut self) -> bool {
        if self.deadline.expired() {
            return true;
        }
        if self.parameters.maximum_number_of_states >= 0
            && self.l0.len() as i64 > self.parameters.maximum_number_of_states
        {
            self.output.maximum_number_of_states_reached = true;
            return true;
        }
        false
    }

    /// Debug check of the Pareto frontier invariants.
    #[cfg(debug_assertions)]
    fn check_states(&self) {
        for window in self.l0.windows(2) {
            debug_assert!(
                window[0].weight < window[1].weight,
                "state weights must be strictly increasing"
            );
            debug_assert!(
                window[0].profit < window[1].profit,
                "state profits must be strictly increasing"
            );
        }
    }

    /// Port of `add_item`.
    fn add_item(&mut self) {
        let instance = self.instance;
        let item_id = self.partial_sort.item_id(self.t);
        let item = *instance.item(item_id);

        self.partial_solution_factory.add_element_to_factory(self.t);
        self.best_state.partial_solution = self
            .partial_solution_factory
            .remove(self.best_state.partial_solution, self.t);

        let sx = self
            .partial_sort
            .bound_item_left(instance, self.s, self.output.value);
        let tx = self
            .partial_sort
            .bound_item_right(instance, self.t + 1, self.output.value);

        let maximum_weight =
            instance.capacity + self.remaining_weight - self.partial_sort.mandatory_items().weight;

        self.l.clear();
        let number_of_states = self.l0.len();
        let mut it = 0usize;
        let mut it1 = 0usize;
        let mut upper_bound_it: Profit = 0.0;
        while it < number_of_states || it1 < number_of_states {
            let take_it1 = if it == number_of_states {
                true
            } else if it1 == number_of_states {
                false
            } else {
                self.l0[it].weight > self.l0[it1].weight + item.weight
            };
            if take_it1 {
                // Include `item` (item at position `t`).
                let weight = self.l0[it1].weight + item.weight;
                if weight > maximum_weight {
                    it1 += 1;
                    continue;
                }
                let profit = self.l0[it1].profit + item.profit;
                if !self.l.is_empty() && profit <= self.l.last().unwrap().profit {
                    it1 += 1;
                    continue;
                }
                let upper_bound_curr = if weight <= instance.capacity {
                    pd_upper_bound(instance, profit, weight, tx)
                } else {
                    pd_upper_bound_reverse(instance, profit, weight, sx)
                };
                upper_bound_it = upper_bound_it.max(upper_bound_curr);
                if upper_bound_curr <= self.output.value {
                    it1 += 1;
                    continue;
                }
                let state = PdState {
                    weight,
                    profit,
                    partial_solution: self
                        .partial_solution_factory
                        .add(self.l0[it1].partial_solution, self.t),
                };
                // Update lower bound.
                if state.weight <= instance.capacity && state.profit > self.output.value {
                    self.output.update_value(state.profit);
                    self.best_state = state;
                }
                if !self.l.is_empty() && state.weight == self.l.last().unwrap().weight {
                    *self.l.last_mut().unwrap() = state;
                } else {
                    self.l.push(state);
                }
                it1 += 1;
            } else {
                // Keep the state as it is (item at position `t` excluded).
                if self.l0[it].weight > maximum_weight {
                    it += 1;
                    continue;
                }
                if !self.l.is_empty() && self.l0[it].profit <= self.l.last().unwrap().profit {
                    it += 1;
                    continue;
                }
                let upper_bound_curr = if self.l0[it].weight <= instance.capacity {
                    pd_upper_bound(instance, self.l0[it].profit, self.l0[it].weight, tx)
                } else {
                    pd_upper_bound_reverse(instance, self.l0[it].profit, self.l0[it].weight, sx)
                };
                upper_bound_it = upper_bound_it.max(upper_bound_curr);
                if upper_bound_curr <= self.output.value {
                    it += 1;
                    continue;
                }
                let mut state = self.l0[it];
                state.partial_solution = self
                    .partial_solution_factory
                    .remove(state.partial_solution, self.t);
                if !self.l.is_empty() && state.weight == self.l.last().unwrap().weight {
                    *self.l.last_mut().unwrap() = state;
                } else {
                    self.l.push(state);
                }
                it += 1;
            }
        }

        upper_bound_it = upper_bound_it.max(self.output.value);
        if self.output.bound > upper_bound_it {
            self.output.update_bound(upper_bound_it);
        }
        std::mem::swap(&mut self.l0, &mut self.l);
        #[cfg(debug_assertions)]
        self.check_states();
    }

    /// Port of `remove_item`.
    fn remove_item(&mut self) {
        let instance = self.instance;
        let item_id = self.partial_sort.item_id(self.s);
        let item = *instance.item(item_id);

        self.partial_solution_factory.add_element_to_factory(self.s);
        self.best_state.partial_solution = self
            .partial_solution_factory
            .add(self.best_state.partial_solution, self.s);

        let sx = self
            .partial_sort
            .bound_item_left(instance, self.s - 1, self.output.value);
        let tx = self
            .partial_sort
            .bound_item_right(instance, self.t, self.output.value);

        self.remaining_weight -= item.weight;
        let maximum_weight =
            instance.capacity + self.remaining_weight - self.partial_sort.mandatory_items().weight;

        self.l.clear();
        let number_of_states = self.l0.len();
        let mut it = 0usize;
        let mut it1 = 0usize;
        let mut upper_bound_it: Profit = 0.0;
        while it < number_of_states || it1 < number_of_states {
            let take_it = if it1 == number_of_states {
                true
            } else if it == number_of_states {
                false
            } else {
                self.l0[it].weight <= self.l0[it1].weight - item.weight
            };
            if take_it {
                // Keep the state as it is (item at position `s` included).
                if self.l0[it].weight > maximum_weight {
                    it += 1;
                    continue;
                }
                if !self.l.is_empty() && self.l0[it].profit <= self.l.last().unwrap().profit {
                    it += 1;
                    continue;
                }
                let upper_bound_curr = if self.l0[it].weight <= instance.capacity {
                    pd_upper_bound(instance, self.l0[it].profit, self.l0[it].weight, tx)
                } else {
                    pd_upper_bound_reverse(instance, self.l0[it].profit, self.l0[it].weight, sx)
                };
                upper_bound_it = upper_bound_it.max(upper_bound_curr);
                if upper_bound_curr <= self.output.value {
                    it += 1;
                    continue;
                }
                let mut state = self.l0[it];
                state.partial_solution = self
                    .partial_solution_factory
                    .add(state.partial_solution, self.s);
                if !self.l.is_empty() && state.weight == self.l.last().unwrap().weight {
                    *self.l.last_mut().unwrap() = state;
                } else {
                    self.l.push(state);
                }
                it += 1;
            } else {
                // Exclude the item at position `s`.
                let weight = self.l0[it1].weight - item.weight;
                if weight > maximum_weight {
                    it1 += 1;
                    continue;
                }
                let profit = self.l0[it1].profit - item.profit;
                if !self.l.is_empty() && profit <= self.l.last().unwrap().profit {
                    it1 += 1;
                    continue;
                }
                let upper_bound_curr = if weight <= instance.capacity {
                    pd_upper_bound(instance, profit, weight, tx)
                } else {
                    pd_upper_bound_reverse(instance, profit, weight, sx)
                };
                upper_bound_it = upper_bound_it.max(upper_bound_curr);
                if upper_bound_curr <= self.output.value {
                    it1 += 1;
                    continue;
                }
                let state = PdState {
                    weight,
                    profit,
                    partial_solution: self
                        .partial_solution_factory
                        .remove(self.l0[it1].partial_solution, self.s),
                };
                // Update lower bound.
                if state.weight <= instance.capacity && state.profit > self.output.value {
                    if self.output.number_of_recursive_calls == 1 {
                        self.output.update_value(state.profit);
                    }
                    self.best_state = state;
                }
                if !self.l.is_empty() && state.weight == self.l.last().unwrap().weight {
                    *self.l.last_mut().unwrap() = state;
                } else {
                    self.l.push(state);
                }
                it1 += 1;
            }
        }

        upper_bound_it = upper_bound_it.max(self.output.value);
        if self.output.bound > upper_bound_it {
            self.output.update_bound(upper_bound_it);
        }
        std::mem::swap(&mut self.l0, &mut self.l);
        #[cfg(debug_assertions)]
        self.check_states();
    }

    /// Port of `dynamic_programming_primal_dual_find_state`.
    fn find_state(&mut self, right: bool) -> i64 {
        let instance = self.instance;
        let mut lb0: Profit = 0.0;
        let mut item_pos_best: i64 = -1;
        let first = if right { self.t } else { 0 };
        let last = if right {
            instance.number_of_items() - 1
        } else {
            self.s
        };
        let mut item_pos = first;
        while item_pos <= last {
            let item_id = self.partial_sort.item_id(item_pos);
            let item = *instance.item(item_id);
            if self.partial_sort.first_reduced_item_pos() <= item_pos
                && item_pos < self.partial_sort.first_sorted_item_pos
            {
                item_pos += 1;
                continue;
            }
            if self.partial_sort.last_sorted_item_pos < item_pos
                && item_pos <= self.partial_sort.last_reduced_item_pos()
            {
                item_pos += 1;
                continue;
            }
            let weight = if right {
                instance.capacity - item.weight
            } else {
                instance.capacity + item.weight
            };
            if self.l0.first().unwrap().weight > weight {
                item_pos += 1;
                continue;
            }
            let mut f = 0usize;
            let mut l = self.l0.len() - 1; // l0[l].weight > weight
            while f + 1 < l {
                let m = (f + l) / 2;
                if self.l0[m].weight >= weight {
                    l = m;
                } else {
                    f = m;
                }
            }
            if f != self.l0.len() - 1 && self.l0[f + 1].weight <= weight {
                f += 1;
            }
            let lb = if right {
                self.l0[f].profit + item.profit
            } else {
                self.l0[f].profit - item.profit
            };
            if lb0 < lb {
                item_pos_best = item_pos;
                lb0 = lb;
            }
            item_pos += 1;
        }
        item_pos_best
    }
}

/// Port of `knapsackserver::dynamic_programming_primal_dual` on the 0-1
/// chunk instance.
fn primal_dual_algorithm(
    instance: &PdInstance,
    parameters: &PrimalDualParameters,
    deadline: &Deadline,
    depth: i64,
) -> Result<PdOutput, String> {
    if depth > 64 {
        return Err("primal-dual recursion depth exceeded".to_string());
    }
    let mut output = PdOutput::new(instance);
    output.number_of_recursive_calls += 1;

    // Check trivial cases.
    if instance.total_item_weight() <= instance.capacity {
        let mut solution = PdSolution::new(instance);
        solution.fill(instance);
        output.update_solution(instance, &solution);
        output.update_bound(output.value);
        return Ok(output);
    }

    let mut data = PrimalDualData::new(instance, parameters, deadline)?;
    // Keep the output created by this call (it already counts this recursive
    // call; `remove_item` compares the counter to 1 to decide whether it may
    // update the value, as upstream does).
    data.output = output;

    // Get the greedy solution.
    let greedy_solution = pd_greedy(instance, &data.partial_sort);
    data.output.update_solution(instance, &greedy_solution);

    // Compute an initial bound.
    let dantzig = pd_upper_bound(
        instance,
        data.partial_sort.break_solution().profit,
        data.partial_sort.break_solution().weight,
        data.partial_sort.break_item_id,
    );
    data.output.update_bound(dantzig);

    // Recursion.
    let w_bar = data.partial_sort.break_solution().weight;
    let p_bar = data.partial_sort.break_solution().profit;
    data.l0 = vec![PdState {
        weight: w_bar,
        profit: p_bar,
        partial_solution: 0,
    }];
    data.s = data.partial_sort.break_item_pos - 1;
    data.t = data.partial_sort.break_item_pos;
    data.remaining_weight = w_bar;
    data.best_state = data.l0[0];
    let mut next_pairing: i64 = 10_000;
    while !data.l0.is_empty()
        && (!data.partial_sort.is_intervals_left_empty()
            || data.s >= data.partial_sort.first_sorted_item_pos
            || !data.partial_sort.is_intervals_right_empty()
            || data.t <= data.partial_sort.last_sorted_item_pos)
    {
        // Check end.
        if data.needs_to_end() {
            return Ok(data.output);
        }
        if data.output.value == data.output.bound {
            break;
        }

        if parameters.pairing && next_pairing <= data.l0.len() as i64 {
            next_pairing *= 10;

            if !data.partial_sort.is_intervals_right_empty()
                || data.t <= data.partial_sort.last_sorted_item_pos
            {
                let item_pos = data.find_state(true);
                if item_pos != -1 {
                    data.partial_sort
                        .move_item_to_core(instance, item_pos, data.t);
                    data.add_item();
                    data.t += 1;
                    if data.needs_to_end() {
                        return Ok(data.output);
                    }
                    if data.output.value == data.output.bound {
                        break;
                    }
                }
            }

            if !data.partial_sort.is_intervals_left_empty()
                || data.s >= data.partial_sort.first_sorted_item_pos
            {
                let item_pos = data.find_state(false);
                if item_pos != -1 {
                    data.partial_sort
                        .move_item_to_core(instance, item_pos, data.s);
                    data.remove_item();
                    data.s -= 1;
                    if data.needs_to_end() {
                        return Ok(data.output);
                    }
                    if data.output.value == data.output.bound {
                        break;
                    }
                }
            }
        }

        if !data.partial_sort.is_intervals_right_empty()
            || data.t <= data.partial_sort.last_sorted_item_pos
        {
            data.add_item();
            data.t += 1;
            if data.needs_to_end() {
                return Ok(data.output);
            }
            if data.output.value == data.output.bound {
                break;
            }
        }

        if !data.partial_sort.is_intervals_left_empty()
            || data.s >= data.partial_sort.first_sorted_item_pos
        {
            data.remove_item();
            data.s -= 1;
            if data.needs_to_end() {
                return Ok(data.output);
            }
            if data.output.value == data.output.bound {
                break;
            }
        }
    }

    // Update bound.
    data.output.update_bound(data.output.value);

    if data.output.solution.profit == data.output.bound {
        return Ok(data.output);
    }

    let partial_sort = &data.partial_sort;
    let mut solution = PdSolution::new(instance);
    // Add mandatory items from the partial sort.
    for item_pos in 0..partial_sort.first_sorted_item_pos {
        solution.add(partial_sort.item_id(item_pos), instance);
    }
    for item_pos in partial_sort.first_sorted_item_pos..=data.s {
        solution.add(partial_sort.item_id(item_pos), instance);
    }
    // Add items from the partial solution of the best state.
    for item_pos in partial_sort.first_sorted_item_pos..=partial_sort.last_sorted_item_pos {
        let item_id = partial_sort.item_id(item_pos);
        if data
            .partial_solution_factory
            .contains(data.best_state.partial_solution, item_pos)
        {
            solution.add(item_id, instance);
        }
    }
    if !solution.feasible(instance) {
        return Err("primal-dual: reconstructed solution is infeasible".to_string());
    }

    if solution.profit == data.output.value {
        data.output.update_solution(instance, &solution);
        return Ok(data.output);
    }

    // Build new instance.
    let sub_capacity = (data.best_state.weight - solution.weight).max(0);
    let mut sub2original: Vec<i64> = Vec::new();
    let mut sub_items: Vec<Item> = Vec::new();
    for item_pos in data.s + 1..=partial_sort.last_sorted_item_pos {
        let item_id = partial_sort.item_id(item_pos);
        let item = *instance.item(item_id);
        if data.partial_solution_factory.is_tracked(item_pos) {
            continue;
        }
        if item.weight > sub_capacity {
            continue;
        }
        sub_items.push(Item::new(item.weight, item.profit, 1));
        sub2original.push(item_id);
    }
    let sub_instance = PdInstance {
        capacity: sub_capacity,
        items: sub_items,
    };

    // Solve sub-instance.
    let sub_output = primal_dual_algorithm(&sub_instance, parameters, deadline, depth + 1)?;
    if deadline.expired() || sub_output.maximum_number_of_states_reached {
        data.output.maximum_number_of_states_reached |= sub_output.maximum_number_of_states_reached;
        return Ok(data.output);
    }
    data.output.number_of_recursive_calls += sub_output.number_of_recursive_calls;

    // Check the number of recursive calls.
    if instance.number_of_items() <= parameters.partial_solution_size
        && data.output.number_of_recursive_calls > 1
    {
        return Err("primal-dual: too many recursive calls".to_string());
    }

    // Add items from the sub-instance solution.
    for (sub_item_id, &original_item_id) in sub2original.iter().enumerate() {
        if sub_output.solution.contains(sub_item_id as i64) {
            solution.add(original_item_id, instance);
        }
    }
    if solution.profit != data.output.value {
        return Err("primal-dual: wrong final solution".to_string());
    }

    data.output.update_solution(instance, &solution);
    Ok(data.output)
}

/// Solve a bounded 1D knapsack instance with the ported primal-dual dynamic
/// programming (upstream `dynamic_programming_primal_dual`).
///
/// This is the algorithm used by PackingSolver's 1D dynamic programming: a
/// Pareto frontier of `(weight, profit)` states is grown from the Dantzig break
/// solution, with Dantzig-bound pruning, lazy partial sorting of the items
/// around the break item, recursive completion on a reduced sub-instance and
/// optionally the `pairing` strategy. The bounded item types are encoded as
/// 0-1 chunks ([`decompose_copies`]) and the selected chunks are mapped back to
/// copies.
///
/// `time_limit` is in seconds and has the same meaning as in [`solve`]; when
/// it expires (or when `maximum_number_of_states` is reached in
/// [`solve_primal_dual_with_parameters`]), the best feasible solution found so
/// far is returned with `optimal = false` and a valid upper bound in
/// `bound`, as upstream does.
///
/// `solve_primal_dual` uses the upstream library defaults
/// ([`PrimalDualParameters::default`]: no pairing, `partial_solution_size =
/// 64`, no state limit). PackingSolver passes `pairing = true`; use
/// [`solve_primal_dual_with_parameters`] to reproduce that configuration.
pub fn solve_primal_dual(instance: &Instance, time_limit: f64) -> Result<Solution, String> {
    let parameters = PrimalDualParameters {
        time_limit,
        ..Default::default()
    };
    solve_primal_dual_with_parameters(instance, &parameters)
}

/// Same as [`solve_primal_dual`] with explicit [`PrimalDualParameters`].
pub fn solve_primal_dual_with_parameters(
    instance: &Instance,
    parameters: &PrimalDualParameters,
) -> Result<Solution, String> {
    validate(instance)?;
    let deadline = Deadline::new(parameters.time_limit);

    // Constant profit of the zero-weight positive-profit copies.
    let baseline_copies = zero_weight_copies(instance);
    let baseline_profit = zero_weight_profit(instance);

    // 0-1 chunk instance.
    let chunks = useful_chunks(instance);
    let total_chunk_weight: i128 = chunks.iter().map(|chunk| chunk.weight as i128).sum();
    if total_chunk_weight <= instance.capacity as i128 {
        let mut copies = baseline_copies;
        for chunk in &chunks {
            copies[chunk.item_id as usize] += chunk.copies;
        }
        let mut solution = solution_from_copies(instance, copies);
        solution.optimal = true;
        solution.bound = solution.profit;
        return Ok(solution);
    }

    let pd_items: Vec<Item> = chunks
        .iter()
        .map(|chunk| Item::new(chunk.weight, chunk.profit, 1))
        .collect();
    let pd_instance = PdInstance {
        capacity: instance.capacity,
        items: pd_items,
    };

    let output = primal_dual_algorithm(&pd_instance, parameters, &deadline, 0)?;

    // Map the selected chunks back to copies.
    let mut copies = baseline_copies;
    for (chunk_index, chunk) in chunks.iter().enumerate() {
        if output.solution.contains(chunk_index as i64) {
            copies[chunk.item_id as usize] += chunk.copies;
        }
    }
    let mut solution = solution_from_copies(instance, copies);

    let has_solution =
        output.solution.feasible(&pd_instance) && output.solution.profit == output.value;
    let proven_optimal = output.value == output.bound && has_solution;
    if proven_optimal {
        solution.optimal = true;
        solution.bound = solution.profit;
    } else {
        solution.optimal = false;
        let bound = (baseline_profit + output.bound).max(solution.profit);
        solution.bound = bound;
    }
    Ok(solution)
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////////// Tests /////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic 64-bit linear congruential generator (fixed constants).
    struct Lcg(u64);

    impl Lcg {
        fn new(seed: u64) -> Self {
            Lcg(seed)
        }

        fn next_u32(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn next_below(&mut self, bound: u32) -> u32 {
            if bound == 0 {
                0
            } else {
                self.next_u32() % bound
            }
        }
    }

    /// Exhaustive search over all feasible selections.
    fn brute_force(instance: &Instance) -> Profit {
        fn recurse(
            items: &[Item],
            item_pos: usize,
            remaining: Weight,
            profit: Profit,
            best: &mut Profit,
        ) {
            if item_pos == items.len() {
                if profit > *best {
                    *best = profit;
                }
                return;
            }
            let item = items[item_pos];
            let max_copies = if item.weight == 0 {
                item.copies
            } else {
                (remaining / item.weight).min(item.copies)
            };
            for copies in 0..=max_copies {
                recurse(
                    items,
                    item_pos + 1,
                    remaining - copies * item.weight,
                    profit + copies as Profit * item.profit,
                    best,
                );
            }
        }

        let mut best = Profit::NEG_INFINITY;
        recurse(&instance.items, 0, instance.capacity, 0.0, &mut best);
        best
    }

    /// Independent, naive bounded knapsack DP (`O(items * capacity * copies)`),
    /// used as reference for sizes where brute force is too slow.
    fn reference_dp(instance: &Instance) -> Profit {
        let capacity = instance.capacity as usize;
        let mut values = vec![0.0 as Profit; capacity + 1];
        let mut next = vec![0.0 as Profit; capacity + 1];
        let mut bonus = 0.0;
        for item in &instance.items {
            if item.profit > 0.0 && item.weight == 0 {
                bonus += item.copies as Profit * item.profit;
                continue;
            }
            if item.profit <= 0.0 || item.copies <= 0 || item.weight as usize > capacity {
                continue;
            }
            let weight = item.weight as usize;
            next.copy_from_slice(&values);
            for capacity_cur in 0..=capacity {
                let max_copies = (capacity_cur / weight).min(item.copies as usize);
                let mut best = values[capacity_cur];
                for copies in 1..=max_copies {
                    let candidate =
                        values[capacity_cur - copies * weight] + copies as Profit * item.profit;
                    if candidate > best {
                        best = candidate;
                    }
                }
                next[capacity_cur] = best;
            }
            std::mem::swap(&mut values, &mut next);
        }
        bonus + values[capacity]
    }

    fn random_instance(lcg: &mut Lcg, max_capacity: u32, max_profit: u32) -> Instance {
        let number_of_items = lcg.next_below(6) as usize;
        let capacity = lcg.next_below(max_capacity + 1) as Weight;
        let mut items = Vec::with_capacity(number_of_items);
        for _ in 0..number_of_items {
            let weight = lcg.next_below(12) as Weight;
            // Multiples of 1/4: representable in f64, so sums are exact for
            // the small values used in the tests.
            let profit = lcg.next_below(max_profit) as Profit / 4.0;
            let copies = lcg.next_below(4) as i64;
            items.push(Item::new(weight, profit, copies));
        }
        Instance::new(capacity, items)
    }

    fn check_solution(instance: &Instance, solution: &Solution) {
        assert_eq!(solution.copies.len(), instance.items.len());
        assert!(
            solution.feasible(instance),
            "infeasible solution {:?} for instance {:?}",
            solution,
            instance
        );
        assert_eq!(solution.profit, copies_profit(instance, &solution.copies));
        assert_eq!(solution.weight, copies_weight(instance, &solution.copies));
    }

    #[test]
    fn random_small_instances_match_brute_force() {
        let mut lcg = Lcg::new(0x5eed_1234_abcd_0001);
        for iteration in 0..500 {
            let instance = random_instance(&mut lcg, 30, 64);
            let expected = brute_force(&instance);
            let solution = solve(&instance, f64::INFINITY).unwrap_or_else(|error| {
                panic!(
                    "iteration {}: solve failed on {:?}: {}",
                    iteration, instance, error
                )
            });
            check_solution(&instance, &solution);
            assert!(
                solution.optimal,
                "iteration {}: solution not proven optimal on {:?}",
                iteration, instance
            );
            assert_eq!(
                solution.profit, expected,
                "iteration {}: wrong optimum on {:?}",
                iteration, instance
            );
            assert_eq!(solution.bound, solution.profit);
        }
    }

    #[test]
    fn random_small_instances_with_zero_degeneracy_match_brute_force() {
        // Weights in [0, 8], profits in {0, 0.25, 0.5, ..., 8}, copies in
        // [0, 3]: exercises zero-weight items, zero-profit items and heavy
        // items in a small capacity.
        let mut lcg = Lcg::new(0x0dd_ba11_5eed_0002);
        for iteration in 0..500 {
            let number_of_items = lcg.next_below(5) as usize;
            let capacity = lcg.next_below(13) as Weight;
            let mut items = Vec::with_capacity(number_of_items);
            for _ in 0..number_of_items {
                let weight = lcg.next_below(9) as Weight;
                let profit = lcg.next_below(9) as Profit / 4.0;
                let copies = lcg.next_below(4) as i64;
                items.push(Item::new(weight, profit, copies));
            }
            let instance = Instance::new(capacity, items);
            let expected = brute_force(&instance);
            let solution = solve(&instance, -1.0).unwrap();
            check_solution(&instance, &solution);
            assert_eq!(
                solution.profit, expected,
                "iteration {}: wrong optimum on {:?}",
                iteration, instance
            );
        }
    }

    #[test]
    fn random_medium_instances_match_reference_dp() {
        let mut lcg = Lcg::new(0xcafe_f00d_0000_0003);
        for iteration in 0..200 {
            let number_of_items = 1 + lcg.next_below(8) as usize;
            let capacity = lcg.next_below(101) as Weight;
            let mut items = Vec::with_capacity(number_of_items);
            for _ in 0..number_of_items {
                let weight = lcg.next_below(20) as Weight;
                let profit = lcg.next_below(40) as Profit / 4.0;
                let copies = lcg.next_below(5) as i64;
                items.push(Item::new(weight, profit, copies));
            }
            let instance = Instance::new(capacity, items);
            let expected = reference_dp(&instance);
            let solution = solve(&instance, f64::INFINITY).unwrap();
            check_solution(&instance, &solution);
            assert_eq!(
                solution.profit, expected,
                "iteration {}: wrong optimum on {:?}",
                iteration, instance
            );
        }
    }

    #[test]
    fn empty_instance_and_zero_capacity() {
        let empty = Instance::new(10, Vec::new());
        let solution = solve(&empty, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.profit, 0.0);
        assert_eq!(solution.weight, 0);
        assert!(solution.copies.is_empty());

        let instance = Instance::new(
            0,
            vec![
                Item::new(3, 5.0, 2),
                Item::new(0, 7.0, 3),
                Item::new(0, -1.0, 4),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![0, 3, 0]);
        assert_eq!(solution.profit, 21.0);
        assert_eq!(solution.weight, 0);
    }

    #[test]
    fn single_item_takes_as_many_copies_as_fit() {
        let instance = Instance::new(10, vec![Item::new(3, 2.0, 4)]);
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![3]);
        assert_eq!(solution.profit, 6.0);
        assert_eq!(solution.weight, 9);
    }

    #[test]
    fn all_items_fit_is_optimal() {
        let instance = Instance::new(
            100,
            vec![
                Item::new(10, 1.0, 2),
                Item::new(20, 3.0, 3),
                Item::new(5, 0.5, 4),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![2, 3, 4]);
        assert_eq!(solution.weight, 100);
        assert_eq!(solution.profit, 2.0 + 9.0 + 2.0);
    }

    #[test]
    fn items_heavier_than_capacity_are_skipped() {
        let instance = Instance::new(
            5,
            vec![
                Item::new(6, 100.0, 3),
                Item::new(5, 1.0, 1),
                Item::new(4, 2.0, 1),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![0, 0, 1]);
        assert_eq!(solution.profit, 2.0);
    }

    #[test]
    fn non_positive_profit_and_zero_copies_are_ignored() {
        let instance = Instance::new(
            20,
            vec![
                Item::new(1, 0.0, 10),
                Item::new(1, -5.0, 10),
                Item::new(2, 3.0, 0),
                Item::new(2, 3.0, 1),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![0, 0, 0, 1]);
        assert_eq!(solution.profit, 3.0);
    }

    #[test]
    fn huge_number_of_copies_is_not_enumerated() {
        // A geometric/chunk decomposition would generate ~30 chunks here; the
        // bounded DP is independent of the number of copies.
        let instance = Instance::new(10, vec![Item::new(1, 1.0, 1_000_000_000)]);
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![10]);
        assert_eq!(solution.profit, 10.0);
        assert_eq!(solution.weight, 10);
    }

    #[test]
    fn duplicate_weights_and_ties() {
        let instance = Instance::new(
            9,
            vec![
                Item::new(3, 2.0, 3),
                Item::new(3, 2.0, 3),
                Item::new(9, 7.0, 1),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.profit, 7.0);
        assert_eq!(solution.weight, 9);
        let total_copies = solution.number_of_copies();
        assert_eq!(total_copies, 1);
    }

    #[test]
    fn invalid_instances_are_rejected() {
        assert!(solve(&Instance::new(-1, Vec::new()), f64::INFINITY).is_err());
        assert!(solve(
            &Instance::new(10, vec![Item::new(-2, 1.0, 1)]),
            f64::INFINITY
        )
        .is_err());
        assert!(solve(
            &Instance::new(10, vec![Item::new(2, 1.0, -1)]),
            f64::INFINITY
        )
        .is_err());
        assert!(solve(
            &Instance::new(10, vec![Item::new(2, f64::NAN, 1)]),
            f64::INFINITY
        )
        .is_err());
        assert!(solve(
            &Instance::new(10, vec![Item::new(2, f64::INFINITY, 1)]),
            f64::INFINITY
        )
        .is_err());
    }

    #[test]
    fn capacity_too_large_for_exact_dp_is_rejected() {
        let instance = Instance::new(
            i64::MAX / 4,
            vec![Item::new(i64::MAX / 8, 1.0, 3), Item::new(2, 1.0, 1)],
        );
        assert!(solve(&instance, f64::INFINITY).is_err());
    }

    #[test]
    fn large_capacity_with_all_copies_fitting_does_not_allocate_dp() {
        let instance = Instance::new(i64::MAX / 2, vec![Item::new(1, 1.0, 1_000)]);
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![1_000]);
    }

    #[test]
    fn time_limit_returns_greedy_incumbent() {
        // Not all copies fit, so the DP is entered; the DP cannot finish
        // within one nanosecond (it has to allocate the value arrays).
        let instance = Instance::new(
            5_000_000,
            vec![Item::new(3_000_000, 1.0, 2), Item::new(4_000_000, 2.0, 2)],
        );
        let solution = solve(&instance, 1e-9).unwrap();
        check_solution(&instance, &solution);
        assert!(!solution.optimal);
        assert!(solution.bound >= solution.profit);
        let greedy_solution = greedy(&instance).unwrap();
        assert_eq!(solution.profit, greedy_solution.profit);
    }

    #[test]
    fn non_positive_time_limit_means_no_limit() {
        let instance = Instance::new(10, vec![Item::new(3, 2.0, 4), Item::new(4, 3.0, 2)]);
        for time_limit in [0.0, -1.0, f64::NEG_INFINITY] {
            let solution = solve(&instance, time_limit).unwrap();
            assert!(solution.optimal, "time_limit {}", time_limit);
            assert_eq!(solution.profit, 7.0);
        }
    }

    #[test]
    fn greedy_solution_is_feasible_and_bounded() {
        let mut lcg = Lcg::new(0xfeed_face_0000_0004);
        for _ in 0..200 {
            let instance = random_instance(&mut lcg, 30, 64);
            let optimum = brute_force(&instance);
            let solution = greedy(&instance).unwrap();
            check_solution(&instance, &solution);
            assert!(solution.profit <= optimum + 1e-9);
            assert!(solution.bound >= optimum - 1e-9);
        }
    }

    #[test]
    fn dantzig_bound_is_an_upper_bound() {
        let mut lcg = Lcg::new(0xdead_beef_0000_0005);
        for _ in 0..200 {
            let instance = random_instance(&mut lcg, 30, 64);
            let optimum = brute_force(&instance);
            let bound = dantzig_bound(&instance).unwrap();
            assert!(
                bound >= optimum - 1e-9,
                "bound {} < optimum {} for {:?}",
                bound,
                optimum,
                instance
            );
        }
    }

    #[test]
    fn dantzig_bound_matches_greedy_when_everything_fits() {
        let instance = Instance::new(10, vec![Item::new(2, 1.0, 2), Item::new(3, 2.0, 1)]);
        assert_eq!(dantzig_bound(&instance).unwrap(), 4.0);
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert_eq!(solution.profit, 4.0);
    }

    #[test]
    fn upper_bound_functions_match_the_upstream_formulas() {
        let instance = Instance::new(10, vec![Item::new(4, 5.0, 1), Item::new(3, 2.0, 1)]);
        // Remaining capacity filled at the item efficiency.
        assert_eq!(upper_bound(&instance, 2.0, 4, 0), 2.0 + 6.0 * 5.0 / 4.0);
        assert_eq!(upper_bound(&instance, 2.0, 4, -1), 2.0);
        // Overweight state: remove the excess at the item efficiency.
        assert_eq!(
            upper_bound_reverse(&instance, 8.0, 12, 0),
            8.0 + (10.0 - 12.0) * 5.0 / 4.0
        );
        assert_eq!(
            upper_bound_reverse(&instance, 8.0, 12, -1),
            Profit::NEG_INFINITY
        );
    }

    #[test]
    fn decompose_copies_matches_the_geometric_encoding() {
        let instance = Instance::new(
            10,
            vec![
                Item::new(2, 1.0, 5),
                Item::new(6, 3.0, 4),
                Item::new(0, 1.0, 3),
            ],
        );
        assert_eq!(
            decompose_copies(&instance).unwrap(),
            vec![(0, 1), (0, 2), (0, 2), (1, 1)]
        );

        let instance = Instance::new(5, vec![Item::new(2, 1.0, 4)]);
        // Chunks 1, 2 and 1 represent every feasible number of copies.
        assert_eq!(
            decompose_copies(&instance).unwrap(),
            vec![(0, 1), (0, 2), (0, 1)]
        );
    }

    #[test]
    fn exhaustive_like_corner_cases() {
        // Capacity exactly filled by copies with leftover copies.
        let instance = Instance::new(6, vec![Item::new(2, 3.0, 10)]);
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert_eq!(solution.copies, vec![3]);
        assert_eq!(solution.profit, 9.0);

        // Optimal selection requires a non-greedy combination.
        let instance = Instance::new(
            10,
            vec![
                Item::new(6, 5.0, 1),
                Item::new(5, 4.2, 2),
                Item::new(4, 3.3, 2),
            ],
        );
        let solution = solve(&instance, f64::INFINITY).unwrap();
        assert_eq!(solution.profit, 8.4);
        assert_eq!(solution.copies, vec![0, 2, 0]);
    }
}

#[cfg(test)]
mod primal_dual_tests {
    use super::*;

    struct Lcg(u64);

    impl Lcg {
        fn new(seed: u64) -> Self {
            Lcg(seed)
        }

        fn next_u32(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn next_below(&mut self, bound: u32) -> u32 {
            if bound == 0 {
                0
            } else {
                self.next_u32() % bound
            }
        }
    }

    fn random_instance(lcg: &mut Lcg, max_capacity: u32, max_items: u32) -> Instance {
        let number_of_items = lcg.next_below(max_items + 1) as usize;
        let capacity = lcg.next_below(max_capacity + 1) as Weight;
        let mut items = Vec::with_capacity(number_of_items);
        for _ in 0..number_of_items {
            let weight = lcg.next_below(20) as Weight;
            let profit = lcg.next_below(80) as Profit / 4.0;
            let copies = lcg.next_below(4) as i64;
            items.push(Item::new(weight, profit, copies));
        }
        Instance::new(capacity, items)
    }

    fn check_solution(instance: &Instance, solution: &Solution) {
        assert_eq!(solution.copies.len(), instance.items.len());
        assert!(
            solution.feasible(instance),
            "infeasible solution {solution:?}"
        );
        assert_eq!(solution.profit, copies_profit(instance, &solution.copies));
        assert_eq!(solution.weight, copies_weight(instance, &solution.copies));
        for (item, &copies) in instance.items.iter().zip(solution.copies.iter()) {
            assert!(copies >= 0 && copies <= item.copies);
        }
    }

    fn exact_optimum(instance: &Instance) -> Profit {
        let solution = solve(instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        solution.profit
    }

    #[test]
    fn primal_dual_matches_exact_solve_on_random_small_instances() {
        for pairing in [false, true] {
            let parameters = PrimalDualParameters {
                pairing,
                ..Default::default()
            };
            let mut lcg = Lcg::new(0x9e37_79b9_7f4a_7c15 ^ u64::from(pairing));
            for iteration in 0..300 {
                let instance = random_instance(&mut lcg, 30, 5);
                let expected = exact_optimum(&instance);
                let solution = solve_primal_dual_with_parameters(&instance, &parameters)
                    .unwrap_or_else(|error| {
                        panic!(
                            "pairing {} iteration {}: error {} on {:?}",
                            pairing, iteration, error, instance
                        )
                    });
                check_solution(&instance, &solution);
                assert!(
                    solution.optimal,
                    "pairing {pairing} iteration {iteration}: not proven optimal on {instance:?}"
                );
                assert!(
                    (solution.profit - expected).abs() <= 1e-9,
                    "pairing {pairing} iteration {iteration}: {} != {expected} on {instance:?}",
                    solution.profit
                );
                assert_eq!(solution.bound, solution.profit);
            }
        }
    }

    #[test]
    fn primal_dual_matches_exact_solve_on_random_medium_instances() {
        let mut lcg = Lcg::new(0x1234_5678_9abc_def0);
        for iteration in 0..120 {
            let instance = random_instance(&mut lcg, 80, 9);
            let expected = exact_optimum(&instance);
            let solution = solve_primal_dual(&instance, f64::INFINITY).unwrap();
            check_solution(&instance, &solution);
            assert!(solution.optimal, "iteration {iteration}: {instance:?}");
            assert!(
                (solution.profit - expected).abs() <= 1e-9,
                "iteration {iteration}: {} != {expected} on {instance:?}",
                solution.profit
            );
        }
    }

    #[test]
    fn primal_dual_partial_solution_sizes_match_exact_solve() {
        // Upstream tests the algorithm with partial_solution_size 1, 2 and 3;
        // these small sizes force the recursive completion path.
        for partial_solution_size in [1, 2, 3, 64] {
            let mut parameters = PrimalDualParameters {
                partial_solution_size,
                ..PrimalDualParameters::default()
            };
            parameters.time_limit = f64::INFINITY;
            let mut lcg = Lcg::new(0x0bad_c0de_0000_0000 + partial_solution_size as u64);
            for iteration in 0..200 {
                let instance = random_instance(&mut lcg, 40, 6);
                let expected = exact_optimum(&instance);
                let solution = solve_primal_dual_with_parameters(&instance, &parameters)
                    .unwrap_or_else(|error| {
                        panic!(
                            "size {partial_solution_size} iteration {iteration}: {error} on {instance:?}"
                        )
                    });
                check_solution(&instance, &solution);
                assert!(
                    solution.optimal,
                    "size {partial_solution_size} iteration {iteration}: not optimal on {instance:?}"
                );
                assert!(
                    (solution.profit - expected).abs() <= 1e-9,
                    "size {partial_solution_size} iteration {iteration}: {} != {expected} on {instance:?}",
                    solution.profit
                );
            }
        }
    }

    #[test]
    fn primal_dual_pairing_and_partial_solution_size_together() {
        let parameters = PrimalDualParameters {
            pairing: true,
            partial_solution_size: 2,
            maximum_number_of_states: -1,
            time_limit: f64::INFINITY,
        };
        let mut lcg = Lcg::new(0xfeed_0000_1234_5678);
        for iteration in 0..150 {
            let instance = random_instance(&mut lcg, 60, 7);
            let expected = exact_optimum(&instance);
            let solution = solve_primal_dual_with_parameters(&instance, &parameters).unwrap();
            check_solution(&instance, &solution);
            assert!(solution.optimal, "iteration {iteration}: {instance:?}");
            assert!(
                (solution.profit - expected).abs() <= 1e-9,
                "iteration {iteration}: {} != {expected} on {instance:?}",
                solution.profit
            );
        }
    }

    #[test]
    fn primal_dual_maximum_number_of_states_stops_with_valid_bound() {
        // Instance from the upstream `maximum_number_of_states` test.
        let profits = [12.0, 23.0, 31.0, 47.0, 52.0, 68.0, 71.0, 89.0, 94.0, 103.0];
        let weights = [10, 21, 29, 43, 50, 61, 70, 80, 91, 99];
        let items: Vec<Item> = profits
            .iter()
            .zip(weights.iter())
            .map(|(&profit, &weight)| Item::new(weight, profit, 1))
            .collect();
        let instance = Instance::new(250, items);
        let optimum = exact_optimum(&instance);

        for maximum_number_of_states in [1, 2, 4, 16] {
            let parameters = PrimalDualParameters {
                maximum_number_of_states,
                ..PrimalDualParameters::default()
            };
            let solution = solve_primal_dual_with_parameters(&instance, &parameters).unwrap();
            check_solution(&instance, &solution);
            // The returned solution is feasible and its bound is a valid upper
            // bound of the optimum, as upstream guarantees when interrupted.
            assert!(solution.profit <= optimum + 1e-9);
            assert!(
                solution.bound >= optimum - 1e-9,
                "max states {maximum_number_of_states}: bound {} < optimum {}",
                solution.bound,
                optimum
            );
            assert!(solution.bound >= solution.profit);
        }

        // Without a state limit the algorithm is exact.
        let parameters = PrimalDualParameters::default();
        let solution = solve_primal_dual_with_parameters(&instance, &parameters).unwrap();
        assert!(solution.optimal);
        assert!((solution.profit - optimum).abs() <= 1e-9);
    }

    #[test]
    fn primal_dual_time_limit_returns_valid_incumbent_and_bound() {
        // Greedy gives 9.4, the optimum is 9.9 here.
        let instance = Instance::new(
            10,
            vec![
                Item::new(6, 6.0, 1),
                Item::new(5, 5.5, 1),
                Item::new(4, 3.9, 1),
            ],
        );
        let optimum = 9.9;
        let solution = solve_primal_dual(&instance, 1e-9).unwrap();
        check_solution(&instance, &solution);
        assert!(!solution.optimal);
        assert!(solution.bound >= optimum - 1e-9);
        assert!(solution.bound >= solution.profit);
    }

    #[test]
    fn primal_dual_edge_cases() {
        // Empty instance.
        let empty = Instance::new(10, Vec::new());
        let solution = solve_primal_dual(&empty, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.profit, 0.0);

        // Everything fits: the shortcut returns all copies.
        let instance = Instance::new(100, vec![Item::new(10, 1.0, 2), Item::new(20, 3.0, 3)]);
        let solution = solve_primal_dual(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![2, 3]);
        assert_eq!(solution.profit, 11.0);

        // Zero-weight positive-profit items and non-positive profits.
        let instance = Instance::new(
            12,
            vec![
                Item::new(0, 2.0, 3),
                Item::new(1, 0.0, 10),
                Item::new(1, -5.0, 10),
                Item::new(7, 7.5, 2),
            ],
        );
        let solution = solve_primal_dual(&instance, f64::INFINITY).unwrap();
        let expected = exact_optimum(&instance);
        assert!(solution.optimal);
        assert!((solution.profit - expected).abs() <= 1e-9);
        check_solution(&instance, &solution);
        assert_eq!(solution.copies[1], 0);
        assert_eq!(solution.copies[2], 0);

        // Capacity zero.
        let instance = Instance::new(0, vec![Item::new(3, 5.0, 2), Item::new(0, 4.0, 1)]);
        let solution = solve_primal_dual(&instance, f64::INFINITY).unwrap();
        assert!(solution.optimal);
        assert_eq!(solution.copies, vec![0, 1]);
        assert_eq!(solution.profit, 4.0);

        // Invalid instances.
        assert!(solve_primal_dual(&Instance::new(-1, Vec::new()), f64::INFINITY).is_err());
        assert!(solve_primal_dual(
            &Instance::new(10, vec![Item::new(1, f64::NAN, 1)]),
            f64::INFINITY
        )
        .is_err());
    }

    #[test]
    fn primal_dual_matches_exact_solve_on_single_copy_knapsack() {
        // Classic 0-1 knapsack instances (one copy per item).
        let mut lcg = Lcg::new(0x5555_aaaa_0000_0001);
        for iteration in 0..300 {
            let number_of_items = 1 + lcg.next_below(10) as usize;
            let capacity = lcg.next_below(120) as Weight;
            let mut items = Vec::with_capacity(number_of_items);
            for _ in 0..number_of_items {
                let weight = 1 + lcg.next_below(30) as Weight;
                let profit = 1.0 + lcg.next_below(60) as Profit / 2.0;
                items.push(Item::new(weight, profit, 1));
            }
            let instance = Instance::new(capacity, items);
            let expected = exact_optimum(&instance);
            let solution = solve_primal_dual(&instance, f64::INFINITY).unwrap();
            check_solution(&instance, &solution);
            assert!(
                solution.optimal,
                "iteration {iteration}: not optimal on {instance:?}"
            );
            assert!(
                (solution.profit - expected).abs() <= 1e-9,
                "iteration {iteration}: {} != {expected} on {instance:?}",
                solution.profit
            );
        }
    }
}
