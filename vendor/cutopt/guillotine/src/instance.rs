//! Instance model of the guillotine cutting problem.
//!
//! Port of `packingsolver/rectangleguillotine/instance.hpp`.

use crate::parameters::Parameters;
use crate::types::{
    Area, BinPos, BinTypeId, Coord, DefectId, ItemPos, ItemResourceConsumption, ItemTypeId, Length,
    Objective, Profit, Rectangle, Resource, ResourceId, StackId, TrimType,
};

/// A forbidden rectangle inside a bin type.
#[derive(Clone, Debug, PartialEq)]
pub struct Defect {
    pub pos: Coord,
    pub rect: Rectangle,
}

impl Defect {
    pub fn left(&self) -> Length {
        self.pos.x
    }
    pub fn right(&self) -> Length {
        self.pos.x + self.rect.w
    }
    pub fn bottom(&self) -> Length {
        self.pos.y
    }
    pub fn top(&self) -> Length {
        self.pos.y + self.rect.h
    }
}

/// An item type pre-placed in every bin of a bin type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedItem {
    pub item_type_id: ItemTypeId,
}

/// A bin type.
#[derive(Clone, Debug, PartialEq)]
pub struct BinType {
    pub cost: Profit,
    pub pattern_cost: Profit,
    pub copies: BinPos,
    pub copies_min: BinPos,
    pub rect: Rectangle,
    pub defects: Vec<Defect>,
    pub fixed_items: Vec<FixedItem>,
    pub bottom_trim: Length,
    pub top_trim: Length,
    pub left_trim: Length,
    pub right_trim: Length,
    pub bottom_trim_type: TrimType,
    pub top_trim_type: TrimType,
    pub left_trim_type: TrimType,
    pub right_trim_type: TrimType,
    pub resources: Vec<Resource>,
}

impl BinType {
    pub fn area(&self) -> Area {
        (self.rect.h - self.top_trim - self.bottom_trim)
            * (self.rect.w - self.right_trim - self.left_trim)
    }

    pub fn space(&self) -> Area {
        self.area()
    }

    pub fn has_soft_left_trim(&self) -> bool {
        self.left_trim_type == TrimType::Soft && self.left_trim > 0
    }

    pub fn has_soft_bottom_trim(&self) -> bool {
        self.bottom_trim_type == TrimType::Soft && self.bottom_trim > 0
    }

    pub fn number_of_resources(&self) -> ResourceId {
        self.resources.len() as ResourceId
    }

    pub fn resource(&self, resource_id: ResourceId) -> &Resource {
        &self.resources[resource_id as usize]
    }
}

/// An item type.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemType {
    pub profit: Profit,
    pub copies: ItemPos,
    pub copies_min: ItemPos,
    pub rect: Rectangle,
    pub stack_id: StackId,
    pub stack_pos: ItemPos,
    pub oriented: bool,
    pub copies_fixed: ItemPos,
    /// Per bin type, the resources this item type consumes.
    pub resources: Vec<Vec<ItemResourceConsumption>>,
}

impl ItemType {
    pub fn width(&self, rotate: bool) -> Length {
        if rotate {
            self.rect.h
        } else {
            self.rect.w
        }
    }

    pub fn height(&self, rotate: bool) -> Length {
        if rotate {
            self.rect.w
        } else {
            self.rect.h
        }
    }

    pub fn area(&self) -> Area {
        self.rect.area()
    }

    pub fn space(&self) -> Area {
        self.area()
    }
}

/// A built instance.
#[derive(Clone, Debug)]
pub struct Instance {
    pub(crate) objective: Objective,
    pub(crate) knapsack_goal: Profit,
    pub(crate) knapsack_cutoff: Profit,
    pub(crate) parameters: Parameters,
    pub(crate) bin_types: Vec<BinType>,
    pub(crate) item_types: Vec<ItemType>,

    pub(crate) bin_type_ids: Vec<BinTypeId>,
    pub(crate) previous_bins_area: Vec<Area>,
    pub(crate) bins_area_sum: Area,
    pub(crate) largest_bin_cost: Profit,
    pub(crate) number_of_defects: DefectId,

    pub(crate) number_of_items: ItemPos,
    pub(crate) item_type_ids: Vec<ItemTypeId>,
    pub(crate) stack_offsets: Vec<ItemPos>,
    pub(crate) number_of_non_empty_stacks: StackId,
    pub(crate) item_area: Area,
    pub(crate) item_profit: Profit,
    pub(crate) largest_item_profit: Profit,
    pub(crate) largest_efficiency_item_type_id: ItemTypeId,
    pub(crate) largest_item_copies: ItemPos,
    pub(crate) all_item_types_infinite_copies: bool,
    pub(crate) all_item_types_oriented: bool,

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
            bins_area_sum: 0,
            largest_bin_cost: 0.0,
            number_of_defects: 0,
            number_of_items: 0,
            item_type_ids: Vec::new(),
            stack_offsets: Vec::new(),
            number_of_non_empty_stacks: 0,
            item_area: 0,
            item_profit: 0.0,
            largest_item_profit: 0.0,
            largest_efficiency_item_type_id: -1,
            largest_item_copies: 0,
            all_item_types_infinite_copies: false,
            all_item_types_oriented: false,
            leftover_value_factor: 0.0,
        }
    }
}

impl Instance {
    // Parameters.

    pub fn objective(&self) -> Objective {
        self.objective
    }

    pub fn knapsack_goal(&self) -> Profit {
        self.knapsack_goal
    }

    pub fn knapsack_cutoff(&self) -> Profit {
        self.knapsack_cutoff
    }

    pub fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// Return `true` iff the configured number of stages covers any cut
    /// tree that fits in the bins.
    pub fn number_of_stages_unlimited(&self) -> bool {
        let max_stages = self
            .bin_types
            .iter()
            .map(|bin_type| bin_type.rect.w + bin_type.rect.h)
            .max()
            .unwrap_or(0);
        self.parameters.number_of_stages >= max_stages
    }

    // Bin types.

    pub fn number_of_bin_types(&self) -> BinTypeId {
        self.bin_types.len() as BinTypeId
    }

    pub fn bin_type(&self, bin_type_id: BinTypeId) -> &BinType {
        &self.bin_types[bin_type_id as usize]
    }

    pub fn number_of_bins(&self) -> BinPos {
        self.bin_type_ids.len() as BinPos
    }

    pub fn bin_area(&self) -> Area {
        self.bins_area_sum
    }

    pub fn bin_type_id(&self, bin_pos: BinPos) -> BinTypeId {
        self.bin_type_ids[bin_pos as usize]
    }

    pub fn number_of_defects(&self) -> DefectId {
        self.number_of_defects
    }

    pub fn previous_bin_area(&self, bin_pos: BinPos) -> Area {
        self.previous_bins_area[bin_pos as usize]
    }

    pub fn largest_bin_cost(&self) -> Profit {
        self.largest_bin_cost
    }

    /// Factor converting a leftover value into a space, for the objectives
    /// valuing the leftovers.
    pub fn leftover_value_factor(&self) -> f64 {
        self.leftover_value_factor
    }

    /// Refund of a leftover of a bin, for the objectives valuing leftovers.
    pub fn leftover_refund(&self, bin_type_id: BinTypeId, leftover_value: f64) -> Profit {
        let bin_type = self.bin_type(bin_type_id);
        let space = bin_type.area() as f64;
        bin_type.cost / space * self.leftover_value_factor * leftover_value
    }

    // Item types.

    pub fn number_of_item_types(&self) -> ItemTypeId {
        self.item_types.len() as ItemTypeId
    }

    pub fn item_type(&self, item_type_id: ItemTypeId) -> &ItemType {
        &self.item_types[item_type_id as usize]
    }

    pub fn number_of_items(&self) -> ItemPos {
        self.number_of_items
    }

    pub fn number_of_stacks(&self) -> StackId {
        self.stack_offsets.len() as StackId - 1
    }

    pub fn number_of_non_empty_stacks(&self) -> StackId {
        self.number_of_non_empty_stacks
    }

    pub fn stack_size(&self, stack_id: StackId) -> ItemPos {
        self.stack_offsets[stack_id as usize + 1] - self.stack_offsets[stack_id as usize]
    }

    pub fn item(&self, stack_id: StackId, item_pos: ItemPos) -> ItemTypeId {
        self.item_type_ids[(self.stack_offsets[stack_id as usize] + item_pos) as usize]
    }

    pub fn item_area(&self) -> Area {
        self.item_area
    }

    pub fn mean_area(&self) -> Area {
        if self.number_of_items == 0 {
            0
        } else {
            self.item_area / self.number_of_items
        }
    }

    pub fn item_profit(&self) -> Profit {
        self.item_profit
    }

    pub fn largest_item_profit(&self) -> Profit {
        self.largest_item_profit
    }

    pub fn largest_efficiency_item_type_id(&self) -> ItemTypeId {
        self.largest_efficiency_item_type_id
    }

    pub fn largest_item_copies(&self) -> ItemPos {
        self.largest_item_copies
    }

    pub fn unbounded_knapsack(&self) -> bool {
        self.all_item_types_infinite_copies
    }

    pub fn all_item_types_oriented(&self) -> bool {
        self.all_item_types_oriented
    }

    pub fn item_types(&self) -> &[ItemType] {
        &self.item_types
    }

    pub fn item_type_fits_bin_type(
        &self,
        item_type_id: ItemTypeId,
        bin_type_id: BinTypeId,
    ) -> bool {
        let item_type = self.item_type(item_type_id);
        let bin_type = self.bin_type(bin_type_id);
        for rotate in [false, true] {
            if rotate && item_type.oriented {
                continue;
            }
            if item_type.width(rotate) <= bin_type.rect.w
                && item_type.height(rotate) <= bin_type.rect.h
            {
                return true;
            }
        }
        false
    }

    pub fn fits_some_bin(&self, item_type_id: ItemTypeId) -> bool {
        (0..self.number_of_bin_types())
            .any(|bin_type_id| self.item_type_fits_bin_type(item_type_id, bin_type_id))
    }

    // Coordinates.

    fn trim_start(&self, trim: Length, trim_type: TrimType) -> Length {
        if trim_type == TrimType::Soft && trim > 0 {
            trim.max(self.parameters.cut_thickness + self.parameters.minimum_waste_length.max(1))
        } else {
            trim
        }
    }

    pub fn x_start(&self, bin_type: &BinType) -> Length {
        self.trim_start(bin_type.left_trim, bin_type.left_trim_type)
    }

    pub fn y_start(&self, bin_type: &BinType) -> Length {
        self.trim_start(bin_type.bottom_trim, bin_type.bottom_trim_type)
    }

    // Defects.

    pub fn rect_intersects_defect(
        &self,
        l: Length,
        r: Length,
        b: Length,
        t: Length,
        bin_type: &BinType,
    ) -> DefectId {
        debug_assert!(l <= r);
        debug_assert!(b <= t);
        for (defect_id, defect) in bin_type.defects.iter().enumerate() {
            if defect.left() >= r {
                continue;
            }
            if l >= defect.right() {
                continue;
            }
            if defect.bottom() >= t {
                continue;
            }
            if b >= defect.top() {
                continue;
            }
            return defect_id as DefectId;
        }
        -1
    }

    pub fn item_intersects_defect(
        &self,
        l: Length,
        b: Length,
        item_type: &ItemType,
        rotate: bool,
        bin_type: &BinType,
    ) -> DefectId {
        self.rect_intersects_defect(
            l,
            l + item_type.width(rotate),
            b,
            b + item_type.height(rotate),
            bin_type,
        )
    }

    pub fn y_intersects_defect(
        &self,
        l: Length,
        r: Length,
        y: Length,
        bin_type: &BinType,
    ) -> DefectId {
        let mut defect_id_min: DefectId = -1;
        for (defect_id, defect) in bin_type.defects.iter().enumerate() {
            if defect.right() <= l || defect.left() >= r {
                continue;
            }
            if defect.bottom() >= y || defect.top() <= y {
                continue;
            }
            if defect_id_min == -1
                || defect.left() < bin_type.defects[defect_id_min as usize].left()
            {
                defect_id_min = defect_id as DefectId;
            }
        }
        defect_id_min
    }

    pub fn x_intersects_defect(
        &self,
        x: Length,
        b: Length,
        t: Length,
        bin_type: &BinType,
    ) -> DefectId {
        let mut defect_id_min: DefectId = -1;
        for (defect_id, defect) in bin_type.defects.iter().enumerate() {
            if defect.top() <= b || defect.bottom() >= t {
                continue;
            }
            if defect.left() >= x || defect.right() <= x {
                continue;
            }
            if defect_id_min == -1
                || defect.bottom() < bin_type.defects[defect_id_min as usize].bottom()
            {
                defect_id_min = defect_id as DefectId;
            }
        }
        defect_id_min
    }

    pub fn x_intersects_defect_at(&self, x: Length, bin_type: &BinType) -> DefectId {
        for (defect_id, defect) in bin_type.defects.iter().enumerate() {
            if defect.left() < x && defect.right() > x {
                return defect_id as DefectId;
            }
        }
        -1
    }
}
