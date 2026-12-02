//! Math Notes: live results for lines that end in "=".
//!
//! [`MathEngine::evaluate`] takes the plain-text lines of a note and returns a
//! ghost result for every line that ends with "=" and evaluates cleanly.
//! Evaluation is done by [`fend_core`]; this module adds what a notes app
//! needs on top:
//!
//! - **Variables, top to bottom**: `rent = 1450`, `monthly rent = 1450`
//!   (multi-word names), `total = rent + food =` (defines *and* shows).
//!   A variable is only visible below its definition; re-assigning it changes
//!   the value for the lines below. Names match case-insensitively, except
//!   one-letter names.
//! - **Accepted results are left alone**: `rent + food = 2050` is not evaluated
//!   (but `total = rent + food = 2050` still defines `total`).
//! - **Percentages** with Apple Math Notes semantics: `80 + 15% = 92`,
//!   `80 - 15% = 68`, `15% of 80 = 12`; a bare `20%` is `0.2`.
//! - **Currencies** (`100 USD to EUR`, `€20 + $5`, `50 GBP in USD`) when
//!   exchange rates were given with [`MathEngine::set_exchange_rates`]. There
//!   is no network code here: the app downloads [`RATES_URL`], parses it with
//!   [`parse_frankfurter_json`], caches it and passes it in.
//! - **Short, clean output**: no "approx.", at most 6 decimals, money with 2.
//! - **No noise**: text that merely ends in "=" ("Hello world =", "Chapter 1 =")
//!   and anything that fails to evaluate produce no result.
//! - **Bounded cost**: each line gets at most [`LINE_BUDGET`] (fend's interrupt),
//!   a whole note about [`NOTE_BUDGET`]; overly long or deeply nested lines are
//!   skipped, and evaluation runs on its own thread with a large stack so that
//!   nothing typed into a note can crash the app.

mod format;
mod preprocess;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use format::FormatOptions;
use preprocess::Variables;

/// Where the app downloads daily exchange rates (base EUR, no API key).
pub const RATES_URL: &str = "https://api.frankfurter.dev/v1/latest?base=EUR";

/// Unit tests run unoptimized and share the computer with other tests, so a
/// normal line can take far longer there than in the app; they get 10× the time
/// (otherwise they fail now and then on a busy machine).
const SLACK: u32 = if cfg!(test) { 10 } else { 1 };
/// Time limit for one line.
pub const LINE_BUDGET: Duration = Duration::from_millis(30).saturating_mul(SLACK);
/// Soft time limit for a whole note: once used up, each further line only gets
/// [`MIN_LINE_BUDGET`] (plenty for normal lines, which take well under 1 ms).
pub const NOTE_BUDGET: Duration = Duration::from_millis(250).saturating_mul(SLACK);
const MIN_LINE_BUDGET: Duration = Duration::from_millis(2).saturating_mul(SLACK);

/// Longer expressions are not evaluated (fend's parser is not interruptible
/// and recursive, so its cost has to be bounded by the input size).
const MAX_EXPR_CHARS: usize = 256;
/// Deeper parenthesis nesting is not evaluated. fend's parser backtracks:
/// every nesting level can multiply parse time by up to ~5 ("(1 -1 -1 (1 -1 -1
/// (..." takes ~50 ms at depth 5 and seconds at depth 8, release build). At
/// depth 4 the worst case found is ~20 ms within [`MAX_EXPR_CHARS`].
const MAX_PAREN_DEPTH: usize = 4;
/// Nesting limit for the expression as rewritten for fend: every "+ N%" term
/// wraps what came before in another pair of parentheses ("1+1%+1%+…" of 256
/// characters would be about 85 levels deep). Leaves room for a depth-4 line
/// with twelve percentages.
const MAX_PREPARED_DEPTH: usize = 16;
/// Stack for the evaluation thread. Only reserved address space; pages are
/// committed when used. Generous so that debug builds are safe as well.
const EVAL_STACK_SIZE: usize = 64 * 1024 * 1024;

/// A ghost result for one line.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LineResult {
    /// Index into the `lines` slice given to [`MathEngine::evaluate`].
    pub line: usize,
    /// Text to show after the "=", e.g. "2050" or "3.106856 miles".
    pub result: String,
}

/// Exchange rates: `rates[code]` is how many units of `code` one unit of
/// `base` buys (base "EUR", rates {"USD": 1.08} means 1 EUR = 1.08 USD).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExchangeRates {
    pub base: String,
    /// Date the rates are for, as given by the source (e.g. "2026-11-27").
    pub date: String,
    pub rates: HashMap<String, f64>,
}

/// Evaluates notes. Cheap to create; `Send + Sync`, so one instance can be
/// shared (e.g. behind an `RwLock`) and used from any thread.
#[derive(Debug, Clone, Default)]
pub struct MathEngine {
    rates: Option<ExchangeRates>,
    /// Upper-case code -> rate, only valid (finite, positive) entries, base included.
    rate_table: Option<Arc<HashMap<String, f64>>>,
}

impl MathEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets (or with `None` clears) the exchange rates used for currency lines.
    /// Without rates, currency lines simply give no result.
    pub fn set_exchange_rates(&mut self, rates: Option<ExchangeRates>) {
        self.rate_table = rates.as_ref().and_then(|r| {
            let mut table: HashMap<String, f64> = r
                .rates
                .iter()
                .filter(|(_, v)| v.is_finite() && **v > 0.0)
                .map(|(k, v)| (k.trim().to_ascii_uppercase(), *v))
                .collect();
            let base = r.base.trim().to_ascii_uppercase();
            if !base.is_empty() {
                table.insert(base, 1.0);
            }
            (!table.is_empty()).then(|| Arc::new(table))
        });
        self.rates = rates;
    }

    /// The exchange rates currently in use, if any.
    pub fn exchange_rates(&self) -> Option<&ExchangeRates> {
        self.rates.as_ref()
    }

    /// Evaluate a whole note. `lines` are the plain-text lines of the note, top to bottom
    /// (no Markdown syntax; list bullets/heading markers already stripped by the caller).
    /// Returns a result ONLY for lines that end with "=" (ignoring trailing whitespace) and evaluate successfully.
    pub fn evaluate(&self, lines: &[String]) -> Vec<LineResult> {
        // fend's parser is recursive; run on a thread with a big stack so that
        // no input can overflow the caller's stack.
        std::thread::scope(|scope| {
            let spawned = std::thread::Builder::new()
                .name("notter-math".into())
                .stack_size(EVAL_STACK_SIZE)
                .spawn_scoped(scope, || self.evaluate_here(lines));
            match spawned {
                Ok(handle) => handle.join().unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        })
    }

    fn evaluate_here(&self, lines: &[String]) -> Vec<LineResult> {
        let started = Instant::now();
        let mut ctx = fend_core::Context::new();
        if let Some(table) = &self.rate_table {
            ctx.set_exchange_rate_handler_v2(RateTable(Arc::clone(table)));
        }
        let codes = self.rate_table.as_deref();
        let mut vars = Variables::default();
        let mut results = Vec::new();

        for (index, line) in lines.iter().enumerate() {
            let Some(parsed) = preprocess::parse_line(line) else {
                continue;
            };
            if parsed.expr.chars().count() > MAX_EXPR_CHARS
                || preprocess::paren_depth(parsed.expr) > MAX_PAREN_DEPTH
            {
                continue;
            }
            let prepared = preprocess::prepare(parsed.expr, &vars, codes);
            // Rewriting adds parentheses ("80 + 15%" is "(80) * (1 + 0.15)"),
            // so the depth is checked again on what fend will parse.
            if !prepared.plausible || preprocess::paren_depth(&prepared.text) > MAX_PREPARED_DEPTH {
                continue;
            }
            let target = parsed.name.map(|name| (name, vars.id_for(name)));
            let input = match &target {
                Some((_, id)) => format!("{id} = ({})", prepared.text),
                None => prepared.text,
            };

            let remaining = NOTE_BUDGET.saturating_sub(started.elapsed());
            let budget = remaining.clamp(MIN_LINE_BUDGET, LINE_BUDGET);
            let deadline = Deadline(Instant::now() + budget);
            // fend should never panic, but a bug in it must not take the app down.
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                fend_core::evaluate_with_interrupt(&input, &mut ctx, &deadline)
            }));
            let Ok(Ok(value)) = outcome else {
                continue; // errors are silently dropped
            };

            if let Some((name, id)) = target {
                vars.define(name, id, preprocess::is_percent_literal(parsed.expr));
            }
            if parsed.show {
                let opts = FormatOptions {
                    currency_codes: codes,
                    raw_numbers: prepared.raw_numbers,
                };
                if let Some(result) = format::format_result(&value, &opts) {
                    results.push(LineResult {
                        line: index,
                        result,
                    });
                }
            }
        }
        results
    }
}

/// fend's interrupt: stop once the deadline has passed.
struct Deadline(Instant);

impl fend_core::Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() >= self.0
    }
}

/// fend's exchange-rate callback, backed by the table given to the engine.
struct RateTable(Arc<HashMap<String, f64>>);

impl fend_core::ExchangeRateFnV2 for RateTable {
    fn relative_to_base_currency(
        &self,
        currency: &str,
        _options: &fend_core::ExchangeRateFnV2Options,
    ) -> Result<f64, Box<dyn std::error::Error + Send + Sync + 'static>> {
        self.0
            .get(&currency.to_ascii_uppercase())
            .copied()
            .ok_or_else(|| format!("no exchange rate for {currency}").into())
    }
}

/// The parts of a Frankfurter response we use.
#[derive(serde::Deserialize)]
struct FrankfurterResponse {
    #[serde(default)]
    amount: Option<f64>,
    base: String,
    date: String,
    rates: HashMap<String, f64>,
}

/// Parse the JSON returned by https://api.frankfurter.dev/v1/latest?base=EUR into
/// [`ExchangeRates`] (the base currency itself is included with rate 1.0).
pub fn parse_frankfurter_json(json: &str) -> Result<ExchangeRates, String> {
    let response: FrankfurterResponse =
        serde_json::from_str(json).map_err(|e| format!("invalid exchange-rate data: {e}"))?;
    let base = response.base.trim().to_ascii_uppercase();
    if base.is_empty() {
        return Err("invalid exchange-rate data: empty base currency".into());
    }
    // Rates are for `amount` units of the base (1 unless asked otherwise).
    let amount = response
        .amount
        .filter(|a| a.is_finite() && *a > 0.0)
        .unwrap_or(1.0);
    let mut rates: HashMap<String, f64> = response
        .rates
        .into_iter()
        .filter(|(_, v)| v.is_finite() && *v > 0.0)
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v / amount))
        .collect();
    if rates.is_empty() {
        return Err("invalid exchange-rate data: no rates".into());
    }
    rates.insert(base.clone(), 1.0);
    Ok(ExchangeRates {
        base,
        date: response.date,
        rates,
    })
}
