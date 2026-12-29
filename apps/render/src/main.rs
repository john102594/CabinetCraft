//! Command line entry point: cabinetcraft-render <part.cabprt> -o out.png.
//! With --viewer it opens the interactive Bevy "3D realista" window instead.

use std::path::PathBuf;

use cabinetcraft_core::render_doc::Projection;
use cabinetcraft_render::{Options, Preset, View, render, view};

const USAGE: &str = "usage: cabinetcraft-render <part.cabprt|project.cabprj> -o out.png [--width 2400] [--height 1500] [--view yaw,pitch] [--front] [--detail] [--target x,y,z] [--zoom 2] [--ss 1] [--open-doors 0..1] [--open-drawers 0..1] [--exposure -5..5] [--white-balance 2000..12000] [--environment path] [--environment-intensity 0..4] [--safe-frame] [--orthographic] [--no-shadows] [--no-ceiling]\n       cabinetcraft-render <part.cabprt|project.cabprj> --viewer [--cleanup-source]   open the interactive Bevy realistic 3D view";

/// Flags whose next argument is a value, so it is never taken for the project path.
const VALUE_FLAGS: [&str; 13] = [
    "-o",
    "--width",
    "--height",
    "--view",
    "--ss",
    "--target",
    "--zoom",
    "--open-doors",
    "--open-drawers",
    "--exposure",
    "--white-balance",
    "--environment",
    "--environment-intensity",
];

/// What the flags describe: the source, the picture and every render setting.
struct Invocation {
    project: PathBuf,
    output: PathBuf,
    options: Options,
    viewer: bool,
    cleanup_source: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    let invocation = match parse(&args) {
        Ok(invocation) => invocation,
        Err(message) => fail(&message),
    };
    if invocation.viewer {
        if let Err(e) = view(&invocation.project, invocation.cleanup_source) {
            fail(&e);
        }
        return;
    }
    match render(&invocation.project, &invocation.output, &invocation.options) {
        Ok(report) => {
            eprintln!(
                "parts {}, triangles {}, materials {}, textures {}, bounds {:?}..{:?}",
                report.parts,
                report.triangles,
                report.materials,
                report.textures,
                report.bounds.0,
                report.bounds.1
            );
            println!("{}", invocation.output.display());
        }
        Err(e) => fail(&e),
    }
}

/// The argument after `flag`, when the flag is present.
fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Opening fraction for a flag: absent is closed, otherwise 0…1.
fn fraction(args: &[String], flag: &str) -> Result<f32, String> {
    match value(args, flag) {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(f) if (0.0..=1.0).contains(&f) => Ok(f),
            _ => Err(format!("{flag}: a number from 0 to 1 is required")),
        },
        None => Ok(0.0),
    }
}

/// Reads the flags into an invocation. A missing project prints the usage; an invalid value names
/// its flag, exactly as the helper always reported it.
fn parse(args: &[String]) -> Result<Invocation, String> {
    let project = args
        .iter()
        .enumerate()
        .find(|(i, a)| {
            !a.starts_with('-') && (*i == 0 || !VALUE_FLAGS.contains(&args[i - 1].as_str()))
        })
        .map(|(_, a)| a)
        .ok_or_else(|| USAGE.to_string())?;
    let output = value(args, "-o")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(project).with_extension("png"));
    let width = match value(args, "--width") {
        Some(v) => v
            .parse()
            .map_err(|_| "--width: a positive number is required".to_string())?,
        None => cabinetcraft_render::DEFAULT_WIDTH,
    };
    let height = match value(args, "--height") {
        Some(v) => v
            .parse()
            .map_err(|_| "--height: a positive number is required".to_string())?,
        None => cabinetcraft_render::DEFAULT_HEIGHT,
    };
    let front = args.iter().any(|a| a == "--front");
    let detail = args.iter().any(|a| a == "--detail");
    if front && detail {
        return Err("--front and --detail are mutually exclusive".into());
    }
    let view_angles = match value(args, "--view") {
        Some(v) => {
            let mut parts = v.split(',');
            let yaw = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            let pitch = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            match (yaw, pitch) {
                (Some(yaw), Some(pitch)) => View { yaw, pitch },
                _ => return Err("--view: expected yaw,pitch in degrees, for example 38,22".into()),
            }
        }
        None if detail => View {
            yaw: 24.0,
            pitch: 10.0,
        },
        None => View::default(),
    };
    let target = match value(args, "--target") {
        Some(v) => {
            let mut parts = v.split(',');
            let x = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            let y = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            let z = parts.next().and_then(|n| n.trim().parse::<f32>().ok());
            match (x, y, z) {
                (Some(x), Some(y), Some(z)) if x.is_finite() && y.is_finite() && z.is_finite() => {
                    Some([x, y, z])
                }
                _ => return Err("--target: expected x,y,z in project millimetres".into()),
            }
        }
        None => None,
    };
    let zoom = match value(args, "--zoom") {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(z) if z > 0.0 && z.is_finite() => z,
            _ => return Err("--zoom: a positive number is required".into()),
        },
        None => cabinetcraft_render::DEFAULT_ZOOM,
    };
    let exposure = match value(args, "--exposure") {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(ev) if (-5.0..=5.0).contains(&ev) => ev,
            _ => return Err("--exposure: a number from -5 to 5 EV is required".into()),
        },
        None => 0.0,
    };
    let white_balance = match value(args, "--white-balance") {
        Some(v) => match v.trim().parse::<u32>() {
            Ok(k) if (2000..=12000).contains(&k) => k,
            _ => {
                return Err(
                    "--white-balance: a whole number from 2000 to 12000 K is required".into(),
                );
            }
        },
        None => 6500,
    };
    let environment = value(args, "--environment").map(PathBuf::from);
    let environment_intensity = match value(args, "--environment-intensity") {
        Some(v) => match v.trim().parse::<f32>() {
            Ok(i) if (0.0..=4.0).contains(&i) => i,
            _ => return Err("--environment-intensity: a number from 0 to 4 is required".into()),
        },
        None => 1.0,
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
        view: view_angles,
        shadows: !args.iter().any(|a| a == "--no-shadows"),
        ceiling: !args.iter().any(|a| a == "--no-ceiling"),
        supersample: value(args, "--ss")
            .and_then(|v| v.parse().ok())
            .unwrap_or(cabinetcraft_render::DEFAULT_SUPERSAMPLE),
        preset,
        target,
        zoom,
        open_doors: fraction(args, "--open-doors")?,
        open_drawers: fraction(args, "--open-drawers")?,
        projection: if args.iter().any(|a| a == "--orthographic") {
            Projection::Orthographic
        } else {
            Projection::Perspective
        },
        exposure,
        white_balance,
        safe_frame: args.iter().any(|a| a == "--safe-frame"),
        environment,
        environment_intensity,
    };
    Ok(Invocation {
        project: PathBuf::from(project),
        output,
        options,
        viewer: args.iter().any(|a| a == "--viewer"),
        cleanup_source: args.iter().any(|a| a == "--cleanup-source"),
    })
}

fn fail(message: &str) -> ! {
    eprintln!("cabinetcraft-render: {message}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|argument| argument.to_string()).collect()
    }

    #[test]
    fn environment_flags_reach_the_options_and_never_the_project() {
        let invocation = parse(&args(&[
            "--environment",
            "studio panorama.png",
            "part.cabprt",
            "--environment-intensity",
            "0.6",
        ]))
        .unwrap();
        assert_eq!(invocation.project, PathBuf::from("part.cabprt"));
        assert_eq!(invocation.output, PathBuf::from("part.png"));
        assert_eq!(
            invocation.options.environment,
            Some(PathBuf::from("studio panorama.png"))
        );
        assert!((invocation.options.environment_intensity - 0.6).abs() < 1e-6);

        let plain = parse(&args(&["part.cabprt"])).unwrap();
        assert_eq!(plain.options.environment, None);
        assert!((plain.options.environment_intensity - 1.0).abs() < 1e-6);
        assert_eq!(plain.output, PathBuf::from("part.png"));

        assert!(parse(&args(&["part.cabprt", "--environment-intensity", "4"])).is_ok());
        for broken in ["4.1", "-1", "bright"] {
            assert!(
                parse(&args(&["part.cabprt", "--environment-intensity", broken])).is_err(),
                "{broken}"
            );
        }
    }

    #[test]
    fn the_existing_flags_keep_their_meanings() {
        let invocation = parse(&args(&[
            "part.cabprt",
            "-o",
            "out.png",
            "--exposure",
            "1.25",
            "--white-balance",
            "3200",
            "--safe-frame",
            "--orthographic",
            "--view",
            "45,15",
            "--no-ceiling",
        ]))
        .unwrap();
        assert_eq!(invocation.output, PathBuf::from("out.png"));
        assert!((invocation.options.exposure - 1.25).abs() < 1e-6);
        assert_eq!(invocation.options.white_balance, 3200);
        assert!(invocation.options.safe_frame);
        assert_eq!(invocation.options.projection, Projection::Orthographic);
        assert_eq!(
            invocation.options.view,
            View {
                yaw: 45.0,
                pitch: 15.0
            }
        );
        assert!(!invocation.options.ceiling);
        assert!(invocation.options.shadows);
        assert!(parse(&args(&[])).is_err(), "a missing project is an error");
    }

    #[test]
    fn viewer_flag_keeps_the_source_and_cleanup() {
        let invocation = parse(&args(&["project.cabprj", "--viewer", "--cleanup-source"])).unwrap();
        assert!(invocation.viewer);
        assert!(invocation.cleanup_source);
        assert_eq!(invocation.project, PathBuf::from("project.cabprj"));
        assert!(!parse(&args(&["part.cabprt"])).unwrap().viewer);
    }
}
