use hoi4_data_engine::events::{Catalog, EventKind, FileKind};
use std::path::PathBuf;

const PATH: &str = "common/on_actions/caller_fixture.txt";
const SOURCE: &str = r#"
on_actions = {
    on_test = {
        effect = {
            if = {
                limit = { always = yes }
                AAA = { country_event = { id = sample.1 hours = 3 } }
            }
            country_event = { id = sample.2 days = 1 }
        }
    }
}
"#;

#[test]
fn selects_only_exact_caller_observed_ast_entry_and_keeps_provenance() {
    let mut catalog = Catalog::default();
    assert!(catalog.add_text(
        "events/sample.txt".into(),
        FileKind::Events,
        "add_namespace=sample country_event={id=sample.1 is_triggered_only=yes}"
    ));
    let n = catalog.event_calls.len();
    let index = catalog
        .select_on_action_call_text(
            PATH.into(),
            SOURCE,
            &[0, 0, 0, 0, 1, 0],
            EventKind::Country,
            "sample.1",
        )
        .unwrap();
    assert_eq!(index, n);
    assert_eq!(catalog.event_calls.len(), n + 1);
    assert_eq!(catalog.files.len(), 2);
    assert_eq!(catalog.attempted_event_files, 1);
    let call = &catalog.event_calls[index];
    assert_eq!(call.source.entry_path, [0, 0, 0, 0, 1, 0]);
    assert_eq!(catalog.files[call.source.file].path, PathBuf::from(PATH));
    assert_eq!(call.target.as_deref(), Some("sample.1"));
    assert_eq!(call.delay.base_hours, Some(3));
    assert!(catalog.entry(&call.source).is_some());
    // The exact same witness is idempotent, and the second call is not scanned.
    assert_eq!(
        catalog
            .select_on_action_call_text(
                PATH.into(),
                SOURCE,
                &[0, 0, 0, 0, 1, 0],
                EventKind::Country,
                "sample.1"
            )
            .unwrap(),
        index
    );
    assert_eq!(catalog.event_calls.len(), n + 1);
    let second = catalog
        .select_on_action_call_text(
            PATH.into(),
            SOURCE,
            &[0, 0, 0, 1],
            EventKind::Country,
            "sample.2",
        )
        .unwrap();
    assert_eq!(catalog.event_calls[second].delay.base_hours, Some(24));
    assert_eq!(catalog.files.len(), 2);
}

#[test]
fn rejects_unsafe_or_mismatched_selection_without_mutation() {
    let mut catalog = Catalog::default();
    for (path, source, selected, kind, target) in [
        (
            "../caller_fixture.txt",
            SOURCE,
            vec![0, 0, 0, 0, 1, 0],
            EventKind::Country,
            "sample.1",
        ),
        (
            PATH,
            SOURCE,
            vec![0, 0, 0, 0, 1, 0],
            EventKind::State,
            "sample.1",
        ),
        (
            PATH,
            SOURCE,
            vec![0, 0, 0, 0, 1, 0],
            EventKind::Country,
            "sample.2",
        ),
        (PATH, SOURCE, vec![0, 9], EventKind::Country, "sample.1"),
        (
            PATH,
            "on_actions={on_test={effect={effect_tooltip={country_event={id=sample.1}}}}}",
            vec![0, 0, 0, 0, 0],
            EventKind::Country,
            "sample.1",
        ),
        (
            PATH,
            "on_actions={on_test={effect={if={limit={country_event={id=sample.1}}}}}}",
            vec![0, 0, 0, 0, 0, 0],
            EventKind::Country,
            "sample.1",
        ),
        (
            PATH,
            "on_actions={on_test={effect={country_event={id=sample.1 hours=var:delay}}}}",
            vec![0, 0, 0, 0],
            EventKind::Country,
            "sample.1",
        ),
        (
            PATH,
            "on_actions={on_test={effect={country_event={id=sample.1 id=sample.2}}}}",
            vec![0, 0, 0, 0],
            EventKind::Country,
            "sample.1",
        ),
    ] {
        assert!(
            catalog
                .select_on_action_call_text(path.into(), source, &selected, kind, target)
                .is_err()
        );
        assert!(catalog.files.is_empty());
        assert!(catalog.event_calls.is_empty());
    }
    catalog
        .select_on_action_call_text(
            PATH.into(),
            SOURCE,
            &[0, 0, 0, 0, 1, 0],
            EventKind::Country,
            "sample.1",
        )
        .unwrap();
    let stale = SOURCE.replace("hours = 3", "hours = 4");
    assert!(
        catalog
            .select_on_action_call_text(
                PATH.into(),
                &stale,
                &[0, 0, 0, 0, 1, 0],
                EventKind::Country,
                "sample.1"
            )
            .is_err()
    );
    assert_eq!(catalog.event_calls.len(), 1);
    assert_eq!(catalog.event_calls[0].delay.base_hours, Some(3));
}
