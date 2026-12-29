use hoi4_data_engine::{
    country::read_country_snapshot,
    facts::{country_facts, state_facts},
    history::{Date, read_state_snapshot},
    script::parse,
    triggers::{Truth, evaluate},
};

#[test]
fn explicit_country_removals_are_false_and_readdition_restores_presence() {
    let script = "set_country_flag=old clr_country_flag=old clr_country_flag=never_added add_ideas={a b} remove_ideas={a c} 1937.1.1={set_country_flag=old add_ideas={a}}";
    let now = country_facts(
        "GER",
        &read_country_snapshot(script, Date(1936, 1, 1)).unwrap(),
    );
    for key in [
        "has_country_flag=old",
        "has_country_flag=never_added",
        "has_idea=a",
        "has_idea=c",
    ] {
        assert_eq!(evaluate(&parse(key).unwrap(), &now), Truth::False, "{key}");
    }
    assert_eq!(evaluate(&parse("has_idea=b").unwrap(), &now), Truth::True);
    assert_eq!(
        evaluate(&parse("has_idea=unobserved").unwrap(), &now),
        Truth::Unknown
    );
    let later = country_facts(
        "GER",
        &read_country_snapshot(script, Date(1937, 1, 1)).unwrap(),
    );
    assert_eq!(
        evaluate(&parse("has_country_flag=old has_idea=a").unwrap(), &later),
        Truth::True
    );
}

#[test]
fn state_removals_respect_dates_and_unknowns() {
    let script = "state={id=7 history={owner=GER add_core_of=GER add_claim_by=ITA 1938.1.1={remove_core_of=GER remove_claim_by=ITA} 1939.1.1={add_core_of=GER}}}";
    let now = state_facts(&read_state_snapshot(script, Date(1938, 1, 1)).unwrap());
    assert_eq!(
        evaluate(&parse("is_core_of=GER").unwrap(), &now),
        Truth::False
    );
    assert_eq!(
        evaluate(&parse("is_claimed_by=ITA").unwrap(), &now),
        Truth::False
    );
    assert_eq!(
        evaluate(&parse("is_core_of=FRA").unwrap(), &now),
        Truth::Unknown
    );
    let later = state_facts(&read_state_snapshot(script, Date(1939, 1, 1)).unwrap());
    assert_eq!(
        evaluate(&parse("is_core_of=GER").unwrap(), &later),
        Truth::True
    );
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn original_albania_claim_removal_is_observed_only_after_declared_date() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let script = std::fs::read_to_string(root.join("history/states/44-Albania.txt")).unwrap();
    let before = state_facts(&read_state_snapshot(&script, Date(1939, 4, 11)).unwrap());
    let after = state_facts(&read_state_snapshot(&script, Date(1939, 4, 12)).unwrap());
    let claim = parse("is_claimed_by=ITA").unwrap();
    assert_eq!(evaluate(&claim, &before), Truth::True);
    assert_eq!(evaluate(&claim, &after), Truth::False);
    assert_eq!(
        evaluate(&parse("is_owned_by=ITA").unwrap(), &after),
        Truth::True
    );
}
