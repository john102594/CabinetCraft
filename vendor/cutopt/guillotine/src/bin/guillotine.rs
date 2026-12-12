//! Command-line interface of the Rust guillotine solver.

use std::process::ExitCode;

use guillotine::{optimize, InstanceBuilder, LeftoverRules, OptimizeParameters, Output};

#[derive(Default)]
struct Arguments {
    items: Option<String>,
    bins: Option<String>,
    defects: Option<String>,
    parameters: Option<String>,
    input: Option<String>,
    output: Option<String>,
    write_instance: Option<String>,
    certificate: Option<String>,
    objective: Option<String>,
    number_of_stages: Option<i64>,
    cut_type: Option<String>,
    first_stage_orientation: Option<String>,
    time_limit: Option<f64>,
    verbosity_level: i32,
    json: bool,
    algorithm: Option<String>,
    no_post_process: bool,
    minimize_number_of_stages: Option<bool>,
    group_identical_bins: Option<bool>,
    sort_subplates: Option<bool>,
    beam_width: Option<usize>,
    max_blocks: Option<i64>,
    cut_thickness: Option<i64>,
    minimum_distance_1_cuts: Option<i64>,
    maximum_distance_1_cuts: Option<i64>,
    minimum_distance_2_cuts: Option<i64>,
    maximum_distance_2_cuts: Option<i64>,
    minimum_waste_length: Option<i64>,
    maximum_number_1_cuts: Option<i64>,
    maximum_number_2_cuts: Option<i64>,
    cut_through_defects: Option<bool>,
    leftover_value_type: Option<String>,
    leftover_rules: Option<String>,
    use_flags: Vec<(String, bool)>,
    linear_programming_solver: Option<String>,
    json_search_tree: Option<String>,
    seed: Option<i64>,
    only_write_at_the_end: bool,
    optimization_mode: Option<String>,
    not_anytime_tree_search_queue_size: Option<i64>,
    not_anytime_tree_search_maximal_spaces_queue_size: Option<i64>,
    memory_limit: Option<i64>,
    log: Option<String>,
    log2stderr: bool,
    reduce: Option<bool>,
}

fn write_output_json(
    path: &str,
    instance: &guillotine::Instance,
    output: &Output,
    time_limit: f64,
    verbosity_level: i32,
) -> Result<(), String> {
    let mut initial = Output::new(instance);
    initial.knapsack_bound = output.knapsack_bound;
    initial.bin_packing_bound = output.bin_packing_bound;
    initial.variable_sized_bin_packing_bound = output.variable_sized_bin_packing_bound;
    initial.cutting_cost_bound = output.cutting_cost_bound;
    initial.open_dimension_x_bound = output.open_dimension_x_bound;
    initial.open_dimension_y_bound = output.open_dimension_y_bound;
    initial.is_proven_infeasible = output.is_proven_infeasible;
    initial.time = 0.0;
    let json = serde_json::json!({
        "Parameters": {
            "Logger": {
                "FilePath": "",
                "HasLogger": false,
                "StardardError": false,
            },
            "Messages": {
                "FilePath": "",
                "NumberOfStreams": 0,
                "StandardOutput": true,
                "VerbosityLevel": verbosity_level,
            },
            "TimeLimit": time_limit,
            "VerbosityLevel": verbosity_level,
        },
        "IntermediaryOutputs": [initial.to_json(), output.to_json()],
        "Output": output.to_json(),
    });
    let content = serde_json::to_string_pretty(&json).map_err(|error| error.to_string())?;
    if path == "-" {
        println!("{}", content);
        return Ok(());
    }
    std::fs::write(path, content).map_err(|error| format!("{}: {}", path, error))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {}", error);
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let arguments = parse_arguments()?;
    let optimization_mode = match &arguments.optimization_mode {
        Some(mode) => mode
            .parse::<guillotine::OptimizationMode>()
            .map_err(|error: guillotine::Error| error.to_string())?,
        None => guillotine::OptimizationMode::Anytime,
    };
    if let Some(memory_limit) = arguments.memory_limit {
        if memory_limit <= 0 {
            return Err("invalid --memory-limit".to_string());
        }
    }
    if let Some(time_limit) = arguments.time_limit {
        if time_limit <= 0.0 {
            return Err("invalid --time-limit".to_string());
        }
    }
    if arguments.beam_width == Some(0) {
        return Err("invalid --beam-width".to_string());
    }
    if arguments.max_blocks == Some(0) {
        return Err("invalid --max-blocks".to_string());
    }

    let mut builder = InstanceBuilder::new();
    if let Some(input) = &arguments.input {
        builder
            .read_json_file(input)
            .map_err(|error| error.to_string())?;
    } else {
        let items = arguments
            .items
            .as_ref()
            .ok_or("missing --items (or --input)")?;
        let bins = arguments.bins.as_ref().ok_or("missing --bins")?;
        builder
            .read_item_types(items)
            .map_err(|error| error.to_string())?;
        builder
            .read_bin_types(bins)
            .map_err(|error| error.to_string())?;
        if let Some(defects) = &arguments.defects {
            builder
                .read_defects(defects)
                .map_err(|error| error.to_string())?;
        }
        if let Some(parameters) = &arguments.parameters {
            builder
                .read_parameters(parameters)
                .map_err(|error| error.to_string())?;
        }
    }

    if let Some(objective) = &arguments.objective {
        builder.set_objective(
            objective
                .parse()
                .map_err(|error: guillotine::Error| error.to_string())?,
        );
    }
    if let Some(number_of_stages) = arguments.number_of_stages {
        builder.set_number_of_stages(number_of_stages);
    }
    if let Some(cut_type) = &arguments.cut_type {
        builder.set_cut_type(
            cut_type
                .parse()
                .map_err(|error: guillotine::Error| error.to_string())?,
        );
    }
    if let Some(orientation) = &arguments.first_stage_orientation {
        builder.set_first_stage_orientation(
            orientation
                .parse()
                .map_err(|error: guillotine::Error| error.to_string())?,
        );
    }

    let mut parameters = builder.parameters().clone();
    if let Some(value) = arguments.cut_thickness {
        parameters.cut_thickness = value;
    }
    if let Some(value) = arguments.minimum_distance_1_cuts {
        parameters.minimum_distance_1_cuts = value;
    }
    if let Some(value) = arguments.maximum_distance_1_cuts {
        parameters.maximum_distance_1_cuts = value;
    }
    if let Some(value) = arguments.minimum_distance_2_cuts {
        parameters.minimum_distance_2_cuts = value;
    }
    if let Some(value) = arguments.maximum_distance_2_cuts {
        parameters.maximum_distance_2_cuts = value;
    }
    if let Some(value) = arguments.minimum_waste_length {
        parameters.minimum_waste_length = value;
    }
    if let Some(value) = arguments.maximum_number_1_cuts {
        parameters.maximum_number_1_cuts = value;
    }
    if let Some(value) = arguments.maximum_number_2_cuts {
        parameters.maximum_number_2_cuts = value;
    }
    if let Some(value) = arguments.cut_through_defects {
        parameters.cut_through_defects = value;
    }
    if let Some(value) = &arguments.leftover_value_type {
        parameters.leftover_value_type = value
            .parse()
            .map_err(|_| "invalid --leftover-value-type".to_string())?;
    }
    builder.set_parameters(parameters);
    if let Some(path) = &arguments.leftover_rules {
        builder.set_leftover_rules(Some(
            LeftoverRules::read(path).map_err(|error| error.to_string())?,
        ));
    }
    let instance = builder.build().map_err(|error| error.to_string())?;
    let mut algorithm_flags: Vec<(String, bool)> = arguments.use_flags.clone();
    if arguments.verbosity_level >= 1 {
        print!("{}", instance.format(arguments.verbosity_level));
    }
    if let Some(write_instance) = &arguments.write_instance {
        instance
            .write(write_instance)
            .map_err(|error| error.to_string())?;
    }
    let mut parameters = OptimizeParameters {
        time_limit: arguments.time_limit.unwrap_or(10.0),
        reduce: arguments.reduce.unwrap_or(true),
        post_process: !arguments.no_post_process,
        minimize_number_of_stages: arguments.minimize_number_of_stages.unwrap_or(true),
        group_identical_bins: arguments.group_identical_bins.unwrap_or(true),
        sort_subplates: arguments.sort_subplates.unwrap_or(false),
        beam_width: arguments.beam_width.unwrap_or(16),
        maximum_number_of_blocks: arguments.max_blocks.unwrap_or(500),
        optimization_mode,
        not_anytime_tree_search_queue_size: arguments
            .not_anytime_tree_search_queue_size
            .unwrap_or(2048),
        not_anytime_tree_search_maximal_spaces_queue_size: arguments
            .not_anytime_tree_search_maximal_spaces_queue_size
            .unwrap_or(16),
        json_search_tree_path: arguments.json_search_tree.clone(),
        ..OptimizeParameters::default()
    };
    if let Some(solver) = &arguments.linear_programming_solver {
        if !solver.eq_ignore_ascii_case("highs") {
            eprintln!("warning: only the HiGHS LP backend is available; using HiGHS");
        }
    }
    for (flag, enabled) in algorithm_flags.drain(..) {
        match flag.as_str() {
            "use-tree-search" => parameters.use_tree_search = enabled,
            "use-tree-search-maximal-spaces" => parameters.use_maximal_spaces = enabled,
            "use-tree-search-hypergraph" | "use-hypergraph" => parameters.use_hypergraph = enabled,
            "use-tree-search-hypergraph-infinite-copies" => parameters.use_dp = enabled,
            "use-sequential-value-correction" => parameters.use_svc = enabled,
            "use-column-generation-strips" => parameters.use_lp = enabled,
            "use-sequential-strips-onedimensional" => parameters.use_sequential_strips = enabled,
            _ => {
                if enabled {
                    eprintln!("warning: algorithm flag --{} is not supported yet", flag);
                }
            }
        }
    }
    match arguments.algorithm.as_deref() {
        None | Some("all") => {}
        Some("maximal-spaces") => {
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
            parameters.use_lp = false;
        }
        Some("greedy") => {
            parameters.use_maximal_spaces = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
            parameters.use_lp = false;
        }
        Some("dp") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
            parameters.use_lp = false;
        }
        Some("lp") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
        }
        Some("lp-strips") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
        }
        Some("svc") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = true;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
            parameters.use_lp = false;
        }
        Some("sequential-strips-onedimensional") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = false;
            parameters.use_sequential_strips = true;
        }
        Some("tree-search-hypergraph") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = true;
        }
        Some("hypergraph") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = false;
            parameters.use_hypergraph = true;
        }
        Some("tree-search-maximal-spaces") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = false;
        }
        Some("column-generation-strips") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = true;
        }
        Some("tree-search") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_lp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = true;
        }
        Some("dichotomic-search") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_lp = false;
            parameters.use_hypergraph = false;
            parameters.use_dichotomic_search = true;
        }
        Some("benders-decomposition") => {
            parameters.use_maximal_spaces = false;
            parameters.use_greedy = false;
            parameters.use_dp = false;
            parameters.use_svc = false;
            parameters.use_tree_search = false;
            parameters.use_hypergraph = false;
            if cfg!(feature = "lp") {
                parameters.use_lp = true;
            } else {
                parameters.use_maximal_spaces = true;
            }
        }
        Some(other) => return Err(format!("unknown algorithm \"{}\"", other)),
    }
    let output = optimize(&instance, &parameters).map_err(|error| error.to_string())?;
    if let Some(output_path) = &arguments.output {
        write_output_json(
            output_path,
            &instance,
            &output,
            parameters.time_limit,
            arguments.verbosity_level,
        )?;
    }
    let solution = output.solution_pool.best();
    let output_to_stdout = arguments.output.as_deref() == Some("-");
    if !output_to_stdout {
        if arguments.verbosity_level >= 1 {
            print!("{}", solution.format(1));
        }

        if arguments.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&solution.to_json()).unwrap()
            );
        } else {
            println!("Objective: {}", instance.objective());
            println!(
                "Items:     {} / {}",
                solution.number_of_items(),
                instance.number_of_items()
            );
            println!("Bins:      {}", solution.number_of_bins());
            println!("Feasible:  {}", solution.feasible());
            println!("Waste:     {:.2}%", 100.0 * solution.waste_percentage());
            println!("Time (s):  {:.3}", output.time);
        }
    }

    if let Some(log) = &arguments.log {
        let content = format!("{}{}", instance.format(1), solution.format(1));
        std::fs::write(log, content).map_err(|error| error.to_string())?;
    }
    if arguments.log2stderr {
        eprint!("{}{}", instance.format(1), solution.format(1));
    }

    if let Some(certificate) = &arguments.certificate {
        solution
            .write_certificate_file(certificate)
            .map_err(|error| error.to_string())?;
    }

    Ok(())
}

fn parse_arguments() -> Result<Arguments, String> {
    let mut arguments = Arguments::default();
    let mut args = std::env::args().skip(1);

    while let Some(argument) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("missing value for {}", argument))
        };
        match argument.as_str() {
            "-i" | "--items" => arguments.items = Some(value()?),
            "-b" | "--bins" => arguments.bins = Some(value()?),
            "-d" | "--defects" => arguments.defects = Some(value()?),
            "--parameters" => arguments.parameters = Some(value()?),
            "--input" => arguments.input = Some(value()?),
            "-o" | "--output" => arguments.output = Some(value()?),
            "--write-instance" => arguments.write_instance = Some(value()?),
            "--linear-programming-solver" => {
                arguments.linear_programming_solver = Some(value()?);
            }
            "--json-search-tree" => arguments.json_search_tree = Some(value()?),
            "--waste-cost" => {
                let _ = value()?;
            }
            "--not-anytime-tree-search-queue-size" => {
                arguments.not_anytime_tree_search_queue_size = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --not-anytime-tree-search-queue-size".to_string())?,
                );
            }
            "--not-anytime-tree-search-maximal-spaces-queue-size" => {
                arguments.not_anytime_tree_search_maximal_spaces_queue_size =
                    Some(value()?.parse().map_err(|_| {
                        "invalid --not-anytime-tree-search-maximal-spaces-queue-size".to_string()
                    })?);
            }
            name if name.starts_with("--sequential-value-correction-")
                || name.starts_with("--column-generation-")
                || name.starts_with("--not-anytime-") =>
            {
                let _ = value()?;
                eprintln!("warning: option {} is accepted but ignored", name);
            }
            name if name.starts_with("--use-") => {
                let flag = name.trim_start_matches("--").to_string();
                let enabled: bool = match value()?.as_str() {
                    "true" | "1" => true,
                    "false" | "0" => false,
                    _ => return Err(format!("invalid value for --{}", flag)),
                };
                arguments.use_flags.push((flag, enabled));
            }
            "--cut-thickness" | "--cutthickness" => {
                arguments.cut_thickness = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --cut-thickness".to_string())?,
                )
            }
            "--min1cut" | "--minimum-distance-1-cuts" => {
                arguments.minimum_distance_1_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --minimum-distance-1-cuts".to_string())?,
                )
            }
            "--max1cut" | "--maximum-distance-1-cuts" => {
                arguments.maximum_distance_1_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --maximum-distance-1-cuts".to_string())?,
                )
            }
            "--min2cut" | "--minimum-distance-2-cuts" => {
                arguments.minimum_distance_2_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --minimum-distance-2-cuts".to_string())?,
                )
            }
            "--max2cut" | "--maximum-distance-2-cuts" => {
                arguments.maximum_distance_2_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --maximum-distance-2-cuts".to_string())?,
                )
            }
            "--min-waste" | "--minimum-waste-length" => {
                arguments.minimum_waste_length = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --minimum-waste-length".to_string())?,
                )
            }
            "--maximum-number-1-cuts" => {
                arguments.maximum_number_1_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --maximum-number-1-cuts".to_string())?,
                )
            }
            "--maximum-number-2-cuts" => {
                arguments.maximum_number_2_cuts = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --maximum-number-2-cuts".to_string())?,
                )
            }
            "--cut-through-defects" => {
                arguments.cut_through_defects = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --cut-through-defects".to_string())?,
                )
            }
            "--leftover-value-type" => arguments.leftover_value_type = Some(value()?),
            "--leftover-rules" => arguments.leftover_rules = Some(value()?),
            "-c" | "--certificate" => arguments.certificate = Some(value()?),
            "-f" | "--objective" => arguments.objective = Some(value()?),
            "--number-of-stages" => {
                arguments.number_of_stages = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --number-of-stages".to_string())?,
                );
            }
            "--cut-type" => arguments.cut_type = Some(value()?),
            "--first-stage-orientation" => arguments.first_stage_orientation = Some(value()?),
            "-t" | "--time-limit" => {
                arguments.time_limit = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --time-limit".to_string())?,
                );
            }
            "-v" | "--verbosity-level" => {
                arguments.verbosity_level = value()?
                    .parse()
                    .map_err(|_| "invalid --verbosity-level".to_string())?;
            }
            "--json" => arguments.json = true,
            "--algorithm" => arguments.algorithm = Some(value()?),
            "--no-post-process" => arguments.no_post_process = true,
            "--minimize-number-of-stages" => {
                arguments.minimize_number_of_stages = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --minimize-number-of-stages".to_string())?,
                )
            }
            "--group-identical-bins" => {
                arguments.group_identical_bins = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --group-identical-bins".to_string())?,
                )
            }
            "--sort-subplates" => {
                arguments.sort_subplates = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --sort-subplates".to_string())?,
                )
            }
            "--beam-width" => {
                arguments.beam_width = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --beam-width".to_string())?,
                );
            }
            "--max-blocks" => {
                arguments.max_blocks = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --max-blocks".to_string())?,
                );
            }
            "-s" | "--seed" => {
                arguments.seed = Some(value()?.parse().map_err(|_| "invalid --seed".to_string())?);
            }
            "-e" | "--only-write-at-the-end" => arguments.only_write_at_the_end = true,
            "--optimization-mode" => arguments.optimization_mode = Some(value()?),
            "--memory-limit" => {
                arguments.memory_limit = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --memory-limit".to_string())?,
                );
            }
            "-l" | "--log" => arguments.log = Some(value()?),
            "-w" | "--log2stderr" => arguments.log2stderr = true,
            "--reduce" => {
                arguments.reduce = Some(
                    value()?
                        .parse()
                        .map_err(|_| "invalid --reduce".to_string())?,
                );
            }
            "--no-reduce" => arguments.reduce = Some(false),
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("guillotine {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument \"{}\"", other)),
        }
    }

    Ok(arguments)
}

fn print_help() {
    println!(
        "guillotine - rectangleguillotine solver\n\
         \n\
         Usage: guillotine --items <items.csv> --bins <bins.csv> [options]\n\
         \n\
         Options:\n\
           -i, --items <path>                   items CSV\n\
           -b, --bins <path>                    bins CSV\n\
           -d, --defects <path>                 defects CSV\n\
               --parameters <path>              parameters CSV\n\
              --input <path>                   JSON instance\n\
          -o, --output <path>                   output JSON summary\n\
              --write-instance <path>            write the instance (CSV prefix or .json)\n\
              --cut-thickness <n>                cut thickness\n\
              --min1cut/--max1cut <n>            distance between 1-cuts\n\
              --min2cut/--max2cut <n>            distance between 2-cuts\n\
              --min-waste <n>                    minimum waste length\n\
              --maximum-number-1-cuts <n>        maximum number of 1-cuts\n\
              --maximum-number-2-cuts <n>        maximum number of 2-cuts\n\
              --cut-through-defects <bool>       allow cuts through defects\n\
              --leftover-value-type <type>       squared-area | depth\n\
              --leftover-rules <path>            JSON with shop rules for scoring leftovers\n\
              --use-<algorithm> <bool>           enable/disable a solver (unsupported ones warn)\n\
          -c, --certificate <path>             output certificate\n\
          -o, --output <path|->                output JSON summary + Layout ('-' = stdout)\n\
           -f, --objective <name>               objective\n\
               --number-of-stages <n>           number of stages\n\
               --cut-type <name>                cut type\n\
               --first-stage-orientation <name> first stage orientation\n\
           -t, --time-limit <seconds>           time limit\n\
           -v, --verbosity-level <n>            verbosity level\n\
               --reduce <true|false>            enable/disable reduction\n\
               --no-reduce                      disable reduction\n\
           -V, --version                        version\n\
               --json                           print the solution indicators as JSON\n\
               --algorithm <name>               all | maximal-spaces | greedy | dp | lp | svc | tree-search | tree-search-maximal-spaces | column-generation-strips | hypergraph | tree-search-hypergraph | sequential-strips-onedimensional | dichotomic-search\n\
               --no-post-process                skip stage minimization/grouping\n\
               --minimize-number-of-stages <b>  post-process stages\n\
               --group-identical-bins <b>       post-process identical bins\n\
               --sort-subplates <b>             sort subplates\n\
               --beam-width <n>                 maximal-spaces beam width\n\
               --max-blocks <n>                 maximum blocks per bin type\n\
           -s, --seed <n>                       seed (not used)\n\
           -e, --only-write-at-the-end          accepted for compatibility\n\
               --optimization-mode <mode>       accepted for compatibility\n\
               --memory-limit <mb>              accepted for compatibility\n\
           -l, --log <path>                     write a log file\n\
           -w, --log2stderr                     log to stderr\n\
           -h, --help                           help"
    );
}
