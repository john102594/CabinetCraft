//! Dynamic programming for guillotine patterns with unlimited item copies.
//!
//! Port of `rectangleguillotine/tree_search_hypergraph_infinite_copies.cpp`
//! (Russo et al. 2014 recurrence over raster points).

use std::time::Instant;

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::normal_positions::{compute_normal_positions, compute_raster_points, NormalPositions};
use crate::output::Output;
use crate::post_process::minimize_number_of_stages;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    BinTypeId, Counter, CutOrientation, Depth, ItemTypeId, Length, Objective, Profit, TrimType,
};

/// Parameters of the dynamic program.
#[derive(Clone, Debug)]
pub struct HypergraphInfiniteCopiesParameters {
    /// Maximum array size; negative for no limit.
    pub maximum_array_size: i64,
    /// Time limit in seconds.
    pub time_limit: f64,
}

impl Default for HypergraphInfiniteCopiesParameters {
    fn default() -> Self {
        HypergraphInfiniteCopiesParameters {
            maximum_array_size: -1,
            time_limit: 10.0,
        }
    }
}

struct DynamicProgram {
    x: NormalPositions,
    y: NormalPositions,
    values: Vec<Profit>,
}

impl DynamicProgram {
    fn at(&self, ix: usize, iy: usize) -> Profit {
        self.values[ix + self.x.positions.len() * iy]
    }

    fn value(&self, width: Length, height: Length) -> Profit {
        self.values[self.x.floor[width as usize] as usize
            + self.x.positions.len() * self.y.floor[height as usize] as usize]
    }
}

fn compute_positions(
    instance: &Instance,
    item_types_used: &[bool],
) -> (NormalPositions, NormalPositions) {
    let bin_type = instance.bin_type(0);
    let effective_width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
    let effective_height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;
    let cut_thickness = instance.parameters().cut_thickness;

    let mut dimensions_x = Vec::new();
    let mut dimensions_y = Vec::new();
    for (item_type_id, &used) in item_types_used.iter().enumerate() {
        if !used {
            continue;
        }
        let item_type = instance.item_type(item_type_id as ItemTypeId);
        dimensions_x.push(item_type.rect.w);
        dimensions_y.push(item_type.rect.h);
        if !item_type.oriented {
            dimensions_x.push(item_type.rect.h);
            dimensions_y.push(item_type.rect.w);
        }
    }

    (
        compute_raster_points(
            &compute_normal_positions(&dimensions_x, effective_width, cut_thickness),
            effective_width,
            cut_thickness,
        ),
        compute_raster_points(
            &compute_normal_positions(&dimensions_y, effective_height, cut_thickness),
            effective_height,
            cut_thickness,
        ),
    )
}

fn compute_dp(
    instance: &Instance,
    item_types_used: &[bool],
    start: &Instant,
    time_limit: f64,
    interrupted: &mut bool,
) -> DynamicProgram {
    let cut_thickness = instance.parameters().cut_thickness;
    let (x, y) = compute_positions(instance, item_types_used);
    let nx = x.positions.len();
    let ny = y.positions.len();
    let mut dp = DynamicProgram {
        x,
        y,
        values: vec![0.0; nx * ny],
    };

    let mut breakpoints_x: Vec<Vec<Counter>> = vec![Vec::new(); ny];
    let mut breakpoints_y: Vec<Vec<Counter>> = vec![Vec::new(); nx];
    let mut values_transposed = vec![0.0; nx * ny];

    for iy in 1..ny {
        if start.elapsed().as_secs_f64() > time_limit {
            *interrupted = true;
            return dp;
        }
        let height = dp.y.positions[iy];
        for ix in 1..nx {
            let width = dp.x.positions[ix];
            let mut current = dp.at(ix - 1, iy).max(dp.at(ix, iy - 1));

            for (item_type_id, &used) in item_types_used.iter().enumerate() {
                if !used {
                    continue;
                }
                let item_type = instance.item_type(item_type_id as ItemTypeId);
                if item_type.rect.w <= width && item_type.rect.h <= height {
                    current = current.max(item_type.profit);
                }
                if !item_type.oriented && item_type.rect.h <= width && item_type.rect.w <= height {
                    current = current.max(item_type.profit);
                }
            }

            // Splits along x at the row breakpoints.
            for &ic in &breakpoints_x[iy] {
                let cut = dp.x.positions[ic as usize];
                if 2 * cut + cut_thickness > width {
                    break;
                }
                let other = dp.x.floor[(width - cut - cut_thickness) as usize] as usize;
                current = current.max(dp.at(ic as usize, iy) + dp.at(other, iy));
            }

            // Splits along y at the column breakpoints.
            for &ic in &breakpoints_y[ix] {
                let cut = dp.y.positions[ic as usize];
                if 2 * cut + cut_thickness > height {
                    break;
                }
                let other = dp.y.floor[(height - cut - cut_thickness) as usize] as usize;
                current = current.max(
                    values_transposed[ic as usize + ny * ix] + values_transposed[other + ny * ix],
                );
            }
            dp.values[ix + nx * iy] = current;
            values_transposed[iy + ny * ix] = current;

            if current > dp.at(ix - 1, iy) {
                breakpoints_x[iy].push(ix as Counter);
            }
            if current > values_transposed[(iy - 1) + ny * ix] {
                breakpoints_y[ix].push(iy as Counter);
            }
        }
    }

    dp
}

#[allow(clippy::too_many_arguments)]
fn reconstruct_rec(
    builder: &mut SolutionBuilder,
    instance: &Instance,
    item_types_used: &[bool],
    dp: &DynamicProgram,
    cut_thickness: Length,
    first_cut_orientation: CutOrientation,
    width: Length,
    height: Length,
    depth: Depth,
    x_offset: Length,
    y_offset: Length,
    pass_through: bool,
) -> Result<()> {
    let dp_current = dp.value(width, height);
    if dp_current == 0.0 {
        return Ok(());
    }

    let cut_is_vertical = (first_cut_orientation == CutOrientation::Vertical) == (depth % 2 == 1);

    for (item_type_id, &used) in item_types_used.iter().enumerate() {
        if !used {
            continue;
        }
        let item_type = instance.item_type(item_type_id as ItemTypeId);
        if item_type.profit != dp_current {
            continue;
        }
        let (item_width, item_height) = if item_type.rect.w <= width && item_type.rect.h <= height {
            (item_type.rect.w, item_type.rect.h)
        } else if !item_type.oriented && item_type.rect.h <= width && item_type.rect.w <= height {
            (item_type.rect.h, item_type.rect.w)
        } else {
            continue;
        };
        if item_width == width && item_height == height {
            builder.set_last_node_item(item_type_id as ItemTypeId)?;
            return Ok(());
        }
        if cut_is_vertical {
            builder.add_node(depth, x_offset + item_width)?;
            if item_height < height {
                builder.add_node(depth + 1, y_offset + item_height)?;
            }
        } else {
            builder.add_node(depth, y_offset + item_height)?;
            if item_width < width {
                builder.add_node(depth + 1, x_offset + item_width)?;
            }
        }
        builder.set_last_node_item(item_type_id as ItemTypeId)?;
        return Ok(());
    }

    if cut_is_vertical {
        for &cut in &dp.x.positions {
            if cut == 0 {
                continue;
            }
            if cut >= width {
                break;
            }
            if cut + cut_thickness >= width {
                if dp.value(cut, height) == dp_current {
                    builder.add_node(depth, x_offset + cut)?;
                    reconstruct_rec(
                        builder,
                        instance,
                        item_types_used,
                        dp,
                        cut_thickness,
                        first_cut_orientation,
                        cut,
                        height,
                        depth + 1,
                        x_offset,
                        y_offset,
                        false,
                    )?;
                    return Ok(());
                }
                break;
            }
            let left = dp.value(cut, height);
            let right = dp.value(width - cut - cut_thickness, height);
            if left + right == dp_current {
                builder.add_node(depth, x_offset + cut)?;
                reconstruct_rec(
                    builder,
                    instance,
                    item_types_used,
                    dp,
                    cut_thickness,
                    first_cut_orientation,
                    cut,
                    height,
                    depth + 1,
                    x_offset,
                    y_offset,
                    false,
                )?;
                builder.add_node(depth, x_offset + width)?;
                reconstruct_rec(
                    builder,
                    instance,
                    item_types_used,
                    dp,
                    cut_thickness,
                    first_cut_orientation,
                    width - cut - cut_thickness,
                    height,
                    depth + 1,
                    x_offset + cut + cut_thickness,
                    y_offset,
                    false,
                )?;
                return Ok(());
            }
        }
        if pass_through {
            return Ok(());
        }
        builder.add_node(depth, x_offset + width)?;
        reconstruct_rec(
            builder,
            instance,
            item_types_used,
            dp,
            cut_thickness,
            first_cut_orientation,
            width,
            height,
            depth + 1,
            x_offset,
            y_offset,
            true,
        )
    } else {
        for &cut in &dp.y.positions {
            if cut == 0 {
                continue;
            }
            if cut >= height {
                break;
            }
            if cut + cut_thickness >= height {
                if dp.value(width, cut) == dp_current {
                    builder.add_node(depth, y_offset + cut)?;
                    reconstruct_rec(
                        builder,
                        instance,
                        item_types_used,
                        dp,
                        cut_thickness,
                        first_cut_orientation,
                        width,
                        cut,
                        depth + 1,
                        x_offset,
                        y_offset,
                        false,
                    )?;
                    return Ok(());
                }
                break;
            }
            let bottom = dp.value(width, cut);
            let top = dp.value(width, height - cut - cut_thickness);
            if bottom + top == dp_current {
                builder.add_node(depth, y_offset + cut)?;
                reconstruct_rec(
                    builder,
                    instance,
                    item_types_used,
                    dp,
                    cut_thickness,
                    first_cut_orientation,
                    width,
                    cut,
                    depth + 1,
                    x_offset,
                    y_offset,
                    false,
                )?;
                builder.add_node(depth, y_offset + height)?;
                reconstruct_rec(
                    builder,
                    instance,
                    item_types_used,
                    dp,
                    cut_thickness,
                    first_cut_orientation,
                    width,
                    height - cut - cut_thickness,
                    depth + 1,
                    x_offset,
                    y_offset + cut + cut_thickness,
                    false,
                )?;
                return Ok(());
            }
        }
        if pass_through {
            return Ok(());
        }
        builder.add_node(depth, y_offset + height)?;
        reconstruct_rec(
            builder,
            instance,
            item_types_used,
            dp,
            cut_thickness,
            first_cut_orientation,
            width,
            height,
            depth + 1,
            x_offset,
            y_offset,
            true,
        )
    }
}

fn reconstruct_solution<'a>(
    instance: &'a Instance,
    item_types_used: &[bool],
    dp: &DynamicProgram,
) -> Result<Solution<'a>> {
    let bin_type = instance.bin_type(0);
    let effective_width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
    let effective_height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;
    let x_offset = if bin_type.left_trim_type == TrimType::Hard {
        bin_type.left_trim
    } else {
        0
    };
    let y_offset = if bin_type.bottom_trim_type == TrimType::Hard {
        bin_type.bottom_trim
    } else {
        0
    };
    let mut first_cut_orientation = instance.parameters().first_stage_orientation;
    if first_cut_orientation == CutOrientation::Any {
        first_cut_orientation = CutOrientation::Vertical;
    }
    let cut_thickness = instance.parameters().cut_thickness;

    let mut builder = SolutionBuilder::new(instance);
    builder.add_bin(0, 1, first_cut_orientation)?;
    if dp.value(effective_width, effective_height) > 0.0 {
        builder.add_node(1, x_offset + effective_width)?;
        reconstruct_rec(
            &mut builder,
            instance,
            item_types_used,
            dp,
            cut_thickness,
            first_cut_orientation,
            effective_width,
            effective_height,
            2,
            x_offset,
            y_offset,
            false,
        )?;
    }
    builder.build()
}

/// Run the unlimited-copies dynamic program.
pub fn tree_search_hypergraph_infinite_copies<'a>(
    instance: &'a Instance,
    parameters: &HypergraphInfiniteCopiesParameters,
) -> Result<Output<'a>> {
    if instance.number_of_bin_types() != 1 {
        return Err(Error::unsupported(
            "hypergraph infinite copies only supports one bin type",
        ));
    }
    let mut output = Output::new(instance);
    let start = Instant::now();
    let mut interrupted = false;

    let bin_type = instance.bin_type(0);
    let effective_width = bin_type.rect.w - bin_type.left_trim - bin_type.right_trim;
    let effective_height = bin_type.rect.h - bin_type.bottom_trim - bin_type.top_trim;
    let effective_area = effective_width * effective_height;

    let mut sorted_item_types: Vec<ItemTypeId> = (0..instance.number_of_item_types())
        .filter(|item_type_id| instance.item_type(*item_type_id).profit > 0.0)
        .collect();
    sorted_item_types.sort_by(|item_type_id_1, item_type_id_2| {
        let item_type_1 = instance.item_type(*item_type_id_1);
        let item_type_2 = instance.item_type(*item_type_id_2);
        (item_type_2.profit * item_type_1.area() as f64)
            .partial_cmp(&(item_type_1.profit * item_type_2.area() as f64))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut array_sizes: Vec<Counter> = Vec::new();
    let mut number_of_item_types_fitting = |maximum_array_size: Counter| -> ItemTypeId {
        let mut number_of_item_types: ItemTypeId = 0;
        while (number_of_item_types as usize) < sorted_item_types.len() {
            if number_of_item_types as usize == array_sizes.len() {
                let mut item_types_used = vec![false; instance.number_of_item_types() as usize];
                for position in 0..=number_of_item_types as usize {
                    item_types_used[sorted_item_types[position] as usize] = true;
                }
                let (x, y) = compute_positions(instance, &item_types_used);
                array_sizes.push((x.positions.len() * y.positions.len()) as Counter);
            }
            if array_sizes[number_of_item_types as usize] > maximum_array_size {
                break;
            }
            number_of_item_types += 1;
        }
        number_of_item_types
    };

    let total_item_types = sorted_item_types.len() as ItemTypeId;
    let first_maximum_array_size = if parameters.maximum_array_size >= 0 {
        parameters.maximum_array_size / 4
    } else {
        1 << 14
    };
    let mut numbers_of_item_types: Vec<ItemTypeId> = Vec::new();
    let mut maximum_array_size = first_maximum_array_size;
    let mut all = true;
    loop {
        let mut last = false;
        if parameters.maximum_array_size >= 0 && maximum_array_size >= parameters.maximum_array_size
        {
            maximum_array_size = parameters.maximum_array_size;
            last = true;
        }
        let number_of_item_types = number_of_item_types_fitting(maximum_array_size);
        if number_of_item_types == total_item_types {
            break;
        }
        if number_of_item_types > 0
            && (numbers_of_item_types.is_empty()
                || number_of_item_types > *numbers_of_item_types.last().unwrap())
        {
            numbers_of_item_types.push(number_of_item_types);
        }
        if last {
            all = false;
            break;
        }
        maximum_array_size *= 4;
    }

    for number_of_item_types in numbers_of_item_types {
        let mut item_types_used = vec![false; instance.number_of_item_types() as usize];
        for position in 0..number_of_item_types as usize {
            item_types_used[sorted_item_types[position] as usize] = true;
        }
        let dp = compute_dp(
            instance,
            &item_types_used,
            &start,
            parameters.time_limit,
            &mut interrupted,
        );
        if interrupted {
            return Ok(output);
        }
        let solution = reconstruct_solution(instance, &item_types_used, &dp)?;
        let solution = minimize_number_of_stages(&solution);
        if solution.feasible() {
            output.solution_pool.add(solution, "DP");
            if instance.objective() == Objective::Knapsack
                && output.solution_pool.best().profit() >= instance.knapsack_goal()
            {
                return Ok(output);
            }
        }
    }

    if !all {
        return Ok(output);
    }

    let all_item_types = vec![true; instance.number_of_item_types() as usize];
    let dp = compute_dp(
        instance,
        &all_item_types,
        &start,
        parameters.time_limit,
        &mut interrupted,
    );
    if interrupted {
        return Ok(output);
    }
    if instance.objective() == Objective::Knapsack {
        output.knapsack_bound = dp.value(effective_width, effective_height);
    }
    let solution = reconstruct_solution(instance, &all_item_types, &dp)?;
    let solution = minimize_number_of_stages(&solution);
    if solution.feasible() {
        output.solution_pool.add(solution, "DP");
        return Ok(output);
    }

    // Fall back to the item types whose copies can't run out in a bin.
    let mut infinite_item_types = vec![false; instance.number_of_item_types() as usize];
    let mut all_infinite = true;
    let mut none_infinite = true;
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        infinite_item_types[item_type_id as usize] =
            item_type.copies >= effective_area / item_type.area();
        if infinite_item_types[item_type_id as usize] {
            none_infinite = false;
        } else {
            all_infinite = false;
        }
    }
    if none_infinite || all_infinite {
        return Ok(output);
    }
    let dp_infinite = compute_dp(
        instance,
        &infinite_item_types,
        &start,
        parameters.time_limit,
        &mut interrupted,
    );
    if interrupted {
        return Ok(output);
    }
    let solution = reconstruct_solution(instance, &infinite_item_types, &dp_infinite)?;
    let solution = minimize_number_of_stages(&solution);
    if solution.feasible() {
        output.solution_pool.add(solution, "DP");
    }
    Ok(output)
}

// Keep the import used by the parameter documentation.
#[allow(dead_code)]
fn _bin_type(_id: BinTypeId) {}
