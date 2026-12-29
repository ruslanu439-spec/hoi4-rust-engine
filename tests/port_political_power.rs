use hoi4_data_engine::{
    decisions::{Catalog, DefinitionKind, PaidActivationObservation, PoliticalPowerCharge},
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{Scope, Truth, evaluate},
};
use std::path::{Path, PathBuf};

fn facts(pp: Option<f64>) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.country_political_power = pp;
    f
}
fn check(text: &str, f: &RuntimeFacts) -> Truth {
    f.evaluate(&parse(text).unwrap())
}

#[test]
fn strict_political_power_comparisons_use_only_exact_canonical_observation() {
    let mut f = facts(Some(0.5));
    assert_eq!(check("has_political_power<1", &f), Truth::True);
    assert_eq!(check("has_political_power>1", &f), Truth::False);
    assert_eq!(check("has_political_power>-100", &f), Truth::True);
    assert_eq!(
        evaluate(&parse("has_political_power<1").unwrap(), &f.triggers),
        Truth::Unknown
    );
    f.country_political_power = Some(1.0);
    assert_eq!(check("has_political_power<1", &f), Truth::False);
    assert_eq!(check("has_political_power>1", &f), Truth::False);
    f.country_political_power = Some(-99.125);
    assert_eq!(check("has_political_power>-100", &f), Truth::True);
    f.country_political_power = Some(2000.0);
    assert_eq!(check("has_political_power>1999", &f), Truth::True);
    f.country_political_power = Some(-500.0);
    assert_eq!(check("has_political_power<-499", &f), Truth::True);
    for pp in [
        None,
        Some(f64::NAN),
        Some(f64::INFINITY),
        Some(0.0001),
        Some(2000.001),
        Some(-500.001),
    ] {
        f.country_political_power = pp;
        assert_eq!(check("has_political_power<1", &f), Truth::Unknown, "{pp:?}");
    }
    f.country_political_power = Some(1.0);
    for text in [
        "has_political_power=1",
        "has_political_power>1.1",
        "has_political_power>ROOT.points",
        "has_political_power>{value=0}",
        "has_political_power>1e0",
    ] {
        assert_eq!(check(text, &f), Truth::Unknown, "{text}");
    }
    for scope in [Scope::State, Scope::Unknown] {
        f.triggers.scope = scope;
        assert_eq!(check("has_political_power<2", &f), Truth::Unknown);
    }
}

#[test]
fn effects_and_runtime_batches_use_fresh_staged_political_power() {
    let mut f = facts(Some(1.5));
    let ast =
        parse("add_political_power=-1 if={limit={has_political_power<1} set_country_flag=low}")
            .unwrap();
    assert!(execute(&ast, &mut f).complete());
    assert_eq!(f.country_political_power, Some(0.5));
    assert_eq!(f.triggers.country.flags["low"], true);

    let mut world = RuntimeWorld::default();
    world.countries.insert("GER".into(), facts(Some(1.5)));
    let debit = parse("add_political_power=-1").unwrap();
    let guard = parse("if={limit={has_political_power<1} set_country_flag=low}").unwrap();
    let unknown = parse("unsupported=yes").unwrap();
    assert!(
        world
            .execute_batch(&[
                RuntimeAction::Country("GER", &debit),
                RuntimeAction::Country("GER", &guard),
                RuntimeAction::Country("GER", &unknown)
            ])
            .is_err()
    );
    assert_eq!(world.countries["GER"].country_political_power, Some(1.5));
    assert!(world.countries["GER"].triggers.country.flags.is_empty());
    world
        .execute_batch(&[
            RuntimeAction::Country("GER", &debit),
            RuntimeAction::Country("GER", &guard),
        ])
        .unwrap();
    assert_eq!(world.countries["GER"].country_political_power, Some(0.5));
    assert_eq!(world.countries["GER"].triggers.country.flags["low"], true);
    assert_eq!(
        world.eval_country("GER", &parse("has_political_power<1").unwrap()),
        Truth::True
    );
}

#[test]
fn paid_preview_checks_before_payment_then_effect_guard_observes_after_payment() {
    let mut c = Catalog::default();
    c.add_source(DefinitionKind::Category, Path::new("c"), "general={}");
    c.add_source(DefinitionKind::Decision,Path::new("d"),"general={test={cost=8 available={has_political_power>5} complete_effect={if={limit={has_political_power<5} set_country_flag=paid}}}}");
    c.finish_index();
    let f = facts(Some(10.0));
    let p = c
        .preview_paid_complete_effects(
            "general",
            "test",
            &f,
            PaidActivationObservation::ConfirmedImmediateUntargetedPoliticalPower {
                charge: PoliticalPowerCharge::ConfirmedDeclared,
            },
            None,
        )
        .unwrap();
    assert_eq!(p.gates.decision_available, Truth::True);
    assert_eq!(p.projected_facts.country_political_power, Some(2.0));
    assert_eq!(p.projected_facts.triggers.country.flags["paid"], true);
    assert_eq!(f.country_political_power, Some(10.0));
    assert!(f.triggers.country.flags.is_empty());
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

#[test]
#[ignore = "requires installed original HOI4; set HOI4_DIR"]
fn exact_original_ast_pp_guard_skips_false_but_does_not_remove_hooked_idea() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(docs.contains("## has_political_power"));
    assert!(docs.contains("check amount of political power"));
    let ast = parse(
        &std::fs::read_to_string(root.join("common/on_actions/16_taog_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let entry=blocks(&ast,"on_actions").flat_map(|b|blocks(b,"on_daily_AST"))
        .flat_map(|b|blocks(b,"effect")).flat_map(|b|b.iter())
        .find(|e|matches!(e,Entry::Assign{key,value:Value::Block(body),..} if key=="IF" && blocks(body,"limit").any(|limit|limit.iter().any(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(v)} if key=="has_political_power" && op=="<" && v=="1"))))).unwrap();
    let idea = "AST_election_campaign_pp_cost_hidden_idea";
    let definitions = std::fs::read_to_string(root.join("common/ideas/australia.txt")).unwrap();
    let idx = definitions
        .find("AST_election_campaign_pp_cost_hidden_idea = {")
        .unwrap();
    assert!(definitions[idx..].contains("on_remove = {"));
    let mut f = facts(None);
    f.triggers.country.tag = Some("AST".into());
    f.triggers.country.ideas.insert(idea.into(), true);
    assert_eq!(
        execute(std::slice::from_ref(entry), &mut f)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnknownCondition
    );
    f.country_political_power = Some(1.25);
    let report = execute(std::slice::from_ref(entry), &mut f);
    assert!(report.complete());
    assert_eq!((report.applied, report.selected_branches), (0, 0));
    f.country_political_power = Some(0.5);
    let report = execute(std::slice::from_ref(entry), &mut f);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnverifiedIdea);
    assert_eq!(f.triggers.country.ideas[idea], true);
    let sweden = std::fs::read_to_string(root.join("events/AAT_Sweden.txt")).unwrap();
    let negative = sweden
        .lines()
        .find(|line| line.trim() == "has_political_power > -100")
        .unwrap();
    f.country_political_power = Some(-99.125);
    assert_eq!(check(negative.trim(), &f), Truth::True);
    f.country_political_power = Some(-100.0);
    assert_eq!(check(negative.trim(), &f), Truth::False);
}
