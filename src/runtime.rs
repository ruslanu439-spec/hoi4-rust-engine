//! In-memory initial-state runtime for the supported explicit facts. No game saves/executable are modified.
use crate::{
    country::{CountryDataset, CountrySnapshot},
    diplomacy::{ObservedRelationKind, decode_directional_entry},
    effects::{
        EquipmentStockObservationError, ExecutionReport, HaltReason, RuntimeFacts,
        conditional_ladder, execute_with_global_flag_draft,
    },
    facts::{country_facts, state_facts},
    history::{Date, Snapshot, StateSnapshot},
    scheduler::DateLabel,
    script::{Entry, Value},
    triggers::{
        GlobalFlagView, Scope, TriggerFacts, Truth, evaluate_with_runtime_flag_view,
        predicate_tooltip_metadata, predicate_tooltip_name, predicate_tooltip_valid,
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
#[derive(Debug, Default)]
pub struct RuntimeWorld {
    pub countries: BTreeMap<String, RuntimeFacts>,
    pub states: BTreeMap<u32, RuntimeFacts>,
    /// Caller-observed global flag presence. Missing names are unknown; false is
    /// a known absence. No local scope duplicates this map.
    pub global_flags: BTreeMap<String, bool>,
    pub country_diagnostics: Vec<String>,
    pub unimplemented_country_commands: usize,
    pub unimplemented_state_commands: usize,
}
/// World-bound equipment bucket observations require both the recipient and
/// producer to be exact canonical existing country identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldEquipmentStockObservationError {
    MissingOrInvalidCountry { tag: String },
    Observation(EquipmentStockObservationError),
}
/// One caller-selected, explicitly eligible effect block. No scope selection,
/// target routing, autonomous event generation or transfer semantics are inferred.
#[derive(Debug, Clone, Copy)]
pub enum RuntimeAction<'a> {
    Country(&'a str, &'a [Entry]),
    State(u32, &'a [Entry]),
}

/// A caller-bound exact ROOT identity. It is not inferred from the current
/// action, a runtime calendar, history, or the name of an event hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiteralRootBinding<'a> {
    Country(&'a str),
    State(u32),
}
impl<'a> LiteralRootBinding<'a> {
    fn action(self, body: &'a [Entry]) -> RuntimeAction<'a> {
        match self {
            Self::Country(tag) => RuntimeAction::Country(tag, body),
            Self::State(id) => RuntimeAction::State(id, body),
        }
    }
}

/// One explicitly selected current action with a separately bound ROOT.
/// The binding is fixed throughout that block and is never inferred.
#[derive(Debug, Clone, Copy)]
pub struct RootBoundAction<'a> {
    pub current: RuntimeAction<'a>,
    pub root: LiteralRootBinding<'a>,
}
#[derive(Debug)]
pub enum RuntimeBatchError<'a> {
    MissingCountry {
        action_index: usize,
        tag: String,
    },
    MissingState {
        action_index: usize,
        id: u32,
    },
    /// The report describes attempted execution on a draft; none of those
    /// mutations, including earlier successful actions, were committed.
    Halted {
        action_index: usize,
        report: ExecutionReport<'a>,
    },
}
/// A successfully committed source block in an explicit literal-scope transaction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiteralScopeReceipt {
    pub applied: usize,
    pub selected_branches: usize,
}

/// Zero-based source block and original AST path of a rejected transaction.
/// No projected local or global mutations have been committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralScopeError {
    pub block: usize,
    pub path: Vec<usize>,
    pub reason: HaltReason,
}

fn literal_country_tag(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && tag.bytes().any(|b| b.is_ascii_uppercase())
}

fn body_of(action: RuntimeAction<'_>) -> &[Entry] {
    match action {
        RuntimeAction::Country(_, body) | RuntimeAction::State(_, body) => body,
    }
}

/// Recognize literal route shapes in explicitly admitted effect lists. Other entries stay with
/// the caller's active scope; the existing local executor decides their support.
/// Numeric random-list weights and nested routing cannot reach this helper.
fn literal_scope_entry(entry: &Entry) -> Option<Result<RuntimeAction<'_>, HaltReason>> {
    let Entry::Assign { key, op, value } = entry else {
        return None;
    };
    let numeric = !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit());
    let country = literal_country_tag(key) && !matches!(key.as_str(), "AND" | "NOT");
    if !numeric && !country {
        return None;
    }
    if op != "=" {
        return Some(Err(HaltReason::InvalidShape));
    }
    let Value::Block(body) = value else {
        return Some(Err(HaltReason::InvalidShape));
    };
    Some(if numeric {
        match key
            .parse::<u32>()
            .ok()
            .filter(|id| *id != 0 && !key.starts_with('0'))
        {
            Some(id) => Ok(RuntimeAction::State(id, body)),
            None => Err(HaltReason::InvalidShape),
        }
    } else {
        Ok(RuntimeAction::Country(key, body))
    })
}

/// Recognize exact ROOT block routing only when this block has an explicit
/// binding. The legacy path does not even recognize ROOT as a literal scope.
fn bound_literal_scope_entry<'a>(
    entry: &'a Entry,
    root: Option<LiteralRootBinding<'a>>,
) -> Option<Result<RuntimeAction<'a>, HaltReason>> {
    if let Some(root) = root
        && let Entry::Assign { key, op, value } = entry
        && key == "ROOT"
    {
        if op != "=" {
            return Some(Err(HaltReason::InvalidShape));
        }
        let Value::Block(body) = value else {
            return Some(Err(HaltReason::InvalidShape));
        };
        return Some(Ok(root.action(body)));
    }
    literal_scope_entry(entry)
}
/// Scope and branch transitions both consume depth. No dynamic scope frame or
/// collection iteration is supported by this explicit transaction.
const MAX_LITERAL_SCOPE_DEPTH: usize = 64;

fn literal_scope_error(
    block: usize,
    parent: &[usize],
    at: usize,
    reason: HaltReason,
) -> LiteralScopeError {
    let mut path = parent.to_vec();
    path.push(at);
    LiteralScopeError {
        block,
        path,
        reason,
    }
}

struct LiteralScopeDraft<'w, 'r> {
    base: &'w RuntimeWorld,
    countries: BTreeMap<String, RuntimeFacts>,
    states: BTreeMap<u32, RuntimeFacts>,
    staged_globals: BTreeMap<String, bool>,
    directional_writes: BTreeMap<(String, ObservedRelationKind, String), bool>,
    occurrence_date: Option<DateLabel>,
    root_binding: Option<LiteralRootBinding<'r>>,
}

impl<'w, 'r> LiteralScopeDraft<'w, 'r> {
    fn new(base: &'w RuntimeWorld, occurrence_date: Option<DateLabel>) -> Self {
        LiteralScopeDraft {
            base,
            countries: BTreeMap::new(),
            states: BTreeMap::new(),
            staged_globals: BTreeMap::new(),
            directional_writes: BTreeMap::new(),
            occurrence_date,
            root_binding: None,
        }
    }

    /// Clone each touched scope once; the base world is never changed while
    /// guards/effects are being interpreted. A selected calendar date belongs
    /// only to the transaction's drafts.
    fn ensure(&mut self, action: RuntimeAction<'_>) -> Result<(), HaltReason> {
        self.base
            .validate_literal_scope(action, self.occurrence_date)?;
        let date = self.occurrence_date;
        match action {
            RuntimeAction::Country(tag, _) => {
                if !self.countries.contains_key(tag) {
                    let mut facts = self.base.countries[tag].clone();
                    if let Some(date) = date {
                        facts.triggers.observed_date = Some(date);
                    }
                    self.countries.insert(tag.to_owned(), facts);
                }
            }
            RuntimeAction::State(id, _) => {
                if !self.states.contains_key(&id) {
                    let mut facts = self.base.states[&id].clone();
                    if let Some(date) = date {
                        facts.triggers.observed_date = Some(date);
                    }
                    self.states.insert(id, facts);
                }
            }
        }
        Ok(())
    }

    /// Read the canonical staged facts, or borrow the untouched base scope.
    /// Predicate-only targets never enter the set of changed scopes.
    fn guard_facts(&self, action: RuntimeAction<'_>) -> Option<&RuntimeFacts> {
        self.base
            .validate_literal_scope(action, self.occurrence_date)
            .ok()?;
        match action {
            RuntimeAction::Country(tag, _) => self
                .countries
                .get(tag)
                .or_else(|| self.base.countries.get(tag)),
            RuntimeAction::State(id, _) => {
                self.states.get(&id).or_else(|| self.base.states.get(&id))
            }
        }
    }

    fn guard(&self, action: RuntimeAction<'_>, entries: &[Entry]) -> Truth {
        self.guard_fold(action, entries.iter(), true, 0, 0)
    }

    /// Retain the local evaluator's three-valued short-circuit logic, with
    /// separate bounds on total predicate and literal-scope recursion.
    fn guard_fold<'a>(
        &self,
        action: RuntimeAction<'_>,
        entries: impl Iterator<Item = &'a Entry>,
        conjunction: bool,
        depth: usize,
        scope_depth: usize,
    ) -> Truth {
        let mut result = if conjunction {
            Truth::True
        } else {
            Truth::False
        };
        for entry in entries {
            let truth = self.guard_entry(action, entry, depth, scope_depth);
            result = if conjunction {
                result.and(truth)
            } else {
                result.or(truth)
            };
            if (conjunction && result == Truth::False) || (!conjunction && result == Truth::True) {
                break;
            }
        }
        result
    }

    fn guard_entry(
        &self,
        action: RuntimeAction<'_>,
        entry: &Entry,
        depth: usize,
        scope_depth: usize,
    ) -> Truth {
        // Match the legacy trigger evaluator's depth limit, with the more
        // restrictive literal-scope transition limit already used for effects.
        if depth >= 256 {
            return Truth::Unknown;
        }
        let Entry::Assign { key, op, value } = entry else {
            return Truth::Unknown;
        };
        if let Value::Block(body) = value {
            if op != "=" {
                return Truth::Unknown;
            }
            match key.as_str() {
                "AND" | "and" => {
                    return self.guard_fold(action, body.iter(), true, depth + 1, scope_depth);
                }
                "OR" | "or" => {
                    return self.guard_fold(action, body.iter(), false, depth + 1, scope_depth);
                }
                // NOT is NOR over children. Uppercase NOR is Norway's
                // literal country tag, not another boolean operator.
                "NOT" | "not" => {
                    return self
                        .guard_fold(action, body.iter(), false, depth + 1, scope_depth)
                        .negate();
                }
                _ if predicate_tooltip_name(key) => {
                    if !predicate_tooltip_valid(body) {
                        return Truth::Unknown;
                    }
                    return self.guard_fold(
                        action,
                        body.iter()
                            .filter(|e| predicate_tooltip_metadata(e).is_none()),
                        true,
                        depth + 1,
                        scope_depth,
                    );
                }
                _ => {}
            }
            if let Some(target) = bound_literal_scope_entry(entry, self.root_binding) {
                let Ok(target) = target else {
                    return Truth::Unknown;
                };
                if scope_depth >= MAX_LITERAL_SCOPE_DEPTH || self.guard_facts(target).is_none() {
                    return Truth::Unknown;
                }
                return self.guard_fold(
                    target,
                    body_of(target).iter(),
                    true,
                    depth + 1,
                    scope_depth + 1,
                );
            }
        }
        let Some(facts) = self.guard_facts(action) else {
            return Truth::Unknown;
        };
        if key == "date" && matches!(value, Value::Atom(_)) {
            if let Some(date) = self.occurrence_date {
                // Date comparison is an isolated atom in the existing
                // evaluator and does not consult scope-local maps. Give it
                // only the caller-selected occurrence date, without cloning
                // a read-only target or leaking that ephemeral observation.
                return crate::triggers::evaluate_entry(
                    entry,
                    &TriggerFacts {
                        observed_date: Some(date),
                        ..Default::default()
                    },
                );
            }
        }
        // All other leaves/structured predicates retain the established
        // scope-local and staged world-global evaluator. In particular,
        // unbound ROOT, FROM/PREV/THIS and iterator wrappers remain Unknown.
        evaluate_with_runtime_flag_view(
            std::slice::from_ref(entry),
            &facts.triggers,
            &facts.state_flags,
            &facts.variables,
            facts.country_political_power,
            GlobalFlagView {
                base: Some(&self.base.global_flags),
                staged: Some(&self.staged_globals),
            },
        )
    }
    /// Relation effects are the only newly admitted cross-country primitive.
    /// Validate the counterpart identity without cloning it just for a read;
    /// ensure the country whose canonical map changes on this same draft.
    fn directional_relation(
        &mut self,
        action: RuntimeAction<'_>,
        entry: &Entry,
    ) -> Option<Result<(), HaltReason>> {
        let actor = match action {
            RuntimeAction::Country(tag, _) => Some(tag),
            RuntimeAction::State(_, _) => None,
        };
        let decoded = decode_directional_entry(actor, entry)?;
        Some((|| {
            let (kind, country, other, active) = decoded?;
            let key = (country.to_owned(), kind, other.to_owned());
            if self
                .directional_writes
                .get(&key)
                .is_some_and(|prior| *prior != active)
            {
                return Err(HaltReason::InvalidShape);
            }
            self.base
                .validate_literal_scope(RuntimeAction::Country(other, &[]), self.occurrence_date)?;
            self.ensure(RuntimeAction::Country(country, &[]))?;
            let facts = self
                .countries
                .get_mut(country)
                .expect("ensured canonical country");
            kind.map_mut(&mut facts.triggers.country)
                .insert(other.into(), active);
            self.directional_writes.insert(key, active);
            Ok(())
        })())
    }
    fn execute_entry<'a>(
        &mut self,
        action: RuntimeAction<'_>,
        entry: &'a Entry,
    ) -> ExecutionReport<'a> {
        let facts = match action {
            RuntimeAction::Country(tag, _) => self.countries.get_mut(tag),
            RuntimeAction::State(id, _) => self.states.get_mut(&id),
        }
        .expect("ensured active scope");
        execute_with_global_flag_draft(
            std::slice::from_ref(entry),
            facts,
            &self.base.global_flags,
            &mut self.staged_globals,
        )
    }

    fn list<'a>(
        &mut self,
        action: RuntimeAction<'a>,
        entries: &'a [Entry],
        offset: usize,
        allow_literal: bool,
        block: usize,
        parent: &mut Vec<usize>,
        receipt: &mut LiteralScopeReceipt,
    ) -> Result<(), LiteralScopeError> {
        let mut i = 0;
        while i < entries.len() {
            let entry = &entries[i];
            if matches!(entry, Entry::Assign { key, .. } if key == "if" || key == "IF") {
                if parent.len() >= MAX_LITERAL_SCOPE_DEPTH {
                    return Err(literal_scope_error(
                        block,
                        parent,
                        offset + i,
                        HaltReason::NestingLimit,
                    ));
                }
                let (end, branches) = conditional_ladder(entries, i)
                    .map_err(|reason| literal_scope_error(block, parent, offset + i, reason))?;
                for (index, body, limit) in branches {
                    match limit.map_or(Truth::True, |(_, predicate)| self.guard(action, predicate))
                    {
                        Truth::False => continue,
                        Truth::Unknown => {
                            return Err(literal_scope_error(
                                block,
                                parent,
                                offset + index,
                                HaltReason::UnknownCondition,
                            ));
                        }
                        Truth::True => {
                            receipt.selected_branches += 1;
                            parent.push(offset + index);
                            // Guard before both body fragments, then execute
                            // their effects in order with the exact AST offsets.
                            let result = if let Some((limit_index, _)) = limit {
                                self.list(
                                    action,
                                    &body[..limit_index],
                                    0,
                                    true,
                                    block,
                                    parent,
                                    receipt,
                                )
                                .and_then(|()| {
                                    self.list(
                                        action,
                                        &body[limit_index + 1..],
                                        limit_index + 1,
                                        true,
                                        block,
                                        parent,
                                        receipt,
                                    )
                                })
                            } else {
                                self.list(action, body, 0, true, block, parent, receipt)
                            };
                            parent.pop();
                            result?;
                            break;
                        }
                    }
                }
                i = end;
                continue;
            }

            if allow_literal
                && let Some(target) = bound_literal_scope_entry(entry, self.root_binding)
            {
                if parent.len() >= MAX_LITERAL_SCOPE_DEPTH {
                    return Err(literal_scope_error(
                        block,
                        parent,
                        offset + i,
                        HaltReason::NestingLimit,
                    ));
                }
                let target = target
                    .map_err(|reason| literal_scope_error(block, parent, offset + i, reason))?;
                self.ensure(target)
                    .map_err(|reason| literal_scope_error(block, parent, offset + i, reason))?;
                parent.push(offset + i);
                // Direct second literal nesting remains unsupported. However,
                // a supported selected IF/ELSE arm inside this scope is also
                // an explicitly admitted effect-list position.
                let result = self.list(target, body_of(target), 0, false, block, parent, receipt);
                parent.pop();
                result?;
            } else if let Some(projected) = self.directional_relation(action, entry) {
                projected
                    .map_err(|reason| literal_scope_error(block, parent, offset + i, reason))?;
                receipt.applied += 1;
            } else {
                let report = self.execute_entry(action, entry);
                if let Some(halt) = report.halt {
                    let mut path = parent.clone();
                    let mut local = halt.path;
                    if local.is_empty() {
                        local.push(offset + i);
                    } else {
                        local[0] += offset + i;
                    }
                    path.extend(local);
                    return Err(LiteralScopeError {
                        block,
                        path,
                        reason: halt.reason,
                    });
                }
                receipt.applied += report.applied;
                receipt.selected_branches += report.selected_branches;
            }
            i += 1;
        }
        Ok(())
    }
}
impl RuntimeWorld {
    pub fn insert_country(&mut self, tag: &str, s: &CountrySnapshot) {
        self.countries.insert(
            tag.into(),
            RuntimeFacts {
                triggers: country_facts(tag, s),
                variables: s.numeric_variables.clone(),
                ..Default::default()
            },
        );
    }
    /// Explicitly confirm a known literal type/producer quantity in the
    /// recipient's observed stock bucket. This is not the aggregate
    /// ProductionBook, specific model selection, producer stock debit or
    /// proof that any historical effect occurred. Validate both identities
    /// before delegating the exact catalog witness and sealed observation.
    pub fn observe_confirmed_equipment_stock_bucket(
        &mut self,
        catalog: &crate::production::Catalog,
        recipient: &str,
        equipment: &str,
        producer: &str,
        quantity: u64,
        caller_confirmed_exact_bucket: bool,
    ) -> Result<(), WorldEquipmentStockObservationError> {
        use WorldEquipmentStockObservationError::*;
        for tag in [recipient, producer] {
            self.validate_literal_scope(RuntimeAction::Country(tag, &[]), None)
                .map_err(|_| MissingOrInvalidCountry { tag: tag.into() })?;
        }
        self.countries
            .get_mut(recipient)
            .expect("validated recipient")
            .observe_confirmed_equipment_stock_bucket(
                catalog,
                equipment,
                producer,
                quantity,
                caller_confirmed_exact_bucket,
            )
            .map_err(Observation)
    }
    pub fn insert_state(&mut self, s: &StateSnapshot) {
        self.states.insert(
            s.id,
            RuntimeFacts {
                triggers: state_facts(s),
                ..Default::default()
            },
        );
    }
    pub fn load(root: &Path, date: Date) -> Result<Self, String> {
        let history = Snapshot::load(root, date)?;
        let countries = CountryDataset::load(root, date)?;
        Ok(Self::from_datasets(history, countries))
    }

    /// Load the supported initial facts from explicitly ordered merge-only directory layers.
    /// This mode doesn't interpret launcher order, descriptors, DLC or replace_path semantics.
    /// As in the vanilla loaders, only direct .txt children of these history/tag directories apply.
    pub fn load_merge_only(base: &Path, mods: &[PathBuf], date: Date) -> Result<Self, String> {
        Self::load_selected_history(date, "merge-only", |prefix| {
            crate::mod_overlay::LayeredFiles::build(base, mods, prefix)
        })
    }

    /// Load direct history/tag text files using caller-defined directory masks
    /// and layer order. No descriptor, launcher, dependency or DLC semantics are
    /// inferred; this is an explicit file selection policy, not game mod loading.
    /// A mask can remove entire required input directories, in which case a
    /// missing collection of direct text files is rejected rather than guessed.
    pub fn load_with_subtree_replacements(
        base: &Path,
        layers: &[crate::mod_overlay::SubtreeLayer],
        date: Date,
    ) -> Result<Self, String> {
        Self::load_selected_history(date, "explicit replacement", |prefix| {
            crate::mod_overlay::LayeredFiles::build_with_subtree_replacements(base, layers, prefix)
        })
    }

    fn load_selected_history(
        date: Date,
        mode: &str,
        resolve: impl Fn(&Path) -> Result<crate::mod_overlay::LayeredFiles, String>,
    ) -> Result<Self, String> {
        let selected = |prefix: &str| {
            let prefix = Path::new(prefix);
            let layer = resolve(prefix)?;
            let files: Vec<_> = layer
                .files()
                .iter()
                .filter(|r| {
                    r.relative.parent() == Some(prefix)
                        && r.relative
                            .extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("txt"))
                })
                .map(|r| r.source.clone())
                .collect();
            if files.is_empty() {
                return Err(format!("no {mode} data files in {}", prefix.display()));
            }
            Ok(files)
        };
        let history = Snapshot::from_files(
            selected("common/country_tags")?,
            selected("history/states")?,
            date,
        )?;
        let countries = CountryDataset::from_files(selected("history/countries")?, date)?;
        Ok(Self::from_datasets(history, countries))
    }
    fn from_datasets(history: Snapshot, countries: CountryDataset) -> Self {
        let mut world = Self::default();
        for (tag, s) in &countries.snapshots {
            world.insert_country(tag, s);
        }
        for s in history.states.values() {
            world.insert_state(s);
        }
        world.country_diagnostics = countries.errors;
        world.unimplemented_country_commands = countries.deferred.values().sum();
        world.unimplemented_state_commands = history.deferred_commands;
        world
    }
    pub fn eval_country(&self, tag: &str, entries: &[Entry]) -> Truth {
        self.countries
            .get(tag)
            .map(|f| f.evaluate_with_global_flags(entries, &self.global_flags))
            .unwrap_or(Truth::Unknown)
    }
    pub fn eval_state(&self, id: u32, entries: &[Entry]) -> Truth {
        self.states
            .get(&id)
            .map(|f| f.evaluate_with_global_flags(entries, &self.global_flags))
            .unwrap_or(Truth::Unknown)
    }
    /// Apply an explicit, finite sequence across existing country/state scopes
    /// as one all-or-nothing transaction. Blocks execute in caller order; two
    /// blocks targeting the same scope observe earlier draft mutations.
    ///
    /// Only touched scopes are cloned, each at most once. A missing target or
    /// unsupported/unknown effect abandons every draft. No roster, scheduler,
    /// event or diagnostic changes are made. An empty batch is a no-op.
    /// On success, reports correspond one-to-one to committed action blocks.
    pub fn execute_batch<'a>(
        &mut self,
        actions: &[RuntimeAction<'a>],
    ) -> Result<Vec<ExecutionReport<'a>>, RuntimeBatchError<'a>> {
        self.execute_batch_at_date(actions, None)
    }

    pub(crate) fn execute_batch_at_date<'a>(
        &mut self,
        actions: &[RuntimeAction<'a>],
        occurrence_date: Option<DateLabel>,
    ) -> Result<Vec<ExecutionReport<'a>>, RuntimeBatchError<'a>> {
        use std::collections::btree_map::Entry as MapEntry;
        let mut countries = BTreeMap::new();
        let mut states = BTreeMap::new();
        let mut reports = Vec::with_capacity(actions.len());
        let mut staged_globals = BTreeMap::new();

        for (action_index, action) in actions.iter().enumerate() {
            let (facts, entries) = match *action {
                RuntimeAction::Country(tag, entries) => {
                    let draft = match countries.entry(tag) {
                        MapEntry::Occupied(entry) => entry.into_mut(),
                        MapEntry::Vacant(entry) => {
                            entry.insert(self.countries.get(tag).cloned().ok_or_else(|| {
                                RuntimeBatchError::MissingCountry {
                                    action_index,
                                    tag: tag.to_owned(),
                                }
                            })?)
                        }
                    };
                    (draft, entries)
                }
                RuntimeAction::State(id, entries) => {
                    let draft = match states.entry(id) {
                        MapEntry::Occupied(entry) => entry.into_mut(),
                        MapEntry::Vacant(entry) => entry.insert(
                            self.states
                                .get(&id)
                                .cloned()
                                .ok_or(RuntimeBatchError::MissingState { action_index, id })?,
                        ),
                    };
                    (draft, entries)
                }
            };
            if let Some(date) = occurrence_date {
                facts.triggers.observed_date = Some(date);
            }
            let report = execute_with_global_flag_draft(
                entries,
                facts,
                &self.global_flags,
                &mut staged_globals,
            );
            if !report.complete() {
                return Err(RuntimeBatchError::Halted {
                    action_index,
                    report,
                });
            }
            reports.push(report);
        }

        // While preparing drafts, self is exclusively borrowed and neither
        // roster has changed. Every target here was validated above.
        for (tag, mut draft) in countries {
            if occurrence_date.is_some() {
                draft.triggers.observed_date = None;
            }
            *self.countries.get_mut(tag).expect("validated country") = draft;
        }
        for (id, mut draft) in states {
            if occurrence_date.is_some() {
                draft.triggers.observed_date = None;
            }
            *self.states.get_mut(&id).expect("validated state") = draft;
        }
        self.global_flags.extend(staged_globals);
        Ok(reports)
    }
    /// Explicitly opt into literal country/state targets in root and selected branch bodies.
    /// Each input action supplies its own known root scope. Contiguous
    /// unwrapped entries execute in that root; direct literal target blocks
    /// switch for their body. Supported selected IF/ELSE arms may route literal
    /// scopes again; directly nested target blocks, dynamic routing, loops,
    /// owner/controller resolution and automatic dispatch remain unsupported.
    /// All input blocks form one atomic transaction.
    pub fn execute_literal_scoped_batch(
        &mut self,
        blocks: &[RuntimeAction<'_>],
    ) -> Result<Vec<LiteralScopeReceipt>, LiteralScopeError> {
        self.execute_literal_scoped_batch_at_date(blocks, None)
    }

    /// Explicit caller-bound ROOT blocks, not an event/hook frame resolver.
    /// Each action has one immutable binding, independently validated before
    /// its block executes. Exact ROOT = { ... } predicates and admitted
    /// effect-list scope blocks can use it. ROOT atoms, FROM/PREV/THIS,
    /// collections, and automatic ROOT inference remain unsupported.
    pub fn execute_literal_scoped_batch_with_root(
        &mut self,
        blocks: &[RootBoundAction<'_>],
    ) -> Result<Vec<LiteralScopeReceipt>, LiteralScopeError> {
        self.execute_literal_scoped_batch_with_root_at_date(blocks, None)
    }

    /// Internal timed scenario bridge. The caller supplies the same explicit
    /// binding and a selected occurrence date; ordinary calls never infer it.
    pub(crate) fn execute_literal_scoped_batch_with_root_at_date(
        &mut self,
        blocks: &[RootBoundAction<'_>],
        occurrence_date: Option<DateLabel>,
    ) -> Result<Vec<LiteralScopeReceipt>, LiteralScopeError> {
        self.execute_literal_scoped_batch_with_bindings(
            blocks.iter().map(|b| (b.current, Some(b.root))),
            occurrence_date,
        )
    }

    pub(crate) fn execute_literal_scoped_batch_at_date<'a>(
        &mut self,
        blocks: &[RuntimeAction<'a>],
        occurrence_date: Option<DateLabel>,
    ) -> Result<Vec<LiteralScopeReceipt>, LiteralScopeError> {
        self.execute_literal_scoped_batch_with_bindings(
            blocks.iter().copied().map(|current| (current, None)),
            occurrence_date,
        )
    }

    fn execute_literal_scoped_batch_with_bindings<'a>(
        &mut self,
        blocks: impl ExactSizeIterator<Item = (RuntimeAction<'a>, Option<LiteralRootBinding<'a>>)>,
        occurrence_date: Option<DateLabel>,
    ) -> Result<Vec<LiteralScopeReceipt>, LiteralScopeError> {
        let (receipts, countries, states, staged_globals) = {
            let mut draft = LiteralScopeDraft::new(self, occurrence_date);
            let mut receipts = Vec::with_capacity(blocks.len());
            for (block, (root, binding)) in blocks.enumerate() {
                // Validate the caller's binding even when the body does not
                // mention ROOT. No clone is needed for that validation.
                if let Some(binding) = binding {
                    draft
                        .base
                        .validate_literal_scope(binding.action(&[]), occurrence_date)
                        .map_err(|reason| LiteralScopeError {
                            block,
                            path: Vec::new(),
                            reason,
                        })?;
                }
                draft.root_binding = binding;
                draft.ensure(root).map_err(|reason| LiteralScopeError {
                    block,
                    path: Vec::new(),
                    reason,
                })?;
                let mut receipt = LiteralScopeReceipt::default();
                draft.list(
                    root,
                    body_of(root),
                    0,
                    true,
                    block,
                    &mut Vec::new(),
                    &mut receipt,
                )?;
                receipts.push(receipt);
            }
            (
                receipts,
                draft.countries,
                draft.states,
                draft.staged_globals,
            )
        };
        // Every touched identity was checked before cloning it; no roster or
        // shared global data changed while executing. Commit the whole draft.
        for (tag, mut facts) in countries {
            if occurrence_date.is_some() {
                facts.triggers.observed_date = None;
            }
            *self.countries.get_mut(&tag).expect("validated country") = facts;
        }
        for (id, mut facts) in states {
            if occurrence_date.is_some() {
                facts.triggers.observed_date = None;
            }
            *self.states.get_mut(&id).expect("validated state") = facts;
        }
        self.global_flags.extend(staged_globals);
        Ok(receipts)
    }

    fn validate_literal_scope(
        &self,
        action: RuntimeAction<'_>,
        occurrence_date: Option<DateLabel>,
    ) -> Result<(), HaltReason> {
        let facts = match action {
            RuntimeAction::Country(tag, _) if literal_country_tag(tag) => {
                self.countries.get(tag).filter(|facts| {
                    facts.triggers.scope == Scope::Country
                        && facts.triggers.country.tag.as_deref() == Some(tag)
                })
            }
            RuntimeAction::State(id, _) if id > 0 => self.states.get(&id).filter(|facts| {
                facts.triggers.scope == Scope::State && facts.triggers.state.id == Some(id)
            }),
            _ => return Err(HaltReason::InvalidShape),
        }
        .ok_or(HaltReason::WrongOrUnknownScope)?;
        if occurrence_date.is_some() && facts.triggers.observed_date.is_some() {
            return Err(HaltReason::InvalidShape);
        }
        Ok(())
    }

    /// Project ONLY explicitly selected state owner/controller relationships
    /// from literal assignments, as one validated transaction. Supported forms
    /// (installed effects_documentation.md and literal source uses):
    ///
    /// - Country scope: set_state_controller = <state id>, transfer_state = <state id>
    /// - State scope: set_state_owner_to = <country tag>
    ///
    /// The caller supplies the already eligible scope and direct block; conditions,
    /// dynamic scopes, generic effects and unverified syntax are rejected. The
    /// country form set_state_owner has no verified literal example here, so
    /// remains deferred. No war, cores, buildings, occupation or other actual
    /// game effect semantics are modeled. This is NOT a complete effect executor.
    ///
    /// Control is distinct from ownership. Only the new controller and explicit
    /// earlier controller observations are edited; other missing control facts
    /// remain unknown. Potentially stale control counts and controlled-neighbor
    /// observations are invalidated, not recalculated. Every assigned state
    /// also loses independent full-control observations, including an
    /// idempotent coarse assignment. Other facts are outside
    /// this projection; callers need fresh observations of dependent mechanics.
    pub fn project_literal_state_relations(
        &mut self,
        actions: &[RuntimeAction<'_>],
    ) -> Result<usize, String> {
        use crate::{script::Value, triggers::Scope};
        use std::collections::BTreeSet;

        #[derive(Default)]
        struct Draft<'a> {
            owner: Option<&'a str>,
            controller: Option<&'a str>,
            controller_targets: BTreeSet<&'a str>,
            control_may_change: bool,
        }
        let valid_country = |tag: &str| {
            tag.len() == 3
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && self.countries.get(tag).is_some_and(|f| {
                    f.triggers.scope == Scope::Country
                        && f.triggers.country.tag.as_deref() == Some(tag)
                })
        };
        let valid_state = |id: u32| {
            id > 0
                && self.states.get(&id).is_some_and(|f| {
                    f.triggers.scope == Scope::State && f.triggers.state.id == Some(id)
                })
        };
        let mut drafts = BTreeMap::<u32, Draft>::new();
        let mut projected = 0usize;
        let mut checked_country_roster = false;
        for (action_index, action) in actions.iter().enumerate() {
            let entries = match *action {
                RuntimeAction::Country(tag, body) if valid_country(tag) => body,
                RuntimeAction::State(id, body) if valid_state(id) => body,
                _ => {
                    return Err(format!(
                        "action {action_index}: missing or invalid literal scope"
                    ));
                }
            };
            for (entry_index, entry) in entries.iter().enumerate() {
                let error =
                    |reason: &str| format!("action {action_index}, entry {entry_index}: {reason}");
                let Entry::Assign {
                    key,
                    op,
                    value: Value::Atom(arg),
                } = entry
                else {
                    return Err(error("expected a direct literal assignment"));
                };
                if op != "=" {
                    return Err(error("expected '='"));
                }
                let (id, tag, owner, controller) = match *action {
                    RuntimeAction::Country(tag, _)
                        if matches!(key.as_str(), "set_state_controller" | "transfer_state") =>
                    {
                        let id = arg
                            .bytes()
                            .all(|b| b.is_ascii_digit())
                            .then(|| arg.parse::<u32>().ok())
                            .flatten()
                            .filter(|id| valid_state(*id))
                            .ok_or_else(|| error("missing or invalid literal state"))?;
                        (id, tag, key == "transfer_state", true)
                    }
                    RuntimeAction::State(id, _) if key == "set_state_owner_to" => {
                        if !valid_country(arg) {
                            return Err(error("missing or invalid literal country"));
                        }
                        (id, arg.as_str(), true, false)
                    }
                    _ => return Err(error("unsupported literal relation operation or scope")),
                };
                let draft = drafts.entry(id).or_default();
                if owner {
                    draft.owner = Some(tag);
                }
                if controller {
                    if !checked_country_roster {
                        if self.countries.keys().any(|tag| !valid_country(tag)) {
                            return Err(error("invalid country identity in controller roster"));
                        }
                        checked_country_roster = true;
                    }
                    let mut previous = draft.controller;
                    if previous.is_none() {
                        let mut known = self.countries.iter().filter_map(|(tag, f)| {
                            (f.triggers.country.controlled_states.get(&id) == Some(&true))
                                .then_some(tag.as_str())
                        });
                        previous = known.next();
                        if known.next().is_some() {
                            return Err(error("conflicting explicit controllers"));
                        }
                    }
                    draft.control_may_change |= previous != Some(tag);
                    draft.controller = Some(tag);
                    draft.controller_targets.insert(tag);
                }
                projected = projected
                    .checked_add(1)
                    .ok_or_else(|| error("assignment count overflow"))?;
            }
        }

        // Validation of the entire explicit block succeeded. No mutating
        // operation above could have changed the world's state or country facts.
        for (id, draft) in drafts {
            let state = &mut self
                .states
                .get_mut(&id)
                .expect("validated state")
                .triggers
                .state;
            // Every successful coarse assignment makes independently observed
            // full control stale, even if owner/controller is unchanged.
            // A coarse state relation never proves full province control.
            state.fully_controlled_by.clear();
            if let Some(owner) = draft.owner {
                state.owner = Some(owner.into());
            }
            if let Some(controller) = draft.controller {
                for (tag, facts) in &mut self.countries {
                    let country = &mut facts.triggers.country;
                    let previous = country.controlled_states.get(&id).copied();
                    let targeted = draft.controller_targets.contains(tag.as_str());
                    if draft.control_may_change {
                        if previous != Some(false) || targeted {
                            country.controlled_state_count = None;
                        }
                        country.controlled_neighbors.clear();
                    }
                    if tag == controller {
                        country.controlled_states.insert(id, true);
                    } else if previous.is_some() || targeted {
                        country.controlled_states.insert(id, false);
                    }
                }
            }
        }
        Ok(projected)
    }
    pub fn execute_country<'a>(
        &mut self,
        tag: &str,
        entries: &'a [Entry],
    ) -> Result<ExecutionReport<'a>, String> {
        let facts = self
            .countries
            .get_mut(tag)
            .ok_or_else(|| format!("country {tag} has no loaded explicit state"))?;
        let mut staged_globals = BTreeMap::new();
        let report =
            execute_with_global_flag_draft(entries, facts, &self.global_flags, &mut staged_globals);
        // Like the local executor, retain the already-applied prefix on Halt.
        self.global_flags.extend(staged_globals);
        Ok(report)
    }
    pub fn execute_state<'a>(
        &mut self,
        id: u32,
        entries: &'a [Entry],
    ) -> Result<ExecutionReport<'a>, String> {
        let facts = self
            .states
            .get_mut(&id)
            .ok_or_else(|| format!("state {id} has no loaded explicit state"))?;
        let mut staged_globals = BTreeMap::new();
        let report =
            execute_with_global_flag_draft(entries, facts, &self.global_flags, &mut staged_globals);
        // Like the local executor, retain the already-applied prefix on Halt.
        self.global_flags.extend(staged_globals);
        Ok(report)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{country::read_country_snapshot, history::read_state_snapshot, script::parse};
    #[test]
    fn explicit_state_relations_keep_owner_and_controller_separate() {
        let date = Date(1936, 1, 1);
        let mut w = RuntimeWorld::default();
        let c = read_country_snapshot("set_country_flag=unchanged", date).unwrap();
        for tag in ["AAA", "BBB", "CCC", "DDD"] {
            w.insert_country(tag, &c);
            let facts = &mut w.countries.get_mut(tag).unwrap().triggers.country;
            facts.controlled_state_count = Some(10);
            facts.controlled_neighbors.insert("AAA".into(), true);
        }
        w.insert_state(
            &read_state_snapshot("state={id=7 history={owner=AAA add_core_of=AAA}}", date).unwrap(),
        );
        for (tag, control) in [("AAA", false), ("BBB", true), ("DDD", false)] {
            w.countries
                .get_mut(tag)
                .unwrap()
                .triggers
                .country
                .controlled_states
                .insert(7, control);
        }
        let owner = parse("set_state_owner_to=CCC").unwrap();
        assert_eq!(
            w.project_literal_state_relations(&[RuntimeAction::State(7, &owner)])
                .unwrap(),
            1
        );
        assert_eq!(
            w.eval_state(7, &parse("is_owned_by=CCC").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_country("BBB", &parse("controls_state=7").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.countries["BBB"].triggers.country.controlled_state_count,
            Some(10)
        );

        let controller = parse("set_state_controller=7").unwrap();
        assert_eq!(
            w.project_literal_state_relations(&[RuntimeAction::Country("AAA", &controller)])
                .unwrap(),
            1
        );
        assert_eq!(
            w.eval_state(7, &parse("is_owned_by=CCC").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_country("AAA", &parse("controls_state=7").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_country("BBB", &parse("controls_state=7").unwrap()),
            Truth::False
        );
        assert_eq!(
            w.eval_country("CCC", &parse("controls_state=7").unwrap()),
            Truth::Unknown
        );
        assert_eq!(
            w.countries["DDD"].triggers.country.controlled_state_count,
            Some(10)
        );
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(
                w.countries[tag].triggers.country.controlled_state_count,
                None
            );
        }
        assert!(
            w.countries
                .values()
                .all(|f| f.triggers.country.controlled_neighbors.is_empty())
        );
        let transfer = parse("transfer_state=7").unwrap();
        assert_eq!(
            w.project_literal_state_relations(&[
                RuntimeAction::Country("BBB", &transfer),
                RuntimeAction::Country("AAA", &transfer)
            ])
            .unwrap(),
            2
        );
        assert_eq!(
            w.eval_state(7, &parse("is_owned_by=AAA is_core_of=AAA").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_country(
                "AAA",
                &parse("controls_state=7 has_country_flag=unchanged").unwrap()
            ),
            Truth::True
        );
        assert_eq!(
            w.eval_country("BBB", &parse("controls_state=7").unwrap()),
            Truth::False
        );
        assert_eq!(
            w.eval_country("CCC", &parse("controls_state=7").unwrap()),
            Truth::Unknown
        );
    }

    #[test]
    fn literal_relation_projection_rejects_ambiguity_atomically() {
        let date = Date(1936, 1, 1);
        let mut w = RuntimeWorld::default();
        let c = read_country_snapshot("", date).unwrap();
        w.insert_country("AAA", &c);
        w.insert_country("BBB", &c);
        w.insert_state(&read_state_snapshot("state={id=7 history={owner=AAA}}", date).unwrap());
        let owner = parse("set_state_owner_to=BBB").unwrap();
        for raw in [
            "transfer_state=PREV",
            "transfer_state=999",
            "transfer_state={state=7}",
            "set_state_controller>7",
            "if={limit={always=yes} transfer_state=7}",
        ] {
            let unsupported = parse(raw).unwrap();
            assert!(
                w.project_literal_state_relations(&[
                    RuntimeAction::State(7, &owner),
                    RuntimeAction::Country("BBB", &unsupported)
                ])
                .is_err(),
                "{raw}"
            );
            assert_eq!(
                w.eval_state(7, &parse("is_owned_by=AAA").unwrap()),
                Truth::True
            );
            assert!(
                w.countries["BBB"]
                    .triggers
                    .country
                    .controlled_states
                    .is_empty()
            );
        }
        for tag in ["AAA", "BBB"] {
            w.countries
                .get_mut(tag)
                .unwrap()
                .triggers
                .country
                .controlled_states
                .insert(7, true);
        }
        let controller = parse("set_state_controller=7").unwrap();
        assert!(
            w.project_literal_state_relations(&[
                RuntimeAction::State(7, &owner),
                RuntimeAction::Country("BBB", &controller)
            ])
            .unwrap_err()
            .contains("conflicting")
        );
        assert_eq!(
            w.eval_state(7, &parse("is_owned_by=AAA").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.countries["AAA"]
                .triggers
                .country
                .controlled_states
                .get(&7),
            Some(&true)
        );
        assert_eq!(
            w.countries["BBB"]
                .triggers
                .country
                .controlled_states
                .get(&7),
            Some(&true)
        );
    }
    #[test]
    fn batch_repeated_scope_observes_drafts_and_keeps_other_facts() {
        let date = Date(1936, 1, 1);
        let mut world = RuntimeWorld::default();
        let country = read_country_snapshot("set_variable={x=4}", date).unwrap();
        world.insert_country("GER", &country);
        world.insert_country("FRA", &country);
        world.insert_state(&read_state_snapshot("state={id=7 history={owner=GER}}", date).unwrap());
        let flag = parse("set_country_flag=started").unwrap();
        let middle = parse("add_claim_by=FRA").unwrap();
        let add = parse("if={limit={has_country_flag=started} add_to_variable={x=2}}").unwrap();
        let reports = world
            .execute_batch(&[
                RuntimeAction::Country("GER", &flag),
                RuntimeAction::State(7, &middle),
                RuntimeAction::Country("GER", &add),
            ])
            .unwrap();
        assert_eq!(
            reports.iter().map(|r| r.applied).collect::<Vec<_>>(),
            vec![1, 1, 1]
        );
        assert_eq!(world.countries["GER"].variables["x"], 6.0);
        assert_eq!(world.countries["FRA"].variables["x"], 4.0);
        assert_eq!(
            world.states[&7].triggers.state.claims.get("FRA"),
            Some(&true)
        );
        assert!(world.execute_batch(&[]).unwrap().is_empty());
    }

    #[test]
    fn batch_unknown_or_missing_target_discards_all_drafts() {
        let date = Date(1936, 1, 1);
        let mut world = RuntimeWorld::default();
        world.insert_country(
            "GER",
            &read_country_snapshot("set_variable={x=4}", date).unwrap(),
        );
        let first = parse("add_to_variable={x=2}").unwrap();
        let second = parse("set_country_flag=before_halt if={limit={has_country_flag=unknown} set_country_flag=after_halt}").unwrap();
        let error = world
            .execute_batch(&[
                RuntimeAction::Country("GER", &first),
                RuntimeAction::Country("GER", &second),
            ])
            .unwrap_err();
        match error {
            RuntimeBatchError::Halted {
                action_index: 1,
                report,
            } => {
                assert_eq!(report.applied, 1);
                assert_eq!(
                    report.halt.unwrap().reason,
                    crate::effects::HaltReason::UnknownCondition
                );
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert_eq!(world.countries["GER"].variables["x"], 4.0);
        assert!(
            !world.countries["GER"]
                .triggers
                .country
                .flags
                .contains_key("before_halt")
        );
        assert!(matches!(world.execute_batch(&[
            RuntimeAction::Country("GER", &first),
            RuntimeAction::Country("MISSING", &second),
        ]), Err(RuntimeBatchError::MissingCountry { action_index: 1, tag }) if tag == "MISSING"));
        assert!(matches!(
            world.execute_batch(&[
                RuntimeAction::Country("GER", &first),
                RuntimeAction::State(99, &second),
            ]),
            Err(RuntimeBatchError::MissingState {
                action_index: 1,
                id: 99
            })
        ));
        assert_eq!(world.countries["GER"].variables["x"], 4.0);
        assert_eq!(world.countries.len(), 1);
        assert!(world.states.is_empty());
    }
    #[test]
    fn bridge_initial_facts_and_mutate_selected_scope() {
        let date = Date(1936, 1, 1);
        let mut w = RuntimeWorld::default();
        w.insert_country(
            "GER",
            &read_country_snapshot("set_variable={x=4} set_country_flag=initial", date).unwrap(),
        );
        w.insert_country(
            "FRA",
            &read_country_snapshot("set_variable={x=1}", date).unwrap(),
        );
        let script =
            parse("if={limit={tag=GER} set_country_flag=after} multiply_variable={x=2}").unwrap();
        let r = w.execute_country("GER", &script).unwrap();
        assert!(r.complete());
        assert_eq!(w.countries["GER"].variables["x"], 8.0);
        assert_eq!(w.countries["FRA"].variables["x"], 1.0);
        assert_eq!(
            w.eval_country("GER", &parse("has_country_flag=after").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_country("FRA", &parse("has_country_flag=after").unwrap()),
            Truth::Unknown
        );
    }
    #[test]
    fn preserved_unknown_branch_does_not_mutate() {
        let date = Date(1936, 1, 1);
        let mut w = RuntimeWorld::default();
        w.insert_state(
            &read_state_snapshot("state={id=7 history={owner=GER add_core_of=GER}}", date).unwrap(),
        );
        let script =
            parse("if={limit={has_dlc=\"Unknown DLC\"} add_core_of=FRA} else={add_core_of=ITA}")
                .unwrap();
        let r = w.execute_state(7, &script).unwrap();
        assert!(!r.complete());
        assert_eq!(
            w.eval_state(7, &parse("is_core_of=GER").unwrap()),
            Truth::True
        );
        assert_eq!(
            w.eval_state(7, &parse("is_core_of=FRA").unwrap()),
            Truth::Unknown
        );
        assert_eq!(
            w.eval_state(7, &parse("is_core_of=ITA").unwrap()),
            Truth::Unknown
        );
    }
}

#[cfg(test)]
mod directional_calendar_tests {
    use super::*;
    use crate::script::parse;

    #[test]
    fn reached_relation_recipient_cannot_carry_stale_manual_calendar_observation() {
        let mut world = RuntimeWorld::default();
        for tag in ["GER", "FRA"] {
            world.insert_country(tag, &CountrySnapshot::default());
        }
        world
            .countries
            .get_mut("FRA")
            .unwrap()
            .triggers
            .observed_date = Some(DateLabel::new(1935, 1, 1));
        let body = parse("set_global_flag=before give_military_access=FRA").unwrap();
        let e = world
            .execute_literal_scoped_batch_at_date(
                &[RuntimeAction::Country("GER", &body)],
                Some(DateLabel::new(1936, 1, 2)),
            )
            .unwrap_err();
        assert_eq!(
            (e.block, e.path, e.reason),
            (0, vec![1], HaltReason::InvalidShape)
        );
        assert!(world.global_flags.is_empty());
        assert!(
            world.countries["FRA"]
                .triggers
                .country
                .military_access_to
                .is_empty()
        );
        assert_eq!(
            world.countries["FRA"].triggers.observed_date,
            Some(DateLabel::new(1935, 1, 1))
        );
        assert_eq!(world.countries["GER"].triggers.observed_date, None);
    }
}

#[cfg(test)]
mod explicit_root_calendar_tests {
    use super::*;
    use crate::script::parse;

    #[test]
    fn explicit_root_calendar_validates_binding_before_body_and_never_leaks_date() {
        let mut world = RuntimeWorld::default();
        for tag in ["GER", "DEN"] {
            world.insert_country(tag, &CountrySnapshot::default());
        }
        world
            .countries
            .get_mut("DEN")
            .unwrap()
            .triggers
            .observed_date = Some(DateLabel::new(1935, 1, 1));
        let body=parse("set_global_flag=before if={limit={ROOT={date>1936.1.1}} ROOT={set_country_flag=seen}} ").unwrap();
        let action = RootBoundAction {
            current: RuntimeAction::Country("GER", &body),
            root: LiteralRootBinding::Country("DEN"),
        };
        let date = Some(DateLabel::new(1936, 1, 2));
        let e = world
            .execute_literal_scoped_batch_with_root_at_date(&[action], date)
            .unwrap_err();
        assert_eq!(
            (e.block, e.path, e.reason),
            (0, vec![], HaltReason::InvalidShape)
        );
        assert!(world.global_flags.is_empty());
        assert!(world.countries["DEN"].triggers.country.flags.is_empty());
        world
            .countries
            .get_mut("DEN")
            .unwrap()
            .triggers
            .observed_date = None;
        let r = world
            .execute_literal_scoped_batch_with_root_at_date(&[action], date)
            .unwrap();
        assert_eq!((r[0].applied, r[0].selected_branches), (2, 1));
        assert_eq!(
            world.countries["DEN"].triggers.country.flags.get("seen"),
            Some(&true)
        );
        assert!(
            world
                .countries
                .values()
                .all(|f| f.triggers.observed_date.is_none())
        );
    }
}
