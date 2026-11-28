//! Everything that happens to a line before fend sees it:
//!
//! 1. [`parse_line`] splits a line into an optional assignment target and an
//!    expression, and decides whether it asks for a result (ends with "=").
//! 2. [`prepare`] rewrites the expression:
//!    - currency symbols fend can't read ("€20", "₹100", "USD 100") become
//!      "20€", "100 INR", "100 USD";
//!    - "√16" becomes "sqrt(16)", the word "percent" becomes "%", and "in"
//!      right after a number is the unit inch ("72 in to cm");
//!    - user variables (also multi-word ones like "monthly rent") become
//!      internal identifiers (`_nv0`, `_nv1`, ...), so they never clash with
//!      fend keywords or units;
//!    - percentages get Apple-Math-Notes semantics: "80 + 15%" means 80 plus
//!      15% of 80, and any other "N%" is the plain number N/100.
//!
//!    It also reports whether the expression looks like math at all (contains a
//!    digit, a known variable, or a known constant/function, and no malformed
//!    number such as "1,2"), so ordinary text that ends in "=" is never
//!    evaluated.

use std::collections::{HashMap, HashSet};

/// Longest variable name, in words ("the total cost of the trip").
const MAX_NAME_WORDS: usize = 6;

/// Marks a variable that holds a percentage ("tip = 15%") so that
/// "dinner + tip" means dinner plus 15% of dinner. Never reaches fend.
const PCT_MARK: char = '\u{E000}';

/// Constants and functions that make a digit-less expression worth evaluating.
const KNOWN_WORDS: &[&str] = &[
    "pi",
    "π",
    "tau",
    "τ",
    "e",
    "phi",
    "sqrt",
    "cbrt",
    "abs",
    "floor",
    "ceil",
    "round",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "ln",
    "log",
    "log2",
    "log10",
    "exp",
    "fib",
    "fibonacci",
];

/// Single words that can't be variable names (fend keywords and functions).
const RESERVED_NAMES: &[&str] = &[
    "to",
    "in",
    "as",
    "of",
    "per",
    "mod",
    "and",
    "or",
    "xor",
    "not",
    "if",
    "then",
    "else",
    "true",
    "false",
    "let",
    "def",
    "into",
    "sqrt",
    "cbrt",
    "abs",
    "floor",
    "ceil",
    "round",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "ln",
    "log",
    "log2",
    "log10",
    "exp",
    "fib",
    "fibonacci",
    "percent",
];

/// Words that ask fend for a specific number format: we then keep fend's digits.
const RAW_FORMAT_WORDS: &[&str] = &[
    "hex",
    "hexadecimal",
    "bin",
    "binary",
    "oct",
    "octal",
    "base",
    "ternary",
    "senary",
    "seximal",
    "dp",
    "sf",
    "exact",
    "frac",
    "fraction",
    "mixed_frac",
    "mixed_fraction",
    "float",
];

/// Prefix currency symbols fend can't parse, and what to append after the number.
/// (`$`, `£` and `¥` work natively in front of a number.)
const CURRENCY_PREFIXES: &[(&str, &str)] = &[
    ("US$", " USD"),
    ("AU$", " AUD"),
    ("CA$", " CAD"),
    ("NZ$", " NZD"),
    ("HK$", " HKD"),
    ("A$", " AUD"),
    ("C$", " CAD"),
    ("S$", " SGD"),
    ("R$", " BRL"),
    ("€", "€"),
    ("₹", " INR"),
    ("₩", " KRW"),
    ("₽", " RUB"),
    ("₪", " ILS"),
    ("₱", " PHP"),
    ("฿", " THB"),
    ("₫", " VND"),
    ("₴", " UAH"),
    ("₦", " NGN"),
    ("₺", " TRY"),
];

/// One line of a note, split into its parts.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ParsedLine<'a> {
    /// `Some("monthly rent")` for "monthly rent = 1450".
    pub name: Option<&'a str>,
    /// The expression to evaluate (trimmed, non-empty).
    pub expr: &'a str,
    /// The line ends with "=": show a ghost result.
    pub show: bool,
}

/// Splits a line. Returns `None` for lines that are neither an assignment nor
/// a request for a result (ordinary text, or "rent + food = 2050" which already
/// has an accepted result).
pub(super) fn parse_line(line: &str) -> Option<ParsedLine<'_>> {
    let trimmed = line.trim();
    let (body, show) = match trimmed.strip_suffix('=') {
        Some(body) => (body, true),
        None => (trimmed, false),
    };
    let parts: Vec<&str> = body.split('=').collect();
    let (name, expr) = match (parts.as_slice(), show) {
        // "2 + 3 ="
        ([expr], true) => (None, *expr),
        // "rent = 1450", "total = rent + food =", "total = rent + food = 2050"
        ([name, expr], _) | ([name, expr, _], false) if is_valid_name(name) => {
            (Some(name.trim()), *expr)
        }
        _ => return None,
    };
    let expr = expr.trim();
    if expr.is_empty() {
        return None;
    }
    Some(ParsedLine { name, expr, show })
}

/// A variable name: 1 to [`MAX_NAME_WORDS`] words of letters, digits and "_",
/// each word starting with a letter or "_".
fn is_valid_name(name: &str) -> bool {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() || words.len() > MAX_NAME_WORDS {
        return false;
    }
    let word_ok = |w: &str| {
        let mut chars = w.chars();
        chars.next().is_some_and(is_word_start) && chars.all(is_word_char)
    };
    if !words.iter().all(|w| word_ok(w)) || words[0].starts_with("_nv") {
        return false;
    }
    !(words.len() == 1 && RESERVED_NAMES.contains(&words[0].to_lowercase().as_str()))
}

/// User variables defined so far, mapped to fend identifiers.
///
/// Names match case-insensitively ("Rent" = "rent"), except one-letter names
/// ("M" and "m" are different, as usual in maths).
#[derive(Debug, Default)]
pub(super) struct Variables {
    ids: HashMap<String, String>,
    max_words: usize,
    /// Identifiers whose value was given as a percentage ("tip = 15%").
    percent_ids: HashSet<String>,
}

impl Variables {
    fn key<S: AsRef<str>>(words: &[S]) -> String {
        if let [word] = words
            && word.as_ref().chars().count() == 1
        {
            return word.as_ref().to_string();
        }
        words
            .iter()
            .map(|w| w.as_ref().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The fend identifier for `name`: the existing one, or the next free one.
    pub(super) fn id_for(&self, name: &str) -> String {
        let words: Vec<&str> = name.split_whitespace().collect();
        self.ids
            .get(&Self::key(&words))
            .cloned()
            .unwrap_or_else(|| format!("_nv{}", self.ids.len()))
    }

    /// Records `name` -> `id`; `is_percent` when it was assigned "N%".
    pub(super) fn define(&mut self, name: &str, id: String, is_percent: bool) {
        let words: Vec<&str> = name.split_whitespace().collect();
        self.max_words = self.max_words.max(words.len());
        if is_percent {
            self.percent_ids.insert(id.clone());
        } else {
            self.percent_ids.remove(&id);
        }
        self.ids.insert(Self::key(&words), id);
    }

    /// Longest variable name starting at token `i`: (identifier, tokens used).
    fn match_at(&self, toks: &[Tok<'_>], i: usize) -> Option<(&str, usize)> {
        for n_words in (1..=self.max_words).rev() {
            let mut words = Vec::with_capacity(n_words);
            for w in 0..n_words {
                let at = i + 2 * w;
                if w > 0 && !matches!(toks.get(at - 1), Some(Tok::Space(_))) {
                    break;
                }
                match toks.get(at) {
                    Some(Tok::Word(word)) => words.push(*word),
                    _ => break,
                }
            }
            if words.len() == n_words
                && let Some(id) = self.ids.get(&Self::key(&words))
            {
                return Some((id, 2 * n_words - 1));
            }
        }
        None
    }
}

/// An expression ready for fend.
#[derive(Debug)]
pub(super) struct Prepared {
    pub text: String,
    /// Contains a digit, a known variable or a known constant/function, and
    /// no malformed number: worth handing to fend.
    pub plausible: bool,
    /// The user asked for a specific output format ("to hex", "to 3 dp").
    pub raw_numbers: bool,
}

pub(super) fn prepare(
    expr: &str,
    vars: &Variables,
    currency_codes: Option<&HashMap<String, f64>>,
) -> Prepared {
    let text = rewrite_currency_symbols(&rewrite_superscripts(expr));
    let sub = substitute(&text, vars, currency_codes);
    let plausible = !sub.bad_number
        && (sub.used_variable
            || sub.known_word
            || expr.chars().any(|c| c.is_ascii_digit() || c == '√'));
    Prepared {
        text: rewrite_percentages(&sub.text).replace(PCT_MARK, ""),
        plausible,
        raw_numbers: sub.raw_numbers,
    }
}

/// Deepest parenthesis nesting in `s`.
pub(super) fn paren_depth(s: &str) -> usize {
    let (mut depth, mut max) = (0usize, 0usize);
    for c in s.chars() {
        match c {
            '(' => {
                depth += 1;
                max = max.max(depth);
            }
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max
}

// ---------------------------------------------------------------------------
// Tokens

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok<'a> {
    /// Letters, digits and "_", starting with a letter or "_".
    Word(&'a str),
    /// Digits with ".", "," or "_" ("1,450.50"). "2x" is `Num("2")`, `Word("x")`.
    Num(&'a str),
    Space(&'a str),
    Other(&'a str),
}

impl<'a> Tok<'a> {
    fn text(self) -> &'a str {
        match self {
            Tok::Word(s) | Tok::Num(s) | Tok::Space(s) | Tok::Other(s) => s,
        }
    }
}

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

/// Letters, ASCII digits and "_" (not "²": "x²" is `x` followed by `²`).
fn is_word_char(c: char) -> bool {
    c.is_alphabetic() || c.is_ascii_digit() || c == '_'
}

/// "1,450" and "1,000,000.5" are thousands separators; "1,2" or "1," are not
/// (fend would read "min(1,2)" as "min(12)" = 12 minutes).
fn valid_thousands(num: &str) -> bool {
    let int = num.split('.').next().unwrap_or_default();
    if !num.contains(',') {
        return true;
    }
    if num[int.len()..].contains(',') {
        return false; // comma after the decimal point
    }
    let mut groups = int.split(',');
    let first = groups.next().unwrap_or_default();
    (1..=3).contains(&first.len())
        && groups.all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
}

/// Is the "in" after a number at `toks[i]` the unit inch ("72 in to cm",
/// "5 ft 11 in")? fend only knows "in" as the conversion keyword.
fn is_inch(toks: &[Tok<'_>], i: usize) -> bool {
    if i < 2 || !matches!(toks[i - 1], Tok::Space(_)) || !matches!(toks[i - 2], Tok::Num(_)) {
        return false;
    }
    let next = toks[i + 1..].iter().find(|t| !matches!(t, Tok::Space(_)));
    match next {
        None => true,
        Some(Tok::Word(w)) => matches!(*w, "to" | "as" | "in"),
        Some(Tok::Other(o)) => matches!(*o, "+" | "-" | "−" | "*" | "/" | ")" | "×" | "÷"),
        _ => false,
    }
}

fn tokenize(s: &str) -> Vec<Tok<'_>> {
    let mut toks = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let continues: fn(char) -> bool = if c.is_whitespace() {
            char::is_whitespace
        } else if c.is_ascii_digit() {
            |c| c.is_ascii_digit() || matches!(c, '.' | ',' | '_')
        } else if is_word_start(c) {
            is_word_char
        } else {
            |_| false
        };
        let mut end = start + c.len_utf8();
        while let Some(&(i, next)) = chars.peek() {
            if !continues(next) {
                break;
            }
            end = i + next.len_utf8();
            chars.next();
        }
        let text = &s[start..end];
        toks.push(if c.is_whitespace() {
            Tok::Space(text)
        } else if c.is_ascii_digit() {
            Tok::Num(text)
        } else if is_word_start(c) {
            Tok::Word(text)
        } else {
            Tok::Other(text)
        });
    }
    toks
}

// ---------------------------------------------------------------------------
// Superscripts

fn superscript_digit(c: char) -> Option<char> {
    Some(match c {
        '⁰' => '0',
        '¹' => '1',
        '²' => '2',
        '³' => '3',
        '⁴' => '4',
        '⁵' => '5',
        '⁶' => '6',
        '⁷' => '7',
        '⁸' => '8',
        '⁹' => '9',
        '⁻' => '-',
        _ => return None,
    })
}

/// "x²" -> "x^2", "m⁻¹" -> "m^-1" (fend would read "x²" as one identifier).
fn rewrite_superscripts(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut in_run = false;
    for c in s.chars() {
        match superscript_digit(c) {
            Some(d) => {
                if !in_run {
                    out.push('^');
                    in_run = true;
                }
                out.push(d);
            }
            None => {
                in_run = false;
                out.push(c);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Currency symbols

/// Length in bytes of the number starting at the beginning of `s` (0 if none).
/// Trailing "," and "." are not part of it ("€20, then" -> "20").
fn number_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let starts = bytes.first().is_some_and(u8::is_ascii_digit)
        || (bytes.first() == Some(&b'.') && bytes.get(1).is_some_and(u8::is_ascii_digit));
    if !starts {
        return 0;
    }
    let mut len = bytes
        .iter()
        .position(|b| !(b.is_ascii_digit() || matches!(b, b'.' | b',' | b'_')))
        .unwrap_or(bytes.len());
    while len > 0 && matches!(bytes[len - 1], b'.' | b',') {
        len -= 1;
    }
    len
}

/// "€20" -> "20€", "₹100" / "100₹" -> "100 INR", "US$5" -> "5 USD".
fn rewrite_currency_symbols(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let mut i = 0;
    let mut prev: Option<char> = None;
    'outer: while let Some(c) = s[i..].chars().next() {
        for (sym, suffix) in CURRENCY_PREFIXES {
            if !s[i..].starts_with(sym) {
                continue;
            }
            // "XCA$5" is not "CA$5"
            if sym.starts_with(|c: char| c.is_ascii_alphabetic())
                && prev.is_some_and(|p| p.is_alphanumeric() || p == '_')
            {
                continue;
            }
            let after = i + sym.len();
            let rest = &s[after..];
            let num_start = after + (rest.len() - rest.trim_start().len());
            let len = number_len(&s[num_start..]);
            if len > 0 {
                out.push_str(&s[num_start..num_start + len]);
                out.push_str(suffix);
                i = num_start + len;
            } else {
                // A symbol after the number ("100₹"), or on its own.
                if *sym == "€" || sym.ends_with('$') {
                    out.push_str(sym);
                } else {
                    out.push_str(suffix);
                    out.push(' ');
                }
                i = after;
            }
            prev = s[..i].chars().next_back();
            continue 'outer;
        }
        out.push(c);
        i += c.len_utf8();
        prev = Some(c);
    }
    out
}

// ---------------------------------------------------------------------------
// Variables, "√", "percent", "USD 100"

struct Substituted {
    text: String,
    used_variable: bool,
    known_word: bool,
    raw_numbers: bool,
    /// A number with a comma that is not a thousands separator ("1,2").
    bad_number: bool,
}

fn substitute(
    s: &str,
    vars: &Variables,
    currency_codes: Option<&HashMap<String, f64>>,
) -> Substituted {
    let toks = tokenize(s);
    let mut res = Substituted {
        text: String::with_capacity(s.len() + 16),
        used_variable: false,
        known_word: false,
        raw_numbers: false,
        bad_number: false,
    };
    let mut i = 0;
    while i < toks.len() {
        match toks[i] {
            Tok::Other("√") => {
                // "√16" -> "sqrt(16)", "√x" -> "sqrt(x)", "√(...)" -> "sqrt(...)"
                res.known_word = true;
                if needs_space_before(&res.text) {
                    res.text.push(' ');
                }
                match toks.get(i + 1) {
                    Some(Tok::Num(num)) => {
                        res.bad_number |= !valid_thousands(num);
                        res.text.push_str(&format!("sqrt({num})"));
                        i += 2;
                    }
                    Some(Tok::Word(word)) => {
                        let (operand, used) = match vars.match_at(&toks, i + 1) {
                            Some((id, n)) => {
                                res.used_variable = true;
                                (id.to_string(), n)
                            }
                            None => (word.to_string(), 1),
                        };
                        res.text.push_str(&format!("sqrt({operand})"));
                        i += 1 + used;
                    }
                    _ => {
                        res.text.push_str("sqrt");
                        i += 1;
                    }
                }
            }
            Tok::Word(word) => {
                if let Some((id, used)) = vars.match_at(&toks, i) {
                    if needs_space_before(&res.text) {
                        res.text.push(' ');
                    }
                    res.text.push_str(id);
                    if vars.percent_ids.contains(id) {
                        res.text.push(PCT_MARK);
                    }
                    res.used_variable = true;
                    i += used;
                    continue;
                }
                if word == "in" && is_inch(&toks, i) {
                    res.text.push_str("inches");
                    i += 1;
                    continue;
                }
                let lower = word.to_lowercase();
                if lower == "percent" {
                    res.text.push('%');
                    i += 1;
                    continue;
                }
                // "USD 100" -> "100 USD"
                if let (Some(codes), Some(Tok::Space(_)), Some(Tok::Num(num))) =
                    (currency_codes, toks.get(i + 1), toks.get(i + 2))
                    && word.len() == 3
                    && word.bytes().all(|b| b.is_ascii_uppercase())
                    && codes.contains_key(word)
                {
                    res.bad_number |= !valid_thousands(num);
                    res.text.push_str(&format!("{num} {word}"));
                    i += 3;
                    continue;
                }
                res.known_word |= KNOWN_WORDS.contains(&lower.as_str());
                res.raw_numbers |= RAW_FORMAT_WORDS.contains(&lower.as_str());
                res.text.push_str(word);
                i += 1;
            }
            tok => {
                if let Tok::Num(num) = tok {
                    res.bad_number |= !valid_thousands(num);
                }
                res.text.push_str(tok.text());
                i += 1;
            }
        }
    }
    res
}

/// An identifier glued to a number or word would merge with it ("2x" -> "2 _nv0").
fn needs_space_before(out: &str) -> bool {
    out.chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
}

// ---------------------------------------------------------------------------
// Percentages

/// Apple-Math-Notes percentages:
/// - "A + N%" -> "(A) * (1 + N/100)", "A - N%" -> "(A) * (1 - N/100)";
/// - "N% of X" is left to fend (which does it right);
/// - any other "N%" -> "(N/100)" ("200 * 50%" = 100, "20%" = 0.2).
///
/// "50 % 7" (a number after the "%") stays a modulo.
pub(super) fn rewrite_percentages(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    rewrite_pct(&chars)
}

fn rewrite_pct(chars: &[char]) -> String {
    // Parenthesised groups first, innermost out. (Depth is bounded by the caller.)
    let mut flat = String::with_capacity(chars.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' {
            let close = matching_paren(chars, i);
            let inner_end = close.unwrap_or(chars.len());
            flat.push('(');
            flat.push_str(&rewrite_pct(&chars[i + 1..inner_end]));
            match close {
                Some(c) => {
                    flat.push(')');
                    i = c + 1;
                }
                None => i = chars.len(),
            }
        } else {
            flat.push(chars[i]);
            i += 1;
        }
    }

    let flat: Vec<char> = flat.chars().collect();
    let mut acc = String::with_capacity(flat.len() + 16);
    let mut acc_is_pct = false;
    for (op, term) in split_terms(&flat) {
        let pct = parse_pct_literal(&term);
        match (op, pct) {
            (None, Some((frac, suffix))) if suffix.is_empty() => {
                acc = format!("({frac})");
                acc_is_pct = true;
            }
            (None, _) => acc = replace_pct_literals(&term),
            (Some(op), Some((frac, suffix))) if !acc.trim().is_empty() => {
                let sign = if op == '+' { '+' } else { '-' };
                acc = if acc_is_pct {
                    format!("{acc} {sign} ({frac}){suffix}")
                } else {
                    format!("({acc}) * (1 {sign} {frac}){suffix}")
                };
            }
            (Some(op), _) => {
                acc.push(op);
                acc.push_str(&replace_pct_literals(&term));
                acc_is_pct = false;
            }
        }
    }
    acc
}

fn matching_paren(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits on top-level binary "+" and "-": [(None, "80 "), (Some('+'), " 15%")].
/// The operator char is kept as written so unchanged terms re-join exactly.
fn split_terms(chars: &[char]) -> Vec<(Option<char>, String)> {
    let mut terms = Vec::new();
    let mut cur = String::new();
    let mut op = None;
    let mut depth = 0usize;
    let mut prev_sig: Option<char> = None;
    for (idx, &c) in chars.iter().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 && matches!(c, '+' | '-' | '−') && is_binary_op(chars, idx, prev_sig) {
            terms.push((op, std::mem::take(&mut cur)));
            op = Some(c);
        } else {
            cur.push(c);
        }
        if !c.is_whitespace() {
            prev_sig = Some(c);
        }
    }
    terms.push((op, cur));
    terms
}

fn is_binary_op(chars: &[char], idx: usize, prev_sig: Option<char>) -> bool {
    let Some(prev) = prev_sig else {
        return false; // leading sign
    };
    if matches!(
        prev,
        '+' | '-' | '−' | '*' | '/' | '×' | '÷' | '^' | '(' | ',' | '=' | '·'
    ) {
        return false; // unary sign after an operator
    }
    // "1e-5"
    let scientific = idx >= 2
        && matches!(chars[idx - 1], 'e' | 'E')
        && chars[idx - 2].is_ascii_digit()
        && chars.get(idx + 1).is_some_and(char::is_ascii_digit);
    !scientific
}

/// A percentage term, as the fraction it stands for plus any conversion after it:
/// "15%" -> ("15/100", ""), "15% to EUR" -> ("15/100", " to EUR"),
/// a percentage variable "_nv3\u{E000}" -> ("_nv3", ""). Anything else -> None.
fn parse_pct_literal(term: &str) -> Option<(String, String)> {
    let t: Vec<char> = term.trim().chars().collect();
    let (frac, after) = if let Some(mark) = t.iter().position(|&c| c == PCT_MARK) {
        let id: String = t[..mark].iter().collect();
        let is_id =
            id.len() > 3 && id.starts_with("_nv") && id[3..].bytes().all(|b| b.is_ascii_digit());
        if !is_id {
            return None;
        }
        (id, mark + 1)
    } else {
        let num_end = t
            .iter()
            .position(|c| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '_')))
            .unwrap_or(t.len());
        if !t[..num_end].iter().any(char::is_ascii_digit) {
            return None;
        }
        let mut i = num_end;
        while i < t.len() && t[i].is_whitespace() {
            i += 1;
        }
        if t.get(i) != Some(&'%') {
            return None;
        }
        let num: String = t[..num_end].iter().collect();
        (format!("{num}/100"), i + 1)
    };
    let rest: String = t[after..].iter().collect();
    let rest = rest.trim();
    if rest.is_empty() {
        return Some((frac, String::new()));
    }
    let keyword = rest.split_whitespace().next().unwrap_or_default();
    if matches!(keyword, "to" | "in" | "as") && rest.len() > keyword.len() {
        return Some((frac, format!(" {rest}")));
    }
    None
}

/// Is `expr` a bare percentage ("15%", "2.5 %")?
pub(super) fn is_percent_literal(expr: &str) -> bool {
    !expr.contains(PCT_MARK) && parse_pct_literal(expr).is_some_and(|(_, suffix)| suffix.is_empty())
}

/// "N%" -> "(N/100)" wherever the "%" is a percent sign (not "N% of", not modulo).
fn replace_pct_literals(term: &str) -> String {
    let chars: Vec<char> = term.chars().collect();
    let mut out = String::with_capacity(term.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts_number =
            c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit));
        let glued = i > 0 && (chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '_' | '.'));
        if !starts_number || glued {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && (chars[j].is_ascii_digit() || matches!(chars[j], '.' | ',' | '_'))
        {
            j += 1;
        }
        let mut k = j;
        while k < chars.len() && chars[k].is_whitespace() {
            k += 1;
        }
        if chars.get(k) == Some(&'%') && is_percent_sign(&chars, k + 1) {
            out.push('(');
            out.extend(&chars[i..j]);
            out.push_str("/100)");
            i = k + 1;
        } else {
            out.extend(&chars[i..j]);
            i = j;
        }
    }
    out
}

/// What follows a "%" decides between percent ("50% * 2", "50%") and
/// modulo / "of" ("50 % 7", "15% of 80").
fn is_percent_sign(chars: &[char], after: usize) -> bool {
    let rest: String = chars[after.min(chars.len())..].iter().collect();
    let rest = rest.trim_start();
    let Some(next) = rest.chars().next() else {
        return true;
    };
    if matches!(
        next,
        '+' | '-' | '−' | '*' | '/' | '×' | '÷' | '^' | ')' | ';'
    ) {
        return true;
    }
    let word: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    matches!(word.as_str(), "to" | "in" | "as")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: &str) -> Option<(Option<&str>, &str, bool)> {
        parse_line(s).map(|p| (p.name, p.expr, p.show))
    }

    #[test]
    fn parses_lines() {
        assert_eq!(line("2 + 3 ="), Some((None, "2 + 3", true)));
        assert_eq!(line("  2 + 3 =   "), Some((None, "2 + 3", true)));
        assert_eq!(line("rent = 1450"), Some((Some("rent"), "1450", false)));
        assert_eq!(
            line("monthly rent = 1450"),
            Some((Some("monthly rent"), "1450", false))
        );
        assert_eq!(
            line("total = rent + food ="),
            Some((Some("total"), "rent + food", true))
        );
        assert_eq!(
            line("total = rent + food = 2050"),
            Some((Some("total"), "rent + food", false))
        );
        assert_eq!(line("rent + food = 2050"), None);
        assert_eq!(line("2 + 3"), None);
        assert_eq!(line("="), None);
        assert_eq!(line("= ="), None);
        assert_eq!(line("2 == 2 ="), None);
        assert_eq!(line("x >= 5 ="), None);
        assert_eq!(line("to = 5"), None);
        assert_eq!(line("Chapter 1 = intro"), None);
        assert_eq!(line(""), None);
    }

    #[test]
    fn tokenizes() {
        assert_eq!(
            tokenize("2x+rent_1 1,450.5€"),
            vec![
                Tok::Num("2"),
                Tok::Word("x"),
                Tok::Other("+"),
                Tok::Word("rent_1"),
                Tok::Space(" "),
                Tok::Num("1,450.5"),
                Tok::Other("€"),
            ]
        );
    }

    #[test]
    fn substitutes_variables() {
        let mut vars = Variables::default();
        vars.define("rent", "_nv0".into(), false);
        vars.define("monthly rent", "_nv1".into(), false);
        vars.define("x", "_nv2".into(), false);
        let p = prepare("Monthly  Rent * 12 + rent + 2x", &vars, None);
        assert_eq!(p.text, "_nv1 * 12 + _nv0 + 2 _nv2");
        assert!(p.plausible);
        // one-letter names are case-sensitive; words inside others are untouched
        assert_eq!(
            prepare("X + rents + 0x10", &vars, None).text,
            "X + rents + 0x10"
        );
    }

    #[test]
    fn rewrites_currency_symbols() {
        assert_eq!(rewrite_currency_symbols("€20 + $5"), "20€ + $5");
        assert_eq!(
            rewrite_currency_symbols("€ 1,450.50 to USD"),
            "1,450.50€ to USD"
        );
        assert_eq!(rewrite_currency_symbols("₹100 + 50₹"), "100 INR + 50 INR ");
        assert_eq!(rewrite_currency_symbols("US$5 + C$3"), "5 USD + 3 CAD");
        assert_eq!(rewrite_currency_symbols("XCA$5"), "XCA$5");
        let codes: HashMap<String, f64> = [("USD".to_string(), 1.0)].into();
        assert_eq!(
            substitute("USD 100 to EUR", &Variables::default(), Some(&codes)).text,
            "100 USD to EUR"
        );
    }

    #[test]
    fn rewrites_percentages() {
        assert_eq!(rewrite_percentages("80 + 15%"), "(80 ) * (1 + 15/100)");
        assert_eq!(rewrite_percentages("80 - 15%"), "(80 ) * (1 - 15/100)");
        assert_eq!(rewrite_percentages("15% of 80"), "15% of 80");
        assert_eq!(rewrite_percentages("20%"), "(20/100)");
        assert_eq!(rewrite_percentages("200 * 50%"), "200 * (50/100)");
        assert_eq!(rewrite_percentages("50 % 7"), "50 % 7");
        assert_eq!(rewrite_percentages("50% + 25%"), "(50/100) + (25/100)");
        assert_eq!(
            rewrite_percentages("(80 + 15%) * 2"),
            "((80 ) * (1 + 15/100)) * 2"
        );
        assert_eq!(rewrite_percentages("1e-5 + 2"), "1e-5 + 2");
        assert_eq!(rewrite_percentages("-5 - -3"), "-5 - -3");
        assert_eq!(
            rewrite_percentages("80 USD + 15% to EUR"),
            "(80 USD ) * (1 + 15/100) to EUR"
        );
    }

    #[test]
    fn thousands_separators() {
        assert!(valid_thousands("1450"));
        assert!(valid_thousands("1,450"));
        assert!(valid_thousands("1,000,000.25"));
        assert!(valid_thousands("12,345"));
        assert!(!valid_thousands("1,2"));
        assert!(!valid_thousands("1,45"));
        assert!(!valid_thousands("1,"));
        assert!(!valid_thousands("1234,567"));
        assert!(!valid_thousands("1.5,000"));
    }

    #[test]
    fn superscripts() {
        assert_eq!(
            rewrite_superscripts("x² + 3³ + m⁻¹ + 2¹⁰"),
            "x^2 + 3^3 + m^-1 + 2^10"
        );
    }

    #[test]
    fn inches() {
        let vars = Variables::default();
        assert_eq!(prepare("72 in to cm", &vars, None).text, "72 inches to cm");
        assert_eq!(
            prepare("5 ft 11 in to cm", &vars, None).text,
            "5 ft 11 inches to cm"
        );
        assert_eq!(prepare("5 km in miles", &vars, None).text, "5 km in miles");
    }

    #[test]
    fn percentage_variables() {
        let mut vars = Variables::default();
        vars.define("tip", "_nv0".into(), true);
        vars.define("dinner", "_nv1".into(), false);
        assert_eq!(
            prepare("dinner + tip", &vars, None).text,
            "(_nv1 ) * (1 + _nv0)"
        );
        assert_eq!(prepare("dinner * tip", &vars, None).text, "_nv1 * _nv0");
        assert_eq!(prepare("tip", &vars, None).text, "(_nv0)");
        assert!(is_percent_literal("15%"));
        assert!(is_percent_literal(" 2.5 % "));
        assert!(!is_percent_literal("15% of 80"));
        assert!(!is_percent_literal("15"));
    }

    #[test]
    fn plausibility() {
        let vars = Variables::default();
        assert!(!prepare("Hello world", &vars, None).plausible);
        assert!(!prepare("a", &vars, None).plausible);
        assert!(prepare("pi", &vars, None).plausible);
        assert!(prepare("√x", &vars, None).plausible);
        assert!(prepare("Chapter 1", &vars, None).plausible);
        assert!(!prepare("min(1,2)", &vars, None).plausible);
        assert!(!prepare("1,45 + 1", &vars, None).plausible);
    }
}
