use hoi4_data_engine::{
    effects::{EquipmentStockObservationError as Obs, HaltReason, RuntimeFacts, execute},
    production::{Catalog, Kind},
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    triggers::Scope,
};
fn catalog() -> Catalog {
    Catalog::from_text(
        Kind::Equipment,
        "fixture.txt",
        "equipments={base={is_archetype=yes} v1={archetype=base} v2={archetype=base}}",
    )
}
fn country() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("FIN".into());
    f
}
fn observe(f: &mut RuntimeFacts, eq: &str, p: &str, n: u64) {
    f.observe_confirmed_equipment_stock_bucket(&catalog(), eq, p, n, true)
        .unwrap();
}
#[test]
fn opt_in_checks_unique_literal_type_identity_and_confirmation() {
    let mut f = country();
    let c = catalog();
    for (eq, p, confirm, err) in [
        ("base", "SWE", true, Obs::UnverifiedEquipment),
        ("missing", "SWE", true, Obs::UnverifiedEquipment),
        ("v1", "ROOT", true, Obs::InvalidIdentity),
        ("v1", "SWE.supporting", true, Obs::InvalidIdentity),
        ("v1", "SWE", false, Obs::UnconfirmedBucket),
    ] {
        assert_eq!(
            f.observe_confirmed_equipment_stock_bucket(&c, eq, p, 0, confirm),
            Err(err)
        );
    }
    assert_eq!(f.equipment_stock_bucket("v1", "SWE"), None);
    observe(&mut f, "v1", "SWE", 20);
    assert_eq!(
        f.observe_confirmed_equipment_stock_bucket(&c, "v1", "SWE", 1, true),
        Err(Obs::DuplicateBucket)
    );
    assert_eq!(f.equipment_stock_bucket("v1", "SWE"), Some(20));
    let mut state = country();
    state.triggers.scope = Scope::State;
    assert_eq!(
        state.observe_confirmed_equipment_stock_bucket(&c, "v1", "SWE", 0, true),
        Err(Obs::WrongOrUnknownScope)
    );
    f.triggers.country.tag = Some("GER".into());
    assert_eq!(f.equipment_stock_bucket("v1", "SWE"), None);
}
#[test]
fn signed_delta_changes_only_selected_recipient_type_producer_bucket() {
    let mut f = country();
    observe(&mut f, "v1", "SWE", 10);
    observe(&mut f, "v1", "GER", 40);
    observe(&mut f, "v2", "SWE", 60);
    let ast=parse("add_equipment_to_stockpile={type=v1 amount=500 producer=SWE} add_equipment_to_stockpile={producer=SWE amount=-10 type=v1} add_equipment_to_stockpile={amount=+1 type=v1 producer=SWE}").unwrap();
    let r = execute(&ast, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!(r.applied, 3);
    assert_eq!(f.equipment_stock_bucket("v1", "SWE"), Some(501));
    assert_eq!(f.equipment_stock_bucket("v1", "GER"), Some(40));
    assert_eq!(f.equipment_stock_bucket("v2", "SWE"), Some(60));
}
#[test]
fn malformed_or_unobserved_buckets_are_not_inferred() {
    for (text, reason) in [
        (
            "add_equipment_to_stockpile={type=v1 amount=1}",
            HaltReason::InvalidShape,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=1 producer=SWE variant_name=x}",
            HaltReason::InvalidShape,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=1 producer=SWE producer=GER}",
            HaltReason::InvalidShape,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=1 producer=SWE.foo}",
            HaltReason::InvalidShape,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=0.1 producer=SWE}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=var:x producer=SWE}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "add_equipment_to_stockpile={type=base amount=1 producer=SWE}",
            HaltReason::MissingEquipmentStockObservation,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=1 producer=GER}",
            HaltReason::MissingEquipmentStockObservation,
        ),
        (
            "add_equipment_to_stockpile={type=v1 amount=-11 producer=SWE}",
            HaltReason::UnsupportedNumericValue,
        ),
    ] {
        let mut f = country();
        observe(&mut f, "v1", "SWE", 10);
        let ast = parse(text).unwrap();
        let r = execute(&ast, &mut f);
        assert_eq!(r.applied, 0);
        assert_eq!(r.halt.unwrap().reason, reason, "{text}");
        assert_eq!(f.equipment_stock_bucket("v1", "SWE"), Some(10));
    }
    let mut f = country();
    let ast = parse("add_equipment_to_stockpile={type=v1 amount=1 producer=SWE}").unwrap();
    assert_eq!(
        execute(&ast, &mut f).halt.unwrap().reason,
        HaltReason::MissingEquipmentStockObservation
    );
    observe(&mut f, "v1", "SWE", u64::MAX);
    assert_eq!(
        execute(&ast, &mut f).halt.unwrap().reason,
        HaltReason::UnsupportedNumericValue
    );
    f.triggers.scope = Scope::State;
    assert_eq!(
        execute(&ast, &mut f).halt.unwrap().reason,
        HaltReason::WrongOrUnknownScope
    );
}
#[test]
fn world_batch_rollback_respects_recipient_and_no_producer_debit() {
    let mut w = RuntimeWorld::default();
    let mut f = country();
    observe(&mut f, "v1", "SWE", 10);
    w.countries.insert("FIN".into(), f);
    let mut p = country();
    p.triggers.country.tag = Some("SWE".into());
    observe(&mut p, "v1", "SWE", 1000);
    w.countries.insert("SWE".into(), p);
    let a = parse(
        "add_equipment_to_stockpile={type=v1 amount=500 producer=SWE} set_global_flag=prefix",
    )
    .unwrap();
    let b = parse("add_equipment_to_stockpile={type=v1 amount=-511 producer=SWE}").unwrap();
    assert!(
        w.execute_batch(&[
            RuntimeAction::Country("FIN", &a),
            RuntimeAction::Country("FIN", &b)
        ])
        .is_err()
    );
    assert_eq!(
        w.countries["FIN"].equipment_stock_bucket("v1", "SWE"),
        Some(10)
    );
    assert_eq!(
        w.countries["SWE"].equipment_stock_bucket("v1", "SWE"),
        Some(1000)
    );
    assert!(w.global_flags.is_empty());
    w.execute_batch(&[RuntimeAction::Country("FIN", &a)])
        .unwrap();
    assert_eq!(
        w.countries["FIN"].equipment_stock_bucket("v1", "SWE"),
        Some(510)
    );
    assert_eq!(
        w.countries["SWE"].equipment_stock_bucket("v1", "SWE"),
        Some(1000)
    );
}

#[test]
fn ambiguous_catalog_and_scripted_shadow_cannot_create_verified_stock() {
    let mut f = country();
    let duplicate = Catalog::from_text(
        Kind::Equipment,
        "duplicate.txt",
        "equipments={base={is_archetype=yes} v1={archetype=base} v1={archetype=base}} ",
    );
    assert_eq!(
        f.observe_confirmed_equipment_stock_bucket(&duplicate, "v1", "SWE", 1, true),
        Err(Obs::UnverifiedEquipment)
    );
    assert_eq!(f.equipment_stock_bucket("v1", "SWE"), None);
    use hoi4_data_engine::scripted_effects::{
        ExpansionError, ExpansionLimits, ScriptedEffectCatalog,
    };
    let mut c = ScriptedEffectCatalog::default();
    let path = std::path::Path::new("common/scripted_effects/fixture.txt");
    c.add_text(path, "add_equipment_to_stockpile={set_country_flag=wrong}")
        .unwrap();
    let ast = parse("add_equipment_to_stockpile=yes").unwrap();
    assert!(
        matches!(c.expand(&ast,&std::collections::BTreeMap::from([("add_equipment_to_stockpile".into(),path.to_owned())]),ExpansionLimits::default()),Err(ExpansionError::ReservedBinding{name}) if name=="add_equipment_to_stockpile")
    );
}
