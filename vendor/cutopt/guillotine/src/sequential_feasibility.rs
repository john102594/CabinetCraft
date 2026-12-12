//! Sequential feasibility: shrink the bin while the strip packing still fits.
//!
//! Port of `rectangleguillotine/sequential_feasibility.cpp`, using
//! `pack_strips` as inner feasibility solver.

use std::time::Instant;

use crate::builder::InstanceBuilder;
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::output::Output;
use crate::solution::{Solution, SolutionBuilder};
use crate::strip_packing::pack_strips_with_rows;
use crate::types::{BinTypeId, CutOrientation, Length, Objective};

/// Parameters of the sequential feasibility algorithm.
#[derive(Clone, Debug)]
pub struct SequentialFeasibilityParameters {
    pub time_limit: f64,
}

impl Default for SequentialFeasibilityParameters {
    fn default() -> Self {
        SequentialFeasibilityParameters { time_limit: 10.0 }
    }
}

/// Run the strip packing and shrink the open dimension.
pub fn sequential_feasibility<'a>(
    instance: &'a Instance,
    parameters: &SequentialFeasibilityParameters,
) -> Result<Output<'a>> {
    match instance.objective() {
        Objective::OpenDimensionX | Objective::OpenDimensionY => {}
        objective => {
            return Err(Error::unsupported(format!(
                "sequential feasibility does not support objective \"{}\"",
                objective
            )))
        }
    }
    if instance.number_of_bin_types() != 1 {
        return Err(Error::unsupported(
            "sequential feasibility only supports one bin type",
        ));
    }
    let bin_type = instance.bin_type(0);
    let mut rows = instance.objective() == Objective::OpenDimensionY;
    let mut initial = pack_strips_with_rows(instance, rows)?;
    if let Some(other) = pack_strips_with_rows(instance, !rows)? {
        let better = match initial.as_ref() {
            None => true,
            Some(current) => match instance.objective() {
                Objective::OpenDimensionX => other.width() < current.width(),
                Objective::OpenDimensionY => other.height() < current.height(),
                _ => false,
            },
        };
        if better {
            initial = Some(other);
            rows = !rows;
        }
    }
    let mut current_x = bin_type.rect.w;
    let mut current_y = bin_type.rect.h;
    let start = Instant::now();
    let mut output = Output::new(instance);

    if let Some(solution) = initial {
        if solution.feasible() && solution.full() {
            let improved = update_target(
                instance.objective(),
                &solution,
                bin_type,
                &mut current_x,
                &mut current_y,
            );
            output.solution_pool.add(solution, "SF strips");
            if !improved {
                return Ok(output);
            }
        }
    }

    let mut last_x = current_x;
    let mut last_y = current_y;
    loop {
        if start.elapsed().as_secs_f64() > parameters.time_limit {
            break;
        }

        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Feasibility);
        let mut sub_parameters = instance.parameters().clone();
        sub_parameters.first_stage_orientation = CutOrientation::Any;
        builder.set_parameters(sub_parameters);
        let sub_bin_type = builder.add_bin_type_from(bin_type)?;
        builder.set_bin_type_copies(sub_bin_type, 1)?;
        builder.set_bin_type_copies_min(sub_bin_type, 0)?;
        builder.crop_bin_type(sub_bin_type, current_x, current_y)?;
        for item_type_id in 0..instance.number_of_item_types() {
            builder.add_item_type_from(instance, item_type_id, &[sub_bin_type])?;
        }
        let sub_instance = builder.build()?;

        let Some(sub_solution) = pack_strips_with_rows(&sub_instance, rows)? else {
            break;
        };
        if !sub_solution.feasible() {
            break;
        }
        let solution = transfer(instance, &sub_solution, &[0])?;
        if !solution.full() || !solution.feasible() {
            break;
        }
        let improved = update_target(
            instance.objective(),
            &solution,
            bin_type,
            &mut current_x,
            &mut current_y,
        );
        output.solution_pool.add(solution, "SF");
        if !improved {
            break;
        }
        if (current_x, current_y) == (last_x, last_y) {
            break;
        }
        last_x = current_x;
        last_y = current_y;
    }

    Ok(output)
}

fn update_target(
    objective: Objective,
    solution: &Solution,
    bin_type: &crate::instance::BinType,
    current_x: &mut Length,
    current_y: &mut Length,
) -> bool {
    match objective {
        Objective::OpenDimensionX => {
            let width = solution.width();
            *current_x = ((0.99 * width as f64) as Length).min(width - 1);
            *current_x > bin_type.left_trim
        }
        Objective::OpenDimensionY => {
            let height = solution.height();
            *current_y = ((0.99 * height as f64) as Length).min(height - 1);
            *current_y > bin_type.bottom_trim
        }
        _ => false,
    }
}

fn transfer<'a>(
    instance: &'a Instance,
    sub_solution: &Solution,
    bin_type_ids: &[BinTypeId],
) -> Result<Solution<'a>> {
    let mut builder = SolutionBuilder::new(instance);
    for bin_pos in 0..sub_solution.number_of_different_bins() {
        let bin = sub_solution.bin(bin_pos);
        let original_bin_type_id = bin_type_ids[bin.bin_type_id as usize];
        builder.add_bin(original_bin_type_id, bin.copies, bin.first_cut_orientation)?;
        for node in &bin.nodes {
            if node.d <= 0 {
                continue;
            }
            let along_x = (bin.first_cut_orientation == CutOrientation::Vertical
                && node.d % 2 == 1)
                || (bin.first_cut_orientation == CutOrientation::Horizontal && node.d % 2 == 0);
            let cut_position = if along_x { node.r } else { node.t };
            builder.add_node(node.d, cut_position)?;
            if node.item_type_id >= 0 {
                builder.set_last_node_item(node.item_type_id)?;
            }
        }
    }
    builder.build()
}

/// Exact port of `rectangleguillotine::sequential_feasibility` with a
/// caller-provided feasibility solver.
pub fn sequential_feasibility_with_solver<'a, F>(
    instance: &'a Instance,
    solver: F,
    parameters: &SequentialFeasibilityParameters,
) -> Result<Output<'a>>
where
    F: for<'s> Fn(&'s Instance) -> Result<Option<Solution<'s>>>,
{
    match instance.objective() {
        Objective::BinPacking
        | Objective::BinPackingWithLeftovers
        | Objective::OpenDimensionX
        | Objective::OpenDimensionY => {}
        objective => {
            return Err(Error::unsupported(format!(
                "sequential feasibility does not support objective \"{}\"",
                objective
            )))
        }
    }
    if instance.number_of_bin_types() != 1 {
        return Err(Error::unsupported(
            "sequential feasibility only supports one bin type",
        ));
    }
    let bin_type_id = instance.bin_type_id(0);
    let bin_type = instance.bin_type(bin_type_id);
    let start = Instant::now();
    let mut output = Output::new(instance);
    let mut current_number_of_bins = instance.number_of_bins();
    let mut current_x = instance
        .bin_type(instance.bin_type_id(instance.number_of_bins() - 1))
        .rect
        .w;
    let mut current_y = bin_type.rect.h;

    let update_targets = |solution: &Solution,
                          current_number_of_bins: &mut i64,
                          current_x: &mut Length,
                          current_y: &mut Length|
     -> bool {
        match instance.objective() {
            Objective::BinPacking => {
                *current_number_of_bins = solution.number_of_bins() - 1;
                *current_number_of_bins > 0
            }
            Objective::BinPackingWithLeftovers => {
                let width = solution.width();
                *current_x = ((0.99 * width as f64) as Length).min(width - 1);
                if solution.number_of_bins() < *current_number_of_bins {
                    *current_number_of_bins = solution.number_of_bins();
                    *current_x = instance
                        .bin_type(instance.bin_type_id(*current_number_of_bins - 1))
                        .rect
                        .w;
                    return *current_number_of_bins > 0;
                }
                if *current_x <= bin_type.left_trim {
                    *current_number_of_bins -= 1;
                    if *current_number_of_bins == 0 {
                        return false;
                    }
                    *current_x = instance
                        .bin_type(instance.bin_type_id(*current_number_of_bins - 1))
                        .rect
                        .w;
                }
                true
            }
            Objective::OpenDimensionX => {
                let width = solution.width();
                *current_x = ((0.99 * width as f64) as Length).min(width - 1);
                *current_x > bin_type.left_trim
            }
            Objective::OpenDimensionY => {
                let height = solution.height();
                *current_y = ((0.99 * height as f64) as Length).min(height - 1);
                *current_y > bin_type.bottom_trim
            }
            _ => false,
        }
    };

    if let Some(strip) = crate::strip_packing::pack_strips(instance)? {
        if strip.feasible() {
            output.solution_pool.add(strip.clone(), "SF strips");
            if matches!(
                instance.objective(),
                Objective::BinPacking | Objective::BinPackingWithLeftovers
            ) {
                current_number_of_bins = strip.number_of_bins();
            }
            if !update_targets(
                &strip,
                &mut current_number_of_bins,
                &mut current_x,
                &mut current_y,
            ) {
                output.time = start.elapsed().as_secs_f64();
                return Ok(output);
            }
        }
    }

    let mut iteration = 0;
    loop {
        if start.elapsed().as_secs_f64() > parameters.time_limit {
            break;
        }
        let mut builder = InstanceBuilder::new();
        builder.set_objective(Objective::Feasibility);
        builder.set_parameters(instance.parameters().clone());
        let mut sub_to_orig_bin_types: Vec<BinTypeId> = Vec::new();
        let mut orig_to_sub_bin_types: Vec<BinTypeId> =
            vec![-1; instance.number_of_bin_types() as usize];
        match instance.objective() {
            Objective::BinPacking | Objective::BinPackingWithLeftovers => {
                let mut remaining = current_number_of_bins.max(0);
                for original_bin_type_id in 0..instance.number_of_bin_types() {
                    if remaining <= 0 {
                        break;
                    }
                    let original = instance.bin_type(original_bin_type_id);
                    let copies = original.copies.min(remaining);
                    let sub_bin_type_id = builder.add_bin_type_from(original)?;
                    builder.set_bin_type_copies_min(sub_bin_type_id, 0)?;
                    builder.set_bin_type_copies(sub_bin_type_id, copies)?;
                    if instance.objective() == Objective::BinPackingWithLeftovers {
                        builder.crop_bin_type(sub_bin_type_id, current_x, original.rect.h)?;
                    }
                    sub_to_orig_bin_types.push(original_bin_type_id);
                    orig_to_sub_bin_types[original_bin_type_id as usize] = sub_bin_type_id;
                    remaining -= copies;
                }
            }
            Objective::OpenDimensionX | Objective::OpenDimensionY => {
                let sub_bin_type_id = builder.add_bin_type_from(bin_type)?;
                builder.set_bin_type_copies_min(sub_bin_type_id, 0)?;
                builder.set_bin_type_copies(sub_bin_type_id, 1)?;
                builder.crop_bin_type(
                    sub_bin_type_id,
                    if instance.objective() == Objective::OpenDimensionX {
                        current_x
                    } else {
                        bin_type.rect.w
                    },
                    if instance.objective() == Objective::OpenDimensionY {
                        current_y
                    } else {
                        bin_type.rect.h
                    },
                )?;
                sub_to_orig_bin_types.push(bin_type_id);
                orig_to_sub_bin_types[bin_type_id as usize] = sub_bin_type_id;
            }
            _ => unreachable!(),
        }
        for item_type_id in 0..instance.number_of_item_types() {
            let sub_item_type_id =
                builder.add_item_type_from(instance, item_type_id, &orig_to_sub_bin_types)?;
            builder
                .set_item_type_copies(sub_item_type_id, instance.item_type(item_type_id).copies)?;
        }
        let sub_instance = builder.build()?;
        let Some(sub_solution) = solver(&sub_instance)? else {
            break;
        };
        if !sub_solution.feasible() {
            break;
        }
        let solution = transfer_with_mapping(instance, &sub_solution, &sub_to_orig_bin_types)?;
        if !solution.item_copies_feasible() {
            break;
        }
        output
            .solution_pool
            .add(solution.clone(), &format!("SF it {}", iteration));
        if !update_targets(
            &solution,
            &mut current_number_of_bins,
            &mut current_x,
            &mut current_y,
        ) {
            break;
        }
        iteration += 1;
    }
    output.time = start.elapsed().as_secs_f64();
    Ok(output)
}

fn transfer_with_mapping<'a>(
    instance: &'a Instance,
    sub_solution: &Solution,
    sub_to_orig_bin_types: &[BinTypeId],
) -> Result<Solution<'a>> {
    let mut builder = SolutionBuilder::new(instance);
    for bin_pos in 0..sub_solution.number_of_different_bins() {
        let bin = sub_solution.bin(bin_pos);
        let original_bin_type_id = sub_to_orig_bin_types[bin.bin_type_id as usize];
        builder.add_bin(original_bin_type_id, bin.copies, bin.first_cut_orientation)?;
        for node in &bin.nodes {
            if node.d <= 0 {
                continue;
            }
            let along_x = (bin.first_cut_orientation == CutOrientation::Vertical
                && node.d % 2 == 1)
                || (bin.first_cut_orientation == CutOrientation::Horizontal && node.d % 2 == 0);
            let cut_position = if along_x { node.r } else { node.t };
            builder.add_node(node.d, cut_position)?;
            if node.item_type_id >= 0 {
                builder.set_last_node_item(node.item_type_id)?;
            }
        }
    }
    builder.build()
}
