//! Behaviour tests for the Math Notes engine.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;

fn lines(note: &[&str]) -> Vec<String> {
    note.iter().map(|s| s.to_string()).collect()
}

/// Results of a note as (line index, text).
fn run(engine: &MathEngine, note: &[&str]) -> Vec<(usize, String)> {
    engine
        .evaluate(&lines(note))
        .into_iter()
        .map(|r| (r.line, r.result))
        .collect()
}

/// Result of the last line of a note.
fn last(engine: &MathEngine, note: &[&str]) -> Option<String> {
    let results = run(engine, note);
    results
        .into_iter()
        .find(|(line, _)| *line == note.len() - 1)
        .map(|(_, r)| r)
}

/// Result of a single line.
fn eval1(line: &str) -> Option<String> {
    last(&MathEngine::new(), &[line])
}

fn test_rates() -> ExchangeRates {
    ExchangeRates {
        base: "EUR".into(),
        date: "2026-11-27".into(),
        rates: HashMap::from([
            ("USD".to_string(), 1.08),
            ("GBP".to_string(), 0.85),
            ("JPY".to_string(), 160.0),
            ("INR".to_string(), 90.0),
        ]),
    }
}

fn engine_with_rates() -> MathEngine {
    let mut engine = MathEngine::new();
    engine.set_exchange_rates(Some(test_rates()));
    engine
}

// --- basics ----------------------------------------------------------------

#[test]
fn line_ending_in_equals_gets_a_result() {
    assert_eq!(eval1("2 + 3 =").as_deref(), Some("5"));
    assert_eq!(eval1("2 + 3 =   ").as_deref(), Some("5"));
    assert_eq!(eval1("  7 * 6=").as_deref(), Some("42"));
    assert_eq!(eval1("2 + 3"), None);
}

#[test]
fn line_indices_refer_to_the_input() {
    let engine = MathEngine::new();
    let results = engine.evaluate(&lines(&["", "Shopping", "2 + 2 =", "", "3 * 3 ="]));
    assert_eq!(
        results,
        vec![
            LineResult {
                line: 2,
                result: "4".into()
            },
            LineResult {
                line: 4,
                result: "9".into()
            },
        ]
    );
}

#[test]
fn results_serialize_to_json() {
    let json = serde_json::to_string(&LineResult {
        line: 3,
        result: "5".into(),
    })
    .unwrap();
    assert_eq!(json, r#"{"line":3,"result":"5"}"#);
}

// --- variables -------------------------------------------------------------

#[test]
fn variables_work_top_to_bottom() {
    let engine = MathEngine::new();
    let note = ["rent = 1450", "food = 600", "rent + food ="];
    assert_eq!(run(&engine, &note), vec![(2, "2050".to_string())]);
    assert_eq!(
        last(&engine, &["rent = 1450", "rent ="]).as_deref(),
        Some("1450")
    );
}

#[test]
fn multi_word_variable_names() {
    let engine = MathEngine::new();
    let note = ["monthly rent = 1450", "monthly rent * 12 ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("17400"));
    // case-insensitive, extra spaces are fine
    let note = ["Monthly Rent = 1450", "monthly  rent * 2 ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("2900"));
    // longest name wins
    let note = [
        "rent = 1000",
        "rent increase = 50",
        "rent + rent increase =",
    ];
    assert_eq!(last(&engine, &note).as_deref(), Some("1050"));
    // a name containing a keyword
    let note = ["cost of living = 1200", "cost of living / 4 ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("300"));
}

#[test]
fn variables_are_not_visible_above_their_definition() {
    let engine = MathEngine::new();
    let note = ["rent * 2 =", "rent = 1450", "rent * 2 ="];
    assert_eq!(run(&engine, &note), vec![(2, "2900".to_string())]);
    let note = ["monthly rent * 2 =", "monthly rent = 1450"];
    assert_eq!(run(&engine, &note), vec![]);
}

#[test]
fn reassignment_updates_the_value_below() {
    let engine = MathEngine::new();
    let note = ["x = 10", "x * 2 =", "x = 20", "x * 2 =", "x = x + 1", "x ="];
    assert_eq!(
        run(&engine, &note),
        vec![
            (1, "20".to_string()),
            (3, "40".to_string()),
            (5, "21".to_string())
        ]
    );
}

#[test]
fn values_are_captured_at_assignment() {
    let engine = MathEngine::new();
    let note = ["a = 5", "b = a + 1", "a = 100", "b ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("6"));
}

#[test]
fn variables_can_shadow_units_and_constants() {
    let engine = MathEngine::new();
    assert_eq!(last(&engine, &["m = 3", "2 m ="]).as_deref(), Some("6"));
    assert_eq!(last(&engine, &["x = 4", "2x ="]).as_deref(), Some("8"));
    assert_eq!(last(&engine, &["e = 7", "e * 2 ="]).as_deref(), Some("14"));
    assert_eq!(last(&engine, &["x = 5", "x² ="]).as_deref(), Some("25"));
    assert_eq!(last(&engine, &["x = 5", "√x * √x ="]).as_deref(), Some("5"));
    assert_eq!(
        last(&engine, &["x = 5", "(x + 1)(x - 1) ="]).as_deref(),
        Some("24")
    );
    // one-letter names are case-sensitive: "M" does not hide metres
    assert_eq!(last(&engine, &["M = 3", "2 m ="]).as_deref(), Some("2 m"));
}

#[test]
fn accepted_results_are_not_evaluated() {
    let engine = MathEngine::new();
    let note = [
        "rent = 1450",
        "food = 600",
        "rent + food = 2050",
        "rent + food =",
    ];
    assert_eq!(run(&engine, &note), vec![(3, "2050".to_string())]);
    // "2 + 3 = 5" is neither a request nor an assignment
    assert_eq!(run(&engine, &["2 + 3 = 5"]), vec![]);
    // a stale accepted result does not redefine anything
    let note = ["rent = 1450", "rent + 1 = 99", "rent ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("1450"));
}

#[test]
fn assignment_with_ghost_result() {
    let engine = MathEngine::new();
    let note = [
        "rent = 1450",
        "food = 600",
        "total = rent + food =",
        "total * 2 =",
    ];
    assert_eq!(
        run(&engine, &note),
        vec![(2, "2050".to_string()), (3, "4100".to_string())]
    );
    // after the result was accepted the line still defines total
    let note = [
        "rent = 1450",
        "food = 600",
        "total = rent + food = 2050",
        "total * 2 =",
    ];
    assert_eq!(run(&engine, &note), vec![(3, "4100".to_string())]);
}

#[test]
fn failed_assignment_defines_nothing() {
    let engine = MathEngine::new();
    assert_eq!(last(&engine, &["x = hello world", "x ="]), None);
    assert_eq!(
        last(&engine, &["x = 5", "x = oops 1", "x ="]).as_deref(),
        Some("5")
    );
    // keywords and function names are not variable names
    assert_eq!(last(&engine, &["to = 5", "to ="]), None);
    assert_eq!(
        last(&engine, &["sqrt = 5", "sqrt(16) ="]).as_deref(),
        Some("4")
    );
}

// --- units -----------------------------------------------------------------

#[test]
fn units_and_conversions() {
    assert_eq!(eval1("5 km to miles =").as_deref(), Some("3.106856 miles"));
    assert_eq!(eval1("5 km in miles =").as_deref(), Some("3.106856 miles"));
    assert_eq!(eval1("3 feet to cm =").as_deref(), Some("91.44 cm"));
    assert_eq!(eval1("1 kg to lb =").as_deref(), Some("2.204623 lbs"));
    assert_eq!(eval1("100 F to C =").as_deref(), Some("37.777778 °C"));
    assert_eq!(
        eval1("2 hours + 30 minutes to minutes =").as_deref(),
        Some("150 minutes")
    );
    assert_eq!(eval1("1 GB to MB =").as_deref(), Some("1000 MB"));
    assert_eq!(eval1("2 m * 3 m =").as_deref(), Some("6 m^2"));
    assert_eq!(eval1("50 mph to km/h =").as_deref(), Some("80.4672 km / h"));
    // "in" after a number is inches, elsewhere the conversion keyword
    assert_eq!(eval1("72 in to cm =").as_deref(), Some("182.88 cm"));
    assert_eq!(eval1("5 ft 11 in to cm =").as_deref(), Some("180.34 cm"));
    assert_eq!(eval1("5'11\" to cm =").as_deref(), Some("180.34 cm"));
}

// --- percentages -----------------------------------------------------------

#[test]
fn percentages() {
    assert_eq!(eval1("15% of 80 =").as_deref(), Some("12"));
    assert_eq!(eval1("80 + 15% =").as_deref(), Some("92"));
    assert_eq!(eval1("80 - 15% =").as_deref(), Some("68"));
    assert_eq!(eval1("20% =").as_deref(), Some("0.2"));
    assert_eq!(eval1("200 * 50% =").as_deref(), Some("100"));
    assert_eq!(eval1("80 / 20% =").as_deref(), Some("400"));
    assert_eq!(eval1("80 + 15% + 5 =").as_deref(), Some("97"));
    assert_eq!(eval1("(80 + 15%) * 2 =").as_deref(), Some("184"));
    assert_eq!(eval1("100 + 10% + 10% =").as_deref(), Some("121"));
    assert_eq!(eval1("50% + 25% =").as_deref(), Some("0.75"));
    assert_eq!(eval1("3 percent of 200 =").as_deref(), Some("6"));
    assert_eq!(eval1("1 kg + 10% =").as_deref(), Some("1.1 kg"));
    // modulo is not a percentage
    assert_eq!(eval1("50 % 7 =").as_deref(), Some("1"));
    let engine = MathEngine::new();
    assert_eq!(
        last(&engine, &["rent = 1450", "rent + 10% ="]).as_deref(),
        Some("1595")
    );
    assert_eq!(
        last(&engine, &["tax = 8%", "100 * tax ="]).as_deref(),
        Some("8")
    );
    // a variable holding a percentage behaves like the percentage itself
    let note = [
        "tip = 15%",
        "dinner = 80",
        "dinner + tip =",
        "dinner - tip =",
        "tip =",
    ];
    assert_eq!(
        run(&engine, &note),
        vec![
            (2, "92".to_string()),
            (3, "68".to_string()),
            (4, "0.15".to_string())
        ]
    );
    let note = ["salary = 5000", "tax rate = 22%", "salary - tax rate ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("3900"));
    // ... until it is re-assigned a plain number
    let note = ["tip = 15%", "tip = 5", "80 + tip ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("85"));
}

// --- functions and constants -----------------------------------------------

#[test]
fn functions_and_constants() {
    let cases = [
        ("sqrt(16) =", "4"),
        ("√16 =", "4"),
        ("2√16 =", "8"),
        ("sin(pi/2) =", "1"),
        ("cos(0) =", "1"),
        ("tan(pi/4) =", "1"),
        ("sin(30°) =", "0.5"),
        ("log(1000) =", "3"),
        ("ln(e) =", "1"),
        ("log2(8) =", "3"),
        ("abs(-5) =", "5"),
        ("round(2.5) =", "3"),
        ("floor(2.7) =", "2"),
        ("ceil(2.1) =", "3"),
        ("2^10 =", "1024"),
        ("5! =", "120"),
        ("pi =", "3.141593"),
        ("π * 2 =", "6.283185"),
        ("e =", "2.718282"),
        ("7 mod 3 =", "1"),
        ("6 ÷ 2 × 3 =", "9"),
    ];
    for (input, expected) in cases {
        assert_eq!(eval1(input).as_deref(), Some(expected), "{input}");
    }
}

// --- number formatting -----------------------------------------------------

#[test]
fn thousands_separators() {
    assert_eq!(eval1("1,450 + 50 =").as_deref(), Some("1500"));
    assert_eq!(eval1("1,000,000 / 4 =").as_deref(), Some("250000"));
    assert_eq!(eval1("1,450.50 * 2 =").as_deref(), Some("2901"));
    // commas that are not thousands separators: no result rather than a wrong one
    assert_eq!(eval1("1,45 + 1 ="), None);
    assert_eq!(eval1("min(1,2) ="), None);
}

#[test]
fn number_formatting() {
    let cases = [
        ("1450.0 + 600 =", "2050"),
        ("10 / 3 =", "3.333333"),
        ("-10 / 3 =", "-3.333333"),
        ("2 / 3 =", "0.666667"),
        ("1 / 8 =", "0.125"),
        ("0.1 + 0.2 =", "0.3"),
        ("1e-10 =", "0.0000000001"),
        ("2^100 =", "1267650600228229401496703205376"),
        ("2^200 =", "1.60694e60"),
        ("1e30 =", "1000000000000000000000000000000"),
        ("pi to 3 sf =", "3.14"),
        ("pi to 8 dp =", "3.14159265"),
        ("255 to hex =", "ff"),
    ];
    for (input, expected) in cases {
        assert_eq!(eval1(input).as_deref(), Some(expected), "{input}");
    }
}

// --- currency --------------------------------------------------------------

#[test]
fn currency_with_rates() {
    let engine = engine_with_rates();
    let cases = [
        ("100 USD to EUR =", "92.59 EUR"),
        ("100 usd in eur =", "92.59 EUR"),
        ("50 GBP in USD =", "63.53 USD"),
        ("€20 + $5 =", "24.63€"),
        ("$5 + €20 =", "$26.60"),
        ("$5 * 3 =", "$15"),
        ("-$5 =", "-$5"),
        ("10 USD / 4 =", "2.50 USD"),
        ("1000 JPY to USD =", "6.75 USD"),
        ("USD 100 to EUR =", "92.59 EUR"),
        ("₹900 to EUR =", "10 EUR"),
        ("80 USD + 15% =", "92 USD"),
        ("20 EUR to USD to GBP =", "17 GBP"),
    ];
    for (input, expected) in cases {
        assert_eq!(
            last(&engine, &[input]).as_deref(),
            Some(expected),
            "{input}"
        );
    }
    // currency in variables
    let note = ["budget = €500", "spent = $120", "budget - spent ="];
    assert_eq!(last(&engine, &note).as_deref(), Some("388.89€"));
    // unknown currency: no result
    assert_eq!(last(&engine, &["100 CHF to EUR ="]), None);
    assert_eq!(
        engine.exchange_rates().map(|r| r.base.as_str()),
        Some("EUR")
    );
}

#[test]
fn currency_without_rates_gives_no_result() {
    let engine = MathEngine::new();
    for input in [
        "100 USD to EUR =",
        "€20 + $5 =",
        "50 GBP in USD =",
        "$5 =",
        "USD 100 =",
    ] {
        assert_eq!(last(&engine, &[input]), None, "{input}");
    }
    // rates can be removed again
    let mut engine = engine_with_rates();
    assert!(last(&engine, &["100 USD to EUR ="]).is_some());
    engine.set_exchange_rates(None);
    assert_eq!(last(&engine, &["100 USD to EUR ="]), None);
}

#[test]
fn bad_rates_are_ignored() {
    let mut engine = MathEngine::new();
    engine.set_exchange_rates(Some(ExchangeRates {
        base: "eur".into(),
        date: String::new(),
        rates: HashMap::from([
            ("usd".to_string(), 1.08),
            ("GBP".to_string(), 0.0),
            ("JPY".to_string(), f64::NAN),
        ]),
    }));
    assert_eq!(
        last(&engine, &["100 USD to EUR ="]).as_deref(),
        Some("92.59 EUR")
    );
    assert_eq!(last(&engine, &["100 GBP to EUR ="]), None);
    assert_eq!(last(&engine, &["100 JPY to EUR ="]), None);
}

#[test]
fn parses_frankfurter_json() {
    let json = r#"{"amount":1.0,"base":"EUR","date":"2026-11-27",
        "rates":{"AUD":1.6612,"GBP":0.8312,"JPY":161.2,"USD":1.0571}}"#;
    let rates = parse_frankfurter_json(json).unwrap();
    assert_eq!(rates.base, "EUR");
    assert_eq!(rates.date, "2026-11-27");
    assert_eq!(rates.rates.get("EUR"), Some(&1.0));
    assert_eq!(rates.rates.get("USD"), Some(&1.0571));
    assert_eq!(rates.rates.len(), 5);

    // amount other than 1
    let json = r#"{"amount":10,"base":"EUR","date":"2026-11-27","rates":{"USD":10.5}}"#;
    assert_eq!(
        parse_frankfurter_json(json).unwrap().rates.get("USD"),
        Some(&1.05)
    );

    // works end to end
    let mut engine = MathEngine::new();
    engine.set_exchange_rates(Some(
        parse_frankfurter_json(
            r#"{"amount":1.0,"base":"EUR","date":"2026-11-27","rates":{"USD":1.25}}"#,
        )
        .unwrap(),
    ));
    assert_eq!(
        last(&engine, &["10 EUR to USD ="]).as_deref(),
        Some("12.50 USD")
    );

    for bad in [
        "",
        "not json",
        "{}",
        r#"{"message":"not found"}"#,
        r#"{"base":"EUR","date":"x","rates":{}}"#,
        r#"{"base":"","date":"x","rates":{"USD":1.0}}"#,
        r#"{"base":"EUR","date":"x","rates":{"USD":"high"}}"#,
    ] {
        assert!(parse_frankfurter_json(bad).is_err(), "{bad}");
    }
}

#[test]
fn exchange_rates_round_trip_through_serde() {
    let rates = test_rates();
    let json = serde_json::to_string(&rates).unwrap();
    let back: ExchangeRates = serde_json::from_str(&json).unwrap();
    assert_eq!(back, rates);
}

// --- no noise --------------------------------------------------------------

#[test]
fn ordinary_text_gives_no_result() {
    let engine = engine_with_rates();
    let texts = [
        "Hello world =",
        "Notes about x =",
        "a =",
        "= =",
        "=",
        "==",
        "Chapter 1 =",
        "Day 1 =",
        "Step 2 =",
        "Room 101 =",
        "Q3 =",
        "Let's try 5 =",
        "\"hello\" =",
        "'hi' =",
        "sqrt =",
        "sin =",
        "2 == 2 =",
        "true =",
        "version =",
        "earth =",
        "today =",
        "roll d6 =",
        "1/0 =",
        "1 m + 1 kg =",
        "x + =",
        "5 apples + 3 apples =",
        "- =",
        "# =",
        ") =",
    ];
    for text in texts {
        assert_eq!(last(&engine, &[text]), None, "{text}");
    }
    // x defined does not make prose evaluate
    assert_eq!(last(&engine, &["x = 5", "Notes about x ="]), None);
}

// --- robustness ------------------------------------------------------------

#[test]
fn slow_lines_are_interrupted() {
    let engine = MathEngine::new();
    for input in [
        "10000000! =",
        "9^9^9 =",
        "1e1000000 =",
        "fib(10000000) =",
        "10^10^10 =",
    ] {
        let start = Instant::now();
        assert_eq!(last(&engine, &[input]), None, "{input}");
        let elapsed = start.elapsed();
        println!("{input:<20} {elapsed:?}");
        // stopped at its time limit, give or take
        assert!(
            elapsed < LINE_BUDGET + Duration::from_millis(470),
            "{input} took {elapsed:?}"
        );
    }
    // a slow line does not block the lines after it
    let note = ["10000000! =", "x = 2", "x + 1 ="];
    assert_eq!(run(&engine, &note), vec![(2, "3".to_string())]);
}

#[test]
fn many_slow_lines_are_bounded_by_the_note_budget() {
    let engine = MathEngine::new();
    let mut note = vec!["10000000! ="; 40];
    note.push("2 + 2 =");
    let start = Instant::now();
    let results = run(&engine, &note);
    let elapsed = start.elapsed();
    println!("40 slow lines: {elapsed:?}");
    assert_eq!(results, vec![(40, "4".to_string())]);
    // the note's limit, then a short one per line, give or take
    let bound = NOTE_BUDGET + MIN_LINE_BUDGET * 40 + Duration::from_millis(1170);
    assert!(elapsed < bound, "took {elapsed:?}");
}

#[test]
fn nasty_inputs_do_not_panic() {
    let engine = engine_with_rates();
    let nasty: Vec<String> = vec![
        format!("{}1 =", "(".repeat(10_000)),
        format!("{}1{} =", "(".repeat(200), ")".repeat(200)),
        format!("{}1 =", "-".repeat(10_000)),
        format!("{}1 =", "1+".repeat(5_000)),
        format!("{}1 =", "1+".repeat(120)),
        format!("{}1 =", "1^".repeat(120)),
        format!("{}16 =", "sqrt ".repeat(50)),
        format!("{} =", "a".repeat(100_000)),
        format!("{} =", "9".repeat(100_000)),
        format!("{} =", "9".repeat(250)),
        format!("{}=", "√".repeat(1_000)),
        format!("{} =", "%".repeat(1_000)),
        format!("{}5 =", "€".repeat(1_000)),
        format!("{} =", "1 m to ".repeat(36)),
        "=".repeat(10_000),
        "x".repeat(10_000),
        "(1 =".into(),
        "1) =".into(),
        ")))((( =".into(),
        "= = = =".into(),
        "\u{feff}1+1 =".into(),
        "１＋１ =".into(),
        "\u{0}\u{1}\u{7f} =".into(),
        "🙂 + 1 =".into(),
        "日本 = 5".into(),
        "5% % % =".into(),
        "%5 =".into(),
        "1,,,,2 =".into(),
        "1.2.3.4 =".into(),
        "0x =".into(),
        "@ =".into(),
        "@2024-13-45 =".into(),
        "\\x. x =".into(),
        "x: x =".into(),
        "f = x => x + 1".into(),
        "sample 5 =".into(),
        "1 to 2 =".into(),
        "$ =".into(),
        "€ =".into(),
        "US$ =".into(),
        "USD =".into(),
        "2^2^2^2^2 =".into(),
        "(-8)^(1/3) =".into(),
        "sqrt(-1) =".into(),
        "0^0 =".into(),
        "0/0 =".into(),
        "factorial(-1) =".into(),
        "(-1)! =".into(),
        "0.5! =".into(),
        "1 kg to m =".into(),
        "100 BTC to USD =".into(),
        "print(\"a\\nb\") =".into(),
    ];
    let start = Instant::now();
    let results = engine.evaluate(&nasty);
    println!("nasty inputs: {:?} -> {results:?}", start.elapsed());
    for r in &results {
        assert!(nasty[r.line].trim_end().ends_with('='));
        assert!(!r.result.is_empty() && !r.result.contains('\n'));
    }
    // and each one on its own (so none of them is shielded by the note budget)
    for line in &nasty {
        let _ = engine.evaluate(std::slice::from_ref(line));
    }
}

#[test]
fn deep_nesting_is_bounded() {
    let engine = MathEngine::new();
    fn nest(prefix: &str, depth: usize) -> String {
        if depth == 0 {
            "1".to_string()
        } else {
            format!("({prefix}{})", nest(prefix, depth - 1))
        }
    }
    // fend's parser is exponential in nesting depth for inputs like these
    let limit = if cfg!(debug_assertions) {
        Duration::from_millis(1500)
    } else {
        Duration::from_millis(100)
    };
    for prefix in ["x +1 -1 1 ", "1 -1 -1 ", "1 +1 ", "x +1 -1 1 x +1 -1 1 "] {
        for depth in [3, 4, 5, 8, 20, 32] {
            let line = format!("{} =", nest(prefix, depth));
            let note = lines(&["x = 3", &line, &format!("y = {line}"), "1 + 1 ="]);
            let start = Instant::now();
            let results = engine.evaluate(&note);
            let elapsed = start.elapsed();
            println!("depth {depth:>2} {prefix:?}: {elapsed:?}");
            assert!(elapsed < limit, "{line}: {elapsed:?}");
            assert!(results.iter().any(|r| r.line == 3));
        }
    }
    // reasonable nesting still works
    assert_eq!(eval1("((2 + 3) * (4 - 1)) ^ 2 =").as_deref(), Some("225"));
    assert_eq!(
        eval1("round((10 * (1 + 0.5)) * 100) / 100 =").as_deref(),
        Some("15")
    );
    assert_eq!(eval1("((((1 + 1)))) =").as_deref(), Some("2"));
    assert_eq!(eval1("(((((1 + 1))))) ="), None);
}

/// Small deterministic PRNG (xorshift) so the fuzz test needs no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn fuzz_random_lines_never_panic() {
    const PIECES: &[&str] = &[
        "0",
        "1",
        "2",
        "7",
        "9",
        "42",
        "1,450",
        "3.14",
        ".5",
        "1e5",
        "1e-3",
        "+",
        "-",
        "−",
        "*",
        "/",
        "^",
        "%",
        "!",
        "(",
        ")",
        "=",
        "==",
        " ",
        "  ",
        "\t",
        "x",
        "y",
        "rent",
        "monthly rent",
        "total",
        "km",
        "miles",
        "kg",
        "to",
        "in",
        "of",
        "as",
        "USD",
        "EUR",
        "€",
        "$",
        "£",
        "¥",
        "₹",
        "US$",
        "π",
        "√",
        "pi",
        "e",
        "sqrt",
        "sin",
        "log",
        "ln",
        "abs",
        "round",
        "percent",
        "é",
        "日本",
        "🙂",
        "ß",
        "\u{0}",
        "\u{200b}",
        "\"",
        "'",
        "@",
        "#",
        ";",
        ":",
        "\\",
        ".",
        ",",
        "_",
        "<",
        ">",
        "&",
        "|",
        "~",
        "?",
        "[",
        "]",
        "{",
        "}",
        "10000000!",
        "9^9^9",
        "hex",
        "dp",
        "to 3 dp",
        "°",
        "²",
        "×",
        "÷",
        "Chapter",
        "Hello",
        "_nv0",
        "_nv1",
    ];
    let engine = engine_with_rates();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut all_lines = Vec::new();
    for _ in 0..600 {
        let n = rng.below(14);
        let mut line = String::new();
        for _ in 0..n {
            line.push_str(PIECES[rng.below(PIECES.len())]);
            if rng.below(3) == 0 {
                line.push(' ');
            }
        }
        if rng.below(2) == 0 {
            line.push_str(" =");
        }
        all_lines.push(line);
    }
    // a few long random lines too
    for _ in 0..10 {
        let line: String = (0..2_000)
            .map(|_| PIECES[rng.below(PIECES.len())])
            .collect::<Vec<_>>()
            .concat();
        all_lines.push(format!("{line} ="));
    }

    let start = Instant::now();
    for chunk in all_lines.chunks(50) {
        let chunk = chunk.to_vec();
        for r in engine.evaluate(&chunk) {
            assert!(
                chunk[r.line].trim_end().ends_with('='),
                "{:?}",
                chunk[r.line]
            );
            assert!(!r.result.is_empty());
            assert!(!r.result.contains('\n'));
            assert!(!r.result.contains("approx"));
        }
    }
    println!("fuzz: {} lines in {:?}", all_lines.len(), start.elapsed());
}

// --- threads and speed -----------------------------------------------------

#[test]
fn engine_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<MathEngine>();
    assert_send_sync::<std::sync::RwLock<MathEngine>>();
}

#[test]
fn concurrent_evaluation() {
    let engine = Arc::new(engine_with_rates());
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let engine = Arc::clone(&engine);
            std::thread::spawn(move || {
                let note = lines(&[&format!("x = {i}"), "x * 10 =", "100 USD to EUR ="]);
                engine.evaluate(&note)
            })
        })
        .collect();
    for (i, h) in handles.into_iter().enumerate() {
        let results = h.join().unwrap();
        assert_eq!(results[0].result, (i * 10).to_string());
        assert_eq!(results[1].result, "92.59 EUR");
    }
}

/// A realistic 300-line note: text, assignments, results, units, currency.
fn big_note() -> Vec<String> {
    let mut note = Vec::new();
    for i in 0..30 {
        note.extend([
            format!("Week {i} budget"),
            "Some ordinary text about the week, nothing to compute here.".to_string(),
            format!("rent = {}", 1400 + i),
            format!("food = {}", 500 + i * 3),
            "monthly rent = rent * 1.02".to_string(),
            "total = rent + food =".to_string(),
            "monthly rent * 12 + food * 12 =".to_string(),
            "total + 15% =".to_string(),
            format!("{i} km to miles ="),
            "100 USD to EUR =".to_string(),
        ]);
    }
    note
}

#[test]
fn three_hundred_line_note_is_fast() {
    let engine = engine_with_rates();
    let note = big_note();
    assert_eq!(note.len(), 300);
    // warm-up (first evaluation pays one-time costs)
    let results = engine.evaluate(&note);
    assert_eq!(results.len(), 30 * 5);

    let runs = 5;
    let mut best = Duration::MAX;
    let mut total = Duration::ZERO;
    for _ in 0..runs {
        let start = Instant::now();
        let results = engine.evaluate(&note);
        let elapsed = start.elapsed();
        assert_eq!(results.len(), 30 * 5);
        best = best.min(elapsed);
        total += elapsed;
    }
    let mode = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "300-line note ({mode}): best {best:?}, mean {:?} over {runs} runs",
        total / runs
    );
    let limit = if cfg!(debug_assertions) {
        Duration::from_millis(1000)
    } else {
        Duration::from_millis(50)
    };
    assert!(
        best < limit,
        "300-line note took {best:?} (limit {limit:?})"
    );
}

#[test]
fn rewritten_nesting_is_bounded_too() {
    use super::preprocess;
    let vars = preprocess::Variables::default();
    let prepared_depth = |line: &str| {
        let p = preprocess::parse_line(line).expect("a math line");
        preprocess::paren_depth(&preprocess::prepare(p.expr, &vars, None).text)
    };
    // Every "+ N%" adds a level of parentheses once rewritten for fend.
    assert_eq!(prepared_depth("1+1%+1%+1% ="), 3);
    // Flat as typed, about 80 levels deep as rewritten: not evaluated.
    let long = format!("1{} =", "+1%".repeat(80));
    assert!(preprocess::paren_depth(&long) == 0);
    assert!(prepared_depth(&long) > MAX_PREPARED_DEPTH);
    assert_eq!(eval1(&long), None);
    // Everyday percentages still work, also next to the deepest typed nesting.
    assert_eq!(eval1("100 + 10% + 10% =").as_deref(), Some("121"));
    let twelve = format!("((((100)))){} =", " + 10%".repeat(12));
    assert_eq!(prepared_depth(&twelve), MAX_PREPARED_DEPTH);
    assert_eq!(eval1(&twelve).as_deref(), Some("313.842838"));
}
