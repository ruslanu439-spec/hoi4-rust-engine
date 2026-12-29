//! Original HOI4 AI source-data index, not an AI decision engine.
//!
//! Reads only the original common/ai_strategy, common/ai_strategy_plans, and
//! common/ai_focuses scripts. The index does not select plans, apply values,
//! combine weights automatically, schedule focuses, or track activation or
//! expiration. Literal factor arithmetic below is a separate opt-in query.
use crate::{
    script::{self, Entry, Value},
    triggers::{self, Scope, TriggerFacts, Truth},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AiKind {
    Strategy,
    Plan,
    Focus,
}

impl AiKind {
    const DIRECTORIES: [(Self, &'static str); 3] = [
        (Self::Strategy, "common/ai_strategy"),
        (Self::Plan, "common/ai_strategy_plans"),
        (Self::Focus, "common/ai_focuses"),
    ];
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AiCoverage {
    pub files_attempted: usize,
    pub files_parsed: usize,
    pub non_utf8_files: usize,
    pub definitions: usize,
    pub unindexed_entries: usize,
    /// Occurrences beyond each name's first definition, not discarded.
    pub duplicate_definitions: usize,
    pub strategy_entries: usize,
    pub literal_strategy_values: usize,
    pub weight_terms: usize,
    pub literal_weight_terms: usize,
    pub preference_fields: usize,
    pub literal_preference_fields: usize,
    pub explicit_focus_references: usize,
    /// Definitions with each declaration present, including unsupported shapes.
    pub with_allowed: usize,
    pub with_enable: usize,
    pub with_abort: usize,
    pub with_enable_reverse: usize,
}

#[derive(Debug)]
pub struct AiDiagnostic {
    pub kind: AiKind,
    pub source: PathBuf,
    pub message: String,
}

#[derive(Debug)]
pub struct AiUnindexedEntry {
    pub kind: AiKind,
    pub source: PathBuf,
    pub raw: Entry,
}

#[derive(Debug, Default)]
struct FileCoverage {
    attempted: usize,
    parsed: usize,
    non_utf8: usize,
}

#[derive(Debug, Default)]
pub struct AiIndex {
    definitions: Vec<AiDefinition>,
    names: BTreeMap<AiKind, BTreeMap<String, Vec<usize>>>,
    files: BTreeMap<AiKind, FileCoverage>,
    pub unindexed: Vec<AiUnindexedEntry>,
    pub diagnostics: Vec<AiDiagnostic>,
}

impl AiIndex {
    /// Deterministic source order by directory and path, then script order.
    /// No duplicate-name resolution or mod load-order semantics are inferred.
    pub fn load_original(root: &Path) -> Self {
        let mut index = Self::default();
        for (kind, dir) in AiKind::DIRECTORIES {
            let mut paths = Vec::new();
            index.collect_files(kind, root, &root.join(dir), &mut paths);
            paths.sort();
            for path in paths {
                let source = path.strip_prefix(root).unwrap_or(&path);
                match fs::read(&path) {
                    Ok(bytes) => {
                        let decoded = String::from_utf8_lossy(&bytes);
                        if matches!(decoded, std::borrow::Cow::Owned(_)) {
                            index.files.entry(kind).or_default().non_utf8 += 1;
                            index.diagnostic(
                                kind,
                                source,
                                "non-UTF-8; invalid bytes decoded as U+FFFD",
                            );
                        }
                        let _ = index.add_text_impl(
                            kind,
                            source,
                            &decoded,
                            matches!(decoded, std::borrow::Cow::Borrowed(_)),
                        );
                    }
                    Err(error) => {
                        index.files.entry(kind).or_default().attempted += 1;
                        index.diagnostic(kind, source, error.to_string());
                    }
                }
            }
        }
        index
    }

    fn collect_files(&mut self, kind: AiKind, root: &Path, dir: &Path, paths: &mut Vec<PathBuf>) {
        let source = dir.strip_prefix(root).unwrap_or(dir);
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                self.diagnostic(kind, source, error.to_string());
                return;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.diagnostic(kind, source, error.to_string());
                    continue;
                }
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(ty) if ty.is_dir() => self.collect_files(kind, root, &path, paths),
                Ok(ty)
                    if ty.is_file()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt")) =>
                {
                    paths.push(path)
                }
                Ok(_) => {}
                Err(error) => self.diagnostic(
                    kind,
                    path.strip_prefix(root).unwrap_or(&path),
                    error.to_string(),
                ),
            }
        }
    }

    /// Add one source file. On a structural parsing error no definitions from
    /// that file are added; the original path and parser error are reported.
    pub fn add_text(&mut self, kind: AiKind, source: &Path, text: &str) -> Result<(), String> {
        self.add_text_impl(kind, source, text, true)
    }

    fn add_text_impl(
        &mut self,
        kind: AiKind,
        source: &Path,
        text: &str,
        source_exact_utf8: bool,
    ) -> Result<(), String> {
        self.files.entry(kind).or_default().attempted += 1;
        let entries = match script::parse(text) {
            Ok(entries) => entries,
            Err(error) => {
                self.diagnostic(kind, source, error.clone());
                return Err(error);
            }
        };
        self.files.entry(kind).or_default().parsed += 1;
        for (root_index, entry) in entries.into_iter().enumerate() {
            match entry {
                Entry::Assign {
                    key,
                    op,
                    value: Value::Block(raw),
                } if op == "=" && !key.starts_with('@') => {
                    self.names
                        .entry(kind)
                        .or_default()
                        .entry(key.clone())
                        .or_default()
                        .push(self.definitions.len());
                    self.definitions.push(AiDefinition {
                        kind,
                        id: key,
                        source: source.to_path_buf(),
                        root_index,
                        source_exact_utf8,
                        raw,
                    });
                }
                raw => self.unindexed.push(AiUnindexedEntry {
                    kind,
                    source: source.to_path_buf(),
                    raw,
                }),
            }
        }
        Ok(())
    }

    fn diagnostic(&mut self, kind: AiKind, source: &Path, message: impl Into<String>) {
        self.diagnostics.push(AiDiagnostic {
            kind,
            source: source.to_path_buf(),
            message: message.into(),
        });
    }

    pub fn definitions(&self) -> &[AiDefinition] {
        &self.definitions
    }

    pub fn find(&self, kind: AiKind, id: &str) -> impl Iterator<Item = &AiDefinition> {
        self.names
            .get(&kind)
            .and_then(|names| names.get(id))
            .into_iter()
            .flatten()
            .map(|&index| &self.definitions[index])
    }

    pub fn coverage(&self) -> BTreeMap<AiKind, AiCoverage> {
        const SECTIONS: [&str; 4] = ["focus_factors", "research", "ideas", "traits"];
        let mut report: BTreeMap<_, _> = AiKind::DIRECTORIES
            .into_iter()
            .map(|(kind, _)| {
                let mut count = AiCoverage::default();
                if let Some(files) = self.files.get(&kind) {
                    count.files_attempted = files.attempted;
                    count.files_parsed = files.parsed;
                    count.non_utf8_files = files.non_utf8;
                }
                if let Some(names) = self.names.get(&kind) {
                    count.duplicate_definitions = names.values().map(|ids| ids.len() - 1).sum();
                }
                (kind, count)
            })
            .collect();
        for def in &self.definitions {
            let count = report.get_mut(&def.kind).expect("all AI kinds initialized");
            count.definitions += 1;
            for entry in def.strategies() {
                count.strategy_entries += 1;
                count.literal_strategy_values += usize::from(entry.value_literal.is_some());
            }
            for entry in def.weights() {
                count.weight_terms += 1;
                count.literal_weight_terms += usize::from(entry.literal.is_some());
            }
            for section in SECTIONS {
                for entry in def.preferences(section) {
                    count.preference_fields += 1;
                    count.literal_preference_fields += usize::from(entry.literal.is_some());
                }
            }
            count.explicit_focus_references += def.explicit_focuses().count();
            count.with_allowed += usize::from(declarations(&def.raw, "allowed").next().is_some());
            count.with_enable += usize::from(declarations(&def.raw, "enable").next().is_some());
            count.with_abort += usize::from(declarations(&def.raw, "abort").next().is_some());
            count.with_enable_reverse +=
                usize::from(declarations(&def.raw, "enable_reverse").next().is_some());
        }
        for entry in &self.unindexed {
            report
                .get_mut(&entry.kind)
                .expect("all AI kinds initialized")
                .unindexed_entries += 1;
        }
        report
    }
}

#[derive(Debug)]
pub struct AiDefinition {
    pub kind: AiKind,
    pub id: String,
    /// Relative to the installation root for definitions from load_original.
    pub source: PathBuf,
    /// Zero-based original top-level AST entry, including unindexed entries.
    pub root_index: usize,
    /// False for a lossy-decoded source: exact literal projection is denied.
    pub source_exact_utf8: bool,
    /// Full original definition body, including unsupported data and repeated keys.
    pub raw: Vec<Entry>,
}

#[derive(Debug)]
pub struct AiStrategy<'a> {
    pub kind: Option<&'a str>,
    pub id: Option<&'a str>,
    pub value_literal: Option<f64>,
    pub raw: &'a Entry,
}

#[derive(Debug)]
pub struct AiField<'a> {
    pub field: &'a str,
    /// A finite number written literally using assignment; never a computed value.
    pub literal: Option<f64>,
    pub raw: &'a Entry,
}

/// Unsupported or absent weight is unknown; no partial term list is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiWeightError {
    NotPlan,
    LossySource,
    MissingWeight,
    DuplicateWeight { first: usize, duplicate: usize },
    UnsupportedShape { path: Vec<usize> },
    NonliteralFactor { path: Vec<usize> },
    TooManyTerms { weight_index: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiWeightFactor<'a> {
    /// Path relative to the original selected definition body.
    pub path: Vec<usize>,
    /// Exact parsed atom text (the AST does not preserve quote delimiters);
    /// value is its finite f64 projection.
    pub literal: &'a str,
    pub value: f64,
}

/// A strict extraction only; not a game-engine score or activated plan.
/// The factor product below is an explicit caller-requested arithmetic
/// projection, not proof of game weight interpretation or plan selection.
#[derive(Debug, Clone, PartialEq)]
pub struct AiLiteralWeight<'a> {
    pub source: &'a Path,
    pub id: &'a str,
    pub root_index: usize,
    pub weight_index: usize,
    pub factors: Vec<AiWeightFactor<'a>>,
}

impl AiLiteralWeight<'_> {
    /// Multiply extracted factors in source order, optionally. Rounds as f64;
    /// nonfinite or underflow-to-zero intermediate results are unknown (None).
    /// Never called by the source index or the plan gate evaluator.
    pub fn project_factor_product(&self) -> Option<f64> {
        if self.factors.is_empty() || self.factors.len() > MAX_LITERAL_WEIGHT_TERMS {
            return None;
        }
        let mut product = 1.0;
        for factor in &self.factors {
            if !factor.value.is_finite() || factor.value < 0.0 {
                return None;
            }
            let next = product * factor.value;
            if !next.is_finite() || (next == 0.0 && product != 0.0 && factor.value != 0.0) {
                return None;
            }
            product = next;
        }
        Some(product)
    }
}

const MAX_LITERAL_WEIGHT_TERMS: usize = 256;

fn literal_weight_factor<'a>(
    value: &'a Value,
    path: Vec<usize>,
) -> Result<AiWeightFactor<'a>, AiWeightError> {
    let error = || AiWeightError::NonliteralFactor { path: path.clone() };
    let Value::Atom(literal) = value else {
        return Err(error());
    };
    // Exact bounded unsigned decimal only; no exponent, constants, variable,
    // signed negative values, or dynamic evaluation.
    if literal.len() > 64
        || !literal.bytes().any(|c| c.is_ascii_digit())
        || literal.bytes().filter(|&c| c == b'.').count() > 1
        || !literal.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return Err(error());
    }
    let value = finite_number(literal).ok_or_else(error)?;
    if value == 0.0 && literal.bytes().any(|c| matches!(c, b'1'..=b'9')) {
        return Err(error());
    }
    Ok(AiWeightFactor {
        path,
        literal,
        value,
    })
}

/// A missing or unsupported declaration has unknown semantics. These errors
/// carry source-body paths; they never stand for a zero preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiPreferenceError {
    NotPlan,
    LossySource,
    MissingStrategy,
    MissingFocusFactor,
    InvalidFocusId,
    TooManyRows,
    UnsupportedShape {
        path: Vec<usize>,
    },
    UnsupportedStrategyType {
        path: Vec<usize>,
    },
    InvalidStrategyTarget {
        path: Vec<usize>,
    },
    InvalidLiteral {
        path: Vec<usize>,
    },
    AmbiguousFocusSection {
        first: usize,
        duplicate: usize,
    },
    AmbiguousFocusFactor {
        first: Vec<usize>,
        duplicate: Vec<usize>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiLiteralStrategy<'a> {
    pub strategy_type: &'a str,
    pub target_id: &'a str,
    /// Exact parsed atom; f64 value below is only numeric projection.
    pub value_literal: &'a str,
    pub value: f64,
    pub type_path: Vec<usize>,
    pub id_path: Vec<usize>,
    pub value_path: Vec<usize>,
}

#[derive(Debug)]
pub struct AiStrategyDeclaration<'a> {
    pub member_index: usize,
    pub raw: &'a Entry,
    /// Strict row only. Unsupported rows stay present with diagnostic.
    pub literal: Result<AiLiteralStrategy<'a>, AiPreferenceError>,
    /// First earlier literal row with this exact type and target, if any.
    /// Repeated rows remain separate; they are never resolved or combined.
    pub duplicate_of: Option<usize>,
}

#[derive(Debug)]
pub struct AiStrategyDeclarations<'a> {
    pub source: &'a Path,
    pub id: &'a str,
    pub root_index: usize,
    pub rows: Vec<AiStrategyDeclaration<'a>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiLiteralFocusFactor<'a> {
    pub source: &'a Path,
    pub id: &'a str,
    pub root_index: usize,
    pub focus_id: &'a str,
    /// Path relative to selected definition body, not a scheduling priority.
    pub path: Vec<usize>,
    pub literal: &'a str,
    pub value: f64,
}

const MAX_LITERAL_PREFERENCE_ROWS: usize = 1024;

fn preference_id(id: &str) -> bool {
    id.len() <= 128
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && plain_id(id)
        && !matches!(
            id,
            "ROOT" | "FROM" | "PREV" | "THIS" | "OWNER" | "CONTROLLER"
        )
}

fn preference_decimal(literal: &str, signed: bool) -> Option<f64> {
    let digits = if signed {
        literal.strip_prefix('-').unwrap_or(literal)
    } else {
        literal
    };
    if literal.len() > 64
        || !digits.bytes().any(|c| c.is_ascii_digit())
        || digits.bytes().filter(|&c| c == b'.').count() > 1
        || !digits.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return None;
    }
    let value = finite_number(literal)?;
    if value == 0.0 && digits.bytes().any(|c| matches!(c, b'1'..=b'9')) {
        return None;
    }
    Some(value)
}

fn named_preference(entry: &Entry, name: &str) -> bool {
    matches!(assignment(entry), Some((key, ..)) if key == name)
        || matches!(entry, Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) if key == name)
}

fn strict_strategy_row(
    entry: &Entry,
    index: usize,
) -> Result<AiLiteralStrategy<'_>, AiPreferenceError> {
    let shape = || AiPreferenceError::UnsupportedShape { path: vec![index] };
    let Some(("ai_strategy", "=", Value::Block(body))) = assignment(entry) else {
        return Err(shape());
    };
    if body.len() != 3 {
        return Err(shape());
    }
    let (mut ty, mut id, mut value) = (None, None, None);
    for (i, entry) in body.iter().enumerate() {
        let Some((key, "=", Value::Atom(atom))) = assignment(entry) else {
            return Err(AiPreferenceError::UnsupportedShape {
                path: vec![index, i],
            });
        };
        let slot = match key {
            "type" => &mut ty,
            "id" => &mut id,
            "value" => &mut value,
            _ => {
                return Err(AiPreferenceError::UnsupportedShape {
                    path: vec![index, i],
                });
            }
        };
        if slot.replace((i, atom.as_str())).is_some() {
            return Err(AiPreferenceError::UnsupportedShape {
                path: vec![index, i],
            });
        }
    }
    let (type_index, strategy_type) = ty.ok_or_else(shape)?;
    let (id_index, target_id) = id.ok_or_else(shape)?;
    let (value_index, value_literal) = value.ok_or_else(shape)?;
    // Installed common/ai_strategy/_documentation.md token list; restrict to
    // the nine ID-bearing strategy types actually found in stock plans.
    // These literal fields are observations only, not effects or unit rules.
    let country_target = match strategy_type {
        "alliance" | "antagonize" | "befriend" | "conquer" | "support" => true,
        "equipment_production_factor"
        | "equipment_production_min_factories"
        | "role_ratio"
        | "template_prio" => false,
        _ => {
            return Err(AiPreferenceError::UnsupportedStrategyType {
                path: vec![index, type_index],
            });
        }
    };
    if !(if country_target {
        valid_tag(target_id)
    } else {
        preference_id(target_id)
    }) {
        return Err(AiPreferenceError::InvalidStrategyTarget {
            path: vec![index, id_index],
        });
    }
    let value = preference_decimal(value_literal, true).ok_or_else(|| {
        AiPreferenceError::InvalidLiteral {
            path: vec![index, value_index],
        }
    })?;
    Ok(AiLiteralStrategy {
        strategy_type,
        target_id,
        value_literal,
        value,
        type_path: vec![index, type_index],
        id_path: vec![index, id_index],
        value_path: vec![index, value_index],
    })
}

impl AiDefinition {
    fn require_literal_plan(&self) -> Result<(), AiPreferenceError> {
        if self.kind != AiKind::Plan {
            return Err(AiPreferenceError::NotPlan);
        }
        if !self.source_exact_utf8 {
            return Err(AiPreferenceError::LossySource);
        }
        Ok(())
    }

    /// Exact source-order documented declaration rows in a caller-selected
    /// plan. No activation, strategy application, merging or AI selection.
    pub fn literal_strategy_rows(&self) -> Result<AiStrategyDeclarations<'_>, AiPreferenceError> {
        self.require_literal_plan()?;
        let mut rows = Vec::new();
        let mut seen = BTreeMap::new();
        for (member_index, raw) in self
            .raw
            .iter()
            .enumerate()
            .filter(|(_, entry)| named_preference(entry, "ai_strategy"))
        {
            if rows.len() >= MAX_LITERAL_PREFERENCE_ROWS {
                return Err(AiPreferenceError::TooManyRows);
            }
            let literal = strict_strategy_row(raw, member_index);
            let duplicate_of = literal.as_ref().ok().and_then(|row| {
                let key = (row.strategy_type, row.target_id);
                let earlier = seen.get(&key).copied();
                seen.entry(key).or_insert(member_index);
                earlier
            });
            rows.push(AiStrategyDeclaration {
                member_index,
                raw,
                literal,
                duplicate_of,
            });
        }
        if rows.is_empty() {
            return Err(AiPreferenceError::MissingStrategy);
        }
        Ok(AiStrategyDeclarations {
            source: &self.source,
            id: &self.id,
            root_index: self.root_index,
            rows,
        })
    }

    /// Query one explicitly named focus-factor row. All duplicate sections
    /// and duplicate selected IDs are ambiguous, even for equal numbers.
    /// The returned literal is not multiplied by weight or other plans.
    pub fn literal_focus_factor(
        &self,
        requested: &str,
    ) -> Result<AiLiteralFocusFactor<'_>, AiPreferenceError> {
        self.require_literal_plan()?;
        if !preference_id(requested) {
            return Err(AiPreferenceError::InvalidFocusId);
        }
        let mut sections = self
            .raw
            .iter()
            .enumerate()
            .filter(|(_, entry)| named_preference(entry, "focus_factors"));
        let (section, raw) = sections
            .next()
            .ok_or(AiPreferenceError::MissingFocusFactor)?;
        if let Some((duplicate, _)) = sections.next() {
            return Err(AiPreferenceError::AmbiguousFocusSection {
                first: section,
                duplicate,
            });
        }
        let Some(("focus_factors", "=", Value::Block(body))) = assignment(raw) else {
            return Err(AiPreferenceError::UnsupportedShape {
                path: vec![section],
            });
        };
        if body.len() > MAX_LITERAL_PREFERENCE_ROWS {
            return Err(AiPreferenceError::TooManyRows);
        }
        // Find all exact occurrences first; never let an earlier malformed
        // value hide an additional declaration of the same focus.
        let mut found = body
            .iter()
            .enumerate()
            .filter(|(_, entry)| named_preference(entry, requested));
        let (item, row) = found.next().ok_or(AiPreferenceError::MissingFocusFactor)?;
        if let Some((duplicate, _)) = found.next() {
            return Err(AiPreferenceError::AmbiguousFocusFactor {
                first: vec![section, item],
                duplicate: vec![section, duplicate],
            });
        }
        // Dynamic names or malformed rows in the section can obscure lookup.
        // Nonselected literal keys with dynamic values are never evaluated.
        for (i, entry) in body.iter().enumerate() {
            if !matches!(assignment(entry),Some((key,_,_)) if preference_id(key)) {
                return Err(AiPreferenceError::UnsupportedShape {
                    path: vec![section, i],
                });
            }
        }
        let path = vec![section, item];
        let Some((focus_id, "=", Value::Atom(literal))) = assignment(row) else {
            return Err(AiPreferenceError::UnsupportedShape { path });
        };
        let value = preference_decimal(literal, false)
            .ok_or_else(|| AiPreferenceError::InvalidLiteral { path: path.clone() })?;
        Ok(AiLiteralFocusFactor {
            source: &self.source,
            id: &self.id,
            root_index: self.root_index,
            focus_id,
            path,
            literal,
            value,
        })
    }

    /// Extract one exact Plan weight={factor=... modifier={factor=...} ...}.
    /// Conditional modifiers, base alias, other operations and malformed
    /// declarations remain unknown, including when a condition appears false
    /// or base factor is zero. No gate evaluation, RNG or strategy selection.
    pub fn literal_weight_terms(&self) -> Result<AiLiteralWeight<'_>, AiWeightError> {
        if self.kind != AiKind::Plan {
            return Err(AiWeightError::NotPlan);
        }
        if !self.source_exact_utf8 {
            return Err(AiWeightError::LossySource);
        }
        let mut found = self.raw.iter().enumerate().filter(|(_, entry)| {
            matches!(assignment(entry), Some(("weight", ..)))
                || matches!(entry, Entry::Bare(Value::Atom(name) | Value::Tagged(name, _)) if name == "weight")
        });
        let (weight_index, first) = found.next().ok_or(AiWeightError::MissingWeight)?;
        if let Some((duplicate, _)) = found.next() {
            return Err(AiWeightError::DuplicateWeight {
                first: weight_index,
                duplicate,
            });
        }
        let Some(("weight", "=", Value::Block(body))) = assignment(first) else {
            return Err(AiWeightError::UnsupportedShape {
                path: vec![weight_index],
            });
        };
        if body.len() > MAX_LITERAL_WEIGHT_TERMS {
            return Err(AiWeightError::TooManyTerms { weight_index });
        }
        let Some((first, modifiers)) = body.split_first() else {
            return Err(AiWeightError::UnsupportedShape {
                path: vec![weight_index],
            });
        };
        let Some(("factor", "=", value)) = assignment(first) else {
            return Err(AiWeightError::UnsupportedShape {
                path: vec![weight_index, 0],
            });
        };
        let mut factors = vec![literal_weight_factor(value, vec![weight_index, 0])?];
        for (index, modifier) in modifiers.iter().enumerate() {
            let path = vec![weight_index, index + 1];
            let Some(("modifier", "=", Value::Block(modifier))) = assignment(modifier) else {
                return Err(AiWeightError::UnsupportedShape { path });
            };
            let [factor] = modifier.as_slice() else {
                return Err(AiWeightError::UnsupportedShape { path });
            };
            let Some(("factor", "=", value)) = assignment(factor) else {
                return Err(AiWeightError::UnsupportedShape { path });
            };
            let mut path = path;
            path.push(0);
            factors.push(literal_weight_factor(value, path)?);
        }
        Ok(AiLiteralWeight {
            source: &self.source,
            id: &self.id,
            root_index: self.root_index,
            weight_index,
            factors,
        })
    }

    pub fn name(&self) -> Option<&str> {
        unique_atom(&self.raw, "name")
    }

    pub fn description(&self) -> Option<&str> {
        unique_atom(&self.raw, "desc")
    }

    pub fn abort_when_not_enabled(&self) -> Option<bool> {
        literal_bool(unique_atom(&self.raw, "abort_when_not_enabled")?)
    }

    /// Direct strategy assignments only; nested/reversed data remains in raw.
    pub fn strategies(&self) -> impl Iterator<Item = AiStrategy<'_>> {
        self.raw.iter().filter_map(|raw| {
            let (field, op, value) = assignment(raw)?;
            if field != "ai_strategy" {
                return None;
            }
            let block = match (op, value) {
                ("=", Value::Block(block)) => block.as_slice(),
                _ => &[],
            };
            Some(AiStrategy {
                kind: unique_atom(block, "type"),
                id: unique_atom(block, "id"),
                value_literal: unique_atom(block, "value").and_then(finite_number),
                raw,
            })
        })
    }

    /// Expose direct weight fields, keeping modifiers and dynamic values as raw
    /// entries. A literal base factor is not the final effective plan weight.
    pub fn weights(&self) -> impl Iterator<Item = AiField<'_>> {
        self.raw.iter().flat_map(|entry| {
            let mut body = &[][..];
            let mut scalar = None.into_iter();
            if let Some(("weight", op, value)) = assignment(entry) {
                match (op, value) {
                    ("=", Value::Block(fields)) => body = fields,
                    _ => scalar = field(entry).into_iter(),
                }
            }
            scalar.chain(body.iter().filter_map(field))
        })
    }

    /// Expose fields of direct named sections such as research/focus_factors.
    /// Unknown conditional subtrees remain available in the raw entry.
    pub fn preferences<'a>(&'a self, section: &'a str) -> impl Iterator<Item = AiField<'a>> {
        assigned_blocks(&self.raw, section)
            .flatten()
            .filter_map(field)
    }

    /// Bare source IDs only; not a prediction of focus scheduling or selection.
    pub fn explicit_focuses(&self) -> impl Iterator<Item = &str> {
        assigned_blocks(&self.raw, "ai_national_focuses")
            .flatten()
            .filter_map(|entry| match entry {
                Entry::Bare(Value::Atom(id)) if !id.starts_with('@') => Some(id.as_str()),
                _ => None,
            })
    }

    /// Each gate is only a truth query on the written block. None means it
    /// was absent, not a guessed game-engine default. Multiple declarations,
    /// unsupported shapes and missing facts are Unknown.
    pub fn gates(&self, facts: &AiGateFacts) -> AiGateStatus {
        AiGateStatus {
            allowed: gate(&self.raw, "allowed", facts),
            enable: gate(&self.raw, "enable", facts),
            abort: gate(&self.raw, "abort", facts),
            enable_reverse: gate(&self.raw, "enable_reverse", facts),
        }
    }
}

#[derive(Debug, Default)]
pub struct AiGateFacts {
    pub triggers: TriggerFacts,
    /// Original tag, not the current tag. Used only in explicit country scope.
    pub original_tag: Option<String>,
    /// Global historical-focus setting from the calling code.
    pub historical_focus: Option<bool>,
    /// Explicit game-rule options; an absent rule is unknown.
    pub game_rules: BTreeMap<String, String>,
    /// Current country facts, never inferred from country or faction names.
    pub at_war: Option<bool>,
    pub in_faction: Option<bool>,
    pub is_major: Option<bool>,
    /// Explicit completion state of each named focus in the current country.
    pub completed_focuses: BTreeMap<String, bool>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AiGateStatus {
    pub allowed: Option<Truth>,
    pub enable: Option<Truth>,
    pub abort: Option<Truth>,
    pub enable_reverse: Option<Truth>,
}

fn assignment(entry: &Entry) -> Option<(&str, &str, &Value)> {
    match entry {
        Entry::Assign { key, op, value } => Some((key, op, value)),
        _ => None,
    }
}

fn declarations<'a>(
    entries: &'a [Entry],
    name: &'a str,
) -> impl Iterator<Item = (&'a str, &'a Value)> {
    entries
        .iter()
        .filter_map(assignment)
        .filter_map(move |(key, op, value)| (key == name).then_some((op, value)))
}

fn assigned_blocks<'a>(entries: &'a [Entry], name: &'a str) -> impl Iterator<Item = &'a [Entry]> {
    declarations(entries, name).filter_map(|x| match x {
        ("=", Value::Block(body)) => Some(body.as_slice()),
        _ => None,
    })
}

fn unique_atom<'a>(entries: &'a [Entry], name: &'a str) -> Option<&'a str> {
    let mut found = declarations(entries, name);
    match (found.next(), found.next()) {
        (Some(("=", Value::Atom(atom))), None) => Some(atom),
        _ => None,
    }
}

fn finite_number(input: &str) -> Option<f64> {
    input.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn literal_bool(input: &str) -> Option<bool> {
    match input {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn field(entry: &Entry) -> Option<AiField<'_>> {
    let (field, op, value) = assignment(entry)?;
    let literal = match (op, value) {
        ("=", Value::Atom(atom)) => finite_number(atom),
        _ => None,
    };
    Some(AiField {
        field,
        literal,
        raw: entry,
    })
}

fn gate(entries: &[Entry], name: &str, facts: &AiGateFacts) -> Option<Truth> {
    let mut found = declarations(entries, name);
    let first = found.next()?;
    match (first, found.next()) {
        (("=", Value::Block(body)), None) => Some(eval_block(body, facts, true, 0)),
        _ => Some(Truth::Unknown),
    }
}

fn eval_block(entries: &[Entry], facts: &AiGateFacts, all: bool, depth: usize) -> Truth {
    let mut result = if all { Truth::True } else { Truth::False };
    for entry in entries {
        let item = eval_entry(entry, facts, depth);
        result = if all {
            result.and(item)
        } else {
            result.or(item)
        };
        if (all && result == Truth::False) || (!all && result == Truth::True) {
            break;
        }
    }
    result
}

fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn bool_test(actual: Option<bool>, expected: &str) -> Truth {
    match (actual, literal_bool(expected)) {
        (Some(actual), Some(expected)) => Truth::from(actual == expected),
        _ => Truth::Unknown,
    }
}

fn valid_tag(s: &str) -> bool {
    s.len() == 3
        && s.bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn eval_entry(entry: &Entry, facts: &AiGateFacts, depth: usize) -> Truth {
    if depth >= 256 {
        return Truth::Unknown;
    }
    match assignment(entry) {
        Some(("AND" | "and", "=", Value::Block(body))) => eval_block(body, facts, true, depth + 1),
        Some(("OR" | "or", "=", Value::Block(body))) => eval_block(body, facts, false, depth + 1),
        Some(("NOT" | "not", "=", Value::Block(body))) => {
            eval_block(body, facts, false, depth + 1).negate()
        }
        Some(("original_tag", "=", Value::Atom(expected)))
            if facts.triggers.scope == Scope::Country && valid_tag(expected) =>
        {
            facts
                .original_tag
                .as_deref()
                .filter(|actual| valid_tag(actual))
                .map(|actual| Truth::from(actual == expected))
                .unwrap_or(Truth::Unknown)
        }
        Some(("is_historical_focus_on", "=", Value::Atom(expected))) => {
            bool_test(facts.historical_focus, expected)
        }
        Some((key @ ("has_war" | "is_in_faction" | "is_major"), "=", Value::Atom(expected)))
            if facts.triggers.scope == Scope::Country =>
        {
            let actual = match key {
                "has_war" => facts.at_war,
                "is_in_faction" => facts.in_faction,
                "is_major" => facts.is_major,
                _ => None,
            };
            bool_test(actual, expected)
        }
        Some(("has_completed_focus", "=", Value::Atom(id)))
            if facts.triggers.scope == Scope::Country && plain_id(id) =>
        {
            facts
                .completed_focuses
                .get(id)
                .copied()
                .map(Truth::from)
                .unwrap_or(Truth::Unknown)
        }
        Some(("has_game_rule", "=", Value::Block(body))) if body.len() == 2 => {
            match (unique_atom(body, "rule"), unique_atom(body, "option")) {
                (Some(rule), Some(option)) if plain_id(rule) && plain_id(option) => facts
                    .game_rules
                    .get(rule)
                    .map(|actual| Truth::from(actual == option))
                    .unwrap_or(Truth::Unknown),
                _ => Truth::Unknown,
            }
        }
        _ => triggers::evaluate_entry(entry, &facts.triggers),
    }
}
