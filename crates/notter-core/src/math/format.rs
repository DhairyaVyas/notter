//! Turns a raw fend result into the short ghost text shown after "=".
//!
//! Rules:
//! - the "approx. " prefix fend adds to inexact results is dropped;
//! - plain numbers keep at most [`DECIMALS`] decimals, trailing zeros removed
//!   ("10 / 3" -> "3.333333", "2050.0" -> "2050");
//! - numbers that would round to zero keep [`SIGNIFICANT`] significant digits
//!   instead ("1e-10" -> "0.0000000001");
//! - integers longer than [`MAX_PLAIN_DIGITS`] digits use scientific notation;
//! - money keeps 2 decimals ("26.60 USD", "92 USD");
//! - percentages are shown as plain fractions ("20%" -> "0.2");
//! - results that are not a number, a quantity or a date (booleans, strings,
//!   functions, objects, multi-line output) produce no ghost text at all.

use std::collections::HashMap;

use fend_core::{FendResult, SpanKind};

/// Maximum number of decimals for ordinary results.
const DECIMALS: usize = 6;
/// Decimals for money.
const CURRENCY_DECIMALS: usize = 2;
/// Significant digits kept for tiny numbers and in scientific notation.
const SIGNIFICANT: usize = 6;
/// Integers with more digits than this are shown as e.g. "1.60694e60".
const MAX_PLAIN_DIGITS: usize = 40;
/// Longer results are not shown (they would not fit next to the "=").
const MAX_RESULT_CHARS: usize = 100;

/// Currency units as fend prints them (codes are checked against the rates).
const CURRENCY_UNITS: &[&str] = &[
    "$", "€", "£", "¥", "₺", "US$", "AU$", "HK$", "NZ$", "zł", "zl", "TL", "dollar", "dollars",
    "euro", "euros", "cent", "cents",
];

/// Symbols fend writes in front of the number ("$5"); a minus sign belongs before them.
const PREFIX_SYMBOLS: &[&str] = &["US$", "AU$", "HK$", "NZ$", "$", "£", "¥"];

pub(super) struct FormatOptions<'a> {
    /// Currency codes that can appear in results (the exchange-rate table).
    pub currency_codes: Option<&'a HashMap<String, f64>>,
    /// The user asked for a specific output format ("to hex", "to 3 dp"):
    /// keep fend's digits untouched.
    pub raw_numbers: bool,
}

/// Formats a fend result, or returns `None` when it should not be shown.
pub(super) fn format_result(res: &FendResult, opts: &FormatOptions<'_>) -> Option<String> {
    if res.output_is_empty() {
        return None;
    }
    let mut spans: Vec<(SpanKind, &str)> = Vec::new();
    let mut has_value = false;
    for span in res.get_main_result_spans() {
        let kind = span.kind();
        match kind {
            SpanKind::Number | SpanKind::Date => has_value = true,
            SpanKind::Ident | SpanKind::Whitespace => {}
            _ => return None,
        }
        if kind == SpanKind::Ident && span.string().trim() == "approx." {
            continue;
        }
        spans.push((kind, span.string()));
    }
    if !has_value {
        return None;
    }

    let unit = spans
        .iter()
        .filter(|(kind, _)| *kind == SpanKind::Ident)
        .map(|(_, text)| text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let is_currency = CURRENCY_UNITS.contains(&unit.as_str())
        || opts.currency_codes.is_some_and(|codes| {
            unit.len() == 3
                && unit.bytes().all(|b| b.is_ascii_uppercase())
                && codes.contains_key(&unit)
        });
    // "%" results become plain fractions, but only when every number can be shifted exactly.
    let is_percent = !opts.raw_numbers
        && unit == "%"
        && spans
            .iter()
            .filter(|(kind, _)| *kind == SpanKind::Number)
            .all(|(_, text)| shift_percent(text).is_some());

    let mut out = String::new();
    for (kind, text) in &spans {
        match kind {
            SpanKind::Number if !opts.raw_numbers => {
                let shifted;
                let text = if is_percent {
                    shifted = shift_percent(text).unwrap_or_default();
                    shifted.as_str()
                } else {
                    text
                };
                out.push_str(&format_number_text(text, is_currency));
            }
            SpanKind::Ident if is_percent && text.trim() == "%" => {}
            _ => out.push_str(text),
        }
    }

    // fend prints "-$5" as "$-5".
    for sym in PREFIX_SYMBOLS {
        if let Some(rest) = out.strip_prefix(sym)
            && let Some(rest) = rest.strip_prefix('-')
        {
            out = format!("-{sym}{rest}");
            break;
        }
    }

    let out = out.trim();
    if out.is_empty()
        || out.chars().count() > MAX_RESULT_CHARS
        || out.chars().any(char::is_control)
        || out.contains("_nv")
    {
        return None;
    }
    Some(out.to_string())
}

/// Reformats every decimal number inside a fend number span ("0.5 + 0.8660254038i" too).
pub(super) fn format_number_text(text: &str, currency: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() || c == '.' {
            run.push(c);
            continue;
        }
        flush_run(&mut out, &mut run, currency);
        out.push(c);
    }
    flush_run(&mut out, &mut run, currency);
    out
}

fn flush_run(out: &mut String, run: &mut String, currency: bool) {
    if run.bytes().any(|b| b.is_ascii_digit()) {
        out.push_str(&format_decimal(run, currency));
    } else {
        out.push_str(run);
    }
    run.clear();
}

/// Rounds one unsigned decimal literal such as "3.1068559612".
pub(super) fn format_decimal(tok: &str, currency: bool) -> String {
    let (int, frac) = tok.split_once('.').unwrap_or((tok, ""));
    if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return tok.to_string(); // e.g. "1.2.3": not ours to touch
    }
    let int = int.trim_start_matches('0');
    if int.len() > MAX_PLAIN_DIGITS {
        return scientific(int);
    }
    let int = if int.is_empty() { "0" } else { int };
    let decimals = if currency {
        CURRENCY_DECIMALS
    } else {
        DECIMALS
    };
    let (ri, rf) = round_to(int, frac, decimals);

    let is_zero = |i: &str, f: &str| i.bytes().chain(f.bytes()).all(|b| b == b'0');
    if is_zero(&ri, &rf) && !is_zero(int, frac) {
        // Tiny number: keep a few significant digits instead of showing "0".
        let lead = frac.bytes().position(|b| b != b'0').unwrap_or(0);
        let (ri, rf) = round_to("0", frac, lead + SIGNIFICANT);
        return join(&ri, rf.trim_end_matches('0'));
    }
    let rf = rf.trim_end_matches('0');
    if currency && !rf.is_empty() {
        return join(&ri, &format!("{rf:0<CURRENCY_DECIMALS$}"));
    }
    join(&ri, rf)
}

fn join(int: &str, frac: &str) -> String {
    if frac.is_empty() {
        int.to_string()
    } else {
        format!("{int}.{frac}")
    }
}

/// Rounds `int.frac` (ASCII digits) half-up to `n` decimals.
fn round_to(int: &str, frac: &str, n: usize) -> (String, String) {
    if frac.len() <= n {
        return (int.to_string(), frac.to_string());
    }
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(n)).collect();
    if frac.as_bytes()[n] >= b'5' {
        let mut idx = digits.len();
        loop {
            if idx == 0 {
                digits.insert(0, b'1');
                break;
            }
            idx -= 1;
            if digits[idx] == b'9' {
                digits[idx] = b'0';
            } else {
                digits[idx] += 1;
                break;
            }
        }
    }
    let split = digits.len() - n;
    let to_string = |d: &[u8]| d.iter().map(|&b| char::from(b)).collect::<String>();
    (to_string(&digits[..split]), to_string(&digits[split..]))
}

/// "1606938044258990275541962092341162602522202993782792835301376" -> "1.60694e60".
fn scientific(int: &str) -> String {
    let mut exp = int.len() - 1;
    let (mut mi, mut mf) = round_to(&int[..1], &int[1..], SIGNIFICANT - 1);
    if mi.len() > 1 {
        // 9.99999|9 rounded up to 10.00000
        exp += 1;
        mi = "1".to_string();
        mf.clear();
    }
    let mf = mf.trim_end_matches('0');
    if mf.is_empty() {
        format!("{mi}e{exp}")
    } else {
        format!("{mi}.{mf}e{exp}")
    }
}

/// "15" (as in 15%) -> "0.15". Only for simple decimals; `None` otherwise.
pub(super) fn shift_percent(text: &str) -> Option<String> {
    let (sign, body) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    if int.is_empty()
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{int}{frac}");
    let (new_int, new_frac) = if int.len() <= 2 {
        (
            "0".to_string(),
            format!("{}{digits}", "0".repeat(2 - int.len())),
        )
    } else {
        let point = int.len() - 2;
        (digits[..point].to_string(), digits[point..].to_string())
    };
    let new_int = new_int.trim_start_matches('0');
    let new_int = if new_int.is_empty() { "0" } else { new_int };
    let new_frac = new_frac.trim_end_matches('0');
    Some(format!("{sign}{}", join(new_int, new_frac)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_are_rounded_and_trimmed() {
        assert_eq!(format_decimal("3.3333333333", false), "3.333333");
        assert_eq!(format_decimal("2050", false), "2050");
        assert_eq!(format_decimal("2050.000", false), "2050");
        assert_eq!(format_decimal("0.125", false), "0.125");
        assert_eq!(format_decimal("9.9999999", false), "10");
        assert_eq!(format_decimal("0.9999999", false), "1");
        assert_eq!(format_decimal("3.1068559612", false), "3.106856");
        assert_eq!(format_decimal("0.0000000001", false), "0.0000000001");
        assert_eq!(
            format_decimal("0.00000000012345678", false),
            "0.000000000123457"
        );
        assert_eq!(format_decimal("0", false), "0");
        assert_eq!(format_decimal("1.2.3", false), "1.2.3");
    }

    #[test]
    fn money_keeps_two_decimals() {
        assert_eq!(format_decimal("92.5925925926", true), "92.59");
        assert_eq!(format_decimal("26.6", true), "26.60");
        assert_eq!(format_decimal("92", true), "92");
        assert_eq!(format_decimal("2.999", true), "3");
    }

    #[test]
    fn huge_integers_use_scientific_notation() {
        let two_pow_100 = "1267650600228229401496703205376";
        assert_eq!(format_decimal(two_pow_100, false), two_pow_100);
        let big = format!(
            "{}{}",
            "1606938044258990275541962092341162602522202", "993782792835301376"
        );
        assert_eq!(format_decimal(&big, false), "1.60694e60");
        assert_eq!(format_decimal(&"9".repeat(50), false), "1e50");
    }

    #[test]
    fn complex_and_fraction_text() {
        assert_eq!(
            format_number_text("0.5 + 0.8660254038i", false),
            "0.5 + 0.866025i"
        );
        assert_eq!(format_number_text("1/3", false), "1/3");
        assert_eq!(format_number_text("-3.3333333333", false), "-3.333333");
    }

    #[test]
    fn percent_shift() {
        assert_eq!(shift_percent("20").as_deref(), Some("0.2"));
        assert_eq!(shift_percent("5").as_deref(), Some("0.05"));
        assert_eq!(shift_percent("10000").as_deref(), Some("100"));
        assert_eq!(shift_percent("-15").as_deref(), Some("-0.15"));
        assert_eq!(
            shift_percent("5.3333333333").as_deref(),
            Some("0.053333333333")
        );
        assert_eq!(shift_percent("0 + i"), None);
    }
}
