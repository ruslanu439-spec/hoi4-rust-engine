//! Conservative, partial HOI4 trigger evaluator.
//! Unspecified facts and unsupported scopes are unknown, not false.
use crate::{
    scheduler::DateLabel,
    script::{Entry, Value},
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truth {
    True,
    False,
    Unknown,
}
impl Truth {
    pub fn negate(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::False, _) | (_, Self::False) => Self::False,
            (Self::True, Self::True) => Self::True,
            _ => Self::Unknown,
        }
    }
    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::False, Self::False) => Self::False,
            _ => Self::Unknown,
        }
    }
}
impl From<bool> for Truth {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    Country,
    State,
    #[default]
    Unknown,
}

/// Caller-observed count of days since a country flag was set, valid only
/// at this exact explicit date. No calendar arithmetic or expiry is inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountryFlagAgeObservation {
    pub as_of: DateLabel,
    pub days_since_set: u32,
}

/// Independent cosmetic-tag observation. It neither changes nor follows
/// the country's actual or original identity. Rendering is out of scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CosmeticTagObservation {
    #[default]
    Unknown,
    NoTag,
    Tag(String),
}

#[derive(Debug, Clone, Default)]
pub struct CountryFacts {
    pub tag: Option<String>,
    /// Explicit original identity, which can differ from the current tag for
    /// civil-war countries. Never infer it from `tag`.
    pub original_tag: Option<String>,
    pub cosmetic_tag: CosmeticTagObservation,

    /// Explicit completed/not-completed observations for this country. An
    /// absent focus is unknown, not evidence that it is incomplete.
    pub completed_focuses: BTreeMap<String, bool>,
    /// Explicit state-control observations for this country. Ownership is
    /// not control, and missing observations are not negative facts.
    pub controlled_states: BTreeMap<u32, bool>,
    /// Explicit at-war observation; no inference from ideology or history.
    pub has_war: Option<bool>,
    /// Explicit relation: whether this country is at war with the named
    /// country. Missing relations are unknown, even when has_war is known.
    pub wars_with: BTreeMap<String, bool>,
    /// Explicit membership in any faction. Never inferred from country identity.
    pub in_faction: Option<bool>,
    /// Explicit observation of leading a faction; independent of membership.
    pub faction_leader: Option<bool>,
    /// Explicit same-faction observations for named countries, not alliance guesses.
    pub faction_partners: BTreeMap<String, bool>,
    /// Explicit observation of being subject to any other country.
    pub is_subject: Option<bool>,
    /// Explicit directional subject relationship to a named country.
    pub subject_of: BTreeMap<String, bool>,
    /// Explicit capitulation status, not inferred from war or territory.
    pub capitulated: Option<bool>,
    /// Explicit government-in-exile status, not inferred from capitulation,
    /// government ideology, war or territorial control.
    pub government_in_exile: Option<bool>,
    /// Participation in an active civil war (as revolter or target).
    pub civil_war: Option<bool>,
    /// Explicit major-country designation, not inferred from factory counts.
    pub major: Option<bool>,
    /// Whether the country is AI-controlled, not inferred from country tag.
    pub ai_controlled: Option<bool>,
    /// Directional observations: this country has guaranteed the named country.
    pub guarantees: BTreeMap<String, bool>,
    /// Directional observations: this country has access to the named country.
    pub military_access_to: BTreeMap<String, bool>,
    /// Observed non-aggression pacts with named countries.
    pub non_aggression_pacts: BTreeMap<String, bool>,
    /// Observed neighbors by controlled territory, not territorial ownership.
    pub controlled_neighbors: BTreeMap<String, bool>,
    /// Independent complete count; a partial controlled_states map does not
    /// establish this number.
    pub controlled_state_count: Option<u32>,
    /// Explicit num_of_factories count, excluding temporary trade/lend-lease
    /// sources as documented. Do not infer by summing the other counters.
    pub total_factories: Option<u32>,
    /// Explicit independent factory counts from the active country scope.
    pub civilian_factories: Option<u32>,
    pub military_factories: Option<u32>,
    pub naval_factories: Option<u32>,
    /// Explicit integer manpower observation. Not derived from population/laws.
    pub manpower: Option<u64>,
    /// Explicit current total research slots; not initial, free, occupied or scheduled slots.
    pub research_slots: Option<u32>,
    /// Observed division count; no unit-strength or ownership inference.
    pub divisions: Option<u32>,
    /// Observed nonnegative finite fuel amount, potentially fractional.
    pub fuel: Option<f64>,
    /// Independently observed fuel ratio in [0, 1], not calculated from amount.
    pub fuel_ratio: Option<f64>,
    /// Observed surrender progress in [0, 1], not inferred from capitulation.
    pub surrender_progress: Option<f64>,
    pub government: Option<String>,
    pub stability: Option<f64>,
    pub war_support: Option<f64>,
    pub flags: BTreeMap<String, bool>,
    /// Independent dated ages, usable only alongside known-present country
    /// flags. Literal writes invalidate the named observation, not reset it.
    pub flag_ages: BTreeMap<String, CountryFlagAgeObservation>,
    pub ideas: BTreeMap<String, bool>,
    pub technologies: BTreeMap<String, bool>,
    /// Explicit observed current character membership of this country.
    /// No inference from history recruitment tokens or leader status.
    pub characters: BTreeMap<String, bool>,
    /// Explicit literal-character membership for the ruling-leader query.
    /// Missing observations are unknown; do not infer from government.
    pub ruling_leaders_by_character: BTreeMap<String, bool>,
    /// Independent literal-character membership for ruling_only=no.
    /// Do not infer from recruited characters or ruling-leader observations.
    pub leaders_by_character: BTreeMap<String, bool>,
    /// Explicit untargeted dynamic-modifier membership of this country.
    /// Missing identifiers are unknown, not inactive or absent.
    pub dynamic_modifiers: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default)]
pub struct StateFacts {
    /// Explicit ID of the state in scope, not a resolved target or owner.
    pub id: Option<u32>,
    pub owner: Option<String>,
    /// Independent explicit observations that a literal country fully controls
    /// this state. Ownership or coarse country control is not full control.
    /// Missing tags remain unknown; multiple known full controllers conflict.
    pub fully_controlled_by: BTreeMap<String, bool>,
    pub category: Option<String>,
    pub cores: BTreeMap<String, bool>,
    pub claims: BTreeMap<String, bool>,
    /// Explicit untargeted dynamic-modifier membership of this state,
    /// independent of the owning country. No magnitude or duration modeled.
    pub dynamic_modifiers: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default)]
pub struct TriggerFacts {
    pub scope: Scope,
    pub country: CountryFacts,
    pub state: StateFacts,
    pub dlc: BTreeMap<String, bool>,
    /// Explicit observed civil game-date label, not the host/date of a data load.
    pub observed_date: Option<DateLabel>,
}

fn match_text(actual: &Option<String>, expected: &str) -> Truth {
    actual
        .as_deref()
        .map(|value| Truth::from(value == expected))
        .unwrap_or(Truth::Unknown)
}
fn cosmetic_tag_literal(name: &str) -> bool {
    literal_symbol(name)
        && !matches!(
            name,
            "ROOT" | "FROM" | "PREV" | "THIS" | "OWNER" | "CONTROLLER"
        )
}

fn cosmetic_tag_presence(current: &CosmeticTagObservation, requested: &str) -> Truth {
    if !cosmetic_tag_literal(requested) {
        return Truth::Unknown;
    }
    match current {
        CosmeticTagObservation::NoTag => Truth::False,
        CosmeticTagObservation::Tag(tag) if cosmetic_tag_literal(tag) => {
            Truth::from(tag == requested)
        }
        _ => Truth::Unknown,
    }
}
fn membership(facts: &BTreeMap<String, bool>, key: &str) -> Truth {
    facts
        .get(key)
        .copied()
        .map(Truth::from)
        .unwrap_or(Truth::Unknown)
}
fn observed_yes_no(actual: Option<bool>, arg: &str) -> Truth {
    match (actual, arg) {
        (Some(current), "yes") => Truth::from(current),
        (Some(current), "no") => Truth::from(!current),
        _ => Truth::Unknown,
    }
}
fn tag_literal(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
/// Shared with effect identifier validation: only an unqualified literal symbol.
pub(crate) fn literal_symbol(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

// Both documented literal query forms refer to observed untargeted
// membership in exactly the active scope. The optional target/scope field
// selects a different instance and is deliberately not interpreted.
fn literal_observed_identifier(name: &str) -> bool {
    literal_symbol(name)
        && ![
            "THIS",
            "ROOT",
            "PREV",
            "FROM",
            "OWNER",
            "CONTROLLER",
            "OCCUPIED",
            "CAPITAL",
            "RANDOM",
            "GLOBAL",
            "VAR",
            "EVENT_TARGET",
        ]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

/// Only literal character identity, plus the documented ruling-only
/// selector (default yes). Name/ID/target/other criteria are not modeled.
fn country_leader_presence(facts: &TriggerFacts, op: &str, value: &Value) -> Truth {
    if facts.scope != Scope::Country || op != "=" {
        return Truth::Unknown;
    }
    let Value::Block(entries) = value else {
        return Truth::Unknown;
    };
    let (mut character, mut ruling_only) = (None, None);
    for entry in entries {
        let Entry::Assign {
            key,
            op,
            value: Value::Atom(arg),
        } = entry
        else {
            return Truth::Unknown;
        };
        if op != "=" {
            return Truth::Unknown;
        }
        match key.as_str() {
            "character" if literal_observed_identifier(arg) && character.replace(arg).is_none() => {
                ()
            }
            "ruling_only"
                if matches!(arg.as_str(), "yes" | "no")
                    && ruling_only.replace(arg == "yes").is_none() =>
            {
                ()
            }
            _ => return Truth::Unknown,
        }
    }
    let Some(character) = character else {
        return Truth::Unknown;
    };
    let observations = if ruling_only.unwrap_or(true) {
        &facts.country.ruling_leaders_by_character
    } else {
        &facts.country.leaders_by_character
    };
    membership(observations, character)
}

fn dynamic_modifier_presence(facts: &TriggerFacts, op: &str, value: &Value) -> Truth {
    if op != "=" {
        return Truth::Unknown;
    }
    let name = match value {
        Value::Atom(name) => name,
        Value::Block(fields) => match fields.as_slice() {
            [
                Entry::Assign {
                    key,
                    op,
                    value: Value::Atom(name),
                },
            ] if key == "modifier" && op == "=" => name,
            _ => return Truth::Unknown,
        },
        Value::Tagged(_, _) => return Truth::Unknown,
    };
    if !literal_observed_identifier(name) {
        return Truth::Unknown;
    }
    match facts.scope {
        Scope::Country => membership(&facts.country.dynamic_modifiers, name),
        Scope::State => membership(&facts.state.dynamic_modifiers, name),
        Scope::Unknown => Truth::Unknown,
    }
}

fn literal_focus_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
fn literal_state_id(id: &str) -> Option<u32> {
    if !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse::<u32>().ok().filter(|n| *n > 0)
}
/// Only the original script idioms < and > with nonnegative integer literals.
/// Variables, fractional literals, other operators and absent counts are deferred.
fn unsigned_count<T: std::str::FromStr + PartialOrd>(
    actual: Option<T>,
    op: &str,
    expected: &str,
) -> Truth {
    if expected.is_empty() || !expected.bytes().all(|b| b.is_ascii_digit()) {
        return Truth::Unknown;
    }
    let (Some(actual), Ok(expected)) = (actual, expected.parse::<T>()) else {
        return Truth::Unknown;
    };
    match op {
        "<" => Truth::from(actual < expected),
        ">" => Truth::from(actual > expected),
        _ => Truth::Unknown,
    }
}
/// Documented stock has_country_flag block subset: a literal flag ID and
/// one strict days-since-set comparison. Explicit age is not flag presence,
/// and a date label alone cannot yield elapsed days.
fn country_flag_age(entries: &[Entry], facts: &TriggerFacts) -> Truth {
    if facts.scope != Scope::Country || entries.len() != 2 {
        return Truth::Unknown;
    }
    let mut flag = None;
    let mut comparison = None;
    for entry in entries {
        match entry {
            Entry::Assign {
                key,
                op,
                value: Value::Atom(arg),
            } if key == "flag" && op == "=" && literal_symbol(arg) && flag.is_none() => {
                flag = Some(arg.as_str());
            }
            Entry::Assign {
                key,
                op,
                value: Value::Atom(arg),
            } if key == "days" && matches!(op.as_str(), ">" | "<") && comparison.is_none() => {
                comparison = Some((op.as_str(), arg.as_str()));
            }
            _ => return Truth::Unknown,
        }
    }
    let (Some(flag), Some((op, expected))) = (flag, comparison) else {
        return Truth::Unknown;
    };
    if facts.country.flags.get(flag) != Some(&true) {
        return Truth::Unknown;
    }
    let (Some(age), Some(observed_date)) = (facts.country.flag_ages.get(flag), facts.observed_date)
    else {
        return Truth::Unknown;
    };
    if age.as_of != observed_date || !date_components_valid(observed_date) {
        return Truth::Unknown;
    }
    unsigned_count(Some(age.days_since_set), op, expected)
}
/// Integral thresholds proven by original fuel predicates. Observed stockpile
/// amounts may be fractional; unsupported thresholds are deferred.
fn fuel_amount(actual: Option<f64>, op: &str, expected: &str) -> Truth {
    if expected.is_empty() || !expected.bytes().all(|b| b.is_ascii_digit()) {
        return Truth::Unknown;
    }
    let (Some(actual), Ok(expected)) = (
        actual.filter(|v| v.is_finite() && *v >= 0.0),
        expected.parse::<u32>(),
    ) else {
        return Truth::Unknown;
    };
    let expected = f64::from(expected);
    match op {
        "<" => Truth::from(actual < expected),
        ">" => Truth::from(actual > expected),
        _ => Truth::Unknown,
    }
}

// Original country predicates use strict comparisons against signed
// integer point literals. Read the same checked, exact stock observation
// used by political-power effects; do not infer income, default zero, or
// dynamic target values.
fn political_power(actual: Option<f64>, op: &str, expected: &str) -> Truth {
    let digits = expected.strip_prefix('-').unwrap_or(expected);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Truth::Unknown;
    }
    let (Some(actual), Ok(expected)) = (
        actual.and_then(|value| crate::effects::known_political_power_scaled(value).ok()),
        crate::effects::literal(expected),
    ) else {
        return Truth::Unknown;
    };
    match op {
        "<" => Truth::from(actual < expected),
        ">" => Truth::from(actual > expected),
        _ => Truth::Unknown,
    }
}

fn ratio(actual: Option<f64>, op: &str, expected: &str) -> Truth {
    let Some(actual) = actual.filter(|x| (0.0..=1.0).contains(x)) else {
        return Truth::Unknown;
    };
    let Ok(expected) = expected.parse::<f64>() else {
        return Truth::Unknown;
    };
    if !expected.is_finite() {
        return Truth::Unknown;
    }
    match op {
        "<" => Truth::from(actual < expected),
        ">" => Truth::from(actual > expected),
        _ => Truth::Unknown,
    }
}

/// A date label comparison does not calculate elapsed days or decide whether
/// any calendar admits February 29 in a particular year. It only rejects
/// impossible structural components of caller-supplied labels.
fn date_components_valid(date: DateLabel) -> bool {
    let maximum = match date.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => return false,
    };
    date.year > 0 && (1..=maximum).contains(&date.day)
}

fn parse_date_label(text: &str) -> Option<DateLabel> {
    let mut parts = text.split('.');
    let year = parts.next()?;
    let month = parts.next()?;
    let day = parts.next()?;
    if parts.next().is_some()
        || [year, month, day]
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let date = DateLabel::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    date_components_valid(date).then_some(date)
}

/// Only literal strict comparisons found in original scripts. No implicit
/// bookmark/current host date, hour, time progression, or calendar arithmetic.
fn compare_date(actual: Option<DateLabel>, op: &str, expected: &str) -> Truth {
    let (Some(actual), Some(expected)) = (
        actual.filter(|date| date_components_valid(*date)),
        parse_date_label(expected),
    ) else {
        return Truth::Unknown;
    };
    let actual = (actual.year, actual.month, actual.day);
    let expected = (expected.year, expected.month, expected.day);
    match op {
        "<" => Truth::from(actual < expected),
        ">" => Truth::from(actual > expected),
        _ => Truth::Unknown,
    }
}

#[derive(Clone, Copy)]
enum VariableComparison {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

impl VariableComparison {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "less_than" => Self::Less,
            "less_than_or_equals" => Self::LessOrEqual,
            "greater_than" => Self::Greater,
            "greater_than_or_equals" => Self::GreaterOrEqual,
            "equals" => Self::Equal,
            "not_equals" => Self::NotEqual,
            _ => return None,
        })
    }

    fn short(op: &str) -> Option<Self> {
        Some(match op {
            "<" => Self::Less,
            ">" => Self::Greater,
            "=" => Self::Equal,
            _ => return None,
        })
    }

    fn evaluate(self, lhs: i64, rhs: i64) -> Truth {
        Truth::from(match self {
            Self::Less => lhs < rhs,
            Self::LessOrEqual => lhs <= rhs,
            Self::Greater => lhs > rhs,
            Self::GreaterOrEqual => lhs >= rhs,
            Self::Equal => lhs == rhs,
            Self::NotEqual => lhs != rhs,
        })
    }
}

/// Parse only the documented short and named forms, plus the installed
/// short assignment with an explicit named comparison. Reject duplicates,
/// mixed forms, unknown fields and non-atomic operands.
fn variable_check_parts(entries: &[Entry]) -> Option<(&str, &str, VariableComparison)> {
    let mut short = None;
    let mut name = None;
    let mut value = None;
    let mut compare = None;
    let mut tooltip = None;
    for entry in entries {
        let Entry::Assign {
            key,
            op,
            value: Value::Atom(atom),
        } = entry
        else {
            return None;
        };
        let slot = match key.as_str() {
            "var" => Some(&mut name),
            "value" => Some(&mut value),
            "compare" => Some(&mut compare),
            "tooltip" => Some(&mut tooltip),
            _ => None,
        };
        if let Some(slot) = slot {
            if op != "=" || slot.replace(atom.as_str()).is_some() {
                return None;
            }
        } else if short
            .replace((key.as_str(), op.as_str(), atom.as_str()))
            .is_some()
        {
            return None;
        }
    }

    if let Some((lhs, op, rhs)) = short {
        if name.is_some() || value.is_some() || tooltip.is_some() {
            return None;
        }
        let comparison = match compare {
            Some(named) if op == "=" => VariableComparison::named(named)?,
            Some(_) => return None,
            None => VariableComparison::short(op)?,
        };
        return Some((lhs, rhs, comparison));
    }
    if tooltip.is_some_and(|id| !literal_symbol(id)) {
        return None;
    }
    Some((name?, value?, VariableComparison::named(compare?)?))
}

fn local_variable_name(name: &str) -> bool {
    literal_symbol(name)
        && !matches!(
            name,
            "random"
                | "ROOT"
                | "THIS"
                | "FROM"
                | "PREV"
                | "OWNER"
                | "CONTROLLER"
                | "OCCUPIED"
                | "CAPITAL"
        )
}

fn check_variable(entries: &[Entry], scope: Scope, observations: RuntimeObservations<'_>) -> Truth {
    if !matches!(scope, Scope::Country | Scope::State) {
        return Truth::Unknown;
    }
    let (Some(variables), Some((lhs, rhs, comparison))) =
        (observations.variables, variable_check_parts(entries))
    else {
        return Truth::Unknown;
    };
    // The same bounded fixed-point conversion used by literal variable effects.
    // The supplied map contains only persistent local variable observations;
    // no fallback to dynamic values, scopes, temporary variables or default zero.
    let known = |name: &str| {
        if !local_variable_name(name) {
            return None;
        }
        crate::effects::known_scaled(*variables.get(name)?).ok()
    };
    let Some(lhs) = known(lhs) else {
        return Truth::Unknown;
    };
    let Some(rhs) = crate::effects::literal(rhs).ok().or_else(|| known(rhs)) else {
        return Truth::Unknown;
    };
    comparison.evaluate(lhs, rhs)
}

/// Borrow the committed map and a transaction's staged literal writes. The
/// latter override the former, including explicit false, without cloning either.
#[derive(Clone, Copy, Default)]
pub(crate) struct GlobalFlagView<'a> {
    pub(crate) base: Option<&'a BTreeMap<String, bool>>,
    pub(crate) staged: Option<&'a BTreeMap<String, bool>>,
}

impl GlobalFlagView<'_> {
    fn presence(self, name: &str) -> Truth {
        self.staged
            .and_then(|flags| flags.get(name))
            .or_else(|| self.base.and_then(|flags| flags.get(name)))
            .copied()
            .map_or(Truth::Unknown, Truth::from)
    }
}

#[derive(Clone, Copy, Default)]
struct RuntimeObservations<'a> {
    state_flags: Option<&'a BTreeMap<String, bool>>,
    variables: Option<&'a BTreeMap<String, f64>>,
    country_political_power: Option<f64>,
    global_flags: GlobalFlagView<'a>,
}

/// Evaluate a trigger block, i.e. implicit conjunction of its children.
pub fn evaluate(entries: &[Entry], facts: &TriggerFacts) -> Truth {
    evaluate_and(entries, facts, RuntimeObservations::default(), 0)
}
/// Evaluate with explicit local and optional world-global observations.
/// World-global observations are borrowed; local maps belong to the active scope.
pub(crate) fn evaluate_with_runtime_flag_view(
    entries: &[Entry],
    facts: &TriggerFacts,
    state_flags: &BTreeMap<String, bool>,
    variables: &BTreeMap<String, f64>,
    country_political_power: Option<f64>,
    global_flags: GlobalFlagView<'_>,
) -> Truth {
    evaluate_and(
        entries,
        facts,
        RuntimeObservations {
            state_flags: Some(state_flags),
            variables: Some(variables),
            country_political_power,
            global_flags,
        },
        0,
    )
}

pub fn evaluate_entry(entry: &Entry, facts: &TriggerFacts) -> Truth {
    eval_entry(entry, facts, RuntimeObservations::default(), 0)
}
/// Both documented names are the same conjunction with presentation-only
/// localization metadata. Exact lowercase names only.
pub(crate) fn predicate_tooltip_name(key: &str) -> bool {
    matches!(key, "custom_trigger_tooltip" | "custom_override_tooltip")
}

pub(crate) fn predicate_tooltip_metadata(entry: &Entry) -> Option<&str> {
    let key = match entry {
        Entry::Assign { key, .. } | Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) => key,
        _ => return None,
    };
    matches!(key.as_str(), "tooltip" | "not_tooltip").then_some(key.as_str())
}

/// Admit a deliberately narrow simple-localization form. Bound/dynamic
/// localization is not rendered or interpreted; missing/duplicate metadata
/// and an empty conjunction are unsupported.
pub(crate) fn predicate_tooltip_valid(entries: &[Entry]) -> bool {
    let (mut positive, mut negative, mut predicate) = (false, false, false);
    for entry in entries {
        if let Some(key) = predicate_tooltip_metadata(entry) {
            let Entry::Assign {
                op,
                value: Value::Atom(atom),
                ..
            } = entry
            else {
                return false;
            };
            if op != "="
                || !literal_symbol(atom)
                || matches!(
                    atom.as_str(),
                    "ROOT" | "FROM" | "PREV" | "THIS" | "OWNER" | "CONTROLLER"
                )
            {
                return false;
            }
            let found = if key == "tooltip" {
                &mut positive
            } else {
                &mut negative
            };
            if std::mem::replace(found, true) {
                return false;
            }
        } else if matches!(entry, Entry::Assign { .. }) {
            predicate = true;
        } else {
            return false;
        }
    }
    positive && predicate
}

fn evaluate_predicate_tooltip(
    entries: &[Entry],
    facts: &TriggerFacts,
    observations: RuntimeObservations<'_>,
    depth: usize,
) -> Truth {
    if !predicate_tooltip_valid(entries) {
        return Truth::Unknown;
    }
    let mut result = Truth::True;
    for entry in entries
        .iter()
        .filter(|entry| predicate_tooltip_metadata(entry).is_none())
    {
        result = result.and(eval_entry(entry, facts, observations, depth));
        if result == Truth::False {
            break;
        }
    }
    result
}
fn evaluate_and(
    entries: &[Entry],
    facts: &TriggerFacts,
    observations: RuntimeObservations<'_>,
    depth: usize,
) -> Truth {
    let mut result = Truth::True;
    for entry in entries {
        result = result.and(eval_entry(entry, facts, observations, depth));
        if result == Truth::False {
            break;
        }
    }
    result
}
fn evaluate_or(
    entries: &[Entry],
    facts: &TriggerFacts,
    observations: RuntimeObservations<'_>,
    depth: usize,
) -> Truth {
    let mut result = Truth::False;
    for entry in entries {
        result = result.or(eval_entry(entry, facts, observations, depth));
        if result == Truth::True {
            break;
        }
    }
    result
}
fn eval_entry(
    entry: &Entry,
    facts: &TriggerFacts,
    observations: RuntimeObservations<'_>,
    depth: usize,
) -> Truth {
    if depth >= 256 {
        return Truth::Unknown;
    }
    let Entry::Assign { key, op, value } = entry else {
        return Truth::Unknown;
    };
    if key == "has_country_leader" {
        return country_leader_presence(facts, op, value);
    }
    if key == "has_dynamic_modifier" {
        return dynamic_modifier_presence(facts, op, value);
    }
    if let Value::Block(entries) = value {
        if op != "=" {
            return Truth::Unknown;
        }
        return match key.as_str() {
            "check_variable" => check_variable(entries, facts.scope, observations),
            "has_country_flag" => country_flag_age(entries, facts),
            "AND" | "and" => evaluate_and(entries, facts, observations, depth + 1),
            "custom_override_tooltip" | "custom_trigger_tooltip" => {
                evaluate_predicate_tooltip(entries, facts, observations, depth + 1)
            }
            "OR" | "or" => evaluate_or(entries, facts, observations, depth + 1),
            // NOT is NOR over its children; NOT={AND={...}} is NAND.
            // Literal NOR is not an alias: it names the Norway country scope.
            "NOT" | "not" => evaluate_or(entries, facts, observations, depth + 1).negate(),
            _ => Truth::Unknown,
        };
    }
    let Value::Atom(arg) = value else {
        return Truth::Unknown;
    };
    if key == "date" {
        return compare_date(facts.observed_date, op, arg);
    }
    if facts.scope == Scope::Country {
        match key.as_str() {
            "has_political_power" => {
                return political_power(observations.country_political_power, op, arg);
            }
            "has_stability" => return ratio(facts.country.stability, op, arg),
            "has_war_support" => return ratio(facts.country.war_support, op, arg),
            "has_manpower" => return unsigned_count(facts.country.manpower, op, arg),
            "amount_research_slots" => {
                return unsigned_count(facts.country.research_slots, op, arg);
            }
            "num_divisions" => return unsigned_count(facts.country.divisions, op, arg),
            "has_fuel" => return fuel_amount(facts.country.fuel, op, arg),
            "fuel_ratio" => return ratio(facts.country.fuel_ratio, op, arg),
            "surrender_progress" => return ratio(facts.country.surrender_progress, op, arg),
            "num_of_controlled_states" => {
                return unsigned_count(facts.country.controlled_state_count, op, arg);
            }
            "num_of_factories" => return unsigned_count(facts.country.total_factories, op, arg),
            "num_of_civilian_factories" => {
                return unsigned_count(facts.country.civilian_factories, op, arg);
            }
            "num_of_military_factories" => {
                return unsigned_count(facts.country.military_factories, op, arg);
            }
            "num_of_naval_factories" => {
                return unsigned_count(facts.country.naval_factories, op, arg);
            }
            _ => {}
        }
    }
    if op != "=" {
        return Truth::Unknown;
    }
    match key.as_str() {
        "always" => match arg.as_str() {
            "yes" => Truth::True,
            "no" => Truth::False,
            _ => Truth::Unknown,
        },
        "has_dlc" => membership(&facts.dlc, arg),
        "has_global_flag" if literal_symbol(arg) => observations.global_flags.presence(arg),
        "tag" if facts.scope == Scope::Country && tag_literal(arg) => {
            match_text(&facts.country.tag, arg)
        }
        "original_tag" if facts.scope == Scope::Country && tag_literal(arg) => facts
            .country
            .original_tag
            .as_deref()
            .filter(|actual| tag_literal(actual))
            .map(|actual| Truth::from(actual == arg))
            .unwrap_or(Truth::Unknown),
        "has_completed_focus" if facts.scope == Scope::Country && literal_focus_id(arg) => {
            membership(&facts.country.completed_focuses, arg)
        }
        "controls_state" if facts.scope == Scope::Country => literal_state_id(arg)
            .and_then(|id| facts.country.controlled_states.get(&id).copied())
            .map(Truth::from)
            .unwrap_or(Truth::Unknown),
        "has_war" if facts.scope == Scope::Country => observed_yes_no(facts.country.has_war, arg),
        "is_in_faction" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.in_faction, arg)
        }
        "is_faction_leader" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.faction_leader, arg)
        }
        "is_in_faction_with" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.faction_partners, arg)
        }
        "is_subject" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.is_subject, arg)
        }
        "is_subject_of" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.subject_of, arg)
        }
        "has_war_with" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.wars_with, arg)
        }
        "has_capitulated" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.capitulated, arg)
        }
        "is_government_in_exile" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.government_in_exile, arg)
        }
        "has_civil_war" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.civil_war, arg)
        }
        "is_major" if facts.scope == Scope::Country => observed_yes_no(facts.country.major, arg),
        "is_ai" if facts.scope == Scope::Country => {
            observed_yes_no(facts.country.ai_controlled, arg)
        }
        "has_guaranteed" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.guarantees, arg)
        }
        "has_military_access_to" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.military_access_to, arg)
        }
        "has_non_aggression_pact_with" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.non_aggression_pacts, arg)
        }
        "is_neighbor_of" if facts.scope == Scope::Country && tag_literal(arg) => {
            membership(&facts.country.controlled_neighbors, arg)
        }
        "has_government" if facts.scope == Scope::Country => {
            match_text(&facts.country.government, arg)
        }
        "has_cosmetic_tag" if facts.scope == Scope::Country => {
            cosmetic_tag_presence(&facts.country.cosmetic_tag, arg)
        }
        "has_country_flag" if facts.scope == Scope::Country => {
            membership(&facts.country.flags, arg)
        }
        "has_character" if facts.scope == Scope::Country && literal_observed_identifier(arg) => {
            membership(&facts.country.characters, arg)
        }
        "has_idea" if facts.scope == Scope::Country => membership(&facts.country.ideas, arg),
        "has_tech" if facts.scope == Scope::Country => membership(&facts.country.technologies, arg),
        "state" if facts.scope == Scope::State => match (facts.state.id, literal_state_id(arg)) {
            (Some(actual), Some(wanted)) if actual > 0 => Truth::from(actual == wanted),
            _ => Truth::Unknown,
        },
        "is_owned_by" if facts.scope == Scope::State && tag_literal(arg) => {
            match_text(&facts.state.owner, arg)
        }
        "is_fully_controlled_by"
            if facts.scope == Scope::State
                && tag_literal(arg)
                && arg.bytes().any(|b| b.is_ascii_uppercase()) =>
        {
            let observed = &facts.state.fully_controlled_by;
            // A state cannot be fully controlled by several countries at
            // once. Do not choose one contradictory observation.
            if observed.values().filter(|value| **value).take(2).count() > 1 {
                Truth::Unknown
            } else {
                membership(observed, arg)
            }
        }
        "is_core_of" if facts.scope == Scope::State && tag_literal(arg) => {
            membership(&facts.state.cores, arg)
        }
        "is_claimed_by" if facts.scope == Scope::State && tag_literal(arg) => {
            membership(&facts.state.claims, arg)
        }
        "has_state_flag" if facts.scope == Scope::State && literal_symbol(arg) => observations
            .state_flags
            .map_or(Truth::Unknown, |flags| membership(flags, arg)),

        "has_state_category" if facts.scope == Scope::State => {
            match_text(&facts.state.category, arg)
        }
        _ => Truth::Unknown,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::parse;
    fn test(text: &str, facts: &TriggerFacts) -> Truth {
        evaluate(&parse(text).unwrap(), facts)
    }
    fn country() -> TriggerFacts {
        TriggerFacts {
            scope: Scope::Country,
            country: CountryFacts {
                tag: Some("GER".into()),
                government: Some("fascism".into()),
                stability: Some(0.7),
                war_support: Some(0.25),
                flags: BTreeMap::from([("active".into(), true), ("cleared".into(), false)]),
                ideas: BTreeMap::from([("idea_a".into(), true)]),
                technologies: BTreeMap::from([("tech_a".into(), false)]),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn boolean_logic_uses_three_values() {
        let f = TriggerFacts::default();
        assert_eq!(test("always=yes", &f), Truth::True);
        assert_eq!(test("unknown=yes always=no", &f), Truth::False);
        assert_eq!(test("OR={unknown=yes always=yes}", &f), Truth::True);
        assert_eq!(test("OR={unknown=yes always=no}", &f), Truth::Unknown);
        assert_eq!(test("AND={unknown=yes always=yes}", &f), Truth::Unknown);
    }
    #[test]
    fn hoi4_not_negates_each_child_not_conjunction() {
        let f = TriggerFacts::default();
        assert_eq!(test("NOT={always=yes always=no}", &f), Truth::False);
        assert_eq!(test("NOT={always=no always=no}", &f), Truth::True);
        assert_eq!(test("NOT={AND={always=yes always=no}}", &f), Truth::True);
        assert_eq!(test("NOT={unknown=yes always=no}", &f), Truth::Unknown);
    }
    #[test]
    fn norway_country_scope_is_not_nor_operator() {
        let f = country();
        assert_eq!(test("NOR={always=yes}", &f), Truth::Unknown);
        assert_eq!(test("NOR={always=no}", &f), Truth::Unknown);
        assert_eq!(test("ROOT={always=yes}", &f), Truth::Unknown);
    }
    #[test]
    fn country_facts_match_exact_names_and_explicit_memberships() {
        let f = country();
        assert_eq!(
            test(
                "tag=GER has_government=fascism has_country_flag=active has_idea=idea_a",
                &f
            ),
            Truth::True
        );
        assert_eq!(test("tag=FRA", &f), Truth::False);
        assert_eq!(test("tag=ROOT", &f), Truth::Unknown);
        assert_eq!(test("has_country_flag=cleared", &f), Truth::False);
        assert_eq!(test("has_country_flag=missing", &f), Truth::Unknown);
        assert_eq!(test("NOT={has_tech=tech_a}", &f), Truth::True);
        assert_eq!(
            test("has_country_flag={flag=active value=2}", &f),
            Truth::Unknown
        );
    }
    #[test]
    fn documented_numeric_comparisons_and_invalid_inputs() {
        let f = country();
        assert_eq!(
            test("has_stability > 0.6 has_war_support < 0.3", &f),
            Truth::True
        );
        assert_eq!(test("has_stability < 0.7", &f), Truth::False);
        assert_eq!(test("has_stability > NaN", &f), Truth::Unknown);
        assert_eq!(test("has_war_support > some_variable", &f), Truth::Unknown);
        assert_eq!(test("has_stability=0.7", &f), Truth::Unknown);
    }
    #[test]
    fn state_scope_and_unresolved_targets() {
        let f = TriggerFacts {
            scope: Scope::State,
            state: StateFacts {
                id: Some(666),
                owner: Some("POL".into()),
                category: Some("town".into()),
                cores: BTreeMap::from([("POL".into(), true), ("GER".into(), false)]),
                claims: BTreeMap::from([("GER".into(), true)]),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            test(
                "is_owned_by=POL has_state_category=town is_core_of=POL is_claimed_by=GER",
                &f
            ),
            Truth::True
        );
        assert_eq!(test("is_core_of=GER", &f), Truth::False);
        assert_eq!(test("is_core_of=FRA", &f), Truth::Unknown);
        assert_eq!(test("is_owned_by=OWNER", &f), Truth::Unknown);
        assert_eq!(test("tag=POL", &f), Truth::Unknown);
    }
    #[test]
    fn state_id_requires_positive_literals_and_state_scope() {
        let mut f = TriggerFacts {
            scope: Scope::State,
            ..Default::default()
        };
        assert_eq!(test("state=666", &f), Truth::Unknown);
        f.state.id = Some(666);
        assert_eq!(test("state=666", &f), Truth::True);
        assert_eq!(test("state=918", &f), Truth::False);
        for unknown in [
            "state=ROOT",
            "state=0",
            "state=-1",
            "state=+666",
            "state=666.0",
            "state=4294967296",
            "state>666",
            "state={id=666}",
        ] {
            assert_eq!(test(unknown, &f), Truth::Unknown);
        }
        f.scope = Scope::Country;
        assert_eq!(test("state=666", &f), Truth::Unknown);
    }
    #[test]
    fn controls_state_uses_only_explicit_control_not_ownership() {
        let mut f = country();
        f.state.id = Some(144);
        f.state.owner = Some("GER".into());
        assert_eq!(test("controls_state=144", &f), Truth::Unknown);
        f.country.controlled_states.insert(144, false);
        f.country.controlled_states.insert(924, true);
        assert_eq!(test("controls_state=144", &f), Truth::False);
        assert_eq!(test("controls_state=924", &f), Truth::True);
        assert_eq!(test("controls_state=925", &f), Truth::Unknown);
        assert_eq!(test("NOT={controls_state=925}", &f), Truth::Unknown);
        for malformed in [
            "controls_state=CAPITAL",
            "controls_state=0",
            "controls_state=-1",
            "controls_state=144.0",
            "controls_state={144 924}",
            "controls_state>144",
        ] {
            assert_eq!(test(malformed, &f), Truth::Unknown);
        }
        f.scope = Scope::State;
        assert_eq!(test("controls_state=924", &f), Truth::Unknown);
    }
    #[test]
    fn war_requires_explicit_boolean_and_country_scope() {
        let mut f = country();
        assert_eq!(test("has_war=no", &f), Truth::Unknown);
        f.country.has_war = Some(true);
        assert_eq!(test("has_war=yes", &f), Truth::True);
        assert_eq!(test("has_war=no", &f), Truth::False);
        assert_eq!(test("has_war=maybe", &f), Truth::Unknown);
        assert_eq!(test("has_war>yes", &f), Truth::Unknown);
        f.country.has_war = Some(false);
        assert_eq!(test("has_war=no", &f), Truth::True);
        f.scope = Scope::State;
        assert_eq!(test("has_war=no", &f), Truth::Unknown);
    }
    #[test]
    fn war_with_requires_explicit_pairwise_observation() {
        let mut f = country();
        f.country.has_war = Some(true);
        assert_eq!(test("has_war_with=FIN", &f), Truth::Unknown);
        f.country.wars_with.insert("FIN".into(), true);
        f.country.wars_with.insert("SWE".into(), false);
        assert_eq!(test("has_war_with=FIN", &f), Truth::True);
        assert_eq!(test("has_war_with=SWE", &f), Truth::False);
        assert_eq!(test("NOT={has_war_with=SOV}", &f), Truth::Unknown);
        assert_eq!(
            test("OR={has_war_with=SOV has_war_with=FIN}", &f),
            Truth::True
        );
        for malformed in [
            "has_war_with=FROM",
            "has_war_with=ROOT",
            "has_war_with=fin",
            "has_war_with={country=FIN}",
            "has_war_with>FIN",
        ] {
            assert_eq!(test(malformed, &f), Truth::Unknown);
        }
        f.scope = Scope::State;
        assert_eq!(test("has_war_with=FIN", &f), Truth::Unknown);
    }
    #[test]
    fn original_tag_requires_explicit_country_identity() {
        let mut f = country();
        assert_eq!(test("tag=GER original_tag=GER", &f), Truth::Unknown);
        f.country.tag = Some("D01".into());
        f.country.original_tag = Some("GER".into());
        assert_eq!(test("AND={tag=D01 original_tag=GER}", &f), Truth::True);
        assert_eq!(test("original_tag=D01", &f), Truth::False);
        for unknown in [
            "original_tag=ROOT",
            "original_tag=OWNER",
            "original_tag>GER",
            "original_tag={tag=GER}",
        ] {
            assert_eq!(test(unknown, &f), Truth::Unknown);
        }
        f.country.original_tag = Some("invalid".into());
        assert_eq!(test("original_tag=GER", &f), Truth::Unknown);
        f.country.original_tag = Some("GER".into());
        f.scope = Scope::State;
        assert_eq!(test("original_tag=GER", &f), Truth::Unknown);
    }
    #[test]
    fn completed_focus_requires_explicit_observation() {
        let mut f = country();
        assert_eq!(test("has_completed_focus=fixture.1", &f), Truth::Unknown);
        f.country.completed_focuses.insert("fixture.1".into(), true);
        f.country
            .completed_focuses
            .insert("fixture-2".into(), false);
        assert_eq!(test("has_completed_focus=fixture.1", &f), Truth::True);
        assert_eq!(test("has_completed_focus=fixture-2", &f), Truth::False);
        assert_eq!(test("NOT={has_completed_focus=fixture-2}", &f), Truth::True);
        assert_eq!(
            test("NOT={has_completed_focus=unobserved}", &f),
            Truth::Unknown
        );
        f.country.completed_focuses.insert("var:focus".into(), true);
        assert_eq!(test("has_completed_focus=var:focus", &f), Truth::Unknown);
        assert_eq!(
            test("has_completed_focus={focus=fixture.1}", &f),
            Truth::Unknown
        );
        f.scope = Scope::State;
        assert_eq!(test("has_completed_focus=fixture.1", &f), Truth::Unknown);
    }
    fn find<'a>(entries: &'a [Entry], name: &str, atom: &str) -> Option<&'a Entry> {
        entries.iter().find_map(|entry| match entry {
            Entry::Assign {
                key,
                op,
                value: Value::Atom(value),
            } if key == name && op == "=" && value == atom => Some(entry),
            Entry::Assign {
                value: Value::Block(items),
                ..
            }
            | Entry::Bare(Value::Block(items)) => find(items, name, atom),
            _ => None,
        })
    }

    #[test]
    #[ignore = "requires original installation; set HOI4_DIR"]
    fn original_danish_country_identity_and_focus_predicates() {
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let docs =
            std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
        let registry = crate::registry::parse_registry(&docs, "Triggers");
        for key in ["original_tag", "has_completed_focus"] {
            assert!(registry.commands[key].contains("COUNTRY"));
        }
        let text = std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap();
        let entries = parse(&text).unwrap();
        let identity = find(&entries, "original_tag", "DEN").unwrap();
        let focus = find(&entries, "has_completed_focus", "DEN_seek_independence").unwrap();
        let mut facts = country();
        facts.country.tag = Some("D01".into());
        assert_eq!(evaluate_entry(identity, &facts), Truth::Unknown);
        assert_eq!(evaluate_entry(focus, &facts), Truth::Unknown);
        facts.country.original_tag = Some("DEN".into());
        facts
            .country
            .completed_focuses
            .insert("DEN_seek_independence".into(), true);
        assert_eq!(evaluate_entry(identity, &facts), Truth::True);
        assert_eq!(evaluate_entry(focus, &facts), Truth::True);
        facts.country.original_tag = Some("GER".into());
        facts
            .country
            .completed_focuses
            .insert("DEN_seek_independence".into(), false);
        assert_eq!(evaluate_entry(identity, &facts), Truth::False);
        assert_eq!(evaluate_entry(focus, &facts), Truth::False);
    }
    #[test]
    #[ignore = "requires original installation; set HOI4_DIR"]
    fn original_finnish_literal_state_predicate_uses_snapshot_id() {
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let docs =
            std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
        assert!(
            crate::registry::parse_registry(&docs, "Triggers").commands["state"].contains("STATE")
        );
        let text = std::fs::read_to_string(root.join("events/AAT_Finland.txt")).unwrap();
        let entries = parse(&text).unwrap();
        let observed = find(&entries, "state", "666").unwrap();
        let other = find(&entries, "state", "918").unwrap();
        let text =
            std::fs::read_to_string(root.join("history/states/666-Norrnorrland.txt")).unwrap();
        let state =
            crate::history::read_state_snapshot(&text, crate::history::Date(1936, 1, 1)).unwrap();
        let facts = crate::facts::state_facts(&state);
        assert_eq!(facts.state.id, Some(666));
        assert_eq!(evaluate_entry(observed, &facts), Truth::True);
        assert_eq!(evaluate_entry(other, &facts), Truth::False);
    }
    #[test]
    #[ignore = "requires original installation; set HOI4_DIR"]
    fn original_swedish_control_and_war_predicates() {
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let docs =
            std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
        let registry = crate::registry::parse_registry(&docs, "Triggers");
        for key in ["controls_state", "has_war"] {
            assert!(registry.commands[key].contains("COUNTRY"));
        }
        let source = std::fs::read_to_string(root.join("events/AAT_Sweden.txt")).unwrap();
        let entries = parse(&source).unwrap();
        let a = find(&entries, "controls_state", "144").unwrap();
        let b = find(&entries, "controls_state", "924").unwrap();
        let wartime = find(&entries, "has_war", "yes").unwrap();
        let peacetime = find(&entries, "has_war", "no").unwrap();
        let mut facts = country();
        for entry in [a, b, wartime, peacetime] {
            assert_eq!(evaluate_entry(entry, &facts), Truth::Unknown);
        }
        facts.country.controlled_states.insert(144, true);
        facts.country.controlled_states.insert(924, false);
        facts.country.has_war = Some(true);
        assert_eq!(evaluate_entry(a, &facts), Truth::True);
        assert_eq!(evaluate_entry(b, &facts), Truth::False);
        assert_eq!(evaluate_entry(wartime, &facts), Truth::True);
        assert_eq!(evaluate_entry(peacetime, &facts), Truth::False);
        facts.country.has_war = Some(false);
        assert_eq!(evaluate_entry(peacetime, &facts), Truth::True);
    }
    #[test]
    #[ignore = "requires original installation; set HOI4_DIR"]
    fn original_scandinavian_literal_war_relation_predicates() {
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let docs =
            std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
        assert!(
            crate::registry::parse_registry(&docs, "Triggers").commands["has_war_with"]
                .contains("COUNTRY")
        );
        let source = std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap();
        let entries = parse(&source).unwrap();
        let swedish = std::fs::read_to_string(root.join("events/AAT_Sweden.txt")).unwrap();
        let swedish_entries = parse(&swedish).unwrap();
        let fin = find(&swedish_entries, "has_war_with", "FIN").unwrap();
        let swe = find(&swedish_entries, "has_war_with", "SWE").unwrap();
        let from = find(&entries, "has_war_with", "FROM").unwrap();
        let mut facts = country();
        facts.country.has_war = Some(true);
        assert_eq!(evaluate_entry(fin, &facts), Truth::Unknown);
        assert_eq!(evaluate_entry(swe, &facts), Truth::Unknown);
        facts.country.wars_with.insert("FIN".into(), true);
        facts.country.wars_with.insert("SWE".into(), false);
        assert_eq!(evaluate_entry(fin, &facts), Truth::True);
        assert_eq!(evaluate_entry(swe, &facts), Truth::False);
        assert_eq!(evaluate_entry(from, &facts), Truth::Unknown);
    }
    #[test]
    fn dlc_is_explicit_only() {
        let mut f = country();
        assert_eq!(test("NOT={has_dlc=\"La Resistance\"}", &f), Truth::Unknown);
        f.dlc.insert("La Resistance".into(), false);
        assert_eq!(test("NOT={has_dlc=\"La Resistance\"}", &f), Truth::True);
    }
    #[test]
    fn unsupported_shapes_are_unresolved() {
        let f = country();
        assert_eq!(test("always > yes", &f), Truth::Unknown);
        assert_eq!(test("always=maybe", &f), Truth::Unknown);
        assert_eq!(test("AND=no", &f), Truth::Unknown);
        assert_eq!(test("unknown=foo", &f), Truth::Unknown);
    }
    #[test]
    #[ignore = "requires original installation; set HOI4_DIR"]
    fn reads_original_country_trigger() {
        use crate::script::Value;
        let root = std::env::var_os("HOI4_DIR").unwrap();
        let original =
            std::path::PathBuf::from(root).join("common/ai_strategy/GER_operation_strats.txt");
        let entries = parse(&std::fs::read_to_string(original).unwrap()).unwrap();
        let op = entries
            .iter()
            .find_map(|e| {
                if let Entry::Assign {
                    key,
                    value: Value::Block(b),
                    ..
                } = e
                {
                    (key == "GER_collaboration_on_NOR").then_some(b)
                } else {
                    None
                }
            })
            .unwrap();
        let allowed = op
            .iter()
            .find_map(|e| {
                if let Entry::Assign {
                    key,
                    value: Value::Block(b),
                    ..
                } = e
                {
                    (key == "allowed").then_some(b)
                } else {
                    None
                }
            })
            .unwrap();
        let mut f = country();
        assert_eq!(evaluate(allowed, &f), Truth::True);
        f.country.tag = Some("FRA".into());
        assert_eq!(evaluate(allowed, &f), Truth::False);
    }
}
