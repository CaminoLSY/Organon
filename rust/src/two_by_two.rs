//! Exact two-by-two event overlap bounds and crossed-factor effects.
//!
//! Mirrors `tests/oracle/two_by_two.py`: integer overlap
//! bounds with witness tables, and exact rational contrasts with missing
//! cells (`?` / `null`). No floating point is used anywhere in this module.

use crate::rational::{fraction_json_value, parse_rational};
use crate::ToolError;
use num_rational::BigRational;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Sharp bounds on the overlap `both` and witness tables for each endpoint.
///
/// `total` units carry one binary status per event. Only counts of the same
/// units are combined. Returns `{both_range: [low, high], attaining_tables: [...]}`.
pub fn event_counts_value(
    total: i64,
    a: i64,
    b: i64,
    either: Option<i64>,
    discordant: Option<i64>,
) -> Result<Value, ToolError> {
    let counts = [Some(a), Some(b), either, discordant];
    if total < 0 || counts.iter().flatten().any(|x| *x < 0 || *x > total) {
        return Err(ToolError::invalid(
            "Each observed count must be between zero and the common population size.",
        ));
    }
    let mut low = i64::max(0, a + b - total);
    let mut high = i64::min(a, b);
    let mut observed_both: BTreeSet<i64> = BTreeSet::new();
    if let Some(either_count) = either {
        observed_both.insert(a + b - either_count);
    }
    if let Some(discordant_count) = discordant {
        let twice = a + b - discordant_count;
        if twice % 2 != 0 {
            return Err(ToolError::invalid(
                "Marginals and discordant count imply a noninteger overlap.",
            ));
        }
        observed_both.insert(twice / 2);
    }
    if !observed_both.is_empty() {
        if observed_both.len() != 1 {
            return Err(ToolError::invalid("The two joint readings disagree."));
        }
        let overlap = *observed_both.iter().next().expect("one reading");
        if !(low <= overlap && overlap <= high) {
            return Err(ToolError::invalid(
                "The joint reading is incompatible with the marginals.",
            ));
        }
        low = overlap;
        high = overlap;
    }
    let mut tables = Vec::new();
    for overlap in BTreeSet::from([low, high]) {
        tables.push(json!({
            "both": overlap,
            "a_only": a - overlap,
            "b_only": b - overlap,
            "neither": total - a - b + overlap,
        }));
    }
    Ok(json!({"both_range": [low, high], "attaining_tables": tables}))
}

fn difference(end: &Option<BigRational>, start: &Option<BigRational>) -> Option<BigRational> {
    match (start, end) {
        (Some(start_value), Some(end_value)) => Some(end_value - start_value),
        _ => None,
    }
}

fn optional_json(value: Option<BigRational>) -> Value {
    match value {
        Some(number) => fraction_json_value(&number),
        None => Value::Null,
    }
}

/// Signed differences on one additive scale for two crossed factors.
///
/// `first` and `second` are `(baseline, changed)` pairs in the same order.
pub fn crossed_effects_value(
    first: [Option<BigRational>; 2],
    second: [Option<BigRational>; 2],
) -> Result<Value, ToolError> {
    if first.iter().all(Option::is_none) && second.iter().all(Option::is_none) {
        return Err(ToolError::invalid("Supply at least one observed cell."));
    }
    let at_first = difference(&first[1], &first[0]);
    let at_second = difference(&second[1], &second[0]);
    let interaction = match (&at_second, &at_first) {
        (Some(second_change), Some(first_change)) => Some(second_change - first_change),
        _ => None,
    };
    Ok(json!({
        "changed_minus_baseline_at_fixed_level": {
            "first": optional_json(at_first),
            "second": optional_json(at_second),
        },
        "second_minus_first_within_arm": {
            "baseline": optional_json(difference(&second[0], &first[0])),
            "changed": optional_json(difference(&second[1], &first[1])),
        },
        "changed_second_minus_baseline_first": optional_json(difference(&second[1], &first[0])),
        "additive_interaction": optional_json(interaction),
    }))
}

/// Parse a CLI cell token: `?`, `none` or `null` mean unobserved; anything
/// else is an exact fraction or decimal literal.
pub fn parse_cell_token(token: &str) -> Result<Option<BigRational>, ToolError> {
    let trimmed = token.trim();
    if trimmed == "?"
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("null")
    {
        return Ok(None);
    }
    parse_rational(trimmed).map(Some).map_err(|_| {
        ToolError::invalid(format!(
            "Invalid cell value {token:?}: use a finite number, a fraction p/q, ? or null for an unobserved cell."
        ))
    })
}

/// Parse a JSON cell: `null`, string token or JSON number.
pub fn parse_cell_json(value: &Value) -> Result<Option<BigRational>, ToolError> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => parse_cell_token(text),
        Value::Number(number) => parse_rational(&number.to_string()).map(Some).map_err(|_| {
            ToolError::invalid(format!(
                "Invalid cell value {number}: use a finite number, fraction or ? for an unobserved cell."
            ))
        }),
        other => Err(ToolError::invalid(format!(
            "Cell values must be strings, numbers or null; got {other}."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rational::parse_rational;
    use num_bigint::BigInt;

    fn cell(text: &str) -> Option<BigRational> {
        parse_cell_token(text).unwrap()
    }

    #[test]
    fn event_counts_bounds_and_witness_tables() {
        let bounded = event_counts_value(100, 40, 30, None, None).unwrap();
        assert_eq!(bounded["both_range"], json!([0, 30]));
        assert_eq!(
            bounded["attaining_tables"],
            json!([
                {"both": 0, "a_only": 40, "b_only": 30, "neither": 30},
                {"both": 30, "a_only": 10, "b_only": 0, "neither": 60},
            ])
        );

        let observed = event_counts_value(100, 40, 30, Some(55), None).unwrap();
        assert_eq!(observed["both_range"], json!([15, 15]));
        assert_eq!(
            observed["attaining_tables"],
            json!([{"both": 15, "a_only": 25, "b_only": 15, "neither": 45}])
        );

        // discordant = a + b - 2 * overlap => overlap = 10.
        let discordant = event_counts_value(100, 40, 30, None, Some(50)).unwrap();
        assert_eq!(discordant["both_range"], json!([10, 10]));

        // Both readings agree: either=50 => both=20; discordant=30 => (70-30)/2=20.
        let both = event_counts_value(100, 40, 30, Some(50), Some(30)).unwrap();
        assert_eq!(both["both_range"], json!([20, 20]));

        // Empty population is a valid degenerate table.
        let empty = event_counts_value(0, 0, 0, None, None).unwrap();
        assert_eq!(empty["both_range"], json!([0, 0]));
        assert_eq!(empty["attaining_tables"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn event_counts_rejects_inconsistent_inputs() {
        // Negative or out-of-population counts.
        assert!(event_counts_value(-1, 0, 0, None, None).is_err());
        assert!(event_counts_value(10, -1, 0, None, None).is_err());
        assert!(event_counts_value(10, 11, 0, None, None).is_err());
        assert!(event_counts_value(10, 5, 5, Some(11), None).is_err());
        // either=55 implies both=15, discordant=50 implies both=10: disagree.
        assert!(event_counts_value(100, 40, 30, Some(55), Some(50)).is_err());
        // Parity: a + b - discordant = 3 + 4 - 2 = 5 is odd.
        assert!(event_counts_value(10, 3, 4, None, Some(2)).is_err());
        // Negative parity edge: a + b - discordant = 1 + 1 - 5 = -3.
        assert!(event_counts_value(10, 1, 1, None, Some(5)).is_err());
        // Joint reading incompatible with marginals: overlap = 3 + 4 - 2 = 5 > 3.
        assert!(event_counts_value(10, 3, 4, Some(2), None).is_err());
    }

    #[test]
    fn crossed_effects_are_exact_rationals() {
        let out =
            crossed_effects_value([cell("1/2"), cell("3/4")], [cell("1/2"), cell("1")]).unwrap();
        assert_eq!(
            out["changed_minus_baseline_at_fixed_level"]["first"],
            json!("1/4")
        );
        assert_eq!(
            out["changed_minus_baseline_at_fixed_level"]["second"],
            json!("1/2")
        );
        assert_eq!(out["second_minus_first_within_arm"]["baseline"], json!(0));
        assert_eq!(
            out["second_minus_first_within_arm"]["changed"],
            json!("1/4")
        );
        assert_eq!(out["changed_second_minus_baseline_first"], json!("1/2"));
        assert_eq!(out["additive_interaction"], json!("1/4"));

        // A missed cell propagates as null rather than a rounded number.
        let partial =
            crossed_effects_value([cell("1/2"), cell("?")], [cell("0.5"), cell("1")]).unwrap();
        assert_eq!(
            partial["changed_minus_baseline_at_fixed_level"]["first"],
            Value::Null
        );
        assert_eq!(
            partial["changed_minus_baseline_at_fixed_level"]["second"],
            json!("1/2")
        );
        assert_eq!(
            partial["second_minus_first_within_arm"]["baseline"],
            json!(0)
        );
        assert_eq!(
            partial["second_minus_first_within_arm"]["changed"],
            Value::Null
        );
        assert_eq!(partial["changed_second_minus_baseline_first"], json!("1/2"));
        assert_eq!(partial["additive_interaction"], Value::Null);

        // Decimals and integers normalise to exact fractions; integers serialize as numbers.
        let decimals =
            crossed_effects_value([cell("0.1"), cell("0.3")], [cell("0.2"), cell("0.65")]).unwrap();
        assert_eq!(
            decimals["changed_minus_baseline_at_fixed_level"]["first"],
            json!("1/5")
        );
        assert_eq!(
            decimals["changed_minus_baseline_at_fixed_level"]["second"],
            json!("9/20")
        );
        assert_eq!(decimals["additive_interaction"], json!("1/4"));

        assert!(crossed_effects_value([cell("?"), cell("?")], [cell("?"), cell("?")]).is_err());
    }

    #[test]
    fn cell_tokens_parse_fractions_decimals_and_missing_markers() {
        assert_eq!(
            cell("1/2"),
            Some(BigRational::new(BigInt::from(1), BigInt::from(2)))
        );
        assert_eq!(cell("-3/4"), Some(parse_rational("-3/4").unwrap()));
        assert_eq!(cell("1e-3"), Some(parse_rational("1/1000").unwrap()));
        assert_eq!(cell("?"), None);
        assert_eq!(cell("none"), None);
        assert_eq!(cell("null"), None);
        assert!(parse_cell_token("1/0").is_err());
        assert!(parse_cell_token("abc").is_err());
        assert!(parse_cell_json(&json!([1])).is_err());
        assert_eq!(
            parse_cell_json(&json!(0.25)).unwrap(),
            Some(parse_rational("1/4").unwrap())
        );
        assert_eq!(parse_cell_json(&Value::Null).unwrap(), None);
    }
}
