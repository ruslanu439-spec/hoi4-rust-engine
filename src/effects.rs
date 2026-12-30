//! Conservative execution of a documented subset of HOI4 effects.
//!
//! This is an opt-in projection of an AST effect block into one active scope,
//! not a history loader, a database/identity resolver or a reproduction of
//! Clausewitz. The caller must pass a block already eligible for execution;
//! no dates, random effects, events, scope transitions or hooks are run here.
//! Semantics are based on the installed 1.20.2.1 docs (effects_documentation.md
//! and script_concept_documentation.md) and original script idioms.

use crate::{
    script::{Entry, Value},
    triggers::{
        CosmeticTagObservation, GlobalFlagView, Scope, TriggerFacts, Truth,
        evaluate_with_runtime_flag_view, literal_symbol,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// Opaque selected exact IDs from one caller-supplied cosmetic registry.
/// Only the observed direct RGB declaration subset is accepted. No renderer,
/// localization fallback, inherited identity, or arbitrary definition execution.
#[derive(Debug, Clone, Default)]
pub struct VerifiedCosmeticTags(BTreeSet<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CosmeticTagRegistryError {
    InvalidIdentifier,
    DuplicateSelection,
    MissingDefinition,
    DuplicateDefinition,
    InvalidDefinition,
}

fn cosmetic_target_literal(name: &str) -> bool {
    literal_symbol(name)
        && ![
            "ROOT",
            "FROM",
            "PREV",
            "THIS",
            "OWNER",
            "CONTROLLER",
            "CAPITAL",
            "OVERLORD",
            "OCCUPIED",
        ]
        .iter()
        .any(|scope| name.eq_ignore_ascii_case(scope))
}

fn direct_cosmetic_definition(entry: &Entry) -> bool {
    let Some((_, "=", Value::Block(body))) = assign(entry) else {
        return false;
    };
    let mut seen = BTreeSet::new();
    for field in body {
        let Some((name, "=", Value::Tagged(format, components))) = assign(field) else {
            return false;
        };
        if !matches!(name, "color" | "color_ui")
            || format != "rgb"
            || !seen.insert(name)
            || components.len() != 3
        {
            return false;
        }
        if !components.iter().all(|component| matches!(component, Entry::Bare(Value::Atom(number)) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) && number.parse::<u8>().is_ok())) { return false; }
    }
    seen.contains("color")
}

impl VerifiedCosmeticTags {
    /// Caller selects exact identifiers from the parsed, explicitly chosen
    /// cosmetic registry source. The entire selection is validated together;
    /// absent/duplicate/malformed definitions never produce a permission.
    pub fn from_direct_definitions(
        entries: &[Entry],
        selected: &[&str],
    ) -> Result<Self, CosmeticTagRegistryError> {
        use CosmeticTagRegistryError::*;
        let mut verified = BTreeSet::new();
        for &id in selected {
            if !cosmetic_target_literal(id) {
                return Err(InvalidIdentifier);
            }
            if !verified.insert(id.to_owned()) {
                return Err(DuplicateSelection);
            }
            let mut matches = entries.iter().filter(|entry| match entry {
                Entry::Assign { key, .. } => key == id,
                Entry::Bare(Value::Atom(name) | Value::Tagged(name, _)) => name == id,
                _ => false,
            });
            let definition = matches.next().ok_or(MissingDefinition)?;
            if matches.next().is_some() {
                return Err(DuplicateDefinition);
            }
            if !direct_cosmetic_definition(definition) {
                return Err(InvalidDefinition);
            }
        }
        Ok(Self(verified))
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.contains(id)
    }
}

/// Opaque permissions for the narrow stock economic modifier removal subset.
/// The bool records whether an effective stability observation must be
/// invalidated, not the modifier magnitude. No modifier math is performed.
#[derive(Debug, Clone, Default)]
pub struct VerifiedRemovableDynamicModifiers(BTreeMap<String, bool>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicModifierRegistryError {
    InvalidIdentifier,
    DuplicateSelection,
    MissingDefinition,
    DuplicateDefinition,
    InvalidDefinition,
}

fn removal_identifier(id: &str) -> bool {
    cosmetic_target_literal(id)
        && !["RANDOM", "GLOBAL", "VAR", "EVENT_TARGET"]
            .iter()
            .any(|reserved| id.eq_ignore_ascii_case(reserved))
}

fn direct_removable_modifier(entry: &Entry) -> Option<bool> {
    let (_, "=", Value::Block(body)) = assign(entry)? else {
        return None;
    };
    let mut seen = BTreeSet::new();
    let mut modifier_count = 0;
    for field in body {
        let (name, "=", value) = assign(field)? else {
            return None;
        };
        if !seen.insert(name) {
            return None;
        }
        match name {
            "enable" => {
                let Value::Block(conditions) = value else {
                    return None;
                };
                let [condition] = conditions.as_slice() else {
                    return None;
                };
                if !matches!(assign(condition), Some(("always", "=", Value::Atom(yes))) if yes == "yes")
                {
                    return None;
                }
            }
            "icon" => {
                if !atom(value).is_ok_and(removal_identifier) {
                    return None;
                }
            }
            // Witnessed in the exact AST economic recovery definition and
            // documented country fields. No hooks, timed or targeted shape,
            // other modifier fields, or arbitrary math can enter this subset.
            "stability_factor"
            | "consumer_goods_factor"
            | "industrial_capacity_factory"
            | "industrial_capacity_dockyard" => {
                let text = atom(value).ok()?;
                if !removal_identifier(text) && literal(text).is_err() {
                    return None;
                }
                modifier_count += 1;
            }
            _ => return None,
        }
    }
    if !seen.contains("enable") || !seen.contains("icon") || modifier_count == 0 {
        return None;
    }
    Some(seen.contains("stability_factor"))
}

impl VerifiedRemovableDynamicModifiers {
    /// Validates only explicit selected direct definitions in the caller's
    /// registry. Unselected unrelated definitions are not evaluated. This
    /// proves the supported shape, not actual runtime membership or values.
    pub fn from_direct_definitions(
        entries: &[Entry],
        selected: &[&str],
    ) -> Result<Self, DynamicModifierRegistryError> {
        use DynamicModifierRegistryError::*;
        let mut verified = BTreeMap::new();
        for &id in selected {
            if !removal_identifier(id) {
                return Err(InvalidIdentifier);
            }
            if verified.contains_key(id) {
                return Err(DuplicateSelection);
            }
            let mut matching = entries.iter().filter(|entry| match entry {
                Entry::Assign { key, .. } => key == id,
                Entry::Bare(Value::Atom(name) | Value::Tagged(name, _)) => name == id,
                _ => false,
            });
            let definition = matching.next().ok_or(MissingDefinition)?;
            if matching.next().is_some() {
                return Err(DuplicateDefinition);
            }
            let invalidate_stability =
                direct_removable_modifier(definition).ok_or(InvalidDefinition)?;
            verified.insert(id.to_owned(), invalidate_stability);
        }
        Ok(Self(verified))
    }
}

/// A caller-confirmed exact recipient/type/producer bucket, separate from
/// abstract production credits, aggregate equipment counts or custom variants.
/// Entries cannot be inserted without the validated observation API.
#[derive(Debug, Clone, Default)]
pub struct EquipmentStockBuckets(BTreeMap<(String, String, String), u64>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentStockObservationError {
    WrongOrUnknownScope,
    InvalidIdentity,
    UnconfirmedBucket,
    UnverifiedEquipment,
    DuplicateBucket,
}

fn equipment_stock_tag(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && tag.bytes().any(|b| b.is_ascii_uppercase())
}

fn equipment_stock_type(id: &str) -> bool {
    literal_symbol(id)
        && ![
            "ROOT",
            "FROM",
            "PREV",
            "THIS",
            "OWNER",
            "CONTROLLER",
            "CAPITAL",
            "OCCUPIED",
            "OVERLORD",
        ]
        .iter()
        .any(|scope| id.eq_ignore_ascii_case(scope))
}

/// Facts for the same scope throughout a single execution call. A missing map
/// entry is unknown, not zero or false; stored negative flags are known absent.
#[derive(Debug, Clone, Default)]
pub struct RuntimeFacts {
    /// Country political power in points, explicitly supplied by the caller.
    /// Unknown by default; no history/bookmark initialization is inferred.
    pub country_political_power: Option<f64>,
    pub triggers: TriggerFacts,
    /// State-scoped flag presence; explicit clears are represented by false.
    pub state_flags: BTreeMap<String, bool>,
    /// Unqualified persistent variables in this scope only.
    pub variables: BTreeMap<String, f64>,
    /// Idea identifiers that the caller has verified have no addition/removal
    /// hooks or other side effects on the modeled facts. An unverified idea
    /// halts execution; stock ideas can contain arbitrary scripted hooks.
    pub verified_ideas: BTreeSet<String>,
    /// Explicit validated cosmetic IDs, independent of observed country identity.
    pub verified_cosmetic_tags: VerifiedCosmeticTags,
    /// Selected verified economic modifier definitions; membership is independent.
    pub verified_removable_dynamic_modifiers: VerifiedRemovableDynamicModifiers,
    /// Opaque explicitly witnessed equipment stock quantities; intentionally not a production book.
    pub equipment_stock_buckets: EquipmentStockBuckets,
}

impl RuntimeFacts {
    /// Register one known count only after the caller confirms the exact
    /// recipient/concrete equipment type/producer bucket exists and is the
    /// selected stock target; no custom design, archetype or wildcard matching.
    /// This does not confirm country registry membership (the world wrapper
    /// performs that independent check), availability or actual game stock.
    pub fn observe_confirmed_equipment_stock_bucket(
        &mut self,
        catalog: &crate::production::Catalog,
        equipment: &str,
        producer: &str,
        quantity: u64,
        caller_confirmed_exact_bucket: bool,
    ) -> Result<(), EquipmentStockObservationError> {
        use EquipmentStockObservationError::*;
        if self.triggers.scope != Scope::Country {
            return Err(WrongOrUnknownScope);
        }
        let recipient = self
            .triggers
            .country
            .tag
            .as_deref()
            .filter(|tag| equipment_stock_tag(tag))
            .ok_or(InvalidIdentity)?;
        if !equipment_stock_tag(producer) || !equipment_stock_type(equipment) {
            return Err(InvalidIdentity);
        }
        if !caller_confirmed_exact_bucket {
            return Err(UnconfirmedBucket);
        }
        crate::units::declared_equipment_archetype(catalog, equipment)
            .map_err(|_| UnverifiedEquipment)?;
        let key = (
            recipient.to_owned(),
            equipment.to_owned(),
            producer.to_owned(),
        );
        if self.equipment_stock_buckets.0.contains_key(&key) {
            return Err(DuplicateBucket);
        }
        self.equipment_stock_buckets.0.insert(key, quantity);
        Ok(())
    }

    /// Exact current country/type/producer count. Missing means unknown.
    pub fn equipment_stock_bucket(&self, equipment: &str, producer: &str) -> Option<u64> {
        if self.triggers.scope != Scope::Country {
            return None;
        }
        let recipient = self
            .triggers
            .country
            .tag
            .as_deref()
            .filter(|tag| equipment_stock_tag(tag))?;
        self.equipment_stock_buckets
            .0
            .get(&(
                recipient.to_owned(),
                equipment.to_owned(),
                producer.to_owned(),
            ))
            .copied()
    }
    /// Evaluate against current scope facts, canonical state flags and local variables.
    /// Without a world observation map, global flags are unknown.
    pub fn evaluate(&self, entries: &[Entry]) -> Truth {
        self.evaluate_observed(entries, GlobalFlagView::default())
    }

    /// Evaluate with a borrowed, explicit world-global flag observation map.
    /// The observations are never stored in or copied into this scope.
    pub fn evaluate_with_global_flags(
        &self,
        entries: &[Entry],
        global_flags: &BTreeMap<String, bool>,
    ) -> Truth {
        self.evaluate_observed(
            entries,
            GlobalFlagView {
                base: Some(global_flags),
                staged: None,
            },
        )
    }

    fn evaluate_observed(&self, entries: &[Entry], global_flags: GlobalFlagView<'_>) -> Truth {
        evaluate_with_runtime_flag_view(
            entries,
            &self.triggers,
            &self.state_flags,
            &self.variables,
            self.country_political_power,
            global_flags,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaltReason {
    UnsupportedEffect,
    InvalidShape,
    WrongOrUnknownScope,
    MissingPoliticalPower,
    MissingManpower,
    MissingResearchSlots,
    MissingDynamicModifierObservation,
    MissingEquipmentStockObservation,
    MissingCountryRatio,
    MissingVariableValue,
    UnsupportedNumericValue,
    UnverifiedIdea,
    MissingIdeaObservation,
    UnsupportedIdeaSwap,
    UnverifiedStateCategory,
    UnverifiedCosmeticTag,
    UnknownCondition,
    NestingLimit,
}

#[derive(Debug)]
pub struct Halt<'a> {
    pub reason: HaltReason,
    /// Zero-based source indexes: each intermediate index is a selected
    /// branch or transparent hidden-effect wrapper entry.
    pub path: Vec<usize>,
    /// First source entry that was not executed, followed by its block suffix.
    /// For an unknown condition, contains the undecided branch and alternatives.
    /// This is an audit view, not a standalone block to pass back to execute.
    pub pending: &'a [Entry],
    /// Pending suffixes of enclosing selected branches and hidden-effect
    /// wrappers, nearest first. Never includes unselected alternatives.
    pub continuations: Vec<&'a [Entry]>,
}

#[derive(Debug, Default)]
pub struct ExecutionReport<'a> {
    /// Successfully interpreted primitive commands, including idempotent
    /// ones. Transparent wrappers and presentation-only metadata count zero.
    pub applied: usize,
    /// Selected bodies, even if execution stopped partway through one.
    pub selected_branches: usize,
    pub halt: Option<Halt<'a>>,
}

impl ExecutionReport<'_> {
    pub fn complete(&self) -> bool {
        self.halt.is_none()
    }
}

/// A caller-observed integer draw associated with one exact top-level source
/// effect. Expected variable and bounds are a witness against stale selections.
/// No distribution, seeding, automatic draws or random-list choices are inferred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitIntegerVariableDraw {
    pub block: usize,
    pub entry: usize,
    pub variable: String,
    pub min: i64,
    pub max: i64,
    pub value: i64,
}

#[derive(Debug)]
pub struct IntegerDrawPreview {
    pub projected: RuntimeFacts,
    pub applied: usize,
    pub selected_branches: usize,
    /// Draw witnesses in executed source order, not caller-list order.
    pub draws: Vec<ExplicitIntegerVariableDraw>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegerDrawPreviewError {
    DuplicateDraw {
        block: usize,
        entry: usize,
    },
    MissingDraw {
        block: usize,
        entry: usize,
    },
    UnexpectedDraw {
        block: usize,
        entry: usize,
    },
    WitnessMismatch {
        block: usize,
        entry: usize,
    },
    InvalidShape {
        block: usize,
        entry: usize,
    },
    OutOfRange {
        block: usize,
        entry: usize,
    },
    Halt {
        block: usize,
        path: Vec<usize>,
        reason: HaltReason,
    },
}

fn random_variable_entry(entry: &Entry) -> bool {
    matches!(entry, Entry::Assign { key, .. } if key == "set_variable_to_random")
}

fn exact_random_integer(text: &str) -> Option<i64> {
    let digits = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>()
        .ok()
        .filter(|n| n.unsigned_abs() <= (MAX_SCALED / SCALE) as u64)
}

fn random_integer_shape(entry: &Entry) -> Option<(&str, i64, i64)> {
    let (_, "=", Value::Block(fields)) = assign(entry)? else {
        return None;
    };
    let (mut variable, mut min, mut max, mut integer) = (None, None, None, None);
    for field in fields {
        let (key, "=", value) = assign(field)? else {
            return None;
        };
        let slot = match key {
            "var" => &mut variable,
            "min" => &mut min,
            "max" => &mut max,
            "integer" => &mut integer,
            _ => return None,
        };
        if slot.replace(atom(value).ok()?).is_some() {
            return None;
        }
    }
    let variable = variable.filter(|name| symbol(name))?;
    let min = exact_random_integer(min?)?;
    let max = exact_random_integer(max?)?;
    (integer == Some("yes") && min < max).then_some((variable, min, max))
}

fn execute_integer_draw_segment(
    entries: &[Entry],
    block: usize,
    offset: usize,
    projected: &mut RuntimeFacts,
    applied: &mut usize,
    selected_branches: &mut usize,
) -> Result<(), IntegerDrawPreviewError> {
    let report = execute(entries, projected);
    if let Some(halt) = report.halt {
        let mut path = halt.path;
        if let Some(first) = path.first_mut() {
            *first += offset;
        }
        return Err(IntegerDrawPreviewError::Halt {
            block,
            path,
            reason: halt.reason,
        });
    }
    *applied += report.applied;
    *selected_branches += report.selected_branches;
    Ok(())
}

/// Validate source witnesses without consulting or applying runtime facts.
pub(crate) fn validate_explicit_integer_draws(
    blocks: &[&[Entry]],
    draws: &[ExplicitIntegerVariableDraw],
) -> Result<(), IntegerDrawPreviewError> {
    validated_draws(blocks, draws).map(|_| ())
}

fn validated_draws<'a>(
    blocks: &[&[Entry]],
    draws: &'a [ExplicitIntegerVariableDraw],
) -> Result<BTreeMap<(usize, usize), &'a ExplicitIntegerVariableDraw>, IntegerDrawPreviewError> {
    let mut selected = BTreeMap::new();
    for draw in draws {
        let (block, entry) = (draw.block, draw.entry);
        if selected.insert((block, entry), draw).is_some() {
            return Err(IntegerDrawPreviewError::DuplicateDraw { block, entry });
        }
    }
    for (&(block, entry), draw) in &selected {
        let Some(source) = blocks
            .get(block)
            .and_then(|body| body.get(entry))
            .filter(|e| random_variable_entry(e))
        else {
            return Err(IntegerDrawPreviewError::UnexpectedDraw { block, entry });
        };
        let (variable, min, max) = random_integer_shape(source)
            .ok_or(IntegerDrawPreviewError::InvalidShape { block, entry })?;
        if variable != draw.variable || min != draw.min || max != draw.max {
            return Err(IntegerDrawPreviewError::WitnessMismatch { block, entry });
        }
        if !(min..max).contains(&draw.value) {
            return Err(IntegerDrawPreviewError::OutOfRange { block, entry });
        }
    }
    for (block, body) in blocks.iter().enumerate() {
        for (entry, source) in body.iter().enumerate() {
            if random_variable_entry(source) && !selected.contains_key(&(block, entry)) {
                return Err(IntegerDrawPreviewError::MissingDraw { block, entry });
            }
        }
    }
    Ok(selected)
}

/// Preview complete caller-selected local effect blocks, admitting only the
/// explicitly witnessed top-level integer form of set_variable_to_random:
/// exact var/min/max/integer=yes, documented bounds [min,max). Every direct
/// occurrence needs precisely one matching witness. Nested, scoped, dynamic,
/// fractional, default-bound and other random effects remain unsupported.
///
/// Validate all direct draws before execution. Interpret unchanged source
/// segments in order, with just each random assignment replaced by one exact
/// literal set_variable. No original AST mutation, RNG state, global writes or
/// automatic dispatch. Any invalid draw or ordinary execution halt returns no
/// projected facts. Original path offsets are retained when reporting a halt.
pub fn preview_effect_blocks_with_explicit_integer_draws(
    blocks: &[&[Entry]],
    facts: &RuntimeFacts,
    draws: &[ExplicitIntegerVariableDraw],
) -> Result<IntegerDrawPreview, IntegerDrawPreviewError> {
    let selected = validated_draws(blocks, draws)?;
    let mut projected = facts.clone();
    let mut applied = 0;
    let mut selected_branches = 0;
    let mut receipts = Vec::new();
    for (block, body) in blocks.iter().enumerate() {
        let mut start = 0;
        for (entry, _) in body.iter().enumerate() {
            let Some(draw) = selected.get(&(block, entry)) else {
                continue;
            };
            execute_integer_draw_segment(
                &body[start..entry],
                block,
                start,
                &mut projected,
                &mut applied,
                &mut selected_branches,
            )?;
            let replacement = Entry::Assign {
                key: "set_variable".into(),
                op: "=".into(),
                value: Value::Block(vec![Entry::Assign {
                    key: draw.variable.clone(),
                    op: "=".into(),
                    value: Value::Atom(draw.value.to_string()),
                }]),
            };
            execute_integer_draw_segment(
                std::slice::from_ref(&replacement),
                block,
                entry,
                &mut projected,
                &mut applied,
                &mut selected_branches,
            )?;
            receipts.push((*draw).clone());
            start = entry + 1;
        }
        execute_integer_draw_segment(
            &body[start..],
            block,
            start,
            &mut projected,
            &mut applied,
            &mut selected_branches,
        )?;
    }
    Ok(IntegerDrawPreview {
        projected,
        applied,
        selected_branches,
        draws: receipts,
    })
}
/// Apply only the prefix supported under the supplied runtime facts. Unknown
/// commands or conditions stop the sequence rather than letting possibly stale
/// facts select a later effect. Already applied mutations are not rolled back.
pub fn execute<'a>(entries: &'a [Entry], facts: &mut RuntimeFacts) -> ExecutionReport<'a> {
    execute_observed(
        entries,
        facts,
        GlobalFlagExecution {
            base: None,
            staged: None,
        },
    )
}

/// Project the same supported local effects with immutable world-global flag
/// observations. This read-only legacy API rejects global flag writers.
pub fn execute_with_global_flags<'a>(
    entries: &'a [Entry],
    facts: &mut RuntimeFacts,
    global_flags: &BTreeMap<String, bool>,
) -> ExecutionReport<'a> {
    execute_observed(
        entries,
        facts,
        GlobalFlagExecution {
            base: Some(global_flags),
            staged: None,
        },
    )
}

/// Project with caller-owned staged global writes, sharing the overlay across
/// blocks if needed. On Halt the supported prefix is still in the overlay;
/// the owning transaction must decide whether to commit or discard it.
pub(crate) fn execute_with_global_flag_draft<'a>(
    entries: &'a [Entry],
    facts: &mut RuntimeFacts,
    global_flags: &BTreeMap<String, bool>,
    staged: &mut BTreeMap<String, bool>,
) -> ExecutionReport<'a> {
    execute_observed(
        entries,
        facts,
        GlobalFlagExecution {
            base: Some(global_flags),
            staged: Some(staged),
        },
    )
}

fn execute_observed<'a>(
    entries: &'a [Entry],
    facts: &mut RuntimeFacts,
    mut global_flags: GlobalFlagExecution<'_, '_>,
) -> ExecutionReport<'a> {
    let mut report = ExecutionReport::default();
    report.halt = sequence(
        entries,
        0,
        facts,
        &mut global_flags,
        &mut report,
        &mut Vec::new(),
    );
    report
}

/// Execution context for global flags. Read-only legacy calls have no staged
/// map. Mutable world callers supply a tiny overlay and decide when to commit it.
struct GlobalFlagExecution<'base, 'draft> {
    base: Option<&'base BTreeMap<String, bool>>,
    staged: Option<&'draft mut BTreeMap<String, bool>>,
}
impl GlobalFlagExecution<'_, '_> {
    fn view(&self) -> GlobalFlagView<'_> {
        GlobalFlagView {
            base: self.base,
            staged: self.staged.as_deref(),
        }
    }
}

const MAX_BRANCH_DEPTH: usize = 64;

fn sequence<'a>(
    entries: &'a [Entry],
    offset: usize,
    facts: &mut RuntimeFacts,
    global_flags: &mut GlobalFlagExecution<'_, '_>,
    report: &mut ExecutionReport<'a>,
    parent: &mut Vec<usize>,
) -> Option<Halt<'a>> {
    let mut i = 0;
    while i < entries.len() {
        let pending = |reason, at| {
            let mut path = parent.clone();
            path.push(offset + at);
            Some(Halt {
                reason,
                path,
                pending: &entries[at..],
                continuations: Vec::new(),
            })
        };
        let Some((key, op, value)) = assign(&entries[i]) else {
            return pending(HaltReason::InvalidShape, i);
        };
        if op != "=" {
            return pending(HaltReason::InvalidShape, i);
        }
        let key = control_key(key);
        if matches!(key, "hidden_effect" | "custom_override_tooltip") {
            // Both documented wrappers execute the same-scope body, differing
            // only in presentation, not projected semantics. For the override,
            // preserve original offsets and exclude its exact literal tooltip.
            let Value::Block(body) = value else {
                return pending(HaltReason::InvalidShape, i);
            };
            let (start, end) = if key == "custom_override_tooltip" {
                let Some(bounds) = override_effect_tooltip_body(body) else {
                    return pending(HaltReason::InvalidShape, i);
                };
                bounds
            } else {
                (0, body.len())
            };
            if parent.len() >= MAX_BRANCH_DEPTH {
                return pending(HaltReason::NestingLimit, i);
            }
            parent.push(offset + i);
            let mut halt = sequence(
                &body[start..end],
                start,
                facts,
                global_flags,
                report,
                parent,
            );
            parent.pop();
            if let Some(halt) = halt.as_mut() {
                if i + 1 < entries.len() {
                    halt.continuations.push(&entries[i + 1..]);
                }
            }
            if halt.is_some() {
                return halt;
            }
            i += 1;
            continue;
        }
        if key == "effect_tooltip" {
            // "Shows just tooltip of effects": presentation only. Preserve
            // the opaque AST; never traverse, execute or render its body.
            if !matches!(value, Value::Block(_)) {
                return pending(HaltReason::InvalidShape, i);
            }
            i += 1;
            continue;
        }
        if key == "custom_effect_tooltip" {
            // Admit only the documented simple localization key. Dynamic
            // bindable localization blocks and rendering remain unsupported.
            if !atom(value).is_ok_and(symbol) {
                return pending(HaltReason::InvalidShape, i);
            }
            i += 1;
            continue;
        }
        if key == "if" {
            if parent.len() >= MAX_BRANCH_DEPTH {
                return pending(HaltReason::NestingLimit, i);
            }
            let (end, branches) = match conditional_ladder(entries, i) {
                Ok(ladder) => ladder,
                Err(reason) => return pending(reason, i),
            };

            let mut selected = None;
            for (index, body, limit) in branches {
                match limit.map_or(Truth::True, |(_, entries)| {
                    facts.evaluate_observed(entries, global_flags.view())
                }) {
                    Truth::True => {
                        selected = Some((index, body, limit.map(|(position, _)| position)));
                        break;
                    }
                    Truth::False => {}
                    Truth::Unknown => return pending(HaltReason::UnknownCondition, index),
                }
            }

            if let Some((index, body, limit_index)) = selected {
                report.selected_branches += 1;
                parent.push(offset + index);
                let mut halt = if let Some(limit_index) = limit_index {
                    let after_limit = &body[limit_index + 1..];
                    match sequence(&body[..limit_index], 0, facts, global_flags, report, parent) {
                        Some(mut halt) => {
                            if !after_limit.is_empty() {
                                halt.continuations.push(after_limit);
                            }
                            Some(halt)
                        }
                        None => sequence(
                            after_limit,
                            limit_index + 1,
                            facts,
                            global_flags,
                            report,
                            parent,
                        ),
                    }
                } else {
                    sequence(body, 0, facts, global_flags, report, parent)
                };
                parent.pop();
                if let Some(halt) = halt.as_mut() {
                    if end < entries.len() {
                        halt.continuations.push(&entries[end..]);
                    }
                }
                if halt.is_some() {
                    return halt;
                }
            }
            i = end;
        } else {
            if let Err(reason) = primitive(key, value, facts, global_flags.staged.as_deref_mut()) {
                return pending(reason, i);
            }
            report.applied += 1;
            i += 1;
        }
    }
    None
}

/// Exact documented literal-tooltip effect wrapper subset. Stock uses the
/// tooltip metadata at either boundary; a middle placement could split a
/// conditional ladder, so it and other ambiguous/malformed forms are deferred.
/// The returned half-open executable body preserves original AST indexes.
pub(crate) fn override_effect_tooltip_body(body: &[Entry]) -> Option<(usize, usize)> {
    if body.len() < 2 {
        return None;
    }
    let mut tooltip = None;
    for (position, entry) in body.iter().enumerate() {
        match entry {
            Entry::Assign { key, op, value } if key.eq_ignore_ascii_case("tooltip") => {
                if key != "tooltip"
                    || op != "="
                    || !atom(value).is_ok_and(|id| {
                        symbol(id)
                            && !matches!(
                                id,
                                "ROOT" | "FROM" | "PREV" | "THIS" | "OWNER" | "CONTROLLER"
                            )
                    })
                    || tooltip.replace(position).is_some()
                {
                    return None;
                }
            }
            // The effect has no not_tooltip field (unlike predicate wrappers).
            Entry::Assign { key, .. } if key.eq_ignore_ascii_case("not_tooltip") => return None,
            Entry::Assign { .. } => {}
            // A bare or tagged child is not an executable effect assignment,
            // including malformed bare tooltip metadata.
            _ => return None,
        }
    }
    let position = tooltip?;
    if position == 0 {
        Some((1, body.len()))
    } else if position + 1 == body.len() {
        Some((0, position))
    } else {
        None
    }
}
/// The exact structural ladder accepted by the local effect interpreter.
/// Scoped execution reuses this shape check but evaluates the guards against
/// its own currently staged observations.
pub(crate) type ConditionalBranch<'a> = (usize, &'a [Entry], Option<(usize, &'a [Entry])>);

pub(crate) fn conditional_ladder(
    entries: &[Entry],
    start: usize,
) -> Result<(usize, Vec<ConditionalBranch<'_>>), HaltReason> {
    if !matches!(entries.get(start).and_then(assign), Some((key, "=", Value::Block(_))) if control_key(key) == "if")
    {
        return Err(HaltReason::InvalidShape);
    }
    let mut end = start + 1;
    while entries
        .get(end)
        .and_then(assign)
        .is_some_and(|(key, _, _)| matches!(control_key(key), "else_if" | "else"))
    {
        end += 1;
    }
    let mut branches = Vec::new();
    for index in start..end {
        let (key, op, value) = assign(&entries[index]).ok_or(HaltReason::InvalidShape)?;
        let key = control_key(key);
        if op != "=" || (key == "else" && index + 1 != end) {
            return Err(HaltReason::InvalidShape);
        }
        let Value::Block(body) = value else {
            return Err(HaltReason::InvalidShape);
        };
        // Preserve the existing rejection of orphan alternatives and uppercase
        // LIMIT even when an earlier predicate would make this arm unreachable.
        if has_orphan_alternative(body)
            || body
                .iter()
                .any(|entry| assign(entry).is_some_and(|(name, _, _)| name == "LIMIT"))
        {
            return Err(HaltReason::InvalidShape);
        }
        if key == "else" {
            if body.iter().any(is_limit) {
                return Err(HaltReason::InvalidShape);
            }
            branches.push((index, body.as_slice(), None));
        } else {
            let mut limits = body.iter().enumerate().filter(|(_, entry)| is_limit(entry));
            let Some((
                limit_index,
                Entry::Assign {
                    op,
                    value: Value::Block(limit),
                    ..
                },
            )) = limits.next()
            else {
                return Err(HaltReason::InvalidShape);
            };
            if op != "=" || limits.next().is_some() {
                return Err(HaltReason::InvalidShape);
            }
            branches.push((
                index,
                body.as_slice(),
                Some((limit_index, limit.as_slice())),
            ));
        }
    }
    Ok((end, branches))
}

fn assign(entry: &Entry) -> Option<(&str, &str, &Value)> {
    match entry {
        Entry::Assign { key, op, value } => Some((key, op, value)),
        _ => None,
    }
}

// Exact observed stock aliases in common/on_actions and events. Arbitrary
// effect keys, scope tags, variables and symbol identifiers remain untouched.
// The installed scripts use lowercase "limit"; uppercase LIMIT is not
// admitted as an alias without independent evidence.
fn control_key(key: &str) -> &str {
    match key {
        "IF" => "if",
        "ELSE_IF" => "else_if",
        "ELSE" => "else",
        _ => key,
    }
}

fn has_orphan_alternative(entries: &[Entry]) -> bool {
    let mut active = false;
    for entry in entries {
        match assign(entry).map(|(key, _, _)| control_key(key)) {
            Some("if") => active = true,
            Some("else_if") if active => (),
            Some("else") if active => active = false,
            Some("else_if" | "else") => return true,
            _ => active = false,
        }
    }
    false
}

fn is_limit(entry: &Entry) -> bool {
    assign(entry).is_some_and(|(name, _, _)| name == "limit")
}

fn atom(value: &Value) -> Result<&str, HaltReason> {
    match value {
        Value::Atom(arg) => Ok(arg),
        _ => Err(HaltReason::InvalidShape),
    }
}

fn symbol(name: &str) -> bool {
    literal_symbol(name)
}

fn require_scope(actual: Scope, required: Scope) -> Result<(), HaltReason> {
    if actual == required {
        Ok(())
    } else {
        Err(HaltReason::WrongOrUnknownScope)
    }
}

/// Exact controls, wrappers, metadata and primitive names reserved here.
/// Keep this list synchronized with `control_key` and `primitive`; a scripted
/// effect selection must never shadow an existing projected stock command.
pub(crate) fn reserved_projection_effect_name(key: &str) -> bool {
    matches!(
        control_key(key),
        "if" | "else_if"
            | "else"
            | "limit"
            | "LIMIT"
            | "hidden_effect"
            | "custom_override_tooltip"
            | "effect_tooltip"
            | "custom_effect_tooltip"
            | "set_global_flag"
            | "clr_global_flag"
            | "set_country_flag"
            | "clr_country_flag"
            | "set_state_flag"
            | "clr_state_flag"
            | "set_state_category"
            | "drop_cosmetic_tag"
            | "set_cosmetic_tag"
            | "remove_dynamic_modifier"
            | "swap_ideas"
            | "add_ideas"
            | "remove_ideas"
            | "add_core_of"
            | "remove_core_of"
            | "add_claim_by"
            | "remove_claim_by"
            | "add_political_power"
            | "add_manpower"
            | "set_research_slots"
            | "add_research_slot"
            | "add_equipment_to_stockpile"
            | "set_fuel_ratio"
            | "add_stability"
            | "add_war_support"
            | "set_stability"
            | "set_war_support"
            | "round_variable"
            | "clamp_variable"
            | "clear_variable"
            | "set_variable"
            | "add_to_variable"
            | "subtract_from_variable"
            | "multiply_variable"
            | "divide_variable"
    )
}

fn primitive(
    key: &str,
    value: &Value,
    facts: &mut RuntimeFacts,
    global_writes: Option<&mut BTreeMap<String, bool>>,
) -> Result<(), HaltReason> {
    let scope = facts.triggers.scope;
    match key {
        "else" | "else_if" | "limit" => Err(HaltReason::InvalidShape),
        "set_global_flag" | "clr_global_flag" => {
            let writes = global_writes.ok_or(HaltReason::UnsupportedEffect)?;
            let name = atom(value)?;
            if !symbol(name) {
                return Err(HaltReason::InvalidShape);
            }
            writes.insert(name.to_owned(), key == "set_global_flag");
            Ok(())
        }

        "set_country_flag" | "clr_country_flag" | "set_state_flag" | "clr_state_flag" => {
            let country_flag = matches!(key, "set_country_flag" | "clr_country_flag");
            let flags = if country_flag {
                require_scope(scope, Scope::Country)?;
                &mut facts.triggers.country.flags
            } else {
                require_scope(scope, Scope::State)?;
                &mut facts.state_flags
            };
            let name = atom(value)?;
            if !symbol(name) {
                return Err(HaltReason::InvalidShape);
            }
            flags.insert(name.to_owned(), key.starts_with("set_"));
            if country_flag {
                // Even an idempotent write gives no verified age after this
                // command. Do not manufacture a zero-age observation.
                facts.triggers.country.flag_ages.remove(name);
            }
            Ok(())
        }
        "remove_dynamic_modifier" => {
            let Value::Block(entries) = value else {
                return Err(HaltReason::InvalidShape);
            };
            let [entry] = entries.as_slice() else {
                return Err(HaltReason::InvalidShape);
            };
            let Some(("modifier", "=", Value::Atom(id))) = assign(entry) else {
                return Err(HaltReason::InvalidShape);
            };
            if !removal_identifier(id) {
                return Err(HaltReason::InvalidShape);
            }
            // No registry witness: original unsupported behavior remains.
            let invalidate_stability = facts
                .verified_removable_dynamic_modifiers
                .0
                .get(id)
                .copied()
                .ok_or(HaltReason::UnsupportedEffect)?;
            require_scope(scope, Scope::Country)?;
            let presence = facts
                .triggers
                .country
                .dynamic_modifiers
                .get_mut(id)
                .filter(|known| **known)
                .ok_or(HaltReason::MissingDynamicModifierObservation)?;
            *presence = false;
            if invalidate_stability {
                // The selected verified definition affects effective stability;
                // without actual modifier calculation the old value is stale.
                facts.triggers.country.stability = None;
            }
            Ok(())
        }
        "set_cosmetic_tag" => {
            require_scope(scope, Scope::Country)?;
            let tag = atom(value)?;
            if !cosmetic_target_literal(tag) {
                return Err(HaltReason::InvalidShape);
            }
            if !facts.verified_cosmetic_tags.contains(tag) {
                return Err(HaltReason::UnverifiedCosmeticTag);
            }
            // Projection of the independent cosmetic observation only. Real
            // identity, relations, territory and rendering are not changed.
            facts.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag(tag.to_owned());
            Ok(())
        }
        "drop_cosmetic_tag" => {
            require_scope(scope, Scope::Country)?;
            if atom(value)? != "yes" {
                return Err(HaltReason::InvalidShape);
            }
            // Explicit stock drop affects only the cosmetic tag observation.
            // No real tag, identity, ownership, subject or rendering change.
            facts.triggers.country.cosmetic_tag = CosmeticTagObservation::NoTag;
            Ok(())
        }
        "set_state_category" => {
            require_scope(scope, Scope::State)?;
            let category = atom(value)?;
            if !symbol(category) {
                return Err(HaltReason::InvalidShape);
            }
            // The known stock declaration IDs from common/state_category.
            // Custom category registries and resulting slots/supply are not
            // modeled here; never guess them from a name.
            if !matches!(
                category,
                "city"
                    | "enclave"
                    | "large_city"
                    | "large_island"
                    | "large_town"
                    | "megalopolis"
                    | "metropolis"
                    | "pastoral"
                    | "rural"
                    | "small_island"
                    | "tiny_island"
                    | "town"
                    | "wasteland"
            ) {
                return Err(HaltReason::UnverifiedStateCategory);
            }
            facts.triggers.state.category = Some(category.to_owned());
            Ok(())
        }
        "swap_ideas" => {
            require_scope(scope, Scope::Country)?;
            swap_ideas(value, facts)
        }
        "add_ideas" | "remove_ideas" => {
            require_scope(scope, Scope::Country)?;
            let names = match value {
                Value::Atom(name) => vec![name.as_str()],
                Value::Block(entries) => entries
                    .iter()
                    .map(|entry| match entry {
                        Entry::Bare(value) => atom(value),
                        _ => Err(HaltReason::InvalidShape),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err(HaltReason::InvalidShape),
            };
            if names.is_empty() || names.iter().any(|name| !symbol(name)) {
                return Err(HaltReason::InvalidShape);
            }
            if names
                .iter()
                .any(|name| !facts.verified_ideas.contains(*name))
            {
                return Err(HaltReason::UnverifiedIdea);
            }
            for name in names {
                facts
                    .triggers
                    .country
                    .ideas
                    .insert(name.to_owned(), key == "add_ideas");
            }
            Ok(())
        }
        "add_core_of" | "remove_core_of" | "add_claim_by" | "remove_claim_by" => {
            require_scope(scope, Scope::State)?;
            let country = atom(value)?;
            if country.len() != 3
                || !country
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            {
                return Err(HaltReason::InvalidShape);
            }
            // Literal country identity only. The caller supplies the game data;
            // this projection has no country database to validate tag existence.
            let table = if key.ends_with("core_of") {
                &mut facts.triggers.state.cores
            } else {
                &mut facts.triggers.state.claims
            };
            table.insert(country.to_owned(), key.starts_with("add_"));
            Ok(())
        }
        "add_political_power" => {
            require_scope(scope, Scope::Country)?;
            add_country_political_power(value, &mut facts.country_political_power)
        }
        "add_manpower" => {
            require_scope(scope, Scope::Country)?;
            add_country_manpower(value, &mut facts.triggers.country.manpower)
        }
        "set_research_slots" | "add_research_slot" => {
            require_scope(scope, Scope::Country)?;
            country_research_slots(key, value, &mut facts.triggers.country.research_slots)
        }
        "add_equipment_to_stockpile" => {
            require_scope(scope, Scope::Country)?;
            add_equipment_stock(value, facts)
        }
        "set_fuel_ratio" => {
            require_scope(scope, Scope::Country)?;
            set_country_ratio(value, &mut facts.triggers.country.fuel_ratio)?;
            // The documented setter changes the ratio relative to capacity;
            // the absolute amount observation is now stale. We have no
            // capacity observation and must not infer an absolute fuel amount.
            facts.triggers.country.fuel = None;
            Ok(())
        }
        "add_stability" | "add_war_support" | "set_stability" | "set_war_support" => {
            require_scope(scope, Scope::Country)?;
            let known = if key.ends_with("_stability") {
                &mut facts.triggers.country.stability
            } else {
                &mut facts.triggers.country.war_support
            };
            if key.starts_with("set_") {
                set_country_ratio(value, known)
            } else {
                add_country_ratio(value, known)
            }
        }
        "round_variable" => {
            if scope == Scope::Unknown {
                return Err(HaltReason::WrongOrUnknownScope);
            }
            round_variable(value, &mut facts.variables)
        }
        "clamp_variable" | "clear_variable" => {
            if scope == Scope::Unknown {
                return Err(HaltReason::WrongOrUnknownScope);
            }
            if key == "clamp_variable" {
                clamp_variable(value, &mut facts.variables)
            } else {
                let name = atom(value)?;
                if !symbol(name) {
                    return Err(HaltReason::InvalidShape);
                }
                // Clearing removes the supplied local observation. It does
                // not establish a default zero value or another scoped fact.
                facts.variables.remove(name);
                Ok(())
            }
        }
        "set_variable"
        | "add_to_variable"
        | "subtract_from_variable"
        | "multiply_variable"
        | "divide_variable" => {
            if scope == Scope::Unknown {
                return Err(HaltReason::WrongOrUnknownScope);
            }
            variable(key, value, &mut facts.variables)
        }
        _ => Err(HaltReason::UnsupportedEffect),
    }
}

// Project only immediate membership of two verified ideas. No durations,
// automatic expiry, modifiers, hooks or unobserved membership are inferred.
fn swap_ideas(value: &Value, facts: &mut RuntimeFacts) -> Result<(), HaltReason> {
    let Value::Block(entries) = value else {
        return Err(HaltReason::InvalidShape);
    };
    let (mut old, mut new) = (None, None);
    for entry in entries {
        let (field, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
            return Err(HaltReason::InvalidShape);
        };
        let target = match field {
            "remove_idea" => &mut old,
            "add_idea" => &mut new,
            _ => return Err(HaltReason::InvalidShape),
        };
        let value = atom(value)?;
        if !symbol(value) || target.replace(value).is_some() {
            return Err(HaltReason::InvalidShape);
        }
    }
    let (old, new) = match (old, new) {
        (Some(old), Some(new)) if old != new => (old, new),
        _ => return Err(HaltReason::InvalidShape),
    };
    if !(facts.verified_ideas.contains(old) && facts.verified_ideas.contains(new)) {
        return Err(HaltReason::UnverifiedIdea);
    }
    let table = &mut facts.triggers.country.ideas;
    match (table.get(old), table.get(new)) {
        (Some(true), Some(false)) => (),
        (None, _) | (_, None) => return Err(HaltReason::MissingIdeaObservation),
        _ => return Err(HaltReason::UnsupportedIdeaSwap),
    }
    table.insert(old.to_owned(), false);
    table.insert(new.to_owned(), true);
    Ok(())
}

// Use a deliberately bounded literal subset: at most three decimal places,
// magnitude below one million, and no arithmetic requiring rounding. Original
// docs specify fixed point but do not specify game overflow/rounding here.
const SCALE: i64 = 1000;
const MAX_SCALED: i64 = 999_999_999;

pub(crate) fn literal(text: &str) -> Result<i64, HaltReason> {
    let (sign, digits) = if let Some(body) = text.strip_prefix('-') {
        (-1, body)
    } else {
        (1, text.strip_prefix('+').unwrap_or(text))
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if int.is_empty()
        || int.len() > 6
        || frac.len() > 3
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let integer = int
        .parse::<i64>()
        .map_err(|_| HaltReason::UnsupportedNumericValue)?;
    let fraction = frac.parse::<i64>().unwrap_or(0) * 10_i64.pow(3 - frac.len() as u32);
    Ok(sign * (integer * SCALE + fraction))
}

pub(crate) fn known_scaled(value: f64) -> Result<i64, HaltReason> {
    let n = (value * SCALE as f64).round() as i64;
    if n.unsigned_abs() > MAX_SCALED as u64 || n as f64 / SCALE as f64 != value {
        Err(HaltReason::UnsupportedNumericValue)
    } else {
        Ok(n)
    }
}

// Installed stock events use signed fractional literals (e.g. -0.1, 0.05).
// Project only those bounded deltas into an explicitly known metric, using
// exact thousandths. Do not infer original clamp, modifiers, or rounding.
fn add_country_ratio(value: &Value, known: &mut Option<f64>) -> Result<(), HaltReason> {
    let delta = literal(atom(value)?)?;
    if !(-SCALE..=SCALE).contains(&delta) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let before = known_scaled(known.ok_or(HaltReason::MissingCountryRatio)?)?;
    let result = before + delta;
    if !(0..=SCALE).contains(&before) || !(0..=SCALE).contains(&result) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    *known = Some(result as f64 / SCALE as f64);
    Ok(())
}

// Original stock history explicitly sets fractional stability and war
// support, including on initialization. Accept only that unambiguous
// [0, 1] literal subset; the docs also show an example using 80 whose
// out-of-range/clamp behavior is not established by these observations.
fn set_country_ratio(value: &Value, known: &mut Option<f64>) -> Result<(), HaltReason> {
    let result = literal(atom(value)?)?;
    if !(0..=SCALE).contains(&result) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    *known = Some(result as f64 / SCALE as f64);
    Ok(())
}

// Bounds in the installed stock 1.20.2.1 common/defines/00_defines.lua.
// This is an interior/boundary arithmetic projection for those stock bounds,
// not a clamp implementation, modified defines, or daily-gain calculation.
const STOCK_PP_LOWER_SCALED: i64 = -500 * SCALE;
const STOCK_PP_UPPER_SCALED: i64 = 2000 * SCALE;

/// Checked canonical observed points, shared by political-power effects
/// and exact stock trigger comparisons. Do not duplicate the observation
/// in TriggerFacts or derive it from history/production.
pub(crate) fn known_political_power_scaled(value: f64) -> Result<i64, HaltReason> {
    let scaled = known_scaled(value)?;
    if !(STOCK_PP_LOWER_SCALED..=STOCK_PP_UPPER_SCALED).contains(&scaled) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    Ok(scaled)
}

/// Exact signed literal delta into the caller-observed canonical country
/// manpower count. Stock events use both positive and negative integers.
/// No state manpower, dynamic operands, recruitment, clamping or population
/// formula is inferred. Missing and out-of-range results halt before writing.
fn add_country_manpower(value: &Value, known: &mut Option<u64>) -> Result<(), HaltReason> {
    let text = atom(value)?;
    let digits = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let delta = text
        .parse::<i64>()
        .map_err(|_| HaltReason::UnsupportedNumericValue)?;
    let before = known.ok_or(HaltReason::MissingManpower)?;
    let after = before
        .checked_add_signed(delta)
        .ok_or(HaltReason::UnsupportedNumericValue)?;
    *known = Some(after);
    Ok(())
}
/// Exact stock command into an independently confirmed producer-specific
/// bucket. Creator omission, custom variants, archetype and dynamic selection
/// remain unsupported. No stock from the producing country is debited.
fn add_equipment_stock(value: &Value, facts: &mut RuntimeFacts) -> Result<(), HaltReason> {
    let Value::Block(entries) = value else {
        return Err(HaltReason::InvalidShape);
    };
    let (mut equipment, mut producer, mut amount) = (None, None, None);
    for entry in entries {
        let (field, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
            return Err(HaltReason::InvalidShape);
        };
        let target = match field {
            "type" => &mut equipment,
            "producer" => &mut producer,
            "amount" => &mut amount,
            _ => return Err(HaltReason::InvalidShape),
        };
        if target.replace(atom(value)?).is_some() {
            return Err(HaltReason::InvalidShape);
        }
    }
    let equipment = equipment
        .filter(|id| equipment_stock_type(id))
        .ok_or(HaltReason::InvalidShape)?;
    let producer = producer
        .filter(|tag| equipment_stock_tag(tag))
        .ok_or(HaltReason::InvalidShape)?;
    let text = amount.ok_or(HaltReason::InvalidShape)?;
    let digits = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let delta = text
        .parse::<i64>()
        .map_err(|_| HaltReason::UnsupportedNumericValue)?;
    let recipient = facts
        .triggers
        .country
        .tag
        .as_deref()
        .filter(|tag| equipment_stock_tag(tag))
        .ok_or(HaltReason::MissingEquipmentStockObservation)?;
    let key = (
        recipient.to_owned(),
        equipment.to_owned(),
        producer.to_owned(),
    );
    let before = facts
        .equipment_stock_buckets
        .0
        .get_mut(&key)
        .ok_or(HaltReason::MissingEquipmentStockObservation)?;
    let after = before
        .checked_add_signed(delta)
        .ok_or(HaltReason::UnsupportedNumericValue)?;
    *before = after;
    Ok(())
}
/// Current total research slots only, as explicitly observed or set by
/// a selected literal effect. No inferred starting count, free slots,
/// research scheduling, upper game-specific cap or clamp semantics.
fn country_research_slots(
    key: &str,
    value: &Value,
    known: &mut Option<u32>,
) -> Result<(), HaltReason> {
    let text = atom(value)?;
    let digits = if key == "add_research_slot" {
        text.strip_prefix('-')
            .or_else(|| text.strip_prefix('+'))
            .unwrap_or(text)
    } else {
        text
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let result = if key == "set_research_slots" {
        text.parse::<u32>()
            .map_err(|_| HaltReason::UnsupportedNumericValue)?
    } else {
        let delta = text
            .parse::<i64>()
            .map_err(|_| HaltReason::UnsupportedNumericValue)?;
        let before = known.ok_or(HaltReason::MissingResearchSlots)?;
        i64::from(before)
            .checked_add(delta)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(HaltReason::UnsupportedNumericValue)?
    };
    *known = Some(result);
    Ok(())
}
fn add_country_political_power(value: &Value, known: &mut Option<f64>) -> Result<(), HaltReason> {
    let delta = literal(atom(value)?)?;
    let before = known_political_power_scaled(known.ok_or(HaltReason::MissingPoliticalPower)?)?;
    let bounds = STOCK_PP_LOWER_SCALED..=STOCK_PP_UPPER_SCALED;
    let result = before + delta;
    if !bounds.contains(&result) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    *known = Some(result as f64 / SCALE as f64);
    Ok(())
}

// The documented clamp order is max(min(variable, max), min), with
// either bound optional. Accept literal bounds and caller-supplied plain
// persistent variable bounds; reject inverted ranges (documented debug
// error), dynamic expressions, scoped lookups and imprecise observations.
fn clamp_variable(value: &Value, facts: &mut BTreeMap<String, f64>) -> Result<(), HaltReason> {
    let Value::Block(entries) = value else {
        return Err(HaltReason::InvalidShape);
    };
    let (mut name, mut min, mut max) = (None, None, None);
    for entry in entries {
        let (field, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
            return Err(HaltReason::InvalidShape);
        };
        let target = match field {
            "var" => &mut name,
            "min" => &mut min,
            "max" => &mut max,
            _ => return Err(HaltReason::InvalidShape),
        };
        if target.replace(atom(value)?).is_some() {
            return Err(HaltReason::InvalidShape);
        }
    }
    let name = name
        .filter(|name| symbol(name))
        .ok_or(HaltReason::InvalidShape)?;
    if min.is_none() && max.is_none() {
        return Err(HaltReason::InvalidShape);
    }
    let before = known_scaled(*facts.get(name).ok_or(HaltReason::MissingVariableValue)?)?;
    let resolve = |bound: &str| {
        if symbol(bound) {
            known_scaled(*facts.get(bound).ok_or(HaltReason::MissingVariableValue)?)
        } else {
            literal(bound)
        }
    };
    let min = min.map(resolve).transpose()?;
    let max = max.map(resolve).transpose()?;
    if matches!((min, max), (Some(lo), Some(hi)) if lo > hi) {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let result = before
        .min(max.unwrap_or(MAX_SCALED))
        .max(min.unwrap_or(-MAX_SCALED));
    facts.insert(name.to_owned(), result as f64 / SCALE as f64);
    Ok(())
}

// The documented operation rounds a variable. Use integer arithmetic for
// the unambiguous nearest integer only; half ties, original overflow behavior,
// unsupported precision and scoped/dynamic operands are not established.
fn round_variable(value: &Value, facts: &mut BTreeMap<String, f64>) -> Result<(), HaltReason> {
    let name = atom(value)?;
    if !symbol(name) {
        return Err(HaltReason::InvalidShape);
    }
    let before = known_scaled(*facts.get(name).ok_or(HaltReason::MissingVariableValue)?)?;
    let rem = (before % SCALE).abs();
    if rem == SCALE / 2 {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    let integral = before / SCALE;
    let result = (integral + if rem > SCALE / 2 { before.signum() } else { 0 }) * SCALE;
    if result.unsigned_abs() > MAX_SCALED as u64 {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    facts.insert(name.to_owned(), result as f64 / SCALE as f64);
    Ok(())
}

fn variable(key: &str, value: &Value, facts: &mut BTreeMap<String, f64>) -> Result<(), HaltReason> {
    let Value::Block(entries) = value else {
        return Err(HaltReason::InvalidShape);
    };
    let (name, operand) = if let [entry] = entries.as_slice() {
        let (name, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
            return Err(HaltReason::InvalidShape);
        };
        (name, atom(value)?)
    } else if matches!(key, "add_to_variable" | "set_variable")
        && entries.len() == 2
        && entries.iter().any(
            |entry| matches!(entry, Entry::Assign{key,..} if key.eq_ignore_ascii_case("tooltip")),
        )
    {
        // Original stock short arithmetic permits a single literal tooltip
        // alongside one exact local numeric assignment or addition. No dynamic operand,
        // named-field mixture or other arithmetic form gains support here.
        let (start, end) = override_effect_tooltip_body(entries).ok_or(HaltReason::InvalidShape)?;
        let (_, _, metadata) = assign(&entries[1 - start]).ok_or(HaltReason::InvalidShape)?;
        let metadata = atom(metadata)?;
        if [
            "ROOT",
            "FROM",
            "PREV",
            "THIS",
            "OWNER",
            "CONTROLLER",
            "CAPITAL",
            "OVERLORD",
            "OCCUPIED",
        ]
        .iter()
        .any(|scope| metadata.eq_ignore_ascii_case(scope))
        {
            return Err(HaltReason::InvalidShape);
        }
        let [entry] = &entries[start..end] else {
            return Err(HaltReason::InvalidShape);
        };
        let (name, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
            return Err(HaltReason::InvalidShape);
        };
        if !symbol(name)
            || [
                "var",
                "value",
                "tooltip",
                "ROOT",
                "FROM",
                "PREV",
                "THIS",
                "OWNER",
                "CONTROLLER",
                "CAPITAL",
                "OVERLORD",
                "OCCUPIED",
            ]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        {
            return Err(HaltReason::InvalidShape);
        }
        let operand = atom(value)?;
        literal(operand)?;
        (name, operand)
    } else {
        let (mut name, mut operand, mut tooltip) = (None, None, None);
        for entry in entries {
            let (field, "=", value) = assign(entry).ok_or(HaltReason::InvalidShape)? else {
                return Err(HaltReason::InvalidShape);
            };
            let target = match field {
                "var" => &mut name,
                "value" => &mut operand,
                "tooltip"
                    if matches!(
                        key,
                        "set_variable" | "add_to_variable" | "subtract_from_variable"
                    ) =>
                {
                    &mut tooltip
                }
                _ => return Err(HaltReason::InvalidShape),
            };
            if target.replace(atom(value)?).is_some() {
                return Err(HaltReason::InvalidShape);
            }
        }
        // Stock named add/subtract forms use a literal tooltip localization ID.
        // Preserve legacy set_variable metadata behavior; no new tooltip effects.
        if key != "set_variable" && tooltip.is_some_and(|id| !symbol(id)) {
            return Err(HaltReason::InvalidShape);
        }
        (
            name.ok_or(HaltReason::InvalidShape)?,
            operand.ok_or(HaltReason::InvalidShape)?,
        )
    };
    if !symbol(name) {
        return Err(HaltReason::InvalidShape);
    }
    // The documented operators accept values of other variables. Resolve
    // only an explicitly supplied, unqualified persistent observation in
    // the active scope. Dynamic/scoped expressions are not interpreted.
    // Resolve before mutating the destination (including self operands).
    let operand = if symbol(operand) {
        known_scaled(*facts.get(operand).ok_or(HaltReason::MissingVariableValue)?)?
    } else {
        literal(operand)?
    };
    let result = if key == "set_variable" {
        operand
    } else {
        let before = known_scaled(*facts.get(name).ok_or(HaltReason::MissingVariableValue)?)?;
        match key {
            "add_to_variable" => before + operand,
            "subtract_from_variable" => before - operand,
            "multiply_variable" => {
                let product = before * operand;
                if product % SCALE != 0 {
                    return Err(HaltReason::UnsupportedNumericValue);
                }
                product / SCALE
            }
            // Only exact, bounded fixed-point quotients. Arbitrary math
            // expressions and original rounding remain unsupported.
            "divide_variable" => {
                let numerator = before * SCALE;
                if operand == 0 || numerator % operand != 0 {
                    return Err(HaltReason::UnsupportedNumericValue);
                }
                numerator / operand
            }
            _ => unreachable!(),
        }
    };
    if result.unsigned_abs() > MAX_SCALED as u64 {
        return Err(HaltReason::UnsupportedNumericValue);
    }
    facts.insert(name.to_owned(), result as f64 / SCALE as f64);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::parse;

    fn run(source: &str, scope: Scope) -> RuntimeFacts {
        let source = parse(source).unwrap();
        let mut facts = RuntimeFacts::default();
        facts.triggers.scope = scope;
        facts
            .verified_ideas
            .extend(["ione", "itwo", "chosen"].map(String::from));
        let report = execute(&source, &mut facts);
        assert!(report.complete(), "{report:#?}");
        facts
    }

    #[test]
    fn literal_flags_ideas_and_arithmetic() {
        let f = run(
            "set_country_flag=a clr_country_flag=b add_ideas={ione itwo} remove_ideas=itwo set_variable={x=1.5} add_to_variable={x=2} subtract_from_variable={x=0.5} multiply_variable={x=4}",
            Scope::Country,
        );
        assert_eq!(f.triggers.country.flags["a"], true);
        assert_eq!(f.triggers.country.flags["b"], false);
        assert_eq!(f.triggers.country.ideas["ione"], true);
        assert_eq!(f.triggers.country.ideas["itwo"], false);
        assert_eq!(f.variables["x"], 12.0);
    }

    #[test]
    fn state_claim_core_and_flags() {
        let f = run(
            "add_core_of=GER remove_core_of=POL add_claim_by=FRA remove_claim_by=ENG set_state_flag=n clr_state_flag=o",
            Scope::State,
        );
        assert_eq!(f.triggers.state.cores["GER"], true);
        assert_eq!(f.triggers.state.cores["POL"], false);
        assert_eq!(f.triggers.state.claims["FRA"], true);
        assert_eq!(f.triggers.state.claims["ENG"], false);
        assert_eq!(f.state_flags["n"], true);
        assert_eq!(f.state_flags["o"], false);
    }

    #[test]
    fn condition_uses_mutated_facts_and_selects_exactly_one_branch() {
        let f = run(
            "set_country_flag=first clr_country_flag=second if={limit={has_country_flag=second} cannot_reach=yes} else_if={limit={has_country_flag=first} add_ideas=chosen} else={cannot_reach=yes}",
            Scope::Country,
        );
        assert_eq!(f.triggers.country.ideas["chosen"], true);
    }

    #[test]
    fn country_ratio_effects_update_only_the_known_metric() {
        let source = parse(
            "add_stability=0.075 add_war_support=-0.05 if={limit={has_stability>0.5 has_war_support<0.7} set_country_flag=observed}",
        )
        .unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.stability = Some(0.45);
        f.triggers.country.war_support = Some(0.7);
        let report = execute(&source, &mut f);
        assert!(report.complete(), "{report:#?}");
        assert_eq!(report.applied, 3);
        assert_eq!(f.triggers.country.stability, Some(0.525));
        assert_eq!(f.triggers.country.war_support, Some(0.65));
        assert_eq!(f.triggers.country.flags.get("observed"), Some(&true));
    }

    #[test]
    fn country_ratio_effects_preserve_unknown_unsupported_and_out_of_range() {
        let cases = [
            (
                Scope::Country,
                None,
                "add_stability=0.05",
                HaltReason::MissingCountryRatio,
            ),
            (
                Scope::State,
                Some(0.5),
                "add_stability=0.05",
                HaltReason::WrongOrUnknownScope,
            ),
            (
                Scope::Unknown,
                Some(0.5),
                "add_stability=0.05",
                HaltReason::WrongOrUnknownScope,
            ),
            (
                Scope::Country,
                Some(0.99),
                "add_stability=0.05",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.01),
                "add_stability=-0.05",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(-0.02),
                "add_stability=0.05",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5001),
                "add_stability=0.05",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability=0.0001",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability=5",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability=NaN",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability=inf",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability=some_variable",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.5),
                "add_stability={value=0.05}",
                HaltReason::InvalidShape,
            ),
        ];
        for (scope, before, line, expected) in cases {
            let source = parse(&format!("{line} set_country_flag=pending")).unwrap();
            let mut f = RuntimeFacts::default();
            f.triggers.scope = scope;
            f.triggers.country.stability = before;
            let report = execute(&source, &mut f);
            assert_eq!(report.applied, 0, "{line}");
            let halt = report.halt.unwrap();
            assert_eq!(halt.reason, expected, "{line}");
            assert_eq!(halt.pending, &source);
            assert_eq!(f.triggers.country.stability, before);
            assert!(f.triggers.country.flags.is_empty());
        }
    }

    #[test]
    #[ignore = "requires HOI4_INSTALL, original data is read-only"]
    fn original_denmark_country_ratio_effect_pair() {
        fn block<'a>(entries: &'a [Entry], key: &'a str) -> impl Iterator<Item = &'a [Entry]> {
            entries.iter().filter_map(move |e| match assign(e) {
                Some((name, "=", Value::Block(items))) if name == key => Some(items.as_slice()),
                _ => None,
            })
        }
        fn has_atom(entries: &[Entry], key: &str, value: &str) -> bool {
            entries.iter().any(|entry| {
                matches!(assign(entry), Some((name, "=", Value::Atom(arg))) if name == key && arg == value)
            })
        }
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").unwrap());
        let doc =
            std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
        for effect in ["add_stability", "add_war_support"] {
            let heading = format!("## {effect}");
            let mut lines = doc.lines().skip_while(|line| *line != heading);
            assert_eq!(lines.next(), Some(heading.as_str()));
            assert!(
                lines
                    .take_while(|line| !line.starts_with("## "))
                    .any(|line| line == "* Supported Scopes: COUNTRY")
            );
        }
        let source = std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap();
        let tree = parse(&source).unwrap();
        let event = block(&tree, "country_event")
            .find(|body| has_atom(body, "id", "denmark_occupation_event.2"))
            .unwrap();
        let option = block(event, "option")
            .find(|body| has_atom(body, "name", "denmark_occupation_event.2.b"))
            .unwrap();
        // Execute only this verified adjacent pair, not the surrounding event.
        let pair = option
            .windows(2)
            .find(|pair| {
                has_atom(&pair[..1], "add_stability", "-0.1")
                    && has_atom(&pair[1..], "add_war_support", "0.05")
            })
            .unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.stability = Some(0.6);
        f.triggers.country.war_support = Some(0.4);
        let report = execute(pair, &mut f);
        assert!(report.complete(), "{report:#?}");
        assert_eq!(report.applied, 2);
        assert_eq!(f.triggers.country.stability, Some(0.5));
        assert_eq!(f.triggers.country.war_support, Some(0.45));
    }

    #[test]
    fn country_political_power_adds_explicit_points_exactly() {
        let source = parse("add_political_power=1198 add_political_power=-50 add_political_power=0.125 set_country_flag=done").unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.country_political_power = Some(100.0);
        let report = execute(&source, &mut f);
        assert!(report.complete(), "{report:#?}");
        assert_eq!(report.applied, 4);
        assert_eq!(f.country_political_power, Some(1248.125));
        assert_eq!(f.triggers.country.flags.get("done"), Some(&true));
    }

    #[test]
    fn country_political_power_rejects_unknown_invalid_or_outside_stock_bounds() {
        let cases = [
            (
                Scope::Country,
                None,
                "add_political_power=10",
                HaltReason::MissingPoliticalPower,
            ),
            (
                Scope::State,
                Some(0.0),
                "add_political_power=10",
                HaltReason::WrongOrUnknownScope,
            ),
            (
                Scope::Unknown,
                Some(0.0),
                "add_political_power=10",
                HaltReason::WrongOrUnknownScope,
            ),
            (
                Scope::Country,
                Some(1999.0),
                "add_political_power=2",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(-499.0),
                "add_political_power=-2",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(2001.0),
                "add_political_power=-2",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.0),
                "add_political_power=0.0001",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.0001),
                "add_political_power=1",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(f64::INFINITY),
                "add_political_power=1",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.0),
                "add_political_power=NaN",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.0),
                "add_political_power=some_variable",
                HaltReason::UnsupportedNumericValue,
            ),
            (
                Scope::Country,
                Some(0.0),
                "add_political_power={value=10}",
                HaltReason::InvalidShape,
            ),
        ];
        for (scope, before, line, expected) in cases {
            let source = parse(&format!("{line} set_country_flag=pending")).unwrap();
            let mut f = RuntimeFacts::default();
            f.triggers.scope = scope;
            f.country_political_power = before;
            let report = execute(&source, &mut f);
            assert_eq!(report.applied, 0, "{line}");
            let halt = report.halt.unwrap();
            assert_eq!(halt.reason, expected, "{line}");
            assert_eq!(halt.pending, &source);
            assert_eq!(f.country_political_power, before);
            assert!(f.triggers.country.flags.is_empty());
        }

        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.country_political_power = Some(1999.0);
        let script = parse("add_political_power=1 add_political_power=-2500").unwrap();
        assert!(execute(&script, &mut f).complete());
        assert_eq!(f.country_political_power, Some(-500.0));
    }

    #[test]
    #[ignore = "requires HOI4_INSTALL, original data is read-only"]
    fn original_political_power_history_and_event_literals() {
        fn block<'a>(entries: &'a [Entry], key: &'a str) -> impl Iterator<Item = &'a [Entry]> {
            entries.iter().filter_map(move |e| match assign(e) {
                Some((name, "=", Value::Block(items))) if name == key => Some(items.as_slice()),
                _ => None,
            })
        }
        fn has_atom(entries: &[Entry], key: &str, value: &str) -> bool {
            entries.iter().any(|entry| {
                matches!(assign(entry), Some((name, "=", Value::Atom(arg))) if name == key && arg == value)
            })
        }
        fn find_effect<'a>(entries: &'a [Entry], value: &str) -> &'a Entry {
            entries
                .iter()
                .find(|e| has_atom(std::slice::from_ref(*e), "add_political_power", value))
                .unwrap()
        }
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").unwrap());
        let doc =
            std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
        let mut section = doc
            .lines()
            .skip_while(|line| *line != "## add_political_power");
        assert_eq!(section.next(), Some("## add_political_power"));
        let section = section
            .take_while(|line| !line.starts_with("## "))
            .collect::<Vec<_>>();
        assert!(section.contains(&"* Supported Scopes: COUNTRY"));
        assert!(section.contains(&"add political power to country"));
        let defines = std::fs::read_to_string(root.join("common/defines/00_defines.lua")).unwrap();
        for (name, expected) in [
            ("POLITICAL_POWER_LOWER_CAP", STOCK_PP_LOWER_SCALED),
            ("POLITICAL_POWER_UPPER_CAP", STOCK_PP_UPPER_SCALED),
        ] {
            let value = defines
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    if key.trim() != name {
                        return None;
                    }
                    Some(value.split(',').next()?.trim())
                })
                .unwrap();
            assert_eq!(literal(value), Ok(expected));
        }
        let history = parse(
            &std::fs::read_to_string(root.join("history/countries/ASY - Assyria.txt")).unwrap(),
        )
        .unwrap();
        let positive = find_effect(block(&history, "1939.1.1").next().unwrap(), "1198");
        let events =
            parse(&std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap()).unwrap();
        let event = block(&events, "country_event")
            .find(|body| has_atom(body, "id", "denmark_political_events.4"))
            .unwrap();
        let option = block(event, "option")
            .find(|body| has_atom(body, "name", "denmark_political_events.4.b"))
            .unwrap();
        let negative = find_effect(option, "-50");
        // These are isolated actual stock literal effects, not execution of
        // the surrounding history/event. The starting points are a fixture.
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.country_political_power = Some(100.0);
        assert!(execute(std::slice::from_ref(positive), &mut f).complete());
        assert_eq!(f.country_political_power, Some(1298.0));
        assert!(execute(std::slice::from_ref(negative), &mut f).complete());
        assert_eq!(f.country_political_power, Some(1248.0));
    }

    #[test]
    fn unknown_condition_preserves_ladder_and_suffix() {
        let text = parse("set_country_flag=a if={limit={has_country_flag=missing} set_country_flag=maybe} else={set_country_flag=maybe_not} set_country_flag=z").unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        let report = execute(&text, &mut f);
        let halt = report.halt.unwrap();
        assert_eq!(halt.reason, HaltReason::UnknownCondition);
        assert_eq!(halt.path, [1]);
        assert_eq!(halt.pending, &text[1..]);
        assert!(f.triggers.country.flags.contains_key("a"));
        assert!(!f.triggers.country.flags.contains_key("maybe"));
        assert!(!f.triggers.country.flags.contains_key("maybe_not"));
        assert!(!f.triggers.country.flags.contains_key("z"));
    }

    #[test]
    fn unknown_variable_does_not_invent_zero() {
        let text = parse("multiply_variable={unknown=2} set_variable={also_pending=8}").unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        let halt = execute(&text, &mut f).halt.unwrap();
        assert_eq!(halt.reason, HaltReason::MissingVariableValue);
        assert!(f.variables.is_empty());
    }

    #[test]
    fn unsupported_effect_blocks_later_execution() {
        let text = parse("if={limit={always=yes} set_country_flag=s unsupported=yes set_country_flag=inner} else={set_country_flag=other} set_country_flag=outer").unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        let halt = execute(&text, &mut f).halt.unwrap();
        assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
        assert_eq!(halt.path, [0, 2]);
        assert_eq!(halt.pending.len(), 2);
        assert_eq!(halt.continuations, vec![&text[2..]]);
        assert_eq!(f.triggers.country.flags.len(), 1);
    }

    #[test]
    fn ideas_need_checked_hook_and_side_effect_metadata() {
        let source = parse("add_ideas={plain scripted} set_country_flag=downstream").unwrap();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.verified_ideas.insert("plain".into());
        let halt = execute(&source, &mut f).halt.unwrap();
        assert_eq!(halt.reason, HaltReason::UnverifiedIdea);
        assert!(f.triggers.country.ideas.is_empty());
        assert!(f.triggers.country.flags.is_empty());
    }

    #[test]
    fn numerical_syntax_or_precision_outside_subset_is_pending() {
        let f = run(
            "set_variable={var=z value=-2.375 tooltip=LOC} add_to_variable={z=0.075}",
            Scope::Country,
        );
        assert_eq!(f.variables["z"], -2.3);
        for input in [
            "set_variable={a=0.0001}",
            "set_variable={a=other}",
            "set_variable={global.a=0}",
            "multiply_variable={z=0.333}",
        ] {
            let text = parse(input).unwrap();
            let mut f = RuntimeFacts::default();
            f.triggers.scope = Scope::Country;
            f.variables.insert("z".to_owned(), 0.333);
            assert!(execute(&text, &mut f).halt.is_some());
            assert_eq!(f.variables.len(), 1);
        }
    }

    #[test]
    fn case_scope_and_structure_validation() {
        for text in [
            "set_country_flag=ROOT.some_flag",
            "set_country_flag={flag=a days=7}",
            "else={set_state_flag=a}",
            "if={limit={always=no}} else={set_state_flag=a} else_if={limit={always=yes} set_state_flag=b}",
        ] {
            let source = parse(text).unwrap();
            let mut f = RuntimeFacts::default();
            f.triggers.scope = Scope::State;
            assert!(execute(&source, &mut f).halt.is_some());
            assert!(f.state_flags.is_empty());
        }
    }

    #[test]
    #[ignore = "requires HOI4_INSTALL, original data is read-only"]
    fn original_danzig_history_effects_only() {
        use crate::script::{Entry, Value};
        fn block<'a>(entries: &'a [Entry], expected: &str) -> &'a [Entry] {
            entries
                .iter()
                .find_map(|e| match e {
                    Entry::Assign {
                        key,
                        value: Value::Block(items),
                        ..
                    } if key == expected => Some(items.as_slice()),
                    _ => None,
                })
                .unwrap()
        }
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").unwrap());
        let text = std::fs::read_to_string(root.join("history/states/85-Danzig.txt")).unwrap();
        let doc =
            std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
        assert!(doc.contains("## add_core_of") && doc.contains("## add_claim_by"));
        let source = parse(&text).unwrap();
        let history = block(block(&source, "state"), "history");
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::State;
        for entry in history {
            if matches!(entry, Entry::Assign {key, ..} if matches!(key.as_str(), "add_core_of" | "add_claim_by"))
            {
                assert!(execute(std::slice::from_ref(entry), &mut f).complete());
            }
        }
        assert_eq!(
            f.triggers
                .state
                .cores
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["DNZ", "KSH", "POL"]
        );
        assert_eq!(
            f.triggers
                .state
                .claims
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["PRE"]
        );
        assert!(execute(block(history, "1938.3.12"), &mut f).complete());
        assert_eq!(f.triggers.state.claims["GER"], true);
    }
    #[test]
    #[ignore = "requires HOI4_INSTALL, original data is read-only"]
    fn original_naval_treaty_unknown_limit_preserves_fallback() {
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").unwrap());
        let data =
            std::fs::read_to_string(root.join("common/scripted_effects/00_scripted_effects.txt"))
                .unwrap();
        let tree = parse(&data).unwrap();
        let Value::Block(effect) = tree
            .iter()
            .filter_map(assign)
            .find_map(|(name, _, body)| {
                (name == "MTG_naval_treaty_sync_ui_compliance_effect").then_some(body)
            })
            .unwrap()
        else {
            panic!("expected named original effect block")
        };
        // Isolate only the branch block; hidden_effect itself is not executed.
        let (name, _, Value::Block(body)) = assign(&effect[0]).unwrap() else {
            panic!("expected original hidden effect block")
        };
        assert_eq!(name, "hidden_effect");
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        let report = execute(body, &mut f);
        assert_eq!(report.applied, 0);
        let halt = report.halt.unwrap();
        assert_eq!(halt.reason, HaltReason::UnknownCondition);
        assert_eq!(halt.path, [0]);
        assert_eq!(halt.pending, body);
        assert_eq!(assign(&halt.pending[1]).unwrap().0, "else");
    }
}
