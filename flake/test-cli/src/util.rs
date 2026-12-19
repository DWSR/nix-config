//! Small helpers mirroring the Python stdlib behavior the original scripts
//! relied on (dynamic JSON values, `repr`, path normalization).

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Python `repr()` for a JSON value.
pub fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => py_repr_str(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr_str(key), py_repr(item)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

pub fn py_repr_str(text: &str) -> String {
    let use_double = text.contains('\'') && !text.contains('"');
    let quote = if use_double { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python `str()` for a JSON value (f-string interpolation).
pub fn py_display(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        other => py_repr(other),
    }
}

pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|n| n != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

pub fn get_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    get(value, key).and_then(|item| item.as_str())
}

pub fn get_obj<'a>(value: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    get(value, key).and_then(|item| item.as_object())
}

pub fn get_array<'a>(value: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    get(value, key).and_then(|item| item.as_array())
}

/// Python `PurePosixPath(value).parts`.
pub fn posix_parts(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    if value.starts_with('/') {
        parts.push("/".to_string());
    }
    for part in value.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        parts.push(part.to_string());
    }
    parts
}

/// Python `normalize_path`: collapse `.` and `..`, returning `None` for
/// non-string values.
pub fn normalize_path(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let mut parts: Vec<String> = Vec::new();
    for part in posix_parts(text) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." && !parts.is_empty() && parts.last().map(String::as_str) != Some("..") {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    let joined = parts.join("/");
    Some(if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    })
}

pub fn is_absolute_posix(value: &str) -> bool {
    value.starts_with('/')
}

/// Python `str(Path)` (drops a leading `./`).
pub fn path_display(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    if let Some(rest) = text.strip_prefix("./") {
        if !rest.is_empty() {
            return rest.to_string();
        }
    }
    text
}

pub fn rel_posix(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => path_display(path),
    }
}

pub fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

pub fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".to_string())
}

pub fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

/// Read a required `--flag value` pair; returns `Err` for a missing value.
pub struct ArgReader<'a> {
    args: &'a [String],
    index: usize,
}

pub enum Arg {
    Flag(String),
    Positional(String),
}

impl<'a> ArgReader<'a> {
    pub fn new(args: &'a [String]) -> Self {
        Self { args, index: 0 }
    }

    pub fn next(&mut self) -> Option<Arg> {
        let arg = self.args.get(self.index)?.clone();
        self.index += 1;
        Some(if arg.starts_with('-') && arg != "-" {
            Arg::Flag(arg)
        } else {
            Arg::Positional(arg)
        })
    }

    pub fn value(&mut self, flag: &str) -> Result<String, String> {
        match self.args.get(self.index) {
            Some(value) => {
                self.index += 1;
                Ok(value.clone())
            }
            None => Err(format!("{flag} requires a value")),
        }
    }
}

pub fn join_path(root: &Path, rel: &str) -> PathBuf {
    root.join(rel)
}
