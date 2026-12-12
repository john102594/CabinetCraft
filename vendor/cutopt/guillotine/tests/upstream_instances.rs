//! Round-trip the instance JSON writer/reader over the upstream test data.

use std::path::PathBuf;

use guillotine::InstanceBuilder;

fn tests_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("packingsolver/data/rectangleguillotine/tests")
}

fn build_instance(directory: &std::path::Path) -> Option<guillotine::Instance> {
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
        return None;
    };
    built.ok()?;
    builder.build().ok()
}

#[test]
fn instance_json_round_trip() {
    let Ok(entries) = std::fs::read_dir(tests_directory()) else {
        return;
    };
    let mut checked = 0;
    for entry in entries.flatten() {
        let directory = entry.path();
        let Some(instance) = build_instance(&directory) else {
            continue;
        };
        let path = std::env::temp_dir().join(format!(
            "guillotine-instance-{}-{}.json",
            std::process::id(),
            checked
        ));
        instance.write_json(&path).unwrap();
        let mut builder = InstanceBuilder::new();
        builder.read_json_file(&path).unwrap();
        let second = builder
            .build()
            .unwrap_or_else(|error| panic!("{}: {}", directory.display(), error));
        assert_eq!(
            instance.format(1),
            second.format(1),
            "{}: instance round-trip differs",
            directory.display()
        );
        let _ = std::fs::remove_file(path);
        checked += 1;
    }
    assert!(checked > 50, "only {checked} instances round-tripped");
}

#[test]
fn instance_csv_round_trip() {
    let Ok(entries) = std::fs::read_dir(tests_directory()) else {
        return;
    };
    let mut checked = 0;
    for entry in entries.flatten() {
        let directory = entry.path();
        let Some(instance) = build_instance(&directory) else {
            continue;
        };
        let has_resources = (0..instance.number_of_bin_types())
            .any(|bin_type_id| instance.bin_type(bin_type_id).number_of_resources() > 0)
            || (0..instance.number_of_item_types())
                .any(|item_type_id| !instance.item_type(item_type_id).resources[0].is_empty());
        if has_resources || instance.parameters().cut_through_defects {
            // Neither resources nor cut_through_defects can be represented in
            // the CSV format (same limitation as upstream).
            continue;
        }
        let base =
            std::env::temp_dir().join(format!("guillotine-csv-{}-{}", std::process::id(), checked));
        instance.write_csv(&base).unwrap();
        let mut builder = InstanceBuilder::new();
        builder
            .read_item_types(format!("{}_items.csv", base.display()))
            .unwrap();
        builder
            .read_bin_types(format!("{}_bins.csv", base.display()))
            .unwrap();
        if std::path::Path::new(&format!("{}_defects.csv", base.display())).exists() {
            builder
                .read_defects(format!("{}_defects.csv", base.display()))
                .unwrap();
        }
        if std::path::Path::new(&format!("{}_parameters.csv", base.display())).exists() {
            builder
                .read_parameters(format!("{}_parameters.csv", base.display()))
                .unwrap();
        }
        let second = builder
            .build()
            .unwrap_or_else(|error| panic!("{}: {}", directory.display(), error));
        assert_eq!(
            instance.format(1),
            second.format(1),
            "{}: CSV round-trip differs",
            directory.display()
        );
        for suffix in ["_items.csv", "_bins.csv", "_defects.csv", "_parameters.csv"] {
            let _ = std::fs::remove_file(format!("{}{}", base.display(), suffix));
        }
        checked += 1;
    }
    assert!(checked > 50, "only {checked} instances CSV round-tripped");
}
