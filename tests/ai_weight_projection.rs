use hoi4_data_engine::ai_index::{AiIndex, AiKind};
use hoi4_data_engine::script;
use std::path::Path;

#[test]
fn extracts_ordered_literal_terms_with_exact_source_coordinates_and_opt_in_product() {
    let text = "@const=3 not_definition=yes exact={enable={always=no} weight={factor=1.00 modifier={factor=2.50} modifier={factor=.4}} extra=3} exact={weight={factor=0 modifier={factor=1}}}";
    let mut catalog = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/sample.txt");
    catalog.add_text(AiKind::Plan, path, text).unwrap();
    let plans: Vec<_> = catalog.find(AiKind::Plan, "exact").collect();
    let parsed = script::parse(text).unwrap();
    let first = plans[0].literal_weight_terms().unwrap();
    assert_eq!(first.source, path);
    assert_eq!(first.id, "exact");
    assert_eq!(first.root_index, 2);
    assert_eq!(first.weight_index, 1);
    assert_eq!(first.factors.len(), 3);
    assert_eq!(
        first
            .factors
            .iter()
            .map(|f| (f.path.clone(), f.literal, f.value))
            .collect::<Vec<_>>(),
        vec![
            (vec![1, 0], "1.00", 1.0),
            (vec![1, 1, 0], "2.50", 2.5),
            (vec![1, 2, 0], ".4", 0.4),
        ]
    );
    assert_eq!(first.project_factor_product(), Some(1.0));
    let second = plans[1].literal_weight_terms().unwrap();
    assert_eq!(second.root_index, 3);
    assert_eq!(second.project_factor_product(), Some(0.0));
    assert_eq!(plans[0].weights().count(), 3);
    let body = match &parsed[2] {
        script::Entry::Assign {
            value: script::Value::Block(body),
            ..
        } => body,
        _ => panic!("expected source body"),
    };
    assert_eq!(body, &plans[0].raw);
}

#[test]
fn unsupported_shapes_never_leak_partial_weight_or_guess_defaults() {
    let mut catalog = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/reject.txt");
    for (id, body) in [
        ("missing", "enable={always=yes}"),
        ("duplicate", "weight={factor=1} weight={factor=2}"),
        ("scalar", "weight=3"),
        ("wrong_op", "weight>{factor=1}"),
        ("tagged", "weight=tagged {factor=1}"),
        ("no_base", "weight={modifier={factor=1}}"),
        ("base_alias", "weight={base=1 modifier={factor=2}}"),
        ("base_last", "weight={modifier={factor=2} factor=1}"),
        ("repeat_base", "weight={factor=1 factor=2}"),
        (
            "condition",
            "weight={factor=1 modifier={factor=2 always=yes}}",
        ),
        (
            "false_condition",
            "weight={factor=1 modifier={factor=2 always=no}}",
        ),
        (
            "unknown_condition",
            "weight={factor=0 modifier={factor=2 has_country_flag=missing}}",
        ),
        (
            "duplicate_nested",
            "weight={factor=1 modifier={factor=2 factor=3}}",
        ),
        ("missing_nested", "weight={factor=1 modifier={always=yes}}"),
        ("dynamic", "weight={factor=1 modifier={factor=var:value}}"),
        ("add", "weight={factor=1 modifier={add=2}}"),
        ("bad_number", "weight={factor=NaN}"),
        ("scientific", "weight={factor=1e3}"),
        ("negative", "weight={factor=-1}"),
        ("bare", "weight={factor=1 strange}"),
    ] {
        let source = format!("{id}={{ {body} }}");
        catalog.add_text(AiKind::Plan, path, &source).unwrap();
        assert!(
            catalog
                .find(AiKind::Plan, id)
                .next()
                .unwrap()
                .literal_weight_terms()
                .is_err(),
            "{id}"
        );
    }
    catalog
        .add_text(
            AiKind::Strategy,
            Path::new("common/ai_strategy/other.txt"),
            "other={weight={factor=1}}",
        )
        .unwrap();
    assert!(
        catalog
            .find(AiKind::Strategy, "other")
            .next()
            .unwrap()
            .literal_weight_terms()
            .is_err()
    );
    let overflow = format!(
        "extreme={{weight={{factor={} {} }}}}",
        "9".repeat(64),
        format!("modifier={{factor={}}} ", "9".repeat(64)).repeat(5)
    );
    catalog.add_text(AiKind::Plan, path, &overflow).unwrap();
    let terms = catalog
        .find(AiKind::Plan, "extreme")
        .next()
        .unwrap()
        .literal_weight_terms()
        .unwrap();
    assert_eq!(terms.project_factor_product(), None);
    let huge = format!(
        "huge={{weight={{factor=1 {}}}}}",
        "modifier={factor=1} ".repeat(256)
    );
    catalog.add_text(AiKind::Plan, path, &huge).unwrap();
    assert!(
        catalog
            .find(AiKind::Plan, "huge")
            .next()
            .unwrap()
            .literal_weight_terms()
            .is_err()
    );
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn actual_chi_plan_terms_and_original_bytes_are_unchanged() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = Path::new("common/ai_strategy_plans/CHI_alternate_strategy_plan.txt");
    let before = std::fs::read(root.join(path)).unwrap();
    let mut catalog = AiIndex::default();
    catalog
        .add_text(AiKind::Plan, path, std::str::from_utf8(&before).unwrap())
        .unwrap();
    for (id, root_index) in [("CHI_alternate_plan_1", 0), ("CHI_alternate_plan_2", 1)] {
        let plan = catalog.find(AiKind::Plan, id).next().unwrap();
        let terms = plan.literal_weight_terms().unwrap();
        assert_eq!(terms.root_index, root_index);
        assert_eq!(terms.source, path);
        assert_eq!(
            terms
                .factors
                .iter()
                .map(|term| term.literal)
                .collect::<Vec<_>>(),
            vec!["1", "2.0"]
        );
        assert_eq!(terms.project_factor_product(), Some(2.0));
        assert_eq!(terms.factors[0].path, vec![terms.weight_index, 0]);
        assert_eq!(terms.factors[1].path, vec![terms.weight_index, 1, 0]);
    }
    assert_eq!(std::fs::read(root.join(path)).unwrap(), before);
}

#[test]
fn lossy_source_and_ambiguous_weight_are_explicit_failures() {
    use hoi4_data_engine::ai_index::AiWeightError;
    let mut catalog = AiIndex::default();
    let path = Path::new("common/ai_strategy_plans/shape.txt");
    catalog.add_text(AiKind::Plan,path,"a={name=A weight={factor=1} weight={factor=2}} b={weight={factor=1 modifier={factor=var:y}}}").unwrap();
    let a = catalog.find(AiKind::Plan, "a").next().unwrap();
    assert_eq!(
        a.literal_weight_terms().unwrap_err(),
        AiWeightError::DuplicateWeight {
            first: 1,
            duplicate: 2
        }
    );
    let b = catalog.find(AiKind::Plan, "b").next().unwrap();
    assert_eq!(
        b.literal_weight_terms().unwrap_err(),
        AiWeightError::NonliteralFactor {
            path: vec![0, 1, 0]
        }
    );

    // A stand-alone fixture only; never write the original installation.
    let root = std::env::temp_dir().join(format!("hoi4-ai-weight-lossy-{}", std::process::id()));
    let dir = root.join("common/ai_strategy_plans");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad_encoding.txt");
    std::fs::write(&file, b"plan={name=\"\xff\" weight={factor=1}}").unwrap();
    let lossy = AiIndex::load_original(&root);
    std::fs::remove_file(&file).unwrap();
    let plan = lossy.find(AiKind::Plan, "plan").next().unwrap();
    assert!(!plan.source_exact_utf8);
    assert_eq!(
        plan.literal_weight_terms().unwrap_err(),
        AiWeightError::LossySource
    );
    assert_eq!(plan.weights().next().unwrap().literal, Some(1.0));
    assert_eq!(lossy.coverage()[&AiKind::Plan].non_utf8_files, 1);
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn all_original_plan_weight_extractions_report_conservative_coverage() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = AiIndex::load_original(&root);
    let mut known = 0;
    let mut unknown = 0;
    let mut projected = 0;
    let mut failures = std::collections::BTreeMap::new();
    for plan in catalog
        .definitions()
        .iter()
        .filter(|p| p.kind == AiKind::Plan)
    {
        match plan.literal_weight_terms() {
            Ok(terms) => {
                known += 1;
                assert_eq!(terms.source, plan.source);
                assert_eq!(terms.id, plan.id);
                assert_eq!(terms.root_index, plan.root_index);
                projected += usize::from(terms.project_factor_product().is_some());
            }
            Err(error) => {
                unknown += 1;
                *failures.entry(format!("{error:?}")).or_insert(0usize) += 1;
            }
        }
    }
    eprintln!(
        "original plan definitions: literal terms {known}, arithmetic products {projected}, unknown {unknown}; {failures:?}"
    );
    assert!(known > 300);
    assert_eq!(
        known + unknown,
        catalog.coverage()[&AiKind::Plan].definitions
    );
    assert_eq!(known, projected);
    assert!(unknown >= 3);
}
