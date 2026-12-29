use hoi4_data_engine::{
    registry::parse_registry,
    script::{Entry, Value, parse},
    triggers::{Scope, TriggerFacts, Truth, evaluate, evaluate_entry},
};

fn country() -> TriggerFacts {
    let mut facts = TriggerFacts {
        scope: Scope::Country,
        ..Default::default()
    };
    facts.country.tag = Some("DEN".into());
    facts
}

fn check(source: &str, facts: &TriggerFacts) -> Truth {
    evaluate(&parse(source).unwrap(), facts)
}

#[test]
fn faction_and_subject_booleans_require_observations() {
    let mut f = country();
    for p in ["is_in_faction", "is_faction_leader", "is_subject"] {
        assert_eq!(check(&format!("{p}=yes"), &f), Truth::Unknown);
        assert_eq!(check(&format!("{p}=no"), &f), Truth::Unknown);
    }
    f.country.in_faction = Some(true);
    f.country.faction_leader = Some(false);
    f.country.is_subject = Some(true);
    assert_eq!(
        check("is_in_faction=yes is_faction_leader=no is_subject=yes", &f),
        Truth::True
    );
    assert_eq!(check("is_in_faction=no", &f), Truth::False);
    assert_eq!(check("is_faction_leader=yes", &f), Truth::False);
    assert_eq!(check("is_subject=no", &f), Truth::False);
    for malformed in [
        "is_in_faction=maybe",
        "is_faction_leader>yes",
        "is_subject={yes}",
        "is_subject=ROOT",
    ] {
        assert_eq!(check(malformed, &f), Truth::Unknown, "{malformed}");
    }
    f.scope = Scope::State;
    assert_eq!(check("is_in_faction=yes", &f), Truth::Unknown);
    assert_eq!(check("is_faction_leader=no", &f), Truth::Unknown);
    assert_eq!(check("is_subject=yes", &f), Truth::Unknown);
}

#[test]
fn faction_and_subject_relations_do_not_infer_from_unary_facts() {
    let mut f = country();
    f.country.in_faction = Some(true);
    f.country.is_subject = Some(true);
    assert_eq!(check("is_in_faction_with=SWE", &f), Truth::Unknown);
    assert_eq!(check("is_subject_of=GER", &f), Truth::Unknown);
    f.country.faction_partners.insert("SWE".into(), true);
    f.country.faction_partners.insert("SOV".into(), false);
    f.country.subject_of.insert("GER".into(), true);
    f.country.subject_of.insert("FIN".into(), false);
    assert_eq!(
        check("is_in_faction_with=SWE is_subject_of=GER", &f),
        Truth::True
    );
    assert_eq!(check("is_in_faction_with=SOV", &f), Truth::False);
    assert_eq!(check("is_subject_of=FIN", &f), Truth::False);
    assert_eq!(check("NOT={is_in_faction_with=FRA}", &f), Truth::Unknown);
    assert_eq!(check("NOT={is_subject_of=ENG}", &f), Truth::Unknown);
    for unresolved in [
        "is_in_faction_with=ROOT",
        "is_subject_of=FROM",
        "is_in_faction_with=swe",
        "is_subject_of={country=GER}",
        "is_subject_of>GER",
    ] {
        assert_eq!(check(unresolved, &f), Truth::Unknown, "{unresolved}");
    }
    f.scope = Scope::State;
    assert_eq!(check("is_in_faction_with=SWE", &f), Truth::Unknown);
    assert_eq!(check("is_subject_of=GER", &f), Truth::Unknown);
}

fn find<'a>(entries: &'a [Entry], name: &str, atom: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|entry| match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(value),
        } if key == name && op == "=" && value == atom => Some(entry),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find(items, name, atom),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_scandinavian_faction_and_subject_predicates() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    let registry = parse_registry(&docs, "Triggers");
    for predicate in [
        "is_in_faction",
        "is_faction_leader",
        "is_in_faction_with",
        "is_subject",
        "is_subject_of",
    ] {
        assert!(registry.commands[predicate].contains("COUNTRY"));
    }
    let den =
        parse(&std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap()).unwrap();
    let swe = parse(&std::fs::read_to_string(root.join("events/AAT_Sweden.txt")).unwrap()).unwrap();
    let fin =
        parse(&std::fs::read_to_string(root.join("events/AAT_Finland.txt")).unwrap()).unwrap();
    let member = find(&den, "is_in_faction", "yes").unwrap();
    let leader = find(&den, "is_faction_leader", "no").unwrap();
    let partner = find(&swe, "is_in_faction_with", "SWE").unwrap();
    let subject = find(&den, "is_subject", "yes").unwrap();
    let overlord = find(&fin, "is_subject_of", "GER").unwrap();
    let relative = find(&fin, "is_subject_of", "FROM").unwrap();
    let mut f = country();
    for predicate in [member, leader, partner, subject, overlord, relative] {
        assert_eq!(evaluate_entry(predicate, &f), Truth::Unknown);
    }
    f.country.in_faction = Some(true);
    f.country.faction_leader = Some(false);
    f.country.faction_partners.insert("SWE".into(), true);
    f.country.is_subject = Some(true);
    f.country.subject_of.insert("GER".into(), true);
    for predicate in [member, leader, partner, subject, overlord] {
        assert_eq!(evaluate_entry(predicate, &f), Truth::True);
    }
    assert_eq!(evaluate_entry(relative, &f), Truth::Unknown);
    f.country.in_faction = Some(false);
    f.country.faction_leader = Some(true);
    f.country.faction_partners.insert("SWE".into(), false);
    f.country.is_subject = Some(false);
    f.country.subject_of.insert("GER".into(), false);
    for predicate in [member, leader, partner, subject, overlord] {
        assert_eq!(evaluate_entry(predicate, &f), Truth::False);
    }
}

#[test]
fn literal_industry_counts_do_not_infer_totals_or_unknown_factory_types() {
    let mut f = country();
    for key in [
        "num_of_factories",
        "num_of_civilian_factories",
        "num_of_military_factories",
        "num_of_naval_factories",
    ] {
        assert_eq!(check(&format!("{key}>0"), &f), Truth::Unknown);
    }
    f.country.civilian_factories = Some(24);
    f.country.military_factories = Some(9);
    f.country.naval_factories = Some(18);
    assert_eq!(check("num_of_factories>50", &f), Truth::Unknown);
    assert_eq!(
        check(
            "num_of_civilian_factories>23 num_of_military_factories<10 num_of_naval_factories>17",
            &f
        ),
        Truth::True
    );
    assert_eq!(check("num_of_civilian_factories>24", &f), Truth::False);
    assert_eq!(check("num_of_military_factories<9", &f), Truth::False);
    f.country.total_factories = Some(40);
    assert_eq!(check("num_of_factories<50", &f), Truth::True);
    assert_eq!(check("num_of_factories>50", &f), Truth::False);
    let mut total_only = country();
    total_only.country.total_factories = Some(0);
    assert_eq!(check("num_of_factories<1", &total_only), Truth::True);
    assert_eq!(check("num_of_factories>0", &total_only), Truth::False);
    assert_eq!(
        check("num_of_civilian_factories<1", &total_only),
        Truth::Unknown
    );
}

#[test]
fn literal_industry_counts_reject_dynamic_numeric_forms_and_wrong_scope() {
    let mut f = country();
    f.country.total_factories = Some(u32::MAX);
    f.country.civilian_factories = Some(25);
    f.country.military_factories = Some(9);
    f.country.naval_factories = Some(18);
    assert_eq!(check("num_of_factories>4294967294", &f), Truth::True);
    assert_eq!(check("num_of_factories>4294967295", &f), Truth::False);
    for unsupported in [
        "num_of_factories>4294967296",
        "num_of_civilian_factories>var:count",
        "num_of_military_factories>-1",
        "num_of_naval_factories>17.0",
        "num_of_factories>NaN",
        "num_of_civilian_factories=25",
        "num_of_military_factories>{value=1}",
    ] {
        assert_eq!(check(unsupported, &f), Truth::Unknown, "{unsupported}");
    }
    for scope in [Scope::State, Scope::Unknown] {
        f.scope = scope;
        for key in [
            "num_of_factories",
            "num_of_civilian_factories",
            "num_of_military_factories",
            "num_of_naval_factories",
        ] {
            assert_eq!(
                check(&format!("{key}>1"), &f),
                Truth::Unknown,
                "{key} at {scope:?}"
            );
        }
    }
}

fn find_comparison<'a>(
    entries: &'a [Entry],
    name: &str,
    operator: &str,
    atom: &str,
) -> Option<&'a Entry> {
    entries.iter().find_map(|entry| match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(value),
        } if key == name && op == operator && value == atom => Some(entry),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_comparison(items, name, operator, atom),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_industry_predicates_in_original_focus_files() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    let registry = parse_registry(&docs, "Triggers");
    let mut f = country();
    let fixtures = [
        ("sweden.txt", "num_of_factories", ">", "35"),
        ("denmark.txt", "num_of_civilian_factories", ">", "24"),
        ("indonesia.txt", "num_of_military_factories", "<", "10"),
        ("nordic_shared.txt", "num_of_naval_factories", ">", "17"),
    ];
    for (file, key, op, value) in fixtures {
        assert!(registry.commands[key].contains("COUNTRY"));
        let entries =
            parse(&std::fs::read_to_string(root.join("common/national_focus").join(file)).unwrap())
                .unwrap();
        let predicate = find_comparison(&entries, key, op, value).expect(key);
        assert_eq!(evaluate_entry(predicate, &f), Truth::Unknown);
        let count = match key {
            "num_of_factories" => &mut f.country.total_factories,
            "num_of_civilian_factories" => &mut f.country.civilian_factories,
            "num_of_military_factories" => &mut f.country.military_factories,
            "num_of_naval_factories" => &mut f.country.naval_factories,
            _ => unreachable!(),
        };
        let threshold = value.parse::<u32>().unwrap();
        *count = Some(if op == ">" {
            threshold + 1
        } else {
            threshold - 1
        });
        assert_eq!(evaluate_entry(predicate, &f), Truth::True);
        match key {
            "num_of_factories" => f.country.total_factories = Some(threshold),
            "num_of_civilian_factories" => f.country.civilian_factories = Some(threshold),
            "num_of_military_factories" => f.country.military_factories = Some(threshold),
            "num_of_naval_factories" => f.country.naval_factories = Some(threshold),
            _ => unreachable!(),
        }
        assert_eq!(evaluate_entry(predicate, &f), Truth::False);
    }
}

#[test]
fn explicit_country_statuses_do_not_infer_from_other_facts() {
    let mut f = country();
    f.country.has_war = Some(false);
    f.country.in_faction = Some(true);
    for key in ["has_capitulated", "has_civil_war", "is_major", "is_ai"] {
        assert_eq!(check(&format!("{key}=yes"), &f), Truth::Unknown);
        assert_eq!(check(&format!("{key}=no"), &f), Truth::Unknown);
        assert_eq!(check(&format!("NOT={{{key}=yes}}"), &f), Truth::Unknown);
    }
    f.country.capitulated = Some(true);
    f.country.civil_war = Some(false);
    f.country.major = Some(true);
    f.country.ai_controlled = Some(false);
    assert_eq!(
        check(
            "has_capitulated=yes has_civil_war=no is_major=yes is_ai=no",
            &f
        ),
        Truth::True
    );
    assert_eq!(check("has_capitulated=no", &f), Truth::False);
    assert_eq!(check("has_civil_war=yes", &f), Truth::False);
    assert_eq!(check("is_major=no", &f), Truth::False);
    assert_eq!(check("is_ai=yes", &f), Truth::False);
    for bad in [
        "has_capitulated=1",
        "has_civil_war={yes}",
        "is_major>yes",
        "is_ai=maybe",
    ] {
        assert_eq!(check(bad, &f), Truth::Unknown, "{bad}");
    }
    for scope in [Scope::State, Scope::Unknown] {
        f.scope = scope;
        for key in ["has_capitulated", "has_civil_war", "is_major", "is_ai"] {
            assert_eq!(check(&format!("{key}=yes"), &f), Truth::Unknown);
        }
    }
}

#[test]
fn explicit_directional_diplomacy_and_neighbor_observations() {
    let mut f = country();
    f.country.faction_partners.insert("FIN".into(), true);
    f.country.wars_with.insert("SOV".into(), false);
    for key in [
        "has_guaranteed",
        "has_military_access_to",
        "has_non_aggression_pact_with",
        "is_neighbor_of",
    ] {
        assert_eq!(check(&format!("{key}=FIN"), &f), Truth::Unknown);
    }
    f.country.guarantees.insert("SOV".into(), true);
    f.country.military_access_to.insert("FIN".into(), true);
    f.country.non_aggression_pacts.insert("HUN".into(), false);
    f.country.controlled_neighbors.insert("SWE".into(), true);
    f.country.controlled_neighbors.insert("FIN".into(), false);
    assert_eq!(
        check(
            "has_guaranteed=SOV has_military_access_to=FIN is_neighbor_of=SWE",
            &f
        ),
        Truth::True
    );
    assert_eq!(check("has_non_aggression_pact_with=HUN", &f), Truth::False);
    assert_eq!(check("is_neighbor_of=FIN", &f), Truth::False);
    assert_eq!(check("has_guaranteed=FIN", &f), Truth::Unknown);
    assert_eq!(check("has_military_access_to=SOV", &f), Truth::Unknown);
    for bad in [
        "has_guaranteed=ROOT",
        "has_military_access_to=FROM",
        "has_non_aggression_pact_with=hun",
        "is_neighbor_of={tag=SWE}",
        "has_guaranteed>SOV",
    ] {
        assert_eq!(check(bad, &f), Truth::Unknown, "{bad}");
    }
    f.scope = Scope::State;
    assert_eq!(
        check("has_guaranteed=SOV has_military_access_to=FIN", &f),
        Truth::Unknown
    );
    assert_eq!(check("is_neighbor_of=SWE", &f), Truth::Unknown);
}

#[test]
fn controlled_state_count_is_an_independent_literal_observation() {
    let mut f = country();
    f.country.controlled_states.insert(1, true);
    f.country.controlled_states.insert(2, true);
    assert_eq!(check("num_of_controlled_states>1", &f), Truth::Unknown);
    f.country.controlled_state_count = Some(3);
    assert_eq!(check("num_of_controlled_states>2", &f), Truth::True);
    assert_eq!(check("num_of_controlled_states<4", &f), Truth::True);
    assert_eq!(check("num_of_controlled_states>3", &f), Truth::False);
    assert_eq!(check("num_of_controlled_states<3", &f), Truth::False);
    for bad in [
        "num_of_controlled_states=3",
        "num_of_controlled_states>-1",
        "num_of_controlled_states>3.0",
        "num_of_controlled_states>4294967296",
        "num_of_controlled_states>ROOT",
        "num_of_controlled_states>var:count",
    ] {
        assert_eq!(check(bad, &f), Truth::Unknown, "{bad}");
    }
    f.country.controlled_state_count = Some(0);
    assert_eq!(check("num_of_controlled_states<1", &f), Truth::True);
    f.scope = Scope::State;
    assert_eq!(check("num_of_controlled_states<1", &f), Truth::Unknown);
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_country_status_and_directional_relation_predicates() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    let registry = parse_registry(&docs, "Triggers");
    for key in [
        "has_capitulated",
        "has_civil_war",
        "is_major",
        "is_ai",
        "has_guaranteed",
        "has_military_access_to",
        "has_non_aggression_pact_with",
        "is_neighbor_of",
        "num_of_controlled_states",
    ] {
        assert!(registry.commands[key].contains("COUNTRY"), "{key}");
    }
    let fixtures = [
        ("AAT_Denmark.txt", "has_capitulated", "=", "yes"),
        ("AAT_Denmark.txt", "has_civil_war", "=", "yes"),
        ("AAT_Denmark.txt", "is_major", "=", "yes"),
        ("AAT_Finland.txt", "is_ai", "=", "no"),
        ("AAT_Finland.txt", "has_guaranteed", "=", "SOV"),
        ("AAT_Finland.txt", "has_military_access_to", "=", "FIN"),
        (
            "DOD_Hungary.txt",
            "has_non_aggression_pact_with",
            "=",
            "HUN",
        ),
        ("Germany.txt", "is_neighbor_of", "=", "RUT"),
        ("China.txt", "num_of_controlled_states", ">", "3"),
    ];
    let mut f = country();
    for (file, key, op, value) in fixtures {
        let entries =
            parse(&std::fs::read_to_string(root.join("events").join(file)).unwrap()).unwrap();
        let predicate = find_comparison(&entries, key, op, value).expect(key);
        assert_eq!(evaluate_entry(predicate, &f), Truth::Unknown, "{key}");
        match key {
            "has_capitulated" => f.country.capitulated = Some(true),
            "has_civil_war" => f.country.civil_war = Some(true),
            "is_major" => f.country.major = Some(true),
            "is_ai" => f.country.ai_controlled = Some(false),
            "has_guaranteed" => {
                f.country.guarantees.insert(value.into(), true);
            }
            "has_military_access_to" => {
                f.country.military_access_to.insert(value.into(), true);
            }
            "has_non_aggression_pact_with" => {
                f.country.non_aggression_pacts.insert(value.into(), true);
            }
            "is_neighbor_of" => {
                f.country.controlled_neighbors.insert(value.into(), true);
            }
            "num_of_controlled_states" => f.country.controlled_state_count = Some(4),
            _ => unreachable!(),
        }
        assert_eq!(evaluate_entry(predicate, &f), Truth::True, "{key}");
    }
}

#[test]
fn explicit_manpower_and_division_counts_are_independent() {
    let mut f = country();
    f.country.total_factories = Some(99);
    assert_eq!(check("has_manpower>1000", &f), Truth::Unknown);
    assert_eq!(check("num_divisions>10", &f), Truth::Unknown);
    f.country.manpower = Some(5_000_000_000);
    f.country.divisions = Some(20);
    assert_eq!(
        check("has_manpower>4294967295 num_divisions<21", &f),
        Truth::True
    );
    assert_eq!(check("has_manpower<5000000000", &f), Truth::False);
    assert_eq!(check("num_divisions>20", &f), Truth::False);
    for bad in [
        "has_manpower>18446744073709551616",
        "num_divisions>4294967296",
        "has_manpower=5000000000",
        "num_divisions>var:count",
        "has_manpower>-1",
        "num_divisions>19.0",
    ] {
        assert_eq!(check(bad, &f), Truth::Unknown, "{bad}");
    }
    f.country.manpower = Some(0);
    assert_eq!(check("has_manpower<1", &f), Truth::True);
    for scope in [Scope::State, Scope::Unknown] {
        f.scope = scope;
        assert_eq!(check("has_manpower<1", &f), Truth::Unknown);
        assert_eq!(check("num_divisions<21", &f), Truth::Unknown);
    }
}

#[test]
fn fuel_and_surrender_observations_are_not_inferred() {
    let mut f = country();
    f.country.capitulated = Some(false);
    f.country.fuel = Some(60000.5);
    assert_eq!(check("has_fuel>60000 has_fuel<60001", &f), Truth::True);
    assert_eq!(check("fuel_ratio<0.9", &f), Truth::Unknown);
    assert_eq!(check("surrender_progress<0.5", &f), Truth::Unknown);
    f.country.fuel_ratio = Some(0.9);
    f.country.surrender_progress = Some(0.49);
    assert_eq!(
        check("fuel_ratio>0.8 surrender_progress<0.5", &f),
        Truth::True
    );
    assert_eq!(check("fuel_ratio<0.9", &f), Truth::False);
    assert_eq!(check("surrender_progress>0.49", &f), Truth::False);
    for bad in [
        "has_fuel>NaN",
        "has_fuel>60000.5",
        "has_fuel>4294967296",
        "has_fuel=-1",
        "fuel_ratio=0.9",
        "surrender_progress>var:limit",
    ] {
        assert_eq!(check(bad, &f), Truth::Unknown, "{bad}");
    }
    f.country.fuel = Some(f64::INFINITY);
    f.country.fuel_ratio = Some(-0.1);
    f.country.surrender_progress = Some(1.1);
    assert_eq!(check("has_fuel>100", &f), Truth::Unknown);
    assert_eq!(check("fuel_ratio<0.9", &f), Truth::Unknown);
    assert_eq!(check("surrender_progress>0.5", &f), Truth::Unknown);
    f.country.fuel = Some(0.0);
    f.country.fuel_ratio = Some(0.0);
    f.country.surrender_progress = Some(1.0);
    assert_eq!(
        check("has_fuel<1 fuel_ratio<0.1 surrender_progress>0.9", &f),
        Truth::True
    );
    f.scope = Scope::State;
    assert_eq!(
        check("has_fuel<1 fuel_ratio<0.1 surrender_progress>0.9", &f),
        Truth::Unknown
    );
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_stockpile_and_country_military_count_predicates() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    let registry = parse_registry(&docs, "Triggers");
    let fixtures = [
        ("events/BFTB_Bulgaria.txt", "has_manpower", "<", "49999"),
        (
            "common/national_focus/nordic_shared.txt",
            "num_divisions",
            ">",
            "15",
        ),
        ("events/BBA_Italy.txt", "has_fuel", "<", "60000"),
        ("events/TAOG_Indonesia.txt", "fuel_ratio", "<", "0.9"),
        ("events/AAT_Denmark.txt", "surrender_progress", "<", "0.5"),
    ];
    let mut f = country();
    for (path, key, op, value) in fixtures {
        assert!(registry.commands[key].contains("COUNTRY"), "{key}");
        let entries = parse(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap();
        let predicate = find_comparison(&entries, key, op, value).expect(key);
        assert_eq!(evaluate_entry(predicate, &f), Truth::Unknown, "{key}");
        match key {
            "has_manpower" => f.country.manpower = Some(49_998),
            "num_divisions" => f.country.divisions = Some(16),
            "has_fuel" => f.country.fuel = Some(59_999.5),
            "fuel_ratio" => f.country.fuel_ratio = Some(0.89),
            "surrender_progress" => f.country.surrender_progress = Some(0.49),
            _ => unreachable!(),
        }
        assert_eq!(evaluate_entry(predicate, &f), Truth::True, "{key}");
        match key {
            "has_manpower" => f.country.manpower = Some(49_999),
            "num_divisions" => f.country.divisions = Some(15),
            "has_fuel" => f.country.fuel = Some(60_000.0),
            "fuel_ratio" => f.country.fuel_ratio = Some(0.9),
            "surrender_progress" => f.country.surrender_progress = Some(0.5),
            _ => unreachable!(),
        }
        assert_eq!(evaluate_entry(predicate, &f), Truth::False, "{key}");
    }
}
