use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    script::parse,
    triggers::Scope,
};

fn facts(scope: Scope, initial: Option<f64>) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    if let Some(v) = initial {
        f.variables.insert("x".into(), v);
    }
    f
}

#[test]
fn exact_literal_division_works_in_known_scopes_and_keeps_variable_chain() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = facts(scope, Some(1.125));
        let source =
            parse("divide_variable={x=0.5} multiply_variable={x=-2} divide_variable={x=3}")
                .unwrap();
        let report = execute(&source, &mut f);
        assert!(report.complete(), "{report:?}");
        assert_eq!(report.applied, 3);
        assert_eq!(f.variables["x"], -1.5);
    }
}

#[test]
fn unknown_or_inexact_literal_division_leaves_state_untouched() {
    let cases = [
        (
            Scope::Unknown,
            Some(1.0),
            "divide_variable={x=2}",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            None,
            "divide_variable={x=2}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "divide_variable={x=0}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "divide_variable={x=3}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(0.001),
            "divide_variable={x=2}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1000.0),
            "divide_variable={x=0.001}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(0.1234),
            "divide_variable={x=2}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "divide_variable={x=var_y}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "divide_variable={x={value=2}}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(1.0),
            "divide_variable={x=2 y=2}",
            HaltReason::InvalidShape,
        ),
    ];
    for (scope, initial, input, expected) in cases {
        let mut f = facts(scope, initial);
        let source = parse(&format!("{input} set_variable={{late=1}}")).unwrap();
        let report = execute(&source, &mut f);
        assert_eq!(report.applied, 0, "{input}");
        let halt = report.halt.unwrap();
        assert_eq!(halt.reason, expected, "{input}");
        assert_eq!(halt.path, vec![0]);
        assert_eq!(halt.pending.len(), 2);
        assert_eq!(f.variables.get("x").copied(), initial);
        assert!(!f.variables.contains_key("late"));
    }
}

#[test]
#[ignore = "requires HOI4_INSTALL, original data is read-only"]
fn literal_division_projects_original_event_fragment() {
    let root =
        std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").expect("set HOI4_INSTALL"));
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    let section: String = docs
        .lines()
        .skip_while(|line| *line != "## divide_variable")
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(section.contains("Divides a variable by a value"));
    assert!(section.contains("Supported Scopes: any"));
    let original = std::fs::read_to_string(root.join("events/BBA_ItaloEthiopianWar.txt")).unwrap();
    let fragment = original
        .lines()
        .find(|line| line.contains("divide_variable = { var_opinion = 100 }"))
        .unwrap();
    let command = parse(fragment.trim()).unwrap();
    let mut f = facts(Scope::Country, None);
    // Caller-supplied known input; original dynamic opinion lookup is not executed.
    f.variables.insert("var_opinion".into(), -75.0);
    let report = execute(&command, &mut f);
    assert!(report.complete(), "{report:?}");
    assert_eq!(report.applied, 1);
    assert_eq!(f.variables["var_opinion"], -0.75);
}

#[test]
fn clamp_uses_literal_and_explicit_local_bounds_without_mutating_bounds() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = facts(scope, Some(-3.125));
        f.variables.insert("low".into(), -1.25);
        f.variables.insert("high".into(), 1.125);
        let source = parse("clamp_variable={var=x min=low max=high}").unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.variables["x"], -1.25);
        assert_eq!(f.variables["low"], -1.25);
        assert_eq!(f.variables["high"], 1.125);
        let source = parse("set_variable={x=2} clamp_variable={var=x max=high}").unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.variables["x"], 1.125);
        let source = parse("clamp_variable={var=x min=1.75}").unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.variables["x"], 1.75);
        let source = parse("clamp_variable={var=x min=0 max=3}").unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.variables["x"], 1.75);
    }
}

#[test]
fn clamp_rejects_invalid_or_unknown_inputs_before_mutation() {
    let cases = [
        (
            Scope::Unknown,
            Some(1.0),
            "clamp_variable={var=x min=2}",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            None,
            "clamp_variable={var=x min=2}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x min=2 max=unknown}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x min=2 max=1}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1.0001),
            "clamp_variable={var=x min=2}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x min=2 max=1.0001}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x min=2 min=3}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=FROM.x min=2}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(1.0),
            "clamp_variable={var=x min={value=2}}",
            HaltReason::InvalidShape,
        ),
    ];
    for (scope, initial, input, expected) in cases {
        let mut f = facts(scope, initial);
        let source = parse(&format!("{input} set_variable={{late=1}}")).unwrap();
        let report = execute(&source, &mut f);
        assert_eq!(report.applied, 0, "{input}");
        assert_eq!(report.halt.unwrap().reason, expected, "{input}");
        assert_eq!(f.variables.get("x").copied(), initial, "{input}");
        assert!(!f.variables.contains_key("late"));
    }
}

#[test]
fn clear_variable_discards_local_fact_without_inventing_zero() {
    let mut f = facts(Scope::Country, Some(7.0));
    f.variables.insert("other".into(), 5.0);
    let source = parse("clear_variable=x clear_variable=x add_to_variable={x=2}").unwrap();
    let report = execute(&source, &mut f);
    assert_eq!(report.applied, 2);
    assert_eq!(
        report.halt.unwrap().reason,
        HaltReason::MissingVariableValue
    );
    assert!(!f.variables.contains_key("x"));
    assert_eq!(f.variables["other"], 5.0);
    let source = parse("set_variable={x=4} clear_variable=x set_variable={x=3}").unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.variables["x"], 3.0);
    for (scope, input, expected) in [
        (
            Scope::Unknown,
            "clear_variable=x",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            "clear_variable=ROOT.x",
            HaltReason::InvalidShape,
        ),
        (Scope::State, "clear_variable={x}", HaltReason::InvalidShape),
    ] {
        let mut f = facts(scope, Some(4.0));
        let source = parse(input).unwrap();
        assert_eq!(execute(&source, &mut f).halt.unwrap().reason, expected);
        assert_eq!(f.variables["x"], 4.0);
    }
}

#[test]
#[ignore = "requires HOI4_INSTALL, original data is read-only"]
fn clamp_and_clear_match_installed_script_fragments() {
    let root =
        std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").expect("set HOI4_INSTALL"));
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    assert!(docs.contains("## clamp_variable"));
    assert!(docs.contains("Max( Min( var, max ), min )"));
    assert!(docs.contains("## clear_variable"));
    let decisions = std::fs::read_to_string(root.join("common/decisions/AFG.txt")).unwrap();
    let lines: Vec<_> = decisions.lines().collect();
    let idx = lines
        .windows(5)
        .position(|w| {
            w[0].trim() == "clamp_variable = {"
                && w[1].trim() == "var = AFG_levy_cap"
                && w[2].trim() == "min = AFG_levy_cap_min"
                && w[3].trim() == "max = AFG_levy_cap_max"
                && w[4].trim() == "}"
        })
        .unwrap();
    let source = parse(&lines[idx..idx + 5].join("\n")).unwrap();
    let mut f = facts(Scope::Country, None);
    f.variables.extend([
        ("AFG_levy_cap".into(), 12.0),
        ("AFG_levy_cap_min".into(), 4.0),
        ("AFG_levy_cap_max".into(), 10.0),
    ]);
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.variables["AFG_levy_cap"], 10.0);
    let event = std::fs::read_to_string(root.join("events/AAT_Finland.txt")).unwrap();
    let clear = event
        .lines()
        .find(|line| line.trim() == "clear_variable = FIN_state_with_weapon_caches")
        .unwrap();
    let source = parse(clear.trim()).unwrap();
    f.variables
        .insert("FIN_state_with_weapon_caches".into(), 3.0);
    assert!(execute(&source, &mut f).complete());
    assert!(!f.variables.contains_key("FIN_state_with_weapon_caches"));
}

#[test]
fn known_local_variable_operands_support_exact_arithmetic_and_assignment() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = facts(scope, None);
        f.variables.insert("y".into(), 2.5);
        f.variables.insert("two".into(), 2.0);
        let source = parse("set_variable={var=x value=y} add_to_variable={x=y} subtract_from_variable={x=y} multiply_variable={x=two} divide_variable={x=y} multiply_variable={x=x}").unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.variables["x"], 4.0);
        assert_eq!(f.variables["y"], 2.5);
    }
}

#[test]
fn unknown_and_unsupported_rhs_leave_observations_unmodified() {
    for (rhs, value, expected) in [
        ("absent", None, HaltReason::MissingVariableValue),
        ("y", Some(0.0001), HaltReason::UnsupportedNumericValue),
        ("y", Some(0.0), HaltReason::UnsupportedNumericValue),
        ("y", Some(3.0), HaltReason::UnsupportedNumericValue),
        ("ROOT.y", None, HaltReason::UnsupportedNumericValue),
    ] {
        let mut f = facts(Scope::Country, Some(1.0));
        if let Some(value) = value {
            f.variables.insert("y".into(), value);
        }
        let before = f.variables.clone();
        let source = parse(&format!(
            "divide_variable={{x={rhs}}} set_variable={{late=1}}"
        ))
        .unwrap();
        let report = execute(&source, &mut f);
        assert_eq!(report.applied, 0, "{rhs}");
        assert_eq!(report.halt.unwrap().reason, expected);
        assert_eq!(f.variables, before, "{rhs}");
    }
}

#[test]
fn country_literal_ratio_setters_initialize_and_feed_later_conditions() {
    let mut f = facts(Scope::Country, None);
    let source = parse("set_stability=0.65 set_war_support=0.2 add_war_support=0.05 if={limit={has_stability>0.6 has_war_support<0.3} set_country_flag=observed}").unwrap();
    let report = execute(&source, &mut f);
    assert!(report.complete(), "{report:?}");
    assert_eq!(f.triggers.country.stability, Some(0.65));
    assert_eq!(f.triggers.country.war_support, Some(0.25));
    assert_eq!(f.triggers.country.flags["observed"], true);
}

#[test]
fn country_ratio_setters_reject_unknown_semantics_before_mutation() {
    for (scope, effect, expected) in [
        (
            Scope::State,
            "set_stability=0.6",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Unknown,
            "set_stability=0.6",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            "set_war_support=80",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_stability=-0.1",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_war_support=0.1234",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_stability={value=0.6}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            "set_war_support=variable",
            HaltReason::UnsupportedNumericValue,
        ),
    ] {
        let mut f = facts(scope, None);
        f.triggers.country.stability = Some(0.4);
        f.triggers.country.war_support = Some(0.5);
        let source = parse(effect).unwrap();
        let report = execute(&source, &mut f);
        assert_eq!(report.applied, 0);
        assert_eq!(report.halt.unwrap().reason, expected);
        assert_eq!(f.triggers.country.stability, Some(0.4));
        assert_eq!(f.triggers.country.war_support, Some(0.5));
    }
}

#[test]
#[ignore = "requires HOI4_INSTALL, original data is read-only"]
fn ratio_setters_and_local_operands_match_installed_fragments() {
    let root =
        std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").expect("set HOI4_INSTALL"));
    let history = std::fs::read_to_string(root.join("history/countries/BHU - Bhutan.txt")).unwrap();
    let mut f = facts(Scope::Country, None);
    for key in ["set_stability", "set_war_support"] {
        let line = history
            .lines()
            .find(|line| line.trim_start().starts_with(key))
            .unwrap();
        let source = parse(line.trim()).unwrap();
        assert!(execute(&source, &mut f).complete(), "{line}");
    }
    assert_eq!(f.triggers.country.stability, Some(0.8));
    assert_eq!(f.triggers.country.war_support, Some(0.1));
    let events = std::fs::read_to_string(root.join("events/AAT_Norway.txt")).unwrap();
    let fragment = events.lines().find(|line| line.trim() == "subtract_from_variable = { NOR_prep_fasc_cost_pp_remove = NOR_prep_fasc_cost_pp }").unwrap();
    f.variables
        .insert("NOR_prep_fasc_cost_pp_remove".into(), 4.5);
    f.variables.insert("NOR_prep_fasc_cost_pp".into(), 1.25);
    let source = parse(fragment.trim()).unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.variables["NOR_prep_fasc_cost_pp_remove"], 3.25);
}

#[test]
fn stock_state_category_setter_projects_observed_category_only() {
    let mut f = facts(Scope::State, None);
    f.triggers.state.id = Some(101);
    f.triggers.state.owner = Some("ITA".into());
    f.triggers.state.cores.insert("ITA".into(), true);
    let source = parse("set_state_category=pastoral if={limit={has_state_category=pastoral} set_state_category=rural}").unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.triggers.state.category.as_deref(), Some("rural"));
    assert_eq!(f.triggers.state.owner.as_deref(), Some("ITA"));
    assert_eq!(f.triggers.state.id, Some(101));
    assert_eq!(f.triggers.state.cores["ITA"], true);
    for (scope, line, expected) in [
        (
            Scope::Country,
            "set_state_category=city",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Unknown,
            "set_state_category=city",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::State,
            "set_state_category=modded_category",
            HaltReason::UnverifiedStateCategory,
        ),
        (
            Scope::State,
            "set_state_category=ROOT.category",
            HaltReason::InvalidShape,
        ),
        (
            Scope::State,
            "set_state_category={category=town}",
            HaltReason::InvalidShape,
        ),
    ] {
        f.triggers.scope = scope;
        let source = parse(line).unwrap();
        assert_eq!(execute(&source, &mut f).halt.unwrap().reason, expected);
        assert_eq!(f.triggers.state.category.as_deref(), Some("rural"));
    }
}

#[test]
fn rounding_uses_unambiguous_nearest_integer_and_defers_ties() {
    for scope in [Scope::Country, Scope::State] {
        for (before, after) in [
            (1.123, 1.0),
            (1.501, 2.0),
            (-1.499, -1.0),
            (-1.6, -2.0),
            (0.0, 0.0),
            (-0.499, 0.0),
        ] {
            let mut f = facts(scope, Some(before));
            let source = parse("round_variable=x").unwrap();
            assert!(execute(&source, &mut f).complete());
            assert_eq!(f.variables["x"], after);
        }
    }
    for (scope, before, text, expected) in [
        (
            Scope::Country,
            Some(1.5),
            "round_variable=x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(-1.5),
            "round_variable=x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::State,
            Some(999999.9),
            "round_variable=x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::State,
            Some(-999999.9),
            "round_variable=x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(0.1234),
            "round_variable=x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            None,
            "round_variable=x",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Unknown,
            Some(1.0),
            "round_variable=x",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            Some(1.0),
            "round_variable=ROOT.x",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = facts(scope, before);
        let source = parse(text).unwrap();
        assert_eq!(execute(&source, &mut f).halt.unwrap().reason, expected);
        assert_eq!(f.variables.get("x").copied(), before);
    }
}

#[test]
fn swap_ideas_requires_verified_known_membership_and_is_atomic() {
    let mut f = facts(Scope::Country, None);
    f.verified_ideas.extend(["old", "new"].map(str::to_owned));
    f.triggers
        .country
        .ideas
        .extend([("old".into(), true), ("new".into(), false)]);
    let source = parse("swap_ideas={remove_idea=old add_idea=new} if={limit={has_idea=new} set_country_flag=swapped}").unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.triggers.country.ideas["old"], false);
    assert_eq!(f.triggers.country.ideas["new"], true);
    assert_eq!(f.triggers.country.flags["swapped"], true);
    for (verified, old, new, text, expected) in [
        (
            false,
            Some(true),
            Some(false),
            "swap_ideas={remove_idea=old add_idea=new}",
            HaltReason::UnverifiedIdea,
        ),
        (
            true,
            None,
            Some(false),
            "swap_ideas={remove_idea=old add_idea=new}",
            HaltReason::MissingIdeaObservation,
        ),
        (
            true,
            Some(true),
            None,
            "swap_ideas={remove_idea=old add_idea=new}",
            HaltReason::MissingIdeaObservation,
        ),
        (
            true,
            Some(false),
            Some(false),
            "swap_ideas={remove_idea=old add_idea=new}",
            HaltReason::UnsupportedIdeaSwap,
        ),
        (
            true,
            Some(true),
            Some(true),
            "swap_ideas={remove_idea=old add_idea=new}",
            HaltReason::UnsupportedIdeaSwap,
        ),
        (
            true,
            Some(true),
            Some(false),
            "swap_ideas={remove_idea=old add_idea=new days=2}",
            HaltReason::InvalidShape,
        ),
        (
            true,
            Some(true),
            Some(false),
            "swap_ideas={remove_idea=old add_idea=old}",
            HaltReason::InvalidShape,
        ),
        (
            true,
            Some(true),
            Some(false),
            "swap_ideas={remove_idea=old remove_idea=old add_idea=new}",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = facts(Scope::Country, None);
        if verified {
            f.verified_ideas.extend(["old", "new"].map(str::to_owned));
        }
        if let Some(v) = old {
            f.triggers.country.ideas.insert("old".into(), v);
        }
        if let Some(v) = new {
            f.triggers.country.ideas.insert("new".into(), v);
        }
        let before = f.triggers.country.ideas.clone();
        let source = parse(text).unwrap();
        assert_eq!(
            execute(&source, &mut f).halt.unwrap().reason,
            expected,
            "{text}"
        );
        assert_eq!(f.triggers.country.ideas, before);
    }
}

#[test]
#[ignore = "requires HOI4_INSTALL, original data is read-only"]
fn installed_state_category_round_and_hooked_idea_swap_fragments() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").expect("HOI4_INSTALL"));
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    for needle in [
        "## set_state_category",
        "## round_variable",
        "## swap_ideas",
    ] {
        assert!(docs.contains(needle));
    }
    let categories = [
        "city",
        "enclave",
        "large_city",
        "large_island",
        "large_town",
        "megalopolis",
        "metropolis",
        "pastoral",
        "rural",
        "small_island",
        "tiny_island",
        "town",
        "wasteland",
    ];
    let mut f = facts(Scope::State, None);
    for category in categories {
        let content =
            std::fs::read_to_string(root.join(format!("common/state_category/{category}.txt")))
                .unwrap();
        assert!(content.contains(&format!("{category} = {{")));
        let source = parse(&format!("set_state_category={category}")).unwrap();
        assert!(execute(&source, &mut f).complete());
        assert_eq!(f.triggers.state.category.as_deref(), Some(category));
    }
    let ita = std::fs::read_to_string(root.join("common/decisions/ITA.txt")).unwrap();
    let line = ita
        .lines()
        .find(|line| line.trim() == "set_state_category = pastoral")
        .unwrap();
    let source = parse(line.trim()).unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.triggers.state.category.as_deref(), Some("pastoral"));
    let raj = std::fs::read_to_string(root.join("events/GOE_Raj.txt")).unwrap();
    let line = raj
        .lines()
        .find(|line| line.trim() == "round_variable = pressure_left")
        .unwrap();
    let source = parse(line.trim()).unwrap();
    let mut f = facts(Scope::Country, None);
    f.variables.insert("pressure_left".into(), 2.75);
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.variables["pressure_left"], 3.0);
    let den = std::fs::read_to_string(root.join("events/AAT_Denmark.txt")).unwrap();
    let lines: Vec<_> = den.lines().collect();
    let idx = lines
        .windows(4)
        .position(|w| {
            w[0].trim() == "swap_ideas = {"
                && w[1].trim() == "remove_idea = DEN_danish_produce_export_ns"
                && w[2].trim() == "add_idea = DEN_danish_produce_export_ns_improved"
                && w[3].trim() == "}"
        })
        .unwrap();
    let source = parse(&lines[idx..idx + 4].join("\n")).unwrap();
    let ideas = std::fs::read_to_string(root.join("common/ideas/denmark.txt")).unwrap();
    let idea_start = ideas.find("DEN_danish_produce_export_ns = {").unwrap();
    assert!(
        ideas[idea_start..]
            .split("DEN_danish_produce_export_ns_improved = {")
            .next()
            .unwrap()
            .contains("on_remove = {")
    );
    f.triggers.country.ideas.extend([
        ("DEN_danish_produce_export_ns".into(), true),
        ("DEN_danish_produce_export_ns_improved".into(), false),
    ]);
    let before = f.triggers.country.ideas.clone();
    assert_eq!(
        execute(&source, &mut f).halt.unwrap().reason,
        HaltReason::UnverifiedIdea
    );
    assert_eq!(f.triggers.country.ideas, before);
}

#[test]
fn observed_uppercase_branch_aliases_preserve_mixed_ladder_semantics() {
    let mut f = facts(Scope::Country, None);
    let source = parse("IF={limit={always=no} set_country_flag=wrong} else_if={limit={always=yes} if={limit={always=no} set_country_flag=wrong} ELSE={set_country_flag=ExactName}} ELSE={set_country_flag=wrong} if={limit={always=no}} ELSE_IF={limit={always=no}} else={set_country_flag=last}").unwrap();
    let report = execute(&source, &mut f);
    assert!(report.complete(), "{report:?}");
    assert_eq!((report.applied, report.selected_branches), (2, 3));
    assert_eq!(f.triggers.country.flags["ExactName"], true);
    assert_eq!(f.triggers.country.flags["last"], true);
    assert!(!f.triggers.country.flags.contains_key("exactname"));
    assert!(!f.triggers.country.flags.contains_key("wrong"));

    let mut f = facts(Scope::State, None);
    let source = parse("set_state_flag=ExactFlag IF={limit={has_state_flag=ExactFlag} set_state_flag=chosen} ELSE={set_state_flag=not_chosen}").unwrap();
    assert!(execute(&source, &mut f).complete());
    assert_eq!(f.state_flags["chosen"], true);
    assert!(!f.state_flags.contains_key("not_chosen"));
}

#[test]
fn uppercase_ladder_errors_and_unknown_conditions_do_not_choose_alternatives() {
    for (text, expected) in [
        (
            "IF={limit={has_country_flag=missing} set_country_flag=wrong} ELSE={set_country_flag=wrong}",
            HaltReason::UnknownCondition,
        ),
        (
            "IF={limit={always=yes} set_country_flag=wrong} ELSE={set_country_flag=wrong} else_if={limit={always=yes} set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "IF={LIMIT={always=yes} set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "ELSE_IF={limit={always=yes} set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "IF={limit={always=no} ELSE={set_country_flag=wrong}}",
            HaltReason::InvalidShape,
        ),
        (
            "IF={limit={always=yes} ELSE={set_country_flag=wrong}}",
            HaltReason::InvalidShape,
        ),
        (
            "IF={limit={always=no}} ELSE={LIMIT={always=yes} set_country_flag=wrong}",
            HaltReason::InvalidShape,
        ),
        (
            "If={limit={always=yes} set_country_flag=wrong}",
            HaltReason::UnsupportedEffect,
        ),
        ("SET_COUNTRY_FLAG=wrong", HaltReason::UnsupportedEffect),
    ] {
        let mut f = facts(Scope::Country, None);
        let source = parse(text).unwrap();
        let report = execute(&source, &mut f);
        assert_eq!(report.halt.unwrap().reason, expected, "{text}");
        assert_eq!(report.applied, 0);
        assert!(f.triggers.country.flags.is_empty(), "{text}");
    }
}

#[test]
fn uppercase_selected_prefix_and_continuation_paths_match_lowercase() {
    let mut f = facts(Scope::Country, None);
    let source = parse("IF={limit={always=yes} set_country_flag=first unsupported=yes set_country_flag=inner} ELSE={set_country_flag=wrong} set_country_flag=outer").unwrap();
    let report = execute(&source, &mut f);
    assert_eq!(report.applied, 1);
    assert_eq!(report.selected_branches, 1);
    let halt = report.halt.unwrap();
    assert_eq!(halt.reason, HaltReason::UnsupportedEffect);
    assert_eq!(halt.path, vec![0, 2]);
    assert_eq!(halt.pending.len(), 2);
    assert_eq!(halt.continuations, vec![&source[2..]]);
    assert_eq!(f.triggers.country.flags.len(), 1);
    assert_eq!(f.triggers.country.flags["first"], true);
}

#[test]
#[ignore = "requires HOI4_INSTALL, original data is read-only"]
fn original_aus_monthly_uppercase_if_preserves_known_false_and_unknown_gates() {
    use hoi4_data_engine::script::{Entry, Value};
    fn block<'a>(entries: &'a [Entry], name: &str) -> &'a [Entry] {
        entries
            .iter()
            .find_map(|entry| match entry {
                Entry::Assign {
                    key,
                    op,
                    value: Value::Block(body),
                } if key == name && op == "=" => Some(body.as_slice()),
                _ => None,
            })
            .unwrap()
    }
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").expect("HOI4_INSTALL"));
    let parsed = parse(
        &std::fs::read_to_string(root.join("common/on_actions/12_wuw_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let first = &block(
        block(block(&parsed, "on_actions"), "on_monthly_AUS"),
        "effect",
    )[0];
    assert!(matches!(first, Entry::Assign { key, .. } if key == "IF"));
    let mut f = facts(Scope::Country, None);
    f.triggers.country.tag = Some("AUS".into());
    f.triggers.dlc.insert("Gotterdammerung".into(), false);
    let report = execute(std::slice::from_ref(first), &mut f);
    assert!(report.complete(), "{report:?}");
    assert_eq!((report.applied, report.selected_branches), (0, 0));
    assert!(f.variables.is_empty());
    f.triggers.dlc.insert("Gotterdammerung".into(), true);
    let report = execute(std::slice::from_ref(first), &mut f);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnknownCondition);
    assert_eq!(report.applied, 0);
    assert!(f.variables.is_empty());
}
