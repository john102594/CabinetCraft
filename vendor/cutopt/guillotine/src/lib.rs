//! Rust port of the `rectangleguillotine` module of PackingSolver.
//!
//! Phase 1 covers the instance model, the CSV readers and `build`.

pub mod algorithm_formatter;
pub mod benders_decomposition;
pub mod block;
pub mod builder;
#[cfg(feature = "lp")]
pub mod column_generation;
#[cfg(feature = "lp")]
pub mod column_generation_strips;
mod csv_table;
pub mod dichotomic_search;
pub mod dual_feasible_functions;
pub mod error;
pub mod format;
pub mod heuristic;
pub mod hypergraph_infinite_copies;
pub mod instance;
pub mod instance_flipper;
pub mod instance_io;
pub mod iterative_beam_search;
pub mod json;
pub mod knapsack;
pub mod leftover;
pub mod leftover_rules;
#[cfg(feature = "lp")]
pub mod lp;
#[cfg(feature = "lp")]
pub mod lp_blocks;
#[cfg(feature = "lp")]
pub mod lp_strips;
pub mod maximal_spaces;
pub mod maximal_spaces_tree;
pub mod normal_positions;
pub mod optimize;
pub mod output;
pub mod parameters;
pub mod post_process;
pub mod rectangle;
#[cfg(feature = "lp")]
pub mod rectangle_bar_relaxation;
pub mod rectangle_benders;
pub mod rectangle_dual_feasible_functions;
pub mod rectangle_item_subset_incompatibility;
#[cfg(feature = "lp")]
pub mod rectangle_master;
pub mod reduction;
pub mod sequential_feasibility;
#[cfg(feature = "lp")]
pub mod sequential_strips;
pub mod sequential_value_correction;
pub mod solution;
pub mod solution_json;
pub mod strip_packing;
pub mod tree_search;
#[cfg(feature = "lp")]
pub mod tree_search_hypergraph;
pub mod tree_search_maximal_spaces;
pub mod types;

pub use block::{compute_blocks, compute_simple_blocks, Block, BlockParameters};
pub use builder::InstanceBuilder;
pub use error::{Error, Result};
pub use heuristic::optimize_greedy;
pub use hypergraph_infinite_copies::{
    tree_search_hypergraph_infinite_copies, HypergraphInfiniteCopiesParameters,
};
pub use instance::{BinType, Defect, FixedItem, Instance, ItemType};
pub use instance_flipper::InstanceFlipper;
pub use instance_io::InstanceFormat;
pub use leftover_rules::{LeftoverRule, LeftoverRules};
pub use maximal_spaces::{optimize_maximal_spaces, MaximalSpacesParameters};
pub use normal_positions::{compute_normal_positions, compute_raster_points, NormalPositions};
pub use optimize::{optimize, OptimizeParameters};
pub use output::{Output, SolutionPool};
pub use parameters::Parameters;
pub use post_process::{
    build_guillotine_solution, build_guillotine_solutions, group_identical_bins,
    minimize_number_of_stages, sort_subplates, ItemPlacement, SortSubplatesCriterion,
};
pub use reduction::{Reduction, ReductionParameters};
pub use sequential_feasibility::{sequential_feasibility, SequentialFeasibilityParameters};
pub use sequential_value_correction::{
    sequential_value_correction, SequentialValueCorrectionParameters,
};
pub use solution::{Solution, SolutionBin, SolutionBuilder, SolutionNode};
pub use strip_packing::pack_strips;
pub use types::*;
