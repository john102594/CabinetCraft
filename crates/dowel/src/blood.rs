//! Bloodshot render sidecar: export the document as GLB (#7) and run an external path-tracing
//! worker for stills or videos. The worker contract is:
//!
//! ```text
//! <worker> still --scene <file.glb> --out <file.png> --width W --height H --view three_quarter|front [--open] [--samples N]
//! <worker> video --scene <file.glb> --out <file.mp4> --width W --height H --duration S --fps N --view ... --move orbit|turntable|crane|static [--open] [--samples N]
//! ```
//!
//! The worker writes a JSON summary on stdout (the last JSON object line is used) and the file at
//! --out. Configuration: CABINETCRAFT_BLOODSHOT or render.blood.command in settings.json.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Environment override pointing at a Bloodshot worker binary or wrapper script.
pub const ENV: &str = "CABINETCRAFT_BLOODSHOT";
/// Settings key (nested in settings.json: render → blood → command).
pub const SETTING: &str = "render.blood.command";

/// Camera preset accepted by the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloodView {
    ThreeQuarter,
    Front,
}

impl BloodView {
    pub fn as_str(self) -> &'static str {
        match self {
            BloodView::ThreeQuarter => "three_quarter",
            BloodView::Front => "front",
        }
    }

    pub fn parse(text: &str) -> Result<BloodView, String> {
        match text.trim() {
            "" | "three_quarter" | "three-quarter" => Ok(BloodView::ThreeQuarter),
            "front" => Ok(BloodView::Front),
            other => Err(format!(
                "unknown view “{other}”: use three_quarter or front"
            )),
        }
    }
}

/// Camera move for video renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloodMove {
    Orbit,
    Turntable,
    Crane,
    Static,
}

impl BloodMove {
    pub fn as_str(self) -> &'static str {
        match self {
            BloodMove::Orbit => "orbit",
            BloodMove::Turntable => "turntable",
            BloodMove::Crane => "crane",
            BloodMove::Static => "static",
        }
    }

    pub fn parse(text: &str) -> Result<BloodMove, String> {
        match text.trim() {
            "" | "orbit" => Ok(BloodMove::Orbit),
            "turntable" => Ok(BloodMove::Turntable),
            "crane" => Ok(BloodMove::Crane),
            "static" => Ok(BloodMove::Static),
            other => Err(format!(
                "unknown move “{other}”: use orbit, turntable, crane or static"
            )),
        }
    }
}

/// Video parameters of a Bloodshot render.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoOptions {
    pub duration: f64,
    pub fps: u32,
    pub movement: BloodMove,
}

impl Default for VideoOptions {
    fn default() -> Self {
        VideoOptions {
            duration: 5.0,
            fps: 30,
            movement: BloodMove::Orbit,
        }
    }
}

/// A Bloodshot render request (still when video is None, video otherwise).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub width: u32,
    pub height: u32,
    pub view: BloodView,
    pub open: bool,
    pub samples: Option<u32>,
    pub video: Option<VideoOptions>,
}

/// Defaults for a source path: a .cabredr contributes its size, camera view and opening state;
/// other inputs use 1600 × 1000, three-quarter, closed.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderDefaults {
    pub source: PathBuf,
    pub width: u32,
    pub height: u32,
    pub view: BloodView,
    pub open: bool,
}

impl RenderDefaults {
    pub fn from_source(source: &Path) -> Result<RenderDefaults, String> {
        let is_render_doc = source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(crate::design::RENDER_EXT));
        if !is_render_doc {
            return Ok(RenderDefaults {
                source: source.to_path_buf(),
                width: 1600,
                height: 1000,
                view: BloodView::ThreeQuarter,
                open: false,
            });
        }
        let text =
            std::fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let doc = crate::render_doc::RenderDoc::load(&text)?;
        if doc.source.trim().is_empty() {
            return Err(format!(
                "{}: the render document has no source (.cabprt or .cabprj)",
                source.display()
            ));
        }
        let raw = Path::new(&doc.source);
        let resolved = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            source
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join(raw)
        };
        Ok(RenderDefaults {
            source: resolved,
            width: doc.width,
            height: doc.height,
            view: view_from_camera(doc.camera.yaw, doc.camera.pitch),
            open: doc.open_doors > 0.0 || doc.open_drawers > 0.0,
        })
    }
}

/// Maps a render-document camera to the worker's two view presets: straight-on front when
/// yaw and pitch are within 10°, otherwise the three-quarter view.
pub fn view_from_camera(yaw: f64, pitch: f64) -> BloodView {
    let yaw = ((yaw + 180.0).rem_euclid(360.0)) - 180.0;
    if yaw.abs() <= 10.0 && pitch.abs() <= 10.0 {
        BloodView::Front
    } else {
        BloodView::ThreeQuarter
    }
}

impl RenderRequest {
    pub fn still(source: impl Into<PathBuf>, output: impl Into<PathBuf>) -> RenderRequest {
        RenderRequest {
            source: source.into(),
            output: output.into(),
            width: 1600,
            height: 1000,
            view: BloodView::ThreeQuarter,
            open: false,
            samples: None,
            video: None,
        }
    }

    pub fn is_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.width < 320 || self.height < 200 || self.width > 16384 || self.height > 16384 {
            return Err(format!(
                "render size {} × {} is outside 320 × 200 … 16384 × 16384",
                self.width, self.height
            ));
        }
        if let Some(0) = self.samples {
            return Err("samples must be at least 1".into());
        }
        if let Some(video) = &self.video {
            if !video.duration.is_finite() || video.duration <= 0.0 || video.duration > 3600.0 {
                return Err("video duration must be between 0 and 3600 seconds".into());
            }
            if video.fps == 0 || video.fps > 240 {
                return Err("video fps must be between 1 and 240".into());
            }
        }
        Ok(())
    }

    /// Worker arguments after the configured command tokens.
    pub fn worker_args(&self, scene: &Path, worker_output: &Path) -> Vec<String> {
        let mut args = Vec::new();
        if self.video.is_some() {
            args.push("video".into());
        } else {
            args.push("still".into());
        }
        args.push("--scene".into());
        args.push(scene.display().to_string());
        args.push("--out".into());
        args.push(worker_output.display().to_string());
        args.push("--width".into());
        args.push(self.width.to_string());
        args.push("--height".into());
        args.push(self.height.to_string());
        if let Some(video) = &self.video {
            args.push("--duration".into());
            args.push(format!("{}", video.duration));
            args.push("--fps".into());
            args.push(video.fps.to_string());
        }
        args.push("--view".into());
        args.push(self.view.as_str().into());
        if let Some(video) = &self.video {
            args.push("--move".into());
            args.push(video.movement.as_str().into());
        }
        if self.open {
            args.push("--open".into());
        }
        if let Some(samples) = self.samples {
            args.push("--samples".into());
            args.push(samples.to_string());
        }
        args
    }
}

/// Result of a successful Bloodshot render.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderResult {
    /// Final output file(s) copied to the requested destination.
    pub files: Vec<PathBuf>,
    pub renderer: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    /// Parsed JSON summary printed by the worker.
    pub summary: Value,
}

impl RenderResult {
    /// Metadata for adapters: path, files, renderer, dimensions and duration.
    pub fn metadata(&self) -> Value {
        json!({
            "path": self.files.first().map(|p| p.display().to_string()),
            "files": self.files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "renderer": self.renderer,
            "width": self.width,
            "height": self.height,
            "duration_ms": self.duration_ms
        })
    }
}

/// Resolves the worker command from the environment override or settings.json, then renders.
pub fn render(request: &RenderRequest) -> Result<RenderResult, String> {
    let command = configured_command()?;
    render_with_command(request, &command, None)
}

/// Like render, cancelling the worker process when cancel becomes true.
pub fn render_cancellable(
    request: &RenderRequest,
    cancel: &AtomicBool,
) -> Result<RenderResult, String> {
    let command = configured_command()?;
    render_with_command(request, &command, Some(cancel))
}

/// Configured worker command tokens: CABINETCRAFT_BLOODSHOT first, then
/// render.blood.command in settings.json (also accepts the flat dotted key).
pub fn configured_command() -> Result<Vec<String>, String> {
    let env = std::env::var(ENV).ok();
    let settings = crate::config::dir()
        .and_then(|dir| std::fs::read_to_string(dir.join("settings.json")).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    resolve_command(env.as_deref(), settings.as_ref())
}

/// Pure command resolution used by configured_command and tests.
pub fn resolve_command(env: Option<&str>, settings: Option<&Value>) -> Result<Vec<String>, String> {
    if let Some(text) = env.map(str::trim).filter(|text| !text.is_empty()) {
        return parse_command(text);
    }
    if let Some(settings) = settings {
        let raw = settings
            .pointer("/render/blood/command")
            .or_else(|| settings.get(SETTING))
            .or_else(|| settings.pointer("/render/blood"));
        if let Some(raw) = raw {
            if let Some(text) = raw.as_str().map(str::trim).filter(|text| !text.is_empty()) {
                return parse_command(text);
            }
            if let Some(list) = raw.as_array() {
                let tokens: Vec<String> = list
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                if !tokens.is_empty() {
                    return Ok(tokens);
                }
            }
        }
    }
    Err(format!(
        "Bloodshot worker is not configured: set the {ENV} environment variable or {SETTING} in settings.json"
    ))
}

fn parse_command(text: &str) -> Result<Vec<String>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!(
            "Bloodshot worker is not configured: set the {ENV} environment variable or {SETTING} in settings.json"
        ));
    }
    // A path with spaces can be given unquoted when the whole string is an existing file.
    if Path::new(text).is_file() {
        return Ok(vec![text.to_string()]);
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in text.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                '\\' => escaped = true,
                c if c.is_whitespace() => {
                    if !cur.is_empty() {
                        tokens.push(std::mem::take(&mut cur));
                    }
                }
                _ => cur.push(c),
            },
        }
    }
    if quote.is_some() || escaped {
        return Err(format!(
            "invalid Bloodshot command “{text}”: unterminated quote"
        ));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err(format!(
            "Bloodshot worker is not configured: set the {ENV} environment variable or {SETTING} in settings.json"
        ));
    }
    Ok(tokens)
}

/// Renders with an explicit worker command (tests, wrappers). The scratch folder is removed on
/// success, failure and cancellation.
pub fn render_with_command(
    request: &RenderRequest,
    command: &[String],
    cancel: Option<&AtomicBool>,
) -> Result<RenderResult, String> {
    request.validate()?;
    if command.is_empty() || command[0].trim().is_empty() {
        return Err("Bloodshot worker command is empty".into());
    }
    if !request.source.is_file() {
        return Err(format!("source not found: {}", request.source.display()));
    }
    if request
        .source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(crate::design::RENDER_EXT))
    {
        return Err(format!(
            "{}: pass the render document's source or use RenderDefaults::from_source",
            request.source.display()
        ));
    }
    let scratch = Scratch::new()?;
    let job = crate::job::Job::open(&request.source)
        .map_err(|e| format!("{}: {e}", request.source.display()))?;
    let mut scene = crate::scene_export::Scene::from_job(&job)?;
    crate::scene_export::resolve_asset_paths(&mut scene, request.source.parent());
    let scene_path = scratch.path.join("scene.glb");
    crate::gltf::save_glb(&scene_path, &scene)?;
    let ext = if request.video.is_some() {
        "mp4"
    } else {
        "png"
    };
    let temp_output = scratch.path.join(format!("result.{ext}"));
    let args = request.worker_args(&scene_path, &temp_output);
    let started = Instant::now();
    let output = run_worker(command, &args, cancel)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = summarize(stderr.trim());
        return Err(if message.is_empty() {
            format!("Bloodshot worker exited with {}", output.status)
        } else {
            format!("Bloodshot worker exited with {}: {message}", output.status)
        });
    }
    let summary = parse_summary(&output.stdout)?;
    let bytes = std::fs::read(&temp_output).map_err(|e| {
        format!(
            "Bloodshot worker did not write {}: {e}",
            temp_output.display()
        )
    })?;
    if bytes.is_empty() {
        return Err(format!(
            "Bloodshot worker wrote an empty {}",
            temp_output.display()
        ));
    }
    if let Some(parent) = request.output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    crate::write(&request.output, &bytes)
        .map_err(|e| format!("{}: {e}", request.output.display()))?;
    let elapsed = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    let renderer = summary
        .get("renderer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("bloodshot")
        .to_string();
    let width = summary
        .get("width")
        .and_then(number_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(request.width);
    let height = summary
        .get("height")
        .and_then(number_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(request.height);
    let duration_ms = summary
        .get("duration_ms")
        .and_then(number_u64)
        .unwrap_or(elapsed);
    Ok(RenderResult {
        files: vec![request.output.clone()],
        renderer,
        width,
        height,
        duration_ms,
        summary,
    })
}

struct WorkerOutput {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run_worker(
    command: &[String],
    args: &[String],
    cancel: Option<&AtomicBool>,
) -> Result<WorkerOutput, String> {
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "Bloodshot worker “{}” was not found: set {ENV} or {SETTING} in settings.json to a worker command",
                command[0]
            )
        } else {
            format!("could not start Bloodshot worker “{}”: {e}", command[0])
        }
    })?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || read_all(stdout));
    let err_thread = std::thread::spawn(move || read_all(stderr));
    let mut cancelled = false;
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                status = Some(s);
                break;
            }
            Ok(None) => {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    let _ = child.kill();
                    let _ = child.wait();
                    cancelled = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("waiting for Bloodshot worker: {e}"));
            }
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if cancelled {
        return Err("Bloodshot render cancelled".into());
    }
    let status = status.ok_or_else(|| "Bloodshot worker ended without a status".to_string())?;
    Ok(WorkerOutput {
        status,
        stdout,
        stderr,
    })
}

fn read_all<R: Read>(stream: Option<R>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut stream) = stream {
        let _ = stream.read_to_end(&mut buf);
    }
    buf
}

fn parse_summary(stdout: &[u8]) -> Result<Value, String> {
    let text = String::from_utf8_lossy(stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Bloodshot worker returned an empty JSON summary".into());
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && value.is_object()
    {
        return Ok(value);
    }
    for line in text.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(line)
            && value.is_object()
        {
            return Ok(value);
        }
    }
    Err(format!(
        "Bloodshot worker returned an invalid JSON summary: {}",
        summarize(trimmed)
    ))
}

fn number_u64(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n.round() as u64)
}

fn summarize(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 2000 {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(2000).collect::<String>())
    }
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Result<Scratch, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-blood-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch { path: dir })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_doc::RenderDoc;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-blood-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_part(dir: &Path) -> PathBuf {
        let mut s = crate::design::Session::new(crate::design::Project::new("Base"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1}),
        )
        .unwrap();
        let path = dir.join("base.cabprt");
        crate::write(&path, s.project.save()).unwrap();
        path
    }

    #[cfg(unix)]
    fn stub(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("stub-blood.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[cfg(unix)]
    fn success_stub(dir: &Path, log: &Path, scene_copy: &Path) -> PathBuf {
        stub(
            dir,
            &format!(
                "printf '%s\\n' \"$@\" > '{}'
SCENE=''
OUT=''
while [ $# -gt 0 ]; do
  case \"$1\" in
    --scene) SCENE=\"$2\"; shift 2 ;;
    --out) OUT=\"$2\"; shift 2 ;;
    *) shift ;;
  esac
done
cp \"$SCENE\" '{}'
echo 'worker log line'
printf '{{\"renderer\":\"bloodshot-stub\",\"width\":640,\"height\":480,\"duration_ms\":321}}\\n'
printf 'rendered bytes' > \"$OUT\"
",
                log.display(),
                scene_copy.display()
            ),
        )
    }

    #[test]
    fn command_resolution_prefers_env_and_reads_settings() {
        let err = resolve_command(None, None).unwrap_err();
        assert!(err.contains(ENV) && err.contains(SETTING), "{err}");
        let nested = json!({"render": {"blood": {"command": "/opt/blood --gpu"}}});
        assert_eq!(
            resolve_command(None, Some(&nested)).unwrap(),
            ["/opt/blood", "--gpu"]
        );
        let flat = json!({"render.blood.command": "\"/path with space/blood\" --x"});
        assert_eq!(
            resolve_command(None, Some(&flat)).unwrap(),
            ["/path with space/blood", "--x"]
        );
        assert_eq!(
            resolve_command(Some("env-worker --flag"), Some(&nested)).unwrap(),
            ["env-worker", "--flag"]
        );
        let list = json!({"render": {"blood": {"command": ["/opt/blood", "--gpu"]}}});
        assert_eq!(
            resolve_command(None, Some(&list)).unwrap(),
            ["/opt/blood", "--gpu"]
        );
    }

    #[test]
    fn render_doc_supplies_size_camera_and_open_state() {
        let dir = scratch("defaults");
        let doc_path = dir.join("studio.cabredr");
        let mut doc = RenderDoc::new("Studio", "base.cabprt");
        doc.width = 1280;
        doc.height = 720;
        doc.camera.yaw = 0.0;
        doc.camera.pitch = 0.0;
        doc.open_doors = 1.0;
        crate::write(&doc_path, doc.save()).unwrap();
        let defaults = RenderDefaults::from_source(&doc_path).unwrap();
        assert_eq!(defaults.source, dir.join("base.cabprt"));
        assert_eq!((defaults.width, defaults.height), (1280, 720));
        assert_eq!(defaults.view, BloodView::Front);
        assert!(defaults.open);
        let part = sample_part(&dir);
        let plain = RenderDefaults::from_source(&part).unwrap();
        assert_eq!((plain.width, plain.height), (1600, 1000));
        assert_eq!(plain.view, BloodView::ThreeQuarter);
        assert!(!plain.open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn worker_args_match_the_documented_contract() {
        let mut request = RenderRequest::still("/tmp/a.cabprt", "/tmp/a.png");
        request.width = 800;
        request.height = 500;
        request.view = BloodView::Front;
        request.open = true;
        request.samples = Some(64);
        let args = request.worker_args(Path::new("/tmp/scene.glb"), Path::new("/tmp/out.png"));
        assert_eq!(
            args,
            [
                "still",
                "--scene",
                "/tmp/scene.glb",
                "--out",
                "/tmp/out.png",
                "--width",
                "800",
                "--height",
                "500",
                "--view",
                "front",
                "--open",
                "--samples",
                "64"
            ]
        );
        let video = RenderRequest {
            video: Some(VideoOptions {
                duration: 3.5,
                fps: 24,
                movement: BloodMove::Crane,
            }),
            ..RenderRequest::still("/tmp/a.cabprj", "/tmp/a.mp4")
        };
        let args = video.worker_args(Path::new("/tmp/scene.glb"), Path::new("/tmp/out.mp4"));
        assert_eq!(args[0], "video");
        for pair in [
            ("--duration", "3.5"),
            ("--fps", "24"),
            ("--view", "three_quarter"),
            ("--move", "crane"),
        ] {
            let i = args.iter().position(|a| a == pair.0).expect(pair.0);
            assert_eq!(args[i + 1], pair.1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn still_render_exports_glb_runs_worker_copies_output_and_cleans_scratch() {
        let dir = scratch("still");
        let part = sample_part(&dir);
        let log = dir.join("args.log");
        let copy = dir.join("worker.glb");
        let worker = success_stub(&dir, &log, &copy);
        let out = dir.join("out").join("render.png");
        let request = RenderRequest {
            samples: Some(32),
            ..RenderRequest::still(&part, &out)
        };
        let result = render_with_command(&request, &[worker.display().to_string()], None).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"rendered bytes");
        assert_eq!(result.renderer, "bloodshot-stub");
        assert_eq!((result.width, result.height), (640, 480));
        assert_eq!(result.duration_ms, 321);
        assert_eq!(result.files, vec![out.clone()]);
        // The worker received the GLB exported by #7, with embedded data and textures.
        let glb = std::fs::read(&copy).unwrap();
        assert_eq!(&glb[..4], b"glTF");
        let args = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(args[0], "still");
        let scene = args[args.iter().position(|a| *a == "--scene").unwrap() + 1];
        assert!(scene.ends_with("scene.glb"));
        assert_eq!(&glb[..4], b"glTF", "the worker received a GLB scene");
        assert_eq!(
            args[args.iter().position(|a| *a == "--width").unwrap() + 1],
            "1600"
        );
        assert_eq!(
            args[args.iter().position(|a| *a == "--height").unwrap() + 1],
            "1000"
        );
        assert_eq!(
            args[args.iter().position(|a| *a == "--view").unwrap() + 1],
            "three_quarter"
        );
        assert_eq!(
            args[args.iter().position(|a| *a == "--samples").unwrap() + 1],
            "32"
        );
        assert!(!args.contains(&"--open"));
        // Scratch is removed after success.
        let scratch_dir = Path::new(scene).parent().unwrap();
        assert!(
            !scratch_dir.exists(),
            "{} still exists",
            scratch_dir.display()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn video_render_passes_its_arguments_and_reports_metadata() {
        let dir = scratch("video");
        let part = sample_part(&dir);
        let log = dir.join("args.log");
        let copy = dir.join("worker.glb");
        let worker = success_stub(&dir, &log, &copy);
        let out = dir.join("film.mp4");
        let request = RenderRequest {
            width: 800,
            height: 450,
            open: true,
            samples: Some(16),
            video: Some(VideoOptions {
                duration: 4.5,
                fps: 24,
                movement: BloodMove::Turntable,
            }),
            ..RenderRequest::still(&part, &out)
        };
        let result = render_with_command(&request, &[worker.display().to_string()], None).unwrap();
        assert_eq!(result.files, vec![out.clone()]);
        assert_eq!(std::fs::read(&out).unwrap(), b"rendered bytes");
        let meta = result.metadata();
        assert_eq!(meta["renderer"], "bloodshot-stub");
        assert_eq!(meta["width"], 640);
        assert_eq!(meta["height"], 480);
        assert_eq!(meta["duration_ms"], 321);
        assert_eq!(meta["path"], out.display().to_string());
        let args = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(args[0], "video");
        for (flag, value) in [
            ("--duration", "4.5"),
            ("--fps", "24"),
            ("--move", "turntable"),
            ("--width", "800"),
            ("--height", "450"),
        ] {
            let i = args.iter().position(|a| *a == flag).unwrap();
            assert_eq!(args[i + 1], value);
        }
        assert!(args.contains(&"--open"));
        assert!(args.contains(&"--samples"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn worker_failure_reports_stderr_and_cleans_scratch() {
        let dir = scratch("failure");
        let part = sample_part(&dir);
        let log = dir.join("args.log");
        let worker = stub(
            &dir,
            &format!(
                "printf '%s\\n' \"$@\" > '{}'
echo 'boom details' >&2
exit 7",
                log.display()
            ),
        );
        let out = dir.join("fail.png");
        let request = RenderRequest::still(&part, &out);
        let err = render_with_command(&request, &[worker.display().to_string()], None).unwrap_err();
        assert!(err.contains("boom details"), "{err}");
        assert!(err.contains("7"), "{err}");
        assert!(!out.exists());
        let args = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        let scene = args[args.iter().position(|a| *a == "--scene").unwrap() + 1];
        assert!(!Path::new(scene).parent().unwrap().exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_stops_the_worker_and_cleans_scratch() {
        let dir = scratch("cancel");
        let part = sample_part(&dir);
        let log = dir.join("args.log");
        let worker = stub(
            &dir,
            &format!(
                "printf '%s\\n' \"$@\" > '{}'
while :; do :; done",
                log.display()
            ),
        );
        let out = dir.join("cancel.png");
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            flag.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let err = render_with_command(
            &RenderRequest::still(&part, &out),
            &[worker.display().to_string()],
            Some(&cancel),
        )
        .unwrap_err();
        assert!(err.contains("cancelled"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(!out.exists());
        let args = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        let scene = args[args.iter().position(|a| *a == "--scene").unwrap() + 1];
        assert!(!Path::new(scene).parent().unwrap().exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn invalid_summary_and_missing_output_are_reported() {
        let dir = scratch("summary");
        let part = sample_part(&dir);
        let worker = stub(
            &dir,
            "OUT=''
while [ $# -gt 0 ]; do case \"$1\" in --out) OUT=\"$2\"; shift 2;; *) shift;; esac; done
echo 'not json'
printf x > \"$OUT\"",
        );
        let out = dir.join("out.png");
        let err = render_with_command(
            &RenderRequest::still(&part, &out),
            &[worker.display().to_string()],
            None,
        )
        .unwrap_err();
        assert!(err.contains("JSON summary"), "{err}");
        assert!(!out.exists());

        let missing = stub(&dir, "echo '{\"renderer\":\"x\"}'");
        let err = render_with_command(
            &RenderRequest::still(&part, &out),
            &[missing.display().to_string()],
            None,
        )
        .unwrap_err();
        assert!(err.contains("did not write"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
