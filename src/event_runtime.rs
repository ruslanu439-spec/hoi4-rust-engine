//! Explicit projection of indexed, triggered-only events into in-memory facts.
//!
//! Indexing a call is not evidence that its parent script took that branch.
//! The caller supplies that observation and the documented active scope.
//! This bridge has no autonomous event generation, RNG, UI, or MTTH.
use crate::{
    effects::{self, ExecutionReport, HaltReason, RuntimeFacts},
    events::{Catalog, EventDefinition, EventKind, SourceRef},
    focus_rules::FocusProgress,
    runtime::RuntimeWorld,
    scheduler::{
        CheckpointError, DateLabel, DelaySpec, EventQueue, GameHour, QueueCheckpoint, QueuedEvent,
        RandomDraws, TimingError,
    },
    script::{Entry, Value},
    triggers::{GlobalFlagView, Scope, TriggerFacts, Truth, evaluate_with_runtime_flag_view},
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventScope {
    Country(String),
    /// Only a literal, matching invocation trigger_for is accepted. No
    /// ownership/controller, FROM, PREV or ROOT routing is inferred.
    State {
        id: u32,
        recipient: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    MissingCall,
    MissingEvent,
    AmbiguousEvent,
    InvalidDefinition,
    ScopeMismatch,
    MissingScope,
    UnverifiedCall,
    UnverifiedRouting,
    UnverifiedDefinition,
    Timing(TimingError),
    CallerNotVerified(Truth),
    EventGate(Truth),
    NoPendingChoice,
    ChoicePending,
    InvalidOption,
    OptionGate(Truth),
    EffectsPending,
}

/// One caller-observed, exact indexed invocation, with an explicit zero-based
/// option (None is valid only for a verified optionless event).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitEventOccurrence {
    pub call_index: usize,
    pub scope: EventScope,
    pub scheduled_at: GameHour,
    pub caller_reached: Truth,
    pub draws: Option<RandomDraws>,
    pub option: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventProjectionReceipt {
    pub call_index: usize,
    pub call_source: SourceRef,
    pub event_id: String,
    pub event_source: SourceRef,
    pub scope: EventScope,
    pub due: GameHour,
    pub option: Option<usize>,
    pub applied: usize,
    pub selected_branches: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventProjectionError {
    Issue(Issue),
    WrongDue {
        due: GameHour,
        now: GameHour,
    },
    Calendar(TimingError),
    PulseHalted,
    ConflictingDateObservation,
    /// Path is relative to the phase effect list (metadata excluded, as in
    /// the existing EventRuntime report). None of this projection committed.
    Halt {
        phase: Phase,
        reason: HaltReason,
        path: Vec<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallInfo {
    pub call_index: usize,
    pub event_id: String,
    pub delay_hours: u64,
    pub option_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub due: GameHour,
    pub sequence: u64,
    pub call_index: usize,
    pub event_id: String,
    pub scope: EventScope,
}

/// Queue-only in-memory checkpoint. Borrows exact catalog source witnesses;
/// this is not an original save encoding or a snapshot of RuntimeWorld.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCheckpoint<'a> {
    pub next_sequence: u64,
    pub events: Vec<CheckpointInvocation<'a>>,
}

/// A caller-observed invocation and its already resolved scheduling inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointInvocation<'a> {
    pub invocation: Invocation,
    pub scheduled_at: GameHour,
    pub draws: Option<RandomDraws>,
    call_witness: SourceWitness<'a>,
    event_witness: SourceWitness<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceWitness<'a> {
    path: &'a std::path::Path,
    entry_path: &'a [usize],
    entry: &'a Entry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeCheckpointError {
    /// Pending gates, choices and effect prefixes cannot be checkpointed.
    ActiveInvocation,
    InvalidInvocation {
        sequence: u64,
        issue: Issue,
    },
    CatalogMismatch {
        sequence: u64,
    },
    TimingMismatch {
        sequence: u64,
    },
    Queue(CheckpointError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Immediate,
    Option(usize),
}

#[derive(Debug)]
pub struct PendingEffects<'a> {
    pub phase: Phase,
    pub reason: HaltReason,
    pub path: Vec<usize>,
    /// Unexecuted audit views, never safe to pass back verbatim to execute.
    pub pending: &'a [Entry],
    pub continuations: Vec<&'a [Entry]>,
}

#[derive(Debug)]
pub enum Step<'a> {
    /// No effects ran; a newly supplied gate observation may unblock it.
    Blocked {
        invocation: Invocation,
        issue: Issue,
    },
    AwaitingOption {
        invocation: Invocation,
        option_count: usize,
        immediate: ExecutionReport<'a>,
    },
    /// A supported prefix may already have mutated the world. The remainder
    /// stays pending; this API will never replay or silently skip the halt.
    Halted {
        invocation: Invocation,
        phase: Phase,
        report: ExecutionReport<'a>,
    },
    Complete {
        invocation: Invocation,
        phase: Phase,
        report: ExecutionReport<'a>,
    },
}

#[derive(Debug, Clone)]
struct OptionPlan<'a> {
    trigger: &'a [Entry],
    effects: &'a [Entry],
}
#[derive(Debug, Clone)]
struct Plan<'a> {
    immediate: &'a [Entry],
    options: Vec<OptionPlan<'a>>,
}
#[derive(Debug, Clone)]
struct Payload<'a> {
    info: CallInfo,
    scope: EventScope,
    plan: Plan<'a>,
    scheduled_at: GameHour,
    draws: Option<RandomDraws>,
}
#[derive(Debug)]
enum Stage<'a> {
    Gate,
    Choice,
    Halt(PendingEffects<'a>),
}
#[derive(Debug)]
struct Active<'a> {
    invocation: Invocation,
    plan: Plan<'a>,
    stage: Stage<'a>,
}

/// FIFO for equal due hours. Drive using the same evolving RuntimeWorld and
/// progress observations for the active country, not fresh or unrelated facts.
#[derive(Debug)]
pub struct EventRuntime<'a> {
    catalog: &'a Catalog,
    queue: EventQueue<Payload<'a>>,
    active: Option<Active<'a>>,
}

impl<'a> EventRuntime<'a> {
    pub fn new(catalog: &'a Catalog) -> Self {
        Self {
            catalog,
            queue: EventQueue::new(),
            active: None,
        }
    }

    /// Capture pending queue records only; any active invocation must first
    /// complete or be explicitly abandoned. No effects run during capture.
    pub fn checkpoint(&self) -> Result<RuntimeCheckpoint<'a>, RuntimeCheckpointError> {
        if self.active.is_some() {
            return Err(RuntimeCheckpointError::ActiveInvocation);
        }
        let queued = self.queue.checkpoint();
        let mut events = Vec::with_capacity(queued.events.len());
        for QueuedEvent {
            due,
            sequence,
            payload,
        } in queued.events
        {
            let Payload {
                info,
                scope,
                scheduled_at,
                draws,
                ..
            } = payload;
            let (call_witness, event_witness) = self
                .witnesses(info.call_index, &info.event_id)
                .map_err(|issue| RuntimeCheckpointError::InvalidInvocation { sequence, issue })?;
            events.push(CheckpointInvocation {
                invocation: Invocation {
                    due,
                    sequence,
                    call_index: info.call_index,
                    event_id: info.event_id,
                    scope,
                },
                scheduled_at,
                draws,
                call_witness,
                event_witness,
            });
        }
        Ok(RuntimeCheckpoint {
            next_sequence: queued.next_sequence,
            events,
        })
    }

    /// Restore against the same or identically indexed call/definition ASTs.
    /// Revalidate routing and timing without running effects or asserting that
    /// a new caller has been reached. Caller must keep the corresponding world
    /// and external observations; this reconstructs only pending queue state.
    /// Input record order is not trusted; FIFO sequence is validated globally.
    pub fn from_checkpoint(
        catalog: &'a Catalog,
        checkpoint: &RuntimeCheckpoint<'_>,
    ) -> Result<Self, RuntimeCheckpointError> {
        let mut runtime = Self::new(catalog);
        let mut events = Vec::with_capacity(checkpoint.events.len());
        for saved in &checkpoint.events {
            let invocation = &saved.invocation;
            let sequence = invocation.sequence;
            let invalid = |issue| RuntimeCheckpointError::InvalidInvocation { sequence, issue };
            let (info, plan) = runtime
                .prepare(invocation.call_index, &invocation.scope, saved.draws)
                .map_err(invalid)?;
            if info.event_id != invocation.event_id {
                return Err(RuntimeCheckpointError::CatalogMismatch { sequence });
            }
            let (call, event) = runtime
                .witnesses(invocation.call_index, &info.event_id)
                .map_err(invalid)?;
            if call != saved.call_witness || event != saved.event_witness {
                return Err(RuntimeCheckpointError::CatalogMismatch { sequence });
            }
            if saved
                .scheduled_at
                .checked_add(info.delay_hours)
                .map_err(|e| invalid(Issue::Timing(e)))?
                != invocation.due
            {
                return Err(RuntimeCheckpointError::TimingMismatch { sequence });
            }
            events.push(QueuedEvent {
                due: invocation.due,
                sequence,
                payload: Payload {
                    info,
                    scope: invocation.scope.clone(),
                    plan,
                    scheduled_at: saved.scheduled_at,
                    draws: saved.draws,
                },
            });
        }
        runtime.queue = EventQueue::from_checkpoint(QueueCheckpoint {
            next_sequence: checkpoint.next_sequence,
            events,
        })
        .map_err(RuntimeCheckpointError::Queue)?;
        Ok(runtime)
    }

    fn witnesses(
        &self,
        call_index: usize,
        id: &str,
    ) -> Result<(SourceWitness<'a>, SourceWitness<'a>), Issue> {
        let call = self
            .catalog
            .event_calls
            .get(call_index)
            .ok_or(Issue::MissingCall)?;
        let event = definition(self.catalog, id)?;
        Ok((
            source_witness(self.catalog, &call.source).ok_or(Issue::UnverifiedCall)?,
            source_witness(self.catalog, &event.source).ok_or(Issue::InvalidDefinition)?,
        ))
    }

    /// Inspect definition/kind/call/route/timing without scheduling or acting.
    /// Returned info does not establish that the call has been reached.
    pub fn inspect_call(&self, call_index: usize, scope: &EventScope) -> Result<CallInfo, Issue> {
        self.prepare(call_index, scope, None).map(|(info, _)| info)
    }

    /// Inspect a call with explicit external random timing components. No RNG
    /// or distribution is inferred. The scalar random alias is supported;
    /// child-effect random blocks remain unsupported.
    pub fn inspect_call_with_draws(
        &self,
        call_index: usize,
        scope: &EventScope,
        draws: RandomDraws,
    ) -> Result<CallInfo, Issue> {
        self.prepare(call_index, scope, Some(draws))
            .map(|(info, _)| info)
    }

    /// Inspect only the declared event trigger, without asserting caller
    /// eligibility, automatic firing, target validity beyond this scope, etc.
    /// For country checks, progress must describe this same country.
    pub fn check_trigger(
        &self,
        id: &str,
        scope: &EventScope,
        world: &RuntimeWorld,
        progress: &FocusProgress,
    ) -> Result<Truth, Issue> {
        let event = definition(self.catalog, id)?;
        validate_scope(event.kind, scope)?;
        let facts = runtime_facts(world, scope)?;
        let body = self
            .catalog
            .body(&event.source)
            .ok_or(Issue::InvalidDefinition)?;
        Ok(event_gate(
            body,
            facts,
            GlobalFlagView {
                base: Some(&world.global_flags),
                staged: None,
            },
            progress,
        ))
    }

    /// Schedule the exact indexed call, not a free-standing event ID. The
    /// affirmative observation refers to the source effect having been reached
    /// with all enclosing guards satisfied and the supplied scope active.
    pub fn enqueue_verified(
        &mut self,
        now: GameHour,
        call_index: usize,
        scope: EventScope,
        caller_reached: Truth,
    ) -> Result<Invocation, Issue> {
        self.enqueue(now, call_index, scope, caller_reached, None)
    }

    /// Schedule once from caller-observed random timing, using the same
    /// routing, definition, gate, and chronological checks as deterministic calls.
    pub fn enqueue_verified_with_draws(
        &mut self,
        now: GameHour,
        call_index: usize,
        scope: EventScope,
        caller_reached: Truth,
        draws: RandomDraws,
    ) -> Result<Invocation, Issue> {
        self.enqueue(now, call_index, scope, caller_reached, Some(draws))
    }

    fn enqueue(
        &mut self,
        now: GameHour,
        call_index: usize,
        scope: EventScope,
        caller_reached: Truth,
        draws: Option<RandomDraws>,
    ) -> Result<Invocation, Issue> {
        if caller_reached != Truth::True {
            return Err(Issue::CallerNotVerified(caller_reached));
        }
        let (info, plan) = self.prepare(call_index, &scope, draws)?;
        let due = now.checked_add(info.delay_hours).map_err(Issue::Timing)?;
        let mut invocation = Invocation {
            due,
            sequence: 0,
            call_index,
            event_id: info.event_id.clone(),
            scope: scope.clone(),
        };
        invocation.sequence = self
            .queue
            .enqueue_at(
                due,
                Payload {
                    info,
                    scope,
                    plan,
                    scheduled_at: now,
                    draws,
                },
            )
            .map_err(Issue::Timing)?;
        Ok(invocation)
    }

    /// Returns the active (possibly blocked) invocation, ahead of the queue.
    pub fn pending(&self) -> Option<&Invocation> {
        self.active.as_ref().map(|a| &a.invocation)
    }

    pub fn next_due_at(&self) -> Option<GameHour> {
        self.pending()
            .map(|p| p.due)
            .or_else(|| self.queue.next_due_at())
    }

    pub fn pending_effects(&self) -> Option<&PendingEffects<'a>> {
        match &self.active.as_ref()?.stage {
            Stage::Halt(halt) => Some(halt),
            _ => None,
        }
    }

    /// Explicitly discard the active invocation. This does not roll back an
    /// already executed prefix; the rest of the queue is untouched.
    pub fn abandon_pending(&mut self) -> Option<Invocation> {
        self.active.take().map(|a| a.invocation)
    }

    /// Process at most one due invocation. A blocked trigger can be queried
    /// and re-evaluated. A pending choice/halt never dequeues a later event.
    pub fn run_due(
        &mut self,
        now: GameHour,
        world: &mut RuntimeWorld,
        progress: &FocusProgress,
    ) -> Result<Option<Step<'a>>, Issue> {
        if self.active.is_none() {
            let Some(queued) = self.queue.pop_due(now) else {
                return Ok(None);
            };
            let Payload {
                info, scope, plan, ..
            } = queued.payload;
            self.active = Some(Active {
                invocation: Invocation {
                    due: queued.due,
                    sequence: queued.sequence,
                    call_index: info.call_index,
                    event_id: info.event_id,
                    scope,
                },
                stage: Stage::Gate,
                plan,
            });
        }
        let active = self.active.as_ref().expect("active event");
        match active.stage {
            Stage::Choice => return Err(Issue::ChoicePending),
            Stage::Halt(_) => return Err(Issue::EffectsPending),
            Stage::Gate if active.invocation.due > now => return Ok(None),
            Stage::Gate => {}
        }

        let invocation = active.invocation.clone();
        let failure =
            match self.check_trigger(&invocation.event_id, &invocation.scope, world, progress) {
                Ok(Truth::True) => None,
                Ok(truth) => Some(Issue::EventGate(truth)),
                Err(issue) => Some(issue),
            };
        if let Some(issue) = failure {
            return Ok(Some(Step::Blocked { invocation, issue }));
        }

        let (facts, global_flags) = runtime_facts_mut(world, &invocation.scope)?;
        let mut active = self.active.take().expect("active event");
        let mut staged_globals = BTreeMap::new();
        let immediate = effects::execute_with_global_flag_draft(
            active.plan.immediate,
            facts,
            global_flags,
            &mut staged_globals,
        );
        // Event execution retains the already-applied prefix, even on Halt.
        global_flags.extend(staged_globals);
        if let Some(halt) = saved_halt(Phase::Immediate, &immediate) {
            active.stage = Stage::Halt(halt);
            self.active = Some(active);
            return Ok(Some(Step::Halted {
                invocation,
                phase: Phase::Immediate,
                report: immediate,
            }));
        }
        let option_count = active.plan.options.len();
        if option_count == 0 {
            Ok(Some(Step::Complete {
                invocation,
                phase: Phase::Immediate,
                report: immediate,
            }))
        } else {
            active.stage = Stage::Choice;
            self.active = Some(active);
            Ok(Some(Step::AwaitingOption {
                invocation,
                option_count,
                immediate,
            }))
        }
    }

    /// Inspect a zero-based option against current, post-immediate facts.
    /// Unsupported predicates remain unknown rather than being bypassed.
    pub fn check_option(&self, ordinal: usize, world: &RuntimeWorld) -> Result<Truth, Issue> {
        self.check_option_with_progress(ordinal, world, &FocusProgress::default())
    }

    /// Like the event trigger, option predicates can use explicit focus
    /// observations from the active country. Conflicting observations remain
    /// unknown; querying never writes a focus observation into the world.
    pub fn check_option_with_progress(
        &self,
        ordinal: usize,
        world: &RuntimeWorld,
        progress: &FocusProgress,
    ) -> Result<Truth, Issue> {
        let active = self.choice()?;
        let option = active
            .plan
            .options
            .get(ordinal)
            .ok_or(Issue::InvalidOption)?;
        let facts = runtime_facts(world, &active.invocation.scope)?;
        Ok(focus_gate(
            option.trigger,
            facts,
            &world.global_flags,
            progress,
        ))
    }

    /// Interpret only one explicit option. False or unknown leaves the event
    /// awaiting a choice without executing an option or repeating immediate.
    pub fn choose_option(
        &mut self,
        ordinal: usize,
        world: &mut RuntimeWorld,
    ) -> Result<Step<'a>, Issue> {
        self.choose_option_with_progress(ordinal, world, &FocusProgress::default())
    }

    /// Evaluate the option gate with explicit focus observations. Effects
    /// themselves still consult the actual RuntimeFacts; this API never
    /// persists observations or invents unsupported conditional effects.
    pub fn choose_option_with_progress(
        &mut self,
        ordinal: usize,
        world: &mut RuntimeWorld,
        progress: &FocusProgress,
    ) -> Result<Step<'a>, Issue> {
        let gate = self.check_option_with_progress(ordinal, world, progress)?;
        if gate != Truth::True {
            return Err(Issue::OptionGate(gate));
        }
        let mut active = self.active.take().expect("active choice");
        let invocation = active.invocation.clone();
        let phase = Phase::Option(ordinal);
        let (facts, global_flags) = runtime_facts_mut(world, &invocation.scope)?;
        let mut staged_globals = BTreeMap::new();
        let report = effects::execute_with_global_flag_draft(
            active.plan.options[ordinal].effects,
            facts,
            global_flags,
            &mut staged_globals,
        );
        global_flags.extend(staged_globals);
        if let Some(halt) = saved_halt(phase, &report) {
            active.stage = Stage::Halt(halt);
            self.active = Some(active);
            Ok(Step::Halted {
                invocation,
                phase,
                report,
            })
        } else {
            Ok(Step::Complete {
                invocation,
                phase,
                report,
            })
        }
    }

    fn choice(&self) -> Result<&Active<'a>, Issue> {
        match self.active.as_ref() {
            Some(active) if matches!(active.stage, Stage::Choice) => Ok(active),
            Some(active) if matches!(active.stage, Stage::Halt(_)) => Err(Issue::EffectsPending),
            _ => Err(Issue::NoPendingChoice),
        }
    }

    fn prepare(
        &self,
        call_index: usize,
        scope: &EventScope,
        draws: Option<RandomDraws>,
    ) -> Result<(CallInfo, Plan<'a>), Issue> {
        let call = self
            .catalog
            .event_calls
            .get(call_index)
            .ok_or(Issue::MissingCall)?;
        let id = call
            .target
            .as_deref()
            .filter(|id| literal_id(id))
            .ok_or(Issue::UnverifiedCall)?;
        let definition = definition(self.catalog, id)?;
        if definition.kind != call.kind {
            return Err(Issue::ScopeMismatch);
        }
        validate_scope(call.kind, scope)?;
        let Some(Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        }) = self.catalog.entry(&call.source)
        else {
            return Err(Issue::UnverifiedCall);
        };
        if key != call.kind.as_key() || op != "=" {
            return Err(Issue::UnverifiedCall);
        }
        validate_call_block(body, id, scope, draws.is_some())?;
        let delay_hours = DelaySpec::from_call(self.catalog, call)
            .resolve(draws)
            .map_err(Issue::Timing)?;
        let plan = plan(self.catalog, definition)?;
        let info = CallInfo {
            call_index,
            event_id: id.to_owned(),
            delay_hours,
            option_count: plan.options.len(),
        };
        Ok((info, plan))
    }
}

/// Project precisely one already observed call at the supplied due hour.
/// No queue is created or consumed and no other occurrence is dispatched.
/// Only the active scope and global writes are staged; any failure discards
/// both phases. Existing queue-driven EventRuntime keeps its prefix semantics.
pub(crate) fn project_explicit_occurrence(
    catalog: &Catalog,
    world: &mut RuntimeWorld,
    now: GameHour,
    date: Option<DateLabel>,
    request: ExplicitEventOccurrence,
    progress: &FocusProgress,
) -> Result<EventProjectionReceipt, EventProjectionError> {
    let issue = EventProjectionError::Issue;
    if request.caller_reached != Truth::True {
        return Err(issue(Issue::CallerNotVerified(request.caller_reached)));
    }
    let runtime = EventRuntime::new(catalog);
    let (info, plan) = runtime
        .prepare(request.call_index, &request.scope, request.draws)
        .map_err(issue)?;
    let due = request
        .scheduled_at
        .checked_add(info.delay_hours)
        .map_err(|e| issue(Issue::Timing(e)))?;
    if due != now {
        return Err(EventProjectionError::WrongDue { due, now });
    }
    let option = match request.option {
        Some(ordinal) => Some(
            plan.options
                .get(ordinal)
                .ok_or(issue(Issue::InvalidOption))?,
        ),
        None if plan.options.is_empty() => None,
        None => return Err(issue(Issue::InvalidOption)),
    };
    let definition = definition(catalog, &info.event_id).map_err(issue)?;
    let body = catalog
        .body(&definition.source)
        .ok_or(issue(Issue::InvalidDefinition))?;
    let mut draft = runtime_facts(world, &request.scope).map_err(issue)?.clone();
    if let EventScope::State { id, .. } = &request.scope {
        if draft.triggers.state.id != Some(*id) {
            return Err(issue(Issue::ScopeMismatch));
        }
    }
    if let Some(date) = date {
        if draft.triggers.observed_date.is_some() {
            return Err(EventProjectionError::ConflictingDateObservation);
        }
        draft.triggers.observed_date = Some(date);
    }
    let globals = &world.global_flags;
    let mut staged = BTreeMap::new();
    let gate = event_gate(
        body,
        &draft,
        GlobalFlagView {
            base: Some(globals),
            staged: None,
        },
        progress,
    );
    if gate != Truth::True {
        return Err(issue(Issue::EventGate(gate)));
    }
    let immediate =
        effects::execute_with_global_flag_draft(plan.immediate, &mut draft, globals, &mut staged);
    if let Some(halt) = immediate.halt {
        return Err(EventProjectionError::Halt {
            phase: Phase::Immediate,
            reason: halt.reason,
            path: halt.path,
        });
    }
    let mut applied = immediate.applied;
    let mut selected_branches = immediate.selected_branches;
    if let (Some(ordinal), Some(option)) = (request.option, option) {
        let gate = focus_gate_with_view(
            option.trigger,
            &draft,
            GlobalFlagView {
                base: Some(globals),
                staged: Some(&staged),
            },
            progress,
        );
        if gate != Truth::True {
            return Err(issue(Issue::OptionGate(gate)));
        }
        let report = effects::execute_with_global_flag_draft(
            option.effects,
            &mut draft,
            globals,
            &mut staged,
        );
        if let Some(halt) = report.halt {
            return Err(EventProjectionError::Halt {
                phase: Phase::Option(ordinal),
                reason: halt.reason,
                path: halt.path,
            });
        }
        applied += report.applied;
        selected_branches += report.selected_branches;
    }
    if date.is_some() {
        draft.triggers.observed_date = None;
    }
    let (facts, globals) = runtime_facts_mut(world, &request.scope).map_err(issue)?;
    *facts = draft;
    globals.extend(staged);
    Ok(EventProjectionReceipt {
        call_index: request.call_index,
        call_source: catalog.event_calls[request.call_index].source.clone(),
        event_id: info.event_id,
        event_source: definition.source.clone(),
        scope: request.scope,
        due,
        option: request.option,
        applied,
        selected_branches,
    })
}

fn source_witness<'a>(catalog: &'a Catalog, source: &'a SourceRef) -> Option<SourceWitness<'a>> {
    Some(SourceWitness {
        path: catalog.files.get(source.file)?.path.as_path(),
        entry_path: &source.entry_path,
        entry: catalog.entry(source)?,
    })
}

fn saved_halt<'a>(phase: Phase, report: &ExecutionReport<'a>) -> Option<PendingEffects<'a>> {
    report.halt.as_ref().map(|halt| PendingEffects {
        phase,
        reason: halt.reason,
        path: halt.path.clone(),
        pending: halt.pending,
        continuations: halt.continuations.clone(),
    })
}

/// Use the same conservative trigger interpreter for event and option gates.
/// A FocusProgress entry supplements a missing world fact, not an opposing
/// one. The overlay is local to the query and ignores scope-changing blocks.
fn focus_gate(
    entries: &[Entry],
    runtime: &RuntimeFacts,
    globals: &BTreeMap<String, bool>,
    progress: &FocusProgress,
) -> Truth {
    focus_gate_with_view(
        entries,
        runtime,
        GlobalFlagView {
            base: Some(globals),
            staged: None,
        },
        progress,
    )
}

fn event_gate(
    body: &[Entry],
    runtime: &RuntimeFacts,
    globals: GlobalFlagView<'_>,
    progress: &FocusProgress,
) -> Truth {
    let mut triggers = body
        .iter()
        .filter(|entry| matches!(entry,Entry::Assign{key,..} if key=="trigger"));
    let Some(trigger) = triggers.next() else {
        return Truth::True;
    };
    if triggers.next().is_some() {
        return Truth::Unknown;
    }
    match assignment(trigger) {
        Some(("trigger", Value::Block(entries))) => {
            focus_gate_with_view(entries, runtime, globals, progress)
        }
        _ => Truth::Unknown,
    }
}

fn focus_gate_with_view(
    entries: &[Entry],
    runtime: &RuntimeFacts,
    globals: GlobalFlagView<'_>,
    progress: &FocusProgress,
) -> Truth {
    let facts = &runtime.triggers;
    if facts.scope != Scope::Country {
        return evaluate_with_runtime_flag_view(
            entries,
            facts,
            &runtime.state_flags,
            &runtime.variables,
            runtime.country_political_power,
            globals,
        );
    }
    let mut overlay: Option<TriggerFacts> = None;
    let mut blocks = vec![entries];
    while let Some(block) = blocks.pop() {
        for entry in block {
            match assignment(entry) {
                Some(("AND" | "and" | "OR" | "or" | "NOT" | "not", Value::Block(nested))) => {
                    blocks.push(nested)
                }
                Some(("has_completed_focus", Value::Atom(id))) if literal_id(id) => {
                    let observed = match progress.completion(id) {
                        Truth::True => true,
                        Truth::False => false,
                        Truth::Unknown => continue,
                    };
                    let current = facts.country.completed_focuses.get(id).copied();
                    if current == Some(observed) {
                        continue;
                    }
                    let changed = &mut overlay
                        .get_or_insert_with(|| facts.clone())
                        .country
                        .completed_focuses;
                    if current.is_some() {
                        changed.remove(id);
                    } else {
                        changed.insert(id.clone(), observed);
                    }
                }
                _ => {}
            }
        }
    }
    evaluate_with_runtime_flag_view(
        entries,
        overlay.as_ref().unwrap_or(facts),
        &runtime.state_flags,
        &runtime.variables,
        runtime.country_political_power,
        globals,
    )
}

fn definition<'a>(catalog: &'a Catalog, id: &str) -> Result<&'a EventDefinition, Issue> {
    match catalog.events.get(id).map(Vec::as_slice) {
        Some([definition]) if definition.id == id => Ok(definition),
        Some([_]) => Err(Issue::InvalidDefinition),
        None | Some([]) => Err(Issue::MissingEvent),
        _ => Err(Issue::AmbiguousEvent),
    }
}

fn literal_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn literal_tag(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn validate_scope(kind: EventKind, scope: &EventScope) -> Result<(), Issue> {
    match (kind, scope) {
        (EventKind::Country, EventScope::Country(tag)) if literal_tag(tag) => Ok(()),
        (EventKind::State, EventScope::State { id, recipient })
            if *id != 0 && literal_tag(recipient) =>
        {
            Ok(())
        }
        _ => Err(Issue::ScopeMismatch),
    }
}

fn runtime_facts<'w>(
    world: &'w RuntimeWorld,
    scope: &EventScope,
) -> Result<&'w RuntimeFacts, Issue> {
    match scope {
        EventScope::Country(tag) => {
            let facts = world.countries.get(tag).ok_or(Issue::MissingScope)?;
            verify_country_facts(facts, tag)?;
            Ok(facts)
        }
        EventScope::State { id, recipient } => {
            verify_country_facts(
                world.countries.get(recipient).ok_or(Issue::MissingScope)?,
                recipient,
            )?;
            let facts = world.states.get(id).ok_or(Issue::MissingScope)?;
            if facts.triggers.scope != Scope::State {
                return Err(Issue::ScopeMismatch);
            }
            Ok(facts)
        }
    }
}

fn runtime_facts_mut<'w>(
    world: &'w mut RuntimeWorld,
    scope: &EventScope,
) -> Result<(&'w mut RuntimeFacts, &'w mut BTreeMap<String, bool>), Issue> {
    // Verify routing and identity before taking disjoint borrows. The shared
    // observation map is never copied to local facts; execution stages writes.
    runtime_facts(world, scope)?;
    let global_flags = &mut world.global_flags;
    let facts = match scope {
        EventScope::Country(tag) => world.countries.get_mut(tag),
        EventScope::State { id, .. } => world.states.get_mut(id),
    }
    .ok_or(Issue::MissingScope)?;
    Ok((facts, global_flags))
}

fn verify_country_facts(facts: &RuntimeFacts, tag: &str) -> Result<(), Issue> {
    if facts.triggers.scope != Scope::Country || facts.triggers.country.tag.as_deref() != Some(tag)
    {
        return Err(Issue::ScopeMismatch);
    }
    Ok(())
}

fn assignment(entry: &Entry) -> Option<(&str, &Value)> {
    match entry {
        Entry::Assign { key, op, value } if op == "=" => Some((key, value)),
        _ => None,
    }
}

fn validate_call_block(
    body: &[Entry],
    id: &str,
    scope: &EventScope,
    explicit_draws: bool,
) -> Result<(), Issue> {
    let (mut explicit_id, mut recipient, mut tooltip) = (false, None, false);
    for entry in body {
        let Some((key, value)) = assignment(entry) else {
            return Err(Issue::UnverifiedCall);
        };
        match (key, value) {
            ("id", Value::Atom(actual)) if !explicit_id && actual == id => explicit_id = true,
            // Timing syntax, duplicates, range and overflow are checked by DelaySpec.
            ("hours" | "days" | "months" | "weeks", _) => {}
            // Legacy entry points still reject any declared random timing,
            // including degenerate bounds, unless the caller explicitly
            // supplies draws. DelaySpec checks literal values and duplicates.
            ("random" | "random_hours" | "random_days", _) if !explicit_draws => {
                return Err(Issue::Timing(TimingError::RandomDrawsRequired));
            }
            ("random" | "random_hours" | "random_days", Value::Atom(_)) => {}
            // In particular random={chance=...} is a child effect block,
            // not the scalar timing alias; never substitute a timing draw.
            ("random" | "random_hours" | "random_days", _) => {
                return Err(Issue::UnverifiedCall);
            }
            ("tooltip", Value::Atom(v)) if !tooltip && literal_id(v) => tooltip = true,
            ("trigger_for", Value::Atom(tag)) if recipient.is_none() && literal_tag(tag) => {
                recipient = Some(tag)
            }
            ("trigger_for", _) => return Err(Issue::UnverifiedRouting),
            _ => return Err(Issue::UnverifiedCall),
        }
    }
    if !explicit_id {
        return Err(Issue::UnverifiedCall);
    }
    match (scope, recipient) {
        (EventScope::Country(_), None) => Ok(()),
        (
            EventScope::State {
                recipient: expected,
                ..
            },
            Some(actual),
        ) if actual == expected => Ok(()),
        _ => Err(Issue::UnverifiedRouting),
    }
}

fn plan<'a>(catalog: &'a Catalog, event: &EventDefinition) -> Result<Plan<'a>, Issue> {
    let Some(Entry::Assign {
        key,
        op,
        value: Value::Block(body),
    }) = catalog.entry(&event.source)
    else {
        return Err(Issue::InvalidDefinition);
    };
    if key != event.kind.as_key() || op != "=" {
        return Err(Issue::InvalidDefinition);
    }
    let mut ids = body
        .iter()
        .filter(|entry| matches!(entry, Entry::Assign { key, .. } if key == "id"));
    if !matches!(ids.next().and_then(assignment), Some(("id", Value::Atom(id))) if id == &event.id)
        || ids.next().is_some()
    {
        return Err(Issue::InvalidDefinition);
    }
    let mut triggered = body
        .iter()
        .filter(|entry| matches!(entry, Entry::Assign { key, .. } if key == "is_triggered_only"));
    if event.triggered_only != Some(true)
        || !matches!(triggered.next().and_then(assignment), Some(("is_triggered_only", Value::Atom(value))) if value == "yes")
        || triggered.next().is_some()
    {
        return Err(Issue::UnverifiedDefinition);
    }
    let mut immediate = None;
    let mut options = Vec::new();
    let (mut has_trigger, mut hidden) = (false, None);
    for entry in body {
        match assignment(entry) {
            Some(("id" | "is_triggered_only", Value::Atom(_))) => {}
            Some(("title" | "desc" | "picture", Value::Atom(_) | Value::Block(_))) => {}
            Some(("fire_only_once", Value::Atom(v))) if v == "no" => {}
            Some(("hidden", Value::Atom(v)))
                if hidden.is_none() && matches!(v.as_str(), "yes" | "no") =>
            {
                hidden = Some(v == "yes")
            }
            Some(("trigger", Value::Block(_))) if !has_trigger => has_trigger = true,
            Some(("immediate", Value::Block(entries))) if immediate.is_none() => {
                immediate = Some(entries.as_slice())
            }
            Some(("option", Value::Block(entries))) => options.push(option_plan(entries)?),
            // Unknown event-global policy never silently becomes a no-op.
            _ => return Err(Issue::UnverifiedDefinition),
        }
    }
    // A visible event with no options has no verified completion mechanism.
    if options.is_empty() && hidden != Some(true) {
        return Err(Issue::UnverifiedDefinition);
    }
    Ok(Plan {
        immediate: immediate.unwrap_or(&[]),
        options,
    })
}

fn option_plan(entries: &[Entry]) -> Result<OptionPlan<'_>, Issue> {
    let (mut trigger, mut name, mut ai_chance) = (None, false, false);
    let mut start = None;
    for (i, entry) in entries.iter().enumerate() {
        let key = match entry {
            Entry::Assign { key, .. } => key.as_str(),
            Entry::Bare(_) => "",
        };
        match key {
            // Gate-like keys outside the verified option shape cannot appear as effects.
            "allowed" | "available" | "trigger_if" | "trigger_else_if" | "trigger_else" => {
                return Err(Issue::InvalidOption);
            }
            "trigger" | "name" | "ai_chance" => {
                if start.is_some() {
                    return Err(Issue::InvalidOption);
                }
                match assignment(entry) {
                    Some(("trigger", Value::Block(body))) if trigger.is_none() => {
                        trigger = Some(body.as_slice())
                    }
                    Some(("name", Value::Atom(_) | Value::Block(_))) if !name => name = true,
                    Some(("ai_chance", Value::Block(_))) if !ai_chance => ai_chance = true,
                    _ => return Err(Issue::InvalidOption),
                }
            }
            _ if start.is_none() => start = Some(i),
            _ => {}
        }
    }
    Ok(OptionPlan {
        trigger: trigger.unwrap_or(&[]),
        effects: &entries[start.unwrap_or(entries.len())..],
    })
}
