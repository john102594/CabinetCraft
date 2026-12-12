//! Dual feasible functions for one-dimensional bin packing.
//!
//! Port of the single-axis subset of `onedimensional/dual_feasible_functions`
//! of PackingSolver (`5a7de6c5`), restricted to one bin type and no nesting.

/// One-dimensional bin-packing instance: one bin type and item lengths.
#[derive(Clone, Debug, Default)]
pub struct BinPackingInstance {
    pub capacity: i64,
    pub items: Vec<(i64, i64)>, // (length, copies)
}

impl BinPackingInstance {
    pub fn new(capacity: i64, items: Vec<(i64, i64)>) -> Self {
        BinPackingInstance { capacity, items }
    }
}

fn f_ccm_0(capacity: i64, k: i64, length: i64) -> i64 {
    if length > capacity - k {
        capacity
    } else if length < k {
        0
    } else {
        length
    }
}

fn f_ccm_1(capacity: i64, k: i64, length: i64, value: i64) -> i64 {
    if length > capacity / 2 {
        value
    } else if length < k {
        0
    } else {
        1
    }
}

fn f_ccm_2(capacity: i64, k: i64, length: i64) -> i64 {
    if length > capacity / 2 {
        2 * (capacity / k - (capacity - length) / k)
    } else if length == capacity / 2 && capacity % 2 == 0 {
        capacity / k
    } else {
        2 * (length / k)
    }
}

fn greedy_maximum_cardinality(capacity: i64, pool: &[(i64, i64)]) -> i64 {
    let mut used = 0;
    let mut count = 0;
    for (length, copies) in pool {
        if used + copies * length < capacity {
            used += copies * length;
            count += copies;
        } else {
            count += (capacity - used) / length;
            break;
        }
    }
    count
}

fn item_coefficient(
    length: i64,
    family: usize,
    k: i64,
    capacity: i64,
    full_cardinality: i64,
    excluded_cardinality: &[(i64, i64)],
) -> i64 {
    match family {
        0 => f_ccm_0(capacity, k, length),
        1 => {
            if length > capacity / 2 {
                let excluded = excluded_cardinality
                    .iter()
                    .find(|(value, _)| *value == length)
                    .map(|(_, cardinality)| *cardinality)
                    .unwrap_or(0);
                f_ccm_1(capacity, k, length, full_cardinality - excluded)
            } else {
                f_ccm_1(capacity, k, length, 0)
            }
        }
        _ => f_ccm_2(capacity, k, length),
    }
}

/// Lower bound on the number of bins, as upstream
/// `dual_feasible_functions` for `Objective::BinPacking`.
pub fn bin_packing_bound(instance: &BinPackingInstance) -> i64 {
    let capacity = instance.capacity;
    if capacity <= 0 {
        return 0;
    }
    let mut breakpoints = Vec::new();
    let mut big_values = Vec::new();
    for &(length, _) in &instance.items {
        if length > capacity {
            continue;
        }
        if length == capacity {
            // Nothing to add.
        } else if length <= capacity / 2 {
            breakpoints.push(length);
        } else {
            breakpoints.push(capacity - length);
        }
        if length > capacity / 2 {
            big_values.push(length);
        }
    }
    if capacity / 2 > 0 {
        breakpoints.push(capacity / 2);
    }
    breakpoints.sort_unstable();
    breakpoints.dedup();
    big_values.sort_unstable();
    big_values.dedup();

    let mut full_cardinality = Vec::with_capacity(breakpoints.len());
    let mut excluded_cardinality: Vec<Vec<(i64, i64)>> = Vec::with_capacity(breakpoints.len());
    for &k in &breakpoints {
        let mut pool: Vec<(i64, i64)> = instance
            .items
            .iter()
            .filter(|(length, copies)| *copies > 0 && k <= *length && *length <= capacity / 2)
            .map(|(length, copies)| (*length, *copies))
            .collect();
        pool.sort_unstable();
        full_cardinality.push(greedy_maximum_cardinality(capacity, &pool));
        let excluded: Vec<(i64, i64)> = big_values
            .iter()
            .map(|&big_value| {
                (
                    big_value,
                    greedy_maximum_cardinality(capacity - big_value, &pool),
                )
            })
            .collect();
        excluded_cardinality.push(excluded);
    }

    let mut bound = 0;
    for (k_pos, &k) in breakpoints.iter().enumerate() {
        let f_bin = [
            f_ccm_0(capacity, k, capacity),
            f_ccm_1(capacity, k, capacity, full_cardinality[k_pos]),
            f_ccm_2(capacity, k, capacity),
        ];
        let mut sums = [0i64; 3];
        for (family, sum) in sums.iter_mut().enumerate() {
            for &(length, copies) in &instance.items {
                let coefficient = item_coefficient(
                    length,
                    family,
                    k,
                    capacity,
                    full_cardinality[k_pos],
                    &excluded_cardinality[k_pos],
                );
                *sum += copies * coefficient;
            }
        }
        for family in 0..3 {
            if f_bin[family] <= 0 {
                continue;
            }
            let combo = (sums[family] as f64 / f_bin[family] as f64).ceil() as i64;
            bound = bound.max(combo);
        }
    }
    bound
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg_next(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *state
    }

    fn exact_bin_packing(capacity: i64, item_lengths: &[i64]) -> i64 {
        let mut lengths = item_lengths.to_vec();
        lengths.sort_unstable_by(|left, right| right.cmp(left));
        fn recurse(capacity: i64, lengths: &[i64], index: usize, bins: &mut Vec<i64>) -> i64 {
            if index == lengths.len() {
                return bins.len() as i64;
            }
            let length = lengths[index];
            let mut best = i64::MAX;
            let mut tried_loads: Vec<i64> = Vec::new();
            for bin_index in 0..bins.len() {
                let load = bins[bin_index];
                if load + length > capacity || tried_loads.contains(&load) {
                    continue;
                }
                tried_loads.push(load);
                bins[bin_index] += length;
                best = best.min(recurse(capacity, lengths, index + 1, bins));
                bins[bin_index] -= length;
            }
            bins.push(length);
            best = best.min(recurse(capacity, lengths, index + 1, bins));
            bins.pop();
            best
        }
        recurse(capacity, &lengths, 0, &mut Vec::new())
    }

    #[test]
    fn known_bounds() {
        assert_eq!(
            bin_packing_bound(&BinPackingInstance::new(10, vec![(6, 2)])),
            2
        );
        assert_eq!(
            bin_packing_bound(&BinPackingInstance::new(10, vec![(5, 4)])),
            2
        );
        assert_eq!(
            bin_packing_bound(&BinPackingInstance::new(10, vec![(3, 6)])),
            2
        );
    }

    #[test]
    fn bound_is_valid_on_random_instances() {
        let mut state = 0x1234_5678_9abc_def0;
        for _ in 0..200 {
            let capacity = 5 + (lcg_next(&mut state) % 20) as i64;
            let number_of_items = 1 + (lcg_next(&mut state) % 9) as usize;
            let mut lengths = Vec::new();
            for _ in 0..number_of_items {
                lengths.push(1 + (lcg_next(&mut state) % capacity as u64) as i64);
            }
            let items = lengths.iter().map(|length| (*length, 1)).collect();
            let bound = bin_packing_bound(&BinPackingInstance::new(capacity, items));
            let optimum = exact_bin_packing(capacity, &lengths);
            assert!(bound <= optimum, "{} > {}", bound, optimum);
            assert!(bound >= 0);
        }
    }
}
