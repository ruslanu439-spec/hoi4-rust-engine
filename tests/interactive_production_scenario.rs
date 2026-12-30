use hoi4_data_engine::{
    country::CountrySnapshot,
    history::Date,
    interactive_economy::{InteractiveProductionError as E, InteractiveProductionScenario},
    production::{
        Catalog, CreditProgressError, Kind, ObservedEconomyError, ProductionBookError,
        ProgressCostBasis,
    },
    runtime::RuntimeWorld,
};
fn fixture() -> (RuntimeWorld, Catalog) {
    let mut w = RuntimeWorld::default();
    w.insert_country("AAA", &CountrySnapshot::default());
    w.insert_country("BBB", &CountrySnapshot::default());
    let c = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={base={is_archetype=yes build_cost_ic=0.5} v0={archetype=base build_cost_ic=0.5} child={archetype=base} zero={archetype=base build_cost_ic=0} dupe={archetype=base build_cost_ic=0.5} dupe={archetype=base build_cost_ic=0.5}}",
    );
    (w, c)
}

#[test]
fn explicit_single_line_credits_preserve_exact_arithmetic_and_no_runtime_synchronization() {
    let (mut w, c) = fixture();
    w.observe_confirmed_equipment_stock_bucket(&c, "AAA", "v0", "BBB", 99, true)
        .unwrap();
    let mut s =
        InteractiveProductionScenario::start(&w, &c, "AAA", "v0", 10, 0, 1250, true).unwrap();
    let start = s.status();
    assert_eq!(
        (
            start.country.as_str(),
            start.equipment.as_str(),
            start.archetype.as_str()
        ),
        ("AAA", "v0", "base")
    );
    assert_eq!(
        (
            start.start_hour,
            start.hour,
            start.initial_stock,
            start.stock,
            start.unit_cost_milli,
            start.initial_budget_milli,
            start.remaining_budget_milli,
            start.completed,
            start.residual_milli
        ),
        (10, 10, 0, 0, 500, 1250, 1250, 0, 0)
    );
    assert!(
        matches!(start.cost_basis,ProgressCostBasis::CatalogRawEquipment{ref raw_literal,ref source_path,..} if raw_literal=="0.5"&&source_path=="equipment.txt")
    );
    let first = s.advance(11, 750, true).unwrap();
    assert_eq!(
        (
            first.credit.completed_in_slice,
            first.credit.residual_milli,
            first.stock.before,
            first.stock.after,
            first.remaining_budget_milli
        ),
        (1, 250, 0, 1, 500)
    );
    let before = s.status();
    assert_eq!(s.advance(12, 1, false), Err(E::Unconfirmed));
    assert!(matches!(
        s.advance(11, 0, true),
        Err(E::Economy(ObservedEconomyError::Production(
            ProductionBookError::NonMonotonicHour { .. }
        )))
    ));
    assert!(matches!(
        s.advance(12, 501, true),
        Err(E::Economy(
            ObservedEconomyError::InsufficientEquipmentBudget { .. }
        ))
    ));
    assert_eq!(s.status(), before);
    let last = s.advance(12, 500, true).unwrap();
    assert_eq!(
        (
            last.credit.completed_total,
            last.credit.residual_milli,
            last.stock.after,
            last.remaining_budget_milli
        ),
        (2, 250, 2, 0)
    );
    let before = s.status();
    s.advance(100, 0, true).unwrap();
    let after = s.status();
    assert_eq!(
        (
            after.hour,
            after.stock,
            after.completed,
            after.residual_milli,
            after.remaining_budget_milli
        ),
        (100, 2, 2, 250, 0)
    );
    assert_eq!(after.country, before.country);
    assert_eq!(
        w.countries["AAA"].equipment_stock_bucket("v0", "BBB"),
        Some(99)
    );
    assert_eq!(w.countries["AAA"].triggers.country.military_factories, None);
}

#[test]
fn invalid_sources_and_confirmations_reject_and_overflow_rolls_back() {
    let (w, c) = fixture();
    assert!(matches!(
        InteractiveProductionScenario::start(&w, &c, "AAA", "v0", 0, 0, 5, false),
        Err(E::Unconfirmed)
    ));
    assert!(matches!(
        InteractiveProductionScenario::start(&w, &c, "ZZZ", "v0", 0, 0, 5, true),
        Err(E::Identity(_))
    ));
    for id in ["base", "missing", "dupe"] {
        assert!(matches!(
            InteractiveProductionScenario::start(&w, &c, "AAA", id, 0, 0, 5, true),
            Err(E::UnverifiedEquipment(_))
        ));
    }
    assert!(matches!(
        InteractiveProductionScenario::start(&w, &c, "AAA", "child", 0, 0, 5, true),
        Err(E::Cost(CreditProgressError::UnavailableDeclaredCost))
    ));
    assert!(matches!(
        InteractiveProductionScenario::start(&w, &c, "AAA", "zero", 0, 0, 5, true),
        Err(E::Cost(CreditProgressError::ZeroCost))
    ));
    let mut s =
        InteractiveProductionScenario::start(&w, &c, "AAA", "v0", 0, u64::MAX, 500, true).unwrap();
    let before = s.status();
    assert!(matches!(
        s.advance(1, 500, true),
        Err(E::Economy(ObservedEconomyError::Production(
            ProductionBookError::StockOverflow { .. }
        )))
    ));
    assert_eq!(s.status(), before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_fin_direct_cost_and_independent_caller_credits_do_not_create_canonical_stock() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let c = Catalog::load(&root).unwrap();
    let mut s = InteractiveProductionScenario::start(
        &w,
        &c,
        "FIN",
        "infantry_equipment_1",
        0,
        0,
        1250,
        true,
    )
    .unwrap();
    assert_eq!(s.status().unit_cost_milli, 500);
    s.advance(1, 750, true).unwrap();
    s.advance(2, 500, true).unwrap();
    assert_eq!(
        (
            s.status().stock,
            s.status().completed,
            s.status().residual_milli,
            s.status().remaining_budget_milli
        ),
        (2, 2, 250, 0)
    );
    for producer in ["FIN", "SWE"] {
        assert_eq!(
            w.countries["FIN"].equipment_stock_bucket("infantry_equipment_1", producer),
            None
        );
    }
    assert_eq!(w.countries["FIN"].triggers.country.manpower, None);
    assert_eq!(w.countries["FIN"].triggers.country.military_factories, None);
}
