//! Read-only, explicitly selected scripted triggers. No launcher/mod order,
//! argument substitution, inversion of no-calls, or scope routing is inferred.
use crate::{
    script::{self, Entry, Value},
    scripted_effects::{
        ExpansionLimit, ExpansionLimits, ExpansionLocation, ExpansionUsage, OriginTree,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionRef {
    pub path: PathBuf,
    pub root_index: usize,
    pub name: String,
    pub valid_shape: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub path: PathBuf,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    InvalidSource,
    DuplicateSource,
    Parse(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    InvalidSource,
    MissingSource,
    UnparsedSource,
    InvalidCall,
    ReservedName,
    MissingDefinition,
    DuplicateDefinition { count: usize },
    InvalidDefinition,
    ParameterizedDefinition,
}

#[derive(Debug)]
pub struct ResolvedTrigger<'a> {
    pub definition: &'a DefinitionRef,
    pub body: &'a [Entry],
}

#[derive(Debug, Default)]
pub struct ScriptedTriggerCatalog {
    attempted: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<Entry>>,
    definitions: Vec<DefinitionRef>,
    diagnostics: Vec<Diagnostic>,
}

fn source_path(path: &Path) -> Option<PathBuf> {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        if let Component::Normal(name) = part {
            normalized.push(name);
        } else {
            return None;
        }
    }
    (normalized.parent() == Some(Path::new("common/scripted_triggers"))
        && normalized
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt")))
    .then_some(normalized)
}

fn literal_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn named_entry(entry: &Entry) -> Option<(&str, bool)> {
    match entry {
        Entry::Assign { key, op, value } => Some((
            key,
            op == "=" && literal_name(key) && matches!(value, Value::Block(_)),
        )),
        Entry::Bare(Value::Atom(name) | Value::Tagged(name, _)) => Some((name, false)),
        Entry::Bare(Value::Block(_)) => None,
    }
}

// Exact predicate/control names implemented by the current triggers::eval_entry.
// Do not let explicit scripted selections shadow any existing projection.
fn reserved_name(key: &str) -> bool {
    matches!(
        key,
        "AND"
            | "and"
            | "OR"
            | "or"
            | "NOT"
            | "not"
            | "check_variable"
            | "date"
            | "always"
            | "has_dlc"
            | "has_global_flag"
            | "has_stability"
            | "has_war_support"
            | "has_manpower"
            | "num_divisions"
            | "has_fuel"
            | "fuel_ratio"
            | "surrender_progress"
            | "num_of_controlled_states"
            | "num_of_factories"
            | "num_of_civilian_factories"
            | "num_of_military_factories"
            | "num_of_naval_factories"
            | "tag"
            | "original_tag"
            | "has_completed_focus"
            | "controls_state"
            | "has_war"
            | "is_in_faction"
            | "is_faction_leader"
            | "is_in_faction_with"
            | "is_subject"
            | "is_subject_of"
            | "has_war_with"
            | "has_capitulated"
            | "has_civil_war"
            | "is_major"
            | "is_ai"
            | "has_guaranteed"
            | "has_military_access_to"
            | "has_non_aggression_pact_with"
            | "is_neighbor_of"
            | "has_government"
            | "has_country_flag"
            | "has_idea"
            | "has_tech"
            | "state"
            | "is_owned_by"
            | "is_core_of"
            | "is_claimed_by"
            | "has_state_flag"
            | "has_state_category"
    )
}

fn parameter_token(token: &str) -> bool {
    token.contains('$') || token.contains("[[") || token.contains("]]")
}

fn parameterized_value(value: &Value) -> bool {
    match value {
        Value::Atom(atom) => parameter_token(atom),
        Value::Block(entries) => parameterized(entries),
        Value::Tagged(tag, entries) => parameter_token(tag) || parameterized(entries),
    }
}

fn parameterized(entries: &[Entry]) -> bool {
    entries.iter().any(|entry| match entry {
        Entry::Assign { key, op, value } => {
            parameter_token(key) || parameter_token(op) || parameterized_value(value)
        }
        Entry::Bare(value) => parameterized_value(value),
    })
}

fn literal_call(entry: &Entry) -> Option<&str> {
    match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(value),
        } if op == "=" && value == "yes" && literal_name(key) => Some(key),
        _ => None,
    }
}

impl ScriptedTriggerCatalog {
    pub fn attempted_count(&self) -> usize {
        self.attempted.len()
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn definitions(&self) -> &[DefinitionRef] {
        &self.definitions
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn add_text(&mut self, path: &Path, text: &str) -> Result<(), IndexError> {
        let path = source_path(path).ok_or(IndexError::InvalidSource)?;
        if !self.attempted.insert(path.clone()) {
            return Err(IndexError::DuplicateSource);
        }
        let tree = match script::parse(text) {
            Ok(tree) => tree,
            Err(error) => {
                self.diagnostics.push(Diagnostic {
                    path,
                    error: error.clone(),
                });
                return Err(IndexError::Parse(error));
            }
        };
        for (root_index, entry) in tree.iter().enumerate() {
            if let Some((name, valid_shape)) = named_entry(entry) {
                self.definitions.push(DefinitionRef {
                    path: path.clone(),
                    root_index,
                    name: name.into(),
                    valid_shape,
                });
            }
        }
        self.files.insert(path, tree);
        Ok(())
    }

    /// Direct regular UTF-8 .txt sources only, sorted for reproducibility,
    /// not as a model of the game's definition precedence.
    pub fn load_original(root: &Path) -> Result<Self, String> {
        let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
        let directory = root.join("common/scripted_triggers");
        let canonical_directory = fs::canonicalize(&directory).map_err(|e| e.to_string())?;
        if !canonical_directory.starts_with(&root) {
            return Err("scripted_triggers directory escapes installation root".into());
        }
        let mut paths = Vec::new();
        for item in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let name = PathBuf::from(item.file_name());
            if item.file_type().map_err(|e| e.to_string())?.is_file()
                && name
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
            {
                paths.push((
                    Path::new("common/scripted_triggers").join(name),
                    item.path(),
                ));
            }
        }
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        let mut catalog = Self::default();
        for (relative, absolute) in paths {
            let text = fs::canonicalize(absolute)
                .map_err(|e| e.to_string())
                .and_then(|canonical| {
                    if canonical.parent() != Some(canonical_directory.as_path()) {
                        return Err("scripted-trigger source escapes selected directory".into());
                    }
                    fs::read_to_string(canonical).map_err(|e| e.to_string())
                });
            match text {
                Ok(text) => match catalog.add_text(&relative, &text) {
                    Ok(()) | Err(IndexError::Parse(_)) => {}
                    Err(other) => return Err(format!("{}: {other:?}", relative.display())),
                },
                Err(error) => {
                    catalog.attempted.insert(relative.clone());
                    catalog.diagnostics.push(Diagnostic {
                        path: relative,
                        error,
                    });
                }
            }
        }
        Ok(catalog)
    }

    /// Resolve one unique ordinary top-level block in precisely the supplied
    /// file. Trigger inversion via no-calls and substitution are unimplemented.
    pub fn resolve(&self, path: &Path, call: &Entry) -> Result<ResolvedTrigger<'_>, ResolveError> {
        let path = source_path(path).ok_or(ResolveError::InvalidSource)?;
        let name = literal_call(call).ok_or(ResolveError::InvalidCall)?;
        if reserved_name(name) {
            return Err(ResolveError::ReservedName);
        }
        let file = self.files.get(&path).ok_or_else(|| {
            if self.attempted.contains(&path) {
                ResolveError::UnparsedSource
            } else {
                ResolveError::MissingSource
            }
        })?;
        let mut matching = self
            .definitions
            .iter()
            .filter(|definition| definition.path == path && definition.name == name);
        let definition = matching.next().ok_or(ResolveError::MissingDefinition)?;
        let count = 1 + matching.count();
        if count != 1 {
            return Err(ResolveError::DuplicateDefinition { count });
        }
        if !definition.valid_shape {
            return Err(ResolveError::InvalidDefinition);
        }
        let Some(Entry::Assign {
            value: Value::Block(body),
            ..
        }) = file.get(definition.root_index)
        else {
            return Err(ResolveError::InvalidDefinition);
        };
        if parameterized(body) {
            return Err(ResolveError::ParameterizedDefinition);
        }
        Ok(ResolvedTrigger { definition, body })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerInvocation {
    pub definition: DefinitionRef,
    pub site: ExpansionLocation,
    /// Path of the synthetic single AND wrapper replacing this call.
    pub output_path: Vec<usize>,
}

#[derive(Debug)]
pub struct ExpandedTriggers {
    pub entries: Vec<Entry>,
    pub invocations: Vec<TriggerInvocation>,
    origins: BTreeMap<Vec<usize>, ExpansionLocation>,
    usage: ExpansionUsage,
}

impl ExpandedTriggers {
    pub fn origin_at(&self, path: &[usize]) -> Option<&ExpansionLocation> {
        self.origins.get(path)
    }
    pub fn usage(&self) -> ExpansionUsage {
        self.usage
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerExpansionError {
    InvalidLimits,
    Resolution {
        name: String,
        source: PathBuf,
        reason: ResolveError,
    },
    UnselectedCall {
        name: String,
        at: ExpansionLocation,
    },
    InvalidCall {
        name: String,
        at: ExpansionLocation,
    },
    DynamicCall {
        at: ExpansionLocation,
    },
    EmptyDefinition {
        name: String,
        at: ExpansionLocation,
    },
    Cycle {
        name: String,
        at: ExpansionLocation,
    },
    LimitExceeded {
        limit: ExpansionLimit,
        at: ExpansionLocation,
    },
}

fn limits_valid(limits: ExpansionLimits) -> bool {
    (1..=1024).contains(&limits.max_calls)
        && (1..=32).contains(&limits.max_call_depth)
        && (1..=65_536).contains(&limits.max_entries)
        && (1..=256).contains(&limits.max_ast_depth)
        && (1..=8 * 1024 * 1024).contains(&limits.max_text_bytes)
}

fn logical_block(key: &str, op: &str, value: &Value) -> bool {
    op == "="
        && matches!(key, "AND" | "and" | "OR" | "or" | "NOT" | "not")
        && matches!(value, Value::Block(_))
}

fn child(path: &[usize], index: usize) -> Vec<usize> {
    let mut next = path.to_vec();
    next.push(index);
    next
}

struct Expansion<'a> {
    selected: BTreeMap<String, ResolvedTrigger<'a>>,
    known: BTreeSet<&'a str>,
    limits: ExpansionLimits,
    usage: ExpansionUsage,
    invocations: Vec<TriggerInvocation>,
    active: Vec<usize>,
    origins: BTreeMap<Vec<usize>, ExpansionLocation>,
}

impl ScriptedTriggerCatalog {
    /// Expand only caller-selected parameterless yes-calls in exact logical
    /// lists. A scripted trigger body is one conjunction: wrap it as one AND
    /// predicate so OR and HOI4 NOT (NOR) never see its children flattened.
    /// Other block contexts remain opaque, including scope selectors, unknown
    /// handlers and ordinary trigger operands. No automatic evaluation.
    pub fn expand(
        &self,
        entries: &[Entry],
        selections: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<ExpandedTriggers, TriggerExpansionError> {
        if !limits_valid(limits) || selections.len() > 1024 {
            return Err(TriggerExpansionError::InvalidLimits);
        }
        let mut selected = BTreeMap::new();
        for (name, path) in selections {
            let call = Entry::Assign {
                key: name.clone(),
                op: "=".into(),
                value: Value::Atom("yes".into()),
            };
            let resolved =
                self.resolve(path, &call)
                    .map_err(|reason| TriggerExpansionError::Resolution {
                        name: name.clone(),
                        source: path.clone(),
                        reason,
                    })?;
            selected.insert(name.clone(), resolved);
        }
        let mut expansion = Expansion {
            selected,
            known: self.definitions.iter().map(|d| d.name.as_str()).collect(),
            limits,
            usage: ExpansionUsage::default(),
            invocations: Vec::new(),
            active: Vec::new(),
            origins: BTreeMap::new(),
        };
        let entries = expansion.list(entries, OriginTree::Input, &[], &[], true)?;
        Ok(ExpandedTriggers {
            entries,
            invocations: expansion.invocations,
            origins: expansion.origins,
            usage: expansion.usage,
        })
    }
}

impl Expansion<'_> {
    fn limit(&self, limit: ExpansionLimit, at: &ExpansionLocation) -> TriggerExpansionError {
        TriggerExpansionError::LimitExceeded {
            limit,
            at: at.clone(),
        }
    }

    fn charge(
        &mut self,
        bytes: usize,
        at: &ExpansionLocation,
    ) -> Result<(), TriggerExpansionError> {
        let total = self
            .usage
            .text_bytes
            .checked_add(bytes)
            .ok_or_else(|| self.limit(ExpansionLimit::TextBytes, at))?;
        if total > self.limits.max_text_bytes {
            return Err(self.limit(ExpansionLimit::TextBytes, at));
        }
        self.usage.text_bytes = total;
        Ok(())
    }

    fn record(
        &mut self,
        at: &ExpansionLocation,
        path: &[usize],
    ) -> Result<(), TriggerExpansionError> {
        if self.usage.entries >= self.limits.max_entries {
            return Err(self.limit(ExpansionLimit::Entries, at));
        }
        if path.len() > self.limits.max_ast_depth {
            return Err(self.limit(ExpansionLimit::AstDepth, at));
        }
        self.usage.entries += 1;
        self.usage.max_ast_depth = self.usage.max_ast_depth.max(path.len());
        self.origins.insert(path.to_vec(), at.clone());
        Ok(())
    }

    fn list(
        &mut self,
        entries: &[Entry],
        tree: OriginTree,
        source_parent: &[usize],
        output_parent: &[usize],
        logical: bool,
    ) -> Result<Vec<Entry>, TriggerExpansionError> {
        if entries.len() > self.limits.max_entries.saturating_sub(self.usage.entries) {
            return Err(self.limit(
                ExpansionLimit::Entries,
                &ExpansionLocation {
                    tree,
                    path: source_parent.to_vec(),
                },
            ));
        }
        let mut result = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            let at = ExpansionLocation {
                tree,
                path: child(source_parent, i),
            };
            result.push(self.entry(entry, at, &child(output_parent, i), logical)?);
        }
        Ok(result)
    }

    fn entry(
        &mut self,
        entry: &Entry,
        at: ExpansionLocation,
        path: &[usize],
        logical: bool,
    ) -> Result<Entry, TriggerExpansionError> {
        if logical {
            // Existing logical controls have their original meaning even when
            // a catalog contains a malformed declaration with that name.
            if let Some((name, _)) = named_entry(entry)
                && !reserved_name(name)
            {
                if self.known.contains(name) || self.selected.contains_key(name) {
                    if !self.selected.contains_key(name) {
                        return Err(TriggerExpansionError::UnselectedCall {
                            name: name.into(),
                            at,
                        });
                    }
                    if literal_call(entry) != Some(name) {
                        return Err(TriggerExpansionError::InvalidCall {
                            name: name.into(),
                            at,
                        });
                    }
                    return self.invoke(name, at, path);
                }
                if parameter_token(name)
                    || matches!(entry,Entry::Assign{value:Value::Atom(_),..} if !literal_name(name))
                {
                    return Err(TriggerExpansionError::DynamicCall { at });
                }
            }
        }
        self.record(&at, path)?;
        match entry {
            Entry::Assign { key, op, value } => {
                self.charge(key.len() + op.len(), &at)?;
                Ok(Entry::Assign {
                    key: key.clone(),
                    op: op.clone(),
                    value: self.value(
                        value,
                        &at,
                        path,
                        logical && logical_block(key, op, value),
                    )?,
                })
            }
            Entry::Bare(value) => Ok(Entry::Bare(self.value(value, &at, path, false)?)),
        }
    }

    fn value(
        &mut self,
        value: &Value,
        at: &ExpansionLocation,
        path: &[usize],
        logical: bool,
    ) -> Result<Value, TriggerExpansionError> {
        match value {
            Value::Atom(atom) => {
                self.charge(atom.len(), at)?;
                Ok(Value::Atom(atom.clone()))
            }
            Value::Block(entries) => Ok(Value::Block(
                self.list(entries, at.tree, &at.path, path, logical)?,
            )),
            Value::Tagged(tag, entries) => {
                self.charge(tag.len(), at)?;
                Ok(Value::Tagged(
                    tag.clone(),
                    self.list(entries, at.tree, &at.path, path, false)?,
                ))
            }
        }
    }

    fn invoke(
        &mut self,
        name: &str,
        at: ExpansionLocation,
        path: &[usize],
    ) -> Result<Entry, TriggerExpansionError> {
        let resolved =
            self.selected
                .get(name)
                .ok_or_else(|| TriggerExpansionError::UnselectedCall {
                    name: name.into(),
                    at: at.clone(),
                })?;
        let definition = resolved.definition;
        let body = resolved.body;
        if body.is_empty() {
            return Err(TriggerExpansionError::EmptyDefinition {
                name: name.into(),
                at,
            });
        }
        if self.active.iter().any(|id| {
            let previous = &self.invocations[*id].definition;
            previous.path == definition.path && previous.root_index == definition.root_index
        }) {
            return Err(TriggerExpansionError::Cycle {
                name: name.into(),
                at,
            });
        }
        if self.usage.calls >= self.limits.max_calls {
            return Err(self.limit(ExpansionLimit::Calls, &at));
        }
        if self.active.len() >= self.limits.max_call_depth {
            return Err(self.limit(ExpansionLimit::CallDepth, &at));
        }
        self.record(&at, path)?;
        // Charge the wrapper's actual payload plus per-invocation provenance.
        self.charge(
            "AND".len() + 1 + definition.name.len() + definition.path.as_os_str().len(),
            &at,
        )?;
        let id = self.invocations.len();
        self.invocations.push(TriggerInvocation {
            definition: definition.clone(),
            site: at,
            output_path: path.to_vec(),
        });
        self.usage.calls += 1;
        self.active.push(id);
        self.usage.max_call_depth = self.usage.max_call_depth.max(self.active.len());
        let body = self.list(body, OriginTree::Invocation(id), &[], path, true)?;
        self.active.pop();
        Ok(Entry::Assign {
            key: "AND".into(),
            op: "=".into(),
            value: Value::Block(body),
        })
    }
}
