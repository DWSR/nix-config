//! Validate and fill declared observation slots in a Nixtest manifest.

use crate::harness::ensure_ascii_json;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

struct Decoded {
    value: Value,
    surrogates: Vec<(String, String)>,
}

fn scan_nonstandard(text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            index += 1;
            continue;
        }
        for constant in ["-Infinity", "Infinity", "NaN"] {
            if text[index..].starts_with(constant) {
                return Err(format!(
                    "non-standard JSON constant {constant} is not allowed"
                ));
            }
        }
        index += 1;
    }
    Ok(())
}

fn protect_lone_surrogates(text: &str) -> (String, Vec<(String, String)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut mapping = Vec::new();
    let mut index = 0;
    let mut in_string = false;
    while index < chars.len() {
        let ch = chars[index];
        if !in_string {
            if ch == '"' {
                in_string = true;
            }
            out.push(ch);
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = false;
            out.push(ch);
            index += 1;
            continue;
        }
        if ch == '\\' && index + 1 < chars.len() {
            let next = chars[index + 1];
            if next == 'u' && index + 5 < chars.len() {
                let hex: String = chars[index + 2..index + 6].iter().collect();
                let is_surrogate = hex.chars().all(|c| c.is_ascii_hexdigit())
                    && u32::from_str_radix(&hex, 16)
                        .map(|value| (0xD800..=0xDFFF).contains(&value))
                        .unwrap_or(false);
                if is_surrogate {
                    let value = u32::from_str_radix(&hex, 16).unwrap();
                    if (0xD800..=0xDBFF).contains(&value) {
                        // Check for a following low surrogate.
                        let paired = index + 11 < chars.len()
                            && chars[index + 6] == '\\'
                            && chars[index + 7] == 'u'
                            && chars[index + 8..index + 12]
                                .iter()
                                .collect::<String>()
                                .chars()
                                .all(|c| c.is_ascii_hexdigit())
                            && u32::from_str_radix(
                                &chars[index + 8..index + 12].iter().collect::<String>(),
                                16,
                            )
                            .map(|low| (0xDC00..=0xDFFF).contains(&low))
                            .unwrap_or(false);
                        if paired {
                            out.extend(chars[index..index + 12].iter());
                            index += 12;
                            continue;
                        }
                    }
                    let placeholder = format!("NIXTESTLONESURROGATE{}Z", hex.to_lowercase());
                    mapping.push((placeholder.clone(), format!("\\u{}", hex.to_lowercase())));
                    out.push_str(&placeholder);
                    index += 6;
                    continue;
                }
            }
            out.push(ch);
            out.push(next);
            index += 2;
            continue;
        }
        out.push(ch);
        index += 1;
    }
    (out, mapping)
}

fn decode_json(text: &str) -> Result<Decoded, String> {
    scan_nonstandard(text)?;
    let (protected, surrogates) = protect_lone_surrogates(text);
    let value: Value = serde_json::from_str(&protected).map_err(|error| error.to_string())?;
    Ok(Decoded { value, surrogates })
}

fn load_json(path: &Path, label: &str) -> Result<Decoded, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {label} {}: {error}", path.display()))?;
    decode_json(&text)
        .map_err(|error| format!("{label} {} is not valid JSON: {error}", path.display()))
}

fn as_object<'a>(value: &'a Value, message: String) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or(message)
}

fn name_field(value: &Value, key: &str, message: String) -> Result<String, String> {
    match value.get(key).and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Ok(text.to_string()),
        _ => Err(message),
    }
}

fn index_manifest(
    manifest: Value,
) -> Result<(Value, BTreeMap<String, BTreeMap<String, (usize, usize)>>), String> {
    let suites = match manifest {
        Value::Array(items) => items,
        _ => return Err("manifest must be a JSON list of suites".to_string()),
    };
    let mut indexed: BTreeMap<String, BTreeMap<String, (usize, usize)>> = BTreeMap::new();
    for (suite_index, suite) in suites.iter().enumerate() {
        let suite_map = as_object(
            suite,
            format!("manifest suite at index {suite_index} is not a JSON object"),
        )?;
        let suite_name = name_field(
            suite,
            "name",
            format!(
                "manifest suite at index {suite_index} has a missing, empty, or non-string name"
            ),
        )?;
        if indexed.contains_key(&suite_name) {
            return Err(format!(
                "manifest declares duplicate suite '{}'",
                suite_name
            ));
        }
        let tests = match suite_map.get("tests") {
            Some(Value::Array(items)) => items,
            _ => {
                return Err(format!(
                    "manifest suite '{}' does not have a tests list",
                    suite_name
                ))
            }
        };
        let mut cases = BTreeMap::new();
        for (case_index, test) in tests.iter().enumerate() {
            as_object(
                test,
                format!(
                    "manifest suite '{}' case at index {case_index} is not a JSON object",
                    suite_name
                ),
            )?;
            let case_name = name_field(
                test,
                "name",
                format!(
                    "manifest suite '{}' case at index {case_index} has a missing, empty, or non-string name",
                    suite_name
                ),
            )?;
            if cases.contains_key(&case_name) {
                return Err(format!(
                    "manifest suite '{}' declares duplicate case '{}'",
                    suite_name, case_name
                ));
            }
            cases.insert(case_name, (suite_index, case_index));
        }
        indexed.insert(suite_name, cases);
    }
    Ok((Value::Array(suites), indexed))
}

fn index_observations(observations: Value) -> Result<Vec<(String, String, Value)>, String> {
    let items = match observations {
        Value::Array(items) => items,
        _ => return Err("observations must be a JSON list".to_string()),
    };
    let mut entries = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (index, entry) in items.iter().enumerate() {
        let map = as_object(
            entry,
            format!("observation at index {index} is not a JSON object"),
        )?;
        let unexpected: Vec<String> = map
            .keys()
            .filter(|key| !matches!(key.as_str(), "suite" | "case" | "actual"))
            .cloned()
            .collect();
        if !unexpected.is_empty() {
            return Err(format!(
                "observation at index {index} has unexpected field(s): {}",
                unexpected.join(", ")
            ));
        }
        let suite_name = name_field(
            entry,
            "suite",
            format!("observation at index {index} has a missing, empty, or non-string suite"),
        )?;
        let case_name = name_field(
            entry,
            "case",
            format!("observation at index {index} has a missing, empty, or non-string case"),
        )?;
        let actual = match map.get("actual") {
            Some(value) => value.clone(),
            None => {
                return Err(format!(
                    "observation for suite '{}' case '{}' is missing the actual value",
                    suite_name, case_name
                ))
            }
        };
        if seen.contains(&(suite_name.clone(), case_name.clone())) {
            return Err(format!(
                "duplicate observation for suite '{}' case '{}'",
                suite_name, case_name
            ));
        }
        seen.insert((suite_name.clone(), case_name.clone()));
        entries.push((suite_name, case_name, actual));
    }
    Ok(entries)
}

pub fn collect(manifest: Value, observations: Value) -> Result<Value, String> {
    let (updated, indexed) = index_manifest(manifest)?;
    let entries = index_observations(observations)?;
    let mut updated = updated;
    let mut filled: HashSet<(String, String)> = HashSet::new();
    for (suite_name, case_name, actual) in entries {
        let cases = match indexed.get(&suite_name) {
            Some(cases) => cases,
            None => {
                return Err(format!(
                    "observation for unknown suite '{}' case '{}'",
                    suite_name, case_name
                ))
            }
        };
        let (suite_index, case_index) = match cases.get(&case_name) {
            Some(position) => *position,
            None => {
                return Err(format!(
                    "observation for unknown case '{}' in suite '{}'",
                    case_name, suite_name
                ))
            }
        };
        let test = &updated[suite_index]["tests"][case_index];
        let valid = test.get("actual").map(Value::is_null).unwrap_or(false)
            && test.get("type").and_then(Value::as_str) == Some("unit");
        if !valid {
            return Err(format!(
                "observation for suite '{}' case '{}' targets a case without a unit null actual placeholder",
                suite_name, case_name
            ));
        }
        updated[suite_index]["tests"][case_index]["actual"] = actual;
        filled.insert((suite_name, case_name));
    }
    for (suite_name, cases) in &indexed {
        for (case_name, (suite_index, case_index)) in cases {
            let test = &updated[*suite_index]["tests"][*case_index];
            let is_slot = test.get("type").and_then(Value::as_str) == Some("unit")
                && test.get("actual").map(Value::is_null).unwrap_or(false);
            if is_slot && !filled.contains(&(suite_name.clone(), case_name.clone())) {
                return Err(format!(
                    "missing observation for suite '{}' case '{}'",
                    suite_name, case_name
                ));
            }
        }
    }
    Ok(updated)
}

fn write_output(
    path: &Path,
    updated: &Value,
    surrogates: &[(String, String)],
) -> Result<(), String> {
    let mut text = ensure_ascii_json(updated);
    for (placeholder, escape) in surrogates {
        text = text.replace(placeholder, escape);
    }
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::File::create(path).map_err(|error| error.to_string())?;
        use std::io::Write;
        file.write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
        file.write_all(b"\n").map_err(|error| error.to_string())?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(path);
        return Err(format!("cannot write output {}: {error}", path.display()));
    }
    Ok(())
}

fn parse_args(argv: &[String]) -> Result<(String, String, String), String> {
    let mut manifest = None;
    let mut observations = None;
    let mut output = None;
    let mut index = 0;
    while index < argv.len() {
        let flag = argv[index].as_str();
        let value = argv
            .get(index + 1)
            .cloned()
            .ok_or_else(|| format!("argument {flag}: expected one argument"))?;
        match flag {
            "--manifest" => manifest = Some(value),
            "--observations" => observations = Some(value),
            "--output" => output = Some(value),
            other => return Err(format!("unrecognized arguments: {other}")),
        }
        index += 2;
    }
    Ok((
        manifest.ok_or_else(|| "the following arguments are required: --manifest".to_string())?,
        observations
            .ok_or_else(|| "the following arguments are required: --observations".to_string())?,
        output.ok_or_else(|| "the following arguments are required: --output".to_string())?,
    ))
}

pub fn main(argv: &[String]) -> i32 {
    let result = (|| -> Result<(), String> {
        let (manifest_path, observations_path, output_path) = parse_args(argv)?;
        let manifest = load_json(Path::new(&manifest_path), "manifest")?;
        let observations = load_json(Path::new(&observations_path), "observations")?;
        let mut surrogates = manifest.surrogates;
        surrogates.extend(observations.surrogates);
        let updated = collect(manifest.value, observations.value)?;
        write_output(Path::new(&output_path), &updated, &surrogates)?;
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("nixtest-observe: {error}");
            1
        }
    }
}
