//! Documents end to end through the public API: part files (".cabprt"), projects (".cabprj"),
//! instance overrides, room surfaces, cut history, budget and the part library index.

use std::path::{Path, PathBuf};

use serde_json::json;

use cabinetcraft_core::assembly::{self, Assembly, OpeningKind, SourceState};
use cabinetcraft_core::budget;
use cabinetcraft_core::design::{self, Project, Session};
use cabinetcraft_core::nest::Params;
use cabinetcraft_core::partlib::{Index, Search};

/// A fresh temporary directory per test, removed when the test ends (also on panic).
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-documents-{test}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Saves a part with one cabinet at `path`; returns the path.
fn write_part(path: &Path, name: &str, width: f64) -> PathBuf {
    let mut s = Session::new(Project::new(name));
    s.execute(
        "material.add",
        &json!({"name": "Board", "thickness": 18.0, "price": 25.0}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": width, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1}),
    )
    .unwrap();
    s.project.ensure_uid();
    cabinetcraft_core::write(path, s.project.save()).unwrap();
    path.to_path_buf()
}

#[test]
fn part_file_round_trip_and_extensions() {
    let scratch = Scratch::new("part");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    assert!(design::is_part_file(&file));
    assert!(design::is_part_file(Path::new("legacy.dcraft")));
    assert!(design::is_part_file(Path::new("UPPER.CABPRT")));
    assert!(!design::is_part_file(Path::new("kitchen.cabprj")));
    assert!(!design::is_part_file(Path::new("notes.txt")));
    assert!(!design::is_part_file(Path::new("no-extension")));

    let text = std::fs::read_to_string(&file).unwrap();
    let part = Project::load(&text).unwrap();
    assert_eq!(part.name, "Base 600");
    assert!(!part.uid.is_empty(), "a saved part gets a stable uid");
    assert_eq!(part.materials.len(), 1);
    assert_eq!(part.materials[0].name, "Board");
    assert_eq!(part.cabinets.len(), 1);
    assert_eq!(part.cabinets[0].width, 600.0);
}

#[test]
fn project_round_trip_keeps_instances_and_metadata() {
    let scratch = Scratch::new("project");
    let file = write_part(&scratch.file("tall.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "García");
    a.notes = "Matte white fronts".into();
    let id = a
        .add(&file, Some("Tall unit"), [1200.0, 0.0, 0.0], 90.0)
        .unwrap();
    let built = a.instance(id).unwrap().parts().unwrap().len();

    let project_file = scratch.file("kitchen.cabprj");
    cabinetcraft_core::write(&project_file, a.save()).unwrap();
    let mut b = Assembly::load(&std::fs::read_to_string(&project_file).unwrap()).unwrap();

    assert_eq!(b, a, "project survives a save/load round trip");
    assert_eq!(b.name, "Kitchen");
    assert_eq!(b.client, "García");
    assert_eq!(b.notes, "Matte white fronts");
    assert_eq!(b.instances.len(), 1);

    let i = b.instance(id).unwrap();
    assert_eq!(i.name, "Tall unit");
    assert_eq!(i.position, [1200.0, 0.0, 0.0]);
    assert_eq!(i.rotation, 90.0);
    assert_eq!(i.source.path, file.to_string_lossy());
    assert!(!i.source.uid.is_empty());
    assert_eq!(i.source.hash, i.snapshot.content_hash());
    assert_eq!(i.snapshot.name, "Base 600");
    assert_eq!(i.snapshot.cabinets[0].width, 600.0);
    assert_eq!(i.parts().unwrap().len(), built);

    // The reloaded document still accepts the same instance commands.
    let v = assembly::execute(&mut b, "project.info", &json!({})).unwrap();
    assert_eq!(v["name"], json!("Kitchen"));
    assert_eq!(v["client"], json!("García"));
    assert_eq!(v["instances"], json!(1));
}

#[test]
fn instance_overrides_are_isolated_from_the_part_file() {
    let scratch = Scratch::new("override");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "García");
    let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
    assembly::execute(
        &mut a,
        "instance.set",
        &json!({"id": id, "width": 500.0, "door_material": "Board"}),
    )
    .unwrap();

    let i = a.instance(id).unwrap();
    assert_eq!(i.overrides.width, Some(500.0));
    assert_eq!(
        i.overrides.materials.get("door").map(String::as_str),
        Some("Board")
    );
    let resolved = i.resolved().unwrap();
    assert_eq!(resolved.cabinets[0].width, 500.0);
    assert_eq!(resolved.cabinets[0].door_material.as_deref(), Some("Board"));

    // The source part on disk still has its own width and no door material.
    let disk = Project::load(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(disk.cabinets[0].width, 600.0);
    assert_eq!(disk.cabinets[0].door_material, None);
    assert_eq!(
        disk, i.snapshot,
        "the embedded snapshot is the untouched source"
    );
}

#[test]
fn source_change_is_detected_and_synced() {
    let scratch = Scratch::new("sync");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "García");
    let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
    assembly::execute(&mut a, "instance.set", &json!({"id": id, "width": 500.0})).unwrap();

    let status = a.source_status();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].instance, id);
    assert_eq!(status[0].state, SourceState::Current);

    // The designer changes the source part: 600 → 650.
    write_part(&file, "Base 600", 650.0);
    let status = a.source_status();
    assert_eq!(status[0].state, SourceState::Changed);

    a.sync(id).unwrap();
    assert_eq!(a.source_status()[0].state, SourceState::Current);

    let i = a.instance(id).unwrap();
    assert_eq!(
        i.snapshot.cabinets[0].width, 650.0,
        "the snapshot follows the file"
    );
    assert_eq!(i.source.hash, i.snapshot.content_hash());
    assert_eq!(
        i.overrides.width,
        Some(500.0),
        "the instance override survives the sync"
    );
    assert_eq!(i.resolved().unwrap().cabinets[0].width, 500.0);
}

#[test]
fn room_walls_and_floor_build_parts() {
    let mut a = Assembly::new("Room", "");
    assembly::execute(
        &mut a,
        "wall.add",
        &json!({"points": [[0, 0], [4000, 0], [4000, 2500]], "height": 2500.0, "thickness": 100.0, "material": "Plaster"}),
    )
    .unwrap();
    assembly::execute(
        &mut a,
        "floor.add",
        &json!({"points": [[0, 0], [4000, 0], [4000, 2500], [0, 2500]], "thickness": 80.0, "material": "Screed"}),
    )
    .unwrap();

    let parts = a.parts().unwrap();
    // A two-segment polyline is two wall panels; the floor is one.
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|p| !p.panel.name.is_empty()));
    assert_eq!(parts.iter().filter(|p| p.owner == a.walls[0].id).count(), 2);
    assert_eq!(
        parts.iter().filter(|p| p.owner == a.floors[0].id).count(),
        1
    );

    let (lo, hi) = a.bounds().unwrap().unwrap();
    assert!(
        hi[0] >= 4000.0 && hi[2] >= 2500.0,
        "bounds cover the room in plan: {lo:?}–{hi:?}"
    );
    assert!(hi[1] >= 2500.0, "the walls stand 2500 mm high: {hi:?}");
    assert!(
        lo[1] <= -80.0 + 1e-6,
        "the floor goes 80 mm below its top: {lo:?}"
    );
}

#[test]
fn wall_openings_leave_a_gap_and_survive_save_load() {
    let mut a = Assembly::new("Room", "");
    let wall = assembly::execute(
        &mut a,
        "wall.add",
        &json!({
            "points": [[0, 0], [4000, 0]],
            "height": 2500.0,
            "thickness": 100.0,
            "material": "Plaster",
            "openings": [{"kind": "door", "at": 1200.0, "width": 900.0, "height": 2100.0}]
        }),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;

    let parts = a.parts().unwrap();
    assert_eq!(
        parts.len(),
        3,
        "left pier, right pier and the strip above the door"
    );
    assert!(parts.iter().all(|p| p.owner == wall));

    // The doorway is empty: a point inside it lies outside every panel box.
    let door = [1500.0, 1000.0, 50.0];
    assert!(parts.iter().all(|p| {
        let hi = [
            p.origin[0] + p.size[0],
            p.origin[1] + p.size[1],
            p.origin[2] + p.size[2],
        ];
        (0..3).any(|k| door[k] < p.origin[k] || door[k] > hi[k])
    }));
    let area: f64 = parts.iter().map(|p| p.size[0] * p.size[1]).sum();
    assert!(
        (area - (4000.0 * 2500.0 - 900.0 * 2100.0)).abs() < 1e-6,
        "the opening area is missing from the panels"
    );

    // Openings are document data: they survive the round trip and rebuild the same wall.
    let loaded = Assembly::load(&a.save()).unwrap();
    assert_eq!(loaded, a);
    assert_eq!(loaded.walls[0].openings.len(), 1);
    assert_eq!(loaded.walls[0].openings[0].kind, OpeningKind::Door);
    assert_eq!(loaded.walls[0].openings[0].at, 1200.0);
    assert_eq!(loaded.parts().unwrap().len(), 3);

    // An opening that no longer fits is refused and the wall stays whole.
    let before = a.walls[0].clone();
    assert!(assembly::execute(&mut a, "wall.set", &json!({"id": wall, "height": 1800.0})).is_err());
    assert_eq!(a.walls[0], before);
    assert_eq!(a.parts().unwrap().len(), 3);

    // Clearing the list restores the solid wall.
    assembly::execute(&mut a, "wall.set", &json!({"id": wall, "openings": null})).unwrap();
    assert!(a.walls[0].openings.is_empty());
    assert_eq!(a.parts().unwrap().len(), 1);
}

#[test]
fn separation_clears_the_reported_collision() {
    let scratch = Scratch::new("separate");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "");
    let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
    let right = a.add(&file, None, [100.0, 0.0, 0.0], 0.0).unwrap();
    let reported = |a: &mut Assembly| {
        assembly::execute(a, "project.validate", &json!({})).unwrap()["collisions"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(reported(&mut a), 1, "the boxes overlap to start with");

    let r = assembly::execute(
        &mut a,
        "instance.separate",
        &json!({"id": right, "from": left}),
    )
    .unwrap();
    assert_eq!(r["axis"], json!("x"));
    let (_, lhi) = a.instance(left).unwrap().bounds().unwrap().unwrap();
    let (rlo, _) = a.instance(right).unwrap().bounds().unwrap().unwrap();
    assert!((rlo[0] - lhi[0] - 1.0).abs() < 0.01, "a 1 mm gap is left");
    assert_eq!(
        a.instance(left).unwrap().position,
        [0.0, 0.0, 0.0],
        "only the named instance moves"
    );
    assert_eq!(reported(&mut a), 0);
    assert!(a.collisions(1.0).unwrap().is_empty());

    // Unknown ids, boxes that do not overlap and an axis other than x or z are refused.
    for args in [
        json!({"id": 99, "from": left}),
        json!({"id": right, "from": 99}),
        json!({"id": right, "from": left}),
        json!({"id": right, "from": left, "axis": "y"}),
        json!({"id": right, "from": right}),
    ] {
        assert!(
            assembly::execute(&mut a, "instance.separate", &args).is_err(),
            "{args} must be refused"
        );
    }
}

#[test]
fn cut_history_and_budget() {
    let scratch = Scratch::new("cut");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "");
    let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
    assembly::execute(&mut a, "instance.set", &json!({"id": id, "width": 500.0})).unwrap();

    let built = a.parts().unwrap().len();
    let groups = a.cut_groups().unwrap();
    assert!(!groups.is_empty());
    assert_eq!(groups.iter().map(|g| g.qty).sum::<usize>(), built);
    assert!(groups.iter().any(|g| g.length > 400.0));
    assert!(
        groups
            .iter()
            .all(|g| g.material == "Board" && g.thickness == 18.0)
    );

    let params = Params {
        sheet: (2800.0, 2070.0),
        kerf: 4.0,
        trim: 10.0,
    };
    let run = a.cut_run("Nesting 1", params).unwrap();
    assert_eq!(a.cut.selected, Some(run));
    assert_eq!(a.cut.runs.len(), 1);

    let history = assembly::execute(&mut a, "cut.history", &json!({})).unwrap();
    assert_eq!(history["selected"], json!(run));
    let runs = history["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["id"], json!(run));
    assert_eq!(runs[0]["name"], json!("Nesting 1"));
    assert_eq!(runs[0]["parts"], json!(built));
    assert!(runs[0]["sheets"].as_u64().unwrap() >= 1);
    assert!(runs[0]["usage"].as_f64().unwrap() > 0.0);

    let b = a.budget().unwrap();
    let boards: Vec<_> = b
        .rows
        .iter()
        .filter(|r| r.kind == budget::Kind::Board)
        .collect();
    assert!(!boards.is_empty(), "the estimate has board rows");
    assert!(
        boards
            .iter()
            .all(|r| r.qty > 0.0 && r.price == 25.0 && r.total > 0.0)
    );
    assert!(b.total > 0.0);
}

#[test]
fn library_indexes_searches_and_metadata() {
    let scratch = Scratch::new("library");
    let base = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);
    let shelf = write_part(&scratch.file("shelf.cabprt"), "Shelf 400", 400.0);

    let db = scratch.file("library.sqlite");
    let mut index = Index::open_at(&db).unwrap();
    let stats = index.reindex(&[scratch.path().to_path_buf()]).unwrap();
    assert_eq!(stats.parts, 2);
    assert_eq!(stats.projects, 0);

    let found = index
        .search(&Search {
            text: "base".into(),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Base 600");
    assert_eq!(found[0].width, Some(600.0));
    assert_eq!(found[0].kind, "part");

    let categories = vec!["Kitchen base".to_string()];
    let tags = vec!["60 cm".to_string()];
    let entry = index
        .set_metadata(&base, &categories, &tags, "A base unit")
        .unwrap();
    assert_eq!(entry.categories, categories);
    assert_eq!(entry.description, "A base unit");

    // set_metadata writes the metadata into the part file itself.
    let stored = Project::load(&std::fs::read_to_string(&base).unwrap()).unwrap();
    assert_eq!(stored.categories, categories);
    assert_eq!(stored.tags, tags);
    assert_eq!(stored.description, "A base unit");
    assert!(!stored.uid.is_empty());

    let by_text = index
        .search(&Search {
            text: "kitchen 600".into(),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_text.len(), 1);
    assert_eq!(by_text[0].name, "Base 600");
    let by_category = index
        .search(&Search {
            category: Some("Kitchen base".into()),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_category.len(), 1);
    let by_tag = index
        .search(&Search {
            tag: Some("60 cm".into()),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_tag.len(), 1);
    let no_match = index
        .search(&Search {
            category: Some("Closet".into()),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert!(no_match.is_empty());

    // A deleted file disappears from the next reindex.
    std::fs::remove_file(&shelf).unwrap();
    let stats = index.reindex(&[scratch.path().to_path_buf()]).unwrap();
    assert_eq!(stats.parts, 1);
    assert_eq!(stats.removed, 1);
    let entries = index.entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Base 600");
}

#[test]
fn relative_source_path_resolves_from_the_project_folder() {
    let scratch = Scratch::new("relative-source");
    write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);
    let mut a = Assembly::new("Kitchen", "");
    let id = a
        .add(&scratch.file("base.cabprt"), None, [0.0, 0.0, 0.0], 0.0)
        .unwrap();
    a.instance_mut(id).unwrap().source.path = "base.cabprt".into();
    // Without the project folder the relative path does not exist.
    assert_eq!(a.source_status()[0].state, SourceState::Missing);
    a.set_base_dir(Some(scratch.path().to_path_buf()));
    assert_eq!(a.source_status()[0].state, SourceState::Current);
    write_part(&scratch.file("base.cabprt"), "Base 600", 650.0);
    assert_eq!(a.source_status()[0].state, SourceState::Changed);
    a.sync(id).unwrap();
    assert_eq!(a.source_status()[0].state, SourceState::Current);
    assert_eq!(
        a.instance(id).unwrap().source.path,
        "base.cabprt",
        "syncing keeps the portable relative path"
    );
}

#[test]
fn cut_run_takes_the_engine() {
    let scratch = Scratch::new("cut-engine");
    let file = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);
    let mut a = Assembly::new("Kitchen", "");
    a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();

    let fast = assembly::execute(
        &mut a,
        "cut.run",
        &json!({"name": "fast", "engine": "greedy"}),
    )
    .unwrap();
    assert_eq!(fast["engine"], json!("greedy"));
    let best = assembly::execute(&mut a, "cut.run", &json!({"name": "best"})).unwrap();
    assert_eq!(best["engine"], json!("optimizer"));
    assert!(assembly::execute(&mut a, "cut.run", &json!({"engine": "nope"})).is_err());
}
