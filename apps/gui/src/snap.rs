//! Corner snapping for parts dragged by hand: only the axis being moved is corrected.

/// Result of a corner snap while dragging a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    /// Axis the piece is moving along.
    pub axis: usize,
    /// True when the low edge of the moved box was snapped, false for the high edge.
    pub low_edge: bool,
    /// Coordinate along `axis` after the snap, mm.
    pub at: f64,
    /// Correction added to the drag offset on `axis`, mm. Other axis components are always 0.
    pub delta: f64,
    /// Corner of the target box that the moved corner linked to, mm.
    pub point: [f64; 3],
}

/// Snaps the box `lo..hi` moved by `delta` along `axis` to the nearest corner coordinate of
/// another box within `reach` mm. Only the component on `axis` is considered or changed.
///
/// A candidate must belong to a nearby piece: its box expanded by `reach` on the other two axes
/// has to overlap the moved box. The closest of the moved low/high edge to any target low/high
/// corner wins; the returned correction moves the dragged edge exactly onto it.
pub fn snap_axis(
    lo: [f64; 3],
    hi: [f64; 3],
    delta: [f64; 3],
    axis: usize,
    others: &[([f64; 3], [f64; 3])],
    reach: f64,
) -> Option<Snap> {
    if axis >= 3 {
        return None;
    }
    let moved_lo = lo[axis] + delta[axis];
    let moved_hi = hi[axis] + delta[axis];
    let other_axes: Vec<usize> = (0..3).filter(|&k| k != axis).collect();
    let mut best: Option<Snap> = None;
    for &(target_lo, target_hi) in others {
        let near = other_axes.iter().all(|&k| {
            let (a, b) = (lo[k] + delta[k], hi[k] + delta[k]);
            b >= target_lo[k] - reach && a <= target_hi[k] + reach
        });
        if !near {
            continue;
        }
        for (target, low_edge) in [
            (target_lo[axis], true),
            (target_hi[axis], true),
            (target_lo[axis], false),
            (target_hi[axis], false),
        ] {
            let edge = if low_edge { moved_lo } else { moved_hi };
            let delta = target - edge;
            if delta.abs() > reach + 1e-9 {
                continue;
            }
            if best.is_some_and(|b| delta.abs() >= b.delta.abs()) {
                continue;
            }
            let mut point = [0.0; 3];
            for &k in &other_axes {
                let center = (lo[k] + hi[k]) / 2.0;
                point[k] = if (center - target_lo[k]).abs() <= (center - target_hi[k]).abs() {
                    target_lo[k]
                } else {
                    target_hi[k]
                };
            }
            point[axis] = target;
            best = Some(Snap {
                axis,
                low_edge,
                at: target,
                delta,
                point,
            });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> ([f64; 3], [f64; 3]) {
        ([100.0, 0.0, 0.0], [700.0, 720.0, 560.0])
    }

    #[test]
    fn snaps_moved_corner_to_nearest_corner_on_the_moved_axis_only() {
        // A piece just to the right of the target, moving along X: its low edge snaps to the target's high edge.
        let lo = [705.0, 10.0, 510.0];
        let hi = [721.0, 700.0, 526.0];
        let snap = snap_axis(lo, hi, [0.0, 0.0, 0.0], 0, &[target()], 10.0).unwrap();
        assert_eq!(snap.axis, 0);
        assert!(snap.low_edge);
        assert_eq!(snap.at, 700.0);
        assert_eq!(snap.delta, -5.0);
        assert_eq!(snap.point[0], 700.0);
        assert_eq!(snap.point[1], 0.0);
        assert_eq!(snap.point[2], 560.0);
    }

    #[test]
    fn snaps_with_the_current_drag_offset_and_releases_beyond_reach() {
        let lo = [650.0, 10.0, 510.0];
        let hi = [666.0, 700.0, 526.0];
        // Moving 40 mm right puts the edges at 690 and 706: the high edge is 6 mm from 700.
        let snap = snap_axis(lo, hi, [40.0, 0.0, 0.0], 0, &[target()], 12.0).unwrap();
        assert_eq!(snap.delta, -6.0);
        assert!(!snap.low_edge);
        // Moving 80 mm right puts it at 730..746: beyond reach, free again.
        assert!(snap_axis(lo, hi, [80.0, 0.0, 0.0], 0, &[target()], 12.0).is_none());
    }

    #[test]
    fn picks_the_closest_among_several_corners_and_pieces() {
        let others = [
            ([100.0, 0.0, 0.0], [700.0, 720.0, 560.0]),
            ([702.0, 0.0, 0.0], [900.0, 720.0, 560.0]),
        ];
        let lo = [710.0, 10.0, 510.0];
        let hi = [726.0, 700.0, 526.0];
        let snap = snap_axis(lo, hi, [0.0, 0.0, 0.0], 0, &others, 30.0).unwrap();
        assert_eq!(snap.delta, -8.0, "702 is closer to 710 than 700");
        assert_eq!(snap.at, 702.0);
    }

    #[test]
    fn ignores_pieces_far_away_on_the_other_axes() {
        let far = ([100.0, 5000.0, 5000.0], [700.0, 5720.0, 5560.0]);
        let lo = [724.0, 10.0, 510.0];
        let hi = [740.0, 700.0, 526.0];
        assert!(snap_axis(lo, hi, [0.0; 3], 0, &[far], 10.0).is_none());
    }
}
