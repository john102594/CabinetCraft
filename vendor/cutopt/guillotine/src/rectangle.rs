//! Rectangle (`rectangle`) problem module: instance model, instance builder,
//! CSV/JSON readers and writers, and a placement-based solution.
//!
//! Port of `packingsolver/rectangle/{instance,instance_builder,solution,
//! solution_builder}.cpp` and the matching public headers, at upstream commit
//! `5a7de6c5`. The `rectangle` problem packs axis-aligned rectangles (items)
//! into 2D bins, with optional defects, resources, weights, groups,
//! eligibility and unloading constraints. Unlike `rectangleguillotine` it
//! imposes no guillotine cut structure: a solution is only a set of bins with
//! the bottom-left corner and orientation of every placed item, so there is
//! no guillotine node tree (`SolutionNode`) and no `add_node` here; see
//! upstream `rectangle/solution.hpp`.
//!
//! # Status of the port
//!
//! Ported (core):
//! - enums [`Direction`], [`LeftoverMode`], [`UnloadingConstraint`];
//! - geometry [`Point`], [`Rectangle`], [`rect_intersection`], and the
//!   leftover helpers [`leftover_value`] / [`staircase_leftover_value`]
//!   (both [`LeftoverValueType`]s, 2D);
//! - [`Group`], [`ItemType`], [`Defect`], [`FixedItem`], [`BinType`],
//!   [`SemiTrailerTruckData`] and [`Parameters`], reusing the crate's shared
//!   [`Resource`], [`Objective`], [`LeftoverValueType`] and scalar aliases;
//! - [`Instance`], with every computed attribute and getter of upstream;
//! - [`InstanceBuilder`], with the programmatic API, the CSV readers and the
//!   JSON reader, and the upstream `build` validations/derivations;
//! - [`Instance`] writers: `write_csv`, `write_json` and `write`;
//! - [`Solution`], [`SolutionBin`], [`SolutionItem`] and [`SolutionBuilder`]:
//!   bins and placements, upstream indicators and feasibility flags,
//!   certificate read/write and `to_json`, plus a [`Solution::check`]
//!   geometric/weight validation (upstream leaves the geometric checks to its
//!   algorithms; they are provided here for tests and validation).
//!
//! Not ported yet (all outside the core scope; upstream `rectangle` files):
//! - `optimize.cpp` / `optimize.hpp`: `optimize`, `OptimizeParameters`,
//!   `Output`, `DualFeasibleFunctionsParameters`, algorithm auto-selection
//!   (the Benders decomposition parameters are ported in
//!   [`crate::rectangle_benders`]);
//! - `dual_feasible_functions.cpp`: the DFF families and
//!   `DualFeasibleFunctionsCut`;
//! - `benders_decomposition.cpp`: the decomposition driver,
//!   `BendersDecompositionOutput`,
//!   `find_most_violated_dual_feasible_function_cut`,
//!   `find_incompatible_triplets`, the no-good cut machinery and the body of
//!   `lift_no_good_cut`. The data types and helpers which do not depend on the
//!   driver (`ResourceCut`, `threshold_schedule`,
//!   `BendersDecompositionParameters` and a `lift_no_good_cut` stub) are
//!   ported in [`crate::rectangle_benders`];
//! - `item_subset_incompatibility.cpp`: `IncompatibleTriplet` and the
//!   subset-incompatibility machinery;
//! - `reduction.cpp`, `post_process.cpp`, `block.cpp`, `instance_cache.hpp`,
//!   `normal_positions.cpp`, `instance_flipper.cpp`, `conservative_scales.cpp`,
//!   `algorithm_formatter.cpp`;
//! - the user feasibility callback (`rectangle::FeasibilityCallback`):
//!   [`Solution::feasible`] only accounts for the built-in constraints for
//!   now, while [`Solution::check`] covers the geometric/weight ones.
//!
//! [`InstanceBuilder::add_bin_type_from`] and
//! [`InstanceBuilder::add_item_type_from`] are the Rust adaptation of
//! `InstanceBuilder::add_bin_type_from_original_instance` and
//! `InstanceBuilder::add_item_type_from_original_instance`: they take the
//! original instance and the id mapping as arguments instead of caching the
//! original instance in the builder (the Rust `InstanceBuilder` has no
//! `original_instance_` field). They are the sub-instance builders used by
//! reduction, column generation, the sequential algorithms and the Benders
//! decomposition.
//!
//! Fidelity notes (deliberate deviations, all behaviour-preserving):
//! - [`crate::types::ItemPos`] is `i64` in this crate while upstream is
//!   `int32_t`; all arithmetic here is `i64`.
//! - `Instance::format` returns a `String` instead of writing to a stream, and
//!   the ratios of `Solution::format` are printed as `value/max` (upstream's
//!   `optimizationtools::Ratio` also prints a percentage); the CSV writer
//!   prints `f64`s with Rust's shortest round-trip representation instead of
//!   the C++ default 6-significant-digit output; divisions by zero in the
//!   `*_load`/`mean_*` getters return `0` instead of producing NaN/infinity;
//!   `Instance::write` takes a single path and defaults to CSV like upstream
//!   (use `write_with_format`/`write_json` for JSON).
//! - The upstream `Instance` JSON writer/reader does not serialize `fixed
//!   items` nor the semi-trailer-truck data; that format is mirrored as-is,
//!   so a JSON round-trip drops those (the CSV writer does not write them
//!   either, matching upstream).
//! - `add_fixed_item` is an extension: upstream only fills `fixed_items`
//!   through reduction internals and exposes no builder method for it.

use std::collections::HashSet;
use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde_json::{json, Map, Value};

use crate::csv_table::{parse_bool, parse_length, parse_profit, Table};
use crate::error::{Error, Result};
use crate::leftover::leftover_value as leftover_value_2d;
use crate::types::{
    equal_profit, strictly_greater_profit, strictly_greater_resource, strictly_greater_weight,
    strictly_lesser_cost,
};

pub use crate::types::{
    compute_resource_tolerance, schedule_consumption, Area, BinPos, BinTypeId, DefectId,
    EligibilityId, GroupId, ItemPos, ItemResourceConsumption, ItemTypeId, LeftoverValueType,
    Length, Objective, Profit, Resource, ResourceId, StackId, Volume, Weight,
};

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Enums //////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Direction of a cut, of an unloading movement or of a leftover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    X,
    Y,
    Any,
}

impl FromStr for Direction {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "x" | "X" => Ok(Direction::X),
            "y" | "Y" => Ok(Direction::Y),
            "any" | "Any" => Ok(Direction::Any),
            _ => Err(Error::invalid(format!("unrecognized direction \"{}\"", s))),
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Direction::X => "X",
            Direction::Y => "Y",
            Direction::Any => "Any",
        })
    }
}

/// Shape of the leftover of a bin, for the objectives valuing leftovers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LeftoverMode {
    /// L-shape between the top-right corner of the bin and the used box.
    #[default]
    Area,
    /// Rectangle `[x_max, bin_width] x [0, bin_height]`; forces `Direction::X`.
    X,
    /// Rectangle `[0, bin_width] x [y_max, bin_height]`; forces `Direction::Y`.
    Y,
    /// Like `Area`, but the L-shape is cut into two rectangles along the best
    /// of the two cuts at `x_max` and at `y_max`.
    AreaCut,
    /// Bin minus the union of the rectangles between the bottom-left corner of
    /// the bin and the top-right corner of each item (a staircase).
    Staircase,
}

impl FromStr for LeftoverMode {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "area" | "Area" => Ok(LeftoverMode::Area),
            "x" | "X" => Ok(LeftoverMode::X),
            "y" | "Y" => Ok(LeftoverMode::Y),
            "area-cut" | "AreaCut" => Ok(LeftoverMode::AreaCut),
            "staircase" | "Staircase" => Ok(LeftoverMode::Staircase),
            _ => Err(Error::invalid(format!(
                "unrecognized leftover mode \"{}\"",
                s
            ))),
        }
    }
}

impl fmt::Display for LeftoverMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LeftoverMode::Area => "Area",
            LeftoverMode::X => "X",
            LeftoverMode::Y => "Y",
            LeftoverMode::AreaCut => "AreaCut",
            LeftoverMode::Staircase => "Staircase",
        })
    }
}

/// Unloading constraint of an instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UnloadingConstraint {
    #[default]
    None,
    OnlyXMovements,
    OnlyYMovements,
    IncreasingX,
    IncreasingY,
}

impl FromStr for UnloadingConstraint {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "none" | "NONE" | "None" => Ok(UnloadingConstraint::None),
            "only-x-movements" | "ONLY_X_MOVEMENTS" | "OnlyXMovements" => {
                Ok(UnloadingConstraint::OnlyXMovements)
            }
            "only-y-movements" | "ONLY_Y_MOVEMENTS" | "OnlyYMovements" => {
                Ok(UnloadingConstraint::OnlyYMovements)
            }
            "increasing-x" | "INCREASING_X" | "IncreasingX" => Ok(UnloadingConstraint::IncreasingX),
            "increasing-y" | "INCREASING_Y" | "IncreasingY" => Ok(UnloadingConstraint::IncreasingY),
            _ => Err(Error::invalid(format!(
                "unrecognized unloading constraint \"{}\"",
                s
            ))),
        }
    }
}

impl fmt::Display for UnloadingConstraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UnloadingConstraint::None => "None",
            UnloadingConstraint::OnlyXMovements => "OnlyXMovements",
            UnloadingConstraint::OnlyYMovements => "OnlyYMovements",
            UnloadingConstraint::IncreasingX => "IncreasingX",
            UnloadingConstraint::IncreasingY => "IncreasingY",
        })
    }
}

////////////////////////////////////////////////////////////////////////////////
///////////////////////////// Geometry and leftovers ///////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// A point (coordinates of the bottom-left corner of an item, typically).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: Length,
    pub y: Length,
}

impl Point {
    pub fn new(x: Length, y: Length) -> Self {
        Point { x, y }
    }
}

impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.x, self.y)
    }
}

/// Dimensions of an item type or of a bin type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rectangle {
    pub x: Length,
    pub y: Length,
}

impl Rectangle {
    pub fn new(x: Length, y: Length) -> Self {
        Rectangle { x, y }
    }

    /// Area of the rectangle.
    pub fn area(&self) -> Area {
        self.x * self.y
    }

    /// Length of the largest side.
    pub fn max(&self) -> Length {
        self.x.max(self.y)
    }

    /// Length of the smallest side.
    pub fn min(&self) -> Length {
        self.x.min(self.y)
    }
}

impl fmt::Display for Rectangle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.x, self.y)
    }
}

/// Return `true` iff two axis-aligned rectangles (corner + dimensions)
/// intersect with a positive area.
pub fn rect_intersection(p1: Point, r1: Rectangle, p2: Point, r2: Rectangle) -> bool {
    rect_intersection_bounds(
        p1.x,
        p1.x + r1.x,
        p1.y,
        p1.y + r1.y,
        p2.x,
        p2.x + r2.x,
        p2.y,
        p2.y + r2.y,
    )
}

/// Same as [`rect_intersection`], from the bounds of both rectangles.
#[allow(clippy::too_many_arguments)]
pub fn rect_intersection_bounds(
    x1: Length,
    x2: Length,
    y1: Length,
    y2: Length,
    x3: Length,
    x4: Length,
    y3: Length,
    y4: Length,
) -> bool {
    x2 > x3 && x4 > x1 && y2 > y3 && y4 > y1
}

/// Value of the leftover of a bin of dimensions `bin_x` x `bin_y` whose items
/// are in `[0, x_max] x [0, y_max]`, for a leftover value type and a leftover
/// mode (see upstream `rectangle::leftover_value`).
pub fn leftover_value(
    leftover_value_type: LeftoverValueType,
    leftover_mode: LeftoverMode,
    bin_x: Length,
    bin_y: Length,
    x_max: Length,
    y_max: Length,
) -> f64 {
    let bin = [bin_x as f64, bin_y as f64];
    let mut used = [x_max as f64, y_max as f64];
    match leftover_mode {
        LeftoverMode::Area | LeftoverMode::AreaCut | LeftoverMode::Staircase => {}
        LeftoverMode::X => used[1] = bin_y as f64,
        LeftoverMode::Y => used[0] = bin_x as f64,
    }
    leftover_value_2d(
        leftover_value_type,
        bin,
        used,
        leftover_mode == LeftoverMode::AreaCut,
    )
}

/// Area of the union of the rectangles `[0, x] x [0, y]` of the extents given.
///
/// Two-dimensional counterpart of upstream
/// `CornerBoxesUnionVolume<2>::compute`.
fn corner_boxes_union_area(extents: &[[f64; 2]]) -> f64 {
    if extents.is_empty() {
        return 0.0;
    }
    let mut sorted = extents.to_vec();
    sorted.sort_by(|extent_1, extent_2| extent_2[1].total_cmp(&extent_1[1]));

    let mut area = 0.0;
    let mut max_x: f64 = 0.0;
    for pos in 0..sorted.len() {
        max_x = max_x.max(sorted[pos][0]);
        let next_y = if pos + 1 < sorted.len() {
            sorted[pos + 1][1]
        } else {
            0.0
        };
        let height = sorted[pos][1] - next_y;
        if height > 0.0 {
            area += max_x * height;
        }
    }
    area
}

/// Area of the staircase leftover shrunk by `t` on every side.
fn shrunk_staircase_leftover(bin: [f64; 2], extents: &[[f64; 2]], t: f64) -> f64 {
    let mut shrunk_bin = [0.0; 2];
    let mut bin_area = 1.0;
    for i in 0..2 {
        shrunk_bin[i] = (bin[i] - 2.0 * t).max(0.0);
        bin_area *= shrunk_bin[i];
    }
    let clipped: Vec<[f64; 2]> = extents
        .iter()
        .map(|extent| {
            [
                shrunk_bin[0].min(extent[0].max(0.0)),
                shrunk_bin[1].min(extent[1].max(0.0)),
            ]
        })
        .collect();
    (bin_area - corner_boxes_union_area(&clipped)).max(0.0)
}

/// Value of the staircase leftover of a bin: the bin minus the union of the
/// rectangles `[0, x] x [0, y]` of the extents given (see upstream
/// `rectangle::staircase_leftover_value`).
pub fn staircase_leftover_value(
    leftover_value_type: LeftoverValueType,
    bin_x: Length,
    bin_y: Length,
    extents: &[[Length; 2]],
) -> f64 {
    let bin = [bin_x as f64, bin_y as f64];
    let extents: Vec<[f64; 2]> = extents
        .iter()
        .map(|extent| [extent[0] as f64, extent[1] as f64])
        .collect();

    if leftover_value_type == LeftoverValueType::SquaredArea {
        let area = shrunk_staircase_leftover(bin, &extents, 0.0);
        return area * area;
    }

    let t_max = (bin[0] / 2.0).min(bin[1] / 2.0);
    if t_max <= 0.0 {
        return 0.0;
    }

    let mut breakpoints = vec![0.0, t_max];
    for extent in &extents {
        for i in 0..2 {
            let t = (bin[i] - extent[i]) / 2.0;
            if t > 0.0 && t < t_max {
                breakpoints.push(t);
            }
        }
    }
    breakpoints.sort_by(|a, b| a.total_cmp(b));
    breakpoints.dedup();

    // Simpson's rule on each interval (exact: the integrand is polynomial).
    let mut value = 0.0;
    let mut previous = shrunk_staircase_leftover(bin, &extents, breakpoints[0]);
    for window in breakpoints.windows(2) {
        let t1 = window[0];
        let t2 = window[1];
        let next = shrunk_staircase_leftover(bin, &extents, t2);
        value += (t2 - t1) / 6.0
            * (previous + 4.0 * shrunk_staircase_leftover(bin, &extents, (t1 + t2) / 2.0) + next);
        previous = next;
    }
    value
}

/// Return `true` iff a leftover value is strictly greater than another one.
///
/// With [`LeftoverValueType::SquaredArea`] the values only depend on integer
/// lengths, so they are compared without tolerance; with
/// [`LeftoverValueType::Depth`] they are compared with a relative tolerance.
pub fn strictly_greater_leftover_value(
    leftover_value_type: LeftoverValueType,
    value_1: f64,
    value_2: f64,
) -> bool {
    if leftover_value_type == LeftoverValueType::SquaredArea {
        value_1 > value_2
    } else {
        strictly_greater_profit(value_1, value_2)
    }
}

/// Union of rectangles `[0, x] x [0, y]`, used to compute staircase leftover
/// values (port of upstream `Staircase2D`).
#[derive(Clone, Debug, Default)]
pub struct Staircase2D {
    /// Non-dominated extents, by decreasing `x` and therefore increasing `y`.
    extents: Vec<[Length; 2]>,
    /// Area of the union of the rectangles.
    area: Area,
}

impl Staircase2D {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a rectangle `[0, x] x [0, y]`.
    pub fn add(&mut self, x: Length, y: Length) {
        for extent in &self.extents {
            if extent[0] >= x && extent[1] >= y {
                return;
            }
        }

        let mut extents = Vec::with_capacity(self.extents.len() + 1);
        let mut inserted = false;
        for extent in &self.extents {
            if extent[0] <= x && extent[1] <= y {
                continue;
            }
            if !inserted && extent[0] < x {
                extents.push([x, y]);
                inserted = true;
            }
            extents.push(*extent);
        }
        if !inserted {
            extents.push([x, y]);
        }
        self.extents = extents;

        self.area = 0;
        for pos in 0..self.extents.len() {
            let next_x = if pos + 1 < self.extents.len() {
                self.extents[pos + 1][0]
            } else {
                0
            };
            self.area += (self.extents[pos][0] - next_x) * self.extents[pos][1];
        }
    }

    /// Area of the union of the rectangles.
    pub fn area(&self) -> Area {
        self.area
    }

    /// Non-dominated extents, by decreasing `x`.
    pub fn extents(&self) -> &[[Length; 2]] {
        &self.extents
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////// Item type, bin type, defect, resource ///////////////////
////////////////////////////////////////////////////////////////////////////////

/// Group of item types (item types of a group are delivered together).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// Item types belonging to this group.
    pub item_types: Vec<ItemTypeId>,
    /// Number of items.
    pub number_of_items: ItemPos,
}

/// Item type of a `rectangle` instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemType {
    /// Dimensions of the item type.
    pub rect: Rectangle,
    /// Profit of the item type.
    pub profit: Profit,
    /// Number of copies of the item type.
    pub copies: ItemPos,
    /// Minimum number of copies to pack, resolved by `build`.
    pub copies_min: ItemPos,
    /// Group of the item type, for the unloading constraint.
    pub group_id: GroupId,
    /// Whether the item cannot be rotated.
    pub oriented: bool,
    /// Weight of the item type.
    pub weight: Weight,
    /// Eligibility of the item type (`-1`: any bin type).
    pub eligibility_id: EligibilityId,

    // Computed attributes.
    /// Number of fixed copies of the item type (pre-placed in bin types).
    pub copies_fixed: ItemPos,
    /// For each bin type, the resources this item type consumes.
    pub resources: Vec<Vec<ItemResourceConsumption>>,
}

impl Default for ItemType {
    fn default() -> Self {
        ItemType {
            rect: Rectangle::default(),
            profit: 0.0,
            copies: 1,
            copies_min: -1,
            group_id: 0,
            oriented: false,
            weight: 0.0,
            eligibility_id: -1,
            copies_fixed: 0,
            resources: Vec::new(),
        }
    }
}

impl ItemType {
    /// Width of the item depending on its orientation.
    pub fn x(&self, rotate: bool) -> Length {
        if rotate {
            self.rect.y
        } else {
            self.rect.x
        }
    }

    /// Height of the item depending on its orientation.
    pub fn y(&self, rotate: bool) -> Length {
        if rotate {
            self.rect.x
        } else {
            self.rect.y
        }
    }

    /// Area of the item type.
    pub fn area(&self) -> Area {
        self.rect.area()
    }

    /// Space occupied by the item type.
    pub fn space(&self) -> Area {
        self.area()
    }
}

impl fmt::Display for ItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "x {} y {} profit {} copies {} group_id {} oriented {}",
            self.rect.x, self.rect.y, self.profit, self.copies, self.group_id, self.oriented as i32
        )
    }
}

/// Defect (forbidden rectangle) of a bin type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Defect {
    /// Bin type of the defect.
    pub bin_type_id: BinTypeId,
    /// Position of the defect.
    pub pos: Point,
    /// Dimensions of the defect.
    pub rect: Rectangle,
}

impl Defect {
    pub fn x_start(&self) -> Length {
        self.pos.x
    }

    pub fn x_end(&self) -> Length {
        self.pos.x + self.rect.x
    }

    pub fn y_start(&self) -> Length {
        self.pos.y
    }

    pub fn y_end(&self) -> Length {
        self.pos.y + self.rect.y
    }
}

impl fmt::Display for Defect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "bin_type_id {} pos {} rect {}",
            self.bin_type_id, self.pos, self.rect
        )
    }
}

/// Item pre-placed in every bin of a bin type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedItem {
    /// Item type.
    pub item_type_id: ItemTypeId,
    /// Position of the bottom-left corner of the item.
    pub bl_corner: Point,
    /// Whether the item is rotated or not.
    pub rotate: bool,
}

/// Semi-trailer truck data of a bin type (see upstream
/// `algorithms/truck.hpp`). A bin type which is not a semi-trailer truck needs
/// no truck data: [`Self::compute_axle_weights`] returns `(0, 0)` without
/// looking at any other field.
#[derive(Clone, Debug, PartialEq)]
pub struct SemiTrailerTruckData {
    /// Whether the bin is a semi-trailer truck.
    pub is: bool,
    /// Weight of the tractor.
    pub tractor_weight: Weight,
    /// Distance between the front and middle axles of the tractor.
    pub front_axle_middle_axle_distance: Length,
    /// Distance between the front axle and the center of gravity of the tractor.
    pub front_axle_tractor_gravity_center_distance: Length,
    /// Distance between the front axle and the harness of the tractor.
    pub front_axle_harness_distance: Length,
    /// Weight of the empty trailer.
    pub empty_trailer_weight: Weight,
    /// Distance between the harness and the rear axle of the trailer.
    pub harness_rear_axle_distance: Length,
    /// Distance between the center of gravity of the trailer and the rear axle.
    pub trailer_gravity_center_rear_axle_distance: Length,
    /// Distance between the start of the trailer and the harness.
    pub trailer_start_harness_distance: Length,
    /// Maximum weight on the rear axle of the trailer.
    pub rear_axle_maximum_weight: Weight,
    /// Maximum weight on the middle axle of the trailer.
    pub middle_axle_maximum_weight: Weight,
}

impl Default for SemiTrailerTruckData {
    fn default() -> Self {
        SemiTrailerTruckData {
            is: false,
            tractor_weight: 0.0,
            front_axle_middle_axle_distance: 0,
            front_axle_tractor_gravity_center_distance: 0,
            front_axle_harness_distance: 0,
            empty_trailer_weight: 0.0,
            harness_rear_axle_distance: 0,
            trailer_gravity_center_rear_axle_distance: 0,
            trailer_start_harness_distance: 0,
            rear_axle_maximum_weight: f64::INFINITY,
            middle_axle_maximum_weight: f64::INFINITY,
        }
    }
}

impl SemiTrailerTruckData {
    /// Compute the (middle axle, rear axle) weights for a total weight and a
    /// weight-weighted sum of the x coordinates of the items.
    pub fn compute_axle_weights(&self, weight_weighted_sum: f64, weight: f64) -> (Weight, Weight) {
        if !self.is {
            return (0.0, 0.0);
        }
        let stacks_gravity_center_trailer_start_distance = weight_weighted_sum / weight;
        let stacks_gravity_center_rear_axle_distance = self.trailer_start_harness_distance as f64
            + self.harness_rear_axle_distance as f64
            - stacks_gravity_center_trailer_start_distance;
        let harness_weight = (weight * stacks_gravity_center_rear_axle_distance
            + self.empty_trailer_weight * self.trailer_gravity_center_rear_axle_distance as f64)
            / self.harness_rear_axle_distance as f64;
        let rear_axle_weight = weight + self.empty_trailer_weight - harness_weight;
        let middle_axle_weight = (self.tractor_weight
            * self.front_axle_tractor_gravity_center_distance as f64
            + harness_weight * self.front_axle_harness_distance as f64)
            / self.front_axle_middle_axle_distance as f64;
        (middle_axle_weight, rear_axle_weight)
    }

    /// Check that the provided truck data is consistent.
    pub fn check(&self) -> Result<()> {
        if !self.is {
            return Ok(());
        }
        if self.harness_rear_axle_distance <= 0 {
            return Err(Error::invalid(
                "a semi-trailer truck bin type must have a strictly positive \
                 'harness_rear_axle_distance'.",
            ));
        }
        if self.front_axle_middle_axle_distance <= 0 {
            return Err(Error::invalid(
                "a semi-trailer truck bin type must have a strictly positive \
                 'front_axle_middle_axle_distance'.",
            ));
        }
        Ok(())
    }

    /// Read a column of a bin-types CSV row into the truck data (unknown
    /// columns are ignored, matching upstream `SemiTrailerTruckData::read`).
    pub fn read(&mut self, label: &str, value: &str) -> Result<()> {
        match label {
            "IS_SEMI_TRAILER_TRUCK" => self.is = parse_truck_integer(value, label)? != 0,
            "TRACTOR_WEIGHT" => self.tractor_weight = parse_truck_double(value, label)?,
            "FRONT_AXLE_MIDDLE_AXLE_DISTANCE" => {
                self.front_axle_middle_axle_distance = parse_truck_integer(value, label)?
            }
            "FRONT_AXLE_TRACTOR_GRAVITY_CENTER_DISTANCE" => {
                self.front_axle_tractor_gravity_center_distance = parse_truck_integer(value, label)?
            }
            "FRONT_AXLE_HARNESS_DISTANCE" => {
                self.front_axle_harness_distance = parse_truck_integer(value, label)?
            }
            "EMPTY_TRAILER_WEIGHT" => self.empty_trailer_weight = parse_truck_double(value, label)?,
            "HARNESS_REAR_AXLE_DISTANCE" => {
                self.harness_rear_axle_distance = parse_truck_integer(value, label)?
            }
            "TRAILER_GRAVITY_CENTER_REAR_AXLE_DISTANCE" => {
                self.trailer_gravity_center_rear_axle_distance = parse_truck_integer(value, label)?
            }
            "TRAILER_START_HARNESS_DISTANCE" => {
                self.trailer_start_harness_distance = parse_truck_integer(value, label)?
            }
            "REAR_AXLE_MAXIMUM_WEIGHT" => {
                self.rear_axle_maximum_weight = parse_truck_double(value, label)?
            }
            "MIDDLE_AXLE_MAXIMUM_WEIGHT" => {
                self.middle_axle_maximum_weight = parse_truck_double(value, label)?
            }
            _ => {}
        }
        Ok(())
    }
}

fn parse_truck_integer(value: &str, label: &str) -> Result<i64> {
    value.trim().parse::<i64>().or_else(|_| {
        value
            .trim()
            .parse::<f64>()
            .map(|number| number as i64)
            .map_err(|_| {
                Error::invalid(format!(
                    "invalid value \"{}\" for column \"{}\" of a bin type",
                    value, label
                ))
            })
    })
}

fn parse_truck_double(value: &str, label: &str) -> Result<f64> {
    value.trim().parse::<f64>().map_err(|_| {
        Error::invalid(format!(
            "invalid value \"{}\" for column \"{}\" of a bin type",
            value, label
        ))
    })
}

/// Bin type of a `rectangle` instance.
#[derive(Clone, Debug, PartialEq)]
pub struct BinType {
    /// Dimensions of the bin type.
    pub rect: Rectangle,
    /// Cost of the bin type.
    pub cost: Profit,
    /// Cost of each pattern cut from this bin type (`0`: not supported yet by
    /// this problem type, matching upstream).
    pub pattern_cost: Profit,
    /// Maximum number of copies of the bin type (`-1`: as many as items).
    pub copies: BinPos,
    /// Minimum number of copies to use of the bin type.
    pub copies_min: BinPos,
    /// Maximum weight.
    pub maximum_weight: Weight,
    /// Semi-trailer truck data.
    pub semi_trailer_truck_data: SemiTrailerTruckData,
    /// Eligibility ids.
    pub eligibility_ids: Vec<EligibilityId>,
    /// Defects of the bin type.
    pub defects: Vec<Defect>,
    /// Fixed items pre-placed in every bin of this type.
    pub fixed_items: Vec<FixedItem>,
    /// Resources of the bin type (a resource's id is its index in this vector).
    pub resources: Vec<Resource>,

    // Computed attributes.
    /// Item type ids which are eligible for this bin type.
    pub item_type_ids: Vec<ItemTypeId>,
}

impl Default for BinType {
    fn default() -> Self {
        BinType {
            rect: Rectangle::default(),
            cost: 0.0,
            pattern_cost: 0.0,
            copies: 1,
            copies_min: 0,
            maximum_weight: f64::INFINITY,
            semi_trailer_truck_data: SemiTrailerTruckData::default(),
            eligibility_ids: Vec::new(),
            defects: Vec::new(),
            fixed_items: Vec::new(),
            resources: Vec::new(),
            item_type_ids: Vec::new(),
        }
    }
}

impl BinType {
    /// Create a bin type with the given dimensions and upstream defaults.
    pub fn new(x: Length, y: Length) -> Self {
        BinType {
            rect: Rectangle::new(x, y),
            cost: (x * y) as Profit,
            ..BinType::default()
        }
    }

    /// Area of the bin type.
    pub fn area(&self) -> Area {
        self.rect.x * self.rect.y
    }

    /// Space of the bin type.
    pub fn space(&self) -> Area {
        self.area()
    }

    /// Number of resources of the bin type.
    pub fn number_of_resources(&self) -> ResourceId {
        self.resources.len() as ResourceId
    }

    /// A resource of the bin type.
    pub fn resource(&self, resource_id: ResourceId) -> &Resource {
        &self.resources[resource_id as usize]
    }
}

impl fmt::Display for BinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "x {} y {} copies {}",
            self.rect.x, self.rect.y, self.copies
        )
    }
}

/// Parameters of a `rectangle` instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameters {
    /// Unloading constraint.
    pub unloading_constraint: UnloadingConstraint,
    /// Minimum spacing between two items of a bin (for example the thickness
    /// of the cuts). There is no spacing between the items and the borders of
    /// the bin, nor between the items and the defects.
    pub item_item_minimum_spacing: Length,
    /// How the leftover value is defined for `BinPackingWithLeftovers`.
    pub leftover_mode: LeftoverMode,
    /// How the value of the leftover of a bin is computed.
    pub leftover_value_type: LeftoverValueType,
    /// For `BinPackingWithLeftovers`, also compare the solutions on the sum of
    /// the leftover values of all the bins.
    pub leftover_all_bins: bool,
    /// `true` iff the weight constraint must be checked for the items
    /// belonging to this group (padded with `true` by the builder).
    pub check_weight_constraints: Vec<bool>,
    /// Absolute tolerance for bin weight comparisons, computed by `build`.
    pub weight_tolerance: Weight,
}

impl Default for Parameters {
    fn default() -> Self {
        Parameters {
            unloading_constraint: UnloadingConstraint::None,
            item_item_minimum_spacing: 0,
            leftover_mode: LeftoverMode::Area,
            leftover_value_type: LeftoverValueType::SquaredArea,
            leftover_all_bins: true,
            check_weight_constraints: Vec::new(),
            weight_tolerance: 0.0,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
////////////////////////////////// Instance ////////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Built instance of the `rectangle` problem.
#[derive(Clone, Debug)]
pub struct Instance {
    pub(crate) objective: Objective,
    pub(crate) knapsack_goal: Profit,
    pub(crate) knapsack_cutoff: Profit,
    pub(crate) parameters: Parameters,
    pub(crate) bin_types: Vec<BinType>,
    pub(crate) item_types: Vec<ItemType>,

    // Attributes computed by `InstanceBuilder::build`.
    pub(crate) bin_type_ids: Vec<BinTypeId>,
    pub(crate) previous_bins_area: Vec<Area>,
    pub(crate) bin_area: Volume,
    pub(crate) total_bin_width: Length,
    pub(crate) total_bin_height: Length,
    pub(crate) bin_weight: Weight,
    pub(crate) largest_bin_cost: Profit,
    pub(crate) number_of_defects: DefectId,
    pub(crate) number_of_items: ItemPos,
    pub(crate) groups: Vec<Group>,
    pub(crate) item_area: Area,
    pub(crate) total_item_width: Length,
    pub(crate) total_item_height: Length,
    pub(crate) smallest_item_width: Length,
    pub(crate) smallest_item_height: Length,
    pub(crate) item_weight: Weight,
    pub(crate) item_profit: Profit,
    pub(crate) largest_item_profit: Profit,
    pub(crate) largest_efficiency_item_type_id: ItemTypeId,
    pub(crate) largest_item_copies: ItemPos,
    pub(crate) all_item_types_infinite_copies: bool,
    pub(crate) leftover_value_factor: f64,
}

impl Default for Instance {
    fn default() -> Self {
        Instance {
            objective: Objective::BinPacking,
            knapsack_goal: f64::INFINITY,
            knapsack_cutoff: f64::NEG_INFINITY,
            parameters: Parameters::default(),
            bin_types: Vec::new(),
            item_types: Vec::new(),
            bin_type_ids: Vec::new(),
            previous_bins_area: Vec::new(),
            bin_area: 0,
            total_bin_width: 0,
            total_bin_height: 0,
            bin_weight: 0.0,
            largest_bin_cost: 0.0,
            number_of_defects: 0,
            number_of_items: 0,
            groups: Vec::new(),
            item_area: 0,
            total_item_width: 0,
            total_item_height: 0,
            smallest_item_width: 0,
            smallest_item_height: 0,
            item_weight: 0.0,
            item_profit: 0.0,
            largest_item_profit: 0.0,
            largest_efficiency_item_type_id: -1,
            largest_item_copies: 0,
            all_item_types_infinite_copies: false,
            leftover_value_factor: 0.0,
        }
    }
}

impl Instance {
    // Parameters.

    /// Get the objective of the problem.
    pub fn objective(&self) -> Objective {
        self.objective
    }

    /// Get the knapsack goal.
    pub fn knapsack_goal(&self) -> Profit {
        self.knapsack_goal
    }

    /// Get the knapsack cutoff.
    pub fn knapsack_cutoff(&self) -> Profit {
        self.knapsack_cutoff
    }

    /// Get parameters.
    pub fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// Get the unloading constraint.
    pub fn unloading_constraint(&self) -> UnloadingConstraint {
        self.parameters.unloading_constraint
    }

    /// Get the minimum spacing between two items of a bin.
    pub fn item_item_minimum_spacing(&self) -> Length {
        self.parameters.item_item_minimum_spacing
    }

    /// Return `true` iff the weight constraint must be checked for the items
    /// belonging to `group_id` (groups past the end of the vector are checked,
    /// as upstream).
    pub fn check_weight_constraints(&self, group_id: GroupId) -> bool {
        if group_id < 0 || group_id >= self.parameters.check_weight_constraints.len() as GroupId {
            return true;
        }
        self.parameters.check_weight_constraints[group_id as usize]
    }

    /// Get the absolute tolerance for bin weight comparisons.
    pub fn weight_tolerance(&self) -> Weight {
        self.parameters.weight_tolerance
    }

    /// Get the factor which converts a leftover value into a space.
    pub fn leftover_value_factor(&self) -> f64 {
        self.leftover_value_factor
    }

    /// Get the refund of a leftover of a bin.
    pub fn leftover_refund(&self, bin_type_id: BinTypeId, leftover_value: f64) -> Profit {
        let bin_type = self.bin_type(bin_type_id);
        let space = bin_type.area() as f64;
        bin_type.cost / space * self.leftover_value_factor * leftover_value
    }

    // Bin types.

    /// Get the number of bin types.
    pub fn number_of_bin_types(&self) -> BinTypeId {
        self.bin_types.len() as BinTypeId
    }

    /// Get a bin type.
    pub fn bin_type(&self, bin_type_id: BinTypeId) -> &BinType {
        &self.bin_types[bin_type_id as usize]
    }

    /// Get the number of bins (bin types weighted by their number of copies).
    pub fn number_of_bins(&self) -> BinPos {
        self.bin_type_ids.len() as BinPos
    }

    /// Get the id of a bin at a given position.
    pub fn bin_type_id(&self, bin_pos: BinPos) -> BinTypeId {
        self.bin_type_ids[bin_pos as usize]
    }

    /// Get the total area of the bins.
    pub fn bin_area(&self) -> Area {
        self.bin_area
    }

    /// Get the total width of the bins (weighted by copies).
    pub fn total_bin_width(&self) -> Length {
        self.total_bin_width
    }

    /// Get the total height of the bins (weighted by copies).
    pub fn total_bin_height(&self) -> Length {
        self.total_bin_height
    }

    /// Get the total weight of the bins.
    pub fn bin_weight(&self) -> Weight {
        self.bin_weight
    }

    /// Get the total area of the bins before bin `bin_pos`.
    pub fn previous_bin_area(&self, bin_pos: BinPos) -> Area {
        self.previous_bins_area[bin_pos as usize]
    }

    /// Get the largest cost of the bins.
    pub fn largest_bin_cost(&self) -> Profit {
        self.largest_bin_cost
    }

    /// Get the number of defects.
    pub fn number_of_defects(&self) -> DefectId {
        self.number_of_defects
    }

    // Item types.

    /// Get the number of item types.
    pub fn number_of_item_types(&self) -> ItemTypeId {
        self.item_types.len() as ItemTypeId
    }

    /// Get an item type.
    pub fn item_type(&self, item_type_id: ItemTypeId) -> &ItemType {
        &self.item_types[item_type_id as usize]
    }

    /// Get the number of items.
    pub fn number_of_items(&self) -> ItemPos {
        self.number_of_items
    }

    /// Get the number of groups.
    pub fn number_of_groups(&self) -> StackId {
        self.groups.len() as StackId
    }

    /// Get the size of a group (number of items).
    pub fn group_size(&self, group_id: GroupId) -> ItemPos {
        self.groups[group_id as usize].number_of_items
    }

    /// Get a group.
    pub fn group(&self, group_id: GroupId) -> &Group {
        &self.groups[group_id as usize]
    }

    /// Get the total area of the items.
    pub fn item_area(&self) -> Area {
        self.item_area
    }

    /// Get the total width of the items.
    pub fn total_item_width(&self) -> Length {
        self.total_item_width
    }

    /// Get the total height of the items.
    pub fn total_item_height(&self) -> Length {
        self.total_item_height
    }

    /// Get the smallest width of the items.
    pub fn smallest_item_width(&self) -> Length {
        self.smallest_item_width
    }

    /// Get the smallest height of the items.
    pub fn smallest_item_height(&self) -> Length {
        self.smallest_item_height
    }

    /// Get the mean area of the items.
    pub fn mean_area(&self) -> Area {
        if self.number_of_items == 0 {
            0
        } else {
            self.item_area / self.number_of_items
        }
    }

    /// Get the total weight of the items.
    pub fn item_weight(&self) -> Weight {
        self.item_weight
    }

    /// Get the total profit of the items.
    pub fn item_profit(&self) -> Profit {
        self.item_profit
    }

    /// Get the largest profit of the items.
    pub fn largest_item_profit(&self) -> Profit {
        self.largest_item_profit
    }

    /// Get the id of the item type with largest efficiency.
    pub fn largest_efficiency_item_type_id(&self) -> ItemTypeId {
        self.largest_efficiency_item_type_id
    }

    /// Get the largest number of copies of the items.
    pub fn largest_item_copies(&self) -> ItemPos {
        self.largest_item_copies
    }

    /// Return `true` iff all items have infinite copies.
    pub fn unbounded_knapsack(&self) -> bool {
        self.all_item_types_infinite_copies
    }

    /// Get the item types.
    pub fn item_types(&self) -> &[ItemType] {
        &self.item_types
    }

    /// Get the bin types.
    pub fn bin_types(&self) -> &[BinType] {
        &self.bin_types
    }

    // Feasibility helpers.

    /// Return `true` iff item type `item_type_id` fits (in either orientation,
    /// if allowed, and is eligible for) bin type `bin_type_id`.
    pub fn item_type_fits_bin_type(
        &self,
        item_type_id: ItemTypeId,
        bin_type_id: BinTypeId,
    ) -> bool {
        let item_type = self.item_type(item_type_id);
        let bin_type = self.bin_type(bin_type_id);
        let fits = (item_type.rect.x <= bin_type.rect.x && item_type.rect.y <= bin_type.rect.y)
            || (!item_type.oriented
                && item_type.rect.y <= bin_type.rect.x
                && item_type.rect.x <= bin_type.rect.y);
        if !fits {
            return false;
        }
        if item_type.eligibility_id != -1
            && !bin_type.eligibility_ids.contains(&item_type.eligibility_id)
        {
            return false;
        }
        true
    }

    /// Return `true` iff item type `item_type_id` fits in at least one bin
    /// type.
    pub fn fits_some_bin(&self, item_type_id: ItemTypeId) -> bool {
        (0..self.number_of_bin_types())
            .any(|bin_type_id| self.item_type_fits_bin_type(item_type_id, bin_type_id))
    }

    /// Return `true` iff every item type is oriented (cannot be rotated).
    pub fn all_item_types_oriented(&self) -> bool {
        self.item_types.iter().all(|item_type| item_type.oriented)
    }

    /// Return `true` iff the instance has a single bin type with a finite
    /// maximum weight (or finite axle maximum weights) and at least one item
    /// type with a nonzero weight.
    pub fn weight_matters(&self) -> bool {
        if self.number_of_bin_types() != 1 {
            return false;
        }
        let bin_type = self.bin_type(0);
        let axle_weights = bin_type.semi_trailer_truck_data.is
            && (bin_type
                .semi_trailer_truck_data
                .middle_axle_maximum_weight
                .is_finite()
                || bin_type
                    .semi_trailer_truck_data
                    .rear_axle_maximum_weight
                    .is_finite());
        if bin_type.maximum_weight == f64::INFINITY && !axle_weights {
            return false;
        }
        self.item_types
            .iter()
            .any(|item_type| item_type.weight != 0.0)
    }

    /// Return `true` iff the instance has a single bin type with at least one
    /// resource.
    pub fn resources_matter(&self) -> bool {
        self.number_of_bin_types() == 1 && self.bin_type(0).number_of_resources() > 0
    }

    // Export.

    /// Formatted output of the instance (mirrors upstream `Instance::format`).
    pub fn format(&self, verbosity_level: i32) -> String {
        let mut out = String::new();
        if verbosity_level >= 1 {
            let _ = writeln!(out, "Objective:             {}", self.objective());
            if self.objective() == Objective::BinPackingWithLeftovers {
                let _ = writeln!(
                    out,
                    "Leftover mode:         {}",
                    self.parameters().leftover_mode
                );
                let _ = writeln!(
                    out,
                    "Leftover value type:   {}",
                    self.parameters().leftover_value_type
                );
                let _ = writeln!(
                    out,
                    "Leftover all bins:     {}",
                    self.parameters().leftover_all_bins as i32
                );
            }
            let mean_width: f64 = if self.number_of_items() == 0 {
                0.0
            } else {
                self.total_item_width() as f64 / self.number_of_items() as f64
            };
            let mean_height: f64 = if self.number_of_items() == 0 {
                0.0
            } else {
                self.total_item_height() as f64 / self.number_of_items() as f64
            };
            let _ = writeln!(
                out,
                "Number of item types:  {}",
                self.number_of_item_types()
            );
            let _ = writeln!(out, "Number of items:       {}", self.number_of_items());
            let _ = writeln!(out, "Number of bin types:   {}", self.number_of_bin_types());
            let _ = writeln!(out, "Number of bins:        {}", self.number_of_bins());
            let _ = writeln!(out, "Number of groups:      {}", self.number_of_groups());
            let _ = writeln!(out, "Number of defects:     {}", self.number_of_defects());
            let _ = writeln!(
                out,
                "Unloading constraint:  {}",
                self.unloading_constraint()
            );
            let _ = writeln!(
                out,
                "Item-item min spacing: {}",
                self.item_item_minimum_spacing()
            );
            let _ = writeln!(out, "Total item area:       {}", self.item_area());
            let _ = writeln!(out, "Mean item width:       {}", mean_width);
            let _ = writeln!(out, "Mean item height:      {}", mean_height);
            let _ = writeln!(out, "Smallest item width:   {}", self.smallest_item_width());
            let _ = writeln!(
                out,
                "Smallest item height:  {}",
                self.smallest_item_height()
            );
            let _ = writeln!(out, "Total item profit:     {}", self.item_profit());
            let _ = writeln!(out, "Largest item profit:   {}", self.largest_item_profit());
            let _ = writeln!(out, "Total item weight:     {}", self.item_weight());
            let _ = writeln!(out, "Largest item copies:   {}", self.largest_item_copies());
            let _ = writeln!(out, "Total bin area:        {}", self.bin_area());
            let _ = writeln!(out, "Total bin weight:      {}", self.bin_weight());
            let _ = writeln!(out, "Largest bin cost:      {}", self.largest_bin_cost());
        }

        if verbosity_level >= 2 {
            out.push('\n');
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "Bin type", "Width", "Height", "Cost", "Copies", "Copies min", "Weight"
            );
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "--------", "-----", "------", "----", "------", "----------", "------"
            );
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                    bin_type_id,
                    bin_type.rect.x,
                    bin_type.rect.y,
                    bin_type.cost,
                    bin_type.copies,
                    bin_type.copies_min,
                    bin_type.maximum_weight
                );
            }

            out.push('\n');
            let _ = writeln!(out, "{:>12}{:>12}", "Bin type", "Eligibility");
            let _ = writeln!(out, "{:>12}{:>12}", "--------", "-----------");
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                for eligibility_id in &bin_type.eligibility_ids {
                    let _ = writeln!(out, "{:>12}{:>12}", bin_type_id, eligibility_id);
                }
            }

            if self.number_of_defects() > 0 {
                out.push('\n');
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                    "Defect", "Bin type", "X", "Y", "width", "Height"
                );
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                    "------", "--------", "-", "-", "-----", "------"
                );
                for bin_type_id in 0..self.number_of_bin_types() {
                    let bin_type = self.bin_type(bin_type_id);
                    for (defect_id, defect) in bin_type.defects.iter().enumerate() {
                        let _ = writeln!(
                            out,
                            "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                            defect_id,
                            defect.bin_type_id,
                            defect.pos.x,
                            defect.pos.y,
                            defect.rect.x,
                            defect.rect.y
                        );
                    }
                }
            }

            out.push('\n');
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "Item type",
                "Width",
                "Height",
                "Profit",
                "Copies",
                "Oriented",
                "Group id",
                "Weight",
                "Eligibility"
            );
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "---------",
                "-----",
                "------",
                "------",
                "------",
                "--------",
                "--------",
                "------",
                "-----------"
            );
            for item_type_id in 0..self.number_of_item_types() {
                let item_type = self.item_type(item_type_id);
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                    item_type_id,
                    item_type.rect.x,
                    item_type.rect.y,
                    item_type.profit,
                    item_type.copies,
                    item_type.oriented as i32,
                    item_type.group_id,
                    item_type.weight,
                    item_type.eligibility_id
                );
            }
        }
        out
    }

    /// JSON representation of the instance (mirrors upstream
    /// `Instance::write_json`).
    pub fn to_json(&self) -> Value {
        let mut root = Map::new();
        root.insert("objective".to_string(), json!(self.objective().to_string()));
        if self.knapsack_goal().is_finite() {
            root.insert("knapsack_goal".to_string(), json!(self.knapsack_goal()));
        }
        if self.knapsack_cutoff().is_finite() {
            root.insert("knapsack_cutoff".to_string(), json!(self.knapsack_cutoff()));
        }
        root.insert(
            "unloading_constraint".to_string(),
            json!(self.unloading_constraint().to_string()),
        );
        if self.item_item_minimum_spacing() != 0 {
            root.insert(
                "item_item_minimum_spacing".to_string(),
                json!(self.item_item_minimum_spacing()),
            );
        }
        root.insert(
            "leftover_mode".to_string(),
            json!(self.parameters().leftover_mode.to_string()),
        );
        root.insert(
            "leftover_value_type".to_string(),
            json!(self.parameters().leftover_value_type.to_string()),
        );
        root.insert(
            "leftover_all_bins".to_string(),
            json!(self.parameters().leftover_all_bins),
        );

        let mut bin_types = Vec::with_capacity(self.number_of_bin_types() as usize);
        for bin_type_id in 0..self.number_of_bin_types() {
            let bin_type = self.bin_type(bin_type_id);
            let mut value = json!({
                "x": bin_type.rect.x,
                "y": bin_type.rect.y,
                "cost": bin_type.cost,
                "copies": bin_type.copies,
                "copies_min": bin_type.copies_min,
                "eligibility_ids": bin_type.eligibility_ids,
            });
            if bin_type.maximum_weight != f64::INFINITY {
                value["maximum_weight"] = json!(bin_type.maximum_weight);
            }
            if !bin_type.defects.is_empty() {
                let defects: Vec<Value> = bin_type
                    .defects
                    .iter()
                    .map(|defect| {
                        json!({
                            "x": defect.pos.x,
                            "y": defect.pos.y,
                            "width": defect.rect.x,
                            "height": defect.rect.y,
                        })
                    })
                    .collect();
                value["defects"] = Value::Array(defects);
            }
            if !bin_type.resources.is_empty() {
                let resources: Vec<Value> = bin_type
                    .resources
                    .iter()
                    .map(|resource| {
                        let consumptions: Vec<Value> = resource
                            .item_consumptions
                            .iter()
                            .filter(|(_, schedule)| !schedule.is_empty())
                            .map(|(item_type_id, schedule)| {
                                if schedule.len() == 1 {
                                    json!({
                                        "item_type_id": item_type_id,
                                        "consumption": schedule[0],
                                    })
                                } else {
                                    json!({
                                        "item_type_id": item_type_id,
                                        "consumption_schedule": schedule,
                                    })
                                }
                            })
                            .collect();
                        json!({
                            "capacity": resource.capacity,
                            "tolerance": resource.tolerance,
                            "penalize": resource.penalize,
                            "penalty": resource.penalty,
                            "consumptions": consumptions,
                        })
                    })
                    .collect();
                value["resources"] = Value::Array(resources);
            }
            bin_types.push(value);
        }
        root.insert("bin_types".to_string(), Value::Array(bin_types));

        let mut item_types = Vec::with_capacity(self.number_of_item_types() as usize);
        for item_type_id in 0..self.number_of_item_types() {
            let item_type = self.item_type(item_type_id);
            item_types.push(json!({
                "x": item_type.rect.x,
                "y": item_type.rect.y,
                "profit": item_type.profit,
                "copies": item_type.copies,
                "copies_min": item_type.copies_min,
                "oriented": item_type.oriented,
                "group_id": item_type.group_id,
                "weight": item_type.weight,
                "eligibility_id": item_type.eligibility_id,
            }));
        }
        root.insert("item_types".to_string(), Value::Array(item_types));

        Value::Object(root)
    }

    /// Write the instance as a set of CSV files sharing the `base` prefix.
    pub fn write_csv(&self, base: impl AsRef<Path>) -> Result<()> {
        // Check every feature can actually be represented in the CSV format
        // before writing anything (so a rejected write doesn't leave partial
        // files behind), as upstream.
        for item_type_id in 0..self.number_of_item_types() {
            if self.item_type(item_type_id).eligibility_id != -1 {
                return Err(Error::invalid(format!(
                    "item type {} has an eligibility id, which the CSV format cannot \
                     represent; use `write_json` instead.",
                    item_type_id
                )));
            }
        }
        for bin_type_id in 0..self.number_of_bin_types() {
            let bin_type = self.bin_type(bin_type_id);
            if bin_type.number_of_resources() > 0 {
                return Err(Error::invalid(format!(
                    "bin type {} has resources, which the CSV format cannot represent; use \
                     `write_json` instead.",
                    bin_type_id
                )));
            }
            if !bin_type.eligibility_ids.is_empty() {
                return Err(Error::invalid(format!(
                    "bin type {} has eligibility ids, which the CSV format cannot represent; \
                     use `write_json` instead.",
                    bin_type_id
                )));
            }
        }

        let base = base.as_ref();

        let items_path = suffixed(base, "_items.csv");
        let mut items =
            String::from("ID,WIDTH,HEIGHT,PROFIT,COPIES,COPIES_MIN,ORIENTED,GROUP_ID,WEIGHT\n");
        for item_type_id in 0..self.number_of_item_types() {
            let item_type = self.item_type(item_type_id);
            let _ = writeln!(
                items,
                "{},{},{},{},{},{},{},{},{}",
                item_type_id,
                item_type.rect.x,
                item_type.rect.y,
                item_type.profit,
                item_type.copies,
                item_type.copies_min,
                item_type.oriented as i32,
                item_type.group_id,
                item_type.weight
            );
        }
        std::fs::write(&items_path, items).map_err(|error| Error::io(&items_path, error))?;

        let bins_path = suffixed(base, "_bins.csv");
        let mut bins = String::from("ID,WIDTH,HEIGHT,COST,COPIES,COPIES_MIN,MAXIMUM_WEIGHT\n");
        for bin_type_id in 0..self.number_of_bin_types() {
            let bin_type = self.bin_type(bin_type_id);
            let _ = writeln!(
                bins,
                "{},{},{},{},{},{},{}",
                bin_type_id,
                bin_type.rect.x,
                bin_type.rect.y,
                bin_type.cost,
                bin_type.copies,
                bin_type.copies_min,
                bin_type.maximum_weight
            );
        }
        std::fs::write(&bins_path, bins).map_err(|error| Error::io(&bins_path, error))?;

        if self.number_of_defects() > 0 {
            let defects_path = suffixed(base, "_defects.csv");
            let mut defects = String::from("ID,BIN,X,Y,WIDTH,HEIGHT\n");
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                for (defect_id, defect) in bin_type.defects.iter().enumerate() {
                    let _ = writeln!(
                        defects,
                        "{},{},{},{},{},{}",
                        defect_id,
                        bin_type_id,
                        defect.pos.x,
                        defect.pos.y,
                        defect.rect.x,
                        defect.rect.y
                    );
                }
            }
            std::fs::write(&defects_path, defects)
                .map_err(|error| Error::io(&defects_path, error))?;
        }

        let parameters_path = suffixed(base, "_parameters.csv");
        let mut parameters = String::from("NAME,VALUE\n");
        let _ = writeln!(parameters, "objective,{}", self.objective());
        let _ = writeln!(
            parameters,
            "unloading_constraint,{}",
            self.unloading_constraint()
        );
        let _ = writeln!(
            parameters,
            "leftover_mode,{}",
            self.parameters().leftover_mode
        );
        let _ = writeln!(
            parameters,
            "leftover_value_type,{}",
            self.parameters().leftover_value_type
        );
        let _ = writeln!(
            parameters,
            "leftover_all_bins,{}",
            self.parameters().leftover_all_bins as i32
        );
        if self.item_item_minimum_spacing() != 0 {
            let _ = writeln!(
                parameters,
                "item_item_minimum_spacing,{}",
                self.item_item_minimum_spacing()
            );
        }
        if self.knapsack_goal().is_finite() {
            let _ = writeln!(parameters, "knapsack_goal,{}", self.knapsack_goal());
        }
        if self.knapsack_cutoff().is_finite() {
            let _ = writeln!(parameters, "knapsack_cutoff,{}", self.knapsack_cutoff());
        }
        std::fs::write(&parameters_path, parameters)
            .map_err(|error| Error::io(&parameters_path, error))?;

        Ok(())
    }

    /// Write the instance as a single JSON file.
    pub fn write_json(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let content = serde_json::to_string_pretty(&self.to_json())
            .map_err(|error| Error::invalid(format!("JSON serialization failed: {}", error)))?;
        std::fs::write(path, content + "\n").map_err(|error| Error::io(path, error))
    }

    /// Write the instance in the requested format.
    pub fn write_with_format(&self, path: impl AsRef<Path>, format: InstanceFormat) -> Result<()> {
        match format {
            InstanceFormat::Csv => self.write_csv(path),
            InstanceFormat::Json => self.write_json(path),
        }
    }

    /// Write the instance in the CSV format (`InstanceFormat::Csv` is the
    /// upstream default; use [`Self::write_with_format`] or
    /// [`Self::write_json`] for JSON).
    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        self.write_csv(path)
    }
}

impl fmt::Display for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format(1))
    }
}

/// File format of an instance (mirrors upstream `InstanceFormat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceFormat {
    Csv,
    Json,
}

fn suffixed(base: &Path, suffix: &str) -> PathBuf {
    let mut path = base.as_os_str().to_os_string();
    path.push(suffix);
    PathBuf::from(path)
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// InstanceBuilder ////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Builder of an [`Instance`].
#[derive(Clone, Debug, Default)]
pub struct InstanceBuilder {
    instance: Instance,
}

impl InstanceBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    // Parameters.

    /// Get parameters.
    pub fn parameters(&self) -> &Parameters {
        &self.instance.parameters
    }

    /// Set the objective.
    pub fn set_objective(&mut self, objective: Objective) {
        self.instance.objective = objective;
    }

    /// Set the knapsack goal.
    pub fn set_knapsack_goal(&mut self, knapsack_goal: Profit) {
        self.instance.knapsack_goal = knapsack_goal;
    }

    /// Set the knapsack cutoff.
    pub fn set_knapsack_cutoff(&mut self, knapsack_cutoff: Profit) {
        self.instance.knapsack_cutoff = knapsack_cutoff;
    }

    /// Set parameters.
    pub fn set_parameters(&mut self, parameters: Parameters) {
        self.instance.parameters = parameters;
    }

    /// Set the absolute tolerance for bin weight comparisons.
    pub fn set_weight_tolerance(&mut self, weight_tolerance: Weight) {
        self.instance.parameters.weight_tolerance = weight_tolerance;
    }

    /// Set whether the weight constraint is checked for a group.
    pub fn set_group_weight_constraints(
        &mut self,
        group_id: GroupId,
        check_weight_constraints: bool,
    ) -> Result<()> {
        if group_id < 0 {
            return Err(Error::invalid(format!(
                "'group_id' must be >= 0; group_id: {}.",
                group_id
            )));
        }
        while self.instance.parameters.check_weight_constraints.len() as GroupId <= group_id {
            self.instance.parameters.check_weight_constraints.push(true);
        }
        self.instance.parameters.check_weight_constraints[group_id as usize] =
            check_weight_constraints;
        Ok(())
    }

    /// Set the unloading constraint.
    pub fn set_unloading_constraint(&mut self, unloading_constraint: UnloadingConstraint) {
        self.instance.parameters.unloading_constraint = unloading_constraint;
    }

    /// Set the minimum spacing between two items of a bin.
    pub fn set_item_item_minimum_spacing(
        &mut self,
        item_item_minimum_spacing: Length,
    ) -> Result<()> {
        if item_item_minimum_spacing < 0 {
            return Err(Error::invalid(format!(
                "'item_item_minimum_spacing' must be >= 0; item_item_minimum_spacing: {}.",
                item_item_minimum_spacing
            )));
        }
        self.instance.parameters.item_item_minimum_spacing = item_item_minimum_spacing;
        Ok(())
    }

    /// Set the leftover mode.
    pub fn set_leftover_mode(&mut self, leftover_mode: LeftoverMode) {
        self.instance.parameters.leftover_mode = leftover_mode;
    }

    /// Set how the value of the leftover of a bin is computed.
    pub fn set_leftover_value_type(&mut self, leftover_value_type: LeftoverValueType) {
        self.instance.parameters.leftover_value_type = leftover_value_type;
    }

    /// Set whether the leftover values of all the bins are compared.
    pub fn set_leftover_all_bins(&mut self, leftover_all_bins: bool) {
        self.instance.parameters.leftover_all_bins = leftover_all_bins;
    }

    // Private helpers.

    fn bin_type_mut(&mut self, bin_type_id: BinTypeId) -> Result<&mut BinType> {
        let number_of_bin_types = self.instance.bin_types.len() as BinTypeId;
        if bin_type_id < 0 || bin_type_id >= number_of_bin_types {
            return Err(Error::invalid(format!(
                "invalid 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id, number_of_bin_types
            )));
        }
        Ok(&mut self.instance.bin_types[bin_type_id as usize])
    }

    fn item_type_mut(&mut self, item_type_id: ItemTypeId) -> Result<&mut ItemType> {
        let number_of_item_types = self.instance.item_types.len() as ItemTypeId;
        if item_type_id < 0 || item_type_id >= number_of_item_types {
            return Err(Error::invalid(format!(
                "invalid 'item_type_id'; item_type_id: {}; number of item types: {}.",
                item_type_id, number_of_item_types
            )));
        }
        Ok(&mut self.instance.item_types[item_type_id as usize])
    }

    // Bin types.

    /// Add a bin type.
    pub fn add_bin_type(&mut self, x: Length, y: Length) -> Result<BinTypeId> {
        if x <= 0 {
            return Err(Error::invalid(format!("bin 'x' must be > 0; x: {}.", x)));
        }
        if y <= 0 {
            return Err(Error::invalid(format!("bin 'y' must be > 0; y: {}.", y)));
        }
        self.instance.bin_types.push(BinType::new(x, y));
        Ok(self.instance.bin_types.len() as BinTypeId - 1)
    }

    /// Set the cost of a bin type (`-1`: the area of the bin type).
    pub fn set_bin_type_cost(&mut self, bin_type_id: BinTypeId, cost: Profit) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if cost <= 0.0 && cost != -1.0 {
            return Err(Error::invalid(format!(
                "bin 'cost' must be > 0 (or == -1); cost: {}.",
                cost
            )));
        }
        bin_type.cost = if cost == -1.0 {
            bin_type.rect.area() as Profit
        } else {
            cost
        };
        Ok(())
    }

    /// Set the dimensions of a bin type.
    pub fn set_bin_type_rect(
        &mut self,
        bin_type_id: BinTypeId,
        x: Length,
        y: Length,
    ) -> Result<()> {
        if x <= 0 {
            return Err(Error::invalid(format!("bin 'x' must be > 0; x: {}.", x)));
        }
        if y <= 0 {
            return Err(Error::invalid(format!("bin 'y' must be > 0; y: {}.", y)));
        }
        let bin_type = self.bin_type_mut(bin_type_id)?;
        bin_type.rect.x = x;
        bin_type.rect.y = y;
        Ok(())
    }

    /// Crop a bin type to its bottom-left part of dimensions `x` x `y`. The
    /// defects are cut to the part kept; the fixed items are kept as they are.
    pub fn crop_bin_type(&mut self, bin_type_id: BinTypeId, x: Length, y: Length) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if x <= 0 || x > bin_type.rect.x {
            return Err(Error::invalid(format!(
                "requires '0 < x <= bin_type.rect.x'; x: {}; bin_type.rect.x: {}.",
                x, bin_type.rect.x
            )));
        }
        if y <= 0 || y > bin_type.rect.y {
            return Err(Error::invalid(format!(
                "requires '0 < y <= bin_type.rect.y'; y: {}; bin_type.rect.y: {}.",
                y, bin_type.rect.y
            )));
        }

        bin_type.rect.x = x;
        bin_type.rect.y = y;

        let mut defects = Vec::with_capacity(bin_type.defects.len());
        for defect in &mut bin_type.defects {
            if defect.x_start() >= x || defect.y_start() >= y {
                continue;
            }
            defect.rect.x = defect.x_end().min(x) - defect.x_start();
            defect.rect.y = defect.y_end().min(y) - defect.y_start();
            defects.push(*defect);
        }
        bin_type.defects = defects;
        Ok(())
    }

    /// Set the maximum weight of a bin type.
    pub fn set_bin_type_maximum_weight(
        &mut self,
        bin_type_id: BinTypeId,
        maximum_weight: Weight,
    ) -> Result<()> {
        self.bin_type_mut(bin_type_id)?.maximum_weight = maximum_weight;
        Ok(())
    }

    /// Set the semi-trailer truck parameters of a bin type.
    pub fn set_bin_type_semi_trailer_truck_parameters(
        &mut self,
        bin_type_id: BinTypeId,
        semi_trailer_truck_data: SemiTrailerTruckData,
    ) -> Result<()> {
        self.bin_type_mut(bin_type_id)?.semi_trailer_truck_data = semi_trailer_truck_data;
        Ok(())
    }

    /// Add an eligibility id to a bin type.
    pub fn add_bin_type_eligibility(
        &mut self,
        bin_type_id: BinTypeId,
        eligibility_id: EligibilityId,
    ) -> Result<()> {
        self.bin_type_mut(bin_type_id)?
            .eligibility_ids
            .push(eligibility_id);
        Ok(())
    }

    /// Add a defect to a bin type.
    pub fn add_defect(
        &mut self,
        bin_type_id: BinTypeId,
        pos_x: Length,
        pos_y: Length,
        rect_x: Length,
        rect_y: Length,
    ) -> Result<DefectId> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        bin_type.defects.push(Defect {
            bin_type_id,
            pos: Point::new(pos_x, pos_y),
            rect: Rectangle::new(rect_x, rect_y),
        });
        Ok(bin_type.defects.len() as DefectId - 1)
    }

    /// Add a resource to a bin type. Returns the resource's id (local to the
    /// bin type).
    pub fn add_bin_type_resource(
        &mut self,
        bin_type_id: BinTypeId,
        capacity: f64,
        penalize: bool,
        penalty: f64,
    ) -> Result<ResourceId> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        let resource_id = bin_type.resources.len() as ResourceId;
        bin_type.resources.push(Resource {
            capacity,
            item_consumptions: Vec::new(),
            penalize,
            penalty,
            tolerance: -1.0,
        });
        Ok(resource_id)
    }

    /// Set the tolerance of a resource of a bin type.
    pub fn set_bin_type_resource_tolerance(
        &mut self,
        bin_type_id: BinTypeId,
        resource_id: ResourceId,
        tolerance: f64,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if resource_id < 0 || resource_id >= bin_type.resources.len() as ResourceId {
            return Err(Error::invalid(format!(
                "invalid 'resource_id'; resource_id: {}; number of resources: {}.",
                resource_id,
                bin_type.resources.len()
            )));
        }
        if tolerance < 0.0 {
            return Err(Error::invalid(format!(
                "invalid 'tolerance'; tolerance: {}.",
                tolerance
            )));
        }
        bin_type.resources[resource_id as usize].tolerance = tolerance;
        Ok(())
    }

    /// Add a copy of a bin type of an already-built instance.
    ///
    /// Port of `InstanceBuilder::add_bin_type_from_original_instance`
    /// (`packingsolver/src/rectangle/instance_builder.cpp`), adapted to take
    /// the original bin type directly instead of caching the original instance
    /// in the builder (the Rust port has no `original_instance_` field).
    ///
    /// Copies the cost, the number of copies (minimum and maximum), the
    /// maximum weight, the semi-trailer truck data, the eligibility ids, the
    /// defects and the resources. The resources are copied without their item
    /// consumptions: those are copied by
    /// [`add_item_type_from`](Self::add_item_type_from), which assumes that the
    /// corresponding bin types have already been added (matching upstream).
    ///
    /// The fixed items are not copied, matching upstream (the sub-instances
    /// built by this function are used by the algorithms which re-add them
    /// explicitly when needed).
    pub fn add_bin_type_from(&mut self, original: &BinType) -> Result<BinTypeId> {
        let bin_type_id = self.add_bin_type(original.rect.x, original.rect.y)?;
        self.set_bin_type_cost(bin_type_id, original.cost)?;
        self.set_bin_type_copies(bin_type_id, original.copies)?;
        self.set_bin_type_copies_min(bin_type_id, original.copies_min)?;
        self.set_bin_type_maximum_weight(bin_type_id, original.maximum_weight)?;
        self.set_bin_type_semi_trailer_truck_parameters(
            bin_type_id,
            original.semi_trailer_truck_data.clone(),
        )?;
        for eligibility_id in &original.eligibility_ids {
            self.add_bin_type_eligibility(bin_type_id, *eligibility_id)?;
        }
        for defect in &original.defects {
            self.add_defect(
                bin_type_id,
                defect.pos.x,
                defect.pos.y,
                defect.rect.x,
                defect.rect.y,
            )?;
        }
        for resource in &original.resources {
            let resource_id = self.add_bin_type_resource(
                bin_type_id,
                resource.capacity,
                resource.penalize,
                resource.penalty,
            )?;
            self.set_bin_type_resource_tolerance(bin_type_id, resource_id, resource.tolerance)?;
        }
        Ok(bin_type_id)
    }

    /// Set an item type's whole per-copy consumption schedule of a bin type's
    /// resource. May be called at most once per `(item type, resource)` pair;
    /// `build` checks that.
    pub fn add_resource_consumption(
        &mut self,
        bin_type_id: BinTypeId,
        resource_id: ResourceId,
        item_type_id: ItemTypeId,
        schedule: Vec<f64>,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if resource_id < 0 || resource_id >= bin_type.resources.len() as ResourceId {
            return Err(Error::invalid(format!(
                "invalid 'resource_id'; resource_id: {}; number of resources: {}.",
                resource_id,
                bin_type.resources.len()
            )));
        }
        bin_type.resources[resource_id as usize]
            .item_consumptions
            .push((item_type_id, schedule));
        Ok(())
    }

    /// Add a fixed item to a bin type (extension: upstream only fills the
    /// `fixed_items` field through reduction internals).
    pub fn add_fixed_item(
        &mut self,
        bin_type_id: BinTypeId,
        item_type_id: ItemTypeId,
        bl_corner: Point,
        rotate: bool,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        bin_type.fixed_items.push(FixedItem {
            item_type_id,
            bl_corner,
            rotate,
        });
        Ok(())
    }

    /// Set the number of copies of a bin type (`-1`: as many as items).
    pub fn set_bin_type_copies(&mut self, bin_type_id: BinTypeId, copies: BinPos) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if copies != -1 {
            if copies <= 0 {
                return Err(Error::invalid(format!(
                    "bin 'copies' must be > 0 (or == -1); copies: {}.",
                    copies
                )));
            }
            if bin_type.copies_min > copies {
                return Err(Error::invalid(format!(
                    "bin 'copies_min' must be <= 'copies'; copies: {}; copies_min: {}.",
                    copies, bin_type.copies_min
                )));
            }
        }
        bin_type.copies = copies;
        Ok(())
    }

    /// Set the minimum number of copies of a bin type.
    pub fn set_bin_type_copies_min(
        &mut self,
        bin_type_id: BinTypeId,
        copies_min: BinPos,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if copies_min < 0 {
            return Err(Error::invalid(format!(
                "bin 'copies_min' must be >= 0; copies_min: {}.",
                copies_min
            )));
        }
        if bin_type.copies != -1 && copies_min > bin_type.copies {
            return Err(Error::invalid(format!(
                "bin 'copies_min' must be <= 'copies'; copies: {}; copies_min: {}.",
                bin_type.copies, copies_min
            )));
        }
        bin_type.copies_min = copies_min;
        Ok(())
    }

    /// Set an infinite x for every bin type (strip packing transformation).
    pub fn set_bin_types_infinite_x(&mut self) {
        let length = self.compute_item_types_max_length_sum();
        for bin_type in &mut self.instance.bin_types {
            bin_type.rect.x = length;
        }
    }

    /// Set an infinite y for every bin type (strip packing transformation).
    pub fn set_bin_types_infinite_y(&mut self) {
        let length = self.compute_item_types_max_length_sum();
        for bin_type in &mut self.instance.bin_types {
            bin_type.rect.y = length;
        }
    }

    /// Set an infinite number of copies for every bin type.
    pub fn set_bin_types_infinite_copies(&mut self) {
        for bin_type in &mut self.instance.bin_types {
            bin_type.copies = -1;
        }
    }

    /// Set the cost of every bin type to its area.
    pub fn set_bin_types_unweighted(&mut self) {
        for bin_type in &mut self.instance.bin_types {
            bin_type.cost = bin_type.rect.area() as Profit;
        }
    }

    // Item types.

    /// Add an item type.
    pub fn add_item_type(&mut self, x: Length, y: Length, oriented: bool) -> Result<ItemTypeId> {
        if x <= 0 {
            return Err(Error::invalid(format!("item 'x' must be > 0; x: {}.", x)));
        }
        if y <= 0 {
            return Err(Error::invalid(format!("item 'y' must be > 0; y: {}.", y)));
        }
        self.instance.item_types.push(ItemType {
            rect: Rectangle::new(x, y),
            profit: (x * y) as Profit,
            copies: 1,
            copies_min: -1,
            group_id: 0,
            oriented,
            weight: 0.0,
            eligibility_id: -1,
            copies_fixed: 0,
            resources: Vec::new(),
        });
        Ok(self.instance.item_types.len() as ItemTypeId - 1)
    }

    /// Set the group of an item type.
    pub fn set_item_type_group(
        &mut self,
        item_type_id: ItemTypeId,
        group_id: GroupId,
    ) -> Result<()> {
        if group_id < 0 {
            return Err(Error::invalid(format!(
                "item 'group_id' must be >= 0; group_id: {}.",
                group_id
            )));
        }
        self.item_type_mut(item_type_id)?.group_id = group_id;
        Ok(())
    }

    /// Set the weight of an item type.
    pub fn set_item_type_weight(&mut self, item_type_id: ItemTypeId, weight: Weight) -> Result<()> {
        self.item_type_mut(item_type_id)?.weight = weight;
        Ok(())
    }

    /// Set the eligibility id of an item type.
    pub fn set_item_type_eligibility(
        &mut self,
        item_type_id: ItemTypeId,
        eligibility_id: EligibilityId,
    ) -> Result<()> {
        self.item_type_mut(item_type_id)?.eligibility_id = eligibility_id;
        Ok(())
    }

    /// Set the profit of an item type.
    pub fn set_item_type_profit(&mut self, item_type_id: ItemTypeId, profit: Profit) -> Result<()> {
        self.item_type_mut(item_type_id)?.profit = profit;
        Ok(())
    }

    /// Set the number of copies of an item type (`-1`: unlimited, only for
    /// the `Knapsack` objective).
    pub fn set_item_type_copies(
        &mut self,
        item_type_id: ItemTypeId,
        copies: ItemPos,
    ) -> Result<()> {
        let item_type = self.item_type_mut(item_type_id)?;
        if copies != -1 && copies <= 0 {
            return Err(Error::invalid(format!(
                "item 'copies' must be > 0 (or == -1); copies: {}.",
                copies
            )));
        }
        item_type.copies = copies;
        Ok(())
    }

    /// Set the minimum number of copies to pack of an item type.
    pub fn set_item_type_copies_min(
        &mut self,
        item_type_id: ItemTypeId,
        copies_min: ItemPos,
    ) -> Result<()> {
        if copies_min < -1 {
            return Err(Error::invalid(format!(
                "item 'copies_min' must be >= -1; copies_min: {}.",
                copies_min
            )));
        }
        self.item_type_mut(item_type_id)?.copies_min = copies_min;
        Ok(())
    }

    /// Add a copy of an item type of an already-built instance, with its
    /// resource consumptions for the bin types already added.
    ///
    /// Port of `InstanceBuilder::add_item_type_from_original_instance`
    /// (`packingsolver/src/rectangle/instance_builder.cpp`), adapted to take
    /// the original instance and the id mapping explicitly instead of caching
    /// them in the builder (the Rust port has no `original_instance_` field).
    ///
    /// `orig_to_new_bin_type` maps the original bin type ids to the ids of the
    /// bin types added to this builder (`-1` for the original bin types which
    /// have not been added). The mapped bin types must have been added with
    /// [`add_bin_type_from`](Self::add_bin_type_from) beforehand, so that the
    /// copied consumptions can be attached to them; the schedules themselves
    /// are looked up in `original_instance`.
    ///
    /// The minimum number of copies is not copied: it is left at `-1` so that
    /// `build` resolves it for the objective of the sub-instance (matching
    /// upstream).
    pub fn add_item_type_from(
        &mut self,
        original_instance: &Instance,
        original_item_type_id: ItemTypeId,
        orig_to_new_bin_type: &[BinTypeId],
    ) -> Result<ItemTypeId> {
        let item_type = original_instance.item_type(original_item_type_id);
        let item_type_id =
            self.add_item_type(item_type.rect.x, item_type.rect.y, item_type.oriented)?;
        self.set_item_type_profit(item_type_id, item_type.profit)?;
        self.set_item_type_copies(item_type_id, item_type.copies)?;
        self.set_item_type_group(item_type_id, item_type.group_id)?;
        self.set_item_type_weight(item_type_id, item_type.weight)?;
        self.set_item_type_eligibility(item_type_id, item_type.eligibility_id)?;
        for (original_bin_type_id, new_bin_type_id) in orig_to_new_bin_type.iter().enumerate() {
            if *new_bin_type_id < 0 {
                continue;
            }
            if original_bin_type_id >= original_instance.number_of_bin_types() as usize {
                return Err(Error::invalid(format!(
                    "invalid 'orig_to_new_bin_type' length; length: {}; number of bin types: {}.",
                    orig_to_new_bin_type.len(),
                    original_instance.number_of_bin_types()
                )));
            }
            for consumption in &item_type.resources[original_bin_type_id] {
                let schedule = original_instance
                    .bin_type(original_bin_type_id as BinTypeId)
                    .resource(consumption.resource_id)
                    .item_consumptions[consumption.consumption_pos]
                    .1
                    .clone();
                self.add_resource_consumption(
                    *new_bin_type_id,
                    consumption.resource_id,
                    item_type_id,
                    schedule,
                )?;
            }
        }
        Ok(item_type_id)
    }

    /// Set an infinite number of copies for every item type (bounded by the
    /// total bin area).
    pub fn set_item_types_infinite_copies(&mut self) {
        let bin_types_area_max = self.compute_bin_types_area_max();
        for item_type in &mut self.instance.item_types {
            item_type.copies = (bin_types_area_max - 1) / item_type.area() + 1;
        }
    }

    /// Multiply the number of copies of every item type by `factor`.
    pub fn multiply_item_types_copies(&mut self, factor: ItemPos) {
        for item_type in &mut self.instance.item_types {
            item_type.copies *= factor;
        }
    }

    /// Set the profit of every item type to its area.
    pub fn set_item_types_unweighted(&mut self) {
        for item_type in &mut self.instance.item_types {
            item_type.profit = item_type.rect.area() as Profit;
        }
    }

    /// Set `oriented` to `true` for every item type.
    pub fn set_item_types_oriented(&mut self) {
        for item_type in &mut self.instance.item_types {
            item_type.oriented = true;
        }
    }

    // Read from files.

    /// Read parameters from a CSV file.
    pub fn read_parameters(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        let table = Table::read(path)?;
        let (Some(name_col), Some(value_col)) = (table.index_of("NAME"), table.index_of("VALUE"))
        else {
            return Ok(());
        };
        for row in &table.rows {
            let name = table.value(row, Some(name_col));
            let value = table.value(row, Some(value_col));
            let source = &table.source;
            match name {
                "objective" => self.set_objective(Objective::from_str(value)?),
                "knapsack_goal" => {
                    self.set_knapsack_goal(parse_profit(value, source, "knapsack_goal")?)
                }
                "knapsack_cutoff" => {
                    self.set_knapsack_cutoff(parse_profit(value, source, "knapsack_cutoff")?)
                }
                "unloading_constraint" => {
                    self.set_unloading_constraint(UnloadingConstraint::from_str(value)?)
                }
                "item_item_minimum_spacing" => {
                    let spacing = parse_length(value, source, "item_item_minimum_spacing")?;
                    self.set_item_item_minimum_spacing(spacing)?;
                }
                "leftover_mode" => self.set_leftover_mode(LeftoverMode::from_str(value)?),
                "leftover_value_type" => {
                    self.set_leftover_value_type(LeftoverValueType::from_str(value)?)
                }
                "leftover_all_bins" => self.set_leftover_all_bins(value == "1" || value == "true"),
                _ => {}
            }
        }
        Ok(())
    }

    /// Read bin types from a CSV file.
    pub fn read_bin_types(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let table = Table::read(path.as_ref())?;
        let width_col = table.require("WIDTH")?;
        let height_col = table.require("HEIGHT")?;
        let cost_col = table.index_of("COST");
        let copies_col = table.index_of("COPIES");
        let copies_min_col = table.index_of("COPIES_MIN");
        let maximum_weight_col = table.index_of("MAXIMUM_WEIGHT");

        for row in &table.rows {
            let source = &table.source;
            let x = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let y = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;
            let cost = match cost_col {
                Some(column) => parse_profit(table.value(row, Some(column)), source, "COST")?,
                None => -1.0,
            };
            let copies = match copies_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "COPIES")?,
                None => 1,
            };
            let copies_min = match copies_min_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "COPIES_MIN")?,
                None => 0,
            };
            let maximum_weight = match maximum_weight_col {
                Some(column) => {
                    parse_profit(table.value(row, Some(column)), source, "MAXIMUM_WEIGHT")?
                }
                None => f64::INFINITY,
            };

            let mut semi_trailer_truck_data = SemiTrailerTruckData::default();
            for (index, cell) in row.iter().enumerate() {
                if let Some(label) = table.header.get(index) {
                    semi_trailer_truck_data.read(label, cell)?;
                }
            }

            let bin_type_id = self.add_bin_type(x, y)?;
            self.set_bin_type_cost(bin_type_id, cost)?;
            self.set_bin_type_copies(bin_type_id, copies)?;
            self.set_bin_type_copies_min(bin_type_id, copies_min)?;
            self.set_bin_type_maximum_weight(bin_type_id, maximum_weight)?;
            self.set_bin_type_semi_trailer_truck_parameters(bin_type_id, semi_trailer_truck_data)?;
        }
        Ok(())
    }

    /// Read defects from a CSV file (an empty path is a no-op).
    pub fn read_defects(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        let table = Table::read(path)?;
        let bin_col = table.require("BIN")?;
        let x_col = table.require("X")?;
        let y_col = table.require("Y")?;
        let width_col = table.require("WIDTH")?;
        let height_col = table.require("HEIGHT")?;

        for row in &table.rows {
            let source = &table.source;
            let bin_type_id =
                parse_length(table.value(row, Some(bin_col)), source, "BIN")? as BinTypeId;
            let pos_x = parse_length(table.value(row, Some(x_col)), source, "X")?;
            let pos_y = parse_length(table.value(row, Some(y_col)), source, "Y")?;
            let rect_x = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let rect_y = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;
            self.add_defect(bin_type_id, pos_x, pos_y, rect_x, rect_y)?;
        }
        Ok(())
    }

    /// Read item types from a CSV file.
    pub fn read_item_types(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let table = Table::read(path.as_ref())?;
        let width_col = table.require("WIDTH")?;
        let height_col = table.require("HEIGHT")?;
        let profit_col = table.index_of("PROFIT");
        let weight_col = table.index_of("WEIGHT");
        let copies_col = table.index_of("COPIES");
        let copies_min_col = table.index_of("COPIES_MIN");
        let oriented_col = table.index_of("ORIENTED");
        let group_id_col = table.index_of("GROUP_ID");

        for row in &table.rows {
            let source = &table.source;
            let x = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let y = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;
            let profit = match profit_col {
                Some(column) => parse_profit(table.value(row, Some(column)), source, "PROFIT")?,
                None => -1.0,
            };
            let weight = match weight_col {
                Some(column) => parse_profit(table.value(row, Some(column)), source, "WEIGHT")?,
                None => 0.0,
            };
            let copies = match copies_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "COPIES")?,
                None => 1,
            };
            let copies_min = match copies_min_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "COPIES_MIN")?,
                None => -1,
            };
            let oriented = match oriented_col {
                Some(column) => parse_bool(table.value(row, Some(column)), source, "ORIENTED")?,
                None => false,
            };
            let group_id = match group_id_col {
                Some(column) => {
                    parse_length(table.value(row, Some(column)), source, "GROUP_ID")? as GroupId
                }
                None => 0,
            };

            let item_type_id = self.add_item_type(x, y, oriented)?;
            self.set_item_type_profit(
                item_type_id,
                if profit == -1.0 {
                    (x * y) as Profit
                } else {
                    profit
                },
            )?;
            self.set_item_type_weight(item_type_id, weight)?;
            self.set_item_type_copies(item_type_id, copies)?;
            self.set_item_type_copies_min(item_type_id, copies_min)?;
            self.set_item_type_group(item_type_id, group_id)?;
        }
        Ok(())
    }

    /// Read a full instance from a JSON file.
    pub fn read_json_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let content = std::fs::read_to_string(path).map_err(|error| Error::io(path, error))?;
        self.read_json(&content)
    }

    /// Read a full instance from a JSON string.
    pub fn read_json(&mut self, content: &str) -> Result<()> {
        let root: Value = serde_json::from_str(content)
            .map_err(|error| Error::invalid(format!("invalid JSON instance: {}", error)))?;
        let root = root
            .as_object()
            .ok_or_else(|| Error::invalid("a JSON instance must be an object."))?;

        let objective_string = json_field(root, "objective")?
            .as_str()
            .ok_or_else(|| Error::invalid("\"objective\" must be a string."))?;
        self.set_objective(Objective::from_str(objective_string)?);
        if let Some(value) = root.get("knapsack_goal") {
            self.set_knapsack_goal(json_f64(value, "knapsack_goal")?);
        }
        if let Some(value) = root.get("knapsack_cutoff") {
            self.set_knapsack_cutoff(json_f64(value, "knapsack_cutoff")?);
        }
        if let Some(value) = root.get("unloading_constraint") {
            let token = value
                .as_str()
                .ok_or_else(|| Error::invalid("\"unloading_constraint\" must be a string."))?;
            self.set_unloading_constraint(UnloadingConstraint::from_str(token)?);
        }
        if let Some(value) = root.get("item_item_minimum_spacing") {
            self.set_item_item_minimum_spacing(json_i64(value, "item_item_minimum_spacing")?)?;
        }
        if let Some(value) = root.get("leftover_mode") {
            let token = value
                .as_str()
                .ok_or_else(|| Error::invalid("\"leftover_mode\" must be a string."))?;
            self.set_leftover_mode(LeftoverMode::from_str(token)?);
        }
        if let Some(value) = root.get("leftover_value_type") {
            let token = value
                .as_str()
                .ok_or_else(|| Error::invalid("\"leftover_value_type\" must be a string."))?;
            self.set_leftover_value_type(LeftoverValueType::from_str(token)?);
        }
        if let Some(value) = root.get("leftover_all_bins") {
            self.set_leftover_all_bins(json_bool(value, "leftover_all_bins")?);
        }

        // Bin types.
        let bin_types = root
            .get("bin_types")
            .ok_or_else(|| Error::invalid("missing \"bin_types\" field."))?
            .as_array()
            .ok_or_else(|| Error::invalid("\"bin_types\" must be an array."))?;
        for json_bin_type in bin_types {
            let object = json_bin_type
                .as_object()
                .ok_or_else(|| Error::invalid("a bin type must be an object."))?;
            let x = json_i64(json_field(object, "x")?, "x")?;
            let y = json_i64(json_field(object, "y")?, "y")?;
            let bin_type_id = self.add_bin_type(x, y)?;
            if let Some(value) = object.get("cost") {
                self.set_bin_type_cost(bin_type_id, json_f64(value, "cost")?)?;
            }
            if let Some(value) = object.get("copies") {
                self.set_bin_type_copies(bin_type_id, json_i64(value, "copies")?)?;
            }
            if let Some(value) = object.get("copies_min") {
                self.set_bin_type_copies_min(bin_type_id, json_i64(value, "copies_min")?)?;
            }
            if let Some(value) = object.get("maximum_weight") {
                if !value.is_null() {
                    self.set_bin_type_maximum_weight(
                        bin_type_id,
                        json_f64(value, "maximum_weight")?,
                    )?;
                }
            }
            if let Some(value) = object.get("eligibility_ids") {
                let eligibility_ids = value
                    .as_array()
                    .ok_or_else(|| Error::invalid("\"eligibility_ids\" must be an array."))?;
                for eligibility_id in eligibility_ids {
                    self.add_bin_type_eligibility(
                        bin_type_id,
                        json_i64(eligibility_id, "eligibility_ids")?,
                    )?;
                }
            }

            if let Some(value) = object.get("defects") {
                let defects = value
                    .as_array()
                    .ok_or_else(|| Error::invalid("\"defects\" must be an array."))?;
                for json_defect in defects {
                    let defect = json_defect
                        .as_object()
                        .ok_or_else(|| Error::invalid("a defect must be an object."))?;
                    self.add_defect(
                        bin_type_id,
                        json_i64(json_field(defect, "x")?, "x")?,
                        json_i64(json_field(defect, "y")?, "y")?,
                        json_i64(json_field(defect, "width")?, "width")?,
                        json_i64(json_field(defect, "height")?, "height")?,
                    )?;
                }
            }

            if let Some(value) = object.get("resources") {
                let resources = value
                    .as_array()
                    .ok_or_else(|| Error::invalid("\"resources\" must be an array."))?;
                for json_resource in resources {
                    let resource = json_resource
                        .as_object()
                        .ok_or_else(|| Error::invalid("a resource must be an object."))?;
                    let capacity = json_f64(json_field(resource, "capacity")?, "capacity")?;
                    let penalize = match resource.get("penalize") {
                        Some(value) => json_bool(value, "penalize")?,
                        None => false,
                    };
                    let penalty = match resource.get("penalty") {
                        Some(value) => json_f64(value, "penalty")?,
                        None => 0.0,
                    };
                    let resource_id =
                        self.add_bin_type_resource(bin_type_id, capacity, penalize, penalty)?;
                    if let Some(value) = resource.get("tolerance") {
                        self.set_bin_type_resource_tolerance(
                            bin_type_id,
                            resource_id,
                            json_f64(value, "tolerance")?,
                        )?;
                    }
                    if let Some(value) = resource.get("consumptions") {
                        let consumptions = value
                            .as_array()
                            .ok_or_else(|| Error::invalid("\"consumptions\" must be an array."))?;
                        for json_consumption in consumptions {
                            let consumption = json_consumption.as_object().ok_or_else(|| {
                                Error::invalid("a consumption must be an object.")
                            })?;
                            let item_type_id =
                                json_i64(json_field(consumption, "item_type_id")?, "item_type_id")?
                                    as ItemTypeId;
                            if let Some(schedule) = consumption.get("consumption_schedule") {
                                let values = schedule.as_array().ok_or_else(|| {
                                    Error::invalid("\"consumption_schedule\" must be an array.")
                                })?;
                                let mut parsed = Vec::with_capacity(values.len());
                                for value in values {
                                    parsed.push(json_f64(value, "consumption_schedule")?);
                                }
                                self.add_resource_consumption(
                                    bin_type_id,
                                    resource_id,
                                    item_type_id,
                                    parsed,
                                )?;
                            } else {
                                let value = json_f64(
                                    json_field(consumption, "consumption")?,
                                    "consumption",
                                )?;
                                self.add_resource_consumption(
                                    bin_type_id,
                                    resource_id,
                                    item_type_id,
                                    vec![value],
                                )?;
                            }
                        }
                    }
                }
            }
        }

        // Item types.
        let item_types = root
            .get("item_types")
            .ok_or_else(|| Error::invalid("missing \"item_types\" field."))?
            .as_array()
            .ok_or_else(|| Error::invalid("\"item_types\" must be an array."))?;
        for json_item_type in item_types {
            let object = json_item_type
                .as_object()
                .ok_or_else(|| Error::invalid("an item type must be an object."))?;
            let x = json_i64(json_field(object, "x")?, "x")?;
            let y = json_i64(json_field(object, "y")?, "y")?;
            let oriented = match object.get("oriented") {
                Some(value) => json_bool(value, "oriented")?,
                None => false,
            };
            let item_type_id = self.add_item_type(x, y, oriented)?;
            if let Some(value) = object.get("profit") {
                self.set_item_type_profit(item_type_id, json_f64(value, "profit")?)?;
            }
            if let Some(value) = object.get("copies") {
                self.set_item_type_copies(item_type_id, json_i64(value, "copies")?)?;
            }
            if let Some(value) = object.get("copies_min") {
                self.set_item_type_copies_min(item_type_id, json_i64(value, "copies_min")?)?;
            }
            if let Some(value) = object.get("group_id") {
                self.set_item_type_group(item_type_id, json_i64(value, "group_id")? as GroupId)?;
            }
            if let Some(value) = object.get("weight") {
                self.set_item_type_weight(item_type_id, json_f64(value, "weight")?)?;
            }
            if let Some(value) = object.get("eligibility_id") {
                self.set_item_type_eligibility(item_type_id, json_i64(value, "eligibility_id")?)?;
            }
        }
        Ok(())
    }

    /// Read a JSON instance (upstream-compatible alias of [`Self::read_json_file`]).
    pub fn read(&mut self, path: impl AsRef<Path>) -> Result<()> {
        self.read_json_file(path)
    }

    // Build helpers.

    fn compute_item_types_max_length_sum(&self) -> Length {
        let mut length = 0;
        for item_type in &self.instance.item_types {
            length += item_type.copies * item_type.rect.max();
        }
        length
    }

    fn compute_bin_types_area_max(&self) -> Area {
        self.instance
            .bin_types
            .iter()
            .map(|bin_type| bin_type.area())
            .max()
            .unwrap_or(0)
    }

    /// Resolve the item types with unlimited copies (`copies == -1`): as many
    /// copies as the total area of the bins allows.
    fn resolve_item_types_unlimited_copies(&mut self) -> Result<()> {
        let mut bins_area: Area = -1;
        for item_type_id in 0..self.instance.item_types.len() as ItemTypeId {
            let index = item_type_id as usize;
            if self.instance.item_types[index].copies != -1 {
                continue;
            }
            if self.instance.objective != Objective::Knapsack {
                return Err(Error::invalid(format!(
                    "item type {} has unlimited copies ('copies' == -1), which is only \
                     allowed with the 'Knapsack' objective.",
                    item_type_id
                )));
            }
            if self.instance.item_types[index].area() <= 0 {
                return Err(Error::invalid(format!(
                    "item type {} has unlimited copies ('copies' == -1) and an area of 0.",
                    item_type_id
                )));
            }
            if bins_area == -1 {
                bins_area = 0;
                for bin_type in &self.instance.bin_types {
                    if bin_type.copies == -1 {
                        return Err(Error::invalid(format!(
                            "item type {} has unlimited copies ('copies' == -1), which is not \
                             allowed if a bin type has unlimited copies too.",
                            item_type_id
                        )));
                    }
                    bins_area += bin_type.copies * bin_type.area();
                }
            }
            self.instance.item_types[index].copies =
                (bins_area - 1) / self.instance.item_types[index].area() + 1;
        }
        Ok(())
    }

    // Build.

    /// Build the instance.
    pub fn build(mut self) -> Result<Instance> {
        if self.instance.objective == Objective::VariableSizedBinPackingCuttingCost {
            return Err(Error::invalid(
                "the objective 'VariableSizedBinPackingCuttingCost' is not available for the \
                 problem type 'rectangle'.",
            ));
        }

        // Compute the tolerances of the resources which haven't been set.
        for bin_type in &mut self.instance.bin_types {
            for resource in &mut bin_type.resources {
                if resource.tolerance < 0.0 {
                    resource.tolerance = compute_resource_tolerance(resource.capacity);
                }
            }
        }

        self.resolve_item_types_unlimited_copies()?;

        // Compute the item type attributes.
        let bin_types_area_max = self.compute_bin_types_area_max();
        self.instance.all_item_types_infinite_copies = true;
        self.instance.smallest_item_width = Length::MAX;
        self.instance.smallest_item_height = Length::MAX;
        for item_type_id in 0..self.instance.item_types.len() as ItemTypeId {
            let index = item_type_id as usize;
            {
                let item_type = &mut self.instance.item_types[index];
                if item_type.copies_min == -1 {
                    item_type.copies_min = if self.instance.objective == Objective::Knapsack {
                        0
                    } else {
                        item_type.copies
                    };
                }
                if item_type.copies_min > item_type.copies {
                    return Err(Error::invalid(format!(
                        "item type {} has 'copies_min' ({}) > 'copies' ({}).",
                        item_type_id, item_type.copies_min, item_type.copies
                    )));
                }
                if self.instance.objective != Objective::Knapsack
                    && item_type.copies_min != item_type.copies
                {
                    return Err(Error::invalid(format!(
                        "item type {} has 'copies_min' ({}) != 'copies' ({}), which is only \
                         allowed with the 'Knapsack' objective.",
                        item_type_id, item_type.copies_min, item_type.copies
                    )));
                }
            }

            let item_type = &self.instance.item_types[index];
            let copies = item_type.copies;
            self.instance.number_of_items += copies;
            self.instance.item_profit += copies as f64 * item_type.profit;
            if self.instance.largest_item_profit < item_type.profit {
                self.instance.largest_item_profit = item_type.profit;
            }
            self.instance.item_area += copies * item_type.area();
            self.instance.total_item_width += copies * item_type.rect.x;
            self.instance.total_item_height += copies * item_type.rect.y;
            if item_type.rect.x < self.instance.smallest_item_width {
                self.instance.smallest_item_width = item_type.rect.x;
            }
            if item_type.rect.y < self.instance.smallest_item_height {
                self.instance.smallest_item_height = item_type.rect.y;
            }
            if !item_type.oriented {
                if item_type.rect.y < self.instance.smallest_item_width {
                    self.instance.smallest_item_width = item_type.rect.y;
                }
                if item_type.rect.x < self.instance.smallest_item_height {
                    self.instance.smallest_item_height = item_type.rect.x;
                }
            }
            let efficiency = item_type.profit / item_type.area() as f64;
            if self.instance.largest_efficiency_item_type_id == -1 {
                self.instance.largest_efficiency_item_type_id = item_type_id;
            } else {
                let largest_item_type = self
                    .instance
                    .item_type(self.instance.largest_efficiency_item_type_id);
                if largest_item_type.profit / (largest_item_type.area() as f64) < efficiency {
                    self.instance.largest_efficiency_item_type_id = item_type_id;
                }
            }
            let infinite_copies_threshold = (bin_types_area_max - 1) / item_type.area() + 1;
            if item_type.copies < infinite_copies_threshold {
                self.instance.all_item_types_infinite_copies = false;
            }
            if self.instance.largest_item_copies < copies {
                self.instance.largest_item_copies = copies;
            }
            self.instance.item_weight += copies as f64 * item_type.weight;
        }

        // Compute the bin type attributes.
        self.instance.bin_area = 0;
        self.instance.total_bin_width = 0;
        self.instance.total_bin_height = 0;
        self.instance.bin_weight = 0.0;
        let mut previous_bins_area: Volume = 0;
        let mut highest_bin_weight: Weight = 0.0;
        for bin_type_id in 0..self.instance.bin_types.len() as BinTypeId {
            let index = bin_type_id as usize;
            self.instance.bin_types[index]
                .semi_trailer_truck_data
                .check()?;
            if self.instance.bin_types[index].copies == -1 {
                self.instance.bin_types[index].copies = self.instance.number_of_items;
            }
            let bin_type = &self.instance.bin_types[index];
            let copies = bin_type.copies;
            self.instance.bin_area += copies * bin_type.area();
            self.instance.total_bin_width += copies * bin_type.rect.x;
            self.instance.total_bin_height += copies * bin_type.rect.y;
            self.instance.bin_weight += copies as f64 * bin_type.maximum_weight;
            for _ in 0..copies {
                self.instance.bin_type_ids.push(bin_type_id);
                self.instance.previous_bins_area.push(previous_bins_area);
                previous_bins_area += bin_type.area();
            }
            if self.instance.largest_bin_cost < bin_type.cost {
                self.instance.largest_bin_cost = bin_type.cost;
            }
            if bin_type.maximum_weight.is_finite() && highest_bin_weight < bin_type.maximum_weight {
                highest_bin_weight = bin_type.maximum_weight;
            }
            let truck = &bin_type.semi_trailer_truck_data;
            if truck.is {
                if truck.middle_axle_maximum_weight.is_finite()
                    && highest_bin_weight < truck.middle_axle_maximum_weight
                {
                    highest_bin_weight = truck.middle_axle_maximum_weight;
                }
                if truck.rear_axle_maximum_weight.is_finite()
                    && highest_bin_weight < truck.rear_axle_maximum_weight
                {
                    highest_bin_weight = truck.rear_axle_maximum_weight;
                }
            }
            self.instance.number_of_defects += bin_type.defects.len() as DefectId;
        }
        if self.instance.parameters.weight_tolerance == 0.0 {
            self.instance.parameters.weight_tolerance = if highest_bin_weight != 0.0 {
                highest_bin_weight * 1e-9
            } else {
                1e-9
            };
        }

        // Compute the item types eligible for each bin type.
        for bin_type_id in 0..self.instance.bin_types.len() {
            let mut item_type_ids = Vec::new();
            for item_type_id in 0..self.instance.item_types.len() as ItemTypeId {
                let item_type = &self.instance.item_types[item_type_id as usize];
                if item_type.eligibility_id != -1
                    && !self.instance.bin_types[bin_type_id]
                        .eligibility_ids
                        .contains(&item_type.eligibility_id)
                {
                    continue;
                }
                item_type_ids.push(item_type_id);
            }
            self.instance.bin_types[bin_type_id].item_type_ids = item_type_ids;
        }

        // Compute `item_type.resources`.
        for item_type in &mut self.instance.item_types {
            item_type.resources = vec![Vec::new(); self.instance.bin_types.len()];
        }
        let number_of_item_types = self.instance.item_types.len() as ItemTypeId;
        for bin_type_id in 0..self.instance.bin_types.len() {
            let bin_type = &self.instance.bin_types[bin_type_id];
            for resource_id in 0..bin_type.resources.len() as ResourceId {
                let resource = &bin_type.resources[resource_id as usize];
                let mut seen_item_type_ids: HashSet<ItemTypeId> = HashSet::new();
                for (consumption_pos, (item_type_id, schedule)) in
                    resource.item_consumptions.iter().enumerate()
                {
                    if *item_type_id < 0 || *item_type_id >= number_of_item_types {
                        return Err(Error::invalid(format!(
                            "resource {} of bin type {} has a consumption for invalid item type \
                             {}.",
                            resource_id, bin_type_id, item_type_id
                        )));
                    }
                    if !seen_item_type_ids.insert(*item_type_id) {
                        return Err(Error::invalid(format!(
                            "resource {} of bin type {} has more than one consumption entry for \
                             item type {}; 'add_resource_consumption' may only be called once per \
                             (item type, resource) pair.",
                            resource_id, bin_type_id, item_type_id
                        )));
                    }
                    if !schedule.is_empty() {
                        self.instance.item_types[*item_type_id as usize].resources[bin_type_id]
                            .push(ItemResourceConsumption {
                                resource_id,
                                consumption_pos,
                            });
                    }
                }
            }
        }

        // Compute the groups.
        for item_type_id in 0..self.instance.item_types.len() as ItemTypeId {
            let item_type = &self.instance.item_types[item_type_id as usize];
            let group_id = item_type.group_id;
            let copies = item_type.copies;
            while self.instance.groups.len() as GroupId <= group_id {
                self.instance.groups.push(Group::default());
            }
            let group = &mut self.instance.groups[group_id as usize];
            group.item_types.push(item_type_id);
            group.number_of_items += copies;
        }

        if self.instance.objective == Objective::OpenDimensionX
            && self.instance.number_of_bins() != 1
        {
            return Err(Error::invalid(format!(
                "the instance has objective OpenDimensionX and contains {} bins; an instance \
                 with objective OpenDimensionX must contain exactly one bin.",
                self.instance.number_of_bins()
            )));
        }
        if self.instance.objective == Objective::OpenDimensionY
            && self.instance.number_of_bins() != 1
        {
            return Err(Error::invalid(format!(
                "the instance has objective OpenDimensionY and contains {} bins; an instance \
                 with objective OpenDimensionY must contain exactly one bin.",
                self.instance.number_of_bins()
            )));
        }

        // Check and compute `copies_fixed` for each item type.
        for bin_type_id in 0..self.instance.bin_types.len() {
            let bin_type = &self.instance.bin_types[bin_type_id];
            if !bin_type.fixed_items.is_empty() && bin_type.copies_min != bin_type.copies {
                return Err(Error::invalid(format!(
                    "bin type {} has fixed items but copies_min ({}) != copies ({}); a bin type \
                     with fixed items must be mandatory (copies_min == copies).",
                    bin_type_id, bin_type.copies_min, bin_type.copies
                )));
            }
            let copies = bin_type.copies;
            let fixed_items = bin_type.fixed_items.clone();
            for fixed_item in fixed_items {
                if fixed_item.item_type_id < 0 || fixed_item.item_type_id >= number_of_item_types {
                    return Err(Error::invalid(format!(
                        "bin type {} has a fixed item with invalid item type {}.",
                        bin_type_id, fixed_item.item_type_id
                    )));
                }
                self.instance.item_types[fixed_item.item_type_id as usize].copies_fixed += copies;
            }
        }

        // Compute the factor which converts a leftover value into a space.
        self.instance.leftover_value_factor = 0.0;
        for bin_type in &self.instance.bin_types {
            let space = bin_type.area() as f64;
            let value = leftover_value(
                self.instance.parameters.leftover_value_type,
                self.instance.parameters.leftover_mode,
                bin_type.rect.x,
                bin_type.rect.y,
                0,
                0,
            );
            if value <= 0.0 {
                continue;
            }
            if self.instance.leftover_value_factor == 0.0
                || space / value < self.instance.leftover_value_factor
            {
                self.instance.leftover_value_factor = space / value;
            }
        }

        Ok(self.instance)
    }
}

fn json_field<'a>(object: &'a Map<String, Value>, field: &str) -> Result<&'a Value> {
    object.get(field).ok_or_else(|| {
        Error::invalid(format!(
            "missing \"{}\" field in a JSON instance object.",
            field
        ))
    })
}

fn json_i64(value: &Value, field: &str) -> Result<i64> {
    if let Some(value) = value.as_i64() {
        return Ok(value);
    }
    if let Some(value) = value.as_f64() {
        return Ok(value as i64);
    }
    Err(Error::invalid(format!("\"{}\" must be a number.", field)))
}

fn json_f64(value: &Value, field: &str) -> Result<f64> {
    value
        .as_f64()
        .ok_or_else(|| Error::invalid(format!("\"{}\" must be a number.", field)))
}

fn json_bool(value: &Value, field: &str) -> Result<bool> {
    if let Some(value) = value.as_bool() {
        return Ok(value);
    }
    if let Some(value) = value.as_i64() {
        return Ok(value != 0);
    }
    Err(Error::invalid(format!("\"{}\" must be a boolean.", field)))
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////////// Solution ///////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Item placed in a bin of a [`Solution`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SolutionItem {
    /// Item type.
    pub item_type_id: ItemTypeId,
    /// Position of the bottom-left corner of the item.
    pub bl_corner: Point,
    /// Whether the item is rotated or not.
    pub rotate: bool,
}

impl SolutionItem {
    pub fn new(item_type_id: ItemTypeId, bl_corner: Point, rotate: bool) -> Self {
        SolutionItem {
            item_type_id,
            bl_corner,
            rotate,
        }
    }
}

impl fmt::Display for SolutionItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            " bl {} item_type_id {} rotate {}",
            self.bl_corner, self.item_type_id, self.rotate as i32
        )
    }
}

/// Bin of a [`Solution`].
#[derive(Clone, Debug)]
pub struct SolutionBin {
    /// Bin type.
    pub bin_type_id: BinTypeId,
    /// Number of copies.
    pub copies: BinPos,
    /// Items.
    pub items: Vec<SolutionItem>,
    /// For each group, weight.
    pub weight: Vec<Weight>,
    /// For each group, sum of the x coordinate times the weight of the items.
    pub weight_weighted_sum: Vec<Weight>,
    /// Resource consumption, indexed by resource id.
    pub resource_consumption: Vec<f64>,
    /// Leftover value of the bin (see [`leftover_value`]).
    pub leftover_value: f64,
    /// Staircase leftover value of the bin (area of the bin not dominated by
    /// an item).
    pub staircase_leftover_value: Area,
}

impl SolutionBin {
    pub fn new(bin_type_id: BinTypeId, copies: BinPos) -> Self {
        SolutionBin {
            bin_type_id,
            copies,
            items: Vec::new(),
            weight: Vec::new(),
            weight_weighted_sum: Vec::new(),
            resource_consumption: Vec::new(),
            leftover_value: 0.0,
            staircase_leftover_value: 0,
        }
    }
}

impl PartialEq for SolutionBin {
    /// Upstream `operator==` compares the bin type and the items only.
    fn eq(&self, other: &Self) -> bool {
        self.bin_type_id == other.bin_type_id && self.items == other.items
    }
}

/// Solution of a `rectangle` instance: bins and placed items.
#[derive(Clone, Debug)]
pub struct Solution<'a> {
    instance: &'a Instance,

    bins: Vec<SolutionBin>,
    number_of_bins: BinPos,
    number_of_items: ItemPos,
    area: Area,
    last_leftover_value: f64,
    last_staircase_leftover_value: Area,
    leftover_value_loss: f64,
    net_cost: Profit,
    staircase_dominated_area: Area,
    bin_area: Area,
    bin_weight: Weight,
    item_area: Area,
    item_weight: Weight,
    item_profit: Profit,
    bin_cost: Profit,
    x_max: Length,
    y_max: Length,
    bin_copies: Vec<BinPos>,
    item_copies: Vec<ItemPos>,
    number_of_infeasible_item_copies_min: ItemPos,
    item_copies_feasible: bool,
    resource_feasible: bool,
    middle_axle_overweight: f64,
    rear_axle_overweight: f64,
    feasible: bool,
}

impl<'a> Solution<'a> {
    /// Empty solution.
    pub fn new(instance: &'a Instance) -> Self {
        let mut number_of_infeasible_item_copies_min: ItemPos = 0;
        for item_type in instance.item_types() {
            if item_type.copies_min > 0 {
                number_of_infeasible_item_copies_min += 1;
            }
        }
        Solution {
            instance,
            bins: Vec::new(),
            number_of_bins: 0,
            number_of_items: 0,
            area: 0,
            last_leftover_value: 0.0,
            last_staircase_leftover_value: 0,
            leftover_value_loss: 0.0,
            net_cost: 0.0,
            staircase_dominated_area: 0,
            bin_area: 0,
            bin_weight: 0.0,
            item_area: 0,
            item_weight: 0.0,
            item_profit: 0.0,
            bin_cost: 0.0,
            x_max: 0,
            y_max: 0,
            bin_copies: vec![0; instance.number_of_bin_types() as usize],
            item_copies: vec![0; instance.number_of_item_types() as usize],
            number_of_infeasible_item_copies_min,
            item_copies_feasible: true,
            resource_feasible: true,
            middle_axle_overweight: 0.0,
            rear_axle_overweight: 0.0,
            feasible: number_of_infeasible_item_copies_min == 0,
        }
    }

    /// Instance of the solution.
    pub fn instance(&self) -> &'a Instance {
        self.instance
    }

    // Getters: feasibility.

    /// Feasibility of the solution (built-in constraints).
    pub fn feasible(&self) -> bool {
        self.feasible
    }

    // Getters: bins.

    /// Number of bins in the solution.
    pub fn number_of_bins(&self) -> BinPos {
        self.number_of_bins
    }

    /// Number of different bins in the solution.
    pub fn number_of_different_bins(&self) -> BinPos {
        self.bins.len() as BinPos
    }

    /// A bin.
    pub fn bin(&self, bin_pos: BinPos) -> &SolutionBin {
        &self.bins[bin_pos as usize]
    }

    /// The bins.
    pub fn bins(&self) -> &[SolutionBin] {
        &self.bins
    }

    /// Number of copies of a bin type in the solution.
    pub fn bin_copies(&self, bin_type_id: BinTypeId) -> BinPos {
        self.bin_copies[bin_type_id as usize]
    }

    /// Cost of the solution.
    pub fn cost(&self) -> Profit {
        self.bin_cost
    }

    /// Total area of the bins of the solution.
    pub fn bin_area(&self) -> Area {
        self.bin_area
    }

    /// Total weight of the bins of the solution.
    pub fn bin_weight(&self) -> Weight {
        self.bin_weight
    }

    // Getters: items.

    /// Number of items in the solution.
    pub fn number_of_items(&self) -> ItemPos {
        self.number_of_items
    }

    /// Return `true` iff the solution contains all the items.
    pub fn full(&self) -> bool {
        self.number_of_items() == self.instance.number_of_items()
    }

    /// Total area of the items of the solution.
    pub fn item_area(&self) -> Area {
        self.item_area
    }

    /// Profit of the solution.
    pub fn profit(&self) -> Profit {
        self.item_profit
    }

    /// Number of copies of an item type in the solution.
    pub fn item_copies(&self, item_type_id: ItemTypeId) -> ItemPos {
        self.item_copies[item_type_id as usize]
    }

    /// Number of item types for which fewer than `copies_min` copies have been
    /// packed.
    pub fn number_of_infeasible_item_copies_min(&self) -> ItemPos {
        self.number_of_infeasible_item_copies_min
    }

    /// Return `true` iff no item type has been packed more than `copies` times.
    pub fn item_copies_feasible(&self) -> bool {
        self.item_copies_feasible
    }

    /// Return `true` iff the solution satisfies the resource capacity
    /// constraints.
    pub fn resource_feasible(&self) -> bool {
        self.resource_feasible
    }

    /// Total weight of the items of the solution.
    pub fn item_weight(&self) -> Weight {
        self.item_weight
    }

    // Getters: others.

    /// Maximum x of the last bin of the solution.
    pub fn x_max(&self) -> Length {
        self.x_max
    }

    /// Maximum y of the last bin of the solution.
    pub fn y_max(&self) -> Length {
        self.y_max
    }

    /// Value of the leftover of the last bin.
    pub fn leftover_value(&self) -> f64 {
        self.last_leftover_value
    }

    /// Staircase leftover value of the last bin.
    pub fn staircase_leftover_value(&self) -> Area {
        self.last_staircase_leftover_value
    }

    /// Sum of the leftover values of all the bins of the instance.
    pub fn total_leftover_value(&self) -> f64 {
        let mut value = 0.0;
        for bin_type_id in 0..self.instance.number_of_bin_types() {
            let bin_type = self.instance.bin_type(bin_type_id);
            value += bin_type.copies as f64
                * leftover_value(
                    self.instance.parameters().leftover_value_type,
                    self.instance.parameters().leftover_mode,
                    bin_type.rect.x,
                    bin_type.rect.y,
                    0,
                    0,
                );
        }
        value - self.leftover_value_loss
    }

    /// Net cost of the solution, for `VariableSizedBinPackingWithLeftovers`.
    pub fn net_cost(&self) -> Profit {
        self.net_cost
    }

    /// Return `true` iff the leftovers of the solution are better than the
    /// ones of another solution of the same instance.
    pub fn leftovers_better(&self, solution: &Solution<'_>) -> bool {
        let leftover_value_type = self.instance.parameters().leftover_value_type;
        if strictly_greater_leftover_value(
            leftover_value_type,
            solution.leftover_value_loss,
            self.leftover_value_loss,
        ) {
            return true;
        }
        if strictly_greater_leftover_value(
            leftover_value_type,
            self.leftover_value_loss,
            solution.leftover_value_loss,
        ) {
            return false;
        }
        self.staircase_dominated_area < solution.staircase_dominated_area
    }

    /// Sum of the staircase leftover values of all the bins of the instance.
    pub fn total_staircase_leftover_value(&self) -> Area {
        self.instance.bin_area() - self.staircase_dominated_area
    }

    /// Area used by the solution: the area of the bins minus the leftover.
    pub fn area(&self) -> Area {
        self.area
    }

    /// Area load.
    pub fn area_load(&self) -> f64 {
        if self.instance.bin_area() == 0 {
            0.0
        } else {
            self.item_area() as f64 / self.instance.bin_area() as f64
        }
    }

    /// Weight load.
    pub fn weight_load(&self) -> f64 {
        if self.instance.bin_weight() == 0.0 {
            0.0
        } else {
            self.item_weight() / self.instance.bin_weight()
        }
    }

    /// Waste of the solution.
    pub fn waste(&self) -> Area {
        self.area - self.item_area()
    }

    /// Fraction of waste of the solution.
    pub fn waste_percentage(&self) -> f64 {
        if self.area == 0 {
            0.0
        } else {
            self.waste() as f64 / self.area as f64
        }
    }

    /// Waste of the solution including the residual.
    pub fn full_waste(&self) -> Area {
        self.instance.bin_area() - self.item_area()
    }

    /// Fraction of waste of the solution including the residual.
    pub fn full_waste_percentage(&self) -> f64 {
        if self.instance.bin_area() == 0 {
            0.0
        } else {
            self.full_waste() as f64 / self.instance.bin_area() as f64
        }
    }

    /// Middle axle overweight.
    pub fn middle_axle_overweight(&self) -> f64 {
        self.middle_axle_overweight
    }

    /// Rear axle overweight.
    pub fn rear_axle_overweight(&self) -> f64 {
        self.rear_axle_overweight
    }

    /// Load of the least loaded bin (in terms of area).
    pub fn least_load(&self) -> f64 {
        if self.number_of_bins() == 0 {
            return 0.0;
        }
        let mut least_load = f64::INFINITY;
        for bin in &self.bins {
            let mut load = 0.0;
            for item in &bin.items {
                load += self.instance.item_type(item.item_type_id).area() as f64;
            }
            load /= self.instance.bin_type(bin.bin_type_id).area() as f64;
            if least_load > load {
                least_load = load;
            }
        }
        least_load
    }

    /// "Adjusted" number of bins: `number_of_bins - 1 + least_load`.
    pub fn adjusted_number_of_bins(&self) -> f64 {
        if self.number_of_bins() == 0 {
            0.0
        } else {
            self.number_of_bins() as f64 - 1.0 + self.least_load()
        }
    }

    // Comparison.

    /// Return `true` iff the solution is strictly worse than `solution`
    /// (port of upstream `Solution::operator<`, which is used as a "worse
    /// than" ordering: `sequential_value_correction` does `if (best <
    /// solution) best = solution`). Objectives the upstream operator does not
    /// support are never ordered.
    pub fn is_worse_than(&self, solution: &Solution<'_>) -> bool {
        if !solution.feasible {
            return false;
        }
        if !self.feasible {
            return true;
        }

        match self.instance.objective() {
            Objective::BinPacking => solution.number_of_bins() < self.number_of_bins(),
            Objective::BinPackingWithLeftovers => {
                if solution.number_of_bins() != self.number_of_bins() {
                    return solution.number_of_bins() < self.number_of_bins();
                }
                let leftover_value_type = self.instance.parameters().leftover_value_type;
                if strictly_greater_leftover_value(
                    leftover_value_type,
                    solution.leftover_value(),
                    self.leftover_value(),
                ) {
                    return true;
                }
                if strictly_greater_leftover_value(
                    leftover_value_type,
                    self.leftover_value(),
                    solution.leftover_value(),
                ) {
                    return false;
                }
                if solution.staircase_leftover_value() != self.staircase_leftover_value() {
                    return solution.staircase_leftover_value() > self.staircase_leftover_value();
                }
                if !self.instance.parameters().leftover_all_bins {
                    return false;
                }
                if strictly_greater_leftover_value(
                    leftover_value_type,
                    self.leftover_value_loss,
                    solution.leftover_value_loss,
                ) {
                    return true;
                }
                if strictly_greater_leftover_value(
                    leftover_value_type,
                    solution.leftover_value_loss,
                    self.leftover_value_loss,
                ) {
                    return false;
                }
                solution.staircase_dominated_area < self.staircase_dominated_area
            }
            Objective::OpenDimensionX => solution.x_max() < self.x_max(),
            Objective::OpenDimensionY => solution.y_max() < self.y_max(),
            Objective::Knapsack | Objective::Feasibility => {
                strictly_greater_profit(solution.profit(), self.profit())
            }
            Objective::VariableSizedBinPacking => {
                strictly_lesser_cost(solution.cost(), self.cost())
            }
            Objective::VariableSizedBinPackingWithLeftovers => {
                if strictly_lesser_cost(solution.net_cost(), self.net_cost()) {
                    return true;
                }
                if strictly_lesser_cost(self.net_cost(), solution.net_cost()) {
                    return false;
                }
                solution.staircase_dominated_area < self.staircase_dominated_area
            }
            Objective::SequentialOneDimensionalRectangleSubproblem => {
                if !equal_profit(solution.profit(), self.profit()) {
                    return strictly_greater_profit(solution.profit(), self.profit());
                }
                let solution_overweight =
                    solution.middle_axle_overweight() + solution.rear_axle_overweight();
                let self_overweight = self.middle_axle_overweight() + self.rear_axle_overweight();
                if solution_overweight != self_overweight {
                    return solution_overweight < self_overweight;
                }
                solution.x_max() < self.x_max()
            }
            _ => false,
        }
    }

    // Modification.

    /// Append a single bin of `solution` (at `bin_pos`) to this solution.
    pub fn append_bin(
        &mut self,
        solution: &Solution<'_>,
        bin_pos: BinPos,
        copies: BinPos,
        bin_type_ids: Option<&[BinTypeId]>,
        item_type_ids: Option<&[ItemTypeId]>,
    ) -> Result<()> {
        let bin_old = solution.bin(bin_pos);
        let bin_type_id = match bin_type_ids {
            Some(map) => *map.get(bin_old.bin_type_id as usize).ok_or_else(|| {
                Error::invalid(format!(
                    "missing bin type mapping for bin type {}.",
                    bin_old.bin_type_id
                ))
            })?,
            None => bin_old.bin_type_id,
        };
        if bin_type_id < 0 || bin_type_id >= self.instance.number_of_bin_types() {
            return Err(Error::invalid(format!(
                "invalid mapped 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id,
                self.instance.number_of_bin_types()
            )));
        }
        let mut bin = SolutionBin::new(bin_type_id, copies);
        for item in &bin_old.items {
            let mut item = *item;
            if let Some(map) = item_type_ids {
                item.item_type_id = *map.get(item.item_type_id as usize).ok_or_else(|| {
                    Error::invalid(format!(
                        "missing item type mapping for item type {}.",
                        item.item_type_id
                    ))
                })?;
            }
            if item.item_type_id < 0 || item.item_type_id >= self.instance.number_of_item_types() {
                return Err(Error::invalid(format!(
                    "invalid mapped 'item_type_id'; item_type_id: {}; number of item types: {}.",
                    item.item_type_id,
                    self.instance.number_of_item_types()
                )));
            }
            bin.items.push(item);
        }
        self.bins.push(bin);
        self.update_indicators(self.bins.len() as BinPos - 1);
        Ok(())
    }

    /// Append every bin of `solution` to this solution.
    pub fn append_bins(
        &mut self,
        solution: &Solution<'_>,
        bin_type_ids: Option<&[BinTypeId]>,
        item_type_ids: Option<&[ItemTypeId]>,
    ) -> Result<()> {
        for bin_pos in 0..solution.number_of_different_bins() {
            let copies = solution.bin(bin_pos).copies;
            self.append_bin(solution, bin_pos, copies, bin_type_ids, item_type_ids)?;
        }
        Ok(())
    }

    /// Append `copies` empty (no items) bins of bin type `bin_type_id` to this
    /// solution.
    pub fn append_empty_bin(&mut self, bin_type_id: BinTypeId, copies: BinPos) -> Result<()> {
        if bin_type_id < 0 || bin_type_id >= self.instance.number_of_bin_types() {
            return Err(Error::invalid(format!(
                "invalid 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id,
                self.instance.number_of_bin_types()
            )));
        }
        self.bins.push(SolutionBin::new(bin_type_id, copies));
        self.update_indicators(self.bins.len() as BinPos - 1);
        Ok(())
    }

    /// Update the indicators after bin `bin_pos` has been added (port of
    /// upstream `Solution::update_indicators`).
    fn update_indicators(&mut self, bin_pos: BinPos) {
        let instance = self.instance;
        let number_of_different_bins = self.bins.len() as BinPos;
        let index = bin_pos as usize;
        let bin_type_id = self.bins[index].bin_type_id;
        let bin_type = instance.bin_type(bin_type_id);
        let number_of_groups = instance.number_of_groups() as usize;
        let number_of_item_types = instance.number_of_item_types() as usize;
        let leftover_mode = instance.parameters().leftover_mode;
        let leftover_value_type = instance.parameters().leftover_value_type;

        let mut item_area_delta: Area = 0;
        let mut item_weight_delta: Weight = 0.0;
        let mut item_profit_delta: Profit = 0.0;
        let mut number_of_items_delta: ItemPos = 0;
        let mut item_copies_delta = vec![0 as ItemPos; number_of_item_types];
        let mut resource_feasible = true;
        let mut middle_axle_overweight: f64 = 0.0;
        let mut rear_axle_overweight: f64 = 0.0;
        let mut bin_x_max: Length = 0;
        let mut bin_y_max: Length = 0;
        let mut staircase = Staircase2D::new();

        let bin = &mut self.bins[index];
        bin.weight = vec![0.0; number_of_groups];
        bin.weight_weighted_sum = vec![0.0; number_of_groups];
        bin.resource_consumption = vec![0.0; bin_type.number_of_resources() as usize];

        let copies = bin.copies;
        let mut item_type_copies_in_bin = vec![0 as ItemPos; number_of_item_types];
        for item in &bin.items {
            let item_type = instance.item_type(item.item_type_id);
            let xe = item.bl_corner.x + item_type.x(item.rotate);
            let ye = item.bl_corner.y + item_type.y(item.rotate);

            item_area_delta += copies * item_type.area();
            item_weight_delta += copies as f64 * item_type.weight;
            item_profit_delta += copies as f64 * item_type.profit;
            number_of_items_delta += copies;
            item_copies_delta[item.item_type_id as usize] += copies;

            for consumption in &item_type.resources[bin_type_id as usize] {
                let resource_id = consumption.resource_id as usize;
                let resource = bin_type.resource(consumption.resource_id);
                let schedule = &resource.item_consumptions[consumption.consumption_pos].1;
                let previous_consumption = bin.resource_consumption[resource_id];
                bin.resource_consumption[resource_id] += schedule_consumption(
                    schedule,
                    item_type_copies_in_bin[item.item_type_id as usize],
                );
                if strictly_greater_resource(
                    bin.resource_consumption[resource_id],
                    resource.capacity,
                    resource.tolerance,
                ) {
                    if resource.penalize {
                        if !strictly_greater_resource(
                            previous_consumption,
                            resource.capacity,
                            resource.tolerance,
                        ) {
                            item_profit_delta -= resource.penalty;
                        }
                    } else {
                        resource_feasible = false;
                    }
                }
            }
            item_type_copies_in_bin[item.item_type_id as usize] += 1;

            middle_axle_overweight = 0.0;
            rear_axle_overweight = 0.0;
            for group_id in 0..=item_type.group_id {
                let group_index = group_id as usize;
                bin.weight[group_index] += item_type.weight;
                bin.weight_weighted_sum[group_index] += (item.bl_corner.x as f64
                    + (xe - item.bl_corner.x) as f64 / 2.0)
                    * item_type.weight;
                let axle_weights = bin_type.semi_trailer_truck_data.compute_axle_weights(
                    bin.weight_weighted_sum[group_index],
                    bin.weight[group_index],
                );
                if strictly_greater_weight(
                    axle_weights.0,
                    bin_type.semi_trailer_truck_data.middle_axle_maximum_weight,
                    instance.weight_tolerance(),
                ) {
                    middle_axle_overweight += axle_weights.0
                        - bin_type.semi_trailer_truck_data.middle_axle_maximum_weight;
                }
                if strictly_greater_weight(
                    axle_weights.1,
                    bin_type.semi_trailer_truck_data.rear_axle_maximum_weight,
                    instance.weight_tolerance(),
                ) {
                    rear_axle_overweight +=
                        axle_weights.1 - bin_type.semi_trailer_truck_data.rear_axle_maximum_weight;
                }
            }

            bin_x_max = bin_x_max.max(xe);
            bin_y_max = bin_y_max.max(ye);
            match leftover_mode {
                LeftoverMode::Area | LeftoverMode::AreaCut | LeftoverMode::Staircase => {
                    staircase.add(xe, ye);
                }
                LeftoverMode::X => staircase.add(xe, bin_type.rect.y),
                LeftoverMode::Y => staircase.add(bin_type.rect.x, ye),
            }
        }

        let used_area = match leftover_mode {
            LeftoverMode::Area | LeftoverMode::AreaCut => bin_x_max * bin_y_max,
            LeftoverMode::Staircase => staircase.area(),
            LeftoverMode::X => bin_x_max * bin_type.rect.y,
            LeftoverMode::Y => bin_type.rect.x * bin_y_max,
        };
        bin.leftover_value = if leftover_mode == LeftoverMode::Staircase {
            staircase_leftover_value(
                leftover_value_type,
                bin_type.rect.x,
                bin_type.rect.y,
                staircase.extents(),
            )
        } else {
            leftover_value(
                leftover_value_type,
                leftover_mode,
                bin_type.rect.x,
                bin_type.rect.y,
                bin_x_max,
                bin_y_max,
            )
        };
        bin.staircase_leftover_value = bin_type.area() - staircase.area();

        let empty_bin_leftover_value = leftover_value(
            leftover_value_type,
            leftover_mode,
            bin_type.rect.x,
            bin_type.rect.y,
            0,
            0,
        );
        let leftover_value_loss = copies as f64 * (empty_bin_leftover_value - bin.leftover_value);
        let net_cost = copies as f64
            * (bin_type.cost - instance.leftover_refund(bin_type_id, bin.leftover_value));
        let staircase_dominated_area = copies * staircase.area();
        let bin_leftover_value = bin.leftover_value;
        let bin_staircase_leftover_value = bin.staircase_leftover_value;
        let bin_area = bin_type.area();

        self.bin_copies[bin_type_id as usize] += copies;
        self.number_of_bins += copies;
        self.bin_cost += copies as f64 * bin_type.cost;
        self.bin_weight += copies as f64 * bin_type.maximum_weight;
        self.bin_area += copies * bin_area;
        self.x_max = 0;
        self.y_max = 0;
        self.item_area += item_area_delta;
        self.item_weight += item_weight_delta;
        self.item_profit += item_profit_delta;
        self.number_of_items += number_of_items_delta;
        for (item_type_id, delta) in item_copies_delta.iter().enumerate() {
            self.item_copies[item_type_id] += *delta;
        }
        self.resource_feasible = self.resource_feasible && resource_feasible;
        self.middle_axle_overweight = middle_axle_overweight;
        self.rear_axle_overweight = rear_axle_overweight;
        self.leftover_value_loss += leftover_value_loss;
        self.net_cost += net_cost;
        self.staircase_dominated_area += staircase_dominated_area;
        if bin_pos == number_of_different_bins - 1 {
            self.x_max = bin_x_max;
            self.y_max = bin_y_max;
            self.area = self.bin_area - (bin_area - used_area);
            self.last_leftover_value = bin_leftover_value;
            self.last_staircase_leftover_value = bin_staircase_leftover_value;
        }

        self.number_of_infeasible_item_copies_min = 0;
        self.item_copies_feasible = true;
        for item_type_id in 0..number_of_item_types as ItemTypeId {
            let item_type = instance.item_type(item_type_id);
            if self.item_copies[item_type_id as usize] < item_type.copies_min {
                self.number_of_infeasible_item_copies_min += 1;
            }
            if self.item_copies[item_type_id as usize] > item_type.copies {
                self.item_copies_feasible = false;
            }
        }
        self.feasible = self.item_copies_feasible
            && self.resource_feasible
            && (self.number_of_infeasible_item_copies_min == 0);
    }

    // Validation.

    /// Validate the solution: item types and copies, rotations, bin bounds,
    /// defects, item/item spacing, weights and resources.
    ///
    /// Port addition: upstream `Solution` only aggregates the per-bin
    /// indicators and lets the algorithms guarantee the geometry; this method
    /// makes the checks explicit (used by the port's tests).
    pub fn check(&self) -> Result<()> {
        let instance = self.instance;
        let spacing = instance.item_item_minimum_spacing();
        let number_of_item_types = instance.number_of_item_types();

        for (bin_pos, bin) in self.bins.iter().enumerate() {
            if bin.bin_type_id < 0 || bin.bin_type_id >= instance.number_of_bin_types() {
                return Err(Error::invalid(format!(
                    "bin {} has invalid bin type {}.",
                    bin_pos, bin.bin_type_id
                )));
            }
            let bin_type = instance.bin_type(bin.bin_type_id);
            let mut placed: Vec<(SolutionItem, Rectangle)> = Vec::with_capacity(bin.items.len());
            for (item_pos, item) in bin.items.iter().enumerate() {
                if item.item_type_id < 0 || item.item_type_id >= number_of_item_types {
                    return Err(Error::invalid(format!(
                        "bin {} item {} has invalid item type {}.",
                        bin_pos, item_pos, item.item_type_id
                    )));
                }
                let item_type = instance.item_type(item.item_type_id);
                if item.rotate && item_type.oriented {
                    return Err(Error::invalid(format!(
                        "bin {} item {}: item type {} cannot be rotated.",
                        bin_pos, item_pos, item.item_type_id
                    )));
                }
                let rect = Rectangle::new(item_type.x(item.rotate), item_type.y(item.rotate));
                if item.bl_corner.x < 0
                    || item.bl_corner.y < 0
                    || item.bl_corner.x + rect.x > bin_type.rect.x
                    || item.bl_corner.y + rect.y > bin_type.rect.y
                {
                    return Err(Error::invalid(format!(
                        "bin {} item {} (item type {}) does not fit in the bin; bl ({}, {}), \
                         size {} x {}, bin {} x {}.",
                        bin_pos,
                        item_pos,
                        item.item_type_id,
                        item.bl_corner.x,
                        item.bl_corner.y,
                        rect.x,
                        rect.y,
                        bin_type.rect.x,
                        bin_type.rect.y
                    )));
                }
                for defect in &bin_type.defects {
                    if rect_intersection(item.bl_corner, rect, defect.pos, defect.rect) {
                        return Err(Error::invalid(format!(
                            "bin {} item {} (item type {}) intersects defect {} of bin type {}.",
                            bin_pos, item_pos, item.item_type_id, defect, bin.bin_type_id
                        )));
                    }
                }
                for (previous_pos, (previous_item, previous_rect)) in placed.iter().enumerate() {
                    let separated = item.bl_corner.x + rect.x + spacing
                        <= previous_item.bl_corner.x
                        || previous_item.bl_corner.x + previous_rect.x + spacing
                            <= item.bl_corner.x
                        || item.bl_corner.y + rect.y + spacing <= previous_item.bl_corner.y
                        || previous_item.bl_corner.y + previous_rect.y + spacing
                            <= item.bl_corner.y;
                    if !separated {
                        return Err(Error::invalid(format!(
                            "bin {} items {} and {} overlap (minimum spacing {}).",
                            bin_pos, previous_pos, item_pos, spacing
                        )));
                    }
                }
                placed.push((*item, rect));
            }

            // Weight constraints.
            if bin_type.maximum_weight.is_finite() {
                let mut total_weight = 0.0;
                for item in &bin.items {
                    total_weight += instance.item_type(item.item_type_id).weight;
                }
                if strictly_greater_weight(
                    total_weight,
                    bin_type.maximum_weight,
                    instance.weight_tolerance(),
                ) {
                    return Err(Error::invalid(format!(
                        "bin {} weight {} exceeds the maximum weight {} of bin type {}.",
                        bin_pos, total_weight, bin_type.maximum_weight, bin.bin_type_id
                    )));
                }
                if bin.weight.len() >= instance.number_of_groups() as usize {
                    for group_id in 0..instance.number_of_groups() {
                        if !instance.check_weight_constraints(group_id) {
                            continue;
                        }
                        let weight = bin.weight[group_id as usize];
                        if strictly_greater_weight(
                            weight,
                            bin_type.maximum_weight,
                            instance.weight_tolerance(),
                        ) {
                            return Err(Error::invalid(format!(
                                "bin {} weight {} of group {} exceeds the maximum weight {} of \
                                 bin type {}.",
                                bin_pos, weight, group_id, bin_type.maximum_weight, bin.bin_type_id
                            )));
                        }
                    }
                }
            }

            // Resources.
            for resource_id in 0..bin_type.number_of_resources() {
                let resource = bin_type.resource(resource_id);
                let consumption = bin
                    .resource_consumption
                    .get(resource_id as usize)
                    .copied()
                    .unwrap_or(0.0);
                if !resource.penalize
                    && strictly_greater_resource(consumption, resource.capacity, resource.tolerance)
                {
                    return Err(Error::invalid(format!(
                        "bin {} consumption {} exceeds the capacity {} of resource {} of bin \
                         type {}.",
                        bin_pos, consumption, resource.capacity, resource_id, bin.bin_type_id
                    )));
                }
            }
        }

        for item_type_id in 0..number_of_item_types {
            let copies = self.item_copies[item_type_id as usize];
            if copies > instance.item_type(item_type_id).copies {
                return Err(Error::invalid(format!(
                    "item type {} is packed {} times but only has {} copies.",
                    item_type_id,
                    copies,
                    instance.item_type(item_type_id).copies
                )));
            }
        }

        Ok(())
    }

    /// Return `true` iff [`Self::check`] succeeds.
    pub fn geometry_feasible(&self) -> bool {
        self.check().is_ok()
    }

    // Export.

    /// Certificate of the solution (mirrors upstream `Solution::write`).
    pub fn write_certificate(&self) -> String {
        let mut out = String::from("TYPE,ID,COPIES,BIN,X,Y,LX,LY,GROUP_ID\n");
        for bin_pos in 0..self.number_of_different_bins() {
            let bin = &self.bins[bin_pos as usize];
            let bin_type = self.instance.bin_type(bin.bin_type_id);
            let _ = writeln!(
                out,
                "BIN,{},{},{},0,0,{},{},",
                bin.bin_type_id, bin.copies, bin_pos, bin_type.rect.x, bin_type.rect.y
            );
            for (defect_id, defect) in bin_type.defects.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "DEFECT,{},{},{},{},{},{},{},",
                    defect_id,
                    bin.copies,
                    bin_pos,
                    defect.pos.x,
                    defect.pos.y,
                    defect.rect.x,
                    defect.rect.y
                );
            }
            for item in &bin.items {
                let item_type = self.instance.item_type(item.item_type_id);
                let _ = writeln!(
                    out,
                    "ITEM,{},{},{},{},{},{},{},{}",
                    item.item_type_id,
                    bin.copies,
                    bin_pos,
                    item.bl_corner.x,
                    item.bl_corner.y,
                    if !item.rotate {
                        item_type.rect.x
                    } else {
                        item_type.rect.y
                    },
                    if !item.rotate {
                        item_type.rect.y
                    } else {
                        item_type.rect.x
                    },
                    item_type.group_id
                );
            }
        }
        out
    }

    /// Write the certificate to a file.
    pub fn write_certificate_file(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        std::fs::write(path, self.write_certificate()).map_err(|error| Error::io(path, error))
    }

    /// JSON representation of the solution (mirrors upstream
    /// `Solution::to_json`).
    pub fn to_json(&self) -> Value {
        json!({
            "NumberOfItems": self.number_of_items(),
            "ItemArea": self.item_area(),
            "ItemWeight": self.item_weight(),
            "ItemProfit": self.profit(),
            "NumberOfBins": self.number_of_bins(),
            "BinArea": self.bin_area(),
            "BinWeight": self.bin_weight(),
            "BinCost": self.cost(),
            "Waste": self.waste(),
            "WastePercentage": self.waste_percentage(),
            "FullWaste": self.full_waste(),
            "FullWastePercentage": self.full_waste_percentage(),
            "AreaLoad": self.area_load(),
            "WeightLoad": self.weight_load(),
            "XMax": self.x_max(),
            "YMax": self.y_max(),
            "LeftoverValue": self.leftover_value(),
            "StaircaseLeftoverValue": self.staircase_leftover_value(),
            "TotalLeftoverValue": self.total_leftover_value(),
            "NetCost": self.net_cost(),
            "TotalStaircaseLeftoverValue": self.total_staircase_leftover_value(),
        })
    }

    /// Formatted output of the solution.
    pub fn format(&self, verbosity_level: i32) -> String {
        let mut out = String::new();
        if verbosity_level >= 1 {
            let _ = writeln!(
                out,
                "Number of items:                 {}/{}",
                self.number_of_items(),
                self.instance.number_of_items()
            );
            let _ = writeln!(
                out,
                "Item area:                       {}/{}",
                self.item_area(),
                self.instance.item_area()
            );
            let _ = writeln!(
                out,
                "Item weight:                     {}/{}",
                self.item_weight(),
                self.instance.item_weight()
            );
            let _ = writeln!(
                out,
                "Item profit:                     {}/{}",
                self.profit(),
                self.instance.item_profit()
            );
            let _ = writeln!(
                out,
                "Number of bins:                  {}/{}",
                self.number_of_bins(),
                self.instance.number_of_bins()
            );
            let _ = writeln!(
                out,
                "Bin area:                        {}/{}",
                self.bin_area(),
                self.instance.bin_area()
            );
            let _ = writeln!(
                out,
                "Bin weight:                      {}/{}",
                self.bin_weight(),
                self.instance.bin_weight()
            );
            let _ = writeln!(out, "Bin cost:                        {}", self.cost());
            let _ = writeln!(out, "Waste:                           {}", self.waste());
            let _ = writeln!(
                out,
                "Waste (%):                       {}",
                100.0 * self.waste_percentage()
            );
            let _ = writeln!(
                out,
                "Full waste:                      {}",
                self.full_waste()
            );
            let _ = writeln!(
                out,
                "Full waste (%):                  {}",
                100.0 * self.full_waste_percentage()
            );
            let _ = writeln!(out, "Area load:                       {}", self.area_load());
            let _ = writeln!(
                out,
                "Weight load:                     {}",
                self.weight_load()
            );
            let _ = writeln!(out, "X max:                           {}", self.x_max());
            let _ = writeln!(out, "Y max:                           {}", self.y_max());
            let _ = writeln!(
                out,
                "Leftover value:                  {}",
                self.leftover_value()
            );
            let _ = writeln!(
                out,
                "Staircase leftover value:        {}",
                self.staircase_leftover_value()
            );
            let _ = writeln!(
                out,
                "Total leftover value:            {}",
                self.total_leftover_value()
            );
            let _ = writeln!(out, "Net cost:                        {}", self.net_cost());
            let _ = writeln!(
                out,
                "Total staircase leftover value:  {}",
                self.total_staircase_leftover_value()
            );
        }

        if verbosity_level >= 2 {
            out.push('\n');
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}",
                "Bin", "Type", "Copies", "Weight", "# items"
            );
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}",
                "---", "----", "------", "------", "-------"
            );
            for bin_pos in 0..self.number_of_different_bins() {
                let bin = self.bin(bin_pos);
                let weight = bin.weight.first().copied().unwrap_or(0.0);
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}",
                    bin_pos,
                    bin.bin_type_id,
                    bin.copies,
                    weight,
                    bin.items.len()
                );
            }
        }

        if verbosity_level >= 3 {
            out.push('\n');
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "Bin", "Item", "Rotate", "X", "Y", "Width", "Height", "Weight"
            );
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                "---", "----", "------", "-", "-", "-----", "-------", "-------"
            );
            for bin_pos in 0..self.number_of_different_bins() {
                let bin = self.bin(bin_pos);
                for item in &bin.items {
                    let item_type = self.instance.item_type(item.item_type_id);
                    let _ = writeln!(
                        out,
                        "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
                        bin_pos,
                        item.item_type_id,
                        item.rotate as i32,
                        item.bl_corner.x,
                        item.bl_corner.y,
                        item_type.rect.x,
                        item_type.rect.y,
                        item_type.weight
                    );
                }
            }

            out.push('\n');
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}",
                "Item type", "X", "Y", "Weight", "Copies"
            );
            let _ = writeln!(
                out,
                "{:>12}{:>12}{:>12}{:>12}{:>12}",
                "---------", "-", "-", "------", "------"
            );
            for item_type_id in 0..self.instance.number_of_item_types() {
                let item_type = self.instance.item_type(item_type_id);
                let _ = writeln!(
                    out,
                    "{:>12}{:>12}{:>12}{:>12}{:>12}",
                    item_type_id,
                    item_type.rect.x,
                    item_type.rect.y,
                    item_type.weight,
                    self.item_copies(item_type_id)
                );
            }
        }
        out
    }
}

impl fmt::Display for Solution<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format(1))
    }
}

////////////////////////////////////////////////////////////////////////////////
/////////////////////////////// SolutionBuilder ////////////////////////////////
////////////////////////////////////////////////////////////////////////////////

/// Builder of a [`Solution`], including the certificate reader.
pub struct SolutionBuilder<'a> {
    solution: Solution<'a>,
}

impl<'a> SolutionBuilder<'a> {
    /// New builder for an instance.
    pub fn new(instance: &'a Instance) -> Self {
        SolutionBuilder {
            solution: Solution::new(instance),
        }
    }

    /// Instance of the solution.
    pub fn instance(&self) -> &'a Instance {
        self.solution.instance
    }

    /// Add a bin at the end of the solution.
    pub fn add_bin(&mut self, bin_type_id: BinTypeId, copies: BinPos) -> Result<BinPos> {
        let instance = self.solution.instance;
        if bin_type_id < 0 || bin_type_id >= instance.number_of_bin_types() {
            return Err(Error::invalid(format!(
                "invalid 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                bin_type_id,
                instance.number_of_bin_types()
            )));
        }
        self.solution
            .bins
            .push(SolutionBin::new(bin_type_id, copies));
        Ok(self.solution.bins.len() as BinPos - 1)
    }

    /// Add an item to a bin.
    pub fn add_item(
        &mut self,
        bin_pos: BinPos,
        item_type_id: ItemTypeId,
        bl_corner: Point,
        rotate: bool,
    ) -> Result<()> {
        let instance = self.solution.instance;
        if bin_pos < 0 || bin_pos >= self.solution.bins.len() as BinPos {
            return Err(Error::invalid(format!(
                "invalid 'bin_pos'; bin_pos: {}; number of different bins: {}.",
                bin_pos,
                self.solution.bins.len()
            )));
        }
        if item_type_id < 0 || item_type_id >= instance.number_of_item_types() {
            return Err(Error::invalid(format!(
                "invalid 'item_type_id'; item_type_id: {}; number of item types: {}.",
                item_type_id,
                instance.number_of_item_types()
            )));
        }
        let item_type = instance.item_type(item_type_id);
        if rotate && item_type.oriented {
            return Err(Error::invalid(format!(
                "item type {} cannot be rotated.",
                item_type_id
            )));
        }
        self.solution.bins[bin_pos as usize]
            .items
            .push(SolutionItem::new(item_type_id, bl_corner, rotate));
        Ok(())
    }

    /// Read a solution from a certificate file.
    pub fn read_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let content = std::fs::read_to_string(path).map_err(|error| Error::io(path, error))?;
        self.read(&content)
    }

    /// Read a solution from a certificate string.
    pub fn read(&mut self, content: &str) -> Result<()> {
        let instance = self.solution.instance;
        let table = Table::parse(content, "certificate");
        let type_col = table.require("TYPE")?;
        let id_col = table.index_of("ID");
        let copies_col = table.index_of("COPIES");
        let bin_col = table.index_of("BIN");
        let x_col = table.index_of("X");
        let y_col = table.index_of("Y");
        let lx_col = table.index_of("LX");

        for row in &table.rows {
            let source = &table.source;
            let row_type = table.value(row, Some(type_col));
            let id = match id_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "ID")?,
                None => -1,
            };
            let copies = match copies_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "COPIES")?,
                None => -1,
            };
            let bin_pos = match bin_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "BIN")?,
                None => -1,
            };
            let x = match x_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "X")?,
                None => -1,
            };
            let y = match y_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "Y")?,
                None => -1,
            };
            let lx = match lx_col {
                Some(column) => parse_length(table.value(row, Some(column)), source, "LX")?,
                None => -1,
            };

            if row_type == "BIN" {
                self.add_bin(id as BinTypeId, copies)?;
            } else if row_type == "ITEM" {
                if id < 0 || id >= instance.number_of_item_types() as i64 {
                    return Err(Error::invalid(format!(
                        "invalid item type id {} in certificate.",
                        id
                    )));
                }
                let item_type_id = id as ItemTypeId;
                let item_type = instance.item_type(item_type_id);
                self.add_item(
                    bin_pos,
                    item_type_id,
                    Point::new(x, y),
                    lx != item_type.rect.x,
                )?;
            }
        }
        Ok(())
    }

    /// Build the solution: compute the indicators of every bin.
    pub fn build(mut self) -> Solution<'a> {
        for bin_pos in 0..self.solution.bins.len() as BinPos {
            self.solution.update_indicators(bin_pos);
        }
        self.solution
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a rectangle instance with one bin type exercising every attribute
    /// copied by [`InstanceBuilder::add_bin_type_from`].
    fn original_instance_with_every_bin_attribute() -> Instance {
        let mut builder = InstanceBuilder::new();
        let bin_type_id = builder.add_bin_type(10, 10).unwrap();
        builder.set_bin_type_cost(bin_type_id, 123.0).unwrap();
        builder.set_bin_type_copies(bin_type_id, 3).unwrap();
        builder.set_bin_type_copies_min(bin_type_id, 1).unwrap();
        builder
            .set_bin_type_maximum_weight(bin_type_id, 50.0)
            .unwrap();
        let truck = SemiTrailerTruckData {
            is: true,
            harness_rear_axle_distance: 500,
            front_axle_middle_axle_distance: 300,
            ..Default::default()
        };
        builder
            .set_bin_type_semi_trailer_truck_parameters(bin_type_id, truck)
            .unwrap();
        builder.add_bin_type_eligibility(bin_type_id, 7).unwrap();
        builder.add_defect(bin_type_id, 1, 2, 3, 4).unwrap();
        let resource_id = builder
            .add_bin_type_resource(bin_type_id, 12.5, true, 2.0)
            .unwrap();
        builder
            .set_bin_type_resource_tolerance(bin_type_id, resource_id, 0.25)
            .unwrap();
        builder.add_item_type(5, 5, false).unwrap();
        builder.build().unwrap()
    }

    #[test]
    fn instance_builder_add_bin_type_from_copies_the_bin_type() {
        let original = original_instance_with_every_bin_attribute();
        let original_bin_type = original.bin_type(0);

        let mut sub_builder = InstanceBuilder::new();
        let sub_bin_type_id = sub_builder.add_bin_type_from(original_bin_type).unwrap();
        // A sub-instance must not be empty of item types in practice, but
        // `build` accepts it; add one to keep the instance realistic.
        sub_builder.add_item_type(5, 5, false).unwrap();
        let sub_instance = sub_builder.build().unwrap();

        assert_eq!(sub_bin_type_id, 0);
        let copied = sub_instance.bin_type(sub_bin_type_id);
        assert_eq!(copied.rect, Rectangle::new(10, 10));
        assert_eq!(copied.cost, 123.0);
        assert_eq!(copied.copies, 3);
        assert_eq!(copied.copies_min, 1);
        assert_eq!(copied.maximum_weight, 50.0);
        assert_eq!(
            copied.semi_trailer_truck_data,
            original_bin_type.semi_trailer_truck_data
        );
        assert_eq!(copied.eligibility_ids, vec![7]);
        assert_eq!(copied.defects.len(), 1);
        assert_eq!(copied.defects[0].pos, Point::new(1, 2));
        assert_eq!(copied.defects[0].rect, Rectangle::new(3, 4));
        assert_eq!(copied.resources.len(), 1);
        assert_eq!(copied.resources[0].capacity, 12.5);
        assert!(copied.resources[0].penalize);
        assert_eq!(copied.resources[0].penalty, 2.0);
        assert_eq!(copied.resources[0].tolerance, 0.25);
        // The consumptions are copied by `add_item_type_from`, not here.
        assert!(copied.resources[0].item_consumptions.is_empty());
        // Fixed items are not copied, matching upstream.
        assert!(copied.fixed_items.is_empty());
        // The original instance is left untouched.
        assert_eq!(original_bin_type.defects.len(), 1);
    }

    /// Build a rectangle instance with two bin types (one resource each) and
    /// one item type consuming both resources.
    fn original_instance_with_two_bin_types() -> Instance {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Knapsack);
        for (x, y, capacity) in [(10, 10, 5.0), (20, 15, 7.0)] {
            let bin_type_id = builder.add_bin_type(x, y).unwrap();
            let resource_id = builder
                .add_bin_type_resource(bin_type_id, capacity, false, 0.0)
                .unwrap();
            builder
                .set_bin_type_resource_tolerance(bin_type_id, resource_id, 1e-6)
                .unwrap();
        }
        let item_type_id = builder.add_item_type(5, 5, false).unwrap();
        builder.set_item_type_profit(item_type_id, 25.0).unwrap();
        builder.set_item_type_copies(item_type_id, 4).unwrap();
        builder.set_item_type_copies_min(item_type_id, 2).unwrap();
        builder.set_item_type_group(item_type_id, 2).unwrap();
        builder.set_item_type_weight(item_type_id, 1.5).unwrap();
        builder.set_item_type_eligibility(item_type_id, 3).unwrap();
        builder
            .add_resource_consumption(0, 0, item_type_id, vec![1.0])
            .unwrap();
        builder
            .add_resource_consumption(1, 0, item_type_id, vec![2.0, 1.0])
            .unwrap();
        builder.build().unwrap()
    }

    #[test]
    fn instance_builder_add_item_type_from_copies_and_remaps_consumptions() {
        let original = original_instance_with_two_bin_types();

        // Add only the second bin type of the original instance, in the first
        // position of the sub-instance.
        let mut sub_builder = InstanceBuilder::new();
        sub_builder.set_objective(Objective::Knapsack);
        let sub_bin_type_id = sub_builder.add_bin_type_from(original.bin_type(1)).unwrap();
        assert_eq!(sub_bin_type_id, 0);
        // `-1` means that the original bin type 0 has not been added.
        let orig_to_new_bin_type = [-1, sub_bin_type_id];
        let sub_item_type_id = sub_builder
            .add_item_type_from(&original, 0, &orig_to_new_bin_type)
            .unwrap();
        let sub_instance = sub_builder.build().unwrap();

        let item_type = sub_instance.item_type(sub_item_type_id);
        assert_eq!(item_type.rect, Rectangle::new(5, 5));
        assert!(!item_type.oriented);
        assert_eq!(item_type.profit, 25.0);
        // The copies are copied, the minimum number of copies is not (it is
        // resolved by `build` for the objective, here 'Knapsack' -> 0).
        assert_eq!(item_type.copies, 4);
        assert_eq!(item_type.copies_min, 0);
        assert_eq!(item_type.group_id, 2);
        assert_eq!(item_type.weight, 1.5);
        assert_eq!(item_type.eligibility_id, 3);

        // Only the consumption on the added bin type is copied, with the
        // schedule of the original instance; the consumption on the original
        // bin type 0 is skipped.
        let bin_type = sub_instance.bin_type(sub_bin_type_id);
        assert_eq!(bin_type.rect, Rectangle::new(20, 15));
        assert_eq!(bin_type.resources.len(), 1);
        assert_eq!(bin_type.resources[0].capacity, 7.0);
        assert_eq!(
            bin_type.resources[0].item_consumptions,
            vec![(sub_item_type_id, vec![2.0, 1.0])]
        );
        assert_eq!(
            item_type.resources,
            vec![vec![ItemResourceConsumption {
                resource_id: 0,
                consumption_pos: 0,
            }]]
        );
    }

    #[test]
    fn instance_builder_add_item_type_from_without_bin_types_copies_no_consumption() {
        let original = original_instance_with_two_bin_types();
        let mut sub_builder = InstanceBuilder::new();
        sub_builder.set_objective(Objective::Knapsack);
        let sub_item_type_id = sub_builder.add_item_type_from(&original, 0, &[]).unwrap();
        let sub_instance = sub_builder.build().unwrap();
        let item_type = sub_instance.item_type(sub_item_type_id);
        assert_eq!(item_type.copies, 4);
        assert!(item_type.resources.is_empty());

        // A mapping longer than the number of bin types of the original
        // instance is rejected instead of panicking on the missing bin type.
        let mut invalid_builder = InstanceBuilder::new();
        let first = invalid_builder
            .add_bin_type_from(original.bin_type(0))
            .unwrap();
        let second = invalid_builder
            .add_bin_type_from(original.bin_type(1))
            .unwrap();
        assert!(invalid_builder
            .add_item_type_from(&original, 0, &[first, second, first])
            .is_err());
    }
}
