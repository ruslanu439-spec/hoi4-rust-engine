//! Explicit state-history subset. Unsupported conditional and simulation effects are counted, never invented.
use crate::script::{Entry, Value, parse};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date(pub u32, pub u32, pub u32);
impl Date {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let mut p = s.split('.');
        let (y, m, d) = (
            p.next()?.parse().ok()?,
            p.next()?.parse().ok()?,
            p.next()?.parse().ok()?,
        );
        if p.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        Some(Self(y, m, d))
    }
}
#[derive(Debug, PartialEq)]
pub struct StateSnapshot {
    pub id: u32,
    pub owner: Option<String>,
    pub manpower: Option<u64>,
    pub category: Option<String>,
    pub cores: BTreeSet<String>,
    pub removed_cores: BTreeSet<String>,
    pub claims: BTreeSet<String>,
    pub removed_claims: BTreeSet<String>,
    pub victory_points: BTreeMap<u32, f64>,
    pub resources: BTreeMap<String, f64>,
    pub declared_buildings: BTreeMap<String, u32>,
    pub declared_province_buildings: BTreeMap<u32, BTreeMap<String, u32>>,
    pub deferred_commands: usize,
}
fn assignment<'a>(entries: &'a [Entry], wanted: &str) -> Option<&'a Value> {
    entries.iter().find_map(|e| match e {
        Entry::Assign { key, op, value } if key == wanted && op == "=" => Some(value),
        _ => None,
    })
}
fn atom(v: &Value) -> Option<&str> {
    match v {
        Value::Atom(a) => Some(a),
        _ => None,
    }
}
fn block(v: &Value) -> Option<&[Entry]> {
    match v {
        Value::Block(b) => Some(b),
        _ => None,
    }
}
fn apply_declared_buildings(s: &mut StateSnapshot, entries: &[Entry]) {
    for e in entries {
        let Entry::Assign { key, op, value } = e else {
            s.deferred_commands += 1;
            continue;
        };
        if op != "=" {
            s.deferred_commands += 1;
            continue;
        }
        match value {
            Value::Atom(a) => {
                if let Ok(level) = a.parse::<u32>() {
                    s.declared_buildings.insert(key.clone(), level);
                } else {
                    s.deferred_commands += 1;
                }
            }
            Value::Block(b) => {
                if let Ok(province) = key.parse::<u32>() {
                    let mut levels = Vec::new();
                    for entry in b {
                        match entry {
                            Entry::Assign {
                                key,
                                op,
                                value: Value::Atom(a),
                            } if op == "=" => {
                                if let Ok(level) = a.parse::<u32>() {
                                    levels.push((key.clone(), level));
                                } else {
                                    s.deferred_commands += 1;
                                }
                            }
                            _ => s.deferred_commands += 1,
                        }
                    }
                    s.declared_province_buildings
                        .entry(province)
                        .or_default()
                        .extend(levels);
                } else {
                    s.deferred_commands += 1;
                }
            }
            _ => s.deferred_commands += 1,
        }
    }
}
fn read_declared_resources(s: &mut StateSnapshot, entries: &[Entry]) {
    for e in entries {
        match e {
            Entry::Assign {
                key,
                op,
                value: Value::Atom(a),
            } if op == "=" => {
                if let Ok(amount) = a.parse::<f64>() {
                    if amount.is_finite() && amount >= 0.0 {
                        s.resources.insert(key.clone(), amount);
                    } else {
                        s.deferred_commands += 1;
                    }
                } else {
                    s.deferred_commands += 1;
                }
            }
            _ => s.deferred_commands += 1,
        }
    }
}
fn apply(s: &mut StateSnapshot, entry: &Entry) {
    let Entry::Assign { key, op, value } = entry else {
        s.deferred_commands += 1;
        return;
    };
    if op != "=" {
        s.deferred_commands += 1;
        return;
    }
    match (key.as_str(), value) {
        ("owner", Value::Atom(a)) => s.owner = Some(a.clone()),
        ("add_core_of", Value::Atom(a)) => {
            s.cores.insert(a.clone());
            s.removed_cores.remove(a);
        }
        ("remove_core_of", Value::Atom(a)) => {
            s.cores.remove(a);
            s.removed_cores.insert(a.clone());
        }
        ("add_claim_by", Value::Atom(a)) => {
            s.claims.insert(a.clone());
            s.removed_claims.remove(a);
        }
        ("remove_claim_by", Value::Atom(a)) => {
            s.claims.remove(a);
            s.removed_claims.insert(a.clone());
        }
        ("buildings", Value::Block(b)) => apply_declared_buildings(s, b),
        ("victory_points", Value::Block(b)) => {
            let mut items = Vec::new();
            for e in b {
                match e {
                    Entry::Bare(Value::Atom(a)) => items.push(a),
                    _ => {
                        s.deferred_commands += 1;
                        return;
                    }
                }
            }
            if items.len() % 2 != 0 {
                s.deferred_commands += 1;
                return;
            }
            let mut vals = Vec::new();
            for p in items.chunks_exact(2) {
                if let (Ok(id), Ok(v)) = (p[0].parse::<u32>(), p[1].parse::<f64>()) {
                    if !v.is_finite() {
                        s.deferred_commands += 1;
                        return;
                    }
                    vals.push((id, v));
                } else {
                    s.deferred_commands += 1;
                    return;
                }
            }
            s.victory_points.extend(vals);
        }
        _ => s.deferred_commands += 1,
    }
}
pub fn read_state_snapshot(text: &str, date: Date) -> Result<StateSnapshot, String> {
    let tree = parse(text)?;
    let state = assignment(&tree, "state")
        .and_then(block)
        .ok_or("expected state block")?;
    let id = assignment(state, "id")
        .and_then(atom)
        .ok_or("missing id")?
        .parse()
        .map_err(|_| "invalid id")?;
    let mut result = StateSnapshot {
        id,
        owner: None,
        manpower: assignment(state, "manpower")
            .and_then(atom)
            .and_then(|a| a.parse().ok()),
        category: assignment(state, "state_category")
            .and_then(atom)
            .map(str::to_owned),
        cores: BTreeSet::new(),
        removed_cores: BTreeSet::new(),
        claims: BTreeSet::new(),
        removed_claims: BTreeSet::new(),
        victory_points: BTreeMap::new(),
        resources: BTreeMap::new(),
        declared_buildings: BTreeMap::new(),
        declared_province_buildings: BTreeMap::new(),
        deferred_commands: 0,
    };
    if let Some(resources) = assignment(state, "resources").and_then(block) {
        read_declared_resources(&mut result, resources);
    }
    if let Some(history) = assignment(state, "history").and_then(block) {
        let mut times = Vec::new();
        for e in history {
            if let Entry::Assign {
                key,
                op,
                value: Value::Block(b),
            } = e
            {
                if op == "=" {
                    if let Some(d) = Date::parse(key) {
                        if d <= date {
                            times.push((d, b));
                        }
                        continue;
                    }
                }
            }
            apply(&mut result, e);
        }
        times.sort_by_key(|(d, _)| *d);
        for (_, entries) in times {
            for e in entries {
                apply(&mut result, e);
            }
        }
    }
    Ok(result)
}
#[derive(Debug)]
pub struct Snapshot {
    pub states: BTreeMap<u32, StateSnapshot>,
    pub country_tags: BTreeSet<String>,
    pub unknown_owners: BTreeSet<String>,
    pub deferred_commands: usize,
}
fn files(path: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut out = Vec::new();
    for e in fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}
fn text(path: &Path) -> Result<String, String> {
    fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| format!("{}: {e}", path.display()))
}
impl Snapshot {
    pub fn load(root: &Path, date: Date) -> Result<Self, String> {
        Self::from_files(
            files(&root.join("common/country_tags"))?,
            files(&root.join("history/states"))?,
            date,
        )
    }

    pub(crate) fn from_files(
        tag_files: Vec<std::path::PathBuf>,
        state_files: Vec<std::path::PathBuf>,
        date: Date,
    ) -> Result<Self, String> {
        let mut country_tags = BTreeSet::new();
        for file in tag_files {
            for e in parse(&text(&file)?).map_err(|e| format!("{}: {e}", file.display()))? {
                if let Entry::Assign {
                    key,
                    op,
                    value: Value::Atom(_),
                } = e
                {
                    if op == "=" && key.len() == 3 {
                        country_tags.insert(key);
                    }
                }
            }
        }
        let mut states = BTreeMap::new();
        let mut unknown_owners = BTreeSet::new();
        let mut deferred_commands = 0;
        for file in state_files {
            let s = read_state_snapshot(&text(&file)?, date)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            if let Some(owner) = &s.owner {
                if !country_tags.contains(owner) {
                    unknown_owners.insert(owner.clone());
                }
            }
            deferred_commands += s.deferred_commands;
            if states.insert(s.id, s).is_some() {
                return Err("duplicate state ID".into());
            }
        }
        Ok(Snapshot {
            states,
            country_tags,
            unknown_owners,
            deferred_commands,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applies_dated_history_in_chronological_order() {
        let s=read_state_snapshot("state={id=7 manpower=300 state_category=town history={owner=AAA add_core_of=AAA 1939.1.1={owner=CCC} 1937.1.1={owner=BBB add_core_of=BBB remove_core_of=AAA} 1936.1.1={victory_points={12 4}}}}",Date(1938,1,1)).unwrap();
        assert_eq!(s.owner.as_deref(), Some("BBB"));
        assert_eq!(s.manpower, Some(300));
        assert_eq!(s.cores, BTreeSet::from(["BBB".into()]));
        assert_eq!(s.victory_points.get(&12), Some(&4.0));
    }
    #[test]
    fn does_not_invent_effect_results() {
        let s=read_state_snapshot("state={id=7 history={owner=AAA if={limit={x=yes} owner=BBB} set_variable={unknown=2}}}",Date(1936,1,1)).unwrap();
        assert_eq!(s.owner.as_deref(), Some("AAA"));
        assert_eq!(s.deferred_commands, 2);
    }
}

#[cfg(test)]
mod industry_tests {
    use super::*;
    #[test]
    fn original_declared_resources_and_dated_buildings_are_read() {
        let s=read_state_snapshot("state={id=7 resources={steel=4 oil=1.5} history={owner=AAA buildings={industrial_complex=2 12={naval_base=3}} 1937.1.1={buildings={industrial_complex=4 12={naval_base=5}}}}}",Date(1937,1,1)).unwrap();
        assert_eq!(s.resources.get("steel"), Some(&4.0));
        assert_eq!(s.resources.get("oil"), Some(&1.5));
        assert_eq!(s.declared_buildings.get("industrial_complex"), Some(&4));
        assert_eq!(
            s.declared_province_buildings
                .get(&12)
                .and_then(|b| b.get("naval_base")),
            Some(&5)
        );
        assert_eq!(s.deferred_commands, 0);
    }
    #[test]
    fn conditional_industry_is_not_guessed() {
        let s=read_state_snapshot("state={id=7 history={buildings={industrial_complex=2 if={limit={x=yes} industrial_complex=8}}}}",Date(1936,1,1)).unwrap();
        assert_eq!(s.declared_buildings.get("industrial_complex"), Some(&2));
        assert_eq!(s.deferred_commands, 1);
    }
}
