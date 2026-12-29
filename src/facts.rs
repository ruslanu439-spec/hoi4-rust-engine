//! Bridge verified initial data to conservative trigger facts; absent dynamic data remains unknown.
use crate::{
    country::CountrySnapshot,
    history::StateSnapshot,
    triggers::{CountryFacts, Scope, StateFacts, TriggerFacts},
};
pub fn country_facts(tag: &str, country: &CountrySnapshot) -> TriggerFacts {
    let ratio = |k: &str| {
        country
            .explicit
            .get(k)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
    };
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some(tag.into()),
            government: country.politics.get("ruling_party").cloned(),
            stability: ratio("set_stability"),
            war_support: ratio("set_war_support"),
            flags: country
                .cleared_flags
                .iter()
                .map(|s| (s.clone(), false))
                .chain(country.flags.iter().map(|s| (s.clone(), true)))
                .collect(),
            ideas: country
                .removed_ideas
                .iter()
                .map(|s| (s.clone(), false))
                .chain(country.ideas.iter().map(|s| (s.clone(), true)))
                .collect(),
            technologies: country
                .technologies
                .iter()
                .filter(|(_, v)| matches!(v.as_str(), "1" | "yes"))
                .map(|(k, _)| (k.clone(), true))
                .collect(),
            // History declarations do not establish original identity,
            // completed focuses, control or war status. These fields require
            // explicit observations.
            ..Default::default()
        },
        ..Default::default()
    }
}
pub fn state_facts(state: &StateSnapshot) -> TriggerFacts {
    TriggerFacts {
        scope: Scope::State,
        state: StateFacts {
            id: (state.id > 0).then_some(state.id),
            owner: state.owner.clone(),
            category: state.category.clone(),
            cores: state
                .removed_cores
                .iter()
                .map(|s| (s.clone(), false))
                .chain(state.cores.iter().map(|s| (s.clone(), true)))
                .collect(),
            claims: state
                .removed_claims
                .iter()
                .map(|s| (s.clone(), false))
                .chain(state.claims.iter().map(|s| (s.clone(), true)))
                .collect(),
            // Dynamic modifier presence requires explicit runtime observations.
            ..Default::default()
        },
        ..Default::default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        country::read_country_snapshot,
        history::{Date, read_state_snapshot},
        script::parse,
        triggers::{Truth, evaluate},
    };
    #[test]
    fn explicit_country_facts_do_not_invent_negatives() {
        let c=read_country_snapshot("set_politics={ruling_party=fascism} set_stability=0.7 set_country_flag=present add_ideas=known set_technology={tech=1}",Date(1936,1,1)).unwrap();
        let f = country_facts("GER", &c);
        assert_eq!(f.country.original_tag, None);
        assert!(f.country.completed_focuses.is_empty());
        assert!(f.country.controlled_states.is_empty());
        assert_eq!(f.country.has_war, None);
        assert!(f.country.wars_with.is_empty());
        assert_eq!(evaluate(&parse("tag=GER has_government=fascism has_stability>0.5 has_country_flag=present has_idea=known has_tech=tech").unwrap(),&f),Truth::True);
        assert_eq!(
            evaluate(&parse("NOT={has_country_flag=missing}").unwrap(), &f),
            Truth::Unknown
        );
        assert_eq!(
            evaluate(&parse("has_dlc=\"No Step Back\"").unwrap(), &f),
            Truth::Unknown
        );
    }
    #[test]
    fn map_state_facts_are_only_declared() {
        let s = read_state_snapshot(
            "state={id=7 state_category=town history={owner=GER add_core_of=GER}}",
            Date(1936, 1, 1),
        )
        .unwrap();
        let f = state_facts(&s);
        assert_eq!(
            evaluate(
                &parse("is_owned_by=GER is_core_of=GER has_state_category=town").unwrap(),
                &f
            ),
            Truth::True
        );
        assert_eq!(
            evaluate(&parse("is_core_of=FRA").unwrap(), &f),
            Truth::Unknown
        );
    }
}
