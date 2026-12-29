//! Index original character declarations, preserving original nested data and not executing conditionals.
use crate::script::{Entry, Value, parse};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
#[derive(Debug, PartialEq, Eq)]
pub struct CharacterDefinition {
    pub token: String,
    pub name_key: Option<String>,
    pub roles: BTreeMap<String, usize>,
    pub portraits: BTreeSet<String>,
    pub body: Vec<Entry>,
}
fn portrait_refs(entries: &[Entry], refs: &mut BTreeSet<String>) {
    for e in entries {
        if let Entry::Assign { key, op, value } = e {
            if op != "=" {
                continue;
            }
            match value {
                Value::Atom(a) if matches!(key.as_str(), "large" | "small") => {
                    refs.insert(a.clone());
                }
                Value::Block(b)
                    if !matches!(
                        key.to_ascii_lowercase().as_str(),
                        "if" | "else_if" | "else" | "limit"
                    ) =>
                {
                    portrait_refs(b, refs)
                }
                _ => {}
            }
        }
    }
}
fn is_role(key: &str) -> bool {
    matches!(
        key,
        "country_leader"
            | "advisor"
            | "corps_commander"
            | "navy_leader"
            | "field_marshal"
            | "operative"
            | "scientist"
            | "unit_leader"
            | "air_chief"
    )
}
fn definition(token: String, body: Vec<Entry>) -> CharacterDefinition {
    let mut name_key = None;
    let mut roles = BTreeMap::new();
    let mut portraits = BTreeSet::new();
    for e in &body {
        if let Entry::Assign { key, op, value } = e {
            if op != "=" {
                continue;
            }
            match (key.as_str(), value) {
                ("name", Value::Atom(a)) => name_key = Some(a.clone()),
                ("portraits", Value::Block(b)) => portrait_refs(b, &mut portraits),
                (role, Value::Block(_)) if is_role(role) => {
                    *roles.entry(role.into()).or_default() += 1;
                }
                _ => {}
            }
        }
    }
    CharacterDefinition {
        token,
        name_key,
        roles,
        portraits,
        body,
    }
}
pub fn parse_character_file(text: &str) -> Result<Vec<CharacterDefinition>, String> {
    let tree = parse(text)?;
    let mut result = Vec::new();
    let mut seen_container = false;
    for e in tree {
        if let Entry::Assign {
            key,
            op,
            value: Value::Block(b),
        } = e
        {
            if key != "characters" || op != "=" {
                continue;
            }
            seen_container = true;
            for entry in b {
                if let Entry::Assign {
                    key,
                    op,
                    value: Value::Block(body),
                } = entry
                {
                    if op == "="
                        && !matches!(
                            key.to_ascii_lowercase().as_str(),
                            "if" | "else_if" | "else" | "limit"
                        )
                    {
                        result.push(definition(key, body));
                    }
                }
            }
        }
    }
    if !seen_container {
        return Err("missing characters block".into());
    }
    Ok(result)
}
#[derive(Debug, Default)]
pub struct CharacterDataset {
    pub files: usize,
    pub definitions: BTreeMap<String, Vec<CharacterDefinition>>,
    pub issues: Vec<String>,
}
impl CharacterDataset {
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut r = Self::default();
        let dir = root.join("common/characters");
        let mut files = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
                files.push(p)
            }
        }
        files.sort();
        for file in files {
            r.files += 1;
            match fs::read(&file)
                .map_err(|e| e.to_string())
                .and_then(|b| parse_character_file(&String::from_utf8_lossy(&b)))
            {
                Ok(defs) => {
                    for d in defs {
                        r.definitions.entry(d.token.clone()).or_default().push(d);
                    }
                }
                Err(e) => r.issues.push(format!(
                    "{}: {e}",
                    file.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        Ok(r)
    }
    pub fn declaration_count(&self) -> usize {
        self.definitions.values().map(Vec::len).sum()
    }
    pub fn repeated_tokens(&self) -> usize {
        self.definitions.values().filter(|v| v.len() > 1).count()
    }
    pub fn query(&self, token: &str) -> Option<&[CharacterDefinition]> {
        self.definitions.get(token).map(Vec::as_slice)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_roles_and_original_portrait_references() {
        let c=parse_character_file("characters={TAG_general={name=TAG_name portraits={army={large=GFX_portrait small=GFX_small}} corps_commander={skill=3 traits={trait_x}} advisor={slot=army_chief} advisor={slot=high_command} if={limit={x=yes} navy_leader={skill=4}}}}").unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].token, "TAG_general");
        assert_eq!(c[0].name_key.as_deref(), Some("TAG_name"));
        assert_eq!(c[0].roles["advisor"], 2);
        assert_eq!(c[0].roles["corps_commander"], 1);
        assert!(!c[0].roles.contains_key("navy_leader"));
        assert!(c[0].portraits.contains("GFX_portrait"));
        assert!(c[0].portraits.contains("GFX_small"));
    }
    #[test]
    fn preserves_duplicate_tokens_for_diagnostics() {
        let c = parse_character_file("characters={A={name=a} A={name=b}}").unwrap();
        assert_eq!(c.len(), 2);
    }
}
