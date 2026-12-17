//! Minimal TOML-subset parser and writer shared by all RustNT components.
//!
//! Supported syntax:
//!
//! - `# comments` (a `#` inside a quoted string is not a comment)
//! - `[section]` headers; names may contain letters, digits, `_`, `-`, `.`, `@`
//! - `key = value` with bare keys (`A-Za-z0-9_-`)
//! - values: quoted strings (`\\`, `\"`, `\n`, `\t`, `\r` escapes), 64-bit
//!   integers, booleans, and single-line arrays of strings, integers or booleans
//!
//! Not supported: nested tables, inline tables, arrays of tables, multi-line
//! values, floats and dates.

use std::collections::BTreeMap;
use std::fmt;

/// A configuration value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A UTF-8 string.
    String(String),
    /// A signed 64-bit integer.
    Integer(i64),
    /// A boolean.
    Bool(bool),
    /// A flat array of scalar values.
    Array(Vec<Value>),
}

impl Value {
    /// Returns the string if this is a string value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// Returns the integer if this is an integer value.
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(number) => Some(*number),
            _ => None,
        }
    }

    /// Returns the boolean if this is a boolean value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(flag) => Some(*flag),
            _ => None,
        }
    }

    /// Returns the items if this is an array value.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// Key/value pairs of one section.
pub type Table = BTreeMap<String, Value>;

/// A parsed configuration document. Keys before the first header live in the
/// root section whose name is the empty string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    sections: BTreeMap<String, Table>,
}

impl Document {
    /// Creates an empty document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a section by name.
    pub fn section(&self, name: &str) -> Option<&Table> {
        self.sections.get(name)
    }

    /// Iterates over all sections in name order.
    pub fn sections(&self) -> impl Iterator<Item = (&str, &Table)> {
        self.sections
            .iter()
            .map(|(name, table)| (name.as_str(), table))
    }

    /// Returns a value.
    pub fn get(&self, section: &str, key: &str) -> Option<&Value> {
        self.sections.get(section)?.get(key)
    }

    /// Returns a string value.
    pub fn get_str(&self, section: &str, key: &str) -> Option<&str> {
        self.get(section, key)?.as_str()
    }

    /// Returns an integer value.
    pub fn get_integer(&self, section: &str, key: &str) -> Option<i64> {
        self.get(section, key)?.as_integer()
    }

    /// Returns a boolean value.
    pub fn get_bool(&self, section: &str, key: &str) -> Option<bool> {
        self.get(section, key)?.as_bool()
    }

    /// Returns an array of strings; `None` if missing or not all items are strings.
    pub fn get_string_array(&self, section: &str, key: &str) -> Option<Vec<&str>> {
        self.get(section, key)?
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect()
    }

    /// Sets a value, creating the section when needed.
    pub fn set(&mut self, section: &str, key: &str, value: Value) {
        self.sections
            .entry(section.to_string())
            .or_default()
            .insert(key.to_string(), value);
    }

    /// Creates an empty section if it does not exist yet.
    pub fn ensure_section(&mut self, section: &str) {
        self.sections.entry(section.to_string()).or_default();
    }

    /// Renders the document in a form that `parse` reads back identically.
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(root) = self.sections.get("") {
            render_table(&mut out, root);
        }
        for (name, table) in &self.sections {
            if name.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push('[');
            out.push_str(name);
            out.push_str("]\n");
            render_table(&mut out, table);
        }
        out
    }
}

fn render_table(out: &mut String, table: &Table) {
    for (key, value) in table {
        out.push_str(key);
        out.push_str(" = ");
        render_value(out, value);
        out.push('\n');
    }
}

fn render_value(out: &mut String, value: &Value) {
    match value {
        Value::String(text) => render_string(out, text),
        Value::Integer(number) => out.push_str(&number.to_string()),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                render_value(out, item);
            }
            out.push(']');
        }
    }
}

fn render_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
}

/// The reason a document failed to parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// A `[section` header without a closing bracket.
    UnterminatedSection,
    /// A section name with unsupported characters.
    InvalidSectionName(String),
    /// The same section header appears twice.
    DuplicateSection(String),
    /// A line that is neither a header nor `key = value`.
    ExpectedKeyValue,
    /// A key with unsupported characters.
    InvalidKey(String),
    /// The same key appears twice in a section.
    DuplicateKey(String),
    /// A string without a closing quote.
    UnterminatedString,
    /// An unsupported escape sequence in a string.
    InvalidEscape(char),
    /// A value that is not a string, integer, boolean or array.
    InvalidValue(String),
    /// Characters after a complete value.
    TrailingCharacters,
    /// Missing comma between array items.
    ExpectedComma,
    /// An array without a closing bracket.
    UnterminatedArray,
}

/// A parse failure with its one-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// One-based line number.
    pub line: usize,
    /// What went wrong.
    pub kind: ParseErrorKind,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.kind {
            ParseErrorKind::UnterminatedSection => write!(f, "section header is missing ']'"),
            ParseErrorKind::InvalidSectionName(name) => {
                write!(f, "invalid section name '{name}'")
            }
            ParseErrorKind::DuplicateSection(name) => write!(f, "duplicate section '{name}'"),
            ParseErrorKind::ExpectedKeyValue => write!(f, "expected 'key = value'"),
            ParseErrorKind::InvalidKey(key) => write!(f, "invalid key '{key}'"),
            ParseErrorKind::DuplicateKey(key) => write!(f, "duplicate key '{key}'"),
            ParseErrorKind::UnterminatedString => write!(f, "string is missing closing quote"),
            ParseErrorKind::InvalidEscape(ch) => write!(f, "invalid escape '\\{ch}'"),
            ParseErrorKind::InvalidValue(text) => write!(f, "invalid value '{text}'"),
            ParseErrorKind::TrailingCharacters => write!(f, "unexpected characters after value"),
            ParseErrorKind::ExpectedComma => write!(f, "expected ',' between array items"),
            ParseErrorKind::UnterminatedArray => write!(f, "array is missing ']'"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses a document.
pub fn parse(input: &str) -> Result<Document, ParseError> {
    let mut document = Document::new();
    let mut current = String::new();

    for (index, raw_line) in input.lines().enumerate() {
        let line_number = index + 1;
        let fail = |kind: ParseErrorKind| ParseError {
            line: line_number,
            kind,
        };
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[') {
            let name = rest
                .strip_suffix(']')
                .ok_or_else(|| fail(ParseErrorKind::UnterminatedSection))?
                .trim();
            if !is_valid_section_name(name) {
                return Err(fail(ParseErrorKind::InvalidSectionName(name.to_string())));
            }
            if document.sections.contains_key(name) {
                return Err(fail(ParseErrorKind::DuplicateSection(name.to_string())));
            }
            document.sections.insert(name.to_string(), Table::new());
            current = name.to_string();
            continue;
        }

        let (key, value_text) = line
            .split_once('=')
            .ok_or_else(|| fail(ParseErrorKind::ExpectedKeyValue))?;
        let key = key.trim();
        if !is_valid_key(key) {
            return Err(fail(ParseErrorKind::InvalidKey(key.to_string())));
        }
        let value = parse_value(value_text.trim()).map_err(fail)?;
        let table = document.sections.entry(current.clone()).or_default();
        if table.insert(key.to_string(), value).is_some() {
            return Err(fail(ParseErrorKind::DuplicateKey(key.to_string())));
        }
    }

    Ok(document)
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '#' {
            return &line[..index];
        }
    }
    line
}

fn is_valid_section_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '@'))
}

fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
}

fn parse_value(text: &str) -> Result<Value, ParseErrorKind> {
    if text.is_empty() {
        return Err(ParseErrorKind::InvalidValue(String::new()));
    }
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or(ParseErrorKind::UnterminatedArray)?;
        return parse_array(inner).map(Value::Array);
    }
    if text.starts_with('"') {
        let (string, rest) = parse_string(text)?;
        if !rest.trim().is_empty() {
            return Err(ParseErrorKind::TrailingCharacters);
        }
        return Ok(Value::String(string));
    }
    parse_scalar(text)
}

fn parse_scalar(token: &str) -> Result<Value, ParseErrorKind> {
    match token {
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        other => other
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|_| ParseErrorKind::InvalidValue(other.to_string())),
    }
}

fn parse_string(text: &str) -> Result<(String, &str), ParseErrorKind> {
    let mut chars = text.char_indices();
    chars.next(); // opening quote
    let mut out = String::new();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '"' => return Ok((out, &text[index + 1..])),
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, 'r')) => out.push('\r'),
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                Some((_, other)) => return Err(ParseErrorKind::InvalidEscape(other)),
                None => return Err(ParseErrorKind::UnterminatedString),
            },
            other => out.push(other),
        }
    }
    Err(ParseErrorKind::UnterminatedString)
}

fn parse_array(inner: &str) -> Result<Vec<Value>, ParseErrorKind> {
    let mut values = Vec::new();
    let mut rest = inner.trim();
    while !rest.is_empty() {
        let (value, remaining) = parse_array_item(rest)?;
        values.push(value);
        rest = remaining.trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after.trim_start();
        } else if !rest.is_empty() {
            return Err(ParseErrorKind::ExpectedComma);
        }
    }
    Ok(values)
}

fn parse_array_item(text: &str) -> Result<(Value, &str), ParseErrorKind> {
    if text.starts_with('"') {
        let (string, rest) = parse_string(text)?;
        return Ok((Value::String(string), rest));
    }
    let end = text
        .find(|ch: char| ch == ',' || ch.is_whitespace())
        .unwrap_or(text.len());
    let value = parse_scalar(&text[..end])?;
    Ok((value, &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# top-level comment
title = "demo"

[service]
name = "logd"      # trailing comment
enabled = true
retries = 3
args = ["--verbose", "a#b"]
empty = []
"#;

    #[test]
    fn parses_sections_and_values() {
        let doc = parse(SAMPLE).expect("sample parses");
        assert_eq!(doc.get_str("", "title"), Some("demo"));
        assert_eq!(doc.get_str("service", "name"), Some("logd"));
        assert_eq!(doc.get_bool("service", "enabled"), Some(true));
        assert_eq!(doc.get_integer("service", "retries"), Some(3));
        assert_eq!(
            doc.get_string_array("service", "args"),
            Some(vec!["--verbose", "a#b"])
        );
        assert_eq!(doc.get_string_array("service", "empty"), Some(vec![]));
    }

    #[test]
    fn hash_inside_string_is_not_a_comment() {
        let doc = parse("key = \"a # b\"").expect("parses");
        assert_eq!(doc.get_str("", "key"), Some("a # b"));
    }

    #[test]
    fn handles_escapes() {
        let doc = parse(r#"key = "line\nbreak \"quoted\" back\\slash""#).expect("parses");
        assert_eq!(
            doc.get_str("", "key"),
            Some("line\nbreak \"quoted\" back\\slash")
        );
    }

    #[test]
    fn reports_line_numbers() {
        let error = parse("a = 1\nb = nope\n").expect_err("invalid value");
        assert_eq!(error.line, 2);
        assert_eq!(error.kind, ParseErrorKind::InvalidValue("nope".to_string()));
        assert_eq!(error.to_string(), "line 2: invalid value 'nope'");
    }

    #[test]
    fn rejects_duplicates() {
        let error = parse("[a]\n[a]\n").expect_err("duplicate section");
        assert_eq!(
            error.kind,
            ParseErrorKind::DuplicateSection("a".to_string())
        );
        let error = parse("x = 1\nx = 2\n").expect_err("duplicate key");
        assert_eq!(error.kind, ParseErrorKind::DuplicateKey("x".to_string()));
    }

    #[test]
    fn rejects_malformed_input() {
        assert_eq!(
            parse("[oops").expect_err("header").kind,
            ParseErrorKind::UnterminatedSection
        );
        assert_eq!(
            parse("just text").expect_err("no equals").kind,
            ParseErrorKind::ExpectedKeyValue
        );
        assert_eq!(
            parse("k = \"open").expect_err("string").kind,
            ParseErrorKind::UnterminatedString
        );
        assert_eq!(
            parse("k = [1 2]").expect_err("array").kind,
            ParseErrorKind::ExpectedComma
        );
        assert_eq!(
            parse("k = \"a\" b").expect_err("trailing").kind,
            ParseErrorKind::TrailingCharacters
        );
        assert_eq!(
            parse("bad key = 1").expect_err("key").kind,
            ParseErrorKind::InvalidKey("bad key".to_string())
        );
    }

    #[test]
    fn render_round_trips() {
        let mut doc = Document::new();
        doc.set("", "root", Value::Integer(-7));
        doc.set(
            "pkg@1.0.0",
            "text",
            Value::String("a \"b\"\n\\".to_string()),
        );
        doc.set(
            "pkg@1.0.0",
            "list",
            Value::Array(vec![Value::String("x".into()), Value::Bool(false)]),
        );
        doc.ensure_section("empty");
        let rendered = doc.render();
        let reparsed = parse(&rendered).expect("rendered output parses");
        assert_eq!(reparsed, doc);
    }
}
