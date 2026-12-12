//! Human-readable formatting of instances and solutions.
//!
//! Port of the verbosity-1 branches of `Instance::format` and
//! `Solution::format`.

use crate::instance::Instance;
use crate::solution::Solution;

impl Instance {
    /// Format the instance with the given verbosity level.
    pub fn format(&self, verbosity_level: i32) -> String {
        let mut output = String::new();
        if verbosity_level >= 1 {
            output.push_str(&format!(
                "Objective:                             {}\n\
                 Number of item types:                  {}\n\
                 Number of items:                       {}\n\
                 Number of bin types:                   {}\n\
                 Number of bins:                        {}\n\
                 Number of stacks:                      {}\n\
                 Number of defects:                     {}\n\
                 Number of stages:                      {}\n\
                 Cut type:                              {}\n\
                 First stage orientation:               {}\n\
                 Minimum distance between 1-cuts:       {}\n\
                 Maximum distance between 1-cuts:       {}\n\
                 Minimum distance between 2-cuts:       {}\n\
                 Maximum distance between 2-cuts:       {}\n\
                 Minimum waste length:                  {}\n\
                 Maximum number of consecutive 1-cuts:  {}\n\
                 Maximum number of consecutive 2-cuts:  {}\n\
                 Cut through defects:                   {}\n\
                 Cut thickness:                         {}\n\
                 Leftover value type:                   {}\n\
                 Total item area:                       {}\n\
                 Total item profit:                     {}\n\
                 Largest item profit:                   {}\n\
                 Largest item copies:                   {}\n\
                 Total bin area:                        {}\n\
                 Largest bin cost:                      {}\n",
                self.objective(),
                self.number_of_item_types(),
                self.number_of_items(),
                self.number_of_bin_types(),
                self.number_of_bins(),
                self.number_of_stacks(),
                self.number_of_defects(),
                self.parameters().number_of_stages,
                self.parameters().cut_type,
                self.parameters().first_stage_orientation,
                self.parameters().minimum_distance_1_cuts,
                self.parameters().maximum_distance_1_cuts,
                self.parameters().minimum_distance_2_cuts,
                self.parameters().maximum_distance_2_cuts,
                self.parameters().minimum_waste_length,
                self.parameters().maximum_number_1_cuts,
                self.parameters().maximum_number_2_cuts,
                self.parameters().cut_through_defects,
                self.parameters().cut_thickness,
                self.parameters().leftover_value_type,
                self.item_area(),
                self.item_profit(),
                self.largest_item_profit(),
                self.largest_item_copies(),
                self.bin_area(),
                self.largest_bin_cost(),
            ));
        }

        if verbosity_level >= 2 {
            output.push_str(&format!(
                "\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                "Bin type",
                "Width",
                "Height",
                "Cost",
                "Copies",
                "Copies min",
                "--------",
                "-----",
                "------",
                "----",
                "------",
                "----------"
            ));
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                output.push_str(&format!(
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                    bin_type_id,
                    bin_type.rect.w,
                    bin_type.rect.h,
                    bin_type.cost,
                    bin_type.copies,
                    bin_type.copies_min
                ));
            }

            output.push_str(&format!(
                "\n{:>12}{:>12}{:>12}{:>12}{:>12}\n\
                 {:>12}{:>12}{:>12}{:>12}{:>12}\n",
                "Bin type",
                "Left trim",
                "Right trim",
                "Bottom trim",
                "Top trim",
                "--------",
                "---------",
                "----------",
                "-----------",
                "--------"
            ));
            for bin_type_id in 0..self.number_of_bin_types() {
                let bin_type = self.bin_type(bin_type_id);
                output.push_str(&format!(
                    "{:>12}{:>8}{:>4}{:>8}{:>4}{:>8}{:>4}{:>8}{:>4}\n",
                    bin_type_id,
                    bin_type.left_trim,
                    format!("{}", bin_type.left_trim_type),
                    bin_type.right_trim,
                    format!("{}", bin_type.right_trim_type),
                    bin_type.bottom_trim,
                    format!("{}", bin_type.bottom_trim_type),
                    bin_type.top_trim,
                    format!("{}", bin_type.top_trim_type)
                ));
            }

            if self.number_of_defects() > 0 {
                output.push_str(&format!(
                    "\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                    "Defect", "Bin type", "X", "Y", "width", "Height",
                    "------", "--------", "-", "-", "-----", "------"
                ));
                for bin_type_id in 0..self.number_of_bin_types() {
                    let bin_type = self.bin_type(bin_type_id);
                    for (defect_id, defect) in bin_type.defects.iter().enumerate() {
                        output.push_str(&format!(
                            "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                            defect_id,
                            bin_type_id,
                            defect.pos.x,
                            defect.pos.y,
                            defect.rect.w,
                            defect.rect.h
                        ));
                    }
                }
            }

            output.push_str(&format!(
                "\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n\
                 {:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                "Item type",
                "Width",
                "Height",
                "Profit",
                "Copies",
                "Oriented",
                "Stack id",
                "---------",
                "-----",
                "------",
                "------",
                "------",
                "--------",
                "-----"
            ));
            for item_type_id in 0..self.number_of_item_types() {
                let item_type = self.item_type(item_type_id);
                output.push_str(&format!(
                    "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                    item_type_id,
                    item_type.rect.w,
                    item_type.rect.h,
                    item_type.profit,
                    item_type.copies,
                    item_type.oriented,
                    item_type.stack_id
                ));
            }
        }

        output
    }
}

impl Solution<'_> {
    /// Format the solution with the given verbosity level.
    pub fn format(&self, verbosity_level: i32) -> String {
        let mut output = String::new();
        if verbosity_level >= 1 {
            output.push_str(&format!(
                "Number of items:           {} / {}\n\
                 Item area:                 {} / {}\n\
                 Item profit:               {} / {}\n\
                 Number of bins:            {} / {}\n\
                 Number of different bins:  {}\n\
                 Bin area:                  {} / {}\n\
                 Bin cost:                  {}\n\
                 Cutting cost:              {}\n\
                 Waste:                     {} ({:.6}%)\n\
                 Full waste:                {} ({:.6}%)\n\
                 Width:                     {}\n\
                 Height:                    {}\n\
                 Second leftover value:     {}\n\
                 Total leftover value:      {}\n\
                 Net cost:                  {}\n\
                 Number of stages:          {}\n\
                 Feasible:                  {}\n\
                     Number of stages:      {}\n\
                     Min. waste length:     {}\n\
                     Min. dist. 1-cuts:     {}\n\
                     Max. dist. 1-cuts:     {}\n\
                     Min. dist. 2-cuts:     {}\n\
                     Max. dist. 2-cuts:     {}\n\
                     Max. no. 1-cuts:       {}\n\
                     Max. no. 2-cuts:       {}\n\
                     Stacks:                {}\n\
                     Defects:               {}\n\
                     Trims:                 {}\n\
                     Cut through defects:   {}\n\
                     Item copies:           {}\n",
                self.number_of_items(),
                self.instance().number_of_items(),
                self.item_area(),
                self.instance().item_area(),
                self.profit(),
                self.instance().item_profit(),
                self.number_of_bins(),
                self.instance().number_of_bins(),
                self.number_of_different_bins(),
                self.full_area(),
                self.instance().bin_area(),
                self.cost(),
                self.cutting_cost(),
                self.waste(),
                100.0 * self.waste_percentage(),
                self.full_waste(),
                100.0 * self.full_waste_percentage(),
                self.width(),
                self.height(),
                self.second_leftover_value(),
                self.total_leftover_value(),
                self.net_cost(),
                self.number_of_stages(),
                self.feasible(),
                self.number_of_stages_feasible(),
                self.minimum_waste_length_feasible(),
                self.minimum_distance_1_cuts_feasible(),
                self.maximum_distance_1_cuts_feasible(),
                self.minimum_distance_2_cuts_feasible(),
                self.maximum_distance_2_cuts_feasible(),
                self.maximum_number_1_cuts_feasible(),
                self.maximum_number_2_cuts_feasible(),
                self.stacks_feasible(),
                self.defects_feasible(),
                self.trims_feasible(),
                self.cut_through_defects_feasible(),
                self.item_copies_feasible(),
            ));
        }

        if verbosity_level >= 2 {
            output.push_str(&format!(
                "\n{:>12}{:>12}{:>12}\n{:>12}{:>12}{:>12}\n",
                "Bin", "Type", "Copies", "---", "----", "------"
            ));
            for bin_pos in 0..self.number_of_different_bins() {
                let bin = self.bin(bin_pos);
                output.push_str(&format!(
                    "{:>12}{:>12}{:>12}\n",
                    bin_pos, bin.bin_type_id, bin.copies
                ));
            }
        }

        if verbosity_level >= 3 {
            output.push_str(&format!(
                "\n{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n\
                 {:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                "Bin",
                "Node",
                "Parent",
                "Depth",
                "Left",
                "Right",
                "Bottom",
                "Top",
                "Item",
                "---",
                "----",
                "------",
                "-----",
                "----",
                "-----",
                "------",
                "---",
                "----"
            ));
            for bin_pos in 0..self.number_of_different_bins() {
                let bin = self.bin(bin_pos);
                for (node_id, node) in bin.nodes.iter().enumerate() {
                    output.push_str(&format!(
                        "{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
                        bin_pos,
                        node_id,
                        node.f,
                        node.d,
                        node.l,
                        node.r,
                        node.b,
                        node.t,
                        node.item_type_id
                    ));
                }
            }
        }

        output
    }
}

#[cfg(test)]
mod tests {
    use crate::{CutOrientation, InstanceBuilder, Objective, SolutionBuilder};

    #[test]
    fn instance_and_solution_formatting() {
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::BinPacking);
        builder.add_bin_type(10, 10).unwrap();
        builder.add_item_type(5, 5, true).unwrap();
        builder.set_first_stage_orientation(CutOrientation::Vertical);
        let instance = builder.build().unwrap();

        let text = instance.format(1);
        assert!(text.contains("Objective:                             BinPacking"));
        assert!(text.contains("Number of item types:                  1"));
        assert!(text.contains("Cut type:                              NonExact"));
        assert!(instance.format(0).is_empty());
        let text2 = instance.format(2);
        assert!(text2.contains("Bin type"));
        assert!(text2.contains("Item type"));

        let mut solution_builder = SolutionBuilder::new(&instance);
        solution_builder
            .add_bin(0, 1, CutOrientation::Vertical)
            .unwrap();
        solution_builder.add_node(1, 5).unwrap();
        solution_builder.add_node(2, 5).unwrap();
        solution_builder.set_last_node_item(0).unwrap();
        let solution = solution_builder.build().unwrap();

        let text = solution.format(1);
        assert!(text.contains("Number of bins:            1 / 1"));
        assert!(text.contains("Feasible:                  true"));
        assert!(text.contains("Total leftover value:"));
        assert!(solution.format(2).contains("Copies"));
        assert!(solution.format(3).contains("Node"));
    }
}
