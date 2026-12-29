//! PNG render by the separate cabinetcraft-render helper (Bevy).
//!
//! The GUI and the CLI must not link a second windowing/OpenGL stack, so the
//! helper is launched as a child process. It is expected next to the running
//! program (the same target/debug or install directory).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cabinetcraft_core::render_doc::Projection;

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
    /// Global door opening, 0 closed … 1 fully open.
    pub open_doors: f32,
    /// Global drawer opening, 0 closed … 1 fully open.
    pub open_drawers: f32,
    /// Camera projection saved in the render document.
    pub projection: Projection,
    /// Exposure compensation in EV, applied to the final picture.
    pub exposure: f32,
    /// White balance in kelvin, applied to the final picture.
    pub white_balance: u32,
    /// Draw the 90 % safe frame over the final picture.
    pub safe_frame: bool,
    /// Equirectangular environment map, resolved before the helper is launched.
    pub environment: Option<String>,
    /// Environment light multiplier, 0…4.
    pub environment_intensity: f32,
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
            open_doors: 0.0,
            open_drawers: 0.0,
            projection: Projection::Perspective,
            exposure: 0.0,
            white_balance: 6500,
            safe_frame: false,
            environment: None,
            environment_intensity: 1.0,
        }
    }
}

/// Path to the helper: the CABINETCRAFT_RENDER override (the former DOWEL_RENDER still works),
/// then a sibling of the running binary, then the bare name (resolved through PATH).
pub fn helper() -> PathBuf {
    if let Some(path) =
        std::env::var_os("CABINETCRAFT_RENDER").or_else(|| std::env::var_os("DOWEL_RENDER"))
    {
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

/// Renders a part or a project; the Bevy helper loads both formats directly.
pub fn run_source(source: &Path, output: &Path, options: &RenderOptions) -> Result<(), String> {
    run(source, output, options)
}

/// Arguments for the interactive realistic viewer helper.
pub fn viewer_arguments(source: &Path, cleanup_source: bool) -> Vec<OsString> {
    let mut args = vec![
        source.as_os_str().to_os_string(),
        OsString::from("--viewer"),
    ];
    if cleanup_source {
        args.push(OsString::from("--cleanup-source"));
    }
    args
}

/// Opens the interactive Bevy "3D realista" view for a part or project in a child process.
pub fn open_realistic_view(source: &Path) -> Result<(), String> {
    open_realistic_view_with_cleanup(source, false)
}

/// Same as [\`open_realistic_view\`], removing a temporary source once the helper has loaded it.
pub fn open_realistic_view_with_cleanup(source: &Path, cleanup_source: bool) -> Result<(), String> {
    let helper = helper();
    let mut command = Command::new(&helper);
    command
        .args(viewer_arguments(source, cleanup_source))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash for the helper.
    }
    command.spawn().map(|_| ()).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "{}: not found; build the render helper with 'cargo build -p cabinetcraft-render'",
                helper.display()
            )
        } else {
            format!("{}: {e}", helper.display())
        }
    })
}

/// Helper arguments: everything after the project and the output path.
pub fn arguments(options: &RenderOptions) -> Vec<String> {
    let mut args = vec![
        "--width".to_string(),
        options.width.to_string(),
        "--height".to_string(),
        options.height.to_string(),
    ];
    if let Some((yaw, pitch)) = options.view {
        args.push("--view".into());
        args.push(format!("{yaw},{pitch}"));
    }
    if options.front {
        args.push("--front".into());
    }
    if options.detail {
        args.push("--detail".into());
    }
    if let Some(target) = options.target {
        args.push("--target".into());
        args.push(format!("{},{},{}", target[0], target[1], target[2]));
    }
    if let Some(zoom) = options.zoom {
        args.push("--zoom".into());
        args.push(zoom.to_string());
    }
    if let Some(supersample) = options.supersample {
        args.push("--ss".into());
        args.push(supersample.to_string());
    }
    // Opening is a fraction; the render document already validates it and the helper clamps too.
    let open_doors = options.open_doors.clamp(0.0, 1.0);
    if open_doors > 0.0 {
        args.push("--open-doors".into());
        args.push(open_doors.to_string());
    }
    let open_drawers = options.open_drawers.clamp(0.0, 1.0);
    if open_drawers > 0.0 {
        args.push("--open-drawers".into());
        args.push(open_drawers.to_string());
    }
    if options.projection == Projection::Orthographic {
        args.push("--orthographic".into());
    }
    if options.exposure.abs() > f32::EPSILON {
        args.push("--exposure".into());
        args.push(options.exposure.to_string());
    }
    if options.white_balance != 6500 {
        args.push("--white-balance".into());
        args.push(options.white_balance.to_string());
    }
    if options.safe_frame {
        args.push("--safe-frame".into());
    }
    if let Some(environment) = options
        .environment
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        args.push("--environment".into());
        args.push(environment.into());
    }
    if (options.environment_intensity - 1.0).abs() > f32::EPSILON {
        args.push("--environment-intensity".into());
        args.push(options.environment_intensity.clamp(0.0, 4.0).to_string());
    }
    if !options.shadows {
        args.push("--no-shadows".into());
    }
    if !options.ceiling {
        args.push("--no-ceiling".into());
    }
    args
}

/// Renders project to output with the given options.
pub fn run(project: &Path, output: &Path, options: &RenderOptions) -> Result<(), String> {
    let helper = helper();
    let mut command = Command::new(&helper);
    command
        .arg(project)
        .arg("-o")
        .arg(output)
        .args(arguments(options));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let at = args.iter().position(|a| a == flag)?;
        args.get(at + 1).map(String::as_str)
    }

    #[test]
    fn opening_reaches_the_helper_only_when_open() {
        let mut options = RenderOptions::default();
        let closed = arguments(&options);
        assert_eq!(after(&closed, "--open-doors"), None);
        assert_eq!(after(&closed, "--open-drawers"), None);
        options.open_doors = 0.75;
        options.open_drawers = 1.0;
        let open = arguments(&options);
        assert_eq!(after(&open, "--open-doors"), Some("0.75"));
        assert_eq!(after(&open, "--open-drawers"), Some("1"));
        // The helper receives a fraction even if an adapter passes a raw value.
        options.open_doors = 3.0;
        options.open_drawers = -1.0;
        let clamped = arguments(&options);
        assert_eq!(after(&clamped, "--open-doors"), Some("1"));
        assert_eq!(after(&clamped, "--open-drawers"), None);
    }

    #[test]
    fn tone_and_projection_reach_the_helper_only_when_set() {
        let mut options = RenderOptions::default();
        let plain = arguments(&options);
        assert_eq!(after(&plain, "--exposure"), None);
        assert_eq!(after(&plain, "--white-balance"), None);
        assert!(
            !plain
                .iter()
                .any(|a| a == "--safe-frame" || a == "--orthographic")
        );

        options.exposure = 1.25;
        options.white_balance = 3200;
        options.safe_frame = true;
        options.projection = Projection::Orthographic;
        let tuned = arguments(&options);
        assert_eq!(after(&tuned, "--exposure"), Some("1.25"));
        assert_eq!(after(&tuned, "--white-balance"), Some("3200"));
        assert!(tuned.iter().any(|a| a == "--safe-frame"));
        assert!(tuned.iter().any(|a| a == "--orthographic"));
    }

    #[test]
    fn viewer_arguments_preserve_source_and_optional_cleanup() {
        let plain = viewer_arguments(Path::new("project.cabprj"), false);
        assert_eq!(
            plain,
            vec![OsString::from("project.cabprj"), OsString::from("--viewer")]
        );
        let cleanup = viewer_arguments(Path::new("temp.cabprt"), true);
        assert_eq!(
            cleanup,
            vec![
                OsString::from("temp.cabprt"),
                OsString::from("--viewer"),
                OsString::from("--cleanup-source")
            ]
        );
    }

    #[test]
    fn an_environment_reaches_the_helper_only_when_set() {
        let mut options = RenderOptions::default();
        let plain = arguments(&options);
        assert_eq!(after(&plain, "--environment"), None);
        assert_eq!(after(&plain, "--environment-intensity"), None);

        options.environment = Some("/tmp/pano.png".into());
        options.environment_intensity = 3.0;
        let tuned = arguments(&options);
        assert_eq!(after(&tuned, "--environment"), Some("/tmp/pano.png"));
        assert_eq!(after(&tuned, "--environment-intensity"), Some("3"));
    }
}
