//! Strip packing heuristic: pack items in strips, then strips in bins.
//!
//! Port of `pack_strips` from `rectangleguillotine/sequential_feasibility.cpp`.

use crate::error::Result;
use crate::instance::Instance;
use crate::solution::{Solution, SolutionBuilder};
use crate::types::{
    BinPos, Counter, CutOrientation, CutType, ItemPos, ItemTypeId, Length, Objective, TrimType,
};

#[derive(Clone, Copy)]
struct BinSpace {
    u_node_start: Length,
    u_start: Length,
    u_end: Length,
    v_node_start: Length,
    v_start: Length,
    v_end: Length,
}

#[derive(Clone, Copy)]
struct PackedItem {
    item_type_id: ItemTypeId,
    u_length: Length,
    v_length: Length,
}

#[derive(Clone, Copy)]
struct StripItem {
    item_type_id: ItemTypeId,
    u_length: Length,
    v_start: Length,
    v_length: Length,
}

struct Strip {
    u_start: Length,
    u_length: Length,
    items: Vec<StripItem>,
}

/// Pack the items into strips inside the bins.
///
/// Returns `None` when the instance has constraints the heuristic doesn't
/// handle or when not all items can be packed.
pub fn pack_strips<'a>(instance: &'a Instance) -> Result<Option<Solution<'a>>> {
    let rows = instance.objective() == Objective::OpenDimensionY;
    pack_strips_with_rows(instance, rows)
}

pub(crate) fn pack_strips_with_rows<'a>(
    instance: &'a Instance,
    rows: bool,
) -> Result<Option<Solution<'a>>> {
    let first_cut_orientation = if rows {
        CutOrientation::Horizontal
    } else {
        CutOrientation::Vertical
    };
    let parameters = instance.parameters();
    let two_stages = !instance.number_of_stages_unlimited() && parameters.number_of_stages == 2;
    if (!instance.number_of_stages_unlimited() && parameters.number_of_stages < 2)
        || parameters.cut_type == CutType::Homogenous
        || (parameters.first_stage_orientation != CutOrientation::Any
            && parameters.first_stage_orientation != first_cut_orientation)
        || instance.number_of_defects() > 0
        || instance.number_of_non_empty_stacks() != instance.number_of_item_types()
        || parameters.minimum_waste_length != 0
        || parameters.minimum_distance_1_cuts != 0
        || parameters.maximum_distance_1_cuts != -1
        || parameters.minimum_distance_2_cuts != 0
        || parameters.maximum_distance_2_cuts != -1
        || parameters.maximum_number_1_cuts != -1
        || parameters.maximum_number_2_cuts != -1
    {
        return Ok(None);
    }
    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        if !bin_type.fixed_items.is_empty() || bin_type.number_of_resources() > 0 {
            return Ok(None);
        }
    }

    let cut_thickness = parameters.cut_thickness;

    let bin_space = |bin_type: &crate::instance::BinType| -> BinSpace {
        let x_node_start = if bin_type.left_trim_type == TrimType::Hard {
            bin_type.left_trim
        } else {
            0
        };
        let y_node_start = if bin_type.bottom_trim_type == TrimType::Hard {
            bin_type.bottom_trim
        } else {
            0
        };
        let x_start = instance.x_start(bin_type);
        let y_start = instance.y_start(bin_type);
        let x_end = bin_type.rect.w - bin_type.right_trim;
        let y_end = bin_type.rect.h - bin_type.top_trim;
        if rows {
            BinSpace {
                u_node_start: y_node_start,
                u_start: y_start,
                u_end: y_end,
                v_node_start: x_node_start,
                v_start: x_start,
                v_end: x_end,
            }
        } else {
            BinSpace {
                u_node_start: x_node_start,
                u_start: x_start,
                u_end: x_end,
                v_node_start: y_node_start,
                v_start: y_start,
                v_end: y_end,
            }
        }
    };

    let mut v_length_max: Length = 0;
    for bin_pos in 0..instance.number_of_bins() {
        let space = bin_space(instance.bin_type(instance.bin_type_id(bin_pos)));
        v_length_max = v_length_max.max(space.v_end - space.v_start);
    }

    let mut items: Vec<PackedItem> = Vec::new();
    for item_type_id in 0..instance.number_of_item_types() {
        let item_type = instance.item_type(item_type_id);
        let mut item = PackedItem {
            item_type_id,
            u_length: if rows {
                item_type.rect.h
            } else {
                item_type.rect.w
            },
            v_length: if rows {
                item_type.rect.w
            } else {
                item_type.rect.h
            },
        };
        if two_stages && !rows && !item_type.oriented {
            let copies = item_type.copies.max(1);
            let estimate = |u: Length, v: Length| -> i64 {
                if v <= 0 {
                    return i64::MAX;
                }
                let per_column = (v_length_max + cut_thickness) / (v + cut_thickness);
                if per_column <= 0 {
                    return i64::MAX;
                }
                let columns = (copies + per_column - 1) / per_column;
                columns * (u + cut_thickness)
            };
            if estimate(item_type.rect.h, item_type.rect.w)
                < estimate(item_type.rect.w, item_type.rect.h)
            {
                std::mem::swap(&mut item.u_length, &mut item.v_length);
            }
        } else {
            let smaller_side_across = item.u_length <= item.v_length;
            let fits = item.v_length <= v_length_max;
            if !item_type.oriented
                && (!smaller_side_across || !fits)
                && item.u_length <= v_length_max
                && (!fits || item.v_length <= item.u_length)
            {
                std::mem::swap(&mut item.u_length, &mut item.v_length);
            }
        }
        for _ in item_type.copies_fixed..item_type.copies {
            items.push(item);
        }
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.u_length));

    let mut bins: Vec<Vec<Strip>> = Vec::new();
    let mut space = BinSpace {
        u_node_start: 0,
        u_start: 0,
        u_end: 0,
        v_node_start: 0,
        v_start: 0,
        v_end: 0,
    };
    let add_bin = |bins: &mut Vec<Vec<Strip>>, space: &mut BinSpace| -> bool {
        if bins.len() as BinPos == instance.number_of_bins() {
            return false;
        }
        bins.push(Vec::new());
        *space = bin_space(instance.bin_type(instance.bin_type_id(bins.len() as BinPos - 1)));
        true
    };
    if !add_bin(&mut bins, &mut space) {
        return Ok(None);
    }

    for item in &items {
        let mut strip_index: Option<(usize, usize)> = None;
        for (bin_pos, bin) in bins.iter().enumerate() {
            if bin_pos + 1 != bins.len() {
                continue;
            }
            for (strip_pos, strip) in bin.iter().enumerate() {
                let next_v = match strip.items.last() {
                    None => space.v_start,
                    Some(last) => last.v_start + last.v_length + cut_thickness,
                };
                let width_fits = if two_stages {
                    item.u_length == strip.u_length
                } else {
                    item.u_length <= strip.u_length
                };
                if width_fits && next_v + item.v_length <= space.v_end {
                    strip_index = Some((bin_pos, strip_pos));
                    break;
                }
            }
        }
        if let Some((bin_pos, strip_pos)) = strip_index {
            let strip = &mut bins[bin_pos][strip_pos];
            let v_start = match strip.items.last() {
                None => space.v_start,
                Some(last) => last.v_start + last.v_length + cut_thickness,
            };
            strip.items.push(StripItem {
                item_type_id: item.item_type_id,
                u_length: item.u_length,
                v_start,
                v_length: item.v_length,
            });
            continue;
        }

        loop {
            let bin = bins.last().unwrap();
            let u_start = match bin.last() {
                None => space.u_start,
                Some(strip) => strip.u_start + strip.u_length + cut_thickness,
            };
            if u_start + item.u_length <= space.u_end
                && space.v_start + item.v_length <= space.v_end
            {
                let strip = Strip {
                    u_start,
                    u_length: item.u_length,
                    items: vec![StripItem {
                        item_type_id: item.item_type_id,
                        u_length: item.u_length,
                        v_start: space.v_start,
                        v_length: item.v_length,
                    }],
                };
                bins.last_mut().unwrap().push(strip);
                break;
            }
            if !add_bin(&mut bins, &mut space) {
                return Ok(None);
            }
        }
    }

    let mut builder = SolutionBuilder::new(instance);
    for bin_pos in 0..bins.len() as BinPos {
        let bin_type_id = instance.bin_type_id(bin_pos);
        let current_space = bin_space(instance.bin_type(bin_type_id));
        builder.add_bin(bin_type_id, 1, first_cut_orientation)?;
        for (strip_pos, strip) in bins[bin_pos as usize].iter().enumerate() {
            if strip_pos == 0 && strip.u_start > current_space.u_node_start {
                builder.add_node(1, strip.u_start - cut_thickness)?;
            }
            builder.add_node(1, strip.u_start + strip.u_length)?;
            for (item_pos, item) in strip.items.iter().enumerate() {
                if item_pos == 0 && item.v_start > current_space.v_node_start {
                    builder.add_node(2, item.v_start - cut_thickness)?;
                }
                builder.add_node(2, item.v_start + item.v_length)?;
                if !two_stages && item.u_length < strip.u_length {
                    builder.add_node(3, strip.u_start + item.u_length)?;
                }
                builder.set_last_node_item(item.item_type_id)?;
            }
        }
    }
    let solution = builder.build()?;
    if solution.full() && solution.feasible() {
        Ok(Some(solution))
    } else {
        Ok(None)
    }
}

// Keep the aliases used by the ported signatures documented.
#[allow(dead_code)]
fn _aliases(_count: Counter, _pos: ItemPos) {}
