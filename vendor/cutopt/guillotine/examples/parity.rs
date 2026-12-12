use std::path::Path;

use guillotine::{
    optimize_maximal_spaces, InstanceBuilder, MaximalSpacesParameters, Objective, SolutionBuilder,
};

fn main() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packingsolver/data/rectangleguillotine/tests");
    let mut directories: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_dir()
                && path.join("items.csv").exists()
                && path.join("bins.csv").exists()
                && path.join("solution.csv").exists()
        })
        .collect();
    directories.sort();

    let parameters = MaximalSpacesParameters {
        beam_width: 24,
        maximum_number_of_blocks: 1000,
        ..MaximalSpacesParameters::default()
    };

    for directory in directories {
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
        let Ok(instance) = builder.build() else {
            continue;
        };
        if !matches!(
            instance.objective(),
            Objective::BinPacking | Objective::Knapsack
        ) {
            continue;
        }
        let Ok(solution) = optimize_maximal_spaces(&instance, &parameters) else {
            continue;
        };
        if !solution.feasible() {
            println!("{:50} INFEASIBLE", name(&directory));
            continue;
        }

        let mut reference_builder = SolutionBuilder::new(&instance);
        if reference_builder
            .read_file(directory.join("solution.csv"))
            .is_err()
        {
            continue;
        }
        let Ok(reference) = reference_builder.build() else {
            continue;
        };
        let (ours, theirs) = match instance.objective() {
            Objective::BinPacking => (solution.number_of_bins(), reference.number_of_bins()),
            _ => (
                solution.profit().round() as i64,
                reference.profit().round() as i64,
            ),
        };
        let better = if instance.objective() == Objective::BinPacking {
            ours < theirs
        } else {
            ours > theirs
        };
        let marker = if ours == theirs {
            "="
        } else if better {
            "+"
        } else {
            "-"
        };
        println!(
            "{:50} {:>4} {:>4} {}",
            name(&directory),
            ours,
            theirs,
            marker
        );
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}
