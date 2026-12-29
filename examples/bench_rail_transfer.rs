use hoi4_data_engine::{
    Province, Raster, WorldMap,
    country::CountrySnapshot,
    history::{Date, Snapshot, read_state_snapshot},
    logistics::LogisticsIndex,
    navigation::NavigationGraph,
    production::{ProductionBook, ProductionKey},
    runtime::RuntimeWorld,
    topology::{Railway, Topology},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Instant,
};

// Completely synthetic isolated workload: not a HOI4 game/tick benchmark.
const UNRELATED: u32 = 20_000;
const TRANSFERS: u64 = 200;
const ROUNDS: usize = 3;

fn key(country: &str, equipment: impl Into<String>) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}

fn main() {
    let ids = 1..=UNRELATED + 3;
    let topology = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![Railway {
            level: 1,
            provinces: ids.clone().collect(),
        }],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
    let map = WorldMap {
        provinces: ids
            .clone()
            .map(|id| {
                (
                    id,
                    Province {
                        id,
                        rgb: [0, 0, 0],
                        kind: "land".into(),
                        coastal: false,
                        terrain: "synthetic".into(),
                        continent: 1,
                    },
                )
            })
            .collect(),
        states: BTreeMap::new(),
        province_to_state: HashMap::from([(1, 10), (2, 20), (3, 30)]),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[0, 0, 0]],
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
    let index = LogisticsIndex::from_original(&map, &nav, &snapshot).unwrap();
    let mut world = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        world.insert_country(tag, &CountrySnapshot::default());
    }
    for (id, owner) in [(10, "AAA"), (20, "CCC"), (30, "BBB")] {
        world.insert_state(
            &read_state_snapshot(
                &format!("state={{id={id} history={{owner={owner}}}}}"),
                Date(1936, 1, 1),
            )
            .unwrap(),
        );
    }
    let budgets: Vec<_> = (1..UNRELATED + 3).map(|i| (i, i + 1, TRANSFERS)).collect();
    let source = key("AAA", "item");
    let dest = key("BBB", "item");
    let mut times = Vec::new();
    for _ in 0..ROUNDS {
        let mut book = ProductionBook::new(0);
        book.observe_initial_stock(source.clone(), TRANSFERS)
            .unwrap();
        book.observe_initial_stock(dest.clone(), 3).unwrap();
        for i in 0..UNRELATED {
            book.observe_initial_stock(key("AAA", format!("unrelated_{i:05}")), u64::from(i))
                .unwrap();
        }
        let mut capacity = index.project_supply_capacity(&budgets).unwrap();
        let start = Instant::now();
        for i in 0..TRANSFERS {
            let hour = i * 2;
            let mut shipment = capacity
                .dispatch_equipment_transfer(
                    &world,
                    &mut book,
                    &source,
                    &dest,
                    1,
                    &[1, 2, 3],
                    &[1, 1],
                    hour,
                )
                .unwrap();
            book.apply_slice(hour + 2, &[]).unwrap();
            let result = shipment
                .advance_budgeted(&world, &mut book, hour + 2, 2)
                .unwrap();
            assert_eq!(result.import.unwrap().destination_after, 4 + i);
        }
        times.push(start.elapsed().as_secs_f64() * 1000.);
        assert_eq!(book.stock_count(&source), Some(0));
        assert_eq!(book.stock_count(&dest), Some(TRANSFERS + 3));
        assert_eq!(book.pending_stock_escrow_count(), 0);
        assert_eq!(
            book.stock_count(&key("AAA", "unrelated_19999")),
            Some(19999)
        );
        assert_eq!(capacity.residual_capacity(1, 2).unwrap(), Some(0));
        assert_eq!(capacity.residual_capacity(2, 3).unwrap(), Some(0));
        assert_eq!(
            capacity
                .residual_capacity(UNRELATED + 2, UNRELATED + 3)
                .unwrap(),
            Some(TRANSFERS)
        );
    }
    times.sort_by(f64::total_cmp);
    println!(
        "SYNTHETIC_RAIL_BENCH stock_keys={} capacity_edges={} transfers={} rounds={} times_ms={:?} median_ms={:.3}",
        UNRELATED + 2,
        budgets.len(),
        TRANSFERS,
        ROUNDS,
        times,
        times[ROUNDS / 2]
    );
    println!(
        "Setup excluded; count and capacity invariants verified. This is not original HOI4 tick performance."
    );
}
