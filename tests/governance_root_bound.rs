use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    event_runtime::{EventScope, ExplicitEventOccurrence},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        GovernanceBuildError, GovernanceIssue, GovernanceReceipt, GovernanceRunError,
        GovernanceScenarioRunner, GovernanceStep, PulseCatalog, PulseScope,
        RootBoundLiteralActionSelection, ScenarioStep,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    tech_rules::TechnologyCatalog,
    triggers::{Scope, Truth},
};
fn tag(s: &str) -> PulseScope {
    PulseScope::Country(s.into())
}
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["DEN", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        w.countries.insert(tag.into(), f);
    }
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::State;
    f.triggers.state.id = Some(7);
    w.states.insert(7, f);
    w
}
fn catalogs() -> (PulseCatalog, Catalog, TechnologyCatalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_DEN={effect={set_country_flag=ready}} on_daily_FRA={effect={if={limit={has_global_flag=bound_global} set_country_flag=consumer}}}}").unwrap();
    let mut e = Catalog::default();
    assert!(e.add_text("events/test.txt".into(),FileKind::Events,"country_event={id=fixture.1 is_triggered_only=yes option={country_event={id=fixture.2}}} country_event={id=fixture.2 is_triggered_only=yes hidden=yes trigger={has_global_flag=bound_global} immediate={set_country_flag=event_seen}}"));
    e.finish();
    (p, e, TechnologyCatalog::default())
}
fn row(at: u64, actions: Vec<(PulseScope, PulseScope, &str)>) -> GovernanceStep {
    GovernanceStep::RootBoundLiteral {
        at: GameHour(at),
        caller_confirmed: Truth::True,
        actions: actions
            .into_iter()
            .map(
                |(current, root, source_text)| RootBoundLiteralActionSelection {
                    current,
                    root,
                    source_text: source_text.into(),
                },
            )
            .collect(),
    }
}
fn pulse(at: u64, declaration: usize, country: &str) -> GovernanceStep {
    GovernanceStep::Scenario(ScenarioStep::Pulse {
        at: GameHour(at),
        declaration,
        scope: tag(country),
    })
}
fn event(at: u64) -> GovernanceStep {
    GovernanceStep::Scenario(ScenarioStep::Event {
        at: GameHour(at),
        request: ExplicitEventOccurrence {
            call_index: 0,
            scope: EventScope::Country("FRA".into()),
            scheduled_at: GameHour(at),
            caller_reached: Truth::True,
            draws: None,
            option: None,
        },
        progress: FocusProgress::default(),
    })
}
fn cal() -> Option<CivilCalendar> {
    Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap())
}
#[test]
fn timed_root_actions_share_draft_calendar_and_caller_order() {
    let (p, e, t) = catalogs();
    let steps = vec![
        pulse(24, 0, "DEN"),
        row(
            24,
            vec![
                (
                    tag("FRA"),
                    tag("DEN"),
                    "if={limit={ROOT={date>1936.1.1 has_country_flag=ready}} ROOT={set_country_flag=bound set_global_flag=bound_global} set_country_flag=current}",
                ),
                (
                    tag("FRA"),
                    PulseScope::State(7),
                    "ROOT={set_state_flag=state_bound}",
                ),
                (
                    PulseScope::State(7),
                    tag("DEN"),
                    "if={limit={ROOT={has_country_flag=bound}} set_state_flag=observed_root}",
                ),
            ],
        ),
        pulse(24, 1, "FRA"),
        event(24),
    ];
    let mut s = GovernanceScenarioRunner::new(world(), &p, &e, &t, steps, cal()).unwrap();
    let a = s.advance_budgeted(2).unwrap();
    assert!(!a.complete);
    assert!(
        matches!(&a.receipts[1],GovernanceReceipt::RootBoundLiteral{index:1,receipts} if receipts.len()==3&&receipts.iter().map(|r|r.applied).sum::<usize>()==5)
    );
    let b = s.advance_budgeted(2).unwrap();
    assert!(b.complete);
    assert!(
        matches!(&b.receipts[0],GovernanceReceipt::Pulse{index:2,receipt} if receipt.applied==1)
    );
    assert!(
        matches!(&b.receipts[1],GovernanceReceipt::Event{index:3,receipt} if receipt.applied==1)
    );
    let w = s.world();
    assert!(w.countries["DEN"].triggers.country.flags["bound"]);
    assert!(w.countries["FRA"].triggers.country.flags["current"]);
    assert!(w.countries["FRA"].triggers.country.flags["consumer"]);
    assert!(w.countries["FRA"].triggers.country.flags["event_seen"]);
    assert!(w.states[&7].state_flags["state_bound"]);
    assert!(w.states[&7].state_flags["observed_root"]);
    assert!(w.global_flags["bound_global"]);
    assert!(
        w.countries
            .values()
            .chain(w.states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
    assert_eq!(s.now(), GameHour(24));
}
#[test]
fn invalid_selected_root_row_rolls_back_earlier_blocks_and_is_sticky() {
    let (p, e, t) = catalogs();
    let steps = vec![
        pulse(24, 0, "DEN"),
        row(
            48,
            vec![
                (
                    tag("FRA"),
                    tag("DEN"),
                    "ROOT={set_country_flag=bad} set_global_flag=bad",
                ),
                (tag("FRA"), tag("DEN"), "ROOT={unsupported=yes}"),
            ],
        ),
        pulse(48, 1, "FRA"),
    ];
    let mut s = GovernanceScenarioRunner::new(world(), &p, &e, &t, steps, cal()).unwrap();
    assert!(
        matches!(s.advance_budgeted(3),Err(GovernanceRunError::Halted{failure,receipts}) if failure.index==1&&failure.at==GameHour(48)&&receipts.len()==1&&matches!(failure.issue,GovernanceIssue::RootBoundLiteral(ref err) if err.block==1&&err.path==vec![0,0]&&err.reason==HaltReason::UnsupportedEffect))
    );
    assert!(s.world().countries["DEN"].triggers.country.flags["ready"]);
    assert!(
        !s.world().countries["DEN"]
            .triggers
            .country
            .flags
            .contains_key("bad")
    );
    assert!(s.world().global_flags.is_empty());
    assert_eq!(s.now(), GameHour(24));
    assert!(
        matches!(s.advance_budgeted(2),Err(GovernanceRunError::Halted{receipts,..}) if receipts.is_empty())
    );
}
#[test]
fn bounded_preflight_and_missing_valid_root_distinct() {
    let (p, e, t) = catalogs();
    let mut step = row(0, vec![(tag("FRA"), tag("DEN"), "set_country_flag=ok")]);
    if let GovernanceStep::RootBoundLiteral {
        caller_confirmed, ..
    } = &mut step
    {
        *caller_confirmed = Truth::Unknown;
    }
    assert!(matches!(
        GovernanceScenarioRunner::new(world(), &p, &e, &t, vec![step], cal()),
        Err(GovernanceBuildError::RootBoundUnconfirmed { index: 0, .. })
    ));
    assert!(matches!(
        GovernanceScenarioRunner::new(
            world(),
            &p,
            &e,
            &t,
            vec![row(0, vec![(tag("FR"), tag("DEN"), "set_country_flag=ok")])],
            cal()
        ),
        Err(GovernanceBuildError::RootBoundScopeSyntax {
            index: 0,
            action_index: 0,
            root: false
        })
    ));
    assert!(matches!(
        GovernanceScenarioRunner::new(
            world(),
            &p,
            &e,
            &t,
            vec![row(
                0,
                vec![(tag("FRA"), PulseScope::State(0), "set_country_flag=ok")]
            )],
            cal()
        ),
        Err(GovernanceBuildError::RootBoundScopeSyntax {
            index: 0,
            action_index: 0,
            root: true
        })
    ));
    assert!(matches!(
        GovernanceScenarioRunner::new(
            world(),
            &p,
            &e,
            &t,
            vec![row(0, vec![(tag("FRA"), tag("DEN"), "ROOT={")])],
            cal()
        ),
        Err(GovernanceBuildError::RootBoundParse {
            index: 0,
            action_index: 0,
            ..
        })
    ));
    let big = format!("ROOT={{{}}}", "set_country_flag=ok ".repeat(1000));
    assert!(matches!(
        GovernanceScenarioRunner::new(
            world(),
            &p,
            &e,
            &t,
            vec![row(0, vec![(tag("FRA"), tag("DEN"), &big)])],
            cal()
        ),
        Err(GovernanceBuildError::RootBoundBounds { index: 0 })
    ));
    let mut s = GovernanceScenarioRunner::new(
        world(),
        &p,
        &e,
        &t,
        vec![row(
            0,
            vec![
                (tag("FRA"), tag("DEN"), "set_country_flag=ok"),
                (tag("FRA"), tag("ZZZ"), "set_country_flag=bad"),
            ],
        )],
        cal(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(1),Err(GovernanceRunError::Halted{failure,receipts}) if receipts.is_empty()&&matches!(failure.issue,GovernanceIssue::RootBoundLiteral(ref e) if e.block==1&&e.path.is_empty()))
    );
    assert!(s.world().countries["FRA"].triggers.country.flags.is_empty());
}

#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_den_root_bound_fragment_then_independent_consumer() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let text =
        std::fs::read_to_string(root.join("common/on_actions/09_aat_on_actions.txt")).unwrap();
    let lines: Vec<_> = text.lines().collect();
    // Exact isolated on_subject_free source fragment, loaded from installation.
    // No original body is reconstructed/copied into the test itself.
    let source = lines[2466..2476].join("\n");
    let parsed = hoi4_data_engine::script::parse(&source).unwrap();
    assert_eq!(parsed.len(), 1);
    assert!(
        matches!(&parsed[0],hoi4_data_engine::script::Entry::Assign{key,op,value:hoi4_data_engine::script::Value::Block(_)} if key=="if"&&op=="=")
    );
    let mut w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    for country in ["DEN", "FRA"] {
        w.countries
            .get_mut(country)
            .unwrap()
            .triggers
            .country
            .flags
            .insert("DEN_is_protectorate_flag".into(), true);
    }
    let mut p = PulseCatalog::default();
    p.add_text("synthetic_consumer.txt","on_actions={on_daily_DEN={effect={if={limit={NOT={has_country_flag=DEN_is_protectorate_flag}} set_country_flag=explicit_consumer}}}}").unwrap();
    let e = Catalog::default();
    let t = TechnologyCatalog::default();
    let mut r = GovernanceScenarioRunner::new(
        w,
        &p,
        &e,
        &t,
        vec![
            row(24, vec![(tag("FRA"), tag("DEN"), &source)]),
            pulse(24, 0, "DEN"),
        ],
        cal(),
    )
    .unwrap();
    let result = r.advance_budgeted(2).unwrap();
    assert!(result.complete);
    assert!(
        matches!(&result.receipts[0],GovernanceReceipt::RootBoundLiteral{index:0,receipts} if receipts.len()==1&&receipts[0].applied==1&&receipts[0].selected_branches==1)
    );
    assert!(
        matches!(&result.receipts[1],GovernanceReceipt::Pulse{index:1,receipt} if receipt.applied==1)
    );
    assert_eq!(
        r.world().countries["DEN"].triggers.country.flags["DEN_is_protectorate_flag"],
        false
    );
    assert!(r.world().countries["FRA"].triggers.country.flags["DEN_is_protectorate_flag"]);
    assert!(r.world().countries["DEN"].triggers.country.flags["explicit_consumer"]);
}
#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_second_daily_ast_halts_atomically_and_isolated_prefix_projects_arithmetic() {
    use hoi4_data_engine::on_actions::{Period, PulseRunner, Schedule, Selection};
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/on_actions/16_taog_on_actions.txt");
    let mut p = PulseCatalog::default();
    p.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let found: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.hook.period == Period::Daily
                && d.hook.tag.as_deref() == Some("AST")
                && d.effect_members.len() > 1
        })
        .collect();
    assert_eq!(found.len(), 1);
    let id = found[0].0;
    assert!(found[0].1.verified_shape());
    // Deliberately synthetic observations isolate the represented arithmetic.
    // No assertion of DLC entitlement, campaign state, or actual elections.
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("AST".into());
    f.triggers.country.original_tag = Some("AST".into());
    f.triggers.country.government = Some("democratic".into());
    f.country_political_power = Some(50.);
    f.triggers.dlc.insert("Thunder at Our Gates".into(), false);
    for focus in [
        "AST_australia_first",
        "AST_against_war_and_fascism",
        "AST_war_is_coming",
        "AST_the_ultimate_overseas_duty",
    ] {
        f.triggers
            .country
            .completed_focuses
            .insert(focus.into(), false);
    }
    for idea in [
        "AST_country_party_influence_uap",
        "AST_country_party_influence_alp",
    ] {
        f.triggers.country.ideas.insert(idea.into(), false);
    }
    for flag in ["AST_labor_campaign_tour_flag", "AST_1939_start"] {
        f.triggers.country.flags.insert(flag.into(), false);
    }
    f.variables.insert("AST_campaigning_for_party".into(), 1.);
    f.variables.insert("AST_uap_votes_var".into(), 40.);
    f.variables.insert("AST_alp_votes_var".into(), 60.);
    let mut w = RuntimeWorld::default();
    w.countries.insert("AST".into(), f);
    let mut r = PulseRunner::new_with_calendar(
        w,
        &p,
        vec![Selection {
            declaration: id,
            scope: tag("AST"),
            schedule: Schedule::Once(GameHour(0)),
        }],
        cal().unwrap(),
    )
    .unwrap();
    // The whole original declaration contains an unsupported control shape
    // in a later block; do not claim completion or publish the earlier prefix.
    let failure = r.advance_budgeted(GameHour(0), 1).unwrap_err();
    assert!(
        matches!(failure,hoi4_data_engine::on_actions::PulseRunError::Halted{failure,receipts}
        if receipts.is_empty()&&matches!(&failure.issue,hoi4_data_engine::on_actions::PulseRunIssue::Preview(
            hoi4_data_engine::on_actions::PreviewError::Halt{effect:9,member:9,reason:HaltReason::InvalidShape,path}) if path.as_slice()==[0]))
    );
    let f = &r.world().countries["AST"];
    assert_eq!(f.variables["AST_uap_votes_var"], 40.);
    assert_eq!(f.variables["AST_alp_votes_var"], 60.);
    assert!(f.triggers.observed_date.is_none());

    // Independently project only the explicitly selected first nine source
    // effect blocks. This measures a supported prefix, never a whole hook.
    let mut prefix = RuntimeWorld::default();
    let mut observed = f.clone();
    observed.triggers.observed_date = Some(DateLabel::new(1936, 1, 1));
    prefix.countries.insert("AST".into(), observed);
    let actions: Vec<_> = (0..9)
        .map(|effect| {
            hoi4_data_engine::runtime::RuntimeAction::Country(
                "AST",
                p.effect_entries(id, effect).unwrap(),
            )
        })
        .collect();
    let reports = prefix.execute_batch(&actions).unwrap();
    assert_eq!(
        reports.iter().map(|report| report.applied).sum::<usize>(),
        8
    );
    let f = &prefix.countries["AST"];
    assert_eq!(f.variables["AST_uap_votes_var"], 40.05);
    assert_eq!(f.variables["AST_alp_votes_var"], 59.95);
    assert_eq!(f.country_political_power, Some(50.));
}
