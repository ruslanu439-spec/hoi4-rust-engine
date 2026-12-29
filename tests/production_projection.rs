use hoi4_data_engine::production::{Catalog, CostField, CostLookup, Kind, ObservedBudget};

#[test]
fn exact_declared_cost_lookup_preserves_source_and_unknowns() {
    let catalog = Catalog::from_text(
        Kind::Building,
        "buildings.txt",
        "buildings={workshop={base_cost=12.345 per_level_extra_cost=2.5} duplicate={base_cost=2 base_cost=2} unknown={base_cost=@variable} malformed={base_cost={v=2}} comparison={base_cost>2} negative={base_cost=-1} excessive_precision={base_cost=0.0001} zero={base_cost=0} absent={} ambig={base_cost=12} ambig={base_cost=12}}",
    );
    let equipment_catalog = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={shared={build_cost_ic=4.25} child={archetype=shared} workshop={build_cost_ic=1.2340}}",
    );
    let CostLookup::Literal(cost) = catalog.declared_cost(CostField::BuildingBase, "workshop")
    else {
        panic!("base missing")
    };
    assert_eq!(cost.raw, "12.345");
    assert_eq!(cost.milli_units, 12_345);
    assert_eq!(cost.source_path, "buildings.txt");
    assert_eq!(cost.definition.id, "workshop");
    let CostLookup::Literal(extra) =
        catalog.declared_cost(CostField::BuildingPerLevelExtra, "workshop")
    else {
        panic!("extra missing")
    };
    assert_eq!(extra.milli_units, 2_500);
    let CostLookup::Literal(equipment) =
        equipment_catalog.declared_cost(CostField::EquipmentIc, "workshop")
    else {
        panic!("equipment missing")
    };
    assert_eq!(equipment.milli_units, 1_234);

    assert!(matches!(
        catalog.declared_cost(CostField::BuildingBase, "duplicate"),
        CostLookup::AmbiguousField { count: 2 }
    ));
    for id in ["unknown", "malformed", "comparison"] {
        assert!(matches!(
            catalog.declared_cost(CostField::BuildingBase, id),
            CostLookup::NonLiteralField { .. }
        ));
    }
    for id in ["negative", "excessive_precision"] {
        assert!(matches!(
            catalog.declared_cost(CostField::BuildingBase, id),
            CostLookup::UnrepresentableLiteral { .. }
        ));
    }
    assert!(
        matches!(catalog.declared_cost(CostField::BuildingBase, "zero"), CostLookup::Literal(c) if c.milli_units == 0)
    );
    assert!(matches!(
        catalog.declared_cost(CostField::BuildingBase, "absent"),
        CostLookup::MissingField
    ));
    assert!(matches!(
        equipment_catalog.declared_cost(CostField::EquipmentIc, "child"),
        CostLookup::MissingField
    ));
    assert!(matches!(
        catalog.declared_cost(CostField::BuildingBase, "missing"),
        CostLookup::MissingDefinition
    ));

    assert!(matches!(
        catalog.declared_cost(CostField::BuildingBase, "ambig"),
        CostLookup::AmbiguousDefinition { count: 2 }
    ));
}

#[test]
fn caller_observed_budget_accounts_exactly_without_rounding_or_ticks() {
    let enough = ObservedBudget::calculate(12_345, 3, 40_000).unwrap();
    assert_eq!(enough.requested_cost_milli, 37_035);
    assert_eq!(enough.remaining_milli, 2_965);
    assert_eq!(enough.shortfall_milli, 0);
    let insufficient = ObservedBudget::calculate(12_345, 3, 37_034).unwrap();
    assert_eq!(insufficient.remaining_milli, 0);
    assert_eq!(insufficient.shortfall_milli, 1);
    assert_eq!(
        ObservedBudget::calculate(0, u64::MAX, 10)
            .unwrap()
            .requested_cost_milli,
        0
    );
    assert_eq!(
        ObservedBudget::calculate(u64::MAX, 0, 10)
            .unwrap()
            .remaining_milli,
        10
    );
    assert!(ObservedBudget::calculate(u64::MAX, 2, 10).is_err());
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn installed_cost_literals_and_unresolved_archetype_from_original() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    for (field, id, expected) in [
        (CostField::BuildingBase, "industrial_complex", 10_800_000),
        (CostField::BuildingBase, "infrastructure", 6_000_000),
        (CostField::BuildingBase, "rail_way", 170_000),
        (CostField::BuildingPerLevelExtra, "rail_way", 130_000),
        (CostField::EquipmentIc, "train_equipment_1", 70_000),
        (CostField::EquipmentIc, "convoy", 70_000),
    ] {
        let CostLookup::Literal(cost) = catalog.declared_cost(field, id) else {
            panic!("missing literal for {id}")
        };
        assert_eq!(cost.milli_units, expected, "{id}");
        assert_eq!(cost.definition.id, id);
        assert!(catalog.raw_definition(cost.definition).is_some());
        assert_eq!(cost.catalog_errors, 0);
    }
    assert!(matches!(
        catalog.declared_cost(CostField::EquipmentIc, "convoy_1"),
        CostLookup::MissingField
    ));
    // The direct literal is known, but actual production and inheritance
    // are not. The budget operation receives a caller-supplied unit cost.
    let budget = ObservedBudget::calculate(70_000, 2, 140_001).unwrap();
    assert_eq!(budget.requested_cost_milli, 140_000);
    assert_eq!(budget.remaining_milli, 1);
}
