//! Blender Cycles render sidecar: export the document as GLB (#7) and run the installed Blender in
//! background mode with an embedded Python scene builder. The script adds bevels, keeps the
//! CabinetCraft material colours/textures, stages a room, renders with Cycles (OptiX/CUDA/CPU) and
//! writes PNG stills or H.264 MP4 videos. Configuration: `CABINETCRAFT_BLENDER` or
//! `render.blender.command` in settings.json; without configuration a Blender executable is
//! auto-detected from PATH and the usual install locations.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Environment override pointing at the Blender executable (optional arguments allowed).
pub const ENV: &str = "CABINETCRAFT_BLENDER";
/// Settings key (nested in settings.json: render → blender → command).
pub const SETTING: &str = "render.blender.command";
/// Embedded Blender Python worker script.
pub const SCRIPT: &str = include_str!("../assets/blender/render_cabinetcraft.py");

/// Draft still preset: quick preview inside CabinetCraft.
pub const DRAFT_WIDTH: u32 = 800;
pub const DRAFT_HEIGHT: u32 = 500;
pub const DRAFT_SAMPLES: u32 = 32;
/// Final still preset.
pub const FINAL_SAMPLES: u32 = 128;
/// Draft/final video presets (short orbit around the design).
pub const DRAFT_VIDEO_WIDTH: u32 = 640;
pub const DRAFT_VIDEO_HEIGHT: u32 = 400;
pub const DRAFT_VIDEO_SAMPLES: u32 = 24;
pub const FINAL_VIDEO_WIDTH: u32 = 1280;
pub const FINAL_VIDEO_HEIGHT: u32 = 720;
pub const FINAL_VIDEO_SAMPLES: u32 = 64;
pub const VIDEO_DURATION: f64 = 4.0;
pub const VIDEO_FPS: u32 = 24;

/// Camera preset accepted by the Blender worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlenderView {
    ThreeQuarter,
    Front,
    Detail,
}

impl BlenderView {
    pub fn as_str(self) -> &'static str {
        match self {
            BlenderView::ThreeQuarter => "three_quarter",
            BlenderView::Front => "front",
            BlenderView::Detail => "detail",
        }
    }

    pub fn parse(text: &str) -> Result<BlenderView, String> {
        match text.trim() {
            "" | "three_quarter" | "three-quarter" => Ok(BlenderView::ThreeQuarter),
            "front" => Ok(BlenderView::Front),
            "detail" => Ok(BlenderView::Detail),
            other => Err(format!(
                "unknown view “{other}”: use three_quarter, front or detail"
            )),
        }
    }
}

/// Room/staging mode of the Blender scene builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlenderStaging {
    Auto,
    Room,
    Kitchen,
    None,
}

impl BlenderStaging {
    pub fn as_str(self) -> &'static str {
        match self {
            BlenderStaging::Auto => "auto",
            BlenderStaging::Room => "room",
            BlenderStaging::Kitchen => "kitchen",
            BlenderStaging::None => "none",
        }
    }

    pub fn parse(text: &str) -> Result<BlenderStaging, String> {
        match text.trim() {
            "" | "auto" => Ok(BlenderStaging::Auto),
            "room" => Ok(BlenderStaging::Room),
            "kitchen" => Ok(BlenderStaging::Kitchen),
            "none" => Ok(BlenderStaging::None),
            other => Err(format!(
                "unknown staging “{other}”: use auto, room, kitchen or none"
            )),
        }
    }
}

/// Video parameters of a Blender render (reuses the Bloodshot video request shape).
pub type VideoOptions = crate::blood::VideoOptions;
pub type Move = crate::blood::BloodMove;

/// A Blender render request (still when video is None, video otherwise).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub width: u32,
    pub height: u32,
    pub view: BlenderView,
    pub open: bool,
    pub samples: Option<u32>,
    pub staging: Option<BlenderStaging>,
    pub video: Option<VideoOptions>,
}

/// Defaults for a source path: a .cabredr contributes its size, camera view and opening state;
/// other inputs use 1600 × 1000, three-quarter, closed.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderDefaults {
    pub source: PathBuf,
    pub width: u32,
    pub height: u32,
    pub view: BlenderView,
    pub open: bool,
}

impl RenderDefaults {
    pub fn from_source(source: &Path) -> Result<RenderDefaults, String> {
        let defaults = crate::blood::RenderDefaults::from_source(source)?;
        let view = match defaults.view {
            crate::blood::BloodView::Front => BlenderView::Front,
            crate::blood::BloodView::ThreeQuarter => BlenderView::ThreeQuarter,
        };
        Ok(RenderDefaults {
            source: defaults.source,
            width: defaults.width,
            height: defaults.height,
            view,
            open: defaults.open,
        })
    }
}

impl RenderRequest {
    pub fn still(source: impl Into<PathBuf>, output: impl Into<PathBuf>) -> RenderRequest {
        RenderRequest {
            source: source.into(),
            output: output.into(),
            width: 1600,
            height: 1000,
            view: BlenderView::ThreeQuarter,
            open: false,
            samples: None,
            staging: None,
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
        if !self.width.is_multiple_of(2) || !self.height.is_multiple_of(2) {
            return Err(format!(
                "render size {} × {} must use even pixel dimensions",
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

    /// Arguments passed to the embedded Python script after `--`.
    pub fn script_args(&self, scene: &Path, output: &Path, poster: Option<&Path>) -> Vec<String> {
        let mut args = Vec::new();
        args.push(
            if self.video.is_some() {
                "video"
            } else {
                "still"
            }
            .into(),
        );
        args.push("--scene".into());
        args.push(scene.display().to_string());
        args.push("--out".into());
        args.push(output.display().to_string());
        args.push("--width".into());
        args.push(self.width.to_string());
        args.push("--height".into());
        args.push(self.height.to_string());
        args.push("--view".into());
        args.push(self.view.as_str().into());
        if let Some(video) = &self.video {
            args.push("--duration".into());
            args.push(format!("{}", video.duration));
            args.push("--fps".into());
            args.push(video.fps.to_string());
            args.push("--move".into());
            args.push(video.movement.as_str().into());
        }
        if let Some(staging) = self.staging {
            args.push("--staging".into());
            args.push(staging.as_str().into());
        }
        if self.open {
            args.push("--open".into());
        }
        if let Some(samples) = self.samples {
            args.push("--samples".into());
            args.push(samples.to_string());
        }
        if let Some(poster) = poster {
            args.push("--poster".into());
            args.push(poster.display().to_string());
        }
        args
    }
}

/// Result of a successful Blender render.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderResult {
    /// Final output file(s) copied to the requested destination (video + optional poster PNG).
    pub files: Vec<PathBuf>,
    pub renderer: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    /// Parsed JSON summary printed by the worker script.
    pub summary: Value,
}

impl RenderResult {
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

/// Resolves the Blender command and renders.
pub fn render(request: &RenderRequest) -> Result<RenderResult, String> {
    let command = configured_command()?;
    render_with_command(request, &command, None)
}

/// Like render, cancelling the Blender process when cancel becomes true.
pub fn render_cancellable(
    request: &RenderRequest,
    cancel: &AtomicBool,
) -> Result<RenderResult, String> {
    let command = configured_command()?;
    render_with_command(request, &command, Some(cancel))
}

/// Explicitly configured command tokens: environment first, then settings.json
/// (`render.blender.command`, also accepts the flat dotted key).
pub fn resolve_command(env: Option<&str>, settings: Option<&Value>) -> Result<Vec<String>, String> {
    if let Some(text) = env.map(str::trim).filter(|text| !text.is_empty()) {
        return parse_command(text);
    }
    if let Some(settings) = settings {
        let raw = settings
            .pointer("/render/blender/command")
            .or_else(|| settings.get(SETTING))
            .or_else(|| settings.pointer("/render/blender"));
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
    Err(missing_error())
}

fn missing_error() -> String {
    format!(
        "Blender is not configured or was not found: install Blender 4.2+ from https://www.blender.org/download/ or set {ENV} or {SETTING} in settings.json to the Blender executable"
    )
}

/// Configured Blender command, auto-detecting a standard installation when nothing is configured.
pub fn configured_command() -> Result<Vec<String>, String> {
    let env = std::env::var(ENV).ok();
    let settings = crate::config::dir()
        .and_then(|dir| std::fs::read_to_string(dir.join("settings.json")).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if let Ok(tokens) = resolve_command(env.as_deref(), settings.as_ref()) {
        return Ok(tokens);
    }
    if let Some(tokens) = detect_blender() {
        return Ok(tokens);
    }
    Err(missing_error())
}

/// Finds a Blender executable on PATH or in the usual install locations.
pub fn detect_blender() -> Option<Vec<String>> {
    if let Some(path) = find_on_path(if cfg!(windows) {
        "blender.exe"
    } else {
        "blender"
    }) {
        return Some(vec![path]);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Ok(root) = std::env::var("ProgramFiles") {
            let base = Path::new(&root).join("Blender Foundation");
            if let Ok(entries) = std::fs::read_dir(&base) {
                for entry in entries.flatten() {
                    let p = entry.path().join("blender.exe");
                    if p.is_file() {
                        candidates.push(p);
                    }
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from(
            "/Applications/Blender.app/Contents/MacOS/Blender",
        ));
    } else {
        for p in [
            "/snap/bin/blender",
            "/usr/bin/blender",
            "/usr/local/bin/blender",
            "/var/lib/flatpak/exports/bin/org.blender.Blender",
            "/usr/local/opt/blender/bin/blender",
        ] {
            candidates.push(PathBuf::from(p));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| vec![p.display().to_string()])
}

fn find_on_path(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.display().to_string());
        }
    }
    None
}

fn parse_command(text: &str) -> Result<Vec<String>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(missing_error());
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
            "invalid Blender command “{text}”: unterminated quote"
        ));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err(missing_error());
    }
    Ok(tokens)
}

/// Applies the open-front pose to the export scene. Instances without hinge models (a lift-up
/// or fixed front) stay closed instead of swinging about a guessed edge.
fn open_scene(scene: &mut crate::scene_export::Scene, job: &crate::job::Job) {
    use crate::scene_export::NodeKind;
    if let Some(assembly) = &job.assembly {
        let hinge = crate::i18n::bazis("library.hinge");
        for node in &mut scene.nodes {
            if node.kind != NodeKind::Instance {
                continue;
            }
            let Some(instance) = assembly.instances.iter().find(|i| i.id == node.id) else {
                continue;
            };
            let Ok(resolved) = instance.resolved() else {
                continue;
            };
            let has_hinges = crate::design::furniture(&resolved)
                .iter()
                .any(|(f, _)| f.kind == hinge);
            if has_hinges {
                crate::design::motion::apply_opening(&mut node.parts, &resolved, 1.0, 1.0);
            }
        }
    } else if let Some(project) = &job.project {
        for node in &mut scene.nodes {
            if node.kind == NodeKind::Part {
                crate::design::motion::apply_opening(&mut node.parts, project, 1.0, 1.0);
            }
        }
    }
}

/// Renders with an explicit Blender command (tests, wrappers). The scratch folder is removed on
/// success, failure and cancellation.
pub fn render_with_command(
    request: &RenderRequest,
    command: &[String],
    cancel: Option<&AtomicBool>,
) -> Result<RenderResult, String> {
    request.validate()?;
    if command.is_empty() || command[0].trim().is_empty() {
        return Err("Blender command is empty".into());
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
    let script_path = scratch.path.join("render_cabinetcraft.py");
    std::fs::write(&script_path, SCRIPT).map_err(|e| format!("{}: {e}", script_path.display()))?;
    let job = crate::job::Job::open(&request.source)
        .map_err(|e| format!("{}: {e}", request.source.display()))?;
    let mut scene = crate::scene_export::Scene::from_job(&job)?;
    crate::scene_export::resolve_asset_paths(&mut scene, request.source.parent());
    if request.open {
        open_scene(&mut scene, &job);
    }
    let scene_path = scratch.path.join("scene.glb");
    crate::gltf::save_glb(&scene_path, &scene)?;
    let ext = if request.video.is_some() {
        "mp4"
    } else {
        "png"
    };
    let temp_output = scratch.path.join(format!("result.{ext}"));
    let poster_scratch = request
        .video
        .as_ref()
        .map(|_| scratch.path.join("poster.png"));
    let args = request.script_args(&scene_path, &temp_output, poster_scratch.as_deref());
    let mut invocation: Vec<String> = command.to_vec();
    invocation.push("--background".into());
    invocation.push("--factory-startup".into());
    invocation.push("--python".into());
    invocation.push(script_path.display().to_string());
    invocation.push("--".into());
    invocation.extend(args);
    let started = Instant::now();
    let output = run_blender(&invocation, cancel)?;
    if !output.status.success() {
        let message = summarize_error(&output.stderr, &output.stdout);
        return Err(if message.is_empty() {
            format!("Blender exited with {}", output.status)
        } else {
            format!("Blender exited with {}: {message}", output.status)
        });
    }
    let summary = parse_summary(&output.stdout)?;
    let bytes = std::fs::read(&temp_output)
        .map_err(|e| format!("Blender did not write {}: {e}", temp_output.display()))?;
    if bytes.is_empty() {
        return Err(format!("Blender wrote an empty {}", temp_output.display()));
    }
    if let Some(parent) = request.output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    crate::write(&request.output, &bytes)
        .map_err(|e| format!("{}: {e}", request.output.display()))?;
    let mut files = vec![request.output.clone()];
    if let Some(poster) = &poster_scratch
        && poster.is_file()
    {
        let mut poster_final = request.output.clone();
        poster_final.set_extension("png");
        if let Ok(poster_bytes) = std::fs::read(poster)
            && !poster_bytes.is_empty()
            && crate::write(&poster_final, poster_bytes).is_ok()
        {
            files.push(poster_final);
        }
    }
    let elapsed = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    let renderer = summary
        .get("renderer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("blender-cycles")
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
        files,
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

fn run_blender(command: &[String], cancel: Option<&AtomicBool>) -> Result<WorkerOutput, String> {
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..])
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
                "Blender executable “{}” was not found: install Blender or set {ENV} or {SETTING} in settings.json",
                command[0]
            )
        } else {
            format!("could not start Blender “{}”: {e}", command[0])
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
                return Err(format!("waiting for Blender: {e}"));
            }
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if cancelled {
        return Err("Blender render cancelled".into());
    }
    let status = status.ok_or_else(|| "Blender ended without a status".to_string())?;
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
    for line in text.lines().rev() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(line)
            && value.is_object()
        {
            return Ok(value);
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Blender returned an empty JSON summary".into());
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && value.is_object()
    {
        return Ok(value);
    }
    Err(format!(
        "Blender returned an invalid JSON summary: {}",
        summarize(trimmed)
    ))
}

fn summarize_error(stderr: &[u8], stdout: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr);
    let text = if err.trim().is_empty() {
        let out = String::from_utf8_lossy(stdout);
        let lines: Vec<&str> = out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(12)
            .collect();
        lines.into_iter().rev().collect::<Vec<_>>().join("\n")
    } else {
        let lines: Vec<&str> = err
            .lines()
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(12)
            .collect();
        lines.into_iter().rev().collect::<Vec<_>>().join("\n")
    };
    summarize(&text)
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
            "cabinetcraft-blender-{}-{nanos}-{}",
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

    #[test]
    fn command_resolution_prefers_env_and_reads_settings() {
        let err = resolve_command(None, None).unwrap_err();
        assert!(err.contains(ENV) && err.contains(SETTING), "{err}");
        let nested =
            json!({"render": {"blender": {"command": "/opt/blender/blender --factory-startup"}}});
        assert_eq!(
            resolve_command(None, Some(&nested)).unwrap(),
            ["/opt/blender/blender", "--factory-startup"]
        );
        let flat = json!({"render.blender.command": "\"/path with space/blender\" --x"});
        assert_eq!(
            resolve_command(None, Some(&flat)).unwrap(),
            ["/path with space/blender", "--x"]
        );
        assert_eq!(
            resolve_command(Some("env-blender --flag"), Some(&nested)).unwrap(),
            ["env-blender", "--flag"]
        );
        let list = json!({"render": {"blender": {"command": ["/opt/blender", "--gpu"]}}});
        assert_eq!(
            resolve_command(None, Some(&list)).unwrap(),
            ["/opt/blender", "--gpu"]
        );
        assert!(resolve_command(Some("\"unterminated"), None).is_err());
    }

    #[test]
    fn views_and_staging_parse_roundtrip() {
        for view in [
            BlenderView::ThreeQuarter,
            BlenderView::Front,
            BlenderView::Detail,
        ] {
            assert_eq!(BlenderView::parse(view.as_str()).unwrap(), view);
        }
        assert!(BlenderView::parse("side").is_err());
        for mode in [
            BlenderStaging::Auto,
            BlenderStaging::Room,
            BlenderStaging::Kitchen,
            BlenderStaging::None,
        ] {
            assert_eq!(BlenderStaging::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(BlenderStaging::parse("moon").is_err());
    }

    #[test]
    fn script_args_cover_still_video_and_presets() {
        let scene = Path::new("/tmp/scene.glb");
        let out = Path::new("/tmp/out.png");
        let mut request = RenderRequest::still("/tmp/base.cabprt", out);
        request.width = 800;
        request.height = 500;
        request.view = BlenderView::Detail;
        request.samples = Some(32);
        request.staging = Some(BlenderStaging::Kitchen);
        let args = request.script_args(scene, out, None);
        assert_eq!(args[0], "still");
        assert_eq!(
            args[args.iter().position(|a| a == "--view").unwrap() + 1],
            "detail"
        );
        assert_eq!(
            args[args.iter().position(|a| a == "--samples").unwrap() + 1],
            "32"
        );
        assert_eq!(
            args[args.iter().position(|a| a == "--staging").unwrap() + 1],
            "kitchen"
        );
        assert!(!args.contains(&"--poster".into()));

        let video = Path::new("/tmp/out.mp4");
        let poster = Path::new("/tmp/poster.png");
        request.output = video.to_path_buf();
        request.video = Some(VideoOptions {
            duration: 4.0,
            fps: 24,
            movement: Move::Orbit,
        });
        request.open = true;
        let args = request.script_args(scene, video, Some(poster));
        assert_eq!(args[0], "video");
        assert_eq!(
            args[args.iter().position(|a| a == "--duration").unwrap() + 1],
            "4"
        );
        assert_eq!(
            args[args.iter().position(|a| a == "--fps").unwrap() + 1],
            "24"
        );
        assert_eq!(
            args[args.iter().position(|a| a == "--move").unwrap() + 1],
            "orbit"
        );
        assert_eq!(
            args[args.iter().position(|a| a == "--poster").unwrap() + 1],
            "/tmp/poster.png"
        );
        assert!(args.contains(&"--open".into()));
    }

    #[test]
    fn validation_rejects_bad_sizes_and_video_options() {
        let mut request = RenderRequest::still("/tmp/a.cabprt", "/tmp/a.png");
        request.width = 801;
        assert!(request.validate().unwrap_err().contains("even"));
        request.width = 320;
        request.height = 199;
        assert!(request.validate().is_err());
        request.height = 500;
        request.samples = Some(0);
        assert!(request.validate().is_err());
        request.samples = Some(32);
        request.video = Some(VideoOptions {
            duration: 0.0,
            fps: 24,
            movement: Move::Orbit,
        });
        request.width = 640;
        assert!(request.validate().is_err());
    }

    #[test]
    fn render_doc_supplies_size_camera_and_open_state() {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-blender-defaults-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("studio.cabredr");
        let mut doc = crate::render_doc::RenderDoc::new("Studio", "base.cabprt");
        doc.width = 1280;
        doc.height = 720;
        doc.camera.yaw = 0.0;
        doc.camera.pitch = 0.0;
        doc.open_doors = 1.0;
        crate::write(&doc_path, doc.save()).unwrap();
        let defaults = RenderDefaults::from_source(&doc_path).unwrap();
        assert_eq!(defaults.source, dir.join("base.cabprt"));
        assert_eq!((defaults.width, defaults.height), (1280, 720));
        assert_eq!(defaults.view, BlenderView::Front);
        assert!(defaults.open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_parser_reads_last_json_object_line() {
        let stdout = b"Blender 5.3\nFra:1 Mem:10M\n{\"renderer\":\"blender-cycles\",\"width\":800,\"height\":500,\"duration_ms\":123}\n";
        let summary = parse_summary(stdout).unwrap();
        assert_eq!(summary["renderer"], "blender-cycles");
        assert_eq!(summary["width"], 800);
        assert_eq!(summary["duration_ms"], 123);
        assert!(parse_summary(b"no json here").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn render_with_stub_blender_invokes_script_and_copies_outputs() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-blender-stub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = crate::design::Session::new(crate::design::Project::new("Base"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Board", "doors": 1}),
        )
        .unwrap();
        let source = dir.join("base.cabprt");
        crate::write(&source, s.project.save()).unwrap();
        let log = dir.join("args.log");
        let copy = dir.join("worker.glb");
        let stub = dir.join("blender-stub.sh");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
OUT=''
SCENE=''
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="$2"; shift 2 ;;
    --scene) SCENE="$2"; shift 2 ;;
    *) shift ;;
  esac
done
cp "$SCENE" '{}'
printf '\211PNG\r\n\032\nfake' > "$OUT"
echo '{{"renderer":"blender-stub","width":800,"height":500,"duration_ms":77}}'
"#,
            log.display(),
            copy.display()
        );
        std::fs::write(&stub, script).unwrap();
        let mut perms = std::fs::metadata(&stub).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&stub, perms).unwrap();
        let mut req = RenderRequest::still(&source, dir.join("out.png"));
        req.width = 800;
        req.height = 500;
        req.samples = Some(32);
        req.view = BlenderView::Detail;
        let result = render_with_command(&req, &[stub.display().to_string()], None).unwrap();
        assert_eq!(result.renderer, "blender-stub");
        assert_eq!((result.width, result.height), (800, 500));
        assert_eq!(result.files, vec![dir.join("out.png")]);
        assert!(
            std::fs::read(dir.join("out.png"))
                .unwrap()
                .starts_with(b"\x89PNG")
        );
        let logged = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = logged.lines().collect();
        assert!(args.contains(&"--background"));
        assert!(args.contains(&"--factory-startup"));
        assert!(args.contains(&"--python"));
        assert!(args.contains(&"--"));
        assert!(args.contains(&"still"));
        assert_eq!(
            args[args.iter().position(|a| *a == "--view").unwrap() + 1],
            "detail"
        );
        assert_eq!(&std::fs::read(&copy).unwrap()[..4], b"glTF");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
