use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    production::{Catalog, Kind},
    units::*,
};
use std::{collections::BTreeMap, path::PathBuf};

fn fixture(need: &str) -> (CountryDataset, UnitsDataset) {
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=selected", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert("selected".into(),parse_history_file("selected.txt".into(),"division_template={name=A regiments={one={x=0 y=0}}} units={division={location=1 division_template=A}}").unwrap());
    units.definition_files.insert(
        "stock".into(),
        parse_definitions_file(
            "common/units/stock.txt".into(),
            &format!("sub_units={{one={{manpower=10 {need}}}}}"),
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    (countries, units)
}
fn select<'a>(countries: &'a CountryDataset, units: &'a UnitsDataset) -> OobProjection<'a> {
    let OobResolution::Projected(oob) =
        units.project_country_oob(countries, "AAA", OobCommand::Oob, "selected")
    else {
        panic!("fixture OOB missing")
    };
    oob
}
fn catalog() -> Catalog {
    Catalog::from_text(
        Kind::Equipment,
        "common/units/equipment/fixture.txt",
        r#"
      equipments={
        base={is_archetype=yes}
        other={is_archetype=yes}
        v0={archetype=base}
        v1={archetype=base parent=v0}
        wrong={archetype=other}
        concrete={is_archetype=no}
      }
    "#,
    )
}
fn row<'a>(need_key: &'a str, equipment_id: &'a str, quantity: u64) -> EquipmentNeedSelection<'a> {
    EquipmentNeedSelection {
        need_key,
        equipment_id,
        quantity,
    }
}

#[test]
fn caller_split_exact_key_totals_and_source_linked_variant_edges() {
    let (countries, units) = fixture("need={base=9 concrete=2}");
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let req = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let cat = catalog();
    let mapped = req
        .map_exact_equipment_needs(
            &cat,
            &[
                row("base", "v0", 4),
                row("base", "v1", 5),
                row("concrete", "concrete", 2),
            ],
        )
        .unwrap();
    assert_eq!(mapped.source(), req.source);
    assert_eq!(mapped.template_path(), req.template_path);
    assert_eq!(mapped.declared_manpower(), Some(10));
    assert_eq!(
        mapped.exact_need(),
        &BTreeMap::from([("v0".into(), 4), ("v1".into(), 5), ("concrete".into(), 2)])
    );
    assert_eq!(mapped.rows().len(), 3);
    for (i, id) in [(0, "v0"), (1, "v1")] {
        let row = &mapped.rows()[i];
        assert_eq!(row.need_key, "base");
        assert_eq!(row.equipment_id, id);
        let EquipmentNeedEvidence::DirectArchetype(link) = &row.evidence else {
            panic!("expected relation")
        };
        assert_eq!(link.variant.id, id);
        assert_eq!(link.archetype.id, "base");
        assert_eq!(
            link.variant.source_path,
            "common/units/equipment/fixture.txt"
        );
        let output = cat.find(Kind::Equipment, id)[0];
        assert_eq!(link.variant.ast_path, [output.outer, output.inner]);
    }
    assert!(matches!(
        mapped.rows()[2].evidence,
        EquipmentNeedEvidence::ExactItem { .. }
    ));
}

#[test]
fn direct_archetype_lookup_rejects_ambiguous_conditional_inherited_and_missing_edges() {
    use EquipmentIdentityError as E;
    let cat = Catalog::from_text(
        Kind::Equipment,
        "fixture.txt",
        r#"
        equipments={
          base={is_archetype=yes}
          duplicate={archetype=base} duplicate={archetype=base}
          malformed={archetype=base} malformed=yes
          guarded={archetype=base} if={limit={always=yes} guarded={archetype=base}}
          repeat={archetype=base archetype=base}
          nested={archetype=base if={limit={always=yes} archetype=other}}
          indirect={parent=ok}
          ok={archetype=base parent=old}
          badliteral={archetype=@var}
          wrongtarget={archetype=plain}
          plain={}
          selflink={archetype=selflink}
          missingtarget={archetype=absent}
          archvariant={is_archetype=yes archetype=base}
          malformedflag={archetype=base is_archetype={x=yes}}
          badtarget={is_archetype=yes archetype=base}
          chain={archetype=badtarget}
        }
    "#,
    );
    assert_eq!(
        declared_equipment_archetype(&cat, "ok")
            .unwrap()
            .archetype
            .id,
        "base"
    );
    for id in ["duplicate", "malformed", "guarded"] {
        assert!(
            matches!(
                declared_equipment_archetype(&cat, id),
                Err(E::AmbiguousDefinition { candidates: 2, .. })
            ),
            "{id}"
        );
    }
    assert!(matches!(
        declared_equipment_archetype(&cat, "repeat"),
        Err(E::Field {
            field: "archetype",
            issue: PlacementFieldIssue::Ambiguous,
            ..
        })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "nested"),
        Err(E::AlternateField {
            field: "archetype",
            ..
        })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "indirect"),
        Err(E::Field {
            field: "archetype",
            issue: PlacementFieldIssue::Missing,
            ..
        })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "badliteral"),
        Err(E::Field {
            field: "archetype",
            issue: PlacementFieldIssue::InvalidLiteral,
            ..
        })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "wrongtarget"),
        Err(E::TargetNotArchetype { .. })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "selflink"),
        Err(E::SelfArchetype { .. })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "missingtarget"),
        Err(E::MissingDefinition { .. })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "archvariant"),
        Err(E::NotVariant { .. })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "malformedflag"),
        Err(E::Field {
            field: "is_archetype",
            issue: PlacementFieldIssue::NonLiteral,
            ..
        })
    ));
    assert!(matches!(
        declared_equipment_archetype(&cat, "chain"),
        Err(E::ContradictoryArchetype { .. })
    ));
}

#[test]
fn incomplete_unknown_incompatible_and_duplicate_mapping_rows_fail_without_projection() {
    let (countries, units) = fixture("need={base=9}");
    let oob = select(&countries, &units);
    let idx = oob.project_division_placements([1]);
    let req = units
        .project_template_requirements(&idx.placements()[0])
        .unwrap();
    let cat = catalog();
    use EquipmentNeedMapError as E;
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "wrong", 9)]),
        Err(E::WrongArchetype { row: 0, .. })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "missing", 9)]),
        Err(E::Relation { row: 0, .. })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "base", 9)]),
        Err(E::Relation {
            row: 0,
            issue: EquipmentIdentityError::NotVariant { .. }
        })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("other", "wrong", 9)]),
        Err(E::UnknownNeed { row: 0, .. })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "v0", 0)]),
        Err(E::ZeroQuantity { row: 0 })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "v0", 4), row("base", "v0", 5)]),
        Err(E::DuplicateRow {
            first: 0,
            duplicate: 1
        })
    ));
    for (rows, selected) in [
        (vec![], 0),
        (vec![row("base", "v0", 8)], 8),
        (vec![row("base", "v0", 10)], 10),
    ] {
        assert!(
            matches!(req.map_exact_equipment_needs(&cat,&rows),Err(E::NeedQuantityMismatch{required:9,selected:s,..}) if s==selected)
        );
    }
    let mut incomplete = catalog();
    incomplete.errors.push("missing equipment file".into());
    assert!(matches!(
        req.map_exact_equipment_needs(&incomplete, &[row("base", "v0", 9)]),
        Err(E::Catalog(EquipmentIdentityError::IncompleteCatalog))
    ));
    let (countries, units) = fixture("");
    let oob = select(&countries, &units);
    let idx = oob.project_division_placements([1]);
    let incomplete_need = units
        .project_template_requirements(&idx.placements()[0])
        .unwrap();
    assert!(matches!(
        incomplete_need.map_exact_equipment_needs(&cat, &[]),
        Err(E::MissingDeclaredNeed)
    ));
}

#[test]
fn arithmetic_overflows_and_explicit_zero_need_never_guess_stock() {
    let cat = catalog();
    let (countries, units) = fixture("need={base=18446744073709551615 v0=1}");
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let req = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "v0", u64::MAX), row("base", "v1", 1)]),
        Err(EquipmentNeedMapError::NeedQuantityOverflow { .. })
    ));
    assert!(matches!(
        req.map_exact_equipment_needs(&cat, &[row("base", "v0", u64::MAX), row("v0", "v0", 1)]),
        Err(EquipmentNeedMapError::ExactQuantityOverflow { .. })
    ));
    let (countries, units) = fixture("need={base=0}");
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let req = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let mapped = req.map_exact_equipment_needs(&cat, &[]).unwrap();
    assert!(mapped.exact_need().is_empty() && mapped.rows().is_empty());
    assert_eq!(mapped.declared_manpower(), Some(10));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_caller_split_exact_infantry_variants_with_direct_archetype_evidence() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG OOB missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let index = oob.project_division_placements(map.provinces.keys().copied());
    let p = index.placement_by_path(&[3, 0]).unwrap();
    let req = units.project_template_requirements(p).unwrap();
    assert_eq!(req.declared_manpower, Some(9000));
    assert_eq!(
        req.declared_need,
        Some(BTreeMap::from([("infantry_equipment".into(), 900)]))
    );
    let catalog = Catalog::load(&root).unwrap();
    let mapped = req
        .map_exact_equipment_needs(
            &catalog,
            &[
                row("infantry_equipment", "infantry_equipment_0", 400),
                row("infantry_equipment", "infantry_equipment_1", 500),
            ],
        )
        .unwrap();
    assert_eq!(mapped.source().selected_country_tag, "ARG");
    assert_eq!(mapped.declared_manpower(), Some(9000));
    assert_eq!(
        mapped.exact_need(),
        &BTreeMap::from([
            ("infantry_equipment_0".into(), 400),
            ("infantry_equipment_1".into(), 500)
        ])
    );
    for selected in mapped.rows() {
        let EquipmentNeedEvidence::DirectArchetype(relation) = &selected.evidence else {
            panic!("missing direct source edge")
        };
        assert_eq!(relation.archetype.id, "infantry_equipment");
        assert!(relation.variant.source_path.ends_with("infantry.txt"));
    }
}

fn assert_mapping_evidence_pointers(
    actual: &MappedEquipmentRequirements<'_>,
    expected: &MappedEquipmentRequirements<'_>,
) {
    fn identity(a: EquipmentIdentitySource<'_>, b: EquipmentIdentitySource<'_>) {
        assert!(std::ptr::eq(a.id, b.id));
        assert!(std::ptr::eq(a.source_path, b.source_path));
        assert_eq!(a.ast_path, b.ast_path);
    }
    fn relation(a: DeclaredEquipmentArchetype<'_>, b: DeclaredEquipmentArchetype<'_>) {
        identity(a.variant, b.variant);
        identity(a.archetype, b.archetype);
    }
    assert!(std::ptr::eq(
        actual.template_path(),
        expected.template_path()
    ));
    for (a, b) in actual.rows().iter().zip(expected.rows()) {
        match (a.evidence, b.evidence) {
            (
                EquipmentNeedEvidence::DirectArchetype(a),
                EquipmentNeedEvidence::DirectArchetype(b),
            ) => relation(a, b),
            (
                EquipmentNeedEvidence::ExactItem {
                    item: a,
                    relation: ar,
                },
                EquipmentNeedEvidence::ExactItem {
                    item: b,
                    relation: br,
                },
            ) => {
                identity(a, b);
                match (ar, br) {
                    (Some(a), Some(b)) => relation(a, b),
                    (None, None) => {}
                    _ => panic!("relation differs"),
                }
            }
            _ => panic!("evidence differs"),
        }
    }
}

#[test]
fn borrowed_mapper_reuses_exact_source_results_but_revalidates_every_quantity_and_row() {
    let (countries, units) = fixture("need={base=9 concrete=2}");
    let placements = select(&countries, &units).project_division_placements([1]);
    let req = units
        .template_requirement_projector()
        .project(&placements.placements()[0])
        .unwrap();
    let cat = catalog();
    let mut mapper = EquipmentNeedMapper::new(&cat);
    assert_eq!(mapper.cached_source_count(), 0);
    let rows = [
        row("base", "v0", 4),
        row("base", "v1", 5),
        row("concrete", "concrete", 2),
    ];
    let first = mapper.map(&req, &rows).unwrap();
    let direct = req.map_exact_equipment_needs(&cat, &rows).unwrap();
    assert_eq!(first, direct);
    assert_mapping_evidence_pointers(&first, &direct);
    assert_eq!(mapper.cached_source_count(), 4);
    let changed = [
        row("base", "v0", 2),
        row("base", "v1", 7),
        row("concrete", "concrete", 2),
    ];
    let second = mapper.map(&req, &changed).unwrap();
    assert_eq!(
        second,
        req.map_exact_equipment_needs(&cat, &changed).unwrap()
    );
    assert_ne!(first, second);
    assert_eq!(mapper.cached_source_count(), 4);
    for rows in [
        vec![row("base", "v0", 9), row("base", "v0", 1)],
        vec![row("base", "v0", 0)],
        vec![row("unknown", "missing_new", 1)],
        vec![row("base", "v0", 8), row("concrete", "concrete", 2)],
        vec![row("base", "wrong", 9)],
        vec![row("base", "missing", 9)],
        vec![row("base", "var:id", 9)],
    ] {
        assert_eq!(
            mapper.map(&req, &rows),
            req.map_exact_equipment_needs(&cat, &rows)
        );
    }
    // Wrong variant and its other archetype, plus one missing ID, retained.
    // Invalid IDs and row-prevalidation failures never grow the map.
    assert_eq!(mapper.cached_source_count(), 7);
    assert_eq!(mapper.map(&req, &rows).unwrap(), first);
    assert_eq!(mapper.cached_source_count(), 7);
}

#[test]
fn cached_raw_ambiguity_missing_and_incomplete_precedence_are_identical_and_bounded() {
    let cat = Catalog::from_text(
        Kind::Equipment,
        "fixture.txt",
        r#"
        equipments={base={is_archetype=yes}
        raw_shadow={archetype=base} raw_shadow=yes
        guarded={archetype=base} if={limit={always=yes} guarded={archetype=base}}
        conditional_only={archetype=base if={limit={always=yes} archetype=other}}
        valid={archetype=base}
        concrete={is_archetype=no}
        }
    "#,
    );
    let mut mapper = EquipmentNeedMapper::new(&cat);
    for _ in 0..2 {
        for id in [
            "raw_shadow",
            "guarded",
            "conditional_only",
            "valid",
            "missing",
            "concrete",
            "@dynamic",
        ] {
            assert_eq!(
                mapper.declared_archetype(id),
                declared_equipment_archetype(&cat, id)
            );
        }
    }
    assert_eq!(mapper.cached_source_count(), 7);
    let long_id = "x".repeat(257);
    assert_eq!(
        mapper.declared_archetype(&long_id),
        declared_equipment_archetype(&cat, &long_id)
    );
    assert_eq!(mapper.cached_source_count(), 7);
    // Explicit malformed invalid IDs are not retained. Valid missing IDs
    // exercise the bounded negative cache and uncached fallback.
    for i in 0..4100 {
        let id = format!("missing_{i}");
        assert_eq!(
            mapper.declared_archetype(&id),
            declared_equipment_archetype(&cat, &id)
        );
    }
    assert_eq!(mapper.cached_source_count(), 4096);
    assert_eq!(
        mapper.declared_archetype("missing_after_capacity"),
        declared_equipment_archetype(&cat, "missing_after_capacity")
    );
    assert_eq!(mapper.cached_source_count(), 4096);
    let (countries, units) = fixture("need={base=9}");
    let placements = select(&countries, &units).project_division_placements([1]);
    let req = units
        .project_template_requirements(&placements.placements()[0])
        .unwrap();
    let mut incomplete = catalog();
    incomplete.non_utf8 = 1;
    let mut incomplete_mapper = EquipmentNeedMapper::new(&incomplete);
    let rows = [row("unknown", "@dynamic", 0)];
    assert_eq!(
        incomplete_mapper.map(&req, &rows),
        req.map_exact_equipment_needs(&incomplete, &rows)
    );
    assert_eq!(incomplete_mapper.cached_source_count(), 0);
    let (unknown_countries, unknown_units) = fixture("");
    let unknown_placements =
        select(&unknown_countries, &unknown_units).project_division_placements([1]);
    let unknown = unknown_units
        .project_template_requirements(&unknown_placements.placements()[0])
        .unwrap();
    assert_eq!(
        incomplete_mapper.map(&unknown, &rows).unwrap_err(),
        EquipmentNeedMapError::MissingDeclaredNeed
    );
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn repeated_original_arg_mappings_match_direct_path_and_borrowed_provenance() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let placements = oob.project_division_placements_on_map(&map);
    let mut requirements = units.template_requirement_projector();
    let cat = Catalog::load(&root).unwrap();
    let mut mapper = EquipmentNeedMapper::new(&cat);
    for placement in placements.placements() {
        let req = requirements.project(placement).unwrap();
        let need = req.declared_need.as_ref().unwrap()["infantry_equipment"];
        let split = need / 2;
        let rows = [
            row("infantry_equipment", "infantry_equipment_0", split),
            row("infantry_equipment", "infantry_equipment_1", need - split),
        ];
        let expected = req.map_exact_equipment_needs(&cat, &rows).unwrap();
        let actual = mapper.map(&req, &rows).unwrap();
        assert_eq!(actual, expected);
        assert_mapping_evidence_pointers(&actual, &expected);
        assert_eq!(actual.source(), placement.source());
    }
    assert_eq!(placements.placements().len(), 8);
    assert_eq!(mapper.cached_source_count(), 3);
}
