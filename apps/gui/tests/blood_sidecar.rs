//! CLI integration with a stub Bloodshot worker: still/video arguments, GLB export, output copy,
//! error propagation, settings/env configuration and .cabredr defaults.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cabinetcraft_core::design::{Project, Session};
use cabinetcraft_core::render_doc::RenderDoc;
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cabinetcraft-blood-cli-{name}-{}",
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
    let path = dir.join("stub-bloodshot.sh");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
SCENE=''
OUT=''
while [ $# -gt 0 ]; do
  case "$1" in
    --scene) SCENE="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    *) shift ;;
  esac
done
cp "$SCENE" '{}'
echo 'worker log line'
printf '{{"renderer":"bloodshot-stub","width":640,"height":480,"duration_ms":321}}\n'
printf 'blood-output' > "$OUT"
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
        .env_remove("CABINETCRAFT_BLOODSHOT");
    if let Some(worker) = worker {
        cmd.env("CABINETCRAFT_BLOODSHOT", worker);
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
fn blood_cli_runs_still_and_video_with_the_documented_args() {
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
            "blood",
            part.to_str().unwrap(),
            "-o",
            still.to_str().unwrap(),
            "--width",
            "800",
            "--height",
            "500",
            "--view",
            "front",
            "--samples",
            "32",
            "--open",
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read(&still).unwrap(), b"blood-output");
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(args[0], "still");
    assert_eq!(arg_value(&args, "--width"), "800");
    assert_eq!(arg_value(&args, "--height"), "500");
    assert_eq!(arg_value(&args, "--view"), "front");
    assert_eq!(arg_value(&args, "--samples"), "32");
    assert!(args.contains(&"--open"));
    assert!(arg_value(&args, "--scene").ends_with("scene.glb"));
    assert_eq!(&std::fs::read(&copy).unwrap()[..4], b"glTF");

    let video = dir.join("film.mp4");
    let out = run(
        &[
            "blood",
            part.to_str().unwrap(),
            "-o",
            video.to_str().unwrap(),
            "--video",
            "--width",
            "640",
            "--height",
            "360",
            "--duration",
            "3.5",
            "--fps",
            "24",
            "--move",
            "turntable",
            "--samples",
            "8",
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read(&video).unwrap(), b"blood-output");
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(args[0], "video");
    assert_eq!(arg_value(&args, "--duration"), "3.5");
    assert_eq!(arg_value(&args, "--fps"), "24");
    assert_eq!(arg_value(&args, "--move"), "turntable");
    assert_eq!(arg_value(&args, "--width"), "640");
    assert_eq!(arg_value(&args, "--height"), "360");
    assert_eq!(arg_value(&args, "--samples"), "8");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn blood_cli_names_the_configuration_when_missing_and_reads_settings_json() {
    let dir = scratch("config");
    let part = part(&dir);
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    let out_png = dir.join("out.png");
    let missing = run(
        &[
            "blood",
            part.to_str().unwrap(),
            "-o",
            out_png.to_str().unwrap(),
        ],
        &config,
        None,
    );
    assert!(!missing.status.success());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(stderr.contains("CABINETCRAFT_BLOODSHOT"), "{stderr}");
    assert!(stderr.contains("render.blood.command"), "{stderr}");
    assert!(!out_png.exists());

    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = stub(&dir, &log, &copy);
    let settings = json!({"render": {"blood": {"command": worker.display().to_string()}}});
    std::fs::write(config.join("settings.json"), settings.to_string()).unwrap();
    let ok = run(
        &[
            "blood",
            part.to_str().unwrap(),
            "-o",
            out_png.to_str().unwrap(),
        ],
        &config,
        None,
    );
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(std::fs::read(&out_png).unwrap(), b"blood-output");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn blood_cli_reuses_a_render_document_size_camera_and_open_state() {
    let dir = scratch("renderdoc");
    let part = part(&dir);
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = stub(&dir, &log, &copy);
    let mut doc = RenderDoc::new("Studio", "base.cabprt");
    doc.width = 1280;
    doc.height = 720;
    doc.camera.yaw = 0.0;
    doc.camera.pitch = 0.0;
    doc.open_doors = 1.0;
    let render_doc = dir.join("studio.cabredr");
    cabinetcraft_core::write(&render_doc, doc.save()).unwrap();
    let out_png = dir.join("studio.png");
    let out = run(
        &[
            "blood",
            render_doc.to_str().unwrap(),
            "-o",
            out_png.to_str().unwrap(),
        ],
        &config,
        Some(&worker),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_png.is_file());
    let _ = part;
    let logged = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = logged.lines().collect();
    assert_eq!(arg_value(&args, "--width"), "1280");
    assert_eq!(arg_value(&args, "--height"), "720");
    assert_eq!(arg_value(&args, "--view"), "front");
    assert!(args.contains(&"--open"));
    let _ = std::fs::remove_dir_all(&dir);
}
