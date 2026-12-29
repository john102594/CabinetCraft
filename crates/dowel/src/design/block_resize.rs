//! Resize a block by scaling its panels and their placement along the project axes while keeping
//! each board's thickness. Used by `block.resize` and the block properties editor.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::geom::Frame;

use super::{Material, Object, Part, Project, build};

/// Name and panel ids inside a block (recursively); `None` when no such block exists.
pub fn block_info(project: &Project, block: u32) -> Option<(String, Vec<u32>)> {
    fn collect(objects: &[Object], out: &mut Vec<u32>) {
        for o in objects {
            match o {
                Object::Panel(p) => out.push(p.id),
                Object::Block(b) => collect(&b.children, out),
                Object::Furniture(_) => {}
            }
        }
    }
    fn find(objects: &[Object], block: u32) -> Option<(String, Vec<u32>)> {
        for o in objects {
            if let Object::Block(b) = o {
                if b.id == block {
                    let mut ids = Vec::new();
                    collect(&b.children, &mut ids);
                    return Some((b.name.clone(), ids));
                }
                if let Some(found) = find(&b.children, block) {
                    return Some(found);
                }
            }
        }
        None
    }
    find(&project.objects, block)
}

/// Bounding box of a block's panels from the built parts: (`min`, `max`).
pub fn block_bounds(parts: &[Part], ids: &[u32]) -> Option<([f64; 3], [f64; 3])> {
    let wanted: HashSet<u32> = ids.iter().copied().collect();
    parts
        .iter()
        .filter(|p| p.id != 0 && wanted.contains(&p.id))
        .fold(None, |acc, p| {
            let (mut lo, mut hi) = acc.unwrap_or(([f64::MAX; 3], [f64::MIN; 3]));
            for k in 0..3 {
                lo[k] = lo[k].min(p.origin[k]);
                hi[k] = hi[k].max(p.origin[k] + p.size[k]);
            }
            Some((lo, hi))
        })
}

fn clean(v: f64) -> f64 {
    let r = v.round();
    if (v - r).abs() < 1e-9 { r } else { v }
}

fn clean3(v: [f64; 3]) -> [f64; 3] {
    v.map(clean)
}

fn unit_axis(v: [f64; 3]) -> Option<usize> {
    (0..3).find(|&k| {
        (v[k].abs() - 1.0).abs() < 1e-9 && (0..3).filter(|&i| i != k).all(|i| v[i].abs() < 1e-9)
    })
}

/// World axis for each local axis; only axis-aligned frames can be resized non-uniformly.
fn aligned(frame: &Frame, what: &str) -> Result<[usize; 3], String> {
    frame.check().map_err(|e| format!("{what}: {e}"))?;
    let axis = |v: [f64; 3]| {
        unit_axis(v)
            .ok_or_else(|| format!("{what} is rotated: block resize needs axis-aligned parts"))
    };
    Ok([axis(frame.x)?, axis(frame.y)?, axis(frame.z)?])
}

fn scale_point(p: [f64; 3], anchor: [f64; 3], f: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| anchor[k] + (p[k] - anchor[k]) * f[k])
}

fn scale_children(
    children: &mut [Object],
    old_parent: &Frame,
    new_parent: &Frame,
    old_lo: [f64; 3],
    old_hi: [f64; 3],
    f: [f64; 3],
    materials: &[Material],
) -> Result<(), String> {
    let anchor = old_lo;
    for o in children {
        match o {
            Object::Panel(fp) => {
                let old_world = old_parent.then(&fp.frame);
                let what = format!("panel “{}”", fp.name);
                let axes = aligned(&old_world, &what)?;
                let [ax, ay, _] = axes;
                let (lo2, hi2) = crate::contour::bounds(&fp.segs)
                    .ok_or_else(|| format!("{what} has an empty contour"))?;
                let size = [hi2[0] - lo2[0], hi2[1] - lo2[1]];
                let material = materials
                    .iter()
                    .find(|m| m.name == fp.material)
                    .ok_or_else(|| format!("no material “{}” for {what}", fp.material))?;
                let thickness = material.thickness;
                let (old_min, old_max) =
                    old_world.bounds([0.0, 0.0, 0.0], [size[0], size[1], thickness]);
                let new_size = [size[0] * f[ax], size[1] * f[ay]];
                if (new_size[0] - size[0]).abs() > 1e-9 || (new_size[1] - size[1]).abs() > 1e-9 {
                    fp.segs = super::shape::resize(&fp.segs, new_size)
                        .map_err(|e| format!("{what}: {e}"))?;
                }
                for h in &mut fp.holes {
                    h.pos[0] *= f[ax];
                    h.pos[1] *= f[ay];
                }
                for g in &mut fp.grooves {
                    for p in &mut g.path {
                        p[0] *= f[ax];
                        p[1] *= f[ay];
                    }
                }
                let mut new_min = [0.0; 3];
                let mut new_size_world = [0.0; 3];
                for k in 0..3 {
                    if k == ax {
                        new_min[k] = anchor[k] + (old_min[k] - anchor[k]) * f[k];
                        new_size_world[k] = new_size[0];
                    } else if k == ay {
                        new_min[k] = anchor[k] + (old_min[k] - anchor[k]) * f[k];
                        new_size_world[k] = new_size[1];
                    } else {
                        // Keep the board thickness across its normal; align panels touching the
                        // block boundary with that boundary and center the rest.
                        new_size_world[k] = thickness;
                        let eps = 1e-6;
                        if (old_min[k] - old_lo[k]).abs() < eps {
                            new_min[k] = anchor[k];
                        } else if (old_max[k] - old_hi[k]).abs() < eps {
                            let new_max = anchor[k] + (old_max[k] - anchor[k]) * f[k];
                            new_min[k] = new_max - thickness;
                        } else {
                            let center =
                                anchor[k] + ((old_min[k] + old_max[k]) / 2.0 - anchor[k]) * f[k];
                            new_min[k] = center - thickness / 2.0;
                        }
                    }
                }
                let new_max: [f64; 3] = std::array::from_fn(|k| new_min[k] + new_size_world[k]);
                let mut origin = [0.0; 3];
                for k in 0..3 {
                    let sign = if k == ax {
                        old_world.x[k]
                    } else if k == ay {
                        old_world.y[k]
                    } else {
                        old_world.z[k]
                    };
                    origin[k] = if sign > 0.0 { new_min[k] } else { new_max[k] };
                }
                let new_world = Frame {
                    origin,
                    ..old_world
                };
                let local = new_parent.relative(&new_world);
                fp.frame = Frame {
                    origin: clean3(local.origin),
                    x: clean3(local.x),
                    y: clean3(local.y),
                    z: clean3(local.z),
                };
            }
            Object::Block(b) => {
                let old_world = old_parent.then(&b.frame);
                let what = format!("block “{}”", b.name);
                aligned(&old_world, &what)?;
                let new_world = Frame {
                    origin: scale_point(old_world.origin, anchor, f),
                    ..old_world
                };
                let local = new_parent.relative(&new_world);
                b.frame = Frame {
                    origin: clean3(local.origin),
                    x: clean3(local.x),
                    y: clean3(local.y),
                    z: clean3(local.z),
                };
                scale_children(
                    &mut b.children,
                    &old_world,
                    &new_world,
                    old_lo,
                    old_hi,
                    f,
                    materials,
                )?;
            }
            Object::Furniture(h) => {
                let old_world = old_parent.then(&h.frame);
                let what = format!("hardware “{}”", h.name);
                let axes = aligned(&old_world, &what)?;
                let new_world = Frame {
                    origin: scale_point(old_world.origin, anchor, f),
                    ..old_world
                };
                let local = new_parent.relative(&new_world);
                h.frame = Frame {
                    origin: clean3(local.origin),
                    x: clean3(local.x),
                    y: clean3(local.y),
                    z: clean3(local.z),
                };
                for hole in &mut h.holes {
                    hole.pos = std::array::from_fn(|k| hole.pos[k] * f[axes[k]]);
                }
            }
        }
    }
    Ok(())
}

fn find_block_world(objects: &[Object], block: u32, parent: Frame) -> Option<Frame> {
    for o in objects {
        if let Object::Block(b) = o {
            let world = parent.then(&b.frame);
            if b.id == block {
                return Some(world);
            }
            if let Some(found) = find_block_world(&b.children, block, world) {
                return Some(found);
            }
        }
    }
    None
}

fn find_block_mut(objects: &mut [Object], block: u32) -> Option<&mut super::Block> {
    for o in objects {
        if let Object::Block(b) = o {
            if b.id == block {
                return Some(b);
            }
            if let Some(found) = find_block_mut(&mut b.children, block) {
                return Some(found);
            }
        }
    }
    None
}

fn block_size(project: &Project, block: u32) -> Result<([f64; 3], [f64; 3]), String> {
    let (_, ids) = block_info(project, block).ok_or_else(|| format!("no block {block}"))?;
    if ids.is_empty() {
        return Err(format!("block {block} has no panels"));
    }
    let parts = build(project)?;
    block_bounds(&parts, &ids).ok_or_else(|| format!("block {block} has no panels"))
}

fn scale_block(
    project: &mut Project,
    block: u32,
    old_lo: [f64; 3],
    old_hi: [f64; 3],
    f: [f64; 3],
) -> Result<(), String> {
    let world = find_block_world(&project.objects, block, Frame::IDENTITY)
        .ok_or_else(|| format!("no block {block}"))?;
    let materials = project.materials.clone();
    let ids: HashSet<u32> = block_info(project, block)
        .map(|(_, ids)| ids.into_iter().collect())
        .unwrap_or_default();
    {
        let b = find_block_mut(&mut project.objects, block)
            .ok_or_else(|| format!("no block {block}"))?;
        scale_children(
            &mut b.children,
            &world,
            &world,
            old_lo,
            old_hi,
            f,
            &materials,
        )?;
    }
    for a in &mut project.panel_anchors {
        if ids.contains(&a.panel)
            && let Some(id) = a
                .reference
                .strip_prefix("tree:")
                .and_then(|s| s.parse::<u32>().ok())
            && ids.contains(&id)
        {
            a.offset *= f[a.axis];
        }
    }
    Ok(())
}

/// Command `block.resize`: changes the overall block size; each panel keeps its thickness.
pub fn command(project: &mut Project, p: &Value) -> Result<Value, String> {
    let id = p
        .get("id")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or("id: block number is required")?;
    let mut wanted: [Option<f64>; 3] = [None; 3];
    if let Some(size) = p.get("size")
        && !size.is_null()
    {
        let list: [f64; 3] =
            serde_json::from_value(size.clone()).map_err(|e| format!("size: {e}"))?;
        for k in 0..3 {
            wanted[k] = Some(list[k]);
        }
    }
    for (k, key) in ["width", "height", "depth"].iter().enumerate() {
        match p.get(*key) {
            None | Some(Value::Null) => {}
            Some(v) => {
                let n = v
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("{key}: a number is required"))?;
                wanted[k] = Some(n);
            }
        }
    }
    if wanted.iter().all(Option::is_none) {
        return Err("block.resize: width, height or depth is required".into());
    }
    for (k, key) in ["width", "height", "depth"].iter().enumerate() {
        if let Some(v) = wanted[k]
            && v <= 0.0
        {
            return Err(format!("block.resize: {key} must be greater than zero"));
        }
    }
    let (lo, hi) = block_size(project, id)?;
    let current: [f64; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    let goal: [f64; 3] = std::array::from_fn(|k| wanted[k].unwrap_or(current[k]));
    for _ in 0..32 {
        let (cur_lo, cur_hi) = block_size(project, id)?;
        let cur: [f64; 3] = std::array::from_fn(|k| cur_hi[k] - cur_lo[k]);
        let done = (0..3).all(|k| (cur[k] - goal[k]).abs() <= 0.01);
        if done {
            break;
        }
        let f: [f64; 3] = std::array::from_fn(|k| goal[k] / cur[k]);
        if f.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err("block.resize: the new size is not valid for this block".into());
        }
        scale_block(project, id, cur_lo, cur_hi, f)?;
    }
    let (lo, hi) = block_size(project, id)?;
    let size: [f64; 3] = std::array::from_fn(|k| clean(hi[k] - lo[k]));
    if (0..3).any(|k| (size[k] - goal[k]).abs() > 0.5) {
        return Err(format!(
            "block.resize: cannot reach {}×{}×{} mm; the block keeps its constraints",
            clean(goal[0]),
            clean(goal[1]),
            clean(goal[2])
        ));
    }
    Ok(json!({
        "width": size[0],
        "height": size[1],
        "depth": size[2],
        "size": size,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::Session;
    use serde_json::json;

    fn sample_block() -> (Session, u32) {
        let mut s = Session::new(Project::new("Block resize"));
        s.execute(
            "material.add",
            &json!({"name": "Board 15", "thickness": 15}),
        )
        .unwrap();
        let left = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "vertical", "size": [550, 500],
                    "position": [0, 0, -550], "name": "Left side"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let right = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "vertical", "size": [550, 500],
                    "position": [585, 0, -550], "name": "Right side"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let shelf = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "horizontal", "size": [570, 70],
                    "position": [15, 100, -70], "name": "Shelf"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let front = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "front", "size": [570, 100],
                    "position": [15, 200, 0], "kind": "drawer", "name": "Drawer front"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let block = s
            .execute(
                "block.create",
                &json!({"ids": [left, right, shelf, front], "name": "Unit"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        (s, block)
    }

    #[test]
    fn resizing_a_block_hits_the_size_and_keeps_thickness() {
        let (mut s, block) = sample_block();
        let out = s
            .execute(
                "block.resize",
                &json!({"id": block, "width": 800.0, "height": 600.0, "depth": 650.0}),
            )
            .unwrap();
        assert_eq!(out["width"], json!(800.0));
        assert_eq!(out["height"], json!(600.0));
        assert_eq!(out["depth"], json!(650.0));
        let (lo, hi) = block_size(&s.project, block).unwrap();
        let size: [f64; 3] = std::array::from_fn(|k| clean(hi[k] - lo[k]));
        assert_eq!(size, [800.0, 600.0, 650.0]);
        let (_, ids) = block_info(&s.project, block).unwrap();
        let parts = build(&s.project).unwrap();
        for p in parts.iter().filter(|p| ids.contains(&p.id)) {
            let thinnest = p.size.iter().copied().fold(f64::MAX, f64::min);
            assert!(
                (thinnest - 15.0).abs() < 1e-6,
                "{} keeps 15 mm thickness: {:?}",
                p.panel.name,
                p.size
            );
        }
    }

    #[test]
    fn resizing_one_axis_leaves_the_others_alone() {
        let (mut s, block) = sample_block();
        s.execute("block.resize", &json!({"id": block, "height": 700.0}))
            .unwrap();
        let (lo, hi) = block_size(&s.project, block).unwrap();
        let size: [f64; 3] = std::array::from_fn(|k| (hi[k] - lo[k]).round());
        assert_eq!(size, [600.0, 700.0, 565.0]);
    }

    #[test]
    fn resizing_a_nested_block_moves_its_children_and_keeps_unanchored_ones() {
        let (mut s, outer) = sample_block();
        let nested = {
            let parts = build(&s.project).unwrap();
            let ids: Vec<u32> = parts
                .iter()
                .filter(|p| p.panel.name == "Shelf" || p.panel.name == "Drawer front")
                .map(|p| p.id)
                .collect();
            s.execute("block.create", &json!({"ids": ids, "name": "Inner"}))
                .unwrap()["id"]
                .as_u64()
                .unwrap() as u32
        };
        // `block.create` puts the inner block at the root; move it into the outer block.
        s.execute("object.reparent", &json!({"ids": [nested], "block": outer}))
            .unwrap();
        s.execute("block.resize", &json!({"id": nested, "width": 760.0}))
            .unwrap();
        let parts = build(&s.project).unwrap();
        let inner: Vec<&Part> = parts
            .iter()
            .filter(|p| p.panel.name == "Shelf" || p.panel.name == "Drawer front")
            .collect();
        let ids: Vec<u32> = inner.iter().map(|p| p.id).collect();
        let (lo, hi) = block_bounds(&parts, &ids).unwrap();
        assert!(((hi[0] - lo[0]) - 760.0).abs() < 0.01);
    }

    #[test]
    fn resizing_an_anchored_panel_keeps_the_offset_relative_to_its_reference() {
        let (mut s, block) = sample_block();
        let (shelf, front) = {
            let (_, ids) = block_info(&s.project, block).unwrap();
            let parts = build(&s.project).unwrap();
            let shelf = parts
                .iter()
                .find(|p| ids.contains(&p.id) && p.panel.name == "Shelf")
                .unwrap()
                .id;
            let front = parts
                .iter()
                .find(|p| ids.contains(&p.id) && p.panel.name == "Drawer front")
                .unwrap()
                .id;
            (shelf, front)
        };
        s.execute(
            "panel.anchor",
            &json!({"panel": front, "reference": format!("tree:{shelf}"),
                "edges": ["low", "high", "low"], "offset": [0.0, 20.0, 0.0]}),
        )
        .unwrap();
        s.execute("block.resize", &json!({"id": block, "height": 700.0}))
            .unwrap();
        let parts = build(&s.project).unwrap();
        let shelf_p = parts.iter().find(|p| p.id == shelf).unwrap();
        let front_p = parts.iter().find(|p| p.id == front).unwrap();
        // The anchor offset is measured from the reference low edge and scales with the block.
        let want = shelf_p.origin[1] + 20.0 * (700.0 / 500.0);
        assert!((front_p.origin[1] + front_p.size[1] - want).abs() < 0.01);
    }
}
