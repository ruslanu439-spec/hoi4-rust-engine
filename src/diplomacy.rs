//! Index start-date diplomatic declarations, not simulated diplomatic state.
use crate::{
    country::{DeferredFutureSuffix, parse_country_history_with_future_prefix},
    history::Date,
    script::{Entry, Value, parse},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Explicit,
    ConditionalOrUnknownScope,
    DynamicOrUnknownTarget,
    UnrecognizedForm,
    UnresolvedDefinition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub path: PathBuf,
    pub history_country: String,
    pub actor: Option<String>,
    pub date: Option<Date>,
    pub context: Vec<String>,
    /// Zero-based indexes in the parsed trees, relative to the original file.
    pub entry_path: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Declaration {
    pub origin: Source,
    pub command: String,
    pub operator: String,
    pub resolution: Resolution,
    pub target: Option<String>,
    /// Command-specific symbolic operand, e.g. template, modifier or war goal.
    pub parameter: Option<String>,
    pub active: Option<bool>,
    pub raw: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Definition {
    pub id: String,
    pub path: PathBuf,
    pub entry_path: Vec<usize>,
    pub raw: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReadError {
    pub path: PathBuf,
    pub error: String,
}

/// A country-history file indexed only through a proven strict prefix.
/// This is not an unreadable-file failure and its omitted commands were
/// never indexed, even as unresolved diplomatic declarations.
#[derive(Debug, PartialEq, Eq)]
pub struct DeferredCountrySuffix {
    pub path: PathBuf,
    pub history_country: String,
    pub suffix: DeferredFutureSuffix,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DiplomacyDataset {
    pub as_of: Date,
    /// Indexed country histories, including any proven prefixes listed separately.
    pub country_files_parsed: usize,
    /// Explicit syntax only, never a claim of active in-game relations.
    pub declarations: Vec<Declaration>,
    pub unresolved: Vec<Declaration>,
    pub faction_templates: Vec<Definition>,
    pub opinion_modifiers: Vec<Definition>,
    /// Fatal read/parse failures only; proven omissions are recorded separately.
    pub unreadable_files: Vec<ReadError>,
    pub deferred_country_suffixes: Vec<DeferredCountrySuffix>,
    // Immutable copies bind selected observations to exact loaded source records.
    verified_explicit: Vec<Declaration>,
}

struct Known {
    tags: BTreeSet<String>,
    templates: BTreeSet<String>,
    opinions: BTreeSet<String>,
}

impl DiplomacyDataset {
    /// Index base-game files only. Records stay in original source order per
    /// file and are filtered by literal top-level history date. No DLC,
    /// simulation, conditions, scripted effects or save state are evaluated.
    pub fn load(root: &Path, as_of: Date) -> Result<Self, String> {
        let histories = files(root, "history/countries")?;
        let mut tags: BTreeSet<_> = histories.iter().filter_map(|p| history_tag(p)).collect();
        let mut result = Self {
            as_of,
            country_files_parsed: 0,
            declarations: Vec::new(),
            unresolved: Vec::new(),
            faction_templates: Vec::new(),
            opinion_modifiers: Vec::new(),
            unreadable_files: Vec::new(),
            deferred_country_suffixes: Vec::new(),
            verified_explicit: Vec::new(),
        };
        if root.join("common/country_tags").is_dir() {
            for path in files(root, "common/country_tags")? {
                for entry in result.read(root, &path).unwrap_or_default() {
                    if let Entry::Assign {
                        key,
                        op,
                        value: Value::Atom(_),
                    } = entry
                        && op == "="
                        && literal_tag_format(&key)
                    {
                        tags.insert(key);
                    }
                }
            }
        }
        for path in files(root, "common/factions/templates")? {
            if let Some(tree) = result.read(root, &path) {
                definitions(&path, tree, &[], &mut result.faction_templates);
            }
        }
        for path in files(root, "common/opinion_modifiers")? {
            let Some(tree) = result.read(root, &path) else {
                continue;
            };
            for (i, entry) in tree.into_iter().enumerate() {
                if let Entry::Assign {
                    key,
                    op,
                    value: Value::Block(entries),
                } = entry
                    && key == "opinion_modifiers"
                    && op == "="
                {
                    definitions(&path, entries, &[i], &mut result.opinion_modifiers);
                }
            }
        }
        let known = Known {
            tags,
            templates: result
                .faction_templates
                .iter()
                .map(|d| d.id.clone())
                .collect(),
            opinions: result
                .opinion_modifiers
                .iter()
                .map(|d| d.id.clone())
                .collect(),
        };
        for path in histories {
            let Some(country) = history_tag(&path) else {
                result.unreadable_files.push(ReadError {
                    path,
                    error: "cannot identify country tag in history filename".into(),
                });
                continue;
            };
            let Some(tree) = result.read_history(root, &path, &country) else {
                continue;
            };
            result.country_files_parsed += 1;
            let source = Source {
                path,
                history_country: country.clone(),
                actor: Some(country),
                date: None,
                context: Vec::new(),
                entry_path: Vec::new(),
            };
            result.scan(&known, &source, tree, false);
        }
        Ok(result)
    }

    fn read_history(&mut self, root: &Path, path: &Path, country: &str) -> Option<Vec<Entry>> {
        // The history-only proof requires exact UTF-8 and the same strict
        // parser as the ordinary catalog reader. It never uses Jomini or
        // parses an incomplete future suffix into diplomatic observations.
        match fs::read_to_string(root.join(path))
            .map_err(|e| e.to_string())
            .and_then(|text| parse_country_history_with_future_prefix(&text, self.as_of))
        {
            Ok((tree, diagnostic)) => {
                if let Some(suffix) = diagnostic {
                    self.deferred_country_suffixes.push(DeferredCountrySuffix {
                        path: path.into(),
                        history_country: country.into(),
                        suffix,
                    });
                }
                Some(tree)
            }
            Err(error) => {
                self.unreadable_files.push(ReadError {
                    path: path.into(),
                    error,
                });
                None
            }
        }
    }

    fn read(&mut self, root: &Path, path: &Path) -> Option<Vec<Entry>> {
        match fs::read_to_string(root.join(path))
            .map_err(|e| e.to_string())
            .and_then(|s| parse(&s))
        {
            Ok(tree) => Some(tree),
            Err(error) => {
                self.unreadable_files.push(ReadError {
                    path: path.into(),
                    error,
                });
                None
            }
        }
    }

    fn scan(&mut self, known: &Known, source: &Source, entries: Vec<Entry>, deferred: bool) {
        for (i, entry) in entries.into_iter().enumerate() {
            let mut here = source.clone();
            here.entry_path.push(i);
            let (key, op, value) = match entry {
                Entry::Assign { key, op, value } => (key, op, value),
                Entry::Bare(Value::Block(nested)) | Entry::Bare(Value::Tagged(_, nested)) => {
                    here.context.push("<anonymous block>".into());
                    here.actor = None;
                    self.scan(known, &here, nested, true);
                    continue;
                }
                Entry::Bare(Value::Atom(_)) => continue,
            };
            let command = key.to_ascii_lowercase();
            if is_declaration(&command) {
                let mut facts = Facts::default();
                let resolution = if op == "=" {
                    describe(&command, &value, known, &mut facts)
                } else {
                    Resolution::UnrecognizedForm
                };
                let record = Declaration {
                    origin: here,
                    command,
                    operator: op,
                    resolution: if deferred {
                        Resolution::ConditionalOrUnknownScope
                    } else {
                        resolution
                    },
                    target: facts.target,
                    parameter: facts.parameter,
                    active: facts.active,
                    raw: value,
                };
                if record.resolution == Resolution::Explicit {
                    self.verified_explicit.push(copy_declaration(&record));
                    self.declarations.push(record);
                } else {
                    self.unresolved.push(record);
                }
                continue;
            }
            if matches!(
                command.as_str(),
                "limit" | "trigger" | "triggers" | "modifier" | "available" | "visible"
            ) {
                continue;
            }
            let (nested, tagged) = match value {
                Value::Block(nested) => (nested, false),
                Value::Tagged(_, nested) => (nested, true),
                Value::Atom(_) => continue,
            };
            here.context.push(key.clone());
            let mut deferred_nested = deferred || tagged || op != "=";
            if let Some(date) =
                Date::parse(&key).filter(|_| source.entry_path.is_empty() && !deferred_nested)
            {
                if date > self.as_of {
                    continue;
                }
                here.date = Some(date);
            } else if known.tags.contains(&key) && !tagged && op == "=" {
                here.actor = Some(key);
            } else {
                deferred_nested = true;
                if !matches!(
                    command.as_str(),
                    "if" | "else_if" | "else" | "hidden_effect" | "random" | "random_list"
                ) {
                    here.actor = None;
                }
            }
            self.scan(known, &here, nested, deferred_nested);
        }
    }
}

fn files(root: &Path, dir: &str) -> Result<Vec<PathBuf>, String> {
    let list = fs::read_dir(root.join(dir)).map_err(|e| format!("{dir}: {e}"))?;
    let mut paths = Vec::new();
    for entry in list {
        let entry = entry.map_err(|e| format!("{dir}: {e}"))?;
        if entry
            .file_type()
            .map_err(|e| format!("{dir}: {e}"))?
            .is_file()
            && Path::new(&entry.file_name())
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            paths.push(Path::new(dir).join(entry.file_name()));
        }
    }
    paths.sort();
    Ok(paths)
}

fn literal_tag_format(key: &str) -> bool {
    key.len() == 3
        && key.as_bytes()[0].is_ascii_uppercase()
        && key
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn history_tag(path: &Path) -> Option<String> {
    let key = path.file_stem()?.to_str()?.split_whitespace().next()?;
    literal_tag_format(key).then(|| key.to_owned())
}

fn definitions(path: &Path, tree: Vec<Entry>, base: &[usize], out: &mut Vec<Definition>) {
    for (i, entry) in tree.into_iter().enumerate() {
        if let Entry::Assign {
            key,
            op,
            value: raw @ Value::Block(_),
        } = entry
            && op == "="
        {
            let mut entry_path = base.to_owned();
            entry_path.push(i);
            out.push(Definition {
                id: key,
                path: path.into(),
                entry_path,
                raw,
            });
        }
    }
}

fn is_declaration(command: &str) -> bool {
    matches!(
        command,
        "add_to_faction"
            | "remove_from_faction"
            | "create_faction"
            | "create_faction_from_template"
            | "dismantle_faction"
            | "leave_faction"
            | "set_faction_leader"
            | "set_faction_name"
            | "diplomatic_relation"
            | "give_guarantee"
            | "give_military_access"
            | "give_market_access"
            | "set_truce"
            | "recall_attache"
            | "break_embargo"
            | "send_embargo"
            | "add_opinion_modifier"
            | "remove_opinion_modifier"
            | "reverse_add_opinion_modifier"
            | "reverse_remove_opinion_modifier"
            | "add_relation_modifier"
            | "remove_relation_modifier"
            | "set_relation_rule"
            | "add_relation_rule_override"
            | "remove_relation_rule_override"
            | "puppet"
            | "end_puppet"
            | "release_puppet"
            | "release_puppet_on_controlled"
            | "release_autonomy"
            | "set_autonomy"
            | "declare_war_on"
            | "add_to_war"
            | "white_peace"
            | "create_wargoal"
            | "remove_wargoal"
    )
}

#[derive(Default)]
struct Facts {
    target: Option<String>,
    parameter: Option<String>,
    active: Option<bool>,
}

fn atom(value: &Value) -> Option<&str> {
    match value {
        Value::Atom(s) => Some(s),
        _ => None,
    }
}
fn fields<'a>(value: &'a Value, allowed: &[&str]) -> Option<BTreeMap<&'a str, &'a Value>> {
    let Value::Block(entries) = value else {
        return None;
    };
    let mut fields = BTreeMap::new();
    for entry in entries {
        let Entry::Assign { key, op, value } = entry else {
            return None;
        };
        if op != "="
            || !allowed.contains(&key.as_str())
            || fields.insert(key.as_str(), value).is_some()
        {
            return None;
        }
    }
    Some(fields)
}

fn describe(command: &str, value: &Value, known: &Known, facts: &mut Facts) -> Resolution {
    use Resolution::{DynamicOrUnknownTarget, Explicit, UnrecognizedForm, UnresolvedDefinition};
    let assign = |facts: &mut Facts, target: &str| {
        facts.target = Some(target.to_owned());
        if known.tags.contains(target) {
            Explicit
        } else {
            DynamicOrUnknownTarget
        }
    };
    match command {
        "add_to_faction"
        | "remove_from_faction"
        | "end_puppet"
        | "release_puppet"
        | "give_guarantee"
        | "give_military_access"
        | "give_market_access" => {
            atom(value).map_or(UnrecognizedForm, |target| assign(facts, target))
        }
        "create_faction_from_template" => {
            let params = fields(value, &["template", "name", "icon", "color"]);
            let template = atom(value).or_else(|| atom(params.as_ref()?.get("template")?));
            let Some(template) = template else {
                return UnrecognizedForm;
            };
            facts.parameter = Some(template.to_owned());
            if known.templates.contains(template) {
                Explicit
            } else {
                UnresolvedDefinition
            }
        }
        "create_faction" | "set_faction_name" => {
            let Some(name) = atom(value) else {
                return UnrecognizedForm;
            };
            facts.parameter = Some(name.to_owned());
            Explicit
        }
        "dismantle_faction" | "leave_faction" | "set_faction_leader" => {
            if atom(value) == Some("yes") {
                Explicit
            } else {
                UnrecognizedForm
            }
        }
        "diplomatic_relation" => {
            let Some(b) = fields(value, &["country", "relation", "active"]) else {
                return UnrecognizedForm;
            };
            let (Some(target), Some(relation), Some(active)) = (
                b.get("country").and_then(|x| atom(x)),
                b.get("relation").and_then(|x| atom(x)),
                b.get("active").and_then(|x| atom(x)),
            ) else {
                return UnrecognizedForm;
            };
            facts.active = match active {
                "yes" => Some(true),
                "no" => Some(false),
                _ => return UnrecognizedForm,
            };
            facts.parameter = Some(relation.to_owned());
            assign(facts, target)
        }
        "add_opinion_modifier"
        | "remove_opinion_modifier"
        | "reverse_add_opinion_modifier"
        | "reverse_remove_opinion_modifier"
        | "add_relation_modifier"
        | "remove_relation_modifier" => {
            let Some(b) = fields(value, &["target", "modifier"]) else {
                return UnrecognizedForm;
            };
            let (Some(target), Some(modifier)) = (
                b.get("target").and_then(|x| atom(x)),
                b.get("modifier").and_then(|x| atom(x)),
            ) else {
                return UnrecognizedForm;
            };
            facts.parameter = Some(modifier.to_owned());
            let status = assign(facts, target);
            if status == Explicit
                && command.contains("opinion")
                && !known.opinions.contains(modifier)
            {
                UnresolvedDefinition
            } else {
                status
            }
        }
        "puppet" | "white_peace" => {
            let layout: (&[&str], &str) = if command == "puppet" {
                (&["target", "end_wars", "end_civil_wars"], "target")
            } else {
                (&["tag", "message"], "tag")
            };
            let params = fields(value, layout.0);
            atom(value)
                .or_else(|| atom(params.as_ref()?.get(layout.1)?))
                .map_or(UnrecognizedForm, |target| assign(facts, target))
        }
        "set_autonomy" | "release_autonomy" => {
            let Some(b) = fields(
                value,
                &[
                    "target",
                    "autonomy_state",
                    "autonomous_state",
                    "freedom_level",
                    "end_wars",
                    "end_civil_wars",
                    "keep_subjects",
                    "release_non_owned_controlled",
                    "force_change_controller_for_non_ally_controlled",
                ],
            ) else {
                return UnrecognizedForm;
            };
            let Some(target) = b.get("target").and_then(|x| atom(x)) else {
                return UnrecognizedForm;
            };
            let state = match (b.get("autonomy_state"), b.get("autonomous_state")) {
                (Some(state), None) | (None, Some(state)) => atom(state),
                _ => None,
            };
            let Some(state) = state else {
                return UnrecognizedForm;
            };
            facts.parameter = Some(state.to_owned());
            assign(facts, target)
        }
        "declare_war_on" | "create_wargoal" | "add_to_war" => {
            let (allowed, target, param): (&[&str], _, _) = if command == "add_to_war" {
                (
                    &[
                        "targeted_alliance",
                        "enemy",
                        "hostility_reason",
                        "single_target_only",
                    ],
                    "enemy",
                    "targeted_alliance",
                )
            } else {
                (
                    &["target", "type", "generator", "expire", "expiration"],
                    "target",
                    "type",
                )
            };
            let Some(b) = fields(value, allowed) else {
                return UnrecognizedForm;
            };
            let (Some(target), Some(param)) = (
                b.get(target).and_then(|x| atom(x)),
                b.get(param).and_then(|x| atom(x)),
            ) else {
                return UnrecognizedForm;
            };
            facts.parameter = Some(param.to_owned());
            let status = assign(facts, target);
            if command == "add_to_war" && !known.tags.contains(param) {
                DynamicOrUnknownTarget
            } else {
                status
            }
        }
        _ => UnrecognizedForm,
    }
}

/// Canonical observation fields, not an engine diplomatic effect or rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObservedRelationKind {
    Guarantee,
    MilitaryAccessTo,
    NonAggressionPact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedRelationReceipt {
    pub origin: Source,
    pub kind: ObservedRelationKind,
    /// Country whose canonical trigger map contains the observation.
    pub country: String,
    pub other: String,
    pub active: bool,
    /// Previous caller observation; None is unknown, not false.
    pub previous: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedRelationError {
    DuplicateSelection {
        origin: Source,
    },
    MissingOrAmbiguousSource {
        origin: Source,
    },
    UnresolvedSource {
        origin: Source,
    },
    SourceMetadataMismatch {
        origin: Source,
    },
    UnsupportedDeclaration {
        origin: Source,
    },
    SelfRelation {
        origin: Source,
    },
    MissingOrInvalidCountry {
        country: String,
    },
    ConflictingObservation {
        country: String,
        other: String,
        kind: ObservedRelationKind,
        existing: bool,
        selected: bool,
    },
    MissingReciprocalPact {
        origin: Source,
    },
}

impl ObservedRelationKind {
    fn map(self, facts: &crate::triggers::CountryFacts) -> &BTreeMap<String, bool> {
        match self {
            Self::Guarantee => &facts.guarantees,
            Self::MilitaryAccessTo => &facts.military_access_to,
            Self::NonAggressionPact => &facts.non_aggression_pacts,
        }
    }
    pub(crate) fn map_mut(
        self,
        facts: &mut crate::triggers::CountryFacts,
    ) -> &mut BTreeMap<String, bool> {
        match self {
            Self::Guarantee => &mut facts.guarantees,
            Self::MilitaryAccessTo => &mut facts.military_access_to,
            Self::NonAggressionPact => &mut facts.non_aggression_pacts,
        }
    }
}

/// Exact direct relation syntax shared by the sealed history declaration
/// checker and explicitly caller-selected isolated runtime transitions.
struct DecodedRelation<'a> {
    kind: ObservedRelationKind,
    target: &'a str,
    parameter: Option<&'a str>,
    explicit_active: Option<bool>,
    active: bool,
}

impl<'a> DecodedRelation<'a> {
    fn canonical(&self, actor: &'a str) -> (&'a str, &'a str) {
        // A grant gives access TO the target; the recipient's canonical
        // trigger map answers whether it has access to the grantor.
        if self.kind == ObservedRelationKind::MilitaryAccessTo {
            (self.target, actor)
        } else {
            (actor, self.target)
        }
    }
}

fn decode_relation<'a>(
    command: &str,
    operator: &str,
    raw: &'a Value,
) -> Option<DecodedRelation<'a>> {
    use ObservedRelationKind::*;
    if operator != "=" {
        return None;
    }
    let decoded = match command {
        "give_guarantee" | "give_military_access" => DecodedRelation {
            kind: if command == "give_guarantee" {
                Guarantee
            } else {
                MilitaryAccessTo
            },
            target: atom(raw)?,
            parameter: None,
            explicit_active: None,
            active: true,
        },
        "diplomatic_relation" => {
            let b = fields(raw, &["country", "relation", "active"])?;
            let target = atom(b.get("country")?)?;
            let relation = atom(b.get("relation")?)?;
            let active = match atom(b.get("active")?)? {
                "yes" => true,
                "no" => false,
                _ => return None,
            };
            DecodedRelation {
                kind: match relation {
                    "guarantee" => Guarantee,
                    "military_access" => MilitaryAccessTo,
                    "non_aggression_pact" => NonAggressionPact,
                    _ => return None,
                },
                target,
                parameter: Some(relation),
                explicit_active: Some(active),
                active,
            }
        }
        _ => return None,
    };
    literal_tag_format(decoded.target).then_some(decoded)
}

/// Recognize direct directional relation assignments only in an admitted
/// literal effect-list position. Standalone reciprocal NAP batches are a
/// separate API; never expose a one-sided pact to an intermediate guard.
pub(crate) fn decode_directional_entry<'a>(
    actor: Option<&'a str>,
    entry: &'a Entry,
) -> Option<Result<(ObservedRelationKind, &'a str, &'a str, bool), crate::effects::HaltReason>> {
    use crate::effects::HaltReason::*;
    let Entry::Assign { key, op, value } = entry else {
        return None;
    };
    if !matches!(
        key.as_str(),
        "give_guarantee" | "give_military_access" | "diplomatic_relation"
    ) {
        return None;
    }
    Some((|| {
        let actor = actor
            .filter(|tag| literal_tag_format(tag))
            .ok_or(WrongOrUnknownScope)?;
        let decoded = decode_relation(key, op, value).ok_or(InvalidShape)?;
        if actor == decoded.target {
            return Err(InvalidShape);
        }
        if decoded.kind == ObservedRelationKind::NonAggressionPact {
            return Err(UnsupportedEffect);
        }
        let (country, other) = decoded.canonical(actor);
        Ok((decoded.kind, country, other, decoded.active))
    })())
}
fn literal_relation(d: &Declaration) -> Option<(ObservedRelationKind, &str, &str, bool)> {
    if d.resolution != Resolution::Explicit {
        return None;
    }
    let actor = d.origin.actor.as_deref()?;
    if !literal_tag_format(actor) {
        return None;
    }
    let decoded = decode_relation(&d.command, &d.operator, &d.raw)?;
    if d.target.as_deref() != Some(decoded.target)
        || d.parameter.as_deref() != decoded.parameter
        || d.active != decoded.explicit_active
    {
        return None;
    }
    let (country, other) = decoded.canonical(actor);
    Some((decoded.kind, country, other, decoded.active))
}

type RelationKey = (String, ObservedRelationKind, String);
fn known_country(world: &crate::runtime::RuntimeWorld, tag: &str) -> bool {
    literal_tag_format(tag)
        && world.countries.get(tag).is_some_and(|f| {
            f.triggers.scope == crate::triggers::Scope::Country
                && f.triggers.country.tag.as_deref() == Some(tag)
        })
}
fn commit_relation_writes(
    world: &mut crate::runtime::RuntimeWorld,
    writes: BTreeMap<RelationKey, bool>,
) {
    // All identities and values were validated while the exclusive world
    // reference was held; only the selected canonical map entries change.
    for ((country, kind, other), active) in writes {
        kind.map_mut(
            &mut world
                .countries
                .get_mut(&country)
                .expect("validated country")
                .triggers
                .country,
        )
        .insert(other, active);
    }
}

impl DiplomacyDataset {
    /// Caller-selected literal declarations are observations, never executed
    /// history or evidence of current in-game diplomatic state. Only the
    /// explicitly modeled relation maps change. NAP needs both reciprocal
    /// declarations selected with the same active value; no symmetry is
    /// inferred from one declaration. Conflicts never overwrite observations.
    pub fn project_selected_relation_observations(
        &self,
        world: &mut crate::runtime::RuntimeWorld,
        selected: &[Source],
    ) -> Result<Vec<SelectedRelationReceipt>, SelectedRelationError> {
        use SelectedRelationError::*;
        let mut seen = BTreeSet::new();
        let mut writes = BTreeMap::<RelationKey, bool>::new();
        let mut receipts = Vec::with_capacity(selected.len());
        for origin in selected {
            let identity = (&origin.path, &origin.entry_path);
            if !seen.insert(identity) {
                return Err(DuplicateSelection {
                    origin: origin.clone(),
                });
            }
            let matches = |d: &&Declaration| (&d.origin.path, &d.origin.entry_path) == identity;
            let mut indexed = self
                .declarations
                .iter()
                .chain(&self.unresolved)
                .filter(matches);
            let d = indexed.next().ok_or_else(|| MissingOrAmbiguousSource {
                origin: origin.clone(),
            })?;
            if indexed.next().is_some() {
                return Err(MissingOrAmbiguousSource {
                    origin: origin.clone(),
                });
            }
            if d.resolution != Resolution::Explicit {
                return Err(UnresolvedSource {
                    origin: origin.clone(),
                });
            }
            let mut originals = self.verified_explicit.iter().filter(matches);
            if d.origin != *origin || originals.next() != Some(d) || originals.next().is_some() {
                return Err(SourceMetadataMismatch {
                    origin: origin.clone(),
                });
            }
            let (kind, country, other, active) =
                literal_relation(d).ok_or_else(|| UnsupportedDeclaration {
                    origin: origin.clone(),
                })?;
            if country == other {
                return Err(SelfRelation {
                    origin: origin.clone(),
                });
            }
            for tag in [country, other] {
                if !known_country(world, tag) {
                    return Err(MissingOrInvalidCountry {
                        country: tag.into(),
                    });
                }
            }
            let previous = kind
                .map(&world.countries[country].triggers.country)
                .get(other)
                .copied();
            let key = (country.to_owned(), kind, other.to_owned());
            if let Some(existing) = previous.or_else(|| writes.get(&key).copied()) {
                if existing != active {
                    return Err(ConflictingObservation {
                        country: country.into(),
                        other: other.into(),
                        kind,
                        existing,
                        selected: active,
                    });
                }
            }
            writes.insert(key, active);
            receipts.push(SelectedRelationReceipt {
                origin: origin.clone(),
                kind,
                country: country.into(),
                other: other.into(),
                active,
                previous,
            });
        }
        for receipt in &receipts {
            if receipt.kind == ObservedRelationKind::NonAggressionPact
                && writes.get(&(receipt.other.clone(), receipt.kind, receipt.country.clone()))
                    != Some(&receipt.active)
            {
                return Err(MissingReciprocalPact {
                    origin: receipt.origin.clone(),
                });
            }
        }
        // Only touched canonical map entries, after validating the entire
        // selection. There is no fallible logical work after this point.
        commit_relation_writes(world, writes);
        Ok(receipts)
    }
}

// The shared AST intentionally has no Clone implementation. The declaration
// index is small; keep its exact immutable audit copy local to this module.
fn copy_declaration(d: &Declaration) -> Declaration {
    fn copy_entry(entry: &Entry) -> Entry {
        match entry {
            Entry::Bare(value) => Entry::Bare(copy_value(value)),
            Entry::Assign { key, op, value } => Entry::Assign {
                key: key.clone(),
                op: op.clone(),
                value: copy_value(value),
            },
        }
    }
    fn copy_value(value: &Value) -> Value {
        match value {
            Value::Atom(value) => Value::Atom(value.clone()),
            Value::Block(entries) => Value::Block(entries.iter().map(copy_entry).collect()),
            Value::Tagged(tag, entries) => {
                Value::Tagged(tag.clone(), entries.iter().map(copy_entry).collect())
            }
        }
    }
    Declaration {
        origin: d.origin.clone(),
        command: d.command.clone(),
        operator: d.operator.clone(),
        resolution: d.resolution,
        target: d.target.clone(),
        parameter: d.parameter.clone(),
        active: d.active,
        raw: copy_value(&d.raw),
    }
}

/// An isolated, explicitly selected relation transition. Unlike a source
/// observation, this can change a previous explicit fact. No action is
/// executed on a game instance and no other game side effect is modeled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralDiplomaticReceipt {
    pub action_index: usize,
    pub entry_index: usize,
    pub kind: ObservedRelationKind,
    pub country: String,
    pub other: String,
    pub previous: Option<bool>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralDiplomaticError {
    pub action_index: usize,
    /// None denotes invalid caller-supplied action scope.
    pub entry_index: Option<usize>,
    pub reason: LiteralDiplomaticErrorReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiteralDiplomaticErrorReason {
    MissingOrInvalidScope,
    InvalidOrUnsupportedAssignment,
    MissingOrInvalidTarget { tag: String },
    SelfRelation,
    ContradictorySelection { prior: bool, selected: bool },
    MissingReciprocalPact,
}

impl crate::runtime::RuntimeWorld {
    /// Project only already-eligible direct country-scoped literal relation
    /// actions. The caller, not this API, selects the source block and scope.
    /// Supported grant and cancel shapes are documented in the installed
    /// game effect docs. No conditions, dynamic/nested scopes, war, factions,
    /// or access geography are inferred. NAP requires matching reciprocal
    /// explicit actions in this batch; even a known existing counterpart
    /// does not imply a new reciprocal transition. Contradictory operations
    /// within a batch are rejected rather than assuming game order semantics.
    pub fn project_literal_diplomatic_relations(
        &mut self,
        actions: &[crate::runtime::RuntimeAction<'_>],
    ) -> Result<Vec<LiteralDiplomaticReceipt>, LiteralDiplomaticError> {
        use crate::runtime::RuntimeAction;
        use LiteralDiplomaticErrorReason::*;
        let mut writes = BTreeMap::<RelationKey, bool>::new();
        let mut receipts = Vec::new();
        for (action_index, action) in actions.iter().enumerate() {
            let RuntimeAction::Country(actor, body) = *action else {
                return Err(LiteralDiplomaticError {
                    action_index,
                    entry_index: None,
                    reason: MissingOrInvalidScope,
                });
            };
            if !known_country(self, actor) {
                return Err(LiteralDiplomaticError {
                    action_index,
                    entry_index: None,
                    reason: MissingOrInvalidScope,
                });
            }
            for (entry_index, entry) in body.iter().enumerate() {
                let error = |reason| LiteralDiplomaticError {
                    action_index,
                    entry_index: Some(entry_index),
                    reason,
                };
                let Entry::Assign { key, op, value } = entry else {
                    return Err(error(InvalidOrUnsupportedAssignment));
                };
                let decoded = decode_relation(key, op, value)
                    .ok_or_else(|| error(InvalidOrUnsupportedAssignment))?;
                if !known_country(self, decoded.target) {
                    return Err(error(MissingOrInvalidTarget {
                        tag: decoded.target.into(),
                    }));
                }
                if actor == decoded.target {
                    return Err(error(SelfRelation));
                }
                let (country, other) = decoded.canonical(actor);
                let kind = decoded.kind;
                let active = decoded.active;
                let key = (country.into(), kind, other.into());
                if let Some(prior) = writes.get(&key).copied() {
                    if prior != active {
                        return Err(error(ContradictorySelection {
                            prior,
                            selected: active,
                        }));
                    }
                }
                let previous = kind
                    .map(&self.countries[country].triggers.country)
                    .get(other)
                    .copied();
                writes.insert(key, active);
                receipts.push(LiteralDiplomaticReceipt {
                    action_index,
                    entry_index,
                    kind,
                    country: country.into(),
                    other: other.into(),
                    previous,
                    active,
                });
            }
        }
        for receipt in &receipts {
            if receipt.kind == ObservedRelationKind::NonAggressionPact
                && writes.get(&(receipt.other.clone(), receipt.kind, receipt.country.clone()))
                    != Some(&receipt.active)
            {
                return Err(LiteralDiplomaticError {
                    action_index: receipt.action_index,
                    entry_index: Some(receipt.entry_index),
                    reason: MissingReciprocalPact,
                });
            }
        }
        commit_relation_writes(self, writes);
        Ok(receipts)
    }
}
