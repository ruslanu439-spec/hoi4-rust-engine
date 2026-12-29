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
