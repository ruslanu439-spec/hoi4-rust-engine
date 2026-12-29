use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    registry::parse_registry,
    script::{Entry, Value, parse},
    triggers::{Scope, Truth, evaluate},
};

fn observed(scope: Scope) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    f.variables.insert("x".into(), -2.125);
    f.variables.insert("y".into(), 1.25);
    f
}

fn check(text: &str, facts: &RuntimeFacts) -> Truth {
    facts.evaluate(&parse(text).unwrap())
}

#[test]
fn documented_variable_forms_compare_exact_local_observations() {
    for scope in [Scope::Country, Scope::State] {
        let f = observed(scope);
        for (text, expected) in [
            ("check_variable={x=-2.125}", Truth::True),
            ("check_variable={x=-2.124}", Truth::False),
            ("check_variable={x<y}", Truth::True),
            ("check_variable={x>y}", Truth::False),
            (
                "check_variable={var=x value=-2.125 compare=equals}",
                Truth::True,
            ),
            (
                "check_variable={var=x value=y compare=not_equals}",
                Truth::True,
            ),
            (
                "check_variable={var=x value=y compare=less_than}",
                Truth::True,
            ),
            (
                "check_variable={var=x value=-2.125 compare=less_than_or_equals}",
                Truth::True,
            ),
            (
                "check_variable={var=x value=-2.125 compare=greater_than}",
                Truth::False,
            ),
            (
                "check_variable={var=x value=-2.125 compare=greater_than_or_equals}",
                Truth::True,
            ),
            ("check_variable={x=y compare=less_than}", Truth::True),
            (
                "check_variable={var=x value=y compare=less_than tooltip=variable_comparison_tt}",
                Truth::True,
            ),
            (
                "OR={check_variable={x>y} check_variable={y=1.25}}",
                Truth::True,
            ),
            ("NOT={check_variable={y=-2.125}}", Truth::True),
        ] {
            assert_eq!(check(text, &f), expected, "{text} @{scope:?}");
        }
        assert_eq!(
            evaluate(&parse("check_variable={x<y}").unwrap(), &f.triggers),
            Truth::Unknown
        );
    }
}

#[test]
fn malformed_dynamic_absent_and_imprecise_variables_remain_unknown() {
    let mut f = observed(Scope::Country);
    for (k, v) in [
        ("ROOT.x", 2.0),
        ("ROOT", 2.0),
        ("random", 0.5),
        ("global.x", 2.0),
        ("imprecise", 0.0001),
        ("oversized", 1_000_000.0),
        ("nan", f64::NAN),
        ("infinite", f64::INFINITY),
        ("edge", 999_999.999),
    ] {
        f.variables.insert(k.into(), v);
    }
    assert_eq!(check("check_variable={edge=999999.999}", &f), Truth::True);
    for text in [
        "check_variable={missing=0}",
        "check_variable={x<missing}",
        "NOT={check_variable={missing=0}}",
        "check_variable={x=0.0001}",
        "check_variable={imprecise>0}",
        "check_variable={x<oversized}",
        "check_variable={x<1000000}",
        "check_variable={x<nan}",
        "check_variable={infinite>0}",
        "check_variable={ROOT.x=2}",
        "check_variable={x=ROOT}",
        "check_variable={global.x=2}",
        "check_variable={random=0.5}",
        "check_variable={x=var:y}",
        "check_variable={x=constant:y}",
        "check_variable={x=0e0}",
        "check_variable={var=x value=y}",
        "check_variable={var=x value=y compare=maybe}",
        "check_variable={var=x value=y compare=equals value=x}",
        "check_variable={x=y compare=equals compare=not_equals}",
        "check_variable={x>y compare=equals}",
        "check_variable={x=y y=x}",
        "check_variable={x=y tooltip={value=x}}",
        "check_variable={var=x value={expression=yes} compare=equals}",
        "check_variable=x",
    ] {
        assert_eq!(check(text, &f), Truth::Unknown, "{text}");
    }
    f.triggers.scope = Scope::Unknown;
    assert_eq!(check("check_variable={x<y}", &f), Truth::Unknown);
}

#[test]
fn effect_guards_observe_current_variable_and_unknown_halts_without_default() {
    let mut f = observed(Scope::State);
    let entries = parse(
        "set_variable={x=1.25}
         if={limit={check_variable={x=y}}
             add_to_variable={x=0.25}
             if={limit={check_variable={var=x value=1.5 compare=equals}}
                 set_state_flag=selected}
             else={set_state_flag=wrong}}
         else={set_state_flag=wrong}
         clear_variable=x
         if={limit={check_variable={x=0}} set_state_flag=wrong}
         else={set_state_flag=wrong}",
    )
    .unwrap();
    let report = execute(&entries, &mut f);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnknownCondition);
    assert_eq!(f.state_flags.get("selected"), Some(&true));
    assert!(!f.state_flags.contains_key("wrong"));
    assert!(!f.variables.contains_key("x"));
    assert_eq!(check("check_variable={x=0}", &f), Truth::Unknown);
}

fn find_check<'a>(entries: &'a [Entry], var: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Block(items),
        } if key == "check_variable"
            && op == "="
            && items
                .iter()
                .any(|item| matches!(item,Entry::Assign{key,..} if key==var)) =>
        {
            Some(e)
        }
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_check(items, var),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn actual_tagged_pulse_variable_conditions_use_only_explicitly_supplied_values() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(
        parse_registry(&docs, "Triggers")
            .commands
            .contains_key("check_variable")
    );
    let monthly =
        parse(&std::fs::read_to_string(root.join("common/on_actions/00_on_actions.txt")).unwrap())
            .unwrap();
    let weekly = parse(
        &std::fs::read_to_string(root.join("common/on_actions/06_bftb_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let freight = find_check(&monthly, "GER_narvik_shipments").unwrap();
    let loyalty = find_check(&weekly, "BUL_bs_loyalty_factor").unwrap();
    let mut f = observed(Scope::Country);
    let eval = |entry: &Entry, facts: &RuntimeFacts| facts.evaluate(std::slice::from_ref(entry));
    assert_eq!(eval(freight, &f), Truth::Unknown);
    f.variables.insert("GER_narvik_shipments".into(), 5.0);
    assert_eq!(eval(freight, &f), Truth::False);
    f.variables.insert("GER_narvik_shipments".into(), 6.0);
    assert_eq!(eval(freight, &f), Truth::True);
    f.variables.insert("BUL_bs_loyalty_factor".into(), 0.75);
    assert_eq!(eval(loyalty, &f), Truth::Unknown);
    f.variables
        .insert("BUL_random_ff_approaching_faction_chance".into(), 0.75);
    assert_eq!(eval(loyalty, &f), Truth::True);
    f.variables
        .insert("BUL_random_ff_approaching_faction_chance".into(), 0.751);
    assert_eq!(eval(loyalty, &f), Truth::False);
}
