use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::{FocusCompletionError, FocusProgress},
    on_actions::{
        GovernanceBuildError, GovernanceIssue, GovernanceReceipt, GovernanceRunError,
        GovernanceScenarioRunner, GovernanceStep, PulseCatalog, PulseScope, ScenarioStep,
    },
    production::{Catalog as TechSource, Kind},
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    tech_rules::{ResearchCompletionConfirmation, ResearchCompletionError, TechnologyCatalog},
    triggers::{Scope, Truth},
};
fn confirmed() -> ResearchCompletionConfirmation {
    ResearchCompletionConfirmation {
        time_completed: true,
        slot_confirmed: true,
        tree_selection_confirmed: true,
        bind_root_to_selected_country: false,
    }
}
fn fixture() -> (RuntimeWorld, PulseCatalog, Catalog, TechnologyCatalog) {
    let mut c = Catalog::default();
    assert!(c.add_text("common/national_focus/fixture.txt".into(),FileKind::Focus,"focus_tree={id=tree focus={id=first available={date>1936.1.1} completion_reward={set_global_flag=focus_done add_political_power=5}} focus={id=bad completion_reward={set_global_flag=bad add_political_power=100 unsupported=yes}}}"));
    assert!(c.add_text("events/governance.txt".into(),FileKind::Events,"add_namespace=gov country_event={id=gov.1 is_triggered_only=yes option={country_event={id=gov.2}}} country_event={id=gov.2 is_triggered_only=yes hidden=yes trigger={has_tech=target has_completed_focus=first has_global_flag=focus_done} immediate={set_country_flag=event_done}}"));
    c.finish();
    let tc = TechnologyCatalog::from_catalog(&TechSource::from_text(
        Kind::Technology,
        "common/technologies/fixture.txt",
        "technologies={target={allow={has_completed_focus=first date>1936.1.1}} unknown={}}",
    ));
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={if={limit={has_completed_focus=first has_tech=target has_global_flag=focus_done} set_country_flag=pulse_done}}}}").unwrap();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.country_political_power = Some(50.);
    f.triggers
        .country
        .completed_focuses
        .insert("first".into(), false);
    f.triggers
        .country
        .completed_focuses
        .insert("bad".into(), false);
    f.triggers
        .country
        .technologies
        .insert("target".into(), false);
    w.countries.insert("GER".into(), f);
    (w, p, c, tc)
}
fn cal() -> Option<CivilCalendar> {
    Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap())
}
fn focus(id: &str, at: u64) -> GovernanceStep {
    GovernanceStep::Focus {
        at: GameHour(at),
        country: "GER".into(),
        id: id.into(),
        caller_confirmed: Truth::True,
    }
}
fn research(id: &str, at: u64) -> GovernanceStep {
    GovernanceStep::Research {
        at: GameHour(at),
        country: "GER".into(),
        id: id.into(),
        confirmation: confirmed(),
    }
}
fn pulse(at: u64) -> GovernanceStep {
    GovernanceStep::Scenario(ScenarioStep::Pulse {
        at: GameHour(at),
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
    })
}
fn event(at: u64) -> GovernanceStep {
    GovernanceStep::Scenario(ScenarioStep::Event {
        at: GameHour(at),
        request: ExplicitEventOccurrence {
            call_index: 0,
            scope: EventScope::Country("GER".into()),
            scheduled_at: GameHour(at),
            caller_reached: Truth::True,
            draws: None,
            option: None,
        },
        progress: FocusProgress::default(),
    })
}
#[test]
fn same_hour_governance_commits_shared_canonical_facts_and_global() {
    let (w, p, c, t) = fixture();
    let mut s = GovernanceScenarioRunner::new(
        w,
        &p,
        &c,
        &t,
        vec![
            focus("first", 24),
            research("target", 24),
            pulse(24),
            event(24),
        ],
        cal(),
    )
    .unwrap();
    let a = s.advance_budgeted(2).unwrap();
    assert!(!a.complete);
    assert!(
        matches!(&a.receipts[0],GovernanceReceipt::Focus{index:0,receipt} if receipt.applied==2)
    );
    assert!(
        matches!(&a.receipts[1],GovernanceReceipt::Research{index:1,receipt} if receipt.researched)
    );
    let b = s.advance_budgeted(2).unwrap();
    assert!(b.complete);
    assert!(
        matches!(&b.receipts[0],GovernanceReceipt::Pulse{index:2,receipt} if receipt.applied==1)
    );
    assert!(
        matches!(&b.receipts[1],GovernanceReceipt::Event{index:3,receipt} if receipt.applied==1)
    );
    let f = &s.world().countries["GER"];
    assert!(f.triggers.country.completed_focuses["first"]);
    assert!(f.triggers.country.technologies["target"]);
    assert!(f.triggers.country.flags["pulse_done"]);
    assert!(f.triggers.country.flags["event_done"]);
    assert_eq!(f.country_political_power, Some(55.));
    assert!(f.triggers.observed_date.is_none());
    assert!(s.world().global_flags["focus_done"]);
    assert_eq!(s.now(), GameHour(24));
    assert_eq!(s.completed_steps(), 4);
    assert!(s.advance_budgeted(1).unwrap().receipts.is_empty());
}
#[test]
fn failed_governance_row_keeps_prior_commit_and_is_sticky() {
    let (w, p, c, t) = fixture();
    let mut s = GovernanceScenarioRunner::new(
        w,
        &p,
        &c,
        &t,
        vec![focus("first", 24), focus("bad", 48), pulse(48)],
        cal(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(3),Err(GovernanceRunError::Halted{failure,receipts}) if receipts.len()==1 && failure.index==1 && failure.at==GameHour(48) && matches!(failure.issue,GovernanceIssue::Focus(FocusCompletionError::RewardHalt{reason:HaltReason::UnsupportedEffect,..})))
    );
    assert_eq!(s.now(), GameHour(24));
    assert_eq!(
        s.world().countries["GER"].country_political_power,
        Some(55.)
    );
    assert!(
        !s.world().countries["GER"]
            .triggers
            .country
            .completed_focuses["bad"]
    );
    assert!(!s.world().global_flags.contains_key("bad"));
    assert!(s.world().countries["GER"].triggers.observed_date.is_none());
    assert!(
        matches!(s.advance_budgeted(2),Err(GovernanceRunError::Halted{receipts,..}) if receipts.is_empty())
    );
    let (w, p, c, t) = fixture();
    let mut s = GovernanceScenarioRunner::new(
        w,
        &p,
        &c,
        &t,
        vec![focus("first", 24), research("unknown", 48), pulse(48)],
        cal(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(3),Err(GovernanceRunError::Halted{failure,receipts}) if receipts.len()==1 && failure.index==1 && matches!(failure.issue,GovernanceIssue::Research(ResearchCompletionError::ResearchStatusUnknown)))
    );
    assert_eq!(s.now(), GameHour(24));
    assert!(
        !s.world().countries["GER"]
            .triggers
            .country
            .technologies
            .contains_key("unknown")
    );
    assert!(s.world().countries["GER"].triggers.observed_date.is_none());
}
#[test]
fn chronology_confirmation_and_filtered_scenario_error_indices_are_explicit() {
    let (w, p, c, t) = fixture();
    assert!(matches!(
        GovernanceScenarioRunner::new(
            w,
            &p,
            &c,
            &t,
            vec![focus("first", 24), research("target", 23)],
            cal()
        ),
        Err(GovernanceBuildError::Backwards { index: 1, .. })
    ));
    let (w, p, c, t) = fixture();
    let mut step = focus("first", 24);
    if let GovernanceStep::Focus {
        caller_confirmed, ..
    } = &mut step
    {
        *caller_confirmed = Truth::Unknown
    }
    assert!(matches!(
        GovernanceScenarioRunner::new(w, &p, &c, &t, vec![step], cal()),
        Err(GovernanceBuildError::FocusUnconfirmed { index: 0, .. })
    ));
    let (w, p, c, t) = fixture();
    let mut step = research("target", 24);
    if let GovernanceStep::Research { confirmation, .. } = &mut step {
        confirmation.slot_confirmed = false;
    }
    assert!(matches!(
        GovernanceScenarioRunner::new(w, &p, &c, &t, vec![focus("first", 24), step], cal()),
        Err(GovernanceBuildError::ResearchUnconfirmed { index: 1, .. })
    ));
    let (w, p, c, t) = fixture();
    let mut step = pulse(24);
    if let GovernanceStep::Scenario(ScenarioStep::Pulse { declaration, .. }) = &mut step {
        *declaration = 999;
    }
    assert!(matches!(
        GovernanceScenarioRunner::new(
            w,
            &p,
            &c,
            &t,
            vec![focus("first", 24), research("target", 24), step],
            cal()
        ),
        Err(GovernanceBuildError::Scenario { index: Some(2), .. })
    ));
}

#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_hungarian_focus_then_construction_research_are_explicit_observations() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let c = Catalog::load(&root).unwrap();
    let t = TechnologyCatalog::from_catalog(&TechSource::load(&root).unwrap());
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("HUN".into());
    f.country_political_power = Some(50.);
    f.triggers
        .country
        .completed_focuses
        .insert("HUN_balanced_budget".into(), false);
    f.triggers
        .country
        .completed_focuses
        .insert("HUN_economic_intervention".into(), false);
    f.triggers
        .country
        .technologies
        .insert("construction1".into(), true);
    f.triggers
        .country
        .technologies
        .insert("construction2".into(), false);
    w.countries.insert("HUN".into(), f);
    let mut p = PulseCatalog::default();
    p.add_text("synthetic_pulse.txt","on_actions={on_daily_HUN={effect={if={limit={has_completed_focus=HUN_balanced_budget has_tech=construction2} set_country_flag=observed_both}}}}").unwrap();
    let steps = vec![
        GovernanceStep::Focus {
            at: GameHour(24),
            country: "HUN".into(),
            id: "HUN_balanced_budget".into(),
            caller_confirmed: Truth::True,
        },
        GovernanceStep::Research {
            at: GameHour(24),
            country: "HUN".into(),
            id: "construction2".into(),
            confirmation: confirmed(),
        },
        GovernanceStep::Scenario(ScenarioStep::Pulse {
            at: GameHour(24),
            declaration: 0,
            scope: PulseScope::Country("HUN".into()),
        }),
    ];
    let mut r = GovernanceScenarioRunner::new(w, &p, &c, &t, steps, cal()).unwrap();
    let batch = r.advance_budgeted(3).unwrap();
    assert!(batch.complete);
    assert!(
        matches!(&batch.receipts[0],GovernanceReceipt::Focus{index:0,receipt} if receipt.applied==1&&receipt.id=="HUN_balanced_budget")
    );
    assert!(
        matches!(&batch.receipts[1],GovernanceReceipt::Research{index:1,receipt} if receipt.technology=="construction2"&&receipt.source.ends_with("industry.txt")&&receipt.researched)
    );
    assert!(
        matches!(&batch.receipts[2],GovernanceReceipt::Pulse{index:2,receipt} if receipt.applied==1)
    );
    let f = &r.world().countries["HUN"];
    assert_eq!(f.country_political_power, Some(170.));
    assert!(f.triggers.country.flags["observed_both"]);
    assert!(f.triggers.country.completed_focuses["HUN_balanced_budget"]);
    assert!(f.triggers.country.technologies["construction2"]);
    assert!(f.triggers.observed_date.is_none());
}
