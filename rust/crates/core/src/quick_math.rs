//! The quick-math bar's expression evaluator (issue #6): a trader types
//! `1.5k / 3 + (20 - 2.5) * 4` and sees the result before copying it.
//!
//! Neither reference has this, so there is nothing to port; it is Wraex's own and
//! stays game-agnostic. The language is small on purpose: decimal numbers with an
//! optional unit suffix (`k` and `m` by default), `+ - * /` with the usual
//! precedence, unary signs and parentheses. [`Units`] is the hook for
//! currency-aware maths: [`evaluate_currency`] passes a game's [`Currencies`] to
//! the parser, so this module never learns a game's currency names.
//!
//! A tokenizer with byte offsets feeds a recursive-descent parser that evaluates
//! while it parses. Nesting (parentheses and unary signs) is capped at
//! [`MAX_DEPTH`], so no input can exhaust the stack.

use std::cell::RefCell;

/// What a word after a number means: `k` → 1 000. [`Currencies`] adds a game's
/// currency words (`div`, `c`) through this hook, so keep it a trait.
pub trait Units {
    /// The factor a number followed by `word` is multiplied by, or `None` for a
    /// word it does not know. `word` arrives as typed; the implementation
    /// decides whether it is case-insensitive.
    fn factor(&self, word: &str) -> Option<f64>;
}

/// The default units: `k` and `m`, case-insensitive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Suffixes;

impl Units for Suffixes {
    fn factor(&self, word: &str) -> Option<f64> {
        if word.eq_ignore_ascii_case("k") {
            Some(1_000.0)
        } else if word.eq_ignore_ascii_case("m") {
            Some(1_000_000.0)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickMathError {
    Empty,
    /// A character that starts no token, at byte offset `at`.
    UnexpectedChar {
        at: usize,
        found: char,
    },
    /// A token where it cannot go (`5 * * 2`, `)` without `(`), at byte offset `at`.
    UnexpectedToken {
        at: usize,
    },
    /// The input ended where a number or `(` was needed (`5 +`, `(`).
    UnexpectedEnd,
    /// A `(` that is never closed; `at` is the `(`'s byte offset.
    UnclosedParen {
        at: usize,
    },
    UnknownUnit {
        at: usize,
        word: String,
    },
    /// A malformed number such as `1.2.3`.
    BadNumber {
        at: usize,
    },
    DivisionByZero,
    Overflow,
    /// More than `MAX_DEPTH` nested parentheses / unary operators.
    TooDeep,
}

impl std::fmt::Display for QuickMathError {
    #[expect(
        clippy::use_debug,
        reason = "the error text shows a character exactly as Rust's Debug does, quotes and escapes included"
    )]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("empty expression"),
            Self::UnexpectedChar { found, .. } => write!(f, "unexpected character {found:?}"),
            Self::UnexpectedToken { .. } => f.write_str("unexpected token"),
            Self::UnexpectedEnd => f.write_str("unexpected end of expression"),
            Self::UnclosedParen { .. } => f.write_str("missing \")\""),
            Self::UnknownUnit { word, .. } => write!(f, "unknown unit {word:?}"),
            Self::BadNumber { .. } => f.write_str("bad number"),
            Self::DivisionByZero => f.write_str("division by zero"),
            Self::Overflow => f.write_str("number out of range"),
            Self::TooDeep => f.write_str("expression nested too deeply"),
        }
    }
}

impl std::error::Error for QuickMathError {}

/// How many levels of parentheses and unary signs may nest; one more is
/// [`QuickMathError::TooDeep`].
pub const MAX_DEPTH: usize = 64;

/// The most decimals [`format_plain`] and [`format_grouped`] keep.
pub const MAX_DECIMALS: usize = 4;

/// `input` with the default units.
pub fn evaluate(input: &str) -> Result<f64, QuickMathError> {
    evaluate_with(input, &Suffixes)
}

/// `input` with the given units.
pub fn evaluate_with(input: &str, units: &dyn Units) -> Result<f64, QuickMathError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Err(QuickMathError::Empty);
    }
    let mut parser = Parser { tokens: &tokens, pos: 0, units };
    let value = parser.expression(0)?;
    parser.peek_at().map_or(Ok(value), |at| Err(QuickMathError::UnexpectedToken { at }))
}

/// One currency the bar knows, valued in the base currency.
#[derive(Debug, Clone, PartialEq)]
pub struct Currency {
    /// The short name the result is shown with, e.g. `"div"`, `"c"`, `"ex"`.
    pub short: String,
    /// Every word that names it, lowercase, e.g. `["d", "div", "divine", "divines"]`.
    /// `short` must be among them.
    pub aliases: Vec<String>,
    /// How many base-currency units one of it is worth (the base currency itself is
    /// `1.0`).
    pub value: f64,
}

/// The currencies an evaluation knows: `base` is the `short` of the one every
/// amount is converted through.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Currencies {
    /// The `short` of the base currency every [`Currency::value`] is expressed in.
    pub base: String,
    /// The currencies the bar offers.
    pub list: Vec<Currency>,
}

impl Currencies {
    /// The currency a word names (case-insensitive alias match).
    pub fn find(&self, word: &str) -> Option<&Currency> {
        self.list.iter().find(|currency| currency.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(word)))
    }
}

/// `k` and `m` first, then the currency aliases, so a currency can never shadow
/// the default thousand and million.
impl Units for Currencies {
    fn factor(&self, word: &str) -> Option<f64> {
        Suffixes.factor(word).or_else(|| self.find(word).map(|currency| currency.value))
    }
}

/// A result and the currency it is in; `None` for a plain number.
#[derive(Debug, Clone, PartialEq)]
pub struct Amount {
    /// The amount in [`Amount::unit`]'s currency, or a plain number without one.
    pub value: f64,
    /// A [`Currency::short`], or `None` for a plain number.
    pub unit: Option<String>,
}

/// `input` with currency-aware units: `3div * 2`, `450c / 12`, `450 to div`.
///
/// A trailing `to <currency>` or `in <currency>` converts into that currency:
/// `1d to c` is 200 `c`. Without one, the result stays in the single currency the
/// expression named (`3div * 2` is 6 `div`), comes out in the base currency when
/// several were mixed (`2.5div - 300c` is 200 `c`), and stays a plain number when
/// none was named (`1.5k / 3` is 500).
pub fn evaluate_currency(input: &str, currencies: &Currencies) -> Result<Amount, QuickMathError> {
    let mut tokens = tokenize(input)?;
    let target = strip_target(&mut tokens, currencies)?;
    if is_still_typing(&tokens, currencies) {
        return Err(QuickMathError::UnexpectedEnd);
    }
    if tokens.is_empty() {
        return Err(QuickMathError::Empty);
    }
    let recorder = Recorder::new(currencies);
    let value = {
        let mut parser = Parser { tokens: &tokens, pos: 0, units: &recorder };
        let value = parser.expression(0)?;
        if let Some(at) = parser.peek_at() {
            return Err(QuickMathError::UnexpectedToken { at });
        }
        value
    };
    let named = recorder.named.into_inner();
    if let Some(currency) = target {
        return Ok(Amount { value: divide(value, currency.value)?, unit: Some(currency.short.clone()) });
    }
    let single = match named.split_first() {
        Some((first, rest)) if rest.iter().all(|short| short == first) => currencies.find(first),
        _ => None,
    };
    if let Some(currency) = single {
        return Ok(Amount { value: divide(value, currency.value)?, unit: Some(currency.short.clone()) });
    }
    if named.is_empty() {
        return Ok(Amount { value, unit: None });
    }
    Ok(Amount { value, unit: Some(currencies.base.clone()) })
}

/// How the result is copied to the clipboard: plain ASCII, no grouping, at most
/// [`MAX_DECIMALS`] decimals, rounded half away from zero, trailing zeros and a
/// trailing `.` dropped, `-0` → `0`.
pub fn format_plain(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() { "-inf".to_owned() } else { "inf".to_owned() };
    }
    let (int_part, frac_part) = decimals(value.abs());
    let zero = int_part == "0" && frac_part.is_empty();
    let mut text = String::new();
    if value.is_sign_negative() && !zero {
        text.push('-');
    }
    text.push_str(&int_part);
    if !frac_part.is_empty() {
        text.push('.');
        text.push_str(&frac_part);
    }
    text
}

/// How the bar shows the result: like [`format_plain`], but the integer part is
/// grouped with `,` every three digits.
pub fn format_grouped(value: f64) -> String {
    let plain = format_plain(value);
    let (sign, rest) = plain.strip_prefix('-').map_or(("", plain.as_str()), |rest| ("-", rest));
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((int, frac)) => (int, Some(frac)),
        None => (rest, None),
    };
    let mut text = String::from(sign);
    let length = int_part.chars().count();
    for (index, digit) in int_part.chars().enumerate() {
        if index > 0 && length.saturating_sub(index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if let Some(frac) = frac_part {
        text.push('.');
        text.push_str(frac);
    }
    text
}

/// `magnitude`'s digits, rounded half away from zero to [`MAX_DECIMALS`]: the
/// integer part and the fraction without trailing zeros.
fn decimals(magnitude: f64) -> (String, String) {
    // Rust's `Display` prints the shortest digits that round-trip and never uses
    // an exponent, so 1e300 arrives as 301 characters rather than "1e300".
    let text = magnitude.to_string();
    let (int_part, frac_part) = match text.split_once('.') {
        Some((int, frac)) => (int, frac),
        None => (text.as_str(), ""),
    };
    let mut int_len = int_part.len();
    let mut digits: Vec<u8> = int_part.bytes().chain(frac_part.bytes().take(MAX_DECIMALS)).collect();
    if frac_part.as_bytes().get(MAX_DECIMALS).is_some_and(|digit| *digit >= b'5') {
        // Half away from zero: the magnitude only ever grows.
        let mut index = digits.len();
        loop {
            if index == 0 {
                digits.insert(0, b'1');
                int_len = int_len.saturating_add(1);
                break;
            }
            index = index.saturating_sub(1);
            match digits.get_mut(index) {
                Some(digit) if *digit == b'9' => *digit = b'0',
                Some(digit) => {
                    *digit = digit.saturating_add(1);
                    break;
                }
                None => break,
            }
        }
    }
    let mut frac: String = digits.split_off(int_len).into_iter().map(char::from).collect();
    let int: String = digits.into_iter().map(char::from).collect();
    while frac.ends_with('0') {
        frac.pop();
    }
    (int, frac)
}

/// One token and the byte offset it starts at.
#[derive(Debug, Clone, PartialEq)]
struct Token {
    at: usize,
    kind: TokenKind,
}

#[derive(Debug, Clone, PartialEq)]
enum TokenKind {
    Number(f64),
    Word(String),
    Plus,
    Minus,
    Star,
    Slash,
    Open,
    Close,
}

/// `input` as tokens, with whitespace dropped.
fn tokenize(input: &str) -> Result<Vec<Token>, QuickMathError> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some(&(at, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let kind = match c {
            '(' => TokenKind::Open,
            ')' => TokenKind::Close,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            c if c.is_ascii_digit() || (c == '.' && is_leading_dot(&chars)) => {
                let number = lex_number(input, &mut chars, at)?;
                tokens.push(Token { at, kind: TokenKind::Number(number) });
                continue;
            }
            c if c.is_alphabetic() => {
                let word = lex_word(&mut chars);
                tokens.push(Token { at, kind: TokenKind::Word(word) });
                continue;
            }
            c => return Err(QuickMathError::UnexpectedChar { at, found: c }),
        };
        chars.next();
        tokens.push(Token { at, kind });
    }
    Ok(tokens)
}

/// `.5`: a dot starts a number only when a digit follows it. The cursor is on the
/// dot itself.
fn is_leading_dot(chars: &std::iter::Peekable<std::str::CharIndices<'_>>) -> bool {
    chars.clone().nth(1).is_some_and(|(_, c)| c.is_ascii_digit())
}

/// A decimal number: digits with at most one `.`, either part optional.
fn lex_number(
    input: &str,
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    at: usize,
) -> Result<f64, QuickMathError> {
    let mut seen_dot = false;
    while let Some(&(_, c)) = chars.peek() {
        if c.is_ascii_digit() {
            chars.next();
        } else if c == '.' && !seen_dot {
            seen_dot = true;
            chars.next();
        } else {
            break;
        }
    }
    if chars.peek().is_some_and(|&(_, c)| c == '.') {
        return Err(QuickMathError::BadNumber { at });
    }
    let end = chars.peek().map_or(input.len(), |&(offset, _)| offset);
    let text = input.get(at..end).unwrap_or_default();
    let mut canonical = String::with_capacity(text.len().saturating_add(2));
    if text.starts_with('.') {
        canonical.push('0');
    }
    canonical.push_str(text);
    if text.ends_with('.') {
        canonical.push('0');
    }
    match canonical.parse::<f64>() {
        Ok(number) if number.is_finite() => Ok(number),
        Ok(_) => Err(QuickMathError::Overflow),
        Err(_) => Err(QuickMathError::BadNumber { at }),
    }
}

/// An alphabetic run: a unit word.
fn lex_word(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>) -> String {
    let mut word = String::new();
    while let Some(&(_, c)) = chars.peek() {
        if !c.is_alphabetic() {
            break;
        }
        word.push(c);
        chars.next();
    }
    word
}

/// The binary operator a token is, for the two operand loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

/// [`Units`] that answers like `currencies` and remembers every currency it named.
struct Recorder<'a> {
    currencies: &'a Currencies,
    named: RefCell<Vec<String>>,
}

impl<'a> Recorder<'a> {
    const fn new(currencies: &'a Currencies) -> Self {
        Self { currencies, named: RefCell::new(Vec::new()) }
    }
}

impl Units for Recorder<'_> {
    fn factor(&self, word: &str) -> Option<f64> {
        if let Some(factor) = Suffixes.factor(word) {
            return Some(factor);
        }
        let currency = self.currencies.find(word)?;
        self.named.borrow_mut().push(currency.short.clone());
        Some(currency.value)
    }
}

/// `value / divisor`, refusing a zero divisor the way the parser does.
fn divide(value: f64, divisor: f64) -> Result<f64, QuickMathError> {
    if divisor == 0.0 {
        return Err(QuickMathError::DivisionByZero);
    }
    finite(value / divisor)
}

/// Whether `word` is the `to`/`in` a conversion target follows, case-insensitively.
const fn is_connector(word: &str) -> bool {
    word.eq_ignore_ascii_case("to") || word.eq_ignore_ascii_case("in")
}

/// Whether `word` is the start of `to`/`in` (`t`, `i`), which is the user still
/// typing rather than an unknown unit.
fn is_partial_connector(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    ["to", "in"].iter().any(|connector| connector.len() > lower.len() && connector.starts_with(lower.as_str()))
}

/// Whether the input stops inside a word the user is still typing (`1d t` → `to`),
/// so raising [`QuickMathError::UnknownUnit`] would be premature.
fn is_still_typing(tokens: &[Token], currencies: &Currencies) -> bool {
    let Some(Token { kind: TokenKind::Word(word), .. }) = tokens.last() else {
        return false;
    };
    if is_connector(word) || currencies.factor(word).is_some() {
        return false;
    }
    is_partial_connector(word)
}

/// The currency a trailing `to`/`in` names, with those two tokens removed.
///
/// A trailing bare `to`/`in` is [`QuickMathError::UnexpectedEnd`]: the user has not
/// typed the target's name yet.
fn strip_target<'a>(
    tokens: &mut Vec<Token>,
    currencies: &'a Currencies,
) -> Result<Option<&'a Currency>, QuickMathError> {
    let Some(Token { at, kind: TokenKind::Word(word) }) = tokens.last() else {
        return Ok(None);
    };
    if is_connector(word) {
        return Err(QuickMathError::UnexpectedEnd);
    }
    let target_at = *at;
    let target = word.clone();
    let Some(Token { kind: TokenKind::Word(connector), .. }) = tokens.get(tokens.len().saturating_sub(2)) else {
        return Ok(None);
    };
    if !is_connector(connector) {
        return Ok(None);
    }
    let Some(currency) = currencies.find(&target) else {
        return Err(QuickMathError::UnknownUnit { at: target_at, word: target });
    };
    tokens.truncate(tokens.len().saturating_sub(2));
    Ok(Some(currency))
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    units: &'a dyn Units,
}

impl Parser<'_> {
    fn peek_kind(&self) -> Option<&TokenKind> {
        self.tokens.get(self.pos).map(|token| &token.kind)
    }

    fn peek_at(&self) -> Option<usize> {
        self.tokens.get(self.pos).map(|token| token.at)
    }

    /// The alphabetic word at the cursor and its offset, if the next token is one.
    fn peek_word(&self) -> Option<(usize, String)> {
        match self.tokens.get(self.pos) {
            Some(Token { at, kind: TokenKind::Word(word) }) => Some((*at, word.clone())),
            _ => None,
        }
    }

    /// Whether the unary sign at the cursor is a minus.
    fn peek_sign(&self) -> Option<bool> {
        match self.peek_kind()? {
            TokenKind::Minus => Some(true),
            TokenKind::Plus => Some(false),
            _ => None,
        }
    }

    fn peek_op(&self) -> Option<Op> {
        match self.peek_kind()? {
            TokenKind::Plus => Some(Op::Add),
            TokenKind::Minus => Some(Op::Sub),
            TokenKind::Star => Some(Op::Mul),
            TokenKind::Slash => Some(Op::Div),
            TokenKind::Number(_) | TokenKind::Word(_) | TokenKind::Open | TokenKind::Close => None,
        }
    }

    const fn advance(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    /// `term (('+' | '-') term)*`, so `+` and `-` associate to the left.
    fn expression(&mut self, depth: usize) -> Result<f64, QuickMathError> {
        let mut value = self.term(depth)?;
        while let Some(op @ (Op::Add | Op::Sub)) = self.peek_op() {
            self.advance();
            let rhs = self.term(depth)?;
            value = finite(if op == Op::Add { value + rhs } else { value - rhs })?;
        }
        Ok(value)
    }

    /// `unary (('*' | '/') unary)*`, so `*` and `/` bind tighter than `+` and `-`.
    fn term(&mut self, depth: usize) -> Result<f64, QuickMathError> {
        let mut value = self.unary(depth)?;
        while let Some(op @ (Op::Mul | Op::Div)) = self.peek_op() {
            self.advance();
            let rhs = self.unary(depth)?;
            if op == Op::Mul {
                value = finite(value * rhs)?;
            } else if rhs == 0.0 {
                return Err(QuickMathError::DivisionByZero);
            } else {
                value = finite(value / rhs)?;
            }
        }
        Ok(value)
    }

    /// Repeated `+` and `-`, binding tighter than `*` and `/`.
    fn unary(&mut self, depth: usize) -> Result<f64, QuickMathError> {
        match self.peek_sign() {
            Some(negative) => {
                if depth >= MAX_DEPTH {
                    return Err(QuickMathError::TooDeep);
                }
                self.advance();
                let value = self.unary(depth.saturating_add(1))?;
                Ok(if negative { -value } else { value })
            }
            None => self.primary(depth),
        }
    }

    /// A number with an optional unit suffix, or a parenthesised expression.
    fn primary(&mut self, depth: usize) -> Result<f64, QuickMathError> {
        let Some(at) = self.peek_at() else {
            return Err(QuickMathError::UnexpectedEnd);
        };
        match self.peek_kind() {
            Some(&TokenKind::Number(number)) => {
                self.advance();
                let Some((word_at, word)) = self.peek_word() else {
                    return Ok(number);
                };
                self.advance();
                let Some(factor) = self.units.factor(&word) else {
                    return Err(QuickMathError::UnknownUnit { at: word_at, word });
                };
                finite(number * factor)
            }
            Some(&TokenKind::Open) => {
                if depth >= MAX_DEPTH {
                    return Err(QuickMathError::TooDeep);
                }
                self.advance();
                let value = self.expression(depth.saturating_add(1))?;
                if matches!(self.peek_kind(), Some(&TokenKind::Close)) {
                    self.advance();
                    return Ok(value);
                }
                self.peek_at().map_or(Err(QuickMathError::UnclosedParen { at }), |next| {
                    Err(QuickMathError::UnexpectedToken { at: next })
                })
            }
            _ => Err(QuickMathError::UnexpectedToken { at }),
        }
    }
}

/// An arithmetic result, or [`QuickMathError::Overflow`] when it left f64's range.
const fn finite(value: f64) -> Result<f64, QuickMathError> {
    if value.is_finite() { Ok(value) } else { Err(QuickMathError::Overflow) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `evaluate`, unwrapped for the cases that must succeed.
    fn value(input: &str) -> f64 {
        match evaluate(input) {
            Ok(value) => value,
            Err(error) => panic!("{input:?} failed: {error}"),
        }
    }

    /// A currency-aware `Units` for the hook test: issue #7's shape.
    struct Currency;

    impl Units for Currency {
        fn factor(&self, word: &str) -> Option<f64> {
            match word {
                "div" => Some(200.0),
                "c" => Some(1.0),
                _ => None,
            }
        }
    }

    #[test]
    fn precedence_and_associativity() {
        assert_eq!(value("1 + 2 * 3"), 7.0);
        assert_eq!(value("(1 + 2) * 3"), 9.0);
        assert_eq!(value("10 - 3 - 2"), 5.0);
        assert_eq!(value("8 / 4 / 2"), 1.0);
        assert_eq!(value("2 * 3 + 4 * 5"), 26.0);
        assert_eq!(value("100 / 10 * 2"), 20.0);
        assert_eq!(value("2 + 3 - 4 + 5"), 6.0);
        // The issue's own example: 500 + (17.5 × 4) = 570.
        assert_eq!(value("1.5k / 3 + (20 - 2.5) * 4"), 570.0);
    }

    #[test]
    fn unary_signs() {
        assert_eq!(value("-5"), -5.0);
        assert_eq!(value("--5"), 5.0);
        assert_eq!(value("-+-5"), 5.0);
        assert_eq!(value("+5"), 5.0);
        assert_eq!(value("-2 * 3"), -6.0);
        assert_eq!(value("2 * -3"), -6.0);
        assert_eq!(value("2 * +3"), 6.0);
        assert_eq!(value("-(2 + 3)"), -5.0);
        assert_eq!(value("3 - -2"), 5.0);
        assert_eq!(value("-1k"), -1000.0);
        assert_eq!(value("-1.5m"), -1_500_000.0);
    }

    #[test]
    fn parentheses() {
        assert_eq!(value("((2))"), 2.0);
        assert_eq!(value("(1 + (2 * (3 + 4)))"), 15.0);
        assert_eq!(evaluate("(1 + 2"), Err(QuickMathError::UnclosedParen { at: 0 }));
        assert_eq!(evaluate("1 + (2"), Err(QuickMathError::UnclosedParen { at: 4 }));
        assert_eq!(evaluate("1 + 2)"), Err(QuickMathError::UnexpectedToken { at: 5 }));
        assert_eq!(evaluate("(1 + 2))"), Err(QuickMathError::UnexpectedToken { at: 7 }));
        assert_eq!(evaluate("()"), Err(QuickMathError::UnexpectedToken { at: 1 }));
        assert_eq!(evaluate(")"), Err(QuickMathError::UnexpectedToken { at: 0 }));
    }

    #[test]
    fn decimals() {
        assert!((value("0.1 + 0.2") - 0.3).abs() < 1e-12);
        assert_eq!(value(".5 * 4"), 2.0);
        assert_eq!(value("5."), 5.0);
        assert_eq!(value("0."), 0.0);
        assert_eq!(value("007"), 7.0);
        assert_eq!(value("1.5k"), 1500.0);
        assert_eq!(evaluate("1.2.3"), Err(QuickMathError::BadNumber { at: 0 }));
        assert_eq!(evaluate("1..2"), Err(QuickMathError::BadNumber { at: 0 }));
        assert_eq!(evaluate("."), Err(QuickMathError::UnexpectedChar { at: 0, found: '.' }));
    }

    #[test]
    fn suffixes() {
        assert_eq!(value("1k"), 1000.0);
        assert_eq!(value("1K"), 1000.0);
        assert_eq!(value("2.5m"), 2_500_000.0);
        assert_eq!(value("2.5M"), 2_500_000.0);
        assert_eq!(value("1.5 k"), 1500.0);
        assert_eq!(value("1 k"), 1000.0);
        assert_eq!(value("3k / 2"), 1500.0);
        assert_eq!(value("0.5k + 0.5k"), 1000.0);
        assert_eq!(evaluate("1km"), Err(QuickMathError::UnknownUnit { at: 1, word: "km".to_owned() }));
        assert_eq!(evaluate("5q"), Err(QuickMathError::UnknownUnit { at: 1, word: "q".to_owned() }));
        assert_eq!(evaluate("2 x 3"), Err(QuickMathError::UnknownUnit { at: 2, word: "x".to_owned() }));
        assert_eq!(evaluate("k"), Err(QuickMathError::UnexpectedToken { at: 0 }));
        assert_eq!(evaluate("k5"), Err(QuickMathError::UnexpectedToken { at: 0 }));
        assert_eq!(evaluate("(k)"), Err(QuickMathError::UnexpectedToken { at: 1 }));
    }

    #[test]
    fn custom_units_replace_the_defaults() {
        let units = Currency;
        assert_eq!(evaluate_with("2div + 3c", &units), Ok(403.0));
        assert_eq!(evaluate_with("1div / 4", &units), Ok(50.0));
        // The default suffix is not known to a custom implementation.
        assert_eq!(evaluate_with("1k", &units), Err(QuickMathError::UnknownUnit { at: 1, word: "k".to_owned() }));
        // The hook sees the word as typed.
        assert_eq!(evaluate_with("2DIV", &units), Err(QuickMathError::UnknownUnit { at: 1, word: "DIV".to_owned() }));
    }

    #[test]
    fn default_units_are_the_suffixes() {
        assert_eq!(evaluate("2k + 1"), evaluate_with("2k + 1", &Suffixes));
        assert_eq!(evaluate("2k + 1"), Ok(2001.0));
    }

    #[test]
    fn malformed_input() {
        assert_eq!(evaluate(""), Err(QuickMathError::Empty));
        assert_eq!(evaluate("   "), Err(QuickMathError::Empty));
        assert_eq!(evaluate("\n\t "), Err(QuickMathError::Empty));
        assert_eq!(evaluate("5 +"), Err(QuickMathError::UnexpectedEnd));
        assert_eq!(evaluate("5 /"), Err(QuickMathError::UnexpectedEnd));
        assert_eq!(evaluate("("), Err(QuickMathError::UnexpectedEnd));
        assert_eq!(evaluate("* 5"), Err(QuickMathError::UnexpectedToken { at: 0 }));
        assert_eq!(evaluate("5 * * 2"), Err(QuickMathError::UnexpectedToken { at: 4 }));
        assert_eq!(evaluate("5 $ 2"), Err(QuickMathError::UnexpectedChar { at: 2, found: '$' }));
        assert_eq!(evaluate("5,5"), Err(QuickMathError::UnexpectedChar { at: 1, found: ',' }));
        assert_eq!(evaluate("5 5"), Err(QuickMathError::UnexpectedToken { at: 2 }));
        assert_eq!(evaluate("5k5"), Err(QuickMathError::UnexpectedToken { at: 2 }));
        assert_eq!(evaluate("1_000"), Err(QuickMathError::UnexpectedChar { at: 1, found: '_' }));
    }

    #[test]
    fn division_by_zero() {
        assert_eq!(evaluate("1/0"), Err(QuickMathError::DivisionByZero));
        assert_eq!(evaluate("0/0"), Err(QuickMathError::DivisionByZero));
        assert_eq!(evaluate("5/(2-2)"), Err(QuickMathError::DivisionByZero));
        assert_eq!(evaluate("1/0k"), Err(QuickMathError::DivisionByZero));
        assert_eq!(evaluate("1/-0"), Err(QuickMathError::DivisionByZero));
    }

    #[test]
    fn large_numbers() {
        assert_eq!(value("999999999 * 999999999"), 999_999_998_000_000_000.0);
        assert_eq!(value("1000000m * 1000000m"), 1e24);
        assert_eq!(format_plain(value("999999999 * 999999999")), "999999998000000000");
        assert_eq!(format_plain(value("1000000m * 1000000m")), "1000000000000000000000000");
    }

    #[test]
    fn overflowing_results() {
        // Each factor is 1e6 × 1e6 = 1e12; twenty-six of them is 1e312, past f64::MAX.
        let product = ["1000000m"; 26].join(" * ");
        assert_eq!(evaluate(&product), Err(QuickMathError::Overflow));
        // A number literal too large for f64 is caught while lexing.
        let huge = "9".repeat(400);
        assert_eq!(evaluate(&huge), Err(QuickMathError::Overflow));
    }

    #[test]
    fn deep_nesting_is_capped() {
        let at_limit = format!("{}1{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
        assert_eq!(value(&at_limit), 1.0);
        let too_deep = format!("{}1{}", "(".repeat(MAX_DEPTH + 1), ")".repeat(MAX_DEPTH + 1));
        assert_eq!(evaluate(&too_deep), Err(QuickMathError::TooDeep));

        assert_eq!(value(&format!("{}1", "-".repeat(MAX_DEPTH - 1))), -1.0);
        assert_eq!(value(&format!("{}1", "-".repeat(MAX_DEPTH))), 1.0);
        assert_eq!(evaluate(&format!("{}1", "-".repeat(MAX_DEPTH + 1))), Err(QuickMathError::TooDeep));

        // A thousand of either is an error, not a stack overflow.
        assert_eq!(evaluate(&format!("{}1", "-".repeat(1000))), Err(QuickMathError::TooDeep));
        assert_eq!(evaluate(&format!("{}1{}", "(".repeat(1000), ")".repeat(1000))), Err(QuickMathError::TooDeep));
    }

    #[test]
    fn plain_formatting() {
        assert_eq!(format_plain(1500.0), "1500");
        assert_eq!(format_plain(1.0 / 3.0), "0.3333");
        assert_eq!(format_plain(2.5), "2.5");
        assert_eq!(format_plain(-2.5), "-2.5");
        assert_eq!(format_plain(-0.00001), "0");
        assert_eq!(format_plain(1e24), "1000000000000000000000000");
        assert_eq!(format_plain(0.1 + 0.2), "0.3");
        assert_eq!(format_plain(1_234_567.891), "1234567.891");
        assert_eq!(format_plain(0.0), "0");
        assert_eq!(format_plain(-0.0), "0");
        // Rounded half away from zero.
        assert_eq!(format_plain(2.00005), "2.0001");
        assert_eq!(format_plain(-2.00005), "-2.0001");
        assert_eq!(format_plain(1.00004), "1");
        assert_eq!(format_plain(0.99999), "1");
        assert_eq!(format_plain(-0.99999), "-1");
        assert_eq!(format_plain(9.99999), "10");
        // 1e300 has 301 digits, no exponent.
        let huge = format_plain(1e300);
        assert_eq!(huge.len(), 301);
        assert!(huge.chars().all(|digit| matches!(digit, '0' | '1')));
    }

    #[test]
    fn grouped_formatting() {
        assert_eq!(format_grouped(1_234_567.891), "1,234,567.891");
        assert_eq!(format_grouped(-1500.0), "-1,500");
        assert_eq!(format_grouped(999.0), "999");
        assert_eq!(format_grouped(1000.0), "1,000");
        assert_eq!(format_grouped(0.5), "0.5");
        assert_eq!(format_grouped(0.0), "0");
        assert_eq!(format_grouped(-1234.5), "-1,234.5");
        assert_eq!(format_grouped(1e24), "1,000,000,000,000,000,000,000,000");
        // Same rounding as `format_plain`; only the integer part is grouped.
        assert_eq!(format_grouped(1234.99999), "1,235");
    }

    #[test]
    fn non_finite_values_never_panic() {
        assert_eq!(format_plain(f64::NAN), "NaN");
        assert_eq!(format_plain(f64::INFINITY), "inf");
        assert_eq!(format_plain(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_grouped(f64::NAN), "NaN");
        assert_eq!(format_grouped(f64::INFINITY), "inf");
        assert_eq!(format_grouped(f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn errors_read_as_english() {
        assert_eq!(QuickMathError::Empty.to_string(), "empty expression");
        assert_eq!(QuickMathError::DivisionByZero.to_string(), "division by zero");
        assert_eq!(QuickMathError::UnknownUnit { at: 1, word: "q".to_owned() }.to_string(), "unknown unit \"q\"");
        assert_eq!(QuickMathError::UnclosedParen { at: 0 }.to_string(), "missing \")\"");
        assert_eq!(QuickMathError::TooDeep.to_string(), "expression nested too deeply");
        let error: &dyn std::error::Error = &QuickMathError::Overflow;
        assert_eq!(error.to_string(), "number out of range");
    }

    #[test]
    fn whitespace_between_tokens_is_ignored() {
        assert_eq!(value("  1 +\t2 *\n3  "), 7.0);
        assert_eq!(value(" ( 1 + 2 ) * 3 "), 9.0);
        assert_eq!(value(" 1.5 k "), 1500.0);
    }

    #[test]
    fn never_panics_on_garbage() {
        let inputs = [
            "", " ", "+", "-", "(", ")", "()", "(()", "))", ".", "..", ". .", "1.", ".1", "1..2", "1.2.3.4", "e",
            "1e5", "1$2", "1,000", "1_000", "5 5", "5x", "x5", "(x)", "--", "*", "1//2", "1/*2", "1 +", "∞", "١٢٣",
            "1k2", "1kk", "(1)(2)", "((((", "))))", "div", "1 div",
        ];
        for input in inputs {
            drop(evaluate(input));
            drop(evaluate_with(input, &Currency));
            if let Ok(value) = evaluate(input) {
                let _ = format_plain(value);
                let _ = format_grouped(value);
            }
        }
    }

    /// PoE1-like currencies: chaos is the base, 200 chaos to a divine, half a chaos
    /// to an exalted orb.
    fn poe1_currencies() -> Currencies {
        Currencies {
            base: "c".to_owned(),
            list: vec![
                super::Currency {
                    short: "c".to_owned(),
                    aliases: vec!["c".to_owned(), "chaos".to_owned()],
                    value: 1.0,
                },
                super::Currency {
                    short: "div".to_owned(),
                    aliases: vec!["d".to_owned(), "div".to_owned(), "divine".to_owned(), "divines".to_owned()],
                    value: 200.0,
                },
                super::Currency {
                    short: "ex".to_owned(),
                    aliases: vec!["ex".to_owned(), "exa".to_owned(), "exalt".to_owned(), "exalted".to_owned()],
                    value: 0.5,
                },
            ],
        }
    }

    /// `evaluate_currency` with the PoE1-like currencies, unwrapped for the cases
    /// that must succeed.
    fn amount(input: &str) -> (f64, Option<String>) {
        match evaluate_currency(input, &poe1_currencies()) {
            Ok(Amount { value, unit }) => (value, unit),
            Err(error) => panic!("{input:?} failed: {error}"),
        }
    }

    #[test]
    fn currency_targets_convert() {
        assert_eq!(amount("1d to c"), (200.0, Some("c".to_owned())));
        assert_eq!(amount("1 div in chaos"), (200.0, Some("c".to_owned())));
        assert_eq!(amount("3div in chaos"), (600.0, Some("c".to_owned())));
        assert_eq!(amount("400c to d"), (2.0, Some("div".to_owned())));
        // The expression named no currency, so its numbers are already base units.
        assert_eq!(amount("450 to div"), (2.25, Some("div".to_owned())));
        assert_eq!(amount("1 ex to c"), (0.5, Some("c".to_owned())));
        // Aliases and the connector are case-insensitive.
        assert_eq!(amount("1D TO C"), (200.0, Some("c".to_owned())));
    }

    #[test]
    fn currency_results_keep_their_place() {
        // One currency: the result stays in it.
        assert_eq!(amount("3div * 2"), (6.0, Some("div".to_owned())));
        assert_eq!(amount("450c / 12"), (37.5, Some("c".to_owned())));
        assert_eq!(amount("1 div + 2 div"), (3.0, Some("div".to_owned())));
        // Mixed currencies come out in the base one.
        assert_eq!(amount("2.5div - 300c"), (200.0, Some("c".to_owned())));
        // No currency named: a plain number, as `evaluate_with` gives it.
        assert_eq!(amount("1.5k / 3"), (500.0, None));
        assert_eq!(amount("2.5m"), (2_500_000.0, None));
    }

    #[test]
    fn incomplete_targets_are_not_errors_yet() {
        let currencies = poe1_currencies();
        for input in ["1d to", "1d in", "1d t", "1d i"] {
            assert_eq!(evaluate_currency(input, &currencies), Err(QuickMathError::UnexpectedEnd));
        }
        // Nothing but the target names: nothing to evaluate.
        assert_eq!(evaluate_currency("to c", &currencies), Err(QuickMathError::Empty));
    }

    #[test]
    fn unknown_currency_words_stay_unknown_units() {
        let currencies = poe1_currencies();
        assert_eq!(
            evaluate_currency("1d to x", &currencies),
            Err(QuickMathError::UnknownUnit { at: 6, word: "x".to_owned() })
        );
        assert_eq!(
            evaluate_currency("1 foo", &currencies),
            Err(QuickMathError::UnknownUnit { at: 2, word: "foo".to_owned() })
        );
        // A word after a number is only a unit when the number wants one.
        assert_eq!(evaluate_currency("1d to 5", &currencies), Err(QuickMathError::UnexpectedToken { at: 3 }));
    }
}
