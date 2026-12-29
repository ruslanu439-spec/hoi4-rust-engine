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
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn original_regression() {
        let Some(path) = env::var_os("HOI4_DIR") else {
            return;
        };
        let root = Path::new(&path);
        let x = DiplomacyDataset::load(root, Date(1936, 1, 1)).unwrap();
        let y = DiplomacyDataset::load(root, Date(1939, 9, 1)).unwrap();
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
                "{date}: {} histories, {} templates, {} opinion definitions, {} explicit, {} unresolved, {} unreadable",
                ds.country_files_parsed,
                ds.faction_templates.len(),
                ds.opinion_modifiers.len(),
                ds.declarations.len(),
                ds.unresolved.len(),
                ds.unreadable_files.len()
            );
            for error in &ds.unreadable_files {
                eprintln!("  {error:?}");
            }
        }
    }
}
