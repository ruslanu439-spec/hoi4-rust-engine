//! Original HOI4 decision definitions. This is a read-only catalog, not a
//! simulation of activation, targeting, or mission scheduling. An explicit
//! zero-cost and caller-confirmed political-power cost previews project a
//! bounded subset on cloned facts.
use crate::{
    effects::{HaltReason, RuntimeFacts, execute, execute_with_global_flags},
    script::{Entry, Value, parse},
    triggers::{Scope, TriggerFacts, Truth, evaluate},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinitionKind {
    Category,
    Decision,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileCounts {
    pub attempted: usize,
    pub parsed: usize,
    pub non_utf8: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub categories: FileCounts,
    pub decisions: FileCounts,
    pub category_definitions: usize,
    pub category_ids: usize,
    pub decision_definitions: usize,
    /// Unique (category ID, decision ID) pairs, not globally unique decision IDs.
    pub decision_ids: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiagnosticKind {
    Io,
    Encoding,
    Parse,
    Structure,
    DuplicateCategory,
    DuplicateDecision,
    UndeclaredCategory,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub source: PathBuf,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Declaration<T> {
    Absent,
    Literal(T),
    /// Multiple, dynamic, or unsupported declarations; the AST is retained.
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Allowed,
    Visible,
    Available,
}

impl Gate {
    fn field(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Visible => "visible",
            Self::Available => "available",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GateDeclaration<'a> {
    Absent,
    Block(&'a [Entry]),
    Unresolved,
}

impl GateDeclaration<'_> {
    fn evaluate(&self, facts: &TriggerFacts) -> Truth {
        if facts.scope != Scope::Country {
            return Truth::Unknown;
        }
        match self {
            Self::Absent => Truth::True,
            Self::Block(entries) => evaluate(entries, facts),
            Self::Unresolved => Truth::Unknown,
        }
    }
}

#[derive(Debug)]
pub struct CategoryDefinition {
    pub id: String,
    /// Relative to the game root for a catalog loaded from disk.
    pub source: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub struct DecisionDefinition {
    pub category: String,
    pub id: String,
    /// Relative to the game root for a catalog loaded from disk.
    pub source: PathBuf,
    pub entries: Vec<Entry>,
}

fn fields<'a>(
    entries: &'a [Entry],
    name: &'a str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + 'a {
    entries.iter().filter_map(move |entry| match entry {
        Entry::Assign { key, op, value } if key == name => Some((op.as_str(), value)),
        _ => None,
    })
}

fn gate(entries: &[Entry], name: Gate) -> GateDeclaration<'_> {
    let mut fields = fields(entries, name.field());
    match (fields.next(), fields.next()) {
        (None, _) => GateDeclaration::Absent,
        (Some(("=", Value::Block(entries))), None) => GateDeclaration::Block(entries),
        _ => GateDeclaration::Unresolved,
    }
}

fn literal<T>(
    entries: &[Entry],
    name: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Declaration<T> {
    let mut fields = fields(entries, name);
    match (fields.next(), fields.next()) {
        (None, _) => Declaration::Absent,
        (Some(("=", Value::Atom(value))), None) => parse(value)
            .map(Declaration::Literal)
            .unwrap_or(Declaration::Unresolved),
        _ => Declaration::Unresolved,
    }
}

impl CategoryDefinition {
    pub fn fields<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a Value)> + 'a {
        fields(&self.entries, name)
    }

    pub fn gate(&self, name: Gate) -> GateDeclaration<'_> {
        gate(&self.entries, name)
    }
}

impl DecisionDefinition {
    pub fn fields<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a Value)> + 'a {
        fields(&self.entries, name)
    }

    pub fn gate(&self, name: Gate) -> GateDeclaration<'_> {
        gate(&self.entries, name)
    }

    /// The literal declaration only. No default, adjustment, or charge is inferred.
    pub fn cost(&self) -> Declaration<f64> {
        literal(&self.entries, "cost", |value| {
            value.parse::<f64>().ok().filter(|n| n.is_finite())
        })
    }

    pub fn days_remove(&self) -> Declaration<i64> {
        literal(&self.entries, "days_remove", |value| value.parse().ok())
    }

    pub fn days_re_enable(&self) -> Declaration<i64> {
        literal(&self.entries, "days_re_enable", |value| value.parse().ok())
    }

    pub fn days_mission_timeout(&self) -> Declaration<i64> {
        literal(&self.entries, "days_mission_timeout", |value| {
            value.parse().ok()
        })
    }
}

/// Results of the explicit script blocks, independently of one another.
/// This is not a prediction of which decisions appear or can be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateReport {
    pub category_allowed: Truth,
    pub category_visible: Truth,
    pub decision_allowed: Truth,
    pub decision_visible: Truth,
    pub decision_available: Truth,
}

impl GateReport {
    /// Conjunction of the five reported blocks only, not a gameplay outcome.
    pub fn combined_explicit(self) -> Truth {
        self.category_allowed
            .and(self.category_visible)
            .and(self.decision_allowed)
            .and(self.decision_visible)
            .and(self.decision_available)
    }
}

/// A caller-supplied external observation, not an eligibility prediction.
/// Confirm only when the actual decision's unmodeled availability, timing,
/// target and payment restrictions have been checked by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationObservation {
    Unconfirmed,
    ConfirmedImmediateUntargetedFree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    UnconfirmedActivation,
    WrongScope,
    MissingCountryIdentity,
    MissingCategory,
    AmbiguousCategory,
    MissingDecision,
    AmbiguousDecision,
    GateNotTrue(GateReport),
    UnsupportedCost,
    UnsupportedCategoryField(String),
    UnsupportedDecisionField(String),
    InvalidEffectBlock,
    EffectHalted {
        reason: HaltReason,
        path: Vec<usize>,
    },
}

/// A hypothetical projection only, with source provenance and the effects
/// actually traversed by the bounded executor. The original facts remain
/// unchanged, and no payment, decision unlock, mission, scheduling, modifier,
/// AI selection, or completion state is simulated.
#[derive(Debug)]
pub struct DecisionEffectPreview<'a> {
    pub category: &'a CategoryDefinition,
    pub decision: &'a DecisionDefinition,
    pub gates: GateReport,
    pub effect_entries: &'a [Entry],
    pub projected_facts: RuntimeFacts,
    pub applied: usize,
    pub selected_branches: usize,
}

/// A caller-confirmed political-power charge, never computed from modifiers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoliticalPowerCharge {
    Unknown,
    /// Caller observed the effective charge equals the literal declaration.
    ConfirmedDeclared,
    /// Caller explicitly observed the actual effective charge in points.
    Observed(f64),
}

/// Caller observation of eligibility, immediate untargeted operation, and
/// payment in political power alone. Unknown restrictions cannot be inferred.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaidActivationObservation {
    Unconfirmed,
    ConfirmedImmediateUntargetedPoliticalPower { charge: PoliticalPowerCharge },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaidPreviewError {
    Preview(PreviewError),
    UnknownEffectiveCost,
    InvalidEffectiveCost,
    MissingPoliticalPower,
    InvalidPoliticalPower,
    InsufficientPoliticalPower {
        available_milli: i64,
        required_milli: i64,
    },
    PaymentHalted(HaltReason),
}

impl From<PreviewError> for PaidPreviewError {
    fn from(value: PreviewError) -> Self {
        Self::Preview(value)
    }
}

/// Exact thousandths of political-power points, distinct from the final
/// projected facts after complete_effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoliticalPowerPayment {
    pub declared_cost_milli: i64,
    pub effective_cost_milli: i64,
    pub before_payment_milli: i64,
    pub after_payment_milli: i64,
}

/// Hypothetical payment and bounded effects on cloned facts. Never activates
/// a game decision, charges the caller, or updates global observations.
#[derive(Debug)]
pub struct PaidDecisionEffectPreview<'a> {
    pub category: &'a CategoryDefinition,
    pub decision: &'a DecisionDefinition,
    pub gates: GateReport,
    pub effect_entries: &'a [Entry],
    pub payment: PoliticalPowerPayment,
    pub projected_facts: RuntimeFacts,
    /// Supported complete_effect primitives only, not the payment projection.
    pub applied: usize,
    pub selected_branches: usize,
}

// Same deliberately bounded, exact thousandths representation used by
// the existing effects executor. Positive declarations require literal
// digits, never an exponent or a fractional value rounded by f64.
fn positive_declared_cost_milli(entries: &[Entry]) -> Option<i64> {
    let mut items = fields(entries, "cost");
    let (Some(("=", Value::Atom(value))), None) = (items.next(), items.next()) else {
        return None;
    };
    let (whole, fraction) = match value.split_once('.') {
        Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
        Some(_) => return None,
        None => (value.as_str(), ""),
    };
    if whole.is_empty()
        || whole.len() > 6
        || fraction.len() > 3
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole = whole.parse::<i64>().ok()?;
    let fraction_milli =
        fraction.parse::<i64>().unwrap_or(0) * 10_i64.pow(3 - fraction.len() as u32);
    let milli = whole * 1000 + fraction_milli;
    (milli > 0).then_some(milli)
}

fn observed_milli(value: f64) -> Option<i64> {
    let milli = (value * 1000.0).round() as i64;
    (value.is_finite() && milli.unsigned_abs() <= 999_999_999 && milli as f64 / 1000.0 == value)
        .then_some(milli)
}

/// Use the existing checked stock political-power arithmetic instead of
/// duplicating its game bounds or adding a second payment arithmetic model.
fn pp_effect(milli: i64) -> Entry {
    let absolute = milli.unsigned_abs();
    let sign = if milli < 0 { "-" } else { "" };
    Entry::Assign {
        key: "add_political_power".to_owned(),
        op: "=".to_owned(),
        value: Value::Atom(format!("{sign}{}.{:03}", absolute / 1000, absolute % 1000)),
    }
}

fn observed_gate(
    gate: GateDeclaration<'_>,
    facts: &RuntimeFacts,
    global_flags: Option<&BTreeMap<String, bool>>,
) -> Truth {
    match gate {
        GateDeclaration::Absent => Truth::True,
        GateDeclaration::Unresolved => Truth::Unknown,
        GateDeclaration::Block(entries) => match global_flags {
            Some(observations) => facts.evaluate_with_global_flags(entries, observations),
            None => facts.evaluate(entries),
        },
    }
}

fn explicitly_zero_cost(entries: &[Entry]) -> bool {
    let mut items = fields(entries, "cost");
    let (Some(("=", Value::Atom(value))), None) = (items.next(), items.next()) else {
        return false;
    };
    // Avoid float underflow (e.g. 1e-999) masquerading as exactly zero.
    let zero_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b == b'0');
    match value.split_once('.') {
        Some((whole, fraction)) => zero_digits(whole) && zero_digits(fraction),
        None => zero_digits(value),
    }
}

/// Only this narrowly defined set of presentation and gate fields is
/// acceptable. Reject unknown keys, repeated or malformed declarations
/// instead of silently overlooking lifecycle, targeting or payment effects.
fn validate_fields(entries: &[Entry], category: bool) -> Result<(), PreviewError> {
    let error = |name: &str| {
        if category {
            PreviewError::UnsupportedCategoryField(name.to_owned())
        } else {
            PreviewError::UnsupportedDecisionField(name.to_owned())
        }
    };
    let mut seen = BTreeSet::new();
    for entry in entries {
        let Entry::Assign { key, op, value } = entry else {
            return Err(error("<bare>"));
        };
        let common = matches!(
            key.as_str(),
            "name" | "desc" | "icon" | "priority" | "allowed" | "visible"
        );
        let supported = common
            || if category {
                matches!(key.as_str(), "picture" | "visible_when_empty")
            } else {
                matches!(
                    key.as_str(),
                    "available" | "cost" | "complete_effect" | "ai_will_do" | "fire_only_once"
                )
            };
        if op != "=" || !supported || !seen.insert(key.as_str()) {
            return Err(error(key));
        }
        if matches!(key.as_str(), "fire_only_once" | "visible_when_empty")
            && !matches!(value, Value::Atom(v) if matches!(v.as_str(), "yes" | "no"))
        {
            return Err(error(key));
        }
        if key == "ai_will_do" && !matches!(value, Value::Block(_)) {
            return Err(error(key));
        }
    }
    Ok(())
}

pub type DecisionIndex = BTreeMap<String, Vec<DecisionDefinition>>;

#[derive(Debug, Default)]
pub struct Catalog {
    categories: BTreeMap<String, Vec<CategoryDefinition>>,
    decisions: BTreeMap<String, DecisionIndex>,
    category_files: FileCounts,
    decision_files: FileCounts,
    diagnostics: Vec<Diagnostic>,
}

impl Catalog {
    /// Read explicitly scoped script folders (non-recursive); never touches game state.
    pub fn load_original(root: &Path) -> Result<Self, String> {
        let mut catalog = Self::default();
        for (kind, relative) in [
            (DefinitionKind::Category, "common/decisions/categories"),
            (DefinitionKind::Decision, "common/decisions"),
        ] {
            let folder = root.join(relative);
            let dir = fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            let mut paths = Vec::new();
            for entry in dir {
                let entry = entry.map_err(|e| format!("{}: {e}", folder.display()))?;
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
                    && entry
                        .file_type()
                        .map_err(|e| format!("{}: {e}", path.display()))?
                        .is_file()
                {
                    paths.push(path);
                }
            }
            paths.sort();
            for path in paths {
                let source = path.strip_prefix(root).unwrap_or(&path);
                match fs::read(&path) {
                    Ok(bytes) => match std::str::from_utf8(&bytes) {
                        Ok(text) => catalog.add_source(kind, source, text),
                        Err(error) => {
                            let counts = catalog.file_counts_mut(kind);
                            counts.attempted += 1;
                            counts.non_utf8 += 1;
                            catalog.diagnostic(DiagnosticKind::Encoding, source, error.to_string());
                        }
                    },
                    Err(error) => {
                        catalog.file_counts_mut(kind).attempted += 1;
                        catalog.diagnostic(DiagnosticKind::Io, source, error.to_string());
                    }
                }
            }
        }
        catalog.finish_index();
        Ok(catalog)
    }

    pub fn categories(&self) -> &BTreeMap<String, Vec<CategoryDefinition>> {
        &self.categories
    }

    pub fn decisions(&self) -> &BTreeMap<String, DecisionIndex> {
        &self.decisions
    }

    pub fn decisions_in(&self, category: &str) -> &DecisionIndex {
        static EMPTY: DecisionIndex = BTreeMap::new();
        self.decisions.get(category).unwrap_or(&EMPTY)
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn diagnostic_counts(&self) -> BTreeMap<DiagnosticKind, usize> {
        let mut counts = BTreeMap::new();
        for diagnostic in &self.diagnostics {
            *counts.entry(diagnostic.kind).or_default() += 1;
        }
        counts
    }

    pub fn counts(&self) -> Counts {
        Counts {
            categories: self.category_files,
            decisions: self.decision_files,
            category_definitions: self.categories.values().map(Vec::len).sum(),
            category_ids: self.categories.len(),
            decision_definitions: self
                .decisions
                .values()
                .flat_map(|entries| entries.values().map(Vec::len))
                .sum(),
            decision_ids: self.decisions.values().map(BTreeMap::len).sum(),
        }
    }

    /// Missing decisions return None. Duplicate IDs and missing/duplicate category
    /// definitions produce unknowns rather than guessing which definition is active.
    /// No implicit scope, target FROM, category display rules, unlock state or cost.
    pub fn evaluate_gates(
        &self,
        category: &str,
        decision: &str,
        facts: &TriggerFacts,
    ) -> Option<GateReport> {
        let definitions = self.decisions.get(category)?.get(decision)?;
        let category_gate = |name| match self.categories.get(category).map(Vec::as_slice) {
            Some([definition]) => definition.gate(name).evaluate(facts),
            _ => Truth::Unknown,
        };
        let decision_gate = |name| match definitions.as_slice() {
            [definition] => definition.gate(name).evaluate(facts),
            _ => Truth::Unknown,
        };
        Some(GateReport {
            category_allowed: category_gate(Gate::Allowed),
            category_visible: category_gate(Gate::Visible),
            decision_allowed: decision_gate(Gate::Allowed),
            decision_visible: decision_gate(Gate::Visible),
            decision_available: decision_gate(Gate::Available),
        })
    }

    /// Preview an explicitly chosen immediate, untargeted, zero-cost decision.
    /// The installed decision documentation distinguishes allowed/visible/
    /// available checks and separate target scopes; we accept no target,
    /// delayed, modifier, dynamic-cost or other lifecycle declarations.
    ///
    /// Recheck all five supported gate blocks on current explicit facts,
    /// without modeling the actual game's check cadence. The caller must
    /// independently confirm eligibility, a zero effective charge and the
    /// lack of unmodeled activation restrictions. Even then the result is
    /// only a read-only complete_effect projection, never activation.
    pub fn preview_complete_effects<'a>(
        &'a self,
        category_id: &str,
        decision_id: &str,
        facts: &RuntimeFacts,
        observation: ActivationObservation,
    ) -> Result<DecisionEffectPreview<'a>, PreviewError> {
        if observation != ActivationObservation::ConfirmedImmediateUntargetedFree {
            return Err(PreviewError::UnconfirmedActivation);
        }
        if facts.triggers.scope != Scope::Country {
            return Err(PreviewError::WrongScope);
        }
        if !facts.triggers.country.tag.as_deref().is_some_and(|tag| {
            tag.len() == 3
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }) {
            return Err(PreviewError::MissingCountryIdentity);
        }
        let category = match self.categories.get(category_id).map(Vec::as_slice) {
            Some([definition]) => definition,
            Some(_) => return Err(PreviewError::AmbiguousCategory),
            None => return Err(PreviewError::MissingCategory),
        };
        let decision = match self
            .decisions_in(category_id)
            .get(decision_id)
            .map(Vec::as_slice)
        {
            Some([definition]) => definition,
            Some(_) => return Err(PreviewError::AmbiguousDecision),
            None => return Err(PreviewError::MissingDecision),
        };
        let gates = self
            .evaluate_gates(category_id, decision_id, &facts.triggers)
            .ok_or(PreviewError::MissingDecision)?;
        if gates.combined_explicit() != Truth::True {
            return Err(PreviewError::GateNotTrue(gates));
        }
        if !explicitly_zero_cost(&decision.entries) {
            return Err(PreviewError::UnsupportedCost);
        }
        let mut effect_fields = decision.fields("complete_effect");
        let entries = match (effect_fields.next(), effect_fields.next()) {
            (Some(("=", Value::Block(entries))), None) => entries.as_slice(),
            _ => return Err(PreviewError::InvalidEffectBlock),
        };
        validate_fields(&category.entries, true)?;
        validate_fields(&decision.entries, false)?;
        let mut projected_facts = facts.clone();
        let report = execute(entries, &mut projected_facts);
        if let Some(halt) = report.halt {
            return Err(PreviewError::EffectHalted {
                reason: halt.reason,
                path: halt.path,
            });
        }
        Ok(DecisionEffectPreview {
            category,
            decision,
            gates,
            effect_entries: entries,
            projected_facts,
            applied: report.applied,
            selected_branches: report.selected_branches,
        })
    }

    /// Read-only preview of an explicitly confirmed immediate, untargeted
    /// decision whose only effective charge is political power. The stock
    /// tutorial/generic decision UI describe political-power cost, but custom
    /// currencies/cost triggers, timing, modifiers, targeting, AI choices
    /// and completion tracking are outside this bounded subset.
    ///
    /// Recheck the five gates against current explicit runtime observations;
    /// global flags, if supplied, are borrowed read-only. Verify a positive
    /// literal declaration and the caller-observed effective charge. Validate
    /// stock point bounds and affordability, debit a clone, then interpret
    /// supported complete_effect commands. Any halt discards the clone.
    pub fn preview_paid_complete_effects<'a>(
        &'a self,
        category_id: &str,
        decision_id: &str,
        facts: &RuntimeFacts,
        observation: PaidActivationObservation,
        global_flags: Option<&BTreeMap<String, bool>>,
    ) -> Result<PaidDecisionEffectPreview<'a>, PaidPreviewError> {
        let PaidActivationObservation::ConfirmedImmediateUntargetedPoliticalPower { charge } =
            observation
        else {
            return Err(PreviewError::UnconfirmedActivation.into());
        };
        if facts.triggers.scope != Scope::Country {
            return Err(PreviewError::WrongScope.into());
        }
        if !facts.triggers.country.tag.as_deref().is_some_and(|tag| {
            tag.len() == 3
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }) {
            return Err(PreviewError::MissingCountryIdentity.into());
        }
        let category = match self.categories.get(category_id).map(Vec::as_slice) {
            Some([definition]) => definition,
            Some(_) => return Err(PreviewError::AmbiguousCategory.into()),
            None => return Err(PreviewError::MissingCategory.into()),
        };
        let decision = match self
            .decisions_in(category_id)
            .get(decision_id)
            .map(Vec::as_slice)
        {
            Some([definition]) => definition,
            Some(_) => return Err(PreviewError::AmbiguousDecision.into()),
            None => return Err(PreviewError::MissingDecision.into()),
        };
        let gates = GateReport {
            category_allowed: observed_gate(category.gate(Gate::Allowed), facts, global_flags),
            category_visible: observed_gate(category.gate(Gate::Visible), facts, global_flags),
            decision_allowed: observed_gate(decision.gate(Gate::Allowed), facts, global_flags),
            decision_visible: observed_gate(decision.gate(Gate::Visible), facts, global_flags),
            decision_available: observed_gate(decision.gate(Gate::Available), facts, global_flags),
        };
        if gates.combined_explicit() != Truth::True {
            return Err(PreviewError::GateNotTrue(gates).into());
        }
        let declared_milli =
            positive_declared_cost_milli(&decision.entries).ok_or(PreviewError::UnsupportedCost)?;
        let effective_milli = match charge {
            PoliticalPowerCharge::Unknown => return Err(PaidPreviewError::UnknownEffectiveCost),
            PoliticalPowerCharge::ConfirmedDeclared => declared_milli,
            PoliticalPowerCharge::Observed(value) => observed_milli(value)
                .filter(|milli| *milli > 0)
                .ok_or(PaidPreviewError::InvalidEffectiveCost)?,
        };
        let mut effect_fields = decision.fields("complete_effect");
        let entries = match (effect_fields.next(), effect_fields.next()) {
            (Some(("=", Value::Block(entries))), None) => entries.as_slice(),
            _ => return Err(PreviewError::InvalidEffectBlock.into()),
        };
        validate_fields(&category.entries, true)?;
        validate_fields(&decision.entries, false)?;

        let before_milli = observed_milli(
            facts
                .country_political_power
                .ok_or(PaidPreviewError::MissingPoliticalPower)?,
        )
        .ok_or(PaidPreviewError::InvalidPoliticalPower)?;
        let mut projected_facts = facts.clone();
        // A checked zero delta validates the same existing stock-cap bounds
        // even for an otherwise unaffordable observation. No caller mutation.
        let verify_bounds = pp_effect(0);
        if !execute(std::slice::from_ref(&verify_bounds), &mut projected_facts).complete() {
            return Err(PaidPreviewError::InvalidPoliticalPower);
        }
        if before_milli < effective_milli {
            return Err(PaidPreviewError::InsufficientPoliticalPower {
                available_milli: before_milli,
                required_milli: effective_milli,
            });
        }
        // Submit a synthetic, exact debit to the shared effect executor;
        // this is separate from source complete_effect counts/paths.
        let debit = pp_effect(-effective_milli);
        if let Some(halt) = execute(std::slice::from_ref(&debit), &mut projected_facts).halt {
            return Err(PaidPreviewError::PaymentHalted(halt.reason));
        }
        let after_milli = projected_facts
            .country_political_power
            .and_then(observed_milli)
            .ok_or(PaidPreviewError::InvalidPoliticalPower)?;
        if after_milli != before_milli - effective_milli {
            return Err(PaidPreviewError::InvalidPoliticalPower);
        }
        let report = match global_flags {
            Some(observations) => {
                execute_with_global_flags(entries, &mut projected_facts, observations)
            }
            None => execute(entries, &mut projected_facts),
        };
        if let Some(halt) = report.halt {
            return Err(PreviewError::EffectHalted {
                reason: halt.reason,
                path: halt.path,
            }
            .into());
        }
        Ok(PaidDecisionEffectPreview {
            category,
            decision,
            gates,
            effect_entries: entries,
            payment: PoliticalPowerPayment {
                declared_cost_milli: declared_milli,
                effective_cost_milli: effective_milli,
                before_payment_milli: before_milli,
                after_payment_milli: after_milli,
            },
            projected_facts,
            applied: report.applied,
            selected_branches: report.selected_branches,
        })
    }

    fn file_counts_mut(&mut self, kind: DefinitionKind) -> &mut FileCounts {
        match kind {
            DefinitionKind::Category => &mut self.category_files,
            DefinitionKind::Decision => &mut self.decision_files,
        }
    }

    fn diagnostic(&mut self, kind: DiagnosticKind, source: &Path, detail: String) {
        self.diagnostics.push(Diagnostic {
            kind,
            source: source.to_path_buf(),
            detail,
        });
    }

    fn definition_block(
        &mut self,
        entry: Entry,
        source: &Path,
        within: &str,
    ) -> Option<(String, Vec<Entry>)> {
        let detail = match entry {
            Entry::Assign { key, op, value } => {
                // Script constants are not definitions. Any use remains raw in the AST.
                if key.starts_with('@') {
                    return None;
                }
                if op == "=" {
                    if let Value::Block(entries) = value {
                        return Some((key, entries));
                    }
                }
                format!("{within}: expected definition block for {key}")
            }
            Entry::Bare(_) => format!("{within}: unexpected bare value"),
        };
        self.diagnostic(DiagnosticKind::Structure, source, detail);
        None
    }

    pub fn add_source(&mut self, kind: DefinitionKind, source: &Path, text: &str) {
        self.file_counts_mut(kind).attempted += 1;
        let entries = match parse(text) {
            Ok(entries) => entries,
            Err(error) => {
                self.diagnostic(DiagnosticKind::Parse, source, error);
                return;
            }
        };
        self.file_counts_mut(kind).parsed += 1;
        for entry in entries {
            let Some((id, entries)) = self.definition_block(entry, source, "file root") else {
                continue;
            };
            match kind {
                DefinitionKind::Category => {
                    self.categories
                        .entry(id.clone())
                        .or_default()
                        .push(CategoryDefinition {
                            id,
                            source: source.to_path_buf(),
                            entries,
                        });
                }
                DefinitionKind::Decision => {
                    for entry in entries {
                        let Some((decision_id, entries)) =
                            self.definition_block(entry, source, &id)
                        else {
                            continue;
                        };
                        self.decisions
                            .entry(id.clone())
                            .or_default()
                            .entry(decision_id.clone())
                            .or_default()
                            .push(DecisionDefinition {
                                category: id.clone(),
                                id: decision_id,
                                source: source.to_path_buf(),
                                entries,
                            });
                    }
                }
            }
        }
    }

    /// Recompute index-level diagnostics after adding source files. A diagnostic
    /// reports an ambiguity or missing reference, not a proven original game bug.
    pub fn finish_index(&mut self) {
        let mut diagnostics = Vec::new();
        for (id, definitions) in &self.categories {
            if definitions.len() > 1 {
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::DuplicateCategory,
                    source: definitions[0].source.clone(),
                    detail: format!("{id}: {} definitions", definitions.len()),
                });
            }
        }
        for (category, decisions) in &self.decisions {
            if !self.categories.contains_key(category) {
                if let Some(definitions) = decisions.values().next() {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::UndeclaredCategory,
                        source: definitions[0].source.clone(),
                        detail: format!("{category}: no category definition in indexed files"),
                    });
                }
            }
            for (id, definitions) in decisions {
                if definitions.len() > 1 {
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::DuplicateDecision,
                        source: definitions[0].source.clone(),
                        detail: format!("{category}/{id}: {} definitions", definitions.len()),
                    });
                }
            }
        }
        self.diagnostics.retain(|d| {
            !matches!(
                d.kind,
                DiagnosticKind::DuplicateCategory
                    | DiagnosticKind::DuplicateDecision
                    | DiagnosticKind::UndeclaredCategory
            )
        });
        self.diagnostics.extend(diagnostics);
    }
}
