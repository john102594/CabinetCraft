//! `InstanceBuilder`: API, CSV readers and `build`.
//!
//! Port of `packingsolver/rectangleguillotine/instance_builder.cpp`.

use std::collections::HashSet;
use std::path::Path;

use crate::csv_table::{parse_bool, parse_length, parse_profit, Table};
use crate::error::{Error, Result};
use crate::instance::{BinType, Defect, Instance, ItemType};
use crate::leftover::leftover_value;
use crate::leftover_rules::LeftoverRules;
use crate::parameters::Parameters;
use crate::types::{
    compute_resource_tolerance, Area, BinPos, BinTypeId, Coord, Counter, CutCost, CutOrientation,
    CutType, CuttingCost, DefectId, ItemPos, ItemResourceConsumption, ItemTypeId,
    LeftoverValueType, Length, Objective, Profit, Rectangle, Resource, ResourceId, StackId,
    TrimType,
};

/// Builder of a [`Instance`].
#[derive(Clone, Debug, Default)]
pub struct InstanceBuilder {
    instance: Instance,
}

impl InstanceBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    // Parameters.

    pub fn set_objective(&mut self, objective: Objective) {
        self.instance.objective = objective;
    }

    pub fn set_knapsack_goal(&mut self, knapsack_goal: Profit) {
        self.instance.knapsack_goal = knapsack_goal;
    }

    pub fn set_knapsack_cutoff(&mut self, knapsack_cutoff: Profit) {
        self.instance.knapsack_cutoff = knapsack_cutoff;
    }

    pub fn parameters(&self) -> &Parameters {
        &self.instance.parameters
    }

    pub fn set_parameters(&mut self, parameters: Parameters) {
        self.instance.parameters = parameters;
    }

    pub fn set_number_of_stages(&mut self, number_of_stages: Counter) {
        self.instance.parameters.number_of_stages = number_of_stages;
    }

    /// Set the number of stages to an unlimited value (`-1`), resolved in
    /// [`build`](Self::build) from the bin dimensions.
    pub fn set_number_of_stages_unlimited(&mut self) {
        self.instance.parameters.number_of_stages = -1;
    }

    pub fn set_cut_type(&mut self, cut_type: CutType) {
        self.instance.parameters.cut_type = cut_type;
    }

    pub fn set_first_stage_orientation(&mut self, orientation: CutOrientation) {
        self.instance.parameters.first_stage_orientation = orientation;
    }

    pub fn set_minimum_distance_1_cuts(&mut self, value: Length) {
        self.instance.parameters.minimum_distance_1_cuts = value;
    }

    pub fn set_maximum_distance_1_cuts(&mut self, value: Length) {
        self.instance.parameters.maximum_distance_1_cuts = value;
    }

    pub fn set_minimum_distance_2_cuts(&mut self, value: Length) {
        self.instance.parameters.minimum_distance_2_cuts = value;
    }

    pub fn set_maximum_distance_2_cuts(&mut self, value: Length) {
        self.instance.parameters.maximum_distance_2_cuts = value;
    }

    pub fn set_minimum_waste_length(&mut self, value: Length) {
        self.instance.parameters.minimum_waste_length = value;
    }

    pub fn set_maximum_number_1_cuts(&mut self, value: Counter) {
        self.instance.parameters.maximum_number_1_cuts = value;
    }

    pub fn set_maximum_number_2_cuts(&mut self, value: Counter) {
        self.instance.parameters.maximum_number_2_cuts = value;
    }

    pub fn set_cut_through_defects(&mut self, value: bool) {
        self.instance.parameters.cut_through_defects = value;
    }

    pub fn set_cut_thickness(&mut self, value: Length) {
        self.instance.parameters.cut_thickness = value;
    }

    pub fn set_leftover_value_type(&mut self, value: LeftoverValueType) {
        self.instance.parameters.leftover_value_type = value;
    }

    /// Set the optional shop-defined rules used to score reusable leftovers.
    pub fn set_leftover_rules(&mut self, value: Option<LeftoverRules>) {
        self.instance.parameters.leftover_rules = value;
    }

    pub fn set_waste_cost(&mut self, value: CuttingCost) {
        self.instance.parameters.waste_cost = value;
    }

    pub fn set_fixed_cutting_cost(&mut self, stage_id: Counter, fixed_cost: CuttingCost) {
        if stage_id < 0 {
            return;
        }
        let stage_id = stage_id as usize;
        if stage_id >= self.instance.parameters.cutting_costs.len() {
            self.instance
                .parameters
                .cutting_costs
                .resize(stage_id + 1, CutCost::default());
        }
        self.instance.parameters.cutting_costs[stage_id].fixed = fixed_cost;
    }

    pub fn set_variable_cutting_cost(&mut self, stage_id: Counter, variable_cost: CuttingCost) {
        if stage_id < 0 {
            return;
        }
        let stage_id = stage_id as usize;
        if stage_id >= self.instance.parameters.cutting_costs.len() {
            self.instance
                .parameters
                .cutting_costs
                .resize(stage_id + 1, CutCost::default());
        }
        self.instance.parameters.cutting_costs[stage_id].variable = variable_cost;
    }

    /// Configure the parameters from an upstream predefined branching
    /// scheme name.
    pub fn set_predefined(&mut self, value: &str) -> Result<()> {
        if value == "roadef2018" {
            self.set_roadef2018();
            return Ok(());
        }
        if value.starts_with('U') {
            self.set_number_of_stages_unlimited();
            match value.as_bytes().get(1) {
                Some(b'R') => self.set_item_types_oriented(false),
                Some(b'O') => self.set_item_types_oriented(true),
                _ => {
                    return Err(Error::invalid(format!(
                        "invalid predefined branching scheme \"{}\"",
                        value
                    )))
                }
            }
            return Ok(());
        }
        if value.len() != 4 {
            return Err(Error::invalid(format!(
                "invalid predefined branching scheme \"{}\"",
                value
            )));
        }
        let bytes = value.as_bytes();
        let number_of_stages = (bytes[0] as char)
            .to_digit(10)
            .ok_or_else(|| Error::invalid(format!("invalid predefined scheme \"{}\"", value)))?
            as Counter;
        if number_of_stages <= 1 {
            return Err(Error::invalid(format!(
                "invalid predefined scheme \"{}\"",
                value
            )));
        }
        self.set_number_of_stages(number_of_stages);
        match bytes[1] {
            b'R' => self.set_cut_type(CutType::Roadef2018),
            b'N' => self.set_cut_type(CutType::NonExact),
            b'E' => self.set_cut_type(CutType::Exact),
            b'H' => self.set_cut_type(CutType::Homogenous),
            _ => {
                return Err(Error::invalid(format!(
                    "invalid predefined scheme \"{}\"",
                    value
                )))
            }
        }
        match bytes[2] {
            b'V' => self.set_first_stage_orientation(CutOrientation::Vertical),
            b'H' => self.set_first_stage_orientation(CutOrientation::Horizontal),
            b'A' => self.set_first_stage_orientation(CutOrientation::Any),
            _ => {
                return Err(Error::invalid(format!(
                    "invalid predefined scheme \"{}\"",
                    value
                )))
            }
        }
        match bytes[3] {
            b'R' => self.set_item_types_oriented(false),
            b'O' => self.set_item_types_oriented(true),
            _ => {
                return Err(Error::invalid(format!(
                    "invalid predefined scheme \"{}\"",
                    value
                )))
            }
        }
        Ok(())
    }

    /// Set an infinite width on every bin type (strip packing).
    pub fn set_bin_types_infinite_x(&mut self) {
        let length = self.compute_item_types_max_length_sum();
        for bin_type in &mut self.instance.bin_types {
            bin_type.rect.w = length;
        }
    }

    /// Set an infinite height on every bin type (strip packing).
    pub fn set_bin_types_infinite_y(&mut self) {
        let length = self.compute_item_types_max_length_sum();
        for bin_type in &mut self.instance.bin_types {
            bin_type.rect.h = length;
        }
    }

    fn compute_item_types_max_length_sum(&self) -> i64 {
        self.instance
            .item_types
            .iter()
            .map(|item_type| item_type.copies.max(0) * item_type.rect.w.max(item_type.rect.h))
            .sum()
    }

    /// Configure the parameters of the ROADEF 2018 challenge.
    pub fn set_roadef2018(&mut self) {
        self.instance.parameters.number_of_stages = 3;
        self.instance.parameters.cut_type = CutType::Roadef2018;
        self.instance.parameters.first_stage_orientation = CutOrientation::Vertical;
        self.instance.parameters.minimum_distance_1_cuts = 100;
        self.instance.parameters.maximum_distance_1_cuts = 3500;
        self.instance.parameters.minimum_distance_2_cuts = 100;
        self.instance.parameters.minimum_waste_length = 20;
        self.instance.parameters.cut_through_defects = false;
    }

    // Bin types.

    /// Read a JSON instance (alias matching the upstream API).
    pub fn read(&mut self, path: impl AsRef<std::path::Path>) -> Result<()> {
        self.read_json_file(path)
    }

    pub fn add_bin_type(&mut self, width: Length, height: Length) -> Result<BinTypeId> {
        if width <= 0 {
            return Err(Error::invalid(format!(
                "bin 'width' must be > 0; width: {}.",
                width
            )));
        }
        if height <= 0 {
            return Err(Error::invalid(format!(
                "bin 'height' must be > 0; height: {}.",
                height
            )));
        }

        let bin_type = BinType {
            cost: (width * height) as Profit,
            pattern_cost: 0.0,
            copies: 1,
            copies_min: 0,
            rect: Rectangle::new(width, height),
            defects: Vec::new(),
            fixed_items: Vec::new(),
            bottom_trim: 0,
            top_trim: 0,
            left_trim: 0,
            right_trim: 0,
            bottom_trim_type: TrimType::Hard,
            top_trim_type: TrimType::Soft,
            left_trim_type: TrimType::Hard,
            right_trim_type: TrimType::Soft,
            resources: Vec::new(),
        };
        self.instance.bin_types.push(bin_type);
        Ok(self.instance.bin_types.len() as BinTypeId - 1)
    }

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

    pub fn set_bin_type_copies(&mut self, bin_type_id: BinTypeId, copies: BinPos) -> Result<()> {
        self.bin_type_mut(bin_type_id)?.copies = copies;
        Ok(())
    }

    pub fn set_bin_type_copies_min(
        &mut self,
        bin_type_id: BinTypeId,
        copies_min: BinPos,
    ) -> Result<()> {
        self.bin_type_mut(bin_type_id)?.copies_min = copies_min;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_trims(
        &mut self,
        bin_type_id: BinTypeId,
        left_trim: Length,
        left_trim_type: TrimType,
        right_trim: Length,
        right_trim_type: TrimType,
        bottom_trim: Length,
        bottom_trim_type: TrimType,
        top_trim: Length,
        top_trim_type: TrimType,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;

        if bottom_trim < 0 || bottom_trim >= bin_type.rect.h {
            return Err(Error::invalid(
                "requires '0 <= bottom_trim < h'.".to_string(),
            ));
        }
        if top_trim < 0 || top_trim >= bin_type.rect.h - bottom_trim {
            return Err(Error::invalid(
                "requires '0 <= top_trim < h - bottom_trim'.".to_string(),
            ));
        }
        if left_trim < 0 || left_trim >= bin_type.rect.w {
            return Err(Error::invalid("requires '0 <= left_trim < w'.".to_string()));
        }
        if right_trim < 0 || right_trim >= bin_type.rect.w - left_trim {
            return Err(Error::invalid(
                "requires '0 <= right_trim < w - left_trim'.".to_string(),
            ));
        }

        bin_type.left_trim = left_trim;
        bin_type.left_trim_type = left_trim_type;
        bin_type.right_trim = right_trim;
        bin_type.right_trim_type = right_trim_type;
        bin_type.bottom_trim = bottom_trim;
        bin_type.bottom_trim_type = bottom_trim_type;
        bin_type.top_trim = top_trim;
        bin_type.top_trim_type = top_trim_type;
        Ok(())
    }

    /// Crop a bin type to `width` x `height` (open-dimension sub-instances).
    pub fn crop_bin_type(
        &mut self,
        bin_type_id: BinTypeId,
        width: Length,
        height: Length,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        if width <= 0 || width > bin_type.rect.w {
            return Err(Error::invalid(format!(
                "crop requires '0 < width <= w'; width: {}; w: {}.",
                width, bin_type.rect.w
            )));
        }
        if height <= 0 || height > bin_type.rect.h {
            return Err(Error::invalid(format!(
                "crop requires '0 < height <= h'; height: {}; h: {}.",
                height, bin_type.rect.h
            )));
        }
        let right_trim = 0.max(bin_type.right_trim - (bin_type.rect.w - width));
        let top_trim = 0.max(bin_type.top_trim - (bin_type.rect.h - height));
        bin_type.rect.w = width;
        bin_type.rect.h = height;
        bin_type.right_trim = right_trim;
        bin_type.top_trim = top_trim;

        let mut defects = Vec::new();
        for mut defect in bin_type.defects.drain(..) {
            if defect.left() >= width || defect.bottom() >= height {
                continue;
            }
            defect.rect.w = defect.right().min(width) - defect.left();
            defect.rect.h = defect.top().min(height) - defect.bottom();
            defects.push(defect);
        }
        bin_type.defects = defects;
        Ok(())
    }

    pub fn add_defect(
        &mut self,
        bin_type_id: BinTypeId,
        x: Length,
        y: Length,
        width: Length,
        height: Length,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        bin_type.defects.push(Defect {
            pos: Coord { x, y },
            rect: Rectangle::new(width, height),
        });
        Ok(())
    }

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

    /// Add a copy of a bin type of an already-built instance.
    ///
    /// The resources are copied without their item consumptions (see
    /// [`add_item_type_from`](Self::add_item_type_from)), matching
    /// `InstanceBuilder::add_bin_type_from_original_instance`.
    pub fn add_bin_type_from(&mut self, original: &BinType) -> Result<BinTypeId> {
        let bin_type_id = self.add_bin_type(original.rect.w, original.rect.h)?;
        self.set_bin_type_cost(bin_type_id, original.cost)?;
        self.set_bin_type_copies(bin_type_id, original.copies)?;
        self.set_bin_type_copies_min(bin_type_id, original.copies_min)?;
        self.add_trims(
            bin_type_id,
            original.left_trim,
            original.left_trim_type,
            original.right_trim,
            original.right_trim_type,
            original.bottom_trim,
            original.bottom_trim_type,
            original.top_trim,
            original.top_trim_type,
        )?;
        for defect in &original.defects {
            self.add_defect(
                bin_type_id,
                defect.pos.x,
                defect.pos.y,
                defect.rect.w,
                defect.rect.h,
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

    /// Add a copy of an item type of an already-built instance, with its
    /// resource consumptions for the bin types already added.
    ///
    /// `orig_to_new_bin_type` maps the original bin type ids to the ids of
    /// the bin types added to this builder (`-1` for absent ones).
    pub fn add_item_type_from(
        &mut self,
        original_instance: &Instance,
        original_item_type_id: ItemTypeId,
        orig_to_new_bin_type: &[BinTypeId],
    ) -> Result<ItemTypeId> {
        let item_type = original_instance.item_type(original_item_type_id);
        let item_type_id =
            self.add_item_type(item_type.rect.w, item_type.rect.h, item_type.oriented)?;
        self.set_item_type_profit(item_type_id, item_type.profit)?;
        self.set_item_type_stack_id(item_type_id, item_type.stack_id)?;
        for (original_bin_type_id, new_bin_type_id) in orig_to_new_bin_type.iter().enumerate() {
            if *new_bin_type_id < 0 {
                continue;
            }
            for consumption in &item_type.resources[original_bin_type_id] {
                let schedule = &original_instance
                    .bin_type(original_bin_type_id as BinTypeId)
                    .resource(consumption.resource_id)
                    .item_consumptions[consumption.consumption_pos]
                    .1;
                self.add_resource_consumption(
                    *new_bin_type_id,
                    consumption.resource_id,
                    item_type_id,
                    schedule.clone(),
                )?;
            }
        }
        Ok(item_type_id)
    }

    pub fn set_bin_type_resource_tolerance(
        &mut self,
        bin_type_id: BinTypeId,
        resource_id: ResourceId,
        tolerance: f64,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        let resource = bin_type
            .resources
            .get_mut(resource_id as usize)
            .ok_or_else(|| Error::invalid(format!("invalid resource_id {}.", resource_id)))?;
        resource.tolerance = tolerance;
        Ok(())
    }

    pub fn add_resource_consumption(
        &mut self,
        bin_type_id: BinTypeId,
        resource_id: ResourceId,
        item_type_id: ItemTypeId,
        schedule: Vec<f64>,
    ) -> Result<()> {
        let bin_type = self.bin_type_mut(bin_type_id)?;
        let resource = bin_type
            .resources
            .get_mut(resource_id as usize)
            .ok_or_else(|| Error::invalid(format!("invalid resource_id {}.", resource_id)))?;
        resource.item_consumptions.push((item_type_id, schedule));
        Ok(())
    }

    // Item types.

    pub fn add_item_type(
        &mut self,
        width: Length,
        height: Length,
        oriented: bool,
    ) -> Result<ItemTypeId> {
        if width <= 0 {
            return Err(Error::invalid(format!(
                "item 'width' must be > 0; width: {}.",
                width
            )));
        }
        if height <= 0 {
            return Err(Error::invalid(format!(
                "item 'height' must be > 0; height: {}.",
                height
            )));
        }

        let item_type = ItemType {
            profit: (width * height) as Profit,
            copies: 1,
            copies_min: -1,
            rect: Rectangle::new(width, height),
            stack_id: -1,
            stack_pos: 0,
            oriented,
            copies_fixed: 0,
            resources: Vec::new(),
        };
        self.instance.item_types.push(item_type);
        Ok(self.instance.item_types.len() as ItemTypeId - 1)
    }

    pub fn set_item_type_profit(&mut self, item_type_id: ItemTypeId, profit: Profit) -> Result<()> {
        self.item_type_mut(item_type_id)?.profit = profit;
        Ok(())
    }

    pub fn set_item_type_copies(
        &mut self,
        item_type_id: ItemTypeId,
        copies: ItemPos,
    ) -> Result<()> {
        if copies != -1 && copies <= 0 {
            return Err(Error::invalid(format!(
                "item 'copies' must be > 0 (or == -1); copies: {}.",
                copies
            )));
        }
        self.item_type_mut(item_type_id)?.copies = copies;
        Ok(())
    }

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

    pub fn set_item_type_stack_id(
        &mut self,
        item_type_id: ItemTypeId,
        stack_id: StackId,
    ) -> Result<()> {
        self.item_type_mut(item_type_id)?.stack_id = stack_id;
        Ok(())
    }

    pub fn set_item_types_infinite_copies(&mut self) {
        let bin_types_area_max = self.bin_types_area_max();
        for item_type in &mut self.instance.item_types {
            item_type.copies = (bin_types_area_max - 1) / item_type.area() + 1;
        }
    }

    pub fn set_item_types_oriented(&mut self, oriented: bool) {
        for item_type in &mut self.instance.item_types {
            item_type.oriented = oriented;
        }
    }

    // Readers.

    pub fn read_parameters(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        let table = Table::read(path)?;
        let name_col = table.require("NAME")?;
        let value_col = table.require("VALUE")?;

        for row in &table.rows {
            let name = table.value(row, Some(name_col));
            let value = table.value(row, Some(value_col));
            let source = &table.source;

            match name {
                "objective" => self.set_objective(value.parse()?),
                "knapsack_goal" => self.set_knapsack_goal(parse_profit(value, source, "VALUE")?),
                "knapsack_cutoff" => {
                    self.set_knapsack_cutoff(parse_profit(value, source, "VALUE")?)
                }
                "number_of_stages" => {
                    if value == "u" || value == "U" || value == "unlimited" {
                        self.set_number_of_stages_unlimited();
                    } else {
                        self.set_number_of_stages(parse_length(value, source, "VALUE")?);
                    }
                }
                "cut_type" => self.set_cut_type(value.parse()?),
                "first_stage_orientation" => self.set_first_stage_orientation(value.parse()?),
                "min1cut" | "min1Cut" | "minimum_distance_1_cuts" => {
                    self.set_minimum_distance_1_cuts(parse_length(value, source, "VALUE")?)
                }
                "max1cut" | "max1Cut" | "maximum_distance_1_cuts" => {
                    self.set_maximum_distance_1_cuts(parse_length(value, source, "VALUE")?)
                }
                "min2cut" | "min2Cut" | "minimum_distance_2_cuts" => {
                    self.set_minimum_distance_2_cuts(parse_length(value, source, "VALUE")?)
                }
                "max2cut" | "max2Cut" | "maximum_distance_2_cuts" => {
                    self.set_maximum_distance_2_cuts(parse_length(value, source, "VALUE")?)
                }
                "min_waste" | "minwaste" | "minWaste" | "minimum_waste_length" => {
                    self.set_minimum_waste_length(parse_length(value, source, "VALUE")?)
                }
                "maximum_number_1_cuts" => {
                    self.set_maximum_number_1_cuts(parse_length(value, source, "VALUE")?)
                }
                "maximum_number_2_cuts" => {
                    self.set_maximum_number_2_cuts(parse_length(value, source, "VALUE")?)
                }
                "cut_through_defects" => {
                    self.set_cut_through_defects(parse_bool(value, source, "VALUE")?)
                }
                "cut_thickness" => self.set_cut_thickness(parse_length(value, source, "VALUE")?),
                "leftover_value_type" => self.set_leftover_value_type(value.parse()?),
                "waste_cost" => self.set_waste_cost(parse_length(value, source, "VALUE")?),
                _ => {
                    if let Some(stage) = name.strip_prefix("cuts_fixed_cost_") {
                        let stage_id = parse_length(stage, source, "NAME")?;
                        self.set_fixed_cutting_cost(
                            stage_id,
                            parse_length(value, source, "VALUE")?,
                        );
                    } else if let Some(stage) = name.strip_prefix("cuts_variable_cost_") {
                        let stage_id = parse_length(stage, source, "NAME")?;
                        self.set_variable_cutting_cost(
                            stage_id,
                            parse_length(value, source, "VALUE")?,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub fn read_bin_types(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let table = Table::read(path.as_ref())?;
        let width_col = table.require("WIDTH")?;
        let height_col = table.require("HEIGHT")?;
        let cost_col = table.index_of("COST");
        let copies_col = table.index_of("COPIES");
        let copies_min_col = table.index_of("COPIES_MIN");
        let bottom_trim_col = table.index_of("BOTTOM_TRIM");
        let top_trim_col = table.index_of("TOP_TRIM");
        let left_trim_col = table.index_of("LEFT_TRIM");
        let right_trim_col = table.index_of("RIGHT_TRIM");
        let bottom_trim_type_col = table.index_of("BOTTOM_TRIM_TYPE");
        let top_trim_type_col = table.index_of("TOP_TRIM_TYPE");
        let left_trim_type_col = table.index_of("LEFT_TRIM_TYPE");
        let right_trim_type_col = table.index_of("RIGHT_TRIM_TYPE");

        for row in &table.rows {
            let source = &table.source;
            let width = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let height = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;

            let cost = match cost_col {
                Some(_) => parse_profit(table.value(row, cost_col), source, "COST")?,
                None => -1.0,
            };
            let copies = match copies_col {
                Some(_) => parse_length(table.value(row, copies_col), source, "COPIES")?,
                None => 1,
            };
            let copies_min = match copies_min_col {
                Some(_) => parse_length(table.value(row, copies_min_col), source, "COPIES_MIN")?,
                None => 0,
            };

            let mut bottom_trim = 0;
            let mut top_trim = 0;
            let mut left_trim = 0;
            let mut right_trim = 0;
            let mut bottom_trim_type = TrimType::Hard;
            let mut top_trim_type = TrimType::Soft;
            let mut left_trim_type = TrimType::Hard;
            let mut right_trim_type = TrimType::Soft;

            if let Some(col) = bottom_trim_col {
                bottom_trim = parse_length(table.value(row, Some(col)), source, "BOTTOM_TRIM")?;
            }
            if let Some(col) = top_trim_col {
                top_trim = parse_length(table.value(row, Some(col)), source, "TOP_TRIM")?;
            }
            if let Some(col) = left_trim_col {
                left_trim = parse_length(table.value(row, Some(col)), source, "LEFT_TRIM")?;
            }
            if let Some(col) = right_trim_col {
                right_trim = parse_length(table.value(row, Some(col)), source, "RIGHT_TRIM")?;
            }
            if let Some(col) = bottom_trim_type_col {
                bottom_trim_type = table.value(row, Some(col)).parse()?;
            }
            if let Some(col) = top_trim_type_col {
                top_trim_type = table.value(row, Some(col)).parse()?;
            }
            if let Some(col) = left_trim_type_col {
                left_trim_type = table.value(row, Some(col)).parse()?;
            }
            if let Some(col) = right_trim_type_col {
                right_trim_type = table.value(row, Some(col)).parse()?;
            }

            let bin_type_id = self.add_bin_type(width, height)?;
            self.set_bin_type_cost(bin_type_id, cost)?;
            self.set_bin_type_copies(bin_type_id, copies)?;
            self.set_bin_type_copies_min(bin_type_id, copies_min)?;
            self.add_trims(
                bin_type_id,
                left_trim,
                left_trim_type,
                right_trim,
                right_trim_type,
                bottom_trim,
                bottom_trim_type,
                top_trim,
                top_trim_type,
            )?;
        }
        Ok(())
    }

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
            let x = parse_length(table.value(row, Some(x_col)), source, "X")?;
            let y = parse_length(table.value(row, Some(y_col)), source, "Y")?;
            let width = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let height = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;
            self.add_defect(bin_type_id, x, y, width, height)?;
        }
        Ok(())
    }

    pub fn read_item_types(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let table = Table::read(path.as_ref())?;
        let width_col = table.require("WIDTH")?;
        let height_col = table.require("HEIGHT")?;
        let profit_col = table.index_of("PROFIT");
        let copies_col = table.index_of("COPIES");
        let copies_min_col = table.index_of("COPIES_MIN");
        let oriented_col = table.index_of("ORIENTED");
        let stack_id_col = table.index_of("STACK_ID");

        for row in &table.rows {
            let source = &table.source;
            let width = parse_length(table.value(row, Some(width_col)), source, "WIDTH")?;
            let height = parse_length(table.value(row, Some(height_col)), source, "HEIGHT")?;

            let mut profit = -1.0;
            if let Some(col) = profit_col {
                profit = parse_profit(table.value(row, Some(col)), source, "PROFIT")?;
            }
            if profit == -1.0 {
                profit = (width * height) as Profit;
            }

            let copies = match copies_col {
                Some(_) => parse_length(table.value(row, copies_col), source, "COPIES")?,
                None => 1,
            };
            let copies_min = match copies_min_col {
                Some(_) => parse_length(table.value(row, copies_min_col), source, "COPIES_MIN")?,
                None => -1,
            };
            let oriented = match oriented_col {
                Some(col) => parse_bool(table.value(row, Some(col)), source, "ORIENTED")?,
                None => false,
            };
            let stack_id = match stack_id_col {
                Some(col) => {
                    parse_length(table.value(row, Some(col)), source, "STACK_ID")? as StackId
                }
                None => -1,
            };

            let item_type_id = self.add_item_type(width, height, oriented)?;
            self.set_item_type_stack_id(item_type_id, stack_id)?;
            self.set_item_type_profit(item_type_id, profit)?;
            self.set_item_type_copies(item_type_id, copies)?;
            self.set_item_type_copies_min(item_type_id, copies_min)?;
        }
        Ok(())
    }

    // Build.

    pub fn build(mut self) -> Result<Instance> {
        if self.instance.objective == Objective::VariableSizedBinPackingCuttingCost {
            return Err(Error::invalid(
                "the objective 'VariableSizedBinPackingCuttingCost' is not available for the \
                 problem type 'rectangleguillotine'.",
            ));
        }

        check_number_of_cutting_costs(&self.instance)?;

        for bin_type in &mut self.instance.bin_types {
            for resource in &mut bin_type.resources {
                if resource.tolerance < 0.0 {
                    resource.tolerance = compute_resource_tolerance(resource.capacity);
                }
            }
        }

        resolve_item_types_unlimited_copies(&mut self.instance)?;

        if self.instance.parameters.number_of_stages == -1 {
            let max_stages = self
                .instance
                .bin_types
                .iter()
                .map(|bin_type| bin_type.rect.w + bin_type.rect.h)
                .max()
                .unwrap_or(0);
            self.instance.parameters.number_of_stages = max_stages;
            self.instance.parameters.cut_type = CutType::Exact;
            self.instance.parameters.first_stage_orientation = CutOrientation::Any;
        }

        let required_cutting_costs = number_of_required_cutting_costs(&self.instance);
        let cutting_costs = &mut self.instance.parameters.cutting_costs;
        if (cutting_costs.len() as Counter) < required_cutting_costs {
            cutting_costs.resize(required_cutting_costs as usize, CutCost::default());
        }

        if self.instance.parameters.number_of_stages == 2 {
            if self.instance.parameters.minimum_distance_2_cuts != 0 {
                return Err(Error::invalid(
                    "minimum_distance_2_cuts is not allowed if number_of_stages == 2.",
                ));
            }
            if self.instance.parameters.maximum_distance_2_cuts != -1 {
                return Err(Error::invalid(
                    "maximum_distance_2_cuts is not allowed if number_of_stages == 2.",
                ));
            }
            if self.instance.parameters.maximum_number_2_cuts != -1 {
                return Err(Error::invalid(
                    "maximum_number_2_cuts is not allowed if number_of_stages == 2.",
                ));
            }
        }

        if self.instance.parameters.maximum_number_1_cuts == 0 {
            return Err(Error::invalid("maximum_number_1_cuts must not be 0."));
        }
        if self.instance.parameters.maximum_number_2_cuts == 0 {
            return Err(Error::invalid("maximum_number_2_cuts must not be 0."));
        }

        build_stacks(&mut self.instance)?;

        let bin_types_area_max = self.bin_types_area_max();
        let objective = self.instance.objective;
        let mut number_of_items: ItemPos = 0;
        let mut item_profit: Profit = 0.0;
        let mut item_area: Area = 0;
        let mut largest_item_profit: Profit = 0.0;
        let mut largest_efficiency_item_type_id: ItemTypeId = -1;
        let mut largest_efficiency: Profit = f64::NEG_INFINITY;
        let mut largest_item_copies: ItemPos = 0;
        let mut all_item_types_infinite_copies = true;
        let mut all_item_types_oriented = true;

        for item_type_id in 0..self.instance.item_types.len() {
            let item_type = &mut self.instance.item_types[item_type_id];

            if item_type.copies_min == -1 {
                item_type.copies_min = if objective == Objective::Knapsack {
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
            if objective != Objective::Knapsack && item_type.copies_min != item_type.copies {
                return Err(Error::invalid(format!(
                    "item type {} has 'copies_min' ({}) != 'copies' ({}), which is only \
                     allowed with the 'Knapsack' objective.",
                    item_type_id, item_type.copies_min, item_type.copies
                )));
            }

            number_of_items += item_type.copies;
            item_profit += item_type.copies as Profit * item_type.profit;
            largest_item_profit = largest_item_profit.max(item_type.profit);
            item_area += item_type.copies * item_type.area();

            let area = item_type.area();
            if area > 0 {
                let efficiency = item_type.profit / area as Profit;
                if efficiency > largest_efficiency {
                    largest_efficiency = efficiency;
                    largest_efficiency_item_type_id = item_type_id as ItemTypeId;
                }
            }

            let infinite_copies = (bin_types_area_max - 1) / area + 1;
            if item_type.copies < infinite_copies {
                all_item_types_infinite_copies = false;
            }
            largest_item_copies = largest_item_copies.max(item_type.copies);
            if !item_type.oriented {
                all_item_types_oriented = false;
            }
        }

        self.instance.number_of_items = number_of_items;
        self.instance.item_profit = item_profit;
        self.instance.item_area = item_area;
        self.instance.largest_item_profit = largest_item_profit;
        self.instance.largest_efficiency_item_type_id = largest_efficiency_item_type_id;
        self.instance.largest_item_copies = largest_item_copies;
        self.instance.all_item_types_infinite_copies = all_item_types_infinite_copies;
        self.instance.all_item_types_oriented = all_item_types_oriented;

        let mut bins_area_sum: Area = 0;
        let mut previous_bins_area_value: Area = 0;
        let mut largest_bin_cost: Profit = 0.0;
        let mut number_of_defects: DefectId = 0;
        let mut bin_type_ids: Vec<BinTypeId> = Vec::new();
        let mut previous_bins_area: Vec<Area> = Vec::new();

        for bin_type_id in 0..self.instance.bin_types.len() {
            let bin_type = &mut self.instance.bin_types[bin_type_id];
            if bin_type.copies == -1 {
                bin_type.copies = number_of_items;
            }
            let area = bin_type.area();
            bins_area_sum += bin_type.copies * area;
            for _ in 0..bin_type.copies {
                bin_type_ids.push(bin_type_id as BinTypeId);
                previous_bins_area.push(previous_bins_area_value);
                previous_bins_area_value += area;
            }
            largest_bin_cost = largest_bin_cost.max(bin_type.cost);
            number_of_defects += bin_type.defects.len() as DefectId;
        }

        self.instance.bins_area_sum = bins_area_sum;
        self.instance.previous_bins_area = previous_bins_area;
        self.instance.bin_type_ids = bin_type_ids;
        self.instance.largest_bin_cost = largest_bin_cost;
        self.instance.number_of_defects = number_of_defects;

        map_item_resources(&mut self.instance)?;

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

        let number_of_bin_types = self.instance.bin_types.len();
        for bin_type_id in 0..number_of_bin_types {
            let (copies, copies_min, fixed_items) = {
                let bin_type = &self.instance.bin_types[bin_type_id];
                (
                    bin_type.copies,
                    bin_type.copies_min,
                    bin_type.fixed_items.clone(),
                )
            };
            if !fixed_items.is_empty() && copies_min != copies {
                return Err(Error::invalid(format!(
                    "bin type {} has fixed items but copies_min ({}) != copies ({}); a bin \
                     type with fixed items must be mandatory (copies_min == copies).",
                    bin_type_id, copies_min, copies
                )));
            }
            for fixed_item in fixed_items {
                self.instance.item_types[fixed_item.item_type_id as usize].copies_fixed += copies;
            }
        }

        let mut leftover_value_factor = 0.0;
        for bin_type in &self.instance.bin_types {
            let space = bin_type.area() as f64;
            let value = leftover_value(
                self.instance.parameters.leftover_value_type,
                [
                    (bin_type.rect.w - bin_type.left_trim - bin_type.right_trim) as f64,
                    (bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim) as f64,
                ],
                [0.0, 0.0],
                false,
            );
            if value <= 0.0 {
                continue;
            }
            if leftover_value_factor == 0.0 || space / value < leftover_value_factor {
                leftover_value_factor = space / value;
            }
        }
        self.instance.leftover_value_factor = leftover_value_factor;

        Ok(self.instance)
    }

    // Helpers.

    fn bin_type_mut(&mut self, bin_type_id: BinTypeId) -> Result<&mut BinType> {
        let number_of_bin_types = self.instance.bin_types.len();
        self.instance
            .bin_types
            .get_mut(bin_type_id as usize)
            .ok_or_else(|| {
                Error::invalid(format!(
                    "invalid 'bin_type_id'; bin_type_id: {}; number of bin types: {}.",
                    bin_type_id, number_of_bin_types
                ))
            })
    }

    fn item_type_mut(&mut self, item_type_id: ItemTypeId) -> Result<&mut ItemType> {
        let number_of_item_types = self.instance.item_types.len();
        self.instance
            .item_types
            .get_mut(item_type_id as usize)
            .ok_or_else(|| {
                Error::invalid(format!(
                    "invalid 'item_type_id'; item_type_id: {}; number of item types: {}.",
                    item_type_id, number_of_item_types
                ))
            })
    }

    fn bin_types_area_max(&self) -> Area {
        self.instance
            .bin_types
            .iter()
            .map(|bin_type| bin_type.area())
            .max()
            .unwrap_or(0)
    }
}

fn number_of_required_cutting_costs(instance: &Instance) -> Counter {
    let extra = matches!(
        instance.parameters.cut_type,
        CutType::NonExact | CutType::Roadef2018
    );
    1 + instance.parameters.number_of_stages + if extra { 1 } else { 0 }
}

fn check_number_of_cutting_costs(instance: &Instance) -> Result<()> {
    if instance.objective != Objective::BinPackingCuttingCost {
        return Ok(());
    }
    if instance.parameters.number_of_stages == -1 {
        return Ok(());
    }
    let expected = number_of_required_cutting_costs(instance);
    if instance.parameters.cutting_costs.len() as Counter > expected {
        return Err(Error::invalid(format!(
            "too many cutting costs; number of cutting costs: {}; expected at most: {}.",
            instance.parameters.cutting_costs.len(),
            expected
        )));
    }
    Ok(())
}

fn resolve_item_types_unlimited_copies(instance: &mut Instance) -> Result<()> {
    if instance.item_types.iter().all(|item| item.copies != -1) {
        return Ok(());
    }
    if instance.objective != Objective::Knapsack {
        return Err(Error::invalid(
            "item types with unlimited copies ('copies' == -1) are only allowed with the \
             'Knapsack' objective.",
        ));
    }
    if instance
        .bin_types
        .iter()
        .any(|bin_type| bin_type.copies == -1)
    {
        return Err(Error::invalid(
            "item types with unlimited copies ('copies' == -1) are not allowed if a bin type \
             has unlimited copies too.",
        ));
    }

    let mut bins_area: Area = 0;
    for bin_type in &instance.bin_types {
        bins_area += bin_type.copies * bin_type.area();
    }
    for item_type in &mut instance.item_types {
        if item_type.copies == -1 {
            if item_type.area() <= 0 {
                return Err(Error::invalid(
                    "an item type has unlimited copies ('copies' == -1) and an area of 0.",
                ));
            }
            item_type.copies = (bins_area - 1) / item_type.area() + 1;
        }
    }
    Ok(())
}

fn build_stacks(instance: &mut Instance) -> Result<()> {
    let any_named = instance
        .item_types
        .iter()
        .any(|item_type| item_type.stack_id >= 0);
    let any_unnamed = instance
        .item_types
        .iter()
        .any(|item_type| item_type.stack_id < 0);
    if any_named && any_unnamed {
        return Err(Error::invalid(
            "mixed named (stack_id >= 0) and unnamed (stack_id == -1) item types are not \
             supported.",
        ));
    }

    if any_named {
        let mut number_of_stacks: StackId = 0;
        for item_type in &instance.item_types {
            number_of_stacks = number_of_stacks.max(item_type.stack_id + 1);
        }
        let mut stack_sizes = vec![0 as ItemPos; number_of_stacks as usize];
        for item_type in &instance.item_types {
            stack_sizes[item_type.stack_id as usize] += item_type.copies;
        }

        let mut stack_offsets = vec![0 as ItemPos; number_of_stacks as usize + 1];
        for stack_id in 0..number_of_stacks as usize {
            stack_offsets[stack_id + 1] = stack_offsets[stack_id] + stack_sizes[stack_id];
        }
        let mut item_type_ids =
            vec![0 as ItemTypeId; stack_offsets[number_of_stacks as usize] as usize];
        let mut write_pos = vec![0 as ItemPos; number_of_stacks as usize];
        for item_type_id in 0..instance.item_types.len() {
            let item_type = &mut instance.item_types[item_type_id];
            let stack_id = item_type.stack_id as usize;
            item_type.stack_pos = write_pos[stack_id];
            let offset = stack_offsets[stack_id] + write_pos[stack_id];
            for copy in 0..item_type.copies {
                item_type_ids[(offset + copy) as usize] = item_type_id as ItemTypeId;
            }
            write_pos[stack_id] += item_type.copies;
        }

        instance.stack_offsets = stack_offsets;
        instance.item_type_ids = item_type_ids;
    } else {
        let number_of_stacks = instance.item_types.len();
        let mut stack_offsets = vec![0 as ItemPos; number_of_stacks + 1];
        let mut total_copies: ItemPos = 0;
        for (item_type_id, item_type) in instance.item_types.iter_mut().enumerate() {
            stack_offsets[item_type_id] = total_copies;
            item_type.stack_id = item_type_id as StackId;
            item_type.stack_pos = 0;
            total_copies += item_type.copies;
        }
        stack_offsets[number_of_stacks] = total_copies;

        let mut item_type_ids = Vec::with_capacity(total_copies as usize);
        for (item_type_id, item_type) in instance.item_types.iter().enumerate() {
            item_type_ids.extend(std::iter::repeat_n(
                item_type_id as ItemTypeId,
                item_type.copies as usize,
            ));
        }

        instance.stack_offsets = stack_offsets;
        instance.item_type_ids = item_type_ids;
    }

    let number_of_stacks = instance.number_of_stacks();
    let mut contains = vec![false; number_of_stacks as usize];
    let mut number_of_non_empty_stacks: StackId = 0;
    for item_type in &instance.item_types {
        let stack_id = item_type.stack_id as usize;
        if !contains[stack_id] {
            contains[stack_id] = true;
            number_of_non_empty_stacks += 1;
        }
    }
    instance.number_of_non_empty_stacks = number_of_non_empty_stacks;
    Ok(())
}

fn map_item_resources(instance: &mut Instance) -> Result<()> {
    let number_of_bin_types = instance.bin_types.len();
    for item_type in &mut instance.item_types {
        item_type.resources = vec![Vec::new(); number_of_bin_types];
    }

    let bin_types = std::mem::take(&mut instance.bin_types);
    let result = (|| -> Result<()> {
        for (bin_type_id, bin_type) in bin_types.iter().enumerate() {
            for (resource_id, resource) in bin_type.resources.iter().enumerate() {
                let mut seen: HashSet<ItemTypeId> = HashSet::new();
                for (consumption_pos, (item_type_id, schedule)) in
                    resource.item_consumptions.iter().enumerate()
                {
                    if !seen.insert(*item_type_id) {
                        return Err(Error::invalid(format!(
                            "resource {} of bin type {} has more than one consumption entry for \
                             item type {}; 'add_resource_consumption' may only be called once per \
                             (item type, resource) pair.",
                            resource_id, bin_type_id, item_type_id
                        )));
                    }
                    if !schedule.is_empty() {
                        instance.item_types[*item_type_id as usize].resources[bin_type_id].push(
                            ItemResourceConsumption {
                                resource_id: resource_id as ResourceId,
                                consumption_pos,
                            },
                        );
                    }
                }
            }
        }
        Ok(())
    })();
    instance.bin_types = bin_types;
    result
}
