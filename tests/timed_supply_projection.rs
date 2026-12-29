use hoi4_data_engine::{
    Province, Raster, WorldMap,
    history::{Date, Snapshot},
    logistics::{LogisticsIndex, SupplyError, TimedShipmentArrival, TimedSupplyError},
    navigation::NavigationGraph,
    topology::{Railway, Topology},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};

fn index() -> LogisticsIndex {
    let ids = 1..=5;
    let topo = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![
            Railway {
                level: 3,
                provinces: vec![1, 2, 3, 4],
            },
            Railway {
                level: 5,
                provinces: vec![2, 5],
            },
        ],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology(ids.clone(), &topo, BTreeMap::new()).unwrap();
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
                        terrain: "fixture".into(),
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
    LogisticsIndex::from_original(&world, &nav, &snapshot).unwrap()
}

#[test]
fn dispatch_reserves_once_and_destination_delivery_occurs_only_at_final_arrival() {
    let g = index();
    let budgets = [(1, 2, 8), (2, 3, 10), (3, 4, 4), (2, 5, 9)];
    let mut ledger = g.project_supply_capacity(&budgets).unwrap();
    let mut reference_ledger = g.project_supply_capacity(&budgets).unwrap();
    let route = [1, 2, 3, 4];
    let times = [2, 5, 3];
    let mut shipment = ledger
        .dispatch_timed_shipment(&route, 7, &times, 10)
        .unwrap();
    let mut reference = reference_ledger
        .dispatch_timed_shipment(&route, 7, &times, 10)
        .unwrap();
    assert_eq!(shipment.allocation().delivered, 4);
    assert_eq!(shipment.allocation().shortfall, 3);
    assert_eq!(shipment.planned_delivery_hour(), Some(20));
    assert_eq!(shipment.delivered_quantity(), 0);
    assert_eq!(shipment.last_arrived_province(), Some(1));
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(4));
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), Some(6));
    assert_eq!(ledger.residual_capacity(3, 4).unwrap(), Some(0));
    let residual = ledger.observed_residuals().clone();
    let initial = shipment.advance_budgeted(11, 1).unwrap();
    assert!(initial.reached_horizon && !initial.complete);
    assert!(initial.receipts.is_empty());
    assert_eq!(shipment.clock(), 11);
    let first = shipment.advance_budgeted(25, 1).unwrap();
    assert_eq!(first.clock, 12);
    assert_eq!(first.delivered_quantity, 0);
    assert!(!first.reached_horizon);
    assert_eq!(shipment.last_arrived_province(), Some(2));
    let second = shipment.advance_budgeted(25, 1).unwrap();
    assert_eq!(second.clock, 17);
    assert_eq!(second.delivered_quantity, 0);
    assert!(!second.reached_horizon);
    let third = shipment.advance_budgeted(25, 1).unwrap();
    assert_eq!(third.clock, 25);
    assert!(third.reached_horizon && third.complete);
    assert_eq!(third.delivered_quantity, 4);
    let receipts: Vec<_> = first
        .receipts
        .into_iter()
        .chain(second.receipts)
        .chain(third.receipts)
        .collect();
    assert_eq!(
        receipts,
        [
            TimedShipmentArrival {
                edge: 0,
                from: 1,
                to: 2,
                depart_hour: 10,
                arrive_hour: 12,
                allocated_quantity: 4,
                destination: false
            },
            TimedShipmentArrival {
                edge: 1,
                from: 2,
                to: 3,
                depart_hour: 12,
                arrive_hour: 17,
                allocated_quantity: 4,
                destination: false
            },
            TimedShipmentArrival {
                edge: 2,
                from: 3,
                to: 4,
                depart_hour: 17,
                arrive_hour: 20,
                allocated_quantity: 4,
                destination: true
            },
        ]
    );
    let whole = reference.advance_budgeted(25, 100).unwrap();
    assert_eq!(receipts, whole.receipts);
    assert_eq!(shipment, reference);
    assert_eq!(shipment.delivered_quantity(), 4);
    assert_eq!(shipment.last_arrived_province(), Some(4));
    assert!(shipment.next_arrival().is_none());
    let idle = shipment.advance_budgeted(40, 1).unwrap();
    assert!(idle.receipts.is_empty());
    assert_eq!(idle.delivered_quantity, 4);
    assert_eq!(ledger.observed_residuals(), &residual);
}

#[test]
fn concurrently_pending_shipments_share_reserved_capacity_not_timings() {
    let g = index();
    let mut ledger = g
        .project_supply_capacity(&[(1, 2, 8), (2, 3, 10), (3, 4, 4), (2, 5, 9)])
        .unwrap();
    let mut first = ledger
        .dispatch_timed_shipment(&[1, 2, 3, 4], 7, &[2, 5, 3], 10)
        .unwrap();
    let mut second = ledger
        .dispatch_timed_shipment(&[5, 2, 3], 8, &[1, 2], 11)
        .unwrap();
    assert_eq!(
        (first.allocation().delivered, second.allocation().delivered),
        (4, 6)
    );
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), Some(0));
    assert_eq!(
        second.advance_budgeted(14, 8).unwrap().delivered_quantity,
        6
    );
    assert_eq!(first.delivered_quantity(), 0);
    assert_eq!(first.advance_budgeted(20, 8).unwrap().delivered_quantity, 4);
    assert_eq!(ledger.residual_capacity(2, 3).unwrap(), Some(0));
}

#[test]
fn invalid_dispatch_or_clock_preserves_all_reservations() {
    use TimedSupplyError as E;
    let g = index();
    let mut ledger = g.project_supply_capacity(&[(1, 2, 8), (2, 3, 10)]).unwrap();
    let before = ledger.observed_residuals().clone();
    for (route, times, start, error) in [
        (vec![1], vec![], 0, E::Supply(SupplyError::RouteTooShort)),
        (
            vec![1, 2],
            vec![],
            0,
            E::CostCount {
                expected: 1,
                actual: 0,
            },
        ),
        (vec![1, 2, 3], vec![1, 0], 0, E::ZeroTravelHours { edge: 1 }),
        (
            vec![1, 2, 3],
            vec![1, 1],
            u64::MAX - 1,
            E::ClockOverflow { edge: 1 },
        ),
        (
            vec![1, 2, 99],
            vec![1, 1],
            0,
            E::Supply(SupplyError::UnknownProvince(99)),
        ),
        (
            vec![1, 2, 1],
            vec![1, 1],
            0,
            E::Supply(SupplyError::RepeatedProvince(1)),
        ),
        (
            vec![1, 2, 5],
            vec![1, 1],
            0,
            E::Supply(SupplyError::MissingBudget { from: 2, to: 5 }),
        ),
    ] {
        assert_eq!(
            ledger
                .dispatch_timed_shipment(&route, 5, &times, start)
                .unwrap_err(),
            error
        );
        assert_eq!(ledger.observed_residuals(), &before);
    }
    let mut shipment = ledger
        .dispatch_timed_shipment(&[1, 2], 4, &[2], 10)
        .unwrap();
    let after = ledger.observed_residuals().clone();
    assert_eq!(
        shipment.advance_budgeted(9, 1).unwrap_err(),
        E::BackwardTime {
            current: 10,
            requested: 9
        }
    );
    assert_eq!(shipment.advance_budgeted(12, 0).unwrap_err(), E::ZeroBudget);
    assert_eq!(shipment.clock(), 10);
    assert_eq!(shipment.last_arrived_province(), Some(1));
    assert_eq!(shipment.delivered_quantity(), 0);
    assert_eq!(ledger.observed_residuals(), &after);
}

#[test]
fn zero_cargo_has_no_arrivals_and_maximum_clock_is_checked() {
    let g = index();
    let mut ledger = g.project_supply_capacity(&[(1, 2, u64::MAX)]).unwrap();
    let mut zero = ledger
        .dispatch_timed_shipment(&[1, 2], 0, &[1], 100)
        .unwrap();
    assert!(zero.complete());
    assert_eq!(zero.planned_delivery_hour(), None);
    assert_eq!(zero.last_arrived_province(), None);
    assert!(zero.next_arrival().is_none());
    assert!(zero.advance_budgeted(101, 1).unwrap().receipts.is_empty());
    assert_eq!(ledger.residual_capacity(1, 2).unwrap(), Some(u64::MAX));
    let mut maximum = ledger
        .dispatch_timed_shipment(&[1, 2], u64::MAX, &[1], u64::MAX - 1)
        .unwrap();
    let result = maximum.advance_budgeted(u64::MAX, 1).unwrap();
    assert_eq!(result.delivered_quantity, u64::MAX);
    assert_eq!(result.receipts[0].arrive_hour, u64::MAX);
    let mut depleted = ledger
        .dispatch_timed_shipment(&[1, 2], 15, &[1], 5)
        .unwrap();
    assert_eq!(depleted.allocation().shortfall, 15);
    assert!(depleted.complete());
    assert!(depleted.advance_budgeted(7, 1).unwrap().receipts.is_empty());
}

#[test]
#[ignore = "requires original HOI4; set HOI4_DIR"]
fn original_static_rail_route_dispatch_uses_only_supplied_hours_and_budgets() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let world = WorldMap::load(&root).unwrap();
    let topology = Topology::load(&root, &world).unwrap();
    let nav = NavigationGraph::load(&root, &world, &topology).unwrap();
    let snapshot = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let g = LogisticsIndex::from_original(&world, &nav, &snapshot).unwrap();
    let route = [6521, 375, 11219, 11276, 321];
    let budgets: Vec<_> = route
        .windows(2)
        .zip([9, 7, 3, 6])
        .map(|(p, c)| (p[0], p[1], c))
        .collect();
    let mut ledger = g.project_supply_capacity(&budgets).unwrap();
    let mut shipment = ledger
        .dispatch_timed_shipment(&route, 10, &[3, 2, 5, 1], 100)
        .unwrap();
    assert_eq!(
        (
            shipment.allocation().delivered,
            shipment.allocation().shortfall
        ),
        (3, 7)
    );
    assert_eq!(shipment.planned_delivery_hour(), Some(111));
    let first = shipment.advance_budgeted(111, 2).unwrap();
    assert_eq!(first.clock, 105);
    assert_eq!(first.delivered_quantity, 0);
    assert!(!first.reached_horizon);
    let last = shipment.advance_budgeted(111, 2).unwrap();
    assert_eq!(last.clock, 111);
    assert!(last.complete && last.reached_horizon);
    assert_eq!(last.delivered_quantity, 3);
    assert_eq!(
        first
            .receipts
            .iter()
            .chain(&last.receipts)
            .map(|r| r.arrive_hour)
            .collect::<Vec<_>>(),
        [103, 105, 110, 111]
    );
    assert_eq!(ledger.residual_capacity(11219, 11276).unwrap(), Some(0));
}
