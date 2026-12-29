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
