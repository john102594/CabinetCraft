#![cfg(feature = "lp")]

//! Tests of the `rectangle` Benders master MILP (`rectangle_master`).
//!
//! The master is the area-only assignment problem of the Benders
//! decomposition (see the `rectangle_master` module documentation for its
//! exact model): item copies are assigned to bin instances, bins are
//! activated (or not) depending on the objective, and area capacities,
//! resources (including per-copy schedules), precedences, the bin type usage
//! order of the `BinPacking` objective and the symmetry breaking of the
//! `VariableSizedBinPacking` objective are the only constraints - the 2D
//! geometry is the job of the feasibility subproblem.
//!
//! Most tests compare the MILP optimum against an exhaustive enumeration of
//! every assignment of the item copies to the candidate bin instances, for
//! instances small enough to enumerate (< 5 item copies/blocks and a handful
//! of bin instances). That enumeration implements the very same master model
//! (it is the reference the MILP must reproduce), and is also run with the
//! full bin copies instead of the (possibly tighter) computed upper bounds to
//! check that the upper bounds never cut off the optimum.
//!
//! The remaining tests target specific master behaviours directly: resources
//! with per-copy schedules (including the cut encoding used by the Benders
//! decomposition), penalized resources in the `threshold_schedule(N)` shape
//! (the objective term, the per-bin-instance `psi_k` variables, the support
//! predicate and the ignored unsupported shapes), item type precedences, the
//! `BinPacking` bin type usage order, the `VariableSizedBinPacking` symmetry
//! breaking (and the *absence* of cross-type ordering there),
//! `retrieve_solution`, and the infeasible/unsupported paths.

use guillotine::lp::LpStatus;
use guillotine::rectangle::{
    BinPos, BinTypeId, Instance, InstanceBuilder, ItemPos, ItemTypeId, Objective, Profit,
};
use guillotine::rectangle_master::{
    penalize_resource_supported, solve_master, MasterModel, MasterObjective, MasterParameters,
    MasterResource, MasterStatus,
};
use guillotine::types::{
    compute_resource_tolerance, schedule_consumption, strictly_greater, strictly_greater_resource,
};
use std::path::{Path, PathBuf};

/// A file of the C++ upstream checkout, when it is available (the crate can
/// also be built standalone: the tests using it then skip themselves, like the
/// other tests of the crate that read `packingsolver/data`).
fn upstream_path(relative: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    path.is_file().then_some(path)
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Fixtures ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Bin type of a test instance.
struct BinSpec {
    x: i64,
    y: i64,
    copies: BinPos,
    copies_min: BinPos,
    cost: Profit,
}

impl BinSpec {
    /// Bin type with a default cost of `x * y` (like `BinType::new`).
    fn new(x: i64, y: i64, copies: BinPos) -> Self {
        BinSpec {
            x,
            y,
            copies,
            copies_min: 0,
            cost: (x * y) as Profit,
        }
    }

    fn cost(mut self, cost: Profit) -> Self {
        self.cost = cost;
        self
    }

    fn copies_min(mut self, copies_min: BinPos) -> Self {
        self.copies_min = copies_min;
        self
    }
}

/// Item type of a test instance (oriented: the master only looks at areas, but
/// keeping the items non-rotatable makes the 2D fit check deterministic).
struct ItemSpec {
    x: i64,
    y: i64,
    copies: ItemPos,
    copies_min: ItemPos,
    profit: Profit,
}

impl ItemSpec {
    fn new(x: i64, y: i64, copies: ItemPos) -> Self {
        ItemSpec {
            x,
            y,
            copies,
            copies_min: -1,
            profit: 0.0,
        }
    }

    fn profit(mut self, profit: Profit) -> Self {
        self.profit = profit;
        self
    }

    fn copies_min(mut self, copies_min: ItemPos) -> Self {
        self.copies_min = copies_min;
        self
    }
}

fn build_instance(objective: Objective, bins: &[BinSpec], items: &[ItemSpec]) -> Instance {
    build_instance_with(objective, bins, items, |_, _, _| {})
}

fn build_instance_with(
    objective: Objective,
    bins: &[BinSpec],
    items: &[ItemSpec],
    configure: impl FnOnce(&mut InstanceBuilder, &[BinTypeId], &[ItemTypeId]),
) -> Instance {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(objective);
    let mut bin_type_ids = Vec::with_capacity(bins.len());
    for bin in bins {
        let bin_type_id = builder.add_bin_type(bin.x, bin.y).unwrap();
        builder
            .set_bin_type_copies(bin_type_id, bin.copies)
            .unwrap();
        builder
            .set_bin_type_copies_min(bin_type_id, bin.copies_min)
            .unwrap();
        builder.set_bin_type_cost(bin_type_id, bin.cost).unwrap();
        bin_type_ids.push(bin_type_id);
    }
    let mut item_type_ids = Vec::with_capacity(items.len());
    for item in items {
        let item_type_id = builder.add_item_type(item.x, item.y, true).unwrap();
        builder
            .set_item_type_copies(item_type_id, item.copies)
            .unwrap();
        builder
            .set_item_type_copies_min(item_type_id, item.copies_min)
            .unwrap();
        builder
            .set_item_type_profit(item_type_id, item.profit)
            .unwrap();
        item_type_ids.push(item_type_id);
    }
    configure(&mut builder, &bin_type_ids, &item_type_ids);
    builder.build().unwrap()
}

fn default_parameters() -> MasterParameters {
    MasterParameters::default()
}

/// A `penalize` resource of a bin type which the master supports: a
/// non-negative integer capacity and `threshold_schedule(N)` consumptions.
/// Resources with another shape are ignored, like the master does.
struct TestPenalizeResource {
    capacity: f64,
    penalty: Profit,
    /// Per item type, its threshold `N`.
    thresholds: Vec<(ItemTypeId, ItemPos)>,
}

/// The supported `penalize` resources of a bin type.
fn supported_penalize_resources(
    instance: &Instance,
    bin_type_id: BinTypeId,
) -> Vec<TestPenalizeResource> {
    let mut supported = Vec::new();
    for resource in &instance.bin_type(bin_type_id).resources {
        if !resource.penalize || resource.capacity < 0.0 || resource.capacity.is_nan() {
            continue;
        }
        if (resource.capacity - resource.capacity.round()).abs() > 1e-6 {
            continue;
        }
        let mut thresholds = Vec::new();
        let mut resource_supported = true;
        for (item_type_id, schedule) in &resource.item_consumptions {
            if schedule_consumption(schedule, 0) == 0.0 {
                continue;
            }
            let copies_bound = instance.item_type(*item_type_id).copies;
            let mut threshold: ItemPos = 0;
            while threshold <= copies_bound && schedule_consumption(schedule, threshold) == 1.0 {
                threshold += 1;
            }
            if schedule_consumption(schedule, threshold) != 0.0 {
                resource_supported = false;
                break;
            }
            thresholds.push((*item_type_id, threshold));
        }
        if resource_supported {
            supported.push(TestPenalizeResource {
                capacity: resource.capacity,
                penalty: resource.penalty,
                thresholds,
            });
        }
    }
    supported
}

/// Penalty of a bin under the supported `penalize` resources of its bin type.
fn bin_penalty(resources: &[TestPenalizeResource], item_counts: &[ItemPos]) -> Profit {
    let mut penalty = 0.0;
    for resource in resources {
        let mut consumption = 0.0;
        for (item_type_id, threshold) in &resource.thresholds {
            consumption += item_counts[*item_type_id as usize].min(*threshold) as f64;
        }
        // Integer consumption against an integer capacity: exactly the MILP's
        // 'consumption >= capacity + 1' threshold.
        if strictly_greater(consumption, resource.capacity) {
            penalty += resource.penalty;
        }
    }
    penalty
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Brute force reference ///////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Exhaustive enumeration of the *master* model: every assignment of the item
/// copies to the candidate bin instances, checked against area capacities,
/// resources and precedences, with the master objective computed exactly as
/// the MILP does (bin usage order/prefix for `BinPacking`, prefix per type for
/// `VariableSizedBinPacking`, item profit for `Knapsack`).
struct BruteForce<'a> {
    instance: &'a Instance,
    parameters: &'a MasterParameters,
    objective: MasterObjective,
    /// Flat sequence of candidate bin instances.
    bin_types: Vec<BinTypeId>,
    /// Flat position of the first instance of each bin type.
    flat_start: Vec<BinPos>,
    /// Resources, merged like the master (user resources + extra resources).
    resources: Vec<Vec<MasterResource>>,
    /// `counts[item type][bin instance]`.
    counts: Vec<Vec<ItemPos>>,
    /// Number of copies of each item type assigned by the current branch.
    item_totals: Vec<ItemPos>,
    /// Upper bounds of the candidate bin instances, per bin type.
    upper_bounds: Vec<BinPos>,
    best: Option<f64>,
}

impl<'a> BruteForce<'a> {
    fn new(
        instance: &'a Instance,
        parameters: &'a MasterParameters,
        upper_bounds: &[BinPos],
    ) -> Self {
        let number_of_bin_types = instance.number_of_bin_types() as usize;
        let number_of_item_types = instance.number_of_item_types() as usize;
        let mut bin_types = Vec::new();
        let mut flat_start = vec![0; number_of_bin_types];
        for bin_type_id in 0..instance.number_of_bin_types() {
            flat_start[bin_type_id as usize] = bin_types.len() as BinPos;
            for _ in 0..upper_bounds[bin_type_id as usize] {
                bin_types.push(bin_type_id);
            }
        }
        let mut resources = Vec::with_capacity(number_of_bin_types);
        for bin_type_id in 0..instance.number_of_bin_types() {
            let bin_type = instance.bin_type(bin_type_id);
            let mut merged: Vec<MasterResource> = bin_type
                .resources
                .iter()
                .filter(|resource| !resource.penalize)
                .map(|resource| MasterResource {
                    capacity: resource.capacity,
                    consumption: resource.item_consumptions.clone(),
                })
                .collect();
            if !parameters.extra_resources.is_empty() {
                merged.extend(
                    parameters.extra_resources[bin_type_id as usize]
                        .iter()
                        .cloned(),
                );
            }
            resources.push(merged);
        }
        let number_of_bins = bin_types.len();
        BruteForce {
            instance,
            parameters,
            objective: MasterObjective::from_instance_objective(instance.objective()).unwrap(),
            bin_types,
            flat_start,
            resources,
            counts: vec![vec![0; number_of_bins]; number_of_item_types],
            item_totals: vec![0; number_of_item_types],
            upper_bounds: upper_bounds.to_vec(),
            best: None,
        }
    }

    fn run(mut self) -> Option<f64> {
        self.search_item_type(0);
        self.best
    }

    fn search_item_type(&mut self, item_type_pos: usize) {
        if item_type_pos == self.instance.number_of_item_types() as usize {
            if let Some(value) = self.evaluate() {
                self.best = Some(match self.best {
                    None => value,
                    Some(best) => {
                        if self.objective == MasterObjective::ItemProfit {
                            best.max(value)
                        } else {
                            best.min(value)
                        }
                    }
                });
            }
            return;
        }
        let item_type = self.instance.item_type(item_type_pos as ItemTypeId);
        if self.objective == MasterObjective::ItemProfit {
            // Knapsack: any number of copies between 'copies_min' and
            // 'copies' may be packed.
            for total in item_type.copies_min..=item_type.copies {
                self.item_totals[item_type_pos] = total;
                self.distribute(item_type_pos, 0, total);
            }
        } else {
            // The other objectives require every copy to be packed.
            self.item_totals[item_type_pos] = item_type.copies;
            self.distribute(item_type_pos, 0, item_type.copies);
        }
    }

    fn distribute(&mut self, item_type_pos: usize, bin_pos: usize, remaining: ItemPos) {
        if bin_pos == self.bin_types.len() {
            if remaining == 0 {
                self.search_item_type(item_type_pos + 1);
            }
            return;
        }
        let fits = self
            .instance
            .item_type_fits_bin_type(item_type_pos as ItemTypeId, self.bin_types[bin_pos]);
        if !fits {
            self.counts[item_type_pos][bin_pos] = 0;
            self.distribute(item_type_pos, bin_pos + 1, remaining);
            return;
        }
        for copies in 0..=remaining {
            self.counts[item_type_pos][bin_pos] = copies;
            self.distribute(item_type_pos, bin_pos + 1, remaining - copies);
        }
    }

    fn evaluate(&self) -> Option<f64> {
        let number_of_item_types = self.instance.number_of_item_types() as usize;
        let number_of_bins = self.bin_types.len();
        let mut bin_item_counts = vec![vec![0 as ItemPos; number_of_item_types]; number_of_bins];
        for (bin_pos, bin_item_counts_in_bin) in bin_item_counts.iter_mut().enumerate() {
            let bin_type_id = self.bin_types[bin_pos];
            let bin_type = self.instance.bin_type(bin_type_id);
            let mut area: i64 = 0;
            for (item_type_pos, counts) in self.counts.iter().enumerate() {
                let copies = counts[bin_pos];
                if copies == 0 {
                    continue;
                }
                let item_type = self.instance.item_type(item_type_pos as ItemTypeId);
                area += copies * item_type.area();
                bin_item_counts_in_bin[item_type_pos] = copies;
            }
            if area > bin_type.area() {
                return None;
            }
            for resource in &self.resources[bin_type_id as usize] {
                let mut consumption = 0.0;
                for (item_type_id, schedule) in &resource.consumption {
                    consumption += MasterResource::consumption_of(
                        schedule,
                        bin_item_counts_in_bin[*item_type_id as usize],
                    );
                }
                if strictly_greater_resource(
                    consumption,
                    resource.capacity,
                    compute_resource_tolerance(resource.capacity),
                ) {
                    return None;
                }
            }
        }

        // Penalized resources: they never constrain feasibility, they only
        // subtract their penalty from the 'Knapsack' objective when the
        // threshold ('capacity + 1' units) is reached in a bin.
        let mut penalized_total = 0.0;
        if self.objective == MasterObjective::ItemProfit {
            for (bin_pos, candidate_bin_type_id) in self.bin_types.iter().enumerate() {
                let resources = supported_penalize_resources(self.instance, *candidate_bin_type_id);
                if resources.is_empty() {
                    continue;
                }
                penalized_total += bin_penalty(&resources, &bin_item_counts[bin_pos]);
            }
        }

        // Precedences: no copy of the dominated item type unless every copy of
        // the dominating item type is packed.
        for &(dominated_item_type_id, dominating_item_type_id) in &self.parameters.precedences {
            if dominated_item_type_id == dominating_item_type_id {
                continue;
            }
            let dominated_copies: ItemPos =
                self.counts[dominated_item_type_id as usize].iter().sum();
            let dominating_copies: ItemPos =
                self.counts[dominating_item_type_id as usize].iter().sum();
            if dominated_copies > 0
                && dominating_copies != self.instance.item_type(dominating_item_type_id).copies
            {
                return None;
            }
        }

        let value = match self.objective {
            MasterObjective::NumberOfBins => {
                // The used bins must be a prefix of the flat sequence (the
                // 'BinPacking' usage order): the prefix is long enough for
                // every item and for every mandatory ('copies_min') bin.
                let mut prefix: BinPos = 0;
                for bin_type_id in 0..self.instance.number_of_bin_types() {
                    let bin_type = self.instance.bin_type(bin_type_id);
                    let start = self.flat_start[bin_type_id as usize];
                    prefix = prefix.max(start + bin_type.copies_min);
                    let mut last_used: BinPos = 0;
                    for (bin_pos, candidate_bin_type_id) in self.bin_types.iter().enumerate() {
                        if *candidate_bin_type_id != bin_type_id {
                            continue;
                        }
                        let has_items = (0..number_of_item_types)
                            .any(|item_type_pos| self.counts[item_type_pos][bin_pos] > 0);
                        if has_items {
                            last_used = (bin_pos as BinPos) - start + 1;
                        }
                    }
                    prefix = prefix.max(start + last_used);
                }
                prefix as f64
            }
            MasterObjective::BinCost => {
                // Bin instances of a type are interchangeable: the used ones
                // are a prefix per type (symmetry breaking), and an empty
                // non-mandatory bin is only worth activating for a negative
                // cost.
                let mut cost = 0.0;
                for bin_type_id in 0..self.instance.number_of_bin_types() {
                    let bin_type = self.instance.bin_type(bin_type_id);
                    let start = self.flat_start[bin_type_id as usize];
                    let mut used = bin_type.copies_min;
                    if bin_type.cost < 0.0 {
                        used = self.upper_bounds[bin_type_id as usize];
                    } else {
                        for (bin_pos, candidate_bin_type_id) in self.bin_types.iter().enumerate() {
                            if *candidate_bin_type_id != bin_type_id {
                                continue;
                            }
                            let has_items = (0..number_of_item_types)
                                .any(|item_type_pos| self.counts[item_type_pos][bin_pos] > 0);
                            if has_items {
                                used = used.max((bin_pos as BinPos) - start + 1);
                            }
                        }
                    }
                    cost += used as Profit * bin_type.cost;
                }
                cost
            }
            MasterObjective::ItemProfit => {
                let mut profit = 0.0;
                for item_type_pos in 0..number_of_item_types {
                    profit += self.item_totals[item_type_pos] as Profit
                        * self.instance.item_type(item_type_pos as ItemTypeId).profit;
                }
                profit - penalized_total
            }
            MasterObjective::Feasibility => 0.0,
        };
        Some(value)
    }
}

fn brute_force(
    instance: &Instance,
    parameters: &MasterParameters,
    upper_bounds: &[BinPos],
) -> Option<f64> {
    BruteForce::new(instance, parameters, upper_bounds).run()
}

/// Solve the master and check that its optimum is exactly the one of the
/// exhaustive enumeration, with the computed bin type upper bounds and with
/// the full bin copies (the upper bounds must never cut off the optimum).
fn assert_master_matches_brute_force(instance: &Instance, parameters: &MasterParameters) -> f64 {
    let output = solve_master(instance, parameters).unwrap();
    let expected = brute_force(instance, parameters, &output.bin_type_upper_bounds);

    let mut full_upper_bounds = Vec::with_capacity(instance.number_of_bin_types() as usize);
    for bin_type in instance.bin_types() {
        full_upper_bounds.push(bin_type.copies);
    }
    let expected_with_full_bins = brute_force(instance, parameters, &full_upper_bounds);
    assert_eq!(
        expected.is_some(),
        expected_with_full_bins.is_some(),
        "the computed bin type upper bounds changed the feasibility of the instance",
    );
    if let (Some(expected), Some(expected_with_full_bins)) = (expected, expected_with_full_bins) {
        assert!(
            (expected - expected_with_full_bins).abs() < 1e-9,
            "the computed bin type upper bounds cut off the optimum: {} instead of {}",
            expected,
            expected_with_full_bins,
        );
    }

    match expected {
        Some(expected) => {
            assert_eq!(
                output.status,
                MasterStatus::Optimal,
                "the master did not find the assignment the exhaustive enumeration found",
            );
            assert!(
                (output.objective - expected).abs() < 1e-9,
                "master optimum {} differs from the exhaustive enumeration {}",
                output.objective,
                expected,
            );
            // 'retrieve_solution' must have decoded an assignment with the
            // same objective.
            let solution_objective = output.solution.objective(instance, output.objective_kind);
            assert!(
                (solution_objective - expected).abs() < 1e-9,
                "retrieved solution objective {} differs from the master optimum {}",
                solution_objective,
                expected,
            );
            expected
        }
        None => {
            assert_eq!(
                output.status,
                MasterStatus::Infeasible,
                "the master did not prove the instance infeasible",
            );
            f64::NAN
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////// Bin packing master tests ///////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn bin_packing_matches_exhaustive_enumeration() {
    // Each entry is (bins, items).
    let cases: Vec<(Vec<BinSpec>, Vec<ItemSpec>)> = vec![
        // Four small items fit in a single bin by area.
        (vec![BinSpec::new(10, 10, 2)], vec![ItemSpec::new(5, 5, 3)]),
        // Two items whose total area fits in one bin.
        (vec![BinSpec::new(10, 10, 1)], vec![ItemSpec::new(6, 6, 2)]),
        // Three items exactly filling a bin each: one bin of type 0 must be
        // used before the two bins of type 1 (bin type usage order).
        (
            vec![BinSpec::new(10, 10, 1), BinSpec::new(10, 10, 2)],
            vec![ItemSpec::new(10, 10, 3)],
        ),
        // The item only fits bin type 1, so the two (empty) type 0 bins must
        // still be used before it (bin type usage order).
        (
            vec![BinSpec::new(5, 5, 2), BinSpec::new(10, 10, 1)],
            vec![ItemSpec::new(6, 6, 2)],
        ),
        // Heterogeneous items packed together.
        (
            vec![BinSpec::new(10, 10, 1)],
            vec![ItemSpec::new(6, 6, 1), ItemSpec::new(4, 4, 1)],
        ),
        // Mandatory empty bin ('copies_min').
        (
            vec![BinSpec::new(10, 10, 1).copies_min(1)],
            vec![ItemSpec::new(10, 10, 1)],
        ),
        // Pigeonhole symmetry breaking: two copies fit in a bin by area, and
        // the item type has more copies than bins. The last candidate bin
        // instances cannot hold the item type's largest copy indices, which
        // must not cut off the optimum.
        (vec![BinSpec::new(6, 3, 5)], vec![ItemSpec::new(3, 3, 5)]),
        // Same, with two item types (the pigeonhole order is the ascending
        // number of copies).
        (
            vec![BinSpec::new(6, 3, 5)],
            vec![ItemSpec::new(3, 3, 2), ItemSpec::new(3, 3, 3)],
        ),
    ];
    for (bins, items) in cases {
        let instance = build_instance(Objective::BinPacking, &bins, &items);
        assert_master_matches_brute_force(&instance, &default_parameters());
    }
}

#[test]
fn bin_packing_bin_type_usage_order() {
    // Bin type 0 is too small for the item, which only fits bin type 1: the
    // two type 0 bins are nevertheless "used" first, so the solution has
    // three bins (two empty ones and the type 1 bin).
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(5, 5, 2), BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(6, 6, 2)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 3.0);
    assert_eq!(output.solution.number_of_bins(), 3);
    assert_eq!(output.solution.bin_copies(0), 2);
    assert_eq!(output.solution.bin_copies(1), 1);
    assert_eq!(output.solution.number_of_items(), 2);
    assert_eq!(output.bin_packing_bound(), Some(3));
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn bin_packing_respects_bin_copies() {
    // A single bin of capacity one can only hold one item.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(10, 10, 2)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert!(output.is_proven_infeasible());
    assert_eq!(output.bin_packing_bound(), None);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn bin_packing_upper_bound_parameter_is_honoured() {
    // One bin is enough, so tightening the model to a single bin instance
    // keeps the optimum.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2)],
        &[ItemSpec::new(5, 5, 2)],
    );
    let parameters = MasterParameters {
        bin_type_upper_bounds: vec![1],
        ..MasterParameters::default()
    };
    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 1.0);
    assert_eq!(output.bin_type_upper_bounds, vec![1]);
}

#[test]
fn invalid_parameters_are_rejected() {
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2)],
        &[ItemSpec::new(5, 5, 2)],
    );
    // Upper bound above the number of available bins.
    let parameters = MasterParameters {
        bin_type_upper_bounds: vec![3],
        ..MasterParameters::default()
    };
    assert!(solve_master(&instance, &parameters).is_err());
    // Wrong number of entries.
    let parameters = MasterParameters {
        bin_type_upper_bounds: vec![1, 1],
        ..MasterParameters::default()
    };
    assert!(solve_master(&instance, &parameters).is_err());
    // Upper bound below 'copies_min'.
    let mandatory_instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2).copies_min(2)],
        &[ItemSpec::new(5, 5, 1)],
    );
    let parameters = MasterParameters {
        bin_type_upper_bounds: vec![1],
        ..MasterParameters::default()
    };
    assert!(solve_master(&mandatory_instance, &parameters).is_err());
    // Extra resources with one entry per bin type required.
    let parameters = MasterParameters {
        extra_resources: vec![vec![], vec![]],
        ..MasterParameters::default()
    };
    assert!(solve_master(&instance, &parameters).is_err());
    // Invalid item type id in an extra resource.
    let parameters = MasterParameters {
        extra_resources: vec![vec![MasterResource::new(1.0).with_consumption(7, vec![1.0])]],
        ..MasterParameters::default()
    };
    assert!(solve_master(&instance, &parameters).is_err());
    // Invalid item type id in a precedence.
    let parameters = MasterParameters {
        precedences: vec![(0, 7)],
        ..MasterParameters::default()
    };
    assert!(solve_master(&instance, &parameters).is_err());
}

#[test]
fn unsupported_objective_is_rejected() {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::OpenDimensionX);
    builder.add_bin_type(10, 10).unwrap();
    builder.add_item_type(5, 5, true).unwrap();
    let instance = builder.build().unwrap();
    let result = solve_master(&instance, &default_parameters());
    assert!(result.is_err());
}

#[test]
fn bin_packing_with_leftovers_uses_the_number_of_bins_objective() {
    let instance = build_instance(
        Objective::BinPackingWithLeftovers,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(5, 5, 1)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective_kind, MasterObjective::NumberOfBins);
    assert_eq!(output.objective, 1.0);
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////// Variable-sized bin packing tests //////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn variable_sized_bin_packing_matches_exhaustive_enumeration() {
    let cases: Vec<(Vec<BinSpec>, Vec<ItemSpec>)> = vec![
        // Two cheap small bins are better than one expensive large bin.
        (
            vec![
                BinSpec::new(10, 10, 2).cost(5.0),
                BinSpec::new(4, 4, 3).cost(1.0),
            ],
            vec![ItemSpec::new(2, 2, 6)],
        ),
        // One large bin is better than three small ones.
        (
            vec![
                BinSpec::new(6, 6, 2).cost(4.0),
                BinSpec::new(10, 10, 2).cost(10.0),
            ],
            vec![ItemSpec::new(5, 5, 3)],
        ),
        // Mandatory bins are paid for even when empty.
        (
            vec![BinSpec::new(10, 10, 4).cost(2.0).copies_min(1)],
            vec![ItemSpec::new(1, 1, 1)],
        ),
    ];
    for (bins, items) in cases {
        let instance = build_instance(Objective::VariableSizedBinPacking, &bins, &items);
        assert_master_matches_brute_force(&instance, &default_parameters());
    }
}

#[test]
fn variable_sized_bin_packing_has_no_cross_type_order() {
    // Bin type 0 is cheap and mandatory-free; the item only fits bin type 1.
    // Unlike 'BinPacking', 'VariableSizedBinPacking' does not force the use
    // of the earlier bin type: the optimum only pays for bin type 1.
    let instance = build_instance(
        Objective::VariableSizedBinPacking,
        &[
            BinSpec::new(5, 5, 2).cost(1.0),
            BinSpec::new(10, 10, 1).cost(10.0),
        ],
        &[ItemSpec::new(6, 6, 1)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    assert_eq!(output.solution.bin_copies(0), 0);
    assert_eq!(output.solution.bin_copies(1), 1);
    assert_eq!(output.variable_sized_bin_packing_bound(), Some(10.0));
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn variable_sized_bin_packing_upper_bounds_are_tightened() {
    // Six items of area 25 need two bins of area 100 whatever the bin type's
    // 'copies': the model only creates the useful bin instances.
    let instance = build_instance(
        Objective::VariableSizedBinPacking,
        &[BinSpec::new(10, 10, 10).cost(1.0)],
        &[ItemSpec::new(5, 5, 6)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.bin_type_upper_bounds, vec![2]);
    assert_eq!(output.objective, 2.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn bin_packing_upper_bounds_are_tightened() {
    // Three items of area 25 fit in a single bin of area 100: the ten
    // available copies of the bin type are reduced to the one needed by the
    // greedy area packing.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 10)],
        &[ItemSpec::new(5, 5, 3)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.bin_type_upper_bounds, vec![1]);
    assert_eq!(output.objective, 1.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn resources_disable_the_upper_bound_tightening() {
    // The area-only greedy packing ignores the resource, which forces one bin
    // per item: the upper bound must stay the full number of copies.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(20, 20, 10)],
        &[ItemSpec::new(5, 5, 3)],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, item_type_ids[0], vec![1.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.bin_type_upper_bounds, vec![10]);
    assert_eq!(output.objective, 3.0);
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////////////// Knapsack tests ////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn knapsack_matches_exhaustive_enumeration() {
    let cases: Vec<(Vec<BinSpec>, Vec<ItemSpec>)> = vec![
        // Both items fit: take both.
        (
            vec![BinSpec::new(10, 10, 1)],
            vec![
                ItemSpec::new(6, 6, 1).profit(10.0),
                ItemSpec::new(4, 4, 1).profit(9.0),
            ],
        ),
        // Area capacity binds: at most two of the three copies.
        (
            vec![BinSpec::new(10, 10, 1)],
            vec![ItemSpec::new(6, 6, 3).profit(10.0)],
        ),
        // Several bins can be packed in parallel.
        (
            vec![BinSpec::new(10, 10, 2)],
            vec![ItemSpec::new(6, 6, 3).profit(10.0)],
        ),
        // Mandatory copies ('copies_min').
        (
            vec![BinSpec::new(10, 10, 1)],
            vec![ItemSpec::new(6, 6, 2).profit(10.0).copies_min(2)],
        ),
        // Profit trade-off with a binding area.
        (
            vec![BinSpec::new(10, 10, 1)],
            vec![
                ItemSpec::new(6, 6, 2).profit(10.0),
                ItemSpec::new(4, 4, 5).profit(6.0),
            ],
        ),
    ];
    for (bins, items) in cases {
        let instance = build_instance(Objective::Knapsack, &bins, &items);
        assert_master_matches_brute_force(&instance, &default_parameters());
    }
}

#[test]
fn knapsack_upper_bounds_and_getters() {
    let instance = build_instance(
        Objective::Knapsack,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(6, 6, 2).profit(10.0)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 20.0);
    assert_eq!(output.knapsack_bound(), Some(20.0));
    assert_eq!(output.bin_packing_bound(), None);
    assert_eq!(output.variable_sized_bin_packing_bound(), None);
    assert_eq!(output.solution.number_of_items(), 2);
    assert_eq!(output.solution.profit(&instance), 20.0);
}

#[test]
fn knapsack_mandatory_copy_which_fits_nowhere_is_infeasible() {
    let instance = build_instance(
        Objective::Knapsack,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(20, 20, 1).profit(10.0).copies_min(1)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////// Penalized resources tests ///////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A single-bin `Knapsack` instance with one item type (10x10 items, profit
/// 10) and one `penalize` resource on the bin type.
fn penalized_knapsack_instance(
    item_copies: ItemPos,
    item_profit: Profit,
    capacity: f64,
    penalty: Profit,
    schedules: &[(ItemTypeId, Vec<f64>)],
) -> Instance {
    let mut bin = BinSpec::new(100, 100, 1);
    bin.copies_min = 0;
    build_instance_with(
        Objective::Knapsack,
        &[bin],
        &[ItemSpec::new(10, 10, item_copies).profit(item_profit)],
        |builder, bin_type_ids, _item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], capacity, true, penalty)
                .unwrap();
            for (item_type_id, schedule) in schedules {
                builder
                    .add_resource_consumption(
                        bin_type_ids[0],
                        resource_id,
                        *item_type_id,
                        schedule.clone(),
                    )
                    .unwrap();
            }
        },
    )
}

#[test]
fn penalize_resource_discourages_reaching_the_threshold() {
    // Capacity 1 -> threshold 2 copies; a 'threshold_schedule(2)' schedule
    // means the resource is exceeded once two copies are packed. The penalty
    // (100) makes two or three copies much worse than a single one.
    let instance = penalized_knapsack_instance(3, 10.0, 1.0, 100.0, &[(0, vec![1.0, 1.0, 0.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    assert_eq!(output.solution.item_copies(0), 1);
    assert_eq!(output.solution.profit(&instance), 10.0);
    assert_eq!(output.solution.net_profit(&instance), 10.0);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // The 'psi_k' variable of the bin instance is added to the model.
    let model = MasterModel::build(&instance, &default_parameters()).unwrap();
    assert_eq!(model.number_of_variables(), 4); // 3 copies slots + psi
}

#[test]
fn penalize_resource_reward_encourages_reaching_the_threshold() {
    // The penalty (5) is smaller than the extra profit of the second copy, so
    // every copy is packed (3 * 10 - 5 = 25).
    let instance = penalized_knapsack_instance(3, 10.0, 1.0, 5.0, &[(0, vec![1.0, 1.0, 0.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 25.0);
    assert_eq!(output.solution.item_copies(0), 3);
    assert_eq!(output.solution.profit(&instance), 30.0);
    assert_eq!(output.solution.net_profit(&instance), 25.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_shared_by_two_item_types() {
    // Capacity 2 -> threshold 3 units; the two item types contribute
    // min(copies, 2) each, so packing two copies of each exceeds it.
    let build = |penalty: Profit| {
        build_instance_with(
            Objective::Knapsack,
            &[BinSpec::new(100, 100, 1)],
            &[
                ItemSpec::new(10, 10, 2).profit(10.0),
                ItemSpec::new(10, 10, 2).profit(10.0),
            ],
            |builder, bin_type_ids, _item_type_ids| {
                let resource_id = builder
                    .add_bin_type_resource(bin_type_ids[0], 2.0, true, penalty)
                    .unwrap();
                for item_type_id in [0, 1] {
                    builder
                        .add_resource_consumption(
                            bin_type_ids[0],
                            resource_id,
                            item_type_id,
                            vec![1.0, 1.0, 0.0],
                        )
                        .unwrap();
                }
            },
        )
    };

    // Penalty worth less than two extra copies: crossing is worth it
    // (40 - 15 = 25, versus 20 without crossing).
    let instance = build(15.0);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 25.0);
    assert_eq!(output.solution.item_copies(0), 2);
    assert_eq!(output.solution.item_copies(1), 2);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // Penalty worth more than two extra copies: staying below the threshold
    // is better (20).
    let instance = build(25.0);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 20.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_threshold_two_over_three_item_types() {
    // Capacity 1 -> threshold 2 units, one unit per item type: one row per
    // pair of item types (C(3, 2) = 3 rows). Packing the three items crosses
    // the threshold once (3 * 10 - 15 = 15, better than the 10 of a single
    // item).
    let instance = build_instance_with(
        Objective::Knapsack,
        &[BinSpec::new(100, 100, 1)],
        &[
            ItemSpec::new(10, 10, 1).profit(10.0),
            ItemSpec::new(10, 10, 1).profit(10.0),
            ItemSpec::new(10, 10, 1).profit(10.0),
        ],
        |builder, bin_type_ids, _item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, true, 15.0)
                .unwrap();
            for item_type_id in [0, 1, 2] {
                builder
                    .add_resource_consumption(
                        bin_type_ids[0],
                        resource_id,
                        item_type_id,
                        vec![1.0, 0.0],
                    )
                    .unwrap();
            }
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 15.0);
    for item_type_id in [0, 1, 2] {
        assert_eq!(output.solution.item_copies(item_type_id), 1);
    }
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_is_applied_per_bin_instance() {
    // Two bins; crossing the threshold in one bin costs 50, so packing at most
    // one copy per bin (2 * 10 = 20) is better than any bin with two copies.
    let instance = build_instance_with(
        Objective::Knapsack,
        &[BinSpec::new(100, 100, 2)],
        &[ItemSpec::new(10, 10, 4).profit(10.0)],
        |builder, bin_type_ids, _item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, true, 50.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, 0, vec![1.0, 1.0, 0.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 20.0);
    assert_eq!(output.solution.item_copies(0), 2);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_without_enough_units_is_never_created() {
    // Capacity 5 -> threshold 6, but the schedule caps the item type at 3
    // units (and only 3 copies exist): the threshold can never be reached, so
    // no 'psi_k' is created and the whole profit is kept.
    let instance =
        penalized_knapsack_instance(3, 10.0, 5.0, 100.0, &[(0, vec![1.0, 1.0, 1.0, 0.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    let model = MasterModel::build(&instance, &default_parameters()).unwrap();
    assert_eq!(model.number_of_variables(), 3); // no psi
    assert_master_matches_brute_force(&instance, &default_parameters());

    // Same when the bin area only leaves room for fewer copies than the
    // threshold: no presence subset of the required size exists.
    let instance = build_instance_with(
        Objective::Knapsack,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(10, 10, 3).profit(10.0)],
        |builder, bin_type_ids, _item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, true, 100.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, 0, vec![1.0, 1.0, 0.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    let model = MasterModel::build(&instance, &default_parameters()).unwrap();
    assert_eq!(model.number_of_variables(), 1); // one copy slot, no psi
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn unsupported_penalize_resources_are_ignored() {
    // A uniform per-unit consumption is not a threshold schedule.
    let instance = penalized_knapsack_instance(3, 10.0, 1.0, 100.0, &[(0, vec![1.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // A non-integer capacity has no threshold.
    let instance = penalized_knapsack_instance(3, 10.0, 1.5, 100.0, &[(0, vec![1.0, 1.0, 0.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // A negative capacity cannot be exceeded by a non-negative consumption in
    // a well-defined way.
    let instance = penalized_knapsack_instance(3, 10.0, -1.0, 100.0, &[(0, vec![1.0, 1.0, 0.0])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // A schedule which is not the threshold shape (it never falls back to
    // zero within the available copies).
    let instance = penalized_knapsack_instance(3, 10.0, 1.0, 100.0, &[(0, vec![1.0, 0.5])]);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_is_ignored_for_the_other_objectives() {
    // A capacity-1 penalized resource on a bin packing instance: penalties do
    // not constrain feasibility, and the bin count objective ignores them.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(100, 100, 1)],
        &[ItemSpec::new(10, 10, 3)],
        |builder, bin_type_ids, _item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, true, 100.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, 0, vec![1.0, 1.0, 0.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 1.0);
    assert_eq!(output.solution.number_of_bins(), 1);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn penalize_resource_support_predicate() {
    // Supported: non-negative integer capacity and threshold schedules.
    let instance = penalized_knapsack_instance(3, 10.0, 1.0, 100.0, &[(0, vec![1.0, 1.0, 0.0])]);
    let resource = &instance.bin_type(0).resources[0];
    assert!(penalize_resource_supported(&instance, resource));

    // Unsupported: uniform per-unit consumption, non-integer capacity, and
    // negative capacity.
    for (capacity, schedule) in [
        (1.0, vec![1.0]),
        (1.5, vec![1.0, 1.0, 0.0]),
        (-1.0, vec![1.0, 1.0, 0.0]),
    ] {
        let instance = penalized_knapsack_instance(3, 10.0, capacity, 100.0, &[(0, schedule)]);
        let resource = &instance.bin_type(0).resources[0];
        assert!(!penalize_resource_supported(&instance, resource));
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Feasibility tests ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn feasibility_matches_exhaustive_enumeration() {
    // Feasible: two 5x5 items fit in a 10x10 bin.
    let instance = build_instance(
        Objective::Feasibility,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(5, 5, 2)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 0.0);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // Infeasible: two 10x10 items do not fit in a single 10x10 bin.
    let instance = build_instance(
        Objective::Feasibility,
        &[BinSpec::new(10, 10, 1)],
        &[ItemSpec::new(10, 10, 2)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &default_parameters());

    // Infeasible: the item fits no bin type at all.
    let instance = build_instance(
        Objective::Feasibility,
        &[BinSpec::new(5, 5, 1)],
        &[ItemSpec::new(10, 10, 1)],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn trivially_infeasible_model_is_flagged() {
    // The item fits no bin type, so its demand row has no variable at all.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(5, 5, 1)],
        &[ItemSpec::new(10, 10, 1)],
    );
    let model = MasterModel::build(&instance, &default_parameters()).unwrap();
    assert!(model.is_trivially_infeasible());
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Resources ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Upstream fixture `bin_packing_resource_capacity`: a capacity-1 resource
/// with every item consuming 1 caps every bin to a single item, forcing one
/// bin per item even though the bin is geometrically large enough.
fn bin_packing_resource_capacity_instance() -> Instance {
    build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(20, 20, 10)],
        &[ItemSpec::new(5, 5, 3)],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, item_type_ids[0], vec![1.0])
                .unwrap();
        },
    )
}

#[test]
fn resource_capacity_is_enforced() {
    let instance = bin_packing_resource_capacity_instance();
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 3.0);
    assert_eq!(output.solution.number_of_bins(), 3);
    // One item per bin.
    for bin in &output.solution.bins {
        assert_eq!(bin.number_of_items(), 1);
    }
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn extra_resource_with_threshold_schedule_is_enforced() {
    // A pairwise-incompatibility cut encoded as a resource (exactly like the
    // Benders decomposition adds it): 'threshold_schedule(1)' makes each item
    // type contribute `min(copies_in_bin, 1)`, and a capacity of 1 then
    // forbids the two item types from sharing a bin.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(20, 20, 10)],
        &[ItemSpec::new(5, 5, 1), ItemSpec::new(5, 5, 1)],
    );
    let parameters = MasterParameters {
        extra_resources: vec![vec![MasterResource::new(1.0)
            .with_consumption(0, vec![1.0, 0.0])
            .with_consumption(1, vec![1.0, 0.0])]],
        ..MasterParameters::default()
    };
    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 2.0);
    assert_master_matches_brute_force(&instance, &parameters);
}

#[test]
fn resource_schedule_caps_the_number_of_copies_per_bin() {
    // A [0, 1, 1] schedule with capacity 1 allows at most two copies per bin:
    // one copy consumes 0, the second one 1, the third one 2.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2)],
        &[ItemSpec::new(4, 4, 3)],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            builder
                .add_resource_consumption(
                    bin_type_ids[0],
                    resource_id,
                    item_type_ids[0],
                    vec![0.0, 1.0, 1.0],
                )
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 2.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn resource_with_several_item_types() {
    // A, B and C each consume 1 of the same capacity-1 resource: no two of
    // them can share a bin, so three bins are needed.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 3)],
        &[
            ItemSpec::new(4, 4, 1),
            ItemSpec::new(4, 4, 1),
            ItemSpec::new(4, 4, 1),
        ],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            for item_type_id in item_type_ids {
                builder
                    .add_resource_consumption(
                        bin_type_ids[0],
                        resource_id,
                        *item_type_id,
                        vec![1.0],
                    )
                    .unwrap();
            }
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 3.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn resource_can_make_the_master_infeasible() {
    // Two items cannot share the only bin because of the resource.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(20, 20, 1)],
        &[ItemSpec::new(5, 5, 2)],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, item_type_ids[0], vec![1.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn resource_in_knapsack_objective() {
    // Capacity-1 resource and a single available bin: at most one item is
    // packed.
    let instance = build_instance_with(
        Objective::Knapsack,
        &[BinSpec::new(20, 20, 1)],
        &[ItemSpec::new(5, 5, 3).profit(10.0)],
        |builder, bin_type_ids, item_type_ids| {
            let resource_id = builder
                .add_bin_type_resource(bin_type_ids[0], 1.0, false, 0.0)
                .unwrap();
            builder
                .add_resource_consumption(bin_type_ids[0], resource_id, item_type_ids[0], vec![1.0])
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Precedences //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn precedence_forces_all_dominating_copies() {
    // A (dominated) is worth more than B (dominating), but using A requires
    // B; both do not fit in the single bin, so only B can be packed.
    let instance = build_instance(
        Objective::Knapsack,
        &[BinSpec::new(2, 2, 1)],
        &[
            ItemSpec::new(2, 2, 1).profit(10.0),
            ItemSpec::new(2, 2, 1).profit(5.0),
        ],
    );
    let parameters = MasterParameters {
        precedences: vec![(0, 1)],
        ..MasterParameters::default()
    };
    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 5.0);
    assert_eq!(output.solution.item_copies(0), 0);
    assert_eq!(output.solution.item_copies(1), 1);
    assert_master_matches_brute_force(&instance, &parameters);
}

#[test]
fn precedence_with_several_bin_instances() {
    // With two available bins, A and B fit together: both are packed.
    let instance = build_instance(
        Objective::Knapsack,
        &[BinSpec::new(2, 2, 1), BinSpec::new(2, 2, 1)],
        &[
            ItemSpec::new(2, 2, 1).profit(10.0),
            ItemSpec::new(2, 2, 1).profit(5.0),
        ],
    );
    let parameters = MasterParameters {
        precedences: vec![(0, 1)],
        ..MasterParameters::default()
    };
    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 15.0);
    assert_eq!(output.solution.item_copies(0), 1);
    assert_eq!(output.solution.item_copies(1), 1);
    assert_master_matches_brute_force(&instance, &parameters);
}

#[test]
fn precedence_can_make_the_master_infeasible() {
    // B (dominating) fits no bin, so A cannot be packed either, although A
    // is mandatory: the master is infeasible.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(5, 5, 1)],
        &[ItemSpec::new(4, 4, 1), ItemSpec::new(10, 10, 1)],
    );
    let parameters = MasterParameters {
        precedences: vec![(0, 1)],
        ..MasterParameters::default()
    };
    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &parameters);
}

#[test]
fn precedence_pairs_are_consistent_with_demand() {
    // For objectives which require every copy to be packed, a precedence is
    // a no-op (every dominating copy is already packed): the optimum is the
    // same with and without it.
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2)],
        &[ItemSpec::new(5, 5, 1), ItemSpec::new(4, 4, 1)],
    );
    let without = solve_master(&instance, &default_parameters()).unwrap();
    let with_precedence = MasterParameters {
        precedences: vec![(0, 1)],
        ..MasterParameters::default()
    };
    let with = solve_master(&instance, &with_precedence).unwrap();
    assert_eq!(without.objective, with.objective);
    assert_master_matches_brute_force(&instance, &with_precedence);
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////////// Eligibility //////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn eligibility_restricts_the_variables() {
    // The item is only eligible for bin type 1.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(20, 20, 2), BinSpec::new(20, 20, 2)],
        &[ItemSpec::new(5, 5, 2)],
        |builder, bin_type_ids, item_type_ids| {
            builder
                .add_bin_type_eligibility(bin_type_ids[1], 0)
                .unwrap();
            builder
                .set_item_type_eligibility(item_type_ids[0], 0)
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    // Only bin type 1 can be used, after the two (empty) type 0 bins.
    assert_eq!(output.objective, 3.0);
    assert_eq!(output.solution.bin_copies(0), 2);
    assert_eq!(output.solution.bin_copies(1), 1);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

#[test]
fn eligibility_can_make_the_master_infeasible() {
    // The item is eligible for a bin type which does not fit it.
    let instance = build_instance_with(
        Objective::BinPacking,
        &[BinSpec::new(5, 5, 1), BinSpec::new(20, 20, 1)],
        &[ItemSpec::new(10, 10, 1)],
        |builder, bin_type_ids, item_type_ids| {
            builder
                .add_bin_type_eligibility(bin_type_ids[0], 0)
                .unwrap();
            builder
                .set_item_type_eligibility(item_type_ids[0], 0)
                .unwrap();
        },
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Infeasible);
    assert_master_matches_brute_force(&instance, &default_parameters());
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////// Model-level tests ///////////////////////////////
////////////////////////////////////////////////////////////////////////////////

#[test]
fn model_build_solve_and_retrieve_solution() {
    let instance = build_instance(
        Objective::BinPacking,
        &[BinSpec::new(10, 10, 2), BinSpec::new(4, 4, 2)],
        &[ItemSpec::new(6, 6, 3)],
    );
    let parameters = default_parameters();
    let model = MasterModel::build(&instance, &parameters).unwrap();
    assert_eq!(model.objective(), MasterObjective::NumberOfBins);
    assert!(model.number_of_variables() > 0);
    assert!(model.number_of_constraints() > 0);
    // The greedy packing packs the three items into the two bins of type 0
    // (area 36 each, 100 per bin), so bin type 1 does not need any instance.
    assert_eq!(model.bin_type_upper_bounds(), &[2, 0]);

    let lp_solution = model.solve(None);
    assert_eq!(lp_solution.status, LpStatus::Optimal);
    let solution = model
        .retrieve_solution(&instance, &lp_solution.values)
        .unwrap();
    assert_eq!(solution.number_of_items(), 3);
    assert_eq!(
        model.objective_value(&instance, &solution),
        solution.number_of_bins() as f64
    );

    let output = solve_master(&instance, &parameters).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, solution.number_of_bins() as f64);
    assert_master_matches_brute_force(&instance, &parameters);
}

#[test]
fn empty_instance_is_solved_trivially() {
    // A bin type with a single copy and no item type at all: the master has a
    // 'y' variable and minimizes it to zero.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::BinPacking);
    builder.add_bin_type(10, 10).unwrap();
    let instance = builder.build().unwrap();
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 0.0);
    assert_eq!(output.solution.number_of_bins(), 0);

    // No bin type and no item type: nothing to decide at all.
    let mut builder = InstanceBuilder::new();
    builder.set_objective(Objective::Feasibility);
    let instance = builder.build().unwrap();
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 0.0);
}

#[test]
fn retrieved_solution_is_consistent_with_the_instance() {
    let instance = build_instance(
        Objective::Knapsack,
        &[BinSpec::new(10, 10, 2)],
        &[
            ItemSpec::new(6, 6, 2).profit(10.0),
            ItemSpec::new(4, 4, 3).profit(6.0),
        ],
    );
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);

    // Every item copy of the solution fits in its bin and the solution packs
    // no more copies than available.
    let mut item_copies = vec![0 as ItemPos; instance.number_of_item_types() as usize];
    for bin in &output.solution.bins {
        assert!(bin.bin_type_id >= 0 && bin.bin_type_id < instance.number_of_bin_types());
        let bin_type = instance.bin_type(bin.bin_type_id);
        let mut area = 0;
        for (item_type_id, copies) in &bin.items {
            assert!(*copies > 0);
            let item_type = instance.item_type(*item_type_id);
            assert!(instance.item_type_fits_bin_type(*item_type_id, bin.bin_type_id));
            area += *copies * item_type.area();
            item_copies[*item_type_id as usize] += copies;
        }
        assert!(area <= bin_type.area());
    }
    for (item_type_id, copies) in item_copies.iter().enumerate() {
        let item_type = instance.item_type(item_type_id as ItemTypeId);
        assert!(*copies <= item_type.copies);
        assert!(*copies >= item_type.copies_min);
    }
    assert!(output.objective > 0.0);
}

////////////////////////////////////////////////////////////////////////////////
//////////////////////// Upstream Benders test fixtures ////////////////////////
////////////////////////////////////////////////////////////////////////////////

fn read_instance(instance_path: &Path) -> Instance {
    let mut builder = InstanceBuilder::new();
    if instance_path
        .extension()
        .and_then(|extension| extension.to_str())
        == Some("json")
    {
        builder.read_json_file(instance_path).unwrap();
    } else {
        let directory = instance_path.parent().unwrap();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
    }
    builder.build().unwrap()
}

/// The master values on the fixtures of upstream's
/// `test/rectangle/benders_decomposition_test.cpp`, whose reference solutions
/// the decomposition reproduces (the master is the area relaxation, so it is
/// exact on them: the geometric subproblem adds nothing here).
#[test]
fn upstream_benders_fixtures_master_values() {
    // Capacity-1 resource with each item consuming 1: one bin per item, the
    // reference solution uses 3 bins.
    let Some(path) = upstream_path(
        "packingsolver/data/rectangle/tests/bin_packing_resource_capacity/instance.json",
    ) else {
        return;
    };
    let instance = read_instance(&path);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 3.0);
    assert_eq!(output.solution.number_of_bins(), 3);

    // Same cap on a single-bin knapsack instance: only one copy is packed, at
    // profit 10 (the reference solution).
    let Some(path) = upstream_path(
        "packingsolver/data/rectangle/tests/knapsack_resource_capacity_one_item/instance.json",
    ) else {
        return;
    };
    let instance = read_instance(&path);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    assert_eq!(output.solution.number_of_items(), 1);

    // Three 10x10 items in one 10x10 bin of type 0 and two of type 1: the bin
    // type usage order makes the reference solution use 3 bins.
    let Some(path) =
        upstream_path("packingsolver/data/rectangle/tests/bin_packing_two_bin_types/items.csv")
    else {
        return;
    };
    let instance = read_instance(&path);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 3.0);
    assert_eq!(output.solution.bin_copies(0), 1);
    assert_eq!(output.solution.bin_copies(1), 2);
}

/// The penalized-resource fixtures of upstream's `data/rectangle/tests`.
#[test]
fn upstream_penalize_resource_fixtures() {
    // Supported 'threshold_schedule(2)' resource with penalty 100: the master
    // reproduces the reference solution (one copy, profit 10; two copies would
    // be 20 - 100).
    let Some(path) = upstream_path(
        "packingsolver/data/rectangle/tests/knapsack_penalize_resource/instance.json",
    ) else {
        return;
    };
    let instance = read_instance(&path);
    let resource = &instance.bin_type(0).resources[0];
    assert!(penalize_resource_supported(&instance, resource));
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 10.0);
    assert_eq!(output.solution.item_copies(0), 1);
    assert_eq!(output.solution.net_profit(&instance), 10.0);

    // A uniform per-unit consumption is not the supported shape: the master
    // ignores the penalty (the reference solution packs one copy, net profit
    // 10; the relaxed master optimum packs both copies, gross profit 20).
    let Some(path) = upstream_path(
        "packingsolver/data/rectangle/tests/knapsack_penalize_resource_uniform/instance.json",
    ) else {
        return;
    };
    let instance = read_instance(&path);
    let resource = &instance.bin_type(0).resources[0];
    assert!(!penalize_resource_supported(&instance, resource));
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 20.0);
    assert_eq!(output.solution.item_copies(0), 2);

    // Same for the 'knapsack_resource_penalty_reduces_profit' fixture: the
    // uniform resource is ignored, so all three copies are packed (the
    // reference solution is 30 - 5 = 25).
    let Some(path) = upstream_path(
        "packingsolver/data/rectangle/tests/knapsack_resource_penalty_reduces_profit/instance.json",
    ) else {
        return;
    };
    let instance = read_instance(&path);
    let output = solve_master(&instance, &default_parameters()).unwrap();
    assert_eq!(output.status, MasterStatus::Optimal);
    assert_eq!(output.objective, 30.0);
    assert_eq!(output.solution.item_copies(0), 3);
}
