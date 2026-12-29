//! Totals of original state-history declarations by explicit state owner.
//!
//! These are input quantities and levels, not resource output, working/controlled
//! factories, construction, or available trade. State and province levels are
//! intentionally separate; unresolved declarations are retained with diagnostics.
//! Conditional/history commands that the snapshot didn't execute stay unexecuted.

use crate::{
    State,
    history::{Snapshot, StateSnapshot},
    production::{Catalog, Kind},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diagnostic {
    /// No current state observation exists for a history declaration.
    MissingRuntimeState {
        state: u32,
    },
    /// A runtime record exists, but its identity or scope is not that state.
    InvalidRuntimeStateScope {
        state: u32,
        observed_id: Option<u32>,
    },
    /// The runtime owner value is not a literal country tag.
    InvalidRuntimeOwner {
        state: u32,
        owner: String,
    },
    /// A literal current owner was observed, but its country scope is missing or invalid.
    RuntimeOwnerScopeUnavailable {
        state: u32,
        owner: String,
    },
    MissingOwner {
        state: u32,
    },
    UnknownOwner {
        state: u32,
        owner: String,
    },
    UnknownState {
        state: u32,
    },
    MissingStateHistory {
        state: u32,
    },
    ProvinceNotInState {
        state: u32,
        province: u32,
    },
    UnknownResource {
        state: u32,
        id: String,
    },
    UnknownBuilding {
        state: u32,
        province: Option<u32>,
        id: String,
    },
    DeferredHistory {
        state: u32,
        commands: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    /// Originating state IDs in ascending order.
    pub state_ids: Vec<u32>,
    pub resources: BTreeMap<String, f64>,
    pub state_buildings: BTreeMap<String, u64>,
    pub province_buildings: BTreeMap<String, u64>,
}

impl Totals {
    fn include(&mut self, state: &StateSnapshot) {
        self.state_ids.push(state.id);
        for (resource, quantity) in &state.resources {
            *self.resources.entry(resource.clone()).or_default() += quantity;
        }
        add_buildings(&mut self.state_buildings, &state.declared_buildings);
        for buildings in state.declared_province_buildings.values() {
            add_buildings(&mut self.province_buildings, buildings);
        }
    }
}

fn add_buildings(total: &mut BTreeMap<String, u64>, levels: &BTreeMap<String, u32>) {
    for (building, level) in levels {
        *total.entry(building.clone()).or_default() += u64::from(*level);
    }
}

#[derive(Debug, Default)]
pub struct Economy {
    /// Explicit observed owner tags, including any unregistered literal tags.
    pub countries: BTreeMap<String, Totals>,
    /// States whose explicit ownership is unresolved in the chosen input.
    pub unowned: Totals,
    /// All declarations, including unowned and diagnosed records.
    pub global: Totals,
    pub diagnostics: Vec<Diagnostic>,
    /// Input commands not executed by the state-history reader, not necessarily economy commands.
    pub deferred_commands: usize,
}

impl Economy {
    /// Aggregates the supplied dated snapshot, checking IDs against the supplied map and catalog.
    ///
    /// Does not infer ownership from cores, claims or province placement. Map and catalog checks
    /// are diagnostic only: a missing definition, province mismatch or unknown tag never drops
    /// declarations from the input totals. No base-vs-DLC catalog precedence is applied.
    pub fn from_snapshot(
        snapshot: &Snapshot,
        catalog: &Catalog,
        map_states: &BTreeMap<u32, State>,
    ) -> Self {
        Self::aggregate(snapshot, catalog, map_states, |state, _| {
            state.owner.as_deref()
        })
    }

    /// Project original declared quantities using only the current literal
    /// owner observations in a supplied runtime. There is no fallback to stale
    /// history owners. Missing/invalid state scopes, missing owners and invalid
    /// owner tokens are left in the unowned (unresolved) totals; valid literal
    /// but unregistered owners remain separately attributed with diagnostics.
    /// Runtime-only states without original declarations contribute no amounts
    /// and are diagnosed. Neither input is modified.
    ///
    /// This does not project controllers, construction/destruction, available
    /// resources, working factories, occupation, or output.
    pub fn from_runtime(
        snapshot: &Snapshot,
        catalog: &Catalog,
        map_states: &BTreeMap<u32, State>,
        runtime: &crate::runtime::RuntimeWorld,
    ) -> Result<Self, String> {
        use crate::triggers::Scope;
        for (&id, state) in &snapshot.states {
            if id != state.id {
                return Err(format!("state key {id} does not match record {}", state.id));
            }
        }
        let mut economy = Self::aggregate(snapshot, catalog, map_states, |state, diagnostics| {
            let id = state.id;
            let Some(facts) = runtime.states.get(&id) else {
                diagnostics.push(Diagnostic::MissingRuntimeState { state: id });
                return None;
            };
            if id == 0
                || facts.triggers.scope != Scope::State
                || facts.triggers.state.id != Some(id)
            {
                diagnostics.push(Diagnostic::InvalidRuntimeStateScope {
                    state: id,
                    observed_id: facts.triggers.state.id,
                });
                return None;
            }
            let owner = facts.triggers.state.owner.as_deref()?;
            if owner.len() != 3
                || !owner
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            {
                diagnostics.push(Diagnostic::InvalidRuntimeOwner {
                    state: id,
                    owner: owner.to_owned(),
                });
                return None;
            }
            if !runtime.countries.get(owner).is_some_and(|country| {
                country.triggers.scope == Scope::Country
                    && country.triggers.country.tag.as_deref() == Some(owner)
            }) {
                diagnostics.push(Diagnostic::RuntimeOwnerScopeUnavailable {
                    state: id,
                    owner: owner.to_owned(),
                });
            }
            Some(owner)
        });
        // Map states without history are already diagnosed by aggregate.
        // Include runtime-only states outside that supplied map as well.
        for &id in runtime.states.keys() {
            if !map_states.contains_key(&id) && !snapshot.states.contains_key(&id) {
                economy
                    .diagnostics
                    .push(Diagnostic::MissingStateHistory { state: id });
            }
        }
        Ok(economy)
    }

    fn aggregate<'a>(
        snapshot: &'a Snapshot,
        catalog: &Catalog,
        map_states: &BTreeMap<u32, State>,
        mut owner_for: impl FnMut(&'a StateSnapshot, &mut Vec<Diagnostic>) -> Option<&'a str>,
    ) -> Self {
        let buildings: BTreeSet<&str> = catalog
            .definitions
            .iter()
            .filter(|definition| definition.kind == Kind::Building)
            .map(|definition| definition.id.as_str())
            .collect();
        let resources: BTreeSet<&str> = catalog
            .definitions
            .iter()
            .filter(|definition| definition.kind == Kind::Resource)
            .map(|definition| definition.id.as_str())
            .collect();
        let mut economy = Self::default();

        for state in snapshot.states.values() {
            economy.deferred_commands += state.deferred_commands;
            let owner = owner_for(state, &mut economy.diagnostics);
            let owner_total = match owner {
                Some(owner) => economy.countries.entry(owner.to_owned()).or_default(),
                None => &mut economy.unowned,
            };
            owner_total.include(state);
            economy.global.include(state);
            economy.diagnostics.extend(state_diagnostics(
                state,
                owner,
                map_states.get(&state.id),
                &snapshot.country_tags,
                &buildings,
                &resources,
            ));
        }

        for &id in map_states.keys() {
            if !snapshot.states.contains_key(&id) {
                economy
                    .diagnostics
                    .push(Diagnostic::MissingStateHistory { state: id });
            }
        }

        economy
    }

    /// Totals for an owner explicitly present in state history. No state ownership yields None.
    pub fn country(&self, tag: &str) -> Option<&Totals> {
        self.countries.get(tag)
    }
}

fn check_buildings(
    diagnostics: &mut Vec<Diagnostic>,
    known: &BTreeSet<&str>,
    state: u32,
    province: Option<u32>,
    levels: &BTreeMap<String, u32>,
) {
    for id in levels.keys() {
        if !known.contains(id.as_str()) {
            diagnostics.push(Diagnostic::UnknownBuilding {
                state,
                province,
                id: id.clone(),
            });
        }
    }
}

fn state_diagnostics(
    state: &StateSnapshot,
    owner: Option<&str>,
    map_state: Option<&State>,
    country_tags: &BTreeSet<String>,
    buildings: &BTreeSet<&str>,
    resources: &BTreeSet<&str>,
) -> Vec<Diagnostic> {
    let id = state.id;
    let mut diagnostics = Vec::new();
    if map_state.is_none() {
        diagnostics.push(Diagnostic::UnknownState { state: id });
    }
    if state.deferred_commands != 0 {
        diagnostics.push(Diagnostic::DeferredHistory {
            state: id,
            commands: state.deferred_commands,
        });
    }
    match owner {
        Some(owner) if !country_tags.contains(owner) => {
            diagnostics.push(Diagnostic::UnknownOwner {
                state: id,
                owner: owner.to_owned(),
            });
        }
        None => diagnostics.push(Diagnostic::MissingOwner { state: id }),
        _ => {}
    }
    for resource in state.resources.keys() {
        if !resources.contains(resource.as_str()) {
            diagnostics.push(Diagnostic::UnknownResource {
                state: id,
                id: resource.clone(),
            });
        }
    }
    check_buildings(
        &mut diagnostics,
        buildings,
        id,
        None,
        &state.declared_buildings,
    );
    for (&province, levels) in &state.declared_province_buildings {
        if map_state.is_some_and(|s| !s.provinces.contains(&province)) {
            diagnostics.push(Diagnostic::ProvinceNotInState {
                state: id,
                province,
            });
        }
        check_buildings(&mut diagnostics, buildings, id, Some(province), levels);
    }
    diagnostics
}

/// Incremental index over a fixed set of observed state history records.
///
/// Updating a state's owner or declarations rebuilds only affected owner totals,
/// always in ascending state ID order (the same floating-point summation order
/// as a complete snapshot). Global totals are rebuilt only when declarations
/// change; owner-only changes leave them untouched. A single state's diagnostics
/// are refreshed. Unknown owners and definition/province mismatches stay in the
/// totals just as in a fresh snapshot. No effective output, controller,
/// construction, or gameplay rules are inferred.
///
/// Borrows the catalog, map and country tags, which remain fixed while the index
/// exists. Replacement state records are explicitly supplied by the caller; the
/// state roster cannot be changed. To replace the roster or definitions, rebuild.
#[derive(Debug)]
pub struct EconomyIndex<'a> {
    states: BTreeMap<u32, &'a StateSnapshot>,
    groups: BTreeMap<Option<String>, BTreeSet<u32>>,
    country_tags: &'a BTreeSet<String>,
    map_states: &'a BTreeMap<u32, State>,
    buildings: BTreeSet<&'a str>,
    resources: BTreeSet<&'a str>,
    countries: BTreeMap<String, Totals>,
    unowned: Totals,
    global: Totals,
    diagnostics: BTreeMap<u32, Vec<Diagnostic>>,
    missing_history: Vec<Diagnostic>,
    deferred_commands: usize,
}

impl<'a> EconomyIndex<'a> {
    pub fn new(
        snapshot: &'a Snapshot,
        catalog: &'a Catalog,
        map_states: &'a BTreeMap<u32, State>,
    ) -> Result<Self, String> {
        let mut states = BTreeMap::new();
        let mut groups: BTreeMap<Option<String>, BTreeSet<u32>> = BTreeMap::new();
        for (&id, state) in &snapshot.states {
            if id != state.id {
                return Err(format!("state key {id} does not match record {}", state.id));
            }
            states.insert(id, state);
            groups.entry(state.owner.clone()).or_default().insert(id);
        }
        let buildings: BTreeSet<&str> = catalog
            .definitions
            .iter()
            .filter(|definition| definition.kind == Kind::Building)
            .map(|definition| definition.id.as_str())
            .collect();
        let resources: BTreeSet<&str> = catalog
            .definitions
            .iter()
            .filter(|definition| definition.kind == Kind::Resource)
            .map(|definition| definition.id.as_str())
            .collect();
        let initial = Economy::from_snapshot(snapshot, catalog, map_states);
        let mut diagnostics: BTreeMap<u32, Vec<Diagnostic>> = BTreeMap::new();
        let mut missing_history = Vec::new();
        for diagnostic in initial.diagnostics {
            let state = match &diagnostic {
                Diagnostic::MissingStateHistory { .. } => {
                    missing_history.push(diagnostic);
                    continue;
                }
                Diagnostic::MissingRuntimeState { state }
                | Diagnostic::InvalidRuntimeStateScope { state, .. }
                | Diagnostic::InvalidRuntimeOwner { state, .. }
                | Diagnostic::RuntimeOwnerScopeUnavailable { state, .. }
                | Diagnostic::MissingOwner { state }
                | Diagnostic::UnknownOwner { state, .. }
                | Diagnostic::UnknownState { state }
                | Diagnostic::ProvinceNotInState { state, .. }
                | Diagnostic::UnknownResource { state, .. }
                | Diagnostic::UnknownBuilding { state, .. }
                | Diagnostic::DeferredHistory { state, .. } => *state,
            };
            diagnostics.entry(state).or_default().push(diagnostic);
        }
        Ok(Self {
            states,
            groups,
            country_tags: &snapshot.country_tags,
            map_states,
            buildings,
            resources,
            countries: initial.countries,
            unowned: initial.unowned,
            global: initial.global,
            diagnostics,
            missing_history,
            deferred_commands: initial.deferred_commands,
        })
    }

    /// Replace the observation of one existing state. An unknown ID returns an
    /// error without changing the index. All other state records are untouched.
    pub fn replace(&mut self, state: &'a StateSnapshot) -> Result<(), String> {
        let id = state.id;
        let old = *self
            .states
            .get(&id)
            .ok_or_else(|| format!("unknown state {id}"))?;
        let declarations_changed = old.resources != state.resources
            || old.declared_buildings != state.declared_buildings
            || old.declared_province_buildings != state.declared_province_buildings;
        let old_owner = old.owner.clone();
        let new_owner = state.owner.clone();
        self.states.insert(id, state);
        self.deferred_commands =
            self.deferred_commands - old.deferred_commands + state.deferred_commands;

        if old_owner != new_owner {
            let old_group = self.groups.get_mut(&old_owner).expect("indexed owner");
            old_group.remove(&id);
            if old_group.is_empty() {
                self.groups.remove(&old_owner);
            }
            self.groups.entry(new_owner.clone()).or_default().insert(id);
            self.rebuild_group(&old_owner);
            self.rebuild_group(&new_owner);
        } else if declarations_changed {
            self.rebuild_group(&new_owner);
        }

        if declarations_changed {
            let mut global = Totals::default();
            for state in self.states.values() {
                global.include(state);
            }
            self.global = global;
        }
        let diagnostics = state_diagnostics(
            state,
            state.owner.as_deref(),
            self.map_states.get(&id),
            self.country_tags,
            &self.buildings,
            &self.resources,
        );
        if diagnostics.is_empty() {
            self.diagnostics.remove(&id);
        } else {
            self.diagnostics.insert(id, diagnostics);
        }
        Ok(())
    }

    fn rebuild_group(&mut self, owner: &Option<String>) {
        let mut totals = Totals::default();
        if let Some(ids) = self.groups.get(owner) {
            for id in ids {
                totals.include(self.states[id]);
            }
        }
        match owner {
            Some(tag) if totals.state_ids.is_empty() => {
                self.countries.remove(tag);
            }
            Some(tag) => {
                self.countries.insert(tag.clone(), totals);
            }
            None => self.unowned = totals,
        }
    }

    pub fn country(&self, tag: &str) -> Option<&Totals> {
        self.countries.get(tag)
    }

    pub fn global(&self) -> &Totals {
        &self.global
    }

    pub fn unowned(&self) -> &Totals {
        &self.unowned
    }

    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .values()
            .flatten()
            .chain(self.missing_history.iter())
    }

    pub fn deferred_commands(&self) -> usize {
        self.deferred_commands
    }

    /// Obtain an ordinary detached economy report with the same ordering and
    /// fields as a full snapshot aggregation.
    pub fn materialize(&self) -> Economy {
        Economy {
            countries: self.countries.clone(),
            unowned: self.unowned.clone(),
            global: self.global.clone(),
            diagnostics: self.diagnostics().cloned().collect(),
            deferred_commands: self.deferred_commands,
        }
    }
}
