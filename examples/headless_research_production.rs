use hoi4_data_engine::{
    production::{Catalog, LineCredit, ProductionBook, ProductionKey, ResearchLineCost},
    tech_rules::{ResearchCompletionConfirmation, TechnologyCatalog},
    triggers::{CountryFacts, Scope, TriggerFacts},
};
use std::{collections::BTreeMap, path::PathBuf};
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!(
            "Usage: cargo run --release --example headless_research_production -- <installation>"
        );
        std::process::exit(2);
    };
    if args.next().is_some() {
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let catalog = Catalog::load(&root).expect("original declarations");
    let tech = TechnologyCatalog::from_catalog(&catalog);
    let mut facts = TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("ARG".into()),
            technologies: BTreeMap::from([
                ("infantry_weapons".into(), true),
                ("infantry_weapons1".into(), false),
            ]),
            ..Default::default()
        },
        ..Default::default()
    };
    let exact = ProductionKey {
        country: "ARG".into(),
        equipment: "infantry_equipment_1".into(),
    };
    let other = ProductionKey {
        country: "ARG".into(),
        equipment: "infantry_equipment_0".into(),
    };
    let mut book = ProductionBook::new(0);
    // Explicit, synthetic caller research facts and credit input; not the
    // actual starting research, tech unlock, or equipment stock of ARG.
    assert!(
        book.add_line_from_researched_declaration(
            "line",
            exact.clone(),
            &catalog,
            "infantry_weapons1",
            &facts,
            ResearchLineCost::CatalogRaw
        )
        .is_err()
    );
    tech.complete_observed_research(
        "ARG",
        "infantry_weapons1",
        &mut facts,
        ResearchCompletionConfirmation {
            time_completed: true,
            slot_confirmed: true,
            tree_selection_confirmed: true,
            bind_root_to_selected_country: false,
        },
    )
    .expect("caller-confirmed research");
    assert!(
        book.add_line_from_researched_declaration(
            "wrong",
            other.clone(),
            &catalog,
            "infantry_weapons1",
            &facts,
            ResearchLineCost::CatalogRaw
        )
        .is_err()
    );
    book.add_line_from_researched_declaration(
        "line",
        exact.clone(),
        &catalog,
        "infantry_weapons1",
        &facts,
        ResearchLineCost::CatalogRaw,
    )
    .expect("verified exact direct declaration");
    let e = book
        .line_research_declaration("line")
        .expect("registration provenance");
    assert_eq!(e.equipment, "infantry_equipment_1");
    assert_eq!(book.line("line").unwrap().unit_cost_milli(), 500);
    println!(
        "Explicit caller research confirmation: {}, exact original declared item {}, archetype {}, raw cost=500 thousandths.",
        e.technology, e.equipment, e.archetype
    );
    assert_eq!(book.stock_count(&exact), None);
    book.observe_initial_stock(exact.clone(), 0)
        .expect("synthetic count");
    book.observe_initial_stock(other.clone(), 4)
        .expect("synthetic unrelated variant count");
    book.apply_slice(
        1,
        &[LineCredit {
            line: "line",
            credit_milli: 1250,
        }],
    )
    .expect("explicit synthetic credit");
    assert_eq!(book.stock_count(&exact), Some(2));
    assert_eq!(book.stock_count(&other), Some(4));
    assert_eq!(book.line("line").unwrap().residual_milli(), 250);
    println!(
        "Hour1: synthetic credit1250 yields 2 exact _1 units, remainder250; unrelated _0 stock stays4."
    );
    println!(
        "No automatic research duration, game unlock/buildability, production rate, or campaign equivalence inferred."
    );
}
