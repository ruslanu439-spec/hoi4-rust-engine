use hoi4_data_engine::{
    effects::{self, RuntimeFacts},
    script::{self, Entry, Value},
    scripted_effects::{ExpansionLimit, ExpansionLimits, OriginTree, ScriptedEffectCatalog},
    scripted_triggers::{ResolveError, ScriptedTriggerCatalog, TriggerExpansionError},
    triggers::{self, Scope, TriggerFacts, Truth},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const SOURCE: &str = "common/scripted_triggers/fixture.txt";

#[test]
fn documented_tooltip_predicates_are_conjunctions_not_noops() {
    let mut facts = TriggerFacts::default();
    facts.scope = Scope::Country;
    for wrapper in ["custom_trigger_tooltip", "custom_override_tooltip"] {
        let query = script::parse(&format!(
            "{wrapper}={{tooltip=KEY has_country_flag=ready not_tooltip=KEY_NOT has_war=yes}}"
        ))
        .unwrap();
        for (flag, war, expect) in [
            (Some(true), Some(true), Truth::True),
            (Some(true), Some(false), Truth::False),
            (Some(false), Some(true), Truth::False),
            (None, Some(false), Truth::False),
            (Some(true), None, Truth::Unknown),
            (None, None, Truth::Unknown),
        ] {
            facts.country.flags.clear();
            if let Some(flag) = flag {
                facts.country.flags.insert("ready".into(), flag);
            }
            facts.country.has_war = war;
            assert_eq!(
                triggers::evaluate(&query, &facts),
                expect,
                "{wrapper}: {flag:?}/{war:?}"
            );
        }
        for body in [
            "always=no",
            "tooltip=KEY",
            "tooltip=KEY tooltip=OTHER always=no",
            "tooltip=KEY not_tooltip=KEY_NOT not_tooltip=OTHER always=no",
            "tooltip={localization_key=KEY} always=no",
            "tooltip=ROOT.key always=no",
            "tooltip>KEY always=no",
            "tooltip always=no",
            "tooltip=var:loc always=no",
            "tooltip=KEY not_tooltip={localization_key=OTHER} always=no",
        ] {
            assert_eq!(
                triggers::evaluate(
                    &script::parse(&format!("{wrapper}={{{body}}}")).unwrap(),
                    &facts
                ),
                Truth::Unknown,
                "{body}"
            );
        }
        assert_eq!(
            triggers::evaluate(&script::parse(&format!("{wrapper}=yes")).unwrap(), &facts),
            Truth::Unknown
        );
    }
    assert_eq!(
        triggers::evaluate(
            &script::parse(
                "OR={custom_override_tooltip={tooltip=KEY always=yes always=no} always=no}"
            )
            .unwrap(),
            &facts
        ),
        Truth::False
    );
    assert_eq!(
        triggers::evaluate(
            &script::parse("NOT={custom_trigger_tooltip={tooltip=KEY always=yes always=no}}")
                .unwrap(),
            &facts
        ),
        Truth::True
    );
}

#[test]
fn static_expansion_only_visits_real_predicates_and_preserves_provenance_and_budget() {
    let mut catalog = ScriptedTriggerCatalog::default();
    catalog.add_text(Path::new(SOURCE),"gate={custom_override_tooltip={tooltip=yes inner=yes not_tooltip=KEY_NOT}} inner={has_country_flag=ready} tooltip={always=no} custom_trigger_tooltip={always=yes} custom_override_tooltip={always=yes}").unwrap();
    let selected = BTreeMap::from([
        ("gate".into(), PathBuf::from(SOURCE)),
        ("inner".into(), PathBuf::from(SOURCE)),
        ("tooltip".into(), PathBuf::from(SOURCE)),
    ]);
    let input =
        script::parse("gate=yes OVERLORD={custom_trigger_tooltip={tooltip=KEY gate=yes}}").unwrap();
    let limits = ExpansionLimits::default();
    let expanded = catalog.expand(&input, &selected, limits).unwrap();
    let expected=script::parse("AND={custom_override_tooltip={tooltip=yes AND={has_country_flag=ready} not_tooltip=KEY_NOT}} OVERLORD={custom_trigger_tooltip={tooltip=KEY gate=yes}}").unwrap();
    assert_eq!(expanded.entries, expected);
    assert_eq!(expanded.invocations.len(), 2);
    assert_eq!(expanded.invocations[1].output_path, vec![0, 0, 1]);
    assert_eq!(
        expanded.origin_at(&[0, 0, 0]).unwrap().tree,
        OriginTree::Invocation(0)
    );
    assert_eq!(expanded.origin_at(&[0, 0, 0]).unwrap().path, vec![0, 0]);
    assert_eq!(
        expanded.origin_at(&[0, 0, 1, 0]).unwrap().tree,
        OriginTree::Invocation(1)
    );
    assert_eq!(
        expanded.origin_at(&[1, 0, 1]).unwrap().tree,
        OriginTree::Input
    );
    let used = expanded.usage();
    assert_eq!(used.calls, 2);
    let exact = ExpansionLimits {
        max_calls: used.calls,
        max_entries: used.entries,
        max_text_bytes: used.text_bytes,
        max_call_depth: used.max_call_depth,
        max_ast_depth: used.max_ast_depth,
    };
    assert_eq!(
        catalog.expand(&input, &selected, exact).unwrap().usage(),
        used
    );
    for (short, expected) in [
        (
            ExpansionLimits {
                max_entries: used.entries - 1,
                ..exact
            },
            ExpansionLimit::Entries,
        ),
        (
            ExpansionLimits {
                max_text_bytes: used.text_bytes - 1,
                ..exact
            },
            ExpansionLimit::TextBytes,
        ),
        (
            ExpansionLimits {
                max_ast_depth: used.max_ast_depth - 1,
                ..exact
            },
            ExpansionLimit::AstDepth,
        ),
    ] {
        assert!(
            matches!(catalog.expand(&input,&selected,short),Err(TriggerExpansionError::LimitExceeded{limit,..}) if limit==expected)
        );
    }
    for malformed in [
        "custom_override_tooltip={tooltip=KEY tooltip=OTHER inner=yes}",
        "custom_trigger_tooltip={tooltip={localization_key=KEY} inner=yes}",
        "custom_trigger_tooltip=yes",
        "custom_trigger_tooltip={tooltip=KEY}",
    ] {
        assert!(
            catalog
                .expand(&script::parse(malformed).unwrap(), &selected, limits)
                .is_err(),
            "{malformed}"
        );
    }
    for name in ["custom_trigger_tooltip", "custom_override_tooltip"] {
        let literal = script::parse(&format!("{name}=yes")).unwrap();
        assert_eq!(
            catalog.resolve(Path::new(SOURCE), &literal[0]).unwrap_err(),
            ResolveError::ReservedName
        );
        assert!(
            catalog
                .expand(
                    &[],
                    &BTreeMap::from([(name.into(), PathBuf::from(SOURCE))]),
                    limits
                )
                .is_err()
        );
    }
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::Country;
    facts.triggers.country.flags.insert("ready".into(), true);
    let effect = ScriptedEffectCatalog::default()
        .expand(
            &script::parse("if={limit={gate=yes} set_variable={counter=2}}").unwrap(),
            &BTreeMap::new(),
            limits,
        )
        .unwrap();
    let prepared = catalog
        .expand_effect_limits(effect, &selected, limits)
        .unwrap();
    let report = effects::execute(&prepared.expanded.entries, &mut facts);
    assert!(report.complete());
    assert_eq!(report.applied, 1);
    assert_eq!(facts.variables["counter"], 2.0);
}

fn find_calls<'a>(entries: &'a [Entry], name: &str, out: &mut Vec<&'a Entry>) {
    for entry in entries {
        let value = match entry {
            Entry::Assign { key, op, value } => {
                if key == name && op == "=" && matches!(value,Value::Atom(a) if a=="yes") {
                    out.push(entry);
                }
                value
            }
            Entry::Bare(value) => value,
        };
        if let Value::Block(body) | Value::Tagged(_, body) = value {
            find_calls(body, name, out);
        }
    }
}

#[test]
#[ignore = "requires original local HOI4 (HOI4_DIR)"]
fn original_league_and_balkan_tooltip_gates_only_project_explicit_facts() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = ScriptedTriggerCatalog::load_original(&root).unwrap();
    for (name, source, caller, count) in [
        (
            "is_league_of_nations_member",
            "common/scripted_triggers/00_scripted_triggers.txt",
            "events/BBA_ItaloEthiopianWar.txt",
            4,
        ),
        (
            "BUL_is_balkan_nation",
            "common/scripted_triggers/BUL_scripted_triggers.txt",
            "common/on_actions/17_ttbe_on_actions.txt",
            1,
        ),
    ] {
        let bytes = std::fs::read(root.join(caller)).unwrap();
        let parsed = script::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
        let mut calls = Vec::new();
        find_calls(&parsed, name, &mut calls);
        assert_eq!(calls.len(), count);
        let expanded = catalog
            .expand(
                std::slice::from_ref(calls[0]),
                &BTreeMap::from([(name.into(), PathBuf::from(source))]),
                ExpansionLimits::default(),
            )
            .unwrap();
        let mut facts = TriggerFacts::default();
        facts.scope = Scope::Country;
        assert_eq!(
            triggers::evaluate(&expanded.entries, &facts),
            Truth::Unknown
        );
        if name.starts_with("BUL") {
            facts.country.original_tag = Some("ROM".into());
            assert_eq!(triggers::evaluate(&expanded.entries, &facts), Truth::True);
            facts.country.original_tag = Some("GER".into());
        } else {
            facts
                .country
                .ideas
                .insert("league_of_nations_member_idea".into(), true);
            assert_eq!(triggers::evaluate(&expanded.entries, &facts), Truth::True);
            facts
                .country
                .ideas
                .insert("league_of_nations_member_idea".into(), false);
        }
        assert_eq!(triggers::evaluate(&expanded.entries, &facts), Truth::False);
        assert_eq!(std::fs::read(root.join(caller)).unwrap(), bytes);
    }
}
