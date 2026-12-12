//! Parameters of a `rectangleguillotine` instance.

use crate::leftover_rules::LeftoverRules;
use crate::types::{Counter, CutCost, CutOrientation, CutType, LeftoverValueType, Length};

/// Parameters of the guillotine cutting problem.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameters {
    /// Number of stages (`-1` means unlimited, resolved in `build`).
    pub number_of_stages: Counter,
    /// Cut type.
    pub cut_type: CutType,
    /// Orientation of the first stage.
    pub first_stage_orientation: CutOrientation,
    /// Minimum distance between two consecutive 1-cuts.
    pub minimum_distance_1_cuts: Length,
    /// Maximum distance between two consecutive 1-cuts (`-1`: none).
    pub maximum_distance_1_cuts: Length,
    /// Minimum distance between two consecutive 2-cuts.
    pub minimum_distance_2_cuts: Length,
    /// Maximum distance between two consecutive 2-cuts (`-1`: none).
    pub maximum_distance_2_cuts: Length,
    /// Minimum waste length.
    pub minimum_waste_length: Length,
    /// Maximum number of 1-cuts in a bin (`-1`: none).
    pub maximum_number_1_cuts: Counter,
    /// Maximum number of 2-cuts in a first-level sub-plate (`-1`: none).
    pub maximum_number_2_cuts: Counter,
    /// Whether cuts may go through defects.
    pub cut_through_defects: bool,
    /// Cut thickness.
    pub cut_thickness: Length,
    /// Value of the leftovers.
    pub leftover_value_type: LeftoverValueType,
    /// Optional shop-defined rules for scoring reusable leftovers.
    pub leftover_rules: Option<LeftoverRules>,
    /// Costs per stage (0: bin; 1..=stages: s-cuts; one more for the extra cut).
    pub cutting_costs: Vec<CutCost>,
    /// Cost per unit of waste area, for `BinPackingCuttingCost`.
    pub waste_cost: crate::types::CuttingCost,
}

impl Default for Parameters {
    fn default() -> Self {
        Parameters {
            number_of_stages: 3,
            cut_type: CutType::NonExact,
            first_stage_orientation: CutOrientation::Vertical,
            minimum_distance_1_cuts: 0,
            maximum_distance_1_cuts: -1,
            minimum_distance_2_cuts: 0,
            maximum_distance_2_cuts: -1,
            minimum_waste_length: 0,
            maximum_number_1_cuts: -1,
            maximum_number_2_cuts: -1,
            cut_through_defects: false,
            cut_thickness: 0,
            leftover_value_type: LeftoverValueType::SquaredArea,
            leftover_rules: None,
            cutting_costs: Vec::new(),
            waste_cost: 0,
        }
    }
}
