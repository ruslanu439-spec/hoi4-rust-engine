#![allow(dead_code)]

use events::{Catalog, FileKind};
use focus_rules::{FocusProgress, QueryError, event_trigger, focus_checks};
use hoi4_data_engine::{events, focus_rules, triggers};
use triggers::{
    CountryFacts, Scope, TriggerFacts,
    Truth::{False, True, Unknown},
};

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("fixture_focus.txt".into(), FileKind::Focus, r#"
        focus_tree = {
            id = fixture
            focus = {
                id = gated
                prerequisite = { focus = A focus = B }
                prerequisite = { focus = C }
                mutually_exclusive = { focus = D focus = E }
                available = {
                    has_government = fascism
                    NOT = { has_completed_focus = F }
                }
            }
            focus = { id = exclusive_groups mutually_exclusive = { focus = D } mutually_exclusive = { focus = E } }
            focus = { id = malformed prerequisite = { focus = A accidental = B } }
            focus = { id = no_route prerequisite = { focus = A accidental = B } }
            focus = { id = duplicate }
            focus = { id = duplicate }
            focus = { id = duplicate_available available = { always = yes } available = { always = no } }
            focus = { id = only_dlc available = { has_dlc = "Unspecified DLC" } }
        }
    "#));
    assert!(c.add_text(
        "fixture_event.txt".into(),
        FileKind::Events,
        r#"
        add_namespace = fixture
        country_event = {
            id = fixture.1
            is_triggered_only = yes
            trigger = {
                OR = { has_completed_focus = A has_completed_focus = B }
                NOT = { has_completed_focus = C has_completed_focus = D }
            }
        }
        country_event = { id = fixture.2 is_triggered_only = yes }
        state_event = { id = fixture.3 trigger = { has_completed_focus = A } }
        country_event = { id = fixture.4 trigger = { NOR = { has_completed_focus = A } } }
        country_event = { id = fixture.5 trigger = malformed }
    "#
    ));
    c.finish();
    c
}

fn country(government: Option<&str>) -> TriggerFacts {
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            government: government.map(str::to_owned),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn progress(entries: &[(&str, bool)]) -> FocusProgress {
    let mut p = FocusProgress::default();
    for &(id, completed) in entries {
        p.record(id, completed);
    }
    p
}

#[test]
fn prerequisite_groups_require_one_alternative_per_group() {
    let c = catalog();
    let f = country(None);
    let status = |entries: &[(&str, bool)]| {
        focus_checks(&c, "gated", &f, &progress(entries))
            .unwrap()
            .prerequisites
    };
    assert_eq!(status(&[("B", true), ("C", false)]), False);
    assert_eq!(status(&[("A", false), ("B", true), ("C", true)]), True);
    assert_eq!(status(&[("A", false), ("C", true)]), Unknown);
    assert_eq!(status(&[("A", false), ("B", false), ("C", true)]), False);
}

#[test]
fn exclusion_is_unknown_until_every_rival_is_known_incomplete() {
    let c = catalog();
    let f = country(None);
    let status = |entries: &[(&str, bool)]| {
        focus_checks(&c, "gated", &f, &progress(entries))
            .unwrap()
            .exclusive_clear
    };
    assert_eq!(status(&[("D", false)]), Unknown);
    assert_eq!(status(&[("E", true)]), False);
    assert_eq!(status(&[("D", false), ("E", false)]), True);
}

#[test]
fn checks_gate_combines_sections_without_claiming_full_eligibility() {
    let c = catalog();
    let f = country(Some("fascism"));
    let p = progress(&[("B", true), ("C", true), ("D", false), ("E", false)]);
    let check = focus_checks(&c, "gated", &f, &p).unwrap();
    assert_eq!(check.available, Unknown);
    assert_eq!(check.scripted_gate(), Unknown);
    assert_eq!(
        focus_checks(&c, "gated", &country(Some("democratic")), &p)
            .unwrap()
            .scripted_gate(),
        False
    );
    let mut p = p;
    p.record("F", false);
    assert_eq!(
        focus_checks(&c, "gated", &f, &p).unwrap().scripted_gate(),
        True
    );
    p.record("F", true);
    assert_eq!(
        focus_checks(&c, "gated", &f, &p).unwrap().scripted_gate(),
        False
    );
}

#[test]
fn malformed_declarations_and_unobserved_dlc_remain_unknown() {
    let c = catalog();
    let f = country(None);
    assert_eq!(
        focus_checks(&c, "no_route", &f, &progress(&[("A", false)]))
            .unwrap()
            .prerequisites,
        Unknown
    );
    assert_eq!(
        focus_checks(&c, "malformed", &f, &progress(&[("A", true)]))
            .unwrap()
            .prerequisites,
        Unknown
    );
    assert_eq!(
        focus_checks(&c, "duplicate_available", &f, &progress(&[]))
            .unwrap()
            .available,
        Unknown
    );
    assert_eq!(
        focus_checks(&c, "only_dlc", &f, &progress(&[]))
            .unwrap()
            .available,
        Unknown
    );
    assert_eq!(
        focus_checks(&c, "duplicate", &f, &progress(&[])),
        Err(QueryError::Ambiguous)
    );
    assert_eq!(
        focus_checks(&c, "missing", &f, &progress(&[])),
        Err(QueryError::Missing)
    );
}

#[test]
fn event_trigger_uses_same_focus_progress_through_boolean_operators() {
    let c = catalog();
    let f = country(None);
    let check =
        |entries: &[(&str, bool)]| event_trigger(&c, "fixture.1", &f, &progress(entries)).unwrap();
    assert_eq!(check(&[("B", true), ("C", false), ("D", false)]), True);
    assert_eq!(check(&[("B", true), ("C", true)]), False);
    assert_eq!(check(&[("B", true), ("C", false)]), Unknown);
    assert_eq!(
        event_trigger(&c, "fixture.2", &f, &progress(&[])).unwrap(),
        True
    );
    assert_eq!(
        event_trigger(&c, "fixture.4", &f, &progress(&[("A", true)])).unwrap(),
        Unknown
    );
    assert_eq!(
        event_trigger(&c, "fixture.5", &f, &progress(&[])).unwrap(),
        Unknown
    );
}

#[test]
fn completed_focus_is_not_a_state_fact() {
    let c = catalog();
    let f = TriggerFacts {
        scope: Scope::State,
        ..Default::default()
    };
    assert_eq!(
        event_trigger(&c, "fixture.3", &f, &progress(&[("A", true)])).unwrap(),
        Unknown
    );
}

#[test]
#[ignore = "set HOI4_DIR to an installed original game directory"]
fn original_focus_and_event_gates_match_named_scripts() {
    let root = std::env::var_os("HOI4_DIR").expect("HOI4_DIR");
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let f = country(Some("fascism"));
    let or = focus_checks(
        &c,
        "aviation_effort_2",
        &f,
        &progress(&[("fighter_focus", true)]),
    )
    .unwrap();
    assert_eq!(or.prerequisites, True);
    let and = focus_checks(
        &c,
        "special_forces",
        &f,
        &progress(&[
            ("equipment_effort_3", true),
            ("doctrine_effort_2", true),
            ("armor_effort", false),
        ]),
    )
    .unwrap();
    assert_eq!(and.prerequisites, False);
    let political = progress(&[("political_effort", true), ("liberty_ethos", false)]);
    let collective = focus_checks(&c, "collectivist_ethos", &f, &political).unwrap();
    assert_eq!(collective.scripted_gate(), True);
    let collective = focus_checks(
        &c,
        "collectivist_ethos",
        &country(Some("democratic")),
        &political,
    )
    .unwrap();
    assert_eq!(collective.available, False);
    let collective = focus_checks(
        &c,
        "collectivist_ethos",
        &f,
        &progress(&[("political_effort", true), ("liberty_ethos", true)]),
    )
    .unwrap();
    assert_eq!(collective.exclusive_clear, False);
    assert_eq!(
        event_trigger(
            &c,
            "political.1",
            &country(Some("communism")),
            &progress(&[])
        )
        .unwrap(),
        False
    );
    assert_eq!(
        event_trigger(&c, "political.1", &f, &progress(&[])).unwrap(),
        Unknown
    );

    let mut england = country(Some("democratic"));
    england.country.tag = Some("ENG".into());
    england.country.stability = Some(0.45);
    let britain = |entries: &[(&str, bool)]| {
        event_trigger(&c, "mtg_britain.33", &england, &progress(entries)).unwrap()
    };
    assert_eq!(britain(&[]), Unknown);
    assert_eq!(britain(&[("ENG_organize_the_blackshirts", false)]), False);
    assert_eq!(britain(&[("ENG_organize_the_blackshirts", true)]), True);
}

#[test]
fn exclusion_applies_every_declared_block() {
    let c = catalog();
    let f = country(None);
    let status = |entries: &[(&str, bool)]| {
        focus_checks(&c, "exclusive_groups", &f, &progress(entries))
            .unwrap()
            .exclusive_clear
    };
    assert_eq!(status(&[("D", false), ("E", false)]), True);
    assert_eq!(status(&[("D", false), ("E", true)]), False);
    assert_eq!(status(&[("D", true)]), False);
    assert_eq!(status(&[("D", false)]), Unknown);
}
