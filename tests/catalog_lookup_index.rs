use hoi4_data_engine::production::{Catalog, CostField as F, CostLookup as C, Definition, Kind};
use std::collections::BTreeSet;

fn same_candidates(a: &[&Definition], b: &[&Definition]) {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(b).all(|(a, b)| std::ptr::eq(*a, *b)));
}

fn same_cost(a: C<'_>, b: C<'_>) {
    match (a, b) {
        (C::MissingDefinition, C::MissingDefinition)
        | (C::InvalidSource, C::InvalidSource)
        | (C::MissingField, C::MissingField) => {}
        (C::AmbiguousDefinition { count: a }, C::AmbiguousDefinition { count: b })
        | (C::AmbiguousField { count: a }, C::AmbiguousField { count: b }) => assert_eq!(a, b),
        (C::NonLiteralField { raw: a }, C::NonLiteralField { raw: b }) => assert_eq!(a, b),
        (C::UnrepresentableLiteral { raw: a }, C::UnrepresentableLiteral { raw: b }) => {
            assert_eq!(a, b)
        }
        (C::Literal(a), C::Literal(b)) => {
            assert!(std::ptr::eq(a.definition, b.definition));
            assert_eq!(
                (
                    a.field,
                    a.source_path,
                    a.raw,
                    a.milli_units,
                    a.catalog_errors
                ),
                (
                    b.field,
                    b.source_path,
                    b.raw,
                    b.milli_units,
                    b.catalog_errors
                )
            );
        }
        (a, b) => panic!("different observations: {a:?} versus {b:?}"),
    }
}

#[test]
fn indexed_lookup_preserves_order_duplicates_raw_cost_diagnostics_and_kind() {
    let mut c = Catalog::from_text(
        Kind::Building,
        "building.txt",
        "buildings={shared={base_cost=12.345 per_level_extra_cost=2.5} duplicate={base_cost=2 base_cost=2} unknown={base_cost=@variable} malformed={base_cost={v=2}} comparison={base_cost>2} negative={base_cost=-1} precise={base_cost=0.0001} zero={base_cost=0} absent={} ambig={base_cost=12} ambig={base_cost=13}}",
    );
    let e = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={shared={build_cost_ic=4.25} child={archetype=shared} broken={build_cost_ic=7}}",
    );
    let file = c.files.len();
    c.files.extend(e.files);
    c.definitions.extend(e.definitions.into_iter().map(|mut d| {
        d.file += file;
        d
    }));
    c.errors
        .push("synthetic unrelated catalog diagnostic".into());
    // A public metadata corruption must not turn into a valid raw-source proof.
    c.definitions
        .iter_mut()
        .find(|d| d.id == "broken")
        .unwrap()
        .inner = usize::MAX;
    {
        let index = c.lookup_index();
        for kind in Kind::ALL {
            for id in ["shared", "ambig", "unknown", "missing", "broken"] {
                same_candidates(&c.find(kind, id), &index.find(kind, id));
            }
        }
        for field in [F::BuildingBase, F::BuildingPerLevelExtra, F::EquipmentIc] {
            for id in [
                "shared",
                "duplicate",
                "unknown",
                "malformed",
                "comparison",
                "negative",
                "precise",
                "zero",
                "absent",
                "ambig",
                "missing",
                "child",
                "broken",
            ] {
                same_cost(c.declared_cost(field, id), index.declared_cost(field, id));
            }
        }
        assert_eq!(
            index
                .find(Kind::Building, "ambig")
                .iter()
                .map(|d| d.inner)
                .collect::<Vec<_>>(),
            c.find(Kind::Building, "ambig")
                .iter()
                .map(|d| d.inner)
                .collect::<Vec<_>>()
        );
        assert!(matches!(
            index.declared_cost(F::EquipmentIc, "broken"),
            C::InvalidSource
        ));
        assert!(
            matches!(index.declared_cost(F::BuildingBase,"shared"),C::Literal(x) if x.catalog_errors==1 && x.milli_units==12_345)
        );
        assert!(
            matches!(index.declared_cost(F::EquipmentIc,"shared"),C::Literal(x) if x.catalog_errors==1 && x.milli_units==4_250)
        );
    }
    // Drop the immutable index before changing the public mutable catalog.
    c.definitions.retain(|d| d.kind != Kind::Building);
    let fresh = c.lookup_index();
    assert!(fresh.find(Kind::Building, "shared").is_empty());
    assert!(matches!(
        fresh.declared_cost(F::BuildingBase, "shared"),
        C::MissingDefinition
    ));
    assert!(
        matches!(fresh.declared_cost(F::EquipmentIc,"shared"),C::Literal(x) if x.milli_units==4_250)
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_catalog_index_matches_every_definition_and_equipment_building_cost() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let c = Catalog::load(&root).unwrap();
    let index = c.lookup_index();
    let keys: BTreeSet<_> = c
        .definitions
        .iter()
        .map(|d| (d.kind, d.id.as_str()))
        .collect();
    assert!(!keys.is_empty());
    for (kind, id) in keys {
        same_candidates(&c.find(kind, id), &index.find(kind, id));
        match kind {
            Kind::Building => {
                for field in [F::BuildingBase, F::BuildingPerLevelExtra] {
                    same_cost(c.declared_cost(field, id), index.declared_cost(field, id));
                }
            }
            Kind::Equipment => same_cost(
                c.declared_cost(F::EquipmentIc, id),
                index.declared_cost(F::EquipmentIc, id),
            ),
            _ => {}
        }
    }
    assert!(
        matches!(index.declared_cost(F::EquipmentIc,"train_equipment_1"),C::Literal(x) if x.milli_units==70_000)
    );
    assert!(
        matches!(index.declared_cost(F::BuildingBase,"infrastructure"),C::Literal(x) if x.milli_units==6_000_000)
    );
    assert!(matches!(
        index.declared_cost(F::EquipmentIc, "convoy_1"),
        C::MissingField
    ));
}
