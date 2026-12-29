use hoi4_data_engine::{
    WorldMap,
    navigation::{MovementError, MovementReceipt, NavigationGraph, PathLayer},
    topology::{Railway, SpecialLink, Topology},
};
use std::{collections::BTreeMap, path::PathBuf};

fn graph() -> NavigationGraph {
    let topology = Topology {
        physical_borders: BTreeMap::from([((1, 2), 6), ((2, 3), 9)]),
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
                through: None,
                rule: "".into(),
            },
        ],
        railways: vec![Railway {
            level: 2,
            provinces: vec![1, 2, 3, 4],
        }],
        supply_nodes: vec![],
        warnings: vec![],
    };
    NavigationGraph::from_topology(1..=5, &topology, BTreeMap::new()).unwrap()
}

#[test]
fn movement_validates_all_edges_and_literal_costs_before_any_progress() {
    use MovementError as E;
    let g = graph();
    let layer = PathLayer::PhysicalExcludingDeclaredImpassable;
    assert_eq!(
        g.project_movement(layer, &[], &[], 0).unwrap_err(),
        E::EmptyRoute
    );
    assert_eq!(
        g.project_movement(layer, &[1, 2], &[], 0).unwrap_err(),
        E::CostCount {
            expected: 1,
            actual: 0
        }
    );
    assert_eq!(
        g.project_movement(layer, &[1, 2, 99], &[1, 1], 0)
            .unwrap_err(),
        E::UnknownProvince {
            position: 2,
            province: 99
        }
    );
    assert_eq!(
        g.project_movement(layer, &[1, 1], &[1], 0).unwrap_err(),
        E::SelfTransition {
            edge: 0,
            province: 1
        }
    );
    assert_eq!(
        g.project_movement(layer, &[1, 3], &[1], 0).unwrap_err(),
        E::NonAdjacent {
            edge: 0,
            from: 1,
            to: 3,
            layer
        }
    );
    assert_eq!(
        g.project_movement(layer, &[1, 2, 3], &[1, 1], 0)
            .unwrap_err(),
        E::NonAdjacent {
            edge: 1,
            from: 2,
            to: 3,
            layer
        }
    );
    assert_eq!(
        g.project_movement(PathLayer::Physical, &[3, 4], &[1], 0)
            .unwrap_err(),
        E::NonAdjacent {
            edge: 0,
            from: 3,
            to: 4,
            layer: PathLayer::Physical
        }
    );
    assert_eq!(
        g.project_movement(layer, &[1, 2], &[0], 0).unwrap_err(),
        E::ZeroTravelHours { edge: 0 }
    );
    assert_eq!(
        g.project_movement(PathLayer::Rail, &[1, 2, 3], &[1, 1], u64::MAX - 1)
            .unwrap_err(),
        E::ClockOverflow { edge: 1 }
    );
    // Selecting the unfiltered physical layer retains the declared contact;
    // this is not a claim of movement passability.
    assert!(
        g.project_movement(PathLayer::Physical, &[2, 3], &[2], 0)
            .is_ok()
    );
    assert!(
        g.project_movement(PathLayer::Rail, &[3, 4], &[2], 0)
            .is_ok()
    );
}

#[test]
fn travel_hour_and_arrival_budget_resumption_preserve_exact_receipts() {
    let g = graph();
    let route = [1, 2, 3, 2, 1];
    let durations = [2, 5, 1, 2];
    let mut one = g
        .project_movement(PathLayer::Rail, &route, &durations, 10)
        .unwrap();
    let mut resumed = one.clone();
    let whole = one.advance_budgeted(30, 100).unwrap();
    assert!(whole.reached_horizon);
    assert!(whole.route_complete);
    assert_eq!(whole.clock, 30);
    assert_eq!(
        whole.receipts,
        vec![
            MovementReceipt {
                edge: 0,
                from: 1,
                to: 2,
                depart_hour: 10,
                arrive_hour: 12
            },
            MovementReceipt {
                edge: 1,
                from: 2,
                to: 3,
                depart_hour: 12,
                arrive_hour: 17
            },
            MovementReceipt {
                edge: 2,
                from: 3,
                to: 2,
                depart_hour: 17,
                arrive_hour: 18
            },
            MovementReceipt {
                edge: 3,
                from: 2,
                to: 1,
                depart_hour: 18,
                arrive_hour: 20
            },
        ]
    );
    let first = resumed.advance_budgeted(11, 1).unwrap();
    assert!(first.reached_horizon && !first.route_complete);
    assert_eq!(first.clock, 11);
    assert!(first.receipts.is_empty());
    assert_eq!(resumed.last_arrived_province(), 1);
    assert_eq!(resumed.next_arrival(), Some(whole.receipts[0]));
    let mut receipts = Vec::new();
    for (expected_clock, expected_province) in [(12, 2), (17, 3), (18, 2), (30, 1)] {
        let batch = resumed.advance_budgeted(30, 1).unwrap();
        assert_eq!(batch.clock, expected_clock);
        assert_eq!(resumed.last_arrived_province(), expected_province);
        assert_eq!(batch.reached_horizon, expected_clock == 30);
        assert_eq!(batch.receipts.len(), 1);
        receipts.extend(batch.receipts);
    }
    assert_eq!(receipts, whole.receipts);
    assert_eq!(resumed, one);
    assert!(resumed.next_arrival().is_none());
}

#[test]
fn no_op_routes_invalid_time_and_budget_are_atomic() {
    let g = graph();
    let mut stationary = g.project_movement(PathLayer::Rail, &[5], &[], 99).unwrap();
    assert!(stationary.route_complete());
    assert_eq!(stationary.last_arrived_province(), 5);
    assert!(stationary.next_arrival().is_none());
    let batch = stationary.advance_budgeted(100, 1).unwrap();
    assert!(batch.reached_horizon && batch.route_complete);
    assert!(batch.receipts.is_empty());
    assert_eq!(stationary.clock(), 100);
    let before = stationary.clone();
    assert_eq!(
        stationary.advance_budgeted(100, 0).unwrap_err(),
        MovementError::ZeroBudget
    );
    assert_eq!(
        stationary.advance_budgeted(99, 1).unwrap_err(),
        MovementError::BackwardTime {
            current: 100,
            requested: 99
        }
    );
    assert_eq!(stationary, before);

    let mut exact = g
        .project_movement(PathLayer::Rail, &[1, 2], &[5], u64::MAX - 5)
        .unwrap();
    let batch = exact.advance_budgeted(u64::MAX, 1).unwrap();
    assert_eq!(batch.receipts[0].arrive_hour, u64::MAX);
    assert!(batch.reached_horizon && batch.route_complete);
}

#[test]
fn long_repeated_route_budget_does_not_duplicate_or_skip_any_arrival() {
    let g = graph();
    let route: Vec<_> = (0..4097).map(|i| if i % 2 == 0 { 1 } else { 2 }).collect();
    let durations: Vec<_> = (0..4096).map(|i| i % 13 + 1).collect();
    let mut reference = g
        .project_movement(PathLayer::Rail, &route, &durations, 10)
        .unwrap();
    let final_hour = 10 + durations.iter().sum::<u64>();
    let whole = reference.advance_budgeted(final_hour, usize::MAX).unwrap();
    let mut chunked = g
        .project_movement(PathLayer::Rail, &route, &durations, 10)
        .unwrap();
    let mut all = Vec::new();
    loop {
        let chunk = chunked.advance_budgeted(final_hour, 7).unwrap();
        assert!(chunk.receipts.len() <= 7);
        all.extend(chunk.receipts);
        if chunk.reached_horizon {
            break;
        }
    }
    assert_eq!(all, whole.receipts);
    assert_eq!(chunked, reference);
}

#[test]
#[ignore = "requires installed HOI4; set HOI4_DIR"]
fn original_declared_rail_route_accepts_explicit_synthetic_travel_hours() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let world = WorldMap::load(&root).unwrap();
    let topo = Topology::load(&root, &world).unwrap();
    let g = NavigationGraph::load(&root, &world, &topo).unwrap();
    // Existing original-map regression establishes these declared rail edges.
    // The supplied times are synthetic, never an HOI4 movement speed estimate.
    let route = [6521, 375, 11219, 11276, 321];
    let hours = [3, 2, 5, 1];
    let mut movement = g
        .project_movement(PathLayer::Rail, &route, &hours, 100)
        .unwrap();
    let first = movement.advance_budgeted(111, 2).unwrap();
    assert_eq!(first.clock, 105);
    assert!(!first.reached_horizon && !first.route_complete);
    assert_eq!(movement.last_arrived_province(), 11219);
    let second = movement.advance_budgeted(111, 2).unwrap();
    assert_eq!(second.clock, 111);
    assert!(second.reached_horizon && second.route_complete);
    assert_eq!(second.receipts[1].to, 321);
    assert_eq!(movement.last_arrived_province(), 321);
    assert_eq!(
        first
            .receipts
            .iter()
            .chain(&second.receipts)
            .map(|receipt| receipt.arrive_hour)
            .collect::<Vec<_>>(),
        [103, 105, 110, 111]
    );
}
