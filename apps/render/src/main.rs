//! Command line entry point: cabinetcraft-render <part.cabprt> -o out.png.

use std::path::PathBuf;

use cabinetcraft_core::render_doc::Projection;
use cabinetcraft_render::{Options, Preset, View, render};

const USAGE: &str = "usage: cabinetcraft-render <part.cabprt> -o out.png [--width 2400] [--height 1500] [--view yaw,pitch] [--front] [--detail] [--target x,y,z] [--zoom 2] [--ss 3] [--open-doors 0..1] [--open-drawers 0..1] [--exposure -5..5] [--white-balance 2000..12000] [--safe-frame] [--orthographic] [--no-shadows] [--no-ceiling]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    let value = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
    };
    let project = args
        .iter()
        .enumerate()
        .find(|(i, a)| {
            !a.starts_with('-')
                && (*i == 0
                    || !matches!(
                        args[i - 1].as_str(),
                        "-o"
                            | "--width"
                            | "--height"
                            | "--view"
                            | "--ss"
                            | "--target"
                            | "--zoom"
                            | "--open-doors"
                            | "--open-drawers"
                            | "--exposure"
                            | "--white-balance"
                    ))
        })
        .map(|(_, a)| a);
    let Some(project) = project else {
        fail(USAGE);
    };
    let output = value("-o")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(project).with_extension("png"));
    let width = match value("--width") {
        Some(v) => v
            .parse()
            .unwrap_or_else(|_| fail("--width: a positive number is required")),
        None => cabinetcraft_render::DEFAULT_WIDTH,
    };
    let height = match value("--height") {
        Some(v) => v
            .parse()
            .unwrap_or_else(|_| fail("--height: a positive number is required")),
        None => cabinetcraft_render::DEFAULT_HEIGHT,
    };
    let front = args.iter().any(|a| a == "--front");
    let detail = args.iter().any(|a| a == "--detail");
    if front && detail {
        fail("--front and --detail are mutually exclusive");
    }
    let view = match value("--view") {
        Some(v) => {
            let mut parts = v.split(',');
            let yaw = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            let pitch = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            match (yaw, pitch) {
                (Some(yaw), Some(pitch)) => View { yaw, pitch },
                _ => fail("--view: expected yaw,pitch in degrees, for example 38,22"),
            }
        }
        None if detail => View { yaw: 24.0, pitch: 10.0 },
        None => View::default(),
    };
    let target = value("--target").map(|v| {
        let mut parts = v.split(',');
        let x = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
        let y = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
        let z = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
        match (x, y, z) {
            (Some(x), Some(y), Some(z)) if x.is_finite() && y.is_finite() && z.is_finite() => {
                [x, y, z]
            }
            _ => fail("--target: expected x,y,z in project millimetres"),
        }
    });
    let zoom = match value("--zoom") {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(z) if z > 0.0 && z.is_finite() => z,
            _ => fail("--zoom: a positive number is required"),
        },
        None => cabinetcraft_render::DEFAULT_ZOOM,
    };
    // Opening fractions: 0 keeps the fronts closed, 1 is fully open.
    let fraction = |flag: &str| match value(flag) {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(f) if (0.0..=1.0).contains(&f) => f,
            _ => fail(&format!("{flag}: a number from 0 to 1 is required")),
        },
        None => 0.0,
    };
    // Tone: exposure in EV and white balance in kelvin, exactly as the render document stores them.
    let exposure = match value("--exposure") {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(ev) if (-5.0..=5.0).contains(&ev) => ev,
            _ => fail("--exposure: a number from -5 to 5 EV is required"),
        },
        None => 0.0,
    };
    let white_balance = match value("--white-balance") {
        Some(v) => match v.trim().parse::<u32>() {
            Ok(k) if (2000..=12000).contains(&k) => k,
            _ => fail("--white-balance: a whole number from 2000 to 12000 K is required"),
        },
        None => 6500,
    };
    let preset = if front {
        Preset::Front
    } else if detail {
        Preset::Detail
    } else {
        Preset::ThreeQuarter
    };
    let options = Options {
        width,
        height,
        view,
        shadows: !args.iter().any(|a| a == "--no-shadows"),
        ceiling: !args.iter().any(|a| a == "--no-ceiling"),
        supersample: value("--ss")
            .and_then(|v| v.parse().ok())
            .unwrap_or(cabinetcraft_render::DEFAULT_SUPERSAMPLE),
        preset,
        target,
        zoom,
        open_doors: fraction("--open-doors"),
        open_drawers: fraction("--open-drawers"),
        projection: if args.iter().any(|a| a == "--orthographic") {
            Projection::Orthographic
        } else {
            Projection::Perspective
        },
        exposure,
        white_balance,
        safe_frame: args.iter().any(|a| a == "--safe-frame"),
    };
    match render(PathBuf::from(project).as_path(), &output, &options) {
        Ok(report) => {
            eprintln!(
                "parts {}, triangles {}, materials {}, textures {}, bounds {:?}..{:?}",
                report.parts, report.triangles, report.materials, report.textures, report.bounds.0, report.bounds.1
            );
            println!("{}", output.display());
        }
        Err(e) => fail(&e),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("cabinetcraft-render: {message}");
    std::process::exit(1)
}
