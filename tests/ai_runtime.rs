use hoi4_data_engine::{
    ai_index::{AiGateFacts, AiIndex, AiKind},
    ai_runtime::{
        AiCallerSettings, AiQueryError, DeclaredCandidate, FocusListStatus, query_selected_ai,
    },
    effects::RuntimeFacts,
    events::{Catalog, FileKind},
    focus_rules::QueryError,
    runtime::RuntimeWorld,
    triggers::{Scope, Truth},
};
use std::path::Path;
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.original_tag = Some("ENG".into());
    f.triggers.country.has_war = Some(false);
    f.triggers.country.in_faction = Some(true);
    f.triggers.country.major = Some(false);
    f.triggers
        .country
        .completed_focuses
        .insert("done".into(), true);
    f.triggers
        .country
        .completed_focuses
        .insert("pending".into(), false);
    f.triggers.country.flags.insert("stop".into(), false);
    w.countries.insert("GER".into(), f);
    w
}
#[test]
fn bridge_uses_canonical_current_scope_and_caller_settings_only() {
    let w = world();
    let mut settings = AiCallerSettings::default();
    settings.historical_focus = Some(true);
    settings.game_rules.insert("test".into(), "A".into());
    let f = AiGateFacts::from_world_country(&w, "GER", &settings).unwrap();
    assert_eq!(f.original_tag.as_deref(), Some("ENG"));
    assert_eq!(f.at_war, Some(false));
    assert_eq!(f.in_faction, Some(true));
    assert_eq!(f.is_major, Some(false));
    assert_eq!(f.completed_focuses["done"], true);
    assert_eq!(f.completed_focuses["pending"], false);
    assert_eq!(f.historical_focus, Some(true));
    assert_eq!(f.game_rules["test"], "A");
    assert_eq!(f.triggers.country.tag.as_deref(), Some("GER"));
    let mut w = world();
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .original_tag = None;
    let f = AiGateFacts::from_world_country(&w, "GER", &AiCallerSettings::default()).unwrap();
    assert_eq!(f.original_tag, None);
    assert_eq!(f.historical_focus, None);
    assert!(f.game_rules.is_empty());
    assert_eq!(
        AiGateFacts::from_world_country(&w, "FRA", &settings).unwrap_err(),
        AiQueryError::MissingCountry
    );
    w.countries.get_mut("GER").unwrap().triggers.country.tag = Some("FRA".into());
    assert_eq!(
        AiGateFacts::from_world_country(&w, "GER", &settings).unwrap_err(),
        AiQueryError::ScopeMismatch
    );
}
#[test]
fn exact_source_and_ordered_focuses_preserve_unknown_and_ambiguity() {
    let mut index = AiIndex::default();
    let a = Path::new("common/ai_strategy_plans/a.txt");
    let b = Path::new("common/ai_strategy_plans/b.txt");
    index.add_text(AiKind::Plan,a,"plan={allowed={original_tag=ENG} enable={has_war=no is_in_faction=yes is_major=no has_completed_focus=done is_historical_focus_on=yes has_game_rule={rule=test option=A}} abort={has_country_flag=stop} ai_national_focuses={done pending conditional={always=no} missing ambiguous}}").unwrap();
    index
        .add_text(
            AiKind::Plan,
            b,
            "plan={allowed={always=no} enable={always=yes}}",
        )
        .unwrap();
    let mut cat = Catalog::default();
    assert!(cat.add_text("common/national_focus/test.txt".into(),FileKind::Focus,"focus_tree={id=X focus={id=done} focus={id=pending prerequisite={focus=done}} focus={id=ambiguous} focus={id=ambiguous}}"));
    cat.finish();
    let mut settings = AiCallerSettings::default();
    settings.historical_focus = Some(true);
    settings.game_rules.insert("test".into(), "A".into());
    let facts = AiGateFacts::from_world_country(&world(), "GER", &settings).unwrap();
    let result = query_selected_ai(&index, AiKind::Plan, "plan", a, &facts, Some(&cat)).unwrap();
    assert_eq!(result.candidate, DeclaredCandidate::PassWrittenChecks);
    assert_eq!(result.focus_list, FocusListStatus::Opaque);
    assert_eq!(result.focuses.len(), 5);
    assert_eq!(result.focuses[0].id, Some("done"));
    assert_eq!(result.focuses[0].completion, Truth::True);
    assert_eq!(result.focuses[1].id, Some("pending"));
    assert_eq!(result.focuses[1].completion, Truth::False);
    assert_eq!(
        result.focuses[1].checks.unwrap().unwrap().prerequisites,
        Truth::True
    );
    assert_eq!(result.focuses[2].id, None);
    assert_eq!(result.focuses[2].item_index, Some(2));
    assert_eq!(result.focuses[3].completion, Truth::Unknown);
    assert_eq!(result.focuses[3].checks, Some(Err(QueryError::Missing)));
    assert_eq!(result.focuses[4].checks, Some(Err(QueryError::Ambiguous)));
    assert_eq!(
        query_selected_ai(&index, AiKind::Plan, "plan", b, &facts, None)
            .unwrap()
            .candidate,
        DeclaredCandidate::Rejected
    );
    assert_eq!(
        query_selected_ai(&index, AiKind::Strategy, "plan", a, &facts, None).unwrap_err(),
        AiQueryError::MissingDefinition
    );
    index
        .add_text(AiKind::Plan, a, "plan={allowed={always=yes}}")
        .unwrap();
    assert_eq!(
        query_selected_ai(&index, AiKind::Plan, "plan", a, &facts, None).unwrap_err(),
        AiQueryError::AmbiguousDefinition
    );
}
#[test]
fn absent_reverse_or_duplicate_focus_declarations_are_not_selection_defaults() {
    let mut index = AiIndex::default();
    let p = Path::new("common/ai_strategy_plans/test.txt");
    index.add_text(AiKind::Plan,p,"unresolved={allowed={always=yes}} reverse={allowed={always=yes} enable={always=yes} enable_reverse={always=no}} duplicate={allowed={always=yes} enable={always=yes} ai_national_focuses={done} ai_national_focuses=bad}").unwrap();
    let facts =
        AiGateFacts::from_world_country(&world(), "GER", &AiCallerSettings::default()).unwrap();
    for name in ["unresolved", "reverse"] {
        assert_eq!(
            query_selected_ai(&index, AiKind::Plan, name, p, &facts, None)
                .unwrap()
                .candidate,
            DeclaredCandidate::Unresolved
        );
    }
    let d = query_selected_ai(&index, AiKind::Plan, "duplicate", p, &facts, None).unwrap();
    assert_eq!(d.focus_list, FocusListStatus::Ambiguous);
    assert_eq!(d.focuses.len(), 2);
    assert_eq!(d.focuses[1].id, None);
    assert_eq!(d.focuses[1].item_index, None);
}
#[test]
#[ignore = "requires original installed HOI4 via HOI4_DIR"]
fn original_german_and_english_ai_gates_are_read_only() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let index = AiIndex::load_original(&root);
    let mut w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    assert_eq!(w.countries["GER"].triggers.country.original_tag, None);
    let mut settings = AiCallerSettings::default();
    settings.historical_focus = Some(true);
    settings
        .game_rules
        .insert("GER_ai_behavior".into(), "DEFAULT".into());
    let initial = AiGateFacts::from_world_country(&w, "GER", &settings).unwrap();
    assert_eq!(initial.original_tag, None);
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .original_tag = Some("GER".into());
    w.countries
        .get_mut("ENG")
        .unwrap()
        .triggers
        .country
        .original_tag = Some("ENG".into());
    let german = AiGateFacts::from_world_country(&w, "GER", &settings).unwrap();
    let report = query_selected_ai(
        &index,
        AiKind::Plan,
        "German_historical",
        Path::new("common/ai_strategy_plans/GER_historical_strategy_plan.txt"),
        &german,
        None,
    )
    .unwrap();
    assert_eq!(report.gates.allowed, Some(Truth::True));
    assert_eq!(report.gates.enable, Some(Truth::True));
    assert_eq!(report.gates.abort, Some(Truth::Unknown));
    assert_eq!(report.candidate, DeclaredCandidate::Unresolved);
    assert!(
        report
            .focuses
            .iter()
            .any(|f| f.id == Some("GER_the_triumphant_will"))
    );
    let english = AiGateFacts::from_world_country(&w, "ENG", &AiCallerSettings::default()).unwrap();
    let report = query_selected_ai(
        &index,
        AiKind::Strategy,
        "ENG_unit_production",
        Path::new("common/ai_strategy/ENG.txt"),
        &english,
        None,
    )
    .unwrap();
    assert_eq!(report.gates.allowed, Some(Truth::True));
    assert_eq!(report.gates.enable, Some(Truth::True));
    assert_eq!(report.candidate, DeclaredCandidate::PassWrittenChecks);
    assert!(
        report
            .definition
            .strategies()
            .any(|s| s.kind == Some("role_ratio")
                && s.id == Some("garrison")
                && s.value_literal == Some(7.))
    );
}

#[test]
fn strict_selected_query_refuses_conflicting_legacy_snapshot_and_unobserved_runtime_facts() {
    let mut w = world();
    w.global_flags.insert("ready".into(), true);
    w.countries
        .get_mut("GER")
        .unwrap()
        .variables
        .insert("x".into(), 1.);
    let mut index = AiIndex::default();
    let p = Path::new("common/ai_strategy_plans/runtime.txt");
    index
        .add_text(
            AiKind::Plan,
            p,
            "p={allowed={original_tag=ENG} enable={has_global_flag=ready check_variable={x=1}}}",
        )
        .unwrap();
    let mut facts =
        AiGateFacts::from_world_country(&w, "GER", &AiCallerSettings::default()).unwrap();
    let result = query_selected_ai(&index, AiKind::Plan, "p", p, &facts, None).unwrap();
    assert_eq!(result.gates.enable, Some(Truth::Unknown));
    assert_eq!(result.candidate, DeclaredCandidate::Unresolved);
    facts.completed_focuses.insert("done".into(), false);
    assert_eq!(
        query_selected_ai(&index, AiKind::Plan, "p", p, &facts, None).unwrap_err(),
        AiQueryError::ConflictingCountryFacts
    );
    let mut facts =
        AiGateFacts::from_world_country(&w, "GER", &AiCallerSettings::default()).unwrap();
    facts.triggers.country.original_tag = None;
    assert_eq!(
        query_selected_ai(&index, AiKind::Plan, "p", p, &facts, None).unwrap_err(),
        AiQueryError::ConflictingCountryFacts
    );
}

#[test]
fn invalid_caller_game_rule_settings_are_not_treated_as_negative_observations() {
    let w = world();
    let mut settings = AiCallerSettings::default();
    settings
        .game_rules
        .insert("rule".into(), "var:dynamic".into());
    assert_eq!(
        AiGateFacts::from_world_country(&w, "GER", &settings).unwrap_err(),
        AiQueryError::InvalidCallerSettings
    );
    settings
        .game_rules
        .insert("rule".into(), "literal-option_1".into());
    let mut facts = AiGateFacts::from_world_country(&w, "GER", &settings).unwrap();
    let mut index = AiIndex::default();
    let p = Path::new("common/ai_strategy_plans/x.txt");
    index
        .add_text(
            AiKind::Plan,
            p,
            "p={allowed={always=yes} enable={always=yes}}",
        )
        .unwrap();
    facts.game_rules.insert("".into(), "A".into());
    assert_eq!(
        query_selected_ai(&index, AiKind::Plan, "p", p, &facts, None).unwrap_err(),
        AiQueryError::InvalidCallerSettings
    );
}
