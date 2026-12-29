use hoi4_data_engine::{
    ai_index::{AiGateFacts, AiIndex, AiKind},
    ai_runtime::{AiCallerSettings, DeclaredCandidate, query_selected_ai},
    diplomacy::{DiplomacyDataset, Resolution},
    effects::RuntimeFacts,
    events::Catalog as EventCatalog,
    focus_rules::project_confirmed_focus_completion,
    history::Date,
    production::Catalog as ProductionCatalog,
    runtime::RuntimeWorld,
    tech_rules::{ResearchCompletionConfirmation, TechnologyCatalog},
    triggers::{Scope, Truth},
};
use std::path::{Path, PathBuf};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_governance -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("Expected exactly one original installation path.");
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let date = Date(1936, 1, 1);
    println!(
        "Read-only original declarations; all completion, reward-input and AI-setting observations below are explicitly synthetic."
    );

    // A selected caller-confirmed focus followed by a selected research
    // declaration on the same intentionally synthetic country facts.
    let events = EventCatalog::load(&root).expect("event/focus catalog");
    let mut hun = RuntimeFacts::default();
    hun.triggers.scope = Scope::Country;
    hun.triggers.country.tag = Some("HUN".into());
    hun.country_political_power = Some(50.);
    hun.triggers
        .country
        .completed_focuses
        .insert("HUN_balanced_budget".into(), false);
    hun.triggers
        .country
        .completed_focuses
        .insert("HUN_economic_intervention".into(), false);
    let focus =
        project_confirmed_focus_completion(&events, "HUN_balanced_budget", Truth::True, &mut hun)
            .expect("explicit normal completion");
    assert_eq!(focus.applied, 1);
    assert_eq!(hun.country_political_power, Some(170.));
    assert_eq!(
        hun.triggers
            .country
            .completed_focuses
            .get("HUN_balanced_budget"),
        Some(&true)
    );
    println!(
        "HUN selected focus: {} primitive effect, PP 50 -> {:?}, completion true.",
        focus.applied, hun.country_political_power
    );

    let products = ProductionCatalog::load(&root).expect("production/technology catalog");
    let technologies = TechnologyCatalog::from_catalog(&products);
    hun.triggers
        .country
        .technologies
        .insert("construction1".into(), true);
    hun.triggers
        .country
        .technologies
        .insert("construction2".into(), false);
    let research = technologies
        .complete_observed_research(
            "HUN",
            "construction2",
            &mut hun.triggers,
            ResearchCompletionConfirmation {
                time_completed: true,
                slot_confirmed: true,
                tree_selection_confirmed: true,
                bind_root_to_selected_country: false,
            },
        )
        .expect("caller-confirmed research");
    assert!(research.researched);
    assert_eq!(
        hun.triggers.country.technologies.get("construction2"),
        Some(&true)
    );
    println!(
        "HUN selected research: {} now explicitly true; no unlock or timing formula inferred.",
        research.technology
    );

    // From the original date-specific history index select exactly one
    // declaration. It does not import unselected diplomatic effects.
    let diplomacy = DiplomacyDataset::load(&root, date).expect("diplomacy catalog");
    let chosen: Vec<_> = diplomacy
        .declarations
        .iter()
        .filter(|d| {
            d.resolution == Resolution::Explicit
                && d.origin.path.ends_with("ENG - Britain.txt")
                && d.origin.actor.as_deref() == Some("IRQ")
                && d.command == "give_military_access"
                && d.target.as_deref() == Some("ENG")
        })
        .collect();
    assert_eq!(chosen.len(), 1);
    let mut world = RuntimeWorld::load(&root, date).expect("country roster");
    let receipts = diplomacy
        .project_selected_relation_observations(&mut world, &[chosen[0].origin.clone()])
        .expect("exact selected declaration");
    assert_eq!(receipts.len(), 1);
    assert_eq!(
        world.countries["ENG"]
            .triggers
            .country
            .military_access_to
            .get("IRQ"),
        Some(&true)
    );
    assert_eq!(
        world.countries["IRQ"]
            .triggers
            .country
            .military_access_to
            .get("ENG"),
        None
    );
    println!(
        "Selected declaration: ENG access to IRQ true; reverse unknown. Not inferred access or a trade simulation."
    );

    // Explicit hypothetical AI observations, never read from game settings.
    let index = AiIndex::load_original(&root);
    for tag in ["GER", "ENG"] {
        world
            .countries
            .get_mut(tag)
            .expect("country")
            .triggers
            .country
            .original_tag = Some(tag.into());
    }
    let mut settings = AiCallerSettings {
        historical_focus: Some(true),
        ..Default::default()
    };
    settings
        .game_rules
        .insert("GER_ai_behavior".into(), "DEFAULT".into());
    let ger = AiGateFacts::from_world_country(&world, "GER", &settings).expect("explicit facts");
    let plan = query_selected_ai(
        &index,
        AiKind::Plan,
        "German_historical",
        Path::new("common/ai_strategy_plans/GER_historical_strategy_plan.txt"),
        &ger,
        None,
    )
    .expect("selected German plan");
    assert_eq!(plan.candidate, DeclaredCandidate::Unresolved);
    println!(
        "German_historical written gates {:?}; candidate {:?} (no auto AI selection).",
        plan.gates, plan.candidate
    );

    let eng = AiGateFacts::from_world_country(&world, "ENG", &AiCallerSettings::default())
        .expect("explicit facts");
    let strategy = query_selected_ai(
        &index,
        AiKind::Strategy,
        "ENG_unit_production",
        Path::new("common/ai_strategy/ENG.txt"),
        &eng,
        None,
    )
    .expect("selected English strategy");
    assert_eq!(strategy.candidate, DeclaredCandidate::PassWrittenChecks);
    println!(
        "ENG_unit_production written gate status {:?}; no automated production choice.",
        strategy.candidate
    );

    let chi: Vec<_> = index
        .find(AiKind::Plan, "CHI_alternate_plan_1")
        .filter(|d| {
            d.source == Path::new("common/ai_strategy_plans/CHI_alternate_strategy_plan.txt")
        })
        .collect();
    assert_eq!(chi.len(), 1);
    let terms = chi[0]
        .literal_weight_terms()
        .expect("exact literal term extraction");
    let factors: Vec<_> = terms.factors.iter().map(|t| t.literal).collect();
    assert_eq!(factors, vec!["1", "2.0"]);
    assert_eq!(terms.project_factor_product(), Some(2.));
    println!(
        "CHI plan literal terms {factors:?}; explicit arithmetic projection {:?}, not verified original scored weight.",
        terms.project_factor_product()
    );
    println!(
        "Independent caller-selected bounded projections, not a playable campaign, AI simulation, or actual game tick."
    );
}
