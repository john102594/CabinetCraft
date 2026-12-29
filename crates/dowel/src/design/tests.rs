//! Model tests: generators, object tree, commands.
use super::*;

fn wardrobe() -> Session {
    let mut s = Session::new(Project::new("Wardrobe"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard White 16", "article": "W980", "thickness": 16}),
    )
    .unwrap();
    s.execute(
        "material.add",
        &json!({"name": "HDF 3", "thickness": 3, "coef": 1.1}),
    )
    .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "PVC 0.4 white", "thickness": 0.4, "width": 19}),
    )
    .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 800, "height": 2000, "depth": 600, "material": "Chipboard White 16",
            "edge": "PVC 0.4 white", "plinth": 80, "back": "HDF 3", "doors": 2}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.execute("partition.add", &json!({"cabinet": id, "x": 392}))
        .unwrap();
    s.execute(
        "shelf.add",
        &json!({"cabinet": id, "height": 400, "section": 0}),
    )
    .unwrap();
    s.execute(
        "shelf.add",
        &json!({"cabinet": id, "height": 800, "section": 1}),
    )
    .unwrap();
    s
}

fn by_name<'a>(parts: &'a [Part], name: &str) -> Vec<&'a Part> {
    parts.iter().filter(|p| p.panel.name == name).collect()
}

/// A project with the board the door-type tests use.
fn door_type_session() -> Session {
    let mut s = Session::new(Project::new("Door types"));
    s.execute(
        "material.add",
        &json!({"name": "Board 18", "thickness": 18}),
    )
    .unwrap();
    s
}

#[test]
fn cabinet_door_type_hinged_uses_the_door_count() {
    let mut s = door_type_session();
    let out = s
        .execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Board 18", "doors": 2}))
        .unwrap();
    assert_eq!(out["door_type"], "hinged");
    assert_eq!(s.project.cabinets[0].doors, 2);
    assert!(s.project.sliding.is_empty());
    assert_eq!(by_name(&build(&s.project).unwrap(), "Door").len(), 2);
}

#[test]
fn cabinet_door_type_none_drops_the_doors() {
    let mut s = door_type_session();
    let out = s
        .execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Board 18", "door_type": "none", "doors": 3}))
        .unwrap();
    assert_eq!(out["door_type"], "none");
    assert_eq!(s.project.cabinets[0].doors, 0);
    assert!(s.project.sliding.is_empty());
    assert!(by_name(&build(&s.project).unwrap(), "Door").is_empty());
}

#[test]
fn cabinet_door_type_sliding_creates_the_system() {
    let mut s = door_type_session();
    let out = s
        .execute("cabinet.add", &json!({"width": 1200, "height": 2200, "depth": 600, "material": "Board 18", "door_type": "sliding", "leaves": 2}))
        .unwrap();
    assert_eq!(out["door_type"], "sliding");
    assert_eq!(out["sliding"]["leaves"], 2);
    assert_eq!(out["sliding"]["tracks"], 2);
    assert_eq!(s.project.cabinets[0].doors, 0);
    assert_eq!(s.project.sliding.len(), 1);
    assert_eq!(s.project.sliding[0].n, 2);
    let parts = build(&s.project).unwrap();
    assert!(
        by_name(&parts, "Door").is_empty(),
        "a sliding cabinet has no hinged fronts"
    );
    assert_eq!(parts.iter().filter(|p| p.kind == Kind::Sliding).count(), 2);
    let hardware = sliding::models(&s.project);
    assert!(
        hardware
            .iter()
            .any(|(f, _)| f.name == crate::i18n::t("Sliding top track"))
    );
    assert!(
        hardware
            .iter()
            .any(|(f, _)| f.name == crate::i18n::t("Sliding bottom guide"))
    );
}

#[test]
fn cabinet_door_type_sliding_three_leaves() {
    let mut s = door_type_session();
    let out = s
        .execute("cabinet.add", &json!({"width": 1200, "height": 2200, "depth": 600, "material": "Board 18", "door_type": "sliding", "leaves": 3}))
        .unwrap();
    assert_eq!(out["sliding"]["leaves"], 3);
    assert_eq!(s.project.sliding[0].n, 3);
    assert_eq!(
        build(&s.project)
            .unwrap()
            .iter()
            .filter(|p| p.kind == Kind::Sliding)
            .count(),
        3
    );
}

#[test]
fn cabinet_door_type_rejects_other_values() {
    let mut s = door_type_session();
    let before = s.project.clone();
    assert!(s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board 18", "door_type": "folding"})).is_err());
    assert!(s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board 18", "door_type": "sliding", "leaves": 1})).is_err());
    assert!(s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board 18", "door_type": "sliding", "leaves": 4})).is_err());
    assert_eq!(s.project, before);
}

#[test]
fn wardrobe_parts_and_sizes() {
    let s = wardrobe();
    let parts = build(&s.project).unwrap();
    // 2 side panels, bottom, top, plinth, partition, 2 shelves, back panel, 2 doors.
    assert_eq!(parts.len(), 11);
    let side = by_name(&parts, "Left side")[0];
    assert_eq!(side.panel.size, (600.0, 2000.0));
    // A 0.4 mm edge banding does not trim the blank; only 2 mm banding does.
    assert_eq!(side.panel.cut_size(), (2000.0, 600.0));
    assert_eq!(by_name(&parts, "Bottom")[0].panel.size, (768.0, 600.0));
    assert_eq!(
        by_name(&parts, "Partition")[0].panel.size,
        (600.0, 2000.0 - 80.0 - 32.0)
    );
    let shelves = by_name(&parts, "Shelf");
    // Sections: 16..392 (376 mm) and 408..784 (376 mm).
    assert_eq!(shelves[0].panel.size.0, 376.0);
    assert_eq!(shelves[1].origin[0], 408.0);
    let doors = by_name(&parts, "Door");
    assert_eq!(doors.len(), 2);
    assert_eq!(doors[0].panel.size, (397.0, 1916.0));
    assert_eq!(doors[0].panel.edges.len(), 4);
    assert_eq!(by_name(&parts, "Back panel")[0].panel.thickness, 3.0);
    assert_eq!(parts[0].panel.pos, "1");
}

#[test]
fn invalid_changes_are_rejected_and_project_stays_valid() {
    let mut s = wardrobe();
    let before = s.project.clone();
    assert!(
        s.execute("shelf.add", &json!({"cabinet": 1, "height": 5000}))
            .is_err()
    );
    assert!(
        s.execute("partition.add", &json!({"cabinet": 1, "x": 790}))
            .is_err()
    );
    assert!(
        s.execute("cabinet.set", &json!({"id": 1, "material": "no such"}))
            .is_err()
    );
    assert!(
        s.execute("cabinet.set", &json!({"id": 1, "width": 20}))
            .is_err()
    );
    assert!(
        s.execute(
            "shelf.add",
            &json!({"cabinet": 1, "height": 100, "section": 7})
        )
        .is_err()
    );
    assert!(s.execute("bogus", &json!({})).is_err());
    assert_eq!(s.project, before);
}

#[test]
fn set_undo_redo() {
    let mut s = wardrobe();
    s.execute("cabinet.set", &json!({"id": 1, "width": 1000, "doors": 3}))
        .unwrap();
    assert_eq!(by_name(&build(&s.project).unwrap(), "Door").len(), 3);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.project.cabinets[0].width, 800.0);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(s.project.cabinets[0].width, 1000.0);
    assert!(s.execute("redo", &json!({})).is_err());
}

#[test]
fn drawers_countertop_and_wall_module() {
    let mut s = wardrobe();
    s.execute("cabinet.add", &json!({"name": "Desk with drawers", "width": 600, "height": 820, "depth": 560,
        "material": "Chipboard White 16", "edge": "PVC 0.4 white", "plinth": 100, "back": "HDF 3", "drawers": [140, 280, 280]})).unwrap();
    let parts = build(&s.project).unwrap();
    let mine: Vec<&Part> = parts.iter().filter(|p| p.owner == 2).collect();
    let count = |n: &str| mine.iter().filter(|p| p.panel.name == n).count();
    assert_eq!(
        (
            count("Drawer front"),
            count("Drawer side"),
            count("Drawer bottom")
        ),
        (3, 6, 3)
    );
    // Box: 600 − 2·16 − 2·13 = 542 wide, drawer runners 550 (depth 560 → multiple of 50); the bottom
    // is cut to the inner size and sits inside the four walls, in the box material.
    let bottom = mine
        .iter()
        .find(|p| p.panel.name == "Drawer bottom")
        .unwrap();
    assert_eq!(bottom.panel.size, (510.0, 518.0));
    assert_eq!(bottom.panel.thickness, 16.0);
    let side = mine.iter().find(|p| p.panel.name == "Drawer side").unwrap();
    assert_eq!(side.panel.size, (550.0, 100.0));
    // Fronts don't extend beyond the cabinet: 100 + 2 + 140+2 + 280+2 + 280+2 = 808 ≤ 820.
    let top = mine
        .iter()
        .filter(|p| p.kind == Kind::Drawer)
        .map(|p| p.origin[1] + p.size[1])
        .fold(0.0, f64::max);
    assert!(top <= 820.0, "{top}");
    // Drawers that are too tall and a shelf in the drawer zone are rejected.
    assert!(
        s.execute("cabinet.set", &json!({"id": 2, "drawers": [400, 400]}))
            .is_err()
    );
    assert!(
        s.execute("shelf.add", &json!({"cabinet": 2, "height": 100}))
            .is_err()
    );
    // Drawers in the right section of a cabinet with a partition: box as wide as the section.
    s.execute("cabinet.add", &json!({"name": "Base unit", "width": 1000, "height": 820, "depth": 560, "material": "Chipboard White 16",
        "partitions": [392], "drawers": [200, 200], "drawer_section": 1, "doors": 0})).unwrap();
    let parts = build(&s.project).unwrap();
    let tumba: Vec<&Part> = parts.iter().filter(|p| p.owner == 3).collect();
    let bottom = tumba
        .iter()
        .find(|p| p.panel.name == "Drawer bottom")
        .unwrap();
    // Section 408…984 (576 mm) − 2·13 = 550; the bottom sits inside the walls (550 − 2·16 = 518),
    // at the partition + 13 + 16.
    assert_eq!((bottom.panel.size.0, bottom.origin[0]), (518.0, 437.0));
    let facade = tumba.iter().find(|p| p.kind == Kind::Drawer).unwrap();
    // From the partition middle (400) to the right edge (1000), minus gaps of 2.
    assert_eq!((facade.origin[0], facade.size[0]), (402.0, 596.0));
    assert!(
        s.execute("cabinet.set", &json!({"id": 3, "drawer_section": 5}))
            .is_err()
    );
    s.execute("cabinet.remove", &json!({"id": 3})).unwrap();

    s.execute(
        "countertop.add",
        &json!({"material": "Chipboard White 16", "length": 1400, "depth": 600,
        "position": [0, 2000, 0], "edge": "PVC 0.4 white"}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"name": "Wall unit", "width": 600, "height": 720, "depth": 300,
        "material": "Chipboard White 16", "doors": 1, "position": [0, 1400, 300]}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let ct = parts.iter().find(|p| p.panel.name == "Countertop").unwrap();
    assert_eq!((ct.panel.size, ct.origin[1]), ((1400.0, 600.0), 2000.0));
    // Ids are shared by all objects: cabinets 1 and 2, countertop 3, wall cabinet 4.
    let wall = parts
        .iter()
        .filter(|p| p.owner == 4)
        .map(|p| p.origin[1])
        .fold(f64::MAX, f64::min);
    assert_eq!(wall, 1400.0);
    assert!(
        s.execute("countertop.set", &json!({"id": 3, "length": -5}))
            .is_err()
    );
}

#[test]
fn iso_view_shows_three_faces_per_box() {
    let parts = build(&wardrobe().project).unwrap();
    let faces = iso_view(&parts, true);
    // From front-right-top, the front, right face and top of every part are visible.
    assert_eq!(faces.len(), parts.len() * 3);
    assert_eq!(iso_view(&parts, false).len(), (parts.len() - 2) * 3);
}

#[test]
fn corner_module() {
    let mut s = wardrobe();
    let id = s.execute("corner.add", &json!({"width_x": 1000, "width_z": 900, "height": 820, "depth": 560, "material": "Chipboard White 16",
        "edge": "PVC 0.4 white", "plinth": 100, "back": "HDF 3", "shelves": [300], "doors": true, "position": [3000, 0, 0]})).unwrap()["id"].clone();
    let parts: Vec<Part> = build(&s.project)
        .unwrap()
        .into_iter()
        .filter(|p| p.origin[0] >= 2990.0 || p.panel.name.contains("Corner"))
        .collect();
    let bottom = parts
        .iter()
        .find(|p| p.panel.name == "Corner bottom")
        .unwrap();
    // L-contour of 6 segments: a shaped part (BOARDFIG), front edge banding on the two inner sides.
    assert_eq!(bottom.panel.segs.len(), 6);
    assert!(!bottom.panel.is_rect());
    assert_eq!(bottom.panel.size, (984.0, 884.0));
    assert_eq!(
        bottom
            .panel
            .edges
            .iter()
            .map(|e| e.segment)
            .collect::<Vec<_>>(),
        vec![3, 4]
    );
    assert_eq!(parts.iter().filter(|p| p.kind == Kind::Door).count(), 2);
    assert_eq!(parts.iter().filter(|p| p.kind == Kind::Back).count(), 2);
    // Doors don't intersect in the inner corner.
    let doors: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    let overlap = (0..3).all(|k| {
        doors[0].origin[k] < doors[1].origin[k] + doors[1].size[k]
            && doors[1].origin[k] < doors[0].origin[k] + doors[0].size[k]
    });
    assert!(!overlap, "doors overlap");
    assert!(
        s.execute("corner.set", &json!({"id": id, "width_x": 600}))
            .is_err(),
        "wing shorter than the depth"
    );
    let xml = crate::raskroy::project_string(
        "t",
        &parts.iter().map(|p| p.panel.clone()).collect::<Vec<_>>(),
        |_| (2800.0, 2070.0),
    );
    assert_eq!(xml.matches("<BOARDFIG>").count(), 3, "bottom, top, shelf");
    s.execute("corner.remove", &json!({"id": id})).unwrap();
    assert!(s.project.corners.is_empty());
}

/// The corner unit follows the manufacturing method and the front options: open carcass with rear rails on
/// both wings, gola profile on both wings (doors cut at the top) or handles instead, and style.
#[test]
fn corner_follows_the_method_open_carcass_and_gola() {
    let mut s = wardrobe();
    s.project.methods.push(Method {
        name: "Gola 25 abierto".into(),
        gola: Some(Gola {
            strip: 70.0,
            lip: 10.0,
            setback: 30.0,
            gap: 25.0,
        }),
        carcass: CarcassRule {
            top: false,
            back: false,
            rear_rail: 70.0,
        },
        ..Default::default()
    });
    let id = s
        .execute(
            "corner.add",
            &json!({
                "width_x": 900, "width_z": 900, "height": 880, "depth": 560,
                "material": "Chipboard White 16", "edge": "PVC 0.4 white",
                "plinth": 80, "back": "HDF 3", "doors": true,
                "door_material": "Chipboard White 16", "gola": true,
                "method": "Gola 25 abierto", "position": [3000, 0, 0]
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c = s.project.corners.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.method.as_deref(), Some("Gola 25 abierto"));
    assert!(c.gola);
    assert!(
        s.project
            .methods
            .iter()
            .any(|m| m.name == "Gola 25 abierto"),
        "the method is copied into the project"
    );
    let parts: Vec<Part> = build(&s.project)
        .unwrap()
        .into_iter()
        .filter(|p| p.owner == id)
        .collect();
    assert!(
        parts.iter().all(|p| p.panel.name != "Corner top"),
        "no top panel in an open carcass"
    );
    assert!(
        parts.iter().all(|p| p.kind != Kind::Back),
        "no back panels in an open carcass"
    );
    let rails: Vec<&Part> = parts
        .iter()
        .filter(|p| p.panel.name == "Back rail")
        .collect();
    assert_eq!(rails.len(), 4, "two rear rails on each wing");
    let doors: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    assert_eq!(doors.len(), 2);
    for door in &doors {
        assert!(
            (door.origin[1] + door.size[1] - 820.0).abs() < 1e-9,
            "door cut for the gola: {:?} {:?}",
            door.origin,
            door.size
        );
    }
    let gola: Vec<&Part> = parts.iter().filter(|p| p.panel.name == "Gola").collect();
    assert_eq!(gola.len(), 4, "profile strips on both wings");
    let handle_kind = crate::i18n::t("Handle");
    assert!(
        crate::design::furniture(&s.project)
            .iter()
            .all(|(f, _)| f.kind != handle_kind),
        "the gola replaces the handles"
    );
    // Without the gola the doors take the full height and the bar handles appear on both doors.
    s.execute(
        "corner.set",
        &json!({"id": id, "gola": false, "handle": "bar", "handle_length": 200}),
    )
    .unwrap();
    let parts: Vec<Part> = build(&s.project)
        .unwrap()
        .into_iter()
        .filter(|p| p.owner == id)
        .collect();
    assert!(parts.iter().all(|p| p.panel.name != "Gola"));
    let doors: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    for door in &doors {
        assert!(
            (door.origin[1] + door.size[1] - 878.0).abs() < 1e-9,
            "plain door to the top gap: {:?} {:?}",
            door.origin,
            door.size
        );
    }
    let handles = crate::design::furniture(&s.project)
        .into_iter()
        .filter(|(f, _)| f.kind == handle_kind)
        .count();
    assert_eq!(handles, 2, "a handle on each door");
    // A method missing from the project is refused, like on a cabinet.
    assert!(
        s.execute("corner.set", &json!({"id": id, "method": "Nope"}))
            .is_err()
    );
}

/// A cabinet can give its door leaves their own edge banding; without it they keep the cabinet edge.
#[test]
fn door_edge_overrides_the_cabinet_edge_on_door_leaves() {
    let mut s = door_type_session();
    s.execute(
        "edge.add",
        &json!({"name": "Canto cuerpo", "thickness": 0.4, "width": 19}),
    )
    .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "Canto puerta", "thickness": 2, "width": 23}),
    )
    .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 720, "depth": 560, "material": "Board 18",
                "edge": "Canto cuerpo", "door_edge": "Canto puerta", "doors": 2
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let side = by_name(&parts, "Left side")[0];
    assert!(
        side.panel
            .edges
            .iter()
            .all(|e| e.material.contains("Canto cuerpo")),
        "the carcass keeps the cabinet edge: {:?}",
        side.panel.edges
    );
    let door = parts
        .iter()
        .find(|p| p.owner == id && p.kind == Kind::Door)
        .unwrap();
    assert!(
        !door.panel.edges.is_empty()
            && door
                .panel
                .edges
                .iter()
                .all(|e| e.material.contains("Canto puerta") && e.thickness == 2.0),
        "the door leaf uses door_edge: {:?}",
        door.panel.edges
    );
    // The 2 mm banding trims the door blank on all four sides: 716 × 297 finished → 712 × 293 cut.
    let (length, width) = door.panel.cut_size();
    assert!(
        (length - (716.0 - 4.0)).abs() < 1e-9 && (width - (297.0 - 4.0)).abs() < 1e-9,
        "cut size {length}×{width}"
    );
    // Clearing door_edge falls back to the cabinet edge banding.
    s.execute("cabinet.set", &json!({"id": id, "door_edge": null}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let door = parts
        .iter()
        .find(|p| p.owner == id && p.kind == Kind::Door)
        .unwrap();
    assert!(
        door.panel
            .edges
            .iter()
            .all(|e| e.material.contains("Canto cuerpo")),
        "{:?}",
        door.panel.edges
    );
}

/// Every generator part has an exact position: axes exactly 0/±1, the bounding box from the position matches
/// the given one, thickness points across the part plane.
#[test]
fn generated_parts_have_exact_frames() {
    let mut s = wardrobe();
    s.execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 560, "material": "Chipboard White 16",
        "edge": "PVC 0.4 white", "plinth": 100, "back": "HDF 3", "drawers": [140, 280, 280], "position": [1000, 0, 0]})).unwrap();
    s.execute("corner.add", &json!({"width_x": 1000, "width_z": 900, "height": 820, "depth": 560, "material": "Chipboard White 16",
        "plinth": 100, "back": "HDF 3", "shelves": [300], "doors": true, "position": [3000, 0, 0]})).unwrap();
    s.execute("countertop.add", &json!({"material": "Chipboard White 16", "length": 1400, "depth": 600, "position": [0, 2000, 0]})).unwrap();
    let parts = build(&s.project).unwrap();
    assert!(parts.len() > 40);
    for p in &parts {
        let f = p.panel.frame.unwrap();
        f.check().unwrap();
        assert!(
            f.x.iter()
                .chain(&f.y)
                .chain(&f.z)
                .all(|v| [0.0, 1.0, -1.0].contains(v)),
            "{}: {f:?}",
            p.panel.name
        );
        let thick_axis = (0..3).find(|&k| f.z[k] != 0.0).unwrap();
        assert_eq!(p.size[thick_axis], p.panel.thickness, "{}", p.panel.name);
    }
    let shelf = by_name(&parts, "Shelf")[0];
    // Horizontal: contour X → X, Y → +Z (front edge towards the viewer), thickness down from the top face.
    let f = shelf.panel.frame.unwrap();
    assert_eq!(
        (f.x, f.y, f.z),
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0])
    );
    assert_eq!(f.origin, [16.0, 80.0 + 16.0 + 400.0 + 16.0, -600.0]);
}

#[test]
fn free_panels_in_three_planes_and_blocks() {
    let mut s = wardrobe();
    let add = |s: &mut Session, plane: &str, size: [f64; 2], pos: [f64; 3]| {
        s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": plane, "size": size, "position": pos})).unwrap()["id"].as_u64().unwrap() as u32
    };
    let v = add(&mut s, "vertical", [500.0, 700.0], [2000.0, 0.0, 0.0]);
    let h = add(&mut s, "horizontal", [600.0, 500.0], [2016.0, 300.0, 0.0]);
    let fr = add(&mut s, "front", [600.0, 700.0], [2016.0, 0.0, 500.0]);
    let parts = build(&s.project).unwrap();
    let get = |id: u32| parts.iter().find(|p| p.owner == id).unwrap();
    assert_eq!(
        (get(v).origin, get(v).size),
        ([2000.0, 0.0, 0.0], [16.0, 700.0, 500.0])
    );
    assert_eq!(
        (get(h).origin, get(h).size),
        ([2016.0, 300.0, 0.0], [600.0, 16.0, 500.0])
    );
    assert_eq!(
        (get(fr).origin, get(fr).size),
        ([2016.0, 0.0, 500.0], [600.0, 700.0, 16.0])
    );
    assert_eq!(
        get(v).panel.name,
        crate::i18n::t("Partition"),
        "the added piece has a meaningful furniture name"
    );
    assert_eq!(get(h).panel.name, crate::i18n::t("Shelf"));
    assert!(
        s.execute(
            "panel.add",
            &json!({"material": "Chipboard White 16", "plane": "front", "size": [0, 10]})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "panel.add",
            &json!({"material": "none", "plane": "front", "size": [10, 10]})
        )
        .is_err()
    );

    // Block with a panel inside: the block position shifts the panel; deleting the block removes all its contents.
    s.project.objects.push(Object::Block(Block {
        id: 100,
        name: "Block".into(),
        frame: Frame::IDENTITY,
        children: Vec::new(),
    }));
    let inner = s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "front", "size": [100, 100], "block": 100})).unwrap()["id"].as_u64().unwrap();
    s.execute("block.set", &json!({"id": 100, "name": "Base unit", "frame": {"origin": [0, 0, 1000], "x": [1, 0, 0], "y": [0, 1, 0], "z": [0, 0, 1]}})).unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(
        parts
            .iter()
            .find(|p| p.panel.name == format!("Front {inner}"))
            .unwrap()
            .origin,
        [0.0, 0.0, 1000.0]
    );
    assert!(s.execute("block.set", &json!({"id": 100, "frame": {"origin": [0, 0, 0], "x": [1, 0, 0], "y": [1, 0, 0], "z": [0, 0, 1]}})).is_err(), "axes are not perpendicular");
    assert!(
        s.execute("panel.remove", &json!({"id": 100})).is_err(),
        "this is a block, not a part"
    );
    s.execute("block.remove", &json!({"id": 100})).unwrap();
    assert_eq!(s.project.panels().len(), 3);
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
}

#[test]
fn explode_keeps_parts_exactly() {
    let mut s = wardrobe();
    let before = build(&s.project).unwrap();
    s.execute("cabinet.explode", &json!({"id": 1})).unwrap();
    assert!(s.project.cabinets.is_empty());
    let after = build(&s.project).unwrap();
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(
            (&a.panel, a.kind, a.origin, a.size, a.owner),
            (&b.panel, b.kind, b.origin, b.size, b.owner)
        );
    }
    // Now the part is edited on its own.
    let side = s
        .project
        .panels()
        .iter()
        .find(|p| p.name == "Left side")
        .unwrap()
        .id;
    s.execute("panel.set", &json!({"id": side, "material": "HDF 3"}))
        .unwrap();
    assert!(s.execute("cabinet.explode", &json!({"id": 1})).is_err());
}

#[test]
fn old_format_loads_without_free_panels() {
    let v1 = r#"{"format":"basis-craft/1","name":"Old","materials":[],"cabinets":[]}"#;
    assert_eq!(Project::load(v1).unwrap().format, FORMAT);
    let v1_panels = r#"{"format":"basis-craft/1","name":"Old","panels":[{"id":1}]}"#;
    assert!(
        Project::load(v1_panels)
            .unwrap_err()
            .contains("import the model again")
    );
    // A project saved under the old name basis-craft.
    let old_name = r#"{"format":"basis-craft/2","name":"Old","materials":[]}"#;
    assert_eq!(Project::load(old_name).unwrap().format, FORMAT);
    assert!(is_project_file(std::path::Path::new("wardrobe.DCRAFT")));
    assert!(!is_project_file(std::path::Path::new("wardrobe.b3d")));
}

#[test]
fn save_load_roundtrip() {
    let s = wardrobe();
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    assert!(Project::load(r#"{"format":"x","name":"a"}"#).is_err());
}

#[test]
fn reports_work_on_own_model() {
    let parts = build(&wardrobe().project).unwrap();
    let panels: Vec<Panel> = parts.into_iter().map(|p| p.panel).collect();
    let rows = crate::panel::materials(&panels, |_| 1.0);
    let ldsp = rows
        .iter()
        .find(|r| r.material.starts_with("Chipboard"))
        .unwrap();
    assert!(ldsp.qty > 4.0 && ldsp.qty < 8.0, "{}", ldsp.qty);
    let xml = crate::raskroy::project_string("Wardrobe", &panels, |_| (2800.0, 2070.0));
    assert_eq!(xml.matches("<BOARDSMP>").count(), 11);
}

/// Panel into an opening: shelf between a side panel and a partition, upright between bottom and top, front insert.
#[test]
fn panel_fill_takes_the_opening() {
    let mut s = wardrobe();
    // Left section of the wardrobe: from the side panel (16) to the partition (392), depth 0…600.
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let shelf = id(s.execute("panel.fill", &json!({"material": "Chipboard White 16", "plane": "horizontal", "at": [200, 1500], "gaps": [0, 0, 0, 20]})).unwrap());
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == shelf).unwrap();
    assert_eq!(
        (p.origin, p.size),
        ([16.0, 1500.0, -600.0], [376.0, 16.0, 580.0])
    );
    // Upright in the right section between the shelf (800 above the bottom → top 80+16+800+16 = 912) and the top (2000−16).
    let post = id(s
        .execute(
            "panel.fill",
            &json!({"material": "Chipboard White 16", "plane": "vertical", "at": [600, 1500]}),
        )
        .unwrap());
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == post).unwrap();
    assert_eq!(
        (p.origin, p.size),
        ([600.0, 912.0, -600.0], [16.0, 1984.0 - 912.0, 600.0])
    );
    // Front panel in the left section: between the bottom (top at 96) and the wardrobe shelf at 400 (bottom at 496), 2 mm gaps.
    let front = id(s.execute("panel.fill", &json!({"material": "Chipboard White 16", "plane": "front", "at": [200, 300], "gaps": [2, 2, 2, 2]})).unwrap());
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == front).unwrap();
    assert_eq!(
        (p.origin, p.size),
        ([18.0, 98.0, -16.0], [372.0, 396.0, 16.0])
    );
    // No opening outside the wardrobe.
    assert!(
        s.execute(
            "panel.fill",
            &json!({"material": "Chipboard White 16", "plane": "horizontal", "at": [5000, 500]})
        )
        .is_err()
    );
}

/// An open-top cabinet (top panel deleted by exploding without it) still bounds its opening:
/// a front panel fills the space between the sides up to the cabinet top.
#[test]
fn front_panel_fits_an_open_top_cabinet() {
    let mut s = Session::new(Project::new("Open"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board"}),
    )
    .unwrap();
    s.execute("cabinet.explode", &json!({"id": 1, "skip": ["top"]}))
        .unwrap();
    // An exact position measured from the cabinet corner still works in the exploded block.
    let vid = s
        .execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "vertical", "at": [300.0, 400.0],
                "coordinate": 50.0, "reference": "cabinet", "unit": "percent"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let v = parts.iter().find(|p| p.id == vid).unwrap();
    assert!((v.origin[0] - 291.0).abs() < 1e-6, "{:?}", v.origin);
    assert!((v.origin[1] - 18.0).abs() < 1e-6, "{:?}", v.origin);
    assert!((v.size[1] - 782.0).abs() < 1e-6, "{:?}", v.size);

    let id = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "front", "at": [300.0, 700.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == id).unwrap();
    assert_eq!(p.size, [564.0, 782.0, 18.0]);
    assert!((p.origin[0] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.origin[1] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.origin[2] + 18.0).abs() < 1e-6, "{:?}", p.origin);

    // Two separate cabinets with a gap still do not form an opening between them.
    let mut other = Session::new(Project::new("Apart"));
    other
        .execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    for x in [0.0, 700.0] {
        other
            .execute(
                "cabinet.add",
                &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [x, 0.0, 0.0]}),
            )
            .unwrap();
    }
    assert!(
        other
            .execute(
                "panel.fill",
                &json!({"material": "Board", "plane": "front", "at": [650.0, 400.0]}),
            )
            .is_err(),
        "no opening between separate cabinets"
    );
}

/// Panels inserted into an exploded cabinet block stay inside the block's tree.
#[test]
fn panels_filled_in_an_exploded_block_join_its_tree() {
    let mut s = Session::new(Project::new("Open"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board"}),
    )
    .unwrap();
    s.execute("cabinet.explode", &json!({"id": 1, "skip": ["top"]}))
        .unwrap();
    let id = s
        .execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "vertical", "at": [300.0, 400.0],
                "coordinate": 50.0, "reference": "cabinet", "unit": "percent", "block": 1
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    match s.project.objects.as_slice() {
        [Object::Block(block)] => {
            assert_eq!(block.id, 1);
            assert!(
                block
                    .children
                    .iter()
                    .any(|o| matches!(o, Object::Panel(p) if p.id == id)),
                "the partition is inside the block"
            );
        }
        other => panic!("expected one block, got {}", other.len()),
    }
}

/// Exact placement into an opening: coordinate measured from the cabinet corner or from the
/// opening boundary, plus the opening range and boundary parts used by the ghost.
#[test]
fn fill_exact_position_uses_cabinet_or_opening_reference() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 50.0, 0.0]}),
    )
    .unwrap();
    let cid = s.project.cabinets[0].id;
    let parts = build(&s.project).unwrap();
    let c = &s.project.cabinets[0];
    let frame = fill::CabinetFrame {
        position: c.position,
        width: c.width,
        height: c.height,
    };
    let at = [1300.0, 450.0];
    let (low, high) =
        fill::opening_range(&parts, Plane::Horizontal, at).expect("horizontal opening");
    assert!(
        low > 50.0 && high < 850.0,
        "opening inside the cabinet: {low}–{high}"
    );
    let bounds = fill::boundaries(&parts, Plane::Horizontal, at).expect("boundary parts");
    assert_eq!(bounds.0.size[1] + bounds.0.origin[1], low);
    assert_eq!(bounds.1.origin[1], high);

    // Horizontal: from the cabinet corner and from the opening bottom.
    let from_cabinet = fill::fill_positioned(
        &parts,
        Plane::Horizontal,
        at,
        18.0,
        [0.0; 4],
        Some((300.0, fill::FillReference::Cabinet)),
        Some(frame),
    )
    .unwrap();
    assert!((from_cabinet.position[1] - 350.0).abs() < 1e-6);
    let from_opening = fill::fill_positioned(
        &parts,
        Plane::Horizontal,
        at,
        18.0,
        [0.0; 4],
        Some((100.0, fill::FillReference::Opening)),
        Some(frame),
    )
    .unwrap();
    assert!((from_opening.position[1] - (low + 100.0)).abs() < 1e-6);
    assert!(
        fill::fill_positioned(
            &parts,
            Plane::Horizontal,
            at,
            18.0,
            [0.0; 4],
            Some((0.0, fill::FillReference::Cabinet)),
            Some(frame),
        )
        .unwrap_err()
        .contains("does not fit")
    );

    // Vertical: from the cabinet corner and from the opening left edge.
    let (vlow, vhigh) = fill::opening_range(&parts, Plane::Vertical, at).expect("vertical opening");
    assert!(
        vlow > 1000.0 && vhigh < 1600.0,
        "opening inside the cabinet: {vlow}–{vhigh}"
    );
    let vcab = fill::fill_positioned(
        &parts,
        Plane::Vertical,
        at,
        18.0,
        [0.0; 4],
        Some((250.0, fill::FillReference::Cabinet)),
        Some(frame),
    )
    .unwrap();
    assert!((vcab.position[0] - 1250.0).abs() < 1e-6);
    let vopen = fill::fill_positioned(
        &parts,
        Plane::Vertical,
        at,
        18.0,
        [0.0; 4],
        Some((100.0, fill::FillReference::Opening)),
        Some(frame),
    )
    .unwrap();
    assert!((vopen.position[0] - (vlow + 100.0)).abs() < 1e-6);

    // The same exact placement through the `panel.fill` command, stored in the cabinet.
    let id = s
        .execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "horizontal", "at": at,
                "gaps": [0.0, 0.0, 0.0, 0.0], "cabinet": cid,
                "coordinate": 300.0, "reference": "cabinet"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let placed = parts.iter().find(|p| p.id == id).unwrap();
    assert!(
        (placed.origin[1] - 350.0).abs() < 1e-6,
        "y from cabinet base: {:?}",
        placed.origin
    );
    assert!(
        s.project.panel(id).is_some(),
        "panel hangs from the cabinet"
    );
    assert!(
        s.execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "horizontal", "at": at,
                "cabinet": cid, "coordinate": 5000.0, "reference": "cabinet"
            }),
        )
        .is_err()
    );
    assert!(
        s.execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "horizontal", "at": at,
                "cabinet": cid, "coordinate": 100.0, "reference": "weird"
            }),
        )
        .is_err()
    );
}

/// Several divisions spread evenly in the opening and percentage positions.
#[test]
fn fill_distributes_divisions_and_accepts_percent() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 50.0, 0.0]}),
    )
    .unwrap();
    let cid = s.project.cabinets[0].id;
    let parts = build(&s.project).unwrap();
    let c = &s.project.cabinets[0];
    let frame = fill::CabinetFrame {
        position: c.position,
        width: c.width,
        height: c.height,
    };
    let at = [1300.0, 400.0];
    let (low, high) =
        fill::opening_range(&parts, Plane::Horizontal, at).expect("horizontal opening");

    // Three shelves: four equal clear gaps including the two ends.
    let fills = fill::plan_fills(
        &parts,
        Plane::Horizontal,
        at,
        18.0,
        [0.0; 4],
        None,
        3,
        None,
        Some(frame),
    )
    .unwrap();
    assert_eq!(fills.len(), 3);
    let gap = (high - low - 3.0 * 18.0) / 4.0;
    for (i, f) in fills.iter().enumerate() {
        let expected = low + gap + i as f64 * (18.0 + gap);
        assert!(
            (f.position[1] - expected).abs() < 1e-6,
            "shelf {i}: {:?} expected {expected}",
            f.position
        );
    }
    let ok = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": at, "cabinet": cid, "count": 3}),
        )
        .unwrap();
    let ids: Vec<u32> = ok["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(ids.len(), 3);
    let parts = build(&s.project).unwrap();
    let mut ys: Vec<f64> = parts
        .iter()
        .filter(|p| ids.contains(&p.id))
        .map(|p| p.origin[1])
        .collect();
    ys.sort_by(f64::total_cmp);
    for (i, y) in ys.iter().enumerate() {
        let expected = low + gap + i as f64 * (18.0 + gap);
        assert!(
            (y - expected).abs() < 1e-6,
            "built shelf {i}: {y} ≠ {expected}"
        );
    }

    // Percentage of the opening: 50% centres the shelf in the clear span.
    let mut s2 = Session::new(Project::new("Kitchen"));
    s2.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s2.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 50.0, 0.0]}),
    )
    .unwrap();
    let centered = s2
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": at, "cabinet": cid,
                    "coordinate": 50.0, "reference": "opening", "unit": "percent"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts2 = build(&s2.project).unwrap();
    let p = parts2.iter().find(|p| p.id == centered).unwrap();
    let expected = low + 50.0 / 100.0 * (high - low - 18.0);
    assert!(
        (p.origin[1] - expected).abs() < 1e-6,
        "centred: {:?} ≠ {expected}",
        p.origin
    );
    assert!(
        s2.execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": at, "cabinet": cid,
                    "coordinate": 120.0, "reference": "opening", "unit": "percent"}),
        )
        .is_err()
    );
    assert!(
        s2.execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": at, "cabinet": cid, "count": 99}),
        )
        .is_err()
    );

    // Vertical partitions: two dividers with three equal clear gaps.
    let (vlow, vhigh) = fill::opening_range(&parts, Plane::Vertical, at).expect("vertical opening");
    let vfills = fill::plan_fills(
        &parts,
        Plane::Vertical,
        at,
        18.0,
        [0.0; 4],
        None,
        2,
        None,
        Some(frame),
    )
    .unwrap();
    assert_eq!(vfills.len(), 2);
    let vgap = (vhigh - vlow - 2.0 * 18.0) / 3.0;
    for (i, f) in vfills.iter().enumerate() {
        let expected = vlow + vgap + i as f64 * (18.0 + vgap);
        assert!(
            (f.position[0] - expected).abs() < 1e-6,
            "partition {i}: {:?} expected {expected}",
            f.position
        );
    }
}

/// The edge banding definition decides whether its thickness is deducted from the piece:
/// thin banding can also deduct, 2 mm banding can opt out, and changing it updates existing panels.
#[test]
fn edge_banding_deduct_setting_controls_blank() {
    let mut s = wardrobe();
    let id = s
        .execute(
            "panel.add",
            &json!({"material": "Chipboard White 16", "plane": "horizontal", "size": [600, 400], "position": [2000, 0, 0]}),
        )
        .unwrap()["id"]
        .clone();
    let cut = |s: &Session| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| json!(p.id) == id)
            .unwrap()
            .panel
            .cut_size()
    };
    s.execute(
        "edge.add",
        &json!({"name": "Cinta 0.4", "thickness": 0.4, "width": 19}),
    )
    .unwrap();
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [2], "edge": "Cinta 0.4"}),
    )
    .unwrap();
    assert_eq!(
        cut(&s),
        (600.0, 400.0),
        "legacy default for thin banding: no deduction"
    );
    s.execute("edge.set", &json!({"name": "Cinta 0.4", "deduct": true}))
        .unwrap();
    assert_eq!(cut(&s), (600.0, 399.6), "thin banding now deducts 0.4");
    let back = Project::load(&s.project.save()).unwrap();
    let saved = build(&back)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
        .panel
        .cut_size();
    assert_eq!(saved, (600.0, 399.6), "the setting survives save/load");
    s.execute("edge.set", &json!({"name": "Cinta 0.4", "deduct": false}))
        .unwrap();
    assert_eq!(cut(&s), (600.0, 400.0));

    // Generated cabinet parts read the same setting: a 2 mm banding can opt out.
    let mut g = Session::new(Project::new("Generated"));
    g.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    g.execute(
        "edge.add",
        &json!({"name": "Cinta", "thickness": 0.4, "width": 19, "deduct": true}),
    )
    .unwrap();
    g.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 800, "depth": 550, "material": "Board", "edge": "Cinta", "doors": 1}),
    )
    .unwrap();
    let door_cut = |g: &Session| {
        let parts = build(&g.project).unwrap();
        let door = parts.iter().find(|p| p.kind == Kind::Door).unwrap();
        door.panel.cut_size()
    };
    let with_deduct = door_cut(&g);
    g.execute("edge.set", &json!({"name": "Cinta", "deduct": false}))
        .unwrap();
    let without = door_cut(&g);
    assert!(
        ((without.0 - with_deduct.0) - 0.8).abs() < 1e-6
            && ((without.1 - with_deduct.1) - 0.8).abs() < 1e-6,
        "door blank differs by 0.4 on each of four sides: {with_deduct:?} vs {without:?}"
    );
}

/// Front panel into an opening: depth position from the front or the back, percent, and custom size.
#[test]
fn front_panel_takes_depth_position_and_custom_size() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 50.0, 0.0]}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let at = [1300.0, 400.0];
    let (z0, z1) = fill::depth_range(&parts, at).expect("opening depth");
    assert!(z1 - z0 > 500.0, "depth around the cabinet: {z0}–{z1}");
    let frame = fill::CabinetFrame {
        position: [1000.0, 50.0, 0.0],
        width: 600.0,
        height: 800.0,
    };
    // Default: flush with the front.
    let default = fill::plan_fills(
        &parts,
        Plane::Front,
        at,
        18.0,
        [0.0; 4],
        None,
        1,
        None,
        Some(frame),
    )
    .unwrap();
    assert!((default[0].position[2] - (z1 - 18.0)).abs() < 1e-6);
    // From the front 100 mm: the front face moves 100 mm inwards.
    let from_front = fill::plan_fills(
        &parts,
        Plane::Front,
        at,
        18.0,
        [0.0; 4],
        Some(fill::FillExact {
            value: 100.0,
            reference: fill::FillReference::Front,
            unit: fill::FillUnit::Mm,
        }),
        1,
        None,
        Some(frame),
    )
    .unwrap();
    assert!((from_front[0].position[2] - (z1 - 18.0 - 100.0)).abs() < 1e-6);
    // From the back 50 mm.
    let from_back = fill::plan_fills(
        &parts,
        Plane::Front,
        at,
        18.0,
        [0.0; 4],
        Some(fill::FillExact {
            value: 50.0,
            reference: fill::FillReference::Back,
            unit: fill::FillUnit::Mm,
        }),
        1,
        Some([300.0, 200.0]),
        Some(frame),
    )
    .unwrap();
    assert!((from_back[0].position[2] - (z0 + 50.0)).abs() < 1e-6);
    assert_eq!(from_back[0].size, [300.0, 200.0]);
    // Percent of the depth travel.
    let travel = z1 - z0 - 18.0;
    let half = fill::plan_fills(
        &parts,
        Plane::Front,
        at,
        18.0,
        [0.0; 4],
        Some(fill::FillExact {
            value: 50.0,
            reference: fill::FillReference::Back,
            unit: fill::FillUnit::Percent,
        }),
        1,
        None,
        Some(frame),
    )
    .unwrap();
    assert!((half[0].position[2] - (z0 + 0.5 * travel)).abs() < 1e-6);
    // CLI command with size and depth position hangs from the cabinet.
    let out = s
        .execute(
            "panel.fill",
            &json!({
                "material": "Board", "plane": "front", "at": at, "cabinet": 1,
                "size": [300.0, 200.0], "coordinate": 100.0, "reference": "back"
            }),
        )
        .unwrap();
    let id = out["id"].as_u64().unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let placed = parts.iter().find(|p| p.id == id).unwrap();
    assert!((placed.origin[2] - (z0 + 100.0)).abs() < 1e-6);
    assert_eq!((placed.size[0], placed.size[1]), (300.0, 200.0));
    assert!(s.project.panel(id).is_some());
    assert!(
        s.execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "front", "at": at, "cabinet": 1, "size": [9000.0, 200.0]}),
        )
        .is_err()
    );
}

/// Edge banding on panel edges: applied, trims the blank, removed; errors are clear.
#[test]
fn panel_edges_by_segment() {
    let mut s = wardrobe();
    let id = s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "horizontal", "size": [600, 400], "position": [2000, 0, 0]})).unwrap()["id"].clone();
    let cut = |s: &Session| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| json!(p.id) == id)
            .unwrap()
            .panel
            .cut_size()
    };
    assert_eq!(cut(&s), (600.0, 400.0));
    // Rectangle edges: 0 — bottom, 1 — left, 2 — top, 3 — right.
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [2], "edge": "PVC 0.4 white"}),
    )
    .unwrap();
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [1, 3], "edge": "PVC 0.4 white", "allowance": 1}),
    )
    .unwrap();
    // 0.4 mm banding does not trim; the allowance still adds: 600 + 2·1 × 400.
    let (l, w) = cut(&s);
    assert!(
        (l - 602.0).abs() < 1e-9 && (w - 400.0).abs() < 1e-9,
        "{l} × {w}"
    );
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [1, 2, 3], "edge": null}),
    )
    .unwrap();
    assert_eq!(cut(&s), (600.0, 400.0));
    // A 2 mm edge banding does trim the blank: 400 − 2.
    s.execute(
        "edge.add",
        &json!({"name": "PVC 2", "thickness": 2.0, "width": 19}),
    )
    .unwrap();
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [2], "edge": "PVC 2"}),
    )
    .unwrap();
    assert_eq!(cut(&s), (600.0, 398.0));
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [2], "edge": null}),
    )
    .unwrap();
    assert_eq!(cut(&s), (600.0, 400.0));
    assert!(
        s.execute(
            "panel.edge",
            &json!({"id": id, "segments": [7], "edge": "PVC 0.4 white"})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "panel.edge",
            &json!({"id": id, "segments": [0], "edge": "no such"})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "panel.edge",
            &json!({"id": 1, "segments": [0], "edge": "PVC 0.4 white"})
        )
        .unwrap_err()
        .contains("Explode")
    );
}

/// Contour editing: corner fillet and chamfer, cut-out, resizing; the part doesn't move, errors are rejected.
#[test]
fn contour_editing() {
    let mut s = wardrobe();
    let id = s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "front", "size": [600, 400], "position": [2000, 0, 0]})).unwrap()["id"].clone();
    let part = |s: &Session| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| json!(p.id) == id)
            .unwrap()
    };
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": [0, 1, 2, 3], "edge": "PVC 0.4 white"}),
    )
    .unwrap();
    // R50 fillet at corner (600, 400): same bounding box, 5 edges, the new arc has the same edge banding.
    s.execute(
        "panel.corner",
        &json!({"id": id, "at": [600, 400], "radius": 50}),
    )
    .unwrap();
    let p = part(&s);
    assert_eq!(
        (p.origin, p.size),
        ([2000.0, 0.0, 0.0], [600.0, 400.0, 16.0])
    );
    assert_eq!(p.panel.segs.len(), 5);
    assert!(matches!(p.panel.segs[4], crate::contour::Seg::Arc { c, .. } if c == [550.0, 350.0]));
    assert_eq!(p.panel.edges.len(), 5);
    // 30 chamfer at corner (0, 0) and a round cut-out.
    s.execute(
        "panel.corner",
        &json!({"id": id, "at": [0, 0], "chamfer": 30}),
    )
    .unwrap();
    s.execute(
        "panel.cutout",
        &json!({"id": id, "center": [300, 200], "radius": 40}),
    )
    .unwrap();
    let m = crate::mesh::build(&[part(&s)], |_| false);
    assert!(m.errors.is_empty());
    // Errors: fillet larger than the edge, cut-out outside the panel, broken contour, resizing a shaped panel.
    assert!(
        s.execute(
            "panel.corner",
            &json!({"id": id, "at": [600, 0], "radius": 900})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "panel.cutout",
            &json!({"id": id, "center": [900, 200], "radius": 10})
        )
        .unwrap_err()
        .contains("outside")
    );
    assert!(
        s.execute(
            "panel.contour",
            &json!({"id": id, "segs": [{"Line": {"a": [0, 0], "b": [10, 0]}}]})
        )
        .is_err()
    );
    assert!(
        s.execute("panel.resize", &json!({"id": id, "size": [500, 300]}))
            .is_err()
    );
    // Resizing a rectangular panel: edge banding stays on the same edges.
    let id2 = s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "horizontal", "size": [600, 400], "position": [3000, 0, 0]})).unwrap()["id"].clone();
    s.execute(
        "panel.edge",
        &json!({"id": id2, "segments": [2], "edge": "PVC 0.4 white"}),
    )
    .unwrap();
    s.execute("panel.resize", &json!({"id": id2, "size": [800, 450]}))
        .unwrap();
    let p = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| json!(p.id) == id2)
        .unwrap();
    assert_eq!(p.panel.size, (800.0, 450.0));
    assert_eq!(p.panel.cut_size(), (800.0, 450.0));
    // Whole contour: a triangle offset from (0, 0) is normalized, the axes origin moves.
    s.execute("panel.contour", &json!({"id": id2, "segs": [
        {"Line": {"a": [10, 10], "b": [110, 10]}}, {"Line": {"a": [110, 10], "b": [10, 60]}}, {"Line": {"a": [10, 60], "b": [10, 10]}}]})).unwrap();
    let p = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| json!(p.id) == id2)
        .unwrap();
    assert_eq!(p.panel.size, (100.0, 50.0));
    assert_eq!(p.origin, [3010.0, 0.0, 10.0]);
}

/// Object actions: move, exact 90° rotation, mirror with copy, array, block, delete.
#[test]
fn object_actions() {
    let mut s = wardrobe();
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let p1 = id(s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "front", "size": [300, 200], "position": [2000, 0, 0]})).unwrap());
    s.execute(
        "panel.corner",
        &json!({"id": p1, "at": [300, 200], "radius": 50}),
    )
    .unwrap();
    let part = |s: &Session, i: u32| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| p.id == i)
            .unwrap()
    };
    s.execute("object.move", &json!({"ids": [1, p1], "d": [100, 0, -50]}))
        .unwrap();
    assert_eq!(s.project.cabinets[0].position, [100.0, 0.0, -50.0]);
    assert_eq!(part(&s, p1).origin, [2100.0, 0.0, -50.0]);
    // 90° rotation about Y: exact axes, rotated bounding box.
    s.execute(
        "object.rotate",
        &json!({"ids": [p1], "axis": "y", "angle": 90, "center": [2100, 0, -50]}),
    )
    .unwrap();
    let f = part(&s, p1).panel.frame.unwrap();
    assert!(
        f.x.iter()
            .chain(&f.y)
            .chain(&f.z)
            .all(|v| [0.0, 1.0, -1.0].contains(v)),
        "{f:?}"
    );
    assert_eq!(part(&s, p1).size, [16.0, 200.0, 300.0]);
    assert!(
        s.execute(
            "object.rotate",
            &json!({"ids": [1], "axis": "y", "angle": 90})
        )
        .unwrap_err()
        .contains("Explode")
    );
    // Mirror copy in the plane x = 3000: same bounding box, mirrored; the fillet is on the other side.
    let before = part(&s, p1);
    let m = s
        .execute(
            "object.mirror",
            &json!({"ids": [p1], "axis": "x", "at": 3000, "copy": true}),
        )
        .unwrap()["ids"][0]
        .as_u64()
        .unwrap() as u32;
    let after = part(&s, m);
    assert_eq!(after.size, before.size);
    assert_eq!(after.origin[0], 6000.0 - before.origin[0] - before.size[0]);
    after.panel.frame.unwrap().check().unwrap();
    assert!(
        crate::mesh::build(std::slice::from_ref(&after), |_| false)
            .errors
            .is_empty()
    );
    // Cut size and edge banding of the mirror copy are the same.
    assert_eq!(after.panel.cut_size(), before.panel.cut_size());
    // Array: 3 copies of the cabinet 800 mm apart.
    let ids = s
        .execute(
            "object.copy",
            &json!({"ids": [1], "d": [800, 0, 0], "count": 3}),
        )
        .unwrap()["ids"]
        .clone();
    assert_eq!(ids.as_array().unwrap().len(), 3);
    assert_eq!(
        s.project.cabinets.last().unwrap().position[0],
        100.0 + 2400.0
    );
    // Block of two panels; exploding puts them back in place.
    let b = id(s
        .execute("block.create", &json!({"ids": [p1, m], "name": "Sides"}))
        .unwrap());
    s.execute("block.set", &json!({"id": b, "frame": {"origin": [0, 100, 0], "x": [1, 0, 0], "y": [0, 1, 0], "z": [0, 0, 1]}})).unwrap();
    let lifted = part(&s, p1).origin;
    // Out of the lifted block to the root and back into it: the part stays where it is.
    s.execute("object.reparent", &json!({"ids": [p1]})).unwrap();
    assert_eq!(part(&s, p1).origin, lifted);
    s.execute("object.reparent", &json!({"ids": [p1], "block": b}))
        .unwrap();
    assert_eq!(part(&s, p1).origin, lifted);
    assert!(
        s.execute("object.reparent", &json!({"ids": [b], "block": b}))
            .is_err()
    );
    // Into the block it is already in: no change, no undo step.
    let before = s.project.clone();
    s.execute("object.reparent", &json!({"ids": [p1], "block": b}))
        .unwrap();
    assert_eq!(s.project, before);
    // A block inside another one, which can't then go into its own child.
    let inner = id(s
        .execute("block.create", &json!({"ids": [m], "name": "Inner"}))
        .unwrap());
    s.execute("object.reparent", &json!({"ids": [inner], "block": b}))
        .unwrap();
    assert!(
        s.execute("object.reparent", &json!({"ids": [b], "block": inner}))
            .unwrap_err()
            .contains("own block")
    );
    s.execute("object.reparent", &json!({"ids": [inner]}))
        .unwrap();
    s.execute("block.explode", &json!({"id": inner})).unwrap();
    assert!(
        s.execute("object.reparent", &json!({"ids": [1], "block": b}))
            .unwrap_err()
            .contains("Explode")
    );
    s.execute("block.explode", &json!({"id": b})).unwrap();
    assert_eq!(part(&s, p1).origin, lifted);
    assert!(s.execute("block.create", &json!({"ids": [1]})).is_err());
    s.execute("object.remove", &json!({"ids": [p1, 1]}))
        .unwrap();
    assert!(s.project.cabinets.iter().all(|c| c.id != 1));
}

/// Cabinet drilling with confirmat screws: holes with exact coordinates on both parts of the joint.
#[test]
fn cabinet_fasteners_drill_exactly() {
    let mut s = wardrobe();
    s.execute(
        "cabinet.set",
        &json!({"id": 1, "fastener": "Confirmat 7x50"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let side = by_name(&parts, "Left side")[0];
    let bottom = by_name(&parts, "Bottom")[0];
    // Joint of the bottom with the left side panel: length 600; on the 32 mm grid 480 apart, centred: 60 and 540 mm.
    // Side panel: through ⌀8 from the outer face (z = 16 in side panel axes) at the height of the bottom's middle (88).
    assert!(
        side.panel.holes.contains(&crate::panel::Hole {
            pos: [60.0, 88.0, 16.0],
            dir: [0.0, 0.0, -1.0],
            diameter: 8.0,
            depth: 16.0
        }),
        "{:?}",
        side.panel.holes
    );
    // Bottom: ⌀5 × 37 into the edge, at mid-thickness.
    assert!(
        bottom.panel.holes.contains(&crate::panel::Hole {
            pos: [0.0, 60.0, 8.0],
            dir: [1.0, 0.0, 0.0],
            diameter: 5.0,
            depth: 37.0
        }),
        "{:?}",
        bottom.panel.holes
    );
    // Shelves sit on shelf supports, 2 on each side.
    let shelf = by_name(&parts, "Shelf")[0];
    assert!(
        shelf.panel.holes.is_empty(),
        "a shelf support is drilled only in the upright"
    );
    // Under the shelf (the top of the ⌀5 hole touches its bottom face), plus spare holes 32 and 64 mm below and above.
    let mut supports: Vec<f64> = side
        .panel
        .holes
        .iter()
        .filter(|h| h.diameter == 5.0 && h.depth == 9.0)
        .map(|h| side.origin[1] + h.pos[1] - (shelf.origin[1] - 2.5))
        .collect();
    supports.sort_by(f64::total_cmp);
    supports.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert_eq!(
        supports,
        [-64.0, -32.0, 0.0, 32.0, 64.0],
        "shelf support heights from the shelf one"
    );
    let hw = hardware(&s.project).unwrap();
    let count = |n: &str| hw.iter().find(|(k, _)| k.starts_with(n)).map_or(0, |r| r.1);
    assert_eq!(count("Shelf support"), 2 * 2 * 2);
    assert!(count("Confirmat") >= 12, "{hw:?}");
    // Drilling appears in the Raskroy XML.
    let panels: Vec<Panel> = parts.iter().map(|p| p.panel.clone()).collect();
    assert!(
        crate::raskroy::project_string("Wardrobe", &panels, |_| (2800.0, 2070.0))
            .contains("<DRILLING>")
    );
    // An unknown fastener is rejected.
    assert!(
        s.execute("cabinet.set", &json!({"id": 1, "fastener": "Nail"}))
            .is_err()
    );
}

/// The 32 mm system: spacing is a multiple of 32 and the points are centred on the joint.
#[test]
fn fasteners_on_the_32_mm_grid() {
    let lib = crate::fasteners::library();
    let confirmat = lib.iter().find(|d| d.name == "Confirmat 7x50").unwrap();
    for len in [300.0, 560.0, 600.0, 1234.0, 2000.0] {
        let ps = crate::fasteners::positions(confirmat, len);
        let gaps: Vec<f64> = ps.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            gaps.iter()
                .all(|g| (g / 32.0).fract().abs() < 1e-9 && *g > 0.0),
            "{len}: {ps:?}"
        );
        assert!(
            (ps[0] - (len - ps[ps.len() - 1])).abs() < 1e-9,
            "{len}: symmetric {ps:?}"
        );
        assert!(
            ps[0] >= confirmat.offset - 1e-9,
            "{len}: not closer to the end than the offset {ps:?}"
        );
    }
    // Two shelves 64 mm apart: their spare holes meet but are drilled once.
    let mut s = wardrobe();
    s.execute(
        "cabinet.set",
        &json!({"id": 1, "fastener": "Confirmat 7x50"}),
    )
    .unwrap();
    s.execute(
        "shelf.add",
        &json!({"cabinet": 1, "height": 464, "section": 0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let side = by_name(&parts, "Left side")[0];
    let mut seen = std::collections::HashSet::new();
    for h in &side.panel.holes {
        assert!(
            seen.insert(format!("{:?}{:?}{}", h.pos, h.dir, h.diameter)),
            "drilled twice: {h:?}"
        );
    }
    let mut huge =
        serde_json::to_value(lib.iter().find(|d| d.name == "Shelf support 5").unwrap()).unwrap();
    huge["rows"] = json!([1_000_000, 0]);
    assert!(
        s.execute("fastener.def", &huge).is_err(),
        "a million spare holes"
    );
    // Without a grid (a custom catalogue from an older project): evenly between the offsets, as before.
    let plain = crate::fasteners::Def {
        grid: 0.0,
        ..confirmat.clone()
    };
    assert_eq!(
        crate::fasteners::positions(&plain, 600.0),
        vec![50.0, 550.0]
    );
}

/// Fasteners between separate panels: the joint is found automatically, no joint — rejected; panels moved apart — a "dangling" fastener.
#[test]
fn fasteners_between_panels() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let side = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap());
    let top = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 684, 0]})).unwrap());
    let far = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 1500, 0]})).unwrap());
    let f = id(s
        .execute(
            "fastener.add",
            &json!({"kind": "Minifix 15 cam", "a": side, "b": top}),
        )
        .unwrap());
    assert!(
        s.execute(
            "fastener.add",
            &json!({"kind": "Confirmat 7x50", "a": side, "b": far})
        )
        .unwrap_err()
        .contains("do not join")
    );
    let parts = build(&s.project).unwrap();
    let get = |i: u32| parts.iter().find(|p| p.id == i).unwrap();
    // Lid: ⌀8×34 in the edge and a ⌀15 cup in the face; upright: ⌀5×13. 2 points each (joint 500: 50 and 450).
    assert_eq!(get(top).panel.holes.len(), 4);
    assert_eq!(get(side).panel.holes.len(), 2);
    assert!(
        get(top)
            .panel
            .holes
            .iter()
            .any(|h| h.diameter == 15.0 && h.depth == 13.0)
    );
    assert_eq!(
        hardware(&s.project).unwrap(),
        vec![("Minifix 15 cam".to_string(), 2)]
    );
    // Moved apart — the fastener "dangles", no holes, analysis detects it.
    s.execute("object.move", &json!({"ids": [top], "d": [100, 0, 0]}))
        .unwrap();
    assert_eq!(hanging_fasteners(&s.project).len(), 1);
    assert!(
        build(&s.project)
            .unwrap()
            .iter()
            .all(|p| p.panel.holes.is_empty())
    );
    s.execute("fastener.remove", &json!({"id": f})).unwrap();
    // Fasteners on all joints: put the lid back — one joint.
    s.execute("object.move", &json!({"ids": [top], "d": [-100, 0, 0]}))
        .unwrap();
    let added = s
        .execute("fastener.auto", &json!({"kind": "Dowel 8x30"}))
        .unwrap()["ids"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(added, 1);
}

/// Each fastener has its own id: otherwise `fastener.remove` removes all with the same id at once.
#[test]
fn fasteners_get_distinct_ids() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap();
    let side = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap());
    let top = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 684, 0]})).unwrap());
    let bottom = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 0, 0]})).unwrap());
    let a = id(s
        .execute(
            "fastener.add",
            &json!({"kind": "Dowel 8x30", "a": side, "b": top}),
        )
        .unwrap());
    let b = id(s
        .execute(
            "fastener.add",
            &json!({"kind": "Dowel 8x30", "a": side, "b": bottom}),
        )
        .unwrap());
    assert_ne!(a, b);
    s.execute("fastener.remove", &json!({"id": a})).unwrap();
    assert_eq!(s.project.fasteners.len(), 1);
}

/// Composite fastener Minifix (cam lock) + dowel: the dowel is 32 mm from the cam lock towards the joint middle; in the estimate — both separately.
#[test]
fn minifix_with_dowel() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let side = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap());
    let top = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 684, 0]})).unwrap());
    s.execute(
        "fastener.add",
        &json!({"kind": "Minifix 15 + dowel 8x30", "a": side, "b": top}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let get = |i: u32| parts.iter().find(|p| p.id == i).unwrap();
    assert_eq!(get(top).panel.holes.len(), 6);
    assert_eq!(get(side).panel.holes.len(), 4);
    let pos = |d: f64, depth: f64| -> Vec<[f64; 3]> {
        get(top)
            .panel
            .holes
            .iter()
            .filter(|h| h.diameter == d && h.depth == depth)
            .map(|h| h.pos)
            .collect()
    };
    let (m, w) = (pos(8.0, 34.0), pos(8.0, 20.0));
    // The axis along the joint is the one along which the cam lock points diverge.
    let k = (0..3).find(|&k| (m[0][k] - m[1][k]).abs() > 1.0).unwrap();
    let sorted = |v: &[[f64; 3]]| {
        let mut a: Vec<f64> = v.iter().map(|p| p[k]).collect();
        a.sort_by(f64::total_cmp);
        a
    };
    let (minifix, dowel) = (sorted(&m), sorted(&w));
    assert_eq!(minifix.len(), 2);
    assert_eq!(dowel.len(), 2);
    // Cam lock points 50 and 450 along the joint, dowels — 82 and 418 (inward).
    let gaps: Vec<f64> = minifix.iter().zip(&dowel).map(|(m, d)| d - m).collect();
    assert_eq!(
        gaps,
        vec![32.0, -32.0],
        "cams {minifix:?}, dowels {dowel:?}"
    );
    assert_eq!(
        hardware(&s.project).unwrap(),
        vec![
            ("Dowel 8x30".to_string(), 2),
            ("Minifix 15 cam".to_string(), 2)
        ]
    );
}

/// The cam lock cup is inside the cabinet: on the bottom from above, on the top from below.
#[test]
fn minifix_cups_face_inside() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let side = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap());
    let top = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 684, 0]})).unwrap());
    let bottom = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 0, 0]})).unwrap());
    for b in [top, bottom] {
        s.execute(
            "fastener.add",
            &json!({"kind": "Minifix 15 cam", "a": side, "b": b}),
        )
        .unwrap();
    }
    let parts = build(&s.project).unwrap();
    // World height of the ⌀15 cup entry.
    let cups = |i: u32| -> Vec<f64> {
        let p = parts.iter().find(|p| p.id == i).unwrap();
        let f = p.panel.frame.unwrap();
        p.panel
            .holes
            .iter()
            .filter(|h| h.diameter == 15.0)
            .map(|h| f.apply(h.pos)[1])
            .collect()
    };
    assert_eq!(cups(top), vec![684.0, 684.0], "top 684…700: cup underneath");
    assert_eq!(cups(bottom), vec![16.0, 16.0], "bottom 0…16: cup on top");
    // Setting: for the top, the cup goes outside, upwards.
    let f = s.project.fasteners.iter().find(|f| f.b == top).unwrap().id;
    s.execute("fastener.set", &json!({"id": f, "outside": true}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == top).unwrap();
    let up: Vec<f64> = p
        .panel
        .holes
        .iter()
        .filter(|h| h.diameter == 15.0)
        .map(|h| p.panel.frame.unwrap().apply(h.pos)[1])
        .collect();
    assert_eq!(up, vec![700.0, 700.0], "cup on the upper face of the top");
}

/// A material and edge banding can be deleted only if they are not used anywhere.
#[test]
fn unused_materials_and_edges_are_removed() {
    let mut s = Session::new(Project::new("Base unit"));
    for m in ["Chipboard 16", "Chipboard 18"] {
        s.execute("material.add", &json!({"name": m, "thickness": 16}))
            .unwrap();
    }
    s.execute("edge.add", &json!({"name": "PVC 2", "thickness": 2}))
        .unwrap();
    s.execute("edge.add", &json!({"name": "PVC 1", "thickness": 1}))
        .unwrap();
    let p = s
        .execute(
            "panel.add",
            &json!({"material": "Chipboard 16", "plane": "front", "size": [400, 600]}),
        )
        .unwrap()["id"]
        .clone();
    s.execute(
        "panel.edge",
        &json!({"id": p, "segments": [0], "edge": "PVC 2"}),
    )
    .unwrap();
    assert!(
        s.execute("material.remove", &json!({"name": "Chipboard 16"}))
            .unwrap_err()
            .contains("is used by parts")
    );
    assert!(
        s.execute("edge.remove", &json!({"name": "PVC 2"}))
            .unwrap_err()
            .contains("is on parts")
    );
    s.execute("material.remove", &json!({"name": "Chipboard 18"}))
        .unwrap();
    s.execute("edge.remove", &json!({"name": "PVC 1"})).unwrap();
    assert_eq!((s.project.materials.len(), s.project.edges.len()), (1, 1));
}

/// Hardware from the library: holes are drilled into the touching panel; in the estimate — by name; detached — analysis detects it.
#[test]
fn furniture_drills_panels() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let side = s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap()["id"].as_u64().unwrap() as u32;
    // Drawer runner: two ⌀4×12 screws to the left (into the upright), the model touches the upright's right face (x = 16).
    let hole = |z: f64| crate::panel::WorldHole {
        pos: [0.0, 10.0, z],
        dir: [-1.0, 0.0, 0.0],
        diameter: 4.0,
        depth: 12.0,
    };
    s.project.objects.push(Object::Furniture(Furniture {
        id: 50,
        name: "Runner".into(),
        kind: "Drawer".into(),
        source: String::new(),
        frame: Frame {
            origin: [16.0, 100.0, 0.0],
            ..Frame::IDENTITY
        },
        holes: vec![hole(37.0), hole(261.0)],
        lo: [0.0; 3],
        hi: [12.0, 45.0, 300.0],
    }));
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == side).unwrap();
    assert_eq!(p.panel.holes.len(), 2);
    // In upright axes: X — depth (project z), Y — height, Z — towards the left face; entry on the right face (z = 0).
    assert!(
        p.panel.holes.iter().any(|h| (h.pos[0] - 37.0).abs() < 1e-9
            && (h.pos[1] - 110.0).abs() < 1e-9
            && h.pos[2].abs() < 1e-9
            && h.depth == 12.0),
        "{:?}",
        p.panel.holes
    );
    assert_eq!(
        hardware(&s.project).unwrap(),
        vec![("Runner".to_string(), 1)]
    );
    assert!(furniture_lost_holes(&s.project).is_empty());
    s.execute("object.move", &json!({"ids": [50], "d": [200, 0, 0]}))
        .unwrap();
    assert_eq!(
        furniture_lost_holes(&s.project),
        vec![("Runner".to_string(), 2)]
    );
    assert!(
        s.execute("object.mirror", &json!({"ids": [50], "axis": "x", "at": 0}))
            .is_err()
    );
    // A real model from the examples is placed by a command.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example/telegram");
    let tandem = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.to_string_lossy().contains("TANDEM") && p.extension().is_some_and(|x| x == "fr3d")
        });
    if let Some(tandem) = tandem {
        let id = s
            .execute(
                "furniture.add",
                &json!({"path": tandem, "position": [1000, 0, 0]}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let f = furniture(&s.project)
            .into_iter()
            .find(|(f, _)| f.id == id)
            .unwrap()
            .0;
        assert!(f.name.contains("TANDEM") && !f.holes.is_empty());
    }
}

/// Doors and drawers in an opening: sizes by mount type, hinges with drilling in the door and upright, drawers with runners.
#[test]
fn doors_and_drawers_in_opening() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("material.add", &json!({"name": "HDF 3", "thickness": 3}))
        .unwrap();
    // Box without doors: uprights 0…16 and 584…600, bottom 0…16, top 704…720, depth 500.
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "doors": 0}),
    )
    .unwrap();
    let block = s
        .execute(
            "door.add",
            &json!({"at": [300, 360], "material": "Chipboard 16", "mount": "overlay"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let door = parts
        .iter()
        .find(|p| p.owner == block && p.kind == Kind::Door)
        .unwrap();
    // Overlay: at the outer faces of the uprights minus a 2 gap.
    assert_eq!(
        (door.origin, door.size),
        ([2.0, 2.0, 0.0], [596.0, 716.0, 16.0])
    );
    // Two hinges: ⌀35 cup in the door 22 mm from the left edge, 100 mm from the bottom and top.
    let cups: Vec<_> = door
        .panel
        .holes
        .iter()
        .filter(|h| h.diameter == 35.0)
        .collect();
    assert_eq!(cups.len(), 2, "{:?}", door.panel.holes);
    let side = parts.iter().find(|p| p.panel.name == "Left side").unwrap();
    // Mounting plates: 4 ⌀2 holes in the left upright, 37 mm from the front edge (z = 463).
    let plate: Vec<_> = side
        .panel
        .holes
        .iter()
        .filter(|h| h.diameter == 2.0)
        .collect();
    assert_eq!(plate.len(), 4, "{:?}", side.panel.holes);
    assert!(
        plate.iter().all(|h| (h.pos[0] - 463.0).abs() < 1e-9),
        "{plate:?}"
    );
    assert!(
        hardware(&s.project)
            .unwrap()
            .contains(&("Overlay hinge with soft close".to_string(), 2))
    );
    assert!(furniture_lost_holes(&s.project).is_empty());
    // Opening closed: a second door and drawers don't fit into it.
    let again = s
        .execute(
            "door.add",
            &json!({"at": [300, 360], "material": "Chipboard 16"}),
        )
        .unwrap_err();
    assert!(again.contains("already has"), "{again}");
    assert!(
        s.execute(
            "drawers.add",
            &json!({"at": [300, 360], "material": "Chipboard 16", "heights": [300]})
        )
        .unwrap_err()
        .contains("already has")
    );
    s.execute("block.remove", &json!({"id": block})).unwrap();
    let block = s.execute("door.add", &json!({"at": [300, 360], "material": "Chipboard 16", "mount": "inset", "double": true})).unwrap()["id"].as_u64().unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let leaves: Vec<_> = parts
        .iter()
        .filter(|p| p.owner == block && p.kind == Kind::Door)
        .collect();
    assert_eq!(leaves.len(), 2);
    assert_eq!(
        (leaves[0].origin, leaves[0].size),
        ([18.0, 18.0, -16.0], [281.0, 684.0, 16.0])
    );
    s.execute("block.remove", &json!({"id": block})).unwrap();
    // Drawers: two fronts, boxes as wide as the opening minus 2·13.
    let block = s.execute("drawers.add", &json!({"at": [300, 360], "material": "Chipboard 16", "heights": [300, 400], "bottom": "HDF 3"})).unwrap()["id"].as_u64().unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let mine: Vec<_> = parts.iter().filter(|p| p.owner == block).collect();
    assert_eq!(mine.iter().filter(|p| p.kind == Kind::Drawer).count(), 2);
    let bottom = mine
        .iter()
        .find(|p| p.panel.name == "Drawer bottom")
        .unwrap();
    assert_eq!(bottom.panel.size, (568.0 - 26.0, 450.0));
    assert!(
        furniture_lost_holes(&s.project).is_empty(),
        "{:?}",
        furniture_lost_holes(&s.project)
    );
    assert!(
        s.execute(
            "drawers.add",
            &json!({"at": [300, 360], "material": "Chipboard 16", "heights": [500, 500]})
        )
        .is_err()
    );
}

/// Drawers into an opening of a cabinet on a plinth with the back in grooves: the bottom box stays above the cabinet
/// bottom (the overlay front reaches below it) and every box stops before the back panel.
#[test]
fn opening_drawers_clear_bottom_and_grooved_back() {
    let mut s = wardrobe();
    let id = s.execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 560, "material": "Chipboard White 16", "plinth": 100,
        "back": "HDF 3", "back_groove": {}, "position": [1000, 0, 0]})).unwrap()["id"].as_u64().unwrap() as u32;
    let block = s
        .execute(
            "drawers.add",
            &json!({"at": [1300, 470], "material": "Chipboard White 16", "heights": [0, 0, 0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let back = parts
        .iter()
        .find(|p| p.owner == id && p.kind == Kind::Back)
        .unwrap();
    let floor = parts
        .iter()
        .find(|p| p.owner == id && p.panel.name == "Bottom")
        .map(|p| p.origin[1] + p.size[1])
        .unwrap();
    for p in parts
        .iter()
        .filter(|p| p.owner == block && p.kind == Kind::Body)
    {
        assert!(
            p.origin[2] >= back.origin[2] + back.size[2],
            "{} at z {}",
            p.panel.name,
            p.origin[2]
        );
        assert!(
            p.origin[1] >= floor,
            "{} at y {}",
            p.panel.name,
            p.origin[1]
        );
    }
    let problems = analysis::analyze(&s.project).unwrap();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// A plinth on legs: no plinth board, the side panels stand on the legs, 4 legs (6 on a wide cabinet) under the bottom.
#[test]
fn cabinet_on_legs() {
    let mut s = wardrobe();
    let narrow = s.execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 560, "material": "Chipboard White 16", "plinth": 100,
        "legs": true, "position": [1000, 0, 0]})).unwrap()["id"].as_u64().unwrap() as u32;
    s.execute("cabinet.add", &json!({"width": 1200, "height": 820, "depth": 560, "material": "Chipboard White 16", "plinth": 100,
        "legs": true, "position": [1600, 0, 0]})).unwrap();
    let parts = build(&s.project).unwrap();
    let mine: Vec<_> = parts.iter().filter(|p| p.owner == narrow).collect();
    assert!(mine.iter().all(|p| p.panel.name != "Plinth"));
    let side = mine.iter().find(|p| p.panel.name == "Left side").unwrap();
    assert_eq!((side.origin[1], side.size[1]), (100.0, 720.0));
    let legs: Vec<_> = furniture(&s.project)
        .into_iter()
        .filter(|(f, _)| f.name == "Adjustable leg 100 mm")
        .collect();
    assert_eq!(legs.len(), 10);
    assert_eq!(
        legs.iter()
            .filter(|(f, _)| f.id == narrow)
            .map(|(_, fr)| fr.origin)
            .collect::<Vec<_>>(),
        [
            [1050.0, 0.0, -510.0],
            [1050.0, 0.0, -50.0],
            [1550.0, 0.0, -510.0],
            [1550.0, 0.0, -50.0]
        ]
    );
    assert!(
        hardware(&s.project)
            .unwrap()
            .contains(&("Adjustable leg 100 mm".to_string(), 10))
    );
    let problems = analysis::analyze(&s.project).unwrap();
    assert!(problems.is_empty(), "{problems:#?}");
    // Exploded, the cabinet keeps its legs as hardware of the block, in the same places.
    let before = furniture(&s.project);
    s.execute("cabinet.explode", &json!({"id": narrow}))
        .unwrap();
    let after = furniture(&s.project);
    assert_eq!(
        after.len(),
        before.len(),
        "{:?}",
        after
            .iter()
            .map(|(f, _)| f.name.clone())
            .collect::<Vec<_>>()
    );
    let at = |l: &[(Furniture, Frame)]| {
        let mut v: Vec<[f64; 3]> = l.iter().map(|(_, fr)| fr.origin).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v
    };
    assert_eq!(at(&before), at(&after));
}

/// Model analysis: own templates are clean; intersection, part larger than the sheet and dangling fastener are found.
#[test]
fn analysis_finds_real_problems_only() {
    let mut s = wardrobe();
    s.execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 560, "material": "Chipboard White 16", "plinth": 100, "back": "HDF 3",
        "drawers": [140, 280, 280], "fastener": "Confirmat 7x50", "position": [1000, 0, 0]})).unwrap();
    s.execute("corner.add", &json!({"width_x": 1000, "width_z": 900, "height": 820, "depth": 560, "material": "Chipboard White 16",
        "plinth": 100, "back": "HDF 3", "shelves": [300], "doors": true, "position": [3000, 0, 0]})).unwrap();
    s.execute("countertop.add", &json!({"material": "Chipboard White 16", "length": 600, "depth": 600, "position": [1000, 820, 0]})).unwrap();
    let clean = analysis::analyze(&s.project).unwrap();
    assert!(clean.is_empty(), "{clean:#?}");
    // Panel inside the wardrobe's side panel — intersection.
    s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "horizontal", "size": [300, 300], "position": [-100, 1000, -300]})).unwrap();
    // Panel larger than the 2800×2070 sheet (trim 10).
    s.execute("panel.add", &json!({"material": "Chipboard White 16", "plane": "front", "size": [3000, 500], "position": [6000, 0, 0]})).unwrap();
    let found = analysis::analyze(&s.project).unwrap();
    let kinds: Vec<&str> = found.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, vec!["Overlap", "Oversize"], "{found:#?}");
    assert_eq!(found[0].parts.len(), 2);
}

/// Dimension markers: a panel occupies the given bounding box in any plane, with a single command.
#[test]
fn panel_box_resizes_exactly() {
    let mut s = Session::new(Project::new("T"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    for (plane, size, pos, lo, hi) in [
        (
            "front",
            [600, 400],
            [0, 0, 0],
            [10.0, 20.0, 0.0],
            [710.0, 520.0, 16.0],
        ),
        (
            "horizontal",
            [600, 400],
            [0, 0, 0],
            [-50.0, 0.0, 0.0],
            [550.0, 16.0, 450.0],
        ),
        (
            "vertical",
            [400, 700],
            [0, 0, 0],
            [0.0, 100.0, 30.0],
            [16.0, 900.0, 530.0],
        ),
    ] {
        let id = s
            .execute(
                "panel.add",
                &json!({"material": "Chipboard 16", "plane": plane, "size": size, "position": pos}),
            )
            .unwrap()["id"]
            .clone();
        s.execute("panel.box", &json!({"id": id, "lo": lo, "hi": hi}))
            .unwrap();
        let p = build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| json!(p.id) == id)
            .unwrap();
        assert_eq!(
            (
                p.origin,
                std::array::from_fn::<f64, 3, _>(|k| p.origin[k] + p.size[k])
            ),
            (lo, hi),
            "{plane}"
        );
        assert!(
            s.execute(
                "panel.box",
                &json!({"id": id, "lo": [0, 0, 0], "hi": [100, 100, 100]})
            )
            .is_err(),
            "thickness does not match"
        );
    }
}

/// A project saved with the Russian built-in catalogue (it once ran fastener.def) still opens, with shelf supports.
#[test]
fn legacy_fastener_catalogue_opens() {
    let mut s = Session::new(Project::new("Legacy"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Chipboard 16", "fastener": "Confirmat 7x50"})).unwrap();
    s.execute("shelf.add", &json!({"cabinet": 1, "height": 300}))
        .unwrap();
    let mut p = s.project.clone();
    p.fastener_defs = crate::fasteners::library();
    // Write it the way an old version did: every built-in name in Russian.
    let old = |n: &str| crate::i18n::bazis(&format!("fastener.{n}")).to_string();
    for d in &mut p.fastener_defs {
        for (n, _) in &mut d.items {
            *n = old(n);
        }
        d.name = old(&d.name);
    }
    p.cabinets[0].fastener = Some(old("Confirmat 7x50"));
    let back = Project::load(&p.save()).expect("an old project opens");
    assert_eq!(back.cabinets[0].fastener.as_deref(), Some("Confirmat 7x50"));
    assert!(back.def("Shelf support 5").is_ok() && back.def("Minifix 15 + dowel 8x30").is_ok());
}

/// A back panel in grooves: four grooves 4 mm wide (HDF 3 + 1), 16 mm from the back, 8 deep on the inner faces;
/// the back panel goes 7 mm into each, shelves stop in front of it, and the model check finds no overlaps.
#[test]
fn back_panel_in_grooves() {
    let mut s = Session::new(Project::new("Grooves"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("material.add", &json!({"name": "HDF 3", "thickness": 3}))
        .unwrap();
    s.execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Chipboard 16", "plinth": 80,
        "back": "HDF 3", "back_groove": {}, "doors": 2, "drawers": [200]})).unwrap();
    s.execute("shelf.add", &json!({"cabinet": 1, "height": 900}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let one = |name: &str| {
        *by_name(&parts, name)
            .first()
            .unwrap_or_else(|| panic!("{name}"))
    };
    for name in ["Left side", "Right side", "Bottom", "Top panel"] {
        let g = &one(name).panel.grooves;
        assert_eq!(g.len(), 1, "{name}");
        assert_eq!(g[0].across, [0.0, 4.0], "{name}");
    }
    assert_eq!(one("Left side").panel.grooves[0].z, [0.0, 8.0]);
    assert_eq!(one("Right side").panel.grooves[0].z, [8.0, 16.0]);
    let back = one("Back panel");
    // Inner 768 × 1888 plus 7 mm into each groove; 16.5 mm from the back edge.
    assert_eq!(back.size, [782.0, 1902.0, 3.0]);
    assert_eq!(back.origin, [9.0, 89.0, -583.5]);
    let shelf = one("Shelf");
    assert_eq!((shelf.origin[2], shelf.size[2]), (-580.0, 580.0));
    let problems = analysis::analyze(&s.project).unwrap();
    assert!(problems.is_empty(), "{problems:#?}");
    // Without a back panel material there is nothing to put into grooves: no grooves.
    s.execute("cabinet.set", &json!({"id": 1, "back": null}))
        .unwrap();
    assert!(
        build(&s.project)
            .unwrap()
            .iter()
            .all(|p| p.panel.grooves.is_empty())
    );
    // A wider groove (glass, a 4 mm cutter for HDF 3.2): the back panel stays in its middle.
    s.execute(
        "cabinet.set",
        &json!({"id": 1, "back": "HDF 3", "back_groove": {"width": 5}}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(
        by_name(&parts, "Left side")[0].panel.grooves[0].across,
        [0.0, 5.0]
    );
    assert_eq!(by_name(&parts, "Back panel")[0].origin[2], -583.0);
    assert_eq!(by_name(&parts, "Shelf")[0].origin[2], -579.0);
    assert!(
        s.execute(
            "cabinet.set",
            &json!({"id": 1, "back_groove": {"width": 2}})
        )
        .is_err(),
        "narrower than the back panel"
    );
    // A groove deeper than the board is refused.
    assert!(
        s.execute(
            "cabinet.set",
            &json!({"id": 1, "back": "HDF 3", "back_groove": {"depth": 20}})
        )
        .is_err()
    );
}

/// A groove along an edge of a free panel lies inside the panel, on the chosen face; it can be removed.
#[test]
fn groove_on_a_panel() {
    let mut s = Session::new(Project::new("Panel groove"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = s
        .execute(
            "panel.add",
            &json!({"material": "Chipboard 16", "plane": "front", "size": [600, 400]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // Edge 0 is the bottom one: the groove runs 10..14 mm above it, 8 mm into the front face.
    let r = s
        .execute(
            "panel.groove",
            &json!({"id": id, "segment": 0, "width": 4, "depth": 8, "offset": 10, "face": "front"}),
        )
        .unwrap();
    assert_eq!(r["index"], 0);
    let parts = build(&s.project).unwrap();
    let g = &parts[0].panel.grooves[0];
    assert_eq!(g.z, [8.0, 16.0]);
    assert!(
        g.contains([300.0, 12.0, 12.0], 1e-9) && !g.contains([300.0, -12.0, 12.0], 1e-9),
        "{g:?}"
    );
    assert!(
        s.execute(
            "panel.groove",
            &json!({"id": id, "segment": 0, "width": 4, "depth": 16})
        )
        .is_err(),
        "as deep as the board"
    );
    assert!(
        s.execute(
            "panel.groove",
            &json!({"id": id, "segment": 0, "width": 4, "depth": 8, "offset": 400})
        )
        .is_err(),
        "beyond the panel"
    );
    // On the other edges the groove goes inside the panel too (the contour runs the other way round there).
    for seg in 1..4 {
        let i = s
            .execute(
                "panel.groove",
                &json!({"id": id, "segment": seg, "width": 4, "depth": 8, "offset": 10}),
            )
            .unwrap()["index"]
            .as_u64()
            .unwrap() as usize;
        let g = build(&s.project).unwrap()[0].panel.grooves[i].clone();
        let probe = match seg {
            1 => [12.0, 200.0, 4.0],
            2 => [300.0, 388.0, 4.0],
            _ => [588.0, 200.0, 4.0],
        };
        assert!(g.contains(probe, 1e-9), "edge {seg}: {g:?}");
    }
    s.execute("panel.groove_remove", &json!({"id": id, "index": 0}))
        .unwrap();
    assert_eq!(build(&s.project).unwrap()[0].panel.grooves.len(), 3);
}

/// Prices and weights reach the estimate: boards by m² (with the factor), edge banding by metres, fasteners by pieces.
#[test]
fn estimate_has_prices_and_weight() {
    let mut s = Session::new(Project::new("Priced"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16, "coef": 1.0, "price": 500, "weight": 11}),
    )
    .unwrap();
    s.execute("edge.add", &json!({"name": "PVC 2", "thickness": 2}))
        .unwrap();
    s.execute("edge.set", &json!({"name": "PVC 2", "price": 30}))
        .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "edge": "PVC 2", "fastener": "Confirmat 7x50"})).unwrap();
    let mut confirmat = serde_json::to_value(
        crate::fasteners::library()
            .into_iter()
            .find(|d| d.name == "Confirmat 7x50")
            .unwrap(),
    )
    .unwrap();
    confirmat["price"] = json!(3);
    s.execute("fastener.def", &confirmat).unwrap();
    let job = crate::job::Job::from_project(s.project.clone());
    let rows = job.estimate(1.0);
    let row = |unit: &str| rows.iter().find(|r| r.unit == unit).unwrap();
    let board = row("m²");
    assert_eq!(board.price, 500.0);
    assert!((board.weight - board.net * 11.0).abs() < 1e-9 && board.weight > 0.0);
    assert_eq!(row("m").price, 30.0);
    assert_eq!(row("pcs").price, 3.0);
    let (cost, weight) = crate::report::totals(&rows);
    let expect: f64 = rows.iter().map(|r| r.qty * r.price).sum();
    assert!((cost - expect).abs() < 1e-9 && cost > 0.0);
    assert!(
        (weight - board.weight).abs() < 0.005,
        "{weight} vs {}",
        board.weight
    );
    // Composite fasteners are priced by their parts.
    s.execute(
        "cabinet.set",
        &json!({"id": 1, "fastener": "Minifix 15 + dowel 8x30"}),
    )
    .unwrap();
    let mut dowel = serde_json::to_value(s.project.def("Dowel 8x30").unwrap()).unwrap();
    dowel["price"] = json!(1.5);
    s.execute("fastener.def", &dowel).unwrap();
    let parts_rows = crate::job::Job::from_project(s.project.clone()).estimate(1.0);
    assert!(
        parts_rows
            .iter()
            .any(|r| r.material == "Dowel 8x30" && r.price == 1.5),
        "{parts_rows:?}"
    );
    // Negative prices are refused and leave the material as it was.
    assert!(
        s.execute(
            "material.set",
            &json!({"name": "Chipboard 16", "price": -1})
        )
        .is_err()
    );
    assert_eq!(s.project.materials[0].price, 500.0);
    // "Per sheet" only changes how the price is shown: it is kept and counted per m², and the flag is saved.
    s.execute(
        "material.set",
        &json!({"name": "Chipboard 16", "price_per_sheet": true}),
    )
    .unwrap();
    assert_eq!(s.project.materials[0].price, 500.0);
    assert_eq!(
        serde_json::to_value(&s.project).unwrap()["materials"][0]["price_per_sheet"],
        json!(true)
    );
    let csv = crate::report::materials_csv(&rows);
    assert!(
        csv.lines()
            .last()
            .unwrap()
            .contains(&crate::report::money(cost)),
        "{csv}"
    );
}

/// Mass replacement: a material everywhere or only in chosen objects; an edge banding on templates and free panels.
#[test]
fn materials_and_edges_are_replaced() {
    let mut s = Session::new(Project::new("Replace"));
    for (name, t) in [("White 16", 16), ("Oak 16", 16)] {
        s.execute("material.add", &json!({"name": name, "thickness": t}))
            .unwrap();
    }
    s.execute("edge.add", &json!({"name": "PVC white", "thickness": 0.4}))
        .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "PVC oak", "thickness": 2, "width": 22}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 500, "material": "White 16", "door_material": "White 16", "edge": "PVC white", "doors": 1})).unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 500, "material": "White 16", "edge": "PVC white", "position": [700, 0, 0]})).unwrap();
    let panel = s.execute("panel.add", &json!({"material": "White 16", "plane": "front", "size": [400, 300], "position": [0, 1000, 0]})).unwrap()["id"].as_u64().unwrap();
    s.execute(
        "panel.edge",
        &json!({"id": panel, "segments": [0, 2], "edge": "PVC white"}),
    )
    .unwrap();
    // Only the first cabinet: its carcass and door material.
    let r = s
        .execute(
            "material.replace",
            &json!({"from": "White 16", "to": "Oak 16", "ids": [1]}),
        )
        .unwrap();
    assert_eq!(r["changed"], 2);
    assert_eq!(
        (
            s.project.cabinets[0].material.as_str(),
            s.project.cabinets[1].material.as_str()
        ),
        ("Oak 16", "White 16")
    );
    // Everywhere: the second cabinet and the free panel.
    assert_eq!(
        s.execute(
            "material.replace",
            &json!({"from": "White 16", "to": "Oak 16"})
        )
        .unwrap()["changed"],
        2
    );
    assert!(
        build(&s.project)
            .unwrap()
            .iter()
            .all(|p| crate::panel::material_name(&p.panel.material) == "Oak 16")
    );
    // Edge banding: two cabinets and two edges of the panel; the panel edges take the new thickness.
    // Two cabinets and one panel (with two banded edges).
    assert_eq!(
        s.execute(
            "edge.replace",
            &json!({"from": "PVC white", "to": "PVC oak"})
        )
        .unwrap()["changed"],
        3
    );
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == panel as u32).unwrap();
    assert!(
        p.panel
            .edges
            .iter()
            .all(|e| crate::panel::material_name(&e.material) == "PVC oak" && e.thickness == 2.0)
    );
    assert!(
        s.execute(
            "material.replace",
            &json!({"from": "White 16", "to": "Nothing"})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "material.replace",
            &json!({"from": "Oak 16", "to": "White 16", "ids": [999]})
        )
        .is_err(),
        "unknown object"
    );
    assert_eq!(
        s.execute(
            "material.replace",
            &json!({"from": "Oak 16", "to": "Oak 16"})
        )
        .unwrap()["changed"],
        0
    );
}

/// A drawer space may choose its own opening: gola profile strips on one stack while another uses
/// handles, overriding the cabinet's default.
#[test]
fn drawer_space_opening_overrides_the_cabinet() {
    let mut s = Session::new(Project::new("Drawer openings"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18}))
        .unwrap();
    s.project.methods.push(Method {
        name: "Gola 25".into(),
        gola: Some(Gola {
            strip: 70.0,
            lip: 10.0,
            setback: 30.0,
            gap: 25.0,
        }),
        ..Default::default()
    });
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 800, "depth": 560, "material": "Board",
                "method": "Gola 25", "handle": "none", "gola": false,
                "shelves": [{"section": 0, "height": 400.0, "null": true}],
                "drawer_spaces": [
                    {"section": 0, "bottom": 0.0, "heights": [0.0, 0.0], "opening": "gola"},
                    {"section": 0, "bottom": 400.0, "heights": [0.0], "opening": "bar"}
                ]
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.spaces()[0].opening, Some(HandleKind::Gola));
    assert_eq!(c.spaces()[1].opening, Some(HandleKind::Bar));
    let fronts = fronts::list(&s.project, c).unwrap();
    assert_eq!(fronts.len(), 3);
    assert!(
        (fronts[1].y - (fronts[0].y + fronts[0].h) - 25.0).abs() < 1e-6,
        "the gola space keeps the profile gap"
    );
    let parts = build(&s.project).unwrap();
    let gola: Vec<_> = parts
        .iter()
        .filter(|p| p.owner == id && p.panel.name == "Gola")
        .collect();
    assert_eq!(
        gola.len(),
        2,
        "one profile (two strips) between the gola fronts"
    );
    let handle_kind = crate::i18n::t("Handle");
    let handles: Vec<_> = crate::design::furniture(&s.project)
        .into_iter()
        .filter(|(f, _)| f.kind == handle_kind)
        .collect();
    assert_eq!(handles.len(), 1, "only the bar space gets a handle");
}

/// Resizing one drawer front rescales the other fronts of its space and keeps the stack height;
/// doors are not drawer fronts and are refused.
#[test]
fn resizing_a_drawer_front_reflows_the_other_fronts() {
    let mut s = Session::new(Project::new("Drawer reflow"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 800, "depth": 560, "material": "Board",
                "plinth": 0, "drawers": [0.0, 0.0, 0.0]
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let before = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(before.len(), 3);
    assert!(before.iter().all(|f| f.kind == FrontKind::Drawer));
    let total: f64 = before.iter().map(|f| f.h).sum();
    let gap_before = before[1].y - (before[0].y + before[0].h);
    let out = s
        .execute(
            "front.resize",
            &json!({"cabinet": id, "front": 0, "height": 300.0}),
        )
        .unwrap();
    let heights: Vec<f64> = out["heights"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(heights.len(), 3);
    assert!((heights[0] - 300.0).abs() < 1e-6);
    assert!((heights.iter().sum::<f64>() - total).abs() < 1e-6);
    let after = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert!((after[0].h - 300.0).abs() < 1e-6);
    assert!(
        (after.iter().map(|f| f.h).sum::<f64>() - total).abs() < 1e-6,
        "the stack keeps its height"
    );
    let gap_after = after[1].y - (after[0].y + after[0].h);
    assert!(
        (gap_before - gap_after).abs() < 1e-6,
        "same gap between fronts"
    );
    assert!(
        (after[1].h - after[2].h).abs() < 1e-6,
        "the other two share the rest equally"
    );
    assert!(s.project.cabinets[0].drawers.is_empty());
    assert_eq!(s.project.cabinets[0].drawer_spaces.len(), 1);
    // Resize the top front down: the other two grow and the stack height stays.
    s.execute(
        "front.resize",
        &json!({"cabinet": id, "front": 2, "height": 180.0}),
    )
    .unwrap();
    let after = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert!((after[2].h - 180.0).abs() < 1e-6);
    assert!((after.iter().map(|f| f.h).sum::<f64>() - total).abs() < 1e-6);
    // A door is not a drawer front.
    let door_cab = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 800, "depth": 560, "material": "Board", "doors": 1
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let door_index = fronts::list(
        &s.project,
        s.project
            .cabinets
            .iter()
            .find(|c| c.id == door_cab)
            .unwrap(),
    )
    .unwrap()
    .iter()
    .position(|f| f.kind == FrontKind::Door)
    .unwrap();
    let err = s
        .execute(
            "front.resize",
            &json!({"cabinet": door_cab, "front": door_index, "height": 700.0}),
        )
        .unwrap_err();
    assert!(err.contains("not a drawer front"), "{err}");
}

/// Drawer fronts with height 0 ("Auto") share the free height in whole mm, the remainder going to the top one.
#[test]
fn auto_drawer_fronts() {
    assert_eq!(
        front_heights(&[0.0, 0.0, 0.0], 700.0, 4.0),
        Ok(vec![232.0, 232.0, 232.0])
    );
    assert_eq!(
        front_heights(&[140.0, 0.0, 0.0], 701.0, 4.0),
        Ok(vec![140.0, 278.0, 279.0])
    );
    assert_eq!(
        front_heights(&[200.0, 300.0], 600.0, 2.0),
        Ok(vec![200.0, 300.0]),
        "no auto — as given"
    );
    assert!(
        front_heights(&[600.0, 0.0], 700.0, 2.0).is_err(),
        "too little left"
    );
    // A cabinet without doors: the fronts fill it from the plinth up, gap 2 at the bottom, top and between.
    let mut s = Session::new(Project::new("Chest"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 500, "material": "Chipboard 16", "plinth": 100, "drawers": [0, 0, 0]})).unwrap();
    let parts = build(&s.project).unwrap();
    let mut fronts: Vec<f64> = parts
        .iter()
        .filter(|p| p.kind == Kind::Drawer)
        .map(|p| p.size[1])
        .collect();
    fronts.sort_by(f64::total_cmp);
    // 820 − 100 plinth − 2 + 2 outer gaps − 2 + 2 between = 712 mm for three: 237, 237 and 238 on top.
    assert_eq!(fronts, [237.0, 237.0, 238.0]);
    // A 16 mm drawer bottom must not sink into the carcass bottom: the box is lifted.
    let bottom = parts
        .iter()
        .find(|p| p.panel.name == "Drawer bottom")
        .expect("a drawer bottom");
    let carcass = parts
        .iter()
        .find(|p| p.panel.name == "Bottom")
        .expect("a carcass bottom");
    let top = carcass.origin[1] + carcass.size[1];
    assert!(
        bottom.origin[1] >= top - 1e-9,
        "the drawer bottom at {} is inside the carcass bottom up to {top}",
        bottom.origin[1]
    );
    // With doors there is no fixed space: refused.
    assert!(
        s.execute("cabinet.set", &json!({"id": 1, "doors": 1}))
            .is_err()
    );
}

/// Door methods: mount (overlay, half, inset) and the extra height above and below the carcass.
#[test]
fn door_methods_set_mount_and_overhangs() {
    let mut s = Session::new(Project::new("Doors"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let methods = [
        Method {
            name: "Recta".into(),
            ..Default::default()
        },
        Method {
            name: "Bajo 10".into(),
            doors: DoorRule {
                bottom: 10.0,
                ..Default::default()
            },
            ..Default::default()
        },
        Method {
            name: "Alto 10".into(),
            doors: DoorRule {
                top: 10.0,
                ..Default::default()
            },
            ..Default::default()
        },
        Method {
            name: "Encastrada".into(),
            doors: DoorRule {
                mount: Mount::Inset,
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    for (i, m) in methods.into_iter().enumerate() {
        s.project.methods.push(m);
        s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 500, "material": "Chipboard 16", "doors": 2, "method": "Recta", "position": [0.0, i as f64 * 900.0, 0.0]})).unwrap();
    }
    // Give each cabinet its own method.
    for (i, name) in ["Recta", "Bajo 10", "Alto 10", "Encastrada"]
        .iter()
        .enumerate()
    {
        s.execute("cabinet.set", &json!({"id": i as u32 + 1, "method": name}))
            .unwrap();
    }
    let parts = build(&s.project).unwrap();
    let door = |owner: u32| {
        parts
            .iter()
            .find(|p| p.owner == owner && p.kind == Kind::Door)
            .unwrap()
    };
    // Overlay, flush: 2 mm gap at the edges.
    let (r, b, a) = (door(1), door(2), door(3));
    assert!(
        (r.size[1] - 796.0).abs() < 1e-9 && (r.origin[1] - 2.0).abs() < 1e-9,
        "recta {:?} {:?}",
        r.origin,
        r.size
    );
    // 10 mm below the carcass and 10 mm above.
    assert!(
        (b.size[1] - 806.0).abs() < 1e-9 && (b.origin[1] - (900.0 - 8.0)).abs() < 1e-9,
        "bajo {:?} {:?}",
        b.origin,
        b.size
    );
    assert!(
        (a.size[1] - 806.0).abs() < 1e-9 && (a.origin[1] - (1800.0 + 2.0)).abs() < 1e-9,
        "alto {:?} {:?}",
        a.origin,
        a.size
    );
    // Inset: inside the opening, flush with the front.
    let e = door(4);
    assert!(
        (e.size[0] - (600.0 - 32.0 - 4.0 - 2.0) / 2.0).abs() < 1e-9,
        "ancho {}",
        e.size[0]
    );
    assert!(
        (e.size[1] - (800.0 - 32.0 - 4.0)).abs() < 1e-9,
        "alto {}",
        e.size[1]
    );
    assert!((e.origin[2] + 16.0).abs() < 1e-9, "z {}", e.origin[2]);
}

/// An open carcass comes from the manufacturing method: no top panel, no back panel, a rear rail top and
/// bottom, and the gola profile at the top edge (plus a default carcass for old methods).
#[test]
fn carcass_rules_in_the_method_build_open_bases() {
    let mut s = Session::new(Project::new("Open carcass"));
    s.execute(
        "material.add",
        &json!({"name": "Board 18", "thickness": 18}),
    )
    .unwrap();
    s.execute("edge.add", &json!({"name": "PVC 0.4", "thickness": 0.4}))
        .unwrap();
    s.project.methods.push(Method {
        name: "Gola 25 abierto".into(),
        gola: Some(Gola {
            strip: 70.0,
            lip: 10.0,
            setback: 30.0,
            gap: 25.0,
        }),
        carcass: CarcassRule {
            top: false,
            back: false,
            rear_rail: 70.0,
        },
        ..Default::default()
    });
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 880, "depth": 560, "material": "Board 18",
                "edge": "PVC 0.4", "plinth": 80, "back": "Board 18", "doors": 2,
                "door_material": "Board 18", "gola": true, "method": "Gola 25 abierto"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    assert!(
        by_name(&parts, "Top panel").is_empty(),
        "the method builds without a top panel"
    );
    assert!(
        by_name(&parts, "Back panel").is_empty(),
        "the method builds without a back panel even with a back material"
    );
    let side = by_name(&parts, "Left side")[0];
    assert!(
        (side.size[1] - 880.0).abs() < 1e-9,
        "sides run full height: {:?}",
        side.size
    );
    let rails = by_name(&parts, "Back rail");
    assert_eq!(rails.len(), 2, "top and bottom rear rails");
    let top = rails
        .iter()
        .find(|p| (p.origin[1] - 810.0).abs() < 1e-9)
        .expect("top rail at h - 70");
    let bottom = rails
        .iter()
        .find(|p| p.origin[1].abs() < 1e-9)
        .expect("bottom rail from the floor");
    for rail in [top, bottom] {
        assert!(
            (rail.size[0] - 564.0).abs() < 1e-9
                && (rail.size[1] - 70.0).abs() < 1e-9
                && (rail.size[2] - 18.0).abs() < 1e-9,
            "rail between the sides at the back: {:?}",
            rail.size
        );
    }
    // The gola profile sits at the top edge of the 880 mm cabinet.
    let gola_floor = parts
        .iter()
        .find(|p| p.owner == id && p.panel.name == "Gola" && (p.size[1] - 18.0).abs() < 1e-9)
        .unwrap();
    assert!(
        (gola_floor.origin[1] - 792.0).abs() < 1e-9,
        "horizontal gola strip under the lip: {:?}",
        gola_floor.origin
    );
    let gola_back = parts
        .iter()
        .find(|p| p.owner == id && p.panel.name == "Gola" && (p.size[1] - 70.0).abs() < 1e-9)
        .unwrap();
    assert!(
        (gola_back.origin[1] + gola_back.size[1] - 880.0).abs() < 1e-9,
        "vertical gola strip reaches the top: {:?}",
        gola_back.origin
    );
    // The door is cut at the gola: top = h - strip + lip.
    let door = parts
        .iter()
        .find(|p| p.owner == id && p.kind == Kind::Door)
        .unwrap();
    assert!(
        (door.origin[1] + door.size[1] - 820.0).abs() < 1e-9,
        "door top {:?} {:?}",
        door.origin,
        door.size
    );
    // A method stored before the carcass rule keeps the closed carcass (top and back, no rails).
    let old: Method = serde_json::from_value(json!({
        "name": "Viejo", "gola": {"gap": 25.0}
    }))
    .unwrap();
    assert_eq!(old.carcass, CarcassRule::default());
    assert!(old.carcass.top && old.carcass.back && old.carcass.rear_rail == 0.0);
    // A negative rear rail is refused by method.add.
    let _library = library_lock();
    let err = s
        .execute(
            "method.add",
            &json!({"name": "Bad rail", "carcass": {"rear_rail": -5}}),
        )
        .unwrap_err();
    assert!(err.contains("rear_rail"), "{err}");
}

/// The open carcass method also builds the three-drawer base: no top or back, rear rails and the gola
/// profile between the drawer fronts.
#[test]
fn carcass_rules_work_with_drawers() {
    let mut s = Session::new(Project::new("Open drawers"));
    s.execute(
        "material.add",
        &json!({"name": "Board 18", "thickness": 18}),
    )
    .unwrap();
    s.execute("edge.add", &json!({"name": "PVC 0.4", "thickness": 0.4}))
        .unwrap();
    s.project.methods.push(Method {
        name: "Gola 25 abierto".into(),
        gola: Some(Gola {
            strip: 70.0,
            lip: 10.0,
            setback: 30.0,
            gap: 25.0,
        }),
        carcass: CarcassRule {
            top: false,
            back: false,
            rear_rail: 70.0,
        },
        ..Default::default()
    });
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 390, "height": 880, "depth": 560, "material": "Board 18",
                "edge": "PVC 0.4", "plinth": 80, "back": "Board 18",
                "drawers": [0, 0, 0], "gola": true, "method": "Gola 25 abierto"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    assert!(by_name(&parts, "Top panel").is_empty());
    assert!(by_name(&parts, "Back panel").is_empty());
    assert_eq!(by_name(&parts, "Back rail").len(), 2);
    let fronts = parts
        .iter()
        .filter(|p| p.owner == id && p.kind == Kind::Drawer && p.panel.name == "Drawer front")
        .count();
    assert_eq!(fronts, 3, "three drawer fronts");
    assert!(
        parts
            .iter()
            .any(|p| p.owner == id && p.panel.name == "Gola" && (p.size[1] - 70.0).abs() < 1e-9),
        "the top gola strip reaches the open top"
    );
}

/// A drawer bottom goes under the box when the method asks for it, outside the four walls and
/// above the floor by the bottom clearance; the method depth sets the box depth and the cabinet
/// override wins over the method.
#[test]
fn method_drawer_depth_and_under_bottom_build_the_box() {
    let mut s = Session::new(Project::new("Drawer method"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.project.methods.push(Method {
        name: "Cajón con fondo abajo".into(),
        drawers: DrawerRule {
            depth: 420.0,
            bottom_placement: DrawerBottom::Under,
            ..Default::default()
        },
        ..Default::default()
    });
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board",
                "drawers": [0, 0, 0], "method": "Cajón con fondo abajo"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let drawer = |parts: &[Part], suffix: &str| {
        parts
            .iter()
            .find(|p| p.key.contains(":drawer:") && p.key.ends_with(suffix))
            .unwrap_or_else(|| panic!("drawer part {suffix}"))
            .clone()
    };
    let side = drawer(&parts, ":side-left");
    let right = drawer(&parts, ":side-right");
    let bottom = drawer(&parts, ":bottom");
    assert_eq!(side.size[2], 420.0, "box depth from the method");
    let bw = right.origin[0] + right.size[0] - side.origin[0];
    assert!((bottom.size[0] - bw).abs() < 1e-6, "full outer width");
    assert!((bottom.size[2] - 420.0).abs() < 1e-6, "full outer depth");
    assert!((bottom.origin[1] - (side.origin[1] - 18.0)).abs() < 1e-6);
    assert!((bottom.origin[2] - side.origin[2]).abs() < 1e-6);
    assert!(
        bottom.origin[1] >= 3.0 - 1e-6,
        "the bottom panel keeps the bottom clearance: {}",
        bottom.origin[1]
    );

    s.execute("cabinet.set", &json!({"id": id, "drawer_depth": 380.0}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(drawer(&parts, ":side-left").size[2], 380.0);
    assert_eq!(drawer(&parts, ":bottom").size[2], 380.0);

    // The default placement keeps the bottom between the four walls, cut to the inner size.
    let mut plain = Session::new(Project::new("Plain drawers"));
    plain
        .execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    plain
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "drawers": [0, 0, 0]}),
        )
        .unwrap();
    let parts = build(&plain.project).unwrap();
    let side = drawer(&parts, ":side-left");
    let right = drawer(&parts, ":side-right");
    let bottom = drawer(&parts, ":bottom");
    let bw = right.origin[0] + right.size[0] - side.origin[0];
    assert!((bottom.size[0] - (bw - 2.0 * 18.0)).abs() < 1e-6);
    assert!((bottom.origin[1] - side.origin[1]).abs() < 1e-6);
    assert!((bottom.origin[0] - (side.origin[0] + 18.0)).abs() < 1e-6);
}

/// A negative drawer depth is refused by method.add.
#[test]
fn method_drawer_depth_cannot_be_negative() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Drawer method"));
    let err = s
        .execute(
            "method.add",
            &json!({"name": "Bad drawer", "drawers": {"depth": -10}}),
        )
        .unwrap_err();
    assert!(err.contains("drawer rules"), "{err}");
}

/// Panels filled into a parametric cabinet follow the opening: moving a parametric shelf resizes a
/// vertical panel under it, moving a partition or the cabinet width resizes a horizontal panel.
#[test]
fn filled_panels_follow_parametric_shelves_and_partitions() {
    let mut s = Session::new(Project::new("Anchors"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute("shelf.add", &json!({"cabinet": id, "height": 400.0}))
        .unwrap();
    let post = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "vertical", "at": [300.0, 200.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == post).unwrap();
    assert!((p.origin[1] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.size[1] - 400.0).abs() < 1e-6, "{:?}", p.size);
    assert!(
        s.project.panel_anchors.iter().any(|a| a.panel == post),
        "the fill panel carries anchors"
    );

    // Move the shelf up: the partition grows with the opening between bottom and shelf.
    let mut shelves = s.project.cabinets[0].shelves.clone();
    shelves[0].height = 250.0;
    s.execute("cabinet.set", &json!({"id": id, "shelves": shelves}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == post).unwrap();
    assert!((p.origin[1] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.size[1] - 250.0).abs() < 1e-6, "{:?}", p.size);

    // A horizontal panel between the sides follows a width change and a partition move.
    let h = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": [300.0, 500.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == h).unwrap();
    assert!((p.origin[0] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.size[0] - 564.0).abs() < 1e-6, "{:?}", p.size);
    s.execute("cabinet.set", &json!({"id": id, "width": 800.0}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == h).unwrap();
    assert!((p.origin[0] - 18.0).abs() < 1e-6, "{:?}", p.origin);
    assert!((p.size[0] - 764.0).abs() < 1e-6, "{:?}", p.size);
}

/// A free panel anchored to another part keeps the offset when the reference moves or resizes;
/// the anchor survives save and load.
#[test]
fn a_panel_anchored_to_the_top_follows_it() {
    let mut s = Session::new(Project::new("Relative"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [100.0, 50.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let panel = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "front", "size": [200.0, 200.0], "position": [150.0, 300.0, 542.0], "cabinet": id}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let top = format!("{id}:top");
    s.execute(
        "panel.anchor",
        &json!({"panel": panel, "reference": top, "edge": "low", "offset": [10.0, -70.0, -100.0]}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let top_part = parts.iter().find(|q| q.key == top).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    for k in 0..3 {
        assert!(
            (p.origin[k] - (top_part.origin[k] + [10.0, -70.0, -100.0][k])).abs() < 1e-6,
            "axis {k}: {:?} vs {:?}",
            p.origin,
            top_part.origin
        );
    }
    s.execute("cabinet.set", &json!({"id": id, "height": 900.0}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let top_part = parts.iter().find(|q| q.key == top).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!((p.origin[1] - (top_part.origin[1] - 70.0)).abs() < 1e-6);
    let loaded = Project::load(&s.project.save()).unwrap();
    let parts = build(&loaded).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!((p.origin[1] - (top_part.origin[1] - 70.0)).abs() < 1e-6);

    s.execute("panel.anchor.clear", &json!({"panel": panel}))
        .unwrap();
    assert!(s.project.panel_anchors.is_empty());
}

/// Older files stored the cabinet position at the back corner: loading moves the anchor to the front
/// without moving the body, and the new format round-trips unchanged.
#[test]
fn old_cabinet_positions_migrate_to_the_front_origin() {
    let mut s = Session::new(Project::new("Migrate"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 700.0, "depth": 560.0, "material": "Board", "position": [10.0, 20.0, 30.0]}),
    )
    .unwrap();
    let bodies = |p: &Project| {
        build(p)
            .unwrap()
            .into_iter()
            .map(|q| (q.origin, q.size))
            .collect::<Vec<_>>()
    };
    let before = bodies(&s.project);
    let mut old: serde_json::Value = serde_json::from_str(&s.project.save()).unwrap();
    old["format"] = json!("dowel-craft/2");
    old["cabinets"][0]["position"] = json!([10.0, 20.0, 30.0 - 560.0]);
    let loaded = Project::load(&old.to_string()).unwrap();
    assert_eq!(loaded.cabinets[0].position, [10.0, 20.0, 30.0]);
    assert_eq!(bodies(&loaded), before);
    let again = Project::load(&loaded.save()).unwrap();
    assert_eq!(again.cabinets[0].position, [10.0, 20.0, 30.0]);
    assert_eq!(bodies(&again), before);
}

/// Position references measured from the cabinet's top edge or right side put the shelf top face
/// or the partition right face at the requested distance.
#[test]
fn fill_reference_top_and_right_measure_from_outer_edges() {
    let mut s = Session::new(Project::new("Refs"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
    )
    .unwrap();
    let shelf = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": [300.0, 400.0],
                "coordinate": 70.0, "reference": "top", "unit": "mm"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == shelf).unwrap();
    assert!((p.origin[1] + p.size[1] - 730.0).abs() < 1e-6);
    let post = s
        .execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "vertical", "at": [300.0, 400.0],
                "coordinate": 70.0, "reference": "right", "unit": "mm"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == post).unwrap();
    assert!((p.origin[0] + p.size[0] - 530.0).abs() < 1e-6);
    assert!(
        s.execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "vertical", "at": [300.0, 400.0],
                "coordinate": 70.0, "reference": "top"}),
        )
        .unwrap_err()
        .contains("horizontal")
    );
    assert!(
        s.execute(
            "panel.fill",
            &json!({"material": "Board", "plane": "horizontal", "at": [300.0, 400.0],
                "coordinate": 70.0, "reference": "right"}),
        )
        .unwrap_err()
        .contains("vertical")
    );
}

/// Shelves measured from the top edge and partitions measured from the right side follow the
/// cabinet's height and width changes.
#[test]
fn shelves_from_top_and_partitions_from_right_follow_cabinet_size() {
    let mut s = Session::new(Project::new("Top shelves"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "shelf.add",
        &json!({"cabinet": id, "section": 0, "height": 70.0, "from": "top"}),
    )
    .unwrap();
    s.execute(
        "partition.add",
        &json!({"cabinet": id, "x": 70.0, "from": "right"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let shelf = parts
        .iter()
        .find(|q| q.key.starts_with(&format!("{id}:shelf:")))
        .unwrap();
    assert!(
        (shelf.origin[1] + shelf.size[1] - 730.0).abs() < 1e-6,
        "{:?}",
        shelf.origin
    );
    let partition = parts
        .iter()
        .find(|q| q.key.starts_with(&format!("{id}:partition:")))
        .unwrap();
    assert!(
        (partition.origin[0] - 512.0).abs() < 1e-6,
        "{:?}",
        partition.origin
    );

    s.execute(
        "cabinet.set",
        &json!({"id": id, "height": 900.0, "width": 800.0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let shelf = parts
        .iter()
        .find(|q| q.key.starts_with(&format!("{id}:shelf:")))
        .unwrap();
    assert!(
        (shelf.origin[1] + shelf.size[1] - 830.0).abs() < 1e-6,
        "{:?}",
        shelf.origin
    );
    let partition = parts
        .iter()
        .find(|q| q.key.starts_with(&format!("{id}:partition:")))
        .unwrap();
    assert!(
        (partition.origin[0] - 712.0).abs() < 1e-6,
        "{:?}",
        partition.origin
    );
    assert!((shelf.size[0] - 694.0).abs() < 1e-6, "{:?}", shelf.size);
    let loaded = Project::load(&s.project.save()).unwrap();
    assert_eq!(loaded.cabinets[0].partitions_from_right, vec![true]);
    assert_eq!(loaded.cabinets[0].shelves[0].top_gap, Some(70.0));
}

/// A panel anchored by its high edge to the top panel's low face keeps that distance when the
/// cabinet height changes; the edges array round-trips.
#[test]
fn panel_anchor_edge_follows_the_top_panel_face() {
    let mut s = Session::new(Project::new("Edge anchor"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let panel = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [300.0, 400.0], "position": [50.0, 300.0, 100.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "panel.anchor",
        &json!({"panel": panel, "reference": format!("{id}:top"), "edges": ["low", "high", "low"], "offset": [0.0, -70.0, 0.0]}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!(
        (p.origin[1] + p.size[1] - 712.0).abs() < 1e-6,
        "{:?}",
        p.origin
    );
    assert!(s.project.panel_anchors[1].edge);
    s.execute("cabinet.set", &json!({"id": id, "height": 900.0}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!(
        (p.origin[1] + p.size[1] - 812.0).abs() < 1e-6,
        "{:?}",
        p.origin
    );
    let loaded = Project::load(&s.project.save()).unwrap();
    let parts = build(&loaded).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!((p.origin[1] + p.size[1] - 812.0).abs() < 1e-6);
}

/// A door added into a parametric cabinet follows the method's door mount, extra overhang and gap.
#[test]
fn door_added_to_a_method_cabinet_follows_the_method_rules() {
    let mut s = Session::new(Project::new("Method door"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "material.add",
        &json!({"name": "Door Board", "thickness": 20.0}),
    )
    .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "Door Edge", "thickness": 0.4, "width": 19.0}),
    )
    .unwrap();
    s.project.methods.push(Method {
        name: "Puerta bajo +10".into(),
        doors: DoorRule {
            mount: Mount::Overlay,
            bottom: 10.0,
            ..Default::default()
        },
        ..Default::default()
    });
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board",
                "door_material": "Door Board", "door_edge": "Door Edge",
                "method": "Puerta bajo +10"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "door.add",
        &json!({"at": [300.0, 400.0], "material": "Board", "mount": "inset",
            "gap": 5.0, "double": true, "cabinet": id}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let leaves: Vec<_> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    assert_eq!(leaves.len(), 2);
    // Overlay from the method (not inset), cabinet gap 2, extra below 10: y 0+2-10 = -8, top 798.
    for (i, leaf) in leaves.iter().enumerate() {
        assert!(
            (leaf.origin[0] - (2.0 + i as f64 * 299.0)).abs() < 1e-6,
            "{:?}",
            leaf.origin
        );
        assert!((leaf.origin[1] + 8.0).abs() < 1e-6, "{:?}", leaf.origin);
        assert!((leaf.size[1] - 806.0).abs() < 1e-6, "{:?}", leaf.size);
        assert!((leaf.size[0] - 297.0).abs() < 1e-6, "{:?}", leaf.size);
        assert!(
            (leaf.origin[2]).abs() < 1e-6,
            "overlay front plane: {:?}",
            leaf.origin
        );
        assert!(
            leaf.panel.material.contains("Door Board"),
            "{}",
            leaf.panel.material
        );
        assert_eq!(leaf.panel.thickness, 20.0);
        assert_eq!(leaf.panel.edges.len(), 4);
        assert!(
            leaf.panel
                .edges
                .iter()
                .all(|e| e.material.contains("Door Edge")),
            "door edge banding: {:?}",
            leaf.panel.edges
        );
    }
    let leaf_key = leaves[0].key.clone();
    let before = leaves[0].clone();
    s.execute(
        "oversize.set",
        &json!({"part": leaf_key, "reference": format!("{id}:left-side"), "delta": -10.0, "axis": "x"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let after = parts.iter().find(|p| p.key == leaf_key).unwrap();
    assert!((after.size[0] - (before.size[0] - 10.0)).abs() < 1e-6);
    assert!((after.size[1] - before.size[1]).abs() < 1e-6);
}

/// Saving a free panel as a profile normalises the contour pivot to the origin and stores it in
/// the global library; list and remove commands see the same entry.
#[test]
fn profile_from_panel_round_trips_in_the_library() {
    let mut s = Session::new(Project::new("Profiles"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let pid = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "front", "size": [80.0, 40.0], "position": [10.0, 20.0, 0.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let name = "Test profile L";
    let _ = s.execute("profile.remove", &json!({"name": name}));
    let saved = s
        .execute(
            "profile.add",
            &json!({"panel": pid, "name": name, "note": "perfil de prueba", "color": [200, 150, 100]}),
        )
        .unwrap();
    let profile = &saved["profile"];
    assert_eq!(profile["name"], json!(name));
    assert_eq!(profile["thickness"], json!(18.0));
    assert_eq!(profile["color"], json!([200, 150, 100]));
    assert!(profile["material"].as_str().unwrap_or("").contains("Board"));
    let segs: Vec<crate::contour::Seg> = serde_json::from_value(profile["segs"].clone()).unwrap();
    let (lo, hi) = crate::contour::bounds(&segs).unwrap();
    assert!(
        lo[0].abs() < 1e-9 && lo[1].abs() < 1e-9,
        "pivot at origin: {lo:?}"
    );
    assert!((hi[0] - 80.0).abs() < 1e-9 && (hi[1] - 40.0).abs() < 1e-9);

    let list = s.execute("profile.list", &json!({})).unwrap();
    assert!(
        list["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == json!(name)),
        "the profile is in the library: {list}"
    );
    let removed = s.execute("profile.remove", &json!({"name": name})).unwrap();
    assert!(
        removed["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"] != json!(name))
    );
}

/// A null free panel has no material and zero thickness, sits as a line at the old bottom face,
/// still bounds openings for drawers and is left out of the cut list.
#[test]
fn null_free_panel_bounds_the_opening_without_a_board() {
    let mut s = Session::new(Project::new("Null panel"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let cid = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let pid = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [564.0, 560.0],
                "position": [18.0, 400.0, 0.0], "cabinet": cid}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let solid = parts.iter().find(|p| p.id == pid).unwrap();
    assert_eq!(solid.panel.thickness, 18.0);
    assert_eq!(solid.origin[1], 400.0);

    s.execute("panel.set", &json!({"id": pid, "null": true}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let line = parts.iter().find(|p| p.id == pid).unwrap();
    assert!(line.is_null());
    assert_eq!(line.panel.thickness, 0.0);
    assert!(line.panel.material.is_empty());
    assert_eq!(line.size[1], 0.0, "zero thickness along Y");
    assert_eq!(line.origin[1], 400.0, "line at the original bottom face");

    s.execute(
        "drawers.add",
        &json!({"at": [300.0, 250.0], "material": "Board", "heights": [0.0], "cabinet": cid}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let drawer = parts
        .iter()
        .find(|p| p.kind == Kind::Drawer)
        .expect("drawers fit into the space closed by the null panel");
    assert!(drawer.origin[1] + drawer.size[1] <= 400.0 + 1e-6);

    let cut = crate::cut::consolidated(&parts);
    assert!(
        cut.iter().all(|g| g.thickness > 0.0),
        "null panels stay out of the cut list: {cut:?}"
    );
    let mesh = crate::mesh::build(&parts, |_| false);
    let idx = parts.iter().position(|p| p.id == pid).unwrap() as u32;
    assert!(
        mesh.lines.iter().any(|(_, _, part)| *part == idx),
        "the null panel is drawn as a line"
    );
    assert!(
        mesh.vertices.iter().all(|v| v.part != idx),
        "no solid triangles for the null panel"
    );

    s.execute("panel.set", &json!({"id": pid, "null": false}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let board = parts.iter().find(|p| p.id == pid).unwrap();
    assert_eq!(board.panel.thickness, 18.0);
}

/// A main cabinet panel marked null stays part of the same cabinet: no material, zero thickness
/// line at its minimum face, out of the cut list, and clearing the flag brings the board back.
#[test]
fn null_main_cabinet_panel_keeps_the_cabinet_and_removes_the_board() {
    let mut s = Session::new(Project::new("Null cabinet panels"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let cid = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let top = format!("{cid}:top");
    let left = format!("{cid}:left-side");
    let before = build(&s.project).unwrap();
    let top_before = before.iter().find(|p| p.key == top).unwrap().clone();
    let left_before = before.iter().find(|p| p.key == left).unwrap().clone();
    let count = before.len();

    s.execute("part.set", &json!({"key": top, "null": true}))
        .unwrap();
    s.execute("part.set", &json!({"key": left, "null": true}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(parts.len(), count, "the cabinet still generates every part");
    assert_eq!(s.project.cabinets.len(), 1, "the cabinet stays a cabinet");
    assert!(
        s.project.objects.is_empty(),
        "no block replaces the cabinet"
    );

    let top_null = parts.iter().find(|p| p.key == top).unwrap();
    assert!(top_null.is_null());
    assert_eq!(top_null.panel.thickness, 0.0);
    assert!(top_null.panel.material.is_empty());
    assert_eq!(top_null.origin, top_before.origin);
    assert_eq!(top_null.size[0], top_before.size[0]);
    assert_eq!(top_null.size[1], 0.0, "zero thickness along Y");
    assert_eq!(top_null.size[2], top_before.size[2]);

    let left_null = parts.iter().find(|p| p.key == left).unwrap();
    assert!(left_null.is_null());
    assert_eq!(left_null.origin, left_before.origin);
    assert_eq!(left_null.size[0], 0.0, "zero thickness along X");
    assert_eq!(left_null.size[1], left_before.size[1]);
    assert_eq!(left_null.size[2], left_before.size[2]);

    let cut = crate::cut::consolidated(&parts);
    assert!(
        cut.iter().all(|g| g.thickness > 0.0),
        "null panels stay out of the cut list: {cut:?}"
    );
    let mesh = crate::mesh::build(&parts, |_| false);
    for key in [&top, &left] {
        let idx = parts.iter().position(|p| p.key == *key).unwrap() as u32;
        assert!(
            mesh.lines.iter().any(|(_, _, part)| *part == idx),
            "{key} is drawn as a line"
        );
        assert!(
            mesh.vertices.iter().all(|v| v.part != idx),
            "{key} has no solid triangles"
        );
    }

    let loaded = Project::load(&s.project.save()).unwrap();
    let loaded_parts = build(&loaded).unwrap();
    assert!(
        loaded_parts
            .iter()
            .find(|p| p.key == top)
            .unwrap()
            .is_null(),
        "the null flag survives save and load"
    );

    s.execute("part.set", &json!({"key": top, "null": false}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let top_back = parts.iter().find(|p| p.key == top).unwrap();
    assert!(!top_back.is_null());
    assert_eq!(top_back.panel.thickness, top_before.panel.thickness);
    assert!(!top_back.panel.material.is_empty());
    assert!(
        parts.iter().find(|p| p.key == left).unwrap().is_null(),
        "the other null panel stays"
    );

    s.execute("part.set", &json!({"key": left, "null": false}))
        .unwrap();
    assert!(
        s.project.part_edits.is_empty(),
        "turning null off drops the empty edit"
    );
}

/// A dimension in percent stores a ratio of the reference part size along the axis and follows
/// the reference when it resizes; setting a millimetre offset removes the percentage.
#[test]
fn percent_dimension_follows_the_reference_size() {
    let mut s = Session::new(Project::new("Percent dimensions"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let cid = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let panel = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [300.0, 400.0], "position": [50.0, 300.0, 100.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let reference = format!("{cid}:left-side");
    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "y", "edge": "low", "reference": reference, "reference_edge": "low", "percent": 25.0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let left = parts.iter().find(|p| p.key == reference).unwrap();
    let p = parts.iter().find(|p| p.id == panel as u32).unwrap();
    let expected = left.origin[1] + left.size[1] * 0.25;
    assert!(
        (p.origin[1] - expected).abs() < 1e-6,
        "25% of the left side: {:?} vs {expected}",
        p.origin
    );
    assert_eq!(s.project.panel_anchors[0].percent, Some(25.0));

    s.execute("cabinet.set", &json!({"id": cid, "height": 1000.0}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let left = parts.iter().find(|p| p.key == reference).unwrap();
    let p = parts.iter().find(|p| p.id == panel as u32).unwrap();
    let expected = left.origin[1] + left.size[1] * 0.25;
    assert!(
        (p.origin[1] - expected).abs() < 1e-6,
        "a height change keeps 25%: {:?} vs {expected}",
        p.origin
    );

    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "y", "edge": "low", "reference": reference, "reference_edge": "high", "percent": 10.0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let left = parts.iter().find(|p| p.key == reference).unwrap();
    let p = parts.iter().find(|p| p.id == panel as u32).unwrap();
    let expected = left.origin[1] + left.size[1] - left.size[1] * 0.10;
    assert!(
        (p.origin[1] - expected).abs() < 1e-6,
        "10% below the high edge: {:?} vs {expected}",
        p.origin
    );

    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "y", "edge": "low", "reference": reference, "reference_edge": "low", "offset": 123.0}),
    )
    .unwrap();
    assert_eq!(s.project.panel_anchors[0].percent, None);
    let parts = build(&s.project).unwrap();
    let left = parts.iter().find(|p| p.key == reference).unwrap();
    let p = parts.iter().find(|p| p.id == panel as u32).unwrap();
    assert!((p.origin[1] - (left.origin[1] + 123.0)).abs() < 1e-6);
}

/// Importing a 3D component into the library and placing it adds a furniture object with the
/// model bounds and source path; the library entry can be removed again.
#[test]
fn component_library_import_and_place_in_part() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/appliances/microwave.glb");
    if !src.is_file() {
        return;
    }
    let mut s = Session::new(Project::new("Components"));
    let name = "Test microwave";
    let _ = s.execute("component.remove", &json!({"name": name}));
    let imported = s
        .execute(
            "component.import",
            &json!({"path": src, "name": name, "category": "Microwave"}),
        )
        .unwrap();
    assert_eq!(imported["component"]["category"], json!("Microwave"));
    let width = imported["component"]["hi"][0].as_f64().unwrap()
        - imported["component"]["lo"][0].as_f64().unwrap();
    assert!(width > 400.0, "width: {width}");
    let placed = s
        .execute(
            "component.add",
            &json!({"name": name, "position": [100.0, 0.0, 200.0]}),
        )
        .unwrap();
    let id = placed["id"].as_u64().unwrap() as u32;
    let list = crate::design::furniture(&s.project);
    let (f, fr) = list
        .iter()
        .find(|(f, _)| f.id == id)
        .expect("the component is a furniture object");
    assert_eq!(f.name, name);
    assert_eq!(f.kind, "Microwave");
    assert!(
        fr.origin[1].abs() < 1e-6,
        "bottom at position: {:?}",
        fr.origin
    );
    assert!(
        crate::library::read(std::path::Path::new(&f.source)).is_ok(),
        "the library file exists: {}",
        f.source
    );
    let removed = s
        .execute("component.remove", &json!({"name": name}))
        .unwrap();
    assert!(
        removed["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != json!(name))
    );
}

/// Driving dimensions by axis set one panel edge from another part edge, update the distance and
/// remove the constraint; a new dimension without offset keeps the current position.
#[test]
fn driving_dimensions_set_edit_and_remove_a_face() {
    let mut s = Session::new(Project::new("Dimensions"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let panel = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [300.0, 400.0],
                "position": [50.0, 300.0, 100.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let top = format!("{id}:top");
    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "y", "edge": "high", "reference": top,
            "reference_edge": "low", "offset": -70.0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!(
        (p.origin[1] + p.size[1] - 712.0).abs() < 1e-6,
        "{:?}",
        p.origin
    );
    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "y", "edge": "high", "reference": top,
            "reference_edge": "low", "offset": -90.0}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!(
        (p.origin[1] + p.size[1] - 692.0).abs() < 1e-6,
        "{:?}",
        p.origin
    );
    assert_eq!(s.project.panel_anchors.len(), 1);

    // A new X dimension against the left side without offset keeps the current x.
    s.execute(
        "panel.dimension",
        &json!({"panel": panel, "axis": "x", "edge": "low", "reference": format!("{id}:left-side")}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|q| q.id == panel).unwrap();
    assert!((p.origin[0] - 50.0).abs() < 1e-6, "{:?}", p.origin);

    s.execute(
        "panel.dimension.remove",
        &json!({"panel": panel, "axis": "y", "edge": "high"}),
    )
    .unwrap();
    assert_eq!(s.project.panel_anchors.len(), 1);
    assert_eq!(s.project.panel_anchors[0].axis, 0);
}

/// Manufacturing methods: the priority decides who runs the full height, and the gola dimensions come from the
/// method, not from constants.
#[test]
fn method_rules_build_the_cabinet() {
    let mut s = Session::new(Project::new("Methods"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.project.methods.push(Method {
        name: "Top bottom".into(),
        priority: Priority::TopBottom,
        ..Default::default()
    });
    s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 500, "material": "Chipboard 16", "method": "Top bottom"})).unwrap();
    let parts = build(&s.project).unwrap();
    let top = parts.iter().find(|p| p.panel.name == "Top panel").unwrap();
    assert!(
        (top.size[0] - 600.0).abs() < 1e-9,
        "the top runs the full width: {:?}",
        top.size
    );
    let side = parts.iter().find(|p| p.panel.name == "Left side").unwrap();
    assert!(
        (side.size[1] - (800.0 - 2.0 * 16.0)).abs() < 1e-9,
        "the sides fit between: {:?}",
        side.size
    );
    // The default method keeps the sides running through.
    s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 500, "material": "Chipboard 16", "position": [700.0, 0.0, 0.0]})).unwrap();
    let parts = build(&s.project).unwrap();
    let top = parts
        .iter()
        .filter(|p| p.panel.name == "Top panel")
        .nth(1)
        .unwrap();
    assert!((top.size[0] - (600.0 - 32.0)).abs() < 1e-9);
    // Gola dimensions come from the method.
    s.project.methods.push(Method {
        name: "Gola 60".into(),
        gola: Some(Gola {
            strip: 60.0,
            lip: 8.0,
            setback: 25.0,
            gap: 30.0,
        }),
        ..Default::default()
    });
    s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 500, "material": "Chipboard 16", "doors": 2, "gola": true, "method": "Gola 60", "position": [1400.0, 0.0, 0.0]})).unwrap();
    let parts = build(&s.project).unwrap();
    let strip = parts
        .iter()
        .find(|p| p.owner == 3 && p.panel.name == "Gola" && (p.size[1] - 16.0).abs() < 1e-9)
        .unwrap();
    assert!(
        (strip.size[2] - 60.0).abs() < 1e-9,
        "the horizontal strip is 60 deep: {:?}",
        strip.size
    );
    // A method that is not in the project is an error, not a silent default.
    assert!(s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 500, "material": "Chipboard 16", "method": "Nope"})).is_err());
    // The revision follows the rules, not the name.
    let mut a = Method {
        name: "A".into(),
        ..Default::default()
    };
    let b = Method {
        name: "B".into(),
        ..Default::default()
    };
    assert_eq!(a.revision(), b.revision());
    a.priority = Priority::TopBottom;
    assert_ne!(a.revision(), b.revision());
}

/// Gola instead of handles: the doors are cut 70 mm at the top, two strips inside make the recess and the door
/// stands 10 mm above the horizontal strip; the overhang makes the doors hang below the carcass.
#[test]
fn gola_cuts_the_doors_and_adds_two_strips() {
    let mut s = Session::new(Project::new("Gola"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 600, "material": "Chipboard 16", "doors": 2, "gola": true})).unwrap();
    let parts = build(&s.project).unwrap();
    let doors: Vec<_> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    assert_eq!(doors.len(), 2);
    // Cut at the top under the 70 mm strips, bottom at the 2 mm gap.
    let top = 800.0 - 16.0 - 70.0 + 10.0;
    assert!(
        doors.iter().all(|d| (d.size[1] - (top - 2.0)).abs() < 1e-9),
        "{:?}",
        doors[0].size
    );
    let gola: Vec<_> = parts.iter().filter(|p| p.panel.name == "Gola").collect();
    assert_eq!(gola.len(), 2, "a horizontal and a vertical strip");
    let floor = gola
        .iter()
        .find(|p| (p.size[1] - 16.0).abs() < 1e-9)
        .expect("the horizontal strip");
    let back = gola
        .iter()
        .find(|p| (p.size[1] - 70.0).abs() < 1e-9)
        .expect("the vertical strip");
    let door_top = doors[0].origin[1] + doors[0].size[1];
    assert!(
        (door_top - (floor.origin[1] + floor.size[1]) - 10.0).abs() < 1e-9,
        "the door stands 10 mm above the floor"
    );
    assert!(
        (back.origin[2] + back.size[2] + 30.0).abs() < 1e-9,
        "the vertical strip is 30 mm behind the front"
    );
    // The overhang makes the doors hang 15 mm below the carcass.
    s.execute("cabinet.set", &json!({"id": 1, "door_overhang": 15}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let door = parts.iter().find(|p| p.kind == Kind::Door).unwrap();
    assert!(
        (door.origin[1] + 15.0 - 2.0).abs() < 1e-9 && (door.size[1] - (top + 13.0)).abs() < 1e-9,
        "{:?} {:?}",
        door.origin,
        door.size
    );
    // Between drawer fronts too: two strips per gap, and the box of the drawer below is shorter.
    s.execute("cabinet.add", &json!({"width": 600, "height": 800, "depth": 600, "material": "Chipboard 16", "drawers": [0, 0, 0], "gola": true})).unwrap();
    let parts = build(&s.project).unwrap();
    let drawer_gola: Vec<_> = parts
        .iter()
        .filter(|p| p.panel.name == "Gola" && p.owner == 2)
        .collect();
    assert_eq!(
        drawer_gola.len(),
        6,
        "a floor and a back in each of the two gaps and above the top drawer"
    );
    let fronts: Vec<_> = parts
        .iter()
        .filter(|p| p.owner == 2 && p.kind == Kind::Drawer)
        .collect();
    assert_eq!(fronts.len(), 3);
}

/// Opening fronts: a double door turns on its outer edges, a drawer takes its box along; two neighbouring doors
/// hinged towards each other hit when open, a lone door doesn't.
#[test]
fn doors_and_drawers_open() {
    use super::motion::{Motion, clashes, motions, moved};
    let mut s = Session::new(Project::new("Open"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 800, "height": 720, "depth": 500, "material": "Chipboard 16", "plinth": 0, "doors": 2})).unwrap();
    let parts = build(&s.project).unwrap();
    let m = motions(&parts, &[]);
    let doors: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].kind == Kind::Door)
        .collect();
    let sides: Vec<f64> = doors
        .iter()
        .map(|&i| match m[i] {
            Some(Motion::Swing { side, .. }) => side,
            _ => 0.0,
        })
        .collect();
    let mut by_x: Vec<(f64, f64)> = doors
        .iter()
        .map(|&i| parts[i].origin[0])
        .zip(sides)
        .collect();
    by_x.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        by_x.iter().map(|d| d.1).collect::<Vec<_>>(),
        [-1.0, 1.0],
        "left leaf on the left hinges, right on the right"
    );
    // Fully open: the left leaf stands out in front of the cabinet along +Z, turned about its front left edge.
    let left = doors
        .iter()
        .copied()
        .min_by(|&a, &b| parts[a].origin[0].total_cmp(&parts[b].origin[0]))
        .unwrap();
    let p = &parts[left];
    // At 90° exactly (the full opening is a bit more).
    let far = moved(
        m[left].unwrap(),
        90.0 / super::motion::DOOR_ANGLE,
        [p.origin[0] + p.size[0], p.origin[1], p.origin[2]],
    );
    let (t, front) = (p.size[2], p.origin[2] + p.size[2]);
    assert!(
        (far[2] - (front + p.size[0])).abs() < 1e-6 && (far[0] - (p.origin[0] + t)).abs() < 1e-6,
        "{far:?}"
    );
    assert!(
        clashes(&parts, &m).is_empty(),
        "the two leaves open away from each other"
    );
    // A drawer: the front and the box behind it slide out together.
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "plinth": 100, "drawers": [0, 0], "position": [900, 0, 0]})).unwrap();
    let parts = build(&s.project).unwrap();
    let m = motions(&parts, &[]);
    let sliding = (0..parts.len())
        .filter(|&i| matches!(m[i], Some(Motion::Slide { .. })))
        .count();
    assert_eq!(
        sliding,
        2 * 6,
        "2 drawers × (front, 2 sides, front and back walls, bottom)"
    );
    // A door hinged on the side of a deeper neighbour (it stands out in front): opened past 90° the door hits it.
    let mut s = Session::new(Project::new("Clash"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute("cabinet.add", &json!({"width": 400, "height": 720, "depth": 500, "material": "Chipboard 16", "plinth": 0, "doors": 1, "position": [0, 0, 500]})).unwrap();
    s.execute("cabinet.add", &json!({"width": 400, "height": 720, "depth": 650, "material": "Chipboard 16", "plinth": 0, "position": [400, 0, 650]})).unwrap();
    let parts = build(&s.project).unwrap();
    let door = (0..parts.len())
        .find(|&i| parts[i].kind == Kind::Door)
        .unwrap();
    let d = &parts[door];
    // A hinge model at the right edge of the door says it opens to the right, towards the neighbour.
    let right = [
        d.origin[0] + d.size[0] - 20.0,
        d.origin[1] + 100.0,
        d.origin[2],
    ];
    let hit = clashes(&parts, &motions(&parts, &[right]));
    assert!(hit.contains(&door), "{hit:?}");
    // Hinged on the left (away from it), nothing is hit.
    assert!(clashes(&parts, &motions(&parts, &[])).is_empty());
}

/// A framed or glazed door leaf is several boards on the same plane: they swing together about the
/// leaf's outer hinge edge.
#[test]
fn framed_door_parts_swing_together() {
    use super::motion::{Motion, clashes, motions};
    let mut s = Session::new(Project::new("Frame door"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16",
                "plinth": 0, "doors": 1, "style": "glass"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let doors: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].kind == Kind::Door)
        .collect();
    assert_eq!(doors.len(), 5, "two stiles, two rails and the glass panel");
    let m = motions(&parts, &[]);
    let first = m[doors[0]];
    assert!(matches!(first, Some(Motion::Swing { .. })), "{first:?}");
    for &i in &doors {
        assert_eq!(m[i], first, "the whole leaf swings together");
    }
    if let Some(Motion::Swing { x, .. }) = first {
        assert!(
            (x - 2.0).abs() < 1e-6,
            "pivot at the leaf's outer edge: {x}"
        );
    }
    assert!(
        clashes(&parts, &m).is_empty(),
        "parts of the same leaf never clash"
    );
}

/// Guide lines: added (the same place twice is one line), moved, removed, saved in the file as "x"/"y"/"z", undone.
#[test]
fn guide_lines() {
    let mut s = Session::new(Project::new("Guides"));
    assert_eq!(
        s.execute("guide.add", &json!({"axis": "x", "at": 500}))
            .unwrap(),
        json!({"index": 0})
    );
    assert_eq!(
        s.execute("guide.add", &json!({"axis": "Z", "at": 300}))
            .unwrap(),
        json!({"index": 1})
    );
    assert_eq!(
        s.execute("guide.add", &json!({"axis": "x", "at": 500.2}))
            .unwrap(),
        json!({"index": 0})
    );
    // The same place again changes nothing: no undo step (undo takes back the Z line).
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.project.guides.len(), 1);
    s.execute("redo", &json!({})).unwrap();
    assert!(
        s.execute("guide.add", &json!({"axis": "w", "at": 1}))
            .is_err()
    );
    s.execute("guide.set", &json!({"index": 0, "at": 650}))
        .unwrap();
    assert_eq!(
        s.project.guides,
        vec![
            Guide {
                axis: 0,
                at: 650.0,
                hidden: false
            },
            Guide {
                axis: 2,
                at: 300.0,
                hidden: false
            }
        ]
    );
    let file = serde_json::to_value(&s.project).unwrap();
    assert_eq!(
        file["guides"],
        json!([{"axis": "x", "at": 650.0}, {"axis": "z", "at": 300.0}])
    );
    assert_eq!(
        Project::load(&file.to_string()).unwrap().guides,
        s.project.guides
    );
    // A project without guide lines doesn't write the field.
    assert!(
        serde_json::to_value(Project::new("Empty"))
            .unwrap()
            .get("guides")
            .is_none()
    );
    // Dragged onto another line of the same axis: they merge.
    s.execute("guide.add", &json!({"axis": "x", "at": 800}))
        .unwrap();
    s.execute("guide.set", &json!({"index": 2, "at": 650.3}))
        .unwrap();
    assert_eq!(s.project.guides.len(), 2);
    s.execute("guide.remove", &json!({"index": 0})).unwrap();
    assert!(s.execute("guide.remove", &json!({"index": 5})).is_err());
    assert_eq!(
        s.project.guides,
        vec![Guide {
            axis: 2,
            at: 300.0,
            hidden: false
        }]
    );
    // Hidden lines stay in the project and are written with the flag; adding one in the same place shows it again.
    s.execute("guide.set", &json!({"index": 0, "hidden": true}))
        .unwrap();
    assert!(s.project.guides[0].hidden && s.project.guides[0].at == 300.0);
    assert_eq!(
        serde_json::to_value(&s.project).unwrap()["guides"],
        json!([{"axis": "z", "at": 300.0, "hidden": true}])
    );
    assert!(
        s.execute("guide.set", &json!({"index": 0, "hidden": 1}))
            .is_err()
    );
    s.execute("guide.add", &json!({"axis": "z", "at": 300}))
        .unwrap();
    assert!(!s.project.guides[0].hidden);
    // A line moved onto a hidden one merges with it, and the result is shown.
    s.execute("guide.add", &json!({"axis": "z", "at": 500}))
        .unwrap();
    s.execute("guide.set", &json!({"index": 0, "hidden": true}))
        .unwrap();
    s.execute("guide.set", &json!({"index": 1, "at": 300.2}))
        .unwrap();
    assert_eq!(
        s.project.guides,
        vec![Guide {
            axis: 2,
            at: 300.0,
            hidden: false
        }]
    );
    s.execute("guide.hide_all", &json!({})).unwrap();
    assert!(s.project.guides[0].hidden);
    s.execute("guide.show_all", &json!({})).unwrap();
    assert!(!s.project.guides[0].hidden);
    s.execute("guide.clear", &json!({})).unwrap();
    assert!(s.project.guides.is_empty());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.project.guides.len(), 1);
}

/// The libraries are global; under `cfg(test)` they live in one scratch folder per process, so the tests that write
/// to them take turns instead of replacing each other's entries.
static LIBRARY: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn library_lock() -> std::sync::MutexGuard<'static, ()> {
    LIBRARY.lock().unwrap_or_else(|e| e.into_inner())
}

/// `catalog` gathers every library in one read-only call: boards, edges, hardware, methods, mounts and templates.
#[test]
fn catalog_gathers_every_library_in_one_call() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Catalog"));
    assert!(
        COMMANDS.iter().any(|(name, _)| *name == "catalog"),
        "the command reference lists it"
    );
    let before = s.project.clone();
    let catalog = s.execute("catalog", &json!({})).unwrap();
    for key in [
        "materials",
        "edges",
        "hardware",
        "methods",
        "mounts",
        "templates",
    ] {
        assert!(catalog.get(key).is_some(), "{key} is in the catalog");
    }
    assert_eq!(catalog["templates"].as_array().unwrap().len(), 8);
    assert!(!catalog["mounts"]["types"].as_array().unwrap().is_empty());
    assert!(!catalog["hardware"].as_array().unwrap().is_empty());
    // Same content as the individual library reads.
    assert_eq!(
        catalog["materials"],
        s.execute("material.library", &json!({})).unwrap()["materials"]
    );
    assert_eq!(
        catalog["edges"],
        s.execute("edge.library", &json!({})).unwrap()["edges"]
    );
    assert_eq!(
        catalog["hardware"],
        s.execute("hardware.library", &json!({})).unwrap()["hardware"]
    );
    assert_eq!(
        catalog["methods"],
        s.execute("method.list", &json!({})).unwrap()["methods"]
    );
    assert_eq!(
        catalog["mounts"],
        s.execute("mount.list", &json!({})).unwrap()
    );
    assert_eq!(s.project, before, "the catalog never touches the project");
}

/// Global board library: add, copy into the project, see whether the copy is current, push the project copy back,
/// remove from the library without touching the project.
#[test]
fn material_library_commands() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Library"));
    let name = "Library chipboard 19 (material test)";
    assert_eq!(
        s.execute("material.status", &json!({})).unwrap(),
        json!({ "materials": [] })
    );
    // Into the global library; every finish field travels with the entry.
    let added = s
        .execute("material.library_add", &json!({"name": name, "thickness": 19, "sheet": [2800, 2070], "coef": 1.1,
            "price": 12.5, "description": "oak veneer, matt", "grain": true, "color": [200, 170, 120],
            "transparency": 15, "gloss": 30}))
        .unwrap();
    assert!(
        added["materials"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == name)
    );
    assert!(
        s.project.materials.is_empty(),
        "the library is not the project"
    );
    // Copy into the project: the same content, and the project list comes back.
    let used = s.execute("material.use", &json!({"name": name})).unwrap();
    assert_eq!(used["material"]["thickness"], 19.0);
    assert_eq!(used["materials"].as_array().unwrap().len(), 1);
    assert_eq!(s.project.materials[0].thickness, 19.0);
    assert_eq!(s.project.materials[0].description, "oak veneer, matt");
    assert!(s.project.materials[0].grain && s.project.materials[0].color == Some([200, 170, 120]));
    assert_eq!(
        s.execute("material.status", &json!({})).unwrap()["materials"],
        json!([{"name": name, "current": true}])
    );
    // Changed in the project: outdated. Using the library entry again replaces the copy instead of adding a second one.
    s.execute("material.set", &json!({"name": name, "price": 1}))
        .unwrap();
    assert_eq!(
        s.execute("material.status", &json!({})).unwrap()["materials"],
        json!([{"name": name, "current": false}])
    );
    s.execute("material.use", &json!({"name": name})).unwrap();
    assert_eq!(s.project.materials.len(), 1);
    assert_eq!(s.project.materials[0].price, 12.5);
    // Changed in the project and pushed: the library takes the project copy and both match again.
    s.execute("material.set", &json!({"name": name, "thickness": 18}))
        .unwrap();
    let pushed = s.execute("material.push", &json!({"name": name})).unwrap();
    assert_eq!(pushed["material"]["thickness"], 18.0);
    assert!(
        pushed["materials"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == name && m["thickness"] == 18.0)
    );
    assert_eq!(
        s.execute("material.status", &json!({})).unwrap()["materials"],
        json!([{"name": name, "current": true}])
    );
    // Removing from the library leaves the project copy alone; only then can't it be used again.
    let left = s
        .execute("material.library_remove", &json!({"name": name}))
        .unwrap();
    assert!(
        !left["materials"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == name)
    );
    assert_eq!(s.project.materials.len(), 1);
    assert_eq!(
        s.execute("material.status", &json!({})).unwrap()["materials"],
        json!([{"name": name, "current": false}])
    );
    build(&s.project).unwrap();
    assert!(
        s.execute("material.use", &json!({"name": name}))
            .unwrap_err()
            .contains("in the library")
    );
}

/// The same round for edge bandings: library, use, status, push, remove.
#[test]
fn edge_library_commands() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Edge library"));
    let name = "Library PVC 2 (edge test)";
    let added = s
        .execute("edge.library_add", &json!({"name": name, "thickness": 2, "width": 23, "price": 0.9,
            "description": "white matt", "texture": "pvc.png", "color": [240, 240, 235], "transparency": 5, "gloss": 10}))
        .unwrap();
    assert!(
        added["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == name)
    );
    assert!(s.project.edges.is_empty());
    let used = s.execute("edge.use", &json!({"name": name})).unwrap();
    assert_eq!(used["edge"]["width"], 23.0);
    assert_eq!(used["edges"].as_array().unwrap().len(), 1);
    assert_eq!(
        (
            s.project.edges[0].thickness,
            s.project.edges[0].texture.as_deref()
        ),
        (2.0, Some("pvc.png"))
    );
    assert_eq!(
        s.execute("edge.status", &json!({})).unwrap()["edges"],
        json!([{"name": name, "current": true}])
    );
    // The project copy differs: outdated; pushing it back makes the library match.
    s.execute("edge.set", &json!({"name": name, "price": 2.0}))
        .unwrap();
    assert_eq!(
        s.execute("edge.status", &json!({})).unwrap()["edges"],
        json!([{"name": name, "current": false}])
    );
    let pushed = s.execute("edge.push", &json!({"name": name})).unwrap();
    assert_eq!(pushed["edge"]["price"], 2.0);
    assert!(
        pushed["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == name && e["price"] == 2.0)
    );
    assert_eq!(
        s.execute("edge.status", &json!({})).unwrap()["edges"],
        json!([{"name": name, "current": true}])
    );
    // Out of the library: the project keeps its banding and still builds.
    s.execute("edge.library_remove", &json!({"name": name}))
        .unwrap();
    assert_eq!(s.project.edges.len(), 1);
    build(&s.project).unwrap();
    assert!(
        s.execute("edge.use", &json!({"name": name}))
            .unwrap_err()
            .contains("in the library")
    );
    assert!(
        s.execute("edge.push", &json!({"name": "no such band"}))
            .unwrap_err()
            .contains("no edge banding")
    );
}

/// Library commands change a file of the machine, never the project: no undo step is spent on them.
#[test]
fn library_commands_leave_no_undo_step() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Undo"));
    s.execute(
        "material.add",
        &json!({"name": "Undo board 16", "thickness": 16}),
    )
    .unwrap();
    let before = s.project.clone();
    s.execute(
        "material.library_add",
        &json!({"name": "Undo board library 16", "thickness": 16}),
    )
    .unwrap();
    s.execute(
        "edge.library_add",
        &json!({"name": "Undo band library 2", "thickness": 2}),
    )
    .unwrap();
    s.execute(
        "material.library_remove",
        &json!({"name": "Undo board library 16"}),
    )
    .unwrap();
    assert_eq!(s.project, before);
    // Undo takes back material.add, not one of the library commands.
    s.execute("undo", &json!({})).unwrap();
    assert!(s.project.materials.is_empty());
}

/// A library entry is validated before it is written, and so is a project copy on its way to the library.
#[test]
fn library_validation_rejects_bad_entries() {
    let _library = library_lock();
    let mut s = Session::new(Project::new("Validation"));
    // A board: a name, positive sizes, non-negative money and weight, per-cent finishes.
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "", "thickness": 18})
        )
        .unwrap_err()
        .contains("needs a name")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad thickness board", "thickness": 0})
        )
        .unwrap_err()
        .contains("greater than zero")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad sheet board", "thickness": 18, "sheet": [0, 2070]})
        )
        .unwrap_err()
        .contains("greater than zero")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad factor board", "thickness": 18, "coef": 0})
        )
        .unwrap_err()
        .contains("greater than zero")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad price board", "thickness": 18, "price": -1})
        )
        .unwrap_err()
        .contains("cannot be negative")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad weight board", "thickness": 18, "weight": -1})
        )
        .unwrap_err()
        .contains("cannot be negative")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad transparency board", "thickness": 18, "transparency": 101})
        )
        .unwrap_err()
        .contains("0 to 100")
    );
    assert!(
        s.execute(
            "material.library_add",
            &json!({"name": "Bad gloss board", "thickness": 18, "gloss": -1})
        )
        .unwrap_err()
        .contains("0 to 100")
    );
    // An edge banding has no sheet and no factor, the rest of the rules is the same.
    assert!(
        s.execute("edge.library_add", &json!({"name": " ", "thickness": 2}))
            .unwrap_err()
            .contains("needs a name")
    );
    assert!(
        s.execute(
            "edge.library_add",
            &json!({"name": "Bad thickness band", "thickness": 0})
        )
        .unwrap_err()
        .contains("greater than zero")
    );
    assert!(
        s.execute(
            "edge.library_add",
            &json!({"name": "Bad price band", "thickness": 2, "price": -0.1})
        )
        .unwrap_err()
        .contains("cannot be negative")
    );
    assert!(
        s.execute(
            "edge.library_add",
            &json!({"name": "Bad transparency band", "thickness": 2, "transparency": 100.5})
        )
        .unwrap_err()
        .contains("0 to 100")
    );
    assert!(
        s.execute(
            "edge.library_add",
            &json!({"name": "Bad gloss band", "thickness": 2, "gloss": 200})
        )
        .unwrap_err()
        .contains("0 to 100")
    );
    // Nothing reached the library or the project.
    assert!(
        catalog::load_materials()
            .iter()
            .all(|m| !m.name.starts_with("Bad "))
    );
    assert!(
        catalog::load_edges()
            .iter()
            .all(|e| !e.name.starts_with("Bad "))
    );
    assert!(s.project.materials.is_empty() && s.project.edges.is_empty());
    // A project material that breaks the library's rules is refused on push.
    s.execute(
        "material.add",
        &json!({"name": "Bad push board", "thickness": 16, "gloss": 150}),
    )
    .unwrap();
    assert!(
        s.execute("material.push", &json!({"name": "Bad push board"}))
            .unwrap_err()
            .contains("0 to 100")
    );
}

/// The new library fields travel in the `.dcraft` file; a project written before them loads as an opaque matte board.
#[test]
fn material_library_fields_survive_the_project_file() {
    let mut s = Session::new(Project::new("Finishes"));
    s.execute("material.add", &json!({"name": "Roundtrip oak 19", "article": "O19", "thickness": 19, "sheet": [2800, 2070],
        "coef": 1.15, "price": 21.0, "weight": 8.0, "description": "oak veneer, matt", "grain": true,
        "color": [200, 170, 120], "transparency": 15, "gloss": 30})).unwrap();
    s.execute("edge.add", &json!({"name": "Roundtrip band 2", "thickness": 2, "width": 23, "price": 0.9,
        "description": "oak", "texture": "oak.png", "color": [190, 150, 100], "transparency": 5, "gloss": 20})).unwrap();
    let file = s.project.save();
    assert!(
        file.contains("\"grain\": true") && file.contains("\"description\": \"oak veneer, matt\""),
        "{file}"
    );
    let back = Project::load(&file).unwrap();
    assert_eq!(back, s.project);
    assert_eq!(back.materials[0].color, Some([200, 170, 120]));
    assert_eq!(back.materials[0].thickness, 19.0);
    assert_eq!(back.edges[0].texture.as_deref(), Some("oak.png"));
    assert_eq!(
        (back.edges[0].transparency, back.edges[0].gloss),
        (5.0, 20.0)
    );
    // An old project has none of the fields: it loads as an uncoloured, opaque, matte board with no grain.
    let old = Project::load(r#"{"format":"dowel-craft/2","name":"Old","materials":[{"name":"Grey 16","thickness":16}]}"#).unwrap();
    assert_eq!(old.materials[0].description, "");
    assert!(!old.materials[0].grain && old.materials[0].color.is_none());
    assert_eq!(
        (old.materials[0].transparency, old.materials[0].gloss),
        (0.0, 0.0)
    );
}

/// A board and a banding for the sliding-door tests.
fn sliding_session() -> Session {
    let mut s = Session::new(Project::new("Sliding"));
    s.execute(
        "material.add",
        &json!({"name": "Sliding board 18", "thickness": 18}),
    )
    .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "Sliding PVC 2", "thickness": 2, "width": 19}),
    )
    .unwrap();
    s
}

/// Two leaves: the width formula, the track and clearance heights, both tracks in Z and the hardware models.
#[test]
fn sliding_two_leaves_layout_and_hardware() {
    let mut s = sliding_session();
    let response = s
        .execute("sliding_door.add", &json!({
            "position": [0, 0, 0], "opening_w": 1800, "opening_h": 2000,
            "material": "Sliding board 18", "edge": "Sliding PVC 2", "n": 2, "overlap": 50, "tracks": 2
        }))
        .unwrap();
    assert_eq!(response["leaf"]["width"], 925.0);
    assert_eq!(response["leaf"]["height"], 1920.0);
    assert_eq!(response["track_len"], 1820.0);
    assert_eq!(response["track_depth"], 46.0);
    let parts = build(&s.project).unwrap();
    let leaves: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Sliding).collect();
    assert_eq!(leaves.len(), 2);
    assert_eq!(leaves[0].size, [925.0, 1920.0, 18.0]);
    assert_eq!(leaves[0].origin[0], 0.0);
    // The second leaf overlaps the first by 50 mm and takes the back track: 18 + 10 mm behind it.
    assert!((leaves[1].origin[0] - 875.0).abs() < 1e-6);
    assert!((leaves[1].origin[2] - leaves[0].origin[2]).abs() > 27.0);
    assert_eq!(leaves[0].panel.name, "Sliding door");
    assert_eq!(leaves[0].panel.edges.len(), 4);
    // Hardware reaches the furniture list (tracks, rollers, anti-jump, floor guides and stoppers).
    let models = furniture(&s.project);
    assert_eq!(models.len(), 12);
    assert!(
        models
            .iter()
            .all(|(f, _)| f.kind == "Sliding door hardware")
    );
    assert!(models.iter().any(|(f, _)| f.name == "Sliding top track"));
}

/// Three leaves on three tracks: the width formula and a different track for every leaf.
#[test]
fn sliding_three_leaves_layout() {
    let mut s = sliding_session();
    let response = s
        .execute(
            "sliding_door.add",
            &json!({
                "position": [0, 0, 0], "opening_w": 1800, "opening_h": 2000,
                "material": "Sliding board 18", "n": 3, "overlap": 50, "tracks": 3
            }),
        )
        .unwrap();
    let width = response["leaf"]["width"].as_f64().unwrap();
    assert!((width - 1900.0 / 3.0).abs() < 1e-6, "{width}");
    let parts = build(&s.project).unwrap();
    let leaves: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Sliding).collect();
    assert_eq!(leaves.len(), 3);
    let z: Vec<f64> = leaves.iter().map(|p| p.origin[2]).collect();
    assert!(
        (z[0] - z[1]).abs() > 27.0 && (z[1] - z[2]).abs() > 27.0,
        "{z:?}"
    );
    assert!((leaves[2].origin[0] + leaves[2].size[0] - 1800.0).abs() < 1e-6);
}

/// Below the minimum overlap the command is refused and nothing changes.
#[test]
fn sliding_overlap_below_the_minimum_is_rejected() {
    let mut s = sliding_session();
    let before = s.project.clone();
    let error = s
        .execute(
            "sliding_door.add",
            &json!({
                "position": [0, 0, 0], "opening_w": 1800, "opening_h": 2000,
                "material": "Sliding board 18", "n": 2, "overlap": 19, "tracks": 2
            }),
        )
        .unwrap_err();
    assert!(error.contains("overlap"), "{error}");
    assert_eq!(s.project, before);
    assert!(s.project.sliding.is_empty());
}

/// A zero opening is refused with a message about the opening.
#[test]
fn sliding_invalid_opening_is_rejected() {
    let mut s = sliding_session();
    let error = s
        .execute(
            "sliding_door.add",
            &json!({
                "position": [0, 0, 0], "opening_w": 0, "opening_h": 2000,
                "material": "Sliding board 18", "n": 2
            }),
        )
        .unwrap_err();
    assert!(error.contains("greater than zero"), "{error}");
    assert!(s.project.sliding.is_empty());
}

/// A sliding system placed by a front-view point takes the nearest opening (the GUI door tool).
#[test]
fn sliding_from_an_opening_point() {
    let mut s = sliding_session();
    s.execute(
        "cabinet.add",
        &json!({
            "width": 1200, "height": 2000, "depth": 600, "material": "Sliding board 18", "plinth": 0
        }),
    )
    .unwrap();
    s.execute("sliding_door.add", &json!({
        "at": [600, 1000], "material": "Sliding board 18", "edge": "Sliding PVC 2", "n": 2, "tracks": 2, "overlap": 50
    }))
    .unwrap();
    let system = &s.project.sliding[0];
    assert_eq!(system.position[2], 0.0);
    assert!(system.position[0] > 0.0 && system.opening_w > 1000.0 && system.opening_h > 1900.0);
    assert_eq!(
        build(&s.project)
            .unwrap()
            .iter()
            .filter(|p| p.kind == Kind::Sliding)
            .count(),
        2
    );
}

/// The system survives the .dcraft round trip and still builds the same leaves.
#[test]
fn sliding_project_round_trip() {
    let mut s = sliding_session();
    s.execute("sliding_door.add", &json!({
        "position": [100, 0, 600], "opening_w": 2400, "opening_h": 2300,
        "material": "Sliding board 18", "edge": "Sliding PVC 2", "n": 2, "overlap": 60, "tracks": 2,
        "hardware_kit": "Sliding kit 120"
    }))
    .unwrap();
    let file = s.project.save();
    assert!(file.contains("\"sliding\""), "{file}");
    let back = Project::load(&file).unwrap();
    assert_eq!(back, s.project);
    assert_eq!(back.sliding[0].hardware_kit, "Sliding kit 120");
    assert_eq!(build(&back).unwrap(), build(&s.project).unwrap());
}

/// A board for the mounting tests.
fn mount_session() -> Session {
    let mut s = Session::new(Project::new("Mounting"));
    s.execute(
        "material.add",
        &json!({"name": "Mount board 18", "thickness": 18}),
    )
    .unwrap();
    s
}

/// Every mount type goes through cabinet.add and the part file unchanged.
#[test]
fn mount_types_round_trip() {
    let mut s = mount_session();
    for (i, kind) in MountKind::ALL.iter().enumerate() {
        let mut args = json!({
            "width": 600, "height": 720, "depth": 560, "material": "Mount board 18",
            "position": [i as f64 * 700.0, 0.0, 0.0],
            "mount": kind.as_str(),
            "mount_height": 200,
        });
        // The hardware a type needs is given explicitly, as mount.validate asks for it.
        match kind {
            MountKind::FrenchCleat => args["cleat"] = json!({"length": 600, "height": 80}),
            MountKind::HangingRail => args["rail"] = json!({"length": 600, "height": 25}),
            MountKind::Anchored => {
                args["anchor"] = json!({"count": 4, "setback": 5, "diameter": 5})
            }
            _ => {}
        }
        let id = s.execute("cabinet.add", &args).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.mount, *kind);
        assert_eq!(c.mount_kind(), *kind);
    }
    let file = s.project.save();
    let back = Project::load(&file).unwrap();
    assert_eq!(back, s.project);
    assert!(
        MountKind::ALL
            .iter()
            .all(|kind| back.cabinets.iter().any(|c| c.mount == *kind))
    );
}

/// A file written before mounting has no field: such a cabinet stands on the floor and the file keeps its shape.
#[test]
fn old_cabinets_mount_as_standing() {
    let old = Project::load(
        r#"{"format":"dowel-craft/2","name":"Old","materials":[{"name":"Old board 18","thickness":18}],"cabinets":[{"id":1,"width":600,"height":720,"depth":560,"material":"Old board 18"}]}"#,
    )
    .unwrap();
    let c = &old.cabinets[0];
    assert_eq!(c.mount, MountKind::Standing);
    assert_eq!((c.mount_clearance, c.mount_height), (0.0, 0.0));
    assert!(c.anchor.is_none() && c.rail.is_none() && c.cleat.is_none());
    let file = old.save();
    assert!(!file.contains("mount"), "{file}");
}

/// legs: true means the adjustable-legs mount; an explicit mount is not overridden.
#[test]
fn legs_mean_adjustable_legs_and_explicit_mounts_win() {
    let mut s = mount_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18", "plinth": 100, "legs": true}),
    )
    .unwrap();
    assert_eq!(
        s.project.cabinets[0].mount,
        MountKind::Standing,
        "the field stays unset, as in old files"
    );
    assert_eq!(
        s.project.cabinets[0].mount_kind(),
        MountKind::AdjustableLegs
    );
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18", "plinth": 100, "legs": true,
            "mount": "french_cleat", "cleat": {"length": 600}}),
    )
    .unwrap();
    assert_eq!(s.project.cabinets[1].mount_kind(), MountKind::FrenchCleat);
    // The leg models are counted once; the mount does not add a second set of adjustable legs.
    let hw = hardware(&s.project).unwrap();
    assert!(
        !hw.iter().any(|(name, _)| name == "Adjustable leg"),
        "{hw:?}"
    );
    assert_eq!(
        hw.iter()
            .find(|(name, _)| name == "Adjustable leg 100 mm")
            .map(|r| r.1),
        Some(8),
        "{hw:?}"
    );
    assert_eq!(
        hw.iter()
            .find(|(name, _)| name == "French cleat 1200")
            .map(|r| r.1),
        Some(1)
    );
}

/// Mount hardware joins the estimate with whole counts, the same on every call.
#[test]
fn mount_hardware_enters_the_estimate() {
    let mut s = mount_session();
    let add = |s: &mut Session, extra: Value| {
        let mut args =
            json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18"});
        args["mount"] = extra["mount"].clone();
        for key in ["anchor", "rail", "cleat", "mount_clearance", "width"] {
            if let Some(v) = extra.get(key) {
                args[key] = v.clone();
            }
        }
        s.execute("cabinet.add", &args).unwrap();
    };
    add(&mut s, json!({"mount": "anchored", "anchor": {"count": 6}}));
    add(
        &mut s,
        json!({"mount": "french_cleat", "cleat": {"length": 2500}, "width": 1300}),
    );
    add(
        &mut s,
        json!({"mount": "hanging_rail", "rail": {"length": 4100}, "width": 1300}),
    );
    add(&mut s, json!({"mount": "suspended", "width": 1600}));
    add(&mut s, json!({"mount": "adjustable_legs", "width": 1200}));
    add(&mut s, json!({"mount": "built_in"}));
    add(&mut s, json!({"mount": "island", "width": 900}));
    add(&mut s, json!({"mount": "standing", "width": 900}));
    let hw = hardware(&s.project).unwrap();
    assert_eq!(
        hw,
        hardware(&s.project).unwrap(),
        "the counts do not depend on the call"
    );
    let count = |name: &str| hw.iter().find(|(k, _)| k == name).map_or(0, |r| r.1);
    // 6 anchors + 3 cleats and 3 rails with 4 screws each + 4 built-in screws.
    assert_eq!(count("Screw 5x50"), 6 + 12 + 12 + 4, "{hw:?}");
    assert_eq!(count("French cleat 1200"), 3, "{hw:?}");
    assert_eq!(count("Hanging rail 2000"), 3, "{hw:?}");
    assert_eq!(count("Suspension rod"), 6, "{hw:?}");
    assert_eq!(count("Ceiling plate"), 6, "{hw:?}");
    assert_eq!(count("Adjustable leg"), 6, "{hw:?}");
    assert_eq!(count("Dowel 8x30"), 4, "{hw:?}");
    assert!(
        hw.iter()
            .any(|(name, n)| name == "Suspension rod" && *n == 6)
    );
}

/// mount.list reports every type with its place and hardware plus the default fields.
#[test]
fn mount_list_reports_types_defaults_and_hardware() {
    let mut s = mount_session();
    let list = s.execute("mount.list", &json!({})).unwrap();
    let types = list["types"].as_array().unwrap();
    assert_eq!(types.len(), MountKind::ALL.len());
    let kinds: Vec<&str> = types.iter().map(|t| t["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        MountKind::ALL
            .iter()
            .map(MountKind::as_str)
            .collect::<Vec<_>>()
    );
    assert_eq!(list["defaults"]["mount"], "standing");
    assert_eq!(list["defaults"]["mount_clearance"], 0.0);
    assert_eq!(list["defaults"]["cleat"]["height"], 80.0);
    assert_eq!(list["defaults"]["rail"]["height"], 25.0);
    let hardware = |kind: &str| -> Vec<String> {
        types.iter().find(|t| t["kind"] == kind).unwrap()["hardware"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(hardware("standing"), Vec::<String>::new());
    assert_eq!(
        hardware("french_cleat"),
        vec!["French cleat 1200".to_string(), "Screw 5x50".to_string()]
    );
    assert_eq!(
        hardware("suspended"),
        vec!["Suspension rod".to_string(), "Ceiling plate".to_string()]
    );
    assert!(
        types.iter().find(|t| t["kind"] == "suspended").unwrap()["needs_ceiling"]
            .as_bool()
            .unwrap()
    );
    assert!(
        types.iter().find(|t| t["kind"] == "anchored").unwrap()["needs_wall"]
            .as_bool()
            .unwrap()
    );
}

/// mount.validate checks the place and the fields without changing the project.
#[test]
fn mount_validation_reports_place_and_fields() {
    let mut s = mount_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18",
                "mount": "anchored", "anchor": {"count": 4}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let codes = |v: &Value| -> Vec<String> {
        v["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["code"].as_str().unwrap().to_string())
            .collect()
    };
    let before = s.project.clone();
    // In a normal room the mount is valid; the cabinet is read from the project.
    let ok = s.execute("mount.validate", &json!({"id": id})).unwrap();
    assert_eq!(ok["valid"], true, "{ok}");
    assert_eq!(ok["mount"], "anchored");
    // A wall mount without a wall and a ceiling mount without a ceiling are errors.
    let no_wall = s
        .execute("mount.validate", &json!({"id": id, "wall": false}))
        .unwrap();
    assert_eq!(no_wall["valid"], false);
    assert!(
        codes(&no_wall).contains(&"mount-wall".to_string()),
        "{no_wall}"
    );
    let no_ceiling = s
        .execute(
            "mount.validate",
            &json!({"mount": "suspended", "ceiling": false}),
        )
        .unwrap();
    assert!(
        codes(&no_ceiling).contains(&"mount-ceiling".to_string()),
        "{no_ceiling}"
    );
    // A negative clearance and one wider than a fixing bridges are errors.
    assert!(
        codes(
            &s.execute(
                "mount.validate",
                &json!({"mount": "anchored", "mount_clearance": -1})
            )
            .unwrap()
        )
        .contains(&"mount-clearance".to_string())
    );
    assert!(
        codes(
            &s.execute(
                "mount.validate",
                &json!({"mount": "anchored", "mount_clearance": 250})
            )
            .unwrap()
        )
        .contains(&"mount-clearance".to_string())
    );
    // A cleat and a rail must be given, not assumed.
    assert!(
        codes(
            &s.execute("mount.validate", &json!({"mount": "french_cleat"}))
                .unwrap()
        )
        .contains(&"mount-cleat".to_string())
    );
    assert!(
        codes(
            &s.execute("mount.validate", &json!({"mount": "hanging_rail"}))
                .unwrap()
        )
        .contains(&"mount-rail".to_string())
    );
    assert!(
        codes(
            &s.execute(
                "mount.validate",
                &json!({"mount": "french_cleat", "cleat": {"height": 0}})
            )
            .unwrap()
        )
        .contains(&"mount-cleat".to_string())
    );
    // A mount point above the cabinet and an anchor that cannot hold are errors too.
    assert!(
        codes(
            &s.execute(
                "mount.validate",
                &json!({"mount": "anchored", "mount_height": 800})
            )
            .unwrap()
        )
        .contains(&"mount-height".to_string())
    );
    assert!(
        codes(
            &s.execute(
                "mount.validate",
                &json!({"mount": "anchored", "anchor": {"diameter": 0}})
            )
            .unwrap()
        )
        .contains(&"mount-anchor".to_string())
    );
    // A candidate with legs behaves as adjustable legs.
    let candidate = s.execute("mount.validate", &json!({"legs": true})).unwrap();
    assert_eq!(
        (candidate["valid"].as_bool(), candidate["mount"].as_str()),
        (Some(true), Some("adjustable_legs"))
    );
    // Validation never mutates the project; cabinet.set accepts the fields and validate reads them back.
    assert_eq!(s.project, before);
    s.execute("cabinet.set", &json!({"id": id, "mount_clearance": -3}))
        .unwrap();
    assert!(
        codes(&s.execute("mount.validate", &json!({"id": id})).unwrap())
            .contains(&"mount-clearance".to_string())
    );
}

/// `template.list` reports the eight presets in the order the wizard shows them.
#[test]
fn template_list_reports_the_eight_presets() {
    assert!(
        COMMANDS.iter().any(|(name, _)| *name == "template.list"),
        "the command reference lists it"
    );
    let mut s = mount_session();
    let list = s.execute("template.list", &json!({})).unwrap();
    let items = list["templates"].as_array().unwrap();
    assert_eq!(items.len(), 8);
    let ids: Vec<&str> = items.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "high_cabinet",
            "base_drawers",
            "base_doors",
            "sink_unit",
            "oven_tower",
            "island",
            "pantry",
            "sliding_wardrobe",
        ]
    );
    assert!(
        items
            .iter()
            .all(|t| t["name"].as_str().is_some_and(|n| !n.is_empty()))
    );
    assert!(items.iter().all(|t| t["command"] == "cabinet.add"));
    let base = items.iter().find(|t| t["id"] == "base_drawers").unwrap();
    assert_eq!(
        (base["part_kind"].as_str(), base["drawers"].as_u64()),
        (Some("basic"), Some(3))
    );
    assert_eq!(base["mount"], "standing");
    let high = items.iter().find(|t| t["id"] == "high_cabinet").unwrap();
    assert_eq!(
        (
            high["width"].as_f64(),
            high["height"].as_f64(),
            high["depth"].as_f64()
        ),
        (Some(600.0), Some(720.0), Some(320.0))
    );
    assert_eq!(high["mount"], "hanging_rail");
    let wardrobe = items
        .iter()
        .find(|t| t["id"] == "sliding_wardrobe")
        .unwrap();
    assert_eq!(
        (
            wardrobe["door_type"].as_str(),
            wardrobe["door_leaves"].as_u64()
        ),
        (Some("sliding"), Some(2))
    );
}

/// Every preset turns into a valid add command and the part keeps the wizard fields.
#[test]
fn templates_produce_valid_add_parameters() {
    let create = |t: &templates::Template| -> (Session, Value) {
        let mut s = Session::new(Project::new(t.name));
        s.execute(
            "material.add",
            &json!({"name": "Template board 18", "thickness": 18}),
        )
        .unwrap();
        let (cmd, params) = t.add_command("Template board 18");
        assert_eq!(cmd, t.command(), "{}", t.id);
        let out = s
            .execute(cmd, &params)
            .unwrap_or_else(|e| panic!("{}: {e}", t.id));
        build(&s.project).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        (s, out)
    };
    for t in templates::all() {
        let (mut s, out) = create(&t);
        let id = out["id"].as_u64().unwrap() as u32;
        match t.part_kind {
            templates::PartKind::Basic | templates::PartKind::WithDoors => {
                let mount = s.execute("mount.validate", &json!({"id": id})).unwrap();
                assert_eq!(mount["valid"], true, "{}: {mount}", t.id);
                let c = s
                    .project
                    .cabinets
                    .iter()
                    .find(|c| c.id == id)
                    .unwrap_or_else(|| panic!("{}: no cabinet", t.id));
                assert_eq!(
                    (c.width, c.height, c.depth, c.plinth),
                    (t.width, t.height, t.depth, t.plinth),
                    "{}",
                    t.id
                );
                assert_eq!(c.mount, t.mount, "{}", t.id);
                assert_eq!(c.drawers.len(), t.drawers as usize, "{}", t.id);
                if t.door_type == templates::DoorType::Sliding {
                    assert_eq!(s.project.sliding.len(), 1, "{}", t.id);
                    assert_eq!(c.doors, 0, "{}", t.id);
                } else {
                    let doors = if t.door_type == templates::DoorType::Hinged {
                        t.doors
                    } else {
                        0
                    };
                    assert_eq!(c.doors, doors, "{}", t.id);
                }
            }
            templates::PartKind::Corner => {
                let c = s
                    .project
                    .corners
                    .iter()
                    .find(|c| c.id == id)
                    .unwrap_or_else(|| panic!("{}: no corner unit", t.id));
                assert_eq!(
                    (c.width_x, c.width_z, c.height, c.depth),
                    (t.width, t.corner_width_z, t.height, t.depth),
                    "{}",
                    t.id
                );
            }
            templates::PartKind::Countertop => {
                let c = s
                    .project
                    .countertops
                    .iter()
                    .find(|c| c.id == id)
                    .unwrap_or_else(|| panic!("{}: no countertop", t.id));
                assert_eq!((c.length, c.depth), (t.width, t.depth), "{}", t.id);
            }
        }
    }
    // The same fields also cover the two other part kinds the wizard can start from.
    let corner = templates::Template {
        id: "corner_test",
        name: "Corner unit",
        part_kind: templates::PartKind::Corner,
        width: 900.0,
        corner_width_z: 950.0,
        height: 820.0,
        depth: 560.0,
        plinth: 100.0,
        door_type: templates::DoorType::Hinged,
        door_leaves: 2,
        doors: 2,
        drawers: 0,
        mount: MountKind::Standing,
    };
    let (s, _) = create(&corner);
    assert_eq!(
        (s.project.corners[0].width_x, s.project.corners[0].width_z),
        (900.0, 950.0)
    );
    let counter = templates::Template {
        id: "counter_test",
        name: "Countertop",
        part_kind: templates::PartKind::Countertop,
        width: 1800.0,
        depth: 600.0,
        ..corner
    };
    let (s, _) = create(&counter);
    assert_eq!(
        (
            s.project.countertops[0].length,
            s.project.countertops[0].depth
        ),
        (1800.0, 600.0)
    );
}

/// The nested mount objects go through `cabinet.set` and the file unchanged.
#[test]
fn mount_fields_round_trip_through_cabinet_set() {
    let mut s = mount_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 900, "height": 720, "depth": 560, "material": "Mount board 18"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "cabinet.set",
        &json!({
            "id": id,
            "mount": "hanging_rail",
            "mount_clearance": 12.5,
            "mount_height": 180.0,
            "anchor": {"setback": 4.0, "count": 6, "diameter": 5.0},
            "rail": {"length": 700.0, "height": 25.0, "offset": 8.0},
            "cleat": {"length": 500.0, "height": 80.0, "offset": 3.0},
        }),
    )
    .unwrap();
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.mount_kind(), MountKind::HangingRail);
    assert_eq!((c.mount_clearance, c.mount_height), (12.5, 180.0));
    assert_eq!(
        c.anchor,
        Some(Anchor {
            setback: 4.0,
            count: 6,
            diameter: 5.0
        })
    );
    assert_eq!(
        c.rail,
        Some(Cleat {
            length: 700.0,
            height: 25.0,
            offset: 8.0
        })
    );
    assert_eq!(
        c.cleat,
        Some(Cleat {
            length: 500.0,
            height: 80.0,
            offset: 3.0
        })
    );
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    let c = &back.cabinets[0];
    assert_eq!(c.mount_kind(), MountKind::HangingRail);
    assert_eq!(c.rail.map(|r| r.length_for(c.width)), Some(700.0));
    assert_eq!(c.cleat.map(|r| r.length_for(c.width)), Some(500.0));
}
/// A board for the front style tests.
fn front_style_session() -> Session {
    let mut s = Session::new(Project::new("Fronts"));
    s.execute(
        "material.add",
        &json!({"name": "Front board 18", "thickness": 18}),
    )
    .unwrap();
    s
}

/// A file written before door styles has no style or handle fields: such a cabinet loads flat and handleless.
#[test]
fn old_cabinets_load_flat_with_no_handle() {
    let old = Project::load(
        r#"{"format":"dowel-craft/2","name":"Old fronts","materials":[{"name":"Old front board 18","thickness":18}],"cabinets":[{"id":1,"width":600,"height":720,"depth":560,"material":"Old front board 18","doors":2}]}"#,
    )
    .unwrap();
    let c = &old.cabinets[0];
    assert_eq!((c.style, c.handle), (DoorStyle::Flat, HandleKind::None));
    assert_eq!(
        (c.handle_length, c.handle_position),
        (fronts::DEFAULT_HANDLE_LENGTH, HandlePosition::Top)
    );
    assert_eq!(
        (c.door_style(), c.handle_kind()),
        (DoorStyle::Flat, HandleKind::None)
    );
    let file = old.save();
    assert!(
        !file.contains("\"style\"") && !file.contains("\"handle\"") && !file.contains("\"fronts\""),
        "{file}"
    );
}

/// The style, handle, length and position go through cabinet.add, cabinet.set and the part file unchanged.
#[test]
fn door_style_and_handle_round_trip() {
    let mut s = front_style_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Front board 18", "doors": 2,
                "style": "frame", "handle": "bar", "handle_length": 192, "handle_position": "middle"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c = &s.project.cabinets[0];
    assert_eq!(
        (c.style, c.handle, c.handle_length, c.handle_position),
        (
            DoorStyle::Frame,
            HandleKind::Bar,
            192.0,
            HandlePosition::Middle
        )
    );
    assert_eq!(c.door_style(), DoorStyle::Frame);
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    s.execute(
        "cabinet.set",
        &json!({"id": id, "style": "glass", "handle": "knob"}),
    )
    .unwrap();
    let c = &s.project.cabinets[0];
    assert_eq!((c.style, c.handle), (DoorStyle::Glass, HandleKind::Knob));
    // The gola profile is reachable from the style or the handle kind; either way it replaces the handles.
    s.execute("cabinet.set", &json!({"id": id, "style": "gola"}))
        .unwrap();
    assert!(s.project.cabinets[0].gola);
    assert_eq!(
        (
            s.project.cabinets[0].door_style(),
            s.project.cabinets[0].handle_kind()
        ),
        (DoorStyle::Gola, HandleKind::Gola)
    );
    s.execute("cabinet.set", &json!({"id": id, "gola": false}))
        .unwrap();
    assert_eq!(
        (s.project.cabinets[0].style, s.project.cabinets[0].gola),
        (DoorStyle::Flat, false)
    );
    assert_eq!(
        s.project.cabinets[0].handle,
        HandleKind::Knob,
        "the handle is kept when the profile goes"
    );
    s.execute("cabinet.set", &json!({"id": id, "handle": "gola"}))
        .unwrap();
    assert!(s.project.cabinets[0].gola);
    assert!(Project::load(&s.project.save()).is_ok());
}

/// Per-front overrides: a leaf takes its own size and shift, round-trips through the file and is found by a point.
#[test]
fn front_overrides_round_trip_and_resize_the_leaf() {
    let mut s = front_style_session();
    let id = s
        .execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2}))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    // The second leaf: 380 × 1900, 10 mm right and 10 mm up from where the generator put it.
    s.execute("cabinet.set", &json!({"id": id, "fronts": [{"index": 1, "width": 380.0, "height": 1900.0, "x": 10.0, "y": 10.0}]}))
        .unwrap();
    let fronts = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(fronts.len(), 2);
    assert_eq!((fronts[0].index, fronts[0].kind), (0, FrontKind::Door));
    assert!(
        (fronts[1].x - 411.0).abs() < 1e-6 && (fronts[1].y - 12.0).abs() < 1e-6,
        "{:?}",
        fronts[1]
    );
    assert!((fronts[1].w - 380.0).abs() < 1e-6 && (fronts[1].h - 1900.0).abs() < 1e-6);
    assert!(
        (fronts[0].w - 397.0).abs() < 1e-6,
        "the other leaf stays as generated"
    );
    assert_eq!(
        fronts::front_at(&s.project, &s.project.cabinets[0], [600.0, 1000.0])
            .unwrap()
            .map(|f| f.index),
        Some(1)
    );
    assert_eq!(
        fronts::front_at(&s.project, &s.project.cabinets[0], [200.0, 1000.0])
            .unwrap()
            .map(|f| f.index),
        Some(0)
    );
    // The part builder takes the overridden leaf, not only the layout.
    let parts = build(&s.project).unwrap();
    let door = parts
        .iter()
        .find(|p| p.kind == Kind::Door && p.origin[0] > 400.0)
        .unwrap();
    assert!(
        (door.origin[0] - 411.0).abs() < 1e-6 && (door.origin[1] - 12.0).abs() < 1e-6,
        "{:?}",
        door.origin
    );
    assert!((door.size[0] - 380.0).abs() < 1e-6 && (door.size[1] - 1900.0).abs() < 1e-6);
    // The list is saved, read back and omitted when empty.
    let file = s.project.save();
    assert!(file.contains("\"fronts\""), "{file}");
    assert_eq!(Project::load(&file).unwrap(), s.project);
    s.execute("cabinet.set", &json!({"id": id, "fronts": []}))
        .unwrap();
    s.execute("cabinet.set", &json!({"id": id, "doors": 3}))
        .unwrap();
    assert!(
        !s.project.save().contains("\"fronts\""),
        "an empty list is not written"
    );
}

/// `cabinet.add` takes the overrides too, not only `cabinet.set`.
#[test]
fn cabinet_add_takes_front_overrides() {
    let mut s = front_style_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2,
                "fronts": [{"index": 0, "width": 350.0, "height": 1800.0, "x": 5.0, "y": 15.0}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    assert_eq!(s.project.cabinets[0].id, id);
    let fronts = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(fronts[0].kind, FrontKind::Door);
    assert!((fronts[0].w - 350.0).abs() < 1e-6 && (fronts[0].h - 1800.0).abs() < 1e-6);
    assert!(
        (fronts[0].x - 7.0).abs() < 1e-6 && (fronts[0].y - 17.0).abs() < 1e-6,
        "{:?}",
        fronts[0]
    );
}
/// The door and drawer counts remain the generator: an override is keyed by the generated index, not by a position.
#[test]
fn front_overrides_follow_the_generated_layout() {
    let mut s = front_style_session();
    let id = s
        .execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2}))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "cabinet.set",
        &json!({"id": id, "fronts": [{"index": 1, "width": 200.0}]}),
    )
    .unwrap();
    assert!((fronts::list(&s.project, &s.project.cabinets[0]).unwrap()[1].w - 200.0).abs() < 1e-6);
    // A third door moves leaf 1 to the middle; the override stays on index 1.
    s.execute("cabinet.set", &json!({"id": id, "doors": 3}))
        .unwrap();
    let fronts = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(fronts.len(), 3);
    assert!((fronts[1].w - 200.0).abs() < 1e-6, "{:?}", fronts[1]);
    assert!((fronts[0].w - 264.0).abs() < 1e-6 && (fronts[2].w - 264.0).abs() < 1e-6);
    // Drawer fronts come first in the generated list: the same index now names the top drawer front.
    s.execute(
        "cabinet.set",
        &json!({"id": id, "doors": 0, "drawers": [200.0, 300.0]}),
    )
    .unwrap();
    let fronts = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(
        fronts.iter().map(|f| (f.index, f.kind)).collect::<Vec<_>>(),
        [(0, FrontKind::Drawer), (1, FrontKind::Drawer)]
    );
    assert!((fronts[0].w - 796.0).abs() < 1e-6 && (fronts[1].w - 200.0).abs() < 1e-6);
}

/// A drawer front override resizes the facade and the box that hangs on it, not only the layout rectangle.
#[test]
fn drawer_front_override_resizes_the_facade_and_its_box() {
    let mut s = front_style_session();
    let id = s
        .execute("cabinet.add", &json!({"width": 600, "height": 820, "depth": 560, "material": "Front board 18", "drawers": [200.0, 200.0]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "cabinet.set",
        &json!({"id": id, "fronts": [{"index": 1, "height": 180.0}]}),
    )
    .unwrap();
    let fronts = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert!((fronts[1].h - 180.0).abs() < 1e-6);
    let parts = build(&s.project).unwrap();
    let mut facades: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Drawer).collect();
    facades.sort_by(|a, b| a.origin[1].total_cmp(&b.origin[1]));
    assert_eq!(facades.len(), 2);
    assert!(
        (facades[0].size[1] - 200.0).abs() < 1e-6 && (facades[1].size[1] - 180.0).abs() < 1e-6,
        "{:?}",
        facades.iter().map(|p| p.size).collect::<Vec<_>>()
    );
    // The box of the top drawer follows the shorter front.
    let sides: Vec<&Part> = parts
        .iter()
        .filter(|p| p.kind == Kind::Body && p.panel.name == "Drawer side")
        .collect();
    assert_eq!(sides.len(), 4);
    let top = sides.iter().map(|p| p.size[1]).fold(0.0, f64::max);
    assert!(
        (top - (180.0 - 20.0)).abs() < 1e-6,
        "the top drawer box is {top} mm high"
    );
}
/// Invalid overrides are reported and the command leaves the project unchanged.
#[test]
fn invalid_front_overrides_are_rejected() {
    let mut s = front_style_session();
    let id = s
        .execute("cabinet.add", &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2}))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let mut set = |fronts: Value| s.execute("cabinet.set", &json!({"id": id, "fronts": fronts}));
    let e = set(json!([{"index": 2, "width": 300.0}])).unwrap_err();
    assert!(e.contains("front 3") && e.contains("does not exist"), "{e}");
    let e = set(json!([{"index": 0, "width": 0.0}])).unwrap_err();
    assert!(e.contains("front 1") && e.contains("width"), "{e}");
    let e = set(json!([{"index": 0, "x": -10.0}])).unwrap_err();
    assert!(e.contains("does not stay inside"), "{e}");
    let e = set(json!([{"index": 0, "width": 500.0}])).unwrap_err();
    assert!(e.contains("overlaps"), "{e}");
    let e = set(json!([{"index": 0, "width": 300.0}, {"index": 0, "height": 300.0}])).unwrap_err();
    assert!(e.contains("overridden twice"), "{e}");
    assert!(
        s.project.cabinets[0].fronts.is_empty(),
        "a rejected command changes nothing"
    );
    assert_eq!(
        build(&s.project)
            .unwrap()
            .iter()
            .filter(|p| p.kind == Kind::Door)
            .count(),
        2
    );
}

/// A door may hang over a drawer front by its overhang; an override may keep or shrink that overlap, not grow it.
#[test]
fn front_overrides_keep_the_generated_door_overhang() {
    let mut s = front_style_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600, "height": 820, "depth": 560, "material": "Front board 18", "drawers": [200.0], "doors": 1, "door_overhang": 20.0}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let before = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert_eq!(before.len(), 2);
    assert!(
        before[1].y < before[0].y + before[0].h,
        "the door starts below the top of the drawer front: {:?}",
        before[1]
    );
    s.execute(
        "cabinet.set",
        &json!({"id": id, "fronts": [{"index": 1, "width": 500.0}]}),
    )
    .unwrap();
    let after = fronts::list(&s.project, &s.project.cabinets[0]).unwrap();
    assert!((after[1].w - 500.0).abs() < 1e-6 && after[1].y == before[1].y);
    // Growing the overlap is still an error.
    let e = s
        .execute(
            "cabinet.set",
            &json!({"id": id, "fronts": [{"index": 1, "y": -5.0}]}),
        )
        .unwrap_err();
    assert!(e.contains("overlaps"), "{e}");
}

/// Flat, frame and glass fronts: one leaf, four frame parts or a frame with a glass panel, leaf by leaf.
#[test]
fn frame_and_glass_fronts_build_stiles_and_rails() {
    let mut s = front_style_session();
    let add = |s: &mut Session, style: &str, x: f64| -> u32 {
        s.execute(
            "cabinet.add",
            &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2, "style": style, "position": [x, 0.0, 0.0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32
    };
    let flat = add(&mut s, "flat", 0.0);
    let frame = add(&mut s, "frame", 1000.0);
    let glass = add(&mut s, "glass", 2000.0);
    let parts = build(&s.project).unwrap();
    let count = |owner: u32, name: &str| {
        parts
            .iter()
            .filter(|p| p.owner == owner && p.panel.name == name)
            .count()
    };
    // Flat keeps one panel per leaf.
    assert_eq!(
        parts
            .iter()
            .filter(|p| p.owner == flat && p.kind == Kind::Door)
            .count(),
        2
    );
    assert_eq!(
        (
            count(flat, "Door stile"),
            count(flat, "Door rail"),
            count(flat, "Glass panel")
        ),
        (0, 0, 0)
    );
    // Frame: two stiles and two rails per leaf.
    assert_eq!(
        (count(frame, "Door stile"), count(frame, "Door rail")),
        (4, 4)
    );
    // Glass: the same frame and a glass panel per leaf.
    assert_eq!(
        (
            count(glass, "Door stile"),
            count(glass, "Door rail"),
            count(glass, "Glass panel")
        ),
        (4, 4, 2)
    );
    // A frame leaf is as big as the flat one: the stiles run its height, the rails sit between them.
    let leaf = parts
        .iter()
        .find(|p| p.owner == flat && p.kind == Kind::Door)
        .unwrap();
    let stile = parts
        .iter()
        .find(|p| p.owner == frame && p.panel.name == "Door stile")
        .unwrap();
    assert_eq!(
        (stile.origin[1], stile.size[1]),
        (leaf.origin[1], leaf.size[1])
    );
    assert_eq!(stile.size[0], fronts::FRAME_WIDTH);
    assert_eq!(analysis::analyze(&s.project).unwrap(), Vec::new());
}

/// Bar handles stand on the doors at the opening edge and drill two ⌀5 holes into each leaf.
#[test]
fn bar_handles_stand_on_the_doors_and_drill_them() {
    let mut s = front_style_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 800, "height": 2000, "depth": 600, "material": "Front board 18", "doors": 2,
            "handle": "bar", "handle_length": 192, "handle_position": "top"}),
    )
    .unwrap();
    let id = s.project.cabinets[0].id;
    let bars: Vec<_> = furniture(&s.project)
        .into_iter()
        .filter(|(f, _)| f.name == "Bar handle 192 mm")
        .collect();
    assert_eq!(bars.len(), 2, "one bar on each leaf");
    assert!(bars.iter().all(|(f, _)| f.id == id));
    let parts = build(&s.project).unwrap();
    let doors: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Door).collect();
    assert_eq!(doors.len(), 2);
    let mut xs: Vec<f64> = bars.iter().map(|(_, fr)| fr.origin[0]).collect();
    xs.sort_by(f64::total_cmp);
    // Left leaf: by its right edge; right leaf: by its left edge.
    assert!((xs[0] - (doors[0].origin[0] + doors[0].size[0] - 30.0)).abs() < 1e-6);
    assert!((xs[1] - (doors[1].origin[0] + 30.0)).abs() < 1e-6);
    for door in &doors {
        assert_eq!(
            door.panel
                .holes
                .iter()
                .filter(|h| h.diameter == 5.0 && h.depth == 12.0)
                .count(),
            2,
            "{:?}",
            door.panel.holes
        );
    }
    assert!(furniture_lost_holes(&s.project).is_empty());
    // The bar is one hardware item per leaf in the estimate.
    assert!(
        hardware(&s.project)
            .unwrap()
            .iter()
            .any(|(name, n)| name == "Bar handle 192 mm" && *n == 2)
    );
    assert_eq!(analysis::analyze(&s.project).unwrap(), Vec::new());
}

/// Drawer fronts take their own handle: one knob each, drilled into the front.
#[test]
fn drawer_fronts_take_their_handles() {
    let mut s = front_style_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 820, "depth": 560, "material": "Front board 18", "plinth": 100,
            "drawers": [200, 200], "doors": 2, "handle": "knob"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let fronts: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Drawer).collect();
    assert_eq!(fronts.len(), 2);
    let holes: Vec<usize> = fronts.iter().map(|p| p.panel.holes.len()).collect();
    assert_eq!(holes, vec![1, 1], "{holes:?}");
    assert_eq!(
        furniture(&s.project)
            .into_iter()
            .filter(|(f, _)| f.name == "Knob")
            .count(),
        4,
        "a knob on each door and each drawer front"
    );
    assert!(furniture_lost_holes(&s.project).is_empty());
    assert_eq!(analysis::analyze(&s.project).unwrap(), Vec::new());
}
/// A frame leaf keeps the handle on its stile, so the knob drilling still lands on a part.
#[test]
fn handles_drill_the_frame_stiles() {
    let mut s = front_style_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 1200, "depth": 400, "material": "Front board 18", "doors": 1, "style": "glass", "handle": "knob"}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let stiles: Vec<&Part> = parts
        .iter()
        .filter(|p| p.panel.name == "Door stile")
        .collect();
    assert_eq!(stiles.len(), 2);
    let drilled: Vec<usize> = stiles.iter().map(|p| p.panel.holes.len()).collect();
    // The cup holes of the cabinet hinges also live in the stiles; the knob hole is the 4 mm one.
    let knobs: usize = stiles
        .iter()
        .map(|p| p.panel.holes.iter().filter(|h| h.diameter == 4.0).count())
        .sum();
    assert_eq!(knobs, 1, "{drilled:?}");
    assert!(
        furniture_lost_holes(&s.project).is_empty(),
        "{:?}",
        furniture_lost_holes(&s.project)
    );
    assert!(furniture(&s.project).iter().any(|(f, _)| f.name == "Knob"));
}

/// The wall and ceiling mounts get their 3D views; standing and island cabinets get none.
#[test]
fn mount_views_follow_the_cabinet_mount() {
    let mut s = mount_session();
    let add = |s: &mut Session, extra: Value| -> u32 {
        let mut args = json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18", "mount_height": 200});
        if let (Some(a), Some(e)) = (args.as_object_mut(), extra.as_object()) {
            for (key, value) in e {
                a.insert(key.clone(), value.clone());
            }
        }
        s.execute("cabinet.add", &args).unwrap()["id"]
            .as_u64()
            .unwrap() as u32
    };
    let cleat = add(
        &mut s,
        json!({"mount": "french_cleat", "cleat": {"length": 600, "height": 80}, "position": [0.0, 0.0, 0.0]}),
    );
    let rail = add(
        &mut s,
        json!({"mount": "hanging_rail", "rail": {"length": 600, "height": 25}, "position": [1000.0, 0.0, 0.0]}),
    );
    let rods = add(
        &mut s,
        json!({"mount": "suspended", "mount_clearance": 150.0, "position": [2000.0, 0.0, 0.0]}),
    );
    let standing = add(
        &mut s,
        json!({"mount": "standing", "position": [3000.0, 0.0, 0.0]}),
    );
    let island = add(
        &mut s,
        json!({"mount": "island", "position": [4000.0, 0.0, 0.0]}),
    );
    let all = furniture(&s.project);
    let views = |id: u32| -> Vec<(Furniture, Frame)> {
        all.iter()
            .filter(|(f, _)| f.id == id && f.kind == mount::VIEW_KIND)
            .cloned()
            .collect()
    };
    let cleats = views(cleat);
    assert_eq!(cleats.len(), 1);
    assert_eq!(cleats[0].0.name, "French cleat");
    // On the wall behind the cabinet, at the mount height and centred on the width.
    assert!((cleats[0].1.origin[1] - (200.0 - 40.0)).abs() < 1e-6);
    assert!(cleats[0].1.origin[2] < 0.0);
    let rails = views(rail);
    assert_eq!(rails.len(), 1);
    assert_eq!(rails[0].0.name, "Hanging rail");
    assert!(rails[0].1.origin[2] < 0.0);
    // Four rods with a plate each on the ceiling assumed above the clearance.
    let rod_views = views(rods);
    assert_eq!(
        rod_views
            .iter()
            .filter(|(f, _)| f.name == "Suspension rod")
            .count(),
        4
    );
    assert_eq!(
        rod_views
            .iter()
            .filter(|(f, _)| f.name == "Ceiling plate")
            .count(),
        4
    );
    assert!(rod_views.iter().all(|(_, fr)| fr.origin[1] >= 720.0));
    assert!(views(standing).is_empty() && views(island).is_empty());
    // The views are not counted a second time: the estimate keeps the mount hardware once.
    let hw = hardware(&s.project).unwrap();
    assert_eq!(
        hw.iter()
            .find(|(name, _)| name == "French cleat 1200")
            .map(|r| r.1),
        Some(1),
        "{hw:?}"
    );
    assert_eq!(
        hw.iter()
            .find(|(name, _)| name == "Suspension rod")
            .map(|r| r.1),
        Some(4),
        "{hw:?}"
    );
    assert!(furniture_lost_holes(&s.project).is_empty());
}

/// A cabinet on legs keeps its leg models and its mount draws no second set of adjustable legs.
#[test]
fn mount_views_do_not_repeat_the_adjustable_legs() {
    let mut s = mount_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18", "plinth": 100, "legs": true, "position": [0.0, 0.0, 0.0]}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 560, "material": "Mount board 18", "plinth": 100, "legs": true,
            "mount": "adjustable_legs", "position": [1000.0, 0.0, 0.0]}),
    )
    .unwrap();
    assert_eq!(
        s.project.cabinets[1].mount_kind(),
        MountKind::AdjustableLegs
    );
    let all = furniture(&s.project);
    assert_eq!(
        all.iter()
            .filter(|(f, _)| f.name == "Adjustable leg 100 mm")
            .count(),
        8
    );
    assert!(
        all.iter().all(|(f, _)| f.kind != mount::VIEW_KIND),
        "{all:?}"
    );
    for c in &s.project.cabinets {
        assert_eq!(
            all.iter().filter(|(f, _)| f.id == c.id).count(),
            4,
            "one set of four legs for cabinet {}",
            c.id
        );
    }
    assert_eq!(
        hardware(&s.project)
            .unwrap()
            .iter()
            .find(|(name, _)| name == "Adjustable leg 100 mm")
            .map(|r| r.1),
        Some(8)
    );
}
#[test]
fn hardware_catalogue_commands_copy_into_the_project() {
    let mut s = Session::new(Project::new("Hardware"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let list = s.execute("hardware.library", &json!({})).unwrap();
    assert!(
        list["hardware"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["name"] == "Overlay hinge with soft close")
    );
    s.execute(
        "hardware.library_add",
        &json!({"name": "Test hinge 71B", "kind": "hinge", "article": "71B3550", "price": 2.4}),
    )
    .unwrap();
    let used = s
        .execute("hardware.use", &json!({"name": "Test hinge 71B"}))
        .unwrap();
    assert_eq!(used["hardware"]["article"], "71B3550");
    let id = s
        .execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1, "hinge": "Test hinge 71B"}))
        .unwrap()["id"]
        .clone();
    assert_eq!(
        s.project.cabinets[0].hinge.as_deref(),
        Some("Test hinge 71B")
    );
    assert!(
        s.project
            .hardware
            .iter()
            .any(|h| h.name == "Test hinge 71B")
    );
    let err = s
        .execute(
            "cabinet.set",
            &json!({"id": id, "runner": "Test hinge 71B"}),
        )
        .unwrap_err();
    assert!(err.contains("is a hinge, not a runner"), "{err}");
}

#[test]
fn parametric_cabinets_drill_hinges_and_runners() {
    let mut s = Session::new(Project::new("Fittings"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1, "drawers": [200.0], "drawer_depth": 500.0})).unwrap();
    let bom = hardware(&s.project).unwrap();
    let hinge = bom
        .iter()
        .find(|(n, _)| n.starts_with("Overlay hinge"))
        .map(|(_, n)| *n)
        .unwrap_or(0);
    let runner = bom
        .iter()
        .find(|(n, _)| n.starts_with("Ball-bearing runner"))
        .map(|(_, n)| *n)
        .unwrap_or(0);
    assert!(hinge >= 2, "hinges in the BOM: {bom:?}");
    assert_eq!(runner, 2, "one runner half per side: {bom:?}");
    let lost = furniture_lost_holes(&s.project);
    assert!(lost.is_empty(), "holes that missed a panel: {lost:?}");
}

#[test]
fn a_custom_hinge_changes_the_drilling() {
    let mut s = Session::new(Project::new("Custom hinge"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute("hardware.library_add", &json!({"name": "Test hinge 26", "kind": "hinge", "cup_diameter": 26.0, "cup_depth": 10.0, "cup_setback": 30.0})).unwrap();
    s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1, "hinge": "Test hinge 26"})).unwrap();
    let fittings = furniture(&s.project);
    let hinge = fittings
        .iter()
        .find(|(f, _)| f.name == "Test hinge 26")
        .expect("the custom hinge is in the model");
    assert!(
        hinge
            .0
            .holes
            .iter()
            .any(|h| h.diameter == 26.0 && h.depth == 10.0)
    );
    assert!(
        hinge.0.holes.iter().any(|h| h.pos[0] == 30.0),
        "cup centre at the catalogue setback: {:?}",
        hinge.0.holes
    );
}

/// Every built part carries a non-empty key, unique within the project.
#[test]
fn parts_carry_unique_keys() {
    let mut s = wardrobe();
    let rows = s.execute("parts", &json!({})).unwrap();
    let keys: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(!keys.is_empty());
    assert!(
        keys.iter().all(|k| !k.is_empty()),
        "every part has a key: {keys:?}"
    );
    let unique: std::collections::BTreeSet<&String> = keys.iter().collect();
    assert_eq!(unique.len(), keys.len(), "keys are unique: {keys:?}");
}

/// Inserting a shelf below an existing one, or a partition before an existing one, keeps their keys.
#[test]
fn inserting_elements_keeps_existing_part_keys() {
    let mut s = wardrobe();
    fn keys(s: &mut Session) -> Vec<String> {
        s.execute("parts", &json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["key"].as_str().unwrap_or("").to_string())
            .collect()
    }
    let before = keys(&mut s);
    assert!(
        before.iter().all(|k| !k.is_empty()),
        "keys before the insert: {before:?}"
    );
    let id = s.project.cabinets[0].id;
    s.execute(
        "shelf.add",
        &json!({"cabinet": id, "height": 200, "section": 0}),
    )
    .unwrap();
    s.execute("partition.add", &json!({"cabinet": id, "x": 200}))
        .unwrap();
    let after = keys(&mut s);
    for k in &before {
        assert!(after.contains(k), "key {k} survived the insert: {after:?}");
    }
    assert!(
        after.len() > before.len(),
        "the insert added parts: {} -> {}",
        before.len(),
        after.len()
    );
}

/// A file saved before persistent ids existed loads unchanged and every part gains a unique key.
#[test]
fn legacy_file_without_part_ids_gains_keys() {
    let s = wardrobe();
    let mut v: Value = serde_json::from_str(&s.project.save()).unwrap();
    for c in v["cabinets"].as_array_mut().unwrap() {
        let o = c.as_object_mut().unwrap();
        o.remove("partition_ids");
        o.remove("drawer_ids");
        for sh in c["shelves"].as_array_mut().unwrap() {
            sh.as_object_mut().unwrap().remove("id");
        }
    }
    let back = Project::load(&v.to_string()).unwrap();
    let keys: Vec<String> = build(&back)
        .unwrap()
        .iter()
        .map(|p| p.key.clone())
        .collect();
    assert!(
        keys.iter().all(|k| !k.is_empty()),
        "legacy parts gain keys: {keys:?}"
    );
    let unique: std::collections::BTreeSet<&String> = keys.iter().collect();
    assert_eq!(unique.len(), keys.len(), "keys are unique: {keys:?}");
}

/// Editing a shelf keeps the identity of its part: the key follows the board, not the list position.
#[test]
fn editing_a_shelf_keeps_its_part_key() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    // plinth 80 + board 16 + shelf height 400.
    let shelf = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.key.contains(":shelf:") && (p.origin[1] - 496.0).abs() < 1e-6)
        .expect("the shelf at 400 mm");
    let key = shelf.key;
    let mut shelves = s.project.cabinets[0].shelves.clone();
    shelves[0].height = 500.0;
    s.execute("cabinet.set", &json!({"id": id, "shelves": shelves}))
        .unwrap();
    let moved = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.key == key)
        .expect("the shelf keeps its key after the edit");
    assert!(
        (moved.origin[1] - 596.0).abs() < 1e-6,
        "the key followed the board to its new height: {}",
        moved.origin[1]
    );
}

/// Removing one partition keeps the key of the other: ids are removed with their value, not from the end.
#[test]
fn removing_a_partition_keeps_the_other_key() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    s.execute("partition.add", &json!({"cabinet": id, "x": 200}))
        .unwrap();
    let keys = |s: &mut Session| -> Vec<String> {
        build(&s.project)
            .unwrap()
            .iter()
            .filter(|p| p.key.contains(":partition:"))
            .map(|p| p.key.clone())
            .collect()
    };
    let before = keys(&mut s);
    assert_eq!(before.len(), 2, "two partitions, sorted by x: {before:?}");
    // Keys come back sorted by x, so before[0] is the partition at 200 mm. The command's index is
    // insertion order: index 0 removes the partition at 392 mm, and the one at 200 mm must keep its key.
    s.execute("partition.remove", &json!({"cabinet": id, "index": 0}))
        .unwrap();
    assert_eq!(
        keys(&mut s),
        vec![before[0].clone()],
        "the surviving partition keeps its key"
    );
}

/// A joint override flips who runs outside: the top extends over the left side and that side shortens.
#[test]
fn joint_priority_flip_changes_both_parts() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    let part = |s: &Session, k: &str| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| p.key == k)
            .expect("the part")
    };
    // Method default: the sides run the full height, the top sits between them.
    assert_eq!(part(&s, &key("top")).size[0], 768.0);
    assert_eq!(part(&s, &key("left-side")).size[1], 2000.0);
    s.execute(
        "joint.set",
        &json!({"part": key("top"), "over": key("left-side")}),
    )
    .unwrap();
    let top = part(&s, &key("top"));
    let side = part(&s, &key("left-side"));
    assert_eq!(top.origin[0], 0.0, "the top now covers the left side");
    assert_eq!(top.size[0], 784.0, "the top grew by the side thickness");
    assert_eq!(side.size[1], 1984.0, "the left side stops under the top");
    assert_eq!(
        part(&s, &key("right-side")).size[1],
        2000.0,
        "the right joint is untouched"
    );
}

/// Reversing the override restores the exact geometry of every part.
#[test]
fn joint_priority_reversal_restores_every_size() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    let sizes = |s: &Session| -> std::collections::BTreeMap<String, ([f64; 3], [f64; 3])> {
        build(&s.project)
            .unwrap()
            .into_iter()
            .map(|p| (p.key.clone(), (p.origin, p.size)))
            .collect()
    };
    let before = sizes(&s);
    s.execute(
        "joint.set",
        &json!({"part": key("top"), "over": key("left-side")}),
    )
    .unwrap();
    assert_ne!(sizes(&s), before, "the flip changed the geometry");
    s.execute(
        "joint.set",
        &json!({"part": key("left-side"), "over": key("top")}),
    )
    .unwrap();
    assert_eq!(sizes(&s), before, "reversing restores every part exactly");
}

/// Changing the manufacturing method of an existing cabinet applies it, including its gola profile.
#[test]
fn changing_method_of_an_existing_cabinet_applies_it() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let gola = Method {
        name: "Gola 25".into(),
        gola: Some(Gola::default()),
        ..Default::default()
    };
    let standard = Method {
        name: "Estándar".into(),
        ..Default::default()
    };
    s.project.methods.push(gola);
    s.project.methods.push(standard);
    assert!(!s.project.cabinets[0].gola);
    s.execute("cabinet.set", &json!({"id": id, "method": "Gola 25"}))
        .unwrap();
    let c = &s.project.cabinets[0];
    assert_eq!(c.method.as_deref(), Some("Gola 25"));
    assert!(c.gola, "the gola method turns the handleless fronts on");
    s.execute("cabinet.set", &json!({"id": id, "method": "Estándar"}))
        .unwrap();
    let c = &s.project.cabinets[0];
    assert_eq!(c.method.as_deref(), Some("Estándar"));
    assert!(!c.gola, "a method without gola turns them off");
    assert!(build(&s.project).is_ok());
}

/// New furniture follows the library's default method: the marked one or “Estándar”.
#[test]
fn new_furniture_follows_the_library_default_method() {
    let _library = library_lock();
    let standard = Method {
        name: "Estándar".into(),
        priority: Priority::TopBottom,
        ..Default::default()
    };
    let gola = Method {
        name: "Gola 25".into(),
        gola: Some(Gola::default()),
        ..Default::default()
    };
    // A method named “Estándar” is the default even before one is marked.
    methods::save_with_default(&[standard.clone(), gola.clone()], None).unwrap();
    assert_eq!(methods::default_name().as_deref(), Some("Estándar"));
    // A marked default wins over the name.
    methods::save_with_default(&[standard.clone(), gola.clone()], Some("Gola 25")).unwrap();
    assert_eq!(methods::default_name().as_deref(), Some("Gola 25"));
    methods::save_with_default(&[standard, gola], Some("Estándar")).unwrap();
    let mut s = Session::new(Project::new("Default method"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18}))
        .unwrap();
    let mut params = json!({"width": 600, "height": 720, "depth": 560, "material": "Board"});
    assert!(methods::fill_default("cabinet.add", &mut params));
    assert_eq!(params["method"], json!("Estándar"));
    let id = s.execute("cabinet.add", &params).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.method.as_deref(), Some("Estándar"));
    assert!(s.project.methods.iter().any(|m| m.name == "Estándar"));
    let parts = build(&s.project).unwrap();
    let top = parts.iter().find(|p| p.key == format!("{id}:top")).unwrap();
    let side = parts
        .iter()
        .find(|p| p.key == format!("{id}:left-side"))
        .unwrap();
    assert!((top.size[0] - 600.0).abs() < 1e-6, "top over the sides");
    assert!(
        (side.size[1] - (720.0 - 36.0)).abs() < 1e-6,
        "sides between top and bottom"
    );
    // A named method or an explicit null is kept as given; other commands are untouched.
    let mut named = json!({"method": "Gola 25"});
    assert!(!methods::fill_default("cabinet.add", &mut named));
    assert_eq!(named["method"], json!("Gola 25"));
    let mut none = json!({"method": null});
    assert!(!methods::fill_default("cabinet.add", &mut none));
    assert!(none["method"].is_null());
    let mut shelf = json!({});
    assert!(!methods::fill_default("shelf.add", &mut shelf));
    // method.default marks, lists and clears the default.
    let listed = s.execute("method.list", &json!({})).unwrap();
    assert_eq!(listed["default"], json!("Estándar"));
    s.execute("method.default", &json!({"name": "Gola 25"}))
        .unwrap();
    assert_eq!(methods::default_name().as_deref(), Some("Gola 25"));
    s.execute("method.default", &json!({"name": null})).unwrap();
    assert_eq!(
        methods::default_name().as_deref(),
        Some("Estándar"),
        "without a mark a method called Estándar is the default"
    );
    // A new corner unit follows the same default.
    let mut corner = json!({
        "width_x": 900, "width_z": 900, "height": 720, "depth": 560, "material": "Board"
    });
    assert!(methods::fill_default("corner.add", &mut corner));
    s.execute("corner.add", &corner).unwrap();
    assert_eq!(s.project.corners[0].method.as_deref(), Some("Estándar"));
    // Explicit null in cabinet.add keeps the cabinet on the built-in rule.
    let id2 = s
        .execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "method": null}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c2 = s.project.cabinets.iter().find(|c| c.id == id2).unwrap();
    assert_eq!(c2.method, None);
    // Leave this test thread's scratch library empty.
    methods::save_with_default(&[], None).unwrap();
}

/// A new cabinet or corner unit using a method with gola starts handleless; changing or refreshing
/// the method keeps the gola flag in step with the method.
#[test]
fn method_selection_and_refresh_sync_the_gola_profile() {
    let _library = library_lock();
    let gola = Method {
        name: "Gola 25 test".into(),
        gola: Some(Gola::default()),
        ..Default::default()
    };
    let plain = Method {
        name: "Plain test".into(),
        priority: Priority::TopBottom,
        ..Default::default()
    };
    methods::save_with_default(&[gola.clone(), plain.clone()], None).unwrap();

    let mut s = Session::new(Project::new("Method gola"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18}))
        .unwrap();
    // A new cabinet with a gola method, no explicit gola flag, starts with the profile.
    let id = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600, "height": 720, "depth": 560, "material": "Board",
                "doors": 1, "method": "Gola 25 test"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert!(
        c.gola,
        "the method's gola profile is enabled on the new cabinet"
    );
    assert!(s.project.methods.iter().any(|m| m.name == "Gola 25 test"));
    // A new corner unit does the same; changing its method updates the flag.
    let cid = s
        .execute(
            "corner.add",
            &json!({
                "width_x": 900, "width_z": 900, "height": 720, "depth": 560,
                "material": "Board", "doors": true, "method": "Gola 25 test"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let corner = s.project.corners.iter().find(|c| c.id == cid).unwrap();
    assert!(
        corner.gola,
        "the method's gola profile is enabled on the new corner unit"
    );
    s.execute("corner.set", &json!({"id": cid, "method": "Plain test"}))
        .unwrap();
    let corner = s.project.corners.iter().find(|c| c.id == cid).unwrap();
    assert!(
        !corner.gola,
        "switching to a method without gola turns it off"
    );
    // Refresh the project copy from the library: removing gola from the method follows in the cabinet.
    let mut no_gola = gola.clone();
    no_gola.gola = None;
    methods::save_with_default(&[no_gola, plain.clone()], None).unwrap();
    s.execute("method.apply", &json!({"name": "Gola 25 test"}))
        .unwrap();
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert!(!c.gola, "the method refresh updates the cabinet gola flag");
    assert_eq!(
        s.project
            .methods
            .iter()
            .find(|m| m.name == "Gola 25 test")
            .unwrap()
            .gola,
        None
    );
    // Adding gola back in the library enables it again on refresh.
    methods::save_with_default(&[gola, plain], None).unwrap();
    s.execute("method.apply", &json!({"name": "Gola 25 test"}))
        .unwrap();
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert!(c.gola);
    methods::save_with_default(&[], None).unwrap();
}

/// Without overrides the method-level rule decides, unchanged.
#[test]
fn joint_priority_without_overrides_follows_the_method() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    s.project.methods.push(Method {
        name: "Top bottom".into(),
        priority: Priority::TopBottom,
        ..Method::default()
    });
    s.execute("cabinet.set", &json!({"id": id, "method": "Top bottom"}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let top = parts.iter().find(|p| p.key == format!("{id}:top")).unwrap();
    let side = parts
        .iter()
        .find(|p| p.key == format!("{id}:left-side"))
        .unwrap();
    assert_eq!(top.size[0], 800.0, "top and bottom run the full width");
    assert_eq!(
        side.size[1],
        2000.0 - 80.0 - 32.0,
        "the sides sit between them"
    );
}

/// A priority cycle is refused by the build with a structured error.
#[test]
fn joint_priority_cycle_is_rejected() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let top = format!("{id}:top");
    let side = format!("{id}:left-side");
    s.project.part_edits.push(PartEdit {
        key: top.clone(),
        priority_over: vec![side.clone()],
        ..Default::default()
    });
    s.project.part_edits.push(PartEdit {
        key: side.clone(),
        priority_over: vec![top.clone()],
        ..Default::default()
    });
    let err = build(&s.project).unwrap_err();
    assert!(err.contains("priority cycle"), "structured error: {err}");
}

/// The override survives save and load, and joint.set refuses parts that do not exist.
#[test]
fn joint_priority_round_trips_and_validates() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    s.execute(
        "joint.set",
        &json!({"part": key("top"), "over": key("left-side")}),
    )
    .unwrap();
    let file = s.project.save();
    let back = Project::load(&file).unwrap();
    assert_eq!(back, s.project);
    assert_eq!(build(&back).unwrap(), build(&s.project).unwrap());
    let err = s
        .execute("joint.set", &json!({"part": key("top"), "over": "nope"}))
        .unwrap_err();
    assert!(
        err.contains("nope"),
        "unknown parts are listed in the error: {err}"
    );
}

/// joint.list reports the joints of a part (sides, back and front group) and the current winner.
#[test]
fn joint_list_reports_the_carcass_joints() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let top = format!("{id}:top");
    let left = format!("{id}:left-side");
    let back = format!("{id}:back");
    let front = format!("{id}:front");
    let rows = s.execute("joint.list", &json!({"part": top})).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(
        rows.len(),
        4,
        "the top meets both sides, the back and the fronts: {rows:?}"
    );
    let row = |rows: &[serde_json::Value], b: &str| {
        rows.iter().find(|r| r["b"] == json!(b)).cloned().unwrap()
    };
    assert_eq!(
        row(rows, &left)["winner"],
        json!(left),
        "the sides win by default"
    );
    assert_eq!(row(rows, &left)["explicit"], json!(false));
    assert_eq!(row(rows, &left)["default_winner"], json!(left));
    assert_eq!(
        row(rows, &back)["winner"],
        json!(back),
        "the back wins by default"
    );
    assert_eq!(row(rows, &back)["explicit"], json!(false));
    assert_eq!(row(rows, &back)["default_winner"], json!(back));
    assert_eq!(
        row(rows, &front)["winner"],
        json!(front),
        "overlay fronts win by default"
    );
    assert_eq!(row(rows, &front)["explicit"], json!(false));
    assert_eq!(row(rows, &front)["default_winner"], json!(front));
    s.execute("joint.set", &json!({"part": top, "over": left}))
        .unwrap();
    let after = s.execute("joint.list", &json!({"part": top})).unwrap();
    let row = row(after.as_array().unwrap(), &left);
    assert_eq!(row["winner"], json!(top));
    assert_eq!(row["explicit"], json!(true));
    assert_eq!(row["default_winner"], json!(left));
}

/// Making the top panel run over the front group extends its depth to the door fronts and shrinks the doors
/// under it; reversing the relation restores the exact geometry.
#[test]
fn joint_priority_over_front_puts_doors_under_the_top_panel() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    let boxes = |s: &Session| -> std::collections::BTreeMap<String, ([f64; 3], [f64; 3])> {
        build(&s.project)
            .unwrap()
            .into_iter()
            .map(|p| (p.key.clone(), (p.origin, p.size)))
            .collect()
    };
    let before = boxes(&s);
    let top = key("top");
    let front = key("front");
    let door = key("door:0");
    let (dw, dt) = (s.project.materials[0].thickness, 16.0);
    assert_eq!(
        before[&top].1[2], 600.0,
        "the top is as deep as the carcass"
    );
    s.execute("joint.set", &json!({"part": top, "over": front}))
        .unwrap();
    let after = boxes(&s);
    assert_eq!(after[&top].0[2], -600.0, "the top keeps its back edge");
    assert_eq!(
        after[&top].1[2],
        600.0 + dt,
        "the top runs over the front to the door face"
    );
    let door_top = after[&door].0[1] + after[&door].1[1];
    assert!(
        (door_top - (2000.0 - dw - 2.0)).abs() < 1e-6,
        "the door stops under the top panel with the 2 mm gap: {door_top}"
    );
    assert_eq!(
        before[&door].1[1] - after[&door].1[1],
        dw,
        "the door loses the top panel thickness"
    );
    assert_eq!(
        after[&door].0[2], before[&door].0[2],
        "the door stays on the carcass front"
    );
    // Marking the front as the priority one restores the overlay geometry exactly.
    s.execute("joint.set", &json!({"part": front, "over": top}))
        .unwrap();
    assert_eq!(
        boxes(&s),
        before,
        "the front over the top is the original overlay"
    );
    // Clearing the override brings the method default (front wins in an overlay method).
    s.execute("joint.clear", &json!({"part": top, "other": front}))
        .unwrap();
    assert_eq!(boxes(&s), before);
}

/// A side or the bottom running over the front group reaches the door face and shrinks the door at that edge.
#[test]
fn joint_priority_over_front_works_for_sides_and_bottom() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    let part = |s: &Session, k: &str| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| p.key == k)
            .expect("the part")
    };
    let door = key("door:0");
    for role in ["left-side", "right-side", "bottom"] {
        s.execute(
            "joint.set",
            &json!({"part": key(role), "over": key("front")}),
        )
        .unwrap();
    }
    let left = part(&s, &key("left-side"));
    let right = part(&s, &key("right-side"));
    let bottom = part(&s, &key("bottom"));
    assert_eq!(left.size[2], 616.0, "the left side reaches the door face");
    assert_eq!(right.size[2], 616.0, "the right side reaches the door face");
    assert_eq!(bottom.size[2], 616.0, "the bottom reaches the door face");
    let d = part(&s, &door);
    assert_eq!(
        d.origin[0],
        16.0 + 2.0,
        "the door stops at the left side inner face"
    );
    assert_eq!(
        d.size[0],
        (800.0 - 16.0 - 2.0 - 18.0 - 2.0) / 2.0,
        "the two leaves share the opening between the sides"
    );
    assert_eq!(
        d.origin[1],
        80.0 + 16.0 + 2.0,
        "the door starts above the bottom panel"
    );
}

/// Priority against the back panel: a panel that wins extends backwards and the back shrinks at that edge.
#[test]
fn joint_priority_over_back_shrinks_the_back_and_extends_the_panel() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let key = |role: &str| format!("{id}:{role}");
    let boxes = |s: &Session| -> std::collections::BTreeMap<String, ([f64; 3], [f64; 3])> {
        build(&s.project)
            .unwrap()
            .into_iter()
            .map(|p| (p.key.clone(), (p.origin, p.size)))
            .collect()
    };
    let before = boxes(&s);
    let top = key("top");
    let back = key("back");
    let left = key("left-side");
    assert_eq!(before[&back].0[2], -603.0);
    assert_eq!(before[&back].1, [800.0, 1920.0, 3.0]);
    let rows = s.execute("joint.list", &json!({"part": back})).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(
        rows.len(),
        4,
        "the back meets both sides, top and bottom: {rows:?}"
    );
    assert!(
        rows.iter()
            .all(|r| r["default_winner"] == json!(back) && r["winner"] == json!(back))
    );
    s.execute("joint.set", &json!({"part": top, "over": back}))
        .unwrap();
    let after = boxes(&s);
    assert_eq!(after[&top].0[2], -603.0, "the top extends past the back");
    assert_eq!(
        after[&top].1[2], 603.0,
        "top depth grows by the back thickness"
    );
    assert_eq!(after[&back].0[1], 80.0);
    assert_eq!(
        after[&back].1[1],
        1920.0 - 16.0,
        "the back stops under the top"
    );
    s.execute("joint.set", &json!({"part": left, "over": back}))
        .unwrap();
    let after = boxes(&s);
    assert_eq!(after[&left].0[2], -603.0);
    assert_eq!(after[&left].1[2], 603.0);
    assert_eq!(
        after[&back].0[0], 16.0,
        "the back starts at the left side inner face"
    );
    assert_eq!(after[&back].1[0], 800.0 - 16.0);
    s.execute("joint.clear", &json!({"part": top, "other": back}))
        .unwrap();
    s.execute("joint.clear", &json!({"part": left, "other": back}))
        .unwrap();
    assert_eq!(boxes(&s), before, "clearing restores the exact geometry");
}

/// An oversized top panel that projects into the front plane is discounted from the overlay door's available height.
#[test]
fn overlay_door_discounts_an_oversized_top() {
    let mut s = Session::new(Project::new("Oversized top"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "doors": 0}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "oversize.set",
        &json!({"part": format!("{id}:top"), "reference": format!("{id}:front"), "delta": 20}),
    )
    .unwrap();
    let before = build(&s.project).unwrap();
    let top = before
        .iter()
        .find(|p| p.key == format!("{id}:top"))
        .unwrap();
    assert_eq!(
        top.origin[2] + top.size[2],
        20.0,
        "the top projects 20 mm forward"
    );

    let block = s
        .execute(
            "door.add",
            &json!({"at": [300.0, 360.0], "material": "Chipboard 16", "mount": "overlay", "cabinet": id}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    assert!(block > 0);
    let door = parts
        .iter()
        .find(|p| p.owner == id && p.kind == Kind::Door)
        .expect("the door attached to the cabinet");
    assert_eq!(door.origin[1], 2.0);
    assert_eq!(
        door.origin[1] + door.size[1],
        702.0,
        "the available height stops at the top panel's inner face minus the gap"
    );
    assert_eq!(door.origin[2], 0.0);
    let overlaps = |a: &Part, b: &Part| {
        (0..3).all(|k| {
            a.origin[k] < b.origin[k] + b.size[k] - 1e-6
                && b.origin[k] < a.origin[k] + a.size[k] - 1e-6
        })
    };
    let hits: Vec<&str> = parts
        .iter()
        .filter(|p| p.key != door.key && p.owner == id)
        .filter(|p| overlaps(door, p))
        .map(|p| p.key.as_str())
        .collect();
    assert!(hits.is_empty(), "the door intersects {hits:?}");
}

/// A negative oversize shrinks a door on the side facing the referenced part, keeping the opposite edge.
#[test]
fn oversize_shrinks_a_door_against_its_left_side() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    let side = format!("{id}:left-side");
    let part = |s: &Session, k: &str| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| p.key == k)
            .expect("the part")
    };
    let before = part(&s, &door);
    let side_before = part(&s, &side);
    s.execute(
        "oversize.set",
        &json!({"part": door, "reference": side, "delta": -1}),
    )
    .unwrap();
    let after = part(&s, &door);
    let (b_lo, b_hi) = (before.origin[0], before.origin[0] + before.size[0]);
    let (a_lo, a_hi) = (after.origin[0], after.origin[0] + after.size[0]);
    assert!(
        (a_lo - (b_lo + 1.0)).abs() < 1e-6,
        "the edge facing the side moves 1 mm inward: {b_lo} -> {a_lo}"
    );
    assert!(
        (a_hi - b_hi).abs() < 1e-6,
        "the opposite edge stays at {b_hi}"
    );
    assert!(
        (after.size[0] - (before.size[0] - 1.0)).abs() < 1e-6,
        "the door is 1 mm narrower"
    );
    let (cut_before, cut_after) = (before.panel.cut_size(), after.panel.cut_size());
    assert_eq!(
        cut_before.0, cut_after.0,
        "the cut length (height) is unchanged"
    );
    assert!(
        (cut_after.1 - (cut_before.1 - 1.0)).abs() < 1e-6,
        "the cut width follows the oversize: {cut_before:?} -> {cut_after:?}"
    );
    assert_eq!(part(&s, &side), side_before, "the reference is unchanged");
}

/// A positive oversize grows the door toward the referenced side; 0 and clear restore it exactly.
#[test]
fn oversize_grows_and_clears_back_to_the_original() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    let side = format!("{id}:left-side");
    let boxes = |s: &Session| -> std::collections::BTreeMap<String, ([f64; 3], [f64; 3])> {
        build(&s.project)
            .unwrap()
            .into_iter()
            .map(|p| (p.key.clone(), (p.origin, p.size)))
            .collect()
    };
    let before = boxes(&s);
    let width = before[&door].1[0];
    s.execute(
        "oversize.set",
        &json!({"part": door, "reference": side, "delta": 1}),
    )
    .unwrap();
    let grown = boxes(&s);
    assert!(
        (grown[&door].1[0] - (width + 1.0)).abs() < 1e-6,
        "the door is 1 mm wider"
    );
    assert!(
        (grown[&door].0[0] - (before[&door].0[0] - 1.0)).abs() < 1e-6,
        "it grows towards the side"
    );
    s.execute(
        "oversize.set",
        &json!({"part": door, "reference": side, "delta": 0}),
    )
    .unwrap();
    assert_eq!(boxes(&s), before, "a zero delta removes the edit");
    s.execute(
        "oversize.set",
        &json!({"part": door, "reference": side, "delta": -1}),
    )
    .unwrap();
    s.execute("oversize.clear", &json!({"part": door, "reference": side}))
        .unwrap();
    assert_eq!(boxes(&s), before, "clearing restores the door");
}

/// A drawer front takes a sideways oversize against the side with an explicit axis, whatever the
/// centre distance would pick; its height stays and the facing edge moves.
#[test]
fn oversize_axis_moves_a_drawer_front_sideways() {
    let mut s = Session::new(Project::new("Drawers"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 300.0, "height": 720.0, "depth": 560.0, "material": "Board", "drawers": [0, 0, 0]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let parts = build(&s.project).unwrap();
    let front = parts
        .iter()
        .find(|p| p.kind == Kind::Drawer && p.key.ends_with(":front"))
        .expect("a drawer front");
    let counter = parts
        .iter()
        .find(|p| p.key == format!("{id}:top"))
        .expect("the top panel");
    let (fkey, tkey) = (front.key.clone(), counter.key.clone());
    let before = front.clone();
    s.execute(
        "oversize.set",
        &json!({"part": fkey, "reference": format!("{id}:left-side"), "delta": -10.0, "axis": "x"}),
    )
    .unwrap();
    let after = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.key == fkey)
        .unwrap();
    assert!((after.origin[0] - (before.origin[0] + 10.0)).abs() < 1e-6);
    assert!((after.size[0] - (before.size[0] - 10.0)).abs() < 1e-6);
    assert!((after.size[1] - before.size[1]).abs() < 1e-6);

    // Vertical oversize against the top panel grows the top edge only.
    s.execute(
        "oversize.set",
        &json!({"part": fkey, "reference": tkey, "delta": 5.0, "axis": "y"}),
    )
    .unwrap();
    let grown = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.key == fkey)
        .unwrap();
    assert!((grown.size[1] - (before.size[1] + 5.0)).abs() < 1e-6);
    assert!((grown.origin[1] - before.origin[1]).abs() < 1e-6);
    assert!((grown.size[0] - after.size[0]).abs() < 1e-6);
    assert!(matches!(s.project.part_edits[0].oversize[0].axis, Some(0)));
}

/// The oversize survives save and load; an unknown reference is refused./// The oversize survives save and load; an unknown reference is refused.
#[test]
fn oversize_round_trips_and_validates() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    let side = format!("{id}:left-side");
    s.execute(
        "oversize.set",
        &json!({"part": door, "reference": side, "delta": -1}),
    )
    .unwrap();
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    assert_eq!(build(&back).unwrap(), build(&s.project).unwrap());
    let err = s
        .execute(
            "oversize.set",
            &json!({"part": door, "reference": "nope", "delta": -1}),
        )
        .unwrap_err();
    assert!(
        err.contains("nope"),
        "the unknown reference is named: {err}"
    );
}

/// A shelf shrinks against the partition it touches; the opposite end stays at the side.
#[test]
fn oversize_shrinks_a_shelf_against_the_partition() {
    let mut s = wardrobe();
    let parts = build(&s.project).unwrap();
    let shelf = parts
        .iter()
        .find(|p| p.key.contains(":shelf:") && p.origin[0] < 20.0)
        .expect("the shelf in the left section");
    let partition = parts
        .iter()
        .find(|p| p.key.contains(":partition:"))
        .expect("the partition");
    let (shelf_key, partition_key, width) =
        (shelf.key.clone(), partition.key.clone(), shelf.size[0]);
    s.execute(
        "oversize.set",
        &json!({"part": shelf_key, "reference": partition_key, "delta": -1}),
    )
    .unwrap();
    let after = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.key == shelf_key)
        .unwrap();
    assert!(
        (after.size[0] - (width - 1.0)).abs() < 1e-6,
        "the shelf shrinks at the partition"
    );
    assert!(
        (after.origin[0] - 16.0).abs() < 1e-6,
        "the end at the side stays put"
    );
}

/// Oversize toward the front and the back moves the front/back edge along Z, even without reference parts.
#[test]
fn oversize_direction_moves_the_front_and_back_edges() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let top = format!("{id}:top");
    let front = format!("{id}:front");
    let back = format!("{id}:back");
    let part = |s: &Session, k: &str| {
        build(&s.project)
            .unwrap()
            .into_iter()
            .find(|p| p.key == k)
            .expect("the part")
    };
    s.execute(
        "oversize.set",
        &json!({"part": top, "reference": front, "delta": 20}),
    )
    .unwrap();
    let p = part(&s, &top);
    assert_eq!(p.origin[2], -600.0, "the back edge stays");
    assert_eq!(p.size[2], 620.0, "the front edge grows 20 mm forward");
    s.execute(
        "oversize.set",
        &json!({"part": top, "reference": back, "delta": 20}),
    )
    .unwrap();
    let p = part(&s, &top);
    assert_eq!(p.origin[2], -620.0, "the back edge grows 20 mm backward");
    assert_eq!(p.size[2], 640.0, "the front edge keeps its 620 mm");
    assert_eq!(
        part(&s, &back).size[2],
        3.0,
        "the reference back panel does not change"
    );
    s.execute(
        "oversize.set",
        &json!({"part": top, "reference": front, "delta": 0}),
    )
    .unwrap();
    let p = part(&s, &top);
    assert_eq!((p.origin[2], p.size[2]), (-620.0, 620.0));
    s.execute("oversize.clear", &json!({"part": top, "reference": back}))
        .unwrap();
    let p = part(&s, &top);
    assert_eq!((p.origin[2], p.size[2]), (-600.0, 600.0));
}

/// The depth directions work with no front parts (the reference is the cabinet direction itself) and round-trip.
#[test]
fn oversize_direction_works_without_fronts_and_round_trips() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    s.execute("cabinet.set", &json!({"id": id, "doors": 0}))
        .unwrap();
    let top = format!("{id}:top");
    let front = format!("{id}:front");
    let rows = s.execute("joint.list", &json!({"part": top})).unwrap();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|r| r["b"] != json!(front)),
        "no front row without fronts: {rows:?}"
    );
    let err = s
        .execute("joint.set", &json!({"part": top, "over": front}))
        .unwrap_err();
    assert!(
        err.contains("no part"),
        "no front group without fronts: {err}"
    );
    s.execute(
        "oversize.set",
        &json!({"part": top, "reference": front, "delta": 15}),
    )
    .unwrap();
    let saved = s.project.save();
    let loaded = Project::load(&saved).unwrap();
    let part = build(&loaded)
        .unwrap()
        .into_iter()
        .find(|p| p.key == top)
        .unwrap();
    assert_eq!((part.origin[2], part.size[2]), (-600.0, 615.0));
    assert!(
        loaded
            .part_edits
            .iter()
            .any(|e| e.oversize.iter().any(|o| o.reference == front)),
        "the direction reference survives save and load"
    );
    // A front panel has no front/back edge: its Z is the thickness.
    let mut s = wardrobe();
    let door = format!("{id}:door:0");
    let err = s
        .execute(
            "oversize.set",
            &json!({"part": door, "reference": front, "delta": 5}),
        )
        .unwrap_err();
    assert!(
        err.contains("no front or back edge"),
        "a door cannot be oversized in thickness: {err}"
    );
}

/// Top and bottom panels running over the front group trim the drawer fronts and extend the panels' depth.
#[test]
fn joint_priority_over_front_works_for_drawers() {
    let mut s = Session::new(Project::new("Drawers"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 820, "depth": 500, "material": "Chipboard 16", "plinth": 100, "drawers": [0, 0, 0]}),
    )
    .unwrap();
    let id = s.project.cabinets[0].id;
    let front = format!("{id}:front");
    s.execute(
        "joint.set",
        &json!({"part": format!("{id}:top"), "over": front}),
    )
    .unwrap();
    s.execute(
        "joint.set",
        &json!({"part": format!("{id}:bottom"), "over": front}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let top = part_by_key(&parts, &format!("{id}:top"));
    let bottom = part_by_key(&parts, &format!("{id}:bottom"));
    assert_eq!(top.size[2], 516.0, "the top reaches the drawer front face");
    assert_eq!(
        bottom.size[2], 516.0,
        "the bottom reaches the drawer front face"
    );
    let mut fronts: Vec<&Part> = parts.iter().filter(|p| p.kind == Kind::Drawer).collect();
    fronts.sort_by(|a, b| a.origin[1].total_cmp(&b.origin[1]));
    assert_eq!(fronts.len(), 3);
    assert_eq!(
        fronts[0].origin[1],
        100.0 + 16.0 + 2.0,
        "the lowest front starts above the bottom panel"
    );
    assert_eq!(
        fronts[2].origin[1] + fronts[2].size[1],
        820.0 - 16.0 - 2.0,
        "the top front stops under the top panel"
    );
}

fn part_boxes(p: &Project) -> std::collections::BTreeMap<String, ([f64; 3], [f64; 3])> {
    build(p)
        .unwrap()
        .into_iter()
        .map(|p| (p.key.clone(), (p.origin, p.size)))
        .collect()
}

fn part_by_key<'a>(parts: &'a [Part], key: &str) -> &'a Part {
    parts
        .iter()
        .find(|p| p.key == key)
        .unwrap_or_else(|| panic!("no part “{key}”"))
}

/// A per-part offset moves only that part and survives save and load.
#[test]
fn part_offset_moves_only_that_part_and_round_trips() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    let side = format!("{id}:left-side");
    let before = part_boxes(&s.project);
    s.execute("part.set", &json!({"key": door, "offset": [10, 5, -2]}))
        .unwrap();
    let after = part_boxes(&s.project);
    for k in 0..3 {
        assert!(
            (after[&door].0[k] - (before[&door].0[k] + [10.0, 5.0, -2.0][k])).abs() < 1e-6,
            "axis {k} moves by the offset"
        );
        assert!(
            (after[&door].1[k] - before[&door].1[k]).abs() < 1e-6,
            "axis {k} keeps its size"
        );
    }
    assert_eq!(
        after[&side], before[&side],
        "the rest of the cabinet stays put"
    );
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    assert_eq!(part_boxes(&back), after);
    s.execute("part.set", &json!({"key": door, "offset": null}))
        .unwrap();
    assert_eq!(part_boxes(&s.project), before, "clearing restores the door");
}

/// A material override changes the board and its thickness; the door keeps its width and height.
#[test]
fn part_material_override_changes_the_board_and_round_trips() {
    let mut s = wardrobe();
    s.execute(
        "material.add",
        &json!({"name": "Chipboard Oak 25", "thickness": 25}),
    )
    .unwrap();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    let side = format!("{id}:left-side");
    let before = part_by_key(&build(&s.project).unwrap(), &door).clone();
    let side_before = part_by_key(&build(&s.project).unwrap(), &side).clone();
    s.execute(
        "part.set",
        &json!({"key": door, "material": "Chipboard Oak 25"}),
    )
    .unwrap();
    let after = part_by_key(&build(&s.project).unwrap(), &door).clone();
    assert_eq!(
        crate::panel::material_name(&after.panel.material),
        "Chipboard Oak 25"
    );
    assert_eq!(after.panel.thickness, 25.0);
    assert_eq!(after.size[2], 25.0, "the door grows through its thickness");
    assert_eq!(
        after.origin[2], before.origin[2],
        "the back face stays where it was"
    );
    assert_eq!(
        after.panel.size, before.panel.size,
        "the width and height stay"
    );
    let parts = build(&s.project).unwrap();
    assert_eq!(
        part_by_key(&parts, &side),
        &side_before,
        "other parts keep their material"
    );
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(back, s.project);
    let err = s
        .execute("part.set", &json!({"key": door, "material": "nope"}))
        .unwrap_err();
    assert!(err.contains("nope"), "the unknown material is named: {err}");
    s.execute("part.set", &json!({"key": door, "material": null}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(
        part_by_key(&parts, &door),
        &before,
        "clearing restores the board"
    );
}

/// An edge override replaces the banded sides of one part; the rest of the cabinet keeps its banding.
#[test]
fn part_edge_override_replaces_the_banded_sides() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let side = format!("{id}:left-side");
    let door = format!("{id}:door:0");
    let parts = build(&s.project).unwrap();
    let before = part_by_key(&parts, &side).panel.edges.clone();
    assert!(!before.is_empty(), "the side is banded by the cabinet");
    s.execute("part.set", &json!({"key": side, "edges": {"material": "PVC 0.4 white", "segments": [0, 2], "clip": true, "allowance": 0.5}})).unwrap();
    let parts = build(&s.project).unwrap();
    let after = part_by_key(&parts, &side);
    let segments: Vec<usize> = after.panel.edges.iter().map(|e| e.segment).collect();
    assert_eq!(segments, vec![0, 2], "only the chosen sides are banded");
    assert!(
        after
            .panel
            .edges
            .iter()
            .all(|e| e.clip && e.allowance == 0.5)
    );
    assert_eq!(
        part_by_key(&parts, &door).panel.edges.len(),
        4,
        "the door keeps its banding"
    );
    let back = Project::load(&s.project.save()).unwrap();
    assert_eq!(build(&back).unwrap(), build(&s.project).unwrap());
    let err = s
        .execute(
            "part.set",
            &json!({"key": side, "edges": {"material": "nope", "segments": [0]}}),
        )
        .unwrap_err();
    assert!(err.contains("nope"), "the unknown banding is named: {err}");
    s.execute("part.set", &json!({"key": side, "edges": null}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(
        part_by_key(&parts, &side).panel.edges,
        before,
        "clearing restores the banding"
    );
}

/// Deleting a part also deletes its overrides; unknown part keys are refused.
#[test]
fn part_overrides_are_pruned_when_the_part_disappears() {
    let mut s = wardrobe();
    let id = s.project.cabinets[0].id;
    let door = format!("{id}:door:0");
    s.execute("part.set", &json!({"key": door, "offset": [5, 0, 0]}))
        .unwrap();
    assert!(s.project.part_edits.iter().any(|e| e.key == door));
    let err = s
        .execute("part.set", &json!({"key": "nope", "offset": [1, 0, 0]}))
        .unwrap_err();
    assert!(err.contains("nope"), "the unknown part is named: {err}");
    s.execute("cabinet.set", &json!({"id": id, "doors": 0}))
        .unwrap();
    assert!(
        s.project.part_edits.is_empty(),
        "the edit of the deleted door is gone: {:?}",
        s.project.part_edits
    );
}

/// Deleting a panel takes its fasteners with it: no orphan fastener survives the delete.
#[test]
fn deleting_a_panel_takes_its_fasteners_with_it() {
    let mut s = Session::new(Project::new("Base unit"));
    s.execute(
        "material.add",
        &json!({"name": "Chipboard 16", "thickness": 16}),
    )
    .unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap() as u32;
    let side = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "vertical", "size": [500, 700], "position": [0, 0, 0]})).unwrap());
    let top = id(s.execute("panel.add", &json!({"material": "Chipboard 16", "plane": "horizontal", "size": [600, 500], "position": [16, 684, 0]})).unwrap());
    s.execute(
        "fastener.add",
        &json!({"kind": "Minifix 15 cam", "a": side, "b": top}),
    )
    .unwrap();
    assert_eq!(s.project.fasteners.len(), 1);
    s.execute("panel.remove", &json!({"id": top})).unwrap();
    assert!(
        s.project.fasteners.is_empty(),
        "the fastener went with the panel: {:?}",
        s.project.fasteners
    );
    s.execute("panel.remove", &json!({"id": side})).unwrap();
    assert!(s.project.fasteners.is_empty());
}

/// An old project without part ids loads: every part gets a unique key and rebuilds the same.
#[test]
fn legacy_kitchen_fixture_loads_with_unique_keys() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/kitchen/kitchen.dcraft"
    );
    let json = std::fs::read_to_string(path).unwrap();
    let project = Project::load(&json).unwrap();
    let parts = build(&project).unwrap();
    assert!(
        parts.len() > 50,
        "the fixture is a full kitchen: {} parts",
        parts.len()
    );
    let mut keys: Vec<&str> = parts.iter().map(|p| p.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), parts.len(), "every part has its own key");
    assert!(
        project
            .cabinets
            .iter()
            .all(|c| c.partition_ids.len() == c.partitions.len())
    );
    assert!(
        project
            .cabinets
            .iter()
            .all(|c| c.drawer_ids.len() == c.drawers.len())
    );
    let back = Project::load(&project.save()).unwrap();
    assert_eq!(build(&back).unwrap(), parts, "save and load keep the parts");
}

/// Drawers in their own space: a shelf divides the cabinet, the lower space gets two fronts with a
/// shared gola and the upper space one front with the gola above it under the top panel.
#[test]
fn drawers_in_spaces() {
    let mut s = Session::new(Project::new("Spaces"));
    s.execute(
        "material.add",
        &json!({"name": "Blanco 18", "thickness": 18}),
    )
    .unwrap();
    s.project.methods.push(Method {
        name: "Gola 25".into(),
        gola: Some(Gola {
            gap: 25.0,
            ..Default::default()
        }),
        ..Default::default()
    });
    s.execute(
        "cabinet.add",
        &json!({
            "name": "Bajo cajones 430", "width": 430, "height": 800, "depth": 550,
            "material": "Blanco 18", "method": "Gola 25", "gola": true,
            "shelves": [{"section": 0, "height": 554.0, "null": true}],
            "drawer_spaces": [
                {"section": 0, "bottom": 0.0, "heights": [250.0, 250.0]},
                {"section": 0, "bottom": 554.0, "heights": [150.0]}
            ]
        }),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let mut fronts: Vec<(f64, f64)> = parts
        .iter()
        .filter(|p| p.kind == Kind::Drawer)
        .map(|p| (p.origin[1], p.size[1]))
        .collect();
    fronts.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The null panel at 554 divides at 572 (18 + 554): the lower fronts hang from it, two millimetres
    // below, so nothing but the door gap shows between the top front and them; the upper front ends
    // where the gola under the top panel starts.
    // The bottom front covers the bottom panel's edge: it reaches 2 mm above the floor.
    assert_eq!(fronts, [(2.0, 293.0), (320.0, 250.0), (572.0, 150.0)]);
    assert!(
        !parts.iter().any(|p| p.panel.name == "Shelf"),
        "a null panel has no board"
    );
    // Two profiles: one between the lower fronts, one above the upper front. Two strips each.
    let gola: Vec<_> = parts.iter().filter(|p| p.panel.name == "Gola").collect();
    assert_eq!(gola.len(), 4, "two profiles of a floor and a back");
    let above = gola
        .iter()
        .filter(|p| p.size[1] == 18.0)
        .map(|p| p.origin[1])
        .fold(f64::MIN, f64::max);
    assert!(
        (above - (722.0 - 10.0 - 18.0)).abs() < 1e-9,
        "the top floor sits under the front edge: {above}"
    );
    // A shelf inside a stack's space stops the stack: it does not fit any more.
    assert!(
        s.execute(
            "cabinet.set",
            &json!({"id": 1, "shelves": [{"section": 0, "height": 150.0}]})
        )
        .is_err()
    );
    // Half drawers: the same lower space and a door above it — the door starts above the last front.
    s.execute(
        "cabinet.add",
        &json!({
            "name": "Half drawers", "width": 600, "height": 800, "depth": 550,
            "material": "Blanco 18", "doors": 1,
            "drawer_spaces": [{"section": 0, "bottom": 0.0, "heights": [250.0, 250.0]}]
        }),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let door = parts
        .iter()
        .find(|p| p.owner == 2 && p.kind == Kind::Door)
        .expect("a door above the drawers");
    assert!(
        (door.origin[1] - 506.0).abs() < 1e-9,
        "the door starts above the last front: {:?}",
        door.origin
    );
}

/// The gola between the fronts only: a space that reaches the top panel gets no profile above its last front,
/// and the top front keeps the ordinary door gap to the top.
#[test]
fn gola_between_the_fronts_only() {
    let mut s = Session::new(Project::new("Gola top"));
    s.execute(
        "material.add",
        &json!({"name": "Blanco 18", "thickness": 18}),
    )
    .unwrap();
    s.project.methods.push(Method {
        name: "Gola 25".into(),
        gola: Some(Gola {
            gap: 25.0,
            ..Default::default()
        }),
        ..Default::default()
    });
    s.execute(
        "cabinet.add",
        &json!({
            "width": 600, "height": 450, "depth": 450, "material": "Blanco 18",
            "method": "Gola 25", "gola": true, "gola_top": false,
            "drawer_spaces": [{"section": 0, "bottom": 0.0, "heights": [0.0, 0.0]}]
        }),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let mut fronts: Vec<(f64, f64)> = parts
        .iter()
        .filter(|p| p.kind == Kind::Drawer)
        .map(|p| (p.origin[1], p.size[1]))
        .collect();
    fronts.sort_by(|a, b| a.0.total_cmp(&b.0));
    // 450 high, 18 boards: the space runs from 25 (the gola gap at the bottom, grown down to 2) to 448,
    // the door gap below the top panel; the two fronts share 423 mm with the 25 mm profile gap between them.
    assert_eq!(fronts, [(2.0, 222.0), (249.0, 199.0)]);
    let gola: Vec<_> = parts.iter().filter(|p| p.panel.name == "Gola").collect();
    assert_eq!(
        gola.len(),
        2,
        "one profile between the fronts, none above them"
    );
}

#[test]
fn a_panel_added_to_a_cabinet_hangs_from_it() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 0.0, 0.0]}),
    )
    .unwrap();
    let id = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [400.0, 300.0], "position": [1100.0, 400.0, 100.0], "cabinet": 1}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    // The panel lives in the cabinet, not in the project tree.
    assert_eq!(
        s.project
            .objects
            .iter()
            .filter(|o| matches!(o, Object::Panel(p) if p.id == id))
            .count(),
        0
    );
    let c = &s.project.cabinets[0];
    assert!(
        c.parts
            .iter()
            .any(|o| matches!(o, Object::Panel(p) if p.id == id))
    );
    // It is built with the cabinet as owner and measured from its corner.
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == id).unwrap();
    assert_eq!(p.owner, 1);
    assert!(
        (p.origin[0] - 1100.0).abs() < 1.0,
        "x from the cabinet corner: {:?}",
        p.origin
    );
    assert!(
        (p.origin[1] - 400.0).abs() < 1.0,
        "y as given: {:?}",
        p.origin
    );
}

/// Panels and fronts hung from a cabinet (hand-drawn shelves, doors, drawers) are edited
/// individually: position, name, edges, contour, removal; no need to explode the cabinet.
#[test]
fn a_panel_added_to_a_cabinet_is_edited_as_an_individual_part() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "edge.add",
        &json!({"name": "PVC", "thickness": 0.4, "width": 19.0}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 0.0, 0.0]}),
    )
    .unwrap();
    let id = s
        .execute(
            "panel.add",
            &json!({"material": "Board", "plane": "horizontal", "size": [400.0, 300.0], "position": [1100.0, 400.0, 100.0], "cabinet": 1}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let before = build(&s.project)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
        .origin;
    let fp = s
        .project
        .panel(id)
        .expect("cabinet panel is found by id")
        .clone();
    let moved = [
        fp.frame.origin[0] + 50.0,
        fp.frame.origin[1] + 20.0,
        fp.frame.origin[2] + 20.0,
    ];
    s.execute(
        "panel.set",
        &json!({
            "id": id,
            "name": "Estante",
            "frame": {"origin": moved, "x": fp.frame.x, "y": fp.frame.y, "z": fp.frame.z}
        }),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == id).unwrap();
    assert_eq!(p.panel.name, "Estante");
    let delta: Vec<f64> = (0..3).map(|k| p.origin[k] - before[k]).collect();
    assert!((delta[0] - 50.0).abs() < 1e-6, "x moved: {delta:?}");
    assert!((delta[1] - 20.0).abs() < 1e-6, "y moved: {delta:?}");
    assert!((delta[2] - 20.0).abs() < 1e-6, "z moved: {delta:?}");

    let segments: Vec<usize> = (0..p.panel.segs.len()).collect();
    s.execute(
        "panel.edge",
        &json!({"id": id, "segments": segments, "edge": "PVC", "clip": true}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    assert_eq!(
        parts.iter().find(|p| p.id == id).unwrap().panel.edges.len(),
        4
    );

    s.execute("panel.resize", &json!({"id": id, "size": [350.0, 250.0]}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    let p = parts.iter().find(|p| p.id == id).unwrap();
    assert_eq!((p.size[0], p.size[2]), (350.0, 250.0));

    s.execute(
        "panel.groove",
        &json!({"id": id, "segment": 0, "width": 5.0, "depth": 5.0, "offset": 10.0}),
    )
    .unwrap();
    assert_eq!(
        build(&s.project)
            .unwrap()
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .panel
            .grooves
            .len(),
        1
    );
    s.execute("panel.groove_remove", &json!({"id": id, "index": 0}))
        .unwrap();

    s.execute("panel.remove", &json!({"id": id})).unwrap();
    assert!(s.project.panel(id).is_none());
    assert!(build(&s.project).unwrap().iter().all(|p| p.id != id));
}

#[test]
fn a_door_added_to_a_cabinet_is_edited_and_removed_as_a_panel() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 0.0, 0.0]}),
    )
    .unwrap();
    let block = s
        .execute(
            "door.add",
            &json!({"at": [1300.0, 400.0], "material": "Board", "cabinet": 1}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    fn panel_in(objects: &[Object], block: u32) -> Option<u32> {
        for o in objects {
            match o {
                Object::Block(b) if b.id == block => {
                    return b.children.iter().find_map(|c| match c {
                        Object::Panel(p) => Some(p.id),
                        _ => None,
                    });
                }
                Object::Block(b) => {
                    if let Some(id) = panel_in(&b.children, block) {
                        return Some(id);
                    }
                }
                _ => {}
            }
        }
        None
    }
    let leaf = panel_in(&s.project.cabinets[0].parts, block).expect("door leaf panel");
    s.execute("panel.set", &json!({"id": leaf, "name": "Puerta custom"}))
        .unwrap();
    let parts = build(&s.project).unwrap();
    assert!(
        parts
            .iter()
            .any(|p| p.id == leaf && p.panel.name == "Puerta custom")
    );
    s.execute("object.remove", &json!({"ids": [leaf]})).unwrap();
    let parts = build(&s.project).unwrap();
    assert!(parts.iter().all(|p| p.id != leaf));
    assert!(s.project.panel(leaf).is_none());
}

#[test]
fn a_door_added_to_a_cabinet_hangs_from_it() {
    let mut s = Session::new(Project::new("Kitchen"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 800.0, "depth": 550.0, "material": "Board", "position": [1000.0, 0.0, 0.0]}),
    )
    .unwrap();
    s.execute(
        "door.add",
        &json!({"at": [1300.0, 400.0], "material": "Board", "cabinet": 1}),
    )
    .unwrap();
    let parts = build(&s.project).unwrap();
    let door = parts
        .iter()
        .find(|p| p.panel.name.contains("Door") || p.panel.name.contains("Puerta"))
        .expect("a door part");
    assert_eq!(door.owner, 1, "the door hangs from the cabinet");
    assert!(
        door.origin[0] >= 1000.0 && door.origin[0] <= 1300.0,
        "inside the cabinet: {:?}",
        door.origin
    );
}

/// `cabinet.add` with `template` fills the preset fields and lets the rest override them.
#[test]
fn cabinet_add_fills_from_a_template_preset() {
    let mut s = mount_session();
    let out = s
        .execute(
            "cabinet.add",
            &json!({"template": "base_drawers", "material": "Mount board 18", "width": 500.0}),
        )
        .unwrap();
    let id = out["id"].as_u64().unwrap() as u32;
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.width, 500.0, "the override wins over the preset width");
    assert_eq!(c.height, 820.0, "height comes from the preset");
    assert_eq!(c.depth, 560.0);
    assert_eq!(c.drawers.len(), 3, "the preset has three drawer fronts");
    assert_eq!(c.material, "Mount board 18");

    // A preset is only valid for the command that creates it, and unknown ids are refused.
    assert!(
        s.execute(
            "corner.add",
            &json!({"template": "base_drawers", "material": "Mount board 18"})
        )
        .is_err()
    );
    assert!(
        s.execute(
            "cabinet.add",
            &json!({"template": "nope", "material": "Mount board 18"})
        )
        .is_err()
    );
}

/// `preview` runs a command on a copy: same answer, no change to the project or its undo.
#[test]
fn preview_validates_without_touching_the_project() {
    let mut s = mount_session();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Mount board 18"}),
    )
    .unwrap();
    let before = s.project.clone();
    let undo_before = s.can_undo();
    let out = s
        .preview("project.rename", &json!({"name": "Renamed by the dry run"}))
        .unwrap();
    let _ = out;
    assert_eq!(s.project, before, "the project is untouched");
    assert_eq!(s.can_undo(), undo_before, "no undo step was pushed");
    let cabinets = s.project.cabinets.len();
    assert!(
        s.preview("shelf.add", &json!({"cabinet": 999, "height": 100.0}))
            .is_err()
    );
    assert_eq!(s.project.cabinets.len(), cabinets);
}

/// Switching the mount type clears the fields of the former type so they cannot linger in the UI or checks.
#[test]
fn switching_mount_kind_clears_fields_of_other_types() {
    let mut s = mount_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0,
                "material": "Mount board 18", "mount": "hanging_rail",
                "rail": {"length": 700.0, "height": 25.0}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let mut to_anchored = templates::mount_fields(MountKind::Anchored);
    to_anchored["id"] = json!(id);
    s.execute("cabinet.set", &to_anchored).unwrap();
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.mount_kind(), MountKind::Anchored);
    assert!(c.anchor.is_some(), "the active anchored fields are set");
    assert!(
        c.rail.is_none() && c.cleat.is_none(),
        "the former rail is cleared: {:?} {:?}",
        c.rail,
        c.cleat
    );

    let mut to_standing = templates::mount_fields(MountKind::Standing);
    to_standing["id"] = json!(id);
    s.execute("cabinet.set", &to_standing).unwrap();
    let c = s.project.cabinets.iter().find(|c| c.id == id).unwrap();
    assert!(c.anchor.is_none() && c.rail.is_none() && c.cleat.is_none());
}

/// Inactive mount fields stored in an old file do not make validation fail for the active type.
#[test]
fn mount_validation_ignores_fields_of_inactive_types() {
    let mut s = mount_session();
    let id = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0,
                "material": "Mount board 18", "mount": "anchored"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "cabinet.set",
        &json!({"id": id, "rail": {"length": 0.0, "height": 0.0},
            "cleat": {"length": 0.0, "height": 0.0}}),
    )
    .unwrap();
    let checked = s.execute("mount.validate", &json!({"id": id})).unwrap();
    assert_eq!(
        checked["valid"], true,
        "stale rail/cleat are ignored: {checked}"
    );
}

/// Changing a cabinet material updates child panels that inherited the old cabinet material.
#[test]
fn changing_cabinet_material_updates_inherited_child_panels() {
    let mut s = Session::new(Project::new("Child materials"));
    for name in ["Material A", "Material B", "Material C"] {
        s.execute("material.add", &json!({"name": name, "thickness": 15.0}))
            .unwrap();
    }
    let cabinet = s
        .execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0,
                "material": "Material A"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let inherited = s
        .execute(
            "panel.add",
            &json!({"material": "Material A", "plane": "front", "size": [500.0, 500.0],
                "position": [50.0, 50.0, 0.0], "cabinet": cabinet, "name": "Inherited child"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let custom = s
        .execute(
            "panel.add",
            &json!({"material": "Material C", "plane": "front", "size": [200.0, 200.0],
                "position": [200.0, 100.0, 0.0], "cabinet": cabinet, "name": "Custom child"}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    s.execute(
        "cabinet.set",
        &json!({"id": cabinet, "material": "Material B"}),
    )
    .unwrap();
    assert_eq!(s.project.panel(inherited).unwrap().material, "Material B");
    assert_eq!(
        s.project.panel(custom).unwrap().material,
        "Material C",
        "an explicit child material is kept"
    );
    s.execute(
        "material.replace",
        &json!({"from": "Material B", "to": "Material A"}),
    )
    .unwrap();
    assert_eq!(s.project.panel(inherited).unwrap().material, "Material A");
}
