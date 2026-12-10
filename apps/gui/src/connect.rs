//! Connection assistant: while an instance is dragged on the floor in 3D, its box snaps to the
//! nearest side of another instance and the shared edge is reported so the viewport can highlight it.

/// Another instance the dragged one can snap to: its axis-aligned box in project mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: u32,
    pub name: String,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

/// Side of the target the dragged instance stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Back,
    Front,
}

impl Side {
    /// English name from the interface table; the caller translates it.
    pub fn key(self) -> &'static str {
        match self {
            Side::Left => "Left",
            Side::Right => "Right",
            Side::Back => "Back",
            Side::Front => "Front",
        }
    }
}

/// Contact found while dragging: the correction to apply and the shared edge to highlight.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub id: u32,
    pub name: String,
    pub side: Side,
    /// Correction along X or Z, mm; the other axis is always 0.
    pub dx: f64,
    pub dz: f64,
    /// The shared edge in project coordinates.
    pub edge: ([f64; 3], [f64; 3]),
}

/// Snaps the dragged box `lo..hi` to the nearest side of a target within `reach` mm.
///
/// A contact needs a vertical overlap of at least half of the lower box; only the axis of the
/// contact is corrected, so the drag keeps the other one free. The closest face wins.
pub fn snap(lo: [f64; 3], hi: [f64; 3], targets: &[Target], reach: f64) -> Option<Fit> {
    let mut best: Option<Fit> = None;
    for t in targets {
        let overlap = (hi[1].min(t.hi[1]) - lo[1].max(t.lo[1])).max(0.0);
        let lower = (hi[1] - lo[1]).min(t.hi[1] - t.lo[1]);
        if lower <= 0.0 || overlap * 2.0 < lower {
            continue;
        }
        let (ya, yb) = (lo[1].max(t.lo[1]), hi[1].min(t.hi[1]));
        let (xa, xb) = (lo[0].max(t.lo[0]), hi[0].min(t.hi[0]));
        // Side contacts highlight the vertical edge at the front-most shared plane; front and back
        // contacts the horizontal edge at the top of the overlap, across the shared width.
        let z = hi[2].min(t.hi[2]);
        let x = xa.max(xb);
        let faces = [
            // The dragged box to the left of the target: vertical edge at the shared front.
            (
                t.lo[0] - hi[0],
                Side::Left,
                ([t.lo[0], ya, z], [t.lo[0], yb, z]),
            ),
            (
                t.hi[0] - lo[0],
                Side::Right,
                ([t.hi[0], ya, z], [t.hi[0], yb, z]),
            ),
            // Behind or in front of the target: horizontal edge at the shared top.
            (
                t.lo[2] - hi[2],
                Side::Back,
                ([xa, yb, t.lo[2]], [x, yb, t.lo[2]]),
            ),
            (
                t.hi[2] - lo[2],
                Side::Front,
                ([xa, yb, t.hi[2]], [x, yb, t.hi[2]]),
            ),
        ];
        for (d, side, edge) in faces {
            if d.abs() > reach {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|b| d.abs() < b.dx.abs().max(b.dz.abs()))
            {
                best = Some(Fit {
                    id: t.id,
                    name: t.name.clone(),
                    side,
                    dx: if matches!(side, Side::Left | Side::Right) {
                        d
                    } else {
                        0.0
                    },
                    dz: if matches!(side, Side::Back | Side::Front) {
                        d
                    } else {
                        0.0
                    },
                    edge,
                });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            id: 2,
            name: "Unit 2".into(),
            lo: [0.0, 0.0, 0.0],
            hi: [600.0, 800.0, 550.0],
        }
    }

    #[test]
    fn snaps_a_near_gap_to_contact() {
        // 30 mm to the right of the target: pulled back to touch its right side.
        let f = snap([630.0, 0.0, 0.0], [1030.0, 800.0, 550.0], &[target()], 80.0).unwrap();
        assert_eq!(f.side, Side::Right);
        assert_eq!((f.dx, f.dz), (-30.0, 0.0));
        assert_eq!(f.edge.0[0], 600.0);
        assert_eq!(f.edge.1[0], 600.0);
        assert_eq!((f.edge.0[1], f.edge.1[1]), (0.0, 800.0));
    }

    #[test]
    fn ignores_far_and_unrelated_boxes() {
        assert!(snap([700.0, 0.0, 0.0], [1100.0, 800.0, 550.0], &[target()], 80.0).is_none());
        // Above the target: no vertical overlap.
        assert!(
            snap(
                [620.0, 900.0, 0.0],
                [1020.0, 1700.0, 550.0],
                &[target()],
                80.0
            )
            .is_none()
        );
    }

    #[test]
    fn corrects_only_the_closer_axis() {
        // 20 mm to the right and 60 mm in front: the side contact is closer.
        let f = snap(
            [620.0, 0.0, 610.0],
            [1020.0, 800.0, 1160.0],
            &[target()],
            80.0,
        )
        .unwrap();
        assert_eq!(f.side, Side::Right);
        assert_eq!((f.dx, f.dz), (-20.0, 0.0));
    }

    #[test]
    fn back_contact_uses_a_horizontal_edge() {
        let f = snap([0.0, 0.0, -550.0], [600.0, 800.0, -30.0], &[target()], 80.0).unwrap();
        assert_eq!(f.side, Side::Back);
        assert_eq!(f.dz, 30.0);
        assert_eq!(f.edge.0[1], f.edge.1[1]);
        assert_eq!(f.edge.0[2], 0.0);
    }
}
