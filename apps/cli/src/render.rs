//! PNG render by the separate `dowel-render` helper (three-d, OpenGL).
//!
//! The GUI and the CLI must not link a second windowing/OpenGL stack, so the
//! helper is launched as a child process. It is expected next to the running
//! program (the same `target/debug` or install directory).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Path to the helper: the `DOWEL_RENDER` override, then a sibling of the
/// running binary, then the bare name (resolved through `PATH`).
pub fn helper() -> PathBuf {
    if let Some(path) = std::env::var_os("DOWEL_RENDER") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) {
        "dowel-render.exe"
    } else {
        "dowel-render"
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

/// Renders `project` to `output`; `view` is `(yaw, pitch)` in degrees.
pub fn run(
    project: &Path,
    output: &Path,
    width: u32,
    height: u32,
    view: Option<(f32, f32)>,
) -> Result<(), String> {
    let helper = helper();
    let mut command = Command::new(&helper);
    command
        .arg(project)
        .arg("-o")
        .arg(output)
        .arg("--width")
        .arg(width.to_string())
        .arg("--height")
        .arg(height.to_string());
    if let Some((yaw, pitch)) = view {
        command.arg("--view").arg(format!("{yaw},{pitch}"));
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
                "{}: not found; build the render helper with `cargo build -p dowel-render`",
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
