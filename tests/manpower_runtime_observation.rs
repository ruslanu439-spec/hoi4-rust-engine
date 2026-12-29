use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, CountrySnapshot},
    history::Date,
    production::{
        Catalog, ManpowerObservationError as E, NeedAllocationError, ObservedManpowerBook,
        ProductionBook, ProductionKey,
    },
    runtime::RuntimeWorld,
    script::parse,
    triggers::Scope,
    units::*,
};
use std::collections::BTreeMap;

fn world() -> RuntimeWorld {
    let mut world = RuntimeWorld::default();
    for (tag, count) in [
        ("AAA", Some(11)),
        ("BBB", Some(0)),
        ("CCC", None),
        ("DDD", Some(u64::MAX)),
    ] {
        world.insert_country(tag, &CountrySnapshot::default());
        world
            .countries
            .get_mut(tag)
            .unwrap()
            .triggers
            .country
            .manpower = count;
    }
    world
}

#[test]
fn selected_known_observations_are_atomic_one_time_and_not_synchronized() {
    let mut world = world();
    let mut book = ObservedManpowerBook::default();
    book.observe_initial("ZZZ", 18).unwrap();
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA", "BBB", "DDD"])
            .unwrap(),
        BTreeMap::from([
            ("AAA".into(), 11),
            ("BBB".into(), 0),
            ("DDD".into(), u64::MAX)
        ])
    );
    assert_eq!(book.count("AAA"), Some(11));
    assert_eq!(book.count("BBB"), Some(0));
    assert_eq!(book.count("DDD"), Some(u64::MAX));
    assert_eq!(book.count("CCC"), None);
    assert_eq!(book.count("ZZZ"), Some(18));
    let before = book.clone();
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA"]),
        Err(E::AlreadyObserved {
            country: "AAA".into(),
            existing: 11,
            runtime: 11
        })
    );
    world
        .countries
        .get_mut("AAA")
        .unwrap()
        .triggers
        .country
        .manpower = Some(500);
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA"]),
        Err(E::AlreadyObserved {
            country: "AAA".into(),
            existing: 11,
            runtime: 500
        })
    );
    assert_eq!(book, before);
    assert_eq!(world.countries["AAA"].triggers.country.manpower, Some(500));
    assert!(
        book.observe_initial_from_runtime(&world, &[])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn missing_unknown_bad_scope_identity_or_duplicate_never_partially_import() {
    let mut world = world();
    let mut book = ObservedManpowerBook::default();
    book.observe_initial("ZZZ", 42).unwrap();
    let before = book.clone();
    for (tags, error) in [
        (
            vec!["AAA", "AAA"],
            E::DuplicateSelection {
                country: "AAA".into(),
            },
        ),
        (
            vec!["AAA", "CCC"],
            E::UnknownManpower {
                country: "CCC".into(),
            },
        ),
        (
            vec!["AAA", "EEE"],
            E::MissingCountry {
                country: "EEE".into(),
            },
        ),
        (
            vec!["AAA", "bbb"],
            E::InvalidCountry {
                country: "bbb".into(),
            },
        ),
    ] {
        assert_eq!(book.observe_initial_from_runtime(&world, &tags), Err(error));
        assert_eq!(book, before);
    }
    world.countries.get_mut("BBB").unwrap().triggers.scope = Scope::State;
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA", "BBB"]),
        Err(E::WrongScope {
            country: "BBB".into(),
            observed: Scope::State
        })
    );
    world.countries.get_mut("BBB").unwrap().triggers.scope = Scope::Country;
    world.countries.get_mut("BBB").unwrap().triggers.country.tag = Some("CCC".into());
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA", "BBB"]),
        Err(E::IdentityMismatch {
            country: "BBB".into(),
            observed: Some("CCC".into())
        })
    );
    world.countries.get_mut("BBB").unwrap().triggers.country.tag = None;
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA", "BBB"]),
        Err(E::IdentityMismatch {
            country: "BBB".into(),
            observed: None
        })
    );
    assert_eq!(book, before);
    book.observe_initial("BBB", 0).unwrap();
    let before = book.clone();
    world.countries.get_mut("BBB").unwrap().triggers.country.tag = Some("BBB".into());
    assert_eq!(
        book.observe_initial_from_runtime(&world, &["AAA", "BBB"]),
        Err(E::AlreadyObserved {
            country: "BBB".into(),
            existing: 0,
            runtime: 0
        })
    );
    assert_eq!(book, before);
    assert_eq!(book.count("AAA"), None);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_template_reserves_once_from_explicit_runtime_manpower_snapshot() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG OOB")
    };
    let placements = oob.project_division_placements(map.provinces.keys().copied());
    let req = units
        .project_template_requirements(placements.placement_by_path(&[3, 0]).unwrap())
        .unwrap();
    let cat = Catalog::load(&root).unwrap();
    assert_eq!(req.declared_manpower, Some(9000));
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
    let mut world = RuntimeWorld::default();
    world.insert_country("ARG", &countries.snapshots["ARG"]);
    assert_eq!(world.countries["ARG"].triggers.country.manpower, None);
    let mut men = ObservedManpowerBook::default();
    assert_eq!(
        men.observe_initial_from_runtime(&world, &["ARG"]),
        Err(E::UnknownManpower {
            country: "ARG".into()
        })
    );
    // Independent synthetic runtime manpower/effect and inventory observations.
    world
        .countries
        .get_mut("ARG")
        .unwrap()
        .triggers
        .country
        .manpower = Some(8000);
    let effects = parse("add_manpower=1000").unwrap();
    assert!(world.execute_country("ARG", &effects).unwrap().complete());
    assert_eq!(world.countries["ARG"].triggers.country.manpower, Some(9000));
    assert_eq!(men.count("ARG"), None);
    let mut production = ProductionBook::new(0);
    for (equipment, n) in [("infantry_equipment_0", 400), ("infantry_equipment_1", 500)] {
        production
            .observe_initial_stock(
                ProductionKey {
                    country: "ARG".into(),
                    equipment: equipment.into(),
                },
                n,
            )
            .unwrap();
    }
    assert!(matches!(
        production.reserve_mapped_template_needs(&mut men, "ARG", &mapped, 1),
        Err(NeedAllocationError::NotFulfillable { .. })
    ));
    assert_eq!(
        men.observe_initial_from_runtime(&world, &["ARG"]).unwrap()["ARG"],
        9000
    );
    let reserved = production
        .reserve_mapped_template_needs(&mut men, "ARG", &mapped, 1)
        .unwrap();
    assert_eq!(reserved.manpower_after, Some(0));
    assert_eq!(reserved.equipment_after["infantry_equipment_0"], Some(0));
    assert_eq!(reserved.equipment_after["infantry_equipment_1"], Some(0));
    assert_eq!(world.countries["ARG"].triggers.country.manpower, Some(9000));
    assert!(
        world
            .execute_country("ARG", &parse("add_manpower=100").unwrap())
            .unwrap()
            .complete()
    );
    assert_eq!(world.countries["ARG"].triggers.country.manpower, Some(9100));
    assert_eq!(
        men.observe_initial_from_runtime(&world, &["ARG"]),
        Err(E::AlreadyObserved {
            country: "ARG".into(),
            existing: 0,
            runtime: 9100
        })
    );
    assert_eq!(men.count("ARG"), Some(0));
    assert!(matches!(
        production.reserve_mapped_template_needs(&mut men, "ARG", &mapped, 1),
        Err(NeedAllocationError::NotFulfillable { .. })
    ));
}
