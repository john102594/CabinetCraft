//! Upstream `tree_search_maximal_spaces` search.
//!
//! The exact branching scheme lives in [`crate::maximal_spaces_tree`]. This
//! module dispatches to the exact implementation for the objectives it
//! supports and falls back to the adapted [`crate::maximal_spaces`] search
//! otherwise (or when the exact search returns an error).

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::maximal_spaces::{optimize_maximal_spaces, MaximalSpacesParameters};
use crate::output::Output;
use crate::types::ItemPos;

/// Parameters of the tree search over maximal spaces.
#[derive(Clone, Debug)]
pub struct TreeSearchMaximalSpacesParameters {
    /// Number of states kept at each level.
    pub beam_width: usize,
    /// Maximum number of blocks generated per bin type.
    pub maximum_number_of_blocks: ItemPos,
    /// Time limit in seconds.
    pub time_limit: f64,
}

impl Default for TreeSearchMaximalSpacesParameters {
    fn default() -> Self {
        TreeSearchMaximalSpacesParameters {
            beam_width: 16,
            maximum_number_of_blocks: 500,
            time_limit: 10.0,
        }
    }
}

/// Run the maximal-spaces tree search.
pub fn tree_search_maximal_spaces<'a>(
    instance: &'a Instance,
    parameters: &TreeSearchMaximalSpacesParameters,
) -> Result<Output<'a>> {
    let maximal_spaces_parameters = MaximalSpacesParameters {
        beam_width: parameters.beam_width,
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
        time_limit: parameters.time_limit,
    };
    let exact_parameters = crate::maximal_spaces_tree::TreeSearchMaximalSpacesParameters {
        time_limit: parameters.time_limit,
        maximum_number_of_blocks: parameters.maximum_number_of_blocks,
        optimization_mode: crate::types::OptimizationMode::Anytime,
        ..Default::default()
    };
    let exact = match instance.objective() {
        crate::types::Objective::BinPacking if instance.number_of_bin_types() == 1 => {
            crate::maximal_spaces_tree::tree_search_maximal_spaces_bin_packing(
                instance,
                &exact_parameters,
            )
        }
        crate::types::Objective::Knapsack | crate::types::Objective::Feasibility
            if instance.number_of_bins() <= 1 =>
        {
            crate::maximal_spaces_tree::tree_search_maximal_spaces_exact(
                instance,
                &exact_parameters,
            )
        }
        crate::types::Objective::OpenDimensionX | crate::types::Objective::OpenDimensionY
            if instance.number_of_bins() <= 1 =>
        {
            crate::maximal_spaces_tree::tree_search_maximal_spaces_open_dimension(
                instance,
                &exact_parameters,
            )
        }
        _ => Err(Error::unsupported(
            "maximal spaces exact search not available",
        )),
    };
    if let Ok(output) = exact {
        if output.solution_pool.best().feasible() {
            return Ok(output);
        }
    }
    let solution = optimize_maximal_spaces(instance, &maximal_spaces_parameters)?;
    if !solution.feasible() {
        return Err(Error::invalid(
            "tree search maximal spaces produced an infeasible solution",
        ));
    }
    let mut output = Output::new(instance);
    output
        .solution_pool
        .add(solution, "tree-search-maximal-spaces");
    Ok(output)
}
