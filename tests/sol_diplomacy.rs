#![allow(unused_imports)]
use hoi4_data_engine::diplomacy;
use hoi4_data_engine::history;
use hoi4_data_engine::script;

#[cfg(test)]
mod tests {
    use super::{diplomacy::*, history::Date};
    use std::{
        env, fs,
        path::{Path, PathBuf},
    };

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = env::temp_dir().join(format!(
                "diplomacy-fixture-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            for dir in [
                "history/countries",
                "common/factions/templates",
                "common/opinion_modifiers",
            ] {
                fs::create_dir_all(path.join(dir)).unwrap();
            }
            Self(path)
        }
        fn write(&self, path: &str, value: &str) {
            fs::write(self.0.join(path), value).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn separates_source_dates_scope_and_unresolved_conditions() {
        let f = Fixture::new();
        f.write(
            "common/factions/templates/t.txt",
            "faction_template_example = { name = Example }",
        );
        f.write(
            "common/opinion_modifiers/o.txt",
            "opinion_modifiers = { cordial = { value = 5 } }",
        );
        f.write("history/countries/DEF - Defender.txt", "");
        f.write("history/countries/AAA - Broken.txt", "broken = {");
        f.write(
            "history/countries/ABC - Initial.txt",
            r#"
          create_faction_from_template = faction_template_example
          add_to_faction = ABC
          set_autonomy = { target = DEF autonomous_state = autonomy_puppet }
          if = {
            limit = { has_dlc = Test }
            declare_war_on = { target = DEF type = annex_everything }
          }
          1939.1.1 = {
            DEF = { add_opinion_modifier = { target = ABC modifier = cordial } }
            diplomatic_relation = { country = DEF relation = non_aggression_pact active = no }
            add_to_faction = ROOT
          }
          1940.1.1 = { if = { add_to_war = { targeted_alliance = ABC enemy = DEF } } }
        "#,
        );
        let x = DiplomacyDataset::load(&f.0, Date(1936, 1, 1)).unwrap();
        assert_eq!(x.declarations.len(), 3);
        assert_eq!(x.unresolved.len(), 1);
        assert_eq!(x.unresolved[0].command, "declare_war_on");
        assert_eq!(
            x.unresolved[0].resolution,
            Resolution::ConditionalOrUnknownScope
        );
        assert_eq!(x.unresolved[0].origin.context, ["if"]);
        assert_eq!(x.faction_templates[0].id, "faction_template_example");
        assert_eq!(x.opinion_modifiers[0].id, "cordial");
        assert_eq!(x.unreadable_files.len(), 1);
        assert!(x.unreadable_files[0].path.ends_with("AAA - Broken.txt"));
        let x = DiplomacyDataset::load(&f.0, Date(1939, 1, 1)).unwrap();
        assert_eq!(x.declarations.len(), 5);
        assert_eq!(x.unresolved.len(), 2);
        let op = x
            .declarations
            .iter()
            .find(|d| d.command == "add_opinion_modifier")
            .unwrap();
        assert_eq!(op.origin.actor.as_deref(), Some("DEF"));
        assert_eq!(op.origin.history_country, "ABC");
        assert_eq!(op.origin.date, Some(Date(1939, 1, 1)));
        assert_eq!(op.target.as_deref(), Some("ABC"));
        let pact = x
            .declarations
            .iter()
            .find(|d| d.command == "diplomatic_relation")
            .unwrap();
        assert_eq!(pact.active, Some(false));
        assert_eq!(
            x.unresolved[1].resolution,
            Resolution::DynamicOrUnknownTarget
        );
    }

    #[test]
    fn only_proven_country_prefix_is_indexed_never_future_suffix_or_definitions() {
        let f = Fixture::new();
        let history_path = "history/countries/ABC - Initial.txt";
        let prefix = "give_guarantee=DEF\nif={declare_war_on={target=DEF type=annex_everything}}\n1935.1.1={add_to_faction=DEF}\n";
        f.write(history_path, prefix);
        f.write("history/countries/DEF - Defender.txt", "");
        f.write("history/countries/AAA - Broken.txt", "broken={");
        // A malformed future-looking block in non-history data is never
        // eligible for the country history recovery helper.
        f.write(
            "common/factions/templates/broken.txt",
            "template_ok={name=Example}\n1939.1.1={\n\tname=Second",
        );
        let date = Date(1936, 1, 1);
        let baseline = DiplomacyDataset::load(&f.0, date).unwrap();
        assert_eq!(baseline.country_files_parsed, 2);
        assert_eq!(baseline.declarations.len(), 2);
        assert_eq!(baseline.unresolved.len(), 1);
        assert!(baseline.faction_templates.is_empty());
        assert_eq!(baseline.unreadable_files.len(), 2);
        assert!(baseline.deferred_country_suffixes.is_empty());

        let incomplete = format!(
            "{prefix}1939.1.1 = {{\n\tadd_to_faction=ABC\n\tdeclare_war_on={{target=DEF type=annex_everything}}"
        );
        f.write(history_path, &incomplete);
        let partial = DiplomacyDataset::load(&f.0, date).unwrap();
        assert_eq!(partial.country_files_parsed, baseline.country_files_parsed);
        assert_eq!(partial.declarations, baseline.declarations);
        assert_eq!(partial.unresolved, baseline.unresolved);
        assert_eq!(partial.faction_templates, baseline.faction_templates);
        assert_eq!(partial.unreadable_files, baseline.unreadable_files);
        assert_eq!(partial.deferred_country_suffixes.len(), 1);
        let warning = &partial.deferred_country_suffixes[0];
        assert!(warning.path.ends_with("ABC - Initial.txt"));
        assert_eq!(warning.history_country, "ABC");
        assert_eq!(warning.suffix.date, Date(1939, 1, 1));
        assert_eq!(warning.suffix.line, 4);
        assert_eq!(warning.suffix.byte_offset, prefix.len());
        assert_eq!(warning.suffix.strict_error, "line 4: unterminated block");

        for target in [Date(1939, 1, 1), Date(1940, 1, 1)] {
            let later = DiplomacyDataset::load(&f.0, target).unwrap();
            assert_eq!(later.country_files_parsed, 1);
            assert!(later.declarations.is_empty());
            assert!(later.unresolved.is_empty());
            assert!(later.deferred_country_suffixes.is_empty());
            assert_eq!(later.unreadable_files.len(), 3);
            assert!(
                later
                    .unreadable_files
                    .iter()
                    .any(|e| e.path.ends_with("ABC - Initial.txt")
                        && e.error == "line 4: unterminated block")
            );
        }

        // An apparent later top-level command renders the missing brace
        // ambiguous and must not be accepted as future-only history.
        f.write(
            history_path,
            &format!("{prefix}1939.1.1 = {{\nadd_to_faction=ABC"),
        );
        let ambiguous = DiplomacyDataset::load(&f.0, date).unwrap();
        assert_eq!(ambiguous.country_files_parsed, 1);
        assert!(ambiguous.deferred_country_suffixes.is_empty());
        assert_eq!(ambiguous.unreadable_files.len(), 3);
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn original_regression() {
        let Some(path) = env::var_os("HOI4_DIR") else {
            return;
        };
        let root = Path::new(&path);
        let x = DiplomacyDataset::load(root, Date(1936, 1, 1)).unwrap();
        let y = DiplomacyDataset::load(root, Date(1939, 9, 1)).unwrap();
        assert_eq!(x.country_files_parsed, 364);
        assert_eq!((x.declarations.len(), x.unresolved.len()), (32, 109));
        assert!(x.unreadable_files.is_empty());
        assert_eq!(x.deferred_country_suffixes.len(), 1);
        let warning = &x.deferred_country_suffixes[0];
        assert!(warning.path.ends_with("NOR - Norway.txt"));
        assert_eq!(warning.history_country, "NOR");
        assert_eq!(warning.suffix.date, Date(1939, 1, 1));
        assert_eq!(warning.suffix.line, 422);
        assert_eq!(warning.suffix.byte_offset, 11872);
        assert_eq!(warning.suffix.strict_error, "line 422: unterminated block");
        assert!(
            !x.declarations
                .iter()
                .chain(&x.unresolved)
                .any(|d| d.origin.history_country == "NOR")
        );
        assert_eq!(y.country_files_parsed, 363);
        assert_eq!((y.declarations.len(), y.unresolved.len()), (56, 161));
        assert!(y.deferred_country_suffixes.is_empty());
        assert_eq!(y.unreadable_files.len(), 1);
        assert!(y.unreadable_files[0].path.ends_with("NOR - Norway.txt"));
        assert_eq!(y.unreadable_files[0].error, "line 422: unterminated block");
        assert!(
            x.faction_templates
                .iter()
                .any(|d| d.id == "faction_template_axis")
        );
        assert!(x.opinion_modifiers.iter().any(|d| d.id == "hostile_status"));
        assert!(
            x.declarations
                .iter()
                .any(|d| d.origin.actor.as_deref() == Some("GER")
                    && d.command == "create_faction_from_template"
                    && d.parameter.as_deref() == Some("faction_template_axis"))
        );
        assert!(
            x.declarations
                .iter()
                .any(|d| d.origin.actor.as_deref() == Some("GER")
                    && d.command == "add_to_faction"
                    && d.target.as_deref() == Some("GER"))
        );
        assert!(
            y.declarations.len() + y.unresolved.len() > x.declarations.len() + x.unresolved.len()
        );
        assert!(x.unresolved.iter().any(|d| d.command == "declare_war_on"
            && d.origin.actor.as_deref() == Some("ITA")
            && d.target.as_deref() == Some("ETH")
            && d.resolution == Resolution::ConditionalOrUnknownScope));
        for (date, ds) in [("1936-01-01", &x), ("1939-09-01", &y)] {
            eprintln!(
                "{date}: {} histories, {} templates, {} opinion definitions, {} explicit, {} unresolved, {} unreadable, {} deferred country suffixes",
                ds.country_files_parsed,
                ds.faction_templates.len(),
                ds.opinion_modifiers.len(),
                ds.declarations.len(),
                ds.unresolved.len(),
                ds.unreadable_files.len(),
                ds.deferred_country_suffixes.len()
            );
            for warning in &ds.deferred_country_suffixes {
                eprintln!("  {warning:?}");
            }
            for error in &ds.unreadable_files {
                eprintln!("  {error:?}");
            }
        }
    }

    fn relation_world(tags: &[&str]) -> hoi4_data_engine::runtime::RuntimeWorld {
        let mut world = hoi4_data_engine::runtime::RuntimeWorld::default();
        for tag in tags {
            world.insert_country(tag, &hoi4_data_engine::country::CountrySnapshot::default());
        }
        world
    }

    #[test]
    fn selected_relation_observations_are_directional_and_require_reciprocal_pact() {
        use hoi4_data_engine::{
            script::parse,
            triggers::{Truth, evaluate},
        };
        let f = Fixture::new();
        f.write("history/countries/ABC - Actor.txt", "give_guarantee=DEF\ngive_military_access=DEF\ndiplomatic_relation={country=GHI relation=guarantee active=no}\ndiplomatic_relation={country=GHI relation=non_aggression_pact active=yes}");
        f.write(
            "history/countries/DEF - Target.txt",
            "diplomatic_relation={country=GHI relation=military_access active=no}",
        );
        f.write(
            "history/countries/GHI - Third.txt",
            "diplomatic_relation={country=ABC relation=non_aggression_pact active=yes}",
        );
        let data = DiplomacyDataset::load(&f.0, Date(1936, 1, 1)).unwrap();
        let mut world = relation_world(&["ABC", "DEF", "GHI"]);
        let selected: Vec<_> = data.declarations.iter().map(|d| d.origin.clone()).collect();
        assert!(
            data.project_selected_relation_observations(&mut world, &selected[..4])
                .is_err()
        );
        assert!(
            world.countries["ABC"]
                .triggers
                .country
                .guarantees
                .is_empty()
        );
        assert!(
            world.countries["DEF"]
                .triggers
                .country
                .military_access_to
                .is_empty()
        );
        let receipts = data
            .project_selected_relation_observations(&mut world, &selected)
            .unwrap();
        assert_eq!(receipts.len(), 6);
        for (tag, condition, expected) in [
            ("ABC", "has_guaranteed=DEF", Truth::True),
            ("DEF", "has_guaranteed=ABC", Truth::Unknown),
            ("DEF", "has_military_access_to=ABC", Truth::True),
            ("ABC", "has_military_access_to=DEF", Truth::Unknown),
            ("ABC", "has_guaranteed=GHI", Truth::False),
            ("GHI", "has_military_access_to=DEF", Truth::False),
            ("ABC", "has_non_aggression_pact_with=GHI", Truth::True),
            ("GHI", "has_non_aggression_pact_with=ABC", Truth::True),
            ("ABC", "has_war_with=DEF", Truth::Unknown),
        ] {
            assert_eq!(
                evaluate(&parse(condition).unwrap(), &world.countries[tag].triggers),
                expected,
                "{tag}: {condition}"
            );
        }
        assert!(
            data.project_selected_relation_observations(&mut world, &selected)
                .is_ok()
        );
    }

    #[test]
    fn selected_observation_rejects_conflicts_unresolved_and_mutated_provenance_atomically() {
        let f = Fixture::new();
        f.write("history/countries/ABC - Actor.txt", "give_guarantee=DEF\ngive_military_access=DEF\ndiplomatic_relation={country=DEF relation=guarantee active=no}\nif={give_guarantee=DEF}\nadd_to_faction=DEF\ngive_guarantee=ABC");
        f.write("history/countries/DEF - Target.txt", "");
        let mut data = DiplomacyDataset::load(&f.0, Date(1936, 1, 1)).unwrap();
        let good = data.declarations[0].origin.clone();
        let access = data.declarations[1].origin.clone();
        let cancel = data.declarations[2].origin.clone();
        let faction = data.declarations[3].origin.clone();
        let same = data.declarations[4].origin.clone();
        let conditional = data.unresolved[0].origin.clone();
        let mut world = relation_world(&["ABC", "DEF"]);
        for selected in [
            vec![good.clone(), cancel.clone()],
            vec![good.clone(), conditional],
            vec![good.clone(), good.clone()],
            vec![good.clone(), faction],
            vec![good.clone(), same],
        ] {
            assert!(
                data.project_selected_relation_observations(&mut world, &selected)
                    .is_err()
            );
            assert!(
                world.countries["ABC"]
                    .triggers
                    .country
                    .guarantees
                    .is_empty()
            );
        }
        let mut fake = good.clone();
        fake.actor = Some("DEF".into());
        assert!(
            data.project_selected_relation_observations(&mut world, &[fake])
                .is_err()
        );
        world
            .countries
            .get_mut("DEF")
            .unwrap()
            .triggers
            .country
            .military_access_to
            .insert("ABC".into(), false);
        assert!(
            data.project_selected_relation_observations(
                &mut world,
                &[good.clone(), access.clone()]
            )
            .is_err()
        );
        assert!(
            world.countries["ABC"]
                .triggers
                .country
                .guarantees
                .is_empty()
        );
        world
            .countries
            .get_mut("DEF")
            .unwrap()
            .triggers
            .country
            .military_access_to
            .clear();
        world.countries.get_mut("DEF").unwrap().triggers.country.tag = Some("GHI".into());
        assert!(
            data.project_selected_relation_observations(&mut world, &[good.clone()])
                .is_err()
        );
        world.countries.get_mut("DEF").unwrap().triggers.country.tag = Some("DEF".into());
        data.declarations[0].target = Some("ABC".into());
        data.declarations[0].raw = hoi4_data_engine::script::Value::Atom("ABC".into());
        assert!(
            data.project_selected_relation_observations(&mut world, &[access, good])
                .is_err()
        );
        assert!(
            world.countries["ABC"]
                .triggers
                .country
                .guarantees
                .is_empty()
        );
        assert!(
            world.countries["DEF"]
                .triggers
                .country
                .military_access_to
                .is_empty()
        );
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn original_iraq_grants_britain_access_only_when_caller_selects_declaration() {
        let root = PathBuf::from(env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let data = DiplomacyDataset::load(&root, Date(1936, 1, 1)).unwrap();
        let matching: Vec<_> = data
            .declarations
            .iter()
            .filter(|d| {
                d.origin.path.ends_with("ENG - Britain.txt")
                    && d.origin.actor.as_deref() == Some("IRQ")
                    && d.command == "give_military_access"
                    && d.target.as_deref() == Some("ENG")
            })
            .collect();
        assert_eq!(matching.len(), 1);
        let mut world =
            hoi4_data_engine::runtime::RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
        assert!(
            !world.countries["ENG"]
                .triggers
                .country
                .military_access_to
                .contains_key("IRQ")
        );
        let receipts = data
            .project_selected_relation_observations(&mut world, &[matching[0].origin.clone()])
            .unwrap();
        assert_eq!(receipts.len(), 1);
        assert_eq!(
            world.countries["ENG"]
                .triggers
                .country
                .military_access_to
                .get("IRQ"),
            Some(&true)
        );
        assert!(
            !world.countries["IRQ"]
                .triggers
                .country
                .military_access_to
                .contains_key("ENG")
        );
    }
}
