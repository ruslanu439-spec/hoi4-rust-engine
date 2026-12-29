use hoi4_data_engine::{
    country::CountrySnapshot,
    diplomacy::ObservedRelationKind,
    history::Date,
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{Truth, evaluate},
};
use std::{fs, path::PathBuf};

fn world() -> RuntimeWorld {
    let mut world = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        world.insert_country(tag, &CountrySnapshot::default());
    }
    world
}
fn truth(world: &RuntimeWorld, tag: &str, text: &str) -> Truth {
    evaluate(&parse(text).unwrap(), &world.countries[tag].triggers)
}

#[test]
fn explicit_transitions_change_prior_observations_only_in_correct_direction() {
    let mut world = world();
    let grant = parse("give_guarantee=BBB give_military_access=CCC").unwrap();
    let outcome = world
        .project_literal_diplomatic_relations(&[RuntimeAction::Country("AAA", &grant)])
        .unwrap();
    assert_eq!(outcome.len(), 2);
    assert_eq!(outcome[0].kind, ObservedRelationKind::Guarantee);
    assert_eq!(outcome[0].previous, None);
    assert_eq!(outcome[1].country, "CCC");
    assert_eq!(outcome[1].other, "AAA");
    assert_eq!(truth(&world, "AAA", "has_guaranteed=BBB"), Truth::True);
    assert_eq!(truth(&world, "BBB", "has_guaranteed=AAA"), Truth::Unknown);
    assert_eq!(
        truth(&world, "CCC", "has_military_access_to=AAA"),
        Truth::True
    );
    assert_eq!(
        truth(&world, "AAA", "has_military_access_to=CCC"),
        Truth::Unknown
    );
    let revoke=parse("diplomatic_relation={country=BBB relation=guarantee active=no} diplomatic_relation={country=CCC relation=military_access active=no}").unwrap();
    let outcome = world
        .project_literal_diplomatic_relations(&[RuntimeAction::Country("AAA", &revoke)])
        .unwrap();
    assert!(
        outcome
            .iter()
            .all(|r| r.previous == Some(true) && !r.active)
    );
    assert_eq!(truth(&world, "AAA", "has_guaranteed=BBB"), Truth::False);
    assert_eq!(
        truth(&world, "CCC", "has_military_access_to=AAA"),
        Truth::False
    );
    assert_eq!(truth(&world, "BBB", "has_guaranteed=AAA"), Truth::Unknown);
    assert_eq!(truth(&world, "AAA", "has_war_with=BBB"), Truth::Unknown);
    let outcome = world
        .project_literal_diplomatic_relations(&[RuntimeAction::Country("AAA", &grant)])
        .unwrap();
    assert!(
        outcome
            .iter()
            .all(|r| r.previous == Some(false) && r.active)
    );
}

#[test]
fn malformed_conflicting_and_incomplete_batches_roll_back_all_touched_facts() {
    let mut world = world();
    world
        .countries
        .get_mut("AAA")
        .unwrap()
        .triggers
        .country
        .guarantees
        .insert("BBB".into(), false);
    let good = parse("give_guarantee=BBB").unwrap();
    for invalid in [
        "give_military_access=ROOT",
        "give_guarantee=AAA",
        "give_guarantee=ZZZ",
        "diplomatic_relation={country=CCC relation=guarantee}",
        "diplomatic_relation={country=CCC country=BBB relation=guarantee active=yes}",
        "diplomatic_relation={country=CCC relation=military_access active=yes extra=no}",
        "diplomatic_relation={country=BBB relation=guarantee active=no}",
        "diplomatic_relation={country=BBB relation=non_aggression_pact active=yes}",
        "if={limit={always=yes} give_guarantee=CCC}",
        "add_to_faction=BBB",
        "give_guarantee > BBB",
        "give_guarantee={BBB}",
    ] {
        let bad = parse(invalid).unwrap();
        let error = world
            .project_literal_diplomatic_relations(&[
                RuntimeAction::Country("AAA", &good),
                RuntimeAction::Country("AAA", &bad),
            ])
            .unwrap_err();
        assert_eq!(error.action_index, 1, "{invalid}");
        assert_eq!(
            truth(&world, "AAA", "has_guaranteed=BBB"),
            Truth::False,
            "{invalid}"
        );
        assert!(
            world.countries["CCC"]
                .triggers
                .country
                .military_access_to
                .is_empty()
        );
        assert!(
            world.countries["AAA"]
                .triggers
                .country
                .non_aggression_pacts
                .is_empty()
        );
    }
    assert!(
        world
            .project_literal_diplomatic_relations(&[
                RuntimeAction::Country("AAA", &good),
                RuntimeAction::State(1, &good)
            ])
            .is_err()
    );
    assert_eq!(truth(&world, "AAA", "has_guaranteed=BBB"), Truth::False);
    world.countries.get_mut("BBB").unwrap().triggers.country.tag = Some("CCC".into());
    assert!(
        world
            .project_literal_diplomatic_relations(&[RuntimeAction::Country("AAA", &good)])
            .is_err()
    );
    assert_eq!(truth(&world, "AAA", "has_guaranteed=BBB"), Truth::False);
}

#[test]
fn reciprocal_pact_must_be_explicit_even_when_existing_other_side_is_known() {
    let mut world = world();
    let a =
        parse("diplomatic_relation={country=BBB relation=non_aggression_pact active=yes}").unwrap();
    let b =
        parse("diplomatic_relation={country=AAA relation=non_aggression_pact active=yes}").unwrap();
    world
        .countries
        .get_mut("BBB")
        .unwrap()
        .triggers
        .country
        .non_aggression_pacts
        .insert("AAA".into(), true);
    assert!(
        world
            .project_literal_diplomatic_relations(&[RuntimeAction::Country("AAA", &a)])
            .is_err()
    );
    assert_eq!(
        truth(&world, "AAA", "has_non_aggression_pact_with=BBB"),
        Truth::Unknown
    );
    assert_eq!(
        world
            .project_literal_diplomatic_relations(&[
                RuntimeAction::Country("AAA", &a),
                RuntimeAction::Country("BBB", &b)
            ])
            .unwrap()
            .len(),
        2
    );
    let no_a =
        parse("diplomatic_relation={country=BBB relation=non_aggression_pact active=no}").unwrap();
    let no_b =
        parse("diplomatic_relation={country=AAA relation=non_aggression_pact active=no}").unwrap();
    assert!(
        world
            .project_literal_diplomatic_relations(&[
                RuntimeAction::Country("AAA", &no_a),
                RuntimeAction::Country("BBB", &b)
            ])
            .is_err()
    );
    assert_eq!(
        truth(&world, "AAA", "has_non_aggression_pact_with=BBB"),
        Truth::True
    );
    world
        .project_literal_diplomatic_relations(&[
            RuntimeAction::Country("AAA", &no_a),
            RuntimeAction::Country("BBB", &no_b),
        ])
        .unwrap();
    assert_eq!(
        truth(&world, "AAA", "has_non_aggression_pact_with=BBB"),
        Truth::False
    );
    assert_eq!(
        truth(&world, "BBB", "has_non_aggression_pact_with=AAA"),
        Truth::False
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_literal_guarantee_and_revocation_isolated_from_event_logic() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let italy = fs::read_to_string(root.join("events/BBA_Italy.txt")).unwrap();
    let lines: Vec<_> = italy.lines().collect();
    let eng = parse(&lines[10999..11002].join("\n")).unwrap();
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Block(eng),
        },
    ] = eng.as_slice()
    else {
        panic!("original ENG literal block changed")
    };
    assert_eq!((key.as_str(), op.as_str()), ("ENG", "="));
    assert_eq!(eng, &parse("give_guarantee=AUS").unwrap());
    let finland = fs::read_to_string(root.join("events/AAT_Finland.txt")).unwrap();
    let lines: Vec<_> = finland.lines().collect();
    assert_eq!(lines[3926].trim(), "FIN = {");
    let fin = parse(&lines[3927..3932].join("\n")).unwrap();
    assert_eq!(
        fin,
        parse("diplomatic_relation={country=GER relation=military_access active=no}").unwrap()
    );
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    // Deliberate caller observation; no assumption of actual wartime access.
    world
        .countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .military_access_to
        .insert("FIN".into(), true);
    let receipts = world
        .project_literal_diplomatic_relations(&[
            RuntimeAction::Country("ENG", eng),
            RuntimeAction::Country("FIN", &fin),
        ])
        .unwrap();
    assert_eq!(receipts.len(), 2);
    assert_eq!(truth(&world, "ENG", "has_guaranteed=AUS"), Truth::True);
    assert_eq!(
        truth(&world, "GER", "has_military_access_to=FIN"),
        Truth::False
    );
    assert_eq!(
        truth(&world, "FIN", "has_military_access_to=GER"),
        Truth::Unknown
    );
    assert_eq!(receipts[1].previous, Some(true));
}
