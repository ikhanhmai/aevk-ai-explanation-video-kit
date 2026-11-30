//! Strict JSON reading: duplicate keys are reported, and every object must be read through a
//! [`Fields`] reader that reports the keys nobody asked for.

use crate::diag::{self, Diagnostic};
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::cell::RefCell;
use std::fmt;

/// How many candidate names may be compared, in total, to find "did you mean" suggestions for one
/// document. A suggestion is a convenience; without a limit a large file with many mistakes spends
/// minutes on them (20 000 misspelt targets among 60 000 objects are over a billion comparisons).
const SUGGESTION_BUDGET: usize = 200_000;

/// Collects diagnostics while a document is read.
pub(crate) struct Sink {
    pub diags: Vec<Diagnostic>,
    suggestions_left: usize,
}

impl Default for Sink {
    fn default() -> Self {
        Sink {
            diags: Vec::new(),
            suggestions_left: SUGGESTION_BUDGET,
        }
    }
}

impl Sink {
    /// The candidate closest to `word` (see [`nearest`]), or `None` once the document has used up
    /// its budget for suggestions.
    pub fn nearest<'a>(&mut self, word: &str, candidates: &[&'a str]) -> Option<&'a str> {
        if candidates.len() > self.suggestions_left {
            return None;
        }
        self.suggestions_left -= candidates.len();
        nearest(word, candidates)
    }

    pub fn push(&mut self, code: &'static str, pointer: &str, found: String, expected: &str) {
        self.diags.push(Diagnostic {
            code,
            pointer: pointer.to_string(),
            found,
            expected: expected.to_string(),
            hint: None,
        });
    }

    pub fn push_hint(
        &mut self,
        code: &'static str,
        pointer: &str,
        found: String,
        expected: &str,
        hint: String,
    ) {
        self.diags.push(Diagnostic {
            code,
            pointer: pointer.to_string(),
            found,
            expected: expected.to_string(),
            hint: Some(hint),
        });
    }
}

/// Appends one reference token to a JSON pointer.
pub(crate) fn child(pointer: &str, key: &str) -> String {
    let mut s = String::with_capacity(pointer.len() + key.len() + 1);
    s.push_str(pointer);
    s.push('/');
    for c in key.chars() {
        match c {
            '~' => s.push_str("~0"),
            '/' => s.push_str("~1"),
            c => s.push(c),
        }
    }
    s
}

/// Appends an array index to a JSON pointer.
pub(crate) fn item(pointer: &str, index: usize) -> String {
    format!("{pointer}/{index}")
}

/// A short description of a JSON value for the `found` part of a diagnostic.
pub(crate) fn describe(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => quote(s),
        Value::Array(a) => match a.len() {
            1 => "an array of 1 item".to_string(),
            n => format!("an array of {n} items"),
        },
        Value::Object(_) => "an object".to_string(),
    }
}

/// The string in double quotes, shortened when long, with control characters escaped.
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for (n, c) in s.chars().enumerate() {
        if n == 48 {
            out.push_str("...");
            break;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Strict<'a> {
    dups: &'a RefCell<Vec<(String, String)>>,
    pointer: String,
}

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_string()))
    }
    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        loop {
            let seed = Strict {
                dups: self.dups,
                pointer: item(&self.pointer, out.len()),
            };
            match seq.next_element_seed(seed)? {
                Some(v) => out.push(v),
                None => return Ok(Value::Array(out)),
            }
        }
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let pointer = child(&self.pointer, &key);
            let v = map.next_value_seed(Strict {
                dups: self.dups,
                pointer: pointer.clone(),
            })?;
            if out.insert(key.clone(), v).is_some() {
                self.dups.borrow_mut().push((pointer, key));
            }
        }
        Ok(Value::Object(out))
    }
}

/// Parses a JSON document. Syntax errors and duplicate keys become diagnostics; on a syntax error
/// there is no value to go on with.
pub(crate) fn parse(text: &str, sink: &mut Sink) -> Option<Value> {
    let dups = RefCell::new(Vec::new());
    let mut de = serde_json::Deserializer::from_str(text);
    let parsed = Strict {
        dups: &dups,
        pointer: String::new(),
    }
    .deserialize(&mut de)
    .and_then(|v| de.end().map(|()| v));
    match parsed {
        Ok(v) => {
            for (pointer, key) in dups.into_inner() {
                sink.push_hint(
                    diag::DUPLICATE_KEY,
                    &pointer,
                    format!("the key {} more than once in the same object", quote(&key)),
                    "each key at most once",
                    "remove or rename one of them".to_string(),
                );
            }
            Some(v)
        }
        Err(e) => {
            sink.push(
                diag::SYNTAX,
                "",
                format!(
                    "a JSON syntax error at line {}, column {}: {e}",
                    e.line(),
                    e.column()
                ),
                "a JSON document",
            );
            None
        }
    }
}

/// Reads the keys of one JSON object and reports any it was not asked about.
pub(crate) struct Fields<'v> {
    map: &'v Map<String, Value>,
    pointer: String,
    known: Vec<&'static str>,
}

impl<'v> Fields<'v> {
    /// Opens `v` as an object; reports a wrong type otherwise.
    pub fn open(v: &'v Value, pointer: &str, sink: &mut Sink) -> Option<Fields<'v>> {
        match v {
            Value::Object(map) => Some(Fields {
                map,
                pointer: pointer.to_string(),
                known: Vec::new(),
            }),
            other => {
                sink.push(diag::WRONG_TYPE, pointer, describe(other), "an object");
                None
            }
        }
    }

    pub fn pointer(&self) -> &str {
        &self.pointer
    }

    /// An optional key: the value and its pointer.
    pub fn opt(&mut self, key: &'static str) -> Option<(&'v Value, String)> {
        self.known.push(key);
        self.map.get(key).map(|v| (v, child(&self.pointer, key)))
    }

    /// A required key; reports it when missing.
    pub fn req(&mut self, key: &'static str, sink: &mut Sink) -> Option<(&'v Value, String)> {
        let got = self.opt(key);
        if got.is_none() {
            sink.push(
                diag::MISSING_KEY,
                &self.pointer,
                format!("no {} key", quote(key)),
                &format!("the required key {}", quote(key)),
            );
        }
        got
    }

    /// Reports every key that was never asked for.
    pub fn close(self, sink: &mut Sink) {
        for key in self.map.keys() {
            if self.known.contains(&key.as_str()) {
                continue;
            }
            let mut allowed: Vec<&str> = self.known.clone();
            allowed.sort_unstable();
            allowed.dedup();
            let expected = format!("one of: {}", allowed.join(", "));
            let found = format!("the unknown key {}", quote(key));
            let pointer = child(&self.pointer, key);
            match sink.nearest(key, &allowed) {
                Some(near) => sink.push_hint(
                    diag::UNKNOWN_KEY,
                    &pointer,
                    found,
                    &expected,
                    format!("did you mean {}?", quote(near)),
                ),
                None => sink.push(diag::UNKNOWN_KEY, &pointer, found, &expected),
            }
        }
    }
}

/// The candidate closest to `word`, if it is close enough to be a likely misspelling.
fn nearest<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let lower = word.to_lowercase();
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let d = edit_distance(&lower, &c.to_lowercase());
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, c));
        }
    }
    let (d, c) = best?;
    let limit = (word.chars().count().max(c.chars().count()) / 3).max(1);
    if d <= limit {
        return Some(c);
    }
    // not a near miss: maybe a shortened form, if it fits exactly one candidate
    let mut containing = candidates
        .iter()
        .filter(|c| lower.len() >= 3 && c.to_lowercase().contains(&lower));
    match (containing.next(), containing.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// Edit distance in which swapping two neighbouring characters counts as one step.
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let width = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * width];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i * width + j] = if i == 0 {
                j
            } else if j == 0 {
                i
            } else {
                let subst = d[(i - 1) * width + j - 1] + usize::from(a[i - 1] != b[j - 1]);
                let mut best = subst
                    .min(d[(i - 1) * width + j] + 1)
                    .min(d[i * width + j - 1] + 1);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(d[(i - 2) * width + j - 2] + 1);
                }
                best
            };
        }
    }
    d[a.len() * width + b.len()]
}

/// A number (JSON numbers are always finite).
pub(crate) fn number(v: &Value, pointer: &str, sink: &mut Sink) -> Option<f64> {
    match v.as_f64() {
        Some(x) if x.is_finite() => Some(x),
        _ => {
            sink.push(diag::WRONG_TYPE, pointer, describe(v), "a number");
            None
        }
    }
}

/// A number inside `lo..=hi`; `what` names the range in the message.
pub(crate) fn number_in(
    v: &Value,
    pointer: &str,
    sink: &mut Sink,
    lo: f64,
    hi: f64,
    what: &str,
) -> Option<f64> {
    let x = number(v, pointer, sink)?;
    if x >= lo && x <= hi {
        Some(x)
    } else {
        sink.push(diag::RANGE, pointer, describe(v), what);
        None
    }
}

/// A whole number inside `lo..=hi`.
pub(crate) fn integer_in(
    v: &Value,
    pointer: &str,
    sink: &mut Sink,
    lo: i64,
    hi: i64,
    code: &'static str,
) -> Option<i64> {
    let expected = format!("a whole number from {lo} to {hi}");
    match v.as_i64() {
        Some(x) if x >= lo && x <= hi => Some(x),
        Some(_) => {
            sink.push(code, pointer, describe(v), &expected);
            None
        }
        None => {
            let code = if v.is_number() {
                code
            } else {
                diag::WRONG_TYPE
            };
            sink.push(code, pointer, describe(v), &expected);
            None
        }
    }
}

pub(crate) fn string<'v>(v: &'v Value, pointer: &str, sink: &mut Sink) -> Option<&'v str> {
    match v {
        Value::String(s) => Some(s),
        other => {
            sink.push(diag::WRONG_TYPE, pointer, describe(other), "a string");
            None
        }
    }
}

pub(crate) fn boolean(v: &Value, pointer: &str, sink: &mut Sink) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        other => {
            sink.push(diag::WRONG_TYPE, pointer, describe(other), "true or false");
            None
        }
    }
}

pub(crate) fn array<'v>(
    v: &'v Value,
    pointer: &str,
    sink: &mut Sink,
    expected: &str,
) -> Option<&'v Vec<Value>> {
    match v {
        Value::Array(a) => Some(a),
        other => {
            sink.push(diag::WRONG_TYPE, pointer, describe(other), expected);
            None
        }
    }
}

/// A fixed-length array of numbers such as `[x, y]`.
pub(crate) fn vector<const N: usize>(
    v: &Value,
    pointer: &str,
    sink: &mut Sink,
) -> Option<[f64; N]> {
    let expected = format!("an array of {N} numbers");
    let a = match v {
        Value::Array(a) if a.len() == N => a,
        other => {
            sink.push(diag::WRONG_TYPE, pointer, describe(other), &expected);
            return None;
        }
    };
    let mut out = [0.0; N];
    for (i, x) in a.iter().enumerate() {
        match x.as_f64() {
            Some(n) if n.is_finite() => out[i] = n,
            _ => {
                sink.push(diag::WRONG_TYPE, &item(pointer, i), describe(x), "a number");
                return None;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_keys_are_reported_with_their_pointer() {
        let mut sink = Sink::default();
        let v = parse(
            r#"{"a": {"b": 1, "b": 2}, "c": [{"d": 1, "d": 1}]}"#,
            &mut sink,
        );
        assert!(v.is_some());
        let got: Vec<(&str, &str)> = sink
            .diags
            .iter()
            .map(|d| (d.code, d.pointer.as_str()))
            .collect();
        assert_eq!(got, [("FS0002", "/a/b"), ("FS0002", "/c/0/d")]);
    }

    #[test]
    fn syntax_errors_and_trailing_text_are_reported() {
        for text in ["{", "{} x", "", "[1,]", "{\"a\": 1e999}"] {
            let mut sink = Sink::default();
            assert!(parse(text, &mut sink).is_none(), "{text}");
            assert_eq!(sink.diags.len(), 1);
            assert_eq!(sink.diags[0].code, "FS0001");
        }
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let text = "[".repeat(100_000);
        let mut sink = Sink::default();
        assert!(parse(&text, &mut sink).is_none());
        assert_eq!(sink.diags[0].code, "FS0001");
    }

    #[test]
    fn unknown_keys_get_a_suggestion() {
        let v: Value = serde_json::from_str(r#"{"widht": 1, "zzzzzz": 2, "height": 3}"#).unwrap();
        let mut sink = Sink::default();
        let mut f = Fields::open(&v, "/meta", &mut sink).unwrap();
        f.opt("width");
        f.opt("height");
        f.close(&mut sink);
        assert_eq!(sink.diags.len(), 2);
        assert_eq!(sink.diags[0].pointer, "/meta/widht");
        assert_eq!(
            sink.diags[0].hint.as_deref(),
            Some("did you mean \"width\"?")
        );
        assert_eq!(sink.diags[1].pointer, "/meta/zzzzzz");
        assert_eq!(sink.diags[1].hint, None);
    }

    #[test]
    fn edit_distance_counts_a_swap_as_one_step() {
        assert_eq!(edit_distance("widht", "width"), 1);
        assert_eq!(edit_distance("sidefill", "sidefill"), 0);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(nearest("easeInOut", &["linear", "inOutCubic"]), None);
        assert_eq!(
            nearest("pop", &["pop-label", "grow-arrow"]),
            Some("pop-label")
        );
    }

    #[test]
    fn pointers_escape_tilde_and_slash() {
        assert_eq!(child("/a", "b/c~d"), "/a/b~1c~0d");
    }
}
