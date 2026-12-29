//! Compare independent text parsers on a small, explicitly defined projection.
//! This is not a replacement parser, binary-token resolver, or game-state loader.
use hoi4_data_engine::script::{self, Entry, Value};
use jomini::text::{TextTape, TextToken};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub enum FieldValue {
    Atom(String),
    Block,
    Tagged(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub operator: String,
    pub value: FieldValue,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Observation {
    /// Ordered top-level fields, retaining repeats, with scalar values.
    pub fields: Vec<Field>,
    pub bare_top_level: usize,
    /// All nested brace-delimited containers, including arrays and headers.
    pub blocks: usize,
    pub max_depth: usize,
}

#[derive(Debug)]
pub struct Comparison {
    pub native: Result<Observation, String>,
    pub jomini: Result<Observation, String>,
    pub native_parse: Duration,
    pub jomini_parse: Duration,
}

impl Comparison {
    pub fn agrees(&self) -> bool {
        matches!((&self.native, &self.jomini), (Ok(a), Ok(b)) if a == b && a.bare_top_level == 0)
    }
}

/// Strict UTF-8 only. In save mode, require the exact plaintext header and a
/// line terminator, stripping neither ZIP/binary data nor arbitrary prefixes.
pub fn payload(data: &[u8], save: bool) -> Result<&str, String> {
    let data = if save {
        data.strip_prefix(b"HOI4txt\r\n")
            .or_else(|| data.strip_prefix(b"HOI4txt\n"))
            .ok_or("not a plaintext HOI4txt save")?
    } else {
        data
    };
    std::str::from_utf8(data)
        .map(|text| text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("input is not strict UTF-8: {e}"))
}

/// The times measure parse construction only: this tape and the native AST
/// have different representations and capabilities. No direct tick-speed claim.
pub fn compare(text: &str) -> Comparison {
    let text = text.trim_start_matches('\u{feff}');
    let now = Instant::now();
    let native = script::parse(text);
    let native_parse = now.elapsed();
    let native = native.map(|entries| native_observe(&entries));

    let now = Instant::now();
    let tape = TextTape::from_slice(text.as_bytes());
    let jomini_parse = now.elapsed();
    let jomini = tape
        .map_err(|e| e.to_string())
        .and_then(|tape| tape_observe(&tape));
    Comparison {
        native,
        jomini,
        native_parse,
        jomini_parse,
    }
}

fn native_observe(entries: &[Entry]) -> Observation {
    let mut observation = Observation::default();
    for entry in entries {
        match entry {
            Entry::Bare(_) => observation.bare_top_level += 1,
            Entry::Assign { key, op, value } => {
                let value = match value {
                    Value::Atom(s) => FieldValue::Atom(s.clone()),
                    Value::Block(_) => FieldValue::Block,
                    Value::Tagged(header, _) => FieldValue::Tagged(header.clone()),
                };
                observation.fields.push(Field {
                    key: key.clone(),
                    operator: op.clone(),
                    value,
                });
            }
        }
    }
    count_native_blocks(entries, 0, &mut observation);
    observation
}

fn count_native_blocks(entries: &[Entry], depth: usize, observation: &mut Observation) {
    for entry in entries {
        let value = match entry {
            Entry::Bare(value) | Entry::Assign { value, .. } => value,
        };
        if let Value::Block(children) | Value::Tagged(_, children) = value {
            observation.blocks += 1;
            observation.max_depth = observation.max_depth.max(depth + 1);
            count_native_blocks(children, depth + 1, observation);
        }
    }
}

fn tape_observe(tape: &TextTape<'_>) -> Result<Observation, String> {
    let mut observation = Observation::default();
    let mut depth = 0usize;
    for token in tape.tokens() {
        match token {
            TextToken::Object { .. } | TextToken::Array { .. } => {
                observation.blocks += 1;
                depth += 1;
                observation.max_depth = observation.max_depth.max(depth);
            }
            TextToken::End(_) => depth = depth.checked_sub(1).ok_or("unbalanced end in tape")?,
            TextToken::MixedContainer if depth == 0 => {
                return Err("mixed top-level container unsupported in comparison".into());
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("unbalanced tape containers".into());
    }
    for (key, op, value) in tape.utf8_reader().fields() {
        if !matches!(key.token(), TextToken::Quoted(_) | TextToken::Unquoted(_)) {
            return Err("non-literal field key unsupported in comparison".into());
        }
        let scalar = || value.read_string().map_err(|e| e.to_string());
        let value = match value.token() {
            TextToken::Quoted(_) | TextToken::Unquoted(_) => FieldValue::Atom(scalar()?),
            TextToken::Array { .. } | TextToken::Object { .. } => FieldValue::Block,
            TextToken::Header(_) | TextToken::QuotedHeader(_) => FieldValue::Tagged(scalar()?),
            _ => return Err("non-literal field value unsupported in comparison".into()),
        };
        observation.fields.push(Field {
            key: key.read_string(),
            operator: op.map(|operator| operator.symbol()).unwrap_or("=").into(),
            value,
        });
    }
    Ok(observation)
}
