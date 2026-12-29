//! Read-only bridge from explicit country observations to caller-selected AI
//! declarations. No plan choice, weight interpretation, activation, focus
//! queue, unit production or game settings are inferred.
use crate::{
    ai_index::{AiDefinition, AiGateFacts, AiGateStatus, AiIndex, AiKind},
    events::Catalog,
    focus_rules::{self, FocusChecks, FocusProgress, QueryError},
    runtime::RuntimeWorld,
    script::{Entry, Value},
    triggers::{Scope, Truth},
};
use std::{collections::BTreeMap, path::Path};

/// Separately observed settings, not inferred from world history or launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AiCallerSettings {
    pub historical_focus: Option<bool>,
    pub game_rules: BTreeMap<String, String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiQueryError {
    MissingCountry,
    ScopeMismatch,
    ConflictingCountryFacts,
    InvalidCallerSettings,
    MissingDefinition,
    AmbiguousDefinition,
}

fn valid_rule_atom(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn validate_rule_settings(rules: &BTreeMap<String, String>) -> Result<(), AiQueryError> {
    if rules
        .iter()
        .all(|(rule, option)| valid_rule_atom(rule) && valid_rule_atom(option))
    {
        Ok(())
    } else {
        Err(AiQueryError::InvalidCallerSettings)
    }
}

impl AiGateFacts {
    /// Snapshot canonical trigger observations for exactly one country.
    /// The legacy AI-specific fields are populated only from the same source
    /// snapshot. No persistent duplicate observations or world mutation.
    /// This is the existing trigger-only AI evaluator: absent local runtime
    /// variable/global observations remain unknown, not guessed.
    pub fn from_world_country(
        world: &RuntimeWorld,
        tag: &str,
        settings: &AiCallerSettings,
    ) -> Result<Self, AiQueryError> {
        let f = world
            .countries
            .get(tag)
            .ok_or(AiQueryError::MissingCountry)?;
        if f.triggers.scope != Scope::Country
            || f.triggers.country.tag.as_deref() != Some(tag)
            || tag.len() != 3
            || !tag
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(AiQueryError::ScopeMismatch);
        }
        validate_rule_settings(&settings.game_rules)?;
        let c = &f.triggers.country;
        Ok(Self {
            triggers: f.triggers.clone(),
            original_tag: c.original_tag.clone(),
            historical_focus: settings.historical_focus,
            game_rules: settings.game_rules.clone(),
            at_war: c.has_war,
            in_faction: c.in_faction,
            is_major: c.major,
            completed_focuses: c.completed_focuses.clone(),
        })
    }
}

/// A conservative summary of represented written checks, not actual engine
/// eligibility, activation, an inferred absent-gate default, or AI selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredCandidate {
    /// Explicit negative allowed/enable or affirmative abort.
    Rejected,
    /// Missing required positive gates, unknown facts, or any reverse gate.
    Unresolved,
    /// Both positive gates known true; no declared affirmative/unknown abort
    /// and no reverse declaration. Missing abort remains visible in gates.
    PassWrittenChecks,
}
impl DeclaredCandidate {
    fn from_gates(gates: AiGateStatus) -> Self {
        if matches!(gates.allowed, Some(Truth::False))
            || matches!(gates.enable, Some(Truth::False))
            || matches!(gates.abort, Some(Truth::True))
        {
            Self::Rejected
        } else if gates.allowed == Some(Truth::True)
            && gates.enable == Some(Truth::True)
            && matches!(gates.abort, None | Some(Truth::False))
            && gates.enable_reverse.is_none()
        {
            Self::PassWrittenChecks
        } else {
            Self::Unresolved
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusListStatus {
    Absent,
    Literal,
    /// At least one unsupported or malformed row, kept in source order.
    Opaque,
    /// Multiple written declarations; retained but never combined as a plan.
    Ambiguous,
}
/// An exact source item; malformed declarations have no item index.
/// A bare literal ID carries explicit completion, and optional read-only
/// focus checks. Invalid/ambiguous/missing focus definitions are distinct.
#[derive(Debug)]
pub struct AiFocusRow<'a> {
    pub member_index: usize,
    pub item_index: Option<usize>,
    pub raw: &'a Entry,
    pub id: Option<&'a str>,
    pub completion: Truth,
    pub checks: Option<Result<FocusChecks, QueryError>>,
}
#[derive(Debug)]
pub struct AiCandidateReport<'a> {
    pub definition: &'a AiDefinition,
    pub gates: AiGateStatus,
    pub candidate: DeclaredCandidate,
    pub focus_list: FocusListStatus,
    pub focuses: Vec<AiFocusRow<'a>>,
}

fn literal_focus(entry: &Entry) -> Option<&str> {
    match entry {
        Entry::Bare(Value::Atom(id))
            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
        {
            Some(id)
        }
        _ => None,
    }
}

/// Query a caller-selected exact source/kind/id. Other sources with the same
/// name are not consulted; multiple definitions at the exact selected source
/// are ambiguous. No fallback, ranking, selection or scheduling.
pub fn query_selected_ai<'a>(
    index: &'a AiIndex,
    kind: AiKind,
    id: &str,
    source: &Path,
    facts: &AiGateFacts,
    focus_catalog: Option<&Catalog>,
) -> Result<AiCandidateReport<'a>, AiQueryError> {
    // The legacy fact container is public and mutable. Never permit a
    // caller to silently diverge the duplicate AI fields from the one
    // canonical country snapshot on this stricter query path.
    let c = &facts.triggers.country;
    if facts.triggers.scope != Scope::Country
        || !c.tag.as_deref().is_some_and(|tag| {
            tag.len() == 3
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
    {
        return Err(AiQueryError::ScopeMismatch);
    }
    if facts.original_tag != c.original_tag
        || facts.at_war != c.has_war
        || facts.in_faction != c.in_faction
        || facts.is_major != c.major
        || facts.completed_focuses != c.completed_focuses
    {
        return Err(AiQueryError::ConflictingCountryFacts);
    }
    validate_rule_settings(&facts.game_rules)?;
    let mut matching = index.find(kind, id).filter(|d| d.source == source);
    let definition = matching.next().ok_or(AiQueryError::MissingDefinition)?;
    if matching.next().is_some() {
        return Err(AiQueryError::AmbiguousDefinition);
    }
    let gates = definition.gates(facts);
    let candidate = DeclaredCandidate::from_gates(gates);
    let mut progress = FocusProgress::default();
    for (id, completed) in &facts.completed_focuses {
        progress.record(id.clone(), *completed);
    }
    let mut focuses = Vec::new();
    let mut count = 0;
    let mut opaque = false;
    for (member_index, raw) in definition.raw.iter().enumerate() {
        let Entry::Assign { key, op, value } = raw else {
            continue;
        };
        if key != "ai_national_focuses" {
            continue;
        }
        count += 1;
        if let ("=", Value::Block(items)) = (op.as_str(), value) {
            for (item_index, raw) in items.iter().enumerate() {
                let id = literal_focus(raw);
                if id.is_none() {
                    opaque = true;
                }
                let completion = id
                    .map(|id| progress.completion(id))
                    .unwrap_or(Truth::Unknown);
                let checks = id.and_then(|id| {
                    focus_catalog
                        .map(|c| focus_rules::focus_checks(c, id, &facts.triggers, &progress))
                });
                focuses.push(AiFocusRow {
                    member_index,
                    item_index: Some(item_index),
                    raw,
                    id,
                    completion,
                    checks,
                });
            }
        } else {
            opaque = true;
            focuses.push(AiFocusRow {
                member_index,
                item_index: None,
                raw,
                id: None,
                completion: Truth::Unknown,
                checks: None,
            });
        }
    }
    let focus_list = match count {
        0 => FocusListStatus::Absent,
        1 if opaque => FocusListStatus::Opaque,
        1 => FocusListStatus::Literal,
        _ => FocusListStatus::Ambiguous,
    };
    Ok(AiCandidateReport {
        definition,
        gates,
        candidate,
        focus_list,
        focuses,
    })
}
