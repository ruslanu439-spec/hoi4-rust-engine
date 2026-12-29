use hoi4_data_engine::{
    diplomacy::LiteralDiplomaticErrorReason,
    effects::RuntimeFacts,
    events::{Catalog, FileKind},
    on_actions::{
        DiplomaticActionSelection, GovernanceBuildError, GovernanceIssue, GovernanceReceipt,
        GovernanceRunError, GovernanceScenarioRunner, GovernanceStep, PulseCatalog, PulseScope,
        ScenarioStep,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    tech_rules::TechnologyCatalog,
    triggers::{Scope, Truth},
};
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        f.triggers
            .country
            .completed_focuses
            .insert("ready".into(), false);
        w.countries.insert(tag.into(), f);
    }
    w
}
fn catalogs() -> (PulseCatalog, Catalog, TechnologyCatalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_AAA={effect={if={limit={has_guaranteed=BBB has_non_aggression_pact_with=BBB} set_country_flag=both}}} on_daily_CCC={effect={if={limit={has_military_access_to=AAA} set_country_flag=access}}}}").unwrap();
    let mut c = Catalog::default();
    assert!(c.add_text("focus.txt".into(),FileKind::Focus,"focus_tree={id=tree focus={id=ready available={has_guaranteed=BBB} completion_reward={set_country_flag=focus_done}}}"));
    c.finish();
    (p, c, TechnologyCatalog::default())
}
fn dip(at: u64, rows: &[(&str, &str)]) -> GovernanceStep {
    GovernanceStep::Diplomatic {
        at: GameHour(at),
        caller_confirmed: Truth::True,
        actions: rows
            .iter()
            .map(|(country, source_text)| DiplomaticActionSelection {
                country: (*country).into(),
                source_text: (*source_text).into(),
            })
            .collect(),
    }
}
fn pulse(at: u64, id: usize, tag: &str) -> GovernanceStep {
    GovernanceStep::Scenario(ScenarioStep::Pulse {
        at: GameHour(at),
        declaration: id,
        scope: PulseScope::Country(tag.into()),
    })
}
fn cal() -> Option<CivilCalendar> {
    Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap())
}
#[test]
fn selected_diplomatic_batch_same_hour_grant_focus_pulse_revoke() {
    let (p, c, t) = catalogs();
    let mut w = world();
    w.countries
        .get_mut("AAA")
        .unwrap()
        .triggers
        .country
        .guarantees
        .insert("BBB".into(), false);
    let steps = vec![
        dip(
            24,
            &[
                (
                    "AAA",
                    "give_guarantee=BBB give_military_access=CCC diplomatic_relation={country=BBB relation=non_aggression_pact active=yes}",
                ),
                (
                    "BBB",
                    "diplomatic_relation={country=AAA relation=non_aggression_pact active=yes}",
                ),
            ],
        ),
        GovernanceStep::Focus {
            at: GameHour(24),
            country: "AAA".into(),
            id: "ready".into(),
            caller_confirmed: Truth::True,
        },
        pulse(24, 0, "AAA"),
        pulse(24, 1, "CCC"),
        dip(
            24,
            &[(
                "AAA",
                "diplomatic_relation={country=BBB relation=guarantee active=no} diplomatic_relation={country=CCC relation=military_access active=no}",
            )],
        ),
    ];
    let mut s = GovernanceScenarioRunner::new(w, &p, &c, &t, steps, cal()).unwrap();
    let a = s.advance_budgeted(1).unwrap();
    assert!(!a.complete);
    assert!(
        matches!(&a.receipts[0],GovernanceReceipt::Diplomatic{index:0,receipts} if receipts.len()==4 && receipts[0].previous==Some(false) && receipts[1].country=="CCC")
    );
    let b = s.advance_budgeted(4).unwrap();
    assert!(b.complete);
    assert!(matches!(
        &b.receipts[0],
        GovernanceReceipt::Focus { index: 1, .. }
    ));
    assert!(
        matches!(&b.receipts[1],GovernanceReceipt::Pulse{index:2,receipt} if receipt.applied==1)
    );
    assert!(
        matches!(&b.receipts[2],GovernanceReceipt::Pulse{index:3,receipt} if receipt.applied==1)
    );
    assert!(
        matches!(&b.receipts[3],GovernanceReceipt::Diplomatic{index:4,receipts} if receipts.len()==2 && receipts.iter().all(|r| r.previous==Some(true)&&!r.active))
    );
    let w = s.world();
    assert!(w.countries["AAA"].triggers.country.flags["both"]);
    assert!(w.countries["AAA"].triggers.country.flags["focus_done"]);
    assert!(w.countries["CCC"].triggers.country.flags["access"]);
    assert_eq!(w.countries["AAA"].triggers.country.guarantees["BBB"], false);
    assert_eq!(
        w.countries["CCC"].triggers.country.military_access_to["AAA"],
        false
    );
    assert_eq!(
        w.countries["AAA"].triggers.country.non_aggression_pacts["BBB"],
        true
    );
    assert_eq!(
        w.countries["BBB"].triggers.country.non_aggression_pacts["AAA"],
        true
    );
    assert!(w.countries["BBB"].triggers.country.guarantees.is_empty());
    assert!(w.global_flags.is_empty());
    assert!(
        w.countries
            .values()
            .all(|f| f.triggers.observed_date.is_none())
    );
    assert_eq!(s.now(), GameHour(24));
}
#[test]
fn malformed_or_incomplete_batch_rolls_back_entire_row_and_stops() {
    let (p, c, t) = catalogs();
    let mut s = GovernanceScenarioRunner::new(
        world(),
        &p,
        &c,
        &t,
        vec![
            dip(24, &[("AAA", "give_guarantee=BBB")]),
            dip(
                48,
                &[
                    (
                        "AAA",
                        "diplomatic_relation={country=BBB relation=guarantee active=no}",
                    ),
                    (
                        "BBB",
                        "diplomatic_relation={country=AAA relation=non_aggression_pact active=yes}",
                    ),
                ],
            ),
            pulse(48, 0, "AAA"),
        ],
        cal(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(3),Err(GovernanceRunError::Halted{failure,receipts}) if failure.index==1&&failure.at==GameHour(48)&&receipts.len()==1&&matches!(failure.issue,GovernanceIssue::Diplomatic(ref e) if e.action_index==1&&e.entry_index==Some(0)&&e.reason==LiteralDiplomaticErrorReason::MissingReciprocalPact))
    );
    assert_eq!(
        s.world().countries["AAA"].triggers.country.guarantees["BBB"],
        true
    );
    assert!(
        s.world().countries["BBB"]
            .triggers
            .country
            .non_aggression_pacts
            .is_empty()
    );
    assert_eq!(s.now(), GameHour(24));
    assert!(
        matches!(s.advance_budgeted(3),Err(GovernanceRunError::Halted{receipts,..}) if receipts.is_empty())
    );
}
#[test]
fn bounded_source_and_confirmation_preflight() {
    let (p, c, t) = catalogs();
    let mut row = dip(0, &[("AAA", "give_guarantee=BBB")]);
    if let GovernanceStep::Diplomatic {
        caller_confirmed, ..
    } = &mut row
    {
        *caller_confirmed = Truth::Unknown;
    }
    assert!(matches!(
        GovernanceScenarioRunner::new(world(), &p, &c, &t, vec![row], cal()),
        Err(GovernanceBuildError::DiplomaticUnconfirmed { index: 0, .. })
    ));
    assert!(matches!(
        GovernanceScenarioRunner::new(world(), &p, &c, &t, vec![dip(0, &[])], cal()),
        Err(GovernanceBuildError::DiplomaticBounds { index: 0 })
    ));
    assert!(matches!(
        GovernanceScenarioRunner::new(
            world(),
            &p,
            &c,
            &t,
            vec![dip(0, &[("AAA", "give_guarantee={")])],
            cal()
        ),
        Err(GovernanceBuildError::DiplomaticParse {
            index: 0,
            action_index: 0,
            ..
        })
    ));
    let giant = "give_guarantee=BBB ".repeat(10000);
    assert!(matches!(
        GovernanceScenarioRunner::new(world(), &p, &c, &t, vec![dip(0, &[("AAA", &giant)])], cal()),
        Err(GovernanceBuildError::DiplomaticBounds { index: 0 })
    ));
}

#[test]
fn malformed_actor_is_preflight_rejected_but_absent_literal_actor_rolls_back_at_runtime() {
    let (p, c, t) = catalogs();
    for invalid in ["aaa", "0AA", "AAAA", ""] {
        assert!(matches!(
            GovernanceScenarioRunner::new(
                world(),
                &p,
                &c,
                &t,
                vec![dip(
                    0,
                    &[
                        ("AAA", "give_guarantee=BBB"),
                        (invalid, "give_guarantee=BBB")
                    ]
                )],
                cal()
            ),
            Err(GovernanceBuildError::DiplomaticActorSyntax {
                index: 0,
                action_index: 1
            })
        ));
    }
    let mut s = GovernanceScenarioRunner::new(
        world(),
        &p,
        &c,
        &t,
        vec![dip(
            0,
            &[("AAA", "give_guarantee=BBB"), ("ZZZ", "give_guarantee=BBB")],
        )],
        cal(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(1),Err(GovernanceRunError::Halted{failure,receipts}) if receipts.is_empty()&&matches!(failure.issue,GovernanceIssue::Diplomatic(ref e) if e.action_index==1&&e.entry_index.is_none()&&e.reason==LiteralDiplomaticErrorReason::MissingOrInvalidScope))
    );
    assert!(
        s.world().countries["AAA"]
            .triggers
            .country
            .guarantees
            .is_empty()
    );
}
