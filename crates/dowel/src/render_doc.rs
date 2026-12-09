//! Render document `.cabredr`: the camera, lights, material overrides and output settings for a
//! part or a project. The actual raster is produced by the render backend; this document is what
//! makes a render reproducible and shareable.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const FORMAT: &str = "cabinetcraft-render/1";

/// Camera projection: natural perspective (the default) or parallel orthographic.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    #[default]
    Perspective,
    Orthographic,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Camera {
    /// Degrees around the vertical axis.
    #[serde(default)]
    pub yaw: f64,
    /// Degrees above the horizon.
    #[serde(default)]
    pub pitch: f64,
    #[serde(default)]
    pub target: [f64; 3],
    /// Relative zoom factor: 1 fits the model, 2 is twice as close; none — fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
    #[serde(default)]
    pub projection: Projection,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            yaw: 35.0,
            pitch: 20.0,
            target: [0.0; 3],
            zoom: None,
            projection: Projection::Perspective,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LightKind {
    Sun,
    Point,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Light {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    pub kind: LightKind,
    /// Direction (sun) or position (point), project mm.
    #[serde(default)]
    pub at: [f64; 3],
    /// 0…1.
    #[serde(default = "default_intensity")]
    pub intensity: f64,
    #[serde(default = "default_color")]
    pub color: [u8; 3],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadows: bool,
}

fn default_intensity() -> f64 {
    1.0
}

fn default_color() -> [u8; 3] {
    [255, 245, 230]
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RenderDoc {
    pub format: String,
    pub name: String,
    /// Source `.cabprt` or `.cabprj` file.
    #[serde(default)]
    pub source: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    /// studio | wall-floor | transparent | detail.
    #[serde(default = "default_preset")]
    pub preset: String,
    #[serde(default)]
    pub camera: Camera,
    /// Exposure compensation in EV, added to the physical lights.
    #[serde(default)]
    pub exposure: f64,
    /// White balance in kelvin.
    #[serde(default = "default_white_balance")]
    pub white_balance: u32,
    /// Equirectangular environment map, resolved like `source`; the image is loaded on demand.
    /// The PNG helper decodes PNG, JPEG and WebP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Multiplier on the environment light, 0…4.
    #[serde(default = "default_intensity")]
    pub environment_intensity: f64,
    /// Draws the title-safe frame over the picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub safe_frame: bool,
    #[serde(default = "default_true")]
    pub shadows: bool,
    #[serde(default = "default_true")]
    pub ceiling: bool,
    #[serde(default = "default_background")]
    pub background: [u8; 3],
    #[serde(default)]
    pub lights: Vec<Light>,
    /// Global door opening: 0 — closed, 1 — fully open.
    #[serde(default)]
    pub open_doors: f64,
    /// Global drawer opening: 0 — closed, 1 — fully open.
    #[serde(default)]
    pub open_drawers: f64,
    /// Material name in the source → texture or colour override.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, String>,
}

fn default_width() -> u32 {
    2400
}
fn default_height() -> u32 {
    1500
}
fn default_preset() -> String {
    "studio".into()
}
fn default_white_balance() -> u32 {
    6500
}
fn default_true() -> bool {
    true
}
fn default_background() -> [u8; 3] {
    [235, 235, 235]
}

impl Default for RenderDoc {
    fn default() -> Self {
        RenderDoc::new("Render", "")
    }
}

impl RenderDoc {
    pub fn new(name: &str, source: &str) -> Self {
        RenderDoc {
            format: FORMAT.into(),
            name: name.into(),
            source: source.into(),
            width: default_width(),
            height: default_height(),
            preset: default_preset(),
            camera: Camera::default(),
            exposure: 0.0,
            white_balance: default_white_balance(),
            environment: None,
            environment_intensity: 1.0,
            safe_frame: false,
            shadows: true,
            ceiling: true,
            background: default_background(),
            lights: vec![Light {
                id: 1,
                name: "Sun".into(),
                kind: LightKind::Sun,
                at: [-0.4, -0.8, -0.35],
                intensity: 1.0,
                color: default_color(),
                shadows: true,
            }],
            open_doors: 0.0,
            open_drawers: 0.0,
            materials: BTreeMap::new(),
        }
    }

    pub fn load(json: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("render: {e}"))?;
        let format = v.get("format").and_then(Value::as_str).unwrap_or_default();
        if format != FORMAT {
            return Err(format!("render: unknown format “{format}”"));
        }
        let mut r: RenderDoc = serde_json::from_value(v).map_err(|e| format!("render: {e}"))?;
        r.format = FORMAT.into();
        r.validate()?;
        Ok(r)
    }

    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).expect("the render document serialises")
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.width < 320 || self.height < 200 {
            return Err("the picture must be at least 320 × 200".into());
        }
        if !(-89.9..=89.9).contains(&self.camera.pitch) {
            return Err("camera pitch must be between -90 and 90 degrees".into());
        }
        if !(-5.0..=5.0).contains(&self.exposure) {
            return Err("exposure must be between -5 and 5 EV".into());
        }
        if !(2000..=12000).contains(&self.white_balance) {
            return Err("white balance must be between 2000 and 12000 K".into());
        }
        if !(0.0..=4.0).contains(&self.environment_intensity) {
            return Err("environment intensity must be between 0 and 4".into());
        }
        if !(0.0..=1.0).contains(&self.open_doors) {
            return Err("the door opening must be between 0 and 1".into());
        }
        if !(0.0..=1.0).contains(&self.open_drawers) {
            return Err("the drawer opening must be between 0 and 1".into());
        }
        for l in &self.lights {
            if !(0.0..=10.0).contains(&l.intensity) {
                return Err(format!(
                    "light “{}”: intensity must be between 0 and 10",
                    l.name
                ));
            }
        }
        Ok(())
    }

    pub fn light_mut(&mut self, id: u32) -> Result<&mut Light, String> {
        self.lights
            .iter_mut()
            .find(|l| l.id == id)
            .ok_or_else(|| format!("no light {id}"))
    }

    fn next_light(&self) -> u32 {
        self.lights.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }

    /// Compact settings for an adapter or a render backend.
    pub fn settings(&self) -> Value {
        json!({
            "name": self.name,
            "source": self.source,
            "width": self.width,
            "height": self.height,
            "preset": self.preset,
            "camera": self.camera,
            "exposure": self.exposure,
            "white_balance": self.white_balance,
            "environment": self.environment,
            "environment_intensity": self.environment_intensity,
            "safe_frame": self.safe_frame,
            "shadows": self.shadows,
            "ceiling": self.ceiling,
            "background": self.background,
            "lights": self.lights,
            "open_doors": self.open_doors,
            "open_drawers": self.open_drawers,
            "materials": self.materials,
        })
    }
}

/// Runs a command atomically: a refused change leaves the document untouched.
pub fn execute(r: &mut RenderDoc, command: &str, args: &Value) -> Result<Value, String> {
    let mut next = r.clone();
    let out = execute_on(&mut next, command, args)?;
    *r = next;
    Ok(out)
}

fn execute_on(r: &mut RenderDoc, command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "render.get" => serde_json::to_value(r).map_err(|e| e.to_string()),
        "render.settings" => Ok(r.settings()),
        "render.set" => {
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                r.name = v.into();
            }
            if let Some(v) = args.get("source").and_then(Value::as_str) {
                r.source = v.into();
            }
            if let Some(v) = args.get("width").and_then(Value::as_u64) {
                r.width = v as u32;
            }
            if let Some(v) = args.get("height").and_then(Value::as_u64) {
                r.height = v as u32;
            }
            if let Some(v) = args.get("preset").and_then(Value::as_str) {
                r.preset = v.into();
            }
            if let Some(v) = args.get("shadows").and_then(Value::as_bool) {
                r.shadows = v;
            }
            if let Some(v) = args.get("ceiling").and_then(Value::as_bool) {
                r.ceiling = v;
            }
            if let Some(v) = args.get("background").and_then(vec3_u8) {
                r.background = v;
            }
            if let Some(v) = args.get("open_doors").and_then(Value::as_f64) {
                r.open_doors = v;
            }
            if let Some(v) = args.get("open_drawers").and_then(Value::as_f64) {
                r.open_drawers = v;
            }
            if let Some(v) = args.get("projection") {
                r.camera.projection = projection(v)?;
            }
            if let Some(v) = number(args, "exposure")? {
                r.exposure = v;
            }
            if let Some(v) = args.get("white_balance").filter(|v| !v.is_null()) {
                r.white_balance = kelvin(v)?;
            }
            if let Some(v) = args.get("environment") {
                r.environment = match v {
                    Value::Null => None,
                    Value::String(s) if s.trim().is_empty() => None,
                    Value::String(s) => Some(s.trim().to_string()),
                    _ => return Err("environment must be a path or null".into()),
                };
            }
            if let Some(v) = number(args, "environment_intensity")? {
                r.environment_intensity = v;
            }
            if let Some(v) = args.get("safe_frame").and_then(Value::as_bool) {
                r.safe_frame = v;
            }
            r.validate()?;
            Ok(r.settings())
        }
        "camera.set" => {
            let c = &mut r.camera;
            if let Some(v) = args.get("yaw").and_then(Value::as_f64) {
                c.yaw = v;
            }
            if let Some(v) = args.get("pitch").and_then(Value::as_f64) {
                c.pitch = v;
            }
            if let Some(v) = args.get("target").and_then(vec3) {
                c.target = v;
            }
            if args.get("zoom").is_some() {
                c.zoom = args
                    .get("zoom")
                    .and_then(Value::as_f64)
                    .filter(|z| *z > 0.0);
            }
            r.validate()?;
            Ok(json!({"camera": r.camera}))
        }
        "light.add" => {
            let id = r.next_light();
            r.lights.push(Light {
                id,
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Light")
                    .into(),
                kind: match args.get("kind").and_then(Value::as_str) {
                    Some("point") => LightKind::Point,
                    _ => LightKind::Sun,
                },
                at: args.get("at").and_then(vec3).unwrap_or([0.0; 3]),
                intensity: args.get("intensity").and_then(Value::as_f64).unwrap_or(1.0),
                color: args
                    .get("color")
                    .and_then(vec3_u8)
                    .unwrap_or_else(default_color),
                shadows: args.get("shadows").and_then(Value::as_bool).unwrap_or(true),
            });
            r.validate()?;
            Ok(json!({"id": id}))
        }
        "light.set" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .ok_or("id is required")?;
            let l = r.light_mut(id)?;
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                l.name = v.into();
            }
            if let Some(v) = args.get("intensity").and_then(Value::as_f64) {
                l.intensity = v;
            }
            if let Some(v) = args.get("color").and_then(vec3_u8) {
                l.color = v;
            }
            if let Some(v) = args.get("at").and_then(vec3) {
                l.at = v;
            }
            if let Some(v) = args.get("shadows").and_then(Value::as_bool) {
                l.shadows = v;
            }
            r.validate()?;
            Ok(json!({"id": id}))
        }
        "light.remove" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .ok_or("id is required")?;
            let n = r.lights.len();
            r.lights.retain(|l| l.id != id);
            if r.lights.len() == n {
                return Err(format!("no light {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "material.set" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or("name is required")?;
            let to = args
                .get("value")
                .and_then(Value::as_str)
                .ok_or("value is required")?;
            r.materials.insert(name.into(), to.into());
            Ok(json!({"materials": r.materials}))
        }
        "material.remove" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or("name is required")?;
            r.materials.remove(name);
            Ok(json!({"materials": r.materials}))
        }
        _ => Err(format!("unknown render command “{command}”")),
    }
}

/// A numeric argument: absent or null leaves the field alone; present must be a number.
fn number(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a number")),
    }
}

/// Kelvin from JSON: a whole non-negative number; the range is checked by `validate`.
fn kelvin(v: &Value) -> Result<u32, String> {
    v.as_u64()
        .and_then(|k| u32::try_from(k).ok())
        .ok_or_else(|| "white balance must be a whole number of kelvin".into())
}

fn projection(v: &Value) -> Result<Projection, String> {
    match v.as_str() {
        Some("perspective") => Ok(Projection::Perspective),
        Some("orthographic") => Ok(Projection::Orthographic),
        _ => Err("projection must be perspective or orthographic".into()),
    }
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    (a.len() == 3).then(|| {
        [
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
        ]
    })
}

fn vec3_u8(v: &Value) -> Option<[u8; 3]> {
    let a = v.as_array()?;
    (a.len() == 3).then(|| {
        [
            a[0].as_u64().unwrap_or(255) as u8,
            a[1].as_u64().unwrap_or(255) as u8,
            a[2].as_u64().unwrap_or(255) as u8,
        ]
    })
}

pub const COMMANDS: &[(&str, &str)] = &[
    ("render.get", "the whole render document as JSON"),
    ("render.settings", "compact settings for a backend"),
    (
        "render.set",
        "{name?, source?, width?, height?, preset?, shadows?, ceiling?, background?: [r,g,b], open_doors?: 0…1, open_drawers?: 0…1, projection?: perspective|orthographic, exposure?: -5…5 EV, white_balance?: 2000…12000 K, environment?: path|null, environment_intensity?: 0…4, safe_frame?: bool}",
    ),
    (
        "camera.set",
        "{yaw?, pitch?, target?: [x,y,z], zoom?: relative factor, 1 fits | null}",
    ),
    (
        "light.add",
        "{name?, kind: sun|point, at?: [x,y,z], intensity?, color?: [r,g,b], shadows?} → {id}",
    ),
    (
        "light.set",
        "{id, name?, at?, intensity?, color?, shadows?}",
    ),
    ("light.remove", "{id}"),
    (
        "material.set",
        "{name, value} — texture path or colour override",
    ),
    ("material.remove", "{name}"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_lights() {
        let mut r = RenderDoc::new("Studio", "part.cabprt");
        execute(
            &mut r,
            "render.set",
            &json!({"width": 1200, "height": 900, "preset": "wall-floor"}),
        )
        .unwrap();
        execute(
            &mut r,
            "camera.set",
            &json!({"yaw": 45.0, "pitch": 15.0, "zoom": 2.0}),
        )
        .unwrap();
        execute(
            &mut r,
            "light.add",
            &json!({"name": "Fill", "kind": "point", "at": [0, 2000, 0], "intensity": 0.4}),
        )
        .unwrap();
        execute(
            &mut r,
            "material.set",
            &json!({"name": "Board", "value": "oak.png"}),
        )
        .unwrap();
        let text = r.save();
        let back = RenderDoc::load(&text).unwrap();
        assert_eq!(back.width, 1200);
        assert_eq!(back.preset, "wall-floor");
        assert_eq!(back.camera.yaw, 45.0);
        assert_eq!(back.lights.len(), 2);
        assert_eq!(
            back.materials.get("Board").map(String::as_str),
            Some("oak.png")
        );
        let mut changed = back.clone();
        assert!(execute(&mut changed, "render.set", &json!({"width": 100})).is_err());
        assert_eq!(changed.width, 1200);
    }

    #[test]
    fn opening_round_trips_validates_and_old_files_load_closed() {
        let mut r = RenderDoc::new("Open", "part.cabprt");
        assert_eq!(
            (r.open_doors, r.open_drawers),
            (0.0, 0.0),
            "a new document renders closed"
        );
        execute(
            &mut r,
            "render.set",
            &json!({"open_doors": 0.9, "open_drawers": 0.5}),
        )
        .unwrap();
        assert_eq!((r.open_doors, r.open_drawers), (0.9, 0.5));
        assert_eq!(r.settings()["open_doors"], 0.9);
        assert_eq!(r.settings()["open_drawers"], 0.5);
        let back = RenderDoc::load(&r.save()).unwrap();
        assert_eq!((back.open_doors, back.open_drawers), (0.9, 0.5));
        // Out of range: refused as a whole, the document keeps its values.
        let mut changed = back.clone();
        assert!(execute(&mut changed, "render.set", &json!({"open_doors": 1.5})).is_err());
        assert!(execute(&mut changed, "render.set", &json!({"open_drawers": -0.1})).is_err());
        assert_eq!((changed.open_doors, changed.open_drawers), (0.9, 0.5));
        // A file written before the fields existed loads with both fronts closed.
        let mut value = serde_json::to_value(&back).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("open_doors");
        object.remove("open_drawers");
        let old = RenderDoc::load(&value.to_string()).unwrap();
        assert_eq!((old.open_doors, old.open_drawers), (0.0, 0.0));
        assert!(old.validate().is_ok());
    }

    #[test]
    fn tone_fields_round_trip_and_old_files_load_defaults() {
        let mut r = RenderDoc::new("Tone", "part.cabprt");
        assert_eq!(
            r.camera.projection,
            Projection::Perspective,
            "the natural view is the default"
        );
        assert_eq!((r.exposure, r.white_balance), (0.0, 6500));
        assert_eq!(
            (r.environment.as_deref(), r.environment_intensity),
            (None, 1.0)
        );
        assert!(!r.safe_frame, "the safe frame is off by default");

        execute(
            &mut r,
            "render.set",
            &json!({
                "projection": "orthographic",
                "exposure": 1.25,
                "white_balance": 8000,
                "environment": " studio.hdr ",
                "environment_intensity": 0.6,
                "safe_frame": true,
            }),
        )
        .unwrap();
        assert_eq!(r.camera.projection, Projection::Orthographic);
        assert_eq!((r.exposure, r.white_balance), (1.25, 8000));
        assert_eq!(
            r.environment.as_deref(),
            Some("studio.hdr"),
            "the path is trimmed"
        );
        assert_eq!(r.environment_intensity, 0.6);
        assert!(r.safe_frame);
        let settings = r.settings();
        assert_eq!(settings["exposure"], 1.25);
        assert_eq!(settings["white_balance"], 8000);
        assert_eq!(settings["environment"], "studio.hdr");
        assert_eq!(settings["environment_intensity"], 0.6);
        assert_eq!(settings["safe_frame"], json!(true));
        assert_eq!(settings["camera"]["projection"], "orthographic");

        let text = r.save();
        assert!(
            text.contains("\"projection\": \"orthographic\""),
            "serde writes the lowercase name"
        );
        let back = RenderDoc::load(&text).unwrap();
        assert_eq!(back, r, "the fields survive a save/load round trip");

        // An empty command changes nothing; an empty string and null both clear the environment.
        let mut untouched = back.clone();
        execute(&mut untouched, "render.set", &json!({})).unwrap();
        assert_eq!(untouched, back);
        let mut cleared = back.clone();
        execute(&mut cleared, "render.set", &json!({"environment": "  "})).unwrap();
        assert_eq!(cleared.environment, None);
        execute(
            &mut cleared,
            "render.set",
            &json!({"environment": "night.hdr"}),
        )
        .unwrap();
        assert_eq!(cleared.environment.as_deref(), Some("night.hdr"));
        execute(&mut cleared, "render.set", &json!({"environment": null})).unwrap();
        assert_eq!(cleared.environment, None);

        // A file written before these fields existed loads with their defaults.
        let mut value = serde_json::to_value(&r).unwrap();
        let object = value.as_object_mut().unwrap();
        for key in [
            "exposure",
            "white_balance",
            "environment",
            "environment_intensity",
            "safe_frame",
        ] {
            object.remove(key);
        }
        object
            .get_mut("camera")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("projection");
        let old = RenderDoc::load(&value.to_string()).unwrap();
        assert_eq!(old.camera.projection, Projection::Perspective);
        assert_eq!((old.exposure, old.white_balance), (0.0, 6500));
        assert_eq!(
            (old.environment.as_deref(), old.environment_intensity),
            (None, 1.0)
        );
        assert!(!old.safe_frame);
        assert!(old.validate().is_ok());
    }

    #[test]
    fn tone_ranges_are_validated_atomically() {
        let mut r = RenderDoc::new("Range", "part.cabprt");
        let before = r.clone();
        for args in [
            json!({"exposure": 5.1}),
            json!({"exposure": -5.1}),
            json!({"white_balance": 1999}),
            json!({"white_balance": 12001}),
            json!({"environment_intensity": -0.01}),
            json!({"environment_intensity": 4.01}),
            json!({"white_balance": -100}),
            json!({"white_balance": 6500.5}),
            json!({"projection": "fisheye"}),
            json!({"environment": 3}),
            json!({"exposure": "bright"}),
        ] {
            let err = execute(&mut r, "render.set", &args).unwrap_err();
            assert!(!err.is_empty(), "{args}");
            assert_eq!(r, before, "{args} left the document untouched");
        }

        // The range edges are inside.
        execute(
            &mut r,
            "render.set",
            &json!({"exposure": -5.0, "white_balance": 2000, "environment_intensity": 0.0}),
        )
        .unwrap();
        execute(
            &mut r,
            "render.set",
            &json!({"exposure": 5.0, "white_balance": 12000, "environment_intensity": 4.0}),
        )
        .unwrap();
        assert_eq!(
            (r.exposure, r.white_balance, r.environment_intensity),
            (5.0, 12000, 4.0)
        );
    }
}
