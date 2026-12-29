use hoi4_data_engine::{
    WorldMap,
    country::CountryDataset,
    history::Date,
    navigation::{NavigationGraph, PathLayer},
    production::{
        Catalog, ConstructionBook, ConstructionCost, ConstructionKey, CreditProgress, LineCredit,
        ObservedEconomyBook, ObservedManpowerBook, ProductionBook, ProductionKey,
    },
    topology::Topology,
    units::{
        EquipmentNeedSelection, OobCommand, OobResolution, ReservedUnitMovementSelection,
        UnitMovementSelection, UnitsDataset,
    },
};
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_arg -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("Expected exactly one original installation path.");
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    println!(
        "Read-only original declarations; all initial counts, credits, and travel hours below are synthetic caller inputs."
    );

    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).expect("country history");
    let units = UnitsDataset::load(&root).expect("unit definitions");
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("expected the selected ARG declaration");
    };
    let map = WorldMap::load(&root).expect("world map");
    let topology = Topology::load(&root, &map).expect("topology");
    let graph = NavigationGraph::load(&root, &map, &topology).expect("navigation graph");
    let index = oob.project_division_placements(map.provinces.keys().copied());
    let placement = index
        .placement_by_path(&[3, 0])
        .expect("selected declaration");
    let requirements = units
        .project_template_requirements(placement)
        .expect("template requirements");
    let catalog = Catalog::load(&root).expect("production declarations");
    let mapped = requirements
        .map_exact_equipment_needs(
            &catalog,
            &[
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: "infantry_equipment_0",
                    quantity: 400,
                },
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: "infantry_equipment_1",
                    quantity: 500,
                },
            ],
        )
        .expect("verified exact mapping");

    let key0 = ProductionKey {
        country: "ARG".into(),
        equipment: "infantry_equipment_0".into(),
    };
    let key1 = ProductionKey {
        country: "ARG".into(),
        equipment: "infantry_equipment_1".into(),
    };
    // The first cost is explicitly supplied, not inferred through inheritance.
    let line0 = CreditProgress::from_observed_effective_cost(430, 0).expect("synthetic cost");
    let line1 = CreditProgress::from_catalog_equipment_cost(&catalog, "infantry_equipment_1", 0)
        .expect("direct raw declared cost");
    let credit0 = line0.unit_cost_milli().checked_mul(400).expect("credit");
    let credit1 = line1.unit_cost_milli().checked_mul(500).expect("credit");
    let budget = credit0.checked_add(credit1).expect("equipment budget");
    let mut production = ProductionBook::new(0);
    production
        .observe_initial_stock(key0.clone(), 0)
        .expect("observed stock");
    production
        .observe_initial_stock(key1.clone(), 0)
        .expect("observed stock");
    production
        .add_line("variant0", key0.clone(), line0)
        .expect("line");
    production
        .add_line("variant1", key1.clone(), line1)
        .expect("line");

    let state = map.province_to_state[&placement.province()];
    let infra = ConstructionKey {
        state,
        building: "infrastructure".into(),
    };
    let infra_cost = ConstructionCost::from_catalog_building_base(&catalog, "infrastructure")
        .expect("direct raw building cost");
    let building_credit = infra_cost.unit_cost_milli();
    let mut construction = ConstructionBook::new(0, building_credit);
    construction
        .observe_initial_count(infra.clone(), 1)
        .expect("synthetic building count");
    construction
        .add_line("infra", infra.clone(), 2, infra_cost)
        .expect("construction line");
    let mut manpower = ObservedManpowerBook::default();
    manpower
        .observe_initial("ARG", 9000)
        .expect("synthetic manpower");
    let mut economy = ObservedEconomyBook::new(production, construction, manpower, budget)
        .expect("aligned ledgers");

    economy
        .apply_credit_slice(
            24,
            &[
                LineCredit {
                    line: "variant0",
                    credit_milli: credit0,
                },
                LineCredit {
                    line: "variant1",
                    credit_milli: credit1,
                },
            ],
            &[LineCredit {
                line: "infra",
                credit_milli: building_credit,
            }],
        )
        .expect("atomic explicit credit slice");

    println!(
        "Hour {}: explicit credits yield variant stock {:?}/{:?}; construction count {:?} in state {}.",
        economy.last_hour(),
        economy.production().stock_count(&key0),
        economy.production().stock_count(&key1),
        economy.construction().count(&infra),
        state
    );
    assert_eq!(economy.production().stock_count(&key0), Some(400));
    assert_eq!(economy.production().stock_count(&key1), Some(500));
    assert_eq!(economy.construction().count(&infra), Some(2));

    // The example explicitly selects one verified adjacent land province.
    let neighbor = graph
        .neighbors(placement.province())
        .expect("neighbors")
        .iter()
        .filter(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .map(|n| n.province)
        .min()
        .expect("adjacent land province");
    let mut roster = economy
        .reserve_and_plan_movement(
            &units,
            &graph,
            vec![ReservedUnitMovementSelection {
                motion: UnitMovementSelection {
                    placement: *placement,
                    layer: PathLayer::PhysicalExcludingDeclaredImpassable,
                    route: vec![placement.province(), neighbor],
                    travel_hours: vec![3],
                    start_hour: 24,
                },
                mapped: &mapped,
            }],
        )
        .expect("atomic reservation and route validation");

    println!(
        "Hour {}: named declared unit reserved; remaining manpower {:?}; exact stocks {:?}/{:?}.",
        roster.reservation_hour(),
        economy.manpower().count("ARG"),
        economy.production().stock_count(&key0),
        economy.production().stock_count(&key1)
    );
    assert_eq!(economy.manpower().count("ARG"), Some(0));
    assert_eq!(economy.production().stock_count(&key0), Some(0));
    assert_eq!(economy.production().stock_count(&key1), Some(0));
    let receipts = roster.advance_budgeted(27, 1).expect("movement projection");
    assert!(receipts.roster_complete);
    println!(
        "Hour {}: explicit adjacent route {} -> {} completed (synthetic 3h travel time).",
        receipts.receipts[0].arrival.arrive_hour,
        receipts.receipts[0].arrival.from,
        receipts.receipts[0].arrival.to
    );
    assert_eq!(economy.last_hour(), 24);
    println!(
        "Economy clock stays at 24. No original game tick, unit spawning, game rate, or campaign equivalence is claimed."
    );
}
