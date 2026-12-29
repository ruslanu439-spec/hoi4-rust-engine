use hoi4_data_engine::{
    ai_index::AiGateFacts,
    ai_index::{AiIndex, AiKind, AiPreferenceError},
    ai_runtime::query_selected_ai,
    triggers::{Scope, TriggerFacts},
};
use std::path::Path;

#[test]
fn strict_strategy_rows_keep_source_order_and_never_merge_repeated_declarations() {
    let mut index = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/fixture.txt");
    let source = r#"
        @constant=9
        plan={
            name=Fixture
            ai_strategy={type=befriend id="ENG" value=200.00}
            ai_strategy={value=-500 id=ENG type=alliance}
            ai_strategy={type=befriend id=ENG value=200.00}
            ai_strategy={type=role_ratio id=armor value=5}
            ai_strategy={type=alliance id=var:tag value=1}
            ai_strategy={type=added_military_to_civilian_factory_ratio value=15}
            ai_strategy={type=befriend id=ENG value=1 value=2}
            ai_strategy={type=befriend id=ENG value=var:value}
            ai_strategy={type=befriend id=ENG value=1 extra=yes}
            ai_strategy={type=unknown id=ENG value=1}
            ai_strategy>{type=befriend id=ENG value=2}
            ai_strategy
        }
        empty={}
    "#;
    index.add_text(AiKind::Plan, path, source).unwrap();
    let plan = index.find(AiKind::Plan, "plan").next().unwrap();
    let report = plan.literal_strategy_rows().unwrap();
    assert_eq!(report.source, path);
    assert_eq!(report.id, "plan");
    assert_eq!(report.root_index, 1);
    assert_eq!(report.rows.len(), 12);
    assert_eq!(
        report
            .rows
            .iter()
            .map(|r| r.member_index)
            .collect::<Vec<_>>(),
        (1..=12).collect::<Vec<_>>()
    );
    let first = report.rows[0].literal.as_ref().unwrap();
    assert_eq!(
        (
            first.strategy_type,
            first.target_id,
            first.value_literal,
            first.value
        ),
        ("befriend", "ENG", "200.00", 200.0)
    );
    assert_eq!(first.type_path, vec![1, 0]);
    assert_eq!(first.id_path, vec![1, 1]);
    assert_eq!(first.value_path, vec![1, 2]);
    let second = report.rows[1].literal.as_ref().unwrap();
    assert_eq!(second.value, -500.0);
    assert_eq!(second.type_path, vec![2, 2]);
    assert_eq!(second.value_path, vec![2, 0]);
    assert_eq!(report.rows[0].duplicate_of, None);
    assert_eq!(report.rows[2].duplicate_of, Some(1));
    assert!(report.rows[3].literal.is_ok());
    assert!(report.rows[4..].iter().all(|row| row.literal.is_err()));
    for row in &report.rows {
        assert_eq!(row.raw, &plan.raw[row.member_index]);
    }
    assert_eq!(
        index
            .find(AiKind::Plan, "empty")
            .next()
            .unwrap()
            .literal_strategy_rows()
            .unwrap_err(),
        AiPreferenceError::MissingStrategy
    );
}

#[test]
fn selected_focus_factor_strictly_resolves_one_literal_and_preserves_ambiguity() {
    let mut index = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/fixture.txt");
    let source = r#"
        p={ name=Chosen focus_factors={ FOCUS_A=20.0 FOCUS_B=0 } }
        duplicate={focus_factors={FOCUS_A=5 FOCUS_A=5}}
        sections={focus_factors={FOCUS_A=5} focus_factors={FOCUS_B=4}}
        malformed={focus_factors={FOCUS_A>3}}
        dynamic={focus_factors={FOCUS_A=var:x}}
        negative={focus_factors={FOCUS_A=-3}}
        bare={focus_factors={FOCUS_A}}
        absent={}
    "#;
    index.add_text(AiKind::Plan, path, source).unwrap();
    let p = index.find(AiKind::Plan, "p").next().unwrap();
    let factor = p.literal_focus_factor("FOCUS_A").unwrap();
    assert_eq!(
        (
            factor.source,
            factor.id,
            factor.root_index,
            factor.focus_id,
            factor.literal,
            factor.value
        ),
        (path, "p", 0, "FOCUS_A", "20.0", 20.0)
    );
    assert_eq!(factor.path, vec![1, 0]);
    assert_eq!(p.literal_focus_factor("FOCUS_B").unwrap().value, 0.0);
    assert_eq!(
        p.literal_focus_factor("FOCUS_C").unwrap_err(),
        AiPreferenceError::MissingFocusFactor
    );
    let duplicate = index.find(AiKind::Plan, "duplicate").next().unwrap();
    assert_eq!(
        duplicate.literal_focus_factor("FOCUS_A").unwrap_err(),
        AiPreferenceError::AmbiguousFocusFactor {
            first: vec![0, 0],
            duplicate: vec![0, 1]
        }
    );
    for id in [
        "sections",
        "malformed",
        "dynamic",
        "negative",
        "bare",
        "absent",
    ] {
        assert!(
            index
                .find(AiKind::Plan, id)
                .next()
                .unwrap()
                .literal_focus_factor("FOCUS_A")
                .is_err(),
            "{id}"
        );
    }
    assert!(p.literal_focus_factor("var:FOCUS").is_err());
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn actual_chi_preferences_and_usa_duplicate_preserve_original_sources() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let chi = Path::new("common/ai_strategy_plans/CHI_default_strategy_plan.txt");
    let usa = Path::new("common/ai_strategy_plans/USA_alternate_strategy_plan.txt");
    let before_chi = std::fs::read(root.join(chi)).unwrap();
    let before_usa = std::fs::read(root.join(usa)).unwrap();
    let index = AiIndex::load_original(&root);
    let mut facts = AiGateFacts::default();
    facts.triggers = TriggerFacts {
        scope: Scope::Country,
        ..TriggerFacts::default()
    };
    facts.triggers.country.tag = Some("CHI".into());
    let selected = query_selected_ai(
        &index,
        AiKind::Plan,
        "CHI_befriend_britain",
        chi,
        &facts,
        None,
    )
    .unwrap();
    let declaration = selected.definition;
    assert_eq!(declaration.root_index, 5);
    let rows = declaration.literal_strategy_rows().unwrap();
    assert_eq!(rows.rows.len(), 1);
    let befriend = rows.rows[0].literal.as_ref().unwrap();
    assert_eq!(
        (befriend.strategy_type, befriend.target_id, befriend.value),
        ("befriend", "ENG", 200.0)
    );
    let factor = declaration.literal_focus_factor("CHI_burma_road").unwrap();
    assert_eq!(factor.value, 20.0);
    assert_eq!(factor.source, chi);
    let duplicate = index
        .find(AiKind::Plan, "USA_alternate_plan_2")
        .next()
        .unwrap();
    assert_eq!(duplicate.source, usa);
    assert!(matches!(
        duplicate.literal_focus_factor("USA_military_construction"),
        Err(AiPreferenceError::AmbiguousFocusFactor { .. })
    ));
    assert_eq!(std::fs::read(root.join(chi)).unwrap(), before_chi);
    assert_eq!(std::fs::read(root.join(usa)).unwrap(), before_usa);
}

#[test]
fn bounded_unknown_declarations_and_dynamic_names_do_not_infer_values() {
    let mut index = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/bounded.txt");
    let big_strategy = format!(
        "big_strategy={{{}}}",
        "ai_strategy={type=alliance id=ENG value=1} ".repeat(1025)
    );
    let big_focus = format!(
        "big_focus={{focus_factors={{FOCUS=1 {}}}}}",
        "DUPLICATE=1 ".repeat(1024)
    );
    index.add_text(AiKind::Plan, path, &big_strategy).unwrap();
    index.add_text(AiKind::Plan, path, &big_focus).unwrap();
    index.add_text(AiKind::Plan,path,"dynamic_name={focus_factors={FOCUS=1 @dynamic_name=2}} exact={focus_factors={FOCUS=1 OTHER=var:something}}").unwrap();
    assert_eq!(
        index
            .find(AiKind::Plan, "big_strategy")
            .next()
            .unwrap()
            .literal_strategy_rows()
            .unwrap_err(),
        AiPreferenceError::TooManyRows
    );
    assert_eq!(
        index
            .find(AiKind::Plan, "big_focus")
            .next()
            .unwrap()
            .literal_focus_factor("FOCUS")
            .unwrap_err(),
        AiPreferenceError::TooManyRows
    );
    assert!(matches!(
        index
            .find(AiKind::Plan, "dynamic_name")
            .next()
            .unwrap()
            .literal_focus_factor("FOCUS"),
        Err(AiPreferenceError::UnsupportedShape { .. })
    ));
    // Unknown value of an unrelated literal ID cannot change exact identity.
    assert_eq!(
        index
            .find(AiKind::Plan, "exact")
            .next()
            .unwrap()
            .literal_focus_factor("FOCUS")
            .unwrap()
            .value,
        1.0
    );
    assert!(
        index
            .find(AiKind::Plan, "exact")
            .next()
            .unwrap()
            .literal_focus_factor("OTHER")
            .is_err()
    );
    index
        .add_text(
            AiKind::Strategy,
            path,
            "nonplan={ai_strategy={type=alliance id=ENG value=2} focus_factors={FOCUS=1}}",
        )
        .unwrap();
    let nonplan = index.find(AiKind::Strategy, "nonplan").next().unwrap();
    assert_eq!(
        nonplan.literal_strategy_rows().unwrap_err(),
        AiPreferenceError::NotPlan
    );
    assert_eq!(
        nonplan.literal_focus_factor("FOCUS").unwrap_err(),
        AiPreferenceError::NotPlan
    );
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn original_strategy_rows_and_focus_factors_have_bounded_literal_coverage() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = AiIndex::load_original(&root);
    let (
        mut literal,
        mut unsupported,
        mut repeated,
        mut known_focus,
        mut duplicate_focus,
        mut duplicate_section,
    ) = (0, 0, 0, 0, 0, 0);
    for plan in catalog
        .definitions()
        .iter()
        .filter(|p| p.kind == AiKind::Plan)
    {
        match plan.literal_strategy_rows() {
            Ok(report) => {
                for row in report.rows {
                    literal += usize::from(row.literal.is_ok());
                    unsupported += usize::from(row.literal.is_err());
                    repeated += usize::from(row.duplicate_of.is_some());
                }
            }
            Err(AiPreferenceError::MissingStrategy) => {}
            Err(other) => panic!("unexpected row report error for {}: {other:?}", plan.id),
        }
        let names: std::collections::BTreeSet<_> = plan
            .preferences("focus_factors")
            .map(|field| field.field)
            .collect();
        for name in names {
            match plan.literal_focus_factor(name) {
                Ok(_) => known_focus += 1,
                Err(AiPreferenceError::AmbiguousFocusFactor { .. }) => duplicate_focus += 1,
                Err(AiPreferenceError::AmbiguousFocusSection { .. }) => duplicate_section += 1,
                Err(other) => panic!(
                    "unexpected factor error for {} / {name}: {other:?}",
                    plan.id
                ),
            }
        }
    }
    eprintln!(
        "original Plan rows: {literal} literal, {unsupported} unsupported, {repeated} repeated; focus-factor IDs {known_focus} exact, {duplicate_focus} duplicated ID, {duplicate_section} ambiguous section"
    );
    assert_eq!((literal, unsupported), (57, 4));
    assert_eq!(
        (known_focus, duplicate_focus, duplicate_section),
        (591, 1, 6)
    );
}
