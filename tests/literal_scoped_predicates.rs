use hoi4_data_engine::{
    country::CountrySnapshot,
    effects::{HaltReason, RuntimeFacts},
    history::Date,
    on_actions::{PulseCatalog, PulseRunner, PulseScope, Schedule, Selection},
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::{Entry, parse},
    triggers::{Scope, Truth},
};
use std::{fs, path::PathBuf};
fn p(s: &str) -> Vec<Entry> {
    parse(s).unwrap()
}
fn fixture() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA", "NOR"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    let mut state = RuntimeFacts::default();
    state.triggers.scope = Scope::State;
    state.triggers.state.id = Some(7);
    state.state_flags.insert("initial".into(), true);
    w.states.insert(7, state);
    w.countries
        .get_mut("FRA")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("initial".into(), true);
    w.countries
        .get_mut("NOR")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("initial".into(), false);
    w
}

#[test]
fn literal_predicates_read_canonical_base_and_staged_facts_without_changing_scope() {
    let mut w = fixture();
    let body = p(
        "if={limit={FRA={has_country_flag=initial} 7={has_state_flag=initial} NOT={NOR={has_country_flag=initial}}} set_country_flag=base_seen} FRA={clr_country_flag=initial set_country_flag=staged} 7={clr_state_flag=initial} give_military_access=FRA set_global_flag=shared if={limit={AND={FRA={has_country_flag=staged has_military_access_to=GER has_global_flag=shared 7={NOT={has_state_flag=initial}}} NOT={FRA={has_country_flag=initial}}}} set_country_flag=draft_seen}",
    );
    let r = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap();
    assert_eq!((r[0].applied, r[0].selected_branches), (7, 2));
    assert_eq!(
        w.eval_country(
            "GER",
            &p("has_country_flag=base_seen has_country_flag=draft_seen")
        ),
        Truth::True
    );
    assert_eq!(
        w.eval_country(
            "FRA",
            &p("has_country_flag=staged has_military_access_to=GER")
        ),
        Truth::True
    );
    assert_eq!(w.eval_state(7, &p("has_state_flag=initial")), Truth::False);
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=draft_seen")),
        Truth::Unknown
    );
    // The public legacy evaluator still has no cross-scope lookup.
    assert_eq!(
        w.eval_country("GER", &p("FRA={has_country_flag=staged}")),
        Truth::Unknown
    );
}

#[test]
fn three_valued_logic_and_tooltip_metadata_are_preserved() {
    let mut w = fixture();
    let body = p(
        "if={limit={AND={ZZZ={always=yes} always=no}} set_country_flag=incorrect} else={set_country_flag=and_false} if={limit={OR={ZZZ={always=no} FRA={has_country_flag=initial}}} set_country_flag=or_true} if={limit={NOT={NOR={has_country_flag=initial} always=no}} set_country_flag=not_true} if={limit={custom_trigger_tooltip={tooltip=fixture_text not_tooltip=fixture_no FRA={has_country_flag=initial}} custom_override_tooltip={tooltip=fixture_text 7={has_state_flag=initial}}} set_country_flag=tip_true}",
    );
    let r = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap();
    assert_eq!((r[0].applied, r[0].selected_branches), (4, 4));
    assert_eq!(w.eval_country("GER",&p("has_country_flag=and_false has_country_flag=or_true has_country_flag=not_true has_country_flag=tip_true")),Truth::True);
    assert_eq!(
        w.eval_country("GER", &p("has_country_flag=incorrect")),
        Truth::Unknown
    );
}

#[test]
fn malformed_unknown_dynamic_and_depth_limited_guards_roll_back_atomically() {
    for condition in [
        "ZZZ={always=yes}",
        "NOT={ZZZ={always=no}}",
        "ROOT={always=yes}",
        "FROM={always=yes}",
        "PREV={always=yes}",
        "THIS={always=yes}",
        "every_country={always=yes}",
        "0={always=yes}",
        "07={always=yes}",
        "FRA>{always=yes}",
        "custom_trigger_tooltip={tooltip=fixture tooltip=duplicate FRA={always=yes}}",
    ] {
        let mut w = fixture();
        let body = p(&format!(
            "FRA={{set_country_flag=before}} set_global_flag=shared if={{limit={{{condition}}} set_country_flag=bad}}"
        ));
        let e = w
            .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err();
        assert_eq!(
            (e.path, e.reason),
            (vec![2], HaltReason::UnknownCondition),
            "{condition}"
        );
        assert!(w.global_flags.is_empty());
        assert_eq!(
            w.eval_country("FRA", &p("has_country_flag=before")),
            Truth::Unknown
        );
    }
    let mut w = fixture();
    w.countries.get_mut("FRA").unwrap().triggers.country.tag = Some("NOR".into());
    let body = p("if={limit={FRA={always=yes}} set_country_flag=bad}");
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err()
            .reason,
        HaltReason::UnknownCondition
    );
    let mut w = fixture();
    let condition = format!("{}always=yes{}", "FRA={".repeat(65), "}".repeat(65));
    let body = p(&format!(
        "if={{limit={{{condition}}} set_country_flag=bad}}"
    ));
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err()
            .reason,
        HaltReason::UnknownCondition
    );
}

#[test]
fn selected_calendar_is_visible_to_read_only_literal_targets_without_date_leak() {
    let mut c = PulseCatalog::default();
    c.add_text("fixture.txt","on_actions={on_daily_GER={effect={if={limit={FRA={date>1936.1.1 has_country_flag=initial} 7={date>1936.1.1 has_state_flag=initial}} set_country_flag=day_seen}}}}").unwrap();
    let sel = Selection {
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Once(GameHour(24)),
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut r = PulseRunner::new_with_calendar(fixture(), &c, vec![sel], calendar)
        .unwrap()
        .with_literal_scope_blocks();
    let batch = r.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(batch.receipts[0].applied, 1);
    assert_eq!(
        r.world()
            .eval_country("GER", &p("has_country_flag=day_seen")),
        Truth::True
    );
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn isolated_original_state_295_guard_clears_only_observed_flag() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let text = fs::read_to_string(root.join("common/on_actions/00_on_actions.txt")).unwrap();
    let lines: Vec<_> = text.lines().collect();
    let body = p(&lines[5982..5988].join("\n"));
    assert_eq!(
        body,
        p(
            "if={limit={295={has_state_flag=prevent_auto_flip_after_capitulation}} 295={clr_state_flag=prevent_auto_flip_after_capitulation}}"
        )
    );
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    // Explicit synthetic observation; not a claim this flag was active in a campaign.
    w.states
        .get_mut(&295)
        .unwrap()
        .state_flags
        .insert("prevent_auto_flip_after_capitulation".into(), true);
    let receipt = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap();
    assert_eq!((receipt[0].applied, receipt[0].selected_branches), (1, 1));
    assert_eq!(
        w.eval_state(
            295,
            &p("has_state_flag=prevent_auto_flip_after_capitulation")
        ),
        Truth::False
    );
    let replay = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap();
    assert_eq!((replay[0].applied, replay[0].selected_branches), (0, 0));
    assert_eq!(
        w.eval_state(
            538,
            &p("has_state_flag=prevent_auto_flip_after_capitulation")
        ),
        Truth::Unknown
    );
}
