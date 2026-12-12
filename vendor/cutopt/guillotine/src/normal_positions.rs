//! Normal positions and raster points of a dimension.
//!
//! Port of `rectangleguillotine/normal_positions.cpp` (Herz 1972;
//! Christofides and Whitlock 1977; Scheithauer and Terno 1996).

use crate::types::{Counter, Length};

/// Normal positions along a dimension, with the floor lookup table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalPositions {
    /// Increasing positions; `positions[0]` is 0.
    pub positions: Vec<Length>,
    /// For each length `x`, the index of the largest position not larger
    /// than `x`.
    pub floor: Vec<Counter>,
}

/// Compute the normal positions of `dimensions` up to `length`.
pub fn compute_normal_positions(
    dimensions: &[Length],
    length: Length,
    cut_thickness: Length,
) -> NormalPositions {
    let maximum = length + cut_thickness;
    let mut reached = vec![false; (maximum + 1).max(0) as usize];
    reached[0] = true;
    for x in 0..=maximum {
        if !reached[x as usize] {
            continue;
        }
        for dimension in dimensions {
            let next = x + dimension + cut_thickness;
            if next <= maximum {
                reached[next as usize] = true;
            }
        }
    }

    let mut positions = vec![0];
    for x in cut_thickness + 1..=maximum {
        if reached[x as usize] {
            positions.push(x - cut_thickness);
        }
    }
    let floor = build_floor(&positions, length);
    NormalPositions { positions, floor }
}

/// Compute the raster points from the normal positions.
pub fn compute_raster_points(
    normal_positions: &NormalPositions,
    length: Length,
    cut_thickness: Length,
) -> NormalPositions {
    let mut is_raster_point = vec![false; (length + 1).max(0) as usize];
    is_raster_point[0] = true;
    let last_position =
        normal_positions.positions[normal_positions.floor[length as usize] as usize];
    is_raster_point[last_position as usize] = true;
    for &position in &normal_positions.positions {
        if position == 0 {
            continue;
        }
        let rest = length - position - cut_thickness;
        if rest < 0 {
            break;
        }
        let floor_rest = normal_positions.positions[normal_positions.floor[rest as usize] as usize];
        is_raster_point[floor_rest as usize] = true;
    }

    let mut positions = Vec::new();
    for x in 0..=length {
        if is_raster_point[x as usize] {
            positions.push(x);
        }
    }
    let floor = build_floor(&positions, length);
    NormalPositions { positions, floor }
}

fn build_floor(positions: &[Length], length: Length) -> Vec<Counter> {
    let mut floor = vec![0; (length + 1).max(0) as usize];
    let mut index: Counter = 0;
    for x in 0..=length {
        while index + 1 < positions.len() as Counter && positions[(index + 1) as usize] <= x {
            index += 1;
        }
        floor[x as usize] = index;
    }
    floor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_positions_of_two_dimensions() {
        let normal = compute_normal_positions(&[5, 7], 20, 0);
        assert_eq!(normal.positions, vec![0, 5, 7, 10, 12, 14, 15, 17, 19, 20]);
        assert_eq!(normal.floor[0], 0);
        assert_eq!(normal.floor[4], 0);
        assert_eq!(normal.floor[5], 1);
        assert_eq!(normal.floor[6], 1);
        assert_eq!(normal.floor[11], 3);
        assert_eq!(normal.floor[20], 9);
    }

    #[test]
    fn normal_positions_account_for_cut_thickness() {
        let normal = compute_normal_positions(&[5], 12, 1);
        // 5 + 1 + 5 + 1 = 12; the last cut is not part of the position.
        assert_eq!(normal.positions, vec![0, 5, 11]);
        assert_eq!(normal.floor[10], 1);
        assert_eq!(normal.floor[11], 2);
    }

    #[test]
    fn raster_points_are_normal() {
        let normal = compute_normal_positions(&[3, 5], 15, 1);
        let raster = compute_raster_points(&normal, 15, 1);
        for position in &raster.positions {
            assert!(normal.positions.contains(position));
        }
        assert_eq!(raster.positions[0], 0);
    }
}
