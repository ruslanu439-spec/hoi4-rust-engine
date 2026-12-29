use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    production::{
        CreditProgress, LineCredit, NeedAllocationError, ObservedManpowerBook, ProductionBook,
        ProductionKey,
    },
    units::{
        OobCommand, OobProjection, OobResolution, UnitsDataset, parse_definitions_file,
        parse_history_file,
    },
};

fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn fixture(templates: &str, definitions: &str) -> (CountryDataset, UnitsDataset) {
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert(
        "chosen".into(),
        parse_history_file("chosen.txt".into(), templates).unwrap(),
    );
    units.definition_files.insert(
        "subunits".into(),
        parse_definitions_file("common/units/subunits.txt".into(), definitions).unwrap(),
    );
    units.definitions_attempted = 1;
    (countries, units)
}
fn select<'a>(countries: &'a CountryDataset, units: &'a UnitsDataset) -> OobProjection<'a> {
    let OobResolution::Projected(oob) =
        units.project_country_oob(countries, "AAA", OobCommand::Oob, "chosen")
    else {
        panic!("fixture unresolved")
    };
    oob
}

#[test]
fn exact_need_keys_unknown_shortfall_and_atomic_reservation_after_explicit_credit() {
    let (countries, units) = fixture(
        "division_template={name=Good regiments={infantry={x=0 y=0} infantry={x=0 y=1}} support={engineer={x=0 y=0}}} units={division={location=1 division_template=Good}}",
        "sub_units={infantry={manpower=1000 need={infantry_equipment=100}} engineer={manpower=300 need={support_equipment=30 infantry_equipment=10}}}",
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let projection = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let mut book = ProductionBook::new(0);
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("AAA", 5_000).unwrap();
    book.observe_initial_stock(key("AAA", "infantry_equipment"), 500)
        .unwrap();
    book.observe_initial_stock(key("AAA", "infantry_equipment_1"), 1_000)
        .unwrap();
    let assessment = book
        .assess_template_needs(&manpower, "AAA", &projection, 2)
        .unwrap();
    assert_eq!(assessment.manpower.required, Some(4_600));
    let equipment = assessment.equipment.as_ref().unwrap();
    assert_eq!(equipment["infantry_equipment"].required, Some(420));
    assert_eq!(equipment["support_equipment"].required, Some(60));
    assert_eq!(equipment["support_equipment"].available, None);
    assert_eq!(equipment["support_equipment"].shortfall, None);
    assert!(!assessment.can_reserve());
    let before = (book.clone(), manpower.clone());
    assert!(matches!(
        book.reserve_template_needs(&mut manpower, "AAA", &projection, 2),
        Err(NeedAllocationError::NotFulfillable { .. })
    ));
    assert_eq!((book.clone(), manpower.clone()), before);

    book.observe_initial_stock(key("AAA", "support_equipment"), 50)
        .unwrap();
    let assessment = book
        .assess_template_needs(&manpower, "AAA", &projection, 2)
        .unwrap();
    assert_eq!(
        assessment.equipment.as_ref().unwrap()["support_equipment"].shortfall,
        Some(10)
    );
    assert!(!assessment.can_reserve());
    book.add_line(
        "explicit-support",
        key("AAA", "support_equipment"),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    book.apply_slice(
        1,
        &[LineCredit {
            line: "explicit-support",
            credit_milli: 10,
        }],
    )
    .unwrap();
    let line_before = book.line("explicit-support").unwrap().clone();
    let reservation = book
        .reserve_template_needs(&mut manpower, "AAA", &projection, 2)
        .unwrap();
    assert!(reservation.assessment.can_reserve());
    assert_eq!(reservation.manpower_after, Some(400));
    assert_eq!(reservation.equipment_after["infantry_equipment"], Some(80));
    assert_eq!(reservation.equipment_after["support_equipment"], Some(0));
    assert_eq!(
        book.stock_count(&key("AAA", "infantry_equipment_1")),
        Some(1_000)
    );
    assert_eq!(book.stock_count(&key("AAA", "support_equipment")), Some(0));
    assert_eq!(manpower.count("AAA"), Some(400));
    assert_eq!(book.last_hour(), 1);
    assert_eq!(book.line("explicit-support").unwrap(), &line_before);
}

#[test]
fn unresolved_components_mismatch_zero_quantity_and_multiplication_overflow_do_not_commit() {
    let (countries, units) = fixture(
        "division_template={name=A regiments={one={x=0 y=0}}} division_template={name=B regiments={two={x=0 y=0}}} units={division={location=1 division_template=A} division={location=1 division_template=B}}",
        "sub_units={one={manpower=2} two={need={eq=3}}}",
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let a = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let b = units
        .project_template_requirements(&index.placements()[1])
        .unwrap();
    let mut book = ProductionBook::new(0);
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("AAA", 10).unwrap();
    book.observe_initial_stock(key("AAA", "eq"), 10).unwrap();
    let before = (book.clone(), manpower.clone());
    let aa = book.assess_template_needs(&manpower, "AAA", &a, 1).unwrap();
    assert_eq!(aa.manpower.required, Some(2));
    assert_eq!(aa.equipment, None);
    let bb = book.assess_template_needs(&manpower, "AAA", &b, 1).unwrap();
    assert_eq!(bb.manpower.required, None);
    assert_eq!(bb.equipment.as_ref().unwrap()["eq"].required, Some(3));
    for p in [&a, &b] {
        assert!(matches!(
            book.reserve_template_needs(&mut manpower, "AAA", p, 1),
            Err(NeedAllocationError::NotFulfillable { .. })
        ));
    }
    assert!(matches!(
        book.reserve_template_needs(&mut manpower, "BBB", &a, 1),
        Err(NeedAllocationError::CountryMismatch { .. })
    ));
    assert!(matches!(
        book.reserve_template_needs(&mut manpower, "AAA", &a, 0),
        Err(NeedAllocationError::ZeroQuantity)
    ));
    assert!(matches!(
        book.reserve_template_needs(&mut manpower, "AAA", &a, u64::MAX),
        Err(NeedAllocationError::RequirementOverflow { .. })
    ));
    assert!(matches!(
        book.reserve_template_needs(&mut manpower, "AAA", &b, u64::MAX),
        Err(NeedAllocationError::RequirementOverflow { .. })
    ));
    assert_eq!((book, manpower), before);
}

#[test]
fn explicit_zero_need_does_not_create_unknown_inventory_or_manpower_observation() {
    let (countries, units) = fixture(
        "division_template={name=Z regiments={zero={x=0 y=0}}} units={division={location=1 division_template=Z}}",
        "sub_units={zero={manpower=0 need={unused_equipment=0}}}",
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let requirements = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let mut book = ProductionBook::new(0);
    let mut manpower = ObservedManpowerBook::default();
    let before = (book.clone(), manpower.clone());
    let result = book
        .reserve_template_needs(&mut manpower, "AAA", &requirements, 1)
        .unwrap();
    assert_eq!(result.assessment.manpower.required, Some(0));
    assert_eq!(result.assessment.manpower.available, None);
    assert_eq!(result.equipment_after["unused_equipment"], None);
    assert_eq!(result.manpower_after, None);
    assert_eq!((book, manpower), before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_template_exact_declared_requirements_with_synthetic_observed_budgets() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG OOB")
    };
    let index = oob.project_division_placements(map.provinces.keys().copied());
    let projection = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert_eq!(projection.declared_manpower, Some(9000));
    assert_eq!(
        projection.declared_need.as_ref().unwrap()["infantry_equipment"],
        900
    );
    let mut book = ProductionBook::new(0);
    let mut manpower = ObservedManpowerBook::default();
    // Explicit synthetic observations, not actual in-game stockpile or population.
    manpower.observe_initial("ARG", 9000).unwrap();
    book.observe_initial_stock(key("ARG", "infantry_equipment"), 900)
        .unwrap();
    book.observe_initial_stock(key("ARG", "infantry_equipment_1"), 5000)
        .unwrap();
    let reserved = book
        .reserve_template_needs(&mut manpower, "ARG", &projection, 1)
        .unwrap();
    assert_eq!(reserved.manpower_after, Some(0));
    assert_eq!(reserved.equipment_after["infantry_equipment"], Some(0));
    assert_eq!(
        book.stock_count(&key("ARG", "infantry_equipment_1")),
        Some(5000)
    );
    let assessment = book
        .assess_template_needs(&manpower, "ARG", &projection, 1)
        .unwrap();
    assert_eq!(assessment.manpower.shortfall, Some(9000));
    assert_eq!(
        assessment.equipment.unwrap()["infantry_equipment"].shortfall,
        Some(900)
    );

    // Separately verified caller-selected direct variant relations. The
    // archetype stock is explicitly known but cannot cover a missing variant.
    use hoi4_data_engine::{production::Catalog, units::EquipmentNeedSelection};
    let catalog = Catalog::load(&root).unwrap();
    let mapped = projection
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
        .unwrap();
    let mut book = ProductionBook::new(0);
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("ARG", 9000).unwrap();
    book.observe_initial_stock(key("ARG", "infantry_equipment"), 900)
        .unwrap();
    book.observe_initial_stock(key("ARG", "infantry_equipment_0"), 400)
        .unwrap();
    let assessment = book
        .assess_mapped_template_needs(&manpower, "ARG", &mapped, 1)
        .unwrap();
    let equipment = assessment.equipment.as_ref().unwrap();
    assert_eq!(equipment["infantry_equipment_0"].required, Some(400));
    assert_eq!(equipment["infantry_equipment_1"].required, Some(500));
    assert_eq!(equipment["infantry_equipment_1"].available, None);
    assert!(!equipment.contains_key("infantry_equipment"));
    let before = (book.clone(), manpower.clone());
    assert!(matches!(
        book.reserve_mapped_template_needs(&mut manpower, "ARG", &mapped, 1),
        Err(NeedAllocationError::NotFulfillable { .. })
    ));
    assert_eq!((book.clone(), manpower.clone()), before);
    book.observe_initial_stock(key("ARG", "infantry_equipment_1"), 500)
        .unwrap();
    let reserved = book
        .reserve_mapped_template_needs(&mut manpower, "ARG", &mapped, 1)
        .unwrap();
    assert_eq!(reserved.manpower_after, Some(0));
    assert_eq!(reserved.equipment_after["infantry_equipment_0"], Some(0));
    assert_eq!(reserved.equipment_after["infantry_equipment_1"], Some(0));
    assert_eq!(
        book.stock_count(&key("ARG", "infantry_equipment")),
        Some(900)
    );
}
