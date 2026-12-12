//! Instance writers (CSV and JSON), port of `Instance::write_csv` and
//! `Instance::write_json`.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::types::{Objective, TrimType};

/// File format of an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceFormat {
    Csv,
    Json,
}

impl Instance {
    /// Write the instance in the requested format.
    pub fn write_with_format(&self, path: impl AsRef<Path>, format: InstanceFormat) -> Result<()> {
        match format {
            InstanceFormat::Csv => self.write_csv(path),
            InstanceFormat::Json => self.write_json(path),
        }
    }

    /// Write the instance, choosing JSON for a `.json` path and CSV otherwise.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        let is_json = path
            .as_ref()
            .extension()
            .map(|extension| extension == "json")
            .unwrap_or(false);
        if is_json {
            self.write_json(path)
        } else {
            self.write_csv(path)
        }
    }

    /// Write the instance as a set of CSV files sharing the `base` prefix.
    pub fn write_csv(&self, base: impl AsRef<Path>) -> Result<()> {
        for bin_type_id in 0..self.number_of_bin_types() {
            if self.bin_type(bin_type_id).number_of_resources() > 0 {
                return Err(Error::invalid(format!(
                    "bin type {} has resources, which the CSV format cannot represent; use \
                     JSON instead.",
                    bin_type_id
                )));
            }
        }
        let base = base.as_ref();

        let items_path = suffixed(base, "_items.csv");
        let mut items =
            String::from("ID,WIDTH,HEIGHT,PROFIT,COPIES,COPIES_MIN,ORIENTED,STACK_ID\n");
        for item_type_id in 0..self.number_of_item_types() {
            let item_type = self.item_type(item_type_id);
            items.push_str(&format!(
                "{},{},{},{},{},{},{},{}\n",
                item_type_id,
                item_type.rect.w,
                item_type.rect.h,
                item_type.profit,
                item_type.copies,
                item_type.copies_min,
                item_type.oriented as i32,
                item_type.stack_id
            ));
        }
        std::fs::write(&items_path, items).map_err(|error| Error::io(&items_path, error))?;

        let bins_path = suffixed(base, "_bins.csv");
        let mut bins = String::from(
            "ID,WIDTH,HEIGHT,COST,COPIES,COPIES_MIN,BOTTOM_TRIM,TOP_TRIM,LEFT_TRIM,RIGHT_TRIM,\
             BOTTOM_TRIM_TYPE,TOP_TRIM_TYPE,LEFT_TRIM_TYPE,RIGHT_TRIM_TYPE\n",
        );
        for bin_type_id in 0..self.number_of_bin_types() {
            let bin_type = self.bin_type(bin_type_id);
            bins.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                bin_type_id,
                bin_type.rect.w,
                bin_type.rect.h,
                bin_type.cost,
                bin_type.copies,
                bin_type.copies_min,
                bin_type.bottom_trim,
                bin_type.top_trim,
                bin_type.left_trim,
                bin_type.right_trim,
                bin_type.bottom_trim_type,
                bin_type.top_trim_type,
                bin_type.left_trim_type,
                bin_type.right_trim_type
            ));
        }
        std::fs::write(&bins_path, bins).map_err(|error| Error::io(&bins_path, error))?;

        if self.number_of_defects() > 0 {
            let defects_path = suffixed(base, "_defects.csv");
            let mut defects = String::from("ID,BIN,X,Y,WIDTH,HEIGHT\n");
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                for (defect_id, defect) in bin_type.defects.iter().enumerate() {
                    defects.push_str(&format!(
                        "{},{},{},{},{},{}\n",
                        defect_id,
                        bin_type_id,
                        defect.pos.x,
                        defect.pos.y,
                        defect.rect.w,
                        defect.rect.h
                    ));
                }
            }
            std::fs::write(&defects_path, defects)
                .map_err(|error| Error::io(&defects_path, error))?;
        }

        let parameters_path = suffixed(base, "_parameters.csv");
        let parameters = self.parameters();
        let mut content = String::from("NAME,VALUE\n");
        content.push_str(&format!("objective,{}\n", self.objective()));
        content.push_str(&format!(
            "number_of_stages,{}\n",
            parameters.number_of_stages
        ));
        content.push_str(&format!("cut_type,{}\n", parameters.cut_type));
        content.push_str(&format!(
            "first_stage_orientation,{}\n",
            parameters.first_stage_orientation
        ));
        content.push_str(&format!(
            "minimum_distance_1_cuts,{}\n",
            parameters.minimum_distance_1_cuts
        ));
        content.push_str(&format!(
            "maximum_distance_1_cuts,{}\n",
            parameters.maximum_distance_1_cuts
        ));
        content.push_str(&format!(
            "minimum_distance_2_cuts,{}\n",
            parameters.minimum_distance_2_cuts
        ));
        content.push_str(&format!(
            "maximum_distance_2_cuts,{}\n",
            parameters.maximum_distance_2_cuts
        ));
        content.push_str(&format!(
            "minimum_waste_length,{}\n",
            parameters.minimum_waste_length
        ));
        content.push_str(&format!(
            "maximum_number_1_cuts,{}\n",
            parameters.maximum_number_1_cuts
        ));
        content.push_str(&format!(
            "maximum_number_2_cuts,{}\n",
            parameters.maximum_number_2_cuts
        ));
        content.push_str(&format!("cut_thickness,{}\n", parameters.cut_thickness));
        content.push_str(&format!(
            "leftover_value_type,{}\n",
            parameters.leftover_value_type
        ));
        for (stage_id, cost) in parameters.cutting_costs.iter().enumerate() {
            content.push_str(&format!("cuts_fixed_cost_{},{}\n", stage_id, cost.fixed));
            content.push_str(&format!(
                "cuts_variable_cost_{},{}\n",
                stage_id, cost.variable
            ));
        }
        if self.objective() == Objective::BinPackingCuttingCost {
            content.push_str(&format!("waste_cost,{}\n", parameters.waste_cost));
        }
        if self.knapsack_goal().is_finite() {
            content.push_str(&format!("knapsack_goal,{}\n", self.knapsack_goal()));
        }
        if self.knapsack_cutoff().is_finite() {
            content.push_str(&format!("knapsack_cutoff,{}\n", self.knapsack_cutoff()));
        }
        std::fs::write(&parameters_path, content)
            .map_err(|error| Error::io(&parameters_path, error))?;

        Ok(())
    }

    /// Write the instance as a single JSON file.
    pub fn write_json(&self, path: impl AsRef<Path>) -> Result<()> {
        let mut root = Map::new();
        root.insert("objective".to_string(), json!(self.objective().to_string()));
        if self.knapsack_goal().is_finite() {
            root.insert("knapsack_goal".to_string(), json!(self.knapsack_goal()));
        }
        if self.knapsack_cutoff().is_finite() {
            root.insert("knapsack_cutoff".to_string(), json!(self.knapsack_cutoff()));
        }
        let parameters = self.parameters();
        root.insert(
            "number_of_stages".to_string(),
            json!(parameters.number_of_stages),
        );
        root.insert(
            "cut_type".to_string(),
            json!(parameters.cut_type.to_string()),
        );
        root.insert(
            "first_stage_orientation".to_string(),
            json!(parameters.first_stage_orientation.to_string()),
        );
        root.insert(
            "minimum_distance_1_cuts".to_string(),
            json!(parameters.minimum_distance_1_cuts),
        );
        root.insert(
            "maximum_distance_1_cuts".to_string(),
            json!(parameters.maximum_distance_1_cuts),
        );
        root.insert(
            "minimum_distance_2_cuts".to_string(),
            json!(parameters.minimum_distance_2_cuts),
        );
        root.insert(
            "maximum_distance_2_cuts".to_string(),
            json!(parameters.maximum_distance_2_cuts),
        );
        root.insert(
            "minimum_waste_length".to_string(),
            json!(parameters.minimum_waste_length),
        );
        root.insert(
            "maximum_number_1_cuts".to_string(),
            json!(parameters.maximum_number_1_cuts),
        );
        root.insert(
            "maximum_number_2_cuts".to_string(),
            json!(parameters.maximum_number_2_cuts),
        );
        root.insert(
            "cut_through_defects".to_string(),
            json!(parameters.cut_through_defects),
        );
        root.insert("cut_thickness".to_string(), json!(parameters.cut_thickness));
        root.insert(
            "leftover_value_type".to_string(),
            json!(parameters.leftover_value_type.to_string()),
        );
        if let Some(rules) = &parameters.leftover_rules {
            root.insert(
                "leftover_rules".to_string(),
                serde_json::to_value(rules).unwrap_or(Value::Null),
            );
        }
        if !parameters.cutting_costs.is_empty() {
            let costs: Vec<Value> = parameters
                .cutting_costs
                .iter()
                .map(|cost| json!({"fixed": cost.fixed, "variable": cost.variable}))
                .collect();
            root.insert("cutting_costs".to_string(), Value::Array(costs));
        }
        if self.objective() == Objective::BinPackingCuttingCost {
            root.insert("waste_cost".to_string(), json!(parameters.waste_cost));
        }

        let bin_types: Vec<Value> = (0..self.number_of_bin_types())
            .map(|bin_type_id| self.bin_type_json(bin_type_id))
            .collect();
        root.insert("bin_types".to_string(), Value::Array(bin_types));

        let item_types: Vec<Value> = (0..self.number_of_item_types())
            .map(|item_type_id| {
                let item_type = self.item_type(item_type_id);
                json!({
                    "width": item_type.rect.w,
                    "height": item_type.rect.h,
                    "profit": item_type.profit,
                    "copies": item_type.copies,
                    "copies_min": item_type.copies_min,
                    "oriented": item_type.oriented,
                    "stack_id": item_type.stack_id,
                })
            })
            .collect();
        root.insert("item_types".to_string(), Value::Array(item_types));

        let content = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|error| Error::invalid(format!("JSON serialization failed: {}", error)))?;
        std::fs::write(path.as_ref(), content + "\n")
            .map_err(|error| Error::io(path.as_ref().to_path_buf(), error))
    }

    fn bin_type_json(&self, bin_type_id: i32) -> Value {
        let bin_type = self.bin_type(bin_type_id);
        let mut value = json!({
            "width": bin_type.rect.w,
            "height": bin_type.rect.h,
            "cost": bin_type.cost,
            "copies": bin_type.copies,
            "copies_min": bin_type.copies_min,
            "bottom_trim": bin_type.bottom_trim,
            "top_trim": bin_type.top_trim,
            "left_trim": bin_type.left_trim,
            "right_trim": bin_type.right_trim,
            "bottom_trim_type": trim_type_name(bin_type.bottom_trim_type),
            "top_trim_type": trim_type_name(bin_type.top_trim_type),
            "left_trim_type": trim_type_name(bin_type.left_trim_type),
            "right_trim_type": trim_type_name(bin_type.right_trim_type),
        });

        if !bin_type.defects.is_empty() {
            let defects: Vec<Value> = bin_type
                .defects
                .iter()
                .map(|defect| {
                    json!({
                        "x": defect.pos.x,
                        "y": defect.pos.y,
                        "width": defect.rect.w,
                        "height": defect.rect.h,
                    })
                })
                .collect();
            value["defects"] = Value::Array(defects);
        }

        if bin_type.number_of_resources() > 0 {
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

        value
    }
}

fn suffixed(base: &Path, suffix: &str) -> PathBuf {
    let mut path = base.as_os_str().to_os_string();
    path.push(suffix);
    PathBuf::from(path)
}

fn trim_type_name(trim_type: TrimType) -> &'static str {
    match trim_type {
        TrimType::Soft => "Soft",
        TrimType::Hard => "Hard",
    }
}
