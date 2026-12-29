use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{Scope, Truth},
};

fn country() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.country_political_power = Some(10.0);
    f
}

#[test]
fn hidden_body_executes_same_scope_but_tooltip_body_never_executes() {
    let mut f = country();
    let ast=parse("hidden_effect={set_country_flag=inside IF={limit={has_country_flag=inside} add_political_power=2.5} ELSE={set_country_flag=wrong}} custom_effect_tooltip=MY_TOOLTIP effect_tooltip={set_country_flag=not_executed set_global_flag=not_written add_political_power=5000 unsupported=yes IF={limit={has_country_flag=unknown} set_country_flag=also_wrong} var:x={add_dynamic_modifier={modifier=unknown}}} set_variable={x=1}").unwrap();
    let report = execute(&ast, &mut f);
    assert!(report.complete(), "{report:?}");
    assert_eq!((report.applied, report.selected_branches), (3, 1));
    assert_eq!(f.triggers.country.flags.len(), 1);
    assert_eq!(f.triggers.country.flags["inside"], true);
    assert_eq!(f.country_political_power, Some(12.5));
    assert_eq!(f.variables["x"], 1.0);
    assert!(f.triggers.country.dynamic_modifiers.is_empty());

    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::State;
    let ast=parse("hidden_effect={set_state_flag=seen} effect_tooltip={clr_state_flag=seen} custom_effect_tooltip=loc_key").unwrap();
    let report = execute(&ast, &mut f);
    assert!(report.complete());
    assert_eq!((report.applied, report.selected_branches), (1, 0));
    assert_eq!(f.state_flags["seen"], true);
    assert!(f.triggers.country.flags.is_empty());
}

#[test]
fn invalid_wrapper_shapes_halt_without_applying_or_skipping_later_real_effects() {
    for (text, expected) in [
        ("hidden_effect=yes", HaltReason::InvalidShape),
        (
            "hidden_effect>{set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "hidden_effect=tagged { set_country_flag=wrong }",
            HaltReason::InvalidShape,
        ),
        (
            "hidden_effect={limit={always=yes} set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        ("effect_tooltip=yes", HaltReason::InvalidShape),
        (
            "effect_tooltip>{set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "effect_tooltip=tagged {set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "custom_effect_tooltip={localization_key=LOC_KEY}",
            HaltReason::InvalidShape,
        ),
        ("custom_effect_tooltip=ROOT.key", HaltReason::InvalidShape),
        ("custom_effect_tooltip=var:loc", HaltReason::InvalidShape),
        (
            "custom_effect_tooltip=tagged {localization_key=key}",
            HaltReason::InvalidShape,
        ),
        (
            "HIDDEN_EFFECT={set_country_flag=wrong}",
            HaltReason::UnsupportedEffect,
        ),
    ] {
        let mut f = country();
        let ast = parse(&format!("{text} set_country_flag=late")).unwrap();
        let report = execute(&ast, &mut f);
        assert_eq!(report.halt.unwrap().reason, expected, "{text}");
        assert_eq!((report.applied, report.selected_branches), (0, 0));
        assert!(f.triggers.country.flags.is_empty(), "{text}");
    }
}

#[test]
fn wrapper_halts_retain_exact_source_path_and_continuation_prefix_semantics() {
    let mut f = country();
    let ast=parse("set_country_flag=prefix hidden_effect={set_country_flag=inner IF={limit={always=yes} set_country_flag=selected unsupported=yes set_country_flag=still} ELSE={set_country_flag=wrong} set_country_flag=inside_tail} set_country_flag=outer_tail").unwrap();
    let report = execute(&ast, &mut f);
    assert_eq!((report.applied, report.selected_branches), (3, 1));
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
    assert_eq!(halt.path, vec![1, 1, 2]);
    let Entry::Assign {
        value: Value::Block(hidden),
        ..
    } = &ast[1]
    else {
        panic!("expected wrapper")
    };
    let Entry::Assign {
        value: Value::Block(branch),
        ..
    } = &hidden[1]
    else {
        panic!("expected IF")
    };
    assert_eq!(halt.pending, &branch[2..]);
    assert_eq!(halt.continuations, vec![&hidden[3..], &ast[2..]]);
    for key in ["prefix", "inner", "selected"] {
        assert_eq!(f.triggers.country.flags[key], true);
    }
    for key in ["still", "wrong", "inside_tail", "outer_tail"] {
        assert!(!f.triggers.country.flags.contains_key(key));
    }

    let mut f = country();
    let ast=parse("hidden_effect={IF={limit={has_country_flag=missing} set_country_flag=wrong} ELSE={set_country_flag=also_wrong}} set_country_flag=late").unwrap();
    let report = execute(&ast, &mut f);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnknownCondition);
    assert_eq!(halt.path, vec![0, 0]);
    assert_eq!(halt.continuations, vec![&ast[1..]]);
    assert!(f.triggers.country.flags.is_empty());
}

#[test]
fn hidden_wrapper_and_if_nesting_share_existing_depth_bound() {
    let text = format!(
        "{} set_country_flag=deep {}",
        "hidden_effect={".repeat(64),
        "}".repeat(64)
    );
    let mut f = country();
    let ast = parse(&text).unwrap();
    let report = execute(&ast, &mut f);
    assert!(report.complete());
    assert_eq!((report.applied, report.selected_branches), (1, 0));
    assert_eq!(f.triggers.country.flags["deep"], true);

    let text = format!(
        "{} IF={{limit={{always=yes}} set_country_flag=deep}} {}",
        "hidden_effect={".repeat(64),
        "}".repeat(64)
    );
    let mut f = country();
    let ast = parse(&text).unwrap();
    let report = execute(&ast, &mut f);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::NestingLimit);
    assert_eq!(halt.path.len(), 65);
    assert_eq!(report.applied, 0);
    assert!(f.triggers.country.flags.is_empty());
}

#[test]
fn world_batch_rolls_back_hidden_prefix_and_ignores_tooltip_writes() {
    let mut world = RuntimeWorld::default();
    world.countries.insert("GER".into(), country());
    let ast =
        parse("hidden_effect={set_country_flag=seen set_global_flag=world_seen unsupported=yes}")
            .unwrap();
    assert!(
        world
            .execute_batch(&[RuntimeAction::Country("GER", &ast)])
            .is_err()
    );
    assert!(world.countries["GER"].triggers.country.flags.is_empty());
    assert!(world.global_flags.is_empty());
    let ast=parse("hidden_effect={set_global_flag=world_seen IF={limit={has_global_flag=world_seen} set_country_flag=done}} effect_tooltip={clr_global_flag=world_seen set_country_flag=wrong}").unwrap();
    let reports = world
        .execute_batch(&[RuntimeAction::Country("GER", &ast)])
        .unwrap();
    assert_eq!((reports[0].applied, reports[0].selected_branches), (2, 1));
    assert_eq!(world.countries["GER"].triggers.country.flags["done"], true);
    assert!(
        !world.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("wrong")
    );
    assert_eq!(
        world.eval_country("GER", &parse("has_global_flag=world_seen").unwrap()),
        Truth::True
    );
}
