//! Read-only research declarations and direct prerequisite queries for HOI4 technology files.
//! Incoming paths are alternatives, explicit dependencies are cumulative, and a researched
//! XOR target blocks its declaring technology. Missing research/DLC facts are not false.
//! This is not a research simulation or a prediction of which technologies the UI can select.
use crate::{
    production::{Catalog, Kind},
    script::{Entry, Value},
    triggers::{Scope, TriggerFacts, Truth, evaluate_entry},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct Technology {
    pub id: String,
    pub source: String,
    pub start_year: Option<u32>,
    pub research_cost: Option<f64>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub outgoing_paths: Vec<PathDeclaration>,
    /// Original empty/placeholder path blocks with no leads_to_tech declaration.
    pub targetless_paths: Vec<Vec<Entry>>,
    pub dependencies: Vec<DependencyDeclaration>,
    pub mutually_exclusive: Vec<String>,
    pub allow_blocks: Vec<Entry>,
    pub allow_branch_blocks: Vec<Entry>,
    unresolved_dependencies: bool,
    unresolved_exclusions: bool,
}

#[derive(Debug)]
pub struct PathDeclaration {
    pub target: String,
    pub research_cost_coeff: Option<f64>,
    pub ignore_for_layout: Option<bool>,
    pub raw: Vec<Entry>,
}

#[derive(Debug)]
pub struct DependencyDeclaration {
    pub target: String,
    pub coefficient: f64,
}

#[derive(Debug)]
pub struct TechQuery {
    /// Whether the target itself is already researched, not inferred from other facts.
    pub researched: Truth,
    pub inbound: Vec<(String, Truth)>,
    pub dependency_facts: Vec<(String, Truth)>,
    /// Research facts for targets, not the negated verdict.
    pub exclusion_facts: Vec<(String, Truth)>,
    /// OR of direct predecessors; True if there are no declared incoming paths.
    pub incoming_path: Truth,
    pub dependencies: Truth,
    pub exclusive: Truth,
    /// Only the direct incoming paths, explicit dependencies and XOR exclusions.
    pub prerequisites: Truth,
    /// Local allow trigger, not a complete availability verdict.
    pub allow: Truth,
    /// Local allow_branch trigger, not propagated UI visibility.
    pub allow_branch: Truth,
}

#[derive(Debug, Default)]
pub struct TechnologyCatalog {
    records: Vec<Technology>,
    by_id: BTreeMap<String, Vec<usize>>,
    incoming: BTreeMap<String, BTreeSet<String>>,
    /// Source/path errors can hide additional incoming edges.
    pub diagnostics: Vec<String>,
}

fn copy_entry(entry: &Entry) -> Entry {
    fn copy_value(value: &Value) -> Value {
        match value {
            Value::Atom(atom) => Value::Atom(atom.clone()),
            Value::Block(items) => Value::Block(items.iter().map(copy_entry).collect()),
            Value::Tagged(tag, items) => {
                Value::Tagged(tag.clone(), items.iter().map(copy_entry).collect())
            }
        }
    }
    match entry {
        Entry::Bare(value) => Entry::Bare(copy_value(value)),
        Entry::Assign { key, op, value } => Entry::Assign {
            key: key.clone(),
            op: op.clone(),
            value: copy_value(value),
        },
    }
}

fn atom(value: &Value) -> Option<&str> {
    match value {
        Value::Atom(a) => Some(a),
        _ => None,
    }
}

fn block(value: &Value) -> Option<&[Entry]> {
    match value {
        Value::Block(entries) => Some(entries),
        _ => None,
    }
}

fn number(value: &Value) -> Option<f64> {
    atom(value)?.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn last_atom<'a>(entries: &'a [Entry], field: &str) -> Option<&'a str> {
    entries.iter().rev().find_map(|e| match e {
        Entry::Assign { key, op, value } if key == field && op == "=" => atom(value),
        _ => None,
    })
}

fn bare_atoms(value: &Value, out: &mut Vec<String>) -> bool {
    let Some(entries) = block(value) else {
        return false;
    };
    let mut complete = true;
    for entry in entries {
        if let Entry::Bare(Value::Atom(id)) = entry {
            out.push(id.clone());
        } else {
            complete = false;
        }
    }
    complete
}

fn evaluate_gate_entry(
    entry: &Entry,
    facts: &TriggerFacts,
    root: Option<&TriggerFacts>,
    depth: usize,
) -> Truth {
    if depth >= 256 {
        return Truth::Unknown;
    }
    if let Entry::Assign {
        key,
        op,
        value: Value::Block(items),
    } = entry
    {
        if op != "=" {
            return Truth::Unknown;
        }
        // Only explicitly bound ROOT and the documented Boolean combinators can
        // recurse. Unknown scope transitions never expose their children.
        match key.as_str() {
            "ROOT" => {
                let Some(root_facts) = root.filter(|f| f.scope == Scope::Country) else {
                    return Truth::Unknown;
                };
                return items.iter().fold(Truth::True, |truth, item| {
                    truth.and(evaluate_gate_entry(item, root_facts, root, depth + 1))
                });
            }
            "AND" | "and" => {
                return items.iter().fold(Truth::True, |truth, item| {
                    truth.and(evaluate_gate_entry(item, facts, root, depth + 1))
                });
            }
            "OR" | "or" | "NOT" | "not" => {
                let value = items.iter().fold(Truth::False, |truth, item| {
                    truth.or(evaluate_gate_entry(item, facts, root, depth + 1))
                });
                return if matches!(key.as_str(), "NOT" | "not") {
                    value.negate()
                } else {
                    value
                };
            }
            _ => {}
        }
    }
    evaluate_entry(entry, facts)
}

fn evaluate_gate(entries: &[Entry], facts: &TriggerFacts, root: Option<&TriggerFacts>) -> Truth {
    entries.iter().fold(Truth::True, |result, e| match e {
        Entry::Assign {
            op,
            value: Value::Block(items),
            ..
        } if op == "=" => {
            let item_result = items.iter().fold(Truth::True, |truth, item| {
                truth.and(evaluate_gate_entry(item, facts, root, 0))
            });
            result.and(item_result)
        }
        _ => result.and(Truth::Unknown),
    })
}

fn researched(facts: &TriggerFacts, id: &str) -> Truth {
    if facts.scope != Scope::Country {
        return Truth::Unknown;
    }
    facts
        .country
        .technologies
        .get(id)
        .copied()
        .map_or(Truth::Unknown, Truth::from)
}

impl TechnologyCatalog {
    pub fn from_catalog(catalog: &Catalog) -> Self {
        let mut out = Self::default();
        for error in &catalog.errors {
            if error.replace('\\', "/").contains("common/technologies") {
                out.diagnostics.push(error.clone());
            }
        }
        for def in catalog
            .definitions
            .iter()
            .filter(|d| d.kind == Kind::Technology)
        {
            let Some(entries) = catalog.raw_definition(def) else {
                out.diagnostics
                    .push(format!("missing original AST for technology {}", def.id));
                continue;
            };
            let mut tech = Technology {
                id: def.id.clone(),
                source: catalog.files[def.file].path.clone(),
                start_year: last_atom(entries, "start_year").and_then(|v| v.parse().ok()),
                research_cost: last_atom(entries, "research_cost")
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|n| n.is_finite()),
                categories: Vec::new(),
                tags: Vec::new(),
                outgoing_paths: Vec::new(),
                targetless_paths: Vec::new(),
                dependencies: Vec::new(),
                mutually_exclusive: Vec::new(),
                allow_blocks: Vec::new(),
                allow_branch_blocks: Vec::new(),
                unresolved_dependencies: false,
                unresolved_exclusions: false,
            };
            for entry in entries {
                let Entry::Assign { key, op, value } = entry else {
                    continue;
                };
                match key.as_str() {
                    "path" => {
                        let items = (op == "=").then(|| block(value)).flatten();
                        if let Some(items) = items.filter(|items| items.iter().all(|item| {
                            matches!(item, Entry::Assign { key, op, value: Value::Atom(_) }
                                if op == "=" && matches!(key.as_str(), "research_cost_coeff" | "ignore_for_layout"))
                        })) {
                            tech.targetless_paths.push(items.iter().map(copy_entry).collect());
                            continue;
                        }
                        let decoded =
                            (op == "=")
                                .then(|| block(value))
                                .flatten()
                                .and_then(|items| {
                                    Some(PathDeclaration {
                                        target: last_atom(items, "leads_to_tech")?.to_owned(),
                                        research_cost_coeff: last_atom(
                                            items,
                                            "research_cost_coeff",
                                        )
                                        .and_then(|v| v.parse::<f64>().ok())
                                        .filter(|n| n.is_finite()),
                                        ignore_for_layout: match last_atom(
                                            items,
                                            "ignore_for_layout",
                                        ) {
                                            Some("yes") => Some(true),
                                            Some("no") => Some(false),
                                            _ => None,
                                        },
                                        raw: items.iter().map(copy_entry).collect(),
                                    })
                                });
                        if let Some(path) = decoded {
                            out.incoming
                                .entry(path.target.clone())
                                .or_default()
                                .insert(tech.id.clone());
                            tech.outgoing_paths.push(path);
                        } else {
                            out.diagnostics.push(format!(
                                "unresolved path target in {}:{}",
                                tech.source, tech.id
                            ));
                        }
                    }
                    "dependencies" => {
                        if let Some(dependencies) = (op == "=").then(|| block(value)).flatten() {
                            for dependency in dependencies {
                                if let Entry::Assign { key, op, value } = dependency {
                                    if op == "=" {
                                        if let Some(coefficient) = number(value) {
                                            tech.dependencies.push(DependencyDeclaration {
                                                target: key.clone(),
                                                coefficient,
                                            });
                                            continue;
                                        }
                                    }
                                }
                                tech.unresolved_dependencies = true;
                            }
                        } else {
                            tech.unresolved_dependencies = true;
                        }
                    }
                    "categories" if op == "=" => {
                        bare_atoms(value, &mut tech.categories);
                    }
                    "tags" if op == "=" => {
                        bare_atoms(value, &mut tech.tags);
                    }
                    "allow" => tech.allow_blocks.push(copy_entry(entry)),
                    "allow_branch" => tech.allow_branch_blocks.push(copy_entry(entry)),
                    key if key.eq_ignore_ascii_case("xor") => {
                        tech.unresolved_exclusions |=
                            op != "=" || !bare_atoms(value, &mut tech.mutually_exclusive);
                    }
                    _ => {}
                }
            }
            out.by_id
                .entry(tech.id.clone())
                .or_default()
                .push(out.records.len());
            out.records.push(tech);
        }
        out
    }

    /// Includes duplicates, without deciding source precedence.
    pub fn iter(&self) -> impl Iterator<Item = &Technology> {
        self.records.iter()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// A declaration only if the ID resolves uniquely.
    pub fn find(&self, id: &str) -> Option<&Technology> {
        match self.by_id.get(id)?.as_slice() {
            [index] => self.records.get(*index),
            _ => None,
        }
    }

    pub fn query(&self, id: &str, facts: &TriggerFacts) -> Result<TechQuery, String> {
        self.query_internal(id, facts, None)
    }

    /// Like query, but allows the caller to explicitly bind ROOT to observed
    /// country facts when evaluating the local allow/allow_branch gates.
    /// Does not infer ROOT, resolve other scopes, or propagate branch visibility.
    pub fn query_with_root(
        &self,
        id: &str,
        facts: &TriggerFacts,
        root: &TriggerFacts,
    ) -> Result<TechQuery, String> {
        self.query_internal(id, facts, Some(root))
    }

    fn query_internal(
        &self,
        id: &str,
        facts: &TriggerFacts,
        root: Option<&TriggerFacts>,
    ) -> Result<TechQuery, String> {
        let tech = self.find(id).ok_or_else(|| {
            if self.by_id.contains_key(id) {
                format!("ambiguous technology ID {id:?}: several declarations")
            } else {
                format!("unknown technology ID {id:?}")
            }
        })?;
        let inbound: Vec<_> = self
            .incoming
            .get(id)
            .into_iter()
            .flatten()
            .map(|predecessor| {
                let value = researched(facts, predecessor);
                // When duplicate source definitions disagree on this edge, active source
                // precedence can change whether there is a prerequisite at all.
                let definitive_edge = self.by_id.get(predecessor).is_some_and(|indices| {
                    indices.iter().all(|index| {
                        self.records[*index]
                            .outgoing_paths
                            .iter()
                            .any(|e| e.target == id)
                    })
                });
                (
                    predecessor.clone(),
                    if definitive_edge {
                        value
                    } else {
                        Truth::Unknown
                    },
                )
            })
            .collect();

        let incoming_path = if inbound.is_empty() && self.diagnostics.is_empty() {
            Truth::True
        } else {
            let baseline = if self.diagnostics.is_empty() {
                Truth::False
            } else {
                Truth::Unknown
            };
            inbound
                .iter()
                .fold(baseline, |result, (_, value)| result.or(*value))
        };
        let dependency_facts: Vec<_> = tech
            .dependencies
            .iter()
            .map(|dep| (dep.target.clone(), researched(facts, &dep.target)))
            .collect();
        let exclusion_facts: Vec<_> = tech
            .mutually_exclusive
            .iter()
            .map(|target| (target.clone(), researched(facts, target)))
            .collect();
        let dependencies = tech.dependencies.iter().zip(dependency_facts.iter()).fold(
            if tech.unresolved_dependencies {
                Truth::Unknown
            } else {
                Truth::True
            },
            |result, (dep, (_, value))| {
                // All 1.20.2.1 declarations use = 1. Do not invent other levels or coefficients.
                result.and(if dep.coefficient == 1.0 {
                    *value
                } else {
                    Truth::Unknown
                })
            },
        );
        let exclusive = exclusion_facts.iter().fold(
            if tech.unresolved_exclusions {
                Truth::Unknown
            } else {
                Truth::True
            },
            |result, (_, value)| result.and(value.negate()),
        );
        let prerequisites = incoming_path.and(dependencies).and(exclusive);
        Ok(TechQuery {
            researched: researched(facts, id),
            inbound,
            dependency_facts,
            exclusion_facts,
            incoming_path,
            dependencies,
            exclusive,
            prerequisites,
            allow: evaluate_gate(&tech.allow_blocks, facts, root),
            allow_branch: evaluate_gate(&tech.allow_branch_blocks, facts, root),
        })
    }
}

/// Explicit caller observations for research mechanics not modeled by the
/// direct declaration query. These confirmations are required; they are never
/// inferred from the date, costs, factory counts or any observed technology.
/// ROOT is bound to the same selected country only when explicitly requested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResearchCompletionConfirmation {
    pub time_completed: bool,
    pub slot_confirmed: bool,
    pub tree_selection_confirmed: bool,
    pub bind_root_to_selected_country: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResearchCompletionError {
    InvalidCountry {
        country: String,
    },
    CountryScopeMismatch {
        requested: String,
        observed: Option<String>,
        scope: Scope,
    },
    UnconfirmedConditions {
        confirmation: ResearchCompletionConfirmation,
    },
    IncompleteCatalog {
        diagnostics: usize,
    },
    UnknownTechnology {
        id: String,
    },
    AmbiguousTechnology {
        id: String,
        count: usize,
    },
    CatalogQuery {
        message: String,
    },
    AlreadyResearched,
    ResearchStatusUnknown,
    Blocked {
        prerequisites: Truth,
        allow: Truth,
        allow_branch: Truth,
    },
}

impl std::fmt::Display for ResearchCompletionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ResearchCompletionError {}

/// Receipt of an explicitly confirmed canonical research-membership change.
/// No research points, time slots, tree visibility, modifiers, equipment or
/// building availability, statistics or other unlocks were calculated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchCompletionReceipt {
    pub country: String,
    pub technology: String,
    pub source: String,
    pub previous_researched: bool,
    pub researched: bool,
    pub prerequisites: Truth,
    pub allow: Truth,
    pub allow_branch: Truth,
    pub confirmation: ResearchCompletionConfirmation,
}

impl TechnologyCatalog {
    /// Project one caller-confirmed research completion for the exact observed
    /// country, only if the canonical membership is explicitly false and all
    /// direct prerequisite, allow and allow_branch observations evaluate true.
    /// Missing facts, source ambiguity, an incomplete technology catalog or
    /// any blocked/unresolved gate reject the change without mutation.
    ///
    /// This is not research simulation. The caller confirms elapsed research,
    /// slot eligibility and selection in the actual tree independently. Only
    /// the existing bool in country.technologies is changed false -> true;
    /// modifiers, capabilities, unlocked items and other facts remain untouched.
    pub fn complete_observed_research(
        &self,
        country: &str,
        id: &str,
        facts: &mut TriggerFacts,
        confirmation: ResearchCompletionConfirmation,
    ) -> Result<ResearchCompletionReceipt, ResearchCompletionError> {
        use ResearchCompletionError::*;
        if country.len() != 3
            || !country
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(InvalidCountry {
                country: country.to_owned(),
            });
        }
        if facts.scope != Scope::Country || facts.country.tag.as_deref() != Some(country) {
            return Err(CountryScopeMismatch {
                requested: country.to_owned(),
                observed: facts.country.tag.clone(),
                scope: facts.scope,
            });
        }
        if !confirmation.time_completed
            || !confirmation.slot_confirmed
            || !confirmation.tree_selection_confirmed
        {
            return Err(UnconfirmedConditions { confirmation });
        }
        if !self.diagnostics.is_empty() {
            return Err(IncompleteCatalog {
                diagnostics: self.diagnostics.len(),
            });
        }
        let Some(indices) = self.by_id.get(id) else {
            return Err(UnknownTechnology { id: id.to_owned() });
        };
        let [index] = indices.as_slice() else {
            return Err(AmbiguousTechnology {
                id: id.to_owned(),
                count: indices.len(),
            });
        };
        let tech = &self.records[*index];
        let root = confirmation
            .bind_root_to_selected_country
            .then_some(&*facts);
        let query = self
            .query_internal(id, facts, root)
            .map_err(|message| CatalogQuery { message })?;
        match query.researched {
            Truth::True => return Err(AlreadyResearched),
            Truth::Unknown => return Err(ResearchStatusUnknown),
            Truth::False => {}
        }
        if query.prerequisites != Truth::True
            || query.allow != Truth::True
            || query.allow_branch != Truth::True
        {
            return Err(Blocked {
                prerequisites: query.prerequisites,
                allow: query.allow,
                allow_branch: query.allow_branch,
            });
        }
        let receipt = ResearchCompletionReceipt {
            country: country.to_owned(),
            technology: tech.id.clone(),
            source: tech.source.clone(),
            previous_researched: false,
            researched: true,
            prerequisites: query.prerequisites,
            allow: query.allow,
            allow_branch: query.allow_branch,
            confirmation,
        };
        // The direct query established explicit false in this exact map entry;
        // insertion would incorrectly turn absent/unknown into a known fact.
        *facts
            .country
            .technologies
            .get_mut(id)
            .expect("validated known incomplete technology") = true;
        Ok(receipt)
    }
}

/// A direct equipment token can remain a literal technology declaration even
/// when its separate equipment source is absent or ambiguous. Exact
/// resolution says only that a unique raw definition is indexed, not that the
/// item can be produced or has become available.
#[derive(Debug, Clone, Copy)]
pub enum DirectEquipmentResolution<'a> {
    MissingDefinition,
    AmbiguousDefinition {
        count: usize,
    },
    InvalidSource,
    Exact {
        definition: &'a crate::production::Definition,
        source_path: &'a str,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct DirectEquipmentDeclaration<'a> {
    pub token: &'a str,
    /// Technology file AST: outer technology container, technology entry,
    /// direct enable_equipments field, and bare item inside its block.
    pub raw_path: [usize; 4],
    pub equipment: DirectEquipmentResolution<'a>,
}

/// A read-only direct declaration observation for one explicitly researched
/// technology. None means no direct enable_equipments field was observed;
/// Some(empty) means an explicit empty literal block. Neither implies the
/// absence of equipment availability from other, conditional or inherited
/// sources. No game unlock or stock change is performed.
#[derive(Debug)]
pub struct ObservedResearchEquipmentDeclarations<'a> {
    pub country: String,
    pub technology: &'a crate::production::Definition,
    pub technology_source: &'a str,
    pub direct_items: Option<Vec<DirectEquipmentDeclaration<'a>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResearchEquipmentProjectionError {
    InvalidCountry {
        country: String,
    },
    CountryScopeMismatch {
        requested: String,
        observed: Option<String>,
        scope: Scope,
    },
    IncompleteCatalog {
        errors: usize,
    },
    UnknownTechnology {
        id: String,
    },
    AmbiguousTechnology {
        id: String,
        count: usize,
    },
    InvalidTechnologySource,
    NotResearched,
    ResearchStatusUnknown,
    AmbiguousDirectField {
        count: usize,
    },
    MalformedDirectField {
        field_index: usize,
    },
    NonLiteralItem {
        item_index: usize,
    },
    InvalidItemToken {
        item_index: usize,
        token: String,
    },
    DuplicateItem {
        token: String,
        first_index: usize,
        repeated_index: usize,
    },
}

impl std::fmt::Display for ResearchEquipmentProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ResearchEquipmentProjectionError {}

fn direct_equipment_field(entry: &Entry) -> bool {
    match entry {
        Entry::Assign { key, .. } => key == "enable_equipments",
        Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) => key == "enable_equipments",
        _ => false,
    }
}

fn literal_equipment_token(token: &str) -> bool {
    token
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn observe_exact_equipment<'a>(catalog: &'a Catalog, id: &str) -> DirectEquipmentResolution<'a> {
    let candidates = catalog.find(Kind::Equipment, id);
    match candidates.as_slice() {
        [] => DirectEquipmentResolution::MissingDefinition,
        [definition] => {
            if catalog.raw_definition(definition).is_none() {
                return DirectEquipmentResolution::InvalidSource;
            }
            let Some(source) = catalog.files.get(definition.file) else {
                return DirectEquipmentResolution::InvalidSource;
            };
            DirectEquipmentResolution::Exact {
                definition,
                source_path: &source.path,
            }
        }
        _ => DirectEquipmentResolution::AmbiguousDefinition {
            count: candidates.len(),
        },
    }
}

/// Project only the exact literal direct enable_equipments block in one raw
/// technology source. A clean caller-selected Catalog and a unique exact
/// technology ID are required, as is a canonical known-true research
/// observation for the exact selected country scope. False and missing
/// research membership are distinct rejections.
///
/// Repeated direct fields, dynamic/malformed items or duplicate tokens are
/// rejected, not merged. Nested/conditional declarations are never evaluated.
/// The separate equipment lookup retains missing/ambiguous definitions without
/// substituting variants or resolving inheritance. This is an observation of
/// direct declarations, not buildability, a full unlock set or game effects.
pub fn project_researched_equipment_declarations<'a>(
    catalog: &'a Catalog,
    country: &str,
    technology: &str,
    facts: &TriggerFacts,
) -> Result<ObservedResearchEquipmentDeclarations<'a>, ResearchEquipmentProjectionError> {
    use ResearchEquipmentProjectionError::*;
    if country.len() != 3
        || !country
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return Err(InvalidCountry {
            country: country.to_owned(),
        });
    }
    if facts.scope != Scope::Country || facts.country.tag.as_deref() != Some(country) {
        return Err(CountryScopeMismatch {
            requested: country.to_owned(),
            observed: facts.country.tag.clone(),
            scope: facts.scope,
        });
    }
    if !catalog.errors.is_empty() {
        return Err(IncompleteCatalog {
            errors: catalog.errors.len(),
        });
    }
    let candidates = catalog.find(Kind::Technology, technology);
    let definition = match candidates.as_slice() {
        [] => {
            return Err(UnknownTechnology {
                id: technology.to_owned(),
            });
        }
        [definition] => *definition,
        _ => {
            return Err(AmbiguousTechnology {
                id: technology.to_owned(),
                count: candidates.len(),
            });
        }
    };
    let entries = catalog
        .raw_definition(definition)
        .ok_or(InvalidTechnologySource)?;
    let source = catalog
        .files
        .get(definition.file)
        .ok_or(InvalidTechnologySource)?;
    match facts.country.technologies.get(technology) {
        None => return Err(ResearchStatusUnknown),
        Some(false) => return Err(NotResearched),
        Some(true) => {}
    }
    let fields: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| direct_equipment_field(entry))
        .collect();
    let direct_items = match fields.as_slice() {
        [] => None,
        [(field_index, field)] => {
            let Entry::Assign {
                op,
                value: Value::Block(items),
                ..
            } = field
            else {
                return Err(MalformedDirectField {
                    field_index: *field_index,
                });
            };
            if op != "=" {
                return Err(MalformedDirectField {
                    field_index: *field_index,
                });
            }
            let mut projected = Vec::with_capacity(items.len());
            let mut already_seen = BTreeMap::new();
            for (item_index, item) in items.iter().enumerate() {
                let Entry::Bare(Value::Atom(token)) = item else {
                    return Err(NonLiteralItem { item_index });
                };
                if !literal_equipment_token(token) {
                    return Err(InvalidItemToken {
                        item_index,
                        token: token.clone(),
                    });
                }
                if let Some(first_index) = already_seen.insert(token.as_str(), item_index) {
                    return Err(DuplicateItem {
                        token: token.clone(),
                        first_index,
                        repeated_index: item_index,
                    });
                }
                projected.push(DirectEquipmentDeclaration {
                    token,
                    raw_path: [definition.outer, definition.inner, *field_index, item_index],
                    equipment: observe_exact_equipment(catalog, token),
                });
            }
            Some(projected)
        }
        _ => {
            return Err(AmbiguousDirectField {
                count: fields.len(),
            });
        }
    };
    Ok(ObservedResearchEquipmentDeclarations {
        country: country.to_owned(),
        technology: definition,
        technology_source: &source.path,
        direct_items,
    })
}
