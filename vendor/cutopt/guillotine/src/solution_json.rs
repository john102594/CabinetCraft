//! JSON export of a solution, port of `Solution::to_json`.

use serde_json::{json, Value};

use crate::solution::Solution;

impl Solution<'_> {
    /// JSON layout of the cut tree, intended for external visualizers.
    ///
    /// This is the JSON counterpart of the certificate CSV: each plate has
    /// its dimensions, copies and the complete guillotine tree.  Node ids and
    /// parent ids match the certificate; `Type` keeps the certificate
    /// sentinel values and `Kind` provides a readable label.
    pub fn to_layout_json(&self) -> Value {
        let plates: Vec<Value> = self
            .bins()
            .iter()
            .enumerate()
            .map(|(plate_id, bin)| {
                let bin_type = self.instance().bin_type(bin.bin_type_id);
                let nodes: Vec<Value> = bin
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(node_id, node)| {
                        let kind = if node.f < 0 {
                            "bin"
                        } else {
                            match node.item_type_id {
                                -1 => "waste",
                                -2 => "cut",
                                -3 => "residual",
                                -4 => "defect",
                                _ => "item",
                            }
                        };
                        let parent = if node.f < 0 {
                            Value::Null
                        } else {
                            serde_json::json!(node.f)
                        };
                        json!({
                            "NodeId": node_id,
                            "ParentId": parent,
                            "X": node.l,
                            "Y": node.b,
                            "Width": node.r - node.l,
                            "Height": node.t - node.b,
                            "Type": node.item_type_id,
                            "Kind": kind,
                            "Depth": node.d,
                            "Children": node.children,
                        })
                    })
                    .collect();
                json!({
                    "PlateId": plate_id,
                    "BinTypeId": bin.bin_type_id,
                    "Copies": bin.copies,
                    "Width": bin_type.rect.w,
                    "Height": bin_type.rect.h,
                    "FirstCutOrientation": bin.first_cut_orientation.to_string(),
                    "Nodes": nodes,
                })
            })
            .collect();
        json!({ "Plates": plates })
    }

    /// Export the solution indicators as JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "NumberOfItems": self.number_of_items(),
            "ItemArea": self.item_area(),
            "ItemProfit": self.profit(),
            "NumberOfBins": self.number_of_bins(),
            "NumberOfDifferentBins": self.number_of_different_bins(),
            "BinArea": self.full_area(),
            "BinCost": self.cost(),
            "CuttingCost": self.cutting_cost(),
            "Waste": self.waste(),
            "WastePercentage": self.waste_percentage(),
            "FullWaste": self.full_waste(),
            "FullWastePercentage": self.full_waste_percentage(),
            "Width": self.width(),
            "Height": self.height(),
            "SecondLeftoverValue": self.second_leftover_value(),
            "LeftoverReuseScore": self.leftover_reuse_score(),
            "TotalLeftoverValue": self.total_leftover_value(),
            "NetCost": self.net_cost(),
            "NumberOfStages": self.number_of_stages(),
            "Feasible": {
                "Feasible": self.feasible(),
                "NumberOfStages": self.number_of_stages_feasible(),
                "MinimumWasteLength": self.minimum_waste_length_feasible(),
                "MinimumDistance1Cuts": self.minimum_distance_1_cuts_feasible(),
                "MaximumDistance1Cuts": self.maximum_distance_1_cuts_feasible(),
                "MinimumDistance2Cuts": self.minimum_distance_2_cuts_feasible(),
                "MaximumDistance2Cuts": self.maximum_distance_2_cuts_feasible(),
                "MaximumNumber1Cuts": self.maximum_number_1_cuts_feasible(),
                "MaximumNumber2Cuts": self.maximum_number_2_cuts_feasible(),
                "Stacks": self.stacks_feasible(),
                "Defects": self.defects_feasible(),
                "Trims": self.trims_feasible(),
                "CutThroughDefects": self.cut_through_defects_feasible(),
                "ItemCopies": self.item_copies_feasible(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{CutOrientation, InstanceBuilder, SolutionBuilder};

    #[test]
    fn solution_json_has_the_main_indicators() {
        let mut builder = InstanceBuilder::new();
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();

        let mut solution_builder = SolutionBuilder::new(&instance);
        solution_builder
            .add_bin(0, 1, CutOrientation::Vertical)
            .unwrap();
        solution_builder.add_node(1, 5).unwrap();
        solution_builder.add_node(2, 5).unwrap();
        solution_builder.set_last_node_item(0).unwrap();
        let solution = solution_builder.build().unwrap();

        let value = solution.to_json();
        assert_eq!(value["NumberOfItems"], 1);
        assert_eq!(value["NumberOfBins"], 1);
        assert_eq!(value["BinArea"], 100);
        assert_eq!(value["Feasible"]["Feasible"], true);
        let layout = solution.to_layout_json();
        assert_eq!(layout["Plates"].as_array().unwrap().len(), 1);
        assert_eq!(layout["Plates"][0]["Width"], 10);
        let nodes = layout["Plates"][0]["Nodes"].as_array().unwrap();
        assert!(nodes.len() >= 3);
        assert_eq!(nodes[0]["Kind"], "bin");
        assert!(nodes.iter().any(|node| node["Kind"] == "cut"));

        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(|key| key.as_str())
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "BinArea",
                "BinCost",
                "CuttingCost",
                "Feasible",
                "FullWaste",
                "FullWastePercentage",
                "Height",
                "ItemArea",
                "ItemProfit",
                "LeftoverReuseScore",
                "NetCost",
                "NumberOfBins",
                "NumberOfDifferentBins",
                "NumberOfItems",
                "NumberOfStages",
                "SecondLeftoverValue",
                "TotalLeftoverValue",
                "Waste",
                "WastePercentage",
                "Width",
            ]
        );
        let mut feasible_keys: Vec<&str> = value["Feasible"]
            .as_object()
            .unwrap()
            .keys()
            .map(|key| key.as_str())
            .collect();
        feasible_keys.sort();
        assert_eq!(
            feasible_keys,
            vec![
                "CutThroughDefects",
                "Defects",
                "Feasible",
                "ItemCopies",
                "MaximumDistance1Cuts",
                "MaximumDistance2Cuts",
                "MaximumNumber1Cuts",
                "MaximumNumber2Cuts",
                "MinimumDistance1Cuts",
                "MinimumDistance2Cuts",
                "MinimumWasteLength",
                "NumberOfStages",
                "Stacks",
                "Trims",
            ]
        );
    }
}
