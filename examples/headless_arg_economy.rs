use hoi4_data_engine::{
    WorldMap,
    country::CountryDataset,
    history::Date,
    navigation::{NavigationGraph, PathLayer},
    production::*,
    topology::Topology,
    triggers::{CountryFacts, Scope, TriggerFacts},
    units::*,
};

fn key(item: &str) -> ProductionKey {
    ProductionKey {
        country: "ARG".into(),
        equipment: item.into(),
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_arg_economy -- <installation>");
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    let root = std::path::PathBuf::from(root);
    println!(
        "Read-only original ARG_1936 declarations. All stock, manpower, factory counts, budgets, credits, building counts and durations below are explicit synthetic inputs; no actual game rates or deployment."
    );
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG OOB missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let topology = Topology::load(&root, &map).unwrap();
    let graph = NavigationGraph::load(&root, &map, &topology).unwrap();
    let placements = oob.project_division_placements(map.provinces.keys().copied());
    let p = placements.placement_by_path(&[3, 0]).unwrap();
    let req = units.project_template_requirements(p).unwrap();
    let cat = Catalog::load(&root).unwrap();
    assert_eq!(req.declared_manpower, Some(9000));
    assert_eq!(
        req.declared_need.as_ref().unwrap()["infantry_equipment"],
        900
    );
    println!(
        "original ARG declaration {:?}: province={}, manpower={}, infantry_equipment={}",
        p.declaration().path,
        p.province(),
        req.declared_manpower.unwrap(),
        req.declared_need.as_ref().unwrap()["infantry_equipment"]
    );
    let mapped = req
        .map_exact_equipment_needs(
            &cat,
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
        .unwrap();
    // These are explicit independent scenario observations, not original game
    // stock, factory usability, building counts, IC credits or travel times.
    let mut prod = ProductionBook::new(0);
    for (name, n) in [
        ("infantry_equipment_0", 400),
        ("infantry_equipment_1", 0),
        ("infantry_equipment", 900),
    ] {
        prod.observe_initial_stock(key(name), n).unwrap();
    }
    let progress =
        CreditProgress::from_catalog_equipment_cost(&cat, "infantry_equipment_1", 0).unwrap();
    assert_eq!(progress.unit_cost_milli(), 500);
    println!(
        "original direct equipment cost={} milli-IC per numeric item",
        progress.unit_cost_milli()
    );
    println!("equipment cost evidence: {:?}", progress.cost_basis());
    prod.add_line("arms", key("infantry_equipment_1"), progress)
        .unwrap();
    let mut men = ObservedManpowerBook::default();
    men.observe_initial("ARG", 9000).unwrap();
    let state = map.province_to_state[&p.province()];
    let b = ConstructionKey {
        state,
        building: "infrastructure".into(),
    };
    let mut construction = ConstructionBook::new(0, 6_000_000);
    construction.observe_initial_count(b.clone(), 1).unwrap();
    let infra_cost = ConstructionCost::from_catalog_building_base(&cat, "infrastructure").unwrap();
    assert_eq!(infra_cost.unit_cost_milli(), 6_000_000);
    println!(
        "original direct infrastructure cost={} milli-IC; evidence: {:?}",
        infra_cost.unit_cost_milli(),
        infra_cost.basis()
    );
    construction
        .add_line("infra", b.clone(), 2, infra_cost)
        .unwrap();
    let mut economy = ObservedEconomyBook::new(prod, construction, men, 250_000).unwrap();
    let neighbor = graph
        .neighbors(p.province())
        .unwrap()
        .iter()
        .find(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .unwrap()
        .province;
    let selection = || ReservedUnitMovementSelection {
        motion: UnitMovementSelection {
            placement: *p,
            layer: PathLayer::PhysicalExcludingDeclaredImpassable,
            route: vec![p.province(), neighbor],
            travel_hours: vec![3],
            start_hour: 1,
        },
        mapped: &mapped,
    };
    println!(
        "synthetic start: hour=0, variant0=400, variant1=0, manpower=9000, infrastructure count=1 state={state}, category stock=900"
    );
    let before = economy.clone();
    assert!(matches!(
        economy.reserve_and_plan_movement(&units, &graph, vec![selection()]),
        Err(ReservedUnitMovementError::Allocation { selection: 0, .. })
    ));
    assert_eq!(economy, before);
    println!("reservation before production rejected; complete economy ledger unchanged");
    let facts = TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("ARG".into()),
            military_factories: Some(5),
            ..Default::default()
        },
        ..Default::default()
    };
    let pool =
        ObservedFactoryPool::from_country_facts("ARG", &facts, ProductionFactoryKind::Military, 2)
            .unwrap();
    let receipt = economy
        .apply_observed_factory_credit_slice(
            1,
            &[pool],
            &[LineFactoryAllocation {
                line: "arms",
                kind: ProductionFactoryKind::Military,
                assigned: 2,
            }],
            &[LineCredit {
                line: "arms",
                credit_milli: 250_000,
            }],
            &[LineCredit {
                line: "infra",
                credit_milli: 6_000_000,
            }],
        )
        .unwrap();
    assert_eq!(
        economy
            .production()
            .stock_count(&key("infantry_equipment_1")),
        Some(500)
    );
    assert_eq!(economy.construction().count(&b), Some(2));
    println!(
        "synthetic hour={} factory count=5 usable=2 assigned=2, explicit equipment credit={}, stock variant1=500; explicit construction credit={}, infrastructure=2",
        receipt.end_hour, receipt.equipment_budget_used_milli, 6_000_000
    );
    println!(
        "remaining independent budgets: equipment={}, construction={}",
        economy.remaining_equipment_budget_milli(),
        economy.construction().remaining_budget_milli()
    );
    let before_line = economy.production().line("arms").unwrap().clone();
    let mut roster = economy
        .reserve_and_plan_movement(&units, &graph, vec![selection()])
        .unwrap();
    assert_eq!(roster.reservation_hour(), 1);
    assert_eq!(roster.reservations()[0].declaration_path, [3, 0]);
    assert_eq!(economy.manpower().count("ARG"), Some(0));
    assert_eq!(
        economy
            .production()
            .stock_count(&key("infantry_equipment_0")),
        Some(0)
    );
    assert_eq!(
        economy
            .production()
            .stock_count(&key("infantry_equipment_1")),
        Some(0)
    );
    assert_eq!(
        economy.production().stock_count(&key("infantry_equipment")),
        Some(900)
    );
    assert_eq!(economy.production().line("arms").unwrap(), &before_line);
    assert_eq!(economy.remaining_equipment_budget_milli(), 0);
    assert_eq!(economy.construction().remaining_budget_milli(), 0);
    assert_eq!(economy.last_hour(), 1);
    println!(
        "exact reservation hour=1: 400 variant0 + 500 variant1 + 9000 manpower debited, all three balances=0; category stock=900 unchanged"
    );
    let before = economy.clone();
    let batch = roster.advance_budgeted(4, 1).unwrap();
    assert!(batch.roster_complete);
    assert_eq!(
        (batch.receipts[0].arrival.from, batch.receipts[0].arrival.to),
        (12364, neighbor)
    );
    assert_eq!(p.province(), 12364);
    assert_eq!(economy, before);
    println!(
        "caller-selected static route {} -> {} arrives at hour=4 (duration 3); economy remains hour=1, original declaration unchanged",
        12364, neighbor
    );
    println!(
        "PASS: all exact assertions; no game-unit spawn, production formula or real movement time inferred."
    );
}
