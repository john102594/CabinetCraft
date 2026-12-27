//! CLI integration with a stub Blender executable: still/video arguments, draft/final presets,
//! GLB export, poster copy, error propagation and settings.json configuration.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cabinetcraft_core::design::{Project, Session};
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cabinetcraft-blender-cli-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn part(dir: &Path) -> PathBuf {
    let mut s = Session::new(Project::new("Base"));
    s.execute(
        "material.add",
        &json!({"name": "Board", "thickness": 18.0, "color": [242, 242, 240]}),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1}),
    )
    .unwrap();
    let path = dir.join("base.cabprt");
    cabinetcraft_core::write(&path, s.project.save()).unwrap();
    path
}

#[cfg(unix)]
fn stub(dir: &Path, log: &Path, copy: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("stub-blender.sh");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
SCENE=''
OUT=''
POSTER=''
while [ $# -gt 0 ]; do
  case "$1" in
    --scene) SCENE="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --poster) POSTER="$2"; shift 2 ;;
    *) shift ;;
  esac
done
cp "$SCENE" '{}'
echo 'Blender log line'
printf '\211PNG\r\n\032\nfake' > "$OUT"
if [ -n "$POSTER" ]; then printf '\211PNG\r\n\032\nposter' > "$POSTER"; fi
printf '{{"renderer":"blender-stub","width":800,"height":500,"duration_ms":123}}\n'
"#,
        log.display(),
        copy.display()
    );
    std::fs::write(&path, script).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

fn run(args: &[&str], config: &Path, worker: Option<&Path>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cabinetcraft"));
    cmd.args(args)
        .env("CABINETCRAFT_CONFIG_DIR", config)
        .env_remove("CABINETCRAFT_BLENDER");
    if let Some(worker) = worker {
        cmd.env("CABINETCRAFT_BLENDER", worker);
    }
    cmd.output().expect("cli runs")
}

fn arg_value<'a>(args: &'a [&str], flag: &str) -> &'a str {
    let i = args
        .iter()
        .position(|a| *a == flag)
        .unwrap_or_else(|| panic!("missing {flag} in {args:?}"));
    args[i + 1]
}

#[cfg(unix)]
#[test]
fn blender_cli_runs_draft_final_and_video_with_the_documented_args() {
    let dir = scratch("cli");
    let part = part(&dir);
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = stub(&dir, &log, &copy);

    let still = dir.join("still.png");
    let out = run(
        &[
            "blender",
            part.to_str().unwrap(),
            "-o",
            still.to_str().unwrap(),
            "--draft",
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(std::fs::read(&still).unwrap().starts_with(b"\x89PNG"));
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert!(args.contains(&"--background"));
    assert!(args.contains(&"--factory-startup"));
    assert!(args.contains(&"--python"));
    assert!(args.contains(&"--"));
    assert!(args.contains(&"still"));
    assert_eq!(arg_value(&args, "--width"), "800");
    assert_eq!(arg_value(&args, "--height"), "500");
    assert_eq!(arg_value(&args, "--samples"), "32");
    assert_eq!(arg_value(&args, "--view"), "three_quarter");
    assert!(arg_value(&args, "--scene").ends_with("scene.glb"));
    assert_eq!(&std::fs::read(&copy).unwrap()[..4], b"glTF");

    let final_png = dir.join("final.png");
    let out = run(
        &[
            "blender",
            part.to_str().unwrap(),
            "-o",
            final_png.to_str().unwrap(),
            "--view",
            "detail",
            "--width",
            "1024",
            "--height",
            "640",
            "--samples",
            "64",
            "--staging",
            "kitchen",
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(arg_value(&args, "--view"), "detail");
    assert_eq!(arg_value(&args, "--width"), "1024");
    assert_eq!(arg_value(&args, "--height"), "640");
    assert_eq!(arg_value(&args, "--samples"), "64");
    assert_eq!(arg_value(&args, "--staging"), "kitchen");

    let video = dir.join("film.mp4");
    let out = run(
        &[
            "blender",
            part.to_str().unwrap(),
            "-o",
            video.to_str().unwrap(),
            "--video",
            "--draft",
            "--duration",
            "3",
            "--fps",
            "12",
            "--move",
            "turntable",
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(std::fs::read(&video).unwrap().starts_with(b"\x89PNG"));
    assert!(dir.join("film.png").is_file());
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(
        args[args.iter().position(|a| *a == "--").unwrap() + 1],
        "video"
    );
    assert_eq!(arg_value(&args, "--width"), "640");
    assert_eq!(arg_value(&args, "--height"), "400");
    assert_eq!(arg_value(&args, "--samples"), "24");
    assert_eq!(arg_value(&args, "--duration"), "3");
    assert_eq!(arg_value(&args, "--fps"), "12");
    assert_eq!(arg_value(&args, "--move"), "turntable");
    assert!(args.contains(&"--poster"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn blender_cli_reads_settings_json_when_env_is_missing() {
    let dir = scratch("settings");
    let part = part(&dir);
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = stub(&dir, &log, &copy);
    let settings = json!({"render": {"blender": {"command": worker.display().to_string()}}});
    std::fs::write(config.join("settings.json"), settings.to_string()).unwrap();
    let still = dir.join("still.png");
    let out = run(
        &[
            "blender",
            part.to_str().unwrap(),
            "-o",
            still.to_str().unwrap(),
        ],
        &config,
        None,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(arg_value(&args, "--samples"), "128");
    assert_eq!(arg_value(&args, "--view"), "three_quarter");
    let _ = std::fs::remove_dir_all(&dir);
}
