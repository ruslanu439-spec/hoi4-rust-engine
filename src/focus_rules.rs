//! Read-only gates and explicit, caller-confirmed local focus completion projections.
//! Absence of a supplied fact is not evidence that the game fact is false.

use crate::{
    effects::{HaltReason, RuntimeFacts, execute},
    events::{Catalog, EventKind, FocusKind, SourceRef},
    script::{Entry, Value},
    triggers::{Scope, TriggerFacts, Truth, evaluate_entry},
};
use std::collections::BTreeMap;

/// Explicit completed/not-completed observations for the same country as
/// the supplied trigger facts. This is not a record of every uncompleted focus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusProgress {
    completed: BTreeMap<String, bool>,
}

impl FocusProgress {
    pub fn record(&mut self, id: impl Into<String>, completed: bool) {
        self.completed.insert(id.into(), completed);
    }

    pub fn completion(&self, id: &str) -> Truth {
        self.completed
            .get(id)
            .copied()
            .map(Truth::from)
            .unwrap_or(Truth::Unknown)
    }
}

/// Lookup failure is distinct from a genuinely unresolved check on a definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    Missing,
    Ambiguous,
    InvalidDefinition,
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "script definition not indexed",
            Self::Ambiguous => "multiple indexed definitions share the ID",
            Self::InvalidDefinition => "indexed definition body is unavailable",
        })
    }
}

impl std::error::Error for QueryError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusChecks {
    pub prerequisites: Truth,
    pub exclusive_clear: Truth,
    pub available: Truth,
}

impl FocusChecks {
    /// Conjunction of the three represented script gates; not a claim that the
    /// focus can start. Tree selection/visibility, bypass, its own completion,
    /// other start restrictions, and how the game runs a focus are out of scope.
    pub fn scripted_gate(&self) -> Truth {
        self.prerequisites
            .and(self.exclusive_clear)
            .and(self.available)
    }
}

fn unique<T>(definitions: Option<&Vec<T>>) -> Result<&T, QueryError> {
    match definitions.map(Vec::as_slice) {
        Some([definition]) => Ok(definition),
        None | Some([]) => Err(QueryError::Missing),
        Some(_) => Err(QueryError::Ambiguous),
    }
}

fn definition_body<'a>(
    catalog: &'a Catalog,
    source: &SourceRef,
) -> Result<&'a [Entry], QueryError> {
    catalog.body(source).ok_or(QueryError::InvalidDefinition)
}

/// Inspect the declared gates of a uniquely indexed focus in country scope.
/// Prerequisite blocks are AND-ed, with an OR of alternative focus IDs inside
/// each block. Exclusivity is clear only if no listed rival is completed.
pub fn focus_checks(
    catalog: &Catalog,
    id: &str,
    facts: &TriggerFacts,
    progress: &FocusProgress,
) -> Result<FocusChecks, QueryError> {
    let focus = unique(catalog.focuses.get(id))?;
    let body = definition_body(catalog, &focus.source)?;
    if facts.scope != Scope::Country {
        return Ok(FocusChecks {
            prerequisites: Truth::Unknown,
            exclusive_clear: Truth::Unknown,
            available: Truth::Unknown,
        });
    }

    let prerequisites = keyed(body, "prerequisite")
        .map(|entry| focus_alternatives(entry, progress))
        .fold(Truth::True, Truth::and);
    let exclusive_clear = keyed(body, "mutually_exclusive")
        .map(|entry| focus_alternatives(entry, progress).negate())
        .fold(Truth::True, Truth::and);
    let available = single_block(body, "available", |entries| {
        all_conditions(entries, facts, progress, 0)
    });

    Ok(FocusChecks {
        prerequisites,
        exclusive_clear,
        available,
    })
}

/// A receipt for a successfully committed local completion projection, not
/// evidence that the original engine selected or completed the focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusCompletionReceipt {
    pub id: String,
    pub source: SourceRef,
    pub checks: FocusChecks,
    pub applied: usize,
    pub selected_branches: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusCompletionError {
    Query(QueryError),
    CallerUnconfirmed(Truth),
    WrongScope,
    UnsupportedFocusKind,
    CompletionNotKnownIncomplete(Truth),
    Gate(FocusChecks),
    InvalidReward,
    SelfCompletionRewardDependency,
    RewardHalt {
        reason: HaltReason,
        path: Vec<usize>,
        applied_before_halt: usize,
    },
}

/// Project a regular focus's caller-confirmed normal completion into one
/// country's explicitly observed local facts. Confirmation covers actual
/// selected tree, time/cost paid, normal (not bypassed/granted) completion,
/// capitulation/cancellation and every other unrepresented game rule. No
/// selection, clock advancement, cost or bypass behavior is inferred.
///
/// Requires known incomplete and all represented prerequisite, exclusivity
/// and availability gates true before the reward. A single exact reward block
/// runs against a clone of the local observations, then the canonical
/// completion fact is recorded. The original reward's self-completion
/// observation ordering is not established; reject direct reward reads of
/// that focus's completion rather than guess. No global flag writes,
/// shared/joint-focus routing or unknown effects. Any error preserves all
/// caller observations.
pub fn project_confirmed_focus_completion(
    catalog: &Catalog,
    id: &str,
    caller_confirmed: Truth,
    runtime: &mut RuntimeFacts,
) -> Result<FocusCompletionReceipt, FocusCompletionError> {
    if caller_confirmed != Truth::True {
        return Err(FocusCompletionError::CallerUnconfirmed(caller_confirmed));
    }
    if runtime.triggers.scope != Scope::Country {
        return Err(FocusCompletionError::WrongScope);
    }
    let focus = unique(catalog.focuses.get(id)).map_err(FocusCompletionError::Query)?;
    if focus.kind != FocusKind::Regular {
        return Err(FocusCompletionError::UnsupportedFocusKind);
    }
    let body = definition_body(catalog, &focus.source).map_err(FocusCompletionError::Query)?;

    // Construct the read-only gate view from the same canonical local facts
    // used by all runtime triggers, not a second caller-supplied registry.
    let progress = FocusProgress {
        completed: runtime.triggers.country.completed_focuses.clone(),
    };
    let completion = progress.completion(id);
    if completion != Truth::False {
        return Err(FocusCompletionError::CompletionNotKnownIncomplete(
            completion,
        ));
    }
    let checks = FocusChecks {
        prerequisites: keyed(body, "prerequisite")
            .map(|entry| focus_alternatives(entry, &progress))
            .fold(Truth::True, Truth::and),
        exclusive_clear: keyed(body, "mutually_exclusive")
            .map(|entry| focus_alternatives(entry, &progress).negate())
            .fold(Truth::True, Truth::and),
        available: single_block(body, "available", |entries| runtime.evaluate(entries)),
    };
    if checks.scripted_gate() != Truth::True {
        return Err(FocusCompletionError::Gate(checks));
    }
    let mut matching = keyed(body, "completion_reward");
    let reward = matching
        .next()
        .and_then(block)
        .filter(|_| matching.next().is_none())
        .ok_or(FocusCompletionError::InvalidReward)?;
    if reads_own_completion(reward, id) {
        return Err(FocusCompletionError::SelfCompletionRewardDependency);
    }
    let mut draft = runtime.clone();
    let report = execute(reward, &mut draft);
    if let Some(halt) = report.halt {
        return Err(FocusCompletionError::RewardHalt {
            reason: halt.reason,
            path: halt.path,
            applied_before_halt: report.applied,
        });
    }
    draft
        .triggers
        .country
        .completed_focuses
        .insert(id.to_owned(), true);
    *runtime = draft;
    Ok(FocusCompletionReceipt {
        id: id.to_owned(),
        source: focus.source.clone(),
        checks,
        applied: report.applied,
        selected_branches: report.selected_branches,
    })
}

fn reads_own_completion(entries: &[Entry], id: &str) -> bool {
    let mut pending = vec![entries.iter()];
    while let Some(iter) = pending.last_mut() {
        match iter.next() {
            Some(Entry::Assign {
                key,
                value: Value::Atom(target),
                ..
            }) if key == "has_completed_focus" && target == id => return true,
            Some(Entry::Assign {
                value: Value::Block(children),
                ..
            }) => pending.push(children.iter()),
            Some(_) => {}
            None => {
                pending.pop();
            }
        }
    }
    false
}
/// Evaluate only an event's declared trigger, without firing it or taking
/// actions. No trigger block means no scripted trigger restriction, not that
/// the event will or can fire. Only country/state event scopes are supported;
/// delayed scheduling, triggered-only, MTTH, options and effects are separate.
pub fn event_trigger(
    catalog: &Catalog,
    id: &str,
    facts: &TriggerFacts,
    progress: &FocusProgress,
) -> Result<Truth, QueryError> {
    let event = unique(catalog.events.get(id))?;
    let body = definition_body(catalog, &event.source)?;
    if !matches!(
        (event.kind, facts.scope),
        (EventKind::Country, Scope::Country) | (EventKind::State, Scope::State)
    ) {
        return Ok(Truth::Unknown);
    }
    Ok(single_block(body, "trigger", |entries| {
        all_conditions(entries, facts, progress, 0)
    }))
}

fn keyed<'a>(body: &'a [Entry], name: &'a str) -> impl Iterator<Item = &'a Entry> + 'a {
    body.iter()
        .filter(move |entry| matches!(entry, Entry::Assign { key, .. } if key == name))
}

fn block(entry: &Entry) -> Option<&[Entry]> {
    match entry {
        Entry::Assign {
            op,
            value: Value::Block(entries),
            ..
        } if op == "=" => Some(entries),
        _ => None,
    }
}

/// For keys documented as one optional block, don't invent a merging or
/// precedence rule for duplicates, malformed values, or other operators.
fn single_block(body: &[Entry], name: &str, evaluate: impl FnOnce(&[Entry]) -> Truth) -> Truth {
    let mut matching = keyed(body, name);
    let Some(entry) = matching.next() else {
        return Truth::True;
    };
    if matching.next().is_some() {
        return Truth::Unknown;
    }
    match block(entry) {
        Some(entries) => evaluate(entries),
        None => Truth::Unknown,
    }
}

fn literal_focus_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn focus_alternatives(entry: &Entry, progress: &FocusProgress) -> Truth {
    let Some(entries) = block(entry) else {
        return Truth::Unknown;
    };
    if entries.is_empty() {
        return Truth::Unknown;
    }
    let mut status = Truth::False;
    for child in entries {
        if let Entry::Assign {
            key,
            op,
            value: Value::Atom(id),
        } = child
            && key == "focus"
            && op == "="
            && literal_focus_id(id)
        {
            status = status.or(progress.completion(id));
        } else {
            // The meaning of the whole nonstandard group has not been verified.
            return Truth::Unknown;
        }
    }
    status
}

fn all_conditions(
    entries: &[Entry],
    facts: &TriggerFacts,
    progress: &FocusProgress,
    depth: usize,
) -> Truth {
    entries
        .iter()
        .try_fold(Truth::True, |truth, entry| {
            let next = truth.and(condition(entry, facts, progress, depth));
            if next == Truth::False {
                Err(next)
            } else {
                Ok(next)
            }
        })
        .unwrap_or_else(|terminal| terminal)
}

fn any_condition(
    entries: &[Entry],
    facts: &TriggerFacts,
    progress: &FocusProgress,
    depth: usize,
) -> Truth {
    entries
        .iter()
        .try_fold(Truth::False, |truth, entry| {
            let next = truth.or(condition(entry, facts, progress, depth));
            if next == Truth::True {
                Err(next)
            } else {
                Ok(next)
            }
        })
        .unwrap_or_else(|terminal| terminal)
}

fn condition(entry: &Entry, facts: &TriggerFacts, progress: &FocusProgress, depth: usize) -> Truth {
    if depth >= 256 {
        return Truth::Unknown;
    }

    if let Entry::Assign { key, op, value } = entry {
        match (key.as_str(), op.as_str(), value) {
            ("has_completed_focus", "=", Value::Atom(id))
                if facts.scope == Scope::Country && literal_focus_id(id) =>
            {
                return progress.completion(id);
            }
            ("AND" | "and", "=", Value::Block(entries)) => {
                return all_conditions(entries, facts, progress, depth + 1);
            }
            ("OR" | "or", "=", Value::Block(entries)) => {
                return any_condition(entries, facts, progress, depth + 1);
            }
            ("NOT" | "not", "=", Value::Block(entries)) => {
                // In HOI4 NOT negates the OR of its direct children.
                return any_condition(entries, facts, progress, depth + 1).negate();
            }
            _ => {}
        }
    }
    // Existing facts also leave unknown scripted triggers and scoped blocks
    // unresolved; in particular NOR is the Norway scope, not an operator.
    evaluate_entry(entry, facts)
}
