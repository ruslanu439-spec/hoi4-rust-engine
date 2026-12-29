use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::DateLabel,
    script::parse,
    triggers::{
        CountryFlagAgeObservation, Scope,
        Truth::{False, True, Unknown},
    },
};

const DAY: DateLabel = DateLabel::new(1940, 3, 1);
fn observed() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("SOV".into());
    f.triggers.observed_date = Some(DAY);
    f.triggers.country.flags.insert("known".into(), true);
    f.triggers.country.flag_ages.insert(
        "known".into(),
        CountryFlagAgeObservation {
            as_of: DAY,
            days_since_set: 16,
        },
    );
    f
}

#[test]
fn exact_country_flag_age_strict_comparisons_use_only_matching_observed_date() {
    let mut f = observed();
    for (text, expected) in [
        ("has_country_flag={flag=known days>15}", True),
        ("has_country_flag={days<17 flag=known}", True),
        ("has_country_flag={flag=known days>16}", False),
        ("has_country_flag={flag=known days<16}", False),
        ("has_country_flag={flag=known days<0}", False),
        ("NOT={has_country_flag={flag=known days>16}}", True),
        ("has_country_flag=known", True),
    ] {
        assert_eq!(f.evaluate(&parse(text).unwrap()), expected, "{text}");
    }
    f.triggers
        .country
        .flag_ages
        .get_mut("known")
        .unwrap()
        .days_since_set = 0;
    assert_eq!(
        f.evaluate(&parse("has_country_flag={flag=known days<1}").unwrap()),
        True
    );
    assert_eq!(
        f.evaluate(&parse("has_country_flag={flag=known days>0}").unwrap()),
        False
    );
    let guard = parse("has_country_flag={flag=known days>15}").unwrap();
    f.triggers
        .country
        .flag_ages
        .get_mut("known")
        .unwrap()
        .days_since_set = 16;
    for date in [
        None,
        Some(DateLabel::new(1940, 3, 2)),
        Some(DateLabel::new(1940, 2, 29)),
    ] {
        f.triggers.observed_date = date;
        assert_eq!(f.evaluate(&guard), Unknown, "{date:?}");
        assert_eq!(f.triggers.country.flag_ages["known"].days_since_set, 16);
    }
    f.triggers.observed_date = Some(DateLabel::new(1940, 2, 30));
    f.triggers.country.flag_ages.get_mut("known").unwrap().as_of =
        f.triggers.observed_date.unwrap();
    assert_eq!(f.evaluate(&guard), Unknown);
}

#[test]
fn missing_absent_contradictory_malformed_and_non_country_age_is_unknown() {
    let mut f = observed();
    for text in [
        "has_country_flag={flag=known days=16}",
        "has_country_flag={flag=known days>1.5}",
        "has_country_flag={flag=known days>-1}",
        "has_country_flag={flag=known days>+1}",
        "has_country_flag={flag=known days>4294967296}",
        "has_country_flag={flag=known days>var:n}",
        "has_country_flag={flag=known days>15 value=1}",
        "has_country_flag={flag=known days>15 date>1940.1.1}",
        "has_country_flag={flag=known flag=known days>15}",
        "has_country_flag={flag=known days>15 days<30}",
        "has_country_flag={flag=known}",
        "has_country_flag={days>15}",
        "has_country_flag={flag=ROOT.known days>15}",
        "has_country_flag={flag={id=known} days>15}",
        "has_country_flag>{flag=known days>15}",
    ] {
        assert_eq!(f.evaluate(&parse(text).unwrap()), Unknown, "{text}");
    }
    let source = parse("has_country_flag={flag=known days>15}").unwrap();
    f.triggers.country.flags.remove("known");
    assert_eq!(f.evaluate(&source), Unknown);
    f.triggers.country.flags.insert("known".into(), false);
    assert_eq!(f.evaluate(&source), Unknown);
    assert_eq!(f.evaluate(&parse("has_country_flag=known").unwrap()), False);
    f.triggers.country.flag_ages.remove("known");
    assert_eq!(f.evaluate(&source), Unknown);
    f.triggers.country.flags.insert("known".into(), true);
    assert_eq!(f.evaluate(&source), Unknown);
    f = observed();
    for scope in [Scope::State, Scope::Unknown] {
        f.triggers.scope = scope;
        assert_eq!(f.evaluate(&source), Unknown);
    }
}

#[test]
fn successful_literal_country_flag_writes_invalidate_only_its_own_age_even_idempotent() {
    let guard = parse("has_country_flag={flag=known days>15}").unwrap();
    for (command, presence) in [
        ("set_country_flag=known", true),
        ("clr_country_flag=known", false),
    ] {
        let mut f = observed();
        f.triggers.country.flag_ages.insert(
            "other".into(),
            CountryFlagAgeObservation {
                as_of: DAY,
                days_since_set: 99,
            },
        );
        let body = parse(command).unwrap();
        assert!(execute(&body, &mut f).complete());
        assert_eq!(f.triggers.country.flags["known"], presence);
        assert!(!f.triggers.country.flag_ages.contains_key("known"));
        assert_eq!(f.triggers.country.flag_ages["other"].days_since_set, 99);
        assert_eq!(f.evaluate(&guard), Unknown);
    }
    for (scope, text, reason) in [
        (
            Scope::Country,
            "set_country_flag={flag=known}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::State,
            "clr_country_flag=known",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            "set_country_flag=ROOT.known",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = observed();
        f.triggers.scope = scope;
        let body = parse(text).unwrap();
        assert_eq!(execute(&body, &mut f).halt.unwrap().reason, reason);
        assert_eq!(f.triggers.country.flag_ages["known"].days_since_set, 16);
        assert_eq!(f.triggers.country.flags["known"], true);
    }
    let mut f = observed();
    f.triggers.scope = Scope::State;
    let body = parse("set_state_flag=known clr_state_flag=known").unwrap();
    assert!(execute(&body, &mut f).complete());
    assert_eq!(f.triggers.country.flag_ages["known"].days_since_set, 16);
}

#[test]
fn age_guard_invalidation_is_visible_to_later_effects_and_atomic_world_rolls_back() {
    let body=parse("if={limit={has_country_flag={flag=known days>15}} set_country_flag=seen} set_country_flag=known if={limit={has_country_flag={flag=known days>15}} set_country_flag=late}").unwrap();
    let mut f = observed();
    let report = execute(&body, &mut f);
    assert_eq!(report.applied, 2);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnknownCondition);
    assert!(f.triggers.country.flags["seen"]);
    assert!(!f.triggers.country.flag_ages.contains_key("known"));
    assert!(!f.triggers.country.flags.contains_key("late"));
    let mut w = RuntimeWorld::default();
    w.countries.insert("SOV".into(), observed());
    assert!(
        w.execute_batch(&[RuntimeAction::Country("SOV", &body)])
            .is_err()
    );
    let unchanged = &w.countries["SOV"];
    assert_eq!(
        unchanged.triggers.country.flag_ages["known"].days_since_set,
        16
    );
    assert!(!unchanged.triggers.country.flags.contains_key("seen"));
    assert!(unchanged.triggers.country.flags["known"]);
}
