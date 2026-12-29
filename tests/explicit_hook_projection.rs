use hoi4_data_engine::{
    effects::{self, HaltReason, RuntimeFacts},
    explicit_hooks::{ExplicitHook, HookReadError, HookSource},
    script::{Entry, Value},
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::Scope,
};
use std::{collections::BTreeMap, path::PathBuf};

fn selection(path: &str, root_index: usize, member_index: usize, name: &str) -> HookSource {
    HookSource {
        path: PathBuf::from(path),
        root_index,
        member_index,
        name: name.into(),
    }
}

#[test]
fn strict_selector_rejects_wrong_or_stale_source_and_non_single_effect_shape() {
    let source = selection("common/on_actions/test.txt", 0, 1, "on_leave_faction");
    let original = "on_actions={on_war={effect={clr_country_flag=a}} on_leave_faction={effect={clr_country_flag=b}}}";
    let explicit = ExplicitHook::from_text(source.clone(), original).unwrap();
    assert_eq!(explicit.source(), &source);
    assert_eq!(explicit.effect_member(), 0);
    assert_eq!(explicit.effect_entries().len(), 1);
    assert!(explicit.verify_text(original).is_ok());
    assert_eq!(explicit.verify_text("on_actions={on_war={effect={clr_country_flag=a}} on_leave_faction={effect={clr_country_flag=changed}}}").unwrap_err(),HookReadError::StaleSource);
    assert!(matches!(explicit.verify_text("on_actions={on_war={effect={clr_country_flag=a}} on_peace={effect={clr_country_flag=b}}}"),Err(HookReadError::WrongHook{..})));
    assert!(matches!(
        ExplicitHook::from_text(
            selection("common/on_actions/test.txt", 0, 0, "on_leave_faction"),
            original
        ),
        Err(HookReadError::WrongHook { .. })
    ));
    assert!(matches!(
        ExplicitHook::from_text(
            selection("common/on_actions/test.txt", 1, 1, "on_leave_faction"),
            original
        ),
        Err(HookReadError::MissingRoot)
    ));
    assert!(matches!(
        ExplicitHook::from_text(
            selection("common/on_actions/test.txt", 0, 4, "on_leave_faction"),
            original
        ),
        Err(HookReadError::MissingMember)
    ));
    for bad in [
        "on_actions={on_war={} on_leave_faction={effect={} effect={}}}",
        "on_actions={on_war={} on_leave_faction={effect={} extra=yes}}",
        "on_actions={on_war={} on_leave_faction={effect=yes}}",
        "on_actions={on_war={} on_leave_faction=no}",
        "on_actions={on_war={} on_leave_faction={}}",
    ] {
        assert!(
            matches!(
                ExplicitHook::from_text(source.clone(), bad),
                Err(HookReadError::InvalidHookShape)
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        ExplicitHook::from_text(selection("../test.txt", 0, 1, "on_leave_faction"), original),
        Err(HookReadError::InvalidSource)
    ));
    assert!(matches!(
        ExplicitHook::from_text(source.clone(), "on_actions={"),
        Err(HookReadError::Parse(_))
    ));
    assert!(matches!(
        ExplicitHook::from_text(
            source,
            "not_on_actions={on_war={} on_leave_faction={effect={}}}"
        ),
        Err(HookReadError::InvalidRoot)
    ));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_nordic_leave_faction_complete_selected_single_effect_projection() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let source = selection(
        "common/on_actions/09_aat_on_actions.txt",
        0,
        33,
        "on_leave_faction",
    );
    let original_bytes = std::fs::read(root.join(&source.path)).unwrap();
    let hook = ExplicitHook::load(&root, source.clone()).unwrap();
    assert_eq!(hook.source(), &source);
    assert_eq!(hook.effect_member(), 0);
    hook.verify_source(&root).unwrap();
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Block(branch),
        },
    ] = hook.effect_entries()
    else {
        panic!("expected one exact IF");
    };
    assert_eq!((key.as_str(), op.as_str()), ("if", "="));
    assert_eq!(branch.len(), 5);
    let Entry::Assign {
        key,
        op,
        value: Value::Block(condition),
    } = &branch[0]
    else {
        panic!("expected exact condition");
    };
    assert_eq!((key.as_str(), op.as_str()), ("limit", "="));
    assert!(
        matches!(&condition[0],Entry::Assign{key,op,value:Value::Atom(value)} if key=="NORDIC_is_nordic"&&op=="="&&value=="yes")
    );
    let flags = [
        "NORDIC_council_leader",
        "NORDIC_league_leader",
        "NORDIC_union_leader",
        "NORDIC_alliance_member",
    ];
    for (entry, flag) in branch[1..].iter().zip(flags) {
        assert!(
            matches!(entry,Entry::Assign{key,op,value:Value::Atom(value)} if key=="clr_country_flag"&&op=="="&&value==flag)
        );
    }

    let catalog = ScriptedEffectCatalog::load_original(&root).unwrap();
    let scripted = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let limits = ExpansionLimits::default();
    let expanded = catalog
        .expand(hook.effect_entries(), &BTreeMap::new(), limits)
        .unwrap();
    let selection = BTreeMap::from([(
        "NORDIC_is_nordic".into(),
        PathBuf::from("common/scripted_triggers/NORDIC_scripted_triggers.txt"),
    )]);
    let prepared = scripted
        .expand_effect_limits(expanded, &selection, limits)
        .unwrap();
    assert_eq!(prepared.predicates.len(), 1);
    assert_eq!(prepared.predicates[0].limit_path, vec![0, 0]);
    assert_eq!(prepared.predicates[0].invocations.len(), 1);
    assert_eq!(
        prepared.predicates[0].invocations[0].definition.root_index,
        1
    );

    let mut initial = RuntimeFacts::default();
    initial.triggers.scope = Scope::Country;
    initial.triggers.country.original_tag = Some("NOR".into());
    for (i, flag) in flags.iter().enumerate() {
        initial
            .triggers
            .country
            .flags
            .insert((*flag).into(), i == 0);
    }
    initial
        .triggers
        .country
        .flags
        .insert("unrelated_test_flag".into(), true);
    let original = initial.triggers.country.flags.clone();
    let mut projected = initial.clone();
    let report = effects::execute(&prepared.expanded.entries, &mut projected);
    assert!(report.complete());
    assert_eq!(report.applied, 4);
    assert_eq!(report.selected_branches, 1);
    assert!(
        flags
            .iter()
            .all(|flag| projected.triggers.country.flags.get(*flag) == Some(&false))
    );
    assert_eq!(
        projected.triggers.country.flags["unrelated_test_flag"],
        true
    );
    assert_eq!(initial.triggers.country.flags, original);
    let report = effects::execute(&prepared.expanded.entries, &mut projected);
    assert!(report.complete());
    assert_eq!(report.applied, 0);

    let mut wrong = initial.clone();
    wrong.triggers.country.original_tag = Some("GER".into());
    let report = effects::execute(&prepared.expanded.entries, &mut wrong);
    assert!(report.complete());
    assert_eq!(report.applied, 0);
    assert_eq!(wrong.triggers.country.flags, original);
    let mut unknown = initial.clone();
    unknown.triggers.country.original_tag = None;
    let report = effects::execute(&prepared.expanded.entries, &mut unknown);
    assert_eq!(report.applied, 0);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnknownCondition);
    assert_eq!(halt.path, vec![0]);
    assert!(prepared.predicate_for_branch(&halt.path).is_some());
    assert_eq!(unknown.triggers.country.flags, original);
    assert_eq!(
        std::fs::read(root.join(&source.path)).unwrap(),
        original_bytes
    );
}
