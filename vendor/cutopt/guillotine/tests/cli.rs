//! CLI smoke tests.

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_guillotine")
}

#[test]
fn help_exits_successfully() {
    let output = Command::new(binary()).arg("--help").output().unwrap();
    assert!(output.status.success());
}

#[test]
fn version_exits_successfully() {
    let output = Command::new(binary()).arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("guillotine"));
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn missing_items_fails() {
    let output = Command::new(binary()).output().unwrap();
    assert!(!output.status.success());
}

#[test]
fn solves_the_kitchen_fixture() {
    let fixtures = repo_root().join("tests/fixtures");
    let certificate =
        std::env::temp_dir().join(format!("guillotine-cli-{}.csv", std::process::id()));

    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--certificate")
        .arg(&certificate)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Items:     70 / 70"));

    let content = std::fs::read_to_string(&certificate).unwrap();
    assert!(content.starts_with("PLATE_ID,COPIES,NODE_ID"));
    assert!(content.lines().count() > 1);
    let _ = std::fs::remove_file(certificate);
}

#[test]
fn write_instance_writes_the_instance_as_json() {
    let fixtures = repo_root().join("tests/fixtures");
    let directory =
        std::env::temp_dir().join(format!("guillotine-cli-instance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let output_path = directory.join("instance.json");

    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--write-instance")
        .arg(&output_path)
        .output()
        .unwrap();
    assert!(output.status.success());

    let content = std::fs::read_to_string(&output_path).unwrap();
    assert!(content.contains("\"objective\": \"BinPacking\""));
    assert!(content.contains("\"item_types\""));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn output_writes_the_output_as_json() {
    let fixtures = repo_root().join("tests/fixtures");
    let directory = std::env::temp_dir().join(format!("guillotine-cli-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let output_path = directory.join("output.json");

    let process = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--output")
        .arg(&output_path)
        .output()
        .unwrap();
    assert!(process.status.success());

    let content = std::fs::read_to_string(&output_path).unwrap();
    assert!(content.contains("\"NumberOfItems\""));
    assert!(content.contains("\"BinPackingBound\""));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn verbose_output_reports_instance_and_solution() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--verbosity-level")
        .arg("1")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Number of item types:"));
    assert!(stdout.contains("Number of bins:"));
    assert!(stdout.contains("Feasible:"));
}

#[test]
fn reads_a_json_instance() {
    let directory = repo_root().join(
        "../packingsolver/data/rectangleguillotine/tests/bin_packing_resource_one_item_per_bin",
    );
    let output = Command::new(binary())
        .arg("--input")
        .arg(directory.join("instance.json"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Items:     3 / 3"));
    assert!(stdout.contains("Feasible:  true"));
}

#[test]
fn objective_can_be_overridden() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--objective")
        .arg("knapsack")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Objective: Knapsack"));
}

#[test]
fn invalid_objective_fails() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--objective")
        .arg("nope")
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn json_output_contains_the_indicators() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"NumberOfItems\""));
    assert!(stdout.contains("\"Feasible\""));
}

#[test]
fn accepts_upstream_compatibility_flags() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--seed")
        .arg("0")
        .arg("--only-write-at-the-end")
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[test]
fn writes_a_log_and_accepts_solver_flags() {
    let fixtures = repo_root().join("tests/fixtures");
    let log_path =
        std::env::temp_dir().join(format!("guillotine-cli-log-{}.txt", std::process::id()));

    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--optimization-mode")
        .arg("anytime")
        .arg("--memory-limit")
        .arg("100")
        .arg("--log")
        .arg(&log_path)
        .output()
        .unwrap();
    assert!(output.status.success());

    let content = std::fs::read_to_string(&log_path).unwrap();
    assert!(content.contains("Objective:"));
    let _ = std::fs::remove_file(log_path);
}

#[test]
fn invalid_time_limit_fails() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--time-limit")
        .arg("0")
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn algorithm_can_be_selected() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--algorithm")
        .arg("maximal-spaces")
        .arg("--no-post-process")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
}

#[test]
fn unknown_algorithm_fails() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--algorithm")
        .arg("nope")
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn beam_and_block_limits_can_be_set() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--beam-width")
        .arg("8")
        .arg("--max-blocks")
        .arg("500")
        .output()
        .unwrap();
    assert!(output.status.success());

    let invalid = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--beam-width")
        .arg("0")
        .output()
        .unwrap();
    assert!(!invalid.status.success());
}

#[cfg(feature = "lp")]
#[test]
fn lp_algorithm_solves_a_small_instance() {
    let directory = std::env::temp_dir().join(format!("guillotine-cli-lp-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,PROFIT,ORIENTED,COPIES\n5,5,25,1,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--algorithm")
        .arg("lp")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Bins:      1"));

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn accepts_instance_parameter_flags() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--cut-thickness")
        .arg("0")
        .arg("--max1cut")
        .arg("1000")
        .arg("--leftover-value-type")
        .arg("squared-area")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let invalid = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--leftover-value-type")
        .arg("nope")
        .output()
        .unwrap();
    assert!(!invalid.status.success());
}

#[test]
fn accepts_upstream_algorithm_flags() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--use-tree-search")
        .arg("false")
        .arg("--use-tree-search-maximal-spaces")
        .arg("true")
        .arg("--use-benders-decomposition")
        .arg("true")
        .arg("--use-hypergraph")
        .arg("true")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not supported yet"));

    let invalid = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--use-tree-search")
        .arg("maybe")
        .output()
        .unwrap();
    assert!(!invalid.status.success());
}

#[test]
fn accepts_ignored_upstream_options() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--linear-programming-solver")
        .arg("CLP")
        .arg("--json-search-tree")
        .arg("search.json")
        .arg("--sequential-value-correction-maximum-number-of-iterations-without-improvement")
        .arg("5")
        .arg("--not-anytime-tree-search-queue-size")
        .arg("10")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("only the HiGHS LP backend"));
    assert!(stderr.contains("accepted but ignored"));
}

#[test]
fn accepts_post_process_flags() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--minimize-number-of-stages")
        .arg("false")
        .arg("--group-identical-bins")
        .arg("true")
        .arg("--sort-subplates")
        .arg("true")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn write_instance_writes_csv_files() {
    let fixtures = repo_root().join("tests/fixtures");
    let directory = std::env::temp_dir().join(format!("guillotine-cli-csv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let base = directory.join("instance");

    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--write-instance")
        .arg(&base)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(directory.join("instance_items.csv").exists());
    assert!(directory.join("instance_bins.csv").exists());
    assert!(directory.join("instance_parameters.csv").exists());

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn tree_search_algorithm_solves_the_kitchen() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--algorithm")
        .arg("tree-search")
        .arg("--time-limit")
        .arg("2")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Items:     70 / 70"));
    assert!(stdout.contains("Feasible:  true"));
}

#[cfg(feature = "lp")]
#[test]
fn column_generation_strips_cli() {
    let directory = std::env::temp_dir().join(format!("guillotine-cli-cg-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,PROFIT,ORIENTED,COPIES\n5,5,25,1,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--algorithm")
        .arg("column-generation-strips")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Items:     4 / 4"));
    assert!(stdout.contains("Bins:      1"));

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn hypergraph_algorithm_cli() {
    let directory = std::env::temp_dir().join(format!("guillotine-cli-hg-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,PROFIT,COPIES\n5,5,1,100\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT\n10,10\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,knapsack\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("hypergraph")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Items:     4 / 100"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn algorithm_selection_cli() {
    let fixtures = repo_root().join("tests/fixtures");
    for algorithm in ["maximal-spaces", "greedy"] {
        let output = Command::new(binary())
            .arg("--items")
            .arg(fixtures.join("synth_kitchen_items.csv"))
            .arg("--bins")
            .arg(fixtures.join("synth_kitchen_bins.csv"))
            .arg("--algorithm")
            .arg(algorithm)
            .arg("--time-limit")
            .arg("2")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} stderr: {}",
            algorithm,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("Feasible:  true"),
            "{}: {}",
            algorithm,
            stdout
        );
    }
}

#[test]
fn dp_algorithm_cli() {
    let directory = std::env::temp_dir().join(format!("guillotine-cli-dp-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,PROFIT,COPIES\n5,5,1,100\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT\n10,10\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,knapsack\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("dp")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Items:     4 / 100"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn svc_algorithm_cli() {
    let directory = std::env::temp_dir().join(format!("guillotine-cli-svc-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,COPIES\n5,5,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,bin-packing\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("svc")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Items:     4 / 4"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn benders_algorithm_cli() {
    let directory =
        std::env::temp_dir().join(format!("guillotine-cli-benders-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,COPIES\n5,5,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,bin-packing\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("benders-decomposition")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Items:     4 / 4"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn not_anytime_mode_cli() {
    let directory =
        std::env::temp_dir().join(format!("guillotine-cli-notanytime-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,COPIES\n5,5,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,bin-packing\n").unwrap();

    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("tree-search")
        .arg("--optimization-mode")
        .arg("not-anytime-sequential")
        .arg("--not-anytime-tree-search-queue-size")
        .arg("8")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Feasible:  true"));
    assert!(stdout.contains("Items:     4 / 4"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn writes_json_search_tree() {
    let directory =
        std::env::temp_dir().join(format!("guillotine-cli-jsontree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let items = directory.join("items.csv");
    let bins = directory.join("bins.csv");
    let parameters = directory.join("parameters.csv");
    std::fs::write(&items, "WIDTH,HEIGHT,COPIES\n5,5,4\n").unwrap();
    std::fs::write(&bins, "WIDTH,HEIGHT,COPIES\n10,10,1\n").unwrap();
    std::fs::write(&parameters, "NAME,VALUE\nobjective,bin-packing\n").unwrap();
    let path = directory.join("tree");
    let output = Command::new(binary())
        .arg("--items")
        .arg(&items)
        .arg("--bins")
        .arg(&bins)
        .arg("--parameters")
        .arg(&parameters)
        .arg("--algorithm")
        .arg("tree-search")
        .arg("--json-search-tree")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut found = false;
    for entry in std::fs::read_dir(&directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("tree_guide_") && name.ends_with(".json") {
            let content = std::fs::read_to_string(entry.path()).unwrap();
            assert!(content.contains("\"Nodes\""));
            assert!(content.contains("\"Init\""));
            found = true;
        }
    }
    assert!(found, "no JSON search tree file written");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn leftover_rules_are_accepted_and_reported() {
    let fixtures = repo_root().join("tests/fixtures");
    let rules = std::env::temp_dir().join(format!(
        "guillotine-leftover-rules-{}.json",
        std::process::id()
    ));
    std::fs::write(
        &rules,
        r#"{"rules":[{"name":"tira","min_width":70,"min_length":1000,"value_per_m2":1.0},{"name":"cuadro","min_width":250,"min_length":250,"value_per_m2":0.8}]}"#,
    )
    .unwrap();
    let output_json = std::env::temp_dir().join(format!(
        "guillotine-leftover-output-{}.json",
        std::process::id()
    ));
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--objective")
        .arg("bin-packing-with-leftovers")
        .arg("--leftover-rules")
        .arg(&rules)
        .arg("--algorithm")
        .arg("tree-search")
        .arg("--time-limit")
        .arg("1")
        .arg("-o")
        .arg(&output_json)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let content = std::fs::read_to_string(&output_json).unwrap();
    assert!(content.contains("LeftoverReuseScore"));
    assert!(content.contains("\"Layout\""));
    assert!(content.contains("\"Plates\""));
    let _ = std::fs::remove_file(rules);
    let _ = std::fs::remove_file(output_json);
}

#[test]
fn output_dash_returns_pure_json_layout() {
    let fixtures = repo_root().join("tests/fixtures");
    let output = Command::new(binary())
        .arg("--items")
        .arg(fixtures.join("synth_kitchen_items.csv"))
        .arg("--bins")
        .arg(fixtures.join("synth_kitchen_bins.csv"))
        .arg("--algorithm")
        .arg("tree-search")
        .arg("--time-limit")
        .arg("1")
        .arg("--verbosity-level")
        .arg("0")
        .arg("-o")
        .arg("-")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("Objective:"));
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(value["Output"]["Layout"]["Plates"].is_array());
}
