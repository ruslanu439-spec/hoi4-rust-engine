//! Original documented command names and scopes. Registry presence does not imply implementation.
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CommandRegistry {
    pub commands: BTreeMap<String, BTreeSet<String>>,
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
pub fn parse_registry(markdown: &str, kind: &str) -> CommandRegistry {
    let mut result = CommandRegistry::default();
    let mut scope = None::<String>;
    let prefix = format!("{kind} for scope ");
    for line in markdown.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(head) = line.strip_prefix("## ") {
            if let Some(s) = head.strip_prefix(&prefix) {
                scope = Some(s.trim().to_owned());
                continue;
            }
            scope = None;
            if identifier(head) {
                result.commands.entry(head.to_owned()).or_default();
            }
            continue;
        }
        if let Some(s) = &scope {
            if let Some(link) = line.strip_prefix("* [") {
                if let Some((name, _)) = link.split_once("](") {
                    if identifier(name) {
                        result
                            .commands
                            .entry(name.to_owned())
                            .or_default()
                            .insert(s.clone());
                    }
                }
            }
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_memberships_from_documentation() {
        let doc = "# Effects\n## Table of Content\n## Effects for scope COUNTRY\n* [set_stability](#set_stability)\n* [add_ideas](#add_ideas)\n## Effects for scope STATE\n* [add_ideas](#add_ideas)\n## set_stability\n### Example\n## add_ideas\n";
        let r = parse_registry(doc, "Effects");
        assert_eq!(r.commands.len(), 2);
        assert_eq!(
            r.commands["add_ideas"],
            BTreeSet::from(["COUNTRY".into(), "STATE".into()])
        );
        assert!(!r.commands.contains_key("Table of Content"));
    }
}
