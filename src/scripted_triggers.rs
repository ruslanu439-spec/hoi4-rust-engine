//! Read-only, explicitly selected scripted triggers. No launcher/mod order,
//! argument substitution or scope routing is inferred.
use crate::{
    script::{self, Entry, Value},
    scripted_effects::{
        ExpandedEffects, ExpansionLimit, ExpansionLimits, ExpansionLocation, ExpansionUsage,
        Invocation as EffectInvocation, OriginTree,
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
    /// Original unnegated definition; apply polarity only via expansion.
    pub body: &'a [Entry],
    /// The exact literal call was = no.
    pub negated: bool,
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
            | "custom_override_tooltip"
            | "custom_trigger_tooltip"
            | "check_variable"
            | "date"
            | "always"
            | "has_dlc"
            | "has_global_flag"
            | "has_stability"
            | "has_war_support"
            | "has_manpower"
            | "amount_research_slots"
            | "original_research_slots"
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
            | "has_cosmetic_tag"
            | "has_country_flag"
            | "has_idea"
            | "has_tech"
            | "state"
            | "is_owned_by"
            | "is_fully_controlled_by"
            | "is_core_of"
            | "is_claimed_by"
            | "has_state_flag"
            | "has_state_category"
            | "has_dynamic_modifier"
            | "has_country_leader"
            | "has_political_power"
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

fn literal_call(entry: &Entry) -> Option<(&str, bool)> {
    match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(value),
        } if op == "=" && matches!(value.as_str(), "yes" | "no") && literal_name(key) => {
            Some((key, value == "no"))
        }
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
    /// file. Returns literal call polarity separately from the raw body.
    pub fn resolve(&self, path: &Path, call: &Entry) -> Result<ResolvedTrigger<'_>, ResolveError> {
        let path = source_path(path).ok_or(ResolveError::InvalidSource)?;
        let (name, negated) = literal_call(call).ok_or(ResolveError::InvalidCall)?;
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
        Ok(ResolvedTrigger {
            definition,
            body,
            negated,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerInvocation {
    pub definition: DefinitionRef,
    pub site: ExpansionLocation,
    /// The exact literal call was = no.
    pub negated: bool,
    /// Path of the synthetic AND (yes) or NOT (no) replacing this call.
    /// Negative calls also contain one synthetic AND child.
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
    MalformedTooltip {
        at: ExpansionLocation,
    },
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

/// Failure provenance is owned; no partial logical AST is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerExpansionFailure {
    pub error: TriggerExpansionError,
    pub invocations: Vec<TriggerInvocation>,
    pub active_invocations: Vec<usize>,
    pub usage: ExpansionUsage,
}

impl From<TriggerExpansionError> for TriggerExpansionFailure {
    fn from(error: TriggerExpansionError) -> Self {
        Self {
            error,
            invocations: Vec::new(),
            active_invocations: Vec::new(),
            usage: ExpansionUsage::default(),
        }
    }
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
    /// Expand only caller-selected parameterless yes/no-calls in exact logical
    /// lists. A scripted trigger body is one conjunction: wrap it as one AND
    /// predicate so OR and HOI4 NOT (NOR) never see its children flattened.
    /// A negative call wraps that AND in a single NOT, rather than applying
    /// NOR individually to its children (stock DEN_aat and FIN_lone_wolf idioms).
    /// Exact custom tooltip predicates preserve metadata and expand only
    /// their conjunctive predicate children.
    /// Other block contexts remain opaque, including scope selectors, unknown
    /// handlers and ordinary trigger operands. No automatic evaluation.
    pub fn expand(
        &self,
        entries: &[Entry],
        selections: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<ExpandedTriggers, TriggerExpansionError> {
        self.expand_with_diagnostics(entries, selections, limits)
            .map_err(|failure| failure.error)
    }

    pub fn expand_with_diagnostics(
        &self,
        entries: &[Entry],
        selections: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<ExpandedTriggers, TriggerExpansionFailure> {
        if !limits_valid(limits) || selections.len() > 1024 {
            return Err(TriggerExpansionError::InvalidLimits.into());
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
        match expansion.list(entries, OriginTree::Input, &[], &[], true) {
            Ok(entries) => Ok(ExpandedTriggers {
                entries,
                invocations: expansion.invocations,
                origins: expansion.origins,
                usage: expansion.usage,
            }),
            Err(error) => Err(TriggerExpansionFailure {
                error,
                invocations: expansion.invocations,
                active_invocations: expansion.active,
                usage: expansion.usage,
            }),
        }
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
        if logical
            && let Some((name, _)) = named_entry(entry)
            && crate::triggers::predicate_tooltip_name(name)
        {
            let Entry::Assign {
                key,
                op,
                value: Value::Block(body),
            } = entry
            else {
                return Err(TriggerExpansionError::MalformedTooltip { at });
            };
            if op != "=" {
                return Err(TriggerExpansionError::MalformedTooltip { at });
            }
            // Bound the direct source list before scanning metadata. One
            // entry is required for the wrapper itself.
            if body.len() >= self.limits.max_entries.saturating_sub(self.usage.entries) {
                return Err(self.limit(ExpansionLimit::Entries, &at));
            }
            if !crate::triggers::predicate_tooltip_valid(body) {
                return Err(TriggerExpansionError::MalformedTooltip { at });
            }
            self.record(&at, path)?;
            self.charge(key.len() + op.len(), &at)?;
            let mut projected = Vec::new();
            for (index, entry) in body.iter().enumerate() {
                let origin = ExpansionLocation {
                    tree: at.tree,
                    path: child(&at.path, index),
                };
                // Metadata itself is exact and opaque even when its name
                // happens to match a caller-selected scripted trigger.
                let predicate = crate::triggers::predicate_tooltip_metadata(entry).is_none();
                projected.push(self.entry(entry, origin, &child(path, index), predicate)?);
            }
            return Ok(Entry::Assign {
                key: key.clone(),
                op: op.clone(),
                value: Value::Block(projected),
            });
        }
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
                    let Some((literal, negated)) = literal_call(entry) else {
                        return Err(TriggerExpansionError::InvalidCall {
                            name: name.into(),
                            at,
                        });
                    };
                    debug_assert_eq!(literal, name);
                    return self.invoke(name, negated, at, path);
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
        negated: bool,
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
        // Charge every synthetic wrapper and per-invocation provenance.
        // Both wrappers of a negative invocation point to the original call.
        let and_path = if negated {
            self.charge("NOT=".len(), &at)?;
            let inner = child(path, 0);
            self.record(&at, &inner)?;
            inner
        } else {
            path.to_vec()
        };
        self.charge(
            "AND=".len() + definition.name.len() + definition.path.as_os_str().len(),
            &at,
        )?;
        let id = self.invocations.len();
        self.invocations.push(TriggerInvocation {
            definition: definition.clone(),
            site: at,
            negated,
            output_path: path.to_vec(),
        });
        self.usage.calls += 1;
        self.active.push(id);
        self.usage.max_call_depth = self.usage.max_call_depth.max(self.active.len());
        let body = self.list(body, OriginTree::Invocation(id), &[], &and_path, true)?;
        self.active.pop();
        let conjunction = Entry::Assign {
            key: "AND".into(),
            op: "=".into(),
            value: Value::Block(body),
        };
        Ok(if negated {
            Entry::Assign {
                key: "NOT".into(),
                op: "=".into(),
                value: Value::Block(vec![conjunction]),
            }
        } else {
            conjunction
        })
    }
}

/// Provenance for one transformed IF/ELSE_IF predicate list. Invocation IDs
/// are local to this limit. Input origins are relative to the original limit
/// list; prefix them with limit_path to recover the effect-side origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLimit {
    pub limit_path: Vec<usize>,
    pub invocations: Vec<TriggerInvocation>,
    pub usage: ExpansionUsage,
    origins: BTreeMap<Vec<usize>, ExpansionLocation>,
}

impl PreparedLimit {
    pub fn origin_at(&self, relative_path: &[usize]) -> Option<&ExpansionLocation> {
        self.origins.get(relative_path)
    }
}

/// The original effect expansion is owned and only its limit predicate bodies
/// have been replaced one-for-one. Existing effect provenance and construction
/// usage stay untouched. Usage here is the conservative combined budget:
/// original charges plus each predicate re-clone/expansion.
#[derive(Debug)]
pub struct PreparedEffectLimits {
    pub expanded: ExpandedEffects,
    pub predicates: Vec<PreparedLimit>,
    pub usage: ExpansionUsage,
}

impl PreparedEffectLimits {
    pub fn predicate_at(&self, output_path: &[usize]) -> Option<&PreparedLimit> {
        self.predicates
            .iter()
            .find(|limit| output_path.starts_with(&limit.limit_path))
    }

    pub fn predicate_for_branch(&self, branch_path: &[usize]) -> Option<&PreparedLimit> {
        self.predicates.iter().find(|limit| {
            limit.limit_path.len() == branch_path.len() + 1
                && limit.limit_path.starts_with(branch_path)
        })
    }

    pub fn trigger_origin_at(
        &self,
        output_path: &[usize],
    ) -> Option<(&PreparedLimit, &ExpansionLocation)> {
        let limit = self.predicate_at(output_path)?;
        let origin = limit.origin_at(&output_path[limit.limit_path.len()..])?;
        Some((limit, origin))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PredicatePrepareError {
    InvalidLimits,
    MalformedControl {
        path: Vec<usize>,
    },
    MissingEffectOrigin {
        path: Vec<usize>,
    },
    Selection {
        failure: TriggerExpansionFailure,
    },
    TriggerExpansion {
        limit_path: Vec<usize>,
        failure: TriggerExpansionFailure,
    },
    LimitExceeded {
        limit: ExpansionLimit,
        limit_path: Vec<usize>,
    },
}

fn effect_control(entry: &Entry) -> Option<&str> {
    let Entry::Assign { key, .. } = entry else {
        return None;
    };
    Some(match key.as_str() {
        "IF" => "if",
        "ELSE_IF" => "else_if",
        "ELSE" => "else",
        key => key,
    })
}

fn effect_assignment(entry: &Entry) -> Option<(&str, &str, &Value)> {
    match entry {
        Entry::Assign { key, op, value } => Some((key, op, value)),
        _ => None,
    }
}

fn validate_effect_ladder(
    entries: &[Entry],
    parent: &[usize],
    offset: usize,
) -> Result<(), PredicatePrepareError> {
    let error = |index| PredicatePrepareError::MalformedControl {
        path: child(parent, offset + index),
    };
    let mut i = 0;
    while i < entries.len() {
        if crate::scripted_effects::wrapper_shape(&entries[i]) == Some(false) {
            return Err(error(i));
        }
        match effect_control(&entries[i]) {
            Some("if") => {
                let mut end = i + 1;
                while entries
                    .get(end)
                    .and_then(effect_control)
                    .is_some_and(|kind| matches!(kind, "else_if" | "else"))
                {
                    end += 1;
                }
                for (index, branch) in entries.iter().enumerate().take(end).skip(i) {
                    let Some((_, "=", Value::Block(body))) = effect_assignment(branch) else {
                        return Err(error(index));
                    };
                    let is_else = effect_control(branch) == Some("else");
                    if is_else && index + 1 != end {
                        return Err(error(index));
                    }
                    let mut limits = 0;
                    for entry in body {
                        match effect_assignment(entry) {
                            Some(("LIMIT", ..)) => return Err(error(index)),
                            Some(("limit", "=", Value::Block(_))) => limits += 1,
                            Some(("limit", ..)) => return Err(error(index)),
                            _ => {}
                        }
                    }
                    if (is_else && limits != 0) || (!is_else && limits != 1) {
                        return Err(error(index));
                    }
                }
                i = end;
            }
            Some("else_if" | "else" | "limit" | "LIMIT") => return Err(error(i)),
            _ => i += 1,
        }
    }
    Ok(())
}

fn check_combined(
    usage: ExpansionUsage,
    limits: ExpansionLimits,
    path: &[usize],
) -> Result<(), PredicatePrepareError> {
    for (used, max, limit) in [
        (usage.calls, limits.max_calls, ExpansionLimit::Calls),
        (usage.entries, limits.max_entries, ExpansionLimit::Entries),
        (
            usage.text_bytes,
            limits.max_text_bytes,
            ExpansionLimit::TextBytes,
        ),
        (
            usage.max_call_depth,
            limits.max_call_depth,
            ExpansionLimit::CallDepth,
        ),
        (
            usage.max_ast_depth,
            limits.max_ast_depth,
            ExpansionLimit::AstDepth,
        ),
    ] {
        if used > max {
            return Err(PredicatePrepareError::LimitExceeded {
                limit,
                limit_path: path.to_vec(),
            });
        }
    }
    Ok(())
}

struct LimitPreparation<'a> {
    catalog: &'a ScriptedTriggerCatalog,
    selections: &'a BTreeMap<String, PathBuf>,
    limits: ExpansionLimits,
    usage: ExpansionUsage,
    effect_origins: BTreeMap<&'a [usize], &'a ExpansionLocation>,
    effects: &'a [EffectInvocation],
    predicates: Vec<PreparedLimit>,
}

impl ScriptedTriggerCatalog {
    /// Stage trigger-only expansion inside exact supported IF/ELSE_IF limit
    /// members of a fresh owned scripted-effect expansion. Revalidate the
    /// effect-list control shapes even though normal expansion already does.
    /// Exact hidden_effect and custom_override_tooltip executable lists remain
    /// same-scope; presentation-only tooltip and unknown
    /// scope/operand blocks remain untouched. Any failure consumes the
    /// candidate without returning a partially modified AST.
    pub fn expand_effect_limits(
        &self,
        mut expanded: ExpandedEffects,
        selections: &BTreeMap<String, PathBuf>,
        total_limits: ExpansionLimits,
    ) -> Result<PreparedEffectLimits, PredicatePrepareError> {
        if !limits_valid(total_limits) {
            return Err(PredicatePrepareError::InvalidLimits);
        }
        let initial = expanded.usage();
        check_combined(initial, total_limits, &[])?;
        // Validate explicit selection even for an effect containing no limits.
        self.expand_with_diagnostics(&[], selections, total_limits)
            .map_err(|failure| PredicatePrepareError::Selection { failure })?;
        let (predicates, usage) = {
            let origins = expanded
                .origins
                .iter()
                .map(|origin| (origin.output_path.as_slice(), &origin.source))
                .collect();
            let mut preparation = LimitPreparation {
                catalog: self,
                selections,
                limits: total_limits,
                usage: initial,
                effect_origins: origins,
                effects: &expanded.invocations,
                predicates: Vec::new(),
            };
            preparation.list(&mut expanded.entries, &[], 0)?;
            (preparation.predicates, preparation.usage)
        };
        Ok(PreparedEffectLimits {
            expanded,
            predicates,
            usage,
        })
    }
}

impl LimitPreparation<'_> {
    fn effect_call_depth(&self, path: &[usize]) -> Result<usize, PredicatePrepareError> {
        let error = || PredicatePrepareError::MissingEffectOrigin {
            path: path.to_vec(),
        };
        let mut tree = self.effect_origins.get(path).ok_or_else(error)?.tree;
        for depth in 0..=self.effects.len() {
            match tree {
                OriginTree::Input => return Ok(depth),
                OriginTree::Invocation(id) => {
                    tree = self.effects.get(id).ok_or_else(error)?.site.tree
                }
            }
        }
        Err(error())
    }

    fn list(
        &mut self,
        entries: &mut [Entry],
        parent: &[usize],
        offset: usize,
    ) -> Result<(), PredicatePrepareError> {
        validate_effect_ladder(entries, parent, offset)?;
        for (index, entry) in entries.iter_mut().enumerate() {
            let kind = match effect_control(entry) {
                Some("if" | "else_if") => 1,
                Some("else" | "hidden_effect") => 2,
                Some("custom_override_tooltip") => 3,
                _ => continue,
            };
            let path = child(parent, offset + index);
            let Entry::Assign {
                value: Value::Block(body),
                ..
            } = entry
            else {
                return Err(PredicatePrepareError::MalformedControl { path });
            };
            if kind == 2 {
                self.list(body, &path, 0)?;
            } else if kind == 3 {
                let (start, end) =
                    crate::effects::override_effect_tooltip_body(body).ok_or_else(|| {
                        PredicatePrepareError::MalformedControl { path: path.clone() }
                    })?;
                self.list(&mut body[start..end], &path, start)?;
            } else {
                let limit_index = body
                    .iter()
                    .position(|entry| {
                        matches!(
                            effect_assignment(entry),
                            Some(("limit", "=", Value::Block(_)))
                        )
                    })
                    .ok_or_else(|| PredicatePrepareError::MalformedControl {
                        path: path.clone(),
                    })?;
                let (before, rest) = body.split_at_mut(limit_index);
                let (limit, after) = rest.split_first_mut().ok_or_else(|| {
                    PredicatePrepareError::MalformedControl { path: path.clone() }
                })?;
                self.list(before, &path, 0)?;
                let limit_path = child(&path, limit_index);
                let Entry::Assign {
                    value: Value::Block(predicates),
                    ..
                } = limit
                else {
                    return Err(PredicatePrepareError::MalformedControl { path: limit_path });
                };
                self.prepare_limit(predicates, limit_path)?;
                self.list(after, &path, limit_index + 1)?;
            }
        }
        Ok(())
    }

    fn prepare_limit(
        &mut self,
        predicates: &mut Vec<Entry>,
        path: Vec<usize>,
    ) -> Result<(), PredicatePrepareError> {
        let effect_depth = self.effect_call_depth(&path)?;
        // Individual expansion requires positive limits. Zero remaining budget
        // can admit only truly zero consumption (checked below), never a
        // further charge. Depth is absolute in the prepared effect AST.
        let remaining = ExpansionLimits {
            max_calls: self
                .limits
                .max_calls
                .saturating_sub(self.usage.calls)
                .max(1),
            max_entries: self
                .limits
                .max_entries
                .saturating_sub(self.usage.entries)
                .max(1),
            max_text_bytes: self
                .limits
                .max_text_bytes
                .saturating_sub(self.usage.text_bytes)
                .max(1),
            max_call_depth: self
                .limits
                .max_call_depth
                .saturating_sub(effect_depth)
                .max(1),
            max_ast_depth: self.limits.max_ast_depth.saturating_sub(path.len()).max(1),
        };
        let expanded = self
            .catalog
            .expand_with_diagnostics(predicates, self.selections, remaining)
            .map_err(|failure| PredicatePrepareError::TriggerExpansion {
                limit_path: path.clone(),
                failure,
            })?;
        let used = expanded.usage();
        let combined = ExpansionUsage {
            calls: self.usage.calls.saturating_add(used.calls),
            entries: self.usage.entries.saturating_add(used.entries),
            text_bytes: self.usage.text_bytes.saturating_add(used.text_bytes),
            max_call_depth: self
                .usage
                .max_call_depth
                .max(effect_depth.saturating_add(used.max_call_depth)),
            max_ast_depth: self
                .usage
                .max_ast_depth
                .max(path.len().saturating_add(used.max_ast_depth)),
        };
        check_combined(combined, self.limits, &path)?;
        *predicates = expanded.entries;
        self.predicates.push(PreparedLimit {
            limit_path: path,
            invocations: expanded.invocations,
            usage: used,
            origins: expanded.origins,
        });
        self.usage = combined;
        Ok(())
    }
}
