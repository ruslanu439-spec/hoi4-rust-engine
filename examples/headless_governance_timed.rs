use hoi4_data_engine::{
    effects::RuntimeFacts,
    events::Catalog,
    on_actions::{
        GovernanceScenarioRunner, GovernanceStep, PulseCatalog, PulseScope, ScenarioStep,
    },
    production::Catalog as TechSource,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    tech_rules::{ResearchCompletionConfirmation, TechnologyCatalog},
    triggers::{Scope, Truth},
};
use std::path::PathBuf;

fn local(tag: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f.country_political_power = Some(50.);
    f
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!(
            "Usage: cargo run --release --example headless_governance_timed -- <installation>"
        );
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("Expected exactly one original installation path.");
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let focus_catalog = Catalog::load(&root).expect("original event/focus catalog");
    let tech_catalog =
        TechnologyCatalog::from_catalog(&TechSource::load(&root).expect("original technologies"));
    let mut world = RuntimeWorld::default();
    let mut spa = local("SPA");
    for (id, done) in [
        ("SPA_sin_paquito", false),
        ("SPA_secure_the_northern_garrisons", true),
        ("SPA_con_paquito", false),
    ] {
        spa.triggers
            .country
            .completed_focuses
            .insert(id.into(), done);
    }
    let mut hun = local("HUN");
    for (id, done) in [
        ("HUN_balanced_budget", false),
        ("HUN_economic_intervention", false),
    ] {
        hun.triggers
            .country
            .completed_focuses
            .insert(id.into(), done);
    }
    hun.triggers
        .country
        .technologies
        .insert("construction1".into(), true);
    hun.triggers
        .country
        .technologies
        .insert("construction2".into(), false);
    world.countries.insert("SPA".into(), spa);
    world.countries.insert("HUN".into(), hun);
    world.global_flags.insert("SPR_sin_paquito".into(), false);

    // This consumer is entirely synthetic. It checks deliberately shared
    // scenario facts; it is not an original hook and establishes no causality.
    let mut pulses = PulseCatalog::default();
    pulses.add_text("synthetic_governance_pulse.txt",
        "on_actions={on_daily_HUN={effect={if={limit={has_completed_focus=HUN_balanced_budget has_tech=construction2 has_global_flag=SPR_sin_paquito} set_country_flag=observed_governance}}}}"
    ).expect("synthetic local consumer");
    let steps = vec![
        GovernanceStep::Focus {
            at: GameHour(12),
            country: "SPA".into(),
            id: "SPA_sin_paquito".into(),
            caller_confirmed: Truth::True,
        },
        GovernanceStep::Focus {
            at: GameHour(24),
            country: "HUN".into(),
            id: "HUN_balanced_budget".into(),
            caller_confirmed: Truth::True,
        },
        GovernanceStep::Research {
            at: GameHour(24),
            country: "HUN".into(),
            id: "construction2".into(),
            confirmation: ResearchCompletionConfirmation {
                time_completed: true,
                slot_confirmed: true,
                tree_selection_confirmed: true,
                bind_root_to_selected_country: false,
            },
        },
        GovernanceStep::Scenario(ScenarioStep::Pulse {
            at: GameHour(24),
            declaration: 0,
            scope: PulseScope::Country("HUN".into()),
        }),
    ];
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut runner = GovernanceScenarioRunner::new(
        world,
        &pulses,
        &focus_catalog,
        &tech_catalog,
        steps,
        Some(calendar),
    )
    .expect("explicit scenario plan");
    println!(
        "Actual original focus/research rules, all facts and times deliberately synthetic. One synthetic consuming pulse."
    );
    let first = runner
        .advance_budgeted(2)
        .expect("first two caller completions");
    assert_eq!(first.receipts.len(), 2);
    println!(
        "First batch: 2 original selected focus completions, clock {:?}",
        runner.now()
    );
    let last = runner.advance_budgeted(2).expect("research and consumer");
    assert!(last.complete);
    assert_eq!(
        runner.world().countries["SPA"].country_political_power,
        Some(110.)
    );
    assert_eq!(
        runner.world().countries["HUN"].country_political_power,
        Some(170.)
    );
    assert_eq!(
        runner.world().global_flags.get("SPR_sin_paquito"),
        Some(&true)
    );
    assert_eq!(
        runner.world().countries["HUN"]
            .triggers
            .country
            .technologies
            .get("construction2"),
        Some(&true)
    );
    assert_eq!(
        runner.world().countries["HUN"]
            .triggers
            .country
            .flags
            .get("observed_governance"),
        Some(&true)
    );
    assert_eq!(runner.now(), GameHour(24));
    println!(
        "Final hour24: SPA PP=110, shared flag=true; HUN PP=170, research=true, synthetic consumer flag=true."
    );
    println!(
        "No automatic timing, research rate, original pulse linkage, game setting, or campaign equivalence inferred."
    );
}
