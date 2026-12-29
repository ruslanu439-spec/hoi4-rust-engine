use hoi4_data_engine::{
    country::read_country_snapshot,
    effects::{HaltReason, RuntimeFacts, execute},
    facts::country_facts,
    history::Date,
    script::{Entry, Value, parse},
    triggers::{Scope, TriggerFacts, Truth, evaluate},
};
use std::path::PathBuf;

fn query(text: &str, f: &TriggerFacts) -> Truth {
    evaluate(&parse(text).unwrap(), f)
}

#[test]
fn literal_character_presence_uses_documented_ruling_default_and_independent_observations() {
    let mut f = TriggerFacts {
        scope: Scope::Country,
        ..Default::default()
    };
    f.country
        .ruling_leaders_by_character
        .extend([("leader_x".into(), true), ("leader_y".into(), false)]);
    f.country
        .leaders_by_character
        .extend([("leader_y".into(), true), ("leader_z".into(), false)]);
    assert_eq!(
        query("has_country_leader={character=leader_x}", &f),
        Truth::True
    );
    assert_eq!(
        query(
            "has_country_leader={ruling_only=yes character=leader_x}",
            &f
        ),
        Truth::True
    );
    assert_eq!(
        query(
            "has_country_leader={character=leader_y ruling_only=yes}",
            &f
        ),
        Truth::False
    );
    assert_eq!(
        query("has_country_leader={character=leader_y ruling_only=no}", &f),
        Truth::True
    );
    assert_eq!(
        query("has_country_leader={character=leader_x ruling_only=no}", &f),
        Truth::Unknown
    );
    assert_eq!(
        query("has_country_leader={character=leader_z ruling_only=no}", &f),
        Truth::False
    );
    assert_eq!(
        query("has_country_leader={character=leader_z}", &f),
        Truth::Unknown
    );
    assert_eq!(
        query("has_country_leader={character=Leader_x}", &f),
        Truth::Unknown
    );
    for scope in [Scope::State, Scope::Unknown] {
        f.scope = scope;
        assert_eq!(
            query("has_country_leader={character=leader_x}", &f),
            Truth::Unknown
        );
    }
}

#[test]
fn malformed_targeted_named_numeric_and_scoped_character_forms_are_unknown() {
    let mut f = TriggerFacts {
        scope: Scope::Country,
        ..Default::default()
    };
    for name in [
        "leader_x",
        "ROOT",
        "root",
        "FROM",
        "PREV",
        "THIS",
        "random",
        "global",
        "var",
        "ROOT.leader_x",
        "var:leader_x",
    ] {
        f.country
            .ruling_leaders_by_character
            .insert(name.into(), true);
        f.country.leaders_by_character.insert(name.into(), true);
    }
    for text in [
        "has_country_leader=leader_x",
        "has_country_leader={name=leader_x}",
        "has_country_leader={id=1}",
        "has_country_leader={character=leader_x name=leader_x}",
        "has_country_leader={character=leader_x scope=GER}",
        "has_country_leader={character=leader_x ruling_only=1}",
        "has_country_leader={character=leader_x ruling_only=yes ruling_only=no}",
        "has_country_leader={character=leader_x character=leader_x}",
        "has_country_leader={character>leader_x}",
        "has_country_leader={character={leader_x}}",
        "has_country_leader={character=ROOT}",
        "has_country_leader={character=root}",
        "has_country_leader={character=FROM}",
        "has_country_leader={character=PREV}",
        "has_country_leader={character=THIS}",
        "has_country_leader={character=random}",
        "has_country_leader={character=global}",
        "has_country_leader={character=var}",
        "has_country_leader={character=ROOT.leader_x}",
        "has_country_leader={character=var:leader_x}",
        "has_country_leader> {character=leader_x}",
        "has_country_leader=foo {character=leader_x}",
    ] {
        assert_eq!(query(text, &f), Truth::Unknown, "{text}");
    }
}

#[test]
fn recruited_character_and_ideology_do_not_set_leader_membership() {
    let c = read_country_snapshot(
        "recruit_character=leader_x set_politics={ruling_party=democratic}",
        Date(1936, 1, 1),
    )
    .unwrap();
    let f = country_facts("GER", &c);
    assert_eq!(
        query("has_country_leader={character=leader_x}", &f),
        Truth::Unknown
    );
    assert_eq!(
        query("has_country_leader={character=leader_x ruling_only=no}", &f),
        Truth::Unknown
    );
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
fn exact_original_finnish_weekly_ruling_character_condition() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(docs.contains("ruling_only = yes/no (default = yes)"));
    assert!(docs.contains("character = <string> # recommended criteria"));
    let ast = parse(
        &std::fs::read_to_string(root.join("common/on_actions/09_aat_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let character = "FIN_pehr_evind_svinhufvud";
    let entry=blocks(&ast,"on_actions").flat_map(|b|blocks(b,"on_weekly_FIN"))
        .flat_map(|b|blocks(b,"effect")).flat_map(|b|b.iter())
        .find(|e|matches!(e,Entry::Assign{key,value:Value::Block(body),..} if key=="if" && blocks(body,"limit").any(|limit|blocks(limit,"has_country_leader").any(|b| b.iter().any(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(v)} if key=="character" && op=="=" && v==character)))))).unwrap();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("FIN".into());
    assert_eq!(
        execute(std::slice::from_ref(entry), &mut f)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnknownCondition
    );
    f.triggers
        .country
        .ruling_leaders_by_character
        .insert(character.into(), false);
    let report = execute(std::slice::from_ref(entry), &mut f);
    assert!(report.complete());
    assert_eq!((report.applied, report.selected_branches), (0, 0));
    f.triggers
        .country
        .ruling_leaders_by_character
        .insert(character.into(), true);
    let report = execute(std::slice::from_ref(entry), &mut f);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
    assert!(
        matches!(&halt.pending[0],Entry::Assign{key,..} if key=="FIN_check_and_manage_losing_cores_for_bop_effect")
    );
}
