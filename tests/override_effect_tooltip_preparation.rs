use hoi4_data_engine::{
    effects::{self, HaltReason, RuntimeFacts},
    script::{self, Entry, Value},
    scripted_effects::{
        ExpansionError, ExpansionLimit, ExpansionLimits, OriginTree, ResolveError,
        ScriptedEffectCatalog,
    },
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::Scope,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const E: &str = "common/scripted_effects/a.txt";
const T: &str = "common/scripted_triggers/a.txt";
fn binds(names: &[&str], path: &str) -> BTreeMap<String, PathBuf> {
    names
        .iter()
        .map(|name| ((*name).into(), PathBuf::from(path)))
        .collect()
}

#[test]
fn override_effect_tooltip_expands_executable_slice_without_touching_metadata() {
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(Path::new(E),"outer={custom_override_tooltip={tooltip=yes inner=yes if={limit={eligible=yes} inner=yes}} custom_override_tooltip={inner=yes tooltip=KEY}} inner={set_variable={x=1} add_to_variable={x=2}} tooltip={set_variable={wrong=99}}").unwrap();
    let mut t = ScriptedTriggerCatalog::default();
    t.add_text(Path::new(T), "eligible={always=yes}").unwrap();
    let selection = binds(&["outer", "inner", "tooltip"], E);
    let trigger_selection = binds(&["eligible"], T);
    let input = script::parse("outer=yes").unwrap();
    let limits = ExpansionLimits::default();
    let expanded = e.expand(&input, &selection, limits).unwrap();
    let expected=script::parse("custom_override_tooltip={tooltip=yes set_variable={x=1} add_to_variable={x=2} if={limit={eligible=yes} set_variable={x=1} add_to_variable={x=2}}} custom_override_tooltip={set_variable={x=1} add_to_variable={x=2} tooltip=KEY}").unwrap();
    assert_eq!(expanded.entries, expected);
    assert_eq!(expanded.invocations.len(), 4);
    // First/last metadata retain source paths despite splicing two effects.
    for (output, source) in [([0, 0], [0, 0]), ([1, 2], [1, 1])] {
        let origin = expanded.origin_at(&output).unwrap();
        assert_eq!(origin.tree, OriginTree::Invocation(0));
        assert_eq!(origin.path, source);
    }
    assert_eq!(expanded.invocations[1].output_parent, vec![0]);
    assert_eq!(expanded.invocations[1].output_range, 1..3);
    assert_eq!(expanded.invocations[3].output_range, 0..2);
    let effect_usage = expanded.usage();
    let prepared = t
        .expand_effect_limits(expanded, &trigger_selection, limits)
        .unwrap();
    assert_eq!(prepared.predicates.len(), 1);
    assert_eq!(prepared.predicates[0].limit_path, vec![0, 3, 0]);
    assert_eq!(prepared.usage.calls, 5);
    assert_eq!(prepared.usage.max_ast_depth, 5);
    assert_eq!(prepared.expanded.usage(), effect_usage);
    let (_, origin) = prepared.trigger_origin_at(&[0, 3, 0, 0, 0]).unwrap();
    assert_eq!(origin.tree, OriginTree::Invocation(0));
    assert_eq!(origin.path, vec![0]);
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    let report = effects::execute(&prepared.expanded.entries, &mut facts);
    assert!(report.complete());
    assert_eq!(report.applied, 6);
    assert_eq!(report.selected_branches, 1);
    assert_eq!(facts.variables["x"], 3.0);
    assert!(!facts.variables.contains_key("wrong"));
    let usage = prepared.usage;
    let exact = ExpansionLimits {
        max_calls: usage.calls,
        max_entries: usage.entries,
        max_text_bytes: usage.text_bytes,
        max_call_depth: usage.max_call_depth,
        max_ast_depth: usage.max_ast_depth,
    };
    let make = |b| {
        t.expand_effect_limits(
            e.expand(&input, &selection, limits).unwrap(),
            &trigger_selection,
            b,
        )
    };
    assert_eq!(make(exact).unwrap().usage, usage);
    for short in [
        ExpansionLimits {
            max_entries: usage.entries - 1,
            ..exact
        },
        ExpansionLimits {
            max_text_bytes: usage.text_bytes - 1,
            ..exact
        },
        ExpansionLimits {
            max_ast_depth: usage.max_ast_depth - 1,
            ..exact
        },
        ExpansionLimits {
            max_call_depth: usage.max_call_depth - 1,
            ..exact
        },
    ] {
        assert!(make(short).is_err());
    }
}

#[test]
fn malformed_and_empty_override_wrappers_reject_without_touching_opaque_scopes() {
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(
        Path::new(E),
        "empty={} custom_override_tooltip={set_variable={x=99}}",
    )
    .unwrap();
    let limits = ExpansionLimits::default();
    let shadow = script::parse("custom_override_tooltip=yes").unwrap();
    assert_eq!(
        e.resolve(Path::new(E), &shadow[0]).unwrap_err(),
        ResolveError::ReservedName
    );
    assert!(matches!(
        e.expand(&[], &binds(&["custom_override_tooltip"], E), limits),
        Err(ExpansionError::ReservedBinding { .. })
    ));
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(Path::new(E), "empty={}").unwrap();
    for malformed in [
        "custom_override_tooltip=yes",
        "custom_override_tooltip={tooltip=KEY}",
        "custom_override_tooltip={tooltip=KEY empty=yes}",
        "custom_override_tooltip={set_variable={x=1} tooltip=KEY set_variable={x=2}}",
        "custom_override_tooltip={tooltip=KEY set_variable={x=1} tooltip=OTHER}",
        "custom_override_tooltip={tooltip={localization_key=KEY} set_variable={x=1}}",
        "custom_override_tooltip={tooltip=var:key set_variable={x=1}}",
        "custom_override_tooltip={tooltip=ROOT set_variable={x=1}}",
        "custom_override_tooltip={tooltip=KEY not_tooltip=OTHER set_variable={x=1}}",
        "custom_override_tooltip={tooltip=KEY tooltip {} set_variable={x=1}}",
        "custom_override_tooltip={tooltip=KEY else={set_variable={x=1}}}",
    ] {
        assert!(
            matches!(
                e.expand(
                    &script::parse(malformed).unwrap(),
                    &binds(&["empty"], E),
                    limits
                ),
                Err(ExpansionError::MalformedControl { .. })
            ),
            "{malformed}"
        );
    }
    let input=script::parse("GER={custom_override_tooltip={tooltip=KEY empty=yes}} effect_tooltip={custom_override_tooltip={tooltip=KEY empty=yes}}").unwrap();
    let expanded = e.expand(&input, &binds(&["empty"], E), limits).unwrap();
    assert_eq!(expanded.entries, input);
    assert!(expanded.invocations.is_empty());
    let t = ScriptedTriggerCatalog::default();
    let prepared = t
        .expand_effect_limits(expanded, &BTreeMap::new(), limits)
        .unwrap();
    assert_eq!(prepared.expanded.entries, input);
    assert!(prepared.predicates.is_empty());

    let mut injected = ScriptedEffectCatalog::default();
    injected
        .add_text(Path::new(E), "inject={tooltip=OTHER set_variable={x=1}}")
        .unwrap();
    assert!(matches!(
        injected.expand(
            &script::parse("custom_override_tooltip={tooltip=KEY inject=yes}").unwrap(),
            &binds(&["inject"], E),
            limits
        ),
        Err(ExpansionError::MalformedControl { .. })
    ));
    let bounded =
        script::parse("custom_override_tooltip={tooltip=KEY set_variable={x=1}}").unwrap();
    assert!(matches!(
        e.expand(
            &bounded,
            &BTreeMap::new(),
            ExpansionLimits {
                max_entries: 3,
                ..limits
            }
        ),
        Err(ExpansionError::LimitExceeded {
            limit: ExpansionLimit::Entries,
            ..
        })
    ));
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn original_ins_override_wrapper_keeps_exact_prefix_and_unsupported_fourth_statement() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/scripted_effects/INS_scripted_effects.txt");
    let before = std::fs::read(&path).unwrap();
    let parsed = script::parse(std::str::from_utf8(&before).unwrap()).unwrap();
    fn find<'a>(entries: &'a [Entry], matches: &mut Vec<&'a Entry>) {
        for entry in entries {
            let value = match entry {
                Entry::Assign { key, op, value } => {
                    if key == "custom_override_tooltip"
                        && op == "="
                        && matches!(value,Value::Block(body) if body.iter().any(|item|matches!(item,Entry::Assign{key,op,value:Value::Atom(atom)} if key=="tooltip" && op=="=" && atom=="INS_revolutionary_economic_cooperation_tt")))
                    {
                        matches.push(entry);
                    }
                    value
                }
                Entry::Bare(value) => value,
            };
            if let Value::Block(body) | Value::Tagged(_, body) = value {
                find(body, matches);
            }
        }
    }
    let mut found = Vec::new();
    find(&parsed, &mut found);
    assert_eq!(found.len(), 1);
    let original = std::slice::from_ref(found[0]);
    let e = ScriptedEffectCatalog::load_original(&root).unwrap();
    let limits = ExpansionLimits::default();
    let expanded = e.expand(original, &BTreeMap::new(), limits).unwrap();
    assert_eq!(expanded.entries, original);
    assert!(expanded.invocations.is_empty());
    // Isolated actual block; cloned local observations only.
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts
        .variables
        .insert("INS_revolutionary_economic_cooperation_value".into(), 0.25);
    let mut draft = facts.clone();
    let report = effects::execute(&expanded.entries, &mut draft);
    assert_eq!(report.applied, 3);
    let halt = report.halt.unwrap();
    assert_eq!(halt.path, vec![0, 3]);
    assert_eq!(halt.reason, HaltReason::InvalidShape);
    assert_eq!(
        expanded.origin_at(&halt.path).unwrap().tree,
        OriginTree::Input
    );
    assert_eq!(expanded.origin_at(&halt.path).unwrap().path, halt.path);
    for variable in [
        "INS_revolutionary_economic_cooperation_stability_factor",
        "INS_revolutionary_economic_cooperation_production_speed_buildings",
        "INS_revolutionary_economic_cooperation_political_power_factor",
    ] {
        assert_eq!(draft.variables[variable], 0.25);
        assert!(!facts.variables.contains_key(variable));
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
}
