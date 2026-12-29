use hoi4_data_engine::{
    Province, Raster, WorldMap,
    history::{Date, Snapshot},
    logistics::{LogisticsIndex, SupplyError},
    navigation::NavigationGraph,
    topology::{Railway, Topology},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};

fn index() -> LogisticsIndex {
    let ids = 1..=6;
    let topology = Topology {
        physical_borders: BTreeMap::from([((5, 6), 9)]),
        special_links: vec![],
        railways: vec![
            Railway {
                level: 5,
                provinces: vec![1, 2],
            },
            Railway {
                level: 1,
                provinces: vec![2, 3],
            },
            Railway {
                level: 2,
                provinces: vec![3, 2],
            },
            Railway {
                level: 4,
                provinces: vec![3, 4],
            },
            Railway {
                level: 3,
                provinces: vec![2, 5],
            },
        ],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let graph = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
    // Only province identities and the province-to-state map are read here.
    let world = WorldMap {
        provinces: ids
            .map(|id| {
                (
                    id,
                    Province {
                        id,
                        rgb: [id as u8, 0, 0],
                        kind: "land".into(),
                        coastal: false,
                        terrain: "test".into(),
                        continent: 1,
                    },
                )
            })
            .collect(),
        states: BTreeMap::new(),
        province_to_state: HashMap::new(),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[1, 0, 0]],
        },
        pixels_by_province: HashMap::new(),
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    let snapshot = Snapshot {
        states: BTreeMap::new(),
        country_tags: BTreeSet::new(),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    LogisticsIndex::from_original(&world, &graph, &snapshot).unwrap()
}

#[test]
fn exact_shared_undirected_budgets_are_consumed_by_caller_order() {
    let g = index();
    let mut ledger = g
        .project_supply_capacity(&[(1, 2, 8), (2, 3, 10), (3, 4, 4), (2, 5, 9)])
        .unwrap();
    let first = ledger.allocate_shipment(&[1, 2, 3, 4], 7).unwrap();
    assert_eq!(
        (
            first.requested,
            first.delivered,
            first.shortfall,
            first.bottleneck_observed_capacity
        ),
        (7, 4, 3, 4)
    );
    assert_eq!(
        first
            .steps
            .iter()
            .map(|s| (
                s.from,
                s.to,
                s.max_declared_level,
                s.capacity_before,
                s.capacity_after
            ))
            .collect::<Vec<_>>(),
        [(1, 2, 5, 8, 4), (2, 3, 2, 10, 6), (3, 4, 4, 4, 0)]
    );
    assert_eq!(ledger.residual_capacity(3, 2).unwrap(), Some(6));
    let second = ledger.allocate_shipment(&[5, 2, 3], 8).unwrap();
    assert_eq!(
        (
            second.delivered,
            second.shortfall,
            second.bottleneck_observed_capacity
        ),
        (6, 2, 6)
    );
    assert_eq!(ledger.residual_capacity(2, 5).unwrap(), Some(3));
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), Some(0));
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(4));
    let prior = ledger.observed_residuals().clone();
    let third = ledger.allocate_shipment(&[3, 2, 1], 1).unwrap();
    assert_eq!((third.delivered, third.shortfall), (0, 1));
    assert_eq!(ledger.observed_residuals(), &prior);
}

#[test]
fn capacity_validation_rejects_duplicates_self_nonrail_and_unknown() {
    use SupplyError as E;
    let g = index();
    for (budgets, error) in [
        (
            vec![(1, 2, 0), (2, 1, 7)],
            E::DuplicateBudget { from: 1, to: 2 },
        ),
        (vec![(1, 1, 7)], E::SelfEdge { province: 1 }),
        (vec![(5, 6, 7)], E::NonRailEdge { from: 5, to: 6 }),
        (vec![(1, 99, 7)], E::UnknownProvince(99)),
    ] {
        assert_eq!(g.project_supply_capacity(&budgets).unwrap_err(), error);
    }
    let ledger = g.project_supply_capacity(&[(2, 1, 0)]).unwrap();
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(0));
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), None);
    assert_eq!(
        ledger.residual_capacity(5, 6).unwrap_err(),
        E::NonRailEdge { from: 5, to: 6 }
    );
}

#[test]
fn invalid_route_does_not_consume_any_observed_capacity() {
    use SupplyError as E;
    let g = index();
    let mut ledger = g.project_supply_capacity(&[(1, 2, 8), (2, 3, 10)]).unwrap();
    let before = ledger.observed_residuals().clone();
    for (route, expected) in [
        (vec![], E::RouteTooShort),
        (vec![1], E::RouteTooShort),
        (vec![1, 2, 99], E::UnknownProvince(99)),
        (vec![1, 2, 4], E::NonRailEdge { from: 2, to: 4 }),
        (vec![1, 2, 1], E::RepeatedProvince(1)),
        (vec![1, 2, 2], E::SelfEdge { province: 2 }),
        (vec![1, 2, 3, 4], E::MissingBudget { from: 3, to: 4 }),
        (vec![3, 2, 5], E::MissingBudget { from: 2, to: 5 }),
    ] {
        assert_eq!(
            ledger.allocate_shipment(&route, 5).unwrap_err(),
            expected,
            "{route:?}"
        );
        assert_eq!(ledger.observed_residuals(), &before, "{route:?}");
    }
}

#[test]
fn max_integer_budget_and_zero_demand_do_not_overflow_or_infer_local_supply() {
    let g = index();
    let mut ledger = g
        .project_supply_capacity(&[(1, 2, u64::MAX), (2, 3, u64::MAX)])
        .unwrap();
    let zero = ledger.allocate_shipment(&[1, 2, 3], 0).unwrap();
    assert_eq!(
        (
            zero.delivered,
            zero.shortfall,
            zero.bottleneck_observed_capacity
        ),
        (0, 0, u64::MAX)
    );
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(u64::MAX));
    let all = ledger.allocate_shipment(&[3, 2, 1], u64::MAX).unwrap();
    assert_eq!((all.delivered, all.shortfall), (u64::MAX, 0));
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(0));
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), Some(0));
    let depleted = ledger.allocate_shipment(&[1, 2], u64::MAX).unwrap();
    assert_eq!((depleted.delivered, depleted.shortfall), (0, u64::MAX));
}

#[test]
#[ignore = "requires original HOI4; set HOI4_DIR"]
fn original_declared_route_does_not_infer_capacity_from_rail_level() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let world = WorldMap::load(&root).unwrap();
    let topo = Topology::load(&root, &world).unwrap();
    let nav = NavigationGraph::load(&root, &world, &topo).unwrap();
    let snapshot = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let g = LogisticsIndex::from_original(&world, &nav, &snapshot).unwrap();
    let route = [6521, 375, 11219, 11276, 321];
    let capacities = [9, 7, 3, 6];
    let budgets: Vec<_> = route
        .windows(2)
        .zip(capacities)
        .map(|(p, c)| (p[0], p[1], c))
        .collect();
    let mut ledger = g.project_supply_capacity(&budgets).unwrap();
    let result = ledger.allocate_shipment(&route, 10).unwrap();
    assert_eq!(
        (
            result.requested,
            result.delivered,
            result.shortfall,
            result.bottleneck_observed_capacity
        ),
        (10, 3, 7, 3)
    );
    assert_eq!(
        result
            .steps
            .iter()
            .map(|s| s.capacity_after)
            .collect::<Vec<_>>(),
        [6, 4, 0, 3]
    );
    for step in &result.steps {
        let declared = g.rail_declarations(step.from, step.to).unwrap().unwrap();
        assert_eq!(
            step.max_declared_level,
            declared.iter().map(|s| s.level).max().unwrap()
        );
    }
    let reversed: Vec<_> = route.into_iter().rev().collect();
    let second = ledger.allocate_shipment(&reversed, 4).unwrap();
    assert_eq!((second.delivered, second.shortfall), (0, 4));
}
