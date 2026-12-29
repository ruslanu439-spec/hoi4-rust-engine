//! Static graph of original map declarations; never a movement-passability oracle.
//!
//! Raster contacts and railway record segments are distinct undirected graph layers.
//! Special adjacency records retain file order and original endpoint orientation,
//! and never silently enter a route. The optional physical exclusion mode only
//! excludes declared `impassable` endpoint pairs (not runtime movement rules).
use crate::{
    WorldMap,
    script::{self, Entry, Value},
    topology::Topology,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathLayer {
    Physical,
    PhysicalExcludingDeclaredImpassable,
    Rail,
}
/// Invalid input to the explicit movement projection or its budgeted clock.
/// No runtime game rule, movement speed or passability is inferred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovementError {
    EmptyRoute,
    CostCount {
        expected: usize,
        actual: usize,
    },
    UnknownProvince {
        position: usize,
        province: u32,
    },
    SelfTransition {
        edge: usize,
        province: u32,
    },
    NonAdjacent {
        edge: usize,
        from: u32,
        to: u32,
        layer: PathLayer,
    },
    ZeroTravelHours {
        edge: usize,
    },
    ClockOverflow {
        edge: usize,
    },
    ZeroBudget,
    BackwardTime {
        current: u64,
        requested: u64,
    },
}

/// One caller-planned edge completed at its checked absolute arrival hour.
/// Edge indexes are zero-based in the original route, including any cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovementReceipt {
    pub edge: usize,
    pub from: u32,
    pub to: u32,
    pub depart_hour: u64,
    pub arrive_hour: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementBatch {
    /// Exact arrivals processed during this call, in route order.
    pub receipts: Vec<MovementReceipt>,
    pub clock: u64,
    /// False only when another arrival is due at or before the requested
    /// horizon but the arrival budget has been exhausted. Resume with the
    /// same horizon to continue.
    pub reached_horizon: bool,
    pub route_complete: bool,
}

/// A deterministic time projection over a caller-selected static route and
/// explicit positive durations. Construction validates every transition on
/// one static graph layer before any clock advancement. This is not a game
/// unit, a dynamic movement/pathfinding query, or a speed/timing model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementProjection {
    layer: PathLayer,
    route: Vec<u32>,
    /// The start hour followed by each checked arrival hour.
    arrival_hours: Vec<u64>,
    completed_edges: usize,
    clock: u64,
}

impl MovementProjection {
    pub fn layer(&self) -> PathLayer {
        self.layer
    }

    pub fn route(&self) -> &[u32] {
        &self.route
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Last fully arrived route province. Between arrival hours this is
    /// not an inferred physical position or interpolated unit location.
    pub fn last_arrived_province(&self) -> u32 {
        self.route[self.completed_edges]
    }

    pub fn route_complete(&self) -> bool {
        self.completed_edges == self.route.len() - 1
    }

    /// Read the next planned edge and its immutable absolute hours.
    pub fn next_arrival(&self) -> Option<MovementReceipt> {
        if self.route_complete() {
            return None;
        }
        let edge = self.completed_edges;
        Some(MovementReceipt {
            edge,
            from: self.route[edge],
            to: self.route[edge + 1],
            depart_hour: self.arrival_hours[edge],
            arrive_hour: self.arrival_hours[edge + 1],
        })
    }

    /// Advance to an inclusive horizon processing at most max_arrivals.
    /// If due work remains, stop exactly at the last processed arrival;
    /// otherwise advance the clock to the horizon (including idle hours
    /// after finishing the route). Invalid time/budget never mutate state.
    /// All arithmetic was checked at construction, and no receipts replay.
    pub fn advance_budgeted(
        &mut self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<MovementBatch, MovementError> {
        if max_arrivals == 0 {
            return Err(MovementError::ZeroBudget);
        }
        if horizon < self.clock {
            return Err(MovementError::BackwardTime {
                current: self.clock,
                requested: horizon,
            });
        }
        let mut receipts = Vec::new();
        while let Some(receipt) = self.next_arrival() {
            if receipt.arrive_hour > horizon {
                break;
            }
            if receipts.len() == max_arrivals {
                return Ok(MovementBatch {
                    receipts,
                    clock: self.clock,
                    reached_horizon: false,
                    route_complete: false,
                });
            }
            self.completed_edges += 1;
            self.clock = receipt.arrive_hour;
            receipts.push(receipt);
        }
        self.clock = horizon;
        Ok(MovementBatch {
            receipts,
            clock: self.clock,
            reached_horizon: true,
            route_complete: self.route_complete(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailSegment {
    pub record_index: usize,
    pub level: u32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbor {
    pub province: u32,
    pub physical_border_pixels: Option<u64>,
    pub rail_segments: Vec<RailSegment>,
    /// Original zero-based index into `NavigationGraph::special_links`; both endpoints index it.
    pub special_indices: Vec<usize>,
    pub declared_impassable: bool,
}
impl Neighbor {
    fn new(province: u32) -> Self {
        Self {
            province,
            physical_border_pixels: None,
            rail_segments: Vec::new(),
            special_indices: Vec::new(),
            declared_impassable: false,
        }
    }
    fn supports(&self, layer: PathLayer) -> bool {
        match layer {
            PathLayer::Physical => self.physical_border_pixels.is_some(),
            PathLayer::PhysicalExcludingDeclaredImpassable => {
                self.physical_border_pixels.is_some() && !self.declared_impassable
            }
            PathLayer::Rail => !self.rail_segments.is_empty(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialAdjacency {
    pub from: u32,
    pub to: u32,
    pub kind: String,
    pub through: Option<u32>,
    pub rule: String,
}
#[derive(Debug)]
pub struct AdjacencyRule {
    pub name: String,
    pub required_provinces: Vec<u32>,
    /// Original structural AST including relationship trigger blocks and all other declarations.
    pub body: Vec<Entry>,
}
fn unique_assignment<'a>(entries: &'a [Entry], key: &str) -> Option<&'a Value> {
    let mut found = entries.iter().filter_map(|e| match e {
        Entry::Assign { key: k, op, value } if k == key && op == "=" => Some(value),
        _ => None,
    });
    let value = found.next()?;
    if found.next().is_some() {
        None
    } else {
        Some(value)
    }
}
impl AdjacencyRule {
    /// Explicit yes/no declaration for a *caller-selected* relation and mode;
    /// not actual passability. Controller, diplomatic, trigger, and disabled
    /// status selection must be performed separately, and is not inferred here.
    pub fn declared_permission(&self, relation: &str, mode: &str) -> Option<bool> {
        let Value::Block(block) = unique_assignment(&self.body, relation)? else {
            return None;
        };
        match unique_assignment(block, mode)? {
            Value::Atom(v) if v == "yes" => Some(true),
            Value::Atom(v) if v == "no" => Some(false),
            _ => None,
        }
    }
}
pub fn parse_adjacency_rules(s: &str) -> Result<BTreeMap<String, AdjacencyRule>, String> {
    let mut rules = BTreeMap::new();
    for entry in script::parse(s)? {
        let Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        } = entry
        else {
            return Err("invalid adjacency rule declaration".into());
        };
        if key != "adjacency_rule" || op != "=" {
            return Err(format!("unexpected adjacency rules entry {key}"));
        }
        let Some(Value::Atom(name)) = unique_assignment(&body, "name") else {
            return Err("adjacency rule without unique name".into());
        };
        let name = name.clone();
        if name.is_empty() {
            return Err("empty adjacency rule name".into());
        }
        let mut required_provinces = Vec::new();
        let count = body
            .iter()
            .filter(|e| matches!(e,Entry::Assign{key,..}if key=="required_provinces"))
            .count();
        if count > 0 {
            let Some(Value::Block(provinces)) = unique_assignment(&body, "required_provinces")
            else {
                return Err(format!("{name}: invalid required_provinces block"));
            };
            for e in provinces {
                let Entry::Bare(Value::Atom(id)) = e else {
                    return Err(format!("{name}: invalid required province"));
                };
                required_provinces.push(
                    id.parse::<u32>()
                        .map_err(|_| format!("{name}: invalid required province {id}"))?,
                );
            }
        }
        if rules.contains_key(&name) {
            return Err(format!("duplicate adjacency rule {name}"));
        }
        rules.insert(
            name.clone(),
            AdjacencyRule {
                name,
                required_provinces,
                body,
            },
        );
    }
    Ok(rules)
}
/// Compact, layer-specific CSR adjacency. Arc order is exactly the original
/// ascending province-ID order, and each arc points back to its full record.
#[derive(Debug, Clone, Copy)]
struct RoutingArc {
    neighbor: usize,
    edge: usize,
}
#[derive(Debug)]
struct RoutingLayer {
    offsets: Vec<usize>,
    arcs: Vec<RoutingArc>,
    components: Vec<usize>,
}
impl RoutingLayer {
    fn build(adjacency: &[Vec<Neighbor>], index: &HashMap<u32, usize>, layer: PathLayer) -> Self {
        let mut offsets = Vec::with_capacity(adjacency.len() + 1);
        let mut arcs = Vec::new();
        offsets.push(0);
        for row in adjacency {
            for (edge, e) in row.iter().enumerate() {
                if e.supports(layer) {
                    arcs.push(RoutingArc {
                        neighbor: index[&e.province],
                        edge,
                    });
                }
            }
            offsets.push(arcs.len());
        }
        let mut result = Self {
            offsets,
            arcs,
            components: vec![usize::MAX; adjacency.len()],
        };
        let mut queue = VecDeque::new();
        for root in 0..adjacency.len() {
            if result.components[root] != usize::MAX {
                continue;
            }
            result.components[root] = root;
            queue.push_back(root);
            while let Some(u) = queue.pop_front() {
                for i in result.offsets[u]..result.offsets[u + 1] {
                    let v = result.arcs[i].neighbor;
                    if result.components[v] == usize::MAX {
                        result.components[v] = root;
                        queue.push_back(v);
                    }
                }
            }
        }
        result
    }
    fn arcs(&self, u: usize) -> &[RoutingArc] {
        &self.arcs[self.offsets[u]..self.offsets[u + 1]]
    }
}
#[derive(Debug)]
pub struct NavigationGraph {
    province_ids: Vec<u32>,
    index: HashMap<u32, usize>,
    adjacency: Vec<Vec<Neighbor>>,
    routing: [RoutingLayer; 3],
    supply: HashMap<u32, Vec<u32>>,
    pub special_links: Vec<SpecialAdjacency>,
    pub rules: BTreeMap<String, AdjacencyRule>,
    pub diagnostics: Vec<String>,
}
fn pair_update(
    edges: &mut [BTreeMap<u32, Neighbor>],
    index: &HashMap<u32, usize>,
    a: u32,
    b: u32,
    mut f: impl FnMut(&mut Neighbor),
) -> Result<(), String> {
    let ia = *index
        .get(&a)
        .ok_or_else(|| format!("unknown province {a}"))?;
    let ib = *index
        .get(&b)
        .ok_or_else(|| format!("unknown province {b}"))?;
    f(edges[ia].entry(b).or_insert_with(|| Neighbor::new(b)));
    if ia != ib {
        f(edges[ib].entry(a).or_insert_with(|| Neighbor::new(a)));
    }
    Ok(())
}
impl NavigationGraph {
    pub fn from_topology(
        ids: impl IntoIterator<Item = u32>,
        topology: &Topology,
        rules: BTreeMap<String, AdjacencyRule>,
    ) -> Result<Self, String> {
        let mut province_ids: Vec<u32> = ids.into_iter().collect();
        province_ids.sort_unstable();
        if province_ids.windows(2).any(|p| p[0] == p[1]) {
            return Err("duplicate province IDs".into());
        }
        let index: HashMap<_, _> = province_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let mut edges: Vec<BTreeMap<u32, Neighbor>> =
            (0..province_ids.len()).map(|_| BTreeMap::new()).collect();
        let mut diagnostics = topology.warnings.clone();
        for (&(a, b), &pixels) in &topology.physical_borders {
            if a == b || pixels == 0 {
                return Err(format!("invalid physical border {a}-{b} length {pixels}"));
            }
            // Each undirected pair already represents the total border length.
            if a > b && topology.physical_borders.contains_key(&(b, a)) {
                return Err(format!("duplicate physical border {b}-{a}"));
            }
            pair_update(&mut edges, &index, a, b, |e| {
                e.physical_border_pixels = Some(pixels)
            })?;
        }
        for (i, rail) in topology.railways.iter().enumerate() {
            for id in &rail.provinces {
                if !index.contains_key(id) {
                    return Err(format!("railway {} unknown province {id}", i + 1));
                }
            }
            for pair in rail.provinces.windows(2) {
                pair_update(&mut edges, &index, pair[0], pair[1], |e| {
                    e.rail_segments.push(RailSegment {
                        record_index: i,
                        level: rail.level,
                    })
                })?;
            }
        }
        let mut special_links = Vec::with_capacity(topology.special_links.len());
        for (i, link) in topology.special_links.iter().enumerate() {
            if let Some(id) = link.through {
                if !index.contains_key(&id) {
                    return Err(format!(
                        "special adjacency {} unknown through province {id}",
                        i + 1
                    ));
                }
            }
            if !link.rule.is_empty() && !rules.contains_key(&link.rule) {
                diagnostics.push(format!(
                    "special adjacency {} references unknown rule {}",
                    i + 1,
                    link.rule
                ));
            }
            pair_update(&mut edges, &index, link.from, link.to, |e| {
                e.special_indices.push(i);
                e.declared_impassable |= link.kind.eq_ignore_ascii_case("impassable");
            })?;
            special_links.push(SpecialAdjacency {
                from: link.from,
                to: link.to,
                kind: link.kind.clone(),
                through: link.through,
                rule: link.rule.clone(),
            });
        }
        for rule in rules.values() {
            for id in &rule.required_provinces {
                if !index.contains_key(id) {
                    diagnostics.push(format!(
                        "rule {} references unknown required province {id}",
                        rule.name
                    ));
                }
            }
        }
        let mut supply: HashMap<u32, Vec<u32>> = HashMap::new();
        for &(level, id) in &topology.supply_nodes {
            if !index.contains_key(&id) {
                return Err(format!("supply node unknown province {id}"));
            }
            supply.entry(id).or_default().push(level);
        }
        let adjacency: Vec<Vec<Neighbor>> = edges
            .into_iter()
            .map(|row| row.into_values().collect())
            .collect();
        let routing = [
            PathLayer::Physical,
            PathLayer::PhysicalExcludingDeclaredImpassable,
            PathLayer::Rail,
        ]
        .map(|layer| RoutingLayer::build(&adjacency, &index, layer));
        Ok(Self {
            province_ids,
            index,
            adjacency,
            routing,
            supply,
            special_links,
            rules,
            diagnostics,
        })
    }
    pub fn load(root: &Path, world: &WorldMap, topology: &Topology) -> Result<Self, String> {
        let file = root.join("map/adjacency_rules.txt");
        let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let rules = parse_adjacency_rules(&String::from_utf8_lossy(&bytes))?;
        Self::from_topology(world.provinces.keys().copied(), topology, rules)
    }
    pub fn province_count(&self) -> usize {
        self.province_ids.len()
    }
    pub fn neighbors(&self, id: u32) -> Option<&[Neighbor]> {
        self.index.get(&id).map(|&i| self.adjacency[i].as_slice())
    }
    pub fn supply_levels(&self, id: u32) -> Option<&[u32]> {
        self.supply.get(&id).map(Vec::as_slice)
    }
    pub fn edge_count(&self, layer: PathLayer) -> usize {
        self.province_ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                self.adjacency[i]
                    .iter()
                    .filter(|e| *id <= e.province && e.supports(layer))
                    .count()
            })
            .sum()
    }
    /// Validate an explicit route using this graph's selected static layer
    /// and the caller's positive travel hours, one duration per edge.
    /// Physical layers include raster contacts, not a movement oracle;
    /// a special-only adjacency is not silently made traversable. Rail
    /// records likewise do not establish that transport is available.
    /// No ownership, access, terrain, speed, supply or combat is inferred.
    pub fn project_movement(
        &self,
        layer: PathLayer,
        route: &[u32],
        travel_hours: &[u64],
        start_hour: u64,
    ) -> Result<MovementProjection, MovementError> {
        let Some(edge_count) = route.len().checked_sub(1) else {
            return Err(MovementError::EmptyRoute);
        };
        if edge_count != travel_hours.len() {
            return Err(MovementError::CostCount {
                expected: edge_count,
                actual: travel_hours.len(),
            });
        }
        for (position, &province) in route.iter().enumerate() {
            if !self.index.contains_key(&province) {
                return Err(MovementError::UnknownProvince { position, province });
            }
        }
        let mut arrival_hours = Vec::with_capacity(route.len());
        let mut clock = start_hour;
        arrival_hours.push(clock);
        for (edge, (pair, &duration)) in route.windows(2).zip(travel_hours.iter()).enumerate() {
            let (from, to) = (pair[0], pair[1]);
            if from == to {
                return Err(MovementError::SelfTransition {
                    edge,
                    province: from,
                });
            }
            let row = &self.adjacency[self.index[&from]];
            if !row
                .binary_search_by_key(&to, |e| e.province)
                .ok()
                .is_some_and(|index| row[index].supports(layer))
            {
                return Err(MovementError::NonAdjacent {
                    edge,
                    from,
                    to,
                    layer,
                });
            }
            if duration == 0 {
                return Err(MovementError::ZeroTravelHours { edge });
            }
            clock = clock
                .checked_add(duration)
                .ok_or(MovementError::ClockOverflow { edge })?;
            arrival_hours.push(clock);
        }
        Ok(MovementProjection {
            layer,
            route: route.to_vec(),
            arrival_hours,
            completed_edges: 0,
            clock: start_hour,
        })
    }

    /// Fewest declared edges with deterministic ascending-ID tie breaks. This
    /// is unweighted connectivity, not a reconstruction of in-game pathfinding.
    pub fn shortest_path(
        &self,
        from: u32,
        to: u32,
        layer: PathLayer,
    ) -> Result<Option<Vec<u32>>, String> {
        let (start, end) = self.endpoints(from, to)?;
        if start == end {
            return Ok(Some(vec![from]));
        }
        let graph = self.routing_layer(layer);
        if graph.components[start] != graph.components[end] {
            return Ok(None);
        }

        // Undirected layer, no caller predicate. Expand whole BFS layers from
        // the smaller frontier. At the first overlap, depth sums equal the
        // shortest route length. The forward frontier is in the original BFS
        // discovery order, so its first overlapping vertex gives the same
        // lexicographically smallest prefix as sorted one-way BFS. Greedily
        // choose the smallest suffix neighbor at decreasing reverse distance.
        let n = self.province_count();
        let mut prev = vec![usize::MAX; n];
        prev[start] = start;
        let mut distance = vec![usize::MAX; n];
        distance[end] = 0;
        let mut forward = vec![start];
        let mut reverse = vec![end];
        let mut next = Vec::new();
        while !forward.is_empty() && !reverse.is_empty() {
            if forward.len() <= reverse.len() {
                for &u in &forward {
                    for arc in graph.arcs(u) {
                        let v = arc.neighbor;
                        if prev[v] == usize::MAX {
                            prev[v] = u;
                            next.push(v);
                        }
                    }
                }
                forward.clear();
                std::mem::swap(&mut forward, &mut next);
            } else {
                for &u in &reverse {
                    for arc in graph.arcs(u) {
                        let v = arc.neighbor;
                        if distance[v] == usize::MAX {
                            distance[v] = distance[u] + 1;
                            next.push(v);
                        }
                    }
                }
                reverse.clear();
                std::mem::swap(&mut reverse, &mut next);
            }
            if let Some(&meet) = forward.iter().find(|&&u| distance[u] != usize::MAX) {
                let mut path = self.reconstruct_prefix(start, meet, &prev);
                let mut u = meet;
                while u != end {
                    let wanted = distance[u] - 1;
                    u = graph
                        .arcs(u)
                        .iter()
                        .find(|arc| distance[arc.neighbor] == wanted)
                        .expect("reverse BFS predecessor exists")
                        .neighbor;
                    path.push(self.province_ids[u]);
                }
                return Ok(Some(path));
            }
        }
        Ok(None)
    }
    /// Find the fewest hops over a subset of the selected layer. The caller
    /// can reject a directed step (current ID, outgoing edge) without mutating
    /// the graph. The predicate should stay consistent throughout one search.
    pub fn shortest_path_where(
        &self,
        from: u32,
        to: u32,
        layer: PathLayer,
        mut allowed: impl FnMut(u32, &Neighbor) -> bool,
    ) -> Result<Option<Vec<u32>>, String> {
        let (start, end) = self.endpoints(from, to)?;
        if start == end {
            return Ok(Some(vec![from]));
        }
        let mut prev = vec![usize::MAX; self.adjacency.len()];
        let mut q = VecDeque::from([start]);
        prev[start] = start;
        let graph = self.routing_layer(layer);
        while let Some(i) = q.pop_front() {
            for arc in graph.arcs(i) {
                let e = &self.adjacency[i][arc.edge];
                let j = arc.neighbor;
                if prev[j] != usize::MAX || !allowed(self.province_ids[i], e) {
                    continue;
                }
                prev[j] = i;
                if j == end {
                    return Ok(Some(self.reconstruct_prefix(start, end, &prev)));
                }
                q.push_back(j);
            }
        }
        Ok(None)
    }
    fn endpoints(&self, from: u32, to: u32) -> Result<(usize, usize), String> {
        let start = *self
            .index
            .get(&from)
            .ok_or_else(|| format!("unknown province {from}"))?;
        let end = *self
            .index
            .get(&to)
            .ok_or_else(|| format!("unknown province {to}"))?;
        Ok((start, end))
    }
    fn routing_layer(&self, layer: PathLayer) -> &RoutingLayer {
        &self.routing[match layer {
            PathLayer::Physical => 0,
            PathLayer::PhysicalExcludingDeclaredImpassable => 1,
            PathLayer::Rail => 2,
        }]
    }
    fn reconstruct_prefix(&self, start: usize, end: usize, prev: &[usize]) -> Vec<u32> {
        let mut path = vec![self.province_ids[end]];
        let mut cursor = end;
        while cursor != start {
            cursor = prev[cursor];
            path.push(self.province_ids[cursor]);
        }
        path.reverse();
        path
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::{Railway, SpecialLink};
    fn topology() -> Topology {
        Topology {
            physical_borders: BTreeMap::from([((1, 2), 8), ((2, 3), 5), ((4, 5), 1)]),
            special_links: vec![
                SpecialLink {
                    from: 2,
                    to: 3,
                    kind: "impassable".into(),
                    through: None,
                    rule: "".into(),
                },
                SpecialLink {
                    from: 3,
                    to: 4,
                    kind: "sea".into(),
                    through: Some(2),
                    rule: "CANAL".into(),
                },
            ],
            railways: vec![
                Railway {
                    level: 3,
                    provinces: vec![1, 2, 3],
                },
                Railway {
                    level: 1,
                    provinces: vec![3, 2],
                },
                Railway {
                    level: 2,
                    provinces: vec![3, 4],
                },
            ],
            supply_nodes: vec![(1, 2), (4, 2)],
            warnings: vec![],
        }
    }
    fn rules() -> BTreeMap<String, AdjacencyRule> {
        parse_adjacency_rules("adjacency_rule={name=CANAL contested={army=no navy=no} friend={army=yes navy=yes} required_provinces={2 3} is_disabled={has_global_flag=canal_blocked}}").unwrap()
    }
    const LAYERS: [PathLayer; 3] = [
        PathLayer::Physical,
        PathLayer::PhysicalExcludingDeclaredImpassable,
        PathLayer::Rail,
    ];

    /// Golden forward BFS matching the pre-index implementation and callback order.
    fn reference_path_where(
        g: &NavigationGraph,
        from: u32,
        to: u32,
        layer: PathLayer,
        mut allowed: impl FnMut(u32, &Neighbor) -> bool,
    ) -> Result<Option<Vec<u32>>, String> {
        let start = *g
            .index
            .get(&from)
            .ok_or_else(|| format!("unknown province {from}"))?;
        let end = *g
            .index
            .get(&to)
            .ok_or_else(|| format!("unknown province {to}"))?;
        if start == end {
            return Ok(Some(vec![from]));
        }
        let mut prev = vec![usize::MAX; g.adjacency.len()];
        let mut q = VecDeque::from([start]);
        prev[start] = start;
        while let Some(i) = q.pop_front() {
            for e in &g.adjacency[i] {
                if !e.supports(layer) {
                    continue;
                }
                let j = g.index[&e.province];
                if prev[j] != usize::MAX || !allowed(g.province_ids[i], e) {
                    continue;
                }
                prev[j] = i;
                if j == end {
                    let mut path = vec![to];
                    let mut cursor = end;
                    while cursor != start {
                        cursor = prev[cursor];
                        path.push(g.province_ids[cursor]);
                    }
                    path.reverse();
                    return Ok(Some(path));
                }
                q.push_back(j);
            }
        }
        Ok(None)
    }

    #[test]
    fn dense_layers_preserve_sorted_arcs_and_record_identity() {
        let g = NavigationGraph::from_topology(1..=6, &topology(), rules()).unwrap();
        for layer in LAYERS {
            let r = g.routing_layer(layer);
            for i in 0..g.province_count() {
                let expected = g.adjacency[i]
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.supports(layer))
                    .map(|(edge, e)| (g.index[&e.province], edge))
                    .collect::<Vec<_>>();
                let actual = r
                    .arcs(i)
                    .iter()
                    .map(|a| (a.neighbor, a.edge))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn shortest_paths_and_directed_callback_order_match_reference() {
        // Cyclic grid with noncontiguous IDs, split components, equal-length
        // alternatives, rail-only edges, and both physical-only modes.
        let ids = (0..=51).map(|i| 10 * i + 7).collect::<Vec<_>>();
        let mut t = Topology {
            physical_borders: BTreeMap::new(),
            special_links: vec![],
            railways: vec![],
            supply_nodes: vec![],
            warnings: vec![],
        };
        for i in 0..50usize {
            let x = i % 5;
            let y = (i % 25) / 5;
            for j in [
                if x < 4 { Some(i + 1) } else { None },
                if y < 4 { Some(i + 5) } else { None },
                if x < 4 && y < 4 && i % 3 == 0 {
                    Some(i + 6)
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            {
                t.physical_borders.insert((ids[i], ids[j]), 1);
                if (i + j) % 7 == 0 {
                    t.special_links.push(SpecialLink {
                        from: ids[i],
                        to: ids[j],
                        kind: "impassable".into(),
                        through: None,
                        rule: "".into(),
                    });
                }
                if (i + j) % 3 != 0 {
                    t.railways.push(Railway {
                        level: 1,
                        provinces: vec![ids[i], ids[j]],
                    });
                }
            }
        }
        t.railways.push(Railway {
            level: 2,
            provinces: vec![ids[2], ids[14], ids[1]],
        });
        let g = NavigationGraph::from_topology(ids.clone(), &t, BTreeMap::new()).unwrap();
        for layer in LAYERS {
            for &from in &ids {
                for &to in &ids {
                    assert_eq!(
                        g.shortest_path(from, to, layer),
                        reference_path_where(&g, from, to, layer, |_, _| true),
                        "{from} -> {to} {layer:?}"
                    );
                    let mut a = Vec::new();
                    let mut b = Vec::new();
                    let expected = reference_path_where(&g, from, to, layer, |src, e| {
                        a.push((src, e.province));
                        (src + 3 * e.province) % 7 != 0
                    });
                    let actual = g.shortest_path_where(from, to, layer, |src, e| {
                        b.push((src, e.province));
                        (src + 3 * e.province) % 7 != 0
                    });
                    assert_eq!(actual, expected);
                    assert_eq!(a, b, "callback trace at {from} -> {to} {layer:?}");
                }
            }
        }
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn original_navigation_parity_and_benchmark() {
        use std::{hint::black_box, path::PathBuf, time::Instant};
        let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let world = WorldMap::load(&root).unwrap();
        let topology = Topology::load(&root, &world).unwrap();
        let timer = Instant::now();
        let g = NavigationGraph::load(&root, &world, &topology).unwrap();
        println!(
            "navigation original: {} provinces, graph load {:?}",
            g.province_count(),
            timer.elapsed()
        );
        let mut seed = 77u64;
        let mut next = |n: usize| -> usize {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) as usize) % n
        };
        for layer in LAYERS {
            let graph = g.routing_layer(layer);
            let mut groups = BTreeMap::<usize, Vec<u32>>::new();
            for (i, &id) in g.province_ids.iter().enumerate() {
                groups.entry(graph.components[i]).or_default().push(id);
            }
            let connected = groups.values().max_by_key(|members| members.len()).unwrap();
            let mut pairs = Vec::new();
            for _ in 0..512 {
                pairs.push((
                    connected[next(connected.len())],
                    connected[next(connected.len())],
                ));
            }
            for _ in 0..128 {
                pairs.push((
                    g.province_ids[next(g.province_count())],
                    g.province_ids[next(g.province_count())],
                ));
            }
            let filter =
                |src: u32, e: &Neighbor| src.wrapping_add(e.province.wrapping_mul(3)) % 11 != 0;
            for &(u, v) in &pairs {
                assert_eq!(
                    g.shortest_path(u, v, layer),
                    reference_path_where(&g, u, v, layer, |_, _| true),
                    "{layer:?}, {u}->{v}"
                );
                assert_eq!(
                    g.shortest_path_where(u, v, layer, filter),
                    reference_path_where(&g, u, v, layer, filter),
                    "filtered {layer:?}, {u}->{v}"
                );
            }
            let (mut baseline, mut optimized, mut baseline_filter, mut optimized_filter) =
                (vec![], vec![], vec![], vec![]);
            for _ in 0..3 {
                let timer = Instant::now();
                for &(u, v) in &pairs {
                    black_box(
                        reference_path_where(&g, black_box(u), black_box(v), layer, |_, _| true)
                            .unwrap(),
                    );
                }
                baseline.push(timer.elapsed());
                let timer = Instant::now();
                for &(u, v) in &pairs {
                    black_box(g.shortest_path(black_box(u), black_box(v), layer).unwrap());
                }
                optimized.push(timer.elapsed());
                let timer = Instant::now();
                for &(u, v) in &pairs {
                    black_box(
                        reference_path_where(&g, black_box(u), black_box(v), layer, filter)
                            .unwrap(),
                    );
                }
                baseline_filter.push(timer.elapsed());
                let timer = Instant::now();
                for &(u, v) in &pairs {
                    black_box(
                        g.shortest_path_where(black_box(u), black_box(v), layer, filter)
                            .unwrap(),
                    );
                }
                optimized_filter.push(timer.elapsed());
            }
            for v in [
                &mut baseline,
                &mut optimized,
                &mut baseline_filter,
                &mut optimized_filter,
            ] {
                v.sort();
            }
            println!(
                "{layer:?}: {} connected vertices; {} pairs; unfiltered {:?} -> {:?}; filtered {:?} -> {:?}",
                connected.len(),
                pairs.len(),
                baseline[1],
                optimized[1],
                baseline_filter[1],
                optimized_filter[1]
            );
        }
    }

    #[test]
    fn filtered_routes_respect_direction_ties_and_layer() {
        let mut t = topology();
        t.physical_borders.insert((4, 1), 1);
        t.physical_borders.insert((4, 3), 1);
        let g = NavigationGraph::from_topology((1..=6).rev(), &t, rules()).unwrap();
        let physical = PathLayer::Physical;
        let filter = |src: u32, edge: &Neighbor| (src, edge.province) != (2, 3);
        assert_eq!(
            g.shortest_path(1, 3, physical).unwrap(),
            Some(vec![1, 2, 3])
        );
        assert_eq!(
            g.shortest_path_where(1, 3, physical, filter).unwrap(),
            Some(vec![1, 4, 3])
        );
        assert_eq!(
            g.shortest_path_where(3, 1, physical, filter).unwrap(),
            Some(vec![3, 2, 1])
        );
        assert_eq!(
            g.shortest_path_where(1, 3, PathLayer::Rail, filter)
                .unwrap(),
            None
        );
        assert_eq!(
            g.shortest_path_where(6, 6, physical, |_, _| panic!())
                .unwrap(),
            Some(vec![6])
        );
        assert!(g.shortest_path(99, 99, physical).is_err());
    }
    #[test]
    fn rejects_conflicting_undirected_border_lengths() {
        let mut t = topology();
        t.physical_borders.insert((2, 1), 42);
        let err = NavigationGraph::from_topology(1..=6, &t, rules()).unwrap_err();
        assert_eq!(err, "duplicate physical border 1-2");
    }
    #[test]
    fn separates_physical_rail_and_special_paths() {
        let t = topology();
        let g = NavigationGraph::from_topology(1..=6, &t, rules()).unwrap();
        assert_eq!(g.province_count(), 6);
        assert_eq!(
            g.shortest_path(1, 3, PathLayer::Physical).unwrap(),
            Some(vec![1, 2, 3])
        );
        assert_eq!(
            g.shortest_path(1, 3, PathLayer::PhysicalExcludingDeclaredImpassable)
                .unwrap(),
            None
        );
        assert_eq!(g.shortest_path(1, 4, PathLayer::Physical).unwrap(), None);
        assert_eq!(
            g.shortest_path(1, 4, PathLayer::Rail).unwrap(),
            Some(vec![1, 2, 3, 4])
        );
        assert_eq!(
            g.shortest_path(6, 6, PathLayer::Rail).unwrap(),
            Some(vec![6])
        );
        assert!(g.shortest_path(7, 6, PathLayer::Rail).is_err());
    }
    #[test]
    fn preserves_records_permissions_and_supply() {
        let t = topology();
        let g = NavigationGraph::from_topology(1..=6, &t, rules()).unwrap();
        let e = g
            .neighbors(2)
            .unwrap()
            .iter()
            .find(|e| e.province == 3)
            .unwrap();
        assert_eq!(e.physical_border_pixels, Some(5));
        assert!(e.declared_impassable);
        assert_eq!(
            e.rail_segments,
            vec![
                RailSegment {
                    record_index: 0,
                    level: 3
                },
                RailSegment {
                    record_index: 1,
                    level: 1
                }
            ]
        );
        assert_eq!(e.special_indices, vec![0]);
        assert_eq!(g.supply_levels(2).unwrap(), &[1, 4]);
        assert_eq!(
            g.rules["CANAL"].declared_permission("friend", "army"),
            Some(true)
        );
        assert_eq!(g.rules["CANAL"].declared_permission("enemy", "army"), None);
        assert_eq!(g.rules["CANAL"].required_provinces, vec![2, 3]);
        assert!(g.diagnostics.is_empty());
    }
    #[test]
    fn rejects_unknown_vertex_and_duplicate_rules() {
        let mut t = topology();
        t.railways.push(Railway {
            level: 2,
            provinces: vec![1, 999],
        });
        assert!(NavigationGraph::from_topology(1..=6, &t, rules()).is_err());
        assert!(parse_adjacency_rules("adjacency_rule={name=X} adjacency_rule={name=X}").is_err());
    }
}
