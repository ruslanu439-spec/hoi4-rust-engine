use hoi4_data_engine::{
    country::CountrySnapshot,
    history::Date,
    interactive_economy::{
        EconomyInspectionError as E, EquipmentBucketQuery, MAX_EQUIPMENT_BUCKET_QUERIES,
        inspect_country_economy,
    },
    production::{Catalog, Kind},
    runtime::RuntimeWorld,
    triggers::Scope,
};
fn query<'a>(equipment: &'a str, producer: &'a str) -> EquipmentBucketQuery<'a> {
    EquipmentBucketQuery {
        equipment,
        producer,
    }
}
fn fixture() -> (RuntimeWorld, Catalog) {
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    let c = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={base={is_archetype=yes} v0={archetype=base} v1={archetype=base}}",
    );
    (w, c)
}

#[test]
fn exact_country_facts_and_producer_buckets_preserve_unknown_zero_and_independence() {
    let (mut w, c) = fixture();
    let f = &mut w.countries.get_mut("AAA").unwrap().triggers.country;
    f.manpower = Some(0);
    f.military_factories = Some(12);
    f.naval_factories = Some(0);
    f.fuel = Some(11.5);
    f.fuel_ratio = Some(0.2);
    f.divisions = Some(3);
    w.observe_confirmed_equipment_stock_bucket(&c, "AAA", "v0", "BBB", 0, true)
        .unwrap();
    w.observe_confirmed_equipment_stock_bucket(&c, "AAA", "v0", "CCC", 19, true)
        .unwrap();
    w.observe_confirmed_equipment_stock_bucket(&c, "BBB", "v0", "BBB", 88, true)
        .unwrap();
    let report = inspect_country_economy(
        &w,
        &c,
        "AAA",
        &[query("v0", "BBB"), query("v0", "CCC"), query("v1", "BBB")],
    )
    .unwrap();
    assert_eq!(report.tag, "AAA");
    assert_eq!(report.manpower, Some(0));
    assert_eq!(report.total_factories, None);
    assert_eq!(report.civilian_factories, None);
    assert_eq!(report.military_factories, Some(12));
    assert_eq!(report.naval_factories, Some(0));
    assert_eq!(report.research_slots, None);
    assert_eq!(report.divisions, Some(3));
    assert_eq!(report.fuel, Some(11.5));
    assert_eq!(report.fuel_ratio, Some(0.2));
    assert_eq!(report.buckets.len(), 3);
    for (i, (producer, variant, count)) in [
        ("BBB", "v0", Some(0)),
        ("CCC", "v0", Some(19)),
        ("BBB", "v1", None),
    ]
    .into_iter()
    .enumerate()
    {
        let b = &report.buckets[i];
        assert_eq!(b.producer, producer);
        assert_eq!(b.equipment.variant.id, variant);
        assert_eq!(b.equipment.archetype.id, "base");
        assert_eq!(b.equipment.variant.source_path, "equipment.txt");
        assert_eq!(b.quantity, count);
    }
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[])
            .unwrap()
            .buckets
            .len(),
        0
    );
    assert_eq!(
        w.countries["AAA"].equipment_stock_bucket("v0", "BBB"),
        Some(0)
    );
    assert_eq!(
        w.countries["AAA"].equipment_stock_bucket("v0", "CCC"),
        Some(19)
    );
    assert_eq!(
        w.countries["BBB"].equipment_stock_bucket("v0", "BBB"),
        Some(88)
    );
}

#[test]
fn scope_identity_bounds_invalid_numbers_and_exact_bucket_choices_reject() {
    let (mut w, c) = fixture();
    assert_eq!(
        inspect_country_economy(&w, &c, "ROOT", &[]),
        Err(E::InvalidCountryTag { tag: "ROOT".into() })
    );
    assert_eq!(
        inspect_country_economy(&w, &c, "ZZZ", &[]),
        Err(E::MissingOrInvalidCountry { tag: "ZZZ".into() })
    );
    w.countries.get_mut("AAA").unwrap().triggers.scope = Scope::State;
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[]),
        Err(E::MissingOrInvalidCountry { tag: "AAA".into() })
    );
    w.countries.get_mut("AAA").unwrap().triggers.scope = Scope::Country;
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("BBB".into());
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[]),
        Err(E::MissingOrInvalidCountry { tag: "AAA".into() })
    );
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("AAA".into());
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[query("v0", "zzz")]),
        Err(E::InvalidCountryTag { tag: "zzz".into() })
    );
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[query("v0", "ZZZ")]),
        Err(E::MissingOrInvalidCountry { tag: "ZZZ".into() })
    );
    assert_eq!(
        inspect_country_economy(&w, &c, "AAA", &[query("v0", "BBB"), query("v0", "BBB")]),
        Err(E::DuplicateBucket {
            equipment: "v0".into(),
            producer: "BBB".into()
        })
    );
    assert!(matches!(
        inspect_country_economy(&w, &c, "AAA", &[query("base", "BBB")]),
        Err(E::UnverifiedEquipment { .. })
    ));
    assert!(matches!(
        inspect_country_economy(&w, &c, "AAA", &[query("missing", "BBB")]),
        Err(E::UnverifiedEquipment { .. })
    ));
    assert_eq!(
        inspect_country_economy(
            &w,
            &c,
            "AAA",
            &vec![query("v0", "BBB"); MAX_EQUIPMENT_BUCKET_QUERIES + 1]
        ),
        Err(E::TooManyBuckets {
            requested: MAX_EQUIPMENT_BUCKET_QUERIES + 1,
            limit: MAX_EQUIPMENT_BUCKET_QUERIES
        })
    );
    for invalid in [f64::NAN, f64::INFINITY, -1.0] {
        w.countries.get_mut("AAA").unwrap().triggers.country.fuel = Some(invalid);
        assert_eq!(
            inspect_country_economy(&w, &c, "AAA", &[]),
            Err(E::InvalidObservedFuel)
        );
    }
    w.countries.get_mut("AAA").unwrap().triggers.country.fuel = None;
    for invalid in [f64::NAN, -0.1, 1.1] {
        w.countries
            .get_mut("AAA")
            .unwrap()
            .triggers
            .country
            .fuel_ratio = Some(invalid);
        assert_eq!(
            inspect_country_economy(&w, &c, "AAA", &[]),
            Err(E::InvalidObservedFuelRatio)
        );
    }
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_fin_country_inspection_never_infers_current_stock_or_working_factories() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let catalog = Catalog::load(&root).unwrap();
    let report = inspect_country_economy(
        &world,
        &catalog,
        "FIN",
        &[
            query("infantry_equipment_1", "SWE"),
            query("infantry_equipment_1", "FIN"),
        ],
    )
    .unwrap();
    assert_eq!(report.manpower, None);
    assert_eq!(report.total_factories, None);
    assert_eq!(report.civilian_factories, None);
    assert_eq!(report.military_factories, None);
    assert_eq!(report.naval_factories, None);
    assert_eq!(report.fuel, None);
    assert_eq!(report.fuel_ratio, None);
    assert_eq!(report.buckets.len(), 2);
    for row in report.buckets {
        assert_eq!(row.quantity, None);
        assert_eq!(row.equipment.variant.id, "infantry_equipment_1");
        assert_eq!(row.equipment.archetype.id, "infantry_equipment");
    }
}
