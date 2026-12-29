//! Explicit, read-only scripted-effect selection. This catalog does not model
//! the game's load order, mod overrides, argument substitution, call stacks,
//! nested scripted-effect dispatch, or automatic execution.
use crate::{
    effects::{self, HaltReason, RuntimeFacts},
    script::{self, Entry, Value},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionRef {
    /// Root-relative selected source under common/scripted_effects.
    pub path: PathBuf,
    /// Exact zero-based top-level AST entry, including invalid/repeated names.
    pub root_index: usize,
    pub name: String,
    /// Literal identifier, equality assignment and ordinary block only.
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
pub struct ResolvedEffect<'a> {
    pub definition: &'a DefinitionRef,
    /// Original complete AST body; no argument expansion or edits.
    pub body: &'a [Entry],
}

#[derive(Debug)]
pub struct Preview {
    pub definition: DefinitionRef,
    pub applied: usize,
    pub selected_branches: usize,
    pub projected: RuntimeFacts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    Resolve(ResolveError),
    /// Supported-prefix count is diagnostic only: no partly projected state
    /// is returned and neither original local nor global facts are changed.
    Halt {
        reason: HaltReason,
        path: Vec<usize>,
        attempted_applied: usize,
        selected_branches: usize,
    },
}

#[derive(Debug)]
struct SourceFile {
    ast: Vec<Entry>,
}

#[derive(Debug, Default)]
pub struct ScriptedEffectCatalog {
    attempted: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, SourceFile>,
    definitions: Vec<DefinitionRef>,
    diagnostics: Vec<Diagnostic>,
}

fn literal_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn selected_source(path: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        if let Component::Normal(name) = part {
            clean.push(name);
        } else {
            return None;
        }
    }
    (clean.parent() == Some(Path::new("common/scripted_effects"))
        && clean
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt")))
    .then_some(clean)
}

fn named_entry(entry: &Entry) -> Option<(&str, bool)> {
    match entry {
        Entry::Assign { key, op, value } => Some((
            key,
            op == "=" && literal_identifier(key) && matches!(value, Value::Block(_)),
        )),
        Entry::Bare(Value::Atom(name) | Value::Tagged(name, _)) => Some((name, false)),
        Entry::Bare(Value::Block(_)) => None,
    }
}

fn parameterized_value(value: &Value) -> bool {
    match value {
        Value::Atom(atom) => atom.contains('$'),
        Value::Block(entries) => parameterized(entries),
        Value::Tagged(tag, entries) => tag.contains('$') || parameterized(entries),
    }
}

fn parameterized(entries: &[Entry]) -> bool {
    // Any dollar-bearing script token is outside this no-substitution slice,
    // including one in an unselected branch. Comments are already excluded
    // by the strict structural parser.
    entries.iter().any(|entry| match entry {
        Entry::Assign { key, op, value } => {
            key.contains('$') || op.contains('$') || parameterized_value(value)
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
        } if op == "=" && value == "yes" && literal_identifier(key) => Some(key),
        _ => None,
    }
}

impl ScriptedEffectCatalog {
    pub fn attempted_count(&self) -> usize {
        self.attempted.len()
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// All preserved named top-level entries, including duplicate names and
    /// invalid shapes. This is an index, not an automatic dispatch table.
    pub fn definitions(&self) -> &[DefinitionRef] {
        &self.definitions
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Index a specific root-relative source once. Parse errors are recorded,
    /// and an unparsed source never supplies a partial definition.
    pub fn add_text(&mut self, path: &Path, text: &str) -> Result<(), IndexError> {
        let path = selected_source(path).ok_or(IndexError::InvalidSource)?;
        if !self.attempted.insert(path.clone()) {
            return Err(IndexError::DuplicateSource);
        }
        let ast = match script::parse(text) {
            Ok(ast) => ast,
            Err(error) => {
                self.diagnostics.push(Diagnostic {
                    path,
                    error: error.clone(),
                });
                return Err(IndexError::Parse(error));
            }
        };
        for (root_index, entry) in ast.iter().enumerate() {
            if let Some((name, valid_shape)) = named_entry(entry) {
                self.definitions.push(DefinitionRef {
                    path: path.clone(),
                    root_index,
                    name: name.into(),
                    valid_shape,
                });
            }
        }
        self.files.insert(path, SourceFile { ast });
        Ok(())
    }

    fn read_error(&mut self, path: PathBuf, error: String) {
        self.attempted.insert(path.clone());
        self.diagnostics.push(Diagnostic { path, error });
    }

    /// Read direct regular .txt files in the specified original installation.
    /// Sort filenames only for reproducibility; never apply an override order.
    /// A selected source's UTF-8 and strict AST must both be valid.
    pub fn load_original(root: &Path) -> Result<Self, String> {
        let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
        let directory = root.join("common/scripted_effects");
        let canonical_directory = fs::canonicalize(&directory).map_err(|e| e.to_string())?;
        if !canonical_directory.starts_with(&root) {
            return Err("scripted_effects directory escapes installation root".into());
        }
        let mut paths = Vec::new();
        for item in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let file_type = item.file_type().map_err(|e| e.to_string())?;
            let name = PathBuf::from(item.file_name());
            if file_type.is_file()
                && name
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
            {
                paths.push((Path::new("common/scripted_effects").join(name), item.path()));
            }
        }
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        let mut catalog = Self::default();
        for (relative, absolute) in paths {
            let text = fs::canonicalize(&absolute)
                .map_err(|e| e.to_string())
                .and_then(|canonical| {
                    if canonical.parent() != Some(canonical_directory.as_path()) {
                        return Err("scripted-effect source escapes selected directory".into());
                    }
                    fs::read_to_string(canonical).map_err(|e| e.to_string())
                });
            match text {
                Ok(text) => match catalog.add_text(&relative, &text) {
                    Ok(()) | Err(IndexError::Parse(_)) => {}
                    Err(other) => return Err(format!("{}: {other:?}", relative.display())),
                },
                Err(error) => catalog.read_error(relative, error),
            }
        }
        Ok(catalog)
    }

    /// Resolve a literal `name = yes` invocation against exactly the explicitly
    /// supplied file. Repetitions, malformed declarations, dynamic calls and
    /// parameterized bodies fail closed. No other file is consulted.
    pub fn resolve(&self, source: &Path, call: &Entry) -> Result<ResolvedEffect<'_>, ResolveError> {
        let source = selected_source(source).ok_or(ResolveError::InvalidSource)?;
        let name = literal_call(call).ok_or(ResolveError::InvalidCall)?;
        if wrapper_name(name) {
            return Err(ResolveError::ReservedName);
        }
        let file = self.files.get(&source).ok_or_else(|| {
            if self.attempted.contains(&source) {
                ResolveError::UnparsedSource
            } else {
                ResolveError::MissingSource
            }
        })?;
        let mut matching = self
            .definitions
            .iter()
            .filter(|d| d.path == source && d.name == name);
        let found = matching.next().ok_or(ResolveError::MissingDefinition)?;
        let count = 1 + matching.count();
        if count != 1 {
            return Err(ResolveError::DuplicateDefinition { count });
        }
        if !found.valid_shape {
            return Err(ResolveError::InvalidDefinition);
        }
        let Some(Entry::Assign {
            value: Value::Block(body),
            ..
        }) = file.ast.get(found.root_index)
        else {
            return Err(ResolveError::InvalidDefinition);
        };
        if parameterized(body) {
            return Err(ResolveError::ParameterizedDefinition);
        }
        Ok(ResolvedEffect {
            definition: found,
            body,
        })
    }

    /// Optional local preview of the resolved body only. Legacy effects run
    /// against a clone and immutable world-global observations. Unsupported
    /// nested calls, dynamic operands, scope transitions or global writers halt;
    /// no staged mutation is exposed on failure.
    pub fn preview(
        &self,
        source: &Path,
        call: &Entry,
        facts: &RuntimeFacts,
        global_flags: Option<&BTreeMap<String, bool>>,
    ) -> Result<Preview, PreviewError> {
        let resolved = self.resolve(source, call).map_err(PreviewError::Resolve)?;
        let mut projected = facts.clone();
        let report = match global_flags {
            Some(flags) => effects::execute_with_global_flags(resolved.body, &mut projected, flags),
            None => effects::execute(resolved.body, &mut projected),
        };
        if let Some(halt) = report.halt {
            return Err(PreviewError::Halt {
                reason: halt.reason,
                path: halt.path,
                attempted_applied: report.applied,
                selected_branches: report.selected_branches,
            });
        }
        Ok(Preview {
            definition: resolved.definition.clone(),
            applied: report.applied,
            selected_branches: report.selected_branches,
            projected,
        })
    }
}

/// The caller may make these limits smaller; hard ceilings prevent accidental
/// unbounded recursion, allocation, or even expansion of empty call trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionLimits {
    pub max_calls: usize,
    pub max_call_depth: usize,
    pub max_entries: usize,
    pub max_ast_depth: usize,
    pub max_text_bytes: usize,
}

impl Default for ExpansionLimits {
    fn default() -> Self {
        Self {
            max_calls: 256,
            max_call_depth: 16,
            max_entries: 16_384,
            max_ast_depth: 128,
            max_text_bytes: 1024 * 1024,
        }
    }
}

impl ExpansionLimits {
    fn valid(self) -> bool {
        (1..=1024).contains(&self.max_calls)
            && (1..=32).contains(&self.max_call_depth)
            && (1..=65_536).contains(&self.max_entries)
            && (1..=256).contains(&self.max_ast_depth)
            && (1..=8 * 1024 * 1024).contains(&self.max_text_bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpansionLimit {
    Calls,
    CallDepth,
    Entries,
    AstDepth,
    TextBytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginTree {
    Input,
    /// Index into the returned invocation table. That call's selected
    /// definition identifies the original file and top-level entry.
    Invocation(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpansionLocation {
    pub tree: OriginTree,
    /// Exact source AST indexes, relative to the input or definition body.
    pub path: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryOrigin {
    pub output_path: Vec<usize>,
    pub source: ExpansionLocation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub site: ExpansionLocation,
    pub definition: DefinitionRef,
    /// Parent effect list in the expanded AST.
    pub output_parent: Vec<usize>,
    /// The spliced entries, including an empty range for an empty call.
    pub output_range: std::ops::Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpansionError {
    InvalidLimits,
    InvalidBinding {
        name: String,
    },
    ReservedBinding {
        name: String,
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
    MalformedControl {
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

/// Exact budget consumption recorded by one expansion. Text bytes count the
/// cloned AST strings and invocation name/path payload charged by the existing
/// limiter, not total allocator memory. Depths are the maximum charged levels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpansionUsage {
    pub calls: usize,
    pub entries: usize,
    pub text_bytes: usize,
    pub max_call_depth: usize,
    pub max_ast_depth: usize,
}

/// Failed expansion with owned call provenance and the charged usage only.
/// Contains no partially expanded AST. The invocation table is indexed by
/// OriginTree::Invocation. Output ranges of active frames are not final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpansionFailure {
    pub error: ExpansionError,
    pub invocations: Vec<Invocation>,
    pub active_invocations: Vec<usize>,
    pub usage: ExpansionUsage,
}

impl From<ExpansionError> for ExpansionFailure {
    fn from(error: ExpansionError) -> Self {
        Self {
            error,
            invocations: Vec::new(),
            active_invocations: Vec::new(),
            usage: ExpansionUsage::default(),
        }
    }
}

#[derive(Debug)]
pub struct ExpandedEffects {
    pub entries: Vec<Entry>,
    pub origins: Vec<EntryOrigin>,
    pub invocations: Vec<Invocation>,
    usage: ExpansionUsage,
}

impl ExpandedEffects {
    /// Budget charged at construction, independent of later caller changes.
    pub fn usage(&self) -> ExpansionUsage {
        self.usage
    }

    /// Translate the projected executor's source index path back to the
    /// untouched caller or selected definition. Every cloned entry (including
    /// opaque operands and predicates) has its own source record.
    pub fn origin_at(&self, output_path: &[usize]) -> Option<&ExpansionLocation> {
        self.origins
            .iter()
            .find(|origin| origin.output_path == output_path)
            .map(|origin| &origin.source)
    }
}

fn expanded_control(key: &str) -> &str {
    match key {
        "IF" => "if",
        "ELSE_IF" => "else_if",
        "ELSE" => "else",
        _ => key,
    }
}

fn assignment(entry: &Entry) -> Option<(&str, &str, &Value)> {
    match entry {
        Entry::Assign { key, op, value } => Some((key, op, value)),
        _ => None,
    }
}

fn control_entry(entry: &Entry) -> Option<&str> {
    assignment(entry).map(|(key, _, _)| expanded_control(key))
}

fn wrapper_name(key: &str) -> bool {
    matches!(
        key,
        "hidden_effect" | "effect_tooltip" | "custom_effect_tooltip" | "custom_override_tooltip"
    )
}

/// Recognize only exact documented headless wrapper shapes. The bound
/// localization block/dynamic operand forms are outside this projection.
pub(crate) fn wrapper_shape(entry: &Entry) -> Option<bool> {
    let (name, _) = named_entry(entry)?;
    if !wrapper_name(name) {
        return None;
    }
    Some(match assignment(entry) {
        Some(("hidden_effect" | "effect_tooltip", "=", Value::Block(_))) => true,
        Some(("custom_override_tooltip", "=", Value::Block(body))) => {
            effects::override_effect_tooltip_body(body).is_some()
        }
        Some(("custom_effect_tooltip", "=", Value::Atom(atom))) => {
            crate::triggers::literal_symbol(atom)
        }
        _ => false,
    })
}
fn child_path(path: &[usize], child: usize) -> Vec<usize> {
    let mut next = path.to_vec();
    next.push(child);
    next
}

struct Expansion<'a> {
    selected: BTreeMap<String, ResolvedEffect<'a>>,
    known: BTreeSet<&'a str>,
    limits: ExpansionLimits,
    origins: Vec<EntryOrigin>,
    invocations: Vec<Invocation>,
    active: Vec<usize>,
    text_bytes: usize,
    max_call_depth: usize,
    max_ast_depth: usize,
}

impl ScriptedEffectCatalog {
    /// Construct an explicit same-scope expansion, not an original-engine
    /// resolver. Only caller-selected names in effect-list positions expand.
    /// All branches (including exact same-scope hidden_effect and override-tooltip body lists)
    /// are checked statically, including later-skipped ones. Tooltip bodies,
    /// predicates and other block operands,
    /// including unknown scope handlers, remain exact and opaque.
    pub fn expand(
        &self,
        entries: &[Entry],
        selections: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<ExpandedEffects, ExpansionError> {
        self.expand_with_diagnostics(entries, selections, limits)
            .map_err(|failure| failure.error)
    }

    /// Same bounded expansion, retaining owned invocation ancestry if a
    /// nested call fails. Configuration/preflight failures have no frames and
    /// consume no execution budget. Active frames on failure identify the
    /// incomplete path; no partial AST or output origins are returned.
    pub fn expand_with_diagnostics(
        &self,
        entries: &[Entry],
        selections: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<ExpandedEffects, ExpansionFailure> {
        if !limits.valid() || selections.len() > 1024 {
            return Err(ExpansionError::InvalidLimits.into());
        }
        let mut selected = BTreeMap::new();
        for (name, source) in selections {
            if !literal_identifier(name) {
                return Err(ExpansionError::InvalidBinding { name: name.clone() }.into());
            }
            if effects::reserved_projection_effect_name(name) {
                return Err(ExpansionError::ReservedBinding { name: name.clone() }.into());
            }
            let call = Entry::Assign {
                key: name.clone(),
                op: "=".into(),
                value: Value::Atom("yes".into()),
            };
            let resolved =
                self.resolve(source, &call)
                    .map_err(|reason| ExpansionError::Resolution {
                        name: name.clone(),
                        source: source.clone(),
                        reason,
                    })?;
            selected.insert(name.clone(), resolved);
        }
        let mut expansion = Expansion {
            selected,
            known: self
                .definitions
                .iter()
                .map(|definition| definition.name.as_str())
                .collect(),
            limits,
            origins: Vec::new(),
            invocations: Vec::new(),
            active: Vec::new(),
            text_bytes: 0,
            max_call_depth: 0,
            max_ast_depth: 0,
        };
        let mut output = Vec::new();
        let result = expansion.list(entries, OriginTree::Input, &[], 0, &[], &mut output);
        let usage = expansion.usage();
        match result {
            Ok(()) => Ok(ExpandedEffects {
                entries: output,
                origins: expansion.origins,
                invocations: expansion.invocations,
                usage,
            }),
            Err(error) => Err(ExpansionFailure {
                error,
                invocations: expansion.invocations,
                active_invocations: expansion.active,
                usage,
            }),
        }
    }
}

impl Expansion<'_> {
    fn usage(&self) -> ExpansionUsage {
        ExpansionUsage {
            calls: self.invocations.len(),
            entries: self.origins.len(),
            text_bytes: self.text_bytes,
            max_call_depth: self.max_call_depth,
            max_ast_depth: self.max_ast_depth,
        }
    }

    fn limit(&self, limit: ExpansionLimit, at: &ExpansionLocation) -> ExpansionError {
        ExpansionError::LimitExceeded {
            limit,
            at: at.clone(),
        }
    }

    fn bytes(&mut self, bytes: usize, at: &ExpansionLocation) -> Result<(), ExpansionError> {
        let total = self
            .text_bytes
            .checked_add(bytes)
            .ok_or_else(|| self.limit(ExpansionLimit::TextBytes, at))?;
        if total > self.limits.max_text_bytes {
            return Err(self.limit(ExpansionLimit::TextBytes, at));
        }
        self.text_bytes = total;
        Ok(())
    }

    fn record(&mut self, at: &ExpansionLocation, path: &[usize]) -> Result<(), ExpansionError> {
        if self.origins.len() >= self.limits.max_entries {
            return Err(self.limit(ExpansionLimit::Entries, at));
        }
        if path.len() > self.limits.max_ast_depth {
            return Err(self.limit(ExpansionLimit::AstDepth, at));
        }
        self.max_ast_depth = self.max_ast_depth.max(path.len());
        self.origins.push(EntryOrigin {
            output_path: path.to_vec(),
            source: at.clone(),
        });
        Ok(())
    }

    // Validate the original list before splicing anything. In particular an
    // originally orphan ELSE must not become attached to an inserted IF or
    // to an earlier IF because a call expanded to zero entries.
    fn validate_list(
        &self,
        entries: &[Entry],
        tree: OriginTree,
        parent: &[usize],
        offset: usize,
    ) -> Result<(), ExpansionError> {
        let error = |i| ExpansionError::MalformedControl {
            at: ExpansionLocation {
                tree,
                path: child_path(parent, offset + i),
            },
        };
        let mut i = 0;
        while i < entries.len() {
            match control_entry(&entries[i]) {
                Some("if") => {
                    let mut end = i + 1;
                    while entries
                        .get(end)
                        .and_then(control_entry)
                        .is_some_and(|key| matches!(key, "else_if" | "else"))
                    {
                        end += 1;
                    }
                    for (index, branch) in entries.iter().enumerate().take(end).skip(i) {
                        let Some((key, "=", Value::Block(body))) = assignment(branch) else {
                            return Err(error(index));
                        };
                        let key = expanded_control(key);
                        if key == "else" && index + 1 != end {
                            return Err(error(index));
                        }
                        let mut limits = 0;
                        for item in body {
                            match assignment(item) {
                                Some(("LIMIT", ..)) => return Err(error(index)),
                                Some(("limit", "=", Value::Block(_))) => limits += 1,
                                Some(("limit", ..)) => return Err(error(index)),
                                _ => {}
                            }
                        }
                        if (key == "else" && limits != 0) || (key != "else" && limits != 1) {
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

    fn list(
        &mut self,
        entries: &[Entry],
        tree: OriginTree,
        parent: &[usize],
        offset: usize,
        output_parent: &[usize],
        output: &mut Vec<Entry>,
    ) -> Result<(), ExpansionError> {
        // Count calls even when empty and reject enormous direct source lists
        // before scanning them. Every element must eventually emit or call.
        if entries.len()
            > self
                .limits
                .max_entries
                .saturating_add(self.limits.max_calls)
        {
            return Err(self.limit(
                ExpansionLimit::Entries,
                &ExpansionLocation {
                    tree,
                    path: parent.to_vec(),
                },
            ));
        }
        self.validate_list(entries, tree, parent, offset)?;
        for (index, entry) in entries.iter().enumerate() {
            let at = ExpansionLocation {
                tree,
                path: child_path(parent, offset + index),
            };
            let path = child_path(output_parent, output.len());
            if let Some((key, op, Value::Block(body))) = assignment(entry)
                && matches!(expanded_control(key), "if" | "else_if" | "else")
            {
                self.record(&at, &path)?;
                self.bytes(key.len() + op.len(), &at)?;
                let mut next = Vec::new();
                if expanded_control(key) == "else" {
                    self.list(body, tree, &at.path, 0, &path, &mut next)?;
                } else {
                    // validate_list proved one exact ordinary limit member.
                    let limit = body
                        .iter()
                        .position(|entry| {
                            matches!(assignment(entry), Some(("limit", "=", Value::Block(_))))
                        })
                        .ok_or_else(|| ExpansionError::MalformedControl { at: at.clone() })?;
                    self.list(&body[..limit], tree, &at.path, 0, &path, &mut next)?;
                    let predicate_at = ExpansionLocation {
                        tree,
                        path: child_path(&at.path, limit),
                    };
                    let predicate_path = child_path(&path, next.len());
                    next.push(self.clone_entry(&body[limit], &predicate_at, &predicate_path)?);
                    self.list(
                        &body[limit + 1..],
                        tree,
                        &at.path,
                        limit + 1,
                        &path,
                        &mut next,
                    )?;
                }
                output.push(Entry::Assign {
                    key: key.into(),
                    op: op.into(),
                    value: Value::Block(next),
                });
                continue;
            }
            if let Some(valid) = wrapper_shape(entry) {
                if !valid {
                    return Err(ExpansionError::MalformedControl { at });
                }
                let (key, op, value) = assignment(entry)
                    .ok_or_else(|| ExpansionError::MalformedControl { at: at.clone() })?;
                // A catalog declaration of a builtin is ambiguous; explicit
                // binding is forbidden, so never silently shadow either side.
                if self.known.contains(key) {
                    return Err(ExpansionError::UnselectedCall {
                        name: key.into(),
                        at,
                    });
                }
                if let ("hidden_effect" | "custom_override_tooltip", Value::Block(body)) =
                    (key, value)
                {
                    let (start, end) = if key == "custom_override_tooltip" {
                        effects::override_effect_tooltip_body(body)
                            .ok_or_else(|| ExpansionError::MalformedControl { at: at.clone() })?
                    } else {
                        (0, body.len())
                    };
                    self.record(&at, &path)?;
                    self.bytes(key.len() + op.len(), &at)?;
                    let mut next = Vec::new();
                    // Exact metadata at either boundary is cloned, never
                    // treated as an effect call even when names collide.
                    for (index, metadata) in body[..start].iter().enumerate() {
                        let origin = ExpansionLocation {
                            tree,
                            path: child_path(&at.path, index),
                        };
                        let output_path = child_path(&path, next.len());
                        next.push(self.clone_entry(metadata, &origin, &output_path)?);
                    }
                    let executable_start = next.len();
                    self.list(&body[start..end], tree, &at.path, start, &path, &mut next)?;
                    if key == "custom_override_tooltip" && next.len() == executable_start {
                        // The original sole effect may expand to empty.
                        // Do not produce an unsupported metadata-only wrapper.
                        return Err(ExpansionError::MalformedControl { at });
                    }
                    for (index, metadata) in body[end..].iter().enumerate() {
                        let origin = ExpansionLocation {
                            tree,
                            path: child_path(&at.path, end + index),
                        };
                        let output_path = child_path(&path, next.len());
                        next.push(self.clone_entry(metadata, &origin, &output_path)?);
                    }
                    if key == "custom_override_tooltip"
                        && effects::override_effect_tooltip_body(&next).is_none()
                    {
                        // A selected expansion may inject a second metadata
                        // declaration. Never reinterpret it as presentation.
                        return Err(ExpansionError::MalformedControl { at });
                    }
                    output.push(Entry::Assign {
                        key: key.into(),
                        op: op.into(),
                        value: Value::Block(next),
                    });
                } else {
                    // Tooltip entries are presentation, not effect lists.
                    output.push(self.clone_entry(entry, &at, &path)?);
                }
                continue;
            }
            if let Some((name, _)) = named_entry(entry) {
                if self.known.contains(name) || self.selected.contains_key(name) {
                    if !self.selected.contains_key(name) {
                        return Err(ExpansionError::UnselectedCall {
                            name: name.into(),
                            at,
                        });
                    }
                    if literal_call(entry) != Some(name) {
                        return Err(ExpansionError::InvalidCall {
                            name: name.into(),
                            at,
                        });
                    }
                    self.invoke(name, at, output_parent, output)?;
                    continue;
                }
                if name.contains('$')
                    || (assignment(entry)
                        .is_some_and(|(_, _, value)| matches!(value, Value::Atom(_)))
                        && !literal_identifier(name))
                {
                    return Err(ExpansionError::DynamicCall { at });
                }
            }
            // Non-control operands, unknown scope handlers and predicates
            // are opaque: clone exactly, do not search them for calls.
            output.push(self.clone_entry(entry, &at, &path)?);
        }
        Ok(())
    }

    fn invoke(
        &mut self,
        name: &str,
        at: ExpansionLocation,
        output_parent: &[usize],
        output: &mut Vec<Entry>,
    ) -> Result<(), ExpansionError> {
        let resolved = self
            .selected
            .get(name)
            .ok_or_else(|| ExpansionError::UnselectedCall {
                name: name.into(),
                at: at.clone(),
            })?;
        let definition = resolved.definition;
        let body = resolved.body;
        if self.active.iter().any(|index| {
            let d = &self.invocations[*index].definition;
            d.path == definition.path && d.root_index == definition.root_index
        }) {
            return Err(ExpansionError::Cycle {
                name: name.into(),
                at,
            });
        }
        if self.invocations.len() >= self.limits.max_calls {
            return Err(self.limit(ExpansionLimit::Calls, &at));
        }
        if self.active.len() >= self.limits.max_call_depth {
            return Err(self.limit(ExpansionLimit::CallDepth, &at));
        }
        self.bytes(
            definition.name.len() + definition.path.as_os_str().len(),
            &at,
        )?;
        let id = self.invocations.len();
        let start = output.len();
        self.invocations.push(Invocation {
            site: at,
            definition: definition.clone(),
            output_parent: output_parent.to_vec(),
            output_range: start..start,
        });
        self.active.push(id);
        self.max_call_depth = self.max_call_depth.max(self.active.len());
        self.list(
            body,
            OriginTree::Invocation(id),
            &[],
            0,
            output_parent,
            output,
        )?;
        self.active.pop();
        self.invocations[id].output_range = start..output.len();
        Ok(())
    }

    fn clone_entry(
        &mut self,
        entry: &Entry,
        at: &ExpansionLocation,
        path: &[usize],
    ) -> Result<Entry, ExpansionError> {
        self.record(at, path)?;
        match entry {
            Entry::Assign { key, op, value } => {
                self.bytes(key.len() + op.len(), at)?;
                Ok(Entry::Assign {
                    key: key.clone(),
                    op: op.clone(),
                    value: self.clone_value(value, at, path)?,
                })
            }
            Entry::Bare(value) => Ok(Entry::Bare(self.clone_value(value, at, path)?)),
        }
    }

    fn clone_value(
        &mut self,
        value: &Value,
        at: &ExpansionLocation,
        path: &[usize],
    ) -> Result<Value, ExpansionError> {
        match value {
            Value::Atom(atom) => {
                self.bytes(atom.len(), at)?;
                Ok(Value::Atom(atom.clone()))
            }
            Value::Block(entries) => Ok(Value::Block(self.clone_opaque_list(entries, at, path)?)),
            Value::Tagged(tag, entries) => {
                self.bytes(tag.len(), at)?;
                Ok(Value::Tagged(
                    tag.clone(),
                    self.clone_opaque_list(entries, at, path)?,
                ))
            }
        }
    }

    fn clone_opaque_list(
        &mut self,
        entries: &[Entry],
        at: &ExpansionLocation,
        path: &[usize],
    ) -> Result<Vec<Entry>, ExpansionError> {
        if entries.len() > self.limits.max_entries.saturating_sub(self.origins.len()) {
            return Err(self.limit(ExpansionLimit::Entries, at));
        }
        let mut result = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let nested = ExpansionLocation {
                tree: at.tree,
                path: child_path(&at.path, index),
            };
            result.push(self.clone_entry(entry, &nested, &child_path(path, index))?);
        }
        Ok(result)
    }
}
