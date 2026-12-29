use hoi4_data_engine::{
    country::CountrySnapshot,
    effects::HaltReason,
    history::Date,
    on_actions::{PulseCatalog, PulseRunner, PulseScope, Schedule, Selection},
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::{Entry, parse},
    triggers::Truth,
};
use std::{fs, path::PathBuf};
fn p(s: &str) -> Vec<Entry> {
    parse(s).unwrap()
}
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA", "ITA"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    w
}

#[test]
fn later_selected_guards_see_directional_relations_in_same_draft() {
    let mut w = world();
    let first = p(
        "give_military_access=FRA give_guarantee=ITA FRA={if={limit={has_military_access_to=GER} set_country_flag=access_seen}} if={limit={has_guaranteed=ITA} set_global_flag=guarantee_seen}",
    );
    let second = p(
        "if={limit={has_military_access_to=GER has_global_flag=guarantee_seen} set_country_flag=both_seen}",
    );
    let r = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", &first),
            RuntimeAction::Country("FRA", &second),
        ])
        .unwrap();
    assert_eq!(
        r.iter()
            .map(|r| (r.applied, r.selected_branches))
            .collect::<Vec<_>>(),
        vec![(4, 2), (1, 1)]
    );
    assert_eq!(
        w.eval_country(
            "FRA",
            &p(
                "has_military_access_to=GER has_country_flag=access_seen has_country_flag=both_seen"
            )
        ),
        Truth::True
    );
    assert_eq!(w.eval_country("GER", &p("has_guaranteed=ITA")), Truth::True);
    assert_eq!(
        w.eval_country("GER", &p("has_military_access_to=FRA")),
        Truth::Unknown
    );
    assert_eq!(
        w.eval_country("ITA", &p("has_guaranteed=GER")),
        Truth::Unknown
    );
    assert_eq!(
        w.eval_country("GER", &p("has_war_with=ITA")),
        Truth::Unknown
    );
    let revoke = p(
        "diplomatic_relation={country=FRA relation=military_access active=no} FRA={if={limit={NOT={has_military_access_to=GER}} set_country_flag=revoked}} ",
    );
    w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &revoke)])
        .unwrap();
    assert_eq!(
        w.eval_country("FRA", &p("has_military_access_to=GER")),
        Truth::False
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=revoked")),
        Truth::True
    );
}

#[test]
fn late_failure_rolls_back_cross_country_relations_local_and_global_effects_with_exact_path() {
    for (bad, reason) in [
        (
            "diplomatic_relation={country=FRA relation=military_access active=no}",
            HaltReason::InvalidShape,
        ),
        ("give_military_access=ZZZ", HaltReason::WrongOrUnknownScope),
        ("give_guarantee=ROOT", HaltReason::InvalidShape),
        (
            "diplomatic_relation={country=ITA relation=non_aggression_pact active=yes}",
            HaltReason::UnsupportedEffect,
        ),
        (
            "diplomatic_relation={country=ITA relation=guarantee active=no extra=yes}",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut w = world();
        w.countries
            .get_mut("FRA")
            .unwrap()
            .triggers
            .country
            .military_access_to
            .insert("GER".into(), false);
        let first = p(
            "give_military_access=FRA set_country_flag=before set_global_flag=shared FRA={if={limit={has_military_access_to=GER} set_country_flag=before}}",
        );
        let second = p(&format!(
            "if={{limit={{has_global_flag=shared}} GER={{{bad}}}}}"
        ));
        let e = w
            .execute_literal_scoped_batch(&[
                RuntimeAction::Country("GER", &first),
                RuntimeAction::Country("ITA", &second),
            ])
            .unwrap_err();
        assert_eq!(
            (e.block, e.path, e.reason),
            (1, vec![0, 1, 0], reason),
            "{bad}"
        );
        assert_eq!(
            w.eval_country("FRA", &p("has_military_access_to=GER")),
            Truth::False
        );
        assert_eq!(
            w.eval_country("GER", &p("has_country_flag=before")),
            Truth::Unknown
        );
        assert_eq!(
            w.eval_country("FRA", &p("has_country_flag=before")),
            Truth::Unknown
        );
        assert!(w.global_flags.is_empty());
    }
}

#[test]
fn literal_pulse_calendar_target_is_ephemeral_and_legacy_mode_unchanged() {
    let mut c = PulseCatalog::default();
    c.add_text("fixture.txt","on_actions={on_daily_GER={effect={give_military_access=FRA FRA={if={limit={has_military_access_to=GER date>1936.1.1} set_country_flag=dated_access}}}}}").unwrap();
    let sel = Selection {
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Once(GameHour(24)),
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut old = PulseRunner::new_with_calendar(world(), &c, vec![sel.clone()], calendar).unwrap();
    assert!(old.advance_budgeted(GameHour(24), 8).is_err());
    assert_eq!(
        old.world()
            .eval_country("FRA", &p("has_military_access_to=GER")),
        Truth::Unknown
    );
    let mut runner = PulseRunner::new_with_calendar(world(), &c, vec![sel], calendar)
        .unwrap()
        .with_literal_scope_blocks();
    let r = runner.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(r.receipts[0].applied, 2);
    assert_eq!(
        runner.world().eval_country(
            "FRA",
            &p("has_military_access_to=GER has_country_flag=dated_access")
        ),
        Truth::True
    );
    assert!(
        runner
            .world()
            .countries
            .values()
            .all(|f| f.triggers.observed_date.is_none())
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_isolated_literal_guarantee_and_revocation_visible_to_subsequent_guards() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let italy = fs::read_to_string(root.join("events/BBA_Italy.txt")).unwrap();
    let lines: Vec<_> = italy.lines().collect();
    let eng = p(&lines[10999..11002].join("\n"));
    assert_eq!(eng, p("ENG={give_guarantee=AUS}"));
    let finland = fs::read_to_string(root.join("events/AAT_Finland.txt")).unwrap();
    let lines: Vec<_> = finland.lines().collect();
    let fin = p(&lines[3927..3932].join("\n"));
    assert_eq!(
        fin,
        p("diplomatic_relation={country=GER relation=military_access active=no}")
    );
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .military_access_to
        .insert("FIN".into(), true);
    let confirm_eng = p("if={limit={has_guaranteed=AUS} set_country_flag=test_observed_guarantee}");
    let confirm_ger = p(
        "if={limit={NOT={has_military_access_to=FIN}} set_country_flag=test_observed_revocation}",
    );
    let r = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("ITA", &eng),
            RuntimeAction::Country("ENG", &confirm_eng),
            RuntimeAction::Country("FIN", &fin),
            RuntimeAction::Country("GER", &confirm_ger),
        ])
        .unwrap();
    assert_eq!(
        r.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![1, 1, 1, 1]
    );
    assert_eq!(
        w.eval_country(
            "ENG",
            &p("has_guaranteed=AUS has_country_flag=test_observed_guarantee")
        ),
        Truth::True
    );
    assert_eq!(
        w.eval_country("GER", &p("has_country_flag=test_observed_revocation")),
        Truth::True
    );
    assert_eq!(
        w.eval_country("GER", &p("has_military_access_to=FIN")),
        Truth::False
    );
    assert_eq!(
        w.eval_country("FIN", &p("has_military_access_to=GER")),
        Truth::Unknown
    );
}
