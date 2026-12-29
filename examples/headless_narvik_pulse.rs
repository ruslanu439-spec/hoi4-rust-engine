//! Explicit original-hook sequence over a synthetic state observation, not gameplay.
use hoi4_data_engine::{
    effects::RuntimeFacts,
    on_actions::{
        Period, PulseCatalog, PulseRunError, PulseRunner, PulseScope, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::Scope,
};
use std::path::PathBuf;

fn state(id: u32) -> RuntimeFacts {
    let mut facts = RuntimeFacts::default();
    facts.triggers.scope = Scope::State;
    facts.triggers.state.id = Some(id);
    facts
}

fn main() -> Result<(), String> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("provide installation directory")?,
    );
    let path = root.join("common/on_actions/00_on_actions.txt");
    let mut catalog = PulseCatalog::default();
    catalog
        .add_text(
            &path,
            &std::fs::read_to_string(&path).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("index: {e:?}"))?;
    let selected: Vec<_> = catalog
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row.hook.period == Period::Monthly
                && row.hook.tag.as_deref() == Some("GER")
                && row.verified_shape()
        })
        .map(|(index, _)| index)
        .collect();
    let [id] = selected.as_slice() else {
        return Err("expected one verified monthly GER declaration".into());
    };
    let mut world = RuntimeWorld::default();
    let mut ger = RuntimeFacts::default();
    ger.triggers.scope = Scope::Country;
    ger.triggers.country.tag = Some("GER".into());
    ger.triggers.country.controlled_states.insert(144, true);
    ger.triggers.country.dynamic_modifiers.extend([
        ("GER_mefo_bills_modifier".into(), false),
        ("GER_economy_of_conquest_modifier".into(), false),
    ]);
    ger.variables.insert("GER_narvik_civs".into(), 0.0);
    ger.variables.insert("GER_narvik_shipments".into(), 2.0);
    world.countries.insert("GER".into(), ger);
    let mut control = state(144);
    control
        .triggers
        .state
        .fully_controlled_by
        .insert("GER".into(), true);
    world.states.insert(144, control);
    let mut mines = state(666);
    mines
        .triggers
        .state
        .dynamic_modifiers
        .insert("SWE_blown_up_mines".into(), false);
    world.states.insert(666, mines);
    // Four independent explicit caller times; no original dispatch rule is inferred.
    let times = [0, 744, 1440, 2184];
    let rows = times
        .iter()
        .map(|&hour| Selection {
            declaration: *id,
            scope: PulseScope::Country("GER".into()),
            schedule: Schedule::Once(GameHour(hour)),
        })
        .collect();
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian)
        .map_err(|e| format!("calendar: {e:?}"))?;
    let mut runner = PulseRunner::new_with_calendar(world, &catalog, rows, calendar)
        .map_err(|e| format!("plan: {e:?}"))?
        .with_literal_scope_blocks();
    println!(
        "Synthetic independent full-control and modifier observations; original selected rule only."
    );
    let Err(PulseRunError::Halted { failure, receipts }) =
        runner.advance_budgeted(GameHour(times[3]), 16)
    else {
        return Err("expected unsupported fourth occurrence".into());
    };
    assert_eq!(receipts.len(), 3);
    for (receipt, hour) in receipts.iter().zip(times) {
        assert_eq!((receipt.occurrence.due.0, receipt.applied), (hour, 1));
        println!("Hour {hour}: one committed primitive");
    }
    let facts = &runner.world().countries["GER"];
    assert_eq!(facts.variables["GER_narvik_shipments"], 5.0);
    assert_eq!(facts.variables["GER_narvik_civs"], 0.0);
    assert_eq!(failure.occurrence.due.0, times[3]);
    println!(
        "Hour {}: halted ({:?}); counter remains 5, previous three commits retained.",
        failure.occurrence.due.0, failure.issue
    );
    Ok(())
}
