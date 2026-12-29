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
