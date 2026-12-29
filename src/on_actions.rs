//! Read-only pulse declarations from installed common/on_actions. Scheduling and
//! scope are explicit caller observations, not reconstructed engine behavior.
use crate::{
    diplomacy::{LiteralDiplomaticError, LiteralDiplomaticReceipt},
    effects::{
        self, ExplicitIntegerVariableDraw, HaltReason, IntegerDrawPreview, IntegerDrawPreviewError,
        RuntimeFacts,
    },
    event_runtime::{
        self, EventProjectionError, EventProjectionReceipt, EventRuntime, ExplicitEventOccurrence,
        Issue as EventIssue,
    },
    events::Catalog as EventCatalog,
    explicit_hooks::{ExplicitHook, HookSource},
    focus_rules::{self, FocusCompletionError, FocusCompletionReceipt, FocusProgress},
    runtime::{
        LiteralRootBinding, LiteralScopeError, LiteralScopeReceipt, RootBoundAction, RuntimeAction,
        RuntimeBatchError, RuntimeWorld,
    },
    scheduler::{CalendarMonthSeries, CivilCalendar, ClockLabel, DateLabel, GameHour, TimingError},
    script::{self, Entry, Value},
    scripted_effects::{
        ExpandedEffects, ExpansionFailure, ExpansionLimit, ExpansionLimits, ExpansionLocation,
        ExpansionUsage, Invocation as ScriptedInvocation, OriginTree, ScriptedEffectCatalog,
    },
    scripted_triggers::{PredicatePrepareError, PreparedLimit, ScriptedTriggerCatalog},
    tech_rules::{
        ResearchCompletionConfirmation, ResearchCompletionError, ResearchCompletionReceipt,
        TechnologyCatalog,
    },
    triggers::{Scope, Truth},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Startup,
    Daily,
    Weekly,
    Monthly,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub period: Period,
    pub tag: Option<String>,
}

fn literal_tag(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
fn classify(name: &str) -> Result<Option<Hook>, ()> {
    for (base, period) in [
        ("on_startup", Period::Startup),
        ("on_daily", Period::Daily),
        ("on_weekly", Period::Weekly),
        ("on_monthly", Period::Monthly),
    ] {
        if name == base {
            return Ok(Some(Hook { period, tag: None }));
        }
        if let Some(suffix) = name.strip_prefix(base).and_then(|s| s.strip_prefix('_')) {
            return if period != Period::Startup && literal_tag(suffix) {
                Ok(Some(Hook {
                    period,
                    tag: Some(suffix.to_owned()),
                }))
            } else {
                Err(())
            };
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    pub path: PathBuf,
    pub wrapper: usize,
    pub member: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeIssue {
    InvalidDeclaration,
    InvalidEffect { member: usize },
    UnsupportedMember { member: usize },
    MissingEffects,
}
#[derive(Debug)]
pub struct Declaration {
    pub hook: Hook,
    pub source: SourceRef,
    /// Exact immediate member positions in the source declaration (zero-based).
    pub effect_members: Vec<usize>,
    /// Any issue blocks projection of the entire declaration; recognized effects
    /// remain available for read-only inspection, never partial execution.
    pub issues: Vec<ShapeIssue>,
    file: usize,
}
impl Declaration {
    pub fn verified_shape(&self) -> bool {
        self.issues.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    DuplicatePath,
    Parse(String),
    InvalidRoot {
        root: usize,
    },
    InvalidHookEntry {
        root: usize,
        member: usize,
    },
    InvalidPulseName {
        root: usize,
        member: usize,
        name: String,
    },
}
#[derive(Debug)]
struct SourceFile {
    path: PathBuf,
    ast: Vec<Entry>,
}
#[derive(Debug, Default)]
pub struct PulseCatalog {
    files: Vec<SourceFile>,
    declarations: Vec<Declaration>,
    other_hooks: usize,
}

impl PulseCatalog {
    /// Index a caller-selected file, atomically. Repetitions are retained as
    /// separate declarations in caller file/AST order; no game override rules.
    pub fn add_text(&mut self, path: impl AsRef<Path>, text: &str) -> Result<(), IndexError> {
        let path = path.as_ref();
        if self.files.iter().any(|file| file.path == path) {
            return Err(IndexError::DuplicatePath);
        }
        let ast = script::parse(text).map_err(IndexError::Parse)?;
        let mut declarations = Vec::new();
        let mut other_hooks = 0;
        for (root, entry) in ast.iter().enumerate() {
            let Entry::Assign {
                key,
                op,
                value: Value::Block(members),
            } = entry
            else {
                return Err(IndexError::InvalidRoot { root });
            };
            if key != "on_actions" || op != "=" {
                return Err(IndexError::InvalidRoot { root });
            }
            for (member, hook_entry) in members.iter().enumerate() {
                let Entry::Assign { key, op, value } = hook_entry else {
                    return Err(IndexError::InvalidHookEntry { root, member });
                };
                let Some(hook) = classify(key).map_err(|_| IndexError::InvalidPulseName {
                    root,
                    member,
                    name: key.clone(),
                })?
                else {
                    other_hooks += 1;
                    continue;
                };
                let mut declaration = Declaration {
                    hook,
                    source: SourceRef {
                        path: path.to_owned(),
                        wrapper: root,
                        member,
                    },
                    effect_members: Vec::new(),
                    issues: Vec::new(),
                    file: self.files.len(),
                };
                if let ("=", Value::Block(body)) = (op.as_str(), value) {
                    for (position, effect) in body.iter().enumerate() {
                        match effect {
                            Entry::Assign {
                                key,
                                op,
                                value: Value::Block(_),
                            } if key == "effect" && op == "=" => {
                                declaration.effect_members.push(position)
                            }
                            Entry::Assign { key, .. } if key == "effect" => declaration
                                .issues
                                .push(ShapeIssue::InvalidEffect { member: position }),
                            _ => declaration
                                .issues
                                .push(ShapeIssue::UnsupportedMember { member: position }),
                        }
                    }
                    if declaration.effect_members.is_empty() {
                        declaration.issues.push(ShapeIssue::MissingEffects);
                    }
                } else {
                    declaration.issues.push(ShapeIssue::InvalidDeclaration);
                }
                declarations.push(declaration);
            }
        }
        self.files.push(SourceFile {
            path: path.to_owned(),
            ast,
        });
        self.declarations.extend(declarations);
        self.other_hooks += other_hooks;
        Ok(())
    }
    pub fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }
    pub fn other_hooks(&self) -> usize {
        self.other_hooks
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    /// Inspect one preserved effect block by declaration and effect ordinal.
    /// This remains available on incomplete declarations; use preview to verify.
    pub fn effect_entries(&self, declaration: usize, effect: usize) -> Option<&[Entry]> {
        let d = self.declarations.get(declaration)?;
        let wrapper = block(self.files.get(d.file)?.ast.get(d.source.wrapper)?)?;
        let members = block(wrapper.get(d.source.member)?)?;
        block(members.get(*d.effect_members.get(effect)?)?)
    }
    fn checked_declaration(
        &self,
        declaration: usize,
        scope: &PulseScope,
    ) -> Result<&Declaration, PlanError> {
        let d = self
            .declarations
            .get(declaration)
            .ok_or(PlanError::MissingDeclaration)?;
        if !d.verified_shape() {
            return Err(PlanError::UnverifiedShape);
        }
        if !scope.valid()
            || d.hook
                .tag
                .as_ref()
                .is_some_and(|tag| !matches!(scope, PulseScope::Country(actual) if actual == tag))
        {
            return Err(PlanError::ScopeMismatch);
        }
        Ok(d)
    }
    /// Project all preserved blocks in source order onto a clone of explicit
    /// caller facts. On any halt no projected facts are returned. This does
    /// not claim that the engine would actually call this hook in this scope.
    pub fn preview(
        &self,
        declaration: usize,
        scope: &PulseScope,
        facts: &RuntimeFacts,
    ) -> Result<Preview, PreviewError> {
        self.preview_with_observations(declaration, scope, facts, None, None, None)
    }

    /// Explicitly preview the selected original declaration with caller-drawn
    /// integer variable witnesses at exact effect block/entry positions.
    /// All blocks must complete; no RNG, clock advancement or world mutation.
    /// Default preview and PulseRunner remain unchanged.
    pub fn preview_with_explicit_integer_draws(
        &self,
        declaration: usize,
        scope: &PulseScope,
        facts: &RuntimeFacts,
        draws: &[ExplicitIntegerVariableDraw],
    ) -> Result<IntegerDrawPreview, IntegerDrawPulsePreviewError> {
        let d = self
            .checked_declaration(declaration, scope)
            .map_err(IntegerDrawPulsePreviewError::Plan)?;
        if !scope.matches(facts) {
            return Err(IntegerDrawPulsePreviewError::Plan(PlanError::ScopeMismatch));
        }
        let blocks = (0..d.effect_members.len())
            .map(|effect| {
                self.effect_entries(declaration, effect)
                    .ok_or(IntegerDrawPulsePreviewError::Plan(
                        PlanError::UnverifiedShape,
                    ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        effects::preview_effect_blocks_with_explicit_integer_draws(&blocks, facts, draws)
            .map_err(|error| integer_draw_pulse_error(d, error))
    }

    /// Preview with explicit immutable world-global observations; the returned
    /// projected scope owns only its local facts, not these observations.
    pub fn preview_with_global_flags(
        &self,
        declaration: usize,
        scope: &PulseScope,
        facts: &RuntimeFacts,
        global_flags: &BTreeMap<String, bool>,
    ) -> Result<Preview, PreviewError> {
        self.preview_with_observations(declaration, scope, facts, None, Some(global_flags), None)
    }

    /// A caller-selected calendar supplies a date only within this cloned
    /// projection. No externally visible world facts are modified by preview.
    fn preview_with_observations(
        &self,
        declaration: usize,
        scope: &PulseScope,
        facts: &RuntimeFacts,
        occurrence_date: Option<DateLabel>,
        global_flags: Option<&BTreeMap<String, bool>>,
        mut staged_globals: Option<&mut BTreeMap<String, bool>>,
    ) -> Result<Preview, PreviewError> {
        let d = self
            .checked_declaration(declaration, scope)
            .map_err(PreviewError::Plan)?;
        if !scope.matches(facts) {
            return Err(PreviewError::Plan(PlanError::ScopeMismatch));
        }
        let mut projected = facts.clone();
        if let Some(date) = occurrence_date {
            projected.triggers.observed_date = Some(date);
        }
        let mut applied = 0;
        let mut selected_branches = 0;
        for effect in 0..d.effect_members.len() {
            let body = self
                .effect_entries(declaration, effect)
                .ok_or(PreviewError::Plan(PlanError::UnverifiedShape))?;
            let report = match (global_flags, staged_globals.as_deref_mut()) {
                (Some(flags), Some(staged)) => {
                    effects::execute_with_global_flag_draft(body, &mut projected, flags, staged)
                }
                (Some(flags), None) => {
                    effects::execute_with_global_flags(body, &mut projected, flags)
                }
                (None, _) => effects::execute(body, &mut projected),
            };
            if let Some(halt) = report.halt {
                return Err(PreviewError::Halt {
                    effect,
                    member: d.effect_members[effect],
                    reason: halt.reason,
                    path: halt.path,
                });
            }
            applied += report.applied;
            selected_branches += report.selected_branches;
        }
        Ok(Preview {
            projected,
            applied,
            selected_branches,
        })
    }
}
fn block(entry: &Entry) -> Option<&[Entry]> {
    if let Entry::Assign {
        op,
        value: Value::Block(entries),
        ..
    } = entry
        && op == "="
    {
        Some(entries)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PulseScope {
    Country(String),
    State(u32),
}
impl PulseScope {
    fn valid(&self) -> bool {
        match self {
            Self::Country(tag) => literal_tag(tag),
            Self::State(id) => *id != 0,
        }
    }
    fn matches(&self, facts: &RuntimeFacts) -> bool {
        match self {
            Self::Country(tag) => {
                facts.triggers.scope == Scope::Country
                    && facts.triggers.country.tag.as_ref() == Some(tag)
            }
            Self::State(id) => {
                facts.triggers.scope == Scope::State && facts.triggers.state.id == Some(*id)
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    Once(GameHour),
    /// Explicit recurrence in caller hours, available only for daily/weekly
    /// declarations. No automatic first hour, day boundary or interval.
    Repeat {
        first: GameHour,
        interval_hours: u64,
        last: GameHour,
    },
    /// Explicit same-day/hour civil month labels, not a fixed hour interval
    /// or an inferred original monthly hook schedule.
    CalendarMonthly(CalendarMonthSeries),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub declaration: usize,
    pub scope: PulseScope,
    pub schedule: Schedule,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    MissingDeclaration,
    UnverifiedShape,
    ScopeMismatch,
    InvalidSchedule,
    UnverifiedRecurrence,
    CalendarMonthlyNeedsCalendar,
    CalendarMonthlyCalendarMismatch,
    CalendarMonthlyOccurrenceLimit,
    /// Explicit calendar runners cannot mix in independently observed dates.
    ConflictingDateObservation,
}
#[derive(Debug)]
pub struct Preview {
    pub projected: RuntimeFacts,
    pub applied: usize,
    pub selected_branches: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegerDrawPulsePreviewError {
    Plan(PlanError),
    Draw {
        member: Option<usize>,
        error: IntegerDrawPreviewError,
    },
}
fn integer_draw_pulse_error(
    d: &Declaration,
    error: IntegerDrawPreviewError,
) -> IntegerDrawPulsePreviewError {
    let block = match &error {
        IntegerDrawPreviewError::DuplicateDraw { block, .. }
        | IntegerDrawPreviewError::MissingDraw { block, .. }
        | IntegerDrawPreviewError::UnexpectedDraw { block, .. }
        | IntegerDrawPreviewError::WitnessMismatch { block, .. }
        | IntegerDrawPreviewError::InvalidShape { block, .. }
        | IntegerDrawPreviewError::OutOfRange { block, .. }
        | IntegerDrawPreviewError::Halt { block, .. } => *block,
    };
    IntegerDrawPulsePreviewError::Draw {
        member: d.effect_members.get(block).copied(),
        error,
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    Plan(PlanError),
    Halt {
        effect: usize,
        member: usize,
        reason: HaltReason,
        path: Vec<usize>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub due: GameHour,
    pub selection: usize,
    pub declaration: usize,
    pub scope: PulseScope,
}
/// Bounded lazy queue: one entry per caller selection. Equal due hours use
/// caller selection order (stable across recurrences), not inferred game order.
#[derive(Debug)]
pub struct PulsePlan<'a> {
    catalog: &'a PulseCatalog,
    pending: BTreeMap<(GameHour, usize), Selection>,
}
fn verify_calendar_monthly(
    period: Period,
    series: CalendarMonthSeries,
    calendar: Option<CivilCalendar>,
) -> Result<(), PlanError> {
    if period != Period::Monthly {
        return Err(PlanError::UnverifiedRecurrence);
    }
    let calendar = calendar.ok_or(PlanError::CalendarMonthlyNeedsCalendar)?;
    if series.calendar() != calendar {
        return Err(PlanError::CalendarMonthlyCalendarMismatch);
    }
    Ok(())
}
impl<'a> PulsePlan<'a> {
    pub fn new(catalog: &'a PulseCatalog, selections: Vec<Selection>) -> Result<Self, PlanError> {
        Self::new_with_calendar_option(catalog, selections, None)
    }
    pub fn new_with_calendar(
        catalog: &'a PulseCatalog,
        selections: Vec<Selection>,
        calendar: CivilCalendar,
    ) -> Result<Self, PlanError> {
        Self::new_with_calendar_option(catalog, selections, Some(calendar))
    }
    fn new_with_calendar_option(
        catalog: &'a PulseCatalog,
        selections: Vec<Selection>,
        calendar: Option<CivilCalendar>,
    ) -> Result<Self, PlanError> {
        let has_monthly = selections
            .iter()
            .any(|s| matches!(s.schedule, Schedule::CalendarMonthly(_)));
        let mut total = 0u64;
        let mut pending = BTreeMap::new();
        for (ordinal, selection) in selections.into_iter().enumerate() {
            let d = catalog.checked_declaration(selection.declaration, &selection.scope)?;
            let due = match selection.schedule {
                Schedule::Once(due) => due,
                Schedule::Repeat {
                    first,
                    interval_hours,
                    last,
                } => {
                    if !matches!(d.hook.period, Period::Daily | Period::Weekly) {
                        return Err(PlanError::UnverifiedRecurrence);
                    }
                    if interval_hours == 0 || first > last {
                        return Err(PlanError::InvalidSchedule);
                    }
                    first
                }
                Schedule::CalendarMonthly(series) => {
                    verify_calendar_monthly(d.hook.period, series, calendar)?;
                    series.first_due()
                }
            };
            // Retain legacy unbounded fixed-hour plan semantics when there
            // is no monthly row. Opt-in monthly-containing plans are finite
            // and share the same global occurrence ceiling as scenarios.
            if has_monthly {
                let count = match selection.schedule {
                    Schedule::Once(_) => Some(1),
                    Schedule::Repeat {
                        first,
                        interval_hours,
                        last,
                    } => ((last.0 - first.0) / interval_hours).checked_add(1),
                    Schedule::CalendarMonthly(series) => Some(series.count()),
                }
                .ok_or(PlanError::CalendarMonthlyOccurrenceLimit)?;
                total = total
                    .checked_add(count)
                    .filter(|n| *n <= MAX_RECURRING_SCENARIO_OCCURRENCES)
                    .ok_or(PlanError::CalendarMonthlyOccurrenceLimit)?;
            }
            pending.insert((due, ordinal), selection);
        }
        Ok(Self { catalog, pending })
    }
    pub fn pending_series(&self) -> usize {
        self.pending.len()
    }
    pub fn next_due_at(&self) -> Option<GameHour> {
        self.pending.first_key_value().map(|(&(due, _), _)| due)
    }
    /// Pop at most one occurrence and enqueue the next explicit recurrence (if
    /// any). Overflow cannot generate an in-range future occurrence.
    pub fn pop_due(&mut self, through: GameHour) -> Option<Occurrence> {
        if self.next_due_at()? > through {
            return None;
        }
        let ((due, selection), series) = self.pending.pop_first()?;
        let occurrence = Occurrence {
            due,
            selection,
            declaration: series.declaration,
            scope: series.scope.clone(),
        };
        let next = match series.schedule {
            Schedule::Once(_) => None,
            Schedule::Repeat {
                interval_hours,
                last,
                ..
            } => due
                .checked_add(interval_hours)
                .ok()
                .filter(|next| *next <= last),
            Schedule::CalendarMonthly(series) => series.next_after(due),
        };
        if let Some(next) = next {
            self.pending.insert((next, selection), series);
        }
        Some(occurrence)
    }
    pub fn preview(
        &self,
        occurrence: &Occurrence,
        facts: &RuntimeFacts,
    ) -> Result<Preview, PreviewError> {
        self.catalog
            .preview(occurrence.declaration, &occurrence.scope, facts)
    }
    pub fn preview_with_global_flags(
        &self,
        occurrence: &Occurrence,
        facts: &RuntimeFacts,
        global_flags: &BTreeMap<String, bool>,
    ) -> Result<Preview, PreviewError> {
        self.catalog.preview_with_global_flags(
            occurrence.declaration,
            &occurrence.scope,
            facts,
            global_flags,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseReceipt {
    pub occurrence: Occurrence,
    pub applied: usize,
    pub selected_branches: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct PulseAdvance {
    pub receipts: Vec<PulseReceipt>,
    pub reached_end: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PulseRunIssue {
    MissingScope,
    Calendar(TimingError),
    Preview(PreviewError),
    IntegerDraw {
        source: SourceRef,
        error: IntegerDrawPulsePreviewError,
    },
    IntegerDrawModeConflict,
    ScriptedHalt {
        effect: usize,
        member: usize,
        expanded_path: Vec<usize>,
        reason: HaltReason,
        origin: Option<ExpansionLocation>,
        invocation_chain: Vec<ScriptedInvocation>,
    },
    /// A branch guard halted after selected same-scope predicate expansion.
    /// The complete expanded limit is a witness, not attribution to one predicate.
    ScriptedTriggerHalt {
        effect: usize,
        member: usize,
        expanded_path: Vec<usize>,
        reason: HaltReason,
        origin: Option<ExpansionLocation>,
        invocation_chain: Vec<ScriptedInvocation>,
        limit: Box<PreparedLimit>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseFailure {
    pub occurrence: Occurrence,
    pub issue: PulseRunIssue,
}
#[derive(Debug, PartialEq, Eq)]
pub enum PulseRunError {
    ZeroBudget,
    Backwards {
        now: GameHour,
        end: GameHour,
    },
    Halted {
        failure: PulseFailure,
        /// Receipts committed during this call before the failure. On later
        /// attempts against the sticky failure, this is always empty.
        receipts: Vec<PulseReceipt>,
    },
}

/// Preparation errors carry the exact selected pulse source/effect, without
/// returning a partial cache or changing the pending queue/world.
#[derive(Debug)]
pub enum ScriptedPulsePrepareError {
    AlreadyStarted,
    AlreadyPrepared,
    ConflictingIntegerDrawMode,
    NoSelectedEffects,
    TooManyEffectBlocks,
    InvalidSelectedBlock {
        declaration: usize,
        effect: usize,
    },
    Expansion {
        declaration: usize,
        effect: usize,
        member: usize,
        source: SourceRef,
        failure: Box<ExpansionFailure>,
    },
    PredicateExpansion {
        declaration: usize,
        effect: usize,
        member: usize,
        source: SourceRef,
        failure: Box<PredicatePrepareError>,
    },
    AggregateLimit {
        declaration: usize,
        effect: usize,
        member: usize,
        source: SourceRef,
        limit: ExpansionLimit,
    },
}

const MAX_PREPARED_EFFECT_BLOCKS: usize = 1024;

/// Exact caller-supplied draw witnesses for one selected pulse occurrence.
/// selection is the ordinal in the PulseRunner plan, not the declaration ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseIntegerDrawSelection {
    pub selection: usize,
    pub due: GameHour,
    pub declaration: usize,
    pub source: SourceRef,
    pub scope: PulseScope,
    pub draws: Vec<ExplicitIntegerVariableDraw>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegerDrawPrepareError {
    AlreadyStarted,
    AlreadyPrepared,
    ConflictingMode,
    Bounds,
    MissingSelection {
        selection: usize,
    },
    WitnessMismatch {
        selection: usize,
        due: GameHour,
    },
    OutsideSchedule {
        selection: usize,
        due: GameHour,
    },
    DuplicateOccurrence {
        selection: usize,
        due: GameHour,
    },
    InvalidDraw {
        selection: usize,
        due: GameHour,
        source: SourceRef,
        error: IntegerDrawPulsePreviewError,
    },
}
/// Preparation is all-or-nothing; selection ordinals refer to the caller's plan.
#[derive(Debug)]
pub enum PartitionedPulsePrepareError {
    AlreadyStarted,
    AlreadyPrepared,
    Bounds,
    MissingScriptedSelection {
        selection: usize,
    },
    DuplicateScriptedSelection {
        selection: usize,
    },
    Overlap {
        scripted_selection: usize,
        draw_selection: usize,
    },
    Scripted(ScriptedPulsePrepareError),
    Draw(IntegerDrawPrepareError),
}
const MAX_DRAW_OCCURRENCES: usize = 4096;
const MAX_DRAW_WITNESSES: usize = 16384;
const MAX_DRAW_TEXT_BYTES: usize = 4 * 1024 * 1024;
#[derive(Debug)]
struct PreparedIntegerDraw {
    witness: PulseIntegerDrawSelection,
    committed: bool,
}

#[derive(Debug)]
struct PreparedScriptedPulses {
    blocks: BTreeMap<usize, Vec<PreparedScriptedBlock>>,
    usage: ExpansionUsage,
}

#[derive(Debug)]
struct PreparedScriptedBlock {
    expanded: ExpandedEffects,
    predicates: Option<Vec<PreparedLimit>>,
}

fn scripted_halt(
    effect: usize,
    member: usize,
    block: &PreparedScriptedBlock,
    path: Vec<usize>,
    reason: HaltReason,
) -> PulseRunIssue {
    let expanded = &block.expanded;
    let origin = expanded.origin_at(&path).cloned();
    let mut invocation_chain = Vec::new();
    let mut tree = origin.as_ref().map(|location| location.tree);
    // Each invocation site belongs to its parent source tree. Walk bounded
    // ancestry rather than copy the entire expansion or guess a missing origin.
    for _ in 0..expanded.invocations.len() {
        let Some(OriginTree::Invocation(id)) = tree else {
            break;
        };
        let Some(invocation) = expanded.invocations.get(id) else {
            break;
        };
        invocation_chain.push(invocation.clone());
        tree = Some(invocation.site.tree);
    }
    invocation_chain.reverse();
    if reason == HaltReason::UnknownCondition {
        if let Some(limit) = block.predicates.as_ref().and_then(|limits| {
            limits.iter().find(|limit| {
                limit.limit_path.len() == path.len() + 1
                    && limit.limit_path.starts_with(&path)
                    && !limit.invocations.is_empty()
            })
        }) {
            return PulseRunIssue::ScriptedTriggerHalt {
                effect,
                member,
                expanded_path: path,
                reason,
                origin,
                invocation_chain,
                limit: Box::new(limit.clone()),
            };
        }
    }
    PulseRunIssue::ScriptedHalt {
        effect,
        member,
        expanded_path: path,
        reason,
        origin,
        invocation_chain,
    }
}

/// Execute only explicitly selected, preplanned local pulses against a single
/// evolving world. No original calendar, automatic hook dispatch, DLC policy,
/// scope routing or cross-world effects are inferred. Each occurrence is its
/// own atomic projection; a failed occurrence permanently stops this runner.
#[derive(Debug)]
pub struct PulseRunner<'a> {
    plan: PulsePlan<'a>,
    world: RuntimeWorld,
    now: GameHour,
    failure: Option<PulseFailure>,
    calendar: Option<CivilCalendar>,
    literal_scope_blocks: bool,
    started: bool,
    prepared_scripted: Option<PreparedScriptedPulses>,
    prepared_integer_draws: Option<BTreeMap<(usize, GameHour), PreparedIntegerDraw>>,
    partitioned_scripted_selections: Option<BTreeSet<usize>>,
}
impl<'a> PulseRunner<'a> {
    pub fn new(
        world: RuntimeWorld,
        catalog: &'a PulseCatalog,
        selections: Vec<Selection>,
    ) -> Result<Self, PlanError> {
        Ok(Self::from_plan(
            world,
            PulsePlan::new(catalog, selections)?,
            None,
        ))
    }
    fn from_plan(
        world: RuntimeWorld,
        plan: PulsePlan<'a>,
        calendar: Option<CivilCalendar>,
    ) -> Self {
        Self {
            plan,
            world,
            now: GameHour(0),
            failure: None,
            calendar,
            literal_scope_blocks: false,
            started: false,
            prepared_scripted: None,
            prepared_integer_draws: None,
            partitioned_scripted_selections: None,
        }
    }
    /// Fix an explicit civil epoch/leap policy for this runner. Dates already
    /// present in the supplied world are rejected, never mixed with the
    /// calendar. Only each explicitly scheduled occurrence's own due-hour date
    /// is supplied to its draft; no date is published into committed facts.
    /// No automatic on_actions dispatch or original HOI4 calendar is assumed.
    pub fn new_with_calendar(
        world: RuntimeWorld,
        catalog: &'a PulseCatalog,
        selections: Vec<Selection>,
        calendar: CivilCalendar,
    ) -> Result<Self, PlanError> {
        if world
            .countries
            .values()
            .chain(world.states.values())
            .any(|f| f.triggers.observed_date.is_some())
        {
            return Err(PlanError::ConflictingDateObservation);
        }
        Ok(Self::from_plan(
            world,
            PulsePlan::new_with_calendar(catalog, selections, calendar)?,
            Some(calendar),
        ))
    }
    /// Opt into literal country/tag and state-ID blocks in selected effect lists within an
    /// occurrence. The caller still supplies the actual hook and root scope.
    /// Legacy previews and default runners do not route these blocks.
    pub fn with_literal_scope_blocks(mut self) -> Self {
        self.literal_scope_blocks = true;
        self
    }

    /// Before the first advance, validate exact original direct draw source
    /// witnesses for selected occurrence hours. Nothing runs during preparation.
    /// Draw mode is local only; scripted and literal-routed modes cannot mix.
    /// Omitted occurrences retain the ordinary unsupported-random behavior.
    pub fn prepare_integer_draws(
        &mut self,
        selections: Vec<PulseIntegerDrawSelection>,
    ) -> Result<(), IntegerDrawPrepareError> {
        use IntegerDrawPrepareError::*;
        if self.started {
            return Err(AlreadyStarted);
        }
        if self.prepared_integer_draws.is_some() {
            return Err(AlreadyPrepared);
        }
        if self.prepared_scripted.is_some() || self.literal_scope_blocks {
            return Err(ConflictingMode);
        }
        let prepared = self.build_integer_draws(selections)?;
        self.prepared_integer_draws = Some(prepared);
        Ok(())
    }

    fn build_integer_draws(
        &self,
        selections: Vec<PulseIntegerDrawSelection>,
    ) -> Result<BTreeMap<(usize, GameHour), PreparedIntegerDraw>, IntegerDrawPrepareError> {
        use IntegerDrawPrepareError::*;
        if selections.is_empty() || selections.len() > MAX_DRAW_OCCURRENCES {
            return Err(Bounds);
        }
        let mut prepared = BTreeMap::new();
        let mut count = 0usize;
        let mut bytes = 0usize;
        for witness in selections {
            let selection = witness.selection;
            let due = witness.due;
            let selected = self
                .plan
                .pending
                .iter()
                .find(|(key, _)| key.1 == selection)
                .map(|(_, s)| s)
                .ok_or(MissingSelection { selection })?;
            let d = self
                .plan
                .catalog
                .declarations
                .get(selected.declaration)
                .ok_or(WitnessMismatch { selection, due })?;
            if selected.declaration != witness.declaration
                || selected.scope != witness.scope
                || d.source != witness.source
            {
                return Err(WitnessMismatch { selection, due });
            }
            let contains = match selected.schedule {
                Schedule::Once(at) => due == at,
                Schedule::Repeat {
                    first,
                    interval_hours,
                    last,
                } => due >= first && due <= last && (due.0 - first.0) % interval_hours == 0,
                Schedule::CalendarMonthly(series) => series.contains(due),
            };
            if !contains {
                return Err(OutsideSchedule { selection, due });
            }
            if prepared.contains_key(&(selection, due)) {
                return Err(DuplicateOccurrence { selection, due });
            }
            count = count.saturating_add(witness.draws.len());
            if witness.draws.is_empty() || count > MAX_DRAW_WITNESSES {
                return Err(Bounds);
            }
            for draw in &witness.draws {
                bytes = bytes.saturating_add(draw.variable.len());
                if bytes > MAX_DRAW_TEXT_BYTES {
                    return Err(Bounds);
                }
            }
            let invalid = |error| InvalidDraw {
                selection,
                due,
                source: witness.source.clone(),
                error,
            };
            let blocks = (0..d.effect_members.len())
                .map(|effect| {
                    self.plan
                        .catalog
                        .effect_entries(witness.declaration, effect)
                        .ok_or_else(|| {
                            invalid(IntegerDrawPulsePreviewError::Plan(
                                PlanError::UnverifiedShape,
                            ))
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            effects::validate_explicit_integer_draws(&blocks, &witness.draws)
                .map_err(|error| invalid(integer_draw_pulse_error(d, error)))?;
            prepared.insert(
                (selection, due),
                PreparedIntegerDraw {
                    witness,
                    committed: false,
                },
            );
        }
        Ok(prepared)
    }

    pub fn pending_integer_draw_occurrences(&self) -> usize {
        self.prepared_integer_draws
            .as_ref()
            .map_or(0, |m| m.values().filter(|p| !p.committed).count())
    }
    /// Exact source-order draw witnesses consumed by a successful occurrence.
    /// Failed or unexecuted witnesses remain pending; ordinary receipts stay
    /// unchanged for callers not using this opt-in path.
    pub fn committed_integer_draws(
        &self,
        selection: usize,
        due: GameHour,
    ) -> Option<&[ExplicitIntegerVariableDraw]> {
        let p = self
            .prepared_integer_draws
            .as_ref()?
            .get(&(selection, due))?;
        p.committed.then_some(p.witness.draws.as_slice())
    }

    fn execute_prepared_integer_draw(
        &mut self,
        occurrence: &Occurrence,
    ) -> Result<(usize, usize), PulseRunIssue> {
        let p = self
            .prepared_integer_draws
            .as_mut()
            .and_then(|m| m.get_mut(&(occurrence.selection, occurrence.due)))
            .ok_or(PulseRunIssue::IntegerDrawModeConflict)?;
        let w = &p.witness;
        let source = w.source.clone();
        let error = |error| PulseRunIssue::IntegerDraw {
            source: source.clone(),
            error,
        };
        // The immutable indexed catalog/plan have already been validated.
        // Recheck the exact occurrence witness before any mutation.
        if p.committed
            || w.declaration != occurrence.declaration
            || w.scope != occurrence.scope
            || self
                .plan
                .catalog
                .declarations
                .get(occurrence.declaration)
                .is_none_or(|d| d.source != source)
        {
            return Err(error(IntegerDrawPulsePreviewError::Plan(
                PlanError::UnverifiedShape,
            )));
        }
        let date = self
            .calendar
            .as_ref()
            .map(|cal| ClockLabel::from_hour(occurrence.due, cal).map(|clock| clock.date))
            .transpose()
            .map_err(PulseRunIssue::Calendar)?;
        let facts = match &occurrence.scope {
            PulseScope::Country(tag) => self.world.countries.get_mut(tag),
            PulseScope::State(id) => self.world.states.get_mut(id),
        }
        .ok_or(PulseRunIssue::MissingScope)?;
        let mut dated;
        let input = if let Some(date) = date {
            dated = facts.clone();
            dated.triggers.observed_date = Some(date);
            &dated
        } else {
            &*facts
        };
        let mut preview = self
            .plan
            .catalog
            .preview_with_explicit_integer_draws(
                occurrence.declaration,
                &occurrence.scope,
                input,
                &w.draws,
            )
            .map_err(error)?;
        if date.is_some() {
            preview.projected.triggers.observed_date = None;
        }
        // The preview returns witnesses in source order. Replace the
        // caller-order list only now, when both scope and draw commit.
        *facts = preview.projected;
        p.witness.draws = preview.draws;
        p.committed = true;
        Ok((preview.applied, preview.selected_branches))
    }

    /// Explicitly prepare selected literal scripted-effect bindings before any
    /// advance. Expand only declarations in this plan, once per unique effect
    /// block. Caller limits bound aggregate retained calls, entries and text
    /// across those blocks; depth limits apply to each expansion. The owned
    /// cache is installed only after successful preparation of every block.
    pub fn prepare_scripted_effects(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.prepare_scripted(scripted, mapping, None, limits)
    }

    /// Prepare explicitly selected effect calls and same-scope trigger calls
    /// inside eligible IF/ELSE_IF limits. Opaque scope bodies are not traversed.
    /// The owned plan is installed atomically after every selected block succeeds.
    pub fn prepare_scripted_effects_and_triggers(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.prepare_scripted(scripted, mapping, Some((triggers, trigger_mapping)), limits)
    }

    fn prepare_scripted(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        trigger_selection: Option<(&ScriptedTriggerCatalog, &BTreeMap<String, PathBuf>)>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        if self.started {
            return Err(ScriptedPulsePrepareError::AlreadyStarted);
        }
        if self.prepared_scripted.is_some() {
            return Err(ScriptedPulsePrepareError::AlreadyPrepared);
        }
        if self.prepared_integer_draws.is_some() {
            return Err(ScriptedPulsePrepareError::ConflictingIntegerDrawMode);
        }
        let declaration_ids: BTreeSet<_> = self
            .plan
            .pending
            .values()
            .map(|selection| selection.declaration)
            .collect();
        let prepared = self.build_scripted(
            scripted,
            mapping,
            trigger_selection,
            limits,
            declaration_ids,
        )?;
        self.prepared_scripted = Some(prepared);
        Ok(())
    }

    fn build_scripted(
        &self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        trigger_selection: Option<(&ScriptedTriggerCatalog, &BTreeMap<String, PathBuf>)>,
        limits: ExpansionLimits,
        declaration_ids: BTreeSet<usize>,
    ) -> Result<PreparedScriptedPulses, ScriptedPulsePrepareError> {
        if declaration_ids.is_empty() {
            return Err(ScriptedPulsePrepareError::NoSelectedEffects);
        }
        let mut prepared = BTreeMap::new();
        let mut usage = ExpansionUsage {
            calls: 0,
            entries: 0,
            text_bytes: 0,
            max_call_depth: 0,
            max_ast_depth: 0,
        };
        let mut block_count = 0usize;
        for declaration in declaration_ids {
            let d = self.plan.catalog.declarations.get(declaration).ok_or(
                ScriptedPulsePrepareError::InvalidSelectedBlock {
                    declaration,
                    effect: 0,
                },
            )?;
            block_count = block_count.saturating_add(d.effect_members.len());
            if block_count > MAX_PREPARED_EFFECT_BLOCKS {
                return Err(ScriptedPulsePrepareError::TooManyEffectBlocks);
            }
            let mut blocks = Vec::with_capacity(d.effect_members.len());
            for (effect, &member) in d.effect_members.iter().enumerate() {
                let entries = self
                    .plan
                    .catalog
                    .effect_entries(declaration, effect)
                    .ok_or(ScriptedPulsePrepareError::InvalidSelectedBlock {
                        declaration,
                        effect,
                    })?;
                // First expansion validates the original limits unchanged.
                // Thereafter enforce remaining aggregate capacity before any
                // large allocation. expand requires nonzero ceilings; a
                // zero-usage block can still fit a fully consumed dimension,
                // checked again below before caching.
                let remaining = if prepared.is_empty() && blocks.is_empty() {
                    limits
                } else {
                    ExpansionLimits {
                        max_calls: limits.max_calls.saturating_sub(usage.calls).max(1),
                        max_entries: limits.max_entries.saturating_sub(usage.entries).max(1),
                        max_text_bytes: limits
                            .max_text_bytes
                            .saturating_sub(usage.text_bytes)
                            .max(1),
                        ..limits
                    }
                };
                let expanded = scripted
                    .expand_with_diagnostics(entries, mapping, remaining)
                    .map_err(|failure| ScriptedPulsePrepareError::Expansion {
                        declaration,
                        effect,
                        member,
                        source: d.source.clone(),
                        failure: Box::new(failure),
                    })?;
                let (expanded, predicates, used) = match trigger_selection {
                    Some((catalog, mapping)) => {
                        let combined = catalog
                            .expand_effect_limits(expanded, mapping, remaining)
                            .map_err(|failure| {
                            ScriptedPulsePrepareError::PredicateExpansion {
                                declaration,
                                effect,
                                member,
                                source: d.source.clone(),
                                failure: Box::new(failure),
                            }
                        })?;
                        (combined.expanded, Some(combined.predicates), combined.usage)
                    }
                    None => {
                        let used = expanded.usage();
                        (expanded, None, used)
                    }
                };
                let next = ExpansionUsage {
                    calls: usage.calls.saturating_add(used.calls),
                    entries: usage.entries.saturating_add(used.entries),
                    text_bytes: usage.text_bytes.saturating_add(used.text_bytes),
                    max_call_depth: usage.max_call_depth.max(used.max_call_depth),
                    max_ast_depth: usage.max_ast_depth.max(used.max_ast_depth),
                };
                let exceeded = if next.calls > limits.max_calls {
                    Some(ExpansionLimit::Calls)
                } else if next.entries > limits.max_entries {
                    Some(ExpansionLimit::Entries)
                } else if next.text_bytes > limits.max_text_bytes {
                    Some(ExpansionLimit::TextBytes)
                } else {
                    None
                };
                if let Some(limit) = exceeded {
                    return Err(ScriptedPulsePrepareError::AggregateLimit {
                        declaration,
                        effect,
                        member,
                        source: d.source.clone(),
                        limit,
                    });
                }
                usage = next;
                blocks.push(PreparedScriptedBlock {
                    expanded,
                    predicates,
                });
            }
            prepared.insert(declaration, blocks);
        }
        Ok(PreparedScriptedPulses {
            blocks: prepared,
            usage,
        })
    }

    /// Opt in to disjoint scripted and explicitly witnessed draw selections.
    /// Only the explicitly listed scripted ordinals are expanded/routed.
    /// Literal routing opt-in applies only to those scripted selections;
    /// all other occurrences retain raw local behavior. The two modes cannot
    /// share a declaration, even when the selection ordinals differ.
    pub fn prepare_partitioned_scripted_and_draws(
        &mut self,
        scripted_selections: Vec<usize>,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
        draws: Vec<PulseIntegerDrawSelection>,
    ) -> Result<(), PartitionedPulsePrepareError> {
        use PartitionedPulsePrepareError::*;
        if self.started {
            return Err(AlreadyStarted);
        }
        if self.prepared_scripted.is_some() || self.prepared_integer_draws.is_some() {
            return Err(AlreadyPrepared);
        }
        if scripted_selections.is_empty() || scripted_selections.len() > MAX_SCENARIO_STEPS {
            return Err(Bounds);
        }
        let selected: BTreeMap<_, _> = self
            .plan
            .pending
            .iter()
            .map(|(key, s)| (key.1, s.declaration))
            .collect();
        let mut ordinals = BTreeSet::new();
        let mut declarations = BTreeMap::new();
        for selection in scripted_selections {
            let declaration = *selected
                .get(&selection)
                .ok_or(MissingScriptedSelection { selection })?;
            if !ordinals.insert(selection) {
                return Err(DuplicateScriptedSelection { selection });
            }
            declarations.entry(declaration).or_insert(selection);
        }
        // Validate all exact draw witnesses before checking declaration overlap.
        let prepared_draws = self.build_integer_draws(draws).map_err(Draw)?;
        for ((selection, _), p) in &prepared_draws {
            if let Some(&scripted_selection) = declarations.get(&p.witness.declaration) {
                return Err(Overlap {
                    scripted_selection,
                    draw_selection: *selection,
                });
            }
        }
        let prepared_scripted = self
            .build_scripted(
                scripted,
                mapping,
                Some((triggers, trigger_mapping)),
                limits,
                declarations.into_keys().collect(),
            )
            .map_err(Scripted)?;
        self.prepared_scripted = Some(prepared_scripted);
        self.prepared_integer_draws = Some(prepared_draws);
        self.partitioned_scripted_selections = Some(ordinals);
        Ok(())
    }

    /// Equivalent consuming builder for callers constructing a fresh runner.
    pub fn with_scripted_effect_selections(
        mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<Self, ScriptedPulsePrepareError> {
        self.prepare_scripted_effects(scripted, mapping, limits)?;
        Ok(self)
    }

    pub fn scripted_effect_usage(&self) -> Option<ExpansionUsage> {
        self.prepared_scripted
            .as_ref()
            .map(|prepared| prepared.usage.clone())
    }

    /// Read the owned prepared block and source provenance, without executing it.
    pub fn prepared_scripted_effect(
        &self,
        declaration: usize,
        effect: usize,
    ) -> Option<&ExpandedEffects> {
        self.prepared_scripted
            .as_ref()?
            .blocks
            .get(&declaration)?
            .get(effect)
            .map(|block| &block.expanded)
    }

    /// Owned source witnesses for explicitly prepared conditional predicates.
    /// Returns None for an effect-only plan or an unselected block.
    pub fn prepared_scripted_limits(
        &self,
        declaration: usize,
        effect: usize,
    ) -> Option<&[PreparedLimit]> {
        self.prepared_scripted
            .as_ref()?
            .blocks
            .get(&declaration)?
            .get(effect)?
            .predicates
            .as_deref()
    }

    fn execute_prepared_scripted_occurrence(
        &mut self,
        occurrence: &Occurrence,
    ) -> Result<(usize, usize), PulseRunIssue> {
        let catalog = self.plan.catalog;
        let declaration = catalog
            .checked_declaration(occurrence.declaration, &occurrence.scope)
            .map_err(|issue| PulseRunIssue::Preview(PreviewError::Plan(issue)))?;
        let root = match &occurrence.scope {
            PulseScope::Country(tag) => self.world.countries.get(tag),
            PulseScope::State(id) => self.world.states.get(id),
        }
        .ok_or(PulseRunIssue::MissingScope)?;
        if !occurrence.scope.matches(root) {
            return Err(PulseRunIssue::Preview(PreviewError::Plan(
                PlanError::ScopeMismatch,
            )));
        }
        let date = self
            .calendar
            .as_ref()
            .map(|calendar| ClockLabel::from_hour(occurrence.due, calendar).map(|clock| clock.date))
            .transpose()
            .map_err(PulseRunIssue::Calendar)?;

        let expanded = self
            .prepared_scripted
            .as_ref()
            .and_then(|prepared| prepared.blocks.get(&occurrence.declaration))
            .filter(|blocks| blocks.len() == declaration.effect_members.len())
            .ok_or(PulseRunIssue::Preview(PreviewError::Plan(
                PlanError::UnverifiedShape,
            )))?;
        let actions: Vec<_> = expanded
            .iter()
            .map(|block| match &occurrence.scope {
                PulseScope::Country(tag) => RuntimeAction::Country(tag, &block.expanded.entries),
                PulseScope::State(id) => RuntimeAction::State(*id, &block.expanded.entries),
            })
            .collect();

        // The owned AST is borrowed only while the transaction executes.
        // Borrowed halt reports are immediately translated into owned source
        // paths and invocation witnesses; no report can outlive the cache.
        if self.literal_scope_blocks {
            let receipts = self
                .world
                .execute_literal_scoped_batch_at_date(&actions, date)
                .map_err(|failure| {
                    scripted_halt(
                        failure.block,
                        declaration.effect_members[failure.block],
                        &expanded[failure.block],
                        failure.path,
                        failure.reason,
                    )
                })?;
            Ok((
                receipts.iter().map(|receipt| receipt.applied).sum(),
                receipts
                    .iter()
                    .map(|receipt| receipt.selected_branches)
                    .sum(),
            ))
        } else {
            let reports = self
                .world
                .execute_batch_at_date(&actions, date)
                .map_err(|failure| match failure {
                    RuntimeBatchError::MissingCountry { .. }
                    | RuntimeBatchError::MissingState { .. } => PulseRunIssue::MissingScope,
                    RuntimeBatchError::Halted {
                        action_index,
                        report,
                    } => {
                        let halt = report.halt.expect("halted report contains path");
                        scripted_halt(
                            action_index,
                            declaration.effect_members[action_index],
                            &expanded[action_index],
                            halt.path,
                            halt.reason,
                        )
                    }
                })?;
            Ok((
                reports.iter().map(|report| report.applied).sum(),
                reports.iter().map(|report| report.selected_branches).sum(),
            ))
        }
    }

    fn execute_literal_occurrence(
        &mut self,
        occurrence: &Occurrence,
    ) -> Result<(usize, usize), PulseRunIssue> {
        let catalog = self.plan.catalog;
        let declaration = catalog
            .checked_declaration(occurrence.declaration, &occurrence.scope)
            .map_err(|issue| PulseRunIssue::Preview(PreviewError::Plan(issue)))?;
        let root = match &occurrence.scope {
            PulseScope::Country(tag) => self.world.countries.get(tag),
            PulseScope::State(id) => self.world.states.get(id),
        }
        .ok_or(PulseRunIssue::MissingScope)?;
        if !occurrence.scope.matches(root) {
            return Err(PulseRunIssue::Preview(PreviewError::Plan(
                PlanError::ScopeMismatch,
            )));
        }
        let date = self
            .calendar
            .as_ref()
            .map(|calendar| ClockLabel::from_hour(occurrence.due, calendar).map(|clock| clock.date))
            .transpose()
            .map_err(PulseRunIssue::Calendar)?;
        let mut blocks = Vec::with_capacity(declaration.effect_members.len());
        for effect in 0..declaration.effect_members.len() {
            let body = catalog
                .effect_entries(occurrence.declaration, effect)
                .ok_or(PulseRunIssue::Preview(PreviewError::Plan(
                    PlanError::UnverifiedShape,
                )))?;
            blocks.push(match &occurrence.scope {
                PulseScope::Country(tag) => RuntimeAction::Country(tag, body),
                PulseScope::State(id) => RuntimeAction::State(*id, body),
            });
        }
        let receipts = self
            .world
            .execute_literal_scoped_batch_at_date(&blocks, date)
            .map_err(|failure| {
                PulseRunIssue::Preview(PreviewError::Halt {
                    effect: failure.block,
                    member: declaration.effect_members[failure.block],
                    reason: failure.reason,
                    path: failure.path,
                })
            })?;
        Ok((
            receipts.iter().map(|receipt| receipt.applied).sum(),
            receipts
                .iter()
                .map(|receipt| receipt.selected_branches)
                .sum(),
        ))
    }

    /// Commit a caller-observed event atomically at the current pulse clock.
    /// Neither clock nor pulse queue advances; the caller chooses all relative
    /// ordering. A rejected event is retryable and never publishes a prefix.
    /// A sticky pulse halt still prevents every subsequent projection.
    pub fn project_explicit_event(
        &mut self,
        catalog: &EventCatalog,
        request: ExplicitEventOccurrence,
        progress: &FocusProgress,
    ) -> Result<EventProjectionReceipt, EventProjectionError> {
        self.project_explicit_event_at(catalog, self.now, request, progress)
    }

    fn project_explicit_event_at(
        &mut self,
        catalog: &EventCatalog,
        at: GameHour,
        request: ExplicitEventOccurrence,
        progress: &FocusProgress,
    ) -> Result<EventProjectionReceipt, EventProjectionError> {
        if self.failure.is_some() {
            return Err(EventProjectionError::PulseHalted);
        }
        let date = self
            .calendar
            .as_ref()
            .map(|calendar| ClockLabel::from_hour(at, calendar).map(|clock| clock.date))
            .transpose()
            .map_err(EventProjectionError::Calendar)?;
        let receipt = event_runtime::project_explicit_occurrence(
            catalog,
            &mut self.world,
            at,
            date,
            request,
            progress,
        )?;
        self.now = at;
        self.started = true;
        Ok(receipt)
    }

    pub fn world(&self) -> &RuntimeWorld {
        &self.world
    }
    pub fn into_world(self) -> RuntimeWorld {
        self.world
    }
    pub fn now(&self) -> GameHour {
        self.now
    }
    pub fn failure(&self) -> Option<&PulseFailure> {
        self.failure.as_ref()
    }
    /// Number of queued series, including those that cannot run after a failure.
    pub fn pending_series(&self) -> usize {
        self.plan.pending_series()
    }
    /// Next queued occurrence. A sticky failure, if present, prevents dispatch.
    pub fn next_due_at(&self) -> Option<GameHour> {
        self.plan.next_due_at()
    }

    /// Process at most max_occurrences in caller scheduling order. If due work
    /// remains through end, keep the clock at the last processed occurrence;
    /// otherwise advance to end. A failure rolls back just that occurrence,
    /// retains earlier commits and stops permanently at the failed hour.
    pub fn advance_budgeted(
        &mut self,
        end: GameHour,
        max_occurrences: usize,
    ) -> Result<PulseAdvance, PulseRunError> {
        if let Some(failure) = &self.failure {
            return Err(PulseRunError::Halted {
                failure: failure.clone(),
                receipts: Vec::new(),
            });
        }
        if end < self.now {
            return Err(PulseRunError::Backwards { now: self.now, end });
        }
        if max_occurrences == 0 {
            return Err(PulseRunError::ZeroBudget);
        }
        self.started = true;
        let mut receipts = Vec::new();
        while receipts.len() < max_occurrences {
            let Some(occurrence) = self.plan.pop_due(end) else {
                break;
            };
            self.now = occurrence.due;
            if self.partitioned_scripted_selections.is_none()
                && self.prepared_integer_draws.is_some()
                && (self.literal_scope_blocks || self.prepared_scripted.is_some())
            {
                let failure = PulseFailure {
                    occurrence,
                    issue: PulseRunIssue::IntegerDrawModeConflict,
                };
                self.failure = Some(failure.clone());
                return Err(PulseRunError::Halted { failure, receipts });
            }
            if self
                .prepared_integer_draws
                .as_ref()
                .is_some_and(|m| m.contains_key(&(occurrence.selection, occurrence.due)))
            {
                match self.execute_prepared_integer_draw(&occurrence) {
                    Ok((applied, selected_branches)) => receipts.push(PulseReceipt {
                        occurrence,
                        applied,
                        selected_branches,
                    }),
                    Err(issue) => {
                        let failure = PulseFailure { occurrence, issue };
                        self.failure = Some(failure.clone());
                        return Err(PulseRunError::Halted { failure, receipts });
                    }
                }
                continue;
            }
            if self.prepared_scripted.is_some()
                && self
                    .partitioned_scripted_selections
                    .as_ref()
                    .is_none_or(|ordinals| ordinals.contains(&occurrence.selection))
            {
                match self.execute_prepared_scripted_occurrence(&occurrence) {
                    Ok((applied, selected_branches)) => receipts.push(PulseReceipt {
                        occurrence,
                        applied,
                        selected_branches,
                    }),
                    Err(issue) => {
                        let failure = PulseFailure { occurrence, issue };
                        self.failure = Some(failure.clone());
                        return Err(PulseRunError::Halted { failure, receipts });
                    }
                }
                continue;
            }

            if self.literal_scope_blocks && self.partitioned_scripted_selections.is_none() {
                match self.execute_literal_occurrence(&occurrence) {
                    Ok((applied, selected_branches)) => receipts.push(PulseReceipt {
                        occurrence,
                        applied,
                        selected_branches,
                    }),
                    Err(issue) => {
                        let failure = PulseFailure { occurrence, issue };
                        self.failure = Some(failure.clone());
                        return Err(PulseRunError::Halted { failure, receipts });
                    }
                }
                continue;
            }

            let global_flags = &self.world.global_flags;
            let mut staged_globals = BTreeMap::new();
            let facts = match &occurrence.scope {
                PulseScope::Country(tag) => self.world.countries.get_mut(tag),
                PulseScope::State(id) => self.world.states.get_mut(id),
            };
            let result = match facts {
                Some(facts) => self
                    .calendar
                    .as_ref()
                    .map(|calendar| {
                        ClockLabel::from_hour(occurrence.due, calendar).map(|clock| clock.date)
                    })
                    .transpose()
                    .map_err(PulseRunIssue::Calendar)
                    .and_then(|date| {
                        self.plan
                            .catalog
                            .preview_with_observations(
                                occurrence.declaration,
                                &occurrence.scope,
                                facts,
                                date,
                                Some(global_flags),
                                Some(&mut staged_globals),
                            )
                            .map(|mut preview| {
                                // A calendar date is ephemeral for this occurrence.
                                // Do not leave behind a stale observation when the
                                // runner advances, idles, or processes another scope.
                                if date.is_some() {
                                    preview.projected.triggers.observed_date = None;
                                }
                                *facts = preview.projected;
                                (preview.applied, preview.selected_branches)
                            })
                            .map_err(PulseRunIssue::Preview)
                    }),
                None => Err(PulseRunIssue::MissingScope),
            };
            match result {
                Ok((applied, selected_branches)) => {
                    self.world.global_flags.extend(staged_globals);
                    receipts.push(PulseReceipt {
                        occurrence,
                        applied,
                        selected_branches,
                    });
                }
                Err(issue) => {
                    let failure = PulseFailure { occurrence, issue };
                    self.failure = Some(failure.clone());
                    return Err(PulseRunError::Halted { failure, receipts });
                }
            }
        }
        let reached_end = self.plan.next_due_at().is_none_or(|due| due > end);
        if reached_end {
            self.now = end;
        }
        Ok(PulseAdvance {
            receipts,
            reached_end,
        })
    }
}

/// Maximum number of finite, explicitly caller-selected scenario rows.
pub const MAX_SCENARIO_STEPS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioStep {
    Pulse {
        at: GameHour,
        declaration: usize,
        scope: PulseScope,
    },
    Event {
        at: GameHour,
        request: ExplicitEventOccurrence,
        progress: FocusProgress,
    },
}
impl ScenarioStep {
    pub fn at(&self) -> GameHour {
        match self {
            Self::Pulse { at, .. } | Self::Event { at, .. } => *at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioBuildError {
    TooManySteps,
    Backwards {
        index: usize,
        prior: GameHour,
        at: GameHour,
    },
    Pulse {
        index: usize,
        issue: PlanError,
    },
    Event {
        index: usize,
        issue: EventIssue,
    },
    WrongDue {
        index: usize,
        expected: GameHour,
        actual: GameHour,
    },
    Plan(PlanError),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioReceipt {
    Pulse {
        index: usize,
        receipt: PulseReceipt,
    },
    Event {
        index: usize,
        receipt: EventProjectionReceipt,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioIssue {
    Pulse(PulseFailure),
    Event(EventProjectionError),
    RootBoundLiteral(LiteralScopeError),
    RootBoundCalendar(TimingError),
    ExplicitHook {
        source: HookSource,
        issue: ExplicitHookRunIssue,
    },
    /// Internal pulse plan does not match the next explicitly ordered row.
    UnexpectedPulsePlan,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioFailure {
    pub index: usize,
    pub at: GameHour,
    pub issue: ScenarioIssue,
}
#[derive(Debug, PartialEq, Eq)]
pub struct ScenarioAdvance {
    pub receipts: Vec<ScenarioReceipt>,
    pub complete: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum ScenarioRunError {
    ZeroBudget,
    Halted {
        failure: ScenarioFailure,
        receipts: Vec<ScenarioReceipt>,
    },
}

/// A finite list of exactly caller-selected event and one-shot pulse
/// occurrences. No automatic dispatch or recurrence; equal-hour ordering is
/// the row order, including event-before-pulse. Earlier successful rows are
/// committed; the failed row rolls back and the scenario stops stickily.
#[derive(Debug)]
pub struct ScenarioRunner<'p, 'e> {
    runner: PulseRunner<'p>,
    events: &'e EventCatalog,
    steps: Vec<ScenarioStep>,
    cursor: usize,
    pulse_cursor: usize,
    failure: Option<ScenarioFailure>,
}
impl<'p, 'e> ScenarioRunner<'p, 'e> {
    pub fn new(
        world: RuntimeWorld,
        pulses: &'p PulseCatalog,
        events: &'e EventCatalog,
        steps: Vec<ScenarioStep>,
        calendar: Option<CivilCalendar>,
    ) -> Result<Self, ScenarioBuildError> {
        if steps.len() > MAX_SCENARIO_STEPS {
            return Err(ScenarioBuildError::TooManySteps);
        }
        let mut selections = Vec::new();
        let mut prior = GameHour(0);
        let event_runtime = EventRuntime::new(events);
        for (index, step) in steps.iter().enumerate() {
            let at = step.at();
            if at < prior {
                return Err(ScenarioBuildError::Backwards { index, prior, at });
            }
            prior = at;
            match step {
                ScenarioStep::Pulse {
                    declaration, scope, ..
                } => {
                    pulses
                        .checked_declaration(*declaration, scope)
                        .map_err(|issue| ScenarioBuildError::Pulse { index, issue })?;
                    selections.push(Selection {
                        declaration: *declaration,
                        scope: scope.clone(),
                        schedule: Schedule::Once(at),
                    });
                }
                ScenarioStep::Event { request, .. } => {
                    let error = |issue| ScenarioBuildError::Event { index, issue };
                    if request.caller_reached != Truth::True {
                        return Err(error(EventIssue::CallerNotVerified(request.caller_reached)));
                    }
                    let info = match request.draws {
                        Some(draws) => event_runtime.inspect_call_with_draws(
                            request.call_index,
                            &request.scope,
                            draws,
                        ),
                        None => event_runtime.inspect_call(request.call_index, &request.scope),
                    }
                    .map_err(error)?;
                    if !match request.option {
                        Some(option) => option < info.option_count,
                        None => info.option_count == 0,
                    } {
                        return Err(error(EventIssue::InvalidOption));
                    }
                    let actual = request
                        .scheduled_at
                        .checked_add(info.delay_hours)
                        .map_err(|e| error(EventIssue::Timing(e)))?;
                    if actual != at {
                        return Err(ScenarioBuildError::WrongDue {
                            index,
                            expected: at,
                            actual,
                        });
                    }
                }
            }
        }
        let runner = match calendar {
            Some(calendar) => PulseRunner::new_with_calendar(world, pulses, selections, calendar),
            None => PulseRunner::new(world, pulses, selections),
        }
        .map_err(ScenarioBuildError::Plan)?;
        Ok(Self {
            runner,
            events,
            steps,
            cursor: 0,
            pulse_cursor: 0,
            failure: None,
        })
    }
    pub fn with_literal_scope_blocks(mut self) -> Self {
        self.runner = self.runner.with_literal_scope_blocks();
        self
    }
    pub fn prepare_scripted_effects(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.runner
            .prepare_scripted_effects(scripted, mapping, limits)
    }
    pub fn prepare_scripted_effects_and_triggers(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.runner.prepare_scripted_effects_and_triggers(
            scripted,
            mapping,
            triggers,
            trigger_mapping,
            limits,
        )
    }
    pub fn world(&self) -> &RuntimeWorld {
        self.runner.world()
    }
    pub fn into_world(self) -> RuntimeWorld {
        self.runner.into_world()
    }
    /// Pulse failure stops at its attempted hour, matching PulseRunner;
    /// an atomic rejected event leaves the clock at the prior committed hour.
    pub fn now(&self) -> GameHour {
        self.runner.now()
    }
    pub fn failure(&self) -> Option<&ScenarioFailure> {
        self.failure.as_ref()
    }
    pub fn next_step(&self) -> Option<&ScenarioStep> {
        self.steps.get(self.cursor)
    }
    pub fn completed_steps(&self) -> usize {
        self.cursor
    }
    pub fn advance_budgeted(
        &mut self,
        max_steps: usize,
    ) -> Result<ScenarioAdvance, ScenarioRunError> {
        if let Some(failure) = &self.failure {
            return Err(ScenarioRunError::Halted {
                failure: failure.clone(),
                receipts: Vec::new(),
            });
        }
        if max_steps == 0 {
            return Err(ScenarioRunError::ZeroBudget);
        }
        let mut receipts = Vec::new();
        while receipts.len() < max_steps {
            let Some(step) = self.steps.get(self.cursor) else {
                break;
            };
            let index = self.cursor;
            let at = step.at();
            let result = match step {
                ScenarioStep::Pulse {
                    declaration, scope, ..
                } => {
                    // Check the exact pulse head before advancing, so no
                    // different declaration or earlier occurrence can run.
                    let matches = self.runner.plan.pending.first_key_value().is_some_and(
                        |(&(due, selection), p)| {
                            due == at
                                && selection == self.pulse_cursor
                                && p.declaration == *declaration
                                && p.scope == *scope
                        },
                    );
                    if !matches {
                        Err(ScenarioIssue::UnexpectedPulsePlan)
                    } else {
                        match self.runner.advance_budgeted(at, 1) {
                            Ok(mut batch) if batch.receipts.len() == 1 => {
                                self.pulse_cursor += 1;
                                Ok(ScenarioReceipt::Pulse {
                                    index,
                                    receipt: batch.receipts.pop().unwrap(),
                                })
                            }
                            Err(PulseRunError::Halted { failure, .. }) => {
                                Err(ScenarioIssue::Pulse(failure))
                            }
                            _ => Err(ScenarioIssue::UnexpectedPulsePlan),
                        }
                    }
                }
                ScenarioStep::Event {
                    request, progress, ..
                } => {
                    // Same-hour event first is deliberate. Never skip a
                    // pulse queued at an earlier hour, or run any implicitly.
                    if at < self.runner.now()
                        || self.runner.next_due_at().is_some_and(|due| due < at)
                    {
                        Err(ScenarioIssue::UnexpectedPulsePlan)
                    } else {
                        self.runner
                            .project_explicit_event_at(self.events, at, request.clone(), progress)
                            .map(|receipt| ScenarioReceipt::Event { index, receipt })
                            .map_err(ScenarioIssue::Event)
                    }
                }
            };
            match result {
                Ok(receipt) => {
                    receipts.push(receipt);
                    self.cursor += 1;
                }
                Err(issue) => {
                    let failure = ScenarioFailure { index, at, issue };
                    self.failure = Some(failure.clone());
                    return Err(ScenarioRunError::Halted { failure, receipts });
                }
            }
        }
        Ok(ScenarioAdvance {
            receipts,
            complete: self.cursor == self.steps.len(),
        })
    }
}

/// A caller-selected actor and exact direct literal action source. No history
/// date or automatically inferred original execution is attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiplomaticActionSelection {
    pub country: String,
    pub source_text: String,
}
const MAX_DIPLOMATIC_BLOCKS: usize = 64;
const MAX_DIPLOMATIC_ROW_BYTES: usize = 64 * 1024;
const MAX_DIPLOMATIC_ROW_ENTRIES: usize = 256;
const MAX_DIPLOMATIC_TOTAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_DIPLOMATIC_TOTAL_ENTRIES: usize = 16384;
#[derive(Debug)]
struct PreparedDiplomaticAction {
    country: String,
    entries: Vec<Entry>,
}

/// Explicit current scope and independently bound ROOT for an exact caller
/// selected literal effect list. No engine hook/implicit scope is inferred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootBoundLiteralActionSelection {
    pub current: PulseScope,
    pub root: PulseScope,
    pub source_text: String,
}
const MAX_ROOT_BOUND_BLOCKS: usize = 64;
const MAX_ROOT_BOUND_ROW_BYTES: usize = 64 * 1024;
const MAX_ROOT_BOUND_ROW_ENTRIES: usize = 256;
const MAX_ROOT_BOUND_TOTAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_ROOT_BOUND_TOTAL_ENTRIES: usize = 16384;
#[derive(Debug)]
struct PreparedRootBoundAction {
    current: PulseScope,
    root: PulseScope,
    entries: Vec<Entry>,
}
fn root_bound_scope_syntax(scope: &PulseScope) -> bool {
    match scope {
        PulseScope::Country(tag) => literal_tag(tag) && tag.bytes().any(|b| b.is_ascii_uppercase()),
        PulseScope::State(id) => *id != 0,
    }
}
fn bounded_root_bound_entries(entries: &[Entry], limit: usize) -> Option<usize> {
    let mut lists = vec![entries];
    let mut count = 0;
    while let Some(list) = lists.pop() {
        for entry in list {
            count += 1;
            if count > limit {
                return None;
            }
            let value = match entry {
                Entry::Assign { value, .. } | Entry::Bare(value) => value,
            };
            match value {
                Value::Block(body) | Value::Tagged(_, body) => lists.push(body),
                _ => {}
            }
        }
    }
    Some(count)
}

fn prepare_root_bound_row(
    index: usize,
    caller_confirmed: Truth,
    actions: &[RootBoundLiteralActionSelection],
    root_bound_bytes: &mut usize,
    root_bound_entries: &mut usize,
) -> Result<Vec<PreparedRootBoundAction>, GovernanceBuildError> {
    if caller_confirmed != Truth::True {
        return Err(GovernanceBuildError::RootBoundUnconfirmed {
            index,
            caller_confirmed: caller_confirmed,
        });
    }
    let bounds = || GovernanceBuildError::RootBoundBounds { index };
    if actions.is_empty() || actions.len() > MAX_ROOT_BOUND_BLOCKS {
        return Err(bounds());
    }
    let mut row_bytes = 0usize;
    let mut row_entries = 0usize;
    let mut prepared = Vec::with_capacity(actions.len());
    for (action_index, action) in actions.iter().enumerate() {
        if !root_bound_scope_syntax(&action.current) {
            return Err(GovernanceBuildError::RootBoundScopeSyntax {
                index,
                action_index,
                root: false,
            });
        }
        if !root_bound_scope_syntax(&action.root) {
            return Err(GovernanceBuildError::RootBoundScopeSyntax {
                index,
                action_index,
                root: true,
            });
        }
        row_bytes = row_bytes.saturating_add(action.source_text.len());
        *root_bound_bytes = root_bound_bytes.saturating_add(action.source_text.len());
        if row_bytes > MAX_ROOT_BOUND_ROW_BYTES || *root_bound_bytes > MAX_ROOT_BOUND_TOTAL_BYTES {
            return Err(bounds());
        }
        let entries = script::parse(&action.source_text).map_err(|message| {
            GovernanceBuildError::RootBoundParse {
                index,
                action_index,
                message,
            }
        })?;
        if entries.is_empty() {
            return Err(bounds());
        }
        let limit = (MAX_ROOT_BOUND_ROW_ENTRIES - row_entries)
            .min(MAX_ROOT_BOUND_TOTAL_ENTRIES - *root_bound_entries);
        let count = bounded_root_bound_entries(&entries, limit).ok_or_else(bounds)?;
        row_entries += count;
        *root_bound_entries += count;
        prepared.push(PreparedRootBoundAction {
            current: action.current.clone(),
            root: action.root.clone(),
            entries,
        });
    }
    Ok(prepared)
}

fn project_root_bound_row(
    runner: &mut PulseRunner<'_>,
    at: GameHour,
    actions: &[PreparedRootBoundAction],
) -> Result<Vec<LiteralScopeReceipt>, ScenarioIssue> {
    if at < runner.now() || runner.next_due_at().is_some_and(|due| due < at) {
        return Err(ScenarioIssue::UnexpectedPulsePlan);
    }
    let date = runner
        .calendar
        .as_ref()
        .map(|calendar| ClockLabel::from_hour(at, calendar).map(|clock| clock.date))
        .transpose()
        .map_err(ScenarioIssue::RootBoundCalendar)?;
    let blocks: Vec<_> = actions
        .iter()
        .map(|a| {
            let current = match &a.current {
                PulseScope::Country(tag) => RuntimeAction::Country(tag, &a.entries),
                PulseScope::State(id) => RuntimeAction::State(*id, &a.entries),
            };
            let root = match &a.root {
                PulseScope::Country(tag) => LiteralRootBinding::Country(tag),
                PulseScope::State(id) => LiteralRootBinding::State(*id),
            };
            RootBoundAction { current, root }
        })
        .collect();
    let receipts = runner
        .world
        .execute_literal_scoped_batch_with_root_at_date(&blocks, date)
        .map_err(ScenarioIssue::RootBoundLiteral)?;
    runner.now = at;
    runner.started = true;
    Ok(receipts)
}

/// Additive governance rows; the original pulse/event scenario API is unchanged.
/// Dates/times are caller observations, not calculated completion schedules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernanceStep {
    Scenario(ScenarioStep),
    Focus {
        at: GameHour,
        country: String,
        id: String,
        caller_confirmed: Truth,
    },
    Research {
        at: GameHour,
        country: String,
        id: String,
        confirmation: ResearchCompletionConfirmation,
    },
    Diplomatic {
        at: GameHour,
        caller_confirmed: Truth,
        actions: Vec<DiplomaticActionSelection>,
    },
    RootBoundLiteral {
        at: GameHour,
        caller_confirmed: Truth,
        actions: Vec<RootBoundLiteralActionSelection>,
    },
}
impl GovernanceStep {
    pub fn at(&self) -> GameHour {
        match self {
            Self::Scenario(step) => step.at(),
            Self::Focus { at, .. }
            | Self::Research { at, .. }
            | Self::Diplomatic { at, .. }
            | Self::RootBoundLiteral { at, .. } => *at,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernanceBuildError {
    TooManySteps,
    Backwards {
        index: usize,
        prior: GameHour,
        at: GameHour,
    },
    FocusUnconfirmed {
        index: usize,
        caller_confirmed: Truth,
    },
    ResearchUnconfirmed {
        index: usize,
        confirmation: ResearchCompletionConfirmation,
    },
    DiplomaticUnconfirmed {
        index: usize,
        caller_confirmed: Truth,
    },
    DiplomaticBounds {
        index: usize,
    },
    DiplomaticActorSyntax {
        index: usize,
        action_index: usize,
    },
    DiplomaticParse {
        index: usize,
        action_index: usize,
        message: String,
    },
    RootBoundUnconfirmed {
        index: usize,
        caller_confirmed: Truth,
    },
    RootBoundBounds {
        index: usize,
    },
    RootBoundScopeSyntax {
        index: usize,
        action_index: usize,
        root: bool,
    },
    RootBoundParse {
        index: usize,
        action_index: usize,
        message: String,
    },
    /// Original ScenarioRunner error; index, when available, is remapped to
    /// the outer governance row rather than the filtered pulse/event list.
    Scenario {
        index: Option<usize>,
        error: ScenarioBuildError,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernanceReceipt {
    Pulse {
        index: usize,
        receipt: PulseReceipt,
    },
    Event {
        index: usize,
        receipt: EventProjectionReceipt,
    },
    Focus {
        index: usize,
        receipt: FocusCompletionReceipt,
    },
    Research {
        index: usize,
        receipt: ResearchCompletionReceipt,
    },
    Diplomatic {
        index: usize,
        receipts: Vec<LiteralDiplomaticReceipt>,
    },
    RootBoundLiteral {
        index: usize,
        receipts: Vec<LiteralScopeReceipt>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernanceIssue {
    Scenario(ScenarioIssue),
    Focus(FocusCompletionError),
    Research(ResearchCompletionError),
    Diplomatic(LiteralDiplomaticError),
    RootBoundLiteral(LiteralScopeError),
    MissingCountry { country: String },
    Calendar(TimingError),
    ConflictingDateObservation,
    UnexpectedScenarioPlan,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GovernanceFailure {
    pub index: usize,
    pub at: GameHour,
    pub issue: GovernanceIssue,
}
#[derive(Debug, PartialEq, Eq)]
pub struct GovernanceAdvance {
    pub receipts: Vec<GovernanceReceipt>,
    pub complete: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum GovernanceRunError {
    ZeroBudget,
    Halted {
        failure: GovernanceFailure,
        receipts: Vec<GovernanceReceipt>,
    },
}
/// Finite caller-confirmed governance sequence layered over the existing
/// exact pulse/event scenario. No research/focus simulation, automatic
/// dispatch or inferred diplomacy. Failed rows never commit a prefix; earlier
/// successful rows remain, and the first failure permanently stops this run.
#[derive(Debug)]
pub struct GovernanceScenarioRunner<'p, 'e, 't> {
    inner: ScenarioRunner<'p, 'e>,
    technology: &'t TechnologyCatalog,
    steps: Vec<GovernanceStep>,
    cursor: usize,
    failure: Option<GovernanceFailure>,
    prepared_diplomatic: BTreeMap<usize, Vec<PreparedDiplomaticAction>>,
    prepared_root_bound: BTreeMap<usize, Vec<PreparedRootBoundAction>>,
}
impl<'p, 'e, 't> GovernanceScenarioRunner<'p, 'e, 't> {
    pub fn new(
        world: RuntimeWorld,
        pulses: &'p PulseCatalog,
        events: &'e EventCatalog,
        technology: &'t TechnologyCatalog,
        steps: Vec<GovernanceStep>,
        calendar: Option<CivilCalendar>,
    ) -> Result<Self, GovernanceBuildError> {
        if steps.len() > MAX_SCENARIO_STEPS {
            return Err(GovernanceBuildError::TooManySteps);
        }
        let mut prior = GameHour(0);
        let mut scenario = Vec::new();
        let mut row_indices = Vec::new();
        let mut prepared_diplomatic = BTreeMap::new();
        let mut diplomatic_bytes = 0usize;
        let mut diplomatic_entries = 0usize;
        let mut prepared_root_bound = BTreeMap::new();
        let mut root_bound_bytes = 0usize;
        let mut root_bound_entries = 0usize;
        for (index, step) in steps.iter().enumerate() {
            let at = step.at();
            if at < prior {
                return Err(GovernanceBuildError::Backwards { index, prior, at });
            }
            prior = at;
            match step {
                GovernanceStep::Scenario(step) => {
                    scenario.push(step.clone());
                    row_indices.push(index);
                }
                GovernanceStep::Focus {
                    caller_confirmed, ..
                } if *caller_confirmed != Truth::True => {
                    return Err(GovernanceBuildError::FocusUnconfirmed {
                        index,
                        caller_confirmed: *caller_confirmed,
                    });
                }
                GovernanceStep::Research { confirmation, .. }
                    if !confirmation.time_completed
                        || !confirmation.slot_confirmed
                        || !confirmation.tree_selection_confirmed =>
                {
                    return Err(GovernanceBuildError::ResearchUnconfirmed {
                        index,
                        confirmation: *confirmation,
                    });
                }
                GovernanceStep::Diplomatic {
                    caller_confirmed,
                    actions,
                    ..
                } => {
                    if *caller_confirmed != Truth::True {
                        return Err(GovernanceBuildError::DiplomaticUnconfirmed {
                            index,
                            caller_confirmed: *caller_confirmed,
                        });
                    }
                    let bounds = || GovernanceBuildError::DiplomaticBounds { index };
                    if actions.is_empty() || actions.len() > MAX_DIPLOMATIC_BLOCKS {
                        return Err(bounds());
                    }
                    let mut row_bytes = 0usize;
                    let mut row_entries = 0usize;
                    let mut prepared = Vec::with_capacity(actions.len());
                    for (action_index, action) in actions.iter().enumerate() {
                        // Match the literal diplomatic transaction tag grammar
                        // before copying any actor text. Valid but absent tags
                        // still reach the native staged transaction at run time.
                        let tag = action.country.as_bytes();
                        if tag.len() != 3
                            || !tag[0].is_ascii_uppercase()
                            || !tag
                                .iter()
                                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                        {
                            return Err(GovernanceBuildError::DiplomaticActorSyntax {
                                index,
                                action_index,
                            });
                        }
                        row_bytes = row_bytes.saturating_add(action.source_text.len());
                        diplomatic_bytes =
                            diplomatic_bytes.saturating_add(action.source_text.len());
                        if row_bytes > MAX_DIPLOMATIC_ROW_BYTES
                            || diplomatic_bytes > MAX_DIPLOMATIC_TOTAL_BYTES
                        {
                            return Err(bounds());
                        }
                        let entries = script::parse(&action.source_text).map_err(|message| {
                            GovernanceBuildError::DiplomaticParse {
                                index,
                                action_index,
                                message,
                            }
                        })?;
                        row_entries = row_entries.saturating_add(entries.len());
                        diplomatic_entries = diplomatic_entries.saturating_add(entries.len());
                        if entries.is_empty()
                            || row_entries > MAX_DIPLOMATIC_ROW_ENTRIES
                            || diplomatic_entries > MAX_DIPLOMATIC_TOTAL_ENTRIES
                        {
                            return Err(bounds());
                        }
                        prepared.push(PreparedDiplomaticAction {
                            country: action.country.clone(),
                            entries,
                        });
                    }
                    prepared_diplomatic.insert(index, prepared);
                }
                GovernanceStep::RootBoundLiteral {
                    caller_confirmed,
                    actions,
                    ..
                } => {
                    let prepared = prepare_root_bound_row(
                        index,
                        *caller_confirmed,
                        actions,
                        &mut root_bound_bytes,
                        &mut root_bound_entries,
                    )?;
                    prepared_root_bound.insert(index, prepared);
                }
                _ => {}
            }
        }
        let inner =
            ScenarioRunner::new(world, pulses, events, scenario, calendar).map_err(|error| {
                let index = match &error {
                    ScenarioBuildError::Backwards { index, .. }
                    | ScenarioBuildError::Pulse { index, .. }
                    | ScenarioBuildError::Event { index, .. }
                    | ScenarioBuildError::WrongDue { index, .. } => {
                        row_indices.get(*index).copied()
                    }
                    _ => None,
                };
                GovernanceBuildError::Scenario { index, error }
            })?;
        Ok(Self {
            inner,
            technology,
            steps,
            cursor: 0,
            failure: None,
            prepared_diplomatic,
            prepared_root_bound,
        })
    }
    pub fn with_literal_scope_blocks(mut self) -> Self {
        self.inner = self.inner.with_literal_scope_blocks();
        self
    }
    pub fn prepare_scripted_effects(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.inner
            .prepare_scripted_effects(scripted, mapping, limits)
    }
    pub fn prepare_scripted_effects_and_triggers(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.inner.prepare_scripted_effects_and_triggers(
            scripted,
            mapping,
            triggers,
            trigger_mapping,
            limits,
        )
    }
    pub fn world(&self) -> &RuntimeWorld {
        self.inner.world()
    }
    pub fn into_world(self) -> RuntimeWorld {
        self.inner.into_world()
    }
    pub fn now(&self) -> GameHour {
        self.inner.now()
    }
    pub fn completed_steps(&self) -> usize {
        self.cursor
    }
    pub fn next_step(&self) -> Option<&GovernanceStep> {
        self.steps.get(self.cursor)
    }
    pub fn failure(&self) -> Option<&GovernanceFailure> {
        self.failure.as_ref()
    }

    fn row_date(
        runner: &PulseRunner<'_>,
        at: GameHour,
    ) -> Result<Option<DateLabel>, GovernanceIssue> {
        if at < runner.now() || runner.next_due_at().is_some_and(|due| due < at) {
            return Err(GovernanceIssue::UnexpectedScenarioPlan);
        }
        runner
            .calendar
            .as_ref()
            .map(|calendar| ClockLabel::from_hour(at, calendar).map(|clock| clock.date))
            .transpose()
            .map_err(GovernanceIssue::Calendar)
    }
    fn focus_row(
        inner: &mut ScenarioRunner<'p, 'e>,
        index: usize,
        at: GameHour,
        country: &str,
        id: &str,
        caller_confirmed: Truth,
    ) -> Result<GovernanceReceipt, GovernanceIssue> {
        let date = Self::row_date(&inner.runner, at)?;
        let receipt = focus_rules::project_confirmed_world_focus_completion_at_date(
            inner.events,
            country,
            id,
            caller_confirmed,
            &mut inner.runner.world,
            date,
        )
        .map_err(GovernanceIssue::Focus)?;
        inner.runner.now = at;
        inner.runner.started = true;
        Ok(GovernanceReceipt::Focus { index, receipt })
    }
    fn research_row(
        inner: &mut ScenarioRunner<'p, 'e>,
        technology: &TechnologyCatalog,
        index: usize,
        at: GameHour,
        country: &str,
        id: &str,
        confirmation: ResearchCompletionConfirmation,
    ) -> Result<GovernanceReceipt, GovernanceIssue> {
        let date = Self::row_date(&inner.runner, at)?;
        let runtime = inner
            .runner
            .world
            .countries
            .get_mut(country)
            .ok_or_else(|| GovernanceIssue::MissingCountry {
                country: country.into(),
            })?;
        let mut draft = runtime.triggers.clone();
        if let Some(date) = date {
            if draft.observed_date.is_some() {
                return Err(GovernanceIssue::ConflictingDateObservation);
            }
            draft.observed_date = Some(date);
        }
        let receipt = technology
            .complete_observed_research(country, id, &mut draft, confirmation)
            .map_err(GovernanceIssue::Research)?;
        if date.is_some() {
            draft.observed_date = None;
        }
        runtime.triggers = draft;
        inner.runner.now = at;
        inner.runner.started = true;
        Ok(GovernanceReceipt::Research { index, receipt })
    }
    fn diplomatic_row(
        inner: &mut ScenarioRunner<'p, 'e>,
        index: usize,
        at: GameHour,
        actions: &[PreparedDiplomaticAction],
    ) -> Result<GovernanceReceipt, GovernanceIssue> {
        // Calendar hour is validated, but diplomatic direct actions contain
        // no predicate requiring a country date; never publish a date or
        // infer an occurrence from a history source timestamp.
        Self::row_date(&inner.runner, at)?;
        let actions: Vec<_> = actions
            .iter()
            .map(|a| RuntimeAction::Country(&a.country, &a.entries))
            .collect();
        let receipts = inner
            .runner
            .world
            .project_literal_diplomatic_relations(&actions)
            .map_err(GovernanceIssue::Diplomatic)?;
        inner.runner.now = at;
        inner.runner.started = true;
        Ok(GovernanceReceipt::Diplomatic { index, receipts })
    }
    fn root_bound_row(
        inner: &mut ScenarioRunner<'p, 'e>,
        index: usize,
        at: GameHour,
        actions: &[PreparedRootBoundAction],
    ) -> Result<GovernanceReceipt, GovernanceIssue> {
        let receipts =
            project_root_bound_row(&mut inner.runner, at, actions).map_err(
                |issue| match issue {
                    ScenarioIssue::RootBoundLiteral(error) => {
                        GovernanceIssue::RootBoundLiteral(error)
                    }
                    ScenarioIssue::RootBoundCalendar(error) => GovernanceIssue::Calendar(error),
                    _ => GovernanceIssue::UnexpectedScenarioPlan,
                },
            )?;
        Ok(GovernanceReceipt::RootBoundLiteral { index, receipts })
    }
    pub fn advance_budgeted(
        &mut self,
        max_steps: usize,
    ) -> Result<GovernanceAdvance, GovernanceRunError> {
        if let Some(failure) = &self.failure {
            return Err(GovernanceRunError::Halted {
                failure: failure.clone(),
                receipts: Vec::new(),
            });
        }
        if max_steps == 0 {
            return Err(GovernanceRunError::ZeroBudget);
        }
        let mut receipts = Vec::new();
        while receipts.len() < max_steps {
            let Some(step) = self.steps.get(self.cursor) else {
                break;
            };
            let index = self.cursor;
            let at = step.at();
            let outcome = match step {
                GovernanceStep::Scenario(step) => {
                    if self.inner.next_step() != Some(step) {
                        Err(GovernanceIssue::UnexpectedScenarioPlan)
                    } else {
                        match self.inner.advance_budgeted(1) {
                            Ok(mut batch) if batch.receipts.len() == 1 => {
                                match batch.receipts.pop().unwrap() {
                                    ScenarioReceipt::Pulse { receipt, .. } => {
                                        Ok(GovernanceReceipt::Pulse { index, receipt })
                                    }
                                    ScenarioReceipt::Event { receipt, .. } => {
                                        Ok(GovernanceReceipt::Event { index, receipt })
                                    }
                                }
                            }
                            Err(ScenarioRunError::Halted { failure, .. }) => {
                                Err(GovernanceIssue::Scenario(failure.issue))
                            }
                            _ => Err(GovernanceIssue::UnexpectedScenarioPlan),
                        }
                    }
                }
                GovernanceStep::Focus {
                    country,
                    id,
                    caller_confirmed,
                    ..
                } => Self::focus_row(&mut self.inner, index, at, country, id, *caller_confirmed),
                GovernanceStep::Research {
                    country,
                    id,
                    confirmation,
                    ..
                } => Self::research_row(
                    &mut self.inner,
                    self.technology,
                    index,
                    at,
                    country,
                    id,
                    *confirmation,
                ),
                GovernanceStep::Diplomatic { .. } => match self.prepared_diplomatic.get(&index) {
                    Some(actions) => Self::diplomatic_row(&mut self.inner, index, at, actions),
                    None => Err(GovernanceIssue::UnexpectedScenarioPlan),
                },
                GovernanceStep::RootBoundLiteral { .. } => {
                    match self.prepared_root_bound.get(&index) {
                        Some(actions) => Self::root_bound_row(&mut self.inner, index, at, actions),
                        None => Err(GovernanceIssue::UnexpectedScenarioPlan),
                    }
                }
            };
            match outcome {
                Ok(receipt) => {
                    receipts.push(receipt);
                    self.cursor += 1;
                }
                Err(issue) => {
                    let failure = GovernanceFailure { index, at, issue };
                    self.failure = Some(failure.clone());
                    return Err(GovernanceRunError::Halted { failure, receipts });
                }
            }
        }
        Ok(GovernanceAdvance {
            receipts,
            complete: self.cursor == self.steps.len(),
        })
    }
}

/// Total finite caller-scheduled occurrences allowed in one recurring scenario.
/// The queue retains only the next occurrence for each pulse series.
pub const MAX_RECURRING_SCENARIO_OCCURRENCES: u64 = 1_000_000;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurringScenarioSelection {
    Pulse(Selection),
    Event {
        at: GameHour,
        request: ExplicitEventOccurrence,
        progress: FocusProgress,
    },
    RootBoundLiteral {
        at: GameHour,
        caller_confirmed: Truth,
        actions: Vec<RootBoundLiteralActionSelection>,
    },
    ExplicitHook {
        at: GameHour,
        caller_confirmed: Truth,
        current: PulseScope,
        root: PulseScope,
        hook: Arc<ExplicitHook>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplicitHookRowBuildError {
    Unconfirmed(Truth),
    Periodic,
    InvalidScope { root: bool },
    Bounds,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplicitHookRunIssue {
    UnexpectedPlan,
    Calendar(TimingError),
    Literal(LiteralScopeError),
    Scripted(Box<PulseRunIssue>),
}
#[derive(Debug)]
pub enum ExplicitHookPrepareError {
    AlreadyStarted,
    AlreadyPrepared,
    Empty,
    Expansion {
        selection: usize,
        source: HookSource,
        failure: Box<ExpansionFailure>,
    },
    PredicateExpansion {
        selection: usize,
        source: HookSource,
        failure: Box<PredicatePrepareError>,
    },
    AggregateLimit {
        selection: usize,
        source: HookSource,
        limit: ExpansionLimit,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurringScenarioBuildError {
    TooManySelections,
    TooManyOccurrences,
    Pulse {
        selection: usize,
        issue: PlanError,
    },
    Event {
        selection: usize,
        issue: EventIssue,
    },
    WrongDue {
        selection: usize,
        expected: GameHour,
        actual: GameHour,
    },
    RootBound {
        selection: usize,
        issue: GovernanceBuildError,
    },
    ExplicitHook {
        selection: usize,
        issue: ExplicitHookRowBuildError,
    },
    Plan(PlanError),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurringScenarioReceipt {
    /// selection is the full caller list ordinal; the nested pulse receipt's
    /// occurrence.selection remains the original pulse-plan-only ordinal.
    Pulse {
        selection: usize,
        receipt: PulseReceipt,
    },
    Event {
        selection: usize,
        receipt: EventProjectionReceipt,
    },
    RootBoundLiteral {
        selection: usize,
        receipts: Vec<LiteralScopeReceipt>,
    },
    ExplicitHook {
        selection: usize,
        source: HookSource,
        receipt: LiteralScopeReceipt,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurringScenarioFailure {
    pub selection: usize,
    pub at: GameHour,
    pub issue: ScenarioIssue,
}
#[derive(Debug, PartialEq, Eq)]
pub struct RecurringScenarioAdvance {
    pub receipts: Vec<RecurringScenarioReceipt>,
    pub complete: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum RecurringScenarioRunError {
    ZeroBudget,
    Halted {
        failure: RecurringScenarioFailure,
        receipts: Vec<RecurringScenarioReceipt>,
    },
}
#[derive(Debug)]
struct RecurringEventRow {
    request: ExplicitEventOccurrence,
    progress: FocusProgress,
}
#[derive(Debug, Clone, Copy)]
enum RecurringRowKind {
    Pulse,
    Event,
    Root,
    Hook,
}
#[derive(Debug)]
struct RecurringHookRow {
    current: PulseScope,
    root: PulseScope,
    hook: Arc<ExplicitHook>,
    prepared: Option<PreparedScriptedBlock>,
}

/// Bounds selected AST bytes/entries, not unrelated source file bytes. Each
/// selected row is charged even if callers share its immutable Arc.
fn bounded_hook_ast(entries: &[Entry]) -> Option<(usize, usize)> {
    let mut stack = vec![entries];
    let mut count = 0usize;
    let mut bytes = 0usize;
    while let Some(list) = stack.pop() {
        for entry in list {
            count = count.checked_add(1)?;
            let value = match entry {
                Entry::Assign { key, op, value } => {
                    bytes = bytes.checked_add(key.len())?.checked_add(op.len())?;
                    value
                }
                Entry::Bare(value) => value,
            };
            bytes = bytes.checked_add(1)?;
            match value {
                Value::Atom(text) => bytes = bytes.checked_add(text.len())?,
                Value::Block(body) => {
                    bytes = bytes.checked_add(2)?;
                    stack.push(body);
                }
                Value::Tagged(tag, body) => {
                    bytes = bytes.checked_add(tag.len())?.checked_add(2)?;
                    stack.push(body);
                }
            }
            if count > MAX_ROOT_BOUND_ROW_ENTRIES || bytes > MAX_ROOT_BOUND_ROW_BYTES {
                return None;
            }
        }
    }
    Some((count, bytes))
}
fn project_explicit_hook_row(
    runner: &mut PulseRunner<'_>,
    at: GameHour,
    row: &RecurringHookRow,
) -> Result<LiteralScopeReceipt, ScenarioIssue> {
    let error = |issue| ScenarioIssue::ExplicitHook {
        source: row.hook.source().clone(),
        issue,
    };
    if at < runner.now() || runner.next_due_at().is_some_and(|due| due < at) {
        return Err(error(ExplicitHookRunIssue::UnexpectedPlan));
    }
    let date = runner
        .calendar
        .as_ref()
        .map(|calendar| ClockLabel::from_hour(at, calendar).map(|clock| clock.date))
        .transpose()
        .map_err(|e| error(ExplicitHookRunIssue::Calendar(e)))?;
    let entries = row
        .prepared
        .as_ref()
        .map_or(row.hook.effect_entries(), |p| p.expanded.entries.as_slice());
    let current = match &row.current {
        PulseScope::Country(tag) => RuntimeAction::Country(tag, entries),
        PulseScope::State(id) => RuntimeAction::State(*id, entries),
    };
    let root = match &row.root {
        PulseScope::Country(tag) => LiteralRootBinding::Country(tag),
        PulseScope::State(id) => LiteralRootBinding::State(*id),
    };
    let mut receipts = runner
        .world
        .execute_literal_scoped_batch_with_root_at_date(&[RootBoundAction { current, root }], date)
        .map_err(|failure| {
            let issue = match &row.prepared {
                Some(block) => ExplicitHookRunIssue::Scripted(Box::new(scripted_halt(
                    0,
                    row.hook.effect_member(),
                    block,
                    failure.path,
                    failure.reason,
                ))),
                None => ExplicitHookRunIssue::Literal(failure),
            };
            error(issue)
        })?;
    runner.now = at;
    runner.started = true;
    Ok(receipts.pop().expect("one native block yields one receipt"))
}
/// A finite explicitly selected set of lazy pulse series and independent
/// one-shot confirmed events. The merged queue orders by due hour and full
/// caller selection ordinal, even at recurrence ties. No original automatic
/// scheduling, event recurrence, or causal dispatch is inferred.
#[derive(Debug)]
pub struct RecurringScenarioRunner<'p, 'e> {
    runner: PulseRunner<'p>,
    events: &'e EventCatalog,
    event_rows: BTreeMap<(GameHour, usize), RecurringEventRow>,
    root_rows: BTreeMap<(GameHour, usize), Vec<PreparedRootBoundAction>>,
    hook_rows: BTreeMap<(GameHour, usize), RecurringHookRow>,
    hook_script_usage: Option<ExpansionUsage>,
    pulse_ordinals: Vec<usize>,
    total: u64,
    completed: u64,
    failure: Option<RecurringScenarioFailure>,
}
impl<'p, 'e> RecurringScenarioRunner<'p, 'e> {
    pub fn new(
        world: RuntimeWorld,
        pulses: &'p PulseCatalog,
        events: &'e EventCatalog,
        selections: Vec<RecurringScenarioSelection>,
        calendar: Option<CivilCalendar>,
    ) -> Result<Self, RecurringScenarioBuildError> {
        if selections.len() > MAX_SCENARIO_STEPS {
            return Err(RecurringScenarioBuildError::TooManySelections);
        }
        let mut pulse_selections = Vec::new();
        let mut pulse_ordinals = Vec::new();
        let mut event_rows = BTreeMap::new();
        let mut root_rows = BTreeMap::new();
        let mut hook_rows = BTreeMap::new();
        let mut root_bound_bytes = 0;
        let mut root_bound_entries = 0;
        let mut total = 0u64;
        let event_runtime = EventRuntime::new(events);
        for (selection, step) in selections.into_iter().enumerate() {
            let count = match step {
                RecurringScenarioSelection::Pulse(p) => {
                    let error = |issue| RecurringScenarioBuildError::Pulse { selection, issue };
                    let d = pulses
                        .checked_declaration(p.declaration, &p.scope)
                        .map_err(error)?;
                    let count = match p.schedule {
                        Schedule::Once(_) => 1,
                        Schedule::Repeat {
                            first,
                            interval_hours,
                            last,
                        } => {
                            if !matches!(d.hook.period, Period::Daily | Period::Weekly) {
                                return Err(error(PlanError::UnverifiedRecurrence));
                            }
                            if interval_hours == 0 || first > last {
                                return Err(error(PlanError::InvalidSchedule));
                            }
                            ((last.0 - first.0) / interval_hours)
                                .checked_add(1)
                                .ok_or(RecurringScenarioBuildError::TooManyOccurrences)?
                        }
                        Schedule::CalendarMonthly(series) => {
                            verify_calendar_monthly(d.hook.period, series, calendar)
                                .map_err(error)?;
                            series.count()
                        }
                    };
                    pulse_selections.push(p);
                    pulse_ordinals.push(selection);
                    count
                }
                RecurringScenarioSelection::Event {
                    at,
                    request,
                    progress,
                } => {
                    let error = |issue| RecurringScenarioBuildError::Event { selection, issue };
                    if request.caller_reached != Truth::True {
                        return Err(error(EventIssue::CallerNotVerified(request.caller_reached)));
                    }
                    let info = match request.draws {
                        Some(draws) => event_runtime.inspect_call_with_draws(
                            request.call_index,
                            &request.scope,
                            draws,
                        ),
                        None => event_runtime.inspect_call(request.call_index, &request.scope),
                    }
                    .map_err(error)?;
                    if !match request.option {
                        Some(option) => option < info.option_count,
                        None => info.option_count == 0,
                    } {
                        return Err(error(EventIssue::InvalidOption));
                    }
                    let actual = request
                        .scheduled_at
                        .checked_add(info.delay_hours)
                        .map_err(|e| error(EventIssue::Timing(e)))?;
                    if actual != at {
                        return Err(RecurringScenarioBuildError::WrongDue {
                            selection,
                            expected: at,
                            actual,
                        });
                    }
                    event_rows.insert((at, selection), RecurringEventRow { request, progress });
                    1
                }
                RecurringScenarioSelection::RootBoundLiteral {
                    at,
                    caller_confirmed,
                    actions,
                } => {
                    let prepared = prepare_root_bound_row(
                        selection,
                        caller_confirmed,
                        &actions,
                        &mut root_bound_bytes,
                        &mut root_bound_entries,
                    )
                    .map_err(|issue| RecurringScenarioBuildError::RootBound { selection, issue })?;
                    root_rows.insert((at, selection), prepared);
                    1
                }
                RecurringScenarioSelection::ExplicitHook {
                    at,
                    caller_confirmed,
                    current,
                    root,
                    hook,
                } => {
                    let error =
                        |issue| RecurringScenarioBuildError::ExplicitHook { selection, issue };
                    if caller_confirmed != Truth::True {
                        return Err(error(ExplicitHookRowBuildError::Unconfirmed(
                            caller_confirmed,
                        )));
                    }
                    // Reject both the existing periodic classifier and explicit
                    // scheduling markers in other hook names (e.g. army leader daily).
                    // This is conservative syntax filtering, not automatic dispatch.
                    if !matches!(classify(&hook.source().name), Ok(None))
                        || hook.source().name.split('_').any(|part| {
                            matches!(
                                part,
                                "startup" | "daily" | "weekly" | "monthly" | "yearly" | "pulse"
                            )
                        })
                    {
                        return Err(error(ExplicitHookRowBuildError::Periodic));
                    }
                    if !root_bound_scope_syntax(&current) {
                        return Err(error(ExplicitHookRowBuildError::InvalidScope {
                            root: false,
                        }));
                    }
                    if !root_bound_scope_syntax(&root) {
                        return Err(error(ExplicitHookRowBuildError::InvalidScope {
                            root: true,
                        }));
                    }
                    let (entries, bytes) = bounded_hook_ast(hook.effect_entries())
                        .ok_or_else(|| error(ExplicitHookRowBuildError::Bounds))?;
                    let bytes = bytes
                        .saturating_add(hook.source().path.as_os_str().len())
                        .saturating_add(hook.source().name.len());
                    if bytes > MAX_ROOT_BOUND_ROW_BYTES {
                        return Err(error(ExplicitHookRowBuildError::Bounds));
                    }
                    root_bound_entries = root_bound_entries.saturating_add(entries);
                    root_bound_bytes = root_bound_bytes.saturating_add(bytes);
                    if root_bound_entries > MAX_ROOT_BOUND_TOTAL_ENTRIES
                        || root_bound_bytes > MAX_ROOT_BOUND_TOTAL_BYTES
                    {
                        return Err(error(ExplicitHookRowBuildError::Bounds));
                    }
                    hook_rows.insert(
                        (at, selection),
                        RecurringHookRow {
                            current,
                            root,
                            hook,
                            prepared: None,
                        },
                    );
                    1
                }
            };
            total = total
                .checked_add(count)
                .filter(|&n| n <= MAX_RECURRING_SCENARIO_OCCURRENCES)
                .ok_or(RecurringScenarioBuildError::TooManyOccurrences)?;
        }
        let runner = match calendar {
            Some(calendar) => {
                PulseRunner::new_with_calendar(world, pulses, pulse_selections, calendar)
            }
            None => PulseRunner::new(world, pulses, pulse_selections),
        }
        .map_err(RecurringScenarioBuildError::Plan)?;
        Ok(Self {
            runner,
            events,
            event_rows,
            root_rows,
            hook_rows,
            hook_script_usage: None,
            pulse_ordinals,
            total,
            completed: 0,
            failure: None,
        })
    }
    pub fn with_literal_scope_blocks(mut self) -> Self {
        self.runner = self.runner.with_literal_scope_blocks();
        self
    }
    pub fn prepare_scripted_effects(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.runner
            .prepare_scripted_effects(scripted, mapping, limits)
    }
    pub fn prepare_scripted_effects_and_triggers(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ScriptedPulsePrepareError> {
        self.runner.prepare_scripted_effects_and_triggers(
            scripted,
            mapping,
            triggers,
            trigger_mapping,
            limits,
        )
    }
    fn full_draw_error(&self, error: IntegerDrawPrepareError) -> IntegerDrawPrepareError {
        let full = |ordinal: usize| self.pulse_ordinals.get(ordinal).copied().unwrap_or(ordinal);
        use IntegerDrawPrepareError::*;
        match error {
            MissingSelection { selection } => MissingSelection {
                selection: full(selection),
            },
            WitnessMismatch { selection, due } => WitnessMismatch {
                selection: full(selection),
                due,
            },
            OutsideSchedule { selection, due } => OutsideSchedule {
                selection: full(selection),
                due,
            },
            DuplicateOccurrence { selection, due } => DuplicateOccurrence {
                selection: full(selection),
                due,
            },
            InvalidDraw {
                selection,
                due,
                source,
                error,
            } => InvalidDraw {
                selection: full(selection),
                due,
                source,
                error,
            },
            error => error,
        }
    }
    fn remap_draws(
        &self,
        draws: &mut [PulseIntegerDrawSelection],
    ) -> Result<(), IntegerDrawPrepareError> {
        for witness in draws {
            let selection = witness.selection;
            witness.selection = self
                .pulse_ordinals
                .binary_search(&selection)
                .map_err(|_| IntegerDrawPrepareError::MissingSelection { selection })?;
        }
        Ok(())
    }
    /// Draw witness selection ordinals refer to the full recurring scenario
    /// caller list. Event rows are not eligible pulse draw sources.
    pub fn prepare_integer_draws(
        &mut self,
        mut selections: Vec<PulseIntegerDrawSelection>,
    ) -> Result<(), IntegerDrawPrepareError> {
        self.remap_draws(&mut selections)?;
        self.runner
            .prepare_integer_draws(selections)
            .map_err(|e| self.full_draw_error(e))
    }
    /// Both scripted and draw ordinals refer to the full recurring caller list.
    pub fn prepare_partitioned_scripted_and_draws(
        &mut self,
        mut scripted_selections: Vec<usize>,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
        mut draws: Vec<PulseIntegerDrawSelection>,
    ) -> Result<(), PartitionedPulsePrepareError> {
        use PartitionedPulsePrepareError::*;
        for selection in &mut scripted_selections {
            *selection = self.pulse_ordinals.binary_search(selection).map_err(|_| {
                MissingScriptedSelection {
                    selection: *selection,
                }
            })?;
        }
        self.remap_draws(&mut draws).map_err(Draw)?;
        self.runner
            .prepare_partitioned_scripted_and_draws(
                scripted_selections,
                scripted,
                mapping,
                triggers,
                trigger_mapping,
                limits,
                draws,
            )
            .map_err(|error| {
                let full =
                    |ordinal: usize| self.pulse_ordinals.get(ordinal).copied().unwrap_or(ordinal);
                match error {
                    MissingScriptedSelection { selection } => MissingScriptedSelection {
                        selection: full(selection),
                    },
                    DuplicateScriptedSelection { selection } => DuplicateScriptedSelection {
                        selection: full(selection),
                    },
                    Overlap {
                        scripted_selection,
                        draw_selection,
                    } => Overlap {
                        scripted_selection: full(scripted_selection),
                        draw_selection: full(draw_selection),
                    },
                    Draw(e) => Draw(self.full_draw_error(e)),
                    e => e,
                }
            })
    }
    pub fn pending_integer_draw_occurrences(&self) -> usize {
        self.runner.pending_integer_draw_occurrences()
    }
    pub fn committed_integer_draws(
        &self,
        selection: usize,
        due: GameHour,
    ) -> Option<&[ExplicitIntegerVariableDraw]> {
        let ordinal = self.pulse_ordinals.binary_search(&selection).ok()?;
        self.runner.committed_integer_draws(ordinal, due)
    }
    pub fn scripted_effect_usage(&self) -> Option<ExpansionUsage> {
        self.runner.scripted_effect_usage()
    }
    pub fn world(&self) -> &RuntimeWorld {
        self.runner.world()
    }
    pub fn into_world(self) -> RuntimeWorld {
        self.runner.into_world()
    }
    pub fn now(&self) -> GameHour {
        self.runner.now()
    }
    pub fn total_occurrences(&self) -> u64 {
        self.total
    }
    pub fn completed_occurrences(&self) -> u64 {
        self.completed
    }
    pub fn pending_pulse_series(&self) -> usize {
        self.runner.pending_series()
    }
    pub fn pending_events(&self) -> usize {
        self.event_rows.len()
    }
    /// Explicitly prepare script bindings for only the selected nonperiodic hook
    /// rows, separately from pulse preparation. All expansion and predicate
    /// budgets are aggregated across these immutable row caches.
    pub fn prepare_explicit_hook_scripts(
        &mut self,
        scripted: &ScriptedEffectCatalog,
        mapping: &BTreeMap<String, PathBuf>,
        triggers: &ScriptedTriggerCatalog,
        trigger_mapping: &BTreeMap<String, PathBuf>,
        limits: ExpansionLimits,
    ) -> Result<(), ExplicitHookPrepareError> {
        use ExplicitHookPrepareError::*;
        if self.runner.started || self.failure.is_some() {
            return Err(AlreadyStarted);
        }
        if self.hook_script_usage.is_some() {
            return Err(AlreadyPrepared);
        }
        if self.hook_rows.is_empty() {
            return Err(Empty);
        }
        let mut usage = ExpansionUsage::default();
        let mut prepared = BTreeMap::new();
        for (&(at, selection), row) in &self.hook_rows {
            let source = row.hook.source();
            let remaining = if prepared.is_empty() {
                limits
            } else {
                ExpansionLimits {
                    max_calls: limits.max_calls.saturating_sub(usage.calls).max(1),
                    max_entries: limits.max_entries.saturating_sub(usage.entries).max(1),
                    max_text_bytes: limits
                        .max_text_bytes
                        .saturating_sub(usage.text_bytes)
                        .max(1),
                    ..limits
                }
            };
            let expanded = scripted
                .expand_with_diagnostics(row.hook.effect_entries(), mapping, remaining)
                .map_err(|failure| Expansion {
                    selection,
                    source: source.clone(),
                    failure: Box::new(failure),
                })?;
            let combined = triggers
                .expand_effect_limits(expanded, trigger_mapping, remaining)
                .map_err(|failure| PredicateExpansion {
                    selection,
                    source: source.clone(),
                    failure: Box::new(failure),
                })?;
            let used = combined.usage;
            let next = ExpansionUsage {
                calls: usage.calls.saturating_add(used.calls),
                entries: usage.entries.saturating_add(used.entries),
                text_bytes: usage.text_bytes.saturating_add(used.text_bytes),
                max_call_depth: usage.max_call_depth.max(used.max_call_depth),
                max_ast_depth: usage.max_ast_depth.max(used.max_ast_depth),
            };
            let exceeded = if next.calls > limits.max_calls {
                Some(ExpansionLimit::Calls)
            } else if next.entries > limits.max_entries {
                Some(ExpansionLimit::Entries)
            } else if next.text_bytes > limits.max_text_bytes {
                Some(ExpansionLimit::TextBytes)
            } else {
                None
            };
            if let Some(limit) = exceeded {
                return Err(AggregateLimit {
                    selection,
                    source: source.clone(),
                    limit,
                });
            }
            usage = next;
            prepared.insert(
                (at, selection),
                PreparedScriptedBlock {
                    expanded: combined.expanded,
                    predicates: Some(combined.predicates),
                },
            );
        }
        for (key, block) in prepared {
            self.hook_rows
                .get_mut(&key)
                .expect("validated hook row")
                .prepared = Some(block);
        }
        self.hook_script_usage = Some(usage);
        Ok(())
    }
    pub fn explicit_hook_script_usage(&self) -> Option<ExpansionUsage> {
        self.hook_script_usage
    }
    pub fn pending_explicit_hooks(&self) -> usize {
        self.hook_rows.len()
    }
    pub fn pending_root_bound_rows(&self) -> usize {
        self.root_rows.len()
    }
    pub fn failure(&self) -> Option<&RecurringScenarioFailure> {
        self.failure.as_ref()
    }
    /// A sticky failure prevents dispatch, even if unprocessed rows remain.
    pub fn next_due_at(&self) -> Option<GameHour> {
        self.next_row().map(|(at, _, _)| at)
    }
    fn next_row(&self) -> Option<(GameHour, usize, RecurringRowKind)> {
        let pulse = self
            .runner
            .plan
            .pending
            .first_key_value()
            .map(|(&(at, ordinal), _)| (at, self.pulse_ordinals[ordinal], RecurringRowKind::Pulse));
        let event = self
            .event_rows
            .first_key_value()
            .map(|(&(at, selection), _)| (at, selection, RecurringRowKind::Event));
        let root = self
            .root_rows
            .first_key_value()
            .map(|(&(at, selection), _)| (at, selection, RecurringRowKind::Root));
        let hook = self
            .hook_rows
            .first_key_value()
            .map(|(&(at, selection), _)| (at, selection, RecurringRowKind::Hook));
        [pulse, event, root, hook]
            .into_iter()
            .flatten()
            .min_by_key(|(at, selection, _)| (*at, *selection))
    }
    pub fn advance_budgeted(
        &mut self,
        max_occurrences: usize,
    ) -> Result<RecurringScenarioAdvance, RecurringScenarioRunError> {
        if let Some(failure) = &self.failure {
            return Err(RecurringScenarioRunError::Halted {
                failure: failure.clone(),
                receipts: Vec::new(),
            });
        }
        if max_occurrences == 0 {
            return Err(RecurringScenarioRunError::ZeroBudget);
        }
        let mut receipts = Vec::new();
        while receipts.len() < max_occurrences {
            let Some((at, selection, kind)) = self.next_row() else {
                break;
            };
            let outcome = match kind {
                RecurringRowKind::Pulse => match self.runner.advance_budgeted(at, 1) {
                    Ok(mut batch) if batch.receipts.len() == 1 => {
                        Ok(RecurringScenarioReceipt::Pulse {
                            selection,
                            receipt: batch.receipts.pop().unwrap(),
                        })
                    }
                    Err(PulseRunError::Halted { failure, .. }) => {
                        Err(ScenarioIssue::Pulse(failure))
                    }
                    _ => Err(ScenarioIssue::UnexpectedPulsePlan),
                },
                RecurringRowKind::Event => {
                    // The merged head proves no earlier pending pulse can be
                    // skipped. A same-hour pulse may follow this explicit event.
                    let row = &self.event_rows[&(at, selection)];
                    let result = self
                        .runner
                        .project_explicit_event_at(
                            self.events,
                            at,
                            row.request.clone(),
                            &row.progress,
                        )
                        .map(|receipt| RecurringScenarioReceipt::Event { selection, receipt })
                        .map_err(ScenarioIssue::Event);
                    if result.is_ok() {
                        self.event_rows.remove(&(at, selection));
                    }
                    result
                }
                RecurringRowKind::Root => {
                    let result = project_root_bound_row(
                        &mut self.runner,
                        at,
                        &self.root_rows[&(at, selection)],
                    )
                    .map(|receipts| {
                        RecurringScenarioReceipt::RootBoundLiteral {
                            selection,
                            receipts,
                        }
                    });
                    if result.is_ok() {
                        self.root_rows.remove(&(at, selection));
                    }
                    result
                }
                RecurringRowKind::Hook => {
                    let row = &self.hook_rows[&(at, selection)];
                    let result =
                        project_explicit_hook_row(&mut self.runner, at, row).map(|receipt| {
                            RecurringScenarioReceipt::ExplicitHook {
                                selection,
                                source: row.hook.source().clone(),
                                receipt,
                            }
                        });
                    if result.is_ok() {
                        self.hook_rows.remove(&(at, selection));
                    }
                    result
                }
            };
            match outcome {
                Ok(receipt) => {
                    receipts.push(receipt);
                    self.completed += 1;
                }
                Err(issue) => {
                    let failure = RecurringScenarioFailure {
                        selection,
                        at,
                        issue,
                    };
                    self.failure = Some(failure.clone());
                    return Err(RecurringScenarioRunError::Halted { failure, receipts });
                }
            }
        }
        Ok(RecurringScenarioAdvance {
            receipts,
            complete: self.completed == self.total,
        })
    }
}
