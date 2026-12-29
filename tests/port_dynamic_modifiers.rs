use hoi4_data_engine::{
    country::read_country_snapshot,
    effects::{HaltReason, RuntimeFacts, execute},
    facts::{country_facts, state_facts},
    history::{Date, read_state_snapshot},
    script::{Entry, Value, parse},
    triggers::{Scope, TriggerFacts, Truth, evaluate},
};
use std::path::PathBuf;

fn query(text: &str, facts: &TriggerFacts) -> Truth {
    evaluate(&parse(text).unwrap(), facts)
}

#[test]
fn literal_scalar_and_exact_block_use_independent_scope_observations() {
    let mut f = TriggerFacts::default();
    f.country
        .dynamic_modifiers
        .extend([("KnownName".into(), true), ("negative".into(), false)]);
    f.state
        .dynamic_modifiers
        .extend([("KnownName".into(), false), ("state_only".into(), true)]);
    f.scope = Scope::Country;
    assert_eq!(query("has_dynamic_modifier=KnownName", &f), Truth::True);
    assert_eq!(
        query("has_dynamic_modifier={modifier=KnownName}", &f),
        Truth::True
    );
    assert_eq!(
        query("has_dynamic_modifier={modifier=negative}", &f),
        Truth::False
    );
    assert_eq!(
        query("NOT={has_dynamic_modifier=negative}", &f),
        Truth::True
    );
    assert_eq!(query("has_dynamic_modifier=state_only", &f), Truth::Unknown);
    assert_eq!(query("has_dynamic_modifier=knownname", &f), Truth::Unknown);
    f.scope = Scope::State;
    assert_eq!(query("has_dynamic_modifier=KnownName", &f), Truth::False);
    assert_eq!(
        query("has_dynamic_modifier={modifier=state_only}", &f),
        Truth::True
    );
    assert_eq!(query("has_dynamic_modifier=negative", &f), Truth::Unknown);
    f.scope = Scope::Unknown;
    assert_eq!(query("has_dynamic_modifier=KnownName", &f), Truth::Unknown);
    assert_eq!(
        query("has_dynamic_modifier={modifier=state_only}", &f),
        Truth::Unknown
    );
}

#[test]
fn malformed_dynamic_scoped_and_targeted_modifier_forms_are_unknown() {
    let mut f = TriggerFacts {
        scope: Scope::Country,
        ..Default::default()
    };
    // Deliberately populate invalid names so rejecting their syntax, rather
    // than missing observations, is what produces Unknown.
    for key in [
        "known",
        "ROOT",
        "root",
        "FROM",
        "THIS",
        "PREV",
        "OWNER",
        "CONTROLLER",
        "OCCUPIED",
        "CAPITAL",
        "random",
        "global",
        "var",
        "global.known",
        "ROOT.known",
        "var:known",
    ] {
        f.country.dynamic_modifiers.insert(key.into(), true);
    }
    for text in [
        "has_dynamic_modifier={modifier=known scope=GER}",
        "has_dynamic_modifier={modifier=known days=5}",
        "has_dynamic_modifier={modifier=known modifier=known}",
        "has_dynamic_modifier={modifier>known}",
        "has_dynamic_modifier={modifier={known}}",
        "has_dynamic_modifier={known}",
        "has_dynamic_modifier=known { flag=other }",
        "has_dynamic_modifier={}",
        "has_dynamic_modifier>{modifier=known}",
        "has_dynamic_modifier>known",
        "has_dynamic_modifier=ROOT",
        "has_dynamic_modifier=root",
        "has_dynamic_modifier={modifier=FROM}",
        "has_dynamic_modifier=THIS",
        "has_dynamic_modifier=PREV",
        "has_dynamic_modifier=OWNER",
        "has_dynamic_modifier=CONTROLLER",
        "has_dynamic_modifier=OCCUPIED",
        "has_dynamic_modifier=CAPITAL",
        "has_dynamic_modifier=random",
        "has_dynamic_modifier=global",
        "has_dynamic_modifier=var",
        "has_dynamic_modifier=global.known",
        "has_dynamic_modifier={modifier=ROOT.known}",
        "has_dynamic_modifier={modifier=var:known}",
        "HAS_DYNAMIC_MODIFIER=known",
        "NOT={has_dynamic_modifier={modifier=known scope=GER}}",
    ] {
        assert_eq!(query(text, &f), Truth::Unknown, "{text}");
    }
}

#[test]
fn histories_do_not_guess_modifier_presence_and_writes_remain_unsupported() {
    let c =
        read_country_snapshot("add_dynamic_modifier={modifier=example}", Date(1936, 1, 1)).unwrap();
    let s = read_state_snapshot(
        "state={id=1 history={owner=GER add_dynamic_modifier={modifier=example}}}",
        Date(1936, 1, 1),
    )
    .unwrap();
    assert_eq!(
        query("has_dynamic_modifier=example", &country_facts("GER", &c)),
        Truth::Unknown
    );
    assert_eq!(
        query("has_dynamic_modifier=example", &state_facts(&s)),
        Truth::Unknown
    );

    for scope in [Scope::Country, Scope::State] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = scope;
        f.triggers
            .country
            .dynamic_modifiers
            .insert("known".into(), true);
        f.triggers
            .state
            .dynamic_modifiers
            .insert("known".into(), true);
        for text in [
            "add_dynamic_modifier={modifier=example}",
            "remove_dynamic_modifier={modifier=known}",
            "add_dynamic_modifier={modifier=known days=2}",
            "force_update_dynamic_modifier=yes",
        ] {
            let before = f.triggers.clone();
            let ast = parse(text).unwrap();
            let report = execute(&ast, &mut f);
            assert_eq!(report.halt.unwrap().reason, HaltReason::UnsupportedEffect);
            assert_eq!(report.applied, 0);
            assert_eq!(
                f.triggers.country.dynamic_modifiers,
                before.country.dynamic_modifiers
            );
            assert_eq!(
                f.triggers.state.dynamic_modifiers,
                before.state.dynamic_modifiers
            );
        }
    }
}

fn blocks<'a>(entries: &'a [Entry], name: &'a str) -> impl Iterator<Item = &'a [Entry]> + 'a {
    entries.iter().filter_map(move |entry| match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        } if key == name && op == "=" => Some(body.as_slice()),
        _ => None,
    })
}

fn pulse_guard<'a>(ast: &'a [Entry], hook: &'a str, modifier: &str) -> (&'a Entry, &'a [Entry]) {
    for wrapper in blocks(ast, "on_actions") {
        for declaration in blocks(wrapper, hook) {
            for effects in blocks(declaration, "effect") {
                for entry in effects {
                    if let Entry::Assign {
                        key,
                        op,
                        value: Value::Block(body),
                    } = entry
                    {
                        if key != "if" || op != "=" {
                            continue;
                        }
                        for limit in blocks(body, "limit") {
                            if blocks(limit,"has_dynamic_modifier").any(|fields| matches!(fields,[Entry::Assign{key,op,value:Value::Atom(name)}] if key=="modifier" && op=="=" && name==modifier)) {
                                return (entry,limit);
                            }
                        }
                    }
                }
            }
        }
    }
    panic!("exact original guard not found")
}

#[test]
#[ignore = "requires original HOI4; set HOI4_DIR"]
fn exact_swedish_and_siamese_original_pulse_guards_respect_explicit_presence() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(docs.contains("## has_dynamic_modifier"));
    assert!(docs.contains("has_dynamic_modifier = dynamic_modifier_name"));
    assert!(docs.contains("scope = GER #optional"));
    for (file, hook, tag, modifier, body_effect) in [
        (
            "09_aat_on_actions.txt",
            "on_weekly_SWE",
            "SWE",
            "SWE_folkhemmet_communism",
            "SWE_calc_communist_folkhemmet",
        ),
        (
            "16_taog_on_actions.txt",
            "on_monthly_SIA",
            "SIA",
            "idea_SIA_asian_democratic_compact",
            "SIA_update_adc",
        ),
    ] {
        let ast =
            parse(&std::fs::read_to_string(root.join("common/on_actions").join(file)).unwrap())
                .unwrap();
        let (entry, limit) = pulse_guard(&ast, hook, modifier);
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        assert_eq!(f.evaluate(limit), Truth::Unknown);
        assert_eq!(
            execute(std::slice::from_ref(entry), &mut f)
                .halt
                .unwrap()
                .reason,
            HaltReason::UnknownCondition
        );
        f.triggers
            .country
            .dynamic_modifiers
            .insert(modifier.into(), false);
        assert_eq!(f.evaluate(limit), Truth::False);
        let report = execute(std::slice::from_ref(entry), &mut f);
        assert!(report.complete());
        assert_eq!((report.applied, report.selected_branches), (0, 0));
        f.triggers
            .country
            .dynamic_modifiers
            .insert(modifier.into(), true);
        assert_eq!(f.evaluate(limit), Truth::True);
        let report = execute(std::slice::from_ref(entry), &mut f);
        let halt = report.halt.unwrap();
        assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
        assert_eq!(halt.path, vec![0, 1]);
        assert!(matches!(&halt.pending[0],Entry::Assign{key,..} if key==body_effect));
    }
}
