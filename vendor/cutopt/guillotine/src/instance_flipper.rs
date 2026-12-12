//! Transpose an instance along the diagonal, and map solutions back.
//!
//! Port of `rectangleguillotine/instance_flipper.cpp`.

use crate::builder::InstanceBuilder;
use crate::error::Result;
use crate::instance::Instance;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{BinTypeId, CutOrientation, ItemTypeId, Objective, ResourceId};

/// An instance and its transposed version.
pub struct InstanceFlipper<'a> {
    original: &'a Instance,
    flipped: Instance,
}

impl<'a> InstanceFlipper<'a> {
    pub fn new(original: &'a Instance) -> Result<Self> {
        let flipped = flip(original)?;
        Ok(InstanceFlipper { original, flipped })
    }

    pub fn flipped_instance(&self) -> &Instance {
        &self.flipped
    }

    /// Map a solution of the flipped instance back to the original one.
    pub fn unflip_solution(&self, flipped_solution: &Solution) -> Result<Solution<'a>> {
        let mut builder = SolutionBuilder::new(self.original);
        for bin_pos in 0..flipped_solution.number_of_different_bins() {
            let flipped_bin = flipped_solution.bin(bin_pos);
            builder.add_bin(
                flipped_bin.bin_type_id,
                flipped_bin.copies,
                CutOrientation::Horizontal,
            )?;
            for node in &flipped_bin.nodes {
                if node.d <= 0 {
                    continue;
                }
                let cut_position = if node.d % 2 == 1 { node.r } else { node.t };
                builder.add_node(node.d, cut_position)?;
                if node.item_type_id >= 0 {
                    builder.set_last_node_item(node.item_type_id)?;
                }
            }
        }
        builder.build()
    }
}

fn flip(instance: &Instance) -> Result<Instance> {
    let mut builder = InstanceBuilder::new();
    builder.set_objective(if instance.objective() == Objective::OpenDimensionY {
        Objective::OpenDimensionX
    } else {
        instance.objective()
    });
    let mut parameters = instance.parameters().clone();
    parameters.first_stage_orientation = CutOrientation::Vertical;
    builder.set_parameters(parameters);

    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let flipped_bin_type_id = builder.add_bin_type(bin_type.rect.h, bin_type.rect.w)?;
        builder.set_bin_type_cost(flipped_bin_type_id, bin_type.cost)?;
        builder.set_bin_type_copies(flipped_bin_type_id, bin_type.copies)?;
        builder.set_bin_type_copies_min(flipped_bin_type_id, bin_type.copies_min)?;
        builder.add_trims(
            flipped_bin_type_id,
            bin_type.bottom_trim,
            bin_type.bottom_trim_type,
            bin_type.top_trim,
            bin_type.top_trim_type,
            bin_type.left_trim,
            bin_type.left_trim_type,
            bin_type.right_trim,
            bin_type.right_trim_type,
        )?;
        for defect in &bin_type.defects {
            builder.add_defect(
                flipped_bin_type_id,
                defect.pos.y,
                defect.pos.x,
                defect.rect.h,
                defect.rect.w,
            )?;
        }
        for resource in &bin_type.resources {
            let flipped_resource_id = builder.add_bin_type_resource(
                flipped_bin_type_id,
                resource.capacity,
                resource.penalize,
                resource.penalty,
            )?;
            builder.set_bin_type_resource_tolerance(
                flipped_bin_type_id,
                flipped_resource_id,
                resource.tolerance,
            )?;
        }
    }

    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let flipped_item_type_id =
            builder.add_item_type(item_type.rect.h, item_type.rect.w, item_type.oriented)?;
        builder.set_item_type_stack_id(flipped_item_type_id, item_type.stack_id)?;
        builder.set_item_type_profit(flipped_item_type_id, item_type.profit)?;
        builder.set_item_type_copies(flipped_item_type_id, item_type.copies)?;
    }

    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        for resource_id in 0..bin_type.number_of_resources() {
            let resource = bin_type.resource(resource_id);
            for (item_type_id, schedule) in &resource.item_consumptions {
                builder.add_resource_consumption(
                    bin_type_id,
                    resource_id,
                    *item_type_id,
                    schedule.clone(),
                )?;
            }
        }
    }

    builder.build()
}

// Keep the id aliases documented for the ported signatures.
#[allow(dead_code)]
fn _ids(_bin: BinTypeId, _item: ItemTypeId, _resource: ResourceId) {}
