//! Value of the leftovers of a rectangular bin.
//!
//! Port of `packingsolver/algorithms/leftover.hpp`, restricted to two
//! dimensions.

use crate::types::LeftoverValueType;

/// Area of the leftover of a bin minus a used box anchored in its corner.
pub fn leftover_area(bin: [f64; 2], used: [f64; 2]) -> f64 {
    let bin_area = bin[0] * bin[1];
    let mut used_area = 1.0;
    for i in 0..2 {
        used_area *= bin[i].min(used[i].max(0.0));
    }
    bin_area - used_area
}

/// Area of the leftover shrunk by `t` on every side.
fn shrunk_leftover(bin: [f64; 2], used: [f64; 2], t: f64) -> f64 {
    let mut b = 1.0;
    let mut u = 1.0;
    for i in 0..2 {
        let d = (bin[i] - 2.0 * t).max(0.0);
        let ui = used[i].max(0.0);
        b *= d;
        u *= ui.min(d);
    }
    (b - u).max(0.0)
}

/// Depth value: integral over `t` of the shrunk leftover, by Simpson's rule
/// on each interval between breakpoints (exact, the integrand is polynomial).
fn depth_value(bin: [f64; 2], used: [f64; 2]) -> f64 {
    let t_max = (bin[0] / 2.0).min(bin[1] / 2.0);
    if t_max <= 0.0 {
        return 0.0;
    }

    let mut breakpoints = vec![0.0, t_max];
    for i in 0..2 {
        let t = (bin[i] - used[i]) / 2.0;
        if t > 0.0 && t < t_max {
            breakpoints.push(t);
        }
    }
    breakpoints.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let mut value = 0.0;
    for window in breakpoints.windows(2) {
        let t1 = window[0];
        let t2 = window[1];
        if t2 <= t1 {
            continue;
        }
        value += (t2 - t1) / 6.0
            * (shrunk_leftover(bin, used, t1)
                + 4.0 * shrunk_leftover(bin, used, (t1 + t2) / 2.0)
                + shrunk_leftover(bin, used, t2));
    }
    value
}

/// Value of the leftover cut into boxes, taking the best cut order.
fn cut_leftover_value(
    bin: [f64; 2],
    used: [f64; 2],
    axes: u8,
    box_value: &dyn Fn([f64; 2]) -> f64,
) -> f64 {
    let mut best = -1.0;
    for i in 0..2 {
        if axes & (1 << i) == 0 {
            continue;
        }
        if used[i] >= bin[i] {
            continue;
        }
        let mut leftover_box = bin;
        leftover_box[i] = bin[i] - used[i].max(0.0);
        let mut rest = bin;
        rest[i] = used[i].max(0.0);
        let value =
            box_value(leftover_box) + cut_leftover_value(rest, used, axes & !(1 << i), box_value);
        if value > best {
            best = value;
        }
    }
    if best < 0.0 {
        0.0
    } else {
        best
    }
}

/// Value of a box of the given dimensions (leftover with no used box).
pub fn box_leftover_value(dimensions: [f64; 2]) -> f64 {
    depth_value(dimensions, [0.0, 0.0])
}

/// Value of the leftover of a bin minus a used box in a corner, kept whole
/// (`cut == false`) or cut into boxes (`cut == true`).
pub fn leftover_value(
    leftover_value_type: LeftoverValueType,
    bin: [f64; 2],
    used: [f64; 2],
    cut: bool,
) -> f64 {
    match leftover_value_type {
        LeftoverValueType::SquaredArea => {
            if cut {
                cut_leftover_value(bin, used, 0b11, &|box_dimensions| {
                    let area = box_dimensions[0] * box_dimensions[1];
                    area * area
                })
            } else {
                let area = leftover_area(bin, used);
                area * area
            }
        }
        LeftoverValueType::Depth => {
            if cut {
                cut_leftover_value(bin, used, 0b11, &box_leftover_value)
            } else {
                depth_value(bin, used)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squared_area_of_a_full_bin() {
        assert_eq!(
            leftover_value(
                LeftoverValueType::SquaredArea,
                [2.0, 1.0],
                [0.0, 0.0],
                false
            ),
            4.0
        );
        assert_eq!(
            leftover_value(
                LeftoverValueType::SquaredArea,
                [2.0, 1.0],
                [1.0, 1.0],
                false
            ),
            1.0
        );
    }

    #[test]
    fn depth_of_a_square_and_a_rectangle() {
        // Square s x s: s^3 / 6.
        assert!((box_leftover_value([1.0, 1.0]) - 1.0 / 6.0).abs() < 1e-12);
        // Rectangle w x h, h <= w: h^2 (3w - h) / 12.
        assert!((box_leftover_value([2.0, 1.0]) - 5.0 / 12.0).abs() < 1e-12);
    }
}
