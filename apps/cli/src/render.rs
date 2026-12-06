//! PNG render by the separate cabinetcraft-render helper (three-d, OpenGL).
//!
//! The GUI and the CLI must not link a second windowing/OpenGL stack, so the
//! helper is launched as a child process. It is expected next to the running
//! program (the same target/debug or install directory).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Options passed to the cabinetcraft-render helper.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    pub width: u32,
    pub height: u32,
    /// Orbit angles in degrees; none keeps the helper preset default.
    pub view: Option<(f32, f32)>,
    pub shadows: bool,
    pub ceiling: bool,
    pub front: bool,
    pub detail: bool,
    /// Detail focus point in project millimetres.
    pub target: Option<[f32; 3]>,
    /// Detail zoom factor.
    pub zoom: Option<f32>,
    /// Supersampling factor; none keeps the helper default.
    pub supersample: Option<u32>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width: 2400,
            height: 1500,
            view: None,
            shadows: true,
            ceiling: true,
            front: false,
            detail: false,
            target: None,
            zoom: None,
            supersample: None,
        }
    }
}

/// Path to the helper: the CABINETCRAFT_RENDER override (the former DOWEL_RENDER still works),
/// then a sibling of the running binary, then the bare name (resolved through PATH).
pub fn helper() -> PathBuf {
    if let Some(path) = std::env::var_os("CABINETCRAFT_RENDER").or_else(|| std::env::var_os("DOWEL_RENDER")) {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) {
        "cabinetcraft-render.exe"
    } else {
        "cabinetcraft-render"
    };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(name)
}

/// Renders project to output with the given options.
pub fn run(project: &Path, output: &Path, options: &RenderOptions) -> Result<(), String> {
    let helper = helper();
    let mut command = Command::new(&helper);
    command
        .arg(project)
        .arg("-o")
        .arg(output)
        .arg("--width")
        .arg(options.width.to_string())
        .arg("--height")
        .arg(options.height.to_string());
    if let Some((yaw, pitch)) = options.view {
        command.arg("--view").arg(format!("{yaw},{pitch}"));
    }
    if options.front {
        command.arg("--front");
    }
    if options.detail {
        command.arg("--detail");
    }
    if let Some(target) = options.target {
        command
            .arg("--target")
            .arg(format!("{},{},{}", target[0], target[1], target[2]));
    }
    if let Some(zoom) = options.zoom {
        command.arg("--zoom").arg(zoom.to_string());
    }
    if let Some(supersample) = options.supersample {
        command.arg("--ss").arg(supersample.to_string());
    }
    if !options.shadows {
        command.arg("--no-shadows");
    }
    if !options.ceiling {
        command.arg("--no-ceiling");
    }
    #[cfg(windows)]
    {
        // The GUI is a Windows subsystem app: do not flash a console for the helper.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let result = command.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "{}: not found; build the render helper with 'cargo build -p cabinetcraft-render'",
                helper.display()
            )
        } else {
            format!("{}: {e}", helper.display())
        }
    })?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let message = stderr.trim();
        return Err(if message.is_empty() {
            format!("render helper exited with {}", result.status)
        } else {
            message.to_string()
        });
    }
    Ok(())
}
