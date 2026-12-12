//! Integer program over the guillotine blocks of a bin type.
//!
//! This is an additional LP-based solver (not an upstream algorithm): each
//! block of `compute_blocks` is a column that packs a set of item copies
//! inside one bin, and HiGHS chooses how many copies of each block to use.

use crate::block::{compute_all_blocks, compute_blocks, BlockParameters};
use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::lp::{LinearProgram, LpStatus};
use crate::maximal_spaces::{block_depth, expand_block};
use crate::post_process::build_guillotine_solution;
use crate::solution::Solution;
use crate::types::{Depth, ItemTypeId, Objective};

/// Parameters of the block ILP.
#[derive(Clone, Debug)]
pub struct LpBlocksParameters {
    pub maximum_number_of_blocks: i64,
    pub time_limit: f64,
}

impl Default for LpBlocksParameters {
    fn default() -> Self {
        LpBlocksParameters {
            maximum_number_of_blocks: 500,
            time_limit: 10.0,
        }
    }
}

/// Solve a multiple-bin-type instance with an integer program over blocks.
pub fn optimize_lp_blocks<'a>(
    instance: &'a Instance,
    parameters: &LpBlocksParameters,
) -> Result<Solution<'a>> {
    if !matches!(
        instance.objective(),
        Objective::BinPacking | Objective::VariableSizedBinPacking | Objective::Knapsack
    ) {
        return Err(Error::unsupported(
            "block ILP only supports bin packing, variable-sized bin packing and knapsack",
        ));
    }
    if instance.number_of_item_types() > 4 {
        // The block graph grows too fast (and can be cyclic with many item
        // types) for the waste-inclusive block set.
        return Err(Error::unsupported(
            "block ILP currently supports at most 4 item types",
        ));
    }
    if instance.objective() == Objective::Knapsack && instance.number_of_bin_types() != 1 {
        return Err(Error::unsupported(
            "block ILP only supports one bin type for knapsack",
        ));
    }
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        if !bin_type.defects.is_empty() {
            return Err(Error::unsupported("block ILP does not support defects"));
        }
    }

    let parameters_instance = instance.parameters();
    let allowed_stages = if matches!(
        parameters_instance.cut_type,
        crate::types::CutType::NonExact | crate::types::CutType::Roadef2018
    ) {
        parameters_instance.number_of_stages + 1
    } else {
        parameters_instance.number_of_stages
    };

    // The waste-inclusive block set grows very fast with the number of item
    // types; keep it for small instances only.
    let block_parameters = BlockParameters {
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
    };
    let blocks_per_bin = if instance.number_of_item_types() <= 4 {
        compute_all_blocks(instance, &block_parameters)
    } else {
        compute_blocks(instance, &block_parameters)
    };
    let mut depths_per_bin: Vec<Vec<Depth>> = Vec::new();
    for blocks in &blocks_per_bin {
        depths_per_bin.push(
            (0..blocks.len())
                .map(|block_id| block_depth(instance, blocks, block_id as crate::types::ItemPos))
                .collect(),
        );
    }
    let blocks_per_bin: Vec<Vec<crate::block::Block>> = blocks_per_bin
        .into_iter()
        .zip(depths_per_bin)
        .map(|(blocks, depths)| {
            blocks
                .into_iter()
                .zip(depths)
                .filter(|(_, depth)| *depth as i64 <= allowed_stages)
                .map(|(block, _)| block)
                .collect()
        })
        .collect();

    let mut lp = LinearProgram::new();
    let mut variables: Vec<Vec<Vec<crate::lp::LpVariable>>> = Vec::new();
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let mut type_variables = Vec::new();
        for block in &blocks_per_bin[bin_type_id as usize] {
            let mut upper_bound = bin_type.copies.max(0);
            for (item_type_id, copies) in &block.item_copies {
                let available = instance.item_type(*item_type_id).copies;
                upper_bound = upper_bound.min(available / *copies);
            }
            let objective = match instance.objective() {
                Objective::Knapsack => {
                    let mut profit = block.item_profit;
                    for resource_id in 0..bin_type.number_of_resources() {
                        let resource = bin_type.resource(resource_id);
                        if resource.penalize
                            && crate::types::strictly_greater_resource(
                                block.resource_consumption[resource_id as usize],
                                resource.capacity,
                                resource.tolerance,
                            )
                        {
                            profit -= resource.penalty;
                        }
                    }
                    profit
                }
                Objective::VariableSizedBinPacking => bin_type.cost,
                _ => 1.0,
            };
            type_variables.push(vec![lp.add_integer_variable(
                objective,
                0.0,
                upper_bound.max(0) as f64,
            )]);
        }
        variables.push(type_variables);
    }

    // At most `copies` bins of each type.
    for (bin_type_id, type_variables) in variables.iter().enumerate() {
        let coefficients: Vec<_> = type_variables
            .iter()
            .map(|block_variables| (block_variables[0], 1.0))
            .collect();
        let copies = instance
            .bin_type(bin_type_id as crate::types::BinTypeId)
            .copies
            .max(0);
        lp.add_constraint(&coefficients, f64::NEG_INFINITY, copies as f64);
    }

    for item_type_id in 0..instance.number_of_item_types() as ItemTypeId {
        let item_type = instance.item_type(item_type_id);
        let required = item_type.copies_min;
        let mut coefficients = Vec::new();
        for (bin_type_id, type_variables) in variables.iter().enumerate() {
            for (block_id, block) in blocks_per_bin[bin_type_id].iter().enumerate() {
                if let Some((_, copies)) =
                    block.item_copies.iter().find(|(id, _)| *id == item_type_id)
                {
                    coefficients.push((type_variables[block_id][0], *copies as f64));
                }
            }
        }
        if coefficients.is_empty() {
            if required > 0 {
                return Err(Error::invalid(
                    "no block packs an item type required by the instance",
                ));
            }
            continue;
        }
        if instance.objective() == Objective::Knapsack {
            lp.add_constraint(&coefficients, f64::NEG_INFINITY, item_type.copies as f64);
        } else {
            lp.add_constraint(&coefficients, required as f64, required as f64);
        }
    }

    let solution = lp.solve(
        instance.objective() == Objective::Knapsack,
        Some(parameters.time_limit),
    );
    if solution.status != LpStatus::Optimal {
        return Err(Error::invalid("block ILP has no feasible solution"));
    }

    let mut result = Solution::new(instance);
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        let x_start = instance.x_start(bin_type);
        let y_start = instance.y_start(bin_type);
        let blocks = &blocks_per_bin[bin_type_id as usize];
        for (block_id, block_variables) in variables[bin_type_id as usize].iter().enumerate() {
            let copies = solution.values[block_variables[0].index()].round() as i64;
            for _ in 0..copies {
                let mut placements = Vec::new();
                expand_block(
                    instance,
                    blocks,
                    block_id as crate::types::ItemPos,
                    x_start,
                    y_start,
                    &mut placements,
                );
                let bin_solution = build_guillotine_solution(instance, bin_type_id, &placements);
                if bin_solution.number_of_different_bins() == 0 {
                    return Err(Error::invalid(
                        "block ILP placements could not be rebuilt as a guillotine tree",
                    ));
                }
                result.append_bin(&bin_solution, 0, 1);
            }
        }
    }
    if instance.objective() != Objective::Knapsack && !result.full() {
        return Err(Error::invalid("block ILP solution does not pack all items"));
    }
    if !result.feasible() {
        return Err(Error::invalid(format!(
            "block ILP solution is infeasible (stages {}, trims {}, copies {}, stacks {})",
            result.number_of_stages_feasible(),
            result.trims_feasible(),
            result.item_copies_feasible(),
            result.stacks_feasible()
        )));
    }
    Ok(result)
}
