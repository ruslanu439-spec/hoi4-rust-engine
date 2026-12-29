//! Original unit and order-of-battle declarations. Never selects a DLC or executes effects.
//! Each declaration is indexed into the complete original-file AST; repeated keys and
//! unimplemented fields remain accessible. History OOB files are alternatives, not a
//! single active order of battle (set_oob/set_air_oob/set_naval_oob select them in game).
use crate::script::{Entry, Value, parse};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeclarationKind {
    DivisionTemplate,
    ColonialTemplate,
    Division,
    Fleet,
    TaskForce,
    Ship,
    AirBase,
    AirEquipment,
    SubUnitDefinition,
    InstantEffect,
}
#[derive(Debug, PartialEq, Eq)]
pub struct TemplateSlot {
    pub token: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Declaration {
    pub kind: DeclarationKind,
    /// Original assignment key; meaningful for subunit and air-equipment types too.
    pub key: String,
    pub name: Option<String>,
    pub template_name: Option<String>,
    pub definition: Option<String>,
    pub location: Option<u32>,
    pub naval_base: Option<u32>,
    pub owner: Option<String>,
    pub subject: Option<String>,
    pub amount: Option<u32>,
    /// The record occurs syntactically inside if/else_if/else, not evaluated.
    pub conditional: bool,
    /// Indices from root to the declaration's assignment; never sorts repeated keys.
    pub path: Vec<usize>,
    pub regiments: Vec<TemplateSlot>,
    pub support: Vec<TemplateSlot>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct UnitFile {
    pub source: PathBuf,
    pub raw: Vec<Entry>,
    pub declarations: Vec<Declaration>,
}
impl UnitFile {
    pub fn entry_at(&self, path: &[usize]) -> Option<&Entry> {
        let (&first, rest) = path.split_first()?;
        let mut current = self.raw.get(first)?;
        for &idx in rest {
            current = entry_body(current)?.get(idx)?;
        }
        Some(current)
    }
    pub fn count(&self, kind: DeclarationKind) -> usize {
        self.declarations.iter().filter(|d| d.kind == kind).count()
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct UnitDiagnostic {
    pub source: PathBuf,
    pub error: String,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UnitsDataset {
    pub history_attempted: usize,
    pub definitions_attempted: usize,
    /// Original OOB token (filename minus .txt) -> file, with all variants intact.
    pub history: BTreeMap<String, UnitFile>,
    /// Files beneath common/units, restricted to the top-level sub_units definitions.
    pub definition_files: BTreeMap<String, UnitFile>,
    pub diagnostics: Vec<UnitDiagnostic>,
}
impl UnitsDataset {
    /// Serial reference; no implicit worker pool.
    pub fn load(root: &Path) -> Result<Self, String> {
        Self::load_with_workers(root, 1)
    }

    /// Explicit bounded parallel loading of independent original text sources.
    /// Discovery and merging remain serial and source-ordered. Results assume
    /// the same stable source directory contents as serial loading.
    pub fn load_with_workers(root: &Path, workers: usize) -> Result<Self, String> {
        if !(1..=8).contains(&workers) {
            return Err("unit load workers must be between 1 and 8".into());
        }
        let history_dir = root.join("history/units");
        let common_dir = root.join("common/units");
        let mut result = Self::default();
        for (dir, definitions) in [(&history_dir, false), (&common_dir, true)] {
            let mut paths = Vec::new();
            // HOI4 1.20.2.1 OOBs and sub_units declarations are top-level .txt files.
            // Other common/units subdirectories are different systems, not sub_units.
            for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
                let p = entry.path();
                if entry
                    .file_type()
                    .map_err(|e| format!("{}: {e}", p.display()))?
                    .is_file()
                    && p.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt"))
                {
                    paths.push(p);
                }
            }
            paths.sort();
            if workers == 1 || paths.len() <= 1 {
                for p in paths {
                    let parsed = Self::parse_source(&p, definitions);
                    result.merge_source(p, definitions, parsed);
                }
            } else {
                // Each worker owns a contiguous range of the sorted list.
                // Join and merge in that same order, never completion order.
                let chunk_size = paths.len().div_ceil(workers);
                let parsed = std::thread::scope(|scope| -> Result<_, String> {
                    let mut handles = Vec::new();
                    for chunk in paths.chunks(chunk_size) {
                        handles.push(
                            std::thread::Builder::new()
                                .spawn_scoped(scope, move || {
                                    chunk
                                        .iter()
                                        .map(|p| Self::parse_source(p, definitions))
                                        .collect::<Vec<_>>()
                                })
                                .map_err(|e| format!("unit load worker: {e}"))?,
                        );
                    }
                    let mut parsed = Vec::with_capacity(paths.len());
                    for handle in handles {
                        parsed.extend(
                            handle
                                .join()
                                .map_err(|_| "unit load worker panicked".to_string())?,
                        );
                    }
                    Ok(parsed)
                })?;
                for (p, parsed) in paths.into_iter().zip(parsed) {
                    result.merge_source(p, definitions, parsed);
                }
            }
        }
        Ok(result)
    }

    fn parse_source(p: &Path, definitions: bool) -> Result<UnitFile, String> {
        fs::read_to_string(p)
            .map_err(|e| format!("read/UTF-8 error: {e}"))
            .and_then(|text| {
                if definitions {
                    parse_definitions_file(p.to_owned(), &text)
                } else {
                    parse_history_file(p.to_owned(), &text)
                }
            })
    }

    fn merge_source(&mut self, p: PathBuf, definitions: bool, parsed: Result<UnitFile, String>) {
        if definitions {
            self.definitions_attempted += 1;
        } else {
            self.history_attempted += 1;
        }
        let Some(key) = p.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            self.diagnostics.push(UnitDiagnostic {
                source: p,
                error: "invalid UTF-8 file name".into(),
            });
            return;
        };
        match parsed {
            Ok(file) => {
                let target = if definitions {
                    &mut self.definition_files
                } else {
                    &mut self.history
                };
                if target.contains_key(&key) {
                    self.diagnostics.push(UnitDiagnostic {
                        source: p,
                        error: format!("duplicate file token {key}"),
                    });
                } else {
                    target.insert(key, file);
                }
            }
            Err(error) => self.diagnostics.push(UnitDiagnostic { source: p, error }),
        }
    }

    pub fn get_oob(&self, key: &str) -> Option<&UnitFile> {
        self.history.get(key)
    }
    /// Returns every matching original definition, retaining duplicates for inspection.
    pub fn find_subunit<'a>(&'a self, key: &str) -> Vec<(&'a UnitFile, &'a Declaration)> {
        self.definition_files
            .values()
            .flat_map(|f| {
                f.declarations
                    .iter()
                    .filter(|d| d.kind == DeclarationKind::SubUnitDefinition && d.key == key)
                    .map(move |d| (f, d))
            })
            .collect()
    }
    pub fn history_count(&self, kind: DeclarationKind) -> usize {
        self.history.values().map(|f| f.count(kind)).sum()
    }
    pub fn definitions_count(&self) -> usize {
        self.definition_files
            .values()
            .map(|f| f.count(DeclarationKind::SubUnitDefinition))
            .sum()
    }
}

fn entry_body(e: &Entry) -> Option<&[Entry]> {
    let v = match e {
        Entry::Assign { value, .. } | Entry::Bare(value) => value,
    };
    match v {
        Value::Block(b) | Value::Tagged(_, b) => Some(b),
        _ => None,
    }
}
fn assignment_block(e: &Entry) -> Option<(&str, &[Entry])> {
    match e {
        Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        } if op == "=" => Some((key, body)),
        _ => None,
    }
}
/// A scalar projection omits ambiguous repeated assignments; the original AST retains all.
fn unique_atom<'a>(entries: &'a [Entry], wanted: &str) -> Option<&'a str> {
    let mut found = None;
    for e in entries {
        if let Entry::Assign { key, op, value } = e {
            if key == wanted && op == "=" {
                if found.is_some() {
                    return None;
                }
                let Value::Atom(a) = value else { return None };
                found = Some(a.as_str());
            }
        }
    }
    found
}
fn has_assignment(body: &[Entry], wanted: &str) -> bool {
    body.iter()
        .any(|e| matches!(e,Entry::Assign{key,op,..} if key==wanted&&op=="="))
}
fn template_slots(body: &[Entry], name: &str) -> Vec<TemplateSlot> {
    let mut slots = Vec::new();
    for e in body {
        if let Some((key, entries)) = assignment_block(e) {
            if key == name {
                for e in entries {
                    if let Some((token, b)) = assignment_block(e) {
                        slots.push(TemplateSlot {
                            token: token.to_owned(),
                            x: unique_atom(b, "x").and_then(|v| v.parse().ok()),
                            y: unique_atom(b, "y").and_then(|v| v.parse().ok()),
                        });
                    }
                }
            }
        }
    }
    slots
}
fn declaration(
    kind: DeclarationKind,
    key: &str,
    b: &[Entry],
    path: &[usize],
    conditional: bool,
    air_base: Option<u32>,
) -> Declaration {
    let template = kind == DeclarationKind::DivisionTemplate;
    let name = unique_atom(b, "name")
        .or_else(|| {
            if kind == DeclarationKind::Division {
                unique_atom(b, "division_name")
            } else {
                None
            }
        })
        .map(str::to_owned);
    Declaration {
        kind,
        key: key.to_owned(),
        name,
        template_name: unique_atom(b, "division_template").map(str::to_owned),
        definition: unique_atom(b, "definition").map(str::to_owned),
        location: air_base.or_else(|| unique_atom(b, "location").and_then(|v| v.parse().ok())),
        naval_base: unique_atom(b, "naval_base").and_then(|v| v.parse().ok()),
        owner: unique_atom(b, "owner").map(str::to_owned),
        subject: unique_atom(b, "subject").map(str::to_owned),
        amount: unique_atom(b, "amount").and_then(|v| v.parse().ok()),
        conditional,
        path: path.to_vec(),
        regiments: if template {
            template_slots(b, "regiments")
        } else {
            vec![]
        },
        support: if template {
            template_slots(b, "support")
        } else {
            vec![]
        },
    }
}
#[derive(Clone, Copy)]
enum Context {
    Root,
    Units,
    Fleet,
    TaskForce,
    Colonial,
    AirWings,
    AirBase(u32),
    DefinitionRoot,
    SubUnits,
}
fn walk(
    entries: &[Entry],
    context: Context,
    parent: &mut Vec<usize>,
    conditional: bool,
    out: &mut Vec<Declaration>,
) {
    use Context::*;
    use DeclarationKind as K;
    for (i, e) in entries.iter().enumerate() {
        let Some((key, b)) = assignment_block(e) else {
            continue;
        };
        parent.push(i);
        if matches!(key.to_ascii_lowercase().as_str(), "if" | "else_if" | "else") {
            // Recursing only within these known declaration contexts. limit and
            // arbitrary effect blocks are never interpreted as unit declarations.
            walk(b, context, parent, true, out);
            parent.pop();
            continue;
        }
        let mut nested = None;
        let mut kind = None;
        let mut air_base = None;
        match (context, key) {
            (Root, "division_template") | (Colonial, "division_template") => {
                kind = Some(K::DivisionTemplate)
            }
            (Root, "create_colonial_division_template") => {
                kind = Some(K::ColonialTemplate);
                nested = Some(Colonial);
            }
            (Root, "units") => nested = Some(Units),
            (Root, "air_wings") | (Units, "air_wings") => nested = Some(AirWings),
            (Root, "instant_effect") => kind = Some(K::InstantEffect),
            (Units, "division") => kind = Some(K::Division),
            (Units, "fleet") => {
                kind = Some(K::Fleet);
                nested = Some(Fleet);
            }
            (Fleet, "task_force") | (Units, "task_force") => {
                kind = Some(K::TaskForce);
                nested = Some(TaskForce);
            }
            (TaskForce, "ship") | (Fleet, "ship") | (Units, "ship") => kind = Some(K::Ship),
            (AirWings, _) => {
                if let Ok(state) = key.parse::<u32>() {
                    kind = Some(K::AirBase);
                    air_base = Some(state);
                    nested = Some(AirBase(state));
                }
            }
            (AirBase(state), _) => {
                if key != "ace"
                    && (has_assignment(b, "amount")
                        || has_assignment(b, "owner")
                        || has_assignment(b, "version_name"))
                {
                    kind = Some(K::AirEquipment);
                    air_base = Some(state);
                }
            }
            (DefinitionRoot, "sub_units") => nested = Some(SubUnits),
            (SubUnits, _) => kind = Some(K::SubUnitDefinition),
            _ => {}
        }
        if let Some(k) = kind {
            out.push(declaration(k, key, b, parent, conditional, air_base));
        }
        if let Some(c) = nested {
            walk(b, c, parent, conditional, out);
        }
        parent.pop();
    }
}
fn parse_unit_file(source: PathBuf, text: &str, context: Context) -> Result<UnitFile, String> {
    let raw = parse(text)?;
    let mut declarations = Vec::new();
    walk(&raw, context, &mut Vec::new(), false, &mut declarations);
    Ok(UnitFile {
        source,
        raw,
        declarations,
    })
}
pub fn parse_history_file(source: PathBuf, text: &str) -> Result<UnitFile, String> {
    parse_unit_file(source, text, Context::Root)
}
pub fn parse_definitions_file(source: PathBuf, text: &str) -> Result<UnitFile, String> {
    parse_unit_file(source, text, Context::DefinitionRoot)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinct_repeated_declarations_and_raw_paths() {
        let f=parse_history_file("synthetic.txt".into(),"division_template={name=Foo regiments={infantry={x=0 y=1} infantry={x=1 y=1}} support={engineer={x=0 y=0}}} units={division={name=One location=1 division_template=Foo} division={division_name={name_order=2} division_template=Foo location=2} fleet={name=Navy naval_base=3 task_force={location=4 ship={name=Boat definition=destroyer}}}} air_wings={7={fighter={owner=ABC amount=42} fighter={owner=ABC amount=18} name=Wing}} instant_effect={set_variable={x=1}}").unwrap();
        assert_eq!(f.count(DeclarationKind::DivisionTemplate), 1);
        assert_eq!(f.count(DeclarationKind::Division), 2);
        assert_eq!(f.count(DeclarationKind::Ship), 1);
        assert_eq!(f.count(DeclarationKind::AirEquipment), 2);
        assert_eq!(f.count(DeclarationKind::AirBase), 1);
        assert_eq!(f.count(DeclarationKind::InstantEffect), 1);
        let template = &f.declarations[0];
        assert_eq!(template.name.as_deref(), Some("Foo"));
        assert_eq!(template.regiments.len(), 2);
        assert_eq!(template.regiments[1].x, Some(1));
        assert_eq!(template.support.len(), 1);
        let wings: Vec<_> = f
            .declarations
            .iter()
            .filter(|d| d.kind == DeclarationKind::AirEquipment)
            .collect();
        assert_eq!(wings[0].amount, Some(42));
        assert_eq!(wings[1].amount, Some(18));
        assert_eq!(wings[0].location, Some(7));
        assert_ne!(wings[0].path, wings[1].path);
        for d in &f.declarations {
            assert!(matches!(f.entry_at(&d.path), Some(Entry::Assign { .. })));
        }
    }
    #[test]
    fn retains_conditional_and_colonial_templates_without_guessing_dlc() {
        let f=parse_history_file("x.txt".into(),"if={limit={has_dlc=DLC} units={division={division_template=Foo location=1}}} create_colonial_division_template={subject=ABC division_template={name=Foo regiments={infantry={x=0 y=0}}}} instant_effect={create_unit={division={name=DoNotCount}}}").unwrap();
        let division = f
            .declarations
            .iter()
            .find(|d| d.kind == DeclarationKind::Division)
            .unwrap();
        assert!(division.conditional);
        assert_eq!(f.count(DeclarationKind::Division), 1);
        assert_eq!(f.count(DeclarationKind::ColonialTemplate), 1);
        assert_eq!(f.count(DeclarationKind::DivisionTemplate), 1);
        assert_eq!(f.count(DeclarationKind::InstantEffect), 1);
    }
    #[test]
    fn subunit_definitions_preserve_unknown_stats_and_repeated_keys() {
        let f=parse_definitions_file("common.txt".into(),"sub_units={ infantry={type={infantry} manpower=1000 need={infantry_equipment=100} unknown_stat=x} infantry={type={reserve} manpower=500}} ").unwrap();
        assert_eq!(f.count(DeclarationKind::SubUnitDefinition), 2);
        assert_eq!(f.declarations[0].key, "infantry");
        assert_ne!(f.declarations[0].path, f.declarations[1].path);
        assert!(matches!(
            f.entry_at(&f.declarations[0].path),
            Some(Entry::Assign {
                value: Value::Block(_),
                ..
            })
        ));
    }
    #[test]
    fn malformed_file_returns_diagnostic() {
        assert!(parse_history_file("bad.txt".into(), "units={division={location=1}").is_err());
    }
}

/// A direct country-history command, kept distinct from the other commands.
/// Selection of a command is the caller's responsibility; no precedence, DLC,
/// or conditional execution is inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OobCommand {
    Oob,
    SetOob,
    SetAirOob,
    SetNavalOob,
}

impl OobCommand {
    pub const ALL: [Self; 4] = [Self::Oob, Self::SetOob, Self::SetAirOob, Self::SetNavalOob];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Oob => "oob",
            Self::SetOob => "set_oob",
            Self::SetAirOob => "set_air_oob",
            Self::SetNavalOob => "set_naval_oob",
        }
    }
}

/// Results distinguish a missing history observation, a wrong caller-selected
/// token, an absent source, and a source whose loader diagnostics prevent a
/// unique clean resolution. Neither absence nor rejection means zero units.
#[derive(Debug, PartialEq, Eq)]
pub enum OobResolution<'a> {
    InvalidCountryTag,
    MissingCountry,
    CountryHistoryUnresolved {
        indexed_snapshot: bool,
        errors: Vec<&'a str>,
    },
    NoExplicitFact {
        /// All unresolved commands in the history snapshot, including direct
        /// and conditional commands. None is executed to recover a token.
        deferred: &'a BTreeMap<String, usize>,
    },
    KeyMismatch {
        explicit_key: &'a str,
    },
    InvalidKey {
        explicit_key: &'a str,
    },
    MissingFile {
        explicit_key: &'a str,
    },
    UnresolvedFile {
        explicit_key: &'a str,
        indexed_file: bool,
        diagnostics: Vec<&'a UnitDiagnostic>,
    },
    InconsistentFileIndex {
        explicit_key: &'a str,
    },
    Projected(OobProjection<'a>),
}

/// Projection of one explicit scalar history observation into source-linked
/// declaration records. Unconditional means syntactically outside recognized
/// conditional blocks, not proven spawned or owned. Colonial/subject scopes,
/// nested hierarchy and repeated declarations remain visible through raw paths.
/// Unknown field values and effects are never inferred.
#[derive(Debug, PartialEq, Eq)]
pub struct OobProjection<'a> {
    pub country_tag: &'a str,
    pub command: OobCommand,
    pub key: &'a str,
    pub file: &'a UnitFile,
    pub country_deferred: &'a BTreeMap<String, usize>,
    explicit: BTreeMap<DeclarationKind, Vec<&'a Declaration>>,
    conditional: BTreeMap<DeclarationKind, Vec<&'a Declaration>>,
    /// Arbitrary instant-effect blocks are retained separately, never run.
    pub deferred_effects: Vec<&'a Declaration>,
}

impl<'a> OobProjection<'a> {
    pub fn explicit_records(&self, kind: DeclarationKind) -> &[&'a Declaration] {
        self.explicit.get(&kind).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn conditional_records(&self, kind: DeclarationKind) -> &[&'a Declaration] {
        self.conditional
            .get(&kind)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn valid_oob_key(key: &str) -> bool {
    !key.trim().is_empty()
        && key != "."
        && key != ".."
        && !key
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

impl UnitsDataset {
    /// Resolve exactly the caller-chosen command and token in a caller-selected
    /// country's already-dated history. The country tag is an exact dataset key;
    /// the OOB token is an exact source-file stem, not a path, and need not have
    /// the country's prefix. Different commands and cross-tag files are not
    /// merged or treated as ownership evidence. The snapshot stores the last
    /// supported scalar per key; earlier or deferred history is not reconstructed.
    pub fn project_country_oob<'a>(
        &'a self,
        countries: &'a crate::country::CountryDataset,
        tag: &str,
        command: OobCommand,
        selected_key: &str,
    ) -> OobResolution<'a> {
        if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return OobResolution::InvalidCountryTag;
        }
        let observed = countries.snapshots.get_key_value(tag);
        // CountryDataset loader errors are prefixed with the country-history
        // filename whose first three ASCII characters are the dataset key.
        // A same-tag failed/duplicate source prevents clean history resolution.
        let country_errors: Vec<_> = countries
            .errors
            .iter()
            .filter(|error| error.as_bytes().get(..3) == Some(tag.as_bytes()))
            .map(String::as_str)
            .collect();
        if !country_errors.is_empty() {
            return OobResolution::CountryHistoryUnresolved {
                indexed_snapshot: observed.is_some(),
                errors: country_errors,
            };
        }
        let Some((country_tag, snapshot)) = observed else {
            return OobResolution::MissingCountry;
        };
        let Some(key) = snapshot.explicit.get(command.key()).map(String::as_str) else {
            return OobResolution::NoExplicitFact {
                deferred: &snapshot.deferred,
            };
        };
        if !valid_oob_key(key) {
            return OobResolution::InvalidKey { explicit_key: key };
        }
        if selected_key != key {
            return OobResolution::KeyMismatch { explicit_key: key };
        }
        let file = self.get_oob(key);
        let diagnostics: Vec<_> = self
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                // Definition files under common/units are not OOB history.
                let definitions = diagnostic
                    .source
                    .parent()
                    .is_some_and(|parent| parent.ends_with(Path::new("common/units")));
                !definitions
                    && diagnostic.source.file_stem().and_then(|stem| stem.to_str()) == Some(key)
            })
            .collect();
        if !diagnostics.is_empty() {
            return OobResolution::UnresolvedFile {
                explicit_key: key,
                indexed_file: file.is_some(),
                diagnostics,
            };
        }
        let Some(file) = file else {
            return OobResolution::MissingFile { explicit_key: key };
        };
        if file.source.file_stem().and_then(|stem| stem.to_str()) != Some(key) {
            return OobResolution::InconsistentFileIndex { explicit_key: key };
        }
        let mut projection = OobProjection {
            country_tag,
            command,
            key,
            file,
            country_deferred: &snapshot.deferred,
            explicit: BTreeMap::new(),
            conditional: BTreeMap::new(),
            deferred_effects: Vec::new(),
        };
        for declaration in &file.declarations {
            match declaration.kind {
                DeclarationKind::InstantEffect => projection.deferred_effects.push(declaration),
                DeclarationKind::SubUnitDefinition => (), // not an OOB unit record
                kind => {
                    let group = if declaration.conditional {
                        &mut projection.conditional
                    } else {
                        &mut projection.explicit
                    };
                    group.entry(kind).or_default().push(declaration);
                }
            }
        }
        OobResolution::Projected(projection)
    }
}

/// Explicit observation of one raw assignment field. Unlike the optional
/// interpreted scalars on Declaration, failure modes are distinguishable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationAtom<'a> {
    Missing,
    Literal(&'a str),
    Ambiguous,
    NonLiteral,
}

impl UnitFile {
    /// Observe one direct assignment in this file's declaration, including
    /// repeated/malformed fields. Returns None for a foreign declaration or
    /// inaccessible raw record. Does not parse, infer, or default the atom.
    pub fn observe_atom<'a>(
        &'a self,
        declaration: &Declaration,
        field: &str,
    ) -> Option<DeclarationAtom<'a>> {
        if !self
            .declarations
            .iter()
            .any(|d| std::ptr::eq(d, declaration))
        {
            return None;
        }
        let entries = entry_body(self.entry_at(&declaration.path)?)?;
        let mut found = None;
        for entry in entries {
            if let Entry::Assign { key, op, value } = entry {
                if key != field {
                    continue;
                }
                if found.is_some() {
                    return Some(DeclarationAtom::Ambiguous);
                }
                found = Some(match value {
                    Value::Atom(atom) if op == "=" => DeclarationAtom::Literal(atom),
                    _ => DeclarationAtom::NonLiteral,
                });
            }
        }
        Some(found.unwrap_or(DeclarationAtom::Missing))
    }
}

/// Source of a caller-selected placement projection, never evidence of
/// country ownership or of an actually spawned or controlled game unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementSource<'a> {
    pub selected_country_tag: &'a str,
    pub command: OobCommand,
    pub oob_key: &'a str,
    pub file_path: &'a Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementFieldIssue {
    Missing,
    Ambiguous,
    NonLiteral,
    InvalidLiteral,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementIssue {
    ConditionalDivision,
    InvalidSourcePath,
    DuplicateSourcePath,
    Location(PlacementFieldIssue),
    UnknownProvince(u32),
    Template(PlacementFieldIssue),
    UnknownNamedTemplate(String),
    AmbiguousNamedTemplate {
        name: String,
        candidates: usize,
    },
    /// A same-name declaration is conditional, colonial, malformed or not a
    /// uniquely verified direct root definition in this exact source file.
    UnverifiedNamedTemplate(String),
}

/// This source record's literal location and same-file template reference are
/// resolved. Unmodeled fields (including experience/equipment factors) stay in
/// the raw AST, not inferred unit strength, ownership, identity or game state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DivisionPlacement<'a> {
    source: PlacementSource<'a>,
    declaration: &'a Declaration,
    template: &'a Declaration,
    province: u32,
}

impl<'a> DivisionPlacement<'a> {
    pub fn source(&self) -> PlacementSource<'a> {
        self.source
    }
    pub fn declaration(&self) -> &'a Declaration {
        self.declaration
    }
    pub fn template(&self) -> &'a Declaration {
        self.template
    }
    pub fn province(&self) -> u32 {
        self.province
    }

    /// Bind a caller-selected static route to this literal starting province.
    /// The existing graph validates all edges and explicit durations before
    /// advancement. This does not change the declared placement or implement
    /// passability, occupancy, ownership, speed, AI, combat or game movement.
    pub fn project_movement(
        &self,
        graph: &crate::navigation::NavigationGraph,
        layer: crate::navigation::PathLayer,
        route: &[u32],
        travel_hours: &[u64],
        start_hour: u64,
    ) -> Result<DivisionPlacementMovement<'a>, PlacementMovementError> {
        if let Some(&actual) = route.first()
            && actual != self.province
        {
            return Err(PlacementMovementError::WrongStart {
                expected: self.province,
                actual,
            });
        }
        let projection = graph
            .project_movement(layer, route, travel_hours, start_hour)
            .map_err(PlacementMovementError::Navigation)?;
        Ok(DivisionPlacementMovement {
            placement: *self,
            projection,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementMovementError {
    WrongStart { expected: u32, actual: u32 },
    Navigation(crate::navigation::MovementError),
}

/// Binds the original source declaration to an independent caller-planned
/// static movement projection. It cannot change the original OOB record.
#[derive(Debug)]
pub struct DivisionPlacementMovement<'a> {
    placement: DivisionPlacement<'a>,
    projection: crate::navigation::MovementProjection,
}
impl<'a> DivisionPlacementMovement<'a> {
    pub fn placement(&self) -> &DivisionPlacement<'a> {
        &self.placement
    }
    pub fn projection(&self) -> &crate::navigation::MovementProjection {
        &self.projection
    }
    pub fn advance_budgeted(
        &mut self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<crate::navigation::MovementBatch, crate::navigation::MovementError> {
        self.projection.advance_budgeted(horizon, max_arrivals)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnresolvedDivisionPlacement<'a> {
    pub declaration: &'a Declaration,
    /// First blocking issue, in deterministic validation order.
    pub issue: PlacementIssue,
}

/// Read-only, one-source index. Repeated distinct raw paths are never merged
/// into a guessed identity; multiple placements can share the same province.
/// Missing or unresolved records do not imply an empty active OOB.
#[derive(Debug, PartialEq, Eq)]
pub struct DivisionPlacementIndex<'a> {
    source: PlacementSource<'a>,
    placements: Vec<DivisionPlacement<'a>>,
    unresolved: Vec<UnresolvedDivisionPlacement<'a>>,
    by_province: BTreeMap<u32, Vec<usize>>,
}
impl<'a> DivisionPlacementIndex<'a> {
    pub fn source(&self) -> PlacementSource<'a> {
        self.source
    }
    pub fn placements(&self) -> &[DivisionPlacement<'a>] {
        &self.placements
    }
    pub fn unresolved(&self) -> &[UnresolvedDivisionPlacement<'a>] {
        &self.unresolved
    }
    /// Resolve exactly one verified placement by its original raw source path.
    /// Unresolved/conditional/duplicate paths never become selectable units.
    pub fn placement_by_path(&self, path: &[usize]) -> Option<&DivisionPlacement<'a>> {
        self.placements
            .binary_search_by(|p| p.declaration.path.as_slice().cmp(path))
            .ok()
            .map(|i| &self.placements[i])
    }
    pub fn at_province(&self, province: u32) -> impl Iterator<Item = &DivisionPlacement<'a>> {
        self.by_province
            .get(&province)
            .into_iter()
            .flatten()
            .map(|&i| &self.placements[i])
    }
}

// A strict literal field observer for placements. A bare reference to a field
// also counts as malformed, so an otherwise valid assignment plus a repeated
// bare field cannot silently become a verified observation.
fn placement_atom<'a>(entries: &'a [Entry], field: &str) -> Result<&'a str, PlacementFieldIssue> {
    let mut seen = None;
    for entry in entries {
        let value = match entry {
            Entry::Assign { key, op, value } if key == field => match value {
                Value::Atom(atom) if op == "=" => Ok(atom.as_str()),
                _ => Err(PlacementFieldIssue::NonLiteral),
            },
            Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) if key == field => {
                Err(PlacementFieldIssue::NonLiteral)
            }
            _ => continue,
        };
        if seen.is_some() {
            return Err(PlacementFieldIssue::Ambiguous);
        }
        seen = Some(value);
    }
    seen.unwrap_or(Err(PlacementFieldIssue::Missing))
}

fn placement_template_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control)
}

fn direct_division_body<'a>(file: &'a UnitFile, d: &Declaration) -> Option<&'a [Entry]> {
    let [root, member] = d.path.as_slice() else {
        return None;
    };
    let ("units", units) = assignment_block(file.raw.get(*root)?)? else {
        return None;
    };
    let ("division", body) = assignment_block(units.get(*member)?)? else {
        return None;
    };
    // UnitFile's public metadata can be modified by a caller. Re-check the
    // exact indexed declaration against its original raw source path.
    let actual = declaration(
        DeclarationKind::Division,
        "division",
        body,
        &d.path,
        false,
        None,
    );
    (&actual == d).then_some(body)
}

impl<'a> OobProjection<'a> {
    /// Resolve direct, unconditional division placements against caller-supplied
    /// known province IDs (for installed data, WorldMap::provinces.keys()).
    /// A template must be a unique literal name in this same OOB file, with a
    /// verified unconditional direct-root definition; no merging files,
    /// colonial scope, conditional definitions or game template lookup guessed.
    /// Conditional divisions and missing/ambiguous fields remain unresolved.
    pub fn project_division_placements(
        &self,
        known_province_ids: impl IntoIterator<Item = u32>,
    ) -> DivisionPlacementIndex<'a> {
        let known: BTreeSet<_> = known_province_ids.into_iter().collect();
        self.project_division_placements_with_membership(|id| known.contains(&id))
    }

    /// Resolve against the already-loaded caller-selected world map. Only
    /// province-key membership is observed, identical to the existing keys
    /// iterator path, without rebuilding a province set for each OOB source.
    /// No terrain, ownership, topology or game-state inference.
    pub fn project_division_placements_on_map(
        &self,
        map: &crate::WorldMap,
    ) -> DivisionPlacementIndex<'a> {
        self.project_division_placements_with_membership(|id| map.provinces.contains_key(&id))
    }

    fn project_division_placements_with_membership(
        &self,
        known_province: impl Fn(u32) -> bool,
    ) -> DivisionPlacementIndex<'a> {
        let source = PlacementSource {
            selected_country_tag: self.country_tag,
            command: self.command,
            oob_key: self.key,
            file_path: &self.file.source,
        };
        let mut index = DivisionPlacementIndex {
            source,
            placements: Vec::new(),
            unresolved: Vec::new(),
            by_province: BTreeMap::new(),
        };

        // Index all literal candidate names, even in unresolved conditional or
        // malformed declarations. A same-name candidate blocks unique direct
        // resolution rather than allowing a possibly shadowed source through.
        let mut templates = BTreeMap::<&str, Vec<(&Declaration, bool)>>::new();
        for template in self
            .explicit_records(DeclarationKind::DivisionTemplate)
            .iter()
            .chain(self.conditional_records(DeclarationKind::DivisionTemplate))
            .copied()
        {
            let body = self
                .file
                .entry_at(&template.path)
                .and_then(assignment_block)
                .filter(|(key, _)| *key == "division_template")
                .map(|(_, body)| body);
            let mut names = BTreeSet::new();
            if let Some(body) = body {
                for entry in body {
                    if let Entry::Assign {
                        key,
                        value: Value::Atom(name),
                        ..
                    } = entry
                        && key == "name"
                        && placement_template_name(name)
                    {
                        names.insert(name.as_str());
                    }
                }
            } else if let Some(name) = template
                .name
                .as_deref()
                .filter(|name| placement_template_name(name))
            {
                names.insert(name);
            }
            let verified_name = body.and_then(|body| placement_atom(body, "name").ok());
            let consistent_source = body.is_some_and(|body| {
                declaration(
                    DeclarationKind::DivisionTemplate,
                    "division_template",
                    body,
                    &template.path,
                    false,
                    None,
                ) == *template
            });
            for name in names {
                let verified = !template.conditional
                    && template.path.len() == 1
                    && consistent_source
                    && verified_name == Some(name);
                templates
                    .entry(name)
                    .or_default()
                    .push((template, verified));
            }
        }

        let mut divisions: Vec<_> = self
            .explicit_records(DeclarationKind::Division)
            .iter()
            .chain(self.conditional_records(DeclarationKind::Division))
            .copied()
            .collect();
        divisions.sort_by(|a, b| a.path.cmp(&b.path));
        let mut path_counts = BTreeMap::<&[usize], usize>::new();
        for division in &divisions {
            *path_counts.entry(division.path.as_slice()).or_default() += 1;
        }
        for division in divisions {
            let resolved = (|| {
                if path_counts[division.path.as_slice()] != 1 {
                    return Err(PlacementIssue::DuplicateSourcePath);
                }
                if division.conditional {
                    return Err(PlacementIssue::ConditionalDivision);
                }
                let body = direct_division_body(self.file, division)
                    .ok_or(PlacementIssue::InvalidSourcePath)?;
                let location =
                    placement_atom(body, "location").map_err(PlacementIssue::Location)?;
                let province = location
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| location.parse::<u32>().ok())
                    .flatten()
                    .filter(|&id| id > 0)
                    .ok_or(PlacementIssue::Location(
                        PlacementFieldIssue::InvalidLiteral,
                    ))?;
                if !known_province(province) {
                    return Err(PlacementIssue::UnknownProvince(province));
                }
                let name =
                    placement_atom(body, "division_template").map_err(PlacementIssue::Template)?;
                if !placement_template_name(name) {
                    return Err(PlacementIssue::Template(
                        PlacementFieldIssue::InvalidLiteral,
                    ));
                }
                let candidates = templates
                    .get(name)
                    .ok_or_else(|| PlacementIssue::UnknownNamedTemplate(name.into()))?;
                let [(template, verified)] = candidates.as_slice() else {
                    return Err(PlacementIssue::AmbiguousNamedTemplate {
                        name: name.into(),
                        candidates: candidates.len(),
                    });
                };
                if !verified {
                    return Err(PlacementIssue::UnverifiedNamedTemplate(name.into()));
                }
                Ok(DivisionPlacement {
                    source,
                    declaration: division,
                    template,
                    province,
                })
            })();
            match resolved {
                Ok(placement) => {
                    index
                        .by_province
                        .entry(placement.province)
                        .or_default()
                        .push(index.placements.len());
                    index.placements.push(placement);
                }
                Err(issue) => index.unresolved.push(UnresolvedDivisionPlacement {
                    declaration: division,
                    issue,
                }),
            }
        }
        index
    }
}

/// One caller-selected resolved declaration and its explicit timed static
/// route. Each selection carries source identity, never an inferred game unit.
#[derive(Debug, Clone)]
pub struct UnitMovementSelection<'a> {
    pub placement: DivisionPlacement<'a>,
    pub layer: crate::navigation::PathLayer,
    pub route: Vec<u32>,
    pub travel_hours: Vec<u64>,
    pub start_hour: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitMovementPlanError {
    /// Same exact source file path and raw AST declaration path. Different
    /// caller-selected tags/OOB commands do not manufacture another identity.
    DuplicateSource { first: usize, duplicate: usize },
    Route {
        selection: usize,
        issue: PlacementMovementError,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitMovementReceipt<'a> {
    /// Zero-based caller selection order, also the stable equal-hour tie key.
    pub selection: usize,
    pub source: PlacementSource<'a>,
    pub declaration_path: &'a [usize],
    pub template_path: &'a [usize],
    pub arrival: crate::navigation::MovementReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitMovementBatch<'a> {
    pub receipts: Vec<UnitMovementReceipt<'a>>,
    pub clock: u64,
    /// False only when another arrival is due at or before the requested
    /// horizon and the global arrival budget is exhausted.
    pub reached_horizon: bool,
    pub roster_complete: bool,
}

/// Chronological merge of prevalidated, explicitly caller-selected division
/// declaration routes. Keeps at most one pending arrival per selected route;
/// equal hours use the original selection index even across resumptions.
/// Neither co-location nor scheduling is evidence of actual spawned units,
/// game ownership, occupancy, terrain passability, speed, AI or combat.
#[derive(Debug)]
pub struct UnitMovementRoster<'a> {
    selections: Vec<DivisionPlacementMovement<'a>>,
    pending: BTreeSet<(u64, usize)>,
    clock: u64,
}
impl<'a> UnitMovementRoster<'a> {
    /// Validate every selected static route and reject duplicate physical
    /// source identities before returning an executable projection. No source
    /// is mutated. The global clock starts at zero; each route carries its own
    /// caller-selected absolute start hour and explicit durations.
    pub fn new(
        graph: &crate::navigation::NavigationGraph,
        selections: Vec<UnitMovementSelection<'a>>,
    ) -> Result<Self, UnitMovementPlanError> {
        let mut identities = BTreeMap::<(&Path, &[usize]), usize>::new();
        let mut movements = Vec::with_capacity(selections.len());
        let mut pending = BTreeSet::new();
        for (selection, spec) in selections.into_iter().enumerate() {
            let key = (
                spec.placement.source().file_path,
                spec.placement.declaration().path.as_slice(),
            );
            if let Some(&first) = identities.get(&key) {
                return Err(UnitMovementPlanError::DuplicateSource {
                    first,
                    duplicate: selection,
                });
            }
            identities.insert(key, selection);
            let movement = spec
                .placement
                .project_movement(
                    graph,
                    spec.layer,
                    &spec.route,
                    &spec.travel_hours,
                    spec.start_hour,
                )
                .map_err(|issue| UnitMovementPlanError::Route { selection, issue })?;
            if let Some(next) = movement.projection().next_arrival() {
                pending.insert((next.arrive_hour, selection));
            }
            movements.push(movement);
        }
        Ok(Self {
            selections: movements,
            pending,
            clock: 0,
        })
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }
    pub fn len(&self) -> usize {
        self.selections.len()
    }
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }
    /// Routes with another arrival pending, not the number of future arrivals.
    pub fn pending_routes(&self) -> usize {
        self.pending.len()
    }
    pub fn next_arrival_hour(&self) -> Option<u64> {
        self.pending.first().map(|&(hour, _)| hour)
    }
    /// Immutable selected route. Its local projection clock records its planned
    /// start or last processed arrival; the roster clock alone represents the
    /// global horizon. A not-yet-started route's declaration province does not
    /// establish an actual spawned game unit.
    pub fn selection(&self, selection: usize) -> Option<&DivisionPlacementMovement<'a>> {
        self.selections.get(selection)
    }

    /// Advance at most max_arrivals across the entire roster. Zero budget or a
    /// backward horizon returns without changing any route, queue or clock.
    /// If the budget cuts through an equal-hour tie, resume at the same hour;
    /// arrivals never repeat or skip. Only explicit static arrivals advance.
    pub fn advance_budgeted(
        &mut self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<UnitMovementBatch<'a>, crate::navigation::MovementError> {
        use crate::navigation::MovementError;
        if max_arrivals == 0 {
            return Err(MovementError::ZeroBudget);
        }
        if horizon < self.clock {
            return Err(MovementError::BackwardTime {
                current: self.clock,
                requested: horizon,
            });
        }
        let mut receipts = Vec::new();
        while receipts.len() < max_arrivals {
            let Some(&(hour, selection)) = self.pending.first() else {
                break;
            };
            if hour > horizon {
                break;
            }
            self.pending.pop_first();
            let movement = &mut self.selections[selection];
            // Internal invariant: the key came from this route's next_arrival,
            // positive checked durations ensure exactly one arrival at its due
            // hour, and no external caller can advance a selected route.
            let batch = movement
                .advance_budgeted(hour, 1)
                .expect("prevalidated next route arrival");
            let [arrival] = batch.receipts.as_slice() else {
                unreachable!("one prevalidated arrival due at this exact hour");
            };
            debug_assert_eq!(arrival.arrive_hour, hour);
            let placement = movement.placement();
            receipts.push(UnitMovementReceipt {
                selection,
                source: placement.source(),
                declaration_path: placement.declaration().path.as_slice(),
                template_path: placement.template().path.as_slice(),
                arrival: *arrival,
            });
            self.clock = hour;
            if let Some(next) = movement.projection().next_arrival() {
                self.pending.insert((next.arrive_hour, selection));
            }
        }
        let reached_horizon = self.next_arrival_hour().is_none_or(|hour| hour > horizon);
        if reached_horizon {
            self.clock = horizon;
        }
        Ok(UnitMovementBatch {
            receipts,
            clock: self.clock,
            reached_horizon,
            roster_complete: self.pending.is_empty(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RequirementSlotGroup {
    Regiments,
    Support,
}
impl RequirementSlotGroup {
    fn key(self) -> &'static str {
        match self {
            Self::Regiments => "regiments",
            Self::Support => "support",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubunitRequirementSource<'a> {
    pub file_path: &'a Path,
    pub declaration_path: &'a [usize],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequirementSlotIssue {
    InvalidSlotShape,
    Coordinate {
        axis: &'static str,
        issue: PlacementFieldIssue,
    },
    DuplicateCoordinate,
    IncompleteDefinitionCatalog,
    MissingDefinition,
    AmbiguousDefinition {
        candidates: usize,
    },
    UnverifiedDefinition,
    ConditionalComponents,
    AlternateManpower,
    AlternateNeed,
    Manpower(PlacementFieldIssue),
    Need(PlacementFieldIssue),
    InvalidEquipmentToken(String),
    DuplicateEquipmentToken(String),
    InvalidEquipmentQuantity(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateRequirementIssue {
    Group {
        group: RequirementSlotGroup,
        issue: PlacementFieldIssue,
    },
    UnsupportedLayout {
        path: Vec<usize>,
    },
    EmptyLayout,
    ManpowerOverflow,
    NeedOverflow {
        token: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateProjectionError {
    ForeignPlacement,
    InvalidTemplateSource,
}

/// Direct literal requirements for a single declared regiment/support slot.
/// Independently missing components remain None. This is raw source data, not
/// present strength, issued equipment, availability or an actual game unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSlotRequirements<'a> {
    pub group: RequirementSlotGroup,
    pub path: Vec<usize>,
    pub token: Option<&'a str>,
    pub coordinate: Option<(u32, u32)>,
    pub definition: Option<SubunitRequirementSource<'a>>,
    pub declared_manpower: Option<u64>,
    pub declared_need: Option<BTreeMap<String, u64>>,
    pub issues: Vec<RequirementSlotIssue>,
}

/// Sums of explicitly declared slot requirements where every relevant source
/// component is verified, with exact checked arithmetic. None is unresolved,
/// not zero; per-slot observations remain visible. No effective variants,
/// modifiers, replacement equipment, supply consumption or actual game formula
/// is simulated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DivisionTemplateRequirements<'a> {
    pub source: PlacementSource<'a>,
    pub template_path: &'a [usize],
    pub slots: Vec<TemplateSlotRequirements<'a>>,
    pub issues: Vec<TemplateRequirementIssue>,
    pub declared_manpower: Option<u64>,
    pub declared_need: Option<BTreeMap<String, u64>>,
}

fn named_entry(e: &Entry) -> Option<&str> {
    match e {
        Entry::Assign { key, .. } => Some(key),
        Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) => Some(key),
        _ => None,
    }
}
fn requirement_block<'a>(
    entries: &'a [Entry],
    field: &str,
) -> Result<(usize, &'a [Entry]), PlacementFieldIssue> {
    let mut found = None;
    for (i, e) in entries.iter().enumerate() {
        if named_entry(e) != Some(field) {
            continue;
        }
        if found.is_some() {
            return Err(PlacementFieldIssue::Ambiguous);
        }
        found = Some(
            assignment_block(e)
                .map(|(_, body)| (i, body))
                .ok_or(PlacementFieldIssue::NonLiteral),
        );
    }
    found.unwrap_or(Err(PlacementFieldIssue::Missing))
}
fn requirement_uint(atom: &str) -> Option<u64> {
    (!atom.is_empty() && atom.bytes().all(|b| b.is_ascii_digit()))
        .then(|| atom.parse::<u64>().ok())
        .flatten()
}
fn requirement_token(token: &str) -> bool {
    token
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn requirement_branch(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "if" | "else_if"
            | "else"
            | "random"
            | "random_list"
            | "switch"
            | "limit"
            | "conditional"
            | "alternate"
            | "alternative"
    )
}
fn contains_requirement_key(e: &Entry, test: &impl Fn(&str) -> bool) -> bool {
    named_entry(e).is_some_and(test)
        || entry_body(e).is_some_and(|body| {
            body.iter()
                .any(|child| contains_requirement_key(child, test))
        })
}
fn alternate_need_key(key: &str) -> bool {
    key.starts_with("need_")
        || matches!(
            key,
            "equipment_need" | "equipment_needs" | "replacement_equipment" | "replaces" | "replace"
        )
}

#[derive(Debug, Clone, Default)]
struct DefinitionRequirements<'a> {
    source: Option<SubunitRequirementSource<'a>>,
    manpower: Option<u64>,
    need: Option<BTreeMap<String, u64>>,
    issues: Vec<RequirementSlotIssue>,
}
impl<'a> DefinitionRequirements<'a> {
    fn unresolved(issue: RequirementSlotIssue) -> Self {
        Self {
            issues: vec![issue],
            ..Default::default()
        }
    }
}

/// Reuses exact subunit-definition and verified physical-template layout
/// projections against one immutably borrowed dataset. Missing, ambiguous
/// and structurally unsupported components retain the same diagnostics.
/// Placement source/pointer membership is checked on every request before
/// using the cache. No source mutation, global index or game state inferred.
pub struct TemplateRequirementProjector<'a> {
    dataset: &'a UnitsDataset,
    definitions: BTreeMap<&'a str, DefinitionRequirements<'a>>,
    // Key is the address of a validated, nonzero-sized Declaration borrowed
    // from this immutable dataset. Used only for identity; never dereferenced.
    layouts: Option<BTreeMap<usize, DivisionTemplateRequirements<'a>>>,
}

impl<'a> TemplateRequirementProjector<'a> {
    pub fn new(dataset: &'a UnitsDataset) -> Self {
        Self {
            dataset,
            definitions: BTreeMap::new(),
            layouts: Some(BTreeMap::new()),
        }
    }

    /// Reuse only subunit-token resolution (the previous projection path),
    /// without retaining whole layouts. Useful for one-shot/unique templates
    /// or exact comparisons of cache behavior.
    pub fn token_only(dataset: &'a UnitsDataset) -> Self {
        Self {
            dataset,
            definitions: BTreeMap::new(),
            layouts: None,
        }
    }

    pub fn project(
        &mut self,
        placement: &DivisionPlacement<'a>,
    ) -> Result<DivisionTemplateRequirements<'a>, TemplateProjectionError> {
        self.dataset.project_template_requirements_cached(
            placement,
            &mut self.definitions,
            self.layouts.as_mut(),
        )
    }

    /// Distinct validated slot tokens examined in this immutable projector;
    /// unresolved definitions count, but invalid coordinate/layout slots do not.
    pub fn cached_definition_count(&self) -> usize {
        self.definitions.len()
    }

    /// Number of verified physical template reports retained, including
    /// independently unresolved layout/slot components.
    pub fn cached_layout_count(&self) -> usize {
        self.layouts.as_ref().map_or(0, BTreeMap::len)
    }
}

fn direct_subunit_body<'a>(
    file: &'a UnitFile,
    d: &Declaration,
    token: &str,
) -> Option<&'a [Entry]> {
    if d.conditional {
        return None;
    }
    let [root, member] = d.path.as_slice() else {
        return None;
    };
    let ("sub_units", entries) = assignment_block(file.raw.get(*root)?)? else {
        return None;
    };
    let (key, body) = assignment_block(entries.get(*member)?)?;
    if key != token {
        return None;
    }
    let actual = declaration(
        DeclarationKind::SubUnitDefinition,
        key,
        body,
        &d.path,
        false,
        None,
    );
    (&actual == d).then_some(body)
}

// Independently count every same-token raw declaration in sub-unit lists,
// including malformed entries inside recognized conditional/alternate wrappers.
// Do not recurse into other subunit definition bodies (their stat/equipment
// keys are not definition candidates).
fn count_raw_subunit_candidates(entries: &[Entry], token: &str, in_subunits: bool) -> usize {
    entries
        .iter()
        .map(|entry| {
            let Some(key) = named_entry(entry) else {
                return 0;
            };
            if in_subunits && key == token {
                1
            } else if !in_subunits && key == "sub_units" {
                entry_body(entry).map_or(0, |body| count_raw_subunit_candidates(body, token, true))
            } else if requirement_branch(key) {
                entry_body(entry).map_or(0, |body| {
                    count_raw_subunit_candidates(body, token, in_subunits)
                })
            } else {
                0
            }
        })
        .sum()
}
impl UnitsDataset {
    fn stock_definition_catalog_incomplete(&self) -> bool {
        self.definitions_attempted > self.definition_files.len()
            || self.diagnostics.iter().any(|d| {
                d.source
                    .parent()
                    .is_some_and(|parent| parent.ends_with(Path::new("common/units")))
            })
    }

    fn declared_subunit_requirements<'a>(&'a self, token: &str) -> DefinitionRequirements<'a> {
        if self.stock_definition_catalog_incomplete() {
            return DefinitionRequirements::unresolved(
                RequirementSlotIssue::IncompleteDefinitionCatalog,
            );
        }
        let candidates = self.find_subunit(token);
        // The normal index records only assignment blocks. A second malformed
        // same-token direct assignment in the raw catalog must not disappear
        // from the uniqueness test merely because it cannot be indexed.
        let raw_count: usize = self
            .definition_files
            .values()
            .map(|file| count_raw_subunit_candidates(&file.raw, token, false))
            .sum();
        let count = candidates.len().max(raw_count);
        if count == 0 {
            return DefinitionRequirements::unresolved(RequirementSlotIssue::MissingDefinition);
        }
        if count != 1 {
            return DefinitionRequirements::unresolved(RequirementSlotIssue::AmbiguousDefinition {
                candidates: count,
            });
        }
        let [(file, d)] = candidates.as_slice() else {
            return DefinitionRequirements::unresolved(RequirementSlotIssue::UnverifiedDefinition);
        };
        let Some(body) = direct_subunit_body(file, d, token) else {
            return DefinitionRequirements::unresolved(RequirementSlotIssue::UnverifiedDefinition);
        };
        let mut result = DefinitionRequirements {
            source: Some(SubunitRequirementSource {
                file_path: &file.source,
                declaration_path: &d.path,
            }),
            ..Default::default()
        };
        if body
            .iter()
            .any(|e| contains_requirement_key(e, &requirement_branch))
        {
            result
                .issues
                .push(RequirementSlotIssue::ConditionalComponents);
            return result;
        }
        let alternate_manpower = body.iter().any(|e| {
            named_entry(e).is_some_and(|key| key.starts_with("manpower_"))
                || (named_entry(e) != Some("manpower")
                    && named_entry(e) != Some("need")
                    && entry_body(e).is_some_and(|b| {
                        b.iter().any(|child| {
                            contains_requirement_key(child, &|key| {
                                key == "manpower" || key.starts_with("manpower_")
                            })
                        })
                    }))
        });
        if alternate_manpower {
            result.issues.push(RequirementSlotIssue::AlternateManpower);
        } else {
            match placement_atom(body, "manpower")
                .and_then(|v| requirement_uint(v).ok_or(PlacementFieldIssue::InvalidLiteral))
            {
                Ok(v) => result.manpower = Some(v),
                Err(issue) => result.issues.push(RequirementSlotIssue::Manpower(issue)),
            }
        }
        let alternate_need = body.iter().any(|e| {
            named_entry(e).is_some_and(alternate_need_key)
                || (named_entry(e) != Some("need")
                    && entry_body(e).is_some_and(|b| {
                        b.iter().any(|child| {
                            contains_requirement_key(child, &|key| {
                                key == "need" || alternate_need_key(key)
                            })
                        })
                    }))
        });
        if alternate_need {
            result.issues.push(RequirementSlotIssue::AlternateNeed);
        } else {
            match requirement_block(body, "need") {
                Err(issue) => result.issues.push(RequirementSlotIssue::Need(issue)),
                Ok((_, entries)) => {
                    let mut need = BTreeMap::new();
                    let mut known = true;
                    for entry in entries {
                        let Entry::Assign {
                            key,
                            op,
                            value: Value::Atom(atom),
                        } = entry
                        else {
                            result
                                .issues
                                .push(RequirementSlotIssue::Need(PlacementFieldIssue::NonLiteral));
                            known = false;
                            continue;
                        };
                        if !requirement_token(key) {
                            result
                                .issues
                                .push(RequirementSlotIssue::InvalidEquipmentToken(key.clone()));
                            known = false;
                            continue;
                        }
                        if op != "=" {
                            result
                                .issues
                                .push(RequirementSlotIssue::Need(PlacementFieldIssue::NonLiteral));
                            known = false;
                            continue;
                        }
                        let Some(quantity) = requirement_uint(atom) else {
                            result
                                .issues
                                .push(RequirementSlotIssue::InvalidEquipmentQuantity(key.clone()));
                            known = false;
                            continue;
                        };
                        if need.insert(key.clone(), quantity).is_some() {
                            result
                                .issues
                                .push(RequirementSlotIssue::DuplicateEquipmentToken(key.clone()));
                            known = false;
                        }
                    }
                    if known {
                        result.need = Some(need);
                    }
                }
            }
        }
        result
    }

    /// Project the exact declared slot requirements of one uniquely resolved
    /// placement template against this same source dataset's stock definitions.
    /// An absent optional support group contributes no *declared slots*, never
    /// an assertion about the game's actual support companies. Missing/malformed
    /// regiments, empty or alternative layouts prevent complete totals.
    pub fn project_template_requirements<'a>(
        &'a self,
        placement: &DivisionPlacement<'a>,
    ) -> Result<DivisionTemplateRequirements<'a>, TemplateProjectionError> {
        TemplateRequirementProjector::token_only(self).project(placement)
    }

    /// Start lazy per-token and physical-template caches tied to this immutable source dataset.
    pub fn template_requirement_projector(&self) -> TemplateRequirementProjector<'_> {
        TemplateRequirementProjector::new(self)
    }

    fn project_template_requirements_cached<'a>(
        &'a self,
        placement: &DivisionPlacement<'a>,
        definitions: &mut BTreeMap<&'a str, DefinitionRequirements<'a>>,
        layouts: Option<&mut BTreeMap<usize, DivisionTemplateRequirements<'a>>>,
    ) -> Result<DivisionTemplateRequirements<'a>, TemplateProjectionError> {
        let source = placement.source();
        let template = placement.template();
        let file = self
            .get_oob(source.oob_key)
            .filter(|f| f.source.as_path() == source.file_path)
            .ok_or(TemplateProjectionError::ForeignPlacement)?;
        if !file.declarations.iter().any(|d| std::ptr::eq(d, template))
            || !file
                .declarations
                .iter()
                .any(|d| std::ptr::eq(d, placement.declaration()))
        {
            return Err(TemplateProjectionError::ForeignPlacement);
        }
        // Pointer membership above is mandatory even for a previously
        // cached physical template. Its raw source cannot mutate during
        // this dataset borrow. A placement may share this exact template
        // but carry a different explicit country/command/source selection.
        let identity = std::ptr::from_ref(template).addr();
        if let Some(cache) = layouts.as_ref()
            && let Some(cached) = cache.get(&identity)
        {
            let mut result = cached.clone();
            result.source = source;
            return Ok(result);
        }
        let result = self.project_verified_template_layout(source, template, file, definitions)?;
        if let Some(cache) = layouts {
            cache.insert(identity, result.clone());
        }
        Ok(result)
    }

    fn project_verified_template_layout<'a>(
        &'a self,
        source: PlacementSource<'a>,
        template: &'a Declaration,
        file: &'a UnitFile,
        definitions: &mut BTreeMap<&'a str, DefinitionRequirements<'a>>,
    ) -> Result<DivisionTemplateRequirements<'a>, TemplateProjectionError> {
        let [root] = template.path.as_slice() else {
            return Err(TemplateProjectionError::InvalidTemplateSource);
        };
        let ("division_template", body) = file
            .raw
            .get(*root)
            .and_then(assignment_block)
            .ok_or(TemplateProjectionError::InvalidTemplateSource)?
        else {
            return Err(TemplateProjectionError::InvalidTemplateSource);
        };
        if template.conditional
            || declaration(
                DeclarationKind::DivisionTemplate,
                "division_template",
                body,
                &template.path,
                false,
                None,
            ) != *template
        {
            return Err(TemplateProjectionError::InvalidTemplateSource);
        }
        let mut result = DivisionTemplateRequirements {
            source,
            template_path: &template.path,
            slots: Vec::new(),
            issues: Vec::new(),
            declared_manpower: None,
            declared_need: None,
        };
        for (i, e) in body.iter().enumerate() {
            if matches!(named_entry(e), Some("regiments" | "support")) {
                continue;
            }
            if contains_requirement_key(e, &|key| {
                requirement_branch(key) || matches!(key, "regiments" | "support")
            }) {
                let mut path = template.path.clone();
                path.push(i);
                result
                    .issues
                    .push(TemplateRequirementIssue::UnsupportedLayout { path });
            }
        }
        for group in [
            RequirementSlotGroup::Regiments,
            RequirementSlotGroup::Support,
        ] {
            let (group_index, entries) = match requirement_block(body, group.key()) {
                Ok(group) => group,
                Err(PlacementFieldIssue::Missing) if group == RequirementSlotGroup::Support => {
                    continue;
                }
                Err(issue) => {
                    result
                        .issues
                        .push(TemplateRequirementIssue::Group { group, issue });
                    continue;
                }
            };
            for (i, entry) in entries.iter().enumerate() {
                let mut path = template.path.clone();
                path.extend([group_index, i]);
                let mut slot = TemplateSlotRequirements {
                    group,
                    path,
                    token: named_entry(entry),
                    coordinate: None,
                    definition: None,
                    declared_manpower: None,
                    declared_need: None,
                    issues: Vec::new(),
                };
                if let Some((token, slot_body)) = assignment_block(entry)
                    && requirement_token(token)
                    && !requirement_branch(token)
                    && slot_body
                        .iter()
                        .all(|e| matches!(named_entry(e), Some("x" | "y")))
                {
                    let coordinate = |axis| {
                        placement_atom(slot_body, axis).and_then(|v| {
                            requirement_uint(v)
                                .and_then(|n| u32::try_from(n).ok())
                                .ok_or(PlacementFieldIssue::InvalidLiteral)
                        })
                    };
                    let x = coordinate("x");
                    let y = coordinate("y");
                    if let Err(issue) = x {
                        slot.issues
                            .push(RequirementSlotIssue::Coordinate { axis: "x", issue });
                    }
                    if let Err(issue) = y {
                        slot.issues
                            .push(RequirementSlotIssue::Coordinate { axis: "y", issue });
                    }
                    if let (Ok(x), Ok(y)) = (x, y) {
                        slot.coordinate = Some((x, y));
                    }
                } else {
                    slot.issues.push(RequirementSlotIssue::InvalidSlotShape);
                }
                result.slots.push(slot);
            }
        }
        if result.slots.is_empty() && result.issues.is_empty() {
            result.issues.push(TemplateRequirementIssue::EmptyLayout);
        }
        let mut counts = BTreeMap::new();
        for slot in &result.slots {
            if let Some(coordinate) = slot.coordinate {
                *counts.entry((slot.group, coordinate)).or_insert(0usize) += 1;
            }
        }
        for slot in &mut result.slots {
            if let Some(coordinate) = slot.coordinate
                && counts[&(slot.group, coordinate)] > 1
            {
                slot.issues.push(RequirementSlotIssue::DuplicateCoordinate);
            }
            if !slot.issues.is_empty() {
                continue;
            }
            let token = slot.token.expect("verified literal slot");
            let definition = definitions
                .entry(token)
                .or_insert_with(|| self.declared_subunit_requirements(token));
            slot.definition = definition.source;
            slot.declared_manpower = definition.manpower;
            slot.declared_need = definition.need.clone();
            slot.issues.extend(definition.issues.iter().cloned());
        }

        // Any incomplete layout can hide additional slots. For a complete
        // layout each component is aggregated independently, only when every
        // slot supplies that component; no partial subtotal masquerades as a
        // complete quantity.
        if !result.issues.is_empty() {
            return Ok(result);
        }
        if result.slots.iter().all(|s| s.declared_manpower.is_some()) {
            match result.slots.iter().try_fold(0u64, |sum, s| {
                sum.checked_add(s.declared_manpower.expect("complete manpower"))
            }) {
                Some(total) => result.declared_manpower = Some(total),
                None => result
                    .issues
                    .push(TemplateRequirementIssue::ManpowerOverflow),
            }
        }
        if result.slots.iter().all(|s| s.declared_need.is_some()) {
            let mut total = BTreeMap::<String, u64>::new();
            let mut overflow = None;
            'sum: for slot in &result.slots {
                for (token, &quantity) in slot.declared_need.as_ref().expect("complete need") {
                    let current = total.entry(token.clone()).or_default();
                    if let Some(sum) = current.checked_add(quantity) {
                        *current = sum;
                    } else {
                        overflow = Some(token.clone());
                        break 'sum;
                    }
                }
            }
            if let Some(token) = overflow {
                result
                    .issues
                    .push(TemplateRequirementIssue::NeedOverflow { token });
            } else {
                result.declared_need = Some(total);
            }
        }
        Ok(result)
    }
}

/// Exact source coordinates of one direct equipment definition. This is not
/// evidence that technology/DLC permits it, that it can be manufactured, or
/// that any copies are in inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentIdentitySource<'a> {
    pub id: &'a str,
    pub source_path: &'a str,
    pub ast_path: [usize; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredEquipmentArchetype<'a> {
    pub variant: EquipmentIdentitySource<'a>,
    pub archetype: EquipmentIdentitySource<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EquipmentIdentityError {
    IncompleteCatalog,
    InvalidId {
        id: String,
    },
    MissingDefinition {
        id: String,
    },
    AmbiguousDefinition {
        id: String,
        candidates: usize,
    },
    InvalidSource {
        id: String,
    },
    Field {
        id: String,
        field: &'static str,
        issue: PlacementFieldIssue,
    },
    AlternateField {
        id: String,
        field: &'static str,
    },
    NotVariant {
        id: String,
    },
    NotVerifiedConcrete {
        id: String,
    },
    TargetNotArchetype {
        id: String,
    },
    ContradictoryArchetype {
        id: String,
    },
    SelfArchetype {
        id: String,
    },
}

fn equipment_catalog_clean(catalog: &crate::production::Catalog) -> bool {
    catalog.errors.is_empty() && catalog.non_utf8 == 0 && catalog.attempted <= catalog.files.len()
}
fn count_raw_equipment_candidates(entries: &[Entry], id: &str, inside: bool) -> usize {
    entries
        .iter()
        .map(|entry| {
            let Some(key) = named_entry(entry) else {
                return 0;
            };
            if inside && key == id {
                1
            } else if !inside && key == "equipments" {
                entry_body(entry).map_or(0, |body| count_raw_equipment_candidates(body, id, true))
            } else if requirement_branch(key) || matches!(key, "allowed" | "dlc_allowed") {
                // Count potential same-ID declarations behind a recognized
                // alternative. Never descend into other equipment bodies, whose
                // field names are not declaration IDs.
                entry_body(entry).map_or(0, |body| count_raw_equipment_candidates(body, id, inside))
            } else {
                0
            }
        })
        .sum()
}

type EquipmentSourceResult<'a> =
    Result<(EquipmentIdentitySource<'a>, &'a [Entry]), EquipmentIdentityError>;

fn exact_equipment_source<'a>(
    catalog: &'a crate::production::Catalog,
    id: &str,
) -> EquipmentSourceResult<'a> {
    exact_equipment_source_with_candidates(catalog, id, || {
        catalog.find(crate::production::Kind::Equipment, id)
    })
}

fn exact_equipment_source_with_candidates<'a>(
    catalog: &'a crate::production::Catalog,
    id: &str,
    candidates: impl FnOnce() -> Vec<&'a crate::production::Definition>,
) -> EquipmentSourceResult<'a> {
    if !equipment_catalog_clean(catalog) {
        return Err(EquipmentIdentityError::IncompleteCatalog);
    }
    if !requirement_token(id) {
        return Err(EquipmentIdentityError::InvalidId { id: id.into() });
    }
    let candidates = candidates();
    let raw_count: usize = catalog
        .files
        .iter()
        .map(|file| count_raw_equipment_candidates(&file.ast, id, false))
        .sum();
    let count = candidates.len().max(raw_count);
    if count == 0 {
        return Err(EquipmentIdentityError::MissingDefinition { id: id.into() });
    }
    if count != 1 {
        return Err(EquipmentIdentityError::AmbiguousDefinition {
            id: id.into(),
            candidates: count,
        });
    }
    let [definition] = candidates.as_slice() else {
        return Err(EquipmentIdentityError::InvalidSource { id: id.into() });
    };
    let body = catalog
        .raw_definition(definition)
        .ok_or_else(|| EquipmentIdentityError::InvalidSource { id: id.into() })?;
    let source = catalog
        .files
        .get(definition.file)
        .ok_or_else(|| EquipmentIdentityError::InvalidSource { id: id.into() })?;
    Ok((
        EquipmentIdentitySource {
            id: &definition.id,
            source_path: &source.path,
            ast_path: [definition.outer, definition.inner],
        },
        body,
    ))
}

/// Observe a direct literal field only. A same-name nested field makes a
/// unique unconditional declaration uncertain; unrelated nested rules,
/// parent fields and availability metadata are not interpreted.
fn equipment_identity_field<'a>(
    identity: EquipmentIdentitySource<'a>,
    body: &'a [Entry],
    field: &'static str,
) -> Result<Option<&'a str>, EquipmentIdentityError> {
    if body.iter().any(|entry| {
        entry_body(entry).is_some_and(|nested| {
            nested
                .iter()
                .any(|child| contains_requirement_key(child, &|key| key == field))
        })
    }) {
        return Err(EquipmentIdentityError::AlternateField {
            id: identity.id.into(),
            field,
        });
    }
    match placement_atom(body, field) {
        Ok(value) => Ok(Some(value)),
        Err(PlacementFieldIssue::Missing) => Ok(None),
        Err(issue) => Err(EquipmentIdentityError::Field {
            id: identity.id.into(),
            field,
            issue,
        }),
    }
}
fn equipment_archetype_flag(
    identity: EquipmentIdentitySource<'_>,
    body: &[Entry],
) -> Result<Option<bool>, EquipmentIdentityError> {
    match equipment_identity_field(identity, body, "is_archetype")? {
        None => Ok(None),
        Some("yes") => Ok(Some(true)),
        Some("no") => Ok(Some(false)),
        Some(_) => Err(EquipmentIdentityError::Field {
            id: identity.id.into(),
            field: "is_archetype",
            issue: PlacementFieldIssue::InvalidLiteral,
        }),
    }
}

/// Inspect a unique direct literal variant -> archetype edge in the supplied
/// clean raw equipment catalog. The target must explicitly be an archetype
/// (is_archetype=yes). No fallback through parent, technology, inheritance,
/// conditional branches, DLC, or manufacture/availability inference.
pub fn declared_equipment_archetype<'a>(
    catalog: &'a crate::production::Catalog,
    exact_variant_id: &str,
) -> Result<DeclaredEquipmentArchetype<'a>, EquipmentIdentityError> {
    declared_equipment_archetype_with(exact_variant_id, &mut |id| {
        exact_equipment_source(catalog, id)
    })
}

fn declared_equipment_archetype_with<'a>(
    exact_variant_id: &str,
    source: &mut impl FnMut(&str) -> EquipmentSourceResult<'a>,
) -> Result<DeclaredEquipmentArchetype<'a>, EquipmentIdentityError> {
    let (variant, body) = source(exact_variant_id)?;
    if equipment_archetype_flag(variant, body)? == Some(true) {
        return Err(EquipmentIdentityError::NotVariant {
            id: variant.id.into(),
        });
    }
    let archetype_id = equipment_identity_field(variant, body, "archetype")?.ok_or_else(|| {
        EquipmentIdentityError::Field {
            id: variant.id.into(),
            field: "archetype",
            issue: PlacementFieldIssue::Missing,
        }
    })?;
    if !requirement_token(archetype_id) {
        return Err(EquipmentIdentityError::Field {
            id: variant.id.into(),
            field: "archetype",
            issue: PlacementFieldIssue::InvalidLiteral,
        });
    }
    if archetype_id == variant.id {
        return Err(EquipmentIdentityError::SelfArchetype {
            id: variant.id.into(),
        });
    }
    let (archetype, target_body) = source(archetype_id)?;
    if equipment_archetype_flag(archetype, target_body)? != Some(true) {
        return Err(EquipmentIdentityError::TargetNotArchetype {
            id: archetype.id.into(),
        });
    }
    if equipment_identity_field(archetype, target_body, "archetype")?.is_some() {
        return Err(EquipmentIdentityError::ContradictoryArchetype {
            id: archetype.id.into(),
        });
    }
    Ok(DeclaredEquipmentArchetype { variant, archetype })
}

/// One explicit positive allocation of a declared need category to an exact
/// equipment definition ID. Multiple different exact IDs can satisfy one
/// category only when the caller independently specifies each quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentNeedSelection<'a> {
    pub need_key: &'a str,
    pub equipment_id: &'a str,
    pub quantity: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentNeedEvidence<'a> {
    DirectArchetype(DeclaredEquipmentArchetype<'a>),
    /// The need key already equals the selected concrete definition. A
    /// literal is_archetype=no or an independently verified direct relation
    /// distinguishes it from an unverified/archetype-only stock identifier.
    ExactItem {
        item: EquipmentIdentitySource<'a>,
        relation: Option<DeclaredEquipmentArchetype<'a>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedEquipmentNeedRow<'a> {
    pub need_key: String,
    pub equipment_id: String,
    pub quantity: u64,
    pub evidence: EquipmentNeedEvidence<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EquipmentNeedMapError {
    MissingDeclaredNeed,
    Catalog(EquipmentIdentityError),
    UnknownNeed {
        row: usize,
        need_key: String,
    },
    ZeroQuantity {
        row: usize,
    },
    DuplicateRow {
        first: usize,
        duplicate: usize,
    },
    Relation {
        row: usize,
        issue: EquipmentIdentityError,
    },
    WrongArchetype {
        row: usize,
        need_key: String,
        actual_archetype: String,
    },
    NeedQuantityOverflow {
        need_key: String,
    },
    ExactQuantityOverflow {
        equipment_id: String,
    },
    NeedQuantityMismatch {
        need_key: String,
        required: u64,
        selected: u64,
    },
}

/// Entire declared need map covered by explicit, source-verified caller rows,
/// aggregated by exact inventory key with checked arithmetic. No inventory
/// was accessed, no item reserved, no variant chosen automatically, and no
/// game compatibility or effective strength inferred.
#[derive(Debug, PartialEq, Eq)]
pub struct MappedEquipmentRequirements<'a> {
    source: PlacementSource<'a>,
    template_path: &'a [usize],
    declared_manpower: Option<u64>,
    exact_need: BTreeMap<String, u64>,
    rows: Vec<VerifiedEquipmentNeedRow<'a>>,
}
impl<'a> MappedEquipmentRequirements<'a> {
    pub fn source(&self) -> PlacementSource<'a> {
        self.source
    }
    pub fn template_path(&self) -> &'a [usize] {
        self.template_path
    }
    pub fn declared_manpower(&self) -> Option<u64> {
        self.declared_manpower
    }
    pub fn exact_need(&self) -> &BTreeMap<String, u64> {
        &self.exact_need
    }
    pub fn rows(&self) -> &[VerifiedEquipmentNeedRow<'a>] {
        &self.rows
    }
}

fn exact_item_evidence_with<'a>(
    id: &str,
    source: &mut impl FnMut(&str) -> EquipmentSourceResult<'a>,
) -> Result<EquipmentNeedEvidence<'a>, EquipmentIdentityError> {
    let (item, body) = source(id)?;
    let flag = equipment_archetype_flag(item, body)?;
    if flag == Some(true) {
        return Err(EquipmentIdentityError::NotVariant { id: item.id.into() });
    }
    let relation = match equipment_identity_field(item, body, "archetype")? {
        Some(_) => Some(declared_equipment_archetype_with(id, source)?),
        None if flag == Some(false) => None,
        None => return Err(EquipmentIdentityError::NotVerifiedConcrete { id: item.id.into() }),
    };
    Ok(EquipmentNeedEvidence::ExactItem { item, relation })
}

const MAX_CACHED_EQUIPMENT_SOURCES: usize = 4096;
const MAX_CACHED_EQUIPMENT_ID_BYTES: usize = 256;

/// Caller-owned immutable catalog view for repeated exact equipment mapping.
/// Only verified raw definition-source results (including unresolved errors)
/// are retained. Each map still rechecks all caller rows, relations and
/// quantities. No inventory or automatic equipment selection is consulted.
pub struct EquipmentNeedMapper<'a> {
    catalog: &'a crate::production::Catalog,
    lookup: crate::production::CatalogLookup<'a>,
    sources: BTreeMap<String, EquipmentSourceResult<'a>>,
}

impl<'a> EquipmentNeedMapper<'a> {
    pub fn new(catalog: &'a crate::production::Catalog) -> Self {
        Self {
            catalog,
            lookup: catalog.lookup_index(),
            sources: BTreeMap::new(),
        }
    }

    fn source(&mut self, id: &str) -> EquipmentSourceResult<'a> {
        // Preserve the original catalog-before-ID validation order, even
        // with a warmed mapper. Invalid ID and incomplete-input queries are
        // not retained. A full cache or oversized key safely falls back to
        // exact lookup (the underlying literal validation is unchanged).
        let clean = equipment_catalog_clean(self.catalog);
        let retainable = id.len() <= MAX_CACHED_EQUIPMENT_ID_BYTES && requirement_token(id);
        if clean
            && retainable
            && let Some(result) = self.sources.get(id)
        {
            return result.clone();
        }
        let result = exact_equipment_source_with_candidates(self.catalog, id, || {
            self.lookup.find(crate::production::Kind::Equipment, id)
        });
        if clean && retainable && self.sources.len() < MAX_CACHED_EQUIPMENT_SOURCES {
            self.sources.insert(id.to_owned(), result.clone());
        }
        result
    }

    /// Distinct retained valid source IDs, including missing/ambiguous
    /// results; never greater than the fixed cache bound.
    pub fn cached_source_count(&self) -> usize {
        self.sources.len()
    }

    /// Inspect the same literal direct edge, using immutable source evidence.
    pub fn declared_archetype(
        &mut self,
        id: &str,
    ) -> Result<DeclaredEquipmentArchetype<'a>, EquipmentIdentityError> {
        declared_equipment_archetype_with(id, &mut |id| self.source(id))
    }

    pub fn map<'template>(
        &mut self,
        requirements: &DivisionTemplateRequirements<'template>,
        selections: &[EquipmentNeedSelection<'_>],
    ) -> Result<MappedEquipmentRequirements<'a>, EquipmentNeedMapError>
    where
        'template: 'a,
    {
        requirements.map_exact_equipment_needs_with_resolver(
            equipment_catalog_clean(self.catalog),
            selections,
            |id| self.source(id),
        )
    }
}

impl<'a> DivisionTemplateRequirements<'a> {
    /// Convert the completely declared need map to exact stock identifiers
    /// using only explicit caller selections and direct catalog evidence.
    /// Every positive declared need must be covered exactly; explicit zero
    /// needs require no row. Extra categories, duplicate pairs, missing or
    /// excessive quantities, ambiguous relations and overflow all reject the
    /// entire mapping. Other unresolved source components remain unresolved.
    pub fn map_exact_equipment_needs<'b>(
        &self,
        catalog: &'b crate::production::Catalog,
        selections: &[EquipmentNeedSelection<'_>],
    ) -> Result<MappedEquipmentRequirements<'b>, EquipmentNeedMapError>
    where
        'a: 'b,
    {
        // One-shot caller keeps the original direct scan, without constructing
        // an index or cache. Only the opt-in borrowed mapper uses them.
        self.map_exact_equipment_needs_with_resolver(
            equipment_catalog_clean(catalog),
            selections,
            |id| exact_equipment_source(catalog, id),
        )
    }

    fn map_exact_equipment_needs_with_resolver<'b>(
        &self,
        clean_catalog: bool,
        selections: &[EquipmentNeedSelection<'_>],
        mut source: impl FnMut(&str) -> EquipmentSourceResult<'b>,
    ) -> Result<MappedEquipmentRequirements<'b>, EquipmentNeedMapError>
    where
        'a: 'b,
    {
        let needs = self
            .declared_need
            .as_ref()
            .ok_or(EquipmentNeedMapError::MissingDeclaredNeed)?;
        if !clean_catalog {
            return Err(EquipmentNeedMapError::Catalog(
                EquipmentIdentityError::IncompleteCatalog,
            ));
        }
        let mut pair_index = BTreeMap::new();
        let mut selected_by_need = BTreeMap::<String, u64>::new();
        let mut exact_need = BTreeMap::<String, u64>::new();
        let mut rows = Vec::with_capacity(selections.len());
        for (row, selection) in selections.iter().enumerate() {
            if !needs.contains_key(selection.need_key) {
                return Err(EquipmentNeedMapError::UnknownNeed {
                    row,
                    need_key: selection.need_key.into(),
                });
            }
            if selection.quantity == 0 {
                return Err(EquipmentNeedMapError::ZeroQuantity { row });
            }
            if let Some(first) =
                pair_index.insert((selection.need_key, selection.equipment_id), row)
            {
                return Err(EquipmentNeedMapError::DuplicateRow {
                    first,
                    duplicate: row,
                });
            }
            let evidence = if selection.need_key == selection.equipment_id {
                exact_item_evidence_with(selection.equipment_id, &mut source)
                    .map_err(|issue| EquipmentNeedMapError::Relation { row, issue })?
            } else {
                let relation =
                    declared_equipment_archetype_with(selection.equipment_id, &mut source)
                        .map_err(|issue| EquipmentNeedMapError::Relation { row, issue })?;
                if relation.archetype.id != selection.need_key {
                    return Err(EquipmentNeedMapError::WrongArchetype {
                        row,
                        need_key: selection.need_key.into(),
                        actual_archetype: relation.archetype.id.into(),
                    });
                }
                EquipmentNeedEvidence::DirectArchetype(relation)
            };
            let sum = selected_by_need
                .entry(selection.need_key.into())
                .or_default();
            *sum = sum.checked_add(selection.quantity).ok_or_else(|| {
                EquipmentNeedMapError::NeedQuantityOverflow {
                    need_key: selection.need_key.into(),
                }
            })?;
            let sum = exact_need.entry(selection.equipment_id.into()).or_default();
            *sum = sum.checked_add(selection.quantity).ok_or_else(|| {
                EquipmentNeedMapError::ExactQuantityOverflow {
                    equipment_id: selection.equipment_id.into(),
                }
            })?;
            rows.push(VerifiedEquipmentNeedRow {
                need_key: selection.need_key.into(),
                equipment_id: selection.equipment_id.into(),
                quantity: selection.quantity,
                evidence,
            });
        }
        for (need_key, &required) in needs {
            let selected = selected_by_need.get(need_key).copied().unwrap_or(0);
            if required != selected {
                return Err(EquipmentNeedMapError::NeedQuantityMismatch {
                    need_key: need_key.clone(),
                    required,
                    selected,
                });
            }
        }
        Ok(MappedEquipmentRequirements {
            source: self.source,
            template_path: self.template_path,
            declared_manpower: self.declared_manpower,
            exact_need,
            rows,
        })
    }
}

/// One resolved declaration, caller-planned route and explicit mapped needs.
/// The same verified template mapping may be used for distinct declarations;
/// each selected declaration reserves exactly one declared template quantity.
#[derive(Debug)]
pub struct ReservedUnitMovementSelection<'a, 'm> {
    pub motion: UnitMovementSelection<'a>,
    pub mapped: &'m MappedEquipmentRequirements<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReservedUnitMovementError {
    MappingSourceMismatch {
        selection: usize,
    },
    TemplateProjection {
        selection: usize,
        error: TemplateProjectionError,
    },
    MappedRequirementsMismatch {
        selection: usize,
    },
    StartBeforeReservation {
        selection: usize,
        start_hour: u64,
        reservation_hour: u64,
    },
    Plan(UnitMovementPlanError),
    Allocation {
        selection: usize,
        error: crate::production::NeedAllocationError,
    },
}

/// A successful explicit budget reservation linked to the selected raw unit
/// declaration and its template. This is a scenario arithmetic receipt, not
/// evidence of a spawned or activated game division.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRosterReservation<'a> {
    pub selection: usize,
    pub source: PlacementSource<'a>,
    pub declaration_path: &'a [usize],
    pub template_path: &'a [usize],
    pub reserved_hour: u64,
    pub reservation: crate::production::NeedReservation,
}

/// Prevalidated declared-origin movement roster for which all caller-supplied
/// mapped needs were reserved atomically from explicit observed ledgers.
/// Reservations happen at the current production book hour, even for later
/// route starts; subsequent movement is independent static projection only.
/// No spawning, ownership, effective unit strength, automatic consumption,
/// stock release, production tick or combat is implemented.
#[derive(Debug)]
pub struct ReservedUnitMovementRoster<'a> {
    roster: UnitMovementRoster<'a>,
    reservations: Vec<UnitRosterReservation<'a>>,
    reservation_hour: u64,
}

fn same_mapped_declared_requirements(
    mapped: &MappedEquipmentRequirements<'_>,
    requirements: &DivisionTemplateRequirements<'_>,
) -> bool {
    if mapped.declared_manpower() != requirements.declared_manpower {
        return false;
    }
    let Some(expected) = requirements.declared_need.as_ref() else {
        return false;
    };
    // Reconstruct the original declared-category quantities from the immutable
    // verified mapping rows. The exact variant map alone is insufficient to
    // prove the mapping still covers this template's observed requirements.
    let mut selected = BTreeMap::<&str, u64>::new();
    for row in mapped.rows() {
        if row.quantity == 0 || !expected.contains_key(&row.need_key) {
            return false;
        }
        let total = selected.entry(row.need_key.as_str()).or_default();
        let Some(sum) = total.checked_add(row.quantity) else {
            return false;
        };
        *total = sum;
    }
    expected
        .iter()
        .all(|(key, &amount)| selected.get(key.as_str()).copied().unwrap_or(0) == amount)
}

impl<'a> ReservedUnitMovementRoster<'a> {
    /// Validate exact source/template identity, re-observe the declared needs
    /// from the same source dataset, and validate the entire static route plan
    /// before reserving anything. Route starts cannot precede the current
    /// production book hour. Reserve one template per distinct selected
    /// declaration in caller order via the atomic sparse ledger batch; if
    /// any route or allocation fails, neither external ledger changes and
    /// no roster is returned. Source uniqueness applies inside this roster.
    pub fn reserve_and_plan(
        units: &'a UnitsDataset,
        graph: &crate::navigation::NavigationGraph,
        selections: Vec<ReservedUnitMovementSelection<'a, '_>>,
        production: &mut crate::production::ProductionBook,
        manpower: &mut crate::production::ObservedManpowerBook,
    ) -> Result<Self, ReservedUnitMovementError> {
        let reservation_hour = production.last_hour();
        let mut motions = Vec::with_capacity(selections.len());
        let mut mappings = Vec::with_capacity(selections.len());
        let mut projector = units.template_requirement_projector();
        for (selection, selected) in selections.into_iter().enumerate() {
            let placement = &selected.motion.placement;
            // The path values carry stable provenance. The borrowed path
            // identity additionally prevents attaching a mapping from a
            // different loaded template at an accidentally identical path.
            if selected.mapped.source() != placement.source()
                || !std::ptr::eq(
                    selected.mapped.template_path(),
                    placement.template().path.as_slice(),
                )
            {
                return Err(ReservedUnitMovementError::MappingSourceMismatch { selection });
            }
            if selected.motion.start_hour < reservation_hour {
                return Err(ReservedUnitMovementError::StartBeforeReservation {
                    selection,
                    start_hour: selected.motion.start_hour,
                    reservation_hour,
                });
            }
            let requirements = projector.project(placement).map_err(|error| {
                ReservedUnitMovementError::TemplateProjection { selection, error }
            })?;
            if !same_mapped_declared_requirements(selected.mapped, &requirements) {
                return Err(ReservedUnitMovementError::MappedRequirementsMismatch { selection });
            }
            motions.push(selected.motion);
            mappings.push(selected.mapped);
        }

        let mut roster =
            UnitMovementRoster::new(graph, motions).map_err(ReservedUnitMovementError::Plan)?;
        // Every route starts at or after reservation_hour and durations are
        // positive. Therefore no arrival is skipped by this initial horizon.
        roster.clock = reservation_hour;
        // All source and route validation above is unchanged. Request the
        // exact same one-copy reservations, in caller order, from the
        // production book's sparse atomic batch. Only touched balances are
        // drafted; first failed row retains its original selection index.
        let requests = mappings.into_iter().enumerate().map(|(selection, mapped)| {
            let placement = roster
                .selection(selection)
                .expect("validated selected roster")
                .placement();
            (placement.source().selected_country_tag, mapped, 1)
        });
        let committed = production
            .reserve_mapped_template_needs_batch(manpower, requests)
            .map_err(|(selection, error)| ReservedUnitMovementError::Allocation {
                selection,
                error,
            })?;
        // The batch commits both ledgers only after every indexed assessment
        // succeeds; no fallible validation follows that commit.
        let reservations = committed
            .into_iter()
            .enumerate()
            .map(|(selection, reservation)| {
                let placement = roster
                    .selection(selection)
                    .expect("validated selected roster")
                    .placement();
                UnitRosterReservation {
                    selection,
                    source: placement.source(),
                    declaration_path: placement.declaration().path.as_slice(),
                    template_path: placement.template().path.as_slice(),
                    reserved_hour: reservation_hour,
                    reservation,
                }
            })
            .collect();
        Ok(Self {
            roster,
            reservations,
            reservation_hour,
        })
    }

    pub fn reservation_hour(&self) -> u64 {
        self.reservation_hour
    }
    pub fn reservations(&self) -> &[UnitRosterReservation<'a>] {
        &self.reservations
    }
    pub fn roster(&self) -> &UnitMovementRoster<'a> {
        &self.roster
    }
    pub fn advance_budgeted(
        &mut self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<UnitMovementBatch<'a>, crate::navigation::MovementError> {
        self.roster.advance_budgeted(horizon, max_arrivals)
    }
}

#[cfg(test)]
mod ordered_unit_source_merge_tests {
    use super::*;

    #[test]
    fn duplicate_token_retains_first_sorted_success_and_failed_parse_precedence() {
        let mut result = UnitsDataset::default();
        // Same-stem distinct case extensions may coexist on a case-sensitive
        // filesystem; test the merge independently even on Windows.
        let first = PathBuf::from("history/units/dup.TXT");
        let second = PathBuf::from("history/units/dup.Txt");
        let third = PathBuf::from("history/units/dup.txt");
        let mut paths = vec![third.clone(), first.clone(), second.clone()];
        paths.sort();
        assert_eq!(paths, vec![first.clone(), second.clone(), third.clone()]);
        let a = parse_history_file(first.clone(), "division_template={name=first}").unwrap();
        let b = parse_history_file(second.clone(), "division_template={name=second}").unwrap();
        result.merge_source(first.clone(), false, Ok(a));
        result.merge_source(second.clone(), false, Ok(b));
        result.merge_source(third.clone(), false, Err("parse failure".into()));
        assert_eq!(result.history_attempted, 3);
        assert_eq!(result.history["dup"].source, first);
        assert_eq!(
            result.history["dup"].declarations[0].name.as_deref(),
            Some("first")
        );
        assert_eq!(
            result.diagnostics[0],
            UnitDiagnostic {
                source: second,
                error: "duplicate file token dup".into()
            }
        );
        assert_eq!(
            result.diagnostics[1],
            UnitDiagnostic {
                source: third,
                error: "parse failure".into()
            }
        );
    }

    #[test]
    fn failed_read_retains_source_diagnostic() {
        let empty = std::env::temp_dir()
            .join(format!("hoi4-units-absent-{}", std::process::id()))
            .join("missing.txt");
        assert!(!empty.exists());
        let parsed = UnitsDataset::parse_source(&empty, false);
        let mut result = UnitsDataset::default();
        let error = parsed.as_ref().unwrap_err().clone();
        assert!(error.starts_with("read/UTF-8 error:"));
        result.merge_source(empty.clone(), false, parsed);
        assert_eq!(result.history_attempted, 1);
        assert_eq!(
            result.diagnostics,
            vec![UnitDiagnostic {
                source: empty,
                error
            }]
        );
    }
}
