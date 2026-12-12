//! Drawing (".cabdraw") and render (".cabredr") documents end to end through the public API:
//! sheets with views, dimensions and a title block, the camera/lights/material model and the
//! format tags that keep the two documents apart.

use std::path::{Path, PathBuf};

use serde_json::json;

use cabinetcraft_core::assembly::Assembly;
use cabinetcraft_core::design::{Project, Session};
use cabinetcraft_core::drawing_doc::{self, Drawing};
use cabinetcraft_core::render_doc::{self, RenderDoc};

/// A fresh temporary directory per test, removed when the test ends (also on panic).
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-drawing-render-{test}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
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
fn drawing_renders_a_sheet_with_a_title_block_and_a_view() {
    let scratch = Scratch::new("sheet");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Base drawing", part.to_str().unwrap());
    drawing_doc::execute(&mut d, "drawing.set", &json!({"client": "Acme Kitchens"})).unwrap();
    let sheet = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"name": "A4", "title": "Base cabinet", "designation": "CC-001", "material": "Board", "order": "1"}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(&mut d, "view.add", &json!({"sheet": sheet, "kind": "front", "label": "Front", "position": [26, 24], "width": 100})).unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [26, 100], "to": [126, 100], "text": "600"}),
    )
    .unwrap();

    assert_eq!(d.sheets.len(), 1);
    assert_eq!(d.sheets[0].views.len(), 1);
    assert_eq!(d.sheets[0].dimensions.len(), 1);

    let svg = d.svg(sheet).unwrap();
    assert!(svg.starts_with("<svg"), "a sheet is one SVG document");
    assert!(svg.ends_with("</svg>"));
    assert!(
        svg.contains("CC-001"),
        "the title block shows the designation"
    );
    assert!(svg.contains("Base cabinet"));
    assert!(svg.contains("Scale 1:10"));
    assert!(svg.contains("Sheet 1"));
    assert!(svg.contains("Base drawing · Acme Kitchens"));
    assert!(svg.contains("Front"), "the view is labelled");
    assert!(svg.contains("600"), "the dimension keeps its text");
    assert!(
        svg.matches("<rect").count() >= 3,
        "background, frame, title block and part boxes"
    );
    assert!(
        svg.contains("<line"),
        "the title block and dimensions use lines"
    );

    let html = d.html().unwrap();
    assert!(html.contains("<!doctype html>"));
    assert!(html.contains("<svg"), "the HTML embeds the sheet SVG");
    assert!(html.contains("Base drawing"));
}

#[test]
fn drawing_save_and_load_keeps_sheets_views_and_dimensions() {
    let scratch = Scratch::new("round-trip");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Base drawing", part.to_str().unwrap());
    d.client = "Acme Kitchens".into();
    let sheet = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Base cabinet", "designation": "CC-001"}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "label": "Front", "width": 120}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "isometric", "label": "Iso"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [26, 100], "to": [126, 100]}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "note.add",
        &json!({"sheet": sheet, "text": "18 mm board"}),
    )
    .unwrap();

    let text = d.save();
    let back = Drawing::load(&text).unwrap();
    assert_eq!(back, d, "the drawing survives a save/load round trip");
    assert_eq!(back.format, drawing_doc::FORMAT);
    assert_eq!(back.client, "Acme Kitchens");
    assert_eq!(back.sheets.len(), 1);
    assert_eq!(back.sheets[0].views.len(), 2);
    assert_eq!(back.sheets[0].dimensions.len(), 1);
    assert_eq!(
        back.sheets[0].notes,
        vec![drawing_doc::Note::new("18 mm board")]
    );
    assert_eq!(
        back.sheets[0].views[1].kind,
        drawing_doc::ViewKind::Isometric
    );
    assert!(
        back.svg(sheet).unwrap().contains("Front"),
        "the reloaded drawing still renders"
    );
}

#[test]
fn drawing_front_view_uses_the_real_panel_contour() {
    let scratch = Scratch::new("contour");
    let mut s = Session::new(Project::new("Shaped door"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let id = s
        .execute(
            "panel.add",
            &json!({
                "material": "Board",
                "plane": "front",
                "size": [600.0, 720.0],
                "position": [0.0, 0.0, 0.0],
                "name": "Shaped door",
                "kind": "door"
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // R80 at the top-right corner: five segments instead of four, so the outline is no longer a rectangle.
    s.execute(
        "panel.corner",
        &json!({"id": id, "at": [600.0, 720.0], "radius": 80.0}),
    )
    .unwrap();
    let part = scratch.file("shaped.cabprt");
    cabinetcraft_core::write(&part, s.project.save()).unwrap();

    let mut d = Drawing::new("Shaped door", part.to_str().unwrap());
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Shaped door"})).unwrap()
        ["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "label": "Front"}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    let line = svg
        .lines()
        .find(|l| l.contains("<polyline ") && l.contains("points=\""))
        .expect("the front view is a polyline, not a box");
    let data = line
        .split("points=\"")
        .nth(1)
        .expect("the polyline has points")
        .split('"')
        .next()
        .unwrap();
    assert!(
        data.split_whitespace().count() > 4,
        "a rounded corner is a real polyline: {data}"
    );
    assert!(
        svg.matches("<rect").count() >= 3,
        "the sheet frame and title block remain"
    );
}

#[test]
fn drawing_bom_groups_parts_and_prints_the_table() {
    let scratch = Scratch::new("bom");
    let mut s = Session::new(Project::new("Two doors"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 2}),
    )
    .unwrap();
    s.project.ensure_uid();
    let part = scratch.file("two-doors.cabprt");
    cabinetcraft_core::write(&part, s.project.save()).unwrap();

    let mut d = Drawing::new("Two doors", part.to_str().unwrap());
    let sheet =
        drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Two doors"})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
    drawing_doc::execute(&mut d, "drawing.set", &json!({"sheet": sheet, "bom": true})).unwrap();

    let bom = drawing_doc::execute(&mut d, "drawing.bom", &json!({})).unwrap();
    let rows = bom["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["name"] == json!("Door") && r["qty"] == json!(2)),
        "two identical doors share one row: {rows:?}"
    );

    let svg = d.svg(sheet).unwrap();
    assert!(svg.contains("Qty"), "the BOM has a header");
    assert!(svg.contains(">2</text>"), "the grouped quantity is printed");

    let back = Drawing::load(&d.save()).unwrap();
    assert!(back.sheets[0].bom, "the flag survives save/load");
}

#[test]
fn render_document_round_trip_and_validation() {
    let scratch = Scratch::new("render");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut r = RenderDoc::new("Studio", part.to_str().unwrap());
    let set = render_doc::execute(
        &mut r,
        "render.set",
        &json!({"width": 1200, "height": 900, "preset": "wall-floor"}),
    )
    .unwrap();
    assert_eq!(set["width"], json!(1200));
    assert_eq!(set["preset"], json!("wall-floor"));
    render_doc::execute(
        &mut r,
        "camera.set",
        &json!({"yaw": 45.0, "pitch": 15.0, "target": [300, 400, 0], "zoom": 2.0}),
    )
    .unwrap();
    let light = render_doc::execute(
        &mut r,
        "light.add",
        &json!({"name": "Fill", "kind": "point", "at": [0, 2000, 0], "intensity": 0.4}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    render_doc::execute(
        &mut r,
        "material.set",
        &json!({"name": "Board", "value": "oak.png"}),
    )
    .unwrap();

    assert_eq!(r.lights.len(), 2, "the default sun plus the added fill");
    let text = r.save();
    let back = RenderDoc::load(&text).unwrap();
    assert_eq!(back, r);
    assert_eq!(back.width, 1200);
    assert_eq!(back.height, 900);
    assert_eq!(back.preset, "wall-floor");
    assert_eq!(back.camera.yaw, 45.0);
    assert_eq!(back.camera.pitch, 15.0);
    assert_eq!(back.camera.target, [300.0, 400.0, 0.0]);
    assert_eq!(back.camera.zoom, Some(2.0));
    assert_eq!(
        back.lights.iter().find(|l| l.id == light).unwrap().kind,
        render_doc::LightKind::Point
    );
    assert_eq!(
        back.materials.get("Board").map(String::as_str),
        Some("oak.png")
    );

    let settings = back.settings();
    assert_eq!(settings["width"], json!(1200));
    assert_eq!(settings["camera"]["yaw"], json!(45.0));

    // A picture below the minimum is refused, and the document on disk is validated on load.
    let mut too_small = back.clone();
    assert!(render_doc::execute(&mut too_small, "render.set", &json!({"width": 100})).is_err());
    let mut too_steep = back.clone();
    assert!(render_doc::execute(&mut too_steep, "camera.set", &json!({"pitch": 120.0})).is_err());
    let mut bad = back.clone();
    bad.width = 100;
    assert!(RenderDoc::load(&bad.save()).is_err());

    // The command reference lists the commands the test drives through `execute`.
    for name in ["render.set", "camera.set", "light.add", "material.set"] {
        assert!(
            render_doc::COMMANDS.iter().any(|(n, _)| *n == name),
            "{name} is documented"
        );
    }
}

#[test]
fn both_documents_refuse_a_foreign_format_tag() {
    let drawing = json!({"format": "cabinetcraft-render/1", "name": "Wrong"}).to_string();
    let err = Drawing::load(&drawing).unwrap_err();
    assert!(err.contains("unknown format"), "{err}");

    let render = json!({"format": "cabinetcraft-drawing/1", "name": "Wrong"}).to_string();
    let err = RenderDoc::load(&render).unwrap_err();
    assert!(err.contains("unknown format"), "{err}");

    let untagged = json!({"name": "No tag"}).to_string();
    assert!(Drawing::load(&untagged).is_err());
    assert!(RenderDoc::load(&untagged).is_err());
}

#[test]
fn drawing_views_can_target_one_project_instance() {
    let scratch = Scratch::new("project");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut a = Assembly::new("Kitchen", "Acme Kitchens");
    let instance = a
        .add(&part, Some("Base unit"), [0.0, 0.0, 0.0], 0.0)
        .unwrap();
    let built = a.parts().unwrap().len();
    assert!(built > 1, "a cabinet builds several parts");
    let project_file = scratch.file("kitchen.cabprj");
    cabinetcraft_core::write(&project_file, a.save()).unwrap();

    let mut d = Drawing::new("Kitchen drawing", project_file.to_str().unwrap());
    let sheet = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Kitchen", "designation": "CC-100"}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "instance": instance, "label": "Base unit"}),
    )
    .unwrap();

    let parts = d.source_parts().unwrap();
    assert_eq!(
        parts.len(),
        built,
        "a project source yields the built parts of its instances"
    );
    assert!(parts.iter().all(|p| p.owner == instance));

    let svg = d.svg(sheet).unwrap();
    assert!(svg.contains("CC-100"));
    assert!(
        svg.matches("<polyline").count() >= built,
        "one contour polyline per part plus the frame"
    );
}

#[test]
fn old_drawings_load_dimensions_as_aligned() {
    let scratch = Scratch::new("old-dimension");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    // A file written before `kind` existed: the field is absent.
    let text = json!({
        "format": drawing_doc::FORMAT,
        "name": "Old drawing",
        "client": "",
        "source": part.to_str().unwrap(),
        "sheets": [{
            "id": 1,
            "dimensions": [{"id": 2, "from": [26.0, 100.0], "to": [126.0, 100.0], "offset": 6.0, "text": ""}]
        }]
    })
    .to_string();
    let drawing = Drawing::load(&text).unwrap();
    assert_eq!(
        drawing.sheets[0].dimensions[0].kind,
        drawing_doc::DimensionKind::Aligned
    );
    let svg = drawing.svg(1).unwrap();
    assert!(
        svg.contains(">10,0</text>"),
        "the dimension still prints its measured value"
    );

    let back = Drawing::load(&drawing.save()).unwrap();
    assert_eq!(back, drawing, "the aligned default round-trips");
}

#[test]
fn drawing_old_sheets_load_with_a_standard_title_block_scale_one_and_no_layers() {
    let scratch = Scratch::new("old-defaults");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    // A file written before layers, title-block templates and the print scale existed.
    let text = json!({
        "format": drawing_doc::FORMAT,
        "name": "Old drawing",
        "client": "",
        "source": part.to_str().unwrap(),
        "sheets": [{"id": 1, "title": "Old sheet", "notes": ["18 mm board"]}]
    })
    .to_string();
    let drawing = Drawing::load(&text).unwrap();
    let sheet = &drawing.sheets[0];
    assert_eq!(sheet.title_block, drawing_doc::TitleBlock::Standard);
    assert_eq!(sheet.print_scale, 1.0);
    assert!(sheet.layers.is_empty(), "no layers in an old sheet");
    assert_eq!(sheet.notes, vec![drawing_doc::Note::new("18 mm board")]);
    assert!(
        sheet.notes[0].layer.is_empty(),
        "an old note sits on the default layer"
    );

    // The default render is A4 at 1:1, with one default group and no named layer.
    let svg = drawing.svg(1).unwrap();
    assert!(
        svg.contains(r#"width="297mm" height="210mm""#),
        "the print scale defaults to 1"
    );
    assert!(svg.contains(r#"<g id="layer-0">"#));
    assert!(!svg.contains("data-layer="));
    assert!(svg.contains("Scale 1:10") && svg.contains("Sheet 1"));

    // A note without a layer keeps the old file shape.
    let saved: serde_json::Value = serde_json::from_str(&drawing.save()).unwrap();
    assert!(
        saved["sheets"][0]["notes"][0].is_string(),
        "a note without a layer stays a bare string"
    );
    assert_eq!(Drawing::load(&drawing.save()).unwrap(), drawing);
}

#[test]
fn drawing_layers_round_trip_and_hide_their_elements() {
    let scratch = Scratch::new("layers");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Layers", part.to_str().unwrap());
    let sheet =
        drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Layers"})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "layer.add",
        &json!({"sheet": sheet, "name": "Furniture"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "layer.add",
        &json!({"sheet": sheet, "name": "Walls", "visible": false}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "label": "Front", "layer": "Furniture"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [26, 100], "to": [126, 100], "text": "600", "layer": "Walls"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "note.add",
        &json!({"sheet": sheet, "text": "18 mm board", "layer": "Furniture"}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.contains(r#"data-layer="Furniture""#),
        "a visible layer becomes a group"
    );
    assert!(svg.contains("Front"), "the view stays in the drawing");
    assert!(
        !svg.contains(r#"data-layer="Walls""#),
        "a hidden layer has no group"
    );
    assert!(
        !svg.contains(">600</text>"),
        "the dimension of a hidden layer is not drawn"
    );
    assert!(
        svg.contains("18 mm board"),
        "the note of a visible layer is drawn"
    );

    // The layer of each element survives a save/load round trip.
    let back = Drawing::load(&d.save()).unwrap();
    assert_eq!(back, d);
    assert_eq!(back.sheets[0].views[0].layer, "Furniture");
    assert_eq!(back.sheets[0].dimensions[0].layer, "Walls");
    assert_eq!(back.sheets[0].notes[0].layer, "Furniture");
    assert_eq!(back.sheets[0].layers.len(), 2);

    // Showing the layer again brings the dimension back.
    drawing_doc::execute(
        &mut d,
        "layer.set",
        &json!({"sheet": sheet, "name": "Walls", "visible": true}),
    )
    .unwrap();
    assert!(d.svg(sheet).unwrap().contains(">600</text>"));

    // Removing a layer returns its elements to the default layer.
    drawing_doc::execute(
        &mut d,
        "layer.remove",
        &json!({"sheet": sheet, "name": "Walls"}),
    )
    .unwrap();
    assert!(d.sheets[0].dimensions[0].layer.is_empty());
    assert!(d.svg(sheet).unwrap().contains(">600</text>"));

    // Unknown and duplicate layers are refused before anything changes.
    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [0, 0], "to": [10, 0], "layer": "Ghost"}),
    )
    .unwrap_err();
    assert!(err.contains("unknown layer"), "{err}");
    let err = drawing_doc::execute(
        &mut d,
        "layer.add",
        &json!({"sheet": sheet, "name": "Furniture"}),
    )
    .unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    let err = drawing_doc::execute(&mut d, "layer.add", &json!({"sheet": sheet, "name": "  "}))
        .unwrap_err();
    assert!(err.contains("name is required"), "{err}");
    assert_eq!(
        d.sheets[0].dimensions.len(),
        1,
        "a refused dimension leaves no trace"
    );
}

#[test]
fn drawing_title_block_templates_render() {
    let scratch = Scratch::new("title-block");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Base drawing", part.to_str().unwrap());
    d.client = "Acme Kitchens".into();
    let sheet = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Base cabinet", "designation": "CC-001"}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;

    let standard = d.svg(sheet).unwrap();
    assert_eq!(
        d.sheets[0].title_block,
        drawing_doc::TitleBlock::Standard,
        "the default template"
    );
    assert!(
        standard.contains("CC-001")
            && standard.contains("Scale 1:10")
            && standard.contains("Sheet 1")
    );
    assert!(standard.contains("Base drawing · Acme Kitchens"));
    assert_eq!(
        standard.matches("<line").count(),
        3,
        "two dividers and the vertical"
    );

    drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "title_block": "compact"}),
    )
    .unwrap();
    let compact = d.svg(sheet).unwrap();
    assert_eq!(d.sheets[0].title_block, drawing_doc::TitleBlock::Compact);
    for field in [
        "CC-001",
        "Base cabinet",
        "Base drawing · Acme Kitchens",
        "Scale 1:10",
        "Sheet 1",
    ] {
        assert!(compact.contains(field), "compact keeps {field}");
    }
    assert_ne!(compact, standard, "the compact layout differs");
    assert_eq!(
        compact.matches("<line").count(),
        2,
        "compact has two dividers"
    );

    drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "title_block": "none"}),
    )
    .unwrap();
    let none = d.svg(sheet).unwrap();
    assert_eq!(d.sheets[0].title_block, drawing_doc::TitleBlock::Off);
    assert!(
        !none.contains("CC-001") && !none.contains("Scale 1:10") && !none.contains("Sheet 1"),
        "no title block: {none}"
    );
    assert!(
        !none.contains("<line"),
        "the block takes its dividers with it"
    );

    let err = drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "title_block": "fancy"}),
    )
    .unwrap_err();
    assert!(err.contains("standard, compact or none"), "{err}");
    assert_eq!(
        d.sheets[0].title_block,
        drawing_doc::TitleBlock::Off,
        "a refused template leaves the sheet as it was"
    );

    assert_eq!(
        Drawing::load(&d.save()).unwrap(),
        d,
        "the template survives a save/load round trip"
    );
}

#[test]
fn drawing_print_scale_is_validated_and_scales_the_sheet() {
    let scratch = Scratch::new("print-scale");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Scale", part.to_str().unwrap());
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Scale"})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    assert_eq!(d.sheets[0].print_scale, 1.0);
    assert!(
        d.svg(sheet)
            .unwrap()
            .starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="297mm" height="210mm""#),
        "the default is a full A4 sheet"
    );

    drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "print_scale": 0.5}),
    )
    .unwrap();
    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.starts_with(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="148.5mm" height="105mm""#
        ),
        "{svg}"
    );
    assert!(
        svg.contains(r#"viewBox="0 0 297 210""#),
        "the drawing keeps its millimetres"
    );

    // Out of range values are refused and leave the sheet alone.
    for bad in [0.05, 10.5, 0.0] {
        let err = drawing_doc::execute(
            &mut d,
            "sheet.set",
            &json!({"id": sheet, "print_scale": bad}),
        )
        .unwrap_err();
        assert!(err.contains("between 0.1 and 10"), "{err}");
        assert_eq!(d.sheets[0].print_scale, 0.5);
    }
    let err = drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "print_scale": "big"}),
    )
    .unwrap_err();
    assert!(err.contains("must be a number"), "{err}");

    // New sheets take it too, and the value is validated before the sheet is added.
    let id = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Double", "print_scale": 2.0}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(d.sheet(id as u32).unwrap().print_scale, 2.0);
    assert!(
        d.svg(id as u32)
            .unwrap()
            .starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="594mm" height="420mm""#)
    );
    let err = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Bad", "print_scale": 12.0}),
    )
    .unwrap_err();
    assert!(err.contains("between 0.1 and 10"), "{err}");
    assert_eq!(d.sheets.len(), 2, "a refused sheet is not added");

    // A hand-edited file with an impossible scale is refused on load.
    let mut bad = d.clone();
    bad.sheets[0].print_scale = 0.0;
    assert!(Drawing::load(&bad.save()).is_err());

    // `drawing.set` reaches the sheet too, like `bom`.
    drawing_doc::execute(
        &mut d,
        "drawing.set",
        &json!({"sheet": sheet, "print_scale": 0.25, "title_block": "compact"}),
    )
    .unwrap();
    assert_eq!(d.sheet(sheet).unwrap().print_scale, 0.25);
    assert_eq!(
        d.sheet(sheet).unwrap().title_block,
        drawing_doc::TitleBlock::Compact
    );
}

#[test]
fn drawing_sheet_exports_to_pdf_with_layers_and_a_title_block() {
    let scratch = Scratch::new("pdf");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Base drawing", part.to_str().unwrap());
    let sheet = drawing_doc::execute(
        &mut d,
        "sheet.add",
        &json!({"title": "Base cabinet", "designation": "CC-001"}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "layer.add",
        &json!({"sheet": sheet, "name": "Furniture"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "layer.add",
        &json!({"sheet": sheet, "name": "Hidden", "visible": false}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "label": "Front", "layer": "Furniture"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [26, 100], "to": [126, 100], "text": "600", "layer": "Hidden"}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "sheet.set",
        &json!({"id": sheet, "print_scale": 0.5}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(svg.contains(r#"data-layer="Furniture""#) && !svg.contains(r#"data-layer="Hidden""#));
    // The PDF path needs a system font; the SVG is authoritative either way.
    if let Ok(pdf) = cabinetcraft_core::pdf::from_svg_pages(&[svg]) {
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let page = String::from_utf8_lossy(&pdf);
        assert!(
            page.contains("q 0.5000"),
            "the print scale reaches the page"
        );
        assert!(
            page.contains(" m ") && page.contains(" l "),
            "the contour polyline reaches the page as line paths, not an empty sheet"
        );
    }
}
#[test]
fn drawing_radial_and_diametral_dimensions_print_radius_and_diameter() {
    let scratch = Scratch::new("radial");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Radius", part.to_str().unwrap());
    let sheet =
        drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Radius"})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
    // Centre at (50, 50) with a rim point 30 mm to the right: R30, Ø60.
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "radial", "from": [50, 50], "to": [80, 50]}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "diametral", "from": [150, 50], "to": [180, 50]}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.contains(">R3,0</text>"),
        "the radius is printed with R in cm: {svg}"
    );
    assert!(
        svg.contains(">Ø6,0</text>"),
        "the diameter is printed with Ø and doubled, in cm"
    );
    // Each dimension draws a leader and its arrowheads, plus the centre dot of the radius.
    assert!(
        svg.matches("stroke-width=\"0.25\"").count() >= 8,
        "leaders and arrowheads"
    );
    assert!(svg.contains("<circle"), "the centre of a radius is marked");

    let saved = d.save();
    assert!(
        saved.contains("\"kind\": \"radial\""),
        "the kind is written to the file"
    );
    let back = Drawing::load(&saved).unwrap();
    assert_eq!(back, d, "the kinds survive a save/load round trip");
    assert_eq!(
        back.sheets[0].dimensions[0].kind,
        drawing_doc::DimensionKind::Radial
    );
    assert_eq!(
        back.sheets[0].dimensions[1].kind,
        drawing_doc::DimensionKind::Diametral
    );

    // A text override still wins over the measured label.
    drawing_doc::execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "radial", "from": [50, 120], "to": [80, 120], "text": "R30 typ."})).unwrap();
    assert!(d.svg(sheet).unwrap().contains(">R30 typ.</text>"));
}

#[test]
fn drawing_mount_view_sections_the_french_cleat() {
    let scratch = Scratch::new("mount");
    let mut s = Session::new(Project::new("Wall unit"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let cabinet = s
        .execute(
            "cabinet.add",
            &json!({
                "width": 600.0, "height": 750.0, "depth": 350.0, "material": "Board",
                "mount": "french_cleat", "mount_clearance": 12.0, "mount_height": 600.0,
                "cleat": {"length": 600.0, "height": 80.0, "offset": 18.0}
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let part = scratch.file("wall.cabprt");
    cabinetcraft_core::write(&part, s.project.save()).unwrap();

    let mut d = Drawing::new("Wall unit", part.to_str().unwrap());
    let sheet =
        drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Wall unit"})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "mount", "instance": cabinet, "label": "Cleat"}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.contains("French cleat"),
        "the mount type is labelled: {svg}"
    );
    assert!(
        svg.contains(">60,0</text>"),
        "the mount height is dimensioned in cm"
    );
    assert!(
        svg.contains(">8,0</text>"),
        "the cleat profile height is dimensioned in cm"
    );
    assert!(
        svg.contains(">1,2</text>"),
        "the wall clearance is dimensioned in cm"
    );
    assert!(
        svg.contains(">1,8</text>"),
        "the cleat thickness is dimensioned"
    );
    assert!(
        svg.contains("<rect"),
        "the wall section, cabinet back and cleat are rectangles"
    );
    assert!(svg.contains("<circle"), "the screws are drawn");
    assert!(
        !svg.contains("<path"),
        "the PDF writer reads no paths: {svg}"
    );

    let back = Drawing::load(&d.save()).unwrap();
    assert_eq!(back, d);
    assert_eq!(back.sheets[0].views[0].kind, drawing_doc::ViewKind::Mount);
    assert_eq!(back.sheets[0].views[0].instance, Some(cabinet));
    assert!(back.sheets[0].views[0].cabinet.is_none());
}

#[test]
fn drawing_mount_view_labels_a_generic_mount_with_its_fields() {
    let scratch = Scratch::new("mount-generic");
    let mut s = Session::new(Project::new("Anchored unit"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    s.execute(
        "cabinet.add",
        &json!({
            "width": 800.0, "height": 720.0, "depth": 560.0, "material": "Board",
            "mount": "anchored", "mount_clearance": 8.0, "mount_height": 540.0,
            "anchor": {"setback": 8.0, "count": 4, "diameter": 6.0}
        }),
    )
    .unwrap();
    let part = scratch.file("anchored.cabprt");
    cabinetcraft_core::write(&part, s.project.save()).unwrap();

    let mut d = Drawing::new("Anchored", part.to_str().unwrap());
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "mount"}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.contains("Anchored"),
        "the generic mount type is labelled: {svg}"
    );
    assert!(
        svg.contains("Mount clearance 0,8 cm"),
        "the stored clearance is printed in cm"
    );
    assert!(
        svg.contains("Mount height 54,0 cm"),
        "the stored mount height is printed in cm"
    );
    assert!(
        svg.contains("Anchor setback 0,8 cm"),
        "the anchor fields are printed in cm"
    );
    assert!(
        svg.contains(">54,0</text>"),
        "the mount height is dimensioned"
    );
}

#[test]
fn drawing_front_view_dimensions_cabinet_shelves_and_partitions() {
    let scratch = Scratch::new("cabinet-dims");
    let mut s = Session::new(Project::new("Tall unit"));
    s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
        .unwrap();
    let cabinet = s
        .execute("cabinet.add", &json!({"width": 900.0, "height": 720.0, "depth": 560.0, "material": "Board", "plinth": 100.0}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.execute("partition.add", &json!({"cabinet": cabinet, "x": 400.0}))
        .unwrap();
    s.execute("shelf.add", &json!({"cabinet": cabinet, "height": 300.0}))
        .unwrap();
    s.execute(
        "shelf.add",
        &json!({"cabinet": cabinet, "height": 500.0, "section": 1}),
    )
    .unwrap();
    let part = scratch.file("tall.cabprt");
    cabinetcraft_core::write(&part, s.project.save()).unwrap();

    let mut d = Drawing::new("Tall", part.to_str().unwrap());
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    drawing_doc::execute(
        &mut d,
        "view.add",
        &json!({"sheet": sheet, "kind": "front", "cabinet_dimensions": true}),
    )
    .unwrap();
    // A manual dimension keeps working next to the automatic ones.
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [20, 100], "to": [120, 100], "text": "MANUAL"}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    // The shelf model height is above the bottom board: 100 mm plinth + 18 mm board + 300 mm.
    assert!(
        svg.contains(">41,8</text>"),
        "the shelf height is dimensioned in cm from the cabinet bottom: {svg}"
    );
    assert!(
        svg.contains(">61,8</text>"),
        "the second shelf is dimensioned"
    );
    assert!(
        svg.contains(">40,0</text>"),
        "the partition position is dimensioned"
    );
    assert!(
        svg.contains(">MANUAL</text>"),
        "the manual dimension is still drawn"
    );
    assert!(
        svg.matches("<polyline").count() >= 1,
        "the front view keeps its contour"
    );

    let view = d.sheets[0].views[0].clone();
    let parts = d.source_parts().unwrap();
    let cabinets = d.cabinets().unwrap();
    assert_eq!(cabinets.len(), 1);
    assert_eq!(cabinets[0].shelves.len(), 2);
    assert_eq!(cabinets[0].partitions.len(), 1);
    let projection = drawing_doc::view_projection(&view, &parts).unwrap();
    let dims = drawing_doc::cabinet_dimensions(&view, &cabinets, &projection);
    assert_eq!(dims.len(), 3);
    assert_eq!(
        dims.iter().map(|d| d.label()).collect::<Vec<_>>(),
        ["41,8", "61,8", "40,0"]
    );

    // `view.set` toggles the automatic dimensions; a refused width leaves the view as it was.
    let view_id = view.id;
    drawing_doc::execute(
        &mut d,
        "view.set",
        &json!({"sheet": sheet, "id": view_id, "cabinet_dimensions": false}),
    )
    .unwrap();
    assert!(
        !d.svg(sheet).unwrap().contains(">41,8</text>"),
        "the checkbox removes the automatic dimensions"
    );
    let err = drawing_doc::execute(
        &mut d,
        "view.set",
        &json!({"sheet": sheet, "id": view_id, "width": 0.0}),
    )
    .unwrap_err();
    assert!(err.contains("positive"), "{err}");
    assert_eq!(
        d.sheets[0].views[0].width, view.width,
        "a refused command leaves the view as it was"
    );
    drawing_doc::execute(
        &mut d,
        "view.set",
        &json!({"sheet": sheet, "id": view_id, "cabinet_dimensions": true}),
    )
    .unwrap();

    // The flag and the cabinet survive a save/load round trip; old views default to off.
    let back = Drawing::load(&d.save()).unwrap();
    assert_eq!(back, d);
    assert!(back.sheets[0].views[0].cabinet_dimensions);
    assert!(back.sheets[0].views[0].cabinet.is_none());
}

#[test]
fn drawing_old_views_load_without_a_cabinet_or_cabinet_dimensions() {
    let old = json!({
        "format": drawing_doc::FORMAT,
        "name": "Old drawing",
        "source": "base.cabprt",
        "sheets": [{"id": 1, "views": [{"id": 2, "kind": "front", "position": [26.0, 24.0], "width": 100.0}]}]
    })
    .to_string();
    let drawing = Drawing::load(&old).unwrap();
    let view = &drawing.sheets[0].views[0];
    assert_eq!(view.kind, drawing_doc::ViewKind::Front);
    assert!(view.cabinet.is_none(), "old views select the first cabinet");
    assert!(
        !view.cabinet_dimensions,
        "old views print no cabinet dimensions"
    );
    assert_eq!(Drawing::load(&drawing.save()).unwrap(), drawing);
}

#[test]
fn drawing_zero_length_dimensions_are_refused() {
    let mut d = Drawing::new("Zero", "base.cabprt");
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;

    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "radial", "from": [40, 40], "to": [40, 40]}),
    )
    .unwrap_err();
    assert!(err.contains("differ"), "{err}");
    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "from": [40, 40], "to": [40, 40]}),
    )
    .unwrap_err();
    assert!(err.contains("differ"), "{err}");
    assert!(
        d.sheets[0].dimensions.is_empty(),
        "a refused dimension leaves no trace"
    );
    assert!(
        drawing_doc::COMMANDS
            .iter()
            .any(|(_, help)| help.contains("radial") && help.contains("diametral")),
        "the command reference documents the new kinds"
    );
}

#[test]
fn drawing_angular_chain_and_baseline_dimensions_render_and_round_trip() {
    let scratch = Scratch::new("angular-chain");
    let part = write_part(&scratch.file("base.cabprt"), "Base 600", 600.0);

    let mut d = Drawing::new("Dimension kinds", part.to_str().unwrap());
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({"title": "Kinds"})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    // A right angle at (100, 30): one side runs right, the other down the sheet.
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "angular", "from": [160, 30], "via": [100, 30], "to": [100, 90]}),
    )
    .unwrap();
    // Two 100 mm links, then a baseline that reaches 100 and 200 mm from its origin.
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "chain", "from": [26, 140], "points": [[126, 140]], "to": [226, 140]}),
    )
    .unwrap();
    drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "baseline", "from": [26, 160], "points": [[126, 160]], "to": [226, 160]}),
    )
    .unwrap();

    let svg = d.svg(sheet).unwrap();
    assert!(
        svg.contains(">90°</text>"),
        "the angle at via is printed: {svg}"
    );
    assert!(
        svg.contains("<polyline"),
        "the angular dimension draws an arc as a polyline"
    );
    assert_eq!(
        svg.matches(">10,0</text>").count(),
        3,
        "two chain links and the first baseline: {svg}"
    );
    assert!(
        svg.contains(">20,0</text>"),
        "the baseline reaches its far point"
    );
    assert!(
        svg.contains("stroke-width=\"0.15\""),
        "sides and extension feet are drawn"
    );

    // The extra geometry is written only for the kinds that use it.
    let saved = d.save();
    let json: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let dimensions = json["sheets"][0]["dimensions"].as_array().unwrap();
    assert!(dimensions[0]["via"].is_array() && dimensions[0].get("points").is_none());
    assert!(dimensions[1]["points"].is_array() && dimensions[1].get("via").is_none());
    assert!(dimensions[2]["points"].is_array());

    let back = Drawing::load(&saved).unwrap();
    assert_eq!(back, d, "the extra points survive save/load");
    assert_eq!(back.sheets[0].dimensions[0].via, Some([100.0, 30.0]));
    assert_eq!(back.sheets[0].dimensions[1].points, vec![[126.0, 140.0]]);
    assert_eq!(
        back.sheets[0].dimensions[1].kind,
        drawing_doc::DimensionKind::Chain
    );
    assert_eq!(
        back.sheets[0].dimensions[2].kind,
        drawing_doc::DimensionKind::Baseline
    );
}

#[test]
fn drawing_angular_chain_and_baseline_dimensions_refuse_bad_points() {
    let mut d = Drawing::new("Bad points", "base.cabprt");
    let sheet = drawing_doc::execute(&mut d, "sheet.add", &json!({})).unwrap()["id"]
        .as_u64()
        .unwrap() as u32;

    // An angle needs its vertex in `via` and three distinct points.
    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "angular", "from": [0, 0], "to": [10, 0]}),
    )
    .unwrap_err();
    assert!(err.contains("via is required"), "{err}");
    let err = drawing_doc::execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "angular", "from": [10, 10], "via": [10, 10], "to": [20, 10]})).unwrap_err();
    assert!(err.contains("distinct"), "{err}");

    // A chain or a baseline needs at least three points.
    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "chain", "from": [0, 0], "to": [10, 0]}),
    )
    .unwrap_err();
    assert!(err.contains("three points"), "{err}");
    let err = drawing_doc::execute(
        &mut d,
        "dimension.add",
        &json!({"sheet": sheet, "kind": "baseline", "from": [0, 30], "points": [[5, 30, 1]], "to": [10, 30]}),
    )
    .unwrap_err();
    assert!(err.contains("[x, y]"), "{err}");
    assert!(
        d.sheets[0].dimensions.is_empty(),
        "a refused dimension leaves no trace"
    );

    // Three points are enough for both, and a chain may close on itself.
    drawing_doc::execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "chain", "from": [0, 60], "points": [[10, 60]], "to": [20, 60]})).unwrap();
    drawing_doc::execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "baseline", "from": [0, 80], "points": [[10, 80]], "to": [20, 80]})).unwrap();
    drawing_doc::execute(&mut d, "dimension.add", &json!({"sheet": sheet, "kind": "chain", "from": [0, 100], "points": [[10, 100]], "to": [0, 100]})).unwrap();
    assert_eq!(d.sheets[0].dimensions.len(), 3);
    assert_eq!(
        d.sheets[0].dimensions[2].segments().len(),
        2,
        "a closed chain still measures its links"
    );

    assert!(
        drawing_doc::COMMANDS
            .iter()
            .any(|(_, help)| help.contains("angular") && help.contains("baseline")),
        "the command reference documents the new kinds and their points"
    );
}
