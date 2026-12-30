use hoi4_data_engine::{
    effects::RuntimeFacts,
    events::{Catalog, FileKind},
    focus_rules::{
        FocusCompletionError, QueryError, inspect_world_focus_completion,
        project_confirmed_world_focus_completion,
    },
    runtime::RuntimeWorld,
    scheduler::DateLabel,
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};
fn world(tag: &str) -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f.country_political_power = Some(50.);
    w.countries.insert(tag.into(), f);
    w
}
fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("focus.txt".into(),FileKind::Focus,"focus_tree={id=fixture focus={id=target prerequisite={focus=prior} mutually_exclusive={focus=rival} available={has_global_flag=ready check_variable={x>0} date>1936.01.01} completion_reward={add_political_power=5}} focus={id=duplicate} focus={id=duplicate}} shared_focus={id=shared}"));
    c.finish();
    c
}
#[test]
fn canonical_world_gates_unknown_date_and_no_mutation() {
    let c = catalog();
    let mut w = world("AAA");
    let date = DateLabel::new(1936, 1, 2);
    let inspect = |w: &RuntimeWorld| {
        inspect_world_focus_completion(&c, "AAA", "target", w, Some(date)).unwrap()
    };
    let a = inspect(&w);
    assert_eq!(a.completion, Unknown);
    assert_eq!(a.represented_eligibility(), Unknown);
    assert_eq!(a.checks.prerequisites, Unknown);
    assert_eq!(a.checks.exclusive_clear, Unknown);
    assert_eq!(a.checks.available, Unknown);
    let f = w.countries.get_mut("AAA").unwrap();
    f.triggers.country.completed_focuses.extend([
        ("prior".into(), true),
        ("rival".into(), false),
        ("target".into(), false),
    ]);
    f.variables.insert("x".into(), 1.);
    w.global_flags.insert("ready".into(), false);
    assert_eq!(inspect(&w).represented_eligibility(), False);
    w.global_flags.insert("ready".into(), true);
    let a = inspect(&w);
    assert_eq!(a.completion, False);
    assert_eq!(a.represented_eligibility(), True);
    assert_eq!(a.source, c.focuses["target"][0].source);
    assert_eq!(w.countries["AAA"].country_political_power, Some(50.));
    assert!(w.countries["AAA"].triggers.observed_date.is_none());
    assert_eq!(
        w.countries["AAA"].triggers.country.completed_focuses["target"],
        false
    );
    // Existing explicit observation is not overwritten and uses same gates as commit.
    w.countries.get_mut("AAA").unwrap().triggers.observed_date = Some(date);
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "target", &w, Some(date)),
        Err(FocusCompletionError::ConflictingDateObservation)
    );
    let b = inspect_world_focus_completion(&c, "AAA", "target", &w, None).unwrap();
    let receipt =
        project_confirmed_world_focus_completion(&c, "AAA", "target", True, &mut w).unwrap();
    assert_eq!(b.checks, receipt.checks);
    assert_eq!(b.source, receipt.source);
    assert_eq!(w.countries["AAA"].country_political_power, Some(55.));
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "target", &w, None)
            .unwrap()
            .represented_eligibility(),
        False
    );
}
#[test]
fn inspection_fails_closed_for_noncanonical_scope_and_missing_focus() {
    let c = catalog();
    let mut w = world("AAA");
    assert_eq!(
        inspect_world_focus_completion(&c, "bad", "target", &w, None),
        Err(FocusCompletionError::CountryIdentityMismatch)
    );
    assert_eq!(
        inspect_world_focus_completion(&c, "BBB", "target", &w, None),
        Err(FocusCompletionError::MissingCountry)
    );
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "unknown", &w, None),
        Err(FocusCompletionError::Query(QueryError::Missing))
    );
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "duplicate", &w, None),
        Err(FocusCompletionError::Query(QueryError::Ambiguous))
    );
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "shared", &w, None),
        Err(FocusCompletionError::UnsupportedFocusKind)
    );
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("BBB".into());
    assert_eq!(
        inspect_world_focus_completion(&c, "AAA", "target", &w, None),
        Err(FocusCompletionError::CountryIdentityMismatch)
    );
}
#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_spa_focus_inspection_matches_confirmed_completion_written_checks() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let c = Catalog::load(&root).unwrap();
    let id = "SPA_sin_paquito";
    let mut w = world("SPA");
    let inspect =
        |w: &RuntimeWorld| inspect_world_focus_completion(&c, "SPA", id, w, None).unwrap();
    let a = inspect(&w);
    assert_eq!(a.completion, Unknown);
    assert_eq!(a.represented_eligibility(), Unknown);
    let f = w.countries.get_mut("SPA").unwrap();
    f.triggers.country.completed_focuses.extend([
        (id.into(), false),
        ("SPA_secure_the_northern_garrisons".into(), true),
    ]);
    assert_eq!(inspect(&w).checks.exclusive_clear, Unknown);
    w.countries
        .get_mut("SPA")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("SPA_con_paquito".into(), true);
    assert_eq!(inspect(&w).represented_eligibility(), False);
    w.countries
        .get_mut("SPA")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("SPA_con_paquito".into(), false);
    let a = inspect(&w);
    assert_eq!(a.represented_eligibility(), True);
    // Written gate inspection intentionally does not claim reward can execute.
    w.countries.get_mut("SPA").unwrap().country_political_power = None;
    assert_eq!(inspect(&w).represented_eligibility(), True);
    assert!(matches!(
        project_confirmed_world_focus_completion(&c, "SPA", id, True, &mut w),
        Err(FocusCompletionError::RewardHalt { .. })
    ));
    assert!(!w.global_flags.contains_key("SPR_sin_paquito"));
    w.countries.get_mut("SPA").unwrap().country_political_power = Some(50.);
    let receipt = project_confirmed_world_focus_completion(&c, "SPA", id, True, &mut w).unwrap();
    assert_eq!(receipt.checks, a.checks);
    assert_eq!(receipt.source, a.source);
    assert_eq!(receipt.applied, 2);
    assert_eq!(w.countries["SPA"].country_political_power, Some(110.));
    assert_eq!(w.global_flags.get("SPR_sin_paquito"), Some(&true));
}
