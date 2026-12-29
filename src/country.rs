//! Explicit country-history declarations, not execution of conditional or simulation logic.
use crate::{
    history::Date,
    script::{Entry, Value, parse},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
/// A final future-dated history block omitted in its entirety. No suffix
/// commands were evaluated and the original file was not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredFutureSuffix {
    pub date: Date,
    pub line: usize,
    /// Offset in the UTF-8 input text (dataset fallback requires exact UTF-8).
    pub byte_offset: usize,
    pub strict_error: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct CountrySnapshot {
    pub explicit: BTreeMap<String, String>,
    pub politics: BTreeMap<String, String>,
    pub popularities: BTreeMap<String, f64>,
    pub technologies: BTreeMap<String, String>,
    pub flags: BTreeSet<String>,
    /// Explicitly cleared flags; never inferred from missing declarations.
    pub cleared_flags: BTreeSet<String>,
    pub ideas: BTreeSet<String>,
    /// Explicitly removed ideas in the interpreted history subset.
    pub removed_ideas: BTreeSet<String>,
    pub recruited_character_tokens: BTreeSet<String>,
    pub numeric_variables: BTreeMap<String, f64>,
    pub declared_doctrines: Vec<String>,
    pub deferred: BTreeMap<String, usize>,
    /// Present only on the explicit prefix fallback API/dataset loading path.
    pub deferred_future_suffix: Option<DeferredFutureSuffix>,
}
fn defer(c: &mut CountrySnapshot, key: &str) {
    *c.deferred.entry(key.into()).or_default() += 1;
}
fn names(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Atom(a) => Some(vec![a.clone()]),
        Value::Block(b) => b
            .iter()
            .map(|e| {
                if let Entry::Bare(Value::Atom(a)) = e {
                    Some(a.clone())
                } else {
                    None
                }
            })
            .collect(),
        _ => None,
    }
}
fn atoms(entries: &[Entry]) -> Option<BTreeMap<String, String>> {
    entries
        .iter()
        .map(|e| match e {
            Entry::Assign {
                key,
                op,
                value: Value::Atom(a),
            } if op == "=" => Some((key.clone(), a.clone())),
            _ => None,
        })
        .collect()
}
fn simple_variable_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn variable_operands(entries: &[Entry]) -> Option<(String, String)> {
    let n = atoms(entries)?;
    if let (Some(var), Some(value)) = (n.get("var"), n.get("value")) {
        if n.keys()
            .any(|k| !matches!(k.as_str(), "var" | "value" | "tooltip"))
        {
            return None;
        }
        return Some((var.clone(), value.clone()));
    }
    let mut operands = n.into_iter().filter(|(k, _)| k != "tooltip");
    let op = operands.next()?;
    if operands.next().is_some() {
        None
    } else {
        Some(op)
    }
}
fn apply_variable(c: &mut CountrySnapshot, entries: &[Entry], multiply: bool) -> bool {
    let Some((name, raw)) = variable_operands(entries) else {
        return false;
    };
    if !simple_variable_name(&name) {
        return false;
    }
    let value = raw
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .or_else(|| {
            if simple_variable_name(&raw) {
                c.numeric_variables.get(&raw).copied()
            } else {
                None
            }
        });
    let Some(mut value) = value else {
        return false;
    };
    if multiply {
        let Some(old) = c.numeric_variables.get(&name) else {
            return false;
        };
        value *= old;
    }
    if !value.is_finite() {
        return false;
    }
    c.numeric_variables.insert(name, value);
    true
}
fn apply(c: &mut CountrySnapshot, e: &Entry) {
    let Entry::Assign { key, op, value } = e else {
        defer(c, "<bare>");
        return;
    };
    if op != "=" {
        defer(c, key);
        return;
    }
    match (key.as_str(), value) {
        ("recruit_character", Value::Atom(a)) => {
            c.recruited_character_tokens.insert(a.clone());
        }
        ("set_grand_doctrine", Value::Atom(a)) => c.declared_doctrines.push(a.clone()),
        ("set_variable", Value::Block(b)) => {
            if !apply_variable(c, b, false) {
                defer(c, key);
            }
        }
        ("multiply_variable", Value::Block(b)) => {
            if !apply_variable(c, b, true) {
                defer(c, key);
            }
        }
        (
            "capital" | "set_research_slots" | "set_convoys" | "set_stability" | "set_war_support"
            | "set_oob" | "oob" | "set_air_oob" | "set_naval_oob" | "set_cosmetic_tag",
            Value::Atom(a),
        ) => {
            c.explicit.insert(key.clone(), a.clone());
        }
        ("set_country_flag", Value::Atom(a)) => {
            c.flags.insert(a.clone());
            c.cleared_flags.remove(a);
        }
        ("clr_country_flag", Value::Atom(a)) => {
            c.flags.remove(a);
            c.cleared_flags.insert(a.clone());
        }
        ("add_ideas", v) => {
            if let Some(v) = names(v) {
                for a in v {
                    c.removed_ideas.remove(&a);
                    c.ideas.insert(a);
                }
            } else {
                defer(c, key)
            }
        }
        ("remove_ideas", v) => {
            if let Some(v) = names(v) {
                for a in v {
                    c.ideas.remove(&a);
                    c.removed_ideas.insert(a);
                }
            } else {
                defer(c, key)
            }
        }
        ("set_politics", Value::Block(b)) => {
            if let Some(n) = atoms(b) {
                c.politics.extend(n)
            } else {
                defer(c, key)
            }
        }
        ("set_technology", Value::Block(b)) => {
            if let Some(n) = atoms(b) {
                c.technologies.extend(n)
            } else {
                defer(c, key)
            }
        }
        ("set_popularities", Value::Block(b)) => {
            if let Some(n) = atoms(b) {
                let v = n
                    .into_iter()
                    .map(|(k, a)| {
                        a.parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .map(|v| (k, v))
                    })
                    .collect::<Option<BTreeMap<_, _>>>();
                if let Some(p) = v {
                    c.popularities = p
                } else {
                    defer(c, key)
                }
            } else {
                defer(c, key)
            }
        }
        _ => defer(c, key),
    }
}
fn snapshot_from_tree(tree: &[Entry], date: Date) -> CountrySnapshot {
    let mut c = CountrySnapshot::default();
    let mut times = Vec::new();
    for e in tree {
        if let Entry::Assign {
            key,
            op,
            value: Value::Block(b),
        } = e
        {
            if op == "=" {
                if let Some(d) = Date::parse(key) {
                    if d <= date {
                        times.push((d, b));
                    }
                    continue;
                }
            }
        }
        apply(&mut c, e)
    }
    times.sort_by_key(|(d, _)| *d);
    for (_, b) in times {
        for e in b {
            apply(&mut c, e)
        }
    }
    c
}
/// Strict country history parser. Incomplete syntax is always rejected.
pub fn read_country_snapshot(text: &str, date: Date) -> Result<CountrySnapshot, String> {
    Ok(snapshot_from_tree(&parse(text)?, date))
}

const INCOMPLETE_FUTURE_SUFFIX: &str = "<incomplete_future_suffix>";

/// A purposely narrow dataset fallback: after strict parsing fails at EOF,
/// omit only a provably separate, final, strictly future-dated block missing
/// exactly one closing brace. All accepted observations come from the
/// *untouched* strictly parsed prefix. Any unsupported/ambiguous case returns
/// the original strict parser error, including dates on or after the omitted
/// block. The structured warning and deferred count accompany the result.
pub fn read_country_snapshot_with_future_prefix(
    text: &str,
    date: Date,
) -> Result<CountrySnapshot, String> {
    let (tree, diagnostic) = parse_country_history_with_future_prefix(text, date)?;
    let mut snapshot = snapshot_from_tree(&tree, date);
    if let Some(diagnostic) = diagnostic {
        defer(&mut snapshot, INCOMPLETE_FUTURE_SUFFIX);
        snapshot.deferred_future_suffix = Some(diagnostic);
    }
    Ok(snapshot)
}

/// Shared strict country-history tree loader. Consumers receive only the
/// complete original tree or a proven untouched prefix plus the explicit
/// omission diagnostic. Non-history scripts must not use this policy.
pub(crate) fn parse_country_history_with_future_prefix(
    text: &str,
    date: Date,
) -> Result<(Vec<Entry>, Option<DeferredFutureSuffix>), String> {
    match parse(text) {
        Ok(tree) => Ok((tree, None)),
        Err(error) => match prove_future_suffix(text, date, &error) {
            Some((prefix, diagnostic)) => Ok((prefix, Some(diagnostic))),
            None => Err(error),
        },
    }
}

// The strict script parser counts LF and lone CR as newlines, but CRLF only
// once. Use the same physical line numbering when locating its opening brace.
fn line_range(text: &str, wanted: usize) -> Option<(usize, usize)> {
    if wanted == 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut line = 1;
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n')) {
            if line == wanted {
                return Some((start, index));
            }
            line += 1;
            start = index + 1;
        }
    }
    (line == wanted).then_some((start, bytes.len()))
}

fn literal_future_header(line: &str) -> Option<(&str, Date)> {
    // Restrict recovery to a standalone, unindented, unquoted date header.
    // This is lexical evidence in addition to the strict AST witness below.
    if line.chars().next()?.is_whitespace() {
        return None;
    }
    let code = line.split('#').next()?.trim_end();
    let (key, value) = code.split_once('=')?;
    let key = key.trim_end();
    if value.trim() != "{"
        || !key
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let date = Date::parse(key)?;
    // Reject ambiguous/invalid calendar spellings, including February 29,
    // because the caller has not supplied an original calendar policy.
    let max_day = match date.1 {
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if date.0 == 0 || date.2 > max_day {
        return None;
    }
    Some((key, date))
}

fn prove_future_suffix(
    text: &str,
    target: Date,
    strict_error: &str,
) -> Option<(Vec<Entry>, DeferredFutureSuffix)> {
    // Bound the extra proof allocation. The normal strict parser's behavior
    // is unchanged for large data.
    if text.len() > 4 * 1024 * 1024 {
        return None;
    }
    let line = strict_error
        .strip_prefix("line ")?
        .strip_suffix(": unterminated block")?
        .parse::<usize>()
        .ok()?;
    let (start, end) = line_range(text, line)?;
    let (literal, date) = literal_future_header(&text[start..end])?;
    if date <= target {
        return None;
    }

    let prefix = parse(&text[..start]).ok()?;
    // A stray bare root token or non-assignment makes a malformed-prefix
    // interpretation ambiguous; do not recover it even if structurally legal.
    if prefix.is_empty()
        || prefix
            .iter()
            .any(|entry| !matches!(entry, Entry::Assign { op, .. } if op == "="))
    {
        return None;
    }

    // Refuse any apparent later unindented command. Comments and standalone
    // closing braces are allowed (the installed NOR fixture's final brace is
    // unindented). This deliberately rejects exotic multiline layouts.
    for body_line in text[end..].split(['\r', '\n']) {
        if body_line.trim().is_empty() || body_line.chars().next()?.is_whitespace() {
            continue;
        }
        let code = body_line.split('#').next()?.trim();
        if !code.is_empty() && code != "}" {
            return None;
        }
    }

    // Evidence only: append exactly one brace to a local string and require
    // the strict parser to return the exact untouched prefix plus one final
    // dated assignment block. Never interpret or return this witness's body.
    let mut witness = String::with_capacity(text.len() + 2);
    witness.push_str(text);
    witness.push_str("\n}");
    let complete = parse(&witness).ok()?;
    if complete.len() != prefix.len() + 1 || complete[..prefix.len()] != prefix[..] {
        return None;
    }
    let Entry::Assign {
        key,
        op,
        value: Value::Block(body),
    } = complete.last()?
    else {
        return None;
    };
    if key != literal || op != "="
        || body.iter().any(|entry| {
            !matches!(entry, Entry::Assign { key, op, .. } if op == "=" && Date::parse(key).is_none())
        })
    {
        return None;
    }
    Some((
        prefix,
        DeferredFutureSuffix {
            date,
            line,
            byte_offset: start,
            strict_error: strict_error.into(),
        },
    ))
}

#[derive(Debug, Default)]
pub struct CountryDataset {
    pub files: usize,
    pub snapshots: BTreeMap<String, CountrySnapshot>,
    pub errors: Vec<String>,
    pub deferred: BTreeMap<String, usize>,
}
impl CountryDataset {
    pub fn load(root: &Path, date: Date) -> Result<Self, String> {
        let path = root.join("history/countries");
        let mut files = Vec::new();
        for e in fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
                files.push(p)
            }
        }
        files.sort();
        Self::from_files(files, date)
    }

    /// Input order is deterministic and chosen by the caller (e.g. relative path order).
    pub(crate) fn from_files(files: Vec<std::path::PathBuf>, date: Date) -> Result<Self, String> {
        let mut r = Self::default();
        for file in files {
            r.files += 1;
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let tag: String = name.chars().take(3).collect();
            if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
                r.errors.push(format!("{name}: invalid tag prefix"));
                continue;
            }
            match fs::read(&file).map_err(|e| e.to_string()).and_then(
                |b| match std::str::from_utf8(&b) {
                    Ok(text) => read_country_snapshot_with_future_prefix(text, date),
                    Err(_) => read_country_snapshot(&String::from_utf8_lossy(&b), date),
                },
            ) {
                Err(e) => r.errors.push(format!("{name}: {e}")),
                Ok(c) => {
                    if r.snapshots.contains_key(&tag) {
                        r.errors.push(format!("{name}: duplicate tag {tag}"));
                        continue;
                    }
                    if let Some(warning) = &c.deferred_future_suffix {
                        let Date(year, month, day) = warning.date;
                        r.errors.push(format!(
                            "{name}: deferred incomplete future suffix {year}.{month}.{day} at line {}; only strict prefix applied ({})",
                            warning.line, warning.strict_error
                        ));
                    }
                    for (k, v) in &c.deferred {
                        *r.deferred.entry(k.clone()).or_default() += v
                    }
                    r.snapshots.insert(tag, c);
                }
            }
        }
        Ok(r)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_dated_country_data() {
        let c=read_country_snapshot("capital=10 set_research_slots=3 set_politics={ruling_party=fascism elections_allowed=no} set_popularities={fascism=40 democratic=60} set_technology={tech_a=1} set_country_flag=first 1939.1.1={capital=12} 1937.1.1={set_research_slots=4 clr_country_flag=first add_ideas={first_idea second_idea}}",Date(1938,1,1)).unwrap();
        assert_eq!(c.explicit.get("capital").map(String::as_str), Some("10"));
        assert_eq!(
            c.explicit.get("set_research_slots").map(String::as_str),
            Some("4")
        );
        assert_eq!(
            c.politics.get("ruling_party").map(String::as_str),
            Some("fascism")
        );
        assert_eq!(c.popularities.get("democratic"), Some(&60.0));
        assert_eq!(c.technologies.get("tech_a").map(String::as_str), Some("1"));
        assert!(c.flags.is_empty());
        assert_eq!(c.ideas.len(), 2);
    }
    #[test]
    fn never_guess_dlc_branch() {
        let c = read_country_snapshot(
            "capital=10 if={limit={has_dlc=x} capital=12} set_stability=0.5",
            Date(1936, 1, 1),
        )
        .unwrap();
        assert_eq!(c.explicit.get("capital").map(String::as_str), Some("10"));
        assert_eq!(c.deferred.get("if"), Some(&1));
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;
    #[test]
    fn literal_variables_and_character_tokens_are_initialized() {
        let c=read_country_snapshot("recruit_character=TAG_char set_grand_doctrine=land_dctrine set_grand_doctrine=naval_doctrine set_variable={x=2} set_variable={var=y value=3 tooltip=meta} multiply_variable={x=4} 1937.1.1={set_variable={z=x}}",Date(1937,1,1)).unwrap();
        assert!(c.recruited_character_tokens.contains("TAG_char"));
        assert_eq!(c.declared_doctrines.len(), 2);
        assert_eq!(c.numeric_variables.get("x"), Some(&8.0));
        assert_eq!(c.numeric_variables.get("y"), Some(&3.0));
        assert_eq!(c.numeric_variables.get("z"), Some(&8.0));
    }
    #[test]
    fn unresolved_variable_expression_is_not_guessed() {
        let c=read_country_snapshot("set_variable={x=unknown_var} multiply_variable={missing=5} set_variable={y={value=x multiply=2}}",Date(1936,1,1)).unwrap();
        assert!(c.numeric_variables.is_empty());
        assert_eq!(c.deferred.get("set_variable"), Some(&2));
        assert_eq!(c.deferred.get("multiply_variable"), Some(&1));
    }
}
