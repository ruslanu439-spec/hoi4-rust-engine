use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    registry::parse_registry,
    scheduler::DateLabel,
    script::{Entry, Value, parse},
    triggers::{Scope, TriggerFacts, Truth, evaluate, evaluate_entry},
};

fn check(source: &str, facts: &TriggerFacts) -> Truth {
    evaluate(&parse(source).unwrap(), facts)
}

#[test]
fn date_is_an_explicit_ordered_day_label_and_never_the_host_clock() {
    let mut f = TriggerFacts::default();
    assert_eq!(check("date>1936.1.1", &f), Truth::Unknown);
    assert_eq!(check("NOT={date>1936.1.1}", &f), Truth::Unknown);
    f.observed_date = Some(DateLabel::new(1936, 1, 2));
    for scope in [Scope::Country, Scope::State, Scope::Unknown] {
        f.scope = scope;
        assert_eq!(check("date>1936.01.01 date<1936.1.3", &f), Truth::True);
        assert_eq!(check("date>1936.1.2", &f), Truth::False);
        assert_eq!(check("date<1936.01.02", &f), Truth::False);
        assert_eq!(check("date<1936.1.1", &f), Truth::False);
        assert_eq!(check("date>1935.12.31", &f), Truth::True);
        assert_eq!(check("date<1937.1.1", &f), Truth::True);
        assert_eq!(check("OR={date>1936.1.5 date<1936.1.3}", &f), Truth::True);
    }
    // Explicit leap-day labels are comparable without deciding whether any game\'s calendar produces them.
    f.observed_date = Some(DateLabel::new(1940, 2, 29));
    assert_eq!(check("date>1940.2.28 date<1940.3.1", &f), Truth::True);
    assert_eq!(check("date>1940.2.29", &f), Truth::False);
}

#[test]
fn invalid_dates_and_unverified_calendar_forms_are_unknown() {
    let mut f = TriggerFacts {
        observed_date: Some(DateLabel::new(1940, 3, 1)),
        ..Default::default()
    };
    for source in [
        "date=1940.3.1",
        "date>1940.3.1.12",
        "date<1940.4.31",
        "date>1940.2.30",
        "date>1940.0.1",
        "date>1940.13.1",
        "date>1940.1.0",
        "date>0.1.1",
        "date>+1940.1.1",
        "date>1940.1",
        "date>var:date",
        "date>{year=1940 month=1 day=1}",
    ] {
        assert_eq!(check(source, &f), Truth::Unknown, "{source}");
    }
    for label in [
        DateLabel::new(0, 1, 1),
        DateLabel::new(1936, 0, 1),
        DateLabel::new(1936, 1, 0),
        DateLabel::new(1936, 6, 31),
        DateLabel::new(1940, 2, 30),
    ] {
        f.observed_date = Some(label);
        assert_eq!(check("date<1941.1.1", &f), Truth::Unknown, "{label:?}");
    }
}

#[test]
fn runtime_branch_does_not_infer_current_date() {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    let entries = parse(
        "if={limit={date>1936.1.1} set_country_flag=selected} else={set_country_flag=alternate}",
    )
    .unwrap();
    assert_eq!(
        execute(&entries, &mut f).halt.unwrap().reason,
        HaltReason::UnknownCondition
    );
    assert!(f.triggers.country.flags.is_empty());
    f.triggers.observed_date = Some(DateLabel::new(1936, 1, 2));
    assert!(execute(&entries, &mut f).complete());
    assert_eq!(f.triggers.country.flags.get("selected"), Some(&true));
    assert_eq!(f.triggers.country.flags.get("alternate"), None);
}

fn find_date<'a>(entries: &'a [Entry], wanted_op: &str, wanted_date: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(a),
        } if key == "date" && op == wanted_op && a == wanted_date => Some(e),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_date(items, wanted_op, wanted_date),
        _ => None,
    })
}
fn find_named_block<'a>(entries: &'a [Entry], name: &str, date: &str) -> Option<&'a [Entry]> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Block(items),
        } if key == name && op == "=" && find_date(items, ">", date).is_some() => {
            Some(items.as_slice())
        }
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_named_block(items, name, date),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_tagged_game_date_guard_uses_explicit_day_label() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(
        parse_registry(&docs, "Triggers")
            .commands
            .contains_key("date")
    );
    let on_actions =
        parse(&std::fs::read_to_string(root.join("common/on_actions/00_on_actions.txt")).unwrap())
            .unwrap();
    let ger = find_named_block(&on_actions, "on_daily_GER", "1941.06.22").unwrap();
    let after = find_date(ger, ">", "1941.06.22").unwrap();
    let before = find_date(&on_actions, "<", "1945.01.01").unwrap();
    let mut f = TriggerFacts {
        scope: Scope::Country,
        ..Default::default()
    };
    assert_eq!(evaluate_entry(after, &f), Truth::Unknown);
    f.observed_date = Some(DateLabel::new(1941, 6, 21));
    assert_eq!(evaluate_entry(after, &f), Truth::False);
    f.observed_date = Some(DateLabel::new(1941, 6, 22));
    assert_eq!(evaluate_entry(after, &f), Truth::False);
    f.observed_date = Some(DateLabel::new(1941, 6, 23));
    assert_eq!(evaluate_entry(after, &f), Truth::True);
    assert_eq!(evaluate_entry(before, &f), Truth::True);
    f.observed_date = Some(DateLabel::new(1945, 1, 1));
    assert_eq!(evaluate_entry(before, &f), Truth::False);
}
