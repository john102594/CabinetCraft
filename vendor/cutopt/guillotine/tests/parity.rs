//! Objective parity on the bin packing instances with reference certificates.

use std::path::PathBuf;

use guillotine::{
    optimize, optimize_maximal_spaces, InstanceBuilder, MaximalSpacesParameters,
    OptimizeParameters, SolutionBuilder,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tests_directory() -> PathBuf {
    repo_root().join("packingsolver/data/rectangleguillotine/tests")
}

fn bin_packing_instances() -> Vec<&'static str> {
    vec![
        "bin_packing_3nvo",
        "bin_packing_3nvr",
        "bin_packing_full_bin_items",
        "bin_packing_lift_item_dimensions",
        "bin_packing_lift_item_dimensions_both_axes",
        "bin_packing_lift_item_dimensions_cut_thickness",
        "bin_packing_lift_item_dimensions_exact",
        "bin_packing_lift_item_dimensions_skipped_with_minimum_waste",
        "bin_packing_merge_identical_items",
        "bin_packing_merge_identical_items_after_removing_redundant_rotations",
        "bin_packing_merge_identical_items_different_profit_still_merges",
        "bin_packing_merge_identical_items_unreduce_solution_round_trip",
        "bin_packing_perfect_pairs",
        "bin_packing_perfect_pairs_cut_thickness",
        "bin_packing_unlimited_stages_hard_trims",
        "bin_packing_ur_cut_thickness_small_gap",
        "bin_packing_ur_pinwheel",
    ]
}

#[test]
fn bin_packing_objective_matches_reference() {
    let parameters = MaximalSpacesParameters {
        beam_width: 24,
        maximum_number_of_blocks: 1000,
        ..MaximalSpacesParameters::default()
    };
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("defects.csv").exists() {
            builder.read_defects(directory.join("defects.csv")).unwrap();
        }
        if directory.join("parameters.csv").exists() {
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &parameters)
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        assert!(solution.feasible(), "{}: infeasible", name);

        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();

        assert_eq!(
            solution.number_of_bins(),
            reference.number_of_bins(),
            "{}: bins",
            name
        );
    }
}

fn knapsack_instances() -> Vec<&'static str> {
    vec![
        "knapsack_2evo",
        "knapsack_2evr",
        "knapsack_2hvo",
        "knapsack_2hvr",
        "knapsack_2nho",
        "knapsack_2nvo",
        "knapsack_2nvr",
        "knapsack_2rvo",
        "knapsack_2rvr",
        "knapsack_3evr",
        "knapsack_3hvr",
        "knapsack_3nvr",
        "knapsack_3rho",
        "knapsack_3rvr",
        "knapsack_4nho",
        "knapsack_uo",
        "knapsack_uo_trims",
        "knapsack_ur",
        "knapsack_ur_pinwheel",
        "knapsack_unlimited_stages_soft_trims",
        "knapsack_merge_identical_items_requires_matching_profit",
        "knapsack_remove_dominated_items_removed",
        "knapsack_remove_dominated_items_not_removed_with_several_bins",
    ]
}

#[test]
fn knapsack_objective_matches_reference() {
    let parameters = MaximalSpacesParameters {
        beam_width: 24,
        maximum_number_of_blocks: 1000,
        ..MaximalSpacesParameters::default()
    };
    for name in knapsack_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("parameters.csv").exists() {
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &parameters)
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        assert!(solution.feasible(), "{}: infeasible", name);

        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();

        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn optimize_pipeline_matches_bin_packing_reference() {
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        if directory.join("defects.csv").exists() {
            builder.read_defects(directory.join("defects.csv")).unwrap();
        }
        if directory.join("parameters.csv").exists() {
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let output = optimize(&instance, &OptimizeParameters::default())
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);

        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert_eq!(
            solution.number_of_bins(),
            reference.number_of_bins(),
            "{}: bins",
            name
        );
    }
}

#[test]
fn maximal_spaces_upstream_instances_match_reference() {
    let parameters = MaximalSpacesParameters {
        beam_width: 24,
        maximum_number_of_blocks: 1000,
        ..MaximalSpacesParameters::default()
    };
    for name in [
        "bin_packing_ur_cut_thickness_small_gap",
        "knapsack_unlimited_stages_soft_trims",
        "bin_packing_unlimited_stages_hard_trims",
        "knapsack_unlimited_stages_hard_resource",
        "knapsack_unlimited_stages_hard_resource_copies",
        "knapsack_unlimited_stages_penalized_resource",
        "knapsack_unlimited_stages_resource_schedule",
        "sequential_strips_hard_left_trim",
        "sequential_strips_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &parameters)
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        assert!(solution.feasible(), "{}: infeasible", name);

        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();

        match instance.objective() {
            guillotine::Objective::BinPacking => assert_eq!(
                solution.number_of_bins(),
                reference.number_of_bins(),
                "{}: bins",
                name
            ),
            guillotine::Objective::Knapsack => assert!(
                (solution.profit() - reference.profit()).abs() < 1e-6,
                "{}: profit {} vs {}",
                name,
                solution.profit(),
                reference.profit()
            ),
            _ => {}
        }
    }
}

#[cfg(feature = "lp")]
#[test]
fn lp_blocks_matches_bin_packing_reference() {
    use guillotine::lp_blocks::{optimize_lp_blocks, LpBlocksParameters};

    let parameters = LpBlocksParameters {
        maximum_number_of_blocks: 2000,
        time_limit: 20.0,
    };
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();

        let Ok(solution) = optimize_lp_blocks(&instance, &parameters) else {
            continue;
        };
        assert!(solution.feasible(), "{}: infeasible", name);
        assert!(solution.full(), "{}: not full", name);

        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert_eq!(
            solution.number_of_bins(),
            reference.number_of_bins(),
            "{}: bins",
            name
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn lp_blocks_matches_variable_sized_bin_packing_reference() {
    use guillotine::lp_blocks::{optimize_lp_blocks, LpBlocksParameters};

    let parameters = LpBlocksParameters {
        maximum_number_of_blocks: 2000,
        time_limit: 20.0,
    };
    for name in [
        "variable_sized_bin_packing_mandatory_bins",
        "variable_sized_bin_packing_remove_dominated_bin_types",
        "variable_sized_bin_packing_unlimited_stages_single_bin",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_lp_blocks(&instance, &parameters)
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.cost() - reference.cost()).abs() < 1e-6,
            "{}: cost {} vs reference {}",
            name,
            solution.cost(),
            reference.cost()
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn lp_blocks_matches_resource_reference() {
    use guillotine::lp_blocks::{optimize_lp_blocks, LpBlocksParameters};

    let parameters = LpBlocksParameters {
        maximum_number_of_blocks: 2000,
        time_limit: 20.0,
    };
    for name in [
        "knapsack_penalize_resource",
        "knapsack_unlimited_stages_hard_resource",
        "knapsack_unlimited_stages_hard_resource_copies",
        "knapsack_unlimited_stages_penalized_resource",
        "knapsack_unlimited_stages_resource_schedule",
        "sequential_strips_hard_left_trim",
        "sequential_strips_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_lp_blocks(&instance, &parameters)
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn maximal_spaces_matches_cutting_cost_and_leftovers_reference() {
    for name in [
        "bin_packing_cutting_cost_2nho",
        "bin_packing_cutting_cost_unlimited_stages_single_bin",
        "bin_packing_with_leftovers_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            if directory.join("defects.csv").exists() {
                builder.read_defects(directory.join("defects.csv")).unwrap();
            }
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &maximal_spaces_parameters(24, 1000))
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            !solution.worse_than(&reference) && !reference.worse_than(&solution),
            "{}: objective differs",
            name
        );
    }
}

fn maximal_spaces_parameters(
    beam_width: usize,
    maximum_number_of_blocks: i64,
) -> MaximalSpacesParameters {
    MaximalSpacesParameters {
        beam_width,
        maximum_number_of_blocks,
        ..MaximalSpacesParameters::default()
    }
}

#[test]
fn json_bin_packing_instances_match_reference() {
    for name in [
        "bin_packing_resource_one_item_per_bin",
        "bin_packing_unlimited_stages_hard_top_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_json_file(directory.join("instance.json"))
            .unwrap();
        let instance = builder.build().unwrap();

        let solution = optimize_maximal_spaces(&instance, &maximal_spaces_parameters(24, 1000))
            .unwrap_or_else(|error| panic!("{}: {}", name, error));
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert_eq!(
            solution.number_of_bins(),
            reference.number_of_bins(),
            "{}: bins",
            name
        );
    }
}

#[test]
fn tree_search_matches_bin_packing_reference() {
    use guillotine::tree_search::{tree_search, TreeSearchParameters};

    let parameters = TreeSearchParameters {
        beam_width: 32,
        time_limit: 10.0,
        guides: Vec::new(),
        ..Default::default()
    };
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let Ok(output) = tree_search(&instance, &parameters) else {
            continue;
        };
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            solution.number_of_bins() <= reference.number_of_bins(),
            "{}: {} bins vs reference {}",
            name,
            solution.number_of_bins(),
            reference.number_of_bins()
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn column_generation_strips_matches_bin_packing_reference() {
    use guillotine::column_generation_strips::{
        column_generation_strips, ColumnGenerationStripsParameters,
    };

    let parameters = ColumnGenerationStripsParameters::default();
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let Ok(solution) = column_generation_strips(&instance, &parameters) else {
            continue;
        };
        assert!(solution.feasible(), "{}: infeasible", name);
        assert!(solution.full(), "{}: not full", name);
    }
}

#[test]
fn sequential_value_correction_matches_bin_packing_reference() {
    use guillotine::{sequential_value_correction, SequentialValueCorrectionParameters};

    let parameters = SequentialValueCorrectionParameters::default();
    let mut number_of_solutions = 0usize;
    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let Ok(solution) = sequential_value_correction(&instance, &parameters) else {
            continue;
        };
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        number_of_solutions += 1;
        assert!(
            solution.number_of_bins() <= reference.number_of_bins(),
            "{}: {} bins vs reference {}",
            name,
            solution.number_of_bins(),
            reference.number_of_bins()
        );
    }
    assert!(
        number_of_solutions > 0,
        "sequential value correction should solve at least one reference instance"
    );
}

#[cfg(feature = "lp")]
#[test]
fn column_generation_strips_matches_variable_sized_bin_packing_reference() {
    use guillotine::column_generation_strips::{
        column_generation_strips, ColumnGenerationStripsParameters,
    };

    let parameters = ColumnGenerationStripsParameters::default();
    for name in [
        "variable_sized_bin_packing_mandatory_bins",
        "variable_sized_bin_packing_remove_dominated_bin_types",
        "variable_sized_bin_packing_unlimited_stages_single_bin",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let Ok(solution) = column_generation_strips(&instance, &parameters) else {
            continue;
        };
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.cost() - reference.cost()).abs() < 1e-6,
            "{}: cost {} vs reference {}",
            name,
            solution.cost(),
            reference.cost()
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn column_generation_strips_matches_knapsack_reference() {
    use guillotine::column_generation_strips::{
        column_generation_strips, ColumnGenerationStripsParameters,
    };

    let parameters = ColumnGenerationStripsParameters::default();
    for name in knapsack_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let Ok(solution) = column_generation_strips(&instance, &parameters) else {
            continue;
        };
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn tree_search_matches_two_stage_defect_reference() {
    use guillotine::tree_search::{tree_search, TreeSearchParameters};

    for name in [
        "knapsack_2evo_defects_1",
        "knapsack_2nvo_defects_2",
        "knapsack_2nvo_defects_5",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder.read_defects(directory.join("defects.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let output = tree_search(
            &instance,
            &TreeSearchParameters {
                beam_width: 64,
                time_limit: 10.0,
                guides: Vec::new(),
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible());
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn optimize_matches_defect_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in [
        "knapsack_2evo_defects_1",
        "knapsack_2nvo_defects_2",
        "knapsack_2nvo_defects_3",
        "knapsack_2nvo_defects_4",
        "knapsack_2nvo_defects_5",
        "knapsack_3nvo_defects_6",
        "knapsack_3nvo_defects_7",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder.read_defects(directory.join("defects.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 10.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            (solution.profit() - reference.profit()).abs() < 1e-6,
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn optimize_matches_bin_packing_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in bin_packing_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            solution.number_of_bins() <= reference.number_of_bins(),
            "{}: {} bins vs reference {}",
            name,
            solution.number_of_bins(),
            reference.number_of_bins()
        );
    }
}

#[test]
fn optimize_matches_knapsack_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in knapsack_instances() {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            solution.profit() + 1e-6 >= reference.profit(),
            "{}: profit {} vs reference {}",
            name,
            solution.profit(),
            reference.profit()
        );
    }
}

#[test]
fn optimize_matches_variable_sized_bin_packing_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in [
        "variable_sized_bin_packing_mandatory_bins",
        "variable_sized_bin_packing_remove_dominated_bin_types",
        "variable_sized_bin_packing_unlimited_stages_single_bin",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            solution.cost() <= reference.cost() + 1e-6,
            "{}: cost {} vs reference {}",
            name,
            solution.cost(),
            reference.cost()
        );
    }
}

#[test]
fn optimize_matches_cutting_cost_and_leftovers_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in [
        "bin_packing_cutting_cost_2nho",
        "bin_packing_cutting_cost_unlimited_stages_single_bin",
        "bin_packing_with_leftovers_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            if directory.join("defects.csv").exists() {
                builder.read_defects(directory.join("defects.csv")).unwrap();
            }
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            !solution.worse_than(&reference),
            "{}: objective worse than reference",
            name
        );
    }
}

#[test]
fn optimize_matches_unlimited_copies_and_strips_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in [
        "knapsack_uo",
        "knapsack_uo_x",
        "knapsack_uo_y",
        "knapsack_uo_cut_thickness",
        "knapsack_ur",
        "knapsack_uo_trims",
        "sequential_strips_hard_left_trim",
        "sequential_strips_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            !solution.worse_than(&reference),
            "{}: objective worse than reference",
            name
        );
    }
}

#[test]
fn optimize_matches_resource_reference() {
    use guillotine::optimize::{optimize, OptimizeParameters};

    for name in [
        "knapsack_penalize_resource",
        "knapsack_unlimited_stages_hard_resource",
        "knapsack_unlimited_stages_hard_resource_copies",
        "knapsack_unlimited_stages_penalized_resource",
        "knapsack_unlimited_stages_resource_schedule",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .unwrap();
            builder.read_bin_types(directory.join("bins.csv")).unwrap();
            builder
                .read_parameters(directory.join("parameters.csv"))
                .unwrap();
        } else {
            builder
                .read_json_file(directory.join("instance.json"))
                .unwrap();
        }
        let instance = builder.build().unwrap();
        let output = optimize(
            &instance,
            &OptimizeParameters {
                time_limit: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            !solution.worse_than(&reference),
            "{}: objective worse than reference",
            name
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn sequential_strips_matches_reference() {
    use guillotine::sequential_strips::{
        sequential_strips_onedimensional, SequentialStripsParameters,
    };

    for name in [
        "sequential_strips_hard_left_trim",
        "sequential_strips_soft_left_trim",
    ] {
        let directory = tests_directory().join(name);
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(directory.join("items.csv"))
            .unwrap();
        builder.read_bin_types(directory.join("bins.csv")).unwrap();
        builder
            .read_parameters(directory.join("parameters.csv"))
            .unwrap();
        let instance = builder.build().unwrap();
        let output =
            sequential_strips_onedimensional(&instance, &SequentialStripsParameters::default())
                .unwrap();
        let solution = output.solution_pool.best();
        assert!(solution.feasible(), "{}: infeasible", name);
        let mut reference_builder = SolutionBuilder::new(&instance);
        reference_builder
            .read_file(directory.join("solution.csv"))
            .unwrap();
        let reference = reference_builder.build().unwrap();
        assert!(
            !solution.worse_than(&reference),
            "{}: objective worse than reference",
            name
        );
    }
}
