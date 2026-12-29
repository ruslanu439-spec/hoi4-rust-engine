use hoi4_data_engine::{
    production::{
        Catalog, ConstructionBook, ConstructionCost, ConstructionError, ConstructionKey,
        CreditProgress, FactoryAllocationError, FactoryPoolKey, LineCredit, LineFactoryAllocation,
        ObservedEconomyBook, ObservedEconomyError, ObservedFactoryPool, ObservedManpowerBook,
        ProductionBook, ProductionFactoryKind as K, ProductionKey,
    },
    triggers::{CountryFacts, Scope, TriggerFacts},
};

fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn building() -> ConstructionKey {
    ConstructionKey {
        state: 7,
        building: "road".into(),
    }
}
fn pool(country: &str, observed: u32, usable: u32) -> ObservedFactoryPool {
    let facts = TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some(country.into()),
            military_factories: Some(observed),
            ..Default::default()
        },
        ..Default::default()
    };
    ObservedFactoryPool::from_country_facts(country, &facts, K::Military, usable).unwrap()
}
fn book() -> ObservedEconomyBook {
    let mut p = ProductionBook::new(0);
    let k = key("AAA", "item");
    p.observe_initial_stock(k.clone(), 0).unwrap();
    p.add_line(
        "item",
        k,
        CreditProgress::from_observed_effective_cost(3, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12);
    let k = building();
    c.observe_initial_count(k.clone(), 0).unwrap();
    c.add_line(
        "road",
        k,
        2,
        ConstructionCost::from_observed_effective(5).unwrap(),
    )
    .unwrap();
    ObservedEconomyBook::new(p, c, ObservedManpowerBook::default(), 15).unwrap()
}
fn allocation(n: u32) -> [LineFactoryAllocation<'static>; 1] {
    [LineFactoryAllocation {
        line: "item",
        kind: K::Military,
        assigned: n,
    }]
}
fn credit(n: u64) -> [LineCredit<'static>; 1] {
    [LineCredit {
        line: "item",
        credit_milli: n,
    }]
}
fn construct(n: u64) -> [LineCredit<'static>; 1] {
    [LineCredit {
        line: "road",
        credit_milli: n,
    }]
}

#[test]
fn synchronized_observed_factory_and_construction_drafts_commit_both_or_neither() {
    let mut split = book();
    let p = [pool("AAA", 5, 2)];
    let receipt = split
        .apply_observed_factory_credit_slice(1, &p, &allocation(2), &credit(7), &construct(5))
        .unwrap();
    assert_eq!(
        receipt.factory.pools[&FactoryPoolKey {
            country: "AAA".into(),
            kind: K::Military
        }]
            .assigned_count,
        2
    );
    assert_eq!(receipt.factory.lines["item"].credit_milli, 7);
    assert_eq!(
        receipt.factory.production.stock[&key("AAA", "item")].added,
        2
    );
    assert_eq!(receipt.construction.lines["road"].after_count, 1);
    assert_eq!(receipt.remaining_equipment_budget_milli, 8);
    assert_eq!(receipt.construction.remaining_budget_milli, 7);
    let before = split.clone();
    assert!(matches!(
        split.apply_observed_factory_credit_slice(2, &p, &allocation(2), &credit(2), &construct(6)),
        Err(ObservedEconomyError::Construction(
            ConstructionError::TargetOvershoot { .. }
        ))
    ));
    assert!(matches!(
        split.apply_observed_factory_credit_slice(2, &p, &allocation(3), &credit(2), &construct(5)),
        Err(ObservedEconomyError::Factory(
            FactoryAllocationError::AssignedExceedsUsable { .. }
        ))
    ));
    assert!(matches!(
        split.apply_observed_factory_credit_slice(2, &p, &allocation(0), &credit(2), &construct(5)),
        Err(ObservedEconomyError::Factory(
            FactoryAllocationError::PositiveCreditWithoutFactories { .. }
        ))
    ));
    assert!(matches!(
        split.apply_observed_factory_credit_slice(2, &p, &allocation(2), &credit(9), &construct(5)),
        Err(ObservedEconomyError::InsufficientEquipmentBudget { .. })
    ));
    assert_eq!(split, before);
    split
        .apply_observed_factory_credit_slice(2, &p, &allocation(1), &credit(2), &construct(5))
        .unwrap();
    let mut combined = book();
    combined
        .apply_observed_factory_credit_slice(2, &p, &allocation(1), &credit(9), &construct(10))
        .unwrap();
    assert_eq!(split, combined);
    assert_eq!(split.production().stock_count(&key("AAA", "item")), Some(3));
    assert_eq!(split.construction().count(&building()), Some(2));
    assert_eq!(split.remaining_equipment_budget_milli(), 6);
    assert_eq!(split.construction().remaining_budget_milli(), 2);
    assert_eq!(split.last_hour(), 2);
    // Pool is only an input observation, not durable or consumed.
    assert_eq!(p[0].usable_count(), 2);
}

#[test]
fn current_hour_explicit_reservation_still_uses_only_observed_scenario_counts() {
    use hoi4_data_engine::{
        country::{CountryDataset, read_country_snapshot},
        history::Date,
        units::{
            OobCommand, OobResolution, UnitsDataset, parse_definitions_file, parse_history_file,
        },
    };
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert("chosen".into(),parse_history_file("chosen.txt".into(),"division_template={name=T regiments={one={x=0 y=0}}} units={division={location=1 division_template=T}}").unwrap());
    units.definition_files.insert(
        "one".into(),
        parse_definitions_file(
            "common/units/one.txt".into(),
            "sub_units={one={manpower=2 need={item=3}}}",
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    let OobResolution::Projected(source) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "chosen")
    else {
        panic!("unresolved")
    };
    let placements = source.project_division_placements([1]);
    let req = units
        .project_template_requirements(&placements.placements()[0])
        .unwrap();
    let mut p = ProductionBook::new(0);
    let k = key("AAA", "item");
    p.observe_initial_stock(k.clone(), 0).unwrap();
    p.add_line(
        "item",
        k.clone(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 2);
    let b = building();
    c.observe_initial_count(b.clone(), 0).unwrap();
    c.add_line(
        "road",
        b,
        1,
        ConstructionCost::from_observed_effective(1).unwrap(),
    )
    .unwrap();
    let mut man = ObservedManpowerBook::default();
    man.observe_initial("AAA", 2).unwrap();
    let mut scenario = ObservedEconomyBook::new(p, c, man, 5).unwrap();
    scenario
        .apply_observed_factory_credit_slice(
            1,
            &[pool("AAA", 2, 1)],
            &allocation(1),
            &credit(3),
            &construct(1),
        )
        .unwrap();
    let before_line = scenario.production().line("item").unwrap().clone();
    let before_construction = scenario.construction().clone();
    scenario.reserve_template_needs("AAA", &req, 1).unwrap();
    assert_eq!(scenario.production().stock_count(&k), Some(0));
    assert_eq!(scenario.manpower().count("AAA"), Some(0));
    assert_eq!(scenario.production().line("item").unwrap(), &before_line);
    assert_eq!(scenario.construction(), &before_construction);
    assert_eq!(scenario.remaining_equipment_budget_milli(), 2);
    assert_eq!(scenario.last_hour(), 1);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_train_and_infrastructure_raw_costs_in_synchronized_factory_slice() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let train = key("GER", "train_equipment_1");
    let infra = ConstructionKey {
        state: 64,
        building: "infrastructure".into(),
    };
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(train.clone(), 0).unwrap();
    p.add_line(
        "train",
        train.clone(),
        CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12_000_000);
    c.observe_initial_count(infra.clone(), 1).unwrap();
    c.add_line(
        "infra",
        infra.clone(),
        3,
        ConstructionCost::from_catalog_building_base(&catalog, "infrastructure").unwrap(),
    )
    .unwrap();
    let mut scenario =
        ObservedEconomyBook::new(p, c, ObservedManpowerBook::default(), 200_000).unwrap();
    let receipt = scenario
        .apply_observed_factory_credit_slice(
            24,
            &[pool("GER", 5, 2)],
            &[LineFactoryAllocation {
                line: "train",
                kind: K::Military,
                assigned: 2,
            }],
            &[LineCredit {
                line: "train",
                credit_milli: 140_000,
            }],
            &[LineCredit {
                line: "infra",
                credit_milli: 12_000_000,
            }],
        )
        .unwrap();
    assert_eq!(receipt.factory.lines["train"].credit_milli, 140_000);
    assert_eq!(scenario.production().stock_count(&train), Some(2));
    assert_eq!(
        scenario
            .production()
            .line("train")
            .unwrap()
            .residual_milli(),
        0
    );
    assert_eq!(scenario.construction().count(&infra), Some(3));
    assert_eq!(scenario.remaining_equipment_budget_milli(), 60_000);
    assert_eq!(scenario.construction().remaining_budget_milli(), 0);
    assert_eq!(scenario.last_hour(), 24);
}
