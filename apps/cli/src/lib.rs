pub mod render;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cabinetcraft_core::assembly;
use cabinetcraft_core::b3d::{self, Node};
use cabinetcraft_core::design::{self, Project, Session};
use cabinetcraft_core::drawing_doc;
use cabinetcraft_core::i18n::t;
use cabinetcraft_core::job::{self, Job};
use cabinetcraft_core::nest::{Engine, Params};
use cabinetcraft_core::panel;
use cabinetcraft_core::partlib::{self, Search};
use cabinetcraft_core::render_doc;
use cabinetcraft_core::render_doc::Projection;
use cabinetcraft_core::report;

/// CLI usage text shown by `cabinetcraft --help`; also embedded in the in-app assistant reference.
pub const USAGE: &str = "cabinetcraft — cabinet furniture design and sheet cutting; reads Bazis-Mebelshchik models

  cabinetcraft [file]                                   the window (with a file — open it)
  cabinetcraft mcp                                      MCP server for AI (stdio)
  cabinetcraft --version                                version
  --lang ru (or CABINETCRAFT_LANG=ru)                   Russian messages and documents

A model is a Bazis .b3d file, your own .cabprt part (legacy .dcraft parts are read) or a .cabprj project:
  cabinetcraft spec    <model> [-o out.csv]             parts list
  cabinetcraft cut     <model> [-o maps.html] [--sheet 2800x2070] [--kerf 5] [--trim 10]
                                                        [--engine optimizer|greedy]
                                                        sheet cutting: maps and “Panels for production” (HTML to print)
  cabinetcraft smeta   <model> [-o smeta.csv] [--coef 1.2]
                                                        board (m²) and edge banding (m) usage, like the Bazis estimate
  cabinetcraft raskroy <model> [-o project.xml] [--sheet 2800x2070]
                                                        a BAZIS-Raskroy project (XML)
  cabinetcraft dump    <file.b3d> [depth]               the Bazis model tree

Your own parts:
  cabinetcraft import <file.b3d> [-o part.cabprt]       Bazis model → your part (parts become editable)
  cabinetcraft b3d <part.cabprt> [-o model.b3d]         your part → a Bazis-Mebelshchik model
  cabinetcraft obj <model> [-o model.obj]               3D model for visualisation (OBJ + MTL + textures + manifest, mm)
  cabinetcraft gltf <model> [-o model.glb|model.gltf]   glTF 2.0 scene for PBR rendering (GLB by default; .gltf embeds data)
  cabinetcraft glb <model> [-o model.glb]               binary glTF 2.0 (GLB) scene for PBR rendering
  cabinetcraft blood <model> -o out.png|out.mp4 [--video] [--width W] [--height H]
                        [--view three_quarter|front] [--open] [--samples N]
                        [--duration S] [--fps N] [--move orbit|turntable|crane|static]
                                                        render with the external Bloodshot worker
                                                        (CABINETCRAFT_BLOODSHOT or settings.json render.blood.command;
                                                        a .cabredr supplies source, size, view and opening)
  cabinetcraft blender <model> -o out.png|out.mp4 [--draft] [--video] [--width W] [--height H]
                        [--view three_quarter|front|detail] [--samples N]
                        [--staging auto|room|kitchen|none] [--open]
                        [--duration S] [--fps N] [--move orbit|turntable|crane|static]
                                                        render with Blender Cycles (CABINETCRAFT_BLENDER or
                                                        settings.json render.blender.command; auto-detects Blender)
                                                        --draft uses the quick 800x500/32 sample preview preset
  cabinetcraft render <part.cabprt|project.cabprj> [-o out.png] [--width 2400] [--height 1500] [--view yaw,pitch]
                                                        [--front | --detail] [--target x,y,z] [--zoom 2] [--no-shadows] [--no-ceiling]
                                                        PNG render (Bevy); the cabinetcraft-render helper sits next to the program
  cabinetcraft script <part.cabprt> <script.js>         run a Bazis script on the part and save it
  cabinetcraft check <model>                            model check: overlaps, fasteners, sizes
  cabinetcraft drawings <model> [-o drawings.html|.pdf] assembly and part drawings (A4; .pdf without a browser)
  cabinetcraft design <part.cabprt> <command> ['{json parameters}']
                                                        run a command; the file is created if missing
  cabinetcraft design --help                            the list of commands

Projects and the part library:
  cabinetcraft project new <file.cabprj> --name <project> --client <client>
                                                        a new project: placed parts, the room, cutting and prices
  cabinetcraft project <file.cabprj> <command> ['{json}']
                                                        run a project command; saved when it changed
  cabinetcraft project --help                           the list of project commands
  cabinetcraft library reindex [dir ...]                index parts and projects for search (default: saved roots)
  cabinetcraft library search <text> [--category C] [--tag T] [--material M]
                                                        [--kind part|project] [--limit N] — find parts and projects
  cabinetcraft library tag <file.cabprt> [--categories a,b] [--tags x,y] [--description text]
                                                        write the library facets into the part file
  cabinetcraft library roots [dir ...]                  list the indexed directories, or set them

Drawings and renders:
  cabinetcraft drawing new <file.cabdraw> --source <part.cabprt|project.cabprj> [--name <name>]
                                                        a new drawing: sheets, views, dimensions, notes
  cabinetcraft drawing <file.cabdraw> <command> ['{json}']
                                                        run a drawing command; saved when it changed
  cabinetcraft drawing export <file.cabdraw> -o <out.svg|out.html|out.pdf> [--sheet <id>]
                                                        SVG of one sheet (the first by default), HTML of all or a PDF of the sheet
  cabinetcraft drawing --help                           the list of drawing commands
  cabinetcraft renderdoc new <file.cabredr> --source <part.cabprt|project.cabprj> [--name <name>]
                                                        a new render: camera, lights, materials, output size
  cabinetcraft renderdoc <file.cabredr> <command> ['{json}']
                                                        run a render command; saved when it changed
  cabinetcraft renderdoc settings <file.cabredr>        the settings a render backend receives
  cabinetcraft renderdoc render <file.cabredr> [-o out.png]
                                                        render the part the document points at
  cabinetcraft renderdoc --help                         the list of render commands

Sheet size and factor come from a .cabprt part unless --sheet and --coef are given.";

/// The usage text in the current language, line by line (`lang/ru.tsv` has each line).
fn usage() -> String {
    USAGE.lines().map(t).collect::<Vec<_>>().join("\n")
}

/// Commands handled here (the first argument of `cabinetcraft`); anything else opens the window.
pub fn is_command(name: &str) -> bool {
    matches!(
        name,
        "spec"
            | "cut"
            | "smeta"
            | "raskroy"
            | "dump"
            | "import"
            | "b3d"
            | "obj"
            | "gltf"
            | "glb"
            | "blood"
            | "blender"
            | "render"
            | "script"
            | "check"
            | "drawings"
            | "document"
            | "design"
            | "project"
            | "library"
            | "drawing"
            | "renderdoc"
            | "help"
            | "--help"
            | "-h"
    )
}

/// Run a command: `args` without the program name.
pub fn main(args: &[String]) -> ExitCode {
    if matches!(
        args.first().map(String::as_str),
        Some("help" | "--help" | "-h")
    ) {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", t(format!("error: {e}")));
            ExitCode::FAILURE
        }
    }
}

fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn num(args: &[String], key: &str) -> Result<Option<f64>, String> {
    opt(args, key)
        .map(|v| {
            v.replace(',', ".")
                .parse()
                .map_err(|_| t(format!("{key}: not a number “{v}”")))
        })
        .transpose()
}

fn sheet_arg(args: &[String]) -> Result<Option<(f64, f64)>, String> {
    let Some(s) = opt(args, "--sheet") else {
        return Ok(None);
    };
    // Bazis users may type the Russian letter for "x".
    let s = s.replace(cabinetcraft_core::i18n::bazis("times"), "x");
    let (a, b) = s
        .split_once(['x', '*'])
        .ok_or_else(|| t("--sheet: LENGTHxWIDTH is required"))?;
    Ok(Some((
        a.parse().map_err(|_| t("--sheet: length"))?,
        b.parse().map_err(|_| t("--sheet: width"))?,
    )))
}

const DEFAULT_SHEET: (f64, f64) = (2800.0, 2070.0);

fn write_or_print(args: &[String], text: &str) -> Result<(), String> {
    match opt(args, "-o") {
        Some(out) => cabinetcraft_core::write(out, text).map_err(|e| format!("{out}: {e}")),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

/// Closed and open pictures of the model for the document, rendered by the helper; an unavailable
/// helper leaves the views sheet out instead of failing the whole document.
pub fn document_renders(source: &str) -> Vec<PathBuf> {
    let stem = std::process::id();
    let dir = std::env::temp_dir();
    let closed = dir.join(format!("cabinetcraft-document-{stem}-closed.png"));
    let open = dir.join(format!("cabinetcraft-document-{stem}-open.png"));
    let mut options = render::RenderOptions {
        width: 1600,
        height: 1000,
        ..Default::default()
    };
    let closed_done = render::run_source(Path::new(source), &closed, &options).is_ok();
    // The open views: the doors and the drawers ajar.
    options.open_doors = 1.0;
    options.open_drawers = 1.0;
    let open_done = render::run_source(Path::new(source), &open, &options).is_ok();
    if closed_done && open_done {
        vec![closed, open]
    } else {
        eprintln!(
            "{}",
            t("views: the render helper is not available; the document goes without them")
        );
        Vec::new()
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("project") => return project_cmd(&args[1..]),
        Some("library") => return library_cmd(&args[1..]),
        Some("drawing") => return drawing_cmd(&args[1..]),
        Some("renderdoc") => return render_doc_cmd(&args[1..]),
        _ => {}
    }
    let (Some(cmd), Some(path)) = (args.first(), args.get(1)) else {
        return Err(USAGE.into());
    };
    match cmd.as_str() {
        "design" => return design_cmd(path, &args[2..]),
        "import" => {
            let job = Job::open(Path::new(path))?;
            let mut p = job.import();
            p.ensure_uid();
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension(design::PART_EXT));
            cabinetcraft_core::write(&out, p.save())
                .map_err(|e| format!("{}: {e}", out.display()))?;
            println!(
                "{}",
                t(format!(
                    "parts {}, materials {} → {}",
                    p.panels().len(),
                    p.materials.len(),
                    out.display()
                ))
            );
            return Ok(());
        }
        "b3d" => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let project = cabinetcraft_core::design::Project::load(&text)?;
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("b3d"));
            cabinetcraft_core::write(&out, cabinetcraft_core::export::b3d(&project)?)
                .map_err(|e| format!("{}: {e}", out.display()))?;
            println!(
                "{}",
                t(format!(
                    "parts {} → {}",
                    cabinetcraft_core::design::build(&project)?.len(),
                    out.display()
                ))
            );
            return Ok(());
        }
        "script" => {
            let js = args.get(2).ok_or_else(|| t("a script file is required"))?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let mut s = cabinetcraft_core::design::Session::new(
                cabinetcraft_core::design::Project::load(&text)?,
            );
            let js_path = Path::new(js);
            let dir = js_path.parent().map(PathBuf::from).unwrap_or_default();
            let r = script::run(
                &mut s,
                &script::read_script(js_path)?,
                script::Options {
                    sandbox: dir.clone(),
                    script_dir: dir,
                    ..Default::default()
                },
            );
            r.log.iter().for_each(|l| println!("{l}"));
            if let Some(e) = r.error {
                return Err(t(format!("script: {e} (the project is unchanged)")));
            }
            if r.changes > 0 {
                cabinetcraft_core::write(path, s.project.save())
                    .map_err(|e| format!("{path}: {e}"))?;
            }
            println!(
                "{}",
                t(format!(
                    "changes: {}, dialogs: {}",
                    r.changes,
                    r.forms.len()
                ))
            );
            return Ok(());
        }
        "document" => {
            // The printable document: cover with the client, views, cutting maps (always), despiece and cut list.
            let job = Job::open(Path::new(path))?;
            let client = opt(args, "--client")
                .map(str::to_string)
                .unwrap_or_default();
            let pages = match opt(args, "--pages") {
                Some(list) => cabinetcraft_core::document::Pages::parse(list)?,
                None => cabinetcraft_core::document::Pages::default(),
            };
            let mut renders: Vec<PathBuf> = opt(args, "--renders")
                .map(|v| v.split(',').map(|one| PathBuf::from(one.trim())).collect())
                .unwrap_or_default();
            if pages.renders && renders.len() < 2 {
                renders = document_renders(path);
            }
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("pdf"));
            let options = cabinetcraft_core::document::Options {
                client,
                pages,
                renders,
            };
            let data = cabinetcraft_core::document::pdf(&job, &options)?;
            cabinetcraft_core::write(&out, data).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("→ {}", out.display());
            return Ok(());
        }
        "blood" => {
            let defaults = cabinetcraft_core::blood::RenderDefaults::from_source(Path::new(path))?;
            let video_flag = args.iter().any(|a| a == "--video")
                || opt(args, "-o").is_some_and(|o| {
                    Path::new(o)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
                });
            let out = opt(args, "-o").map(PathBuf::from).unwrap_or_else(|| {
                Path::new(path).with_extension(if video_flag { "mp4" } else { "png" })
            });
            let width = match opt(args, "--width") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--width: not a number “{v}”")))?,
                None => defaults.width,
            };
            let height = match opt(args, "--height") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--height: not a number “{v}”")))?,
                None => defaults.height,
            };
            let view = match opt(args, "--view") {
                Some(v) => cabinetcraft_core::blood::BloodView::parse(v)
                    .map_err(|e| t(format!("--view: {e}")))?,
                None => defaults.view,
            };
            let open = defaults.open || args.iter().any(|a| a == "--open");
            let samples = match opt(args, "--samples") {
                Some(v) => Some(
                    v.parse::<u32>()
                        .map_err(|_| t(format!("--samples: not a number “{v}”")))?,
                ),
                None => None,
            };
            let video = if video_flag {
                let duration = match opt(args, "--duration") {
                    Some(v) => v
                        .replace(',', ".")
                        .parse::<f64>()
                        .map_err(|_| t(format!("--duration: not a number “{v}”")))?,
                    None => 5.0,
                };
                let fps = match opt(args, "--fps") {
                    Some(v) => v
                        .parse::<u32>()
                        .map_err(|_| t(format!("--fps: not a number “{v}”")))?,
                    None => 30,
                };
                let movement = match opt(args, "--move") {
                    Some(v) => cabinetcraft_core::blood::BloodMove::parse(v)
                        .map_err(|e| t(format!("--move: {e}")))?,
                    None => cabinetcraft_core::blood::BloodMove::Orbit,
                };
                Some(cabinetcraft_core::blood::VideoOptions {
                    duration,
                    fps,
                    movement,
                })
            } else {
                None
            };
            let request = cabinetcraft_core::blood::RenderRequest {
                source: defaults.source,
                output: out.clone(),
                width,
                height,
                view,
                open,
                samples,
                video,
            };
            let result = cabinetcraft_core::blood::render(&request)?;
            println!("→ {}", out.display());
            println!(
                "{}",
                t(format!(
                    "Bloodshot ({}): {} × {}, {} ms",
                    result.renderer, result.width, result.height, result.duration_ms
                ))
            );
            return Ok(());
        }
        "blender" => {
            let defaults =
                cabinetcraft_core::blender::RenderDefaults::from_source(Path::new(path))?;
            let video_flag = args.iter().any(|a| a == "--video")
                || opt(args, "-o").is_some_and(|o| {
                    Path::new(o)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
                });
            let draft = args.iter().any(|a| a == "--draft");
            let out = opt(args, "-o").map(PathBuf::from).unwrap_or_else(|| {
                Path::new(path).with_extension(if video_flag { "mp4" } else { "png" })
            });
            let (default_w, default_h, default_samples) = match (video_flag, draft) {
                (false, false) => (
                    defaults.width,
                    defaults.height,
                    cabinetcraft_core::blender::FINAL_SAMPLES,
                ),
                (false, true) => (
                    cabinetcraft_core::blender::DRAFT_WIDTH,
                    cabinetcraft_core::blender::DRAFT_HEIGHT,
                    cabinetcraft_core::blender::DRAFT_SAMPLES,
                ),
                (true, false) => (
                    cabinetcraft_core::blender::FINAL_VIDEO_WIDTH,
                    cabinetcraft_core::blender::FINAL_VIDEO_HEIGHT,
                    cabinetcraft_core::blender::FINAL_VIDEO_SAMPLES,
                ),
                (true, true) => (
                    cabinetcraft_core::blender::DRAFT_VIDEO_WIDTH,
                    cabinetcraft_core::blender::DRAFT_VIDEO_HEIGHT,
                    cabinetcraft_core::blender::DRAFT_VIDEO_SAMPLES,
                ),
            };
            let width = match opt(args, "--width") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--width: not a number “{v}”")))?,
                None => default_w,
            };
            let height = match opt(args, "--height") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--height: not a number “{v}”")))?,
                None => default_h,
            };
            let view = match opt(args, "--view") {
                Some(v) => cabinetcraft_core::blender::BlenderView::parse(v)
                    .map_err(|e| t(format!("--view: {e}")))?,
                None => defaults.view,
            };
            let open = defaults.open || args.iter().any(|a| a == "--open");
            let samples = match opt(args, "--samples") {
                Some(v) => Some(
                    v.parse::<u32>()
                        .map_err(|_| t(format!("--samples: not a number “{v}”")))?,
                ),
                None => Some(default_samples),
            };
            let staging = match opt(args, "--staging") {
                Some(v) => Some(
                    cabinetcraft_core::blender::BlenderStaging::parse(v)
                        .map_err(|e| t(format!("--staging: {e}")))?,
                ),
                None => None,
            };
            let video = if video_flag {
                let duration = match opt(args, "--duration") {
                    Some(v) => v
                        .replace(',', ".")
                        .parse::<f64>()
                        .map_err(|_| t(format!("--duration: not a number “{v}”")))?,
                    None => cabinetcraft_core::blender::VIDEO_DURATION,
                };
                let fps = match opt(args, "--fps") {
                    Some(v) => v
                        .parse::<u32>()
                        .map_err(|_| t(format!("--fps: not a number “{v}”")))?,
                    None => cabinetcraft_core::blender::VIDEO_FPS,
                };
                let movement = match opt(args, "--move") {
                    Some(v) => cabinetcraft_core::blood::BloodMove::parse(v)
                        .map_err(|e| t(format!("--move: {e}")))?,
                    None => cabinetcraft_core::blood::BloodMove::Orbit,
                };
                Some(cabinetcraft_core::blood::VideoOptions {
                    duration,
                    fps,
                    movement,
                })
            } else {
                None
            };
            let request = cabinetcraft_core::blender::RenderRequest {
                source: defaults.source,
                output: out.clone(),
                width,
                height,
                view,
                open,
                samples,
                staging,
                video,
            };
            let result = cabinetcraft_core::blender::render(&request)?;
            println!("→ {}", out.display());
            if request.video.is_some()
                && let Some(poster) = result
                    .files
                    .iter()
                    .skip(1)
                    .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
            {
                println!("→ {}", poster.display());
            }
            println!(
                "{}",
                t(format!(
                    "Blender ({}): {} × {}, {} ms",
                    result.renderer, result.width, result.height, result.duration_ms
                ))
            );
            return Ok(());
        }
        "render" => {
            let width = match opt(args, "--width") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--width: not a number “{v}”")))?,
                None => 2400,
            };
            let height = match opt(args, "--height") {
                Some(v) => v
                    .parse::<u32>()
                    .map_err(|_| t(format!("--height: not a number “{v}”")))?,
                None => 1500,
            };
            let view = match opt(args, "--view") {
                Some(v) => {
                    let mut it = v.split(',');
                    let yaw = it
                        .next()
                        .and_then(|n| n.trim().parse::<f32>().ok())
                        .ok_or_else(|| t("--view: yaw,pitch in degrees is required"))?;
                    let pitch = it
                        .next()
                        .and_then(|n| n.trim().parse::<f32>().ok())
                        .ok_or_else(|| t("--view: yaw,pitch in degrees is required"))?;
                    Some((yaw, pitch))
                }
                None => None,
            };
            let front = args.iter().any(|a| a == "--front");
            let detail = args.iter().any(|a| a == "--detail");
            if front && detail {
                return Err(t("--front and --detail are mutually exclusive"));
            }
            let target = match opt(args, "--target") {
                Some(v) => {
                    let mut it = v.split(',');
                    let x = it.next().and_then(|n| n.trim().parse::<f32>().ok());
                    let y = it.next().and_then(|n| n.trim().parse::<f32>().ok());
                    let z = it.next().and_then(|n| n.trim().parse::<f32>().ok());
                    match (x, y, z) {
                        (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                        _ => return Err(t("--target: x,y,z in project millimetres is required")),
                    }
                }
                None => None,
            };
            let zoom = match opt(args, "--zoom") {
                Some(v) => {
                    let z = v
                        .trim()
                        .parse::<f32>()
                        .map_err(|_| t(format!("--zoom: not a number “{v}”")))?;
                    if z <= 0.0 {
                        return Err(t("--zoom: a positive number is required"));
                    }
                    Some(z)
                }
                None => None,
            };
            let supersample = match opt(args, "--ss") {
                Some(v) => Some(
                    v.parse::<u32>()
                        .map_err(|_| t(format!("--ss: not a number “{v}”")))?,
                ),
                None => None,
            };
            let environment = opt(args, "--environment")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            let environment_intensity = match opt(args, "--environment-intensity") {
                Some(v) => {
                    let n = v
                        .trim()
                        .parse::<f32>()
                        .map_err(|_| t(format!("--environment-intensity: not a number “{v}”")))?;
                    if !(0.0..=4.0).contains(&n) {
                        return Err(t(
                            "--environment-intensity: a number from 0 to 4 is required",
                        ));
                    }
                    n
                }
                None => 1.0,
            };
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("png"));
            let options = render::RenderOptions {
                width,
                height,
                view,
                shadows: !args.iter().any(|a| a == "--no-shadows"),
                ceiling: !args.iter().any(|a| a == "--no-ceiling"),
                front,
                detail,
                target,
                zoom,
                supersample,
                // The plain render command has no document to carry the opening or the tone.
                open_doors: 0.0,
                open_drawers: 0.0,
                projection: Projection::Perspective,
                exposure: 0.0,
                white_balance: 6500,
                safe_frame: false,
                environment,
                environment_intensity,
            };
            render::run_source(Path::new(path), &out, &options)?;
            println!("→ {}", out.display());
            return Ok(());
        }
        "obj" => {
            let job = Job::open(Path::new(path))?;
            let mut scene = cabinetcraft_core::scene_export::Scene::from_job(&job)?;
            cabinetcraft_core::scene_export::resolve_asset_paths(
                &mut scene,
                Path::new(path).parent(),
            );
            let count: usize = scene.nodes.iter().map(|n| n.parts.len()).sum();
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("obj"));
            cabinetcraft_core::obj::save_scene(&out, &scene)?;
            println!("{}", t(format!("parts {} → {}", count, out.display())));
            return Ok(());
        }
        "gltf" | "glb" => {
            let job = Job::open(Path::new(path))?;
            let mut scene = cabinetcraft_core::scene_export::Scene::from_job(&job)?;
            cabinetcraft_core::scene_export::resolve_asset_paths(
                &mut scene,
                Path::new(path).parent(),
            );
            let count: usize = scene.nodes.iter().map(|n| n.parts.len()).sum();
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("glb"));
            cabinetcraft_core::gltf::save(&out, &scene)?;
            println!("{}", t(format!("parts {} → {}", count, out.display())));
            return Ok(());
        }
        "drawings" => {
            let job = Job::open(Path::new(path))?;
            let parts = cabinetcraft_core::job::parts(&job)?;
            let pages = cabinetcraft_core::drawing::drawings(&parts, &job.name);
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("drawings.html"));
            let data = if out
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                cabinetcraft_core::pdf::from_svg_pages(&pages)?
            } else {
                report::document_html(&t(format!("{} — drawings", job.name)), &pages, "")
                    .into_bytes()
            };
            cabinetcraft_core::write(&out, data).map_err(|e| format!("{}: {e}", out.display()))?;
            println!(
                "{}",
                t(format!(
                    "sheets {} → {}",
                    parts.len().min(1) + cabinetcraft_core::panel::spec(&job.panels).len(),
                    out.display()
                ))
            );
            return Ok(());
        }
        "check" => {
            let job = Job::open(Path::new(path))?;
            let project = job.project.clone().unwrap_or_else(|| job.import());
            let problems = cabinetcraft_core::design::analysis::analyze(&project)?;
            for p in &problems {
                println!("{}: {}", p.kind, p.message);
            }
            println!("{}", t(format!("problems: {}", problems.len())));
            return Ok(());
        }
        "dump" => {
            let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let file = b3d::parse(&data).map_err(|e| format!("{path}: {e}"))?;
            let depth = args
                .get(2)
                .and_then(|d| d.parse().ok())
                .unwrap_or(usize::MAX);
            for s in &file.sections {
                dump(s, 0, depth);
            }
            return Ok(());
        }
        _ => {}
    }
    let job = Job::open(Path::new(path))?;
    if !job.skipped.is_empty() {
        eprintln!(
            "{}",
            t(format!(
                "boards skipped, contour not understood: {} ({})",
                job.skipped.len(),
                job.skipped.join(", ")
            ))
        );
    }
    let sheet = sheet_arg(args)?;
    if sheet.is_some_and(|(l, w)| l <= 0.0 || w <= 0.0) {
        return Err(t("--sheet: the sheet must have a positive size"));
    }
    let sheet_for = |m: &str| sheet.unwrap_or_else(|| job.sheet(m, DEFAULT_SHEET));
    match cmd.as_str() {
        "spec" => write_or_print(args, &report::spec_csv(&panel::spec(&job.panels)))?,
        "smeta" => {
            let coef = num(args, "--coef")?;
            let rows = job.estimate_by(|m| coef.unwrap_or_else(|| job.coef(m, 1.2)));
            write_or_print(args, &report::materials_csv(&rows))?;
        }
        "raskroy" => {
            let xml = cabinetcraft_core::raskroy::project_xml(&job.name, &job.panels, sheet_for);
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("xml"));
            cabinetcraft_core::write(&out, xml).map_err(|e| format!("{}: {e}", out.display()))?;
            let holes: usize = job.panels.iter().map(|p| p.holes.len()).sum();
            println!(
                "{}",
                t(format!(
                    "parts {}, drilling holes {holes} → {}",
                    job.panels.len(),
                    out.display()
                ))
            );
            if job.holes_lost > 0 {
                eprintln!(
                    "  {}",
                    t(format!(
                        "fastener holes without a board (not exported): {}",
                        job.holes_lost
                    ))
                );
            }
        }
        "cut" => {
            let kerf = num(args, "--kerf")?;
            let trim = num(args, "--trim")?;
            if kerf.is_some_and(|k| k < 0.0) || trim.is_some_and(|t| t < 0.0) {
                return Err(t("--kerf and --trim cannot be negative"));
            }
            let engine = match opt(args, "--engine") {
                None => Engine::default(),
                Some(e) => cabinetcraft_core::cut::engine_arg(&serde_json::json!({ "engine": e }))?,
            };
            // The flags win; otherwise the material library, then the model's own material.
            let cuts = job::cut_with(engine, &job, |m| {
                let mut p = job.params(
                    m,
                    Params {
                        sheet: DEFAULT_SHEET,
                        kerf: 5.0,
                        trim: 10.0,
                    },
                );
                if let Some((l, w)) = sheet {
                    p.sheet = (l, w);
                }
                if let Some(k) = kerf {
                    p.kerf = k;
                }
                if let Some(t) = trim {
                    p.trim = t;
                }
                p
            });
            for c in &cuts {
                let n: usize = c.layout.sheets.iter().map(|s| s.parts.len()).sum();
                println!(
                    "{}",
                    t(format!(
                        "{}: parts {n}, sheets {} ({})",
                        panel::material_name(&c.material),
                        c.layout.sheets.len(),
                        c.engine
                    ))
                );
                for (k, s) in c.layout.sheets.iter().enumerate() {
                    println!(
                        "  {}",
                        t(format!("map {}: {:.1}%", k + 1, s.usage(&c.params) * 100.0))
                    );
                }
                for &id in &c.layout.too_big {
                    let (l, w) = job.panels[id].cut_size();
                    eprintln!(
                        "  {}",
                        t(format!(
                            "does not fit a sheet: No. {} “{}” {l:.0}x{w:.0}",
                            job.number(id),
                            job.panels[id].name
                        ))
                    );
                }
            }
            let out = opt(args, "-o")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(path).with_extension("html"));
            // .pdf — cutting maps as PDF (no browser), otherwise HTML with the maps and "Panels for production".
            let data = if out
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                cabinetcraft_core::pdf::from_svg_pages(&job::cards(&job, &cuts))?
            } else {
                job::document(&job, &cuts).into_bytes()
            };
            cabinetcraft_core::write(&out, data).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("→ {}", out.display());
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Command on a .dcraft project: load (or create), execute, save if changed.
fn design_cmd(path: &str, rest: &[String]) -> Result<(), String> {
    if path == "--help" {
        println!("{}", t("Project commands:"));
        for (name, help) in design::COMMANDS {
            println!("  {name:18} {}", t(help));
        }
        return Ok(());
    }
    let cmd = rest
        .first()
        .ok_or_else(|| t("a command is required, see cabinetcraft design --help"))?;
    let mut params: serde_json::Value = match rest.get(1) {
        Some(j) => serde_json::from_str(j).map_err(|e| t(format!("parameters: {e}")))?,
        None => serde_json::json!({}),
    };
    cabinetcraft_core::design::methods::fill_default(cmd, &mut params);
    let project = match std::fs::read_to_string(path) {
        Ok(text) => Project::load(&text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Project::new(
            &Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    let mut s = Session::new(project);
    let before = s.project.clone();
    let out = s.execute(cmd, &params)?;
    if s.project != before {
        s.project.ensure_uid();
        cabinetcraft_core::write(path, s.project.save()).map_err(|e| format!("{path}: {e}"))?;
    }
    if !out.is_null() {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    Ok(())
}

/// Project document `.cabprj`: several placed parts, the room and the manufacturing workspace.
fn project_cmd(rest: &[String]) -> Result<(), String> {
    let Some(first) = rest.first() else {
        return Err(t(
            "project: a file is required, see cabinetcraft project --help",
        ));
    };
    if matches!(first.as_str(), "--help" | "-h") {
        println!("{}", t("Project commands:"));
        for (name, help) in assembly::COMMANDS {
            println!("  {name:18} {}", t(help));
        }
        return Ok(());
    }
    if first == "new" {
        return project_new(&rest[1..]);
    }
    if design::is_part_file(Path::new(first)) {
        return Err(t(format!(
            "{first}: this is a part file, use cabinetcraft design"
        )));
    }
    let cmd = rest
        .get(1)
        .ok_or_else(|| t("a command is required, see cabinetcraft project --help"))?;
    let params: serde_json::Value = match rest.get(2) {
        Some(j) => serde_json::from_str(j).map_err(|e| t(format!("parameters: {e}")))?,
        None => serde_json::json!({}),
    };
    let text = match std::fs::read_to_string(first) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(t(format!(
                "{first}: no such project; create it with cabinetcraft project new {first} --name <project>"
            )));
        }
        Err(e) => return Err(format!("{first}: {e}")),
    };
    let mut doc = assembly::Assembly::load(&text)?;
    let before = doc.clone();
    let out = assembly::execute(&mut doc, cmd, &params)?;
    if doc != before {
        cabinetcraft_core::write(first, doc.save()).map_err(|e| format!("{first}: {e}"))?;
    }
    if !out.is_null() {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    Ok(())
}

/// A new empty project document; the extension is always `.cabprj`.
fn project_new(rest: &[String]) -> Result<(), String> {
    let file = rest
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("project new: a file name is required"))?;
    let mut out = PathBuf::from(file);
    out.set_extension(design::PROJECT_EXT);
    let name = opt(rest, "--name").map(str::to_string).unwrap_or_else(|| {
        out.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    if name.is_empty() {
        return Err(t("project new: --name is required"));
    }
    let client = opt(rest, "--client").unwrap_or_default();
    let doc = assembly::Assembly::new(&name, client);
    cabinetcraft_core::write(&out, doc.save()).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}", t(format!("project “{name}” → {}", out.display())));
    Ok(())
}

/// Drawing document `.cabdraw`: sheets with orthographic views, dimensions and a title block.
fn drawing_cmd(rest: &[String]) -> Result<(), String> {
    let Some(first) = rest.first() else {
        return Err(t(
            "drawing: a file is required, see cabinetcraft drawing --help",
        ));
    };
    match first.as_str() {
        "help" | "--help" | "-h" => {
            println!("{}", t("Drawing commands:"));
            for (name, help) in drawing_doc::COMMANDS {
                println!("  {name:18} {}", t(help));
            }
            Ok(())
        }
        "new" => drawing_new(&rest[1..]),
        "export" => drawing_export(&rest[1..]),
        file => {
            let cmd = rest
                .get(1)
                .ok_or_else(|| t("a command is required, see cabinetcraft drawing --help"))?;
            let params: serde_json::Value = match rest.get(2) {
                Some(j) => serde_json::from_str(j).map_err(|e| t(format!("parameters: {e}")))?,
                None => serde_json::json!({}),
            };
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            let mut doc = drawing_doc::Drawing::load(&text)?;
            let before = doc.clone();
            let out = drawing_doc::execute(&mut doc, cmd, &params)?;
            if doc != before {
                cabinetcraft_core::write(file, doc.save()).map_err(|e| format!("{file}: {e}"))?;
            }
            if !out.is_null() {
                println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            }
            Ok(())
        }
    }
}

/// A new empty drawing; the extension is always `.cabdraw`.
fn drawing_new(rest: &[String]) -> Result<(), String> {
    let file = rest
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("drawing new: a file name is required"))?;
    let source = opt(rest, "--source")
        .ok_or_else(|| t("drawing new: --source <part.cabprt|project.cabprj> is required"))?;
    let mut out = PathBuf::from(file);
    out.set_extension(design::DRAWING_EXT);
    let name = opt(rest, "--name").map(str::to_string).unwrap_or_else(|| {
        out.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    if name.is_empty() {
        return Err(t("drawing new: --name is required"));
    }
    let doc = drawing_doc::Drawing::new(&name, source);
    cabinetcraft_core::write(&out, doc.save()).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}", t(format!("drawing “{name}” → {}", out.display())));
    Ok(())
}

/// SVG or PDF of one sheet, or HTML of all of them.
fn drawing_export(rest: &[String]) -> Result<(), String> {
    let file = rest
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("drawing export: a file name is required"))?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let doc = drawing_doc::Drawing::load(&text)?;
    let out = opt(rest, "-o")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(file).with_extension("svg"));
    let data = if out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html"))
    {
        doc.html()?.into_bytes()
    } else {
        let sheet = match opt(rest, "--sheet") {
            Some(v) => v.parse::<u32>().map_err(|_| t(format!("--sheet: not a number “{v}”")))?,
            None => doc
                .sheets
                .first()
                .map(|s| s.id)
                .ok_or_else(|| t(format!("{file}: the drawing has no sheets; add one with cabinetcraft drawing {file} sheet.add")))?,
        };
        let svg = doc.svg(sheet)?;
        if out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            cabinetcraft_core::pdf::from_svg_pages(&[svg])?
        } else {
            svg.into_bytes()
        }
    };
    cabinetcraft_core::write(&out, data).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("→ {}", out.display());
    Ok(())
}

/// Render document `.cabredr`: the camera, lights and output settings behind a render.
fn render_doc_cmd(rest: &[String]) -> Result<(), String> {
    let Some(first) = rest.first() else {
        return Err(t(
            "renderdoc: a file is required, see cabinetcraft renderdoc --help",
        ));
    };
    match first.as_str() {
        "help" | "--help" | "-h" => {
            println!("{}", t("Render commands:"));
            for (name, help) in render_doc::COMMANDS {
                println!("  {name:18} {}", t(help));
            }
            Ok(())
        }
        "new" => render_doc_new(&rest[1..]),
        "settings" => render_doc_settings(
            rest.get(1)
                .ok_or_else(|| t("renderdoc settings: a file is required"))?,
        ),
        "render" => render_doc_render(
            rest.get(1)
                .ok_or_else(|| t("renderdoc render: a file is required"))?,
            &rest[2..],
        ),
        file => match rest.get(1).map(String::as_str) {
            Some("settings") => render_doc_settings(file),
            Some("render") => render_doc_render(file, &rest[2..]),
            Some(cmd) => {
                let params: serde_json::Value = match rest.get(2) {
                    Some(j) => {
                        serde_json::from_str(j).map_err(|e| t(format!("parameters: {e}")))?
                    }
                    None => serde_json::json!({}),
                };
                let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                let mut doc = render_doc::RenderDoc::load(&text)?;
                let before = doc.clone();
                let out = render_doc::execute(&mut doc, cmd, &params)?;
                if doc != before {
                    cabinetcraft_core::write(file, doc.save())
                        .map_err(|e| format!("{file}: {e}"))?;
                }
                if !out.is_null() {
                    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
                }
                Ok(())
            }
            None => Err(t(
                "a command is required, see cabinetcraft renderdoc --help",
            )),
        },
    }
}

/// A new render document for the given source; the extension is always `.cabredr`.
fn render_doc_new(rest: &[String]) -> Result<(), String> {
    let file = rest
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("renderdoc new: a file name is required"))?;
    let source = opt(rest, "--source")
        .ok_or_else(|| t("renderdoc new: --source <part.cabprt|project.cabprj> is required"))?;
    let mut out = PathBuf::from(file);
    out.set_extension(design::RENDER_EXT);
    let name = opt(rest, "--name").map(str::to_string).unwrap_or_else(|| {
        out.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    if name.is_empty() {
        return Err(t("renderdoc new: --name is required"));
    }
    let doc = render_doc::RenderDoc::new(&name, source);
    cabinetcraft_core::write(&out, doc.save()).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}", t(format!("render “{name}” → {}", out.display())));
    Ok(())
}

/// The compact settings a render backend receives.
fn render_doc_settings(file: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let doc = render_doc::RenderDoc::load(&text)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&doc.settings()).unwrap_or_default()
    );
    Ok(())
}

/// Resolves a document-relative path against the directory of the document.
fn resolve_doc_path(file: &str, value: &str) -> String {
    let path = Path::new(value);
    if path.is_absolute() {
        return value.to_string();
    }
    Path::new(file)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(path))
        .unwrap_or_else(|| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// Renders the part the document points at; the file is the source of truth for the options.
fn render_doc_render(file: &str, rest: &[String]) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let doc = render_doc::RenderDoc::load(&text)?;
    let source = resolve_doc_path(file, &doc.source);
    let target = doc.camera.target;
    let options = render::RenderOptions {
        width: doc.width,
        height: doc.height,
        view: Some((doc.camera.yaw as f32, doc.camera.pitch as f32)),
        shadows: doc.shadows,
        ceiling: doc.ceiling,
        front: false,
        detail: false,
        target: target
            .iter()
            .any(|v| *v != 0.0)
            .then(|| target.map(|v| v as f32)),
        zoom: doc.camera.zoom.map(|z| z as f32),
        supersample: None,
        // The document is the source of truth: the same fraction and tone the GUI tab shows.
        open_doors: doc.open_doors as f32,
        open_drawers: doc.open_drawers as f32,
        projection: doc.camera.projection,
        exposure: doc.exposure as f32,
        white_balance: doc.white_balance,
        safe_frame: doc.safe_frame,
        environment: doc
            .environment
            .as_deref()
            .map(|path| resolve_doc_path(file, path)),
        environment_intensity: doc.environment_intensity as f32,
    };
    let out = opt(rest, "-o")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(file).with_extension("png"));
    render::run_source(Path::new(&source), &out, &options)?;
    println!("→ {}", out.display());
    Ok(())
}

/// Part library: the searchable index of `.cabprt` parts and `.cabprj` projects.
fn library_cmd(rest: &[String]) -> Result<(), String> {
    let Some(sub) = rest.first() else {
        return Err(t("library: reindex, search, tag or roots is required"));
    };
    let args = &rest[1..];
    match sub.as_str() {
        "reindex" => library_reindex(args),
        "search" => library_search(args),
        "tag" => library_tag(args),
        "roots" => library_roots(args),
        "help" | "--help" | "-h" => {
            println!("{}", t("Part library commands:"));
            for (name, help) in [
                (
                    "reindex [dir ...]",
                    "index parts and projects for search (default: the saved roots)",
                ),
                (
                    "search <text> [--category C] [--tag T] [--material M] [--kind part|project] [--limit N]",
                    "find parts and projects",
                ),
                (
                    "tag <file.cabprt> [--categories a,b] [--tags x,y] [--description text]",
                    "write the library facets into the part file",
                ),
                (
                    "roots [dir ...]",
                    "list the indexed directories, or set them",
                ),
            ] {
                println!("  {name}\n      {}", t(help));
            }
            Ok(())
        }
        other => Err(t(format!(
            "library: unknown command “{other}”: reindex, search, tag or roots"
        ))),
    }
}

/// Indexes the given directories (and remembers them), or the saved roots when none are given.
fn library_reindex(dirs: &[String]) -> Result<(), String> {
    let roots = if dirs.is_empty() {
        let saved = partlib::roots();
        if saved.is_empty() {
            return Err(t(
                "library reindex: no roots saved yet — give a directory: cabinetcraft library reindex <dir>",
            ));
        }
        saved
    } else {
        let list = dirs
            .iter()
            .map(|d| library_dir(d))
            .collect::<Result<Vec<_>, _>>()?;
        partlib::set_roots(&list)?;
        list
    };
    let mut index = partlib::Index::open()?;
    let stats = index.reindex(&roots)?;
    println!(
        "{}",
        t(format!(
            "indexed: parts {}, projects {}, skipped {}, removed {}",
            stats.parts, stats.projects, stats.skipped, stats.removed
        ))
    );
    Ok(())
}

fn library_search(args: &[String]) -> Result<(), String> {
    let text = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("library search: a search text is required"))?;
    let kind = match opt(args, "--kind") {
        Some(k @ ("part" | "project")) => Some(k.to_string()),
        Some(k) => return Err(t(format!("--kind: part or project is required, not “{k}”"))),
        None => None,
    };
    let limit = match opt(args, "--limit") {
        Some(v) => v
            .parse::<usize>()
            .map_err(|_| t(format!("--limit: not a number “{v}”")))?,
        None => 200,
    };
    let query = Search {
        text: text.clone(),
        category: opt(args, "--category").map(str::to_string),
        tag: opt(args, "--tag").map(str::to_string),
        material: opt(args, "--material").map(str::to_string),
        kind,
        limit,
    };
    let index = partlib::Index::open()?;
    let found = index.search(&query)?;
    for e in &found {
        println!("{}", entry_line(e));
    }
    if found.is_empty() {
        println!("{}", t("nothing found"));
    }
    Ok(())
}

/// Writes the library facets into a part file; facets without a flag keep their current value.
fn library_tag(args: &[String]) -> Result<(), String> {
    let file = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| t("library tag: a part file is required"))?;
    let path = Path::new(file);
    if !design::is_part_file(path) {
        return Err(t(format!("{file}: a part file (.cabprt) is required")));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{file}: {e}"))?;
    let part = Project::load(&text)?;
    let categories = match opt(args, "--categories") {
        Some(v) => split_list(v),
        None => part.categories.clone(),
    };
    let tags = match opt(args, "--tags") {
        Some(v) => split_list(v),
        None => part.tags.clone(),
    };
    let description = opt(args, "--description")
        .map(str::to_string)
        .unwrap_or_else(|| part.description.clone());
    let mut index = partlib::Index::open()?;
    let entry = index.set_metadata(path, &categories, &tags, &description)?;
    println!("{}", entry_line(&entry));
    Ok(())
}

/// Shows the saved library roots, or replaces them with the given directories.
fn library_roots(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        let roots = partlib::roots();
        if roots.is_empty() {
            println!(
                "{}",
                t("no library roots: add one with cabinetcraft library roots <dir>")
            );
        }
        for r in roots {
            println!("{}", r.display());
        }
        return Ok(());
    }
    let list = args
        .iter()
        .map(|d| library_dir(d))
        .collect::<Result<Vec<_>, _>>()?;
    partlib::set_roots(&list)?;
    for r in &list {
        println!("{}", r.display());
    }
    Ok(())
}

fn library_dir(dir: &str) -> Result<PathBuf, String> {
    let path = Path::new(dir);
    if !path.is_dir() {
        return Err(t(format!("{dir}: not a directory")));
    }
    Ok(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// One search result line: kind, name, size, categories and tags, path.
fn entry_line(e: &partlib::Entry) -> String {
    let size = match (e.width, e.height, e.depth) {
        (Some(w), Some(h), Some(d)) => format!(" {w:.0}×{h:.0}×{d:.0}"),
        _ => String::new(),
    };
    let mut facets = String::new();
    if !e.categories.is_empty() {
        facets.push_str(&format!(" [{}]", e.categories.join(", ")));
    }
    if !e.tags.is_empty() {
        facets.push_str(&format!(" #{}", e.tags.join(" #")));
    }
    format!("{:<7} {}{}{}  {}", e.kind, e.name, size, facets, e.path)
}

/// Comma-separated list: trimmed, empty items dropped.
fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn dump(n: &Node, depth: usize, max: usize) {
    if depth > max {
        return;
    }
    println!(
        "{}{} {}",
        "  ".repeat(depth),
        n.name,
        panel::describe(&n.value)
    );
    for c in &n.children {
        dump(c, depth + 1, max);
    }
}
