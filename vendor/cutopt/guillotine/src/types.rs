//! Scalar types, geometry, enums and shared helpers.
//!
//! Mirrors `packingsolver/algorithms/common.hpp` and the
//! `rectangleguillotine/instance.hpp` declarations.

use std::fmt;
use std::str::FromStr;

use crate::error::{Error, Result};

// Scalar aliases, matching upstream names.
pub type Seed = i64;
pub type Counter = i64;
pub type Megabytes = i64;
pub type ItemTypeId = i32;
pub type ItemPos = i64;
pub type GroupId = i32;
pub type StackabilityId = i64;
pub type StackId = i32;
pub type Length = i64;
pub type Area = i64;
pub type Volume = i64;
pub type Weight = f64;
pub type Angle = f64;
pub type AnglePos = i64;
pub type Profit = f64;
pub type CuttingCost = i64;
pub type BinTypeId = i32;
pub type BinPos = i64;
pub type DefectId = i32;
pub type DefectTypeId = i64;
pub type QualityRule = i64;
pub type EligibilityId = i64;
pub type ResourceId = i64;
pub type PrecedenceId = i64;
pub type NodeId = i64;
pub type Depth = i16;
pub type GuideId = i16;
pub type SolutionNodeId = i64;

pub const PSTOL: f64 = 1.0 + 1e-9;

/// Absolute tolerance of the floating-point comparisons, as upstream.
pub const TOL: f64 = 1e-6;

pub fn strictly_lesser(v1: f64, v2: f64) -> bool {
    v2 - v1 > TOL
}

pub fn strictly_greater(v1: f64, v2: f64) -> bool {
    v1 - v2 > TOL
}

pub fn equal(v1: f64, v2: f64) -> bool {
    (v1 - v2).abs() <= TOL
}

/// Relative-gap comparison of two maximized quantities (profits).
pub fn strictly_greater_profit(v1: f64, v2: f64) -> bool {
    if v1 == v2 {
        return false;
    }
    let denominator = v1.max(v2);
    if denominator != 0.0 && denominator.is_finite() {
        (v1 - v2) / denominator > 1e-6
    } else {
        v1 - v2 > 1e-6
    }
}

pub fn strictly_lesser_profit(v1: f64, v2: f64) -> bool {
    strictly_greater_profit(v2, v1)
}

pub fn equal_profit(v1: f64, v2: f64) -> bool {
    !strictly_greater_profit(v1, v2) && !strictly_greater_profit(v2, v1)
}

/// Relative-gap comparison of two minimized quantities (costs).
pub fn strictly_greater_cost(v1: f64, v2: f64) -> bool {
    if v1 == v2 {
        return false;
    }
    let denominator = v1.min(v2);
    if denominator != 0.0 && denominator.is_finite() {
        (v1 - v2) / denominator > 1e-6
    } else {
        v1 - v2 > 1e-6
    }
}

pub fn strictly_lesser_cost(v1: f64, v2: f64) -> bool {
    strictly_greater_cost(v2, v1)
}

pub fn equal_cost(v1: f64, v2: f64) -> bool {
    !strictly_greater_cost(v1, v2) && !strictly_greater_cost(v2, v1)
}

pub fn strictly_greater_weight(v1: f64, v2: f64, weight_tolerance: f64) -> bool {
    v1 - v2 > weight_tolerance
}

pub fn strictly_lesser_weight(v1: f64, v2: f64, weight_tolerance: f64) -> bool {
    strictly_greater_weight(v2, v1, weight_tolerance)
}

pub fn equal_weight(v1: f64, v2: f64, weight_tolerance: f64) -> bool {
    !strictly_greater_weight(v1, v2, weight_tolerance)
        && !strictly_greater_weight(v2, v1, weight_tolerance)
}

/// Resource comparisons, with the tolerance of the resource.
pub fn strictly_greater_resource(v1: f64, v2: f64, resource_tolerance: f64) -> bool {
    v1 - v2 > resource_tolerance
}

pub fn strictly_lesser_resource(v1: f64, v2: f64, resource_tolerance: f64) -> bool {
    strictly_greater_resource(v2, v1, resource_tolerance)
}

pub fn equal_resource(v1: f64, v2: f64, resource_tolerance: f64) -> bool {
    !strictly_greater_resource(v1, v2, resource_tolerance)
        && !strictly_greater_resource(v2, v1, resource_tolerance)
}

/// Largest power of two lesser than or equal to `value`; 1 when `value <= 0`.
pub fn largest_power_of_two_lesser_or_equal(value: f64) -> f64 {
    if value.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return 1.0;
    }
    let mut res = 1.0;
    if res > value {
        while res > value {
            res /= 2.0;
        }
    } else {
        while res * 2.0 <= value {
            res *= 2.0;
        }
    }
    res
}

/// Smallest power of two greater than or equal to `value`; 1 when `value <= 0`.
pub fn smallest_power_of_two_greater_or_equal(value: f64) -> f64 {
    if value.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return 1.0;
    }
    let mut res = 1.0;
    if res < value {
        while res < value {
            res *= 2.0;
        }
    } else {
        while res / 2.0 >= value {
            res /= 2.0;
        }
    }
    res
}

/// A point in the plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Coord {
    pub x: Length,
    pub y: Length,
}

/// A rectangle, anchored at the origin unless stated otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rectangle {
    pub w: Length,
    pub h: Length,
}

impl Rectangle {
    pub fn new(w: Length, h: Length) -> Self {
        Rectangle { w, h }
    }

    pub fn area(&self) -> Area {
        self.w * self.h
    }

    pub fn max_side(&self) -> Length {
        self.w.max(self.h)
    }
}

/// Return `true` iff two axis-aligned rectangles intersect with positive area.
pub fn rect_intersection(c1: Coord, r1: Rectangle, c2: Coord, r2: Rectangle) -> bool {
    c1.x < c2.x + r2.w && c2.x < c1.x + r1.w && c1.y < c2.y + r2.h && c2.y < c1.y + r1.h
}

/// Type of the cuts of an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CutType {
    Roadef2018,
    #[default]
    NonExact,
    Exact,
    Homogenous,
}

impl FromStr for CutType {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "roadef2018" | "Roadef2018" => Ok(CutType::Roadef2018),
            "non-exact" | "NonExact" => Ok(CutType::NonExact),
            "exact" | "Exact" => Ok(CutType::Exact),
            "homogenous" | "Homogenous" => Ok(CutType::Homogenous),
            _ => Err(Error::invalid(format!("unrecognized cut type \"{}\"", s))),
        }
    }
}

impl fmt::Display for CutType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            CutType::Roadef2018 => "Roadef2018",
            CutType::NonExact => "NonExact",
            CutType::Exact => "Exact",
            CutType::Homogenous => "Homogenous",
        };
        f.write_str(s)
    }
}

/// Orientation of the cuts (and of the first stage).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CutOrientation {
    Horizontal,
    #[default]
    Vertical,
    Any,
}

impl FromStr for CutOrientation {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "horizontal" | "Horizontal" => Ok(CutOrientation::Horizontal),
            "vertical" | "Vertical" => Ok(CutOrientation::Vertical),
            "any" | "Any" => Ok(CutOrientation::Any),
            _ => Err(Error::invalid(format!(
                "unrecognized cut orientation \"{}\"",
                s
            ))),
        }
    }
}

impl fmt::Display for CutOrientation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            CutOrientation::Horizontal => "Horizontal",
            CutOrientation::Vertical => "Vertical",
            CutOrientation::Any => "Any",
        };
        f.write_str(s)
    }
}

/// Whether a trim is cut (hard) or only marks a forbidden area (soft).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TrimType {
    Soft,
    #[default]
    Hard,
}

impl FromStr for TrimType {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "h" | "H" | "hard" | "Hard" | "0" => Ok(TrimType::Hard),
            "s" | "S" | "soft" | "Soft" | "1" => Ok(TrimType::Soft),
            _ => Err(Error::invalid(format!("unrecognized trim type \"{}\"", s))),
        }
    }
}

impl fmt::Display for TrimType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TrimType::Soft => "Soft",
            TrimType::Hard => "Hard",
        })
    }
}

/// How the value of a leftover is computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LeftoverValueType {
    #[default]
    SquaredArea,
    Depth,
}

impl FromStr for LeftoverValueType {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "squared-area" | "SquaredArea" => Ok(LeftoverValueType::SquaredArea),
            "depth" | "Depth" => Ok(LeftoverValueType::Depth),
            _ => Err(Error::invalid(format!(
                "unrecognized leftover value type \"{}\"",
                s
            ))),
        }
    }
}

impl fmt::Display for LeftoverValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LeftoverValueType::SquaredArea => "SquaredArea",
            LeftoverValueType::Depth => "Depth",
        })
    }
}

/// Optimization mode shared by the algorithms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum OptimizationMode {
    #[default]
    Anytime,
    NotAnytime,
    NotAnytimeDeterministic,
    NotAnytimeSequential,
    Exact,
}

impl FromStr for OptimizationMode {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "anytime" | "Anytime" => Ok(OptimizationMode::Anytime),
            "not-anytime" | "NotAnytime" => Ok(OptimizationMode::NotAnytime),
            "not-anytime-deterministic" | "NotAnytimeDeterministic" => {
                Ok(OptimizationMode::NotAnytimeDeterministic)
            }
            "not-anytime-sequential" | "NotAnytimeSequential" => {
                Ok(OptimizationMode::NotAnytimeSequential)
            }
            "exact" | "Exact" => Ok(OptimizationMode::Exact),
            _ => Err(Error::invalid(format!(
                "unrecognized optimization mode \"{}\"",
                s
            ))),
        }
    }
}

impl fmt::Display for OptimizationMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OptimizationMode::Anytime => "Anytime",
            OptimizationMode::NotAnytime => "NotAnytime",
            OptimizationMode::NotAnytimeDeterministic => "NotAnytimeDeterministic",
            OptimizationMode::NotAnytimeSequential => "NotAnytimeSequential",
            OptimizationMode::Exact => "Exact",
        })
    }
}

/// Objective of an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Objective {
    #[default]
    BinPacking,
    BinPackingWithLeftovers,
    OpenDimensionX,
    OpenDimensionY,
    OpenDimensionZ,
    OpenDimensionXY,
    Knapsack,
    VariableSizedBinPacking,
    SequentialOneDimensionalRectangleSubproblem,
    Feasibility,
    BinPackingCuttingCost,
    VariableSizedBinPackingWithLeftovers,
    VariableSizedBinPackingCuttingCost,
    KnapsackWithLeftovers,
}

impl FromStr for Objective {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "feasibility" | "Feasibility" | "F" => Ok(Objective::Feasibility),
            "bin-packing" | "BinPacking" | "BPP" => Ok(Objective::BinPacking),
            "bin-packing-with-leftovers" | "BinPackingWithLeftovers" | "BPPL" => {
                Ok(Objective::BinPackingWithLeftovers)
            }
            "open-dimension-x" | "OpenDimensionX" | "ODX" => Ok(Objective::OpenDimensionX),
            "open-dimension-y" | "OpenDimensionY" | "ODY" => Ok(Objective::OpenDimensionY),
            "open-dimension-z" | "OpenDimensionZ" | "ODZ" => Ok(Objective::OpenDimensionZ),
            "open-dimension-xy" | "OpenDimensionXY" | "ODXY" => Ok(Objective::OpenDimensionXY),
            "knapsack" | "Knapsack" | "KP" => Ok(Objective::Knapsack),
            "knapsack-with-leftovers" | "KnapsackWithLeftovers" | "KPL" => {
                Ok(Objective::KnapsackWithLeftovers)
            }
            "variable-sized-bin-packing" | "VariableSizedBinPacking" | "VBPP" => {
                Ok(Objective::VariableSizedBinPacking)
            }
            "variable-sized-bin-packing-with-leftovers"
            | "VariableSizedBinPackingWithLeftovers"
            | "VBPPL" => Ok(Objective::VariableSizedBinPackingWithLeftovers),
            "variable-sized-bin-packing-cutting-cost"
            | "VariableSizedBinPackingCuttingCost"
            | "VBPPCC" => Ok(Objective::VariableSizedBinPackingCuttingCost),
            "sequential-onedimensional-rectangle-subproblem"
            | "SequentialOneDimensionalRectangleSubproblem"
            | "BDRS" => Ok(Objective::SequentialOneDimensionalRectangleSubproblem),
            "bin-packing-cutting-cost" | "BinPackingCuttingCost" | "BPPCC" => {
                Ok(Objective::BinPackingCuttingCost)
            }
            _ => Err(Error::invalid(format!("unrecognized objective \"{}\"", s))),
        }
    }
}

impl fmt::Display for Objective {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Objective::BinPacking => "BinPacking",
            Objective::BinPackingWithLeftovers => "BinPackingWithLeftovers",
            Objective::OpenDimensionX => "OpenDimensionX",
            Objective::OpenDimensionY => "OpenDimensionY",
            Objective::OpenDimensionZ => "OpenDimensionZ",
            Objective::OpenDimensionXY => "OpenDimensionXY",
            Objective::Knapsack => "Knapsack",
            Objective::VariableSizedBinPacking => "VariableSizedBinPacking",
            Objective::SequentialOneDimensionalRectangleSubproblem => {
                "SequentialOneDimensionalRectangleSubproblem"
            }
            Objective::Feasibility => "Feasibility",
            Objective::BinPackingCuttingCost => "BinPackingCuttingCost",
            Objective::VariableSizedBinPackingWithLeftovers => {
                "VariableSizedBinPackingWithLeftovers"
            }
            Objective::VariableSizedBinPackingCuttingCost => "VariableSizedBinPackingCuttingCost",
            Objective::KnapsackWithLeftovers => "KnapsackWithLeftovers",
        })
    }
}

/// Return `true` iff the objective is `Knapsack` or `KnapsackWithLeftovers`.
pub fn is_knapsack(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::Knapsack | Objective::KnapsackWithLeftovers
    )
}

/// Return `true` iff the objective is optimized as variable-sized bin packing.
pub fn is_variable_sized_bin_packing(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::VariableSizedBinPackingCuttingCost
    )
}

/// Return `true` iff the leftover post-process applies to the objective.
pub fn leftover_post_process_objective(objective: Objective) -> bool {
    matches!(
        objective,
        Objective::BinPacking
            | Objective::BinPackingWithLeftovers
            | Objective::VariableSizedBinPacking
            | Objective::VariableSizedBinPackingWithLeftovers
            | Objective::Knapsack
    )
}

/// Objective of a onedimensional sub-instance built from another problem.
pub fn onedimensional_subproblem_objective(objective: Objective) -> Objective {
    match objective {
        Objective::VariableSizedBinPackingWithLeftovers
        | Objective::VariableSizedBinPackingCuttingCost => Objective::VariableSizedBinPacking,
        other => other,
    }
}

/// Cost of a cutting stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CutCost {
    /// Fixed cost, paid once per cut (or per bin, for stage 0).
    pub fixed: CuttingCost,
    /// Variable cost, paid per unit of cut length (or bin area, stage 0).
    pub variable: CuttingCost,
}

/// Position of an item type's consumption in a bin type's resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemResourceConsumption {
    pub resource_id: ResourceId,
    pub consumption_pos: usize,
}

/// A resource of a bin type.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub capacity: f64,
    /// Per item type, the consumption of each copy (the last entry repeats).
    pub item_consumptions: Vec<(ItemTypeId, Vec<f64>)>,
    pub penalize: bool,
    pub penalty: f64,
    /// Absolute tolerance; negative until `InstanceBuilder::build`.
    pub tolerance: f64,
}

impl Default for Resource {
    fn default() -> Self {
        Resource {
            capacity: 0.0,
            item_consumptions: Vec::new(),
            penalize: false,
            penalty: 0.0,
            tolerance: -1.0,
        }
    }
}

/// Default tolerance of a resource with the given capacity.
pub fn compute_resource_tolerance(capacity: f64) -> f64 {
    if capacity != 0.0 {
        capacity.abs() * 1e-9
    } else {
        1e-9
    }
}

/// Consumption of the `copy`-th (0-indexed) unit of an item type.
pub fn schedule_consumption(schedule: &[f64], copy: ItemPos) -> f64 {
    if schedule.is_empty() {
        return 0.0;
    }
    if copy >= 0 && (copy as usize) < schedule.len() {
        schedule[copy as usize]
    } else {
        *schedule.last().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_tokens_round_trip() {
        for token in ["non-exact", "NonExact"] {
            assert_eq!(CutType::from_str(token).unwrap(), CutType::NonExact);
        }
        assert_eq!(CutType::NonExact.to_string(), "NonExact");
        assert_eq!(
            CutOrientation::from_str("horizontal").unwrap(),
            CutOrientation::Horizontal
        );
        assert_eq!(TrimType::from_str("s").unwrap(), TrimType::Soft);
        assert_eq!(TrimType::from_str("0").unwrap(), TrimType::Hard);
        assert_eq!(
            Objective::from_str("bin-packing").unwrap(),
            Objective::BinPacking
        );
        assert_eq!(Objective::from_str("BPP").unwrap(), Objective::BinPacking);
        assert_eq!(
            Objective::from_str("variable-sized-bin-packing-with-leftovers").unwrap(),
            Objective::VariableSizedBinPackingWithLeftovers
        );
        assert_eq!(
            Objective::from_str("VBPPL").unwrap(),
            Objective::VariableSizedBinPackingWithLeftovers
        );
        assert!(Objective::from_str("nope").is_err());
    }

    #[test]
    fn rectangle_geometry() {
        let r = Rectangle::new(3, 4);
        assert_eq!(r.area(), 12);
        assert!(rect_intersection(
            Coord { x: 0, y: 0 },
            r,
            Coord { x: 2, y: 2 },
            Rectangle::new(2, 2)
        ));
        assert!(!rect_intersection(
            Coord { x: 0, y: 0 },
            r,
            Coord { x: 3, y: 0 },
            Rectangle::new(1, 1)
        ));
    }

    #[test]
    fn powers_of_two() {
        assert_eq!(largest_power_of_two_lesser_or_equal(7.0), 4.0);
        assert_eq!(smallest_power_of_two_greater_or_equal(7.0), 8.0);
        assert_eq!(largest_power_of_two_lesser_or_equal(0.0), 1.0);
        assert_eq!(smallest_power_of_two_greater_or_equal(-2.0), 1.0);
    }

    #[test]
    fn resource_schedule_repeats_last() {
        assert_eq!(schedule_consumption(&[], 3), 0.0);
        assert_eq!(schedule_consumption(&[2.0], 5), 2.0);
        assert_eq!(schedule_consumption(&[1.0, 3.0], 0), 1.0);
        assert_eq!(schedule_consumption(&[1.0, 3.0], 7), 3.0);
    }
}
