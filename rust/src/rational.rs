//! Exact rational helpers shared by the statistical and two-by-two tools.
//!
//! Parsing accepts integers, `p/q` fractions and decimal or scientific
//! literals. Formatting follows Python's `Fraction`/`Decimal` display
//! conventions so differential tests against the reference scripts compare
//! equal values.

use crate::ToolError;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{Number, Value};
use std::cmp::Ordering;

/// Maximum number of decimal digits in a single literal (DoS guard).
const MAX_DECIMAL_LEN: usize = 20_000;
/// Maximum absolute decimal exponent accepted in a literal.
pub const MAX_DECIMAL_EXPONENT: i64 = 10_000;
/// Significant digits used when displaying decimal ratios (matches the
/// reference `eval_stats._json_number` decimal context).
const DISPLAY_PRECISION: usize = 34;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalError {
    Syntax,
    ExponentOutOfRange,
}

fn pow10(exp: u32) -> BigInt {
    BigInt::from(10u8).pow(exp)
}

/// Format a rational the way Python's `str(Fraction)` does: `"3/5"`, `"2"`, `"-1/4"`.
pub fn fraction_string(value: &BigRational) -> String {
    if value.denom().is_one() {
        value.numer().to_string()
    } else {
        format!("{}/{}", value.numer(), value.denom())
    }
}

/// JSON representation used by `two_by_two.exact_json`: integers become JSON
/// numbers, non-integers become `"p/q"` strings.
pub fn fraction_json_value(value: &BigRational) -> Value {
    if value.denom().is_one() {
        match value.numer().to_i64() {
            Some(integer) => Value::from(integer),
            None => Value::String(value.numer().to_string()),
        }
    } else {
        Value::String(fraction_string(value))
    }
}

/// Parse a decimal/scientific literal into an exact rational.
///
/// The decimal exponent of the literal (explicit exponent minus fractional
/// digits, like `Decimal.as_tuple().exponent`) must stay within
/// `±MAX_DECIMAL_EXPONENT`.
pub fn parse_decimal_rational(text: &str) -> Result<BigRational, DecimalError> {
    let s = text.trim();
    if s.is_empty() || s.len() > MAX_DECIMAL_LEN {
        return Err(DecimalError::Syntax);
    }
    let bytes = s.as_bytes();
    let mut index = 0usize;
    let mut negative = false;
    if bytes[index] == b'+' || bytes[index] == b'-' {
        negative = bytes[index] == b'-';
        index += 1;
    }
    let mut digits = String::new();
    let mut fraction_digits: i64 = 0;
    let mut seen_digit = false;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        digits.push(bytes[index] as char);
        index += 1;
        seen_digit = true;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            digits.push(bytes[index] as char);
            fraction_digits += 1;
            index += 1;
            seen_digit = true;
        }
    }
    if !seen_digit {
        return Err(DecimalError::Syntax);
    }
    let mut explicit_exponent: i64 = 0;
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        let mut exponent_negative = false;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            exponent_negative = bytes[index] == b'-';
            index += 1;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return Err(DecimalError::Syntax);
        }
        let parsed: i64 = s[start..index].parse().unwrap_or(i64::MAX / 4);
        explicit_exponent = if exponent_negative { -parsed } else { parsed };
    }
    if index != bytes.len() {
        return Err(DecimalError::Syntax);
    }
    let exponent = explicit_exponent.saturating_sub(fraction_digits);
    if exponent.abs() > MAX_DECIMAL_EXPONENT {
        return Err(DecimalError::ExponentOutOfRange);
    }
    let coefficient = BigInt::parse_bytes(digits.as_bytes(), 10).ok_or(DecimalError::Syntax)?;
    let (mut numerator, denominator) = if exponent >= 0 {
        (coefficient * pow10(exponent as u32), BigInt::one())
    } else {
        (coefficient, pow10((-exponent) as u32))
    };
    if negative {
        numerator = -numerator;
    }
    Ok(BigRational::new(numerator, denominator))
}

/// Parse a finite, nonnegative decimal literal with the reference error message.
pub fn parse_nonnegative_decimal(text: &str) -> Result<BigRational, ToolError> {
    let trimmed = text.trim();
    if trimmed.starts_with('-') {
        return Err(ToolError::invalid(
            "Expected a finite nonnegative decimal with exponent within ±10000.",
        ));
    }
    match parse_decimal_rational(trimmed) {
        Ok(value) if !value.is_negative() => Ok(value),
        Ok(_) => Err(ToolError::invalid(
            "Expected a finite nonnegative decimal with exponent within ±10000.",
        )),
        Err(DecimalError::ExponentOutOfRange) => Err(ToolError::invalid(
            "Expected a finite nonnegative decimal with exponent within ±10000.",
        )),
        Err(DecimalError::Syntax) => Err(ToolError::invalid(format!("Invalid decimal: {trimmed}"))),
    }
}

/// Parse `p/q` or a decimal literal into an exact rational (general sign).
pub fn parse_rational(text: &str) -> Result<BigRational, String> {
    let trimmed = text.trim();
    if let Some((numerator_text, denominator_text)) = trimmed.split_once('/') {
        let numerator: BigInt = numerator_text
            .trim()
            .parse()
            .map_err(|_| "invalid numerator in fraction".to_string())?;
        let denominator: BigInt = denominator_text
            .trim()
            .parse()
            .map_err(|_| "invalid denominator in fraction".to_string())?;
        if denominator.is_zero() {
            return Err("division by zero in fraction".to_string());
        }
        return Ok(BigRational::new(numerator, denominator));
    }
    parse_decimal_rational(trimmed).map_err(|err| match err {
        DecimalError::Syntax => "invalid decimal literal".to_string(),
        DecimalError::ExponentOutOfRange => "decimal exponent out of range".to_string(),
    })
}

fn format_decimal(coefficient: &BigInt, exponent: i64) -> String {
    debug_assert!(!coefficient.is_negative());
    let digits = coefficient.to_string();
    if digits == "0" {
        return "0".to_string();
    }
    let length = digits.len() as i64;
    let adjusted = exponent + length - 1;
    if exponent > 0 || adjusted < -6 {
        let mantissa = if digits.len() == 1 {
            digits
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        let sign = if adjusted >= 0 { '+' } else { '-' };
        format!("{}E{}{}", mantissa, sign, adjusted.abs())
    } else if exponent >= 0 {
        format!("{}{}", digits, "0".repeat(exponent as usize))
    } else {
        let point = length + exponent;
        if point > 0 {
            format!(
                "{}.{}",
                &digits[..point as usize],
                &digits[point as usize..]
            )
        } else {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        }
    }
}

fn round_digit_string(digits: &str, precision: usize) -> (BigInt, i64) {
    // Rounds a positive decimal digit string to `precision` significant digits
    // using round-half-even. Returns the (possibly carried) coefficient and the
    // decimal exponent of the dropped suffix.
    let length = digits.len() as i64;
    debug_assert!(digits.len() > precision);
    let kept = &digits[..precision];
    let dropped = &digits[precision..];
    let mut coefficient: BigInt = kept.parse().expect("digits parse");
    let first = dropped.as_bytes()[0];
    let round_up = if first > b'5' {
        true
    } else if first < b'5' {
        false
    } else if dropped.as_bytes()[1..].iter().any(|byte| *byte != b'0') {
        true
    } else {
        // Exact tie: round to even.
        !(&coefficient % 2u8).is_zero()
    };
    let mut exponent = length - precision as i64;
    if round_up {
        coefficient += 1;
        if coefficient.to_string().len() > precision {
            coefficient /= 10;
            exponent += 1;
        }
    }
    (coefficient, exponent)
}

/// Emulate `Decimal(numerator) / Decimal(denominator)` with a 34-digit
/// context and return `(coefficient, exponent)` of the rounded result.
fn decimal_division(ratio: &BigRational, precision: usize) -> (BigInt, i64) {
    let numerator = ratio.numer().abs();
    let full_denominator = ratio.denom().clone();
    let mut reduced = full_denominator.clone();
    if numerator.is_zero() {
        return (BigInt::zero(), 0);
    }
    let two = BigInt::from(2u8);
    let five = BigInt::from(5u8);
    let mut twos: u32 = 0;
    let mut fives: u32 = 0;
    while (&reduced % &two).is_zero() {
        reduced /= &two;
        twos += 1;
    }
    while (&reduced % &five).is_zero() {
        reduced /= &five;
        fives += 1;
    }
    if reduced.is_one() {
        // Terminating decimal: the preferred exponent is zero, so the exact
        // result uses the natural (unpadded) exponent when it fits precision.
        let scale = twos.max(fives);
        let coefficient = numerator * two.pow(scale - twos) * five.pow(scale - fives);
        let mut exponent = -(scale as i64);
        let mut digits = coefficient.to_string();
        while exponent < 0 && digits.ends_with('0') {
            digits.pop();
            exponent += 1;
        }
        coeff_from_digits(&digits, exponent, precision)
    } else {
        // Non-terminating decimal: round the full fraction to `precision`
        // significant digits.
        let denominator = &full_denominator;
        let scaled = &numerator * pow10(precision as u32);
        // Estimate the decimal exponent from the scaled quotient length.
        let quotient = &scaled / denominator;
        let mut exponent = quotient.to_string().len() as i64 - precision as i64 - 1;
        // Adjust for edge estimates: ensure 10^e <= ratio < 10^(e+1).
        loop {
            let cmp = compare_with_power_of_ten(&numerator, denominator, exponent);
            if cmp == Ordering::Less {
                exponent -= 1;
            } else {
                break;
            }
        }
        loop {
            let cmp = compare_with_power_of_ten(&numerator, denominator, exponent + 1);
            if cmp != Ordering::Less {
                exponent += 1;
            } else {
                break;
            }
        }
        let shift = (precision as i64 - 1) - exponent;
        let (scaled_num, scaled_den) = if shift >= 0 {
            (&numerator * pow10(shift as u32), denominator.clone())
        } else {
            (numerator.clone(), denominator * pow10((-shift) as u32))
        };
        let mut q = &scaled_num / &scaled_den;
        let r = &scaled_num % &scaled_den;
        let twice_r = &r * &two;
        if twice_r > scaled_den || (twice_r == scaled_den && !(&q % 2u8).is_zero()) {
            q += 1;
        }
        let mut exp = exponent - (precision as i64 - 1);
        let limit = pow10(precision as u32);
        if q >= limit {
            q /= 10;
            exp += 1;
        }
        (q, exp)
    }
}

fn coeff_from_digits(digits: &str, exponent: i64, precision: usize) -> (BigInt, i64) {
    if digits.len() <= precision {
        return (digits.parse().expect("digits parse"), exponent);
    }
    let (coefficient, dropped) = round_digit_string(digits, precision);
    (coefficient, exponent + dropped)
}

fn compare_with_power_of_ten(numerator: &BigInt, denominator: &BigInt, exponent: i64) -> Ordering {
    if exponent >= 0 {
        numerator.cmp(&(denominator * pow10(exponent as u32)))
    } else {
        (numerator * pow10((-exponent) as u32)).cmp(denominator)
    }
}

fn rational_from_decimal_parts(coefficient: &BigInt, exponent: i64) -> BigRational {
    if exponent >= 0 {
        BigRational::from_integer(coefficient * pow10(exponent as u32))
    } else {
        BigRational::new(coefficient.clone(), pow10((-exponent) as u32))
    }
}

/// Render a decimal ratio with 34 significant digits (half-even) using
/// Python `Decimal.__str__` notation rules.
pub fn decimal_string(ratio: &BigRational) -> String {
    let negative = ratio.is_negative();
    let (coefficient, exponent) = decimal_division(ratio, DISPLAY_PRECISION);
    let body = format_decimal(&coefficient, exponent);
    if negative && !coefficient.is_zero() {
        format!("-{body}")
    } else {
        body
    }
}

/// JSON number for an exact rational, matching `eval_stats._json_number`:
/// emit a JSON float when its shortest round-trip decimal equals the 34-digit
/// decimal value, otherwise emit that decimal as a string.
pub fn json_decimal_number(ratio: &BigRational) -> Value {
    if ratio.is_zero() {
        return Value::from(0.0);
    }
    let negative = ratio.is_negative();
    let (coefficient, exponent) = decimal_division(ratio, DISPLAY_PRECISION);
    let body = format_decimal(&coefficient, exponent);
    let text = if negative { format!("-{body}") } else { body };
    if let Ok(float) = text.parse::<f64>() {
        if float.is_finite() {
            let shortest = format!("{}", float);
            if let Ok(back) = parse_decimal_rational(&shortest) {
                let signed_coefficient = if negative {
                    -coefficient.clone()
                } else {
                    coefficient.clone()
                };
                if back == rational_from_decimal_parts(&signed_coefficient, exponent) {
                    if let Some(number) = Number::from_f64(float) {
                        return Value::Number(number);
                    }
                }
            }
        }
    }
    Value::String(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ratio(text: &str) -> BigRational {
        parse_rational(text).unwrap()
    }

    #[test]
    fn parses_fractions_decimals_and_scientific_literals() {
        assert_eq!(
            ratio("1/2"),
            BigRational::new(BigInt::from(1), BigInt::from(2))
        );
        assert_eq!(ratio("0.25"), ratio("1/4"));
        assert_eq!(ratio("1e-3"), ratio("1/1000"));
        assert_eq!(ratio("-3/4"), -ratio("3/4"));
        assert_eq!(ratio("+2.5E1"), BigRational::from_integer(BigInt::from(25)));
        assert!(parse_rational("1/0").is_err());
        assert!(parse_rational("abc").is_err());
        assert!(parse_decimal_rational("1e10001").is_err());
        assert!(parse_nonnegative_decimal("-1").is_err());
        assert!(parse_nonnegative_decimal("NaN").is_err());
        assert_eq!(fraction_string(&ratio("6/4")), "3/2");
        assert_eq!(fraction_string(&ratio("4/2")), "2");
        assert_eq!(fraction_json_value(&ratio("4/2")), json!(2));
        assert_eq!(fraction_json_value(&ratio("-1/4")), json!("-1/4"));
    }

    #[test]
    fn decimal_display_matches_python_decimal_division() {
        assert_eq!(decimal_string(&ratio("20")), "20");
        assert_eq!(decimal_string(&ratio("1/20")), "0.05");
        assert_eq!(
            decimal_string(&ratio("1/3")),
            "0.3333333333333333333333333333333333"
        );
        assert_eq!(
            decimal_string(&ratio("1/6")),
            "0.1666666666666666666666666666666667"
        );
        assert_eq!(decimal_string(&ratio("1/10000000")), "1E-7");
        assert_eq!(decimal_string(&ratio("1/100000")), "0.00001");
        let huge = BigRational::from_integer(pow10(400));
        assert_eq!(
            decimal_string(&huge),
            "1.000000000000000000000000000000000E+400"
        );
        let tiny = BigRational::new(BigInt::one(), pow10(400));
        assert_eq!(decimal_string(&tiny), "1E-400");
    }

    #[test]
    fn json_number_matches_reference_fallback_rules() {
        assert_eq!(json_decimal_number(&ratio("20")), json!(20.0));
        assert_eq!(json_decimal_number(&ratio("1/20")), json!(0.05));
        assert_eq!(json_decimal_number(&BigRational::zero()), json!(0.0));
        assert_eq!(
            json_decimal_number(&ratio("1/3")),
            json!("0.3333333333333333333333333333333333")
        );
        assert_eq!(
            json_decimal_number(&ratio("1/6")),
            json!("0.1666666666666666666666666666666667")
        );
        let huge = BigRational::from_integer(pow10(400));
        assert_eq!(
            json_decimal_number(&huge),
            json!("1.000000000000000000000000000000000E+400")
        );
    }
}
