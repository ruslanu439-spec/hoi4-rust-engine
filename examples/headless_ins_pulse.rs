use hoi4_data_engine::{
    effects::{ExplicitIntegerVariableDraw, RuntimeFacts},
    on_actions::{Period, PulseCatalog, PulseScope},
    triggers::Scope,
};
use std::path::PathBuf;
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_ins_pulse -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let source = PathBuf::from(path).join("common/on_actions/16_taog_on_actions.txt");
    let mut pulses = PulseCatalog::default();
    pulses
        .add_text(
            &source,
            &std::fs::read_to_string(&source).expect("original selected source"),
        )
        .expect("parse");
    let matches: Vec<_> = pulses
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("INS"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(matches.len(), 1);
    let id = matches[0];
    let mut observed = RuntimeFacts::default();
    observed.triggers.scope = Scope::Country;
    observed.triggers.country.tag = Some("INS".into());
    observed
        .triggers
        .country
        .completed_focuses
        .insert("INS_the_three_year_plan".into(), true);
    observed
        .triggers
        .country
        .flags
        .insert("INS_three_year_plan_capped".into(), false);
    let variable = "INS_the_three_year_plan_modifier_production_speed_buildings_factor";
    observed.variables.insert(variable.into(), 0.25);
    let draw = ExplicitIntegerVariableDraw {
        block: 0,
        entry: 0,
        variable: "INS_random_seed".into(),
        min: 1,
        max: 100,
        value: 42,
    };
    let scope = PulseScope::Country("INS".into());
    assert!(pulses.preview(id, &scope, &observed).is_err());
    let result = pulses
        .preview_with_explicit_integer_draws(id, &scope, &observed, &[draw])
        .expect("exact caller draw");
    assert_eq!(result.applied, 2);
    assert_eq!(result.projected.variables["INS_random_seed"], 42.);
    assert_eq!(result.projected.variables[variable], 0.26);
    assert_eq!(observed.variables[variable], 0.25);
    println!(
        "Actual selected on_monthly_INS source, synthetic explicit observations and integer draw42."
    );
    println!(
        "Projected primitive effects: {}; seed=42, variable0.25→0.26. Input remains unchanged.",
        result.applied
    );
    println!(
        "No RNG, original dispatch, production-rate calculation or original campaign is inferred."
    );
}
