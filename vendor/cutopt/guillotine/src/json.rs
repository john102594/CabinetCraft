//! JSON instance reader (`--input`), port of `InstanceBuilder::read`.

use std::path::Path;

use serde_json::Value;

use crate::builder::InstanceBuilder;
use crate::error::{Error, Result};
use crate::leftover_rules::LeftoverRules;
use crate::types::{ItemTypeId, LeftoverValueType, StackId, TrimType};

impl InstanceBuilder {
    /// Read an instance from a JSON file.
    pub fn read_json_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|error| Error::io(path.as_ref().to_path_buf(), error))?;
        self.read_json_str(&content)
    }

    /// Read an instance from a JSON string.
    pub fn read_json_str(&mut self, content: &str) -> Result<()> {
        let root: Value = serde_json::from_str(content)
            .map_err(|error| Error::invalid(format!("invalid JSON: {}", error)))?;
        self.read_json_value(&root)
    }

    fn read_json_value(&mut self, root: &Value) -> Result<()> {
        let objective = root
            .get("objective")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::invalid("missing \"objective\" field."))?;
        self.set_objective(objective.parse()?);

        if let Some(value) = root.get("knapsack_goal") {
            self.set_knapsack_goal(f64_of(value, "knapsack_goal")?);
        }
        if let Some(value) = root.get("knapsack_cutoff") {
            self.set_knapsack_cutoff(f64_of(value, "knapsack_cutoff")?);
        }
        if let Some(value) = root.get("number_of_stages") {
            if value.is_string() {
                self.set_number_of_stages_unlimited();
            } else {
                self.set_number_of_stages(i64_of(value, "number_of_stages")?);
            }
        }
        if let Some(value) = root.get("cut_type") {
            self.set_cut_type(str_of(value, "cut_type")?.parse()?);
        }
        if let Some(value) = root.get("first_stage_orientation") {
            self.set_first_stage_orientation(str_of(value, "first_stage_orientation")?.parse()?);
        }
        if let Some(value) = root.get("minimum_distance_1_cuts") {
            self.set_minimum_distance_1_cuts(i64_of(value, "minimum_distance_1_cuts")?);
        }
        if let Some(value) = root.get("maximum_distance_1_cuts") {
            self.set_maximum_distance_1_cuts(i64_of(value, "maximum_distance_1_cuts")?);
        }
        if let Some(value) = root.get("minimum_distance_2_cuts") {
            self.set_minimum_distance_2_cuts(i64_of(value, "minimum_distance_2_cuts")?);
        }
        if let Some(value) = root.get("maximum_distance_2_cuts") {
            self.set_maximum_distance_2_cuts(i64_of(value, "maximum_distance_2_cuts")?);
        }
        if let Some(value) = root.get("minimum_waste_length") {
            self.set_minimum_waste_length(i64_of(value, "minimum_waste_length")?);
        }
        if let Some(value) = root.get("maximum_number_1_cuts") {
            self.set_maximum_number_1_cuts(i64_of(value, "maximum_number_1_cuts")?);
        }
        if let Some(value) = root.get("maximum_number_2_cuts") {
            self.set_maximum_number_2_cuts(i64_of(value, "maximum_number_2_cuts")?);
        }
        if let Some(value) = root.get("cut_through_defects") {
            self.set_cut_through_defects(bool_of(value, "cut_through_defects")?);
        }
        if let Some(value) = root.get("cut_thickness") {
            self.set_cut_thickness(i64_of(value, "cut_thickness")?);
        }
        if let Some(value) = root.get("leftover_value_type") {
            let leftover_value_type: LeftoverValueType =
                str_of(value, "leftover_value_type")?.parse()?;
            self.set_leftover_value_type(leftover_value_type);
        }
        if let Some(value) = root.get("leftover_rules") {
            let rules: LeftoverRules = serde_json::from_value(value.clone())
                .map_err(|error| Error::invalid(format!("invalid \"leftover_rules\": {error}")))?;
            rules.validate()?;
            self.set_leftover_rules(Some(rules));
        }
        if let Some(value) = root.get("cutting_costs") {
            let costs = value
                .as_array()
                .ok_or_else(|| Error::invalid("\"cutting_costs\" must be an array."))?;
            for (stage_id, cost) in costs.iter().enumerate() {
                if let Some(fixed) = cost.get("fixed") {
                    self.set_fixed_cutting_cost(
                        stage_id as i64,
                        i64_of(fixed, "cutting_costs.fixed")?,
                    );
                }
                if let Some(variable) = cost.get("variable") {
                    self.set_variable_cutting_cost(
                        stage_id as i64,
                        i64_of(variable, "cutting_costs.variable")?,
                    );
                }
            }
        }
        if let Some(value) = root.get("waste_cost") {
            self.set_waste_cost(i64_of(value, "waste_cost")?);
        }

        let bin_types = root
            .get("bin_types")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::invalid("\"bin_types\" must be an array."))?;
        for bin_type in bin_types {
            let width = i64_of(
                bin_type
                    .get("width")
                    .ok_or_else(|| Error::invalid("missing bin type \"width\"."))?,
                "width",
            )?;
            let height = i64_of(
                bin_type
                    .get("height")
                    .ok_or_else(|| Error::invalid("missing bin type \"height\"."))?,
                "height",
            )?;
            let bin_type_id = self.add_bin_type(width, height)?;

            if let Some(value) = bin_type.get("cost") {
                self.set_bin_type_cost(bin_type_id, f64_of(value, "cost")?)?;
            }
            if let Some(value) = bin_type.get("copies") {
                self.set_bin_type_copies(bin_type_id, i64_of(value, "copies")?)?;
            }
            if let Some(value) = bin_type.get("copies_min") {
                self.set_bin_type_copies_min(bin_type_id, i64_of(value, "copies_min")?)?;
            }

            let trim = |name: &str, default_type: TrimType| -> Result<(i64, TrimType)> {
                let length = match bin_type.get(name) {
                    Some(value) => i64_of(value, name)?,
                    None => 0,
                };
                let type_name = format!("{}_type", name);
                let trim_type = match bin_type.get(&type_name) {
                    Some(value) => str_of(value, &type_name)?.parse()?,
                    None => default_type,
                };
                Ok((length, trim_type))
            };
            let (bottom_trim, bottom_trim_type) = trim("bottom_trim", TrimType::Hard)?;
            let (top_trim, top_trim_type) = trim("top_trim", TrimType::Soft)?;
            let (left_trim, left_trim_type) = trim("left_trim", TrimType::Hard)?;
            let (right_trim, right_trim_type) = trim("right_trim", TrimType::Soft)?;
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

            if let Some(defects) = bin_type.get("defects").and_then(Value::as_array) {
                for defect in defects {
                    let x = i64_of(
                        defect
                            .get("x")
                            .ok_or_else(|| Error::invalid("missing defect \"x\"."))?,
                        "x",
                    )?;
                    let y = i64_of(
                        defect
                            .get("y")
                            .ok_or_else(|| Error::invalid("missing defect \"y\"."))?,
                        "y",
                    )?;
                    let width = i64_of(
                        defect
                            .get("width")
                            .ok_or_else(|| Error::invalid("missing defect \"width\"."))?,
                        "width",
                    )?;
                    let height = i64_of(
                        defect
                            .get("height")
                            .ok_or_else(|| Error::invalid("missing defect \"height\"."))?,
                        "height",
                    )?;
                    self.add_defect(bin_type_id, x, y, width, height)?;
                }
            }

            if let Some(resources) = bin_type.get("resources").and_then(Value::as_array) {
                for resource in resources {
                    let capacity = f64_of(
                        resource
                            .get("capacity")
                            .ok_or_else(|| Error::invalid("missing resource \"capacity\"."))?,
                        "capacity",
                    )?;
                    let penalize = match resource.get("penalize") {
                        Some(value) => bool_of(value, "penalize")?,
                        None => false,
                    };
                    let penalty = match resource.get("penalty") {
                        Some(value) => f64_of(value, "penalty")?,
                        None => 0.0,
                    };
                    let resource_id =
                        self.add_bin_type_resource(bin_type_id, capacity, penalize, penalty)?;
                    if let Some(value) = resource.get("tolerance") {
                        self.set_bin_type_resource_tolerance(
                            bin_type_id,
                            resource_id,
                            f64_of(value, "tolerance")?,
                        )?;
                    }
                    if let Some(consumptions) =
                        resource.get("consumptions").and_then(Value::as_array)
                    {
                        for consumption in consumptions {
                            let item_type_id = i64_of(
                                consumption.get("item_type_id").ok_or_else(|| {
                                    Error::invalid("missing consumption \"item_type_id\".")
                                })?,
                                "item_type_id",
                            )? as ItemTypeId;
                            let schedule = if let Some(schedule) =
                                consumption.get("consumption_schedule")
                            {
                                let values = schedule.as_array().ok_or_else(|| {
                                    Error::invalid("\"consumption_schedule\" must be an array.")
                                })?;
                                let mut schedule = Vec::with_capacity(values.len());
                                for value in values {
                                    schedule.push(f64_of(value, "consumption_schedule")?);
                                }
                                schedule
                            } else {
                                let value = consumption.get("consumption").ok_or_else(|| {
                                    Error::invalid(
                                        "missing consumption \"consumption\" or \
                                         \"consumption_schedule\".",
                                    )
                                })?;
                                vec![f64_of(value, "consumption")?]
                            };
                            self.add_resource_consumption(
                                bin_type_id,
                                resource_id,
                                item_type_id,
                                schedule,
                            )?;
                        }
                    }
                }
            }
        }

        let item_types = root
            .get("item_types")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::invalid("\"item_types\" must be an array."))?;
        for item_type in item_types {
            let width = i64_of(
                item_type
                    .get("width")
                    .ok_or_else(|| Error::invalid("missing item type \"width\"."))?,
                "width",
            )?;
            let height = i64_of(
                item_type
                    .get("height")
                    .ok_or_else(|| Error::invalid("missing item type \"height\"."))?,
                "height",
            )?;
            let oriented = match item_type.get("oriented") {
                Some(value) => bool_of(value, "oriented")?,
                None => false,
            };
            let stack_id = match item_type.get("stack_id") {
                Some(value) => i64_of(value, "stack_id")? as StackId,
                None => -1,
            };
            let item_type_id = self.add_item_type(width, height, oriented)?;
            self.set_item_type_stack_id(item_type_id, stack_id)?;
            if let Some(value) = item_type.get("profit") {
                self.set_item_type_profit(item_type_id, f64_of(value, "profit")?)?;
            }
            if let Some(value) = item_type.get("copies") {
                self.set_item_type_copies(item_type_id, i64_of(value, "copies")?)?;
            }
            if let Some(value) = item_type.get("copies_min") {
                self.set_item_type_copies_min(item_type_id, i64_of(value, "copies_min")?)?;
            }
        }

        Ok(())
    }
}

fn i64_of(value: &Value, name: &str) -> Result<i64> {
    value
        .as_i64()
        .or_else(|| {
            value
                .as_f64()
                .filter(|number| number.fract() == 0.0)
                .map(|number| number as i64)
        })
        .ok_or_else(|| Error::invalid(format!("\"{}\" must be an integer.", name)))
}

fn f64_of(value: &Value, name: &str) -> Result<f64> {
    value
        .as_f64()
        .ok_or_else(|| Error::invalid(format!("\"{}\" must be a number.", name)))
}

fn str_of<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value
        .as_str()
        .ok_or_else(|| Error::invalid(format!("\"{}\" must be a string.", name)))
}

fn bool_of(value: &Value, name: &str) -> Result<bool> {
    if let Some(value) = value.as_bool() {
        return Ok(value);
    }
    if let Some(value) = value.as_i64() {
        return Ok(value != 0);
    }
    Err(Error::invalid(format!("\"{}\" must be a boolean.", name)))
}
