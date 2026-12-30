use hoi4_data_engine::{
    country::read_country_snapshot,
    effects::{self, HaltReason, RuntimeFacts},
    events::Catalog,
    facts::country_facts,
    focus_rules::inspect_world_focus_completion,
    history::Date,
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    triggers::{Scope, Truth, evaluate},
};
const CHARACTER: &str = "ARG_juan_peron";
fn facts() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("ARG".into());
    f
}
#[test]
fn literal_membership_is_independent_and_unknown_without_observation() {
    let mut f = facts();
    let trigger = parse("has_character=ARG_juan_peron").unwrap();
    f.triggers
        .country
        .ruling_leaders_by_character
        .insert(CHARACTER.into(), true);
    f.triggers
        .country
        .leaders_by_character
        .insert(CHARACTER.into(), true);
    assert_eq!(evaluate(&trigger, &f.triggers), Truth::Unknown);
    let history =
        read_country_snapshot("recruit_character=ARG_juan_peron", Date(1936, 1, 1)).unwrap();
    assert_eq!(
        evaluate(&trigger, &country_facts("ARG", &history)),
        Truth::Unknown
    );
    f.triggers.country.characters.insert(CHARACTER.into(), true);
    assert_eq!(evaluate(&trigger, &f.triggers), Truth::True);
    f.triggers
        .country
        .characters
        .insert(CHARACTER.into(), false);
    assert_eq!(evaluate(&trigger, &f.triggers), Truth::False);
    // Even malformed/dynamic keys deliberately present in a caller map
    // cannot be treated as literal observations.
    for key in ["ROOT", "FROM", "event_target:leader", "var:leader", ""] {
        f.triggers.country.characters.insert(key.into(), true);
    }
    for bad in [
        "has_character=ROOT",
        "has_character=FROM",
        "has_character=event_target:leader",
        "has_character=var:leader",
        "has_character={character=ARG_juan_peron}",
        "has_character>ARG_juan_peron",
        "has_character=\"\"",
    ] {
        assert_eq!(
            evaluate(&parse(bad).unwrap(), &f.triggers),
            Truth::Unknown,
            "{bad}"
        );
    }
    f.triggers.scope = Scope::State;
    assert_eq!(evaluate(&trigger, &f.triggers), Truth::Unknown);
}
#[test]
fn observed_character_guard_controls_only_selected_effects() {
    let body = parse("if={limit={has_character=ARG_juan_peron} set_country_flag=seen}").unwrap();
    for known in [None, Some(false), Some(true)] {
        let mut f = facts();
        if let Some(value) = known {
            f.triggers
                .country
                .characters
                .insert(CHARACTER.into(), value);
        }
        let report = effects::execute(&body, &mut f);
        match known {
            None => {
                assert_eq!(report.halt.unwrap().reason, HaltReason::UnknownCondition);
                assert!(!f.triggers.country.flags.contains_key("seen"));
            }
            Some(false) => {
                assert!(report.complete());
                assert_eq!(report.applied, 0);
                assert!(!f.triggers.country.flags.contains_key("seen"));
            }
            Some(true) => {
                assert!(report.complete());
                assert_eq!(report.applied, 1);
                assert_eq!(f.triggers.country.flags.get("seen"), Some(&true));
            }
        }
    }
}
#[test]
fn unknown_character_guard_rolls_back_world_batch_prefix() {
    let mut w = RuntimeWorld::default();
    w.countries.insert("ARG".into(), facts());
    let body = parse(
        "set_country_flag=prefix if={limit={has_character=ARG_juan_peron} set_country_flag=seen}",
    )
    .unwrap();
    assert!(
        w.execute_batch(&[RuntimeAction::Country("ARG", &body)])
            .is_err()
    );
    assert!(w.countries["ARG"].triggers.country.flags.is_empty());
}
#[test]
#[ignore = "requires original HOI4_DIR"]
fn actual_argentina_focus_written_character_gate_only() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let c = Catalog::load(&root).unwrap();
    let id = "ARG_juan_peron_elected";
    let mut w = RuntimeWorld::default();
    let mut f = facts();
    f.triggers
        .country
        .completed_focuses
        .extend([(id.into(), false), ("ARG_balancing_act".into(), true)]);
    w.countries.insert("ARG".into(), f);
    let inspect =
        |w: &RuntimeWorld| inspect_world_focus_completion(&c, "ARG", id, w, None).unwrap();
    let a = inspect(&w);
    assert_eq!(a.source, c.focuses[id][0].source);
    assert_eq!(a.completion, Truth::False);
    assert_eq!(a.checks.prerequisites, Truth::True);
    assert_eq!(a.checks.available, Truth::Unknown);
    for (value, truth) in [(false, Truth::False), (true, Truth::True)] {
        w.countries
            .get_mut("ARG")
            .unwrap()
            .triggers
            .country
            .characters
            .insert(CHARACTER.into(), value);
        let a = inspect(&w);
        assert_eq!(a.checks.available, truth);
        assert_eq!(a.represented_eligibility(), truth);
        assert_eq!(
            w.countries["ARG"].triggers.country.completed_focuses[id],
            false
        );
    }
}
