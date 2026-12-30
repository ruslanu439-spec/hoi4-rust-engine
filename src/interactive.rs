//! Caller-directed interactive preview on original map/history data.
//! No executable emulation, actual units, dynamic movement, automatic ticks,
//! economy/AI or game passability are inferred. Routes are explicitly timed
//! projections on the selected static adjacency layer.
use crate::{
    WorldMap,
    country::CountryDataset,
    history::{Date, Snapshot},
    map_preview::{CountryPalette, render_bmp},
    navigation::{MovementProjection, MovementReceipt, NavigationGraph, PathLayer},
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, ClockLabel, GameHour},
    topology::Topology,
    triggers::Scope,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

#[derive(Debug, Clone, PartialEq)]
pub struct CountryInspection {
    pub tag: String,
    pub government: Option<String>,
    pub stability: Option<f64>,
    pub war_support: Option<f64>,
    pub political_power: Option<f64>,
    pub manpower: Option<u64>,
    pub research_slots: Option<u32>,
    /// Count of loaded state declarations with this owner, not a count of
    /// controlled states or a claim of current gameplay control.
    pub declared_owned_states: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateInspection {
    pub id: u32,
    pub name: String,
    pub owner: Option<String>,
    pub category: Option<String>,
    /// Static declared state population/manpower, not recruitable resources.
    pub manpower: Option<u64>,
    pub province_count: usize,
    pub declared_buildings: BTreeMap<String, u32>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvinceInspection {
    pub id: u32,
    pub rgb: [u8; 3],
    pub kind: String,
    pub terrain: String,
    pub coastal: bool,
    pub continent: u32,
    pub state_id: Option<u32>,
    pub state_name: Option<String>,
    pub owner: Option<String>,
    pub category: Option<String>,
    pub state_manpower: Option<u64>,
    pub pixels: usize,
    /// Integer average of the province's raster pixel coordinates. May lie
    /// outside an irregular province; useful as a visual route marker only.
    pub center: Option<(usize, usize)>,
    /// Actual original RGB pixel guaranteed to resolve to this province.
    pub hit_pixel: Option<(usize, usize)>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteStatus {
    pub layer: PathLayer,
    pub provinces: Vec<u32>,
    pub points: Vec<Option<(usize, usize)>>,
    pub last_arrived_province: u32,
    pub next_arrival: Option<MovementReceipt>,
    pub complete: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStatus {
    pub clock: GameHour,
    pub label: ClockLabel,
    pub selected_country: Option<String>,
    pub selected_province: Option<u32>,
    pub route: Option<RouteStatus>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvanceReceipt {
    pub clock: GameHour,
    pub label: ClockLabel,
    pub arrivals: Vec<MovementReceipt>,
    pub reached_horizon: bool,
    pub route_complete: Option<bool>,
}
#[derive(Debug, Default)]
struct PixelMoment {
    count: usize,
    sum_x: u128,
    sum_y: u128,
    first: Option<(usize, usize)>,
}
#[derive(Debug, Clone, Copy)]
struct ProvincePixels {
    count: usize,
    center: Option<(usize, usize)>,
    first: Option<(usize, usize)>,
}

/// A standalone original-data preview with caller selections and clock.
/// Only explicitly confirmed observations, focus and event projections change in-memory facts.
/// Read-only original files are never changed.
#[derive(Debug)]
pub struct OriginalMapSession {
    map: WorldMap,
    history: Snapshot,
    runtime: RuntimeWorld,
    navigation: NavigationGraph,
    palette: CountryPalette,
    rgb_to_province: HashMap<[u8; 3], u32>,
    pixels: HashMap<u32, ProvincePixels>,
    calendar: CivilCalendar,
    clock: GameHour,
    selected_country: Option<String>,
    selected_province: Option<u32>,
    movement: Option<MovementProjection>,
    scenario_marker: Option<ScenarioMarker>,
    projected_events: BTreeSet<EventReplayKey>,
}
impl OriginalMapSession {
    /// Load read-only original data, using the caller's civil epoch matching
    /// the selected history date. Neither leap policy nor elapsed time is
    /// claimed to reproduce the engine's original calendar or simulation.
    pub fn load(root: &Path, date: Date, calendar: CivilCalendar) -> Result<Self, String> {
        let epoch = calendar.epoch();
        if (epoch.year, u32::from(epoch.month), u32::from(epoch.day)) != (date.0, date.1, date.2) {
            return Err("calendar epoch must match the selected history date".into());
        }
        let map = WorldMap::load(root)?;
        let history = Snapshot::load(root, date)?;
        let palette = CountryPalette::load(root, &history)?;
        let topology = Topology::load(root, &map)?;
        let navigation = NavigationGraph::load(root, &map, &topology)?;
        // Reuse the loaded snapshot rather than reparsing all state histories.
        let countries = CountryDataset::load(root, date)?;
        let mut runtime = RuntimeWorld::default();
        for (tag, state) in &countries.snapshots {
            runtime.insert_country(tag, state);
        }
        for state in history.states.values() {
            runtime.insert_state(state);
        }
        runtime.country_diagnostics = countries.errors;
        runtime.unimplemented_country_commands = countries.deferred.values().sum();
        runtime.unimplemented_state_commands = history.deferred_commands;
        Self::from_parts(map, history, runtime, navigation, palette, calendar)
    }

    /// Accept already-loaded original/fixture parts; verify identities and
    /// map associations before exposing click/state/owner observations.
    pub fn from_parts(
        map: WorldMap,
        history: Snapshot,
        runtime: RuntimeWorld,
        navigation: NavigationGraph,
        palette: CountryPalette,
        calendar: CivilCalendar,
    ) -> Result<Self, String> {
        let width = map.raster.width;
        let height = map.raster.height;
        if width == 0 || height == 0 || width.checked_mul(height) != Some(map.raster.colors.len()) {
            return Err("invalid map raster dimensions".into());
        }
        if navigation.province_count() != map.provinces.len() {
            return Err("navigation/map province count mismatch".into());
        }
        let mut rgb_index = HashMap::with_capacity(map.provinces.len());
        for (index, (&id, p)) in map.provinces.iter().enumerate() {
            if p.id != id || navigation.neighbors(id).is_none() {
                return Err(format!("unverified province identity {id}"));
            }
            if rgb_index.insert(p.rgb, (index, id)).is_some() {
                return Err("ambiguous province RGB".into());
            }
        }
        let mut links = HashMap::new();
        for (&id, state) in &map.states {
            if state.id != id {
                return Err(format!("state identity mismatch {id}"));
            }
            let snapshot = history
                .states
                .get(&id)
                .filter(|s| s.id == id)
                .ok_or_else(|| format!("missing state history {id}"))?;
            let facts = runtime
                .states
                .get(&id)
                .filter(|s| s.triggers.scope == Scope::State && s.triggers.state.id == Some(id))
                .ok_or_else(|| format!("missing canonical state {id}"))?;
            if snapshot.owner != facts.triggers.state.owner
                || snapshot.category != facts.triggers.state.category
            {
                return Err(format!("state history/runtime fact mismatch {id}"));
            }
            for &province in &state.provinces {
                if !map.provinces.contains_key(&province) || links.insert(province, id).is_some() {
                    return Err(format!(
                        "ambiguous or unknown state mapping for province {province}"
                    ));
                }
            }
        }
        if links != map.province_to_state {
            return Err("inconsistent province-to-state map".into());
        }
        if history.states.len() != map.states.len() || runtime.states.len() != map.states.len() {
            return Err("state identity roster mismatch".into());
        }
        let mut moments: Vec<PixelMoment> = (0..map.provinces.len())
            .map(|_| PixelMoment::default())
            .collect();
        for (offset, rgb) in map.raster.colors.iter().enumerate() {
            let Some(&(index, _)) = rgb_index.get(rgb) else {
                continue;
            };
            let (x, y) = (offset % width, offset / width);
            let m = &mut moments[index];
            m.count += 1;
            m.sum_x += x as u128;
            m.sum_y += y as u128;
            if m.first.is_none() {
                m.first = Some((x, y));
            }
        }
        let pixels = map
            .provinces
            .keys()
            .copied()
            .zip(moments)
            .map(|(id, m)| {
                let center = (m.count != 0).then(|| {
                    (
                        (m.sum_x / m.count as u128) as usize,
                        (m.sum_y / m.count as u128) as usize,
                    )
                });
                (
                    id,
                    ProvincePixels {
                        count: m.count,
                        center,
                        first: m.first,
                    },
                )
            })
            .collect();
        let rgb_to_province = rgb_index
            .into_iter()
            .map(|(rgb, (_, id))| (rgb, id))
            .collect();
        ClockLabel::from_hour(GameHour(0), &calendar).map_err(|e| format!("calendar: {e:?}"))?;
        Ok(Self {
            map,
            history,
            runtime,
            navigation,
            palette,
            rgb_to_province,
            pixels,
            calendar,
            clock: GameHour(0),
            selected_country: None,
            selected_province: None,
            movement: None,
            scenario_marker: None,
            projected_events: BTreeSet::new(),
        })
    }
    pub fn world(&self) -> &RuntimeWorld {
        &self.runtime
    }
    /// Cached actual raster hit coordinate without assembling full inspection.
    pub fn province_hit_pixel(&self, id: u32) -> Result<Option<(usize, usize)>, String> {
        self.pixels
            .get(&id)
            .map(|p| p.first)
            .ok_or_else(|| format!("unknown province {id}"))
    }
    pub fn map_dimensions(&self) -> (usize, usize) {
        (self.map.raster.width, self.map.raster.height)
    }
    pub fn render_map_bmp(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        render_bmp(&self.map, &self.history, &self.palette, &mut bytes)?;
        Ok(bytes)
    }
    fn canonical_country(&self, tag: &str) -> Option<&crate::effects::RuntimeFacts> {
        if tag.len() != 3
            || !tag
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || !tag.bytes().any(|b| b.is_ascii_uppercase())
        {
            return None;
        }
        self.runtime.countries.get(tag).filter(|f| {
            f.triggers.scope == Scope::Country && f.triggers.country.tag.as_deref() == Some(tag)
        })
    }
    pub fn country_tags(&self) -> Vec<String> {
        self.runtime
            .countries
            .keys()
            .filter(|tag| self.canonical_country(tag).is_some())
            .cloned()
            .collect()
    }
    pub fn inspect_country(&self, tag: &str) -> Result<CountryInspection, String> {
        let facts = self
            .canonical_country(tag)
            .ok_or_else(|| format!("unknown or invalid country {tag}"))?;
        let country = &facts.triggers.country;
        Ok(CountryInspection {
            tag: tag.into(),
            government: country.government.clone(),
            stability: country.stability,
            war_support: country.war_support,
            political_power: facts.country_political_power,
            manpower: country.manpower,
            research_slots: country.research_slots,
            declared_owned_states: self
                .history
                .states
                .values()
                .filter(|s| s.owner.as_deref() == Some(tag))
                .count(),
        })
    }
    pub fn select_country(&mut self, tag: &str) -> Result<CountryInspection, String> {
        let inspection = self.inspect_country(tag)?;
        self.selected_country = Some(tag.into());
        Ok(inspection)
    }
    pub fn inspect_state(&self, id: u32) -> Result<StateInspection, String> {
        let state = self
            .map
            .states
            .get(&id)
            .ok_or_else(|| format!("unknown state {id}"))?;
        let snapshot = &self.history.states[&id];
        let facts = &self.runtime.states[&id].triggers.state;
        Ok(StateInspection {
            id,
            name: state.name.clone(),
            owner: facts.owner.clone(),
            category: facts.category.clone(),
            manpower: snapshot.manpower,
            province_count: state.provinces.len(),
            declared_buildings: snapshot.declared_buildings.clone(),
        })
    }
    pub fn inspect_province(&self, id: u32) -> Result<ProvinceInspection, String> {
        let p = self
            .map
            .provinces
            .get(&id)
            .ok_or_else(|| format!("unknown province {id}"))?;
        let state_id = self.map.province_to_state.get(&id).copied();
        let state = state_id.map(|id| self.inspect_state(id)).transpose()?;
        let pixels = self.pixels[&id];
        Ok(ProvinceInspection {
            id,
            rgb: p.rgb,
            kind: p.kind.clone(),
            terrain: p.terrain.clone(),
            coastal: p.coastal,
            continent: p.continent,
            state_id,
            state_name: state.as_ref().map(|s| s.name.clone()),
            owner: state.as_ref().and_then(|s| s.owner.clone()),
            category: state.as_ref().and_then(|s| s.category.clone()),
            state_manpower: state.as_ref().and_then(|s| s.manpower),
            pixels: pixels.count,
            center: pixels.center,
            hit_pixel: pixels.first,
        })
    }
    pub fn inspect_pixel(&self, x: usize, y: usize) -> Result<ProvinceInspection, String> {
        let (width, height) = self.map_dimensions();
        if x >= width || y >= height {
            return Err("pixel outside original map".into());
        }
        let rgb = self.map.raster.colors[y * width + x];
        let id = self
            .rgb_to_province
            .get(&rgb)
            .copied()
            .ok_or_else(|| format!("unresolved original RGB {rgb:?}"))?;
        self.inspect_province(id)
    }
    pub fn click_province(&mut self, x: usize, y: usize) -> Result<ProvinceInspection, String> {
        let inspection = self.inspect_pixel(x, y)?;
        self.selected_province = Some(inspection.id);
        Ok(inspection)
    }
    fn route_status(&self) -> Option<RouteStatus> {
        let movement = self.movement.as_ref()?;
        Some(RouteStatus {
            layer: movement.layer(),
            provinces: movement.route().to_vec(),
            points: movement
                .route()
                .iter()
                .map(|id| self.pixels.get(id).and_then(|p| p.center))
                .collect(),
            last_arrived_province: movement.last_arrived_province(),
            next_arrival: movement.next_arrival(),
            complete: movement.route_complete(),
        })
    }
    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            clock: self.clock,
            label: ClockLabel::from_hour(self.clock, &self.calendar).expect("validated clock"),
            selected_country: self.selected_country.clone(),
            selected_province: self.selected_province,
            route: self.route_status(),
        }
    }
    fn ensure_route_available(&self) -> Result<(), String> {
        if self.movement.as_ref().is_some_and(|m| !m.route_complete()) {
            return Err("existing route is incomplete; explicitly clear it first".into());
        }
        Ok(())
    }
    /// A static shortest route on the selected layer, with uniform positive
    /// duration explicitly chosen by the caller, not a calculated game speed.
    pub fn start_route(
        &mut self,
        from: u32,
        to: u32,
        layer: PathLayer,
        hours_per_edge: u64,
    ) -> Result<RouteStatus, String> {
        self.ensure_generic_route()?;
        self.ensure_route_available()?;
        if hours_per_edge == 0 {
            return Err("route duration per edge must be positive".into());
        }
        let route = self
            .navigation
            .shortest_path(from, to, layer)?
            .ok_or_else(|| "no declared static route on selected layer".to_string())?;
        let hours = vec![hours_per_edge; route.len().saturating_sub(1)];
        self.start_explicit_route(layer, &route, &hours)
    }
    /// Exact caller-selected route/durations. Validate the whole route and
    /// final calendar label before publishing any movement projection.
    pub fn start_explicit_route(
        &mut self,
        layer: PathLayer,
        route: &[u32],
        travel_hours: &[u64],
    ) -> Result<RouteStatus, String> {
        self.ensure_generic_route()?;
        self.install_route(layer, route, travel_hours)
    }
    fn ensure_generic_route(&self) -> Result<(), String> {
        if self.scenario_marker.is_some() {
            return Err("bound scenario marker requires an explicit confirmed marker route".into());
        }
        Ok(())
    }
    fn install_route(
        &mut self,
        layer: PathLayer,
        route: &[u32],
        travel_hours: &[u64],
    ) -> Result<RouteStatus, String> {
        self.ensure_route_available()?;
        let movement = self
            .navigation
            .project_movement(layer, route, travel_hours, self.clock.0)
            .map_err(|e| format!("movement projection: {e:?}"))?;
        let end = travel_hours
            .iter()
            .try_fold(self.clock, |at, &hours| at.checked_add(hours))
            .map_err(|e| format!("movement clock: {e:?}"))?;
        ClockLabel::from_hour(end, &self.calendar)
            .map_err(|e| format!("movement calendar: {e:?}"))?;
        self.movement = Some(movement);
        Ok(self.route_status().expect("just installed route"))
    }
    /// Cancel only a generic preview route. A bound marker requires its own
    /// explicit confirmed cancellation, so this method is a no-op while bound.
    pub fn clear_route(&mut self) {
        if self.scenario_marker.is_none() {
            self.movement = None;
        }
    }
    pub fn advance_hours(
        &mut self,
        hours: u64,
        max_arrivals: usize,
    ) -> Result<AdvanceReceipt, String> {
        if hours == 0 {
            return Err("advance hours must be positive".into());
        }
        let horizon = self
            .clock
            .checked_add(hours)
            .map_err(|e| format!("clock: {e:?}"))?;
        self.advance_to(horizon, max_arrivals)
    }
    pub fn advance_to(
        &mut self,
        horizon: GameHour,
        max_arrivals: usize,
    ) -> Result<AdvanceReceipt, String> {
        if horizon < self.clock {
            return Err("cannot advance clock backward".into());
        }
        if max_arrivals == 0 {
            return Err("arrival budget must be positive".into());
        }
        ClockLabel::from_hour(horizon, &self.calendar).map_err(|e| format!("calendar: {e:?}"))?;
        let (clock, arrivals, reached_horizon, route_complete) =
            if let Some(movement) = &mut self.movement {
                let batch = movement
                    .advance_budgeted(horizon.0, max_arrivals)
                    .map_err(|e| format!("movement: {e:?}"))?;
                (
                    GameHour(batch.clock),
                    batch.receipts,
                    batch.reached_horizon,
                    Some(batch.route_complete),
                )
            } else {
                (horizon, Vec::new(), true, None)
            };
        if let (Some(marker), Some(movement)) = (&mut self.scenario_marker, &self.movement) {
            marker.current_province = movement.last_arrived_province();
        }
        self.clock = clock;
        Ok(AdvanceReceipt {
            clock,
            label: ClockLabel::from_hour(clock, &self.calendar)
                .expect("clock between validated bounds"),
            arrivals,
            reached_horizon,
            route_complete,
        })
    }
}

use crate::{
    events::{Catalog, FileKind, FocusKind},
    focus_rules::{
        FocusChecks, FocusCompletionError, FocusCompletionReceipt, QueryError,
        inspect_world_focus_completion, project_confirmed_world_focus_completion_at_date,
    },
    script::{Entry, Value},
    triggers::Truth,
};
use std::{collections::BTreeSet, path::PathBuf};

/// Exact catalog source and selected country, not proof of active tree membership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusSelection {
    pub country: String,
    pub id: String,
    pub source_path: PathBuf,
    pub entry_path: Vec<usize>,
    witness: FocusSourceWitness,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusCandidate {
    pub selection: FocusSelection,
    pub tree_id: Option<String>,
    pub cost: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusFact {
    pub id: String,
    pub completed: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusFactInput {
    pub id: String,
    pub completed: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct FocusDetails {
    pub candidate: FocusCandidate,
    pub prerequisite_groups: Vec<Vec<String>>,
    pub exclusive_groups: Vec<Vec<String>>,
    pub observations: Vec<FocusFact>,
    pub completion: Truth,
    pub checks: FocusChecks,
    pub represented_eligibility: Truth,
    pub political_power: Option<f64>,
    pub research_slots: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractiveFocusError {
    NoSelectedCountry,
    InvalidQuery,
    InvalidLimit,
    InvalidSource,
    StaleSelection,
    InvalidRelatedFacts,
    UnconfirmedObservation(Truth),
    DuplicateObservation { id: String },
    UnrelatedObservation { id: String },
    ConflictingObservation { id: String },
    InvalidPoliticalPower,
    ConflictingPoliticalPower,
    ConflictingResearchSlots,
    Native(FocusCompletionError),
}
impl std::fmt::Display for InteractiveFocusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for InteractiveFocusError {}
const MAX_FOCUS_CANDIDATES: usize = 128;
const MAX_FOCUS_FACTS: usize = 128;
fn literal_focus_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
// A private, lossless structural witness, not a hash or HTTP-supplied source.
// Child lengths and typed tokens preserve exact AST shape and ordering.
#[derive(Clone, PartialEq, Eq)]
struct FocusSourceWitness {
    tokens: std::sync::Arc<[FocusWitnessToken]>,
    tree_id: Option<String>,
}
impl std::fmt::Debug for FocusSourceWitness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<verified focus source>")
    }
}
#[derive(Clone, PartialEq, Eq)]
enum FocusWitnessToken {
    Assign(String, String),
    Bare,
    Atom(String),
    Block(usize),
    Tagged(String, usize),
}
fn focus_source_witness(
    body: &[Entry],
    tree_id: Option<String>,
) -> Result<FocusSourceWitness, InteractiveFocusError> {
    const MAX_TOKENS: usize = 65_536;
    use FocusWitnessToken::*;
    let mut tokens = vec![Block(body.len())];
    let mut stack = vec![body.iter()];
    while let Some(frame) = stack.last_mut() {
        let Some(entry) = frame.next() else {
            stack.pop();
            continue;
        };
        if tokens.len() + 2 > MAX_TOKENS {
            return Err(InteractiveFocusError::InvalidSource);
        }
        let value = match entry {
            Entry::Assign { key, op, value } => {
                tokens.push(Assign(key.clone(), op.clone()));
                value
            }
            Entry::Bare(value) => {
                tokens.push(Bare);
                value
            }
        };
        match value {
            Value::Atom(a) => tokens.push(Atom(a.clone())),
            Value::Block(children) => {
                tokens.push(Block(children.len()));
                stack.push(children.iter());
            }
            Value::Tagged(tag, children) => {
                tokens.push(Tagged(tag.clone(), children.len()));
                stack.push(children.iter());
            }
        }
    }
    Ok(FocusSourceWitness {
        tokens: tokens.into(),
        tree_id,
    })
}
fn exact_focus_candidate<'a>(
    catalog: &'a Catalog,
    tag: &str,
    id: &str,
) -> Result<(FocusCandidate, &'a [Entry]), InteractiveFocusError> {
    use InteractiveFocusError::*;
    if !literal_focus_id(id) {
        return Err(InvalidQuery);
    }
    let definitions = catalog
        .focuses
        .get(id)
        .ok_or(Native(FocusCompletionError::Query(QueryError::Missing)))?;
    let definition = match definitions.as_slice() {
        [one] => one,
        [] => return Err(Native(FocusCompletionError::Query(QueryError::Missing))),
        _ => return Err(Native(FocusCompletionError::Query(QueryError::Ambiguous))),
    };
    if definition.kind != FocusKind::Regular {
        return Err(Native(FocusCompletionError::UnsupportedFocusKind));
    }
    let file = catalog
        .files
        .get(definition.source.file)
        .filter(|file| file.kind == FileKind::Focus)
        .ok_or(InvalidSource)?;
    let Some(Entry::Assign {
        key,
        op,
        value: Value::Block(body),
    }) = catalog.entry(&definition.source)
    else {
        return Err(InvalidSource);
    };
    if key != "focus" || op != "=" || definition.id != id {
        return Err(InvalidSource);
    }
    let mut ids = body
        .iter()
        .filter(|entry| matches!(entry,Entry::Assign{key,..} if key=="id"));
    if !matches!(ids.next(),Some(Entry::Assign{key,op,value:Value::Atom(raw)}) if key=="id"&&op=="="&&raw==id)
        || ids.next().is_some()
    {
        return Err(InvalidSource);
    }
    Ok((
        FocusCandidate {
            selection: FocusSelection {
                country: tag.into(),
                id: id.into(),
                source_path: file.path.clone(),
                entry_path: definition.source.entry_path.clone(),
                witness: focus_source_witness(body, definition.tree_id.clone())?,
            },
            tree_id: definition.tree_id.clone(),
            cost: definition.cost.clone(),
        },
        body,
    ))
}
fn related_focus_groups(
    body: &[Entry],
    name: &str,
) -> Result<Vec<Vec<String>>, InteractiveFocusError> {
    let mut groups = Vec::new();
    let mut total = 0usize;
    for entry in body
        .iter()
        .filter(|e| matches!(e,Entry::Assign{key,..} if key==name))
    {
        let Entry::Assign {
            op,
            value: Value::Block(entries),
            ..
        } = entry
        else {
            return Err(InteractiveFocusError::InvalidRelatedFacts);
        };
        if op != "=" || entries.is_empty() {
            return Err(InteractiveFocusError::InvalidRelatedFacts);
        }
        let mut group = Vec::new();
        for child in entries {
            let Entry::Assign {
                key,
                op,
                value: Value::Atom(id),
            } = child
            else {
                return Err(InteractiveFocusError::InvalidRelatedFacts);
            };
            if key != "focus" || op != "=" || !literal_focus_id(id) {
                return Err(InteractiveFocusError::InvalidRelatedFacts);
            }
            total += 1;
            if total > MAX_FOCUS_FACTS {
                return Err(InteractiveFocusError::InvalidRelatedFacts);
            }
            group.push(id.clone());
        }
        groups.push(group);
    }
    Ok(groups)
}
impl OriginalMapSession {
    pub fn map(&self) -> &WorldMap {
        &self.map
    }
    fn selected_focus_country(&self) -> Result<&str, InteractiveFocusError> {
        self.selected_country
            .as_deref()
            .filter(|tag| self.canonical_country(tag).is_some())
            .ok_or(InteractiveFocusError::NoSelectedCountry)
    }
    /// ID search only, not active tree selection. Bounded unique regular definitions.
    pub fn list_focus_candidates(
        &self,
        catalog: &Catalog,
        query: &str,
        limit: usize,
    ) -> Result<Vec<FocusCandidate>, InteractiveFocusError> {
        let country = self.selected_focus_country()?;
        if !(1..=MAX_FOCUS_CANDIDATES).contains(&limit) {
            return Err(InteractiveFocusError::InvalidLimit);
        }
        if !query.is_empty() && !literal_focus_id(query) {
            return Err(InteractiveFocusError::InvalidQuery);
        }
        let prefix = format!("{country}_");
        Ok(catalog
            .focuses
            .keys()
            .filter(|id| {
                if query.is_empty() {
                    id.starts_with(&prefix)
                } else {
                    id.contains(query)
                }
            })
            .filter_map(|id| {
                exact_focus_candidate(catalog, country, id)
                    .ok()
                    .map(|(candidate, _)| candidate)
            })
            .take(limit)
            .collect())
    }
    /// Same represented gates as confirmed completion, without executing a reward.
    pub fn inspect_focus(
        &self,
        catalog: &Catalog,
        id: &str,
    ) -> Result<FocusDetails, InteractiveFocusError> {
        use InteractiveFocusError::*;
        let country = self.selected_focus_country()?;
        let (candidate, body) = exact_focus_candidate(catalog, country, id)?;
        let prerequisite_groups = related_focus_groups(body, "prerequisite")?;
        let exclusive_groups = related_focus_groups(body, "mutually_exclusive")?;
        let mut related = BTreeSet::from([id.to_owned()]);
        for group in prerequisite_groups.iter().chain(&exclusive_groups) {
            related.extend(group.iter().cloned());
        }
        if related.len() > MAX_FOCUS_FACTS {
            return Err(InvalidRelatedFacts);
        }
        let facts = self
            .canonical_country(country)
            .expect("selected canonical country");
        let observations = related
            .into_iter()
            .map(|id| FocusFact {
                completed: facts.triggers.country.completed_focuses.get(&id).copied(),
                id,
            })
            .collect();
        let date = ClockLabel::from_hour(self.clock, &self.calendar)
            .expect("validated clock")
            .date;
        let inspection =
            inspect_world_focus_completion(catalog, country, id, &self.runtime, Some(date))
                .map_err(Native)?;
        Ok(FocusDetails {
            candidate,
            prerequisite_groups,
            exclusive_groups,
            observations,
            completion: inspection.completion,
            checks: inspection.checks,
            represented_eligibility: inspection.represented_eligibility(),
            political_power: facts.country_political_power,
            research_slots: facts.triggers.country.research_slots,
        })
    }
    fn verify_focus_selection(
        &self,
        catalog: &Catalog,
        selection: &FocusSelection,
    ) -> Result<FocusDetails, InteractiveFocusError> {
        if self.selected_focus_country()? != selection.country {
            return Err(InteractiveFocusError::StaleSelection);
        }
        let details = self.inspect_focus(catalog, &selection.id)?;
        if details.candidate.selection != *selection {
            return Err(InteractiveFocusError::StaleSelection);
        }
        Ok(details)
    }
    /// Explicit confirmed inputs only; no conflicting overwrite or default facts.
    pub fn observe_focus_inputs(
        &mut self,
        catalog: &Catalog,
        selection: &FocusSelection,
        observations: &[FocusFactInput],
        political_power: Option<f64>,
        research_slots: Option<u32>,
        caller_confirmed: Truth,
    ) -> Result<(), InteractiveFocusError> {
        use InteractiveFocusError::*;
        if caller_confirmed != Truth::True {
            return Err(UnconfirmedObservation(caller_confirmed));
        }
        if observations.len() > MAX_FOCUS_FACTS
            || (observations.is_empty() && political_power.is_none() && research_slots.is_none())
        {
            return Err(InvalidRelatedFacts);
        }
        let details = self.verify_focus_selection(catalog, selection)?;
        let allowed: BTreeMap<_, _> = details
            .observations
            .iter()
            .map(|fact| (fact.id.as_str(), fact.completed))
            .collect();
        let mut seen = BTreeSet::new();
        for input in observations {
            if !seen.insert(input.id.as_str()) {
                return Err(DuplicateObservation {
                    id: input.id.clone(),
                });
            }
            let Some(existing) = allowed.get(input.id.as_str()) else {
                return Err(UnrelatedObservation {
                    id: input.id.clone(),
                });
            };
            if existing.is_some_and(|old| old != input.completed) {
                return Err(ConflictingObservation {
                    id: input.id.clone(),
                });
            }
        }
        if let Some(value) = political_power {
            let scaled = crate::effects::known_political_power_scaled(value)
                .map_err(|_| InvalidPoliticalPower)?;
            if let Some(existing) = details.political_power {
                if crate::effects::known_political_power_scaled(existing).ok() != Some(scaled) {
                    return Err(ConflictingPoliticalPower);
                }
            }
        }
        if let Some(value) = research_slots
            && details.research_slots.is_some_and(|old| old != value)
        {
            return Err(ConflictingResearchSlots);
        }
        let facts = self
            .runtime
            .countries
            .get_mut(&selection.country)
            .expect("validated selected country");
        for input in observations {
            facts
                .triggers
                .country
                .completed_focuses
                .entry(input.id.clone())
                .or_insert(input.completed);
        }
        if let Some(value) = political_power
            && facts.country_political_power.is_none()
        {
            facts.country_political_power = Some(value);
        }
        if let Some(value) = research_slots
            && facts.triggers.country.research_slots.is_none()
        {
            facts.triggers.country.research_slots = Some(value);
        }
        Ok(())
    }
    /// Explicit normal completion with caller-verified tree, time, cost and unmodeled rules.
    /// No automatic start, clock advance or eligibility inference.
    pub fn project_confirmed_focus_completion(
        &mut self,
        catalog: &Catalog,
        selection: &FocusSelection,
        caller_confirmed: Truth,
    ) -> Result<FocusCompletionReceipt, InteractiveFocusError> {
        self.verify_focus_selection(catalog, selection)?;
        let date = ClockLabel::from_hour(self.clock, &self.calendar)
            .expect("validated clock")
            .date;
        project_confirmed_world_focus_completion_at_date(
            catalog,
            &selection.country,
            &selection.id,
            caller_confirmed,
            &mut self.runtime,
            Some(date),
        )
        .map_err(InteractiveFocusError::Native)
    }
}

use crate::{
    event_runtime::{
        EventProjectionError, EventProjectionReceipt, EventRuntime, EventScope,
        ExplicitEventOccurrence, Issue, project_explicit_occurrence,
    },
    events::{EventKind, SourceRef},
    focus_rules::FocusProgress,
    scheduler::{RandomDraws, TimingError},
};

/// Immutable caller-selected occurrence, not evidence that the indexed parent
/// script executed or that any dynamic caller scope was resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveEventSelection {
    country: String,
    call_index: usize,
    event_id: String,
    call_path: PathBuf,
    call_source: SourceRef,
    event_path: PathBuf,
    event_source: SourceRef,
    scheduled_at: GameHour,
    draws: Option<RandomDraws>,
    due: GameHour,
    due_label: ClockLabel,
    option_count: usize,
    call_witness: FocusSourceWitness,
    event_witness: FocusSourceWitness,
}
impl InteractiveEventSelection {
    pub fn country(&self) -> &str {
        &self.country
    }
    pub fn call_index(&self) -> usize {
        self.call_index
    }
    pub fn event_id(&self) -> &str {
        &self.event_id
    }
    pub fn call_path(&self) -> &Path {
        &self.call_path
    }
    pub fn call_source(&self) -> &SourceRef {
        &self.call_source
    }
    pub fn event_path(&self) -> &Path {
        &self.event_path
    }
    pub fn event_source(&self) -> &SourceRef {
        &self.event_source
    }
    pub fn scheduled_at(&self) -> GameHour {
        self.scheduled_at
    }
    pub fn due(&self) -> GameHour {
        self.due
    }
    pub fn due_label(&self) -> ClockLabel {
        self.due_label
    }
    pub fn option_count(&self) -> usize {
        self.option_count
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractiveEventError {
    InvalidQuery,
    InvalidLimit,
    LiteralRecipientMismatch { declared: String, selected: String },
    NoSelectedCountry,
    InvalidSource,
    StaleSelection,
    FutureInvocation,
    Unconfirmed(Truth),
    WrongDue { due: GameHour, now: GameHour },
    AlreadyProjected,
    ReplayLimit,
    Calendar(TimingError),
    Inspection(Issue),
    Native(EventProjectionError),
}
impl std::fmt::Display for InteractiveEventError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for InteractiveEventError {}

// One exact declared call path, explicit recipient and invocation hour. No
// repeated option or alternative supplied timing draw can replay this identity.
// A different real invocation in the same hour is not represented by this API.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct EventReplayKey {
    path: PathBuf,
    entry_path: Vec<usize>,
    country: String,
    scheduled_at: GameHour,
}
const MAX_PROJECTED_EVENTS: usize = 65_536;
const MAX_EVENT_CANDIDATES: usize = 128;
const MAX_EVENT_VALIDATIONS: usize = 512;
// Match the actual file path + AST slot used by the replay identity, not
// merely an index into the catalog's file vector. The same source can be
// indexed twice by a caller-provided catalog; refuse either occurrence.
fn actual_call_source<'a>(
    catalog: &'a Catalog,
    source: &'a SourceRef,
) -> Option<(&'a Path, &'a [usize])> {
    Some((
        catalog.files.get(source.file)?.path.as_path(),
        source.entry_path.as_slice(),
    ))
}
/// Lightweight exact indexed candidate summary, not an execution witness.
/// Use `inspect_event_call` to obtain the immutable native selection before
/// any confirmed projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventCandidate {
    pub country: String,
    pub call_index: usize,
    pub event_id: String,
    pub call_path: PathBuf,
    pub call_source: SourceRef,
    pub event_path: PathBuf,
    pub event_source: SourceRef,
    pub scheduled_at: GameHour,
    pub due: GameHour,
    pub due_label: ClockLabel,
    pub option_count: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventCandidatePage {
    pub candidates: Vec<EventCandidate>,
    /// Number of matching indexed country calls checked (including refusals).
    pub examined: usize,
    /// More matching indexed calls exist beyond the result/validation bound.
    /// False does not mean every call was eligible or executable.
    pub truncated: bool,
}
impl From<InteractiveEventSelection> for EventCandidate {
    fn from(selection: InteractiveEventSelection) -> Self {
        Self {
            country: selection.country,
            call_index: selection.call_index,
            event_id: selection.event_id,
            call_path: selection.call_path,
            call_source: selection.call_source,
            event_path: selection.event_path,
            event_source: selection.event_source,
            scheduled_at: selection.scheduled_at,
            due: selection.due,
            due_label: selection.due_label,
            option_count: selection.option_count,
        }
    }
}
/// Resolve only a directly enclosing, known country scope through a small
/// whitelist of effect containers that do not change scope. Anything else
/// (ROOT/FROM, iterator, unknown block, ambiguous routing) stops inspection;
/// the caller must explicitly supply the actual recipient in that case.
fn nearest_literal_event_country<'a>(
    session: &OriginalMapSession,
    catalog: &'a Catalog,
    source: &SourceRef,
) -> Option<&'a str> {
    for len in (1..source.entry_path.len()).rev() {
        let parent = SourceRef {
            file: source.file,
            entry_path: source.entry_path[..len].to_vec(),
        };
        let Entry::Assign {
            key,
            op,
            value: Value::Block(_),
        } = catalog.entry(&parent)?
        else {
            return None;
        };
        if op != "=" {
            return None;
        }
        if session.canonical_country(key).is_some() {
            return Some(key);
        }
        if !matches!(key.as_str(), "if" | "else_if" | "else" | "hidden_effect") {
            return None;
        }
    }
    None
}
impl OriginalMapSession {
    /// Inspect a selected literal call for the currently selected country and
    /// explicit invocation hour at or before this session's clock. This does
    /// not queue or execute the call; a dynamic FROM/ROOT is not inferred.
    pub fn inspect_event_call(
        &self,
        catalog: &Catalog,
        call_index: usize,
        scheduled_at: GameHour,
        draws: Option<RandomDraws>,
    ) -> Result<InteractiveEventSelection, InteractiveEventError> {
        use InteractiveEventError::*;
        let country = self
            .selected_focus_country()
            .map_err(|_| NoSelectedCountry)?;
        if scheduled_at > self.clock {
            return Err(FutureInvocation);
        }
        let call = catalog.event_calls.get(call_index).ok_or(InvalidSource)?;
        let actual_source = actual_call_source(catalog, &call.source).ok_or(InvalidSource)?;
        if catalog
            .event_calls
            .iter()
            .filter(|c| actual_call_source(catalog, &c.source) == Some(actual_source))
            .take(2)
            .count()
            != 1
        {
            return Err(InvalidSource);
        }
        self.inspect_event_call_unique(catalog, country, call_index, scheduled_at, draws)
    }
    // Only public inspection and bounded list may call this, after proving
    // source uniqueness against the same immutable catalog.
    fn inspect_event_call_unique(
        &self,
        catalog: &Catalog,
        country: &str,
        call_index: usize,
        scheduled_at: GameHour,
        draws: Option<RandomDraws>,
    ) -> Result<InteractiveEventSelection, InteractiveEventError> {
        use InteractiveEventError::*;
        let scope = EventScope::Country(country.into());
        let runtime = EventRuntime::new(catalog);
        let info = match draws {
            Some(draws) => runtime.inspect_call_with_draws(call_index, &scope, draws),
            None => runtime.inspect_call(call_index, &scope),
        }
        .map_err(Inspection)?;
        let call = catalog.event_calls.get(call_index).ok_or(InvalidSource)?;
        let call_file = catalog.files.get(call.source.file).ok_or(InvalidSource)?;
        if let Some(declared) = nearest_literal_event_country(self, catalog, &call.source)
            && declared != country
        {
            return Err(LiteralRecipientMismatch {
                declared: declared.into(),
                selected: country.into(),
            });
        }

        let [definition] = catalog
            .events
            .get(&info.event_id)
            .map(Vec::as_slice)
            .ok_or(InvalidSource)?
        else {
            return Err(InvalidSource);
        };
        let event_file = catalog
            .files
            .get(definition.source.file)
            .ok_or(InvalidSource)?;
        let call_root = call_file
            .entries
            .get(*call.source.entry_path.first().ok_or(InvalidSource)?)
            .ok_or(InvalidSource)?;
        let event_entry = catalog.entry(&definition.source).ok_or(InvalidSource)?;
        // Capture the complete enclosing source root including caller scope,
        // and exact definition. Replacements at the same coordinates are stale.
        let call_witness = focus_source_witness(std::slice::from_ref(call_root), None)
            .map_err(|_| InvalidSource)?;
        let event_witness = focus_source_witness(std::slice::from_ref(event_entry), None)
            .map_err(|_| InvalidSource)?;
        let due = scheduled_at
            .checked_add(info.delay_hours)
            .map_err(Calendar)?;
        let due_label = ClockLabel::from_hour(due, &self.calendar).map_err(Calendar)?;
        Ok(InteractiveEventSelection {
            country: country.into(),
            call_index,
            event_id: info.event_id,
            call_path: call_file.path.clone(),
            call_source: call.source.clone(),
            event_path: event_file.path.clone(),
            event_source: definition.source.clone(),
            scheduled_at,
            draws,
            due,
            due_label,
            option_count: info.option_count,
            call_witness,
            event_witness,
        })
    }
    /// Case-sensitive nonempty ID prefix search, in stable indexed call order.
    /// Only deterministic timing, known selected country and exact native
    /// inspection are represented. Random-required, ambiguous, malformed or
    /// mismatched calls are skipped; caller/event eligibility is not inferred.
    /// No source witness is retained in summaries, no queue or clock mutation.
    pub fn list_event_candidates(
        &self,
        catalog: &Catalog,
        query: &str,
        scheduled_at: GameHour,
        limit: usize,
    ) -> Result<EventCandidatePage, InteractiveEventError> {
        use InteractiveEventError::*;
        let country = self
            .selected_focus_country()
            .map_err(|_| NoSelectedCountry)?;
        if !literal_focus_id(query) {
            return Err(InvalidQuery);
        }
        if !(1..=MAX_EVENT_CANDIDATES).contains(&limit) {
            return Err(InvalidLimit);
        }
        if scheduled_at > self.clock {
            return Err(FutureInvocation);
        }
        let mut page = EventCandidatePage {
            candidates: Vec::with_capacity(limit),
            examined: 0,
            truncated: false,
        };
        // Bound candidate metadata first. One extra matching index preserves
        // the exact meaning of truncation without any source prepass on a miss.
        let matches: Vec<usize> = catalog
            .event_calls
            .iter()
            .enumerate()
            .filter(|(_, call)| {
                call.kind == EventKind::Country
                    && call
                        .target
                        .as_deref()
                        .is_some_and(|id| id.starts_with(query))
            })
            .map(|(index, _)| index)
            .take(MAX_EVENT_VALIDATIONS + 1)
            .collect();
        if matches.is_empty() {
            return Ok(page);
        }
        // Intern identical actual Path values once per file, preserving the
        // same exact Eq as direct inspection/replay. No persistent catalog
        // cache, source normalization guess, or hash-based witness.
        let mut path_indices = HashMap::<&Path, usize>::with_capacity(catalog.files.len());
        let file_ids: Vec<usize> = catalog
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| *path_indices.entry(file.path.as_path()).or_insert(index))
            .collect();
        // Track only candidate identities, but count matching duplicates over
        // *all* indexed rows (including other targets, beyond cap). Invalid
        // file index can never produce a valid candidate.
        let mut source_counts = BTreeMap::<(usize, &[usize]), u8>::new();
        for &index in matches.iter().take(MAX_EVENT_VALIDATIONS) {
            let source = &catalog.event_calls[index].source;
            if let Some(&id) = file_ids.get(source.file) {
                source_counts
                    .entry((id, source.entry_path.as_slice()))
                    .or_default();
            }
        }
        for call in &catalog.event_calls {
            if let Some(&id) = file_ids.get(call.source.file)
                && let Some(count) = source_counts.get_mut(&(id, call.source.entry_path.as_slice()))
            {
                *count = (*count + 1).min(2);
            }
        }
        for index in matches {
            if page.candidates.len() == limit || page.examined == MAX_EVENT_VALIDATIONS {
                page.truncated = true;
                break;
            }
            page.examined += 1;
            let source = &catalog.event_calls[index].source;
            let Some(&id) = file_ids.get(source.file) else {
                continue;
            };
            if source_counts.get(&(id, source.entry_path.as_slice())) != Some(&1) {
                continue;
            }
            if let Ok(selection) =
                self.inspect_event_call_unique(catalog, country, index, scheduled_at, None)
            {
                page.candidates.push(selection.into());
            }
        }
        Ok(page)
    }
    /// Explicit confirmed original invocation and selected option at precisely
    /// the due clock. Only the represented native event effects are staged;
    /// no automatic invocation, elapsed time, RNG or parent scope is inferred.
    pub fn project_confirmed_event(
        &mut self,
        catalog: &Catalog,
        selection: &InteractiveEventSelection,
        option: Option<usize>,
        caller_confirmed: Truth,
    ) -> Result<EventProjectionReceipt, InteractiveEventError> {
        use InteractiveEventError::*;
        if caller_confirmed != Truth::True {
            return Err(Unconfirmed(caller_confirmed));
        }
        let fresh = self
            .inspect_event_call(
                catalog,
                selection.call_index,
                selection.scheduled_at,
                selection.draws,
            )
            .map_err(|_| StaleSelection)?;
        if fresh != *selection {
            return Err(StaleSelection);
        }
        if self.clock != selection.due {
            return Err(WrongDue {
                due: selection.due,
                now: self.clock,
            });
        }
        let key = EventReplayKey {
            path: selection.call_path.clone(),
            entry_path: selection.call_source.entry_path.clone(),
            country: selection.country.clone(),
            scheduled_at: selection.scheduled_at,
        };
        if self.projected_events.contains(&key) {
            return Err(AlreadyProjected);
        }
        if self.projected_events.len() >= MAX_PROJECTED_EVENTS {
            return Err(ReplayLimit);
        }
        let mut progress = FocusProgress::default();
        for (id, completed) in &self
            .canonical_country(&selection.country)
            .ok_or(NoSelectedCountry)?
            .triggers
            .country
            .completed_focuses
        {
            progress.record(id.clone(), *completed);
        }
        let request = ExplicitEventOccurrence {
            call_index: selection.call_index,
            scope: EventScope::Country(selection.country.clone()),
            scheduled_at: selection.scheduled_at,
            caller_reached: caller_confirmed,
            draws: selection.draws,
            option,
        };
        let receipt = project_explicit_occurrence(
            catalog,
            &mut self.runtime,
            self.clock,
            Some(selection.due_label.date),
            request,
            &progress,
        )
        .map_err(Native)?;
        self.projected_events.insert(key);
        Ok(receipt)
    }
}

use crate::{
    interactive_units::{SelectedStaticOobMarker, select_static_oob_marker},
    units::{OobCommand, UnitsDataset},
};

/// One caller-selected scenario marker copied from a verified static OOB
/// declaration. Its position is scenario-only (last arrived), never an actual
/// spawned division, owner, strength, controller, or game movement fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioMarkerStatus {
    pub country: String,
    pub command: OobCommand,
    pub oob_key: String,
    pub source_path: PathBuf,
    pub declaration_path: Vec<usize>,
    pub template_path: Vec<usize>,
    pub original_province: u32,
    pub current_province: u32,
    pub hit_pixel: Option<(usize, usize)>,
    pub bound_at: GameHour,
    pub route: Option<RouteStatus>,
}
#[derive(Debug)]
struct ScenarioMarker {
    country: String,
    command: OobCommand,
    oob_key: String,
    source_path: PathBuf,
    declaration_path: Vec<usize>,
    template_path: Vec<usize>,
    original_province: u32,
    current_province: u32,
    bound_at: GameHour,
}
impl OriginalMapSession {
    /// Resolve the exact caller-provided source against this session's own map
    /// before binding. This still does not assert that the supplied datasets
    /// were loaded from the same installation, or that the declaration spawned.
    pub fn bind_scenario_marker_from_source(
        &mut self,
        units: &UnitsDataset,
        countries: &CountryDataset,
        tag: &str,
        command: OobCommand,
        key: &str,
        source_path: &Path,
        entry_path: &[usize],
        caller_confirmed: Truth,
    ) -> Result<ScenarioMarkerStatus, String> {
        if caller_confirmed != Truth::True {
            return Err("scenario marker binding requires explicit confirmation".into());
        }
        let selected = select_static_oob_marker(
            units,
            countries,
            &self.map,
            tag,
            command,
            key,
            source_path,
            entry_path,
        )
        .map_err(|e| format!("scenario marker source: {e:?}"))?;
        self.bind_scenario_marker(&selected, caller_confirmed)
    }
    /// Lower-level caller-supplied verified declaration witness. The initial
    /// province is checked against this map, but the witness may originate in
    /// a different dataset/map with the same identity; it is not proof of the
    /// same installation. Use `bind_scenario_marker_from_source` for validation
    /// against this session's map.
    /// Bind one explicit verified declaration. A completed generic route is
    /// discarded rather than misattributed to this marker; an incomplete one
    /// must first be cleared. No original data or country fact is changed.
    pub fn bind_scenario_marker(
        &mut self,
        selected: &SelectedStaticOobMarker<'_>,
        caller_confirmed: Truth,
    ) -> Result<ScenarioMarkerStatus, String> {
        if caller_confirmed != Truth::True {
            return Err("scenario marker binding requires explicit confirmation".into());
        }
        if self.scenario_marker.is_some() {
            return Err("scenario marker already bound; clear it explicitly first".into());
        }
        self.ensure_route_available()?;
        let source = selected.source();
        if self.selected_country.as_deref() != Some(source.selected_country_tag)
            || self
                .canonical_country(source.selected_country_tag)
                .is_none()
        {
            return Err(
                "scenario marker source country does not match the selected country".into(),
            );
        }
        let province = selected.province();
        if self.province_hit_pixel(province).is_err()
            || self.navigation.neighbors(province).is_none()
        {
            return Err("scenario marker starting province is not verified on this map".into());
        }
        let marker = ScenarioMarker {
            country: source.selected_country_tag.into(),
            command: source.command,
            oob_key: source.oob_key.into(),
            source_path: source.file_path.into(),
            declaration_path: selected.declaration().path.clone(),
            template_path: selected.template().path.clone(),
            original_province: province,
            current_province: province,
            bound_at: self.clock,
        };
        self.movement = None;
        self.scenario_marker = Some(marker);
        Ok(self.scenario_marker().expect("bound marker"))
    }
    /// Owned display-only status, including verified raster hit pixel when
    /// available. The declaration's original province remains immutable.
    pub fn scenario_marker(&self) -> Option<ScenarioMarkerStatus> {
        let marker = self.scenario_marker.as_ref()?;
        Some(ScenarioMarkerStatus {
            country: marker.country.clone(),
            command: marker.command,
            oob_key: marker.oob_key.clone(),
            source_path: marker.source_path.clone(),
            declaration_path: marker.declaration_path.clone(),
            template_path: marker.template_path.clone(),
            original_province: marker.original_province,
            current_province: marker.current_province,
            hit_pixel: self
                .pixels
                .get(&marker.current_province)
                .and_then(|p| p.first),
            bound_at: marker.bound_at,
            route: self.route_status(),
        })
    }
    fn confirmed_current_marker(&self, caller_confirmed: Truth) -> Result<&ScenarioMarker, String> {
        if caller_confirmed != Truth::True {
            return Err("scenario marker operation requires explicit confirmation".into());
        }
        let marker = self
            .scenario_marker
            .as_ref()
            .ok_or_else(|| "no bound scenario marker".to_string())?;
        if self.selected_country.as_deref() != Some(marker.country.as_str())
            || self.canonical_country(&marker.country).is_none()
        {
            return Err("scenario marker country does not match the selected country".into());
        }
        Ok(marker)
    }
    /// Explicit caller-planned duration per edge on the selected static layer,
    /// starting precisely at the marker's last-arrived province.
    pub fn start_scenario_marker_route(
        &mut self,
        to: u32,
        layer: PathLayer,
        hours_per_edge: u64,
        caller_confirmed: Truth,
    ) -> Result<RouteStatus, String> {
        let from = self
            .confirmed_current_marker(caller_confirmed)?
            .current_province;
        self.ensure_route_available()?;
        if hours_per_edge == 0 {
            return Err("route duration per edge must be positive".into());
        }
        let route = self
            .navigation
            .shortest_path(from, to, layer)?
            .ok_or_else(|| "no declared static route on selected layer".to_string())?;
        let hours = vec![hours_per_edge; route.len().saturating_sub(1)];
        self.start_explicit_scenario_marker_route(layer, &route, &hours, caller_confirmed)
    }
    /// Exact caller route/durations. A mismatch in starting province is never
    /// interpreted as relocation, and all edges/calendars are checked before
    /// installing the same single preview movement slot.
    pub fn start_explicit_scenario_marker_route(
        &mut self,
        layer: PathLayer,
        route: &[u32],
        travel_hours: &[u64],
        caller_confirmed: Truth,
    ) -> Result<RouteStatus, String> {
        let expected = self
            .confirmed_current_marker(caller_confirmed)?
            .current_province;
        if route.first() != Some(&expected) {
            return Err("scenario marker route must start at its last-arrived province".into());
        }
        self.install_route(layer, route, travel_hours)
    }
    /// Cancel only the preview route; preserve the marker at its last arrival.
    pub fn cancel_scenario_marker_route(&mut self, caller_confirmed: Truth) -> Result<(), String> {
        self.confirmed_current_marker(caller_confirmed)?;
        self.movement = None;
        Ok(())
    }
    /// Explicitly remove the whole scenario marker and its preview route. No
    /// original declaration, world fact or time is changed.
    pub fn clear_scenario_marker(&mut self, caller_confirmed: Truth) -> Result<(), String> {
        self.confirmed_current_marker(caller_confirmed)?;
        self.movement = None;
        self.scenario_marker = None;
        Ok(())
    }
}
