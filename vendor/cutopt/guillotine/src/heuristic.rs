//! A simple greedy guillotine packer.
//!
//! This is a Rust-native bridge until the upstream tree searches are ported:
//! it places items at the bottom-left corner of the largest free rectangle,
//! splits the rectangle guillotine-style, and reconstructs the cut tree with
//! [`build_guillotine_solution`]. It supports bin packing and knapsack on
//! instances without defects or resources.

use crate::error::{Error, Result};
use crate::instance::Instance;
use crate::post_process::build_guillotine_solution;
use crate::solution::Solution;
use crate::types::{BinTypeId, ItemPos, ItemTypeId, Length, Objective, Profit};

#[derive(Clone, Copy, Debug)]
struct FreeRect {
    l: Length,
    b: Length,
    w: Length,
    h: Length,
}

/// Optimize an instance with the greedy packer.
pub fn optimize_greedy<'a>(instance: &'a Instance) -> Result<Solution<'a>> {
    match instance.objective() {
        Objective::BinPacking | Objective::Knapsack => {}
        objective => {
            return Err(Error::unsupported(format!(
                "greedy optimizer does not support objective \"{}\"",
                objective
            )))
        }
    }

    for bin_type_id in 0..instance.number_of_bin_types() {
        let bin_type = instance.bin_type(bin_type_id);
        if !bin_type.defects.is_empty() {
            return Err(Error::unsupported(
                "greedy optimizer does not support defects yet",
            ));
        }
        if bin_type.number_of_resources() > 0 {
            return Err(Error::unsupported(
                "greedy optimizer does not support resources yet",
            ));
        }
    }

    let mut remaining: Vec<ItemPos> = instance
        .item_types()
        .iter()
        .map(|item_type| item_type.copies)
        .collect();
    let mut result = Solution::new(instance);

    for bin_type_id in 0..instance.number_of_bin_types() {
        let copies = instance.bin_type(bin_type_id).copies;
        for _ in 0..copies {
            if remaining.iter().all(|&copies| copies == 0) {
                break;
            }
            let placements = pack_bin(instance, bin_type_id, &mut remaining);
            if placements.is_empty() {
                continue;
            }
            let bin_solution = build_guillotine_solution(instance, bin_type_id, &placements);
            if bin_solution.number_of_different_bins() == 0 {
                return Err(Error::invalid(
                    "greedy placements could not be rebuilt as a guillotine tree",
                ));
            }
            result.append_bin(&bin_solution, 0, 1);
        }
    }

    Ok(result)
}

fn pack_bin(
    instance: &Instance,
    bin_type_id: BinTypeId,
    remaining: &mut [ItemPos],
) -> Vec<crate::post_process::ItemPlacement> {
    let bin_type = instance.bin_type(bin_type_id);
    let left = bin_type.left_trim;
    let bottom = bin_type.bottom_trim;
    let right = bin_type.rect.w - bin_type.right_trim;
    let top = bin_type.rect.h - bin_type.top_trim;
    if right <= left || top <= bottom {
        return Vec::new();
    }

    let mut free_rectangles = vec![FreeRect {
        l: left,
        b: bottom,
        w: right - left,
        h: top - bottom,
    }];
    let mut placements = Vec::new();
    let cut_thickness = instance.parameters().cut_thickness;

    loop {
        let mut best: Option<(Profit, Length, usize, ItemTypeId, bool, Length, Length)> = None;

        for (rect_index, rect) in free_rectangles.iter().enumerate() {
            for item_type_id in 0..instance.number_of_item_types() {
                if remaining[item_type_id as usize] <= 0 {
                    continue;
                }
                let item_type = instance.item_type(item_type_id);
                if !stack_ready(instance, item_type_id, remaining) {
                    continue;
                }
                if item_type.profit <= 0.0 && instance.objective() == Objective::Knapsack {
                    continue;
                }
                for rotate in [false, true] {
                    if rotate && item_type.oriented {
                        continue;
                    }
                    let width = item_type.width(rotate);
                    let height = item_type.height(rotate);
                    if width > rect.w || height > rect.h {
                        continue;
                    }
                    let score = if instance.objective() == Objective::Knapsack {
                        item_type.profit
                    } else {
                        item_type.area() as Profit
                    };
                    let short_side = (rect.w - width).min(rect.h - height);
                    let better = match best {
                        None => true,
                        Some((best_score, best_short, ..)) => {
                            score > best_score || (score == best_score && short_side < best_short)
                        }
                    };
                    if better {
                        best = Some((
                            score,
                            short_side,
                            rect_index,
                            item_type_id,
                            rotate,
                            width,
                            height,
                        ));
                    }
                }
            }
        }

        let Some((_, _, rect_index, item_type_id, _rotate, width, height)) = best else {
            break;
        };
        let rect = free_rectangles[rect_index];

        placements.push(crate::post_process::ItemPlacement {
            item_type_id,
            l: rect.l,
            r: rect.l + width,
            b: rect.b,
            t: rect.b + height,
        });
        remaining[item_type_id as usize] -= 1;
        free_rectangles.swap_remove(rect_index);

        let right_width = rect.w - width - cut_thickness;
        let top_height = rect.h - height - cut_thickness;
        if rect.w - width >= rect.h - height {
            if right_width > 0 {
                free_rectangles.push(FreeRect {
                    l: rect.l + width + cut_thickness,
                    b: rect.b,
                    w: right_width,
                    h: rect.h,
                });
            }
            if top_height > 0 {
                free_rectangles.push(FreeRect {
                    l: rect.l,
                    b: rect.b + height + cut_thickness,
                    w: width,
                    h: top_height,
                });
            }
        } else {
            if top_height > 0 {
                free_rectangles.push(FreeRect {
                    l: rect.l,
                    b: rect.b + height + cut_thickness,
                    w: rect.w,
                    h: top_height,
                });
            }
            if right_width > 0 {
                free_rectangles.push(FreeRect {
                    l: rect.l + width + cut_thickness,
                    b: rect.b,
                    w: right_width,
                    h: height,
                });
            }
        }
    }

    placements
}

fn stack_ready(instance: &Instance, item_type_id: ItemTypeId, remaining: &[ItemPos]) -> bool {
    let item_type = instance.item_type(item_type_id);
    if item_type.stack_pos == 0 {
        return true;
    }
    let predecessor = instance.item(item_type.stack_id, item_type.stack_pos - 1);
    remaining[predecessor as usize] == 0
}
