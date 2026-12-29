//! Catalogs original event and focus declarations without executing game rules.
use crate::script::{Entry, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileKind {
    Events,
    Focus,
    /// Explicitly supplied on_actions source; never scanned for calls.
    OnAction,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventKind {
    Country,
    News,
    State,
    UnitLeader,
    OperativeLeader,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FocusKind {
    Regular,
    Shared,
    Joint,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceRef {
    pub file: usize,
    pub entry_path: Vec<usize>,
}
#[derive(Debug)]
pub struct IndexedFile {
    pub path: PathBuf,
    pub kind: FileKind,
    pub entries: Vec<Entry>,
}
#[derive(Debug)]
pub struct EventDefinition {
    pub id: String,
    pub kind: EventKind,
    pub source: SourceRef,
    pub triggered_only: Option<bool>,
    pub option_count: usize,
    pub has_trigger: bool,
    pub has_immediate: bool,
    pub has_mean_time_to_happen: bool,
}
#[derive(Debug)]
pub struct FocusDefinition {
    pub id: String,
    pub kind: FocusKind,
    pub source: SourceRef,
    pub tree_id: Option<String>,
    pub cost: Option<String>,
    pub prerequisite_groups: Vec<Vec<String>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FocusReferenceKind {
    Prerequisite,
    MutuallyExclusive,
    RelativePosition,
    SharedImport,
    JointImport,
}
#[derive(Debug)]
pub struct FocusReference {
    pub target: String,
    pub source: SourceRef,
    pub kind: FocusReferenceKind,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DelayMetadata {
    pub base_hours: Option<u64>,
    pub random_hours_exclusive: Option<u64>,
    pub random_days_hours_exclusive: Option<u64>,
    pub uncertainties: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplicitCallError {
    InvalidPath,
    InvalidTarget,
    Parse(String),
    InvalidShape,
    UncertainDelay,
    StaleSource,
}

#[derive(Debug)]
pub struct EventCall {
    pub kind: EventKind,
    pub target: Option<String>,
    pub source: SourceRef,
    pub delay: DelayMetadata,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiagnosticKind {
    FileUnreadable,
    MalformedFile,
    MalformedDeclaration,
    DuplicateEventId,
    DuplicateFocusId,
    DuplicateTreeId,
    UndeclaredNamespace,
    UnresolvedEvent,
    EventKindMismatch,
    UnresolvedFocus,
}
#[derive(Debug)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub file: Option<PathBuf>,
    pub source: Option<SourceRef>,
    pub message: String,
}
#[derive(Debug, Default)]
pub struct Catalog {
    pub files: Vec<IndexedFile>,
    pub attempted_event_files: usize,
    pub parsed_event_files: usize,
    pub attempted_focus_files: usize,
    pub parsed_focus_files: usize,
    pub namespaces: BTreeMap<String, Vec<SourceRef>>,
    pub events: BTreeMap<String, Vec<EventDefinition>>,
    pub focus_trees: BTreeMap<String, Vec<SourceRef>>,
    pub focuses: BTreeMap<String, Vec<FocusDefinition>>,
    pub event_calls: Vec<EventCall>,
    pub focus_refs: Vec<FocusReference>,
    pub diagnostics: Vec<Diagnostic>,
}

impl EventKind {
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "country_event" => Self::Country,
            "news_event" => Self::News,
            "state_event" => Self::State,
            "unit_leader_event" => Self::UnitLeader,
            "operative_leader_event" => Self::OperativeLeader,
            _ => return None,
        })
    }
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Country => "country_event",
            Self::News => "news_event",
            Self::State => "state_event",
            Self::UnitLeader => "unit_leader_event",
            Self::OperativeLeader => "operative_leader_event",
        }
    }
}
impl FocusKind {
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "focus" => Self::Regular,
            "shared_focus" => Self::Shared,
            "joint_focus" => Self::Joint,
            _ => return None,
        })
    }
}
fn assignment(e: &Entry) -> Option<(&str, &str, &Value)> {
    match e {
        Entry::Assign { key, op, value } => Some((key, op, value)),
        _ => None,
    }
}
fn block(v: &Value) -> Option<&[Entry]> {
    match v {
        Value::Block(v) => Some(v),
        _ => None,
    }
}
fn children(e: &Entry) -> Option<&[Entry]> {
    let v = match e {
        Entry::Assign { value, .. } | Entry::Bare(value) => value,
    };
    match v {
        Value::Block(b) | Value::Tagged(_, b) => Some(b),
        _ => None,
    }
}
fn atom(v: &Value) -> Option<&str> {
    match v {
        Value::Atom(v) => Some(v),
        _ => None,
    }
}
fn unique_atom(body: &[Entry], key: &str) -> Option<String> {
    let mut a = body
        .iter()
        .filter_map(assignment)
        .filter(|(k, _, _)| *k == key);
    let (_, op, v) = a.next()?;
    if a.next().is_some() || op != "=" {
        return None;
    }
    let v = atom(v)?;
    (!v.is_empty()).then(|| v.to_owned())
}
fn count_block(body: &[Entry], key: &str) -> usize {
    body.iter()
        .filter_map(assignment)
        .filter(|(k, op, v)| *k == key && *op == "=" && block(v).is_some())
        .count()
}
fn subref(parent: &SourceRef, i: usize) -> SourceRef {
    let mut p = parent.clone();
    p.entry_path.push(i);
    p
}
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let ft = e.file_type().map_err(|e| e.to_string())?;
        let p = e.path();
        if ft.is_dir() {
            collect(&p, out)?;
        } else if ft.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
            out.push(p)
        }
    }
    Ok(())
}
impl Catalog {
    /// Read original events and common/national_focus only, in deterministic path order.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut c = Self::default();
        for (kind, dir) in [
            (FileKind::Events, "events"),
            (FileKind::Focus, "common/national_focus"),
        ] {
            let mut paths = Vec::new();
            collect(&root.join(dir), &mut paths)?;
            paths.sort();
            for p in paths {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_owned();
                match fs::read_to_string(&p) {
                    Ok(s) => {
                        c.add_text(rel, kind, &s);
                    }
                    Err(e) => {
                        c.attempt(kind);
                        c.diagnostics.push(Diagnostic {
                            kind: DiagnosticKind::FileUnreadable,
                            file: Some(rel),
                            source: None,
                            message: e.to_string(),
                        });
                    }
                }
            }
        }
        c.finish();
        Ok(c)
    }
    fn attempt(&mut self, kind: FileKind) {
        match kind {
            FileKind::Events => self.attempted_event_files += 1,
            FileKind::Focus => self.attempted_focus_files += 1,
            FileKind::OnAction => {}
        }
    }
    /// Parse a single file, keep its AST, and index declarations. false means structurally unparseable.
    pub fn add_text(&mut self, path: PathBuf, kind: FileKind, text: &str) -> bool {
        self.attempt(kind);
        let entries = match crate::script::parse(text) {
            Ok(e) => e,
            Err(e) => {
                self.diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::MalformedFile,
                    file: Some(path),
                    source: None,
                    message: e,
                });
                return false;
            }
        };
        let file = self.files.len();
        match kind {
            FileKind::Events => {
                self.parsed_event_files += 1;
                self.index_events(file, &entries, &path)
            }
            FileKind::Focus => {
                self.parsed_focus_files += 1;
                self.index_focus(file, &entries, &path)
            }
            FileKind::OnAction => {}
        }
        self.files.push(IndexedFile {
            path,
            kind,
            entries,
        });
        true
    }
    /// Register one caller-selected literal invocation in one supplied direct
    /// on_actions source. This never walks sibling declarations, evaluates
    /// guards, infers scope, or automatically schedules events. The caller must
    /// separately establish that the occurrence was reached and its scope.
    pub fn select_on_action_call_text(
        &mut self,
        path: PathBuf,
        text: &str,
        entry_path: &[usize],
        expected_kind: EventKind,
        expected_target: &str,
    ) -> Result<usize, ExplicitCallError> {
        use std::path::Component;
        let mut clean = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(name) => clean.push(name),
                _ => return Err(ExplicitCallError::InvalidPath),
            }
        }
        if clean.parent() != Some(Path::new("common/on_actions"))
            || !clean
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        {
            return Err(ExplicitCallError::InvalidPath);
        }
        if expected_target.is_empty()
            || !expected_target
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        {
            return Err(ExplicitCallError::InvalidTarget);
        }
        // Direct wrapper, named hook, direct effect body, selected invocation.
        if !(4..=64).contains(&entry_path.len()) {
            return Err(ExplicitCallError::InvalidShape);
        }
        let entries = crate::script::parse(text).map_err(ExplicitCallError::Parse)?;
        let mut list = entries.as_slice();
        let (last, parents) = entry_path
            .split_last()
            .ok_or(ExplicitCallError::InvalidShape)?;
        for (depth, &index) in parents.iter().enumerate() {
            let (key, "=", Value::Block(body)) =
                assignment(list.get(index).ok_or(ExplicitCallError::InvalidShape)?)
                    .ok_or(ExplicitCallError::InvalidShape)?
            else {
                return Err(ExplicitCallError::InvalidShape);
            };
            let valid = match depth {
                0 => key == "on_actions",
                1 => {
                    key.starts_with("on_")
                        && key.len() > 3
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                }
                2 => key == "effect",
                // A caller can explicitly witness a reached dynamic scope, but
                // declarations nested inside a predicate or presentation
                // body are never accepted as reached effects here.
                _ => !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "limit"
                        | "trigger"
                        | "hidden_trigger"
                        | "effect_tooltip"
                        | "custom_effect_tooltip"
                        | "tooltip"
                        | "custom_trigger_tooltip"
                        | "available"
                        | "potential"
                        | "allow"
                        | "bypass"
                        | "cancel"
                        | "ai_will_do"
                        | "mean_time_to_happen"
                ),
            };
            if !valid {
                return Err(ExplicitCallError::InvalidShape);
            }
            list = body;
        }
        let Some((key, "=", Value::Block(body))) = list.get(*last).and_then(assignment) else {
            return Err(ExplicitCallError::InvalidShape);
        };
        if EventKind::from_key(key) != Some(expected_kind)
            || unique_atom(body, "id").as_deref() != Some(expected_target)
        {
            return Err(ExplicitCallError::InvalidTarget);
        }
        let delay = documented_delay(body);
        if !delay.uncertainties.is_empty()
            || delay.base_hours.is_none()
            || delay.random_hours_exclusive.is_none()
            || delay.random_days_hours_exclusive.is_none()
        {
            return Err(ExplicitCallError::UncertainDelay);
        }

        let mut matching = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.path == clean);
        let existing = matching.next();
        if matching.next().is_some() {
            return Err(ExplicitCallError::StaleSource);
        }
        let file = if let Some((index, prior)) = existing {
            if prior.kind != FileKind::OnAction || prior.entries != entries {
                return Err(ExplicitCallError::StaleSource);
            }
            index
        } else {
            self.files.len()
        };
        let source = SourceRef {
            file,
            entry_path: entry_path.to_vec(),
        };
        if let Some((index, prior)) = self
            .event_calls
            .iter()
            .enumerate()
            .find(|(_, call)| call.source == source)
        {
            if prior.kind == expected_kind
                && prior.target.as_deref() == Some(expected_target)
                && prior.delay == delay
            {
                return Ok(index);
            }
            return Err(ExplicitCallError::StaleSource);
        }
        if existing.is_none() {
            self.files.push(IndexedFile {
                path: clean,
                kind: FileKind::OnAction,
                entries,
            });
        }
        let index = self.event_calls.len();
        self.event_calls.push(EventCall {
            kind: expected_kind,
            target: Some(expected_target.to_owned()),
            source,
            delay,
        });
        Ok(index)
    }
    fn malformed(&mut self, path: &Path, source: SourceRef, message: String) {
        self.diagnostics.push(Diagnostic {
            kind: DiagnosticKind::MalformedDeclaration,
            file: Some(path.to_owned()),
            source: Some(source),
            message,
        })
    }
    fn index_events(&mut self, file: usize, entries: &[Entry], path: &Path) {
        for (i, e) in entries.iter().enumerate() {
            let Some((key, op, v)) = assignment(e) else {
                continue;
            };
            let source = SourceRef {
                file,
                entry_path: vec![i],
            };
            if key == "add_namespace" {
                if let Some(ns) = atom(v).filter(|v| !v.is_empty() && op == "=") {
                    self.namespaces
                        .entry(ns.to_owned())
                        .or_default()
                        .push(source);
                } else {
                    self.malformed(path, source, "invalid add_namespace declaration".into())
                }
                continue;
            }
            let Some(kind) = EventKind::from_key(key) else {
                continue;
            };
            let Some(b) = block(v).filter(|_| op == "=") else {
                self.malformed(path, source, format!("{key} declaration must be a block"));
                continue;
            };
            let Some(id) = unique_atom(b, "id") else {
                self.malformed(
                    path,
                    source,
                    format!("{key} declaration requires exactly one literal id"),
                );
                continue;
            };
            let triggered_only =
                unique_atom(b, "is_triggered_only").and_then(|v| match v.as_str() {
                    "yes" => Some(true),
                    "no" => Some(false),
                    _ => None,
                });
            let d = EventDefinition {
                id: id.clone(),
                kind,
                source: source.clone(),
                triggered_only,
                option_count: count_block(b, "option"),
                has_trigger: count_block(b, "trigger") != 0,
                has_immediate: count_block(b, "immediate") != 0,
                has_mean_time_to_happen: count_block(b, "mean_time_to_happen") != 0,
            };
            self.event_calls_from(b, &source);
            self.events.entry(id).or_default().push(d)
        }
    }
    fn event_calls_from(&mut self, body: &[Entry], parent: &SourceRef) {
        for (i, e) in body.iter().enumerate() {
            let source = subref(parent, i);
            if let Some((key, op, v)) = assignment(e) {
                if let Some(kind) = EventKind::from_key(key) {
                    if op == "=" {
                        let (target, delay) = if let Some(b) = block(v) {
                            (unique_atom(b, "id"), documented_delay(b))
                        } else {
                            (atom(v).map(str::to_owned),DelayMetadata{base_hours:None,random_hours_exclusive:None,random_days_hours_exclusive:None,uncertainties:vec!["non-block invocation: documented scheduling fields unavailable".into()]})
                        };
                        self.event_calls.push(EventCall {
                            kind,
                            target,
                            source: source.clone(),
                            delay,
                        });
                    }
                }
            }
            if let Some(b) = children(e) {
                self.event_calls_from(b, &source)
            }
        }
    }
    fn index_focus(&mut self, file: usize, entries: &[Entry], path: &Path) {
        for (i, e) in entries.iter().enumerate() {
            let Some((key, op, v)) = assignment(e) else {
                continue;
            };
            let source = SourceRef {
                file,
                entry_path: vec![i],
            };
            if key == "focus_tree" {
                let Some(b) = block(v).filter(|_| op == "=") else {
                    self.malformed(path, source, "focus_tree must be a block".into());
                    continue;
                };
                let id = unique_atom(b, "id");
                if let Some(id) = &id {
                    self.focus_trees
                        .entry(id.clone())
                        .or_default()
                        .push(source.clone())
                } else {
                    self.malformed(
                        path,
                        source.clone(),
                        "focus_tree requires exactly one literal id".into(),
                    )
                }
                for (j, e) in b.iter().enumerate() {
                    let Some((k, o, val)) = assignment(e) else {
                        continue;
                    };
                    let sub = subref(&source, j);
                    let Some(kind) = FocusKind::from_key(k) else {
                        continue;
                    };
                    if o != "=" {
                        self.malformed(path, sub, format!("invalid {k} operator"));
                        continue;
                    }
                    if let Some(fb) = block(val) {
                        self.focus_def(path, kind, fb, sub, id.clone())
                    } else if let Some(target) = atom(val) {
                        let refkind = match kind {
                            FocusKind::Shared => Some(FocusReferenceKind::SharedImport),
                            FocusKind::Joint => Some(FocusReferenceKind::JointImport),
                            FocusKind::Regular => None,
                        };
                        if let Some(refkind) = refkind {
                            self.focus_refs.push(FocusReference {
                                target: target.to_owned(),
                                source: sub,
                                kind: refkind,
                            })
                        } else {
                            self.malformed(path, sub, "focus requires a block".into())
                        }
                    } else {
                        self.malformed(path, sub, format!("invalid {k} declaration"))
                    }
                }
                self.event_calls_from(b, &source);
            } else if let Some(kind) = FocusKind::from_key(key) {
                if let Some(b) = block(v).filter(|_| op == "=") {
                    self.focus_def(path, kind, b, source.clone(), None);
                    self.event_calls_from(b, &source)
                } else {
                    self.malformed(path, source, format!("top-level {key} must be a block"));
                }
            }
        }
    }
    fn focus_def(
        &mut self,
        path: &Path,
        kind: FocusKind,
        body: &[Entry],
        source: SourceRef,
        tree_id: Option<String>,
    ) {
        let Some(id) = unique_atom(body, "id") else {
            self.malformed(
                path,
                source,
                format!("{kind:?} focus requires exactly one literal id"),
            );
            return;
        };
        let mut prerequisite_groups = Vec::new();
        for (i, e) in body.iter().enumerate() {
            let Some((key, op, v)) = assignment(e) else {
                continue;
            };
            if op != "=" {
                continue;
            }
            let sub = subref(&source, i);
            if matches!(key, "prerequisite" | "mutually_exclusive") {
                if let Some(b) = block(v) {
                    let rkind = if key == "prerequisite" {
                        FocusReferenceKind::Prerequisite
                    } else {
                        FocusReferenceKind::MutuallyExclusive
                    };
                    let mut group = Vec::new();
                    for (j, e) in b.iter().enumerate() {
                        let Some((k, o, val)) = assignment(e) else {
                            continue;
                        };
                        if k == "focus" && o == "=" {
                            if let Some(target) = atom(val) {
                                group.push(target.to_owned());
                                self.focus_refs.push(FocusReference {
                                    target: target.to_owned(),
                                    source: subref(&sub, j),
                                    kind: rkind,
                                });
                            }
                        }
                    }
                    if key == "prerequisite" {
                        prerequisite_groups.push(group);
                    }
                }
            } else if key == "relative_position_id" {
                if let Some(target) = atom(v) {
                    self.focus_refs.push(FocusReference {
                        target: target.to_owned(),
                        source: sub,
                        kind: FocusReferenceKind::RelativePosition,
                    })
                }
            }
        }
        let d = FocusDefinition {
            id: id.clone(),
            kind,
            source,
            tree_id,
            cost: unique_atom(body, "cost"),
            prerequisite_groups,
        };
        self.focuses.entry(id).or_default().push(d)
    }
    /// Recompute resolution diagnostics after all files have been added. Exact literal IDs only.
    /// Numeric-suffix aliases and global focus candidates are reported, not silently resolved.
    pub fn finish(&mut self) {
        self.diagnostics.retain(|d| {
            matches!(
                d.kind,
                DiagnosticKind::MalformedFile
                    | DiagnosticKind::FileUnreadable
                    | DiagnosticKind::MalformedDeclaration
            )
        });
        let mut diagnostics = Vec::new();
        let diag = |kind, source: Option<SourceRef>, message: String| Diagnostic {
            kind,
            file: source
                .as_ref()
                .and_then(|s| self.files.get(s.file))
                .map(|f| f.path.clone()),
            source,
            message,
        };
        let mut alias = BTreeMap::<String, BTreeSet<String>>::new();
        for (id, defs) in &self.events {
            if let Some(a) = numeric_suffix_alias(id) {
                alias.entry(a).or_default().insert(id.clone());
            }
            if defs.len() > 1 {
                diagnostics.push(diag(
                    DiagnosticKind::DuplicateEventId,
                    Some(defs[0].source.clone()),
                    format!(
                        "event literal {id} has {} candidate definitions",
                        defs.len()
                    ),
                ))
            }
            if let Some((ns, _)) = id.rsplit_once('.') {
                if !self.namespaces.contains_key(ns) {
                    diagnostics.push(diag(DiagnosticKind::UndeclaredNamespace,Some(defs[0].source.clone()),format!("event ID {id} uses namespace {ns} without literal declaration in indexed files")))
                }
            }
        }
        for (id, defs) in &self.focuses {
            if defs.len() > 1 {
                diagnostics.push(diag(DiagnosticKind::DuplicateFocusId,Some(defs[0].source.clone()),format!("focus literal {id} has {} global definition candidates (may be tree-specific)",defs.len())))
            }
        }
        for (id, defs) in &self.focus_trees {
            if defs.len() > 1 {
                diagnostics.push(diag(
                    DiagnosticKind::DuplicateTreeId,
                    Some(defs[0].clone()),
                    format!("focus tree literal {id} has {} definitions", defs.len()),
                ))
            }
        }
        for call in &self.event_calls {
            match &call.target {
                Some(id) => match self.events.get(id) {
                    Some(defs) if !defs.iter().any(|d| d.kind == call.kind) => {
                        diagnostics.push(diag(
                            DiagnosticKind::EventKindMismatch,
                            Some(call.source.clone()),
                            format!(
                                "{} reference {id} has definitions only of other kinds",
                                call.kind.as_key()
                            ),
                        ))
                    }
                    Some(_) => {}
                    None => {
                        let hints = numeric_suffix_alias(id)
                            .and_then(|k| alias.get(&k))
                            .map(|s| {
                                format!("; possible numeric-suffix aliases {s:?}, not resolved")
                            })
                            .unwrap_or_default();
                        diagnostics.push(diag(
                            DiagnosticKind::UnresolvedEvent,
                            Some(call.source.clone()),
                            format!(
                                "{} target {id} has no exact literal definition{hints}",
                                call.kind.as_key()
                            ),
                        ))
                    }
                },
                None => diagnostics.push(diag(
                    DiagnosticKind::UnresolvedEvent,
                    Some(call.source.clone()),
                    format!(
                        "{} reference has no unambiguous literal id",
                        call.kind.as_key()
                    ),
                )),
            }
        }
        for r in &self.focus_refs {
            if !self.focuses.contains_key(&r.target) {
                diagnostics.push(diag(
                    DiagnosticKind::UnresolvedFocus,
                    Some(r.source.clone()),
                    format!(
                        "{:?} reference {} has no exact global definition candidate",
                        r.kind, r.target
                    ),
                ))
            }
        }
        self.diagnostics.extend(diagnostics)
    }
    /// Return the original indexed AST entry. Does not read the file again or evaluate it.
    pub fn entry(&self, source: &SourceRef) -> Option<&Entry> {
        let mut list = self.files.get(source.file)?.entries.as_slice();
        let (last, parents) = source.entry_path.split_last()?;
        for i in parents {
            list = children(list.get(*i)?)?;
        }
        list.get(*last)
    }
    pub fn body(&self, source: &SourceRef) -> Option<&[Entry]> {
        children(self.entry(source)?)
    }
}
fn numeric_suffix_alias(id: &str) -> Option<String> {
    let (ns, n) = id.rsplit_once('.')?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = n.trim_start_matches('0');
    Some(format!("{ns}.{}", if n.is_empty() { "0" } else { n }))
}
fn numeric_field(
    body: &[Entry],
    key: &str,
    skip_block: bool,
    issues: &mut Vec<String>,
) -> Option<u64> {
    let mut a = body
        .iter()
        .filter_map(assignment)
        .filter(|(k, _, v)| *k == key && !(skip_block && block(v).is_some()));
    let Some((_, op, v)) = a.next() else {
        return Some(0);
    };
    if a.next().is_some() {
        issues.push(format!("duplicate {key} declarations"));
        return None;
    }
    if op != "=" {
        issues.push(format!("non-assignment {key} declaration"));
        return None;
    }
    match atom(v).and_then(|s| s.parse::<u64>().ok()) {
        Some(v) => Some(v),
        None => {
            issues.push(format!("{key} is not a literal nonnegative integer"));
            None
        }
    }
}
/// The installed effects_documentation.md describes hours + days*24 + months*30*24,
/// and independent random_hours and random_days (exclusive upper bounds, converted to hours).
/// Scalar `random` is the backwards-compatible alias for random_hours; a random block is
/// a grouped effect, NOT a delay. A zero component denotes absent/zero declared addition.
/// No random sample, calendar advancement, trigger evaluation or event invocation is performed.
pub fn documented_delay(body: &[Entry]) -> DelayMetadata {
    let mut uncertainties = Vec::new();
    let h = numeric_field(body, "hours", false, &mut uncertainties);
    let d = numeric_field(body, "days", false, &mut uncertainties);
    let m = numeric_field(body, "months", false, &mut uncertainties);
    let base_hours = match (h, d, m) {
        (Some(h), Some(d), Some(m)) => {
            let v = d.checked_mul(24).and_then(|d| {
                m.checked_mul(720)
                    .and_then(|m| h.checked_add(d)?.checked_add(m))
            });
            if v.is_none() {
                uncertainties.push("base delay hours overflow".into())
            }
            v
        }
        _ => None,
    };
    let rh_present = body
        .iter()
        .filter_map(assignment)
        .any(|(k, _, _)| k == "random_hours");
    let alias_present = body
        .iter()
        .filter_map(assignment)
        .any(|(k, _, v)| k == "random" && block(v).is_none());
    let random_hours_exclusive = if rh_present && alias_present {
        uncertainties.push("both random_hours and scalar random alias declared".into());
        None
    } else if alias_present {
        numeric_field(body, "random", true, &mut uncertainties)
    } else {
        numeric_field(body, "random_hours", false, &mut uncertainties)
    };
    let random_days_hours_exclusive = numeric_field(body, "random_days", false, &mut uncertainties)
        .and_then(|d| {
            let v = d.checked_mul(24);
            if v.is_none() {
                uncertainties.push("random_days hour bound overflow".into())
            }
            v
        });
    DelayMetadata {
        base_hours,
        random_hours_exclusive,
        random_days_hours_exclusive,
        uncertainties,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn documented_delay_components_are_additive() {
        let p = crate::script::parse(
            "hours=12 days=5 months=1 random_hours=18 random_days=2 random={chance=50}",
        )
        .unwrap();
        let d = documented_delay(&p);
        assert_eq!(d.base_hours, Some(852));
        assert_eq!(d.random_hours_exclusive, Some(18));
        assert_eq!(d.random_days_hours_exclusive, Some(48));
        assert!(d.uncertainties.is_empty());
    }
    #[test]
    fn delay_alias_and_nonliteral_or_duplicate_are_not_guessed() {
        let p =
            crate::script::parse("days=2 days=3 random=6 random_hours=12 random_days=var:dynamic")
                .unwrap();
        let d = documented_delay(&p);
        assert_eq!(d.base_hours, None);
        assert_eq!(d.random_hours_exclusive, None);
        assert_eq!(d.random_days_hours_exclusive, None);
        assert_eq!(d.uncertainties.len(), 3);
        let p = crate::script::parse("random=6").unwrap();
        let d = documented_delay(&p);
        assert_eq!(d.base_hours, Some(0));
        assert_eq!(d.random_hours_exclusive, Some(6));
        assert_eq!(d.random_days_hours_exclusive, Some(0));
    }
    #[test]
    fn event_definitions_keep_raw_ids_and_nested_references() {
        let mut c = Catalog::default();
        assert!(c.add_text("events/a.txt".into(),FileKind::Events,"add_namespace=x country_event={id=x.01 is_triggered_only=yes trigger={always=yes} immediate={country_event={id=x.2 days=2}} option={name=x.a} option={name=x.b news_event={id=x.99}}} country_event={id=x.2}"));
        c.finish();
        assert_eq!(c.events.len(), 2);
        let d = &c.events["x.01"][0];
        assert_eq!(d.triggered_only, Some(true));
        assert!(d.has_trigger && d.has_immediate);
        assert_eq!(d.option_count, 2);
        assert!(c.body(&d.source).unwrap().len() > 4);
        assert_eq!(c.event_calls.len(), 2);
        assert_eq!(c.event_calls[0].delay.base_hours, Some(48));
        assert!(
            c.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::UnresolvedEvent)
        );
    }
    #[test]
    fn duplicate_undeclared_and_malformed_diagnostics() {
        let mut c = Catalog::default();
        assert!(c.add_text(
            "events/a.txt".into(),
            FileKind::Events,
            "country_event={id=x.1} news_event={id=x.1} country_event={}"
        ));
        assert!(!c.add_text(
            "events/b.txt".into(),
            FileKind::Events,
            "country_event={id=x.2"
        ));
        c.finish();
        assert_eq!(c.events["x.1"].len(), 2);
        assert_eq!(c.attempted_event_files, 2);
        assert_eq!(c.parsed_event_files, 1);
        for k in [
            DiagnosticKind::MalformedFile,
            DiagnosticKind::MalformedDeclaration,
            DiagnosticKind::DuplicateEventId,
            DiagnosticKind::UndeclaredNamespace,
        ] {
            assert!(c.diagnostics.iter().any(|d| d.kind == k), "missing {k:?}");
        }
    }
    #[test]
    fn focus_tree_groups_and_references_are_not_flattened() {
        let mut c = Catalog::default();
        assert!(c.add_text("common/national_focus/a.txt".into(),FileKind::Focus,"focus_tree={id=tree shared_focus=shared focus={id=a cost=10 prerequisite={focus=b focus=c} prerequisite={focus=d} relative_position_id=b mutually_exclusive={focus=z} completion_reward={country_event={id=x.1 hours=3}}} focus={id=b}} shared_focus={id=shared}"));
        c.finish();
        assert_eq!(c.focuses.len(), 3);
        let a = &c.focuses["a"][0];
        assert_eq!(a.tree_id.as_deref(), Some("tree"));
        assert_eq!(a.cost.as_deref(), Some("10"));
        assert_eq!(
            a.prerequisite_groups,
            vec![vec!["b".to_owned(), "c".to_owned()], vec!["d".to_owned()]]
        );
        assert_eq!(c.event_calls.len(), 1);
        assert!(
            c.focus_refs
                .iter()
                .any(|r| r.kind == FocusReferenceKind::SharedImport && r.target == "shared")
        );
        assert!(
            c.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::UnresolvedFocus)
        );
        assert!(c.body(&a.source).is_some());
    }
    #[test]
    #[ignore = "requires original HOI4"]
    fn original_regression() {
        let root = std::env::var_os("HOI4_DIR").expect("HOI4_DIR");
        let c = Catalog::load(Path::new(&root)).unwrap();
        println!(
            "events files {}/{}, focus files {}/{}, events {}, event ids {}, namespaces {}, focuses {}, focus ids {}, trees {}, calls {}, focus refs {}, diagnostics {}",
            c.parsed_event_files,
            c.attempted_event_files,
            c.parsed_focus_files,
            c.attempted_focus_files,
            c.events.values().map(Vec::len).sum::<usize>(),
            c.events.len(),
            c.namespaces.len(),
            c.focuses.values().map(Vec::len).sum::<usize>(),
            c.focuses.len(),
            c.focus_trees.len(),
            c.event_calls.len(),
            c.focus_refs.len(),
            c.diagnostics.len()
        );
        let mut by = BTreeMap::new();
        for d in &c.diagnostics {
            *by.entry(d.kind).or_insert(0usize) += 1;
        }
        println!("diagnostics by kind {by:?}");
        assert!(c.events.len() > 6000);
        assert!(c.focuses.len() > 10000);
    }
}
