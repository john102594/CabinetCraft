//! Parse every reference certificate of the upstream test data.

use std::path::PathBuf;

use guillotine::InstanceBuilder;

fn tests_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("packingsolver/data/rectangleguillotine/tests")
}

#[test]
fn reference_certificates_are_readable_and_feasible() {
    let Ok(entries) = std::fs::read_dir(tests_directory()) else {
        return;
    };
    let mut checked = 0;
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.join("solution.csv").exists() {
            continue;
        }
        let mut builder = InstanceBuilder::new();
        let built = if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .and_then(|_| builder.read_bin_types(directory.join("bins.csv")))
                .and_then(|_| {
                    if directory.join("defects.csv").exists() {
                        builder.read_defects(directory.join("defects.csv"))
                    } else {
                        Ok(())
                    }
                })
                .and_then(|_| {
                    if directory.join("parameters.csv").exists() {
                        builder.read_parameters(directory.join("parameters.csv"))
                    } else {
                        Ok(())
                    }
                })
        } else if directory.join("instance.json").exists() {
            builder.read_json_file(directory.join("instance.json"))
        } else {
            continue;
        };
        if built.is_err() {
            continue;
        }
        let Ok(instance) = builder.build() else {
            continue;
        };
        let mut solution_builder = guillotine::SolutionBuilder::new(&instance);
        if let Err(error) = solution_builder.read_file(directory.join("solution.csv")) {
            panic!(
                "cannot read certificate in {}: {}",
                directory.display(),
                error
            );
        }
        let Ok(solution) = solution_builder.build() else {
            panic!("cannot build certificate in {}", directory.display());
        };
        assert!(
            solution.number_of_items() <= instance.number_of_items(),
            "{}: too many items",
            directory.display()
        );
        assert!(solution.feasible(), "{}: infeasible", directory.display());
        checked += 1;
    }
    assert!(checked > 50, "only {checked} certificates checked");
}

#[test]
fn reference_certificates_round_trip() {
    let Ok(entries) = std::fs::read_dir(tests_directory()) else {
        return;
    };
    let mut checked = 0;
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.join("solution.csv").exists() {
            continue;
        }
        let mut builder = InstanceBuilder::new();
        let built = if directory.join("items.csv").exists() {
            builder
                .read_item_types(directory.join("items.csv"))
                .and_then(|_| builder.read_bin_types(directory.join("bins.csv")))
                .and_then(|_| {
                    if directory.join("defects.csv").exists() {
                        builder.read_defects(directory.join("defects.csv"))
                    } else {
                        Ok(())
                    }
                })
                .and_then(|_| {
                    if directory.join("parameters.csv").exists() {
                        builder.read_parameters(directory.join("parameters.csv"))
                    } else {
                        Ok(())
                    }
                })
        } else if directory.join("instance.json").exists() {
            builder.read_json_file(directory.join("instance.json"))
        } else {
            continue;
        };
        if built.is_err() {
            continue;
        }
        let Ok(instance) = builder.build() else {
            continue;
        };
        // Upstream certificates may contain trim (`CUT=-1`) and uncut
        // sub-plate (`CUT=0`) nodes. Upstream's reader skips them, so
        // re-writing such a certificate is not an identity; keep the
        // feasibility check for those and only round-trip the binary-tree
        // certificates.
        let certificate_text =
            std::fs::read_to_string(directory.join("solution.csv")).unwrap_or_default();
        let has_trim_or_uncut = certificate_text
            .lines()
            .skip(1)
            .filter_map(|line| {
                let fields: Vec<&str> = line.split(',').collect();
                if fields.len() < 9 {
                    return None;
                }
                let cut: i64 = fields[8].parse().ok()?;
                let parent = fields[9.min(fields.len() - 1)].trim();
                Some(!parent.is_empty() && cut <= 0)
            })
            .any(|has| has);
        if has_trim_or_uncut {
            continue;
        }

        let mut solution_builder = guillotine::SolutionBuilder::new(&instance);
        if solution_builder
            .read_file(directory.join("solution.csv"))
            .is_err()
        {
            continue;
        }
        let Ok(solution) = solution_builder.build() else {
            continue;
        };

        let path = std::env::temp_dir().join(format!(
            "guillotine-round-trip-{}-{}.csv",
            std::process::id(),
            checked
        ));
        solution.write_certificate_file(&path).unwrap();
        let mut second_builder = guillotine::SolutionBuilder::new(&instance);
        second_builder
            .read_file(&path)
            .unwrap_or_else(|error| panic!("{}: {}", directory.display(), error));
        let second = second_builder
            .build()
            .unwrap_or_else(|error| panic!("{}: {}", directory.display(), error));
        assert_eq!(
            solution.to_json(),
            second.to_json(),
            "{}: round-trip differs",
            directory.display()
        );
        let _ = std::fs::remove_file(path);
        checked += 1;
    }
    assert!(checked > 50, "only {checked} certificates round-tripped");
}
