use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    units::*,
};
use std::{collections::BTreeMap, path::PathBuf};

fn fixture(templates: &str, definitions: &[(&str, &str)]) -> (CountryDataset, UnitsDataset) {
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
    for (key, text) in definitions {
        units.definition_files.insert(
            (*key).into(),
            parse_definitions_file(format!("common/units/{key}.txt").into(), text).unwrap(),
        );
    }
    units.definitions_attempted = definitions.len();
    (countries, units)
}
fn select<'a>(countries: &'a CountryDataset, units: &'a UnitsDataset) -> OobProjection<'a> {
    let OobResolution::Projected(oob) =
        units.project_country_oob(countries, "AAA", OobCommand::Oob, "chosen")
    else {
        panic!("fixture OOB not resolved")
    };
    oob
}
#[test]
fn exact_repeated_regiments_and_support_sum_literal_declared_components_with_provenance() {
    let (countries, units) = fixture(
        "division_template={name=Good regiments={infantry={x=0 y=0} infantry={x=0 y=1}} support={engineer={x=0 y=0}}} units={division={location=1 division_template=Good}}",
        &[
            (
                "infantry",
                "sub_units={infantry={manpower=1000 need={infantry_equipment=100} supply_consumption=0.06}}",
            ),
            (
                "engineer",
                "sub_units={engineer={manpower=300 need={support_equipment=30 infantry_equipment=10}}}",
            ),
        ],
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let p = &index.placements()[0];
    let result = units.project_template_requirements(p).unwrap();
    assert_eq!(result.source, p.source());
    assert_eq!(result.template_path, p.template().path);
    assert_eq!(result.declared_manpower, Some(2300));
    assert_eq!(
        result.declared_need,
        Some(BTreeMap::from([
            ("infantry_equipment".to_owned(), 210),
            ("support_equipment".into(), 30)
        ]))
    );
    assert!(result.issues.is_empty());
    assert_eq!(result.slots.len(), 3);
    assert_eq!(result.slots[0].group, RequirementSlotGroup::Regiments);
    assert_eq!(result.slots[2].group, RequirementSlotGroup::Support);
    assert_eq!(result.slots[0].coordinate, Some((0, 0)));
    assert_eq!(result.slots[2].coordinate, Some((0, 0)));
    assert_ne!(result.slots[0].path, result.slots[1].path);
    assert_eq!(result.slots[0].definition, result.slots[1].definition);
    for slot in &result.slots {
        assert!(slot.issues.is_empty());
        let provenance = slot.definition.unwrap();
        let file = units
            .definition_files
            .values()
            .find(|f| f.source == provenance.file_path)
            .unwrap();
        assert!(file.entry_at(provenance.declaration_path).is_some());
        assert!(oob.file.entry_at(&slot.path).is_some());
    }
}

#[test]
fn partial_components_remain_unknown_independently_and_missing_support_is_only_undeclared() {
    let (countries, units) = fixture(
        "division_template={name=A regiments={one={x=0 y=0} two={x=0 y=1}}} division_template={name=B regiments={three={x=0 y=0} two={x=0 y=1}}} units={division={location=1 division_template=A} division={location=1 division_template=B}}",
        &[(
            "part",
            "sub_units={one={manpower=10} two={manpower=20 need={eq=3}} three={need={eq=0 support_equipment=5}}}",
        )],
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let a = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert_eq!(a.declared_manpower, Some(30));
    assert_eq!(a.declared_need, None);
    assert_eq!(
        a.slots[0].issues,
        [RequirementSlotIssue::Need(PlacementFieldIssue::Missing)]
    );
    assert_eq!(a.slots[0].declared_manpower, Some(10));
    let b = units
        .project_template_requirements(&index.placements()[1])
        .unwrap();
    assert_eq!(b.declared_manpower, None);
    assert_eq!(
        b.declared_need,
        Some(BTreeMap::from([
            ("eq".into(), 3),
            ("support_equipment".into(), 5)
        ]))
    );
    assert_eq!(
        b.slots[0].issues,
        [RequirementSlotIssue::Manpower(PlacementFieldIssue::Missing)]
    );
}

#[test]
fn duplicate_conditional_alternate_and_bad_layouts_remain_unresolved() {
    let (countries, units) = fixture(
        r#"
        division_template={name=Uncertain regiments={
            duplicate={x=0 y=0} conditional_unit={x=0 y=1} missing={x=0 y=2}
            badfields={x=1 y=0} dupkeys={x=1 y=1} alt_unit={x=1 y=2}
            nested={x=2 y=0} good={x=2 y=1} good={x=2 y=1}
            good={x=2 y=2 x=3} good={x=3 y=0 if={limit={always=yes}}}
            good={x=-1 y=4} if={limit={has_dlc=X} good={x=4 y=1}}
        } }
        division_template={name=DuplicateGroup regiments={good={x=0 y=0}} regiments={good={x=1 y=0}}}
        division_template={name=ConditionalLayout regiments={good={x=0 y=0}} if={limit={has_dlc=X} support={good={x=0 y=0}}}}
        division_template={name=NoRegiments support={good={x=0 y=0}}}
        units={division={location=1 division_template=Uncertain} division={location=1 division_template=DuplicateGroup} division={location=1 division_template=ConditionalLayout} division={location=1 division_template=NoRegiments}}
    "#,
        &[(
            "base",
            r#"sub_units={
            duplicate={manpower=1 need={eq=1}} duplicate={manpower=2 need={eq=2}}
            if={limit={has_dlc=X} conditional_unit={manpower=1 need={eq=1}}}
            badfields={manpower=1 manpower=2 need={eq=-1}}
            dupkeys={manpower=3 need={eq=1 eq=2}}
            alt_unit={manpower=4 need={eq=1} need_equipment={other=2}}
            nested={manpower=5 need={eq=1} if={limit={always=yes} manpower=6}}
            good={manpower=1 need={eq=1}}
        }"#,
        )],
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let r = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert_eq!((r.declared_manpower, r.declared_need), (None, None));
    let cases = [
        (
            0,
            RequirementSlotIssue::AmbiguousDefinition { candidates: 2 },
        ),
        (1, RequirementSlotIssue::UnverifiedDefinition),
        (2, RequirementSlotIssue::MissingDefinition),
        (
            3,
            RequirementSlotIssue::Manpower(PlacementFieldIssue::Ambiguous),
        ),
        (
            4,
            RequirementSlotIssue::DuplicateEquipmentToken("eq".into()),
        ),
        (5, RequirementSlotIssue::AlternateNeed),
        (6, RequirementSlotIssue::ConditionalComponents),
        (7, RequirementSlotIssue::DuplicateCoordinate),
        (8, RequirementSlotIssue::DuplicateCoordinate),
        (
            9,
            RequirementSlotIssue::Coordinate {
                axis: "x",
                issue: PlacementFieldIssue::Ambiguous,
            },
        ),
        (10, RequirementSlotIssue::InvalidSlotShape),
        (
            11,
            RequirementSlotIssue::Coordinate {
                axis: "x",
                issue: PlacementFieldIssue::InvalidLiteral,
            },
        ),
        (12, RequirementSlotIssue::InvalidSlotShape),
    ];
    for (slot, issue) in cases {
        assert!(
            r.slots[slot].issues.contains(&issue),
            "slot {slot}: {:?}",
            r.slots[slot].issues
        );
    }
    assert_eq!(r.slots[4].declared_manpower, Some(3));
    for i in 1..4 {
        let r = units
            .project_template_requirements(&index.placements()[i])
            .unwrap();
        assert_eq!(r.declared_manpower, None);
        assert_eq!(r.declared_need, None);
        assert!(!r.issues.is_empty());
    }
}

#[test]
fn checked_aggregation_overflow_is_not_saturated_and_other_field_can_remain_exact() {
    let (countries, units) = fixture(
        "division_template={name=Overflow regiments={big={x=0 y=0} small={x=0 y=1}}} division_template={name=NeedOnly regiments={bigneed={x=0 y=0} small={x=0 y=1}}} units={division={location=1 division_template=Overflow} division={location=1 division_template=NeedOnly}}",
        &[(
            "base",
            "sub_units={big={manpower=18446744073709551615 need={eq=18446744073709551615}} bigneed={manpower=1 need={eq=18446744073709551615}} small={manpower=1 need={eq=1}}}",
        )],
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let a = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert_eq!(a.declared_manpower, None);
    assert_eq!(a.declared_need, None);
    assert!(
        a.issues
            .contains(&TemplateRequirementIssue::ManpowerOverflow)
    );
    assert!(
        a.issues
            .contains(&TemplateRequirementIssue::NeedOverflow { token: "eq".into() })
    );
    let b = units
        .project_template_requirements(&index.placements()[1])
        .unwrap();
    assert_eq!(b.declared_manpower, Some(2));
    assert_eq!(b.declared_need, None);
    assert_eq!(
        b.issues,
        [TemplateRequirementIssue::NeedOverflow { token: "eq".into() }]
    );
}

#[test]
fn foreign_source_or_incomplete_stock_catalog_never_claims_unique_resolution() {
    let source = "division_template={name=A regiments={one={x=0 y=0}}} units={division={location=1 division_template=A}}";
    let (countries, mut units) =
        fixture(source, &[("base", "sub_units={one={manpower=10 need={}}}")]);
    units.definitions_attempted += 1;
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let p = &index.placements()[0];
    let r = units.project_template_requirements(p).unwrap();
    assert_eq!((r.declared_manpower, r.declared_need), (None, None));
    assert_eq!(
        r.slots[0].issues,
        [RequirementSlotIssue::IncompleteDefinitionCatalog]
    );
    let (_, foreign) = fixture(source, &[("base", "sub_units={one={manpower=10 need={}}}")]);
    assert!(matches!(
        foreign.project_template_requirements(p),
        Err(TemplateProjectionError::ForeignPlacement)
    ));
}

#[test]
fn malformed_same_token_conditional_candidate_cannot_be_hidden_by_the_index() {
    let (countries, units) = fixture(
        "division_template={name=A regiments={shadow={x=0 y=0}}} units={division={location=1 division_template=A}}",
        &[(
            "base",
            "sub_units={shadow={manpower=10 need={eq=2}} if={limit={always=yes} shadow=yes}}",
        )],
    );
    let oob = select(&countries, &units);
    let index = oob.project_division_placements([1]);
    let r = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    assert_eq!(r.declared_manpower, None);
    assert_eq!(r.declared_need, None);
    assert_eq!(
        r.slots[0].issues,
        [RequirementSlotIssue::AmbiguousDefinition { candidates: 2 }]
    );
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_literal_declared_template_requirements_exact() {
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
    assert_eq!(index.placements().len(), 8);
    let expected = [
        (9, 9000, 900),
        (9, 9000, 900),
        (9, 9000, 900),
        (9, 9000, 900),
        (9, 9000, 900),
        (9, 9000, 1080),
        (3, 3000, 420),
        (3, 3000, 420),
    ];
    let mut sums = (0u64, 0u64);
    for (placement, (count, manpower, need)) in index.placements().iter().zip(expected) {
        let r = units.project_template_requirements(placement).unwrap();
        assert_eq!(r.slots.len(), count);
        assert_eq!(r.declared_manpower, Some(manpower));
        assert_eq!(
            r.declared_need,
            Some(BTreeMap::from([("infantry_equipment".into(), need)]))
        );
        assert!(
            r.issues.is_empty()
                && r.slots
                    .iter()
                    .all(|s| s.issues.is_empty() && s.definition.is_some())
        );
        assert!(
            r.slots
                .iter()
                .all(|s| s.group == RequirementSlotGroup::Regiments)
        );
        sums.0 += manpower;
        sums.1 += need;
    }
    assert_eq!(sums, (60_000, 6420));
}

#[test]
fn immutable_projector_reuses_exact_token_results_without_hiding_errors_or_foreign_sources() {
    let source = r#"
        division_template={name=A regiments={
            good={x=0 y=0} good={x=0 y=1}
            missing={x=0 y=2} shadow={x=0 y=3}
            conditional_unit={x=0 y=4} duplicate={x=0 y=5}
            invalid_unused={x=bad y=6}
            duplicate_coord_1={x=1 y=0} duplicate_coord_2={x=1 y=0}
        }}
        division_template={name=B regiments={good={x=0 y=0} missing={x=0 y=1} shadow={x=0 y=2} new_missing={x=0 y=3}} support={engineer={x=0 y=0}}}
        units={division={location=1 division_template=A} division={location=1 division_template=A} division={location=1 division_template=B}}
    "#;
    let definitions = [(
        "main",
        r#"sub_units={
        good={manpower=10 need={eq=7}}
        shadow={manpower=1 need={eq=1}}
        if={limit={always=yes} shadow=yes conditional_unit={manpower=1 need={eq=1}}}
        duplicate={manpower=1 need={eq=1}} duplicate={manpower=1 need={eq=1}}
        engineer={manpower=5 need={eq2=2}}
    }"#,
    )];
    let (countries, units) = fixture(source, &definitions);
    let placements = select(&countries, &units).project_division_placements([1]);
    let mut projector = units.template_requirement_projector();
    assert_eq!(projector.cached_definition_count(), 0);
    for (i, expected_cached) in [5, 5, 7].into_iter().enumerate() {
        let p = &placements.placements()[i];
        let baseline = units.project_template_requirements(p).unwrap();
        let cached = projector.project(p).unwrap();
        assert_eq!(cached, baseline);
        assert!(std::ptr::eq(cached.template_path, baseline.template_path));
        for (slot, expected) in cached.slots.iter().zip(&baseline.slots) {
            if let (Some(a), Some(b)) = (slot.definition, expected.definition) {
                assert!(std::ptr::eq(a.file_path, b.file_path));
                assert!(std::ptr::eq(a.declaration_path, b.declaration_path));
            }
        }
        assert_eq!(projector.cached_definition_count(), expected_cached);
    }
    let (foreign_countries, foreign_units) = fixture(source, &definitions);
    let foreign = select(&foreign_countries, &foreign_units).project_division_placements([1]);
    assert_eq!(
        projector.project(&foreign.placements()[0]).unwrap_err(),
        TemplateProjectionError::ForeignPlacement
    );
    assert_eq!(projector.cached_definition_count(), 7);
    let repeat = projector.project(&placements.placements()[0]).unwrap();
    assert_eq!(
        repeat,
        units
            .project_template_requirements(&placements.placements()[0])
            .unwrap()
    );
    assert_eq!(projector.cached_definition_count(), 7);
}

#[test]
fn incomplete_definition_catalog_result_is_cached_as_unknown_not_zero() {
    let (countries, mut units) = fixture(
        "division_template={name=A regiments={one={x=0 y=0} one={x=0 y=1}}} units={division={location=1 division_template=A} division={location=1 division_template=A}}",
        &[("base", "sub_units={one={manpower=10 need={eq=1}}}")],
    );
    units.definitions_attempted += 1;
    let placements = select(&countries, &units).project_division_placements([1]);
    let mut projector = units.template_requirement_projector();
    for p in placements.placements() {
        let report = projector.project(p).unwrap();
        assert_eq!(report, units.project_template_requirements(p).unwrap());
        assert_eq!(
            (report.declared_manpower, report.declared_need),
            (None, None)
        );
        assert!(
            report
                .slots
                .iter()
                .all(|slot| slot.issues == [RequirementSlotIssue::IncompleteDefinitionCatalog])
        );
        assert_eq!(projector.cached_definition_count(), 1);
    }
}

#[test]
#[ignore = "requires original HOI4 installation (HOI4_DIR)"]
fn original_selected_explicit_oobs_cached_projection_matches_single_shot_and_provenance() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let mut cached = units.template_requirement_projector();
    let mut checked = Vec::new();
    let mut placements_total = 0;
    // ARG is the existing fixed stock fixture. Other deterministic direct
    // OOB facts are explicitly selected here, never DLC/launcher defaults.
    let mut choices = vec![("ARG", OobCommand::Oob, "ARG_1936")];
    for (tag, snapshot) in &countries.snapshots {
        if tag == "ARG" {
            continue;
        }
        if let Some(key) = snapshot.explicit.get("oob") {
            choices.push((tag.as_str(), OobCommand::Oob, key.as_str()));
        }
    }
    for (tag, command, key) in choices {
        let OobResolution::Projected(oob) =
            units.project_country_oob(&countries, tag, command, key)
        else {
            continue;
        };
        let placements = oob.project_division_placements(map.provinces.keys().copied());
        if placements.placements().is_empty() {
            continue;
        }
        for placement in placements.placements() {
            let expected = units.project_template_requirements(placement).unwrap();
            let projected = cached.project(placement).unwrap();
            assert_eq!(projected, expected, "{tag}:{key}");
            assert!(std::ptr::eq(
                projected.template_path,
                expected.template_path
            ));
            for (slot, baseline) in projected.slots.iter().zip(&expected.slots) {
                if let (Some(a), Some(b)) = (slot.definition, baseline.definition) {
                    assert!(std::ptr::eq(a.file_path, b.file_path));
                    assert!(std::ptr::eq(a.declaration_path, b.declaration_path));
                }
            }
            placements_total += 1;
        }
        checked.push((tag, key, placements.placements().len()));
        if checked.len() == 6 {
            break;
        }
    }
    eprintln!(
        "cached exact original OOBs {checked:?}; placements={placements_total}; distinct tokens={}",
        cached.cached_definition_count()
    );
    assert_eq!(checked.len(), 6);
    assert_eq!(checked[0], ("ARG", "ARG_1936", 8));
    assert!(placements_total > 8);
    assert!(cached.cached_definition_count() > 0);
}

#[test]
fn layout_cache_keys_exact_physical_template_and_restores_every_current_source() {
    let source = r#"
        division_template={name=A regiments={good={x=0 y=0} good={x=0 y=1}}}
        division_template={name=Bad regiments={missing={x=0 y=0} dup_coord={x=1 y=0} other_dup={x=1 y=0}}}
        units={division={location=1 division_template=A} division={location=1 division_template=A} division={location=1 division_template=Bad}}
    "#;
    let definitions = [("base", "sub_units={good={manpower=10 need={eq=2}}}")];
    let (mut countries, mut units) = fixture(source, &definitions);
    // Two countries deliberately share the same physical OOB, while a third
    // selects a distinct source at identical template AST coordinates.
    countries.snapshots.insert(
        "BBB".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    countries.snapshots.insert(
        "CCC".into(),
        read_country_snapshot("oob=second", Date(1936, 1, 1)).unwrap(),
    );
    units.history.insert(
        "second".into(),
        parse_history_file("second.txt".into(), source).unwrap(),
    );
    let aaa = select(&countries, &units).project_division_placements([1]);
    let other = |tag, key| {
        let OobResolution::Projected(oob) =
            units.project_country_oob(&countries, tag, OobCommand::Oob, key)
        else {
            panic!("fixture OOB missing")
        };
        oob.project_division_placements([1])
    };
    let bbb = other("BBB", "chosen");
    let ccc = other("CCC", "second");
    let mut layout = units.template_requirement_projector();
    let mut token_only = TemplateRequirementProjector::token_only(&units);
    assert_eq!(layout.cached_layout_count(), 0);
    for (placement, count) in [
        (&aaa.placements()[0], 1),
        (&aaa.placements()[1], 1),
        (&bbb.placements()[0], 1),
        (&ccc.placements()[0], 2),
        (&aaa.placements()[2], 3),
        (&aaa.placements()[2], 3),
    ] {
        let reference = token_only.project(placement).unwrap();
        let result = layout.project(placement).unwrap();
        assert_eq!(result, reference);
        assert_eq!(result.source, placement.source());
        assert!(std::ptr::eq(
            result.template_path,
            placement.template().path.as_slice()
        ));
        for (slot, expected) in result.slots.iter().zip(&reference.slots) {
            if let (Some(a), Some(b)) = (slot.definition, expected.definition) {
                assert!(std::ptr::eq(a.file_path, b.file_path));
                assert!(std::ptr::eq(a.declaration_path, b.declaration_path));
            }
        }
        assert_eq!(layout.cached_layout_count(), count);
        assert_eq!(token_only.cached_layout_count(), 0);
        assert_eq!(
            layout.cached_definition_count(),
            token_only.cached_definition_count()
        );
    }
    assert_eq!(layout.cached_definition_count(), 2);
    let mut changed = layout.project(&aaa.placements()[0]).unwrap();
    changed.slots.clear();
    changed.declared_manpower = Some(999);
    // Returned mutable reports never alias or mutate cached data.
    assert_eq!(
        layout.project(&bbb.placements()[0]).unwrap(),
        token_only.project(&bbb.placements()[0]).unwrap()
    );

    let (foreign_countries, foreign_units) = fixture(source, &definitions);
    let foreign = select(&foreign_countries, &foreign_units).project_division_placements([1]);
    assert_eq!(
        layout.project(&foreign.placements()[0]).unwrap_err(),
        TemplateProjectionError::ForeignPlacement
    );
    assert_eq!(layout.cached_layout_count(), 3);
}
