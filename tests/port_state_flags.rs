use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    history::{Date, read_state_snapshot},
    registry::parse_registry,
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{Scope, Truth, evaluate},
};

fn state_facts() -> RuntimeFacts {
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::State;
    facts
}

#[test]
fn state_flag_query_uses_canonical_map_and_only_unqualified_presence() {
    let mut facts = state_facts();
    let observed = parse("has_state_flag=flag-a").unwrap();
    let negated = parse("NOT={has_state_flag=flag-a}").unwrap();
    assert_eq!(facts.evaluate(&observed), Truth::Unknown);
    assert_eq!(facts.evaluate(&negated), Truth::Unknown);
    let set = parse("set_state_flag=flag-a").unwrap();
    assert!(execute(&set, &mut facts).complete());
    assert_eq!(facts.evaluate(&observed), Truth::True);
    assert_eq!(evaluate(&observed, &facts.triggers), Truth::Unknown);
    assert_eq!(facts.evaluate(&negated), Truth::False);
    assert_eq!(
        facts.evaluate(
            &parse("AND={has_state_flag=flag-a OR={always=no has_state_flag=flag-a}}").unwrap()
        ),
        Truth::True
    );
    // A directly supplied map entry does not authorize interpretation of
    // unresolved scope-qualified or parameterized flag forms.
    facts.state_flags.insert("ROOT.flag".into(), true);
    for unsupported in [
        "has_state_flag=ROOT.flag",
        "has_state_flag={flag=flag-a value>0}",
        "has_state_flag={flag=flag-a days>2}",
        "has_state_flag>flag-a",
    ] {
        assert_eq!(
            facts.evaluate(&parse(unsupported).unwrap()),
            Truth::Unknown,
            "{unsupported}"
        );
    }
    assert!(execute(&parse("clr_state_flag=flag-a").unwrap(), &mut facts).complete());
    assert_eq!(facts.state_flags["flag-a"], false);
    assert_eq!(facts.evaluate(&observed), Truth::False);
    assert_eq!(facts.evaluate(&negated), Truth::True);
    facts.triggers.scope = Scope::Country;
    facts.triggers.country.flags.insert("flag-a".into(), true);
    assert_eq!(facts.evaluate(&observed), Truth::Unknown);
    assert_eq!(
        facts.evaluate(&parse("has_country_flag=flag-a").unwrap()),
        Truth::True
    );
}

#[test]
fn effect_conditions_see_set_clear_and_halt_on_absent_state_flags() {
    let mut facts = state_facts();
    let effects = parse(
        "set_state_flag=seen
         if={limit={has_state_flag=seen} set_state_flag=yes_branch}
         else={set_state_flag=wrong_branch}
         clr_state_flag=seen
         if={limit={has_state_flag=seen} set_state_flag=wrong_branch}
         else_if={limit={NOT={has_state_flag=seen}} set_state_flag=clear_branch}
         else={set_state_flag=wrong_branch}",
    )
    .unwrap();
    let report = execute(&effects, &mut facts);
    assert!(report.complete(), "{report:?}");
    assert_eq!((report.applied, report.selected_branches), (4, 2));
    assert_eq!(facts.state_flags["seen"], false);
    assert_eq!(facts.state_flags["yes_branch"], true);
    assert_eq!(facts.state_flags["clear_branch"], true);
    assert!(!facts.state_flags.contains_key("wrong_branch"));
    let unknown = parse("if={limit={has_state_flag=absent} set_state_flag=wrong_branch} else={set_state_flag=wrong_branch}").unwrap();
    let report = execute(&unknown, &mut facts);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnknownCondition);
    assert!(!facts.state_flags.contains_key("wrong_branch"));
    assert!(!facts.state_flags.contains_key("absent"));
}

#[test]
fn runtime_world_state_flags_are_isolated_and_batch_rollback_safe() {
    let mut world = RuntimeWorld::default();
    for id in [7, 8] {
        let s = read_state_snapshot(
            &format!("state={{id={id} history={{owner=GER}}}}"),
            Date(1936, 1, 1),
        )
        .unwrap();
        world.insert_state(&s);
    }
    let observed = parse("has_state_flag=known").unwrap();
    let set = parse("set_state_flag=known").unwrap();
    let clear = parse("clr_state_flag=known").unwrap();
    assert_eq!(world.eval_state(7, &observed), Truth::Unknown);
    assert!(world.execute_state(7, &set).unwrap().complete());
    assert_eq!(world.eval_state(7, &observed), Truth::True);
    assert_eq!(world.eval_state(8, &observed), Truth::Unknown);
    assert!(world.execute_state(7, &clear).unwrap().complete());
    assert_eq!(world.eval_state(7, &observed), Truth::False);
    let failed = parse("if={limit={has_state_flag=never_observed} set_state_flag=wrong}").unwrap();
    assert!(
        world
            .execute_batch(&[
                RuntimeAction::State(7, &set),
                RuntimeAction::State(8, &failed),
            ])
            .is_err()
    );
    assert_eq!(world.eval_state(7, &observed), Truth::False);
    assert_eq!(world.eval_state(8, &observed), Truth::Unknown);
    assert_eq!(world.eval_state(999, &observed), Truth::Unknown);
}

fn find_flag<'a>(entries: &'a [Entry], name: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(a),
        } if key == "has_state_flag" && op == "=" && a == name => Some(e),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_flag(items, name),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn original_swedish_literal_state_flag_gate_reads_explicit_runtime_changes() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(parse_registry(&docs, "Triggers").commands["has_state_flag"].contains("STATE"));
    let event_entries =
        parse(&std::fs::read_to_string(root.join("events/AAT_Sweden.txt")).unwrap()).unwrap();
    let name = "SWE_nordland_claims";
    let predicate =
        find_flag(&event_entries, name).expect("installed literal state flag predicate");
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let pred = std::slice::from_ref(predicate);
    // This fixture does not claim the scenario or event fired; it exercises the
    // installed literal against an isolated explicit runtime observation.
    assert_eq!(world.eval_state(64, pred), Truth::Unknown);
    assert!(
        world
            .execute_state(64, &parse(&format!("set_state_flag={name}")).unwrap())
            .unwrap()
            .complete()
    );
    assert_eq!(world.eval_state(64, pred), Truth::True);
    assert!(
        world
            .execute_state(64, &parse(&format!("clr_state_flag={name}")).unwrap())
            .unwrap()
            .complete()
    );
    assert_eq!(world.eval_state(64, pred), Truth::False);
}
