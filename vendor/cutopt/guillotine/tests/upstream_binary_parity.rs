//! Differential parity between the Rust CLI and the upstream C++ binary.
//!
//! The upstream binary is an optional local oracle: when it is not present
//! (e.g. CI or a fresh clone) the test is skipped. It compares the final JSON
//! output of the two implementations on a few representative tree-search
//! instances.

use std::path::PathBuf;
use std::process::Command;

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(
    binary: &std::path::Path,
    args: &[&str],
    output: &std::path::Path,
) -> Option<serde_json::Value> {
    let status = Command::new(binary)
        .args(args)
        .args(["--time-limit", "5", "--verbosity-level", "0", "-o"])
        .arg(output)
        .output()
        .ok()?;
    if !status.status.success() {
        return None;
    }
    let content = std::fs::read_to_string(output).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    Some(json["Output"]["Solution"].clone())
}

#[test]
fn rust_cli_matches_upstream_tree_search_objective() {
    let root = repository_root();
    let upstream = root.join("solver/packingsolver_rectangleguillotine");
    if !upstream.exists() {
        eprintln!(
            "skipping: upstream binary not found at {}",
            upstream.display()
        );
        return;
    }
    let rust_cli = PathBuf::from(env!("CARGO_BIN_EXE_guillotine"));
    let tests = root.join("packingsolver/data/rectangleguillotine/tests");
    let cases = [
        "knapsack_2nvo",
        "knapsack_2evo",
        "knapsack_3nvr",
        "bin_packing_3nvo",
        "bin_packing_3nvr",
    ];
    for name in cases {
        let directory = tests.join(name);
        let items = directory.join("items.csv");
        let bins = directory.join("bins.csv");
        let parameters = directory.join("parameters.csv");
        let args = [
            "--items",
            items.to_str().unwrap(),
            "--bins",
            bins.to_str().unwrap(),
            "--parameters",
            parameters.to_str().unwrap(),
        ];
        let cpp_output = std::env::temp_dir().join(format!("cpp-parity-{}.json", name));
        let rust_output = std::env::temp_dir().join(format!("rust-parity-{}.json", name));
        let mut cpp_args = args.to_vec();
        cpp_args.extend(["--use-tree-search", "1"]);
        let mut rust_args = args.to_vec();
        rust_args.extend(["--algorithm", "tree-search"]);
        let Some(cpp) = run(&upstream, &cpp_args, &cpp_output) else {
            continue;
        };
        let Some(rust) = run(&rust_cli, &rust_args, &rust_output) else {
            panic!("{}: Rust CLI failed", name);
        };
        for key in ["NumberOfBins", "NumberOfItems"] {
            assert_eq!(cpp[key], rust[key], "{}: {}", name, key);
        }
        assert!(
            (cpp["ItemProfit"].as_f64().unwrap() - rust["ItemProfit"].as_f64().unwrap()).abs()
                < 1e-6,
            "{}: profit {} vs {}",
            name,
            cpp["ItemProfit"],
            rust["ItemProfit"]
        );
    }
}

#[cfg(feature = "lp")]
#[test]
fn rust_cli_matches_upstream_column_generation_strips_objective() {
    let root = repository_root();
    let upstream = root.join("solver/packingsolver_rectangleguillotine");
    if !upstream.exists() {
        eprintln!(
            "skipping: upstream binary not found at {}",
            upstream.display()
        );
        return;
    }
    let rust_cli = PathBuf::from(env!("CARGO_BIN_EXE_guillotine"));
    let tests = root.join("packingsolver/data/rectangleguillotine/tests");
    let cases = [
        "knapsack_2nvo",
        "knapsack_2nvo_trims",
        "knapsack_3nvo",
        "knapsack_3rvr_min1cut",
        "bin_packing_3nvo",
        "bin_packing_3nvr",
    ];
    for name in cases {
        let directory = tests.join(name);
        let args = [
            "--items".to_string(),
            directory.join("items.csv").to_str().unwrap().to_string(),
            "--bins".to_string(),
            directory.join("bins.csv").to_str().unwrap().to_string(),
            "--parameters".to_string(),
            directory
                .join("parameters.csv")
                .to_str()
                .unwrap()
                .to_string(),
        ];
        let cpp_output = std::env::temp_dir().join(format!("cpp-cgs-parity-{}.json", name));
        let rust_output = std::env::temp_dir().join(format!("rust-cgs-parity-{}.json", name));
        let mut cpp_args: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();
        cpp_args.extend(["--use-column-generation-strips", "1"]);
        let mut rust_args = cpp_args.clone();
        rust_args.retain(|arg| *arg != "--use-column-generation-strips" && *arg != "1");
        rust_args.extend(["--algorithm", "column-generation-strips"]);
        let Some(cpp) = run(&upstream, &cpp_args, &cpp_output) else {
            continue;
        };
        let Some(rust) = run(&rust_cli, &rust_args, &rust_output) else {
            panic!("{}: Rust CLI failed", name);
        };
        for key in ["NumberOfBins", "NumberOfItems"] {
            assert_eq!(cpp[key], rust[key], "{}: {}", name, key);
        }
        assert!(
            (cpp["ItemProfit"].as_f64().unwrap() - rust["ItemProfit"].as_f64().unwrap()).abs()
                < 1e-6,
            "{}: profit {} vs {}",
            name,
            cpp["ItemProfit"],
            rust["ItemProfit"]
        );
    }
}
