use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::{
        Period, PreviewError, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope,
        Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::GameHour,
    script::parse,
    scripted_triggers::{ResolveError, ScriptedTriggerCatalog},
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};
fn state(id: u32) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::State;
    f.triggers.state.id = Some(id);
    f
}
#[test]
fn literal_full_control_is_independent_of_ownership_and_missing_membership() {
    let mut f = state(144);
    f.triggers.state.owner = Some("GER".into());
    f.triggers.country.controlled_states.insert(144, true);
    assert_eq!(f.evaluate(&parse("is_owned_by=GER").unwrap()), True);
    let ger = parse("is_fully_controlled_by=GER").unwrap();
    let fra = parse("is_fully_controlled_by=FRA").unwrap();
    assert_eq!(f.evaluate(&ger), Unknown);
    f.triggers
        .state
        .fully_controlled_by
        .insert("GER".into(), true);
    assert_eq!(f.evaluate(&ger), True);
    assert_eq!(f.evaluate(&fra), Unknown);
    f.triggers
        .state
        .fully_controlled_by
        .insert("FRA".into(), false);
    assert_eq!(f.evaluate(&fra), False);
    assert_eq!(f.evaluate(&ger), True);
    f.triggers
        .state
        .fully_controlled_by
        .insert("GER".into(), false);
    assert_eq!(f.evaluate(&ger), False);
    assert_eq!(
        f.evaluate(&parse("NOT={is_fully_controlled_by=GER}").unwrap()),
        True
    );
    assert_eq!(
        f.evaluate(&parse("is_fully_controlled_by=NOR").unwrap()),
        Unknown
    );
}

#[test]
fn contradictory_scope_dynamic_and_nonliteral_forms_fail_closed() {
    let mut f = state(144);
    f.triggers.state.fully_controlled_by.extend([
        ("GER".into(), true),
        ("FRA".into(), true),
        ("ITA".into(), false),
    ]);
    for tag in ["GER", "FRA", "ITA", "NOR"] {
        assert_eq!(
            f.evaluate(&parse(&format!("is_fully_controlled_by={tag}")).unwrap()),
            Unknown
        );
    }
    f.triggers.state.fully_controlled_by.remove("FRA");
    // Malformed operand and unknown scopes are never interpreted even with observations.
    f.triggers
        .state
        .fully_controlled_by
        .insert("123".into(), false);
    for text in [
        "is_fully_controlled_by=ROOT",
        "is_fully_controlled_by=PREV",
        "is_fully_controlled_by=FROM",
        "is_fully_controlled_by=OWNER",
        "is_fully_controlled_by=var:tag",
        "is_fully_controlled_by=ger",
        "is_fully_controlled_by=123",
        "is_fully_controlled_by={tag=GER}",
        "is_fully_controlled_by>GER",
    ] {
        assert_eq!(f.evaluate(&parse(text).unwrap()), Unknown, "{text}");
    }
    f.triggers.state.fully_controlled_by.remove("123");
    for scope in [Scope::Country, Scope::Unknown] {
        f.triggers.scope = scope;
        assert_eq!(
            f.evaluate(&parse("is_fully_controlled_by=GER").unwrap()),
            Unknown
        );
    }
    f.triggers.scope = Scope::State;
    f.triggers
        .state
        .fully_controlled_by
        .insert("D01".into(), false);
    assert_eq!(
        f.evaluate(&parse("is_fully_controlled_by=D01").unwrap()),
        False
    );
}

#[test]
fn stock_full_control_trigger_cannot_be_shadowed_by_scripted_predicate() {
    let mut c = ScriptedTriggerCatalog::default();
    let path = std::path::Path::new("common/scripted_triggers/fixture.txt");
    c.add_text(path, "is_fully_controlled_by={always=yes}")
        .unwrap();
    let call = parse("is_fully_controlled_by=yes").unwrap();
    assert_eq!(
        c.resolve(path, &call[0]).unwrap_err(),
        ResolveError::ReservedName
    );
}

fn narvik_world(shipments: f64, full_control: Option<bool>) -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    let mut ger = RuntimeFacts::default();
    ger.triggers.scope = Scope::Country;
    ger.triggers.country.tag = Some("GER".into());
    ger.triggers.country.controlled_states.insert(144, true);
    ger.triggers.country.dynamic_modifiers.extend([
        ("GER_mefo_bills_modifier".into(), false),
        ("GER_economy_of_conquest_modifier".into(), false),
    ]);
    ger.variables.insert("GER_narvik_civs".into(), 0.0);
    ger.variables
        .insert("GER_narvik_shipments".into(), shipments);
    w.countries.insert("GER".into(), ger);
    let mut control = state(144);
    control.triggers.state.owner = Some("GER".into());
    if let Some(value) = full_control {
        control
            .triggers
            .state
            .fully_controlled_by
            .insert("GER".into(), value);
    }
    w.states.insert(144, control);
    let mut mines = state(666);
    mines
        .triggers
        .state
        .dynamic_modifiers
        .insert("SWE_blown_up_mines".into(), false);
    w.states.insert(666, mines);
    w
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_narvik_monthly_hook_commits_one_counter_or_rolls_back_factory_boundary() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let path = root.join("common/on_actions/00_on_actions.txt");
    let mut c = PulseCatalog::default();
    c.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let matches: Vec<_> = c
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("GER"))
        .collect();
    assert_eq!(matches.len(), 1);
    let (id, d) = matches[0];
    assert!(d.verified_shape());
    assert_eq!(d.effect_members.len(), 1);
    let selection = || Selection {
        declaration: id,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Once(GameHour(0)),
    };
    for controlled in [Some(true), Some(false)] {
        let mut r = PulseRunner::new(narvik_world(2.0, controlled), &c, vec![selection()])
            .unwrap()
            .with_literal_scope_blocks();
        let batch = r.advance_budgeted(GameHour(0), 1).unwrap();
        assert_eq!(batch.receipts.len(), 1);
        let receipt = &batch.receipts[0];
        let count = usize::from(controlled == Some(true));
        assert_eq!((receipt.applied, receipt.selected_branches), (count, count));
        assert_eq!(
            r.world().countries["GER"].variables["GER_narvik_shipments"],
            2.0 + count as f64
        );
        assert_eq!(r.world().countries["GER"].variables["GER_narvik_civs"], 0.0);
        assert_eq!(
            r.world().states[&144].triggers.state.fully_controlled_by["GER"],
            controlled.unwrap()
        );
        assert!(r.world().global_flags.is_empty());
    }
    for (shipments, control, expected_reason, expected_path) in [
        (2.0, None, HaltReason::UnknownCondition, vec![0]),
        (
            5.0,
            Some(true),
            HaltReason::UnsupportedEffect,
            vec![0, 2, 1],
        ),
    ] {
        let mut r = PulseRunner::new(narvik_world(shipments, control), &c, vec![selection()])
            .unwrap()
            .with_literal_scope_blocks();
        let Err(PulseRunError::Halted { failure, receipts }) = r.advance_budgeted(GameHour(0), 1)
        else {
            panic!("unsupported or unknown source should halt atomically")
        };
        assert!(receipts.is_empty());
        let PulseRunIssue::Preview(PreviewError::Halt {
            effect,
            reason,
            path,
            ..
        }) = failure.issue
        else {
            panic!("expected source halt")
        };
        assert_eq!((effect, reason, path), (0, expected_reason, expected_path));
        assert_eq!(
            r.world().countries["GER"].variables["GER_narvik_shipments"],
            shipments
        );
        assert_eq!(r.world().countries["GER"].variables["GER_narvik_civs"], 0.0);
        assert!(r.world().global_flags.is_empty());
    }
}
