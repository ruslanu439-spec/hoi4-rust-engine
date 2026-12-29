#![allow(unused_imports)]
#![allow(dead_code)]
use hoi4_data_engine::production;
use hoi4_data_engine::script;
use hoi4_data_engine::tech_rules;
use hoi4_data_engine::triggers;

#[cfg(test)]
mod tests {
    use super::*;
    use production::{Catalog, Kind};
    use std::path::Path;
    use tech_rules::TechnologyCatalog;
    use triggers::{Scope, TriggerFacts, Truth::*};

    fn setup() -> TechnologyCatalog {
        let catalog = Catalog::from_text(
            Kind::Technology,
            "fixture.txt",
            r#"
          technologies = {
            a = { path = { leads_to_tech = new research_cost_coeff = 0.8 ignore_for_layout = yes } }
            b = { path = { leads_to_tech = new research_cost_coeff = 1 } }
            req1 = {}
            req2 = {}
            alt = { XOR = { new } }
            new = {
                start_year = 1941 research_cost = 2.5
                categories = { industry cat_production } tags = { demo }
                dependencies = { req1 = 1 req2 = 1 }
                xor = { alt }
                allow = { has_tech = req2 }
                allow_branch = { has_dlc = "Example" }
            }
          }
        "#,
        );
        TechnologyCatalog::from_catalog(&catalog)
    }

    fn set(f: &mut TriggerFacts, values: &[(&str, bool)]) {
        for (id, value) in values {
            f.country.technologies.insert((*id).to_owned(), *value);
        }
    }

    #[test]
    fn technology_metadata_is_literal_and_source_backed() {
        let c = setup();
        assert_eq!(c.len(), 6);
        let tech = c.find("new").unwrap();
        assert_eq!(tech.start_year, Some(1941));
        assert_eq!(tech.research_cost, Some(2.5));
        assert_eq!(tech.categories, ["industry", "cat_production"]);
        assert_eq!(tech.tags, ["demo"]);
        assert_eq!(tech.mutually_exclusive, ["alt"]);
        assert_eq!(tech.dependencies[0].target, "req1");
        assert_eq!(tech.dependencies[0].coefficient, 1.0);
        let a = c.find("a").unwrap();
        assert_eq!(a.source, "fixture.txt");
        assert_eq!(a.outgoing_paths[0].research_cost_coeff, Some(0.8));
        assert_eq!(a.outgoing_paths[0].ignore_for_layout, Some(true));
    }

    #[test]
    fn technology_paths_or_dependencies_and_exclusions_negate() {
        let c = setup();
        let mut f = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (
                q.incoming_path,
                q.dependencies,
                q.exclusive,
                q.prerequisites
            ),
            (Unknown, Unknown, Unknown, Unknown)
        );
        set(
            &mut f,
            &[
                ("a", false),
                ("b", false),
                ("req1", true),
                ("req2", true),
                ("alt", false),
            ],
        );
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (
                q.incoming_path,
                q.dependencies,
                q.exclusive,
                q.prerequisites
            ),
            (False, True, True, False)
        );
        set(&mut f, &[("a", true), ("req2", false)]);
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (q.incoming_path, q.dependencies, q.prerequisites),
            (True, False, False)
        );
        set(&mut f, &[("req2", true), ("alt", true)]);
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (q.dependencies, q.exclusive, q.prerequisites),
            (True, False, False)
        );
        set(&mut f, &[("alt", false)]);
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (q.prerequisites, q.researched, q.allow, q.allow_branch),
            (True, Unknown, True, Unknown)
        );
        set(&mut f, &[("new", false)]);
        f.dlc.insert("Example".to_owned(), false);
        let q = c.query("new", &f).unwrap();
        assert_eq!(
            (q.prerequisites, q.researched, q.allow, q.allow_branch),
            (True, False, True, False)
        );
        f.dlc.insert("Example".to_owned(), true);
        assert_eq!(c.query("new", &f).unwrap().allow_branch, True);
    }

    #[test]
    fn technology_ambiguous_source_and_unknown_level_are_not_guesses() {
        let c = TechnologyCatalog::from_catalog(&Catalog::from_text(
            Kind::Technology,
            "fixture.txt",
            "technologies={ source={path={leads_to_tech=target}} source={} target={} uncertain={dependencies={target=2}} }",
        ));
        assert!(c.find("source").is_none());
        let mut f = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        assert!(c.query("source", &f).unwrap_err().contains("ambiguous"));
        assert!(c.query("no_such_tech", &f).unwrap_err().contains("unknown"));
        set(&mut f, &[("source", false), ("target", true)]);
        assert_eq!(c.query("target", &f).unwrap().incoming_path, Unknown);
        set(&mut f, &[("source", true)]);
        assert_eq!(c.query("target", &f).unwrap().incoming_path, Unknown);
        assert_eq!(c.query("uncertain", &f).unwrap().dependencies, Unknown);
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn technology_real_vanilla_regression() {
        let root =
            std::env::var("HOI4_DIR").expect("launch with HOI4_DIR set to the installed original");
        let catalog = Catalog::load(Path::new(&root)).unwrap();
        assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
        let all = TechnologyCatalog::from_catalog(&catalog);
        assert_eq!(all.len(), 553);
        assert!(all.diagnostics.is_empty(), "{:?}", all.diagnostics);
        assert_eq!(
            all.iter().map(|t| t.targetless_paths.len()).sum::<usize>(),
            8
        );

        assert_eq!(
            all.iter().map(|t| t.outgoing_paths.len()).sum::<usize>(),
            382
        );
        assert_eq!(all.iter().map(|t| t.dependencies.len()).sum::<usize>(), 5);
        assert_eq!(
            all.iter()
                .map(|t| t.mutually_exclusive.len())
                .sum::<usize>(),
            6
        );
        assert_eq!(all.iter().map(|t| t.allow_blocks.len()).sum::<usize>(), 133);
        assert_eq!(
            all.iter()
                .map(|t| t.allow_branch_blocks.len())
                .sum::<usize>(),
            47
        );
        let basic = all.find("basic_machine_tools").unwrap();
        assert_eq!(
            (basic.start_year, basic.research_cost),
            (Some(1936), Some(1.5))
        );
        assert_eq!(basic.categories, ["industry", "cat_production"]);
        assert!(basic.outgoing_paths.iter().any(|e| e.target == "improved_machine_tools" && e.research_cost_coeff == Some(1.0)));
        let mut f = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        let q = all.query("improved_machine_tools", &f).unwrap();
        assert_eq!(q.inbound, [("basic_machine_tools".to_owned(), Unknown)]);
        assert_eq!(q.prerequisites, Unknown);
        set(&mut f, &[("basic_machine_tools", false)]);
        assert_eq!(
            all.query("improved_machine_tools", &f)
                .unwrap()
                .prerequisites,
            False
        );
        set(
            &mut f,
            &[
                ("basic_machine_tools", true),
                ("motorised_infantry", true),
                ("radio", false),
                ("dispersed_industry", true),
            ],
        );
        assert_eq!(
            all.query("improved_machine_tools", &f)
                .unwrap()
                .prerequisites,
            True
        );
        assert_eq!(
            all.query("tech_signal_company", &f).unwrap().dependencies,
            False
        );
        set(&mut f, &[("radio", true)]);
        assert_eq!(
            all.query("tech_signal_company", &f).unwrap().dependencies,
            True
        );
        assert_eq!(
            all.query("concentrated_industry", &f).unwrap().exclusive,
            False
        );
        assert_eq!(all.query("scout_plane1", &f).unwrap().allow_branch, Unknown);
        f.dlc.insert("La Resistance".to_owned(), false);
        assert_eq!(all.query("scout_plane1", &f).unwrap().allow_branch, False);
        f.dlc.insert("La Resistance".to_owned(), true);
        assert_eq!(all.query("scout_plane1", &f).unwrap().allow_branch, True);
        set(
            &mut f,
            &[
                ("CAS3", false),
                ("fighter3", false),
                ("naval_bomber3", false),
            ],
        );
        let q = all.query("jet_fighter1", &f).unwrap();
        assert_eq!(
            q.inbound,
            [
                ("CAS3".to_owned(), False),
                ("fighter3".to_owned(), False),
                ("naval_bomber3".to_owned(), False)
            ]
        );
        assert_eq!(q.incoming_path, False);
        set(&mut f, &[("CAS3", true)]);
        let q = all.query("jet_fighter1", &f).unwrap();
        assert_eq!(q.incoming_path, True);
        // A satisfied path is not a verdict on the special-project gate or overall eligibility.
        assert_eq!(q.allow, Unknown);
    }

    #[test]
    fn country_root_is_explicit_and_unknown_scopes_stay_unknown() {
        let c = TechnologyCatalog::from_catalog(&Catalog::from_text(
            Kind::Technology,
            "fixture.txt",
            "technologies={ a={allow={ROOT={has_tech=x unexplained_check=yes}}}
              b={allow={OR={ROOT={has_tech=y} always=no}}}
              n={allow={NOT={ROOT={has_tech=y}}}}
              bad={allow={FROM={ROOT={has_tech=y}}}}
              c={allow={ROOT={has_tech=x}} allow_branch={ROOT={has_tech=y}}}
              d={dependencies={x=1}} }",
        ));
        let mut local = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        let mut root = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        set(&mut local, &[("x", true), ("y", false)]);
        set(&mut root, &[("x", false), ("y", true)]);
        assert_eq!(c.query("a", &local).unwrap().allow, Unknown);
        assert_eq!(c.query_with_root("a", &local, &root).unwrap().allow, False);
        assert_eq!(c.query_with_root("b", &local, &root).unwrap().allow, True);
        assert_eq!(c.query_with_root("n", &local, &root).unwrap().allow, False);
        assert_eq!(
            c.query_with_root("bad", &local, &root).unwrap().allow,
            Unknown
        );
        let q = c.query_with_root("c", &local, &root).unwrap();
        assert_eq!((q.allow, q.allow_branch), (False, True));
        set(&mut root, &[("x", true)]);
        assert_eq!(
            c.query_with_root("a", &local, &root).unwrap().allow,
            Unknown
        );
        root.scope = Scope::State;
        assert_eq!(
            c.query_with_root("b", &local, &root).unwrap().allow,
            Unknown
        );
        local.scope = Scope::State;
        assert_eq!(c.query("d", &local).unwrap().dependencies, Unknown);
    }

    #[test]
    #[ignore = "requires original HOI4 installation; set HOI4_DIR"]
    fn installed_artillery_root_gate_requires_explicit_country_observations() {
        let root_path = std::env::var("HOI4_DIR").expect("set HOI4_DIR");
        let catalog = Catalog::load(Path::new(&root_path)).unwrap();
        let tech = TechnologyCatalog::from_catalog(&catalog);
        let id = "sp_artillery_rocket_assisted_projectiles_tech";
        let mut local = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        let mut root = TriggerFacts {
            scope: Scope::Country,
            ..Default::default()
        };
        set(&mut local, &[("experimental_rockets", true)]);
        set(&mut root, &[("experimental_rockets", false)]);
        // The real gate includes an unsupported special-project check. A false explicit
        // ROOT technology predicate nevertheless defeats its implicit conjunction.
        assert_eq!(tech.query(id, &local).unwrap().allow, Unknown);
        assert_eq!(
            tech.query_with_root(id, &local, &root).unwrap().allow,
            False
        );
        set(&mut root, &[("experimental_rockets", true)]);
        assert_eq!(
            tech.query_with_root(id, &local, &root).unwrap().allow,
            Unknown
        );
    }
}
