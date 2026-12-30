use hoi4_data_engine::{
    effects::RuntimeFacts,
    events::Catalog,
    focus_rules::{
        FocusCompletionError, inspect_world_focus_completion,
        project_confirmed_world_focus_completion,
    },
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    triggers::{Scope, Truth, evaluate},
};
fn facts() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("BEL".into());
    f.triggers.country.capitulated = Some(true);
    f.triggers.country.has_war = Some(true);
    f.triggers.country.government = Some("democratic".into());
    f
}
#[test]
fn exile_observation_independent_yes_no_wrong_scope() {
    let mut f = facts();
    let yes = parse("is_government_in_exile=yes").unwrap();
    let no = parse("is_government_in_exile=no").unwrap();
    for (known, y, n) in [
        (None, Truth::Unknown, Truth::Unknown),
        (Some(false), Truth::False, Truth::True),
        (Some(true), Truth::True, Truth::False),
    ] {
        f.triggers.country.government_in_exile = known;
        assert_eq!(evaluate(&yes, &f.triggers), y);
        assert_eq!(evaluate(&no, &f.triggers), n);
    }
    for bad in [
        "is_government_in_exile=ROOT",
        "is_government_in_exile=1",
        "is_government_in_exile>yes",
        "is_government_in_exile={value=yes}",
    ] {
        assert_eq!(evaluate(&parse(bad).unwrap(), &f.triggers), Truth::Unknown);
    }
    f.triggers.scope = Scope::State;
    assert_eq!(evaluate(&yes, &f.triggers), Truth::Unknown);
}
#[test]
fn atomic_effect_guard_does_not_infer_exile() {
    let mut w = RuntimeWorld::default();
    w.countries.insert("BEL".into(), facts());
    let body = parse(
        "set_country_flag=prefix if={limit={is_government_in_exile=yes} set_country_flag=seen}",
    )
    .unwrap();
    assert!(
        w.execute_batch(&[RuntimeAction::Country("BEL", &body)])
            .is_err()
    );
    assert!(w.countries["BEL"].triggers.country.flags.is_empty());
    w.countries
        .get_mut("BEL")
        .unwrap()
        .triggers
        .country
        .government_in_exile = Some(false);
    let r = w
        .execute_batch(&[RuntimeAction::Country("BEL", &body)])
        .unwrap();
    assert_eq!(r[0].applied, 1);
    assert!(
        !w.countries["BEL"]
            .triggers
            .country
            .flags
            .contains_key("seen")
    );
    w.countries
        .get_mut("BEL")
        .unwrap()
        .triggers
        .country
        .government_in_exile = Some(true);
    let r = w
        .execute_batch(&[RuntimeAction::Country("BEL", &body)])
        .unwrap();
    assert_eq!(r[0].applied, 2);
    assert!(w.countries["BEL"].triggers.country.flags["seen"]);
}
#[test]
#[ignore = "requires original HOI4_DIR"]
fn actual_belgium_written_gate_and_confirmed_tooltip_only_focus() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let c = Catalog::load(&root).unwrap();
    let id = "BEL_government_in_exile";
    let mut f = facts();
    f.triggers
        .country
        .completed_focuses
        .extend([(id.into(), false), ("BEL_unfit_to_reign".into(), true)]);
    let mut w = RuntimeWorld::default();
    w.countries.insert("BEL".into(), f);
    let inspect =
        |w: &RuntimeWorld| inspect_world_focus_completion(&c, "BEL", id, w, None).unwrap();
    let a = inspect(&w);
    assert_eq!(a.source, c.focuses[id][0].source);
    assert_eq!(a.checks.prerequisites, Truth::True);
    assert_eq!(a.checks.available, Truth::Unknown);
    for known in [None, Some(false)] {
        w.countries
            .get_mut("BEL")
            .unwrap()
            .triggers
            .country
            .government_in_exile = known;
        assert!(matches!(
            project_confirmed_world_focus_completion(&c, "BEL", id, Truth::True, &mut w),
            Err(FocusCompletionError::Gate(_))
        ));
        assert!(!w.countries["BEL"].triggers.country.completed_focuses[id]);
    }
    w.countries
        .get_mut("BEL")
        .unwrap()
        .triggers
        .country
        .government_in_exile = Some(true);
    let a = inspect(&w);
    assert_eq!(a.represented_eligibility(), Truth::True);
    let r = project_confirmed_world_focus_completion(&c, "BEL", id, Truth::True, &mut w).unwrap();
    assert_eq!(r.source, a.source);
    assert_eq!(r.applied, 0);
    assert!(w.countries["BEL"].triggers.country.completed_focuses[id]);
    assert_eq!(
        w.countries["BEL"].triggers.country.government_in_exile,
        Some(true)
    );
    assert!(w.countries["BEL"].triggers.country.flags.is_empty());
    assert!(w.global_flags.is_empty());
}
