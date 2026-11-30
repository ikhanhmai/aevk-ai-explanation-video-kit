//! Strict JSON reading: duplicate keys are reported, and every object is read through an [`Object`]
//! reader that reports the keys nobody asked for.

use crate::diag::{self, Diagnostic, Sink, MAX_PROBLEMS};
pub(crate) use crate::escape::is_invisible;
use crate::escape::quoted;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::cell::RefCell;
use std::fmt;

/// Appends one reference token to a JSON pointer.
pub(crate) fn child(pointer: &str, key: &str) -> String {
    let mut out = String::with_capacity(pointer.len() + key.len() + 1);
    out.push_str(pointer);
    out.push('/');
    for c in key.chars() {
        match c {
            '~' => out.push_str("~0"),
            '/' => out.push_str("~1"),
            c => out.push(c),
        }
    }
    out
}

/// Appends an array index to a JSON pointer.
pub(crate) fn item(pointer: &str, index: usize) -> String {
    format!("{pointer}/{index}")
}

/// The longest value quoted in full in a diagnostic, in characters.
const QUOTE_LIMIT: usize = 48;

/// The string in double quotes on one line, as [`quoted`] writes it, shortened when long.
pub(crate) fn quote(s: &str) -> String {
    match s.char_indices().nth(QUOTE_LIMIT) {
        None => quoted(s),
        Some((cut, _)) => {
            let mut out = quoted(&s[..cut]);
            out.pop();
            out.push_str("...\"");
            out
        }
    }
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

/// The number of single-character edits between two short strings.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(ca != cb);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// The candidate closest to `wanted`, when one is close enough to be a likely typing mistake: one
/// edit, or two for names of four characters and more.
pub(crate) fn nearest<'a>(
    wanted: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let limit = (wanted.chars().count() / 2).clamp(1, 2);
    candidates
        .into_iter()
        .map(|c| (edit_distance(&wanted.to_lowercase(), &c.to_lowercase()), c))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

struct Strict<'a> {
    duplicates: &'a RefCell<Vec<(String, String)>>,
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
        let mut items = Vec::new();
        while let Some(value) = seq.next_element_seed(Strict {
            duplicates: self.duplicates,
            pointer: item(&self.pointer, items.len()),
        })? {
            items.push(value);
        }
        Ok(Value::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(Strict {
                duplicates: self.duplicates,
                pointer: child(&self.pointer, &key),
            })?;
            if object.contains_key(&key) {
                // the first value is kept; the repeat is reported once per extra occurrence, up
                // to one more than can be listed, which is enough to say that the list is cut
                let mut duplicates = self.duplicates.borrow_mut();
                if duplicates.len() <= MAX_PROBLEMS {
                    duplicates.push((self.pointer.clone(), key));
                }
            } else {
                object.insert(key, value);
            }
        }
        Ok(Value::Object(object))
    }
}

/// Parses a document. Syntax errors end the parse with one diagnostic; duplicate keys are added to
/// `sink` and parsing goes on with the first value of each key.
pub(crate) fn parse(text: &str, sink: &mut Sink) -> Option<Value> {
    let duplicates = RefCell::new(Vec::new());
    let mut de = serde_json::Deserializer::from_str(text);
    let parsed = Strict {
        duplicates: &duplicates,
        pointer: String::new(),
    }
    .deserialize(&mut de)
    .and_then(|value| de.end().map(|()| value));
    match parsed {
        Ok(value) => {
            for (pointer, key) in duplicates.into_inner() {
                sink.push(
                    Diagnostic::error(
                        diag::DUPLICATE_KEY,
                        child(&pointer, &key),
                        format!("the key {} more than once in one object", quote(&key)),
                        "each key once",
                    )
                    .with_hint("remove the repeats; only the first value was read"),
                );
            }
            Some(value)
        }
        Err(e) => {
            let mut d = Diagnostic::error(diag::SYNTAX, "", e.to_string(), "a JSON document");
            if text.trim().is_empty() {
                d = d.with_hint("the input is empty");
            }
            sink.push(d);
            None
        }
    }
}

/// Reads the keys of one object and reports the ones the format does not define.
pub(crate) struct Object<'a> {
    map: &'a Map<String, Value>,
    pointer: String,
    known: Vec<&'static str>,
}

impl<'a> Object<'a> {
    /// Opens `v` as an object, or reports that it is not one.
    pub fn open(v: &'a Value, pointer: &str, what: &str, sink: &mut Sink) -> Option<Object<'a>> {
        match v {
            Value::Object(map) => Some(Object {
                map,
                pointer: pointer.to_string(),
                known: Vec::new(),
            }),
            other => {
                sink.push(Diagnostic::error(
                    diag::WRONG_TYPE,
                    pointer,
                    describe(other),
                    what,
                ));
                None
            }
        }
    }

    /// An optional key: the value and its pointer, when present.
    pub fn opt(&mut self, key: &'static str) -> Option<(&'a Value, String)> {
        self.known.push(key);
        self.map.get(key).map(|v| (v, child(&self.pointer, key)))
    }

    /// A required key; a missing one is reported.
    pub fn req(
        &mut self,
        key: &'static str,
        what: &str,
        sink: &mut Sink,
    ) -> Option<(&'a Value, String)> {
        let found = self.opt(key);
        if found.is_none() {
            let at = if self.pointer.is_empty() {
                "the document".to_string()
            } else {
                format!("the object at {}", self.pointer)
            };
            sink.push(
                Diagnostic::error(
                    diag::MISSING_KEY,
                    self.pointer.clone(),
                    format!("no key {}", quote(key)),
                    format!("{} {what}", quote(key)),
                )
                .with_hint(format!("add {} to {at}", quote(key))),
            );
        }
        found
    }

    /// Reports every key that was never asked for.
    pub fn close(self, sink: &mut Sink) {
        for key in self.map.keys() {
            if sink.is_full() {
                break;
            }
            if self.known.contains(&key.as_str()) {
                continue;
            }
            let mut d = Diagnostic::error(
                diag::UNKNOWN_KEY,
                child(&self.pointer, key),
                format!("the unknown key {}", quote(key)),
                format!("one of: {}", self.known.join(", ")),
            );
            if let Some(near) = nearest(key, self.known.iter().copied()) {
                d = d.with_hint(format!("did you mean {}?", quote(near)));
            }
            sink.push(d);
        }
    }
}

/// The value as a string, or a diagnostic.
pub(crate) fn string<'a>(
    v: &'a Value,
    pointer: &str,
    what: &str,
    sink: &mut Sink,
) -> Option<&'a str> {
    match v {
        Value::String(s) => Some(s),
        other => {
            sink.push(Diagnostic::error(
                diag::WRONG_TYPE,
                pointer,
                describe(other),
                what,
            ));
            None
        }
    }
}

/// The value as a number, or a diagnostic.
pub(crate) fn number(v: &Value, pointer: &str, what: &str, sink: &mut Sink) -> Option<f64> {
    match v.as_f64() {
        Some(n) if v.is_number() => Some(n),
        _ => {
            let mut d = Diagnostic::error(diag::WRONG_TYPE, pointer, describe(v), what);
            if let Value::String(s) = v {
                if s.trim().parse::<f64>().is_ok() {
                    d = d.with_hint("write the number without quotes");
                }
            }
            sink.push(d);
            None
        }
    }
}

/// The value as an array, or a diagnostic.
pub(crate) fn array<'a>(
    v: &'a Value,
    pointer: &str,
    what: &str,
    sink: &mut Sink,
) -> Option<&'a [Value]> {
    match v {
        Value::Array(items) => Some(items),
        other => {
            sink.push(Diagnostic::error(
                diag::WRONG_TYPE,
                pointer,
                describe(other),
                what,
            ));
            None
        }
    }
}

/// A string as a JSON string literal.
pub(crate) fn literal(s: &str) -> String {
    // serialising a `&str` cannot fail
    serde_json::to_string(s).unwrap_or_else(|_| String::from("\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_escape_tilde_and_slash() {
        assert_eq!(child("", "a/b~c"), "/a~1b~0c");
        assert_eq!(item("/sentences", 3), "/sentences/3");
    }

    #[test]
    fn quote_shortens_and_escapes() {
        assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\u{000a}d\"");
        assert_eq!(quote("\u{200b}"), "\"\\u{200b}\"");
        assert_eq!(quote("a\u{a0}b"), "\"a\\u{00a0}b\"");
        assert_eq!(quote("a\tb"), "\"a\\u{0009}b\"");
        let long = "x".repeat(60);
        assert_eq!(quote(&long), format!("\"{}...\"", "x".repeat(48)));
        // exactly at the limit nothing is cut; the limit counts characters, not bytes
        let exact = "\u{e9}".repeat(48);
        assert_eq!(quote(&exact), format!("\"{exact}\""));
        let over = "\u{e9}".repeat(49);
        assert_eq!(quote(&over), format!("\"{exact}...\""));
    }

    #[test]
    fn edit_distance_counts_edits() {
        assert_eq!(edit_distance("start", "start"), 0);
        assert_eq!(edit_distance("strat", "start"), 2);
        assert_eq!(edit_distance("", "end"), 3);
        assert_eq!(edit_distance("text", "txt"), 1);
        assert_eq!(nearest("strt", ["text", "start", "end"]), Some("start"));
        assert_eq!(nearest("strat", ["text", "start", "end"]), Some("start"));
        assert_eq!(nearest("Ends", ["text", "start", "end"]), Some("end"));
        assert_eq!(nearest("score", ["text", "start", "end"]), None);
        assert_eq!(nearest("id", ["text", "start", "end"]), None);
    }

    #[test]
    fn duplicate_keys_keep_the_first_value_and_are_reported_with_a_pointer() {
        let mut sink = Sink::default();
        let v = parse(r#"{"a": {"b": 1, "b": 2, "b": 3}, "a": 4}"#, &mut sink).unwrap();
        assert_eq!(v["a"]["b"], 1);
        let found = sink.finish();
        let at: Vec<&str> = found.iter().map(|d| d.pointer.as_str()).collect();
        assert_eq!(at, ["/a/b", "/a/b", "/a"]);
        assert!(found.iter().all(|d| d.code == diag::DUPLICATE_KEY));
    }

    #[test]
    fn repeated_and_unknown_keys_without_end_are_listed_up_to_the_limit() {
        // 3000 repeats of one key: the first value is read, 1000 repeats are listed
        let repeats = vec!["\"a\": 0"; 3001].join(", ");
        let mut sink = Sink::default();
        let v = parse(&format!("{{{repeats}}}"), &mut sink).unwrap();
        assert_eq!(v["a"], 0);
        assert!(sink.is_full());
        let found = sink.finish();
        assert_eq!(found.len(), MAX_PROBLEMS + 1);
        assert!(found[..MAX_PROBLEMS]
            .iter()
            .all(|d| d.code == diag::DUPLICATE_KEY && d.pointer == "/a"));
        assert_eq!(found[MAX_PROBLEMS].code, diag::TOO_MANY);

        // 3000 keys nobody asked for
        let keys: Vec<String> = (0..3000).map(|i| format!("\"k{i:04}\": 0")).collect();
        let mut sink = Sink::default();
        let v = parse(&format!("{{{}}}", keys.join(", ")), &mut sink).unwrap();
        let object = Object::open(&v, "", "an object", &mut sink).unwrap();
        object.close(&mut sink);
        let found = sink.finish();
        assert_eq!(found.len(), MAX_PROBLEMS + 1);
        assert_eq!(found[0].pointer, "/k0000");
        assert_eq!(found[MAX_PROBLEMS - 1].pointer, "/k0999");
        assert_eq!(found[MAX_PROBLEMS].code, diag::TOO_MANY);
    }

    #[test]
    fn syntax_errors_carry_line_and_column() {
        for (text, needle) in [
            ("", "EOF"),
            ("{\"a\": }", "line 1 column 7"),
            ("{} x", "trailing characters"),
            ("[1e999]", "number out of range"),
            ("{\"a\": NaN}", "line 1 column 7"),
        ] {
            let mut sink = Sink::default();
            assert!(parse(text, &mut sink).is_none(), "{text}");
            let found = sink.finish();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].code, diag::SYNTAX);
            assert!(
                found[0].found.contains(needle),
                "{text}: {}",
                found[0].found
            );
        }
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let text = "[".repeat(100_000);
        let mut sink = Sink::default();
        assert!(parse(&text, &mut sink).is_none());
        let found = sink.finish();
        assert!(
            found[0].found.contains("recursion limit"),
            "{}",
            found[0].found
        );
    }
}
