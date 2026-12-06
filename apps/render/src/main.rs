//! Command line entry point: `dowel-render <project.dcraft> -o out.png`.

use std::path::PathBuf;

use dowel_render::{Options, View, render};

const USAGE: &str = "usage: dowel-render <project.dcraft> -o out.png [--width 1600] [--height 1000] [--view yaw,pitch] [--ss 3] [--no-shadows]";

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
                        "-o" | "--width" | "--height" | "--view" | "--ss"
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
        None => dowel_render::DEFAULT_WIDTH,
    };
    let height = match value("--height") {
        Some(v) => v
            .parse()
            .unwrap_or_else(|_| fail("--height: a positive number is required")),
        None => dowel_render::DEFAULT_HEIGHT,
    };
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
        None => View::default(),
    };
    let options = Options {
        width,
        height,
        view,
        shadows: !args.iter().any(|a| a == "--no-shadows"),
        supersample: value("--ss")
            .and_then(|v| v.parse().ok())
            .unwrap_or(dowel_render::DEFAULT_SUPERSAMPLE),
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
    eprintln!("dowel-render: {message}");
    std::process::exit(1)
}
