//! Indexed static queries over original railroad, supply-node, and state-history
//! declarations and a caller-supplied capacity ledger. These are not runtime
//! pathfinding, inferred game flow, or supply forecasts.
use crate::{
    WorldMap,
    history::Snapshot,
    navigation::{NavigationGraph, RailSegment},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRailStatus {
    /// Province control, war/access, capture cooldown, damage, train stock,
    /// supply currently available, and non-rail supply links were not evaluated.
    NotEvaluated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvinceLogisticsFacts<'a> {
    pub province: u32,
    pub state: Option<u32>,
    /// State history's explicit owner, not the province controller.
    pub declared_state_owner: Option<&'a str>,
    /// Every declared supply-node level for this province in source order.
    /// Empty means no declaration in this source, not no in-game supply.
    pub declared_supply_levels: &'a [u32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailStep {
    pub from: u32,
    pub to: u32,
    pub max_declared_level: u32,
    /// All original records for this undirected pair, including disagreements.
    pub declarations: Vec<RailSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredRailRoute {
    pub provinces: Vec<u32>,
    pub steps: Vec<RailStep>,
    /// Minimum over the largest explicit level per step. No steps => no limit
    /// from a declared rail segment. This field is a level, never a capacity.
    pub bottleneck_declared_level: Option<u32>,
    pub runtime_status: RuntimeRailStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownProvince(pub u32);
impl std::fmt::Display for UnknownProvince {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown province {}", self.0)
    }
}
impl std::error::Error for UnknownProvince {}

/// Errors while validating observed capacity or caller-selected rail routes.
/// Capacity inputs are nonnegative integer units (u64), not rail levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupplyError {
    RouteTooShort,
    UnknownProvince(u32),
    SelfEdge { province: u32 },
    NonRailEdge { from: u32, to: u32 },
    DuplicateBudget { from: u32, to: u32 },
    RepeatedProvince(u32),
    MissingBudget { from: u32, to: u32 },
}

/// One allocation across an existing declared rail step. Declared rail level
/// is provenance only; it never defines or adjusts the observed budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupplyStepAllocation {
    pub from: u32,
    pub to: u32,
    pub max_declared_level: u32,
    pub capacity_before: u64,
    pub capacity_after: u64,
}

/// Result of reserving explicit capacity in caller submission order.
/// "Delivered" is the allocated flow quantity, not an actual timed delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShipmentAllocation {
    pub route: Vec<u32>,
    pub requested: u64,
    pub delivered: u64,
    pub shortfall: u64,
    /// The minimum observed *remaining* capacity before this reservation.
    pub bottleneck_observed_capacity: u64,
    pub steps: Vec<SupplyStepAllocation>,
}

/// Validation failures for the bounded, explicit timed shipment projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimedSupplyError {
    Supply(SupplyError),
    CostCount { expected: usize, actual: usize },
    ZeroTravelHours { edge: usize },
    ClockOverflow { edge: usize },
    ZeroBudget,
    BackwardTime { current: u64, requested: u64 },
}

impl From<SupplyError> for TimedSupplyError {
    fn from(value: SupplyError) -> Self {
        Self::Supply(value)
    }
}

/// One completed caller-planned hop. The same allocated quantity traverses
/// each edge; intermediate receipts must not be summed as delivered cargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedShipmentArrival {
    pub edge: usize,
    pub from: u32,
    pub to: u32,
    pub depart_hour: u64,
    pub arrive_hour: u64,
    pub allocated_quantity: u64,
    pub destination: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedShipmentBatch {
    pub receipts: Vec<TimedShipmentArrival>,
    pub clock: u64,
    /// False when the arrival budget was exhausted while due work remains.
    pub reached_horizon: bool,
    pub complete: bool,
    /// Cumulative destination-only projected quantity, zero until final arrival.
    pub delivered_quantity: u64,
}

/// One independently clocked reservation. Its capacity was irrevocably
/// consumed at dispatch in caller order and is never reclaimed by advancing
/// or dropping this object. The private schedule contains only caller-supplied
/// durations and checked absolute arrival hours, not game timing or routing.
/// There is no modeled stockpile, actual demand or automatic replenishment.
#[derive(Debug, PartialEq, Eq)]
pub struct TimedShipment {
    allocation: ShipmentAllocation,
    /// First entry is dispatch hour, subsequent entries are arrivals.
    arrival_hours: Vec<u64>,
    completed_edges: usize,
    clock: u64,
}

impl TimedShipment {
    /// Original reservation receipt. allocation.delivered is the amount
    /// booked, not the in-transit or destination-delivered quantity.
    pub fn allocation(&self) -> &ShipmentAllocation {
        &self.allocation
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// No cargo (zero allocation) means no pending route and no arrivals.
    pub fn complete(&self) -> bool {
        self.allocation.delivered == 0 || self.completed_edges == self.allocation.steps.len()
    }

    pub fn planned_delivery_hour(&self) -> Option<u64> {
        (self.allocation.delivered != 0).then(|| {
            *self
                .arrival_hours
                .last()
                .expect("validated schedule is nonempty")
        })
    }

    /// Last fully arrived province of allocated cargo. No interpolated
    /// position is inferred between arrivals; zero cargo has no location.
    pub fn last_arrived_province(&self) -> Option<u32> {
        (self.allocation.delivered != 0).then(|| self.allocation.route[self.completed_edges])
    }

    pub fn delivered_quantity(&self) -> u64 {
        if self.complete() {
            self.allocation.delivered
        } else {
            0
        }
    }

    pub fn next_arrival(&self) -> Option<TimedShipmentArrival> {
        if self.complete() {
            return None;
        }
        Some(self.arrival_at(self.completed_edges))
    }

    fn arrival_at(&self, edge: usize) -> TimedShipmentArrival {
        let step = &self.allocation.steps[edge];
        TimedShipmentArrival {
            edge,
            from: step.from,
            to: step.to,
            depart_hour: self.arrival_hours[edge],
            arrive_hour: self.arrival_hours[edge + 1],
            allocated_quantity: self.allocation.delivered,
            destination: edge + 1 == self.allocation.steps.len(),
        }
    }

    /// Advance through an inclusive horizon, bounded by max_arrivals.
    /// Stop at the last processed arrival if other due receipts remain;
    /// resume at the same horizon to finish without replay. Otherwise the
    /// clock moves to the requested horizon, even after final delivery.
    /// Invalid time/budget does not change the pending state or ledger.
    pub fn advance_budgeted(
        &mut self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<TimedShipmentBatch, TimedSupplyError> {
        let (completed_edges, batch) = self.plan_advance(horizon, max_arrivals)?;
        self.completed_edges = completed_edges;
        self.clock = batch.clock;
        Ok(batch)
    }

    /// Prepare only the bounded receipts and resulting cursor; static route
    /// and arrival schedule remain borrowed and are never copied.
    fn plan_advance(
        &self,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<(usize, TimedShipmentBatch), TimedSupplyError> {
        if max_arrivals == 0 {
            return Err(TimedSupplyError::ZeroBudget);
        }
        if horizon < self.clock {
            return Err(TimedSupplyError::BackwardTime {
                current: self.clock,
                requested: horizon,
            });
        }
        let mut receipts = Vec::new();
        let mut edge = self.completed_edges;
        let mut clock = self.clock;
        while self.allocation.delivered != 0 && edge < self.allocation.steps.len() {
            let receipt = self.arrival_at(edge);
            if receipt.arrive_hour > horizon {
                break;
            }
            if receipts.len() == max_arrivals {
                return Ok((
                    edge,
                    TimedShipmentBatch {
                        receipts,
                        clock,
                        reached_horizon: false,
                        complete: false,
                        delivered_quantity: 0,
                    },
                ));
            }
            clock = receipt.arrive_hour;
            receipts.push(receipt);
            edge += 1;
        }
        let complete = self.allocation.delivered == 0 || edge == self.allocation.steps.len();
        Ok((
            edge,
            TimedShipmentBatch {
                receipts,
                clock: horizon,
                reached_horizon: true,
                complete,
                delivered_quantity: if complete {
                    self.allocation.delivered
                } else {
                    0
                },
            },
        ))
    }
}

/// An explicit, undirected shared-budget ledger borrowed from one static
/// LogisticsIndex. Missing budgets are unknown; no defaults, replenishment,
/// throughput/timing, dynamic rail status, trains, modifiers or in-game
/// delivery is inferred. Reverse traversal shares the same supplied budget.
#[derive(Debug)]
pub struct SupplyCapacityLedger<'a> {
    index: &'a LogisticsIndex,
    residual: BTreeMap<(u32, u32), u64>,
}

fn undirected_pair(from: u32, to: u32) -> (u32, u32) {
    (from.min(to), from.max(to))
}

impl SupplyCapacityLedger<'_> {
    /// Canonical ascending-ID pair keys for all explicitly observed budgets.
    pub fn observed_residuals(&self) -> &BTreeMap<(u32, u32), u64> {
        &self.residual
    }

    /// A declared rail edge without supplied capacity returns None, not zero.
    pub fn residual_capacity(&self, from: u32, to: u32) -> Result<Option<u64>, SupplyError> {
        self.index.validate_supply_edge(from, to)?;
        Ok(self.residual.get(&undirected_pair(from, to)).copied())
    }

    /// Reserve one caller-selected shipment at dispatch using explicit,
    /// positive per-edge travel hours. Schedule validation happens first
    /// (including overflow on the final edge), then the existing atomic
    /// capacity allocation validates the simple route and debits it once.
    /// No further changes to this ledger occur during shipment advancement.
    /// Reservation priority is caller submission order, not a global clock.
    pub fn dispatch_timed_shipment(
        &mut self,
        route: &[u32],
        requested: u64,
        travel_hours: &[u64],
        dispatch_hour: u64,
    ) -> Result<TimedShipment, TimedSupplyError> {
        let shipment =
            self.prepare_timed_shipment(route, requested, travel_hours, dispatch_hour)?;
        self.commit_allocation(shipment.allocation());
        Ok(shipment)
    }

    fn prepare_timed_shipment(
        &self,
        route: &[u32],
        requested: u64,
        travel_hours: &[u64],
        dispatch_hour: u64,
    ) -> Result<TimedShipment, TimedSupplyError> {
        if route.len() < 2 {
            return Err(SupplyError::RouteTooShort.into());
        }
        let expected = route.len() - 1;
        if travel_hours.len() != expected {
            return Err(TimedSupplyError::CostCount {
                expected,
                actual: travel_hours.len(),
            });
        }
        let mut arrival_hours = Vec::with_capacity(route.len());
        let mut clock = dispatch_hour;
        arrival_hours.push(clock);
        for (edge, &hours) in travel_hours.iter().enumerate() {
            if hours == 0 {
                return Err(TimedSupplyError::ZeroTravelHours { edge });
            }
            clock = clock
                .checked_add(hours)
                .ok_or(TimedSupplyError::ClockOverflow { edge })?;
            arrival_hours.push(clock);
        }
        // All time errors are now ruled out. Prepare the route without
        // debiting; callers commit the validated touched edges.
        let allocation = self.prepare_allocation(route, requested)?;
        Ok(TimedShipment {
            allocation,
            arrival_hours,
            completed_edges: 0,
            clock: dispatch_hour,
        })
    }

    /// Validate the entire route and all budgets before debiting any edge.
    /// A simple route avoids ambiguous multiple consumption on the same rail;
    /// no zero-edge shipment can infer local supply. The allocated quantity
    /// is min(requested, bottleneck residual) and is deducted identically
    /// from each edge. All arithmetic is bounded subtraction, even at
    /// u64::MAX. An invalid request leaves every observation unchanged.
    pub fn allocate_shipment(
        &mut self,
        route: &[u32],
        requested: u64,
    ) -> Result<ShipmentAllocation, SupplyError> {
        let allocation = self.prepare_allocation(route, requested)?;
        self.commit_allocation(&allocation);
        Ok(allocation)
    }

    fn prepare_allocation(
        &self,
        route: &[u32],
        requested: u64,
    ) -> Result<ShipmentAllocation, SupplyError> {
        if route.len() < 2 {
            return Err(SupplyError::RouteTooShort);
        }
        let mut visited = BTreeSet::from([route[0]]);
        let mut steps = Vec::with_capacity(route.len() - 1);
        let mut bottleneck = u64::MAX;
        for pair in route.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let edge = self.index.validate_supply_edge(from, to)?;
            if !visited.insert(to) {
                return Err(SupplyError::RepeatedProvince(to));
            }
            let capacity = self
                .residual
                .get(&undirected_pair(from, to))
                .copied()
                .ok_or(SupplyError::MissingBudget { from, to })?;
            bottleneck = bottleneck.min(capacity);
            steps.push(SupplyStepAllocation {
                from,
                to,
                max_declared_level: edge.max_level,
                capacity_before: capacity,
                capacity_after: capacity,
            });
        }
        let delivered = requested.min(bottleneck);
        // Compute bounded post-reservation values after all validation.
        // Every debit is bounded by the already-computed minimum residual.
        for step in &mut steps {
            step.capacity_after = step.capacity_before - delivered;
        }
        Ok(ShipmentAllocation {
            route: route.to_vec(),
            requested,
            delivered,
            shortfall: requested - delivered,
            bottleneck_observed_capacity: bottleneck,
            steps,
        })
    }
    /// Only called immediately with a plan prepared against this same ledger.
    /// Route uniqueness ensures every affected pair is committed exactly once.
    fn commit_allocation(&mut self, allocation: &ShipmentAllocation) {
        for step in &allocation.steps {
            let residual = self
                .residual
                .get_mut(&undirected_pair(step.from, step.to))
                .expect("all route budgets were validated");
            debug_assert_eq!(*residual, step.capacity_before);
            *residual = step.capacity_after;
        }
    }
}

#[derive(Debug)]
struct Edge {
    neighbor: usize,
    max_level: u32,
    declarations: Vec<RailSegment>,
}

/// Maximum spanning forest over declared rail levels. The least edge level
/// on any maximum spanning tree path is the best possible bottleneck in the
/// corresponding undirected graph. Binary lifting answers that level in
/// O(log V); the original adjacency is still used to choose the shortest
/// route and preserve ascending-ID ties and all declaration records.
#[derive(Debug)]
struct BottleneckForest {
    depth: Vec<usize>,
    ancestors: Vec<Vec<usize>>,
    minima: Vec<Vec<u32>>,
}

fn find_root(parents: &mut [usize], mut u: usize) -> usize {
    while parents[u] != u {
        parents[u] = parents[parents[u]];
        u = parents[u];
    }
    u
}

impl BottleneckForest {
    fn build(rails: &[Vec<Edge>]) -> Self {
        let n = rails.len();
        let mut weighted_edges = Vec::new();
        for (u, row) in rails.iter().enumerate() {
            for edge in row {
                if u < edge.neighbor {
                    weighted_edges.push((edge.max_level, u, edge.neighbor));
                }
            }
        }
        weighted_edges.sort_unstable_by(|a, b| b.cmp(a));
        let mut parents = (0..n).collect::<Vec<_>>();
        let mut sizes = vec![1usize; n];
        let mut tree = vec![Vec::new(); n];
        for (level, u, v) in weighted_edges {
            let (mut a, mut b) = (find_root(&mut parents, u), find_root(&mut parents, v));
            if a == b {
                continue;
            }
            if sizes[a] < sizes[b] {
                std::mem::swap(&mut a, &mut b);
            }
            parents[b] = a;
            sizes[a] += sizes[b];
            tree[u].push((v, level));
            tree[v].push((u, level));
        }
        let levels = n.max(1).ilog2() as usize + 1;
        let mut ancestors = vec![vec![0; n]; levels];
        let mut minima = vec![vec![u32::MAX; n]; levels];
        let mut depth = vec![usize::MAX; n];
        let mut stack = Vec::new();
        for root in 0..n {
            if depth[root] != usize::MAX {
                continue;
            }
            ancestors[0][root] = root;
            depth[root] = 0;
            stack.push(root);
            while let Some(u) = stack.pop() {
                for &(v, level) in &tree[u] {
                    if depth[v] != usize::MAX {
                        continue;
                    }
                    depth[v] = depth[u] + 1;
                    ancestors[0][v] = u;
                    minima[0][v] = level;
                    stack.push(v);
                }
            }
        }
        for i in 1..levels {
            for u in 0..n {
                let mid = ancestors[i - 1][u];
                ancestors[i][u] = ancestors[i - 1][mid];
                minima[i][u] = minima[i - 1][u].min(minima[i - 1][mid]);
            }
        }
        Self {
            depth,
            ancestors,
            minima,
        }
    }

    /// Endpoints must be in the same connected component.
    fn level(&self, mut u: usize, mut v: usize) -> u32 {
        if self.depth[u] < self.depth[v] {
            std::mem::swap(&mut u, &mut v);
        }
        let difference = self.depth[u] - self.depth[v];
        let mut result = u32::MAX;
        for i in 0..self.ancestors.len() {
            if difference & (1 << i) != 0 {
                result = result.min(self.minima[i][u]);
                u = self.ancestors[i][u];
            }
        }
        if u == v {
            return result;
        }
        for i in (0..self.ancestors.len()).rev() {
            if self.ancestors[i][u] != self.ancestors[i][v] {
                result = result.min(self.minima[i][u]).min(self.minima[i][v]);
                u = self.ancestors[i][u];
                v = self.ancestors[i][v];
            }
        }
        result.min(self.minima[0][u]).min(self.minima[0][v])
    }
}

/// Precomputed rail-only adjacency, connected components, and hubs.
#[derive(Debug)]
pub struct LogisticsIndex {
    ids: Vec<u32>,
    by_id: HashMap<u32, usize>,
    states: Vec<Option<u32>>,
    state_owners: BTreeMap<u32, String>,
    supply_levels: Vec<Vec<u32>>,
    rails: Vec<Vec<Edge>>,
    component: Vec<usize>,
    bottlenecks: BottleneckForest,
    hubs_by_component: Vec<Vec<u32>>,
    rail_edge_count: usize,
    supply_node_count: usize,
}

impl LogisticsIndex {
    pub fn from_original(
        world: &WorldMap,
        navigation: &NavigationGraph,
        history: &Snapshot,
    ) -> Result<Self, String> {
        Self::build(
            world.provinces.keys().copied().collect(),
            &world.province_to_state,
            navigation,
            history,
        )
    }

    fn build(
        mut ids: Vec<u32>,
        province_states: &HashMap<u32, u32>,
        navigation: &NavigationGraph,
        history: &Snapshot,
    ) -> Result<Self, String> {
        ids.sort_unstable();
        if ids.len() != navigation.province_count() || ids.windows(2).any(|p| p[0] == p[1]) {
            return Err("world and navigation province IDs do not agree".into());
        }
        let by_id: HashMap<_, _> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let state_owners = history
            .states
            .iter()
            .filter_map(|(&id, state)| state.owner.as_ref().map(|owner| (id, owner.clone())))
            .collect();
        let states = ids
            .iter()
            .map(|id| province_states.get(id).copied())
            .collect();
        let mut rails = Vec::with_capacity(ids.len());
        let mut supply_levels = Vec::with_capacity(ids.len());
        let mut rail_edge_count = 0;
        let mut supply_node_count = 0;
        for (i, &id) in ids.iter().enumerate() {
            let neighbors = navigation
                .neighbors(id)
                .ok_or_else(|| format!("province {id} absent from navigation"))?;
            let mut province_rails = Vec::new();
            for entry in neighbors {
                let Some(max_level) = entry.rail_segments.iter().map(|s| s.level).max() else {
                    continue;
                };
                let &neighbor = by_id
                    .get(&entry.province)
                    .ok_or_else(|| format!("rail endpoint {} absent from world", entry.province))?;
                rail_edge_count += usize::from(i <= neighbor);
                province_rails.push(Edge {
                    neighbor,
                    max_level,
                    declarations: entry.rail_segments.clone(),
                });
            }
            province_rails.sort_unstable_by_key(|edge| edge.neighbor);
            rails.push(province_rails);
            let levels = navigation.supply_levels(id).unwrap_or_default();
            supply_levels.push(levels.to_vec());
            supply_node_count += usize::from(!levels.is_empty());
        }

        let mut component = vec![usize::MAX; ids.len()];
        let mut hubs_by_component = Vec::new();
        let mut queue = VecDeque::new();
        for start in 0..ids.len() {
            if component[start] != usize::MAX {
                continue;
            }
            let mut hubs = Vec::new();
            let component_id = hubs_by_component.len();
            queue.push_back(start);
            component[start] = component_id;
            while let Some(u) = queue.pop_front() {
                if !supply_levels[u].is_empty() {
                    hubs.push(ids[u]);
                }
                for edge in &rails[u] {
                    if component[edge.neighbor] == usize::MAX {
                        component[edge.neighbor] = component_id;
                        queue.push_back(edge.neighbor);
                    }
                }
            }
            hubs.sort_unstable();
            hubs.shrink_to_fit();
            hubs_by_component.push(hubs);
        }
        let bottlenecks = BottleneckForest::build(&rails);
        Ok(Self {
            ids,
            by_id,
            states,
            state_owners,
            supply_levels,
            rails,
            component,
            bottlenecks,
            hubs_by_component,
            rail_edge_count,
            supply_node_count,
        })
    }

    pub fn province_count(&self) -> usize {
        self.ids.len()
    }
    /// Unique undirected province pairs with at least one declared rail record.
    pub fn rail_edge_count(&self) -> usize {
        self.rail_edge_count
    }
    /// Distinct provinces with a node declaration (not number of records).
    pub fn supply_node_count(&self) -> usize {
        self.supply_node_count
    }
    pub fn province_facts(
        &self,
        province: u32,
    ) -> Result<ProvinceLogisticsFacts<'_>, UnknownProvince> {
        let i = self.index(province)?;
        Ok(ProvinceLogisticsFacts {
            province,
            state: self.states[i],
            declared_state_owner: self.states[i]
                .and_then(|state| self.state_owners.get(&state))
                .map(String::as_str),
            declared_supply_levels: &self.supply_levels[i],
        })
    }

    /// Indexed, ascending list of supply-node provinces in the same declared
    /// rail component. Includes the source if declared, even if it is isolated.
    pub fn reachable_supply_nodes(&self, from: u32) -> Result<&[u32], UnknownProvince> {
        Ok(&self.hubs_by_component[self.component[self.index(from)?]])
    }

    /// All original segment declarations for the pair; no rail step => None.
    pub fn rail_declarations(
        &self,
        from: u32,
        to: u32,
    ) -> Result<Option<&[RailSegment]>, UnknownProvince> {
        let (start, end) = (self.index(from)?, self.index(to)?);
        Ok(self.edge(start, end).map(|e| e.declarations.as_slice()))
    }

    /// Create a caller-observed capacity ledger on explicit declared rail
    /// pairs. Zero is a valid observed capacity; missing edges retain unknown
    /// capacity. Duplicate observations, even reverse-direction duplicates,
    /// are rejected rather than summed or overridden.
    pub fn project_supply_capacity(
        &self,
        budgets: &[(u32, u32, u64)],
    ) -> Result<SupplyCapacityLedger<'_>, SupplyError> {
        let mut residual = BTreeMap::new();
        for &(from, to, capacity) in budgets {
            self.validate_supply_edge(from, to)?;
            let pair = undirected_pair(from, to);
            if residual.insert(pair, capacity).is_some() {
                return Err(SupplyError::DuplicateBudget {
                    from: pair.0,
                    to: pair.1,
                });
            }
        }
        Ok(SupplyCapacityLedger {
            index: self,
            residual,
        })
    }

    fn validate_supply_edge(&self, from: u32, to: u32) -> Result<&Edge, SupplyError> {
        let start = self
            .index(from)
            .map_err(|_| SupplyError::UnknownProvince(from))?;
        let end = self
            .index(to)
            .map_err(|_| SupplyError::UnknownProvince(to))?;
        if start == end {
            return Err(SupplyError::SelfEdge { province: from });
        }
        self.edge(start, end)
            .ok_or(SupplyError::NonRailEdge { from, to })
    }

    /// Widest declared rail route; prefer fewest steps at the winning level,
    /// then ascending province-ID order. For parallel declarations, considers
    /// the best explicit alternative (does not resolve in-game precedence).
    /// Disconnected => Ok(None); same province => zero-step route.
    pub fn widest_route(
        &self,
        from: u32,
        to: u32,
    ) -> Result<Option<DeclaredRailRoute>, UnknownProvince> {
        let (start, end) = (self.index(from)?, self.index(to)?);
        if start == end {
            return Ok(Some(DeclaredRailRoute {
                provinces: vec![from],
                steps: Vec::new(),
                bottleneck_declared_level: None,
                runtime_status: RuntimeRailStatus::NotEvaluated,
            }));
        }
        let Some(level) = self.bottleneck_level(start, end) else {
            return Ok(None);
        };
        // At the winning level, ordinary BFS finds the shortest winning route.
        let mut prev = vec![usize::MAX; self.ids.len()];
        let mut queue = VecDeque::from([start]);
        prev[start] = start;
        while let Some(u) = queue.pop_front() {
            if u == end {
                break;
            }
            for edge in &self.rails[u] {
                if edge.max_level >= level && prev[edge.neighbor] == usize::MAX {
                    prev[edge.neighbor] = u;
                    queue.push_back(edge.neighbor);
                }
            }
        }
        let mut provinces = vec![to];
        let mut steps = Vec::new();
        let mut u = end;
        while u != start {
            let parent = prev[u];
            let edge = self
                .edge(parent, u)
                .expect("BFS predecessor is a rail edge");
            steps.push(RailStep {
                from: self.ids[parent],
                to: self.ids[u],
                declarations: edge.declarations.clone(),
                max_declared_level: edge.max_level,
            });
            provinces.push(self.ids[parent]);
            u = parent;
        }
        provinces.reverse();
        steps.reverse();
        Ok(Some(DeclaredRailRoute {
            provinces,
            steps,
            bottleneck_declared_level: Some(level),
            runtime_status: RuntimeRailStatus::NotEvaluated,
        }))
    }

    fn bottleneck_level(&self, start: usize, end: usize) -> Option<u32> {
        if self.component[start] != self.component[end] {
            return None;
        }
        Some(self.bottlenecks.level(start, end))
    }

    fn index(&self, id: u32) -> Result<usize, UnknownProvince> {
        self.by_id.get(&id).copied().ok_or(UnknownProvince(id))
    }

    fn edge(&self, from: usize, to: usize) -> Option<&Edge> {
        let row = &self.rails[from];
        row.binary_search_by_key(&to, |edge| edge.neighbor)
            .ok()
            .map(|index| &row[index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::{Date, read_state_snapshot},
        topology::{Railway, Topology},
    };
    use std::collections::{BTreeSet, BinaryHeap};

    fn sample() -> LogisticsIndex {
        let ids = (1..=12).collect::<Vec<_>>();
        let declarations = [
            (5, vec![1, 2, 3, 4]),
            (4, vec![1, 4, 5]),
            (1, vec![1, 5]),
            (2, vec![1, 4]),
            (3, vec![8, 9, 10]),
            (3, vec![8, 11, 10]),
            (0, vec![8, 12]),
        ];
        let topology = Topology {
            physical_borders: BTreeMap::from([((5, 6), 20)]),
            special_links: Vec::new(),
            railways: declarations
                .into_iter()
                .map(|(level, provinces)| Railway { level, provinces })
                .collect(),
            supply_nodes: vec![(1, 5), (2, 5), (5, 1), (3, 6)],
            warnings: Vec::new(),
        };
        let nav = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
        let snapshot=Snapshot {
            states: BTreeMap::from([
                (9, read_state_snapshot("state={id=9 history={owner=OLD 1936.1.1={owner=NEW} if={limit={x=yes} owner=NOT}}}", Date(1936,1,1)).unwrap())
            ]),
            country_tags: BTreeSet::from(["NEW".to_string()]),
            unknown_owners: BTreeSet::new(),
            deferred_commands: 1,
        };
        LogisticsIndex::build(
            ids,
            &HashMap::from([(1, 9), (5, 9), (8, 7)]),
            &nav,
            &snapshot,
        )
        .unwrap()
    }

    /// Independent previous widest-level algorithm. Heap labels are recomputed
    /// per query; equality against this and the independent BFS route is checked.
    fn reference_level(index: &LogisticsIndex, start: usize, end: usize) -> Option<u32> {
        if index.component[start] != index.component[end] {
            return None;
        }
        let mut best = vec![None; index.ids.len()];
        let mut queue = BinaryHeap::from([(u32::MAX, start)]);
        best[start] = Some(u32::MAX);
        while let Some((level, u)) = queue.pop() {
            if best[u] != Some(level) {
                continue;
            }
            if u == end {
                return Some(level);
            }
            for edge in &index.rails[u] {
                let next_level = level.min(edge.max_level);
                if best[edge.neighbor].is_none_or(|old| next_level > old) {
                    best[edge.neighbor] = Some(next_level);
                    queue.push((next_level, edge.neighbor));
                }
            }
        }
        None
    }

    #[test]
    fn indexed_level_matches_heap_reference_for_all_pairs() {
        let index = sample();
        for i in 0..index.ids.len() {
            for j in 0..index.ids.len() {
                assert_eq!(
                    index.bottleneck_level(i, j),
                    reference_level(&index, i, j),
                    "{i} -> {j}"
                );
            }
        }
    }

    #[test]
    fn indexed_level_handles_extreme_weights_and_sparse_identifiers() {
        let ids = vec![0, 100, 301, 455, 998, u32::MAX];
        let topology = Topology {
            physical_borders: BTreeMap::new(),
            special_links: Vec::new(),
            railways: vec![
                Railway {
                    level: u32::MAX,
                    provinces: vec![0, 100, 301],
                },
                Railway {
                    level: 0,
                    provinces: vec![301, 455],
                },
                Railway {
                    level: 2,
                    provinces: vec![100, 998, 455],
                },
                Railway {
                    level: 99,
                    provinces: vec![301, 301],
                },
            ],
            supply_nodes: Vec::new(),
            warnings: Vec::new(),
        };
        let nav = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
        let snapshot = Snapshot {
            states: BTreeMap::new(),
            country_tags: BTreeSet::new(),
            unknown_owners: BTreeSet::new(),
            deferred_commands: 0,
        };
        let index = LogisticsIndex::build(ids, &HashMap::new(), &nav, &snapshot).unwrap();
        for i in 0..index.ids.len() {
            for j in 0..index.ids.len() {
                assert_eq!(
                    index.bottleneck_level(i, j),
                    reference_level(&index, i, j),
                    "{i} -> {j}"
                );
            }
        }
    }

    /// Independent two-phase implementation used before the forest index.
    fn reference_route(
        index: &LogisticsIndex,
        start: usize,
        end: usize,
    ) -> Option<DeclaredRailRoute> {
        if start == end {
            return Some(DeclaredRailRoute {
                provinces: vec![index.ids[start]],
                steps: vec![],
                bottleneck_declared_level: None,
                runtime_status: RuntimeRailStatus::NotEvaluated,
            });
        }
        let level = reference_level(index, start, end)?;
        let mut prev = vec![usize::MAX; index.ids.len()];
        prev[start] = start;
        let mut queue = VecDeque::from([start]);
        while let Some(u) = queue.pop_front() {
            if u == end {
                break;
            }
            for edge in &index.rails[u] {
                if edge.max_level >= level && prev[edge.neighbor] == usize::MAX {
                    prev[edge.neighbor] = u;
                    queue.push_back(edge.neighbor);
                }
            }
        }
        let mut provinces = vec![index.ids[end]];
        let mut steps = Vec::new();
        let mut u = end;
        while u != start {
            let parent = prev[u];
            let edge = index.edge(parent, u)?;
            steps.push(RailStep {
                from: index.ids[parent],
                to: index.ids[u],
                max_declared_level: edge.max_level,
                declarations: edge.declarations.clone(),
            });
            provinces.push(index.ids[parent]);
            u = parent;
        }
        provinces.reverse();
        steps.reverse();
        Some(DeclaredRailRoute {
            provinces,
            steps,
            bottleneck_declared_level: Some(level),
            runtime_status: RuntimeRailStatus::NotEvaluated,
        })
    }

    #[test]
    fn optimized_routes_match_heap_and_bfs_on_a_cyclic_graph() {
        let ids = (0..64).map(|i| i * 13 + 7).collect::<Vec<_>>();
        let mut railways = Vec::new();
        for group in 0..3usize {
            for u in group * 20..group * 20 + 20 {
                for stride in [1, 3, 7, 17] {
                    let v = group * 20 + (u + stride) % 20;
                    let level = ((u * 23 + v * 19 + stride * 7) % 6) as u32;
                    railways.push(Railway {
                        level,
                        provinces: vec![ids[u], ids[v]],
                    });
                }
            }
        }
        let topology = Topology {
            physical_borders: BTreeMap::new(),
            special_links: Vec::new(),
            railways,
            supply_nodes: Vec::new(),
            warnings: Vec::new(),
        };
        let nav = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
        let snapshot = Snapshot {
            states: BTreeMap::new(),
            country_tags: BTreeSet::new(),
            unknown_owners: BTreeSet::new(),
            deferred_commands: 0,
        };
        let index = LogisticsIndex::build(ids, &HashMap::new(), &nav, &snapshot).unwrap();
        for i in 0..index.ids.len() {
            for j in 0..index.ids.len() {
                assert_eq!(
                    index.widest_route(index.ids[i], index.ids[j]).unwrap(),
                    reference_route(&index, i, j),
                    "{i} -> {j}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn original_route_parity_and_benchmark() {
        use std::{hint::black_box, path::PathBuf, time::Instant};
        let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let world = WorldMap::load(&root).unwrap();
        let topology = Topology::load(&root, &world).unwrap();
        let navigation = NavigationGraph::load(&root, &world, &topology).unwrap();
        let snapshot = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
        let t = Instant::now();
        let index = LogisticsIndex::from_original(&world, &navigation, &snapshot).unwrap();
        let build_time = t.elapsed();
        let hubs = index
            .hubs_by_component
            .iter()
            .max_by_key(|h| h.len())
            .unwrap();
        assert!(hubs.len() > 100);
        // Deterministic hub pairs in a connected rail component, plus some
        // arbitrary endpoints (including disconnected and identity queries).
        let mut seed = 42u64;
        let mut next = |n: usize| -> usize {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 32) as usize) % n
        };
        let mut pairs = Vec::new();
        for _ in 0..4096 {
            pairs.push((
                index.index(hubs[next(hubs.len())]).unwrap(),
                index.index(hubs[next(hubs.len())]).unwrap(),
            ));
        }
        for _ in 0..256 {
            pairs.push((next(index.ids.len()), next(index.ids.len())));
        }
        for &(i, j) in &pairs {
            assert_eq!(index.bottleneck_level(i, j), reference_level(&index, i, j));
            assert_eq!(
                index.widest_route(index.ids[i], index.ids[j]).unwrap(),
                reference_route(&index, i, j)
            );
        }
        let mut baseline_level = Vec::new();
        let mut indexed_level = Vec::new();
        let mut baseline_route = Vec::new();
        let mut indexed_route = Vec::new();
        for _ in 0..3 {
            let t = Instant::now();
            for &(i, j) in &pairs {
                black_box(reference_level(&index, black_box(i), black_box(j)));
            }
            baseline_level.push(t.elapsed());
            let t = Instant::now();
            for &(i, j) in &pairs {
                black_box(index.bottleneck_level(black_box(i), black_box(j)));
            }
            indexed_level.push(t.elapsed());
            let t = Instant::now();
            for &(i, j) in &pairs {
                black_box(reference_route(&index, black_box(i), black_box(j)));
            }
            baseline_route.push(t.elapsed());
            let t = Instant::now();
            for &(i, j) in &pairs {
                black_box(
                    index
                        .widest_route(index.ids[black_box(i)], index.ids[black_box(j)])
                        .unwrap(),
                );
            }
            indexed_route.push(t.elapsed());
        }
        for v in [
            &mut baseline_level,
            &mut indexed_level,
            &mut baseline_route,
            &mut indexed_route,
        ] {
            v.sort();
        }
        println!(
            "original map: {} provinces, {} rail pairs, {} hubs, {} query pairs, build {:?}",
            index.province_count(),
            index.rail_edge_count(),
            hubs.len(),
            pairs.len(),
            build_time
        );
        println!(
            "level median: reference {:?}, indexed {:?}; route median: reference {:?}, indexed {:?}",
            baseline_level[1], indexed_level[1], baseline_route[1], indexed_route[1]
        );
    }

    #[test]
    fn index_preserves_supply_declarations_and_explicit_owner() {
        let index = sample();
        assert_eq!(index.province_count(), 12);
        assert_eq!(index.rail_edge_count(), 11);
        assert_eq!(index.supply_node_count(), 3);
        assert_eq!(index.reachable_supply_nodes(1).unwrap(), &[1, 5]);
        assert_eq!(index.reachable_supply_nodes(4).unwrap(), &[1, 5]);
        assert_eq!(index.reachable_supply_nodes(6).unwrap(), &[6]);
        assert!(index.reachable_supply_nodes(7).unwrap().is_empty());
        let facts = index.province_facts(5).unwrap();
        assert_eq!(facts.declared_supply_levels, &[1, 2]);
        assert_eq!(facts.declared_state_owner, Some("NEW"));
        assert_eq!(index.province_facts(6).unwrap().declared_state_owner, None);
        assert_eq!(index.province_facts(8).unwrap().state, Some(7));
        assert_eq!(index.province_facts(8).unwrap().declared_state_owner, None);
        assert_eq!(index.province_facts(13), Err(UnknownProvince(13)));
    }

    #[test]
    fn widest_and_shortest_route_use_two_phases() {
        let index = sample();
        let to_four = index.widest_route(1, 4).unwrap().unwrap();
        assert_eq!(to_four.provinces, vec![1, 2, 3, 4]);
        assert_eq!(to_four.bottleneck_declared_level, Some(5));
        let to_five = index.widest_route(1, 5).unwrap().unwrap();
        assert_eq!(to_five.provinces, vec![1, 4, 5]);
        assert_eq!(to_five.bottleneck_declared_level, Some(4));
        assert_eq!(to_five.runtime_status, RuntimeRailStatus::NotEvaluated);
        assert_eq!(
            to_five.steps[0].declarations,
            vec![
                RailSegment {
                    record_index: 1,
                    level: 4
                },
                RailSegment {
                    record_index: 3,
                    level: 2
                }
            ]
        );
        assert_eq!(
            index.rail_declarations(4, 1).unwrap().unwrap(),
            to_five.steps[0].declarations
        );
        assert_eq!(
            index.widest_route(8, 10).unwrap().unwrap().provinces,
            vec![8, 9, 10]
        );
    }

    #[test]
    fn rejects_different_world_and_navigation_province_sets() {
        let topology = Topology {
            physical_borders: BTreeMap::new(),
            special_links: Vec::new(),
            railways: vec![Railway {
                level: 1,
                provinces: vec![1, 2],
            }],
            supply_nodes: Vec::new(),
            warnings: Vec::new(),
        };
        let nav = NavigationGraph::from_topology([1, 2], &topology, BTreeMap::new()).unwrap();
        let snapshot = Snapshot {
            states: BTreeMap::new(),
            country_tags: BTreeSet::new(),
            unknown_owners: BTreeSet::new(),
            deferred_commands: 0,
        };
        let result = LogisticsIndex::build(vec![1, 3], &HashMap::new(), &nav, &snapshot);
        assert!(
            result
                .unwrap_err()
                .contains("rail endpoint 2 absent from world")
        );
    }
    #[test]
    fn handles_identity_disconnection_zero_levels_and_unknown_endpoints() {
        let index = sample();
        let identity = index.widest_route(7, 7).unwrap().unwrap();
        assert_eq!(identity.provinces, vec![7]);
        assert!(identity.steps.is_empty());
        assert_eq!(identity.bottleneck_declared_level, None);
        assert_eq!(index.widest_route(5, 6), Ok(None));
        assert_eq!(index.rail_declarations(5, 6), Ok(None));
        assert_eq!(index.widest_route(6, 13), Err(UnknownProvince(13)));
        assert_eq!(
            index
                .widest_route(8, 12)
                .unwrap()
                .unwrap()
                .bottleneck_declared_level,
            Some(0)
        );
    }
}

/// Explicit current owner observation for an endpoint's mapped state. This is
/// not an observed controller, stockpile location, railway access or proof of
/// wartime passability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockRailEndpointWitness {
    pub province: u32,
    pub state: u32,
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointWitnessError {
    UnknownProvince {
        province: u32,
    },
    MissingState {
        province: u32,
    },
    MissingStateFacts {
        province: u32,
        state: u32,
    },
    InvalidStateIdentity {
        province: u32,
        state: u32,
    },
    MissingCountry {
        country: String,
    },
    InvalidCountryIdentity {
        country: String,
    },
    UnknownOwner {
        province: u32,
        state: u32,
    },
    OwnerMismatch {
        province: u32,
        state: u32,
        expected: String,
        observed: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockRailError {
    ZeroQuantity,
    Endpoint(EndpointWitnessError),
    Timed(TimedSupplyError),
    CapacityShortfall {
        requested: u64,
        allocated: u64,
    },
    Stock(crate::production::StockTransferError),
    /// Internal timed source/escrow identities must agree on a single final
    /// arrival. A mismatch cannot publish either progress or a stock credit.
    InvalidCompletion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockRailDispatchReceipt {
    pub id: u64,
    pub source_key: crate::production::ProductionKey,
    pub destination_key: crate::production::ProductionKey,
    pub departure: StockRailEndpointWitness,
    pub destination: StockRailEndpointWitness,
    pub quantity: u64,
    pub dispatch_hour: u64,
    pub due_hour: u64,
    pub source_before: u64,
    pub source_after: u64,
    pub destination_at_dispatch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockRailBatch {
    pub timed: TimedShipmentBatch,
    /// A newly settled exact stock import, once and only after a destination
    /// arrival. The cumulative timed delivered quantity is not another credit.
    pub import: Option<crate::production::StockImportReceipt>,
}

/// Privately binds one already-debited exact inventory escrow to one validated
/// static timed rail schedule. No caller can mutate the inner schedule or
/// obtain the escrow ticket for unrelated credit. This is not a model of
/// game supply, trains, convoy losses or international trade/access rules.
/// Dropping an unfinished projection neither refunds nor credits stock/capacity.
#[derive(Debug)]
pub struct StockRailShipment {
    shipment: TimedShipment,
    ticket: crate::production::StockEscrowTicket,
    dispatch: StockRailDispatchReceipt,
}

fn verify_endpoint_owner(
    world: &crate::runtime::RuntimeWorld,
    province: u32,
    state: u32,
    expected: &str,
) -> Result<(), EndpointWitnessError> {
    use crate::triggers::Scope;
    use EndpointWitnessError::*;
    let facts = world
        .states
        .get(&state)
        .ok_or(MissingStateFacts { province, state })?;
    if facts.triggers.scope != Scope::State || facts.triggers.state.id != Some(state) {
        return Err(InvalidStateIdentity { province, state });
    }
    let owner = facts
        .triggers
        .state
        .owner
        .as_deref()
        .ok_or(UnknownOwner { province, state })?;
    if owner != expected {
        return Err(OwnerMismatch {
            province,
            state,
            expected: expected.into(),
            observed: owner.into(),
        });
    }
    let country = world
        .countries
        .get(expected)
        .ok_or_else(|| MissingCountry {
            country: expected.into(),
        })?;
    if country.triggers.scope != Scope::Country
        || country.triggers.country.tag.as_deref() != Some(expected)
    {
        return Err(InvalidCountryIdentity {
            country: expected.into(),
        });
    }
    Ok(())
}

fn witness_endpoint(
    index: &LogisticsIndex,
    world: &crate::runtime::RuntimeWorld,
    province: u32,
    expected: &str,
) -> Result<StockRailEndpointWitness, EndpointWitnessError> {
    let facts = index
        .province_facts(province)
        .map_err(|_| EndpointWitnessError::UnknownProvince { province })?;
    let state = facts
        .state
        .ok_or(EndpointWitnessError::MissingState { province })?;
    // The map supplies only the province->state relation. Never substitute
    // index.declared_state_owner (initial history) for a missing current fact.
    verify_endpoint_owner(world, province, state, expected)?;
    Ok(StockRailEndpointWitness {
        province,
        state,
        owner: expected.into(),
    })
}

impl SupplyCapacityLedger<'_> {
    /// Dispatch a fully covered, explicit exact-equipment transfer between two
    /// distinct country-level stock keys. Endpoint state ownership must be
    /// witnessed in the supplied RuntimeWorld; rail access/control, stockpile
    /// geography, trade and supply are not inferred. Capacity and source stock
    /// are reserved together after private preparation; partial capacity is rejected,
    /// not silently accepted as a reduced transfer.
    pub fn dispatch_equipment_transfer(
        &mut self,
        world: &crate::runtime::RuntimeWorld,
        book: &mut crate::production::ProductionBook,
        source: &crate::production::ProductionKey,
        destination: &crate::production::ProductionKey,
        quantity: u64,
        route: &[u32],
        travel_hours: &[u64],
        dispatch_hour: u64,
    ) -> Result<StockRailShipment, StockRailError> {
        if quantity == 0 {
            return Err(StockRailError::ZeroQuantity);
        }
        if route.len() < 2 {
            return Err(StockRailError::Timed(SupplyError::RouteTooShort.into()));
        }
        let departure = witness_endpoint(self.index, world, route[0], &source.country)
            .map_err(StockRailError::Endpoint)?;
        let destination_witness = witness_endpoint(
            self.index,
            world,
            *route.last().expect("nonempty route"),
            &destination.country,
        )
        .map_err(StockRailError::Endpoint)?;

        let shipment = self
            .prepare_timed_shipment(route, quantity, travel_hours, dispatch_hour)
            .map_err(StockRailError::Timed)?;
        if shipment.allocation().delivered != quantity {
            return Err(StockRailError::CapacityShortfall {
                requested: quantity,
                allocated: shipment.allocation().delivered,
            });
        }
        let due_hour = shipment
            .planned_delivery_hour()
            .ok_or(StockRailError::InvalidCompletion)?;
        let escrow = book
            .prepare_stock_escrow(source, destination, quantity, dispatch_hour, due_hour)
            .map_err(StockRailError::Stock)?;
        let ticket = escrow.ticket();
        let dispatch = StockRailDispatchReceipt {
            id: ticket.id(),
            source_key: ticket.source().clone(),
            destination_key: ticket.destination().clone(),
            departure,
            destination: destination_witness,
            quantity: ticket.quantity(),
            dispatch_hour: ticket.dispatch_hour(),
            due_hour: ticket.due_hour(),
            source_before: ticket.source_before(),
            source_after: ticket.source_after(),
            destination_at_dispatch: ticket.destination_at_dispatch(),
        };
        // All schedule/route/owner/stock checks succeeded. Publish both
        // reservations atomically; no fallible work follows.
        self.commit_allocation(shipment.allocation());
        let ticket = escrow.commit();
        Ok(StockRailShipment {
            shipment,
            ticket,
            dispatch,
        })
    }
}

impl StockRailShipment {
    pub fn shipment(&self) -> &TimedShipment {
        &self.shipment
    }
    pub fn dispatch_receipt(&self) -> &StockRailDispatchReceipt {
        &self.dispatch
    }

    /// Bound the explicit arrival projection. Each in-flight call verifies the
    /// same pending stock escrow, and intermediate hops never credit inventory.
    /// Before a call that would reach the final hop, re-check the current
    /// destination owner and prepare exact-hour settlement without copying the book.
    /// If that fails, no hop from the call advances and no book changes;
    /// escrow remains pending. The external book must be explicitly advanced
    /// to the scheduled final hour (never backdated or implicitly progressed).
    pub fn advance_budgeted(
        &mut self,
        world: &crate::runtime::RuntimeWorld,
        book: &mut crate::production::ProductionBook,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<StockRailBatch, StockRailError> {
        if max_arrivals == 0 {
            return Err(StockRailError::Timed(TimedSupplyError::ZeroBudget));
        }
        if horizon < self.shipment.clock() {
            return Err(StockRailError::Timed(TimedSupplyError::BackwardTime {
                current: self.shipment.clock(),
                requested: horizon,
            }));
        }
        if self.shipment.complete() {
            // A previously finished projection has already settled its
            // escrow. Idle clock progress cannot replay an import.
            let timed = self
                .shipment
                .advance_budgeted(horizon, max_arrivals)
                .map_err(StockRailError::Timed)?;
            return Ok(StockRailBatch {
                timed,
                import: None,
            });
        }
        book.validate_pending_stock_escrow(&self.ticket)
            .map_err(StockRailError::Stock)?;
        let remaining = self.shipment.allocation.steps.len() - self.shipment.completed_edges;
        let due = self.ticket.due_hour();
        if self.shipment.planned_delivery_hour() != Some(due) {
            return Err(StockRailError::InvalidCompletion);
        }
        if due > horizon || remaining > max_arrivals {
            // This bounded call cannot reach the final receipt: no inventory
            // mutation is possible and no whole-route draft is needed.
            let timed = self
                .shipment
                .advance_budgeted(horizon, max_arrivals)
                .map_err(StockRailError::Timed)?;
            debug_assert!(!timed.complete);
            return Ok(StockRailBatch {
                timed,
                import: None,
            });
        }

        let destination = &self.dispatch.destination;
        verify_endpoint_owner(
            world,
            destination.province,
            destination.state,
            &destination.owner,
        )
        .map_err(StockRailError::Endpoint)?;
        let import = book
            .prepare_stock_import(&self.ticket)
            .map_err(StockRailError::Stock)?;
        let (completed_edges, timed) = self
            .shipment
            .plan_advance(horizon, max_arrivals)
            .map_err(StockRailError::Timed)?;
        if !timed.complete
            || !timed.receipts.last().is_some_and(|receipt| {
                receipt.destination
                    && receipt.arrive_hour == due
                    && receipt.to == destination.province
                    && receipt.allocated_quantity == self.ticket.quantity()
            })
        {
            return Err(StockRailError::InvalidCompletion);
        }
        self.shipment.completed_edges = completed_edges;
        self.shipment.clock = timed.clock;
        let import = import.commit();
        Ok(StockRailBatch {
            timed,
            import: Some(import),
        })
    }
}
