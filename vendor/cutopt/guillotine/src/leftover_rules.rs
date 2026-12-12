//! Configurable rules for scoring reusable leftovers ("retales").
//!
//! The guillotine solver keeps the upstream leftover valuation (`depth` or
//! `squared-area`).  A shop may instead want to decide whether an unused
//! rectangle is reusable according to its own dimensions, for example:
//!
//! ```json
//! {
//!   "rules": [
//!     {"name": "tira",   "min_width": 70,  "min_length": 1000, "value_per_m2": 1.0},
//!     {"name": "cuadro", "min_width": 250, "min_length": 250,  "value_per_m2": 0.8}
//!   ]
//! }
//! ```
//!
//! A rectangle matches a rule if one of its orientations satisfies both
//! minimum dimensions.  Its score is its area in m² multiplied by the rule's
//! `value_per_m2`; if several rules match, the highest score is used.  The
//! score is summed over the unused rectangular leaves of the cut tree, so a
//! bigger reusable leftover is always worth more than a smaller one under the
//! same rule.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

fn default_value_per_m2() -> f64 {
    1.0
}

/// One shop-defined reusable-leftover rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftoverRule {
    /// Optional label, only used for diagnostics/JSON.
    #[serde(default)]
    pub name: String,
    /// Minimum dimension along one side, in mm.
    pub min_width: i64,
    /// Minimum dimension along the other side, in mm.
    pub min_length: i64,
    /// Score multiplier per square metre of leftover.
    #[serde(default = "default_value_per_m2")]
    pub value_per_m2: f64,
}

/// A list of shop-defined reusable-leftover rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftoverRules {
    /// Rules evaluated independently against every unused rectangle.
    pub rules: Vec<LeftoverRule>,
}

impl LeftoverRules {
    /// Read rules from a JSON file.
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let content = fs::read_to_string(path).map_err(|error| Error::io(path, error))?;
        Self::from_json_str(&content).map_err(|error| match error {
            Error::Invalid(message) => Error::invalid(format!("{}: {}", path.display(), message)),
            other => other,
        })
    }

    /// Parse rules from a JSON string.
    pub fn from_json_str(content: &str) -> Result<Self> {
        let rules: LeftoverRules = serde_json::from_str(content)
            .map_err(|error| Error::invalid(format!("invalid leftover rules JSON: {error}")))?;
        rules.validate()?;
        Ok(rules)
    }

    /// Check that the rules are usable.
    pub fn validate(&self) -> Result<()> {
        if self.rules.is_empty() {
            return Err(Error::invalid(
                "leftover rules must contain at least one rule",
            ));
        }
        for (index, rule) in self.rules.iter().enumerate() {
            if rule.min_width <= 0 || rule.min_length <= 0 {
                return Err(Error::invalid(format!(
                    "leftover rule {} must have positive min_width and min_length",
                    index
                )));
            }
            if !rule.value_per_m2.is_finite() || rule.value_per_m2 < 0.0 {
                return Err(Error::invalid(format!(
                    "leftover rule {} must have a finite non-negative value_per_m2",
                    index
                )));
            }
        }
        Ok(())
    }

    /// Score a rectangular leftover of `width` × `height` mm.
    ///
    /// Both orientations are accepted.  Returns `0.0` if no rule matches.
    pub fn score_rectangle(&self, width: i64, height: i64) -> f64 {
        if width <= 0 || height <= 0 {
            return 0.0;
        }
        let mut best = 0.0_f64;
        for rule in &self.rules {
            let matches = (width >= rule.min_width && height >= rule.min_length)
                || (height >= rule.min_width && width >= rule.min_length);
            if !matches {
                continue;
            }
            let area_m2 = (width as f64) * (height as f64) / 1_000_000.0;
            best = best.max(area_m2 * rule.value_per_m2);
        }
        best
    }

    /// Dimensions of the best-matching rule, for diagnostics.
    pub fn best_rule(&self, width: i64, height: i64) -> Option<&LeftoverRule> {
        let mut best: Option<(&LeftoverRule, f64)> = None;
        for rule in &self.rules {
            let matches = (width >= rule.min_width && height >= rule.min_length)
                || (height >= rule.min_width && width >= rule.min_length);
            if !matches {
                continue;
            }
            let score = (width as f64) * (height as f64) / 1_000_000.0 * rule.value_per_m2;
            if best.is_none() || score > best.unwrap().1 {
                best = Some((rule, score));
            }
        }
        best.map(|(rule, _)| rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop_rules() -> LeftoverRules {
        LeftoverRules::from_json_str(
            r#"{
                "rules": [
                    {"name": "tira", "min_width": 70, "min_length": 1000, "value_per_m2": 1.0},
                    {"name": "cuadro", "min_width": 250, "min_length": 250, "value_per_m2": 0.8}
                ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn parses_the_shop_rules() {
        let rules = shop_rules();
        assert_eq!(rules.rules.len(), 2);
        assert_eq!(rules.rules[0].name, "tira");
        assert_eq!(rules.rules[1].min_width, 250);
    }

    #[test]
    fn scores_long_strips_and_squares() {
        let rules = shop_rules();
        // 930 x 2150: long strip, area 1.9995 m².
        assert!((rules.score_rectangle(930, 2150) - 1.9995).abs() < 1e-9);
        // Rotated long strip.
        assert!((rules.score_rectangle(2150, 70) - 0.1505).abs() < 1e-9);
        // Square rule.
        assert!((rules.score_rectangle(250, 250) - 0.05).abs() < 1e-9);
        // Too small for either rule.
        assert_eq!(rules.score_rectangle(249, 249), 0.0);
        // 70 x 1000 is the exact long-strip threshold.
        assert!(rules.score_rectangle(70, 1000) > 0.0);
    }

    #[test]
    fn larger_leftovers_score_more() {
        let rules = shop_rules();
        assert!(rules.score_rectangle(930, 2150) > rules.score_rectangle(500, 500));
    }

    #[test]
    fn rejects_empty_or_invalid_rules() {
        assert!(LeftoverRules::from_json_str(r#"{"rules":[]}"#).is_err());
        assert!(
            LeftoverRules::from_json_str(r#"{"rules":[{"min_width":0,"min_length":1000}]}"#)
                .is_err()
        );
        assert!(LeftoverRules::from_json_str(
            r#"{"rules":[{"min_width":70,"min_length":1000,"value_per_m2":-1}]}"#
        )
        .is_err());
    }

    #[test]
    fn reads_a_rules_file() {
        let path = std::env::temp_dir().join(format!(
            "guillotine-leftover-rules-{}.json",
            std::process::id()
        ));
        std::fs::write(&path, r#"{"rules":[{"min_width":70,"min_length":1000}]}"#).unwrap();
        let rules = LeftoverRules::read(&path).unwrap();
        assert_eq!(rules.rules[0].min_width, 70);
        let _ = std::fs::remove_file(path);
    }
}
