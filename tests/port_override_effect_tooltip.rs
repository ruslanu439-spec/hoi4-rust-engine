use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::Scope,
};
fn country(tag: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f.country_political_power = Some(10.0);
    f
}
fn block(entry: &Entry) -> &[Entry] {
    let Entry::Assign {
        value: Value::Block(body),
        ..
    } = entry
    else {
        panic!("expected block")
    };
    body
}

#[test]
fn literal_first_or_last_tooltip_override_executes_body_without_wrapper_count() {
    let ast=parse("custom_override_tooltip={tooltip=LOC set_country_flag=seen IF={limit={has_country_flag=seen} add_political_power=2} ELSE={set_country_flag=wrong}} custom_override_tooltip={hidden_effect={set_variable={x=1}} custom_effect_tooltip=LOC tooltip=LAST} effect_tooltip={custom_override_tooltip={tooltip=NONE set_country_flag=not_executed}}").unwrap();
    let mut f = country("GER");
    let r = execute(&ast, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!((r.applied, r.selected_branches), (3, 1));
    assert_eq!(f.triggers.country.flags.len(), 1);
    assert!(f.triggers.country.flags["seen"]);
    assert_eq!(f.country_political_power, Some(12.0));
    assert_eq!(f.variables["x"], 1.0);
    let ast =
        parse("custom_override_tooltip={set_state_flag=state_seen tooltip=STATE_LOC}").unwrap();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::State;
    let r = execute(&ast, &mut f);
    assert!(r.complete());
    assert_eq!(r.applied, 1);
    assert!(f.state_flags["state_seen"]);
}

#[test]
fn malformed_metadata_is_validated_before_any_body_mutation() {
    for text in [
        "custom_override_tooltip=yes",
        "custom_override_tooltip>{tooltip=LOC set_country_flag=wrong}",
        "custom_override_tooltip={set_country_flag=wrong}",
        "custom_override_tooltip={tooltip=ONLY}",
        "custom_override_tooltip={tooltip=LOC set_country_flag=wrong tooltip=LOC2}",
        "custom_override_tooltip={set_country_flag=wrong tooltip=LOC clr_country_flag=wrong}",
        "custom_override_tooltip={tooltip={localization_key=LOC} set_country_flag=wrong}",
        "custom_override_tooltip={tooltip=var:loc set_country_flag=wrong}",
        "custom_override_tooltip={tooltip=ROOT.loc set_country_flag=wrong}",
        "custom_override_tooltip={tooltip=ROOT set_country_flag=wrong}",
        "custom_override_tooltip={tooltip=LOC set_country_flag=wrong tooltip {key=other}}",
        "custom_override_tooltip={tooltip=LOC set_country_flag=wrong not_tooltip=OTHER}",
        "custom_override_tooltip={tooltip=LOC set_country_flag=wrong bare}",
        "custom_override_tooltip={tooltip>LOC set_country_flag=wrong}",
        "custom_override_tooltip={set_country_flag=wrong TOOLTIP=LOC}",
        "custom_override_tooltip={tooltip=LOC set_country_flag=wrong TOOLTIP=OTHER}",
    ] {
        let ast = parse(&format!("{text} set_country_flag=late")).unwrap();
        let mut f = country("GER");
        let r = execute(&ast, &mut f);
        assert_eq!(r.applied, 0, "{text}");
        let h = r.halt.unwrap();
        assert_eq!(h.reason, HaltReason::InvalidShape, "{text}");
        assert_eq!(h.path, vec![0], "{text}");
        assert!(f.triggers.country.flags.is_empty(), "{text}");
    }
}

#[test]
fn wrapper_halts_keep_original_offsets_pending_and_continuations() {
    for (source, inner_at, expected_tail) in [
        (
            "set_country_flag=prefix custom_override_tooltip={tooltip=LOC IF={limit={always=yes} set_country_flag=inside unknown_effect=yes set_country_flag=never} ELSE={set_country_flag=wrong} set_country_flag=inner_tail} set_country_flag=outer_tail",
            1,
            4,
        ),
        (
            "set_country_flag=prefix custom_override_tooltip={IF={limit={always=yes} set_country_flag=inside unknown_effect=yes set_country_flag=never} ELSE={set_country_flag=wrong} set_country_flag=inner_tail tooltip=LOC}",
            0,
            3,
        ),
    ] {
        let ast = parse(source).unwrap();
        let body = block(&ast[1]);
        let branch = block(&body[inner_at]);
        let mut f = country("GER");
        let r = execute(&ast, &mut f);
        assert_eq!((r.applied, r.selected_branches), (2, 1));
        let h = r.halt.unwrap();
        assert_eq!(h.reason, HaltReason::UnsupportedEffect);
        assert_eq!(h.path, vec![1, inner_at, 2]);
        assert_eq!(h.pending, &branch[2..]);
        let mut continuations = vec![&body[(expected_tail - 1)..expected_tail]];
        if ast.len() > 2 {
            continuations.push(&ast[2..]);
        }
        assert_eq!(h.continuations, continuations);
        assert_eq!(f.triggers.country.flags.len(), 2);
    }
}

#[test]
fn depth_and_world_transaction_match_other_transparent_wrappers() {
    let text = format!(
        "{} IF={{limit={{always=yes}} set_country_flag=deep}} {}",
        "custom_override_tooltip={tooltip=LOC ".repeat(64),
        "}".repeat(64)
    );
    let ast = parse(&text).unwrap();
    let mut f = country("GER");
    let r = execute(&ast, &mut f);
    assert_eq!(r.halt.unwrap().reason, HaltReason::NestingLimit);
    assert!(f.triggers.country.flags.is_empty());
    let mut w = RuntimeWorld::default();
    w.countries.insert("GER".into(), country("GER"));
    let ast=parse("custom_override_tooltip={tooltip=LOC set_global_flag=world_seen set_country_flag=local_seen unsupported=yes}").unwrap();
    assert!(
        w.execute_batch(&[RuntimeAction::Country("GER", &ast)])
            .is_err()
    );
    assert!(w.global_flags.is_empty());
    assert!(w.countries["GER"].triggers.country.flags.is_empty());
    let ast=parse("custom_override_tooltip={set_global_flag=world_seen IF={limit={has_global_flag=world_seen} set_country_flag=local_seen} tooltip=LOC}").unwrap();
    let r = w
        .execute_batch(&[RuntimeAction::Country("GER", &ast)])
        .unwrap();
    assert_eq!((r[0].applied, r[0].selected_branches), (2, 1));
    assert!(w.global_flags["world_seen"]);
    assert!(w.countries["GER"].triggers.country.flags["local_seen"]);
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_ins_override_executes_supported_prefix_then_rolls_back_unknown_math() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let source = parse(
        &std::fs::read_to_string(root.join("common/scripted_effects/INS_scripted_effects.txt"))
            .unwrap(),
    )
    .unwrap();
    let definition=source.iter().find(|e|matches!(e,Entry::Assign{key,..} if key=="INS_update_revolutionary_economic_cooperation")).unwrap();
    let wrapper = block(definition)
        .iter()
        .find(|e| matches!(e,Entry::Assign{key,..} if key=="custom_override_tooltip"))
        .unwrap();
    let body = block(wrapper);
    assert!(
        matches!(body.last().unwrap(),Entry::Assign{key,op,value:Value::Atom(_)} if key=="tooltip" && op=="=")
    );
    let mut before = country("INS");
    before
        .variables
        .insert("INS_revolutionary_economic_cooperation_value".into(), 0.12);
    let mut draft = before.clone();
    let effect = std::slice::from_ref(wrapper);
    let r = execute(effect, &mut draft);
    assert_eq!(r.applied, 3);
    let h = r.halt.unwrap();
    assert_eq!(h.reason, HaltReason::InvalidShape);
    assert_eq!(h.path, vec![0, 3]);
    assert_eq!(h.pending, &body[3..body.len() - 1]);
    for id in [
        "INS_revolutionary_economic_cooperation_stability_factor",
        "INS_revolutionary_economic_cooperation_production_speed_buildings",
        "INS_revolutionary_economic_cooperation_political_power_factor",
    ] {
        assert_eq!(draft.variables[id], 0.12);
        assert!(!before.variables.contains_key(id));
    }
    let mut w = RuntimeWorld::default();
    w.countries.insert("INS".into(), before);
    assert!(
        w.execute_batch(&[RuntimeAction::Country("INS", effect)])
            .is_err()
    );
    assert_eq!(w.countries["INS"].variables.len(), 1);
    assert!(w.global_flags.is_empty());
}
