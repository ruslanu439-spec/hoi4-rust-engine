//! Read-only inventory of original modifier metadata and declarations, not an engine evaluator.
//! Literal decimals are left as text; availability, variables, ordering and stacking are unresolved.
use crate::script::{self, Entry, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Number { display_decimals: u8 },
    Boolean,
}

/// One section of the shipped documentation. Template sections may share headings.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DocumentedModifier {
    pub name_or_template: String,
    pub heading_line: usize,
    pub format: Option<ValueKind>,
    pub description: Option<String>,
    pub categories: BTreeSet<String>,
    pub modified_types: Vec<String>,
    pub unrecognized_lines: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ModifierMetadata {
    pub sections: Vec<DocumentedModifier>,
    pub scope_memberships: BTreeMap<String, BTreeSet<String>>,
    pub scope_names: BTreeSet<String>,
    names: BTreeMap<String, Vec<usize>>,
}

impl ModifierMetadata {
    pub fn concrete_name_count(&self) -> usize {
        self.names.len()
    }
    pub fn documented_names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }
    pub fn is_documented(&self, name: &str) -> bool {
        self.names.contains_key(name) || self.scope_memberships.contains_key(name)
    }
    pub fn get(&self, name: &str) -> impl Iterator<Item = &DocumentedModifier> {
        self.names
            .get(name)
            .into_iter()
            .flatten()
            .map(|&i| &self.sections[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceKind {
    ScriptedDefinition,
    Static,
    Dynamic,
    Occupation,
    Idea,
    CountryLeaderTrait,
    ScientistTrait,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    pub kind: SourceKind,
    pub file: PathBuf,
    pub id: String,
    pub ancestors: Vec<String>,
    /// Original zero-based AST position from file root, not a byte offset or a line number.
    pub entry_path: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ModifierAssignment {
    pub key: String,
    /// Exact parsed decimal atom for `=` only; otherwise inspect `assignment_entry`.
    pub number: Option<String>,
    /// Index path within the source's preserved `fields` AST.
    pub entry_path: Vec<usize>,
}

#[derive(Debug)]
pub struct ModifierSource {
    pub location: SourceLocation,
    /// Complete original entries inside the source, including conditions and metadata.
    /// The common script parser omits comments and lexical quoting information.
    pub fields: Vec<Entry>,
    pub assignments: Vec<ModifierAssignment>,
}

impl ModifierSource {
    pub fn assignment_entry(&self, assignment: &ModifierAssignment) -> Option<&Entry> {
        let mut entries = &self.fields;
        let (last, ancestors) = assignment.entry_path.split_last()?;
        for &idx in ancestors {
            match entries.get(idx)? {
                Entry::Assign {
                    value: Value::Block(children),
                    ..
                } => entries = children,
                _ => return None,
            }
        }
        entries.get(*last)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Diagnostic {
    MetadataConflict {
        name: String,
        first_line: usize,
        repeated_line: usize,
    },
    DuplicateSource {
        first: SourceLocation,
        repeated: SourceLocation,
    },
    DuplicateAssignment {
        source: SourceLocation,
        key: String,
        first: Vec<usize>,
        repeated: Vec<usize>,
    },
    LossyUtf8 {
        file: PathBuf,
    },
    RecoveredIdeaWrapper {
        file: PathBuf,
        original_error: String,
    },
    FileError {
        file: PathBuf,
        error: String,
    },
}

#[derive(Debug)]
pub struct ModifierIndex {
    pub metadata: ModifierMetadata,
    pub sources: Vec<ModifierSource>,
    pub diagnostics: Vec<Diagnostic>,
    pub files_parsed: usize,
    source_ids: BTreeMap<(SourceKind, String), Vec<usize>>,
    source_keys: BTreeMap<String, Vec<(usize, usize)>>,
}

fn identifier(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn comma_items(s: &str) -> impl Iterator<Item = &str> {
    s.split(',').map(str::trim).filter(|s| !s.is_empty())
}

/// Recognize a single template parameter exactly, and only expand values supplied by the docs.
fn concrete_names(section: &DocumentedModifier) -> Vec<String> {
    let name = &section.name_or_template;
    if identifier(name) {
        return vec![name.clone()];
    }
    let Some((before, rest)) = name.split_once('<') else {
        return Vec::new();
    };
    let Some((param, after)) = rest.split_once('>') else {
        return Vec::new();
    };
    if !identifier(param)
        || ![before, after]
            .iter()
            .all(|part| part.is_empty() || identifier(part))
    {
        return Vec::new();
    }
    section
        .modified_types
        .iter()
        .filter(|s| identifier(s))
        .map(|s| format!("{before}{s}{after}"))
        .collect()
}

impl ModifierIndex {
    pub fn new(markdown: &str) -> Self {
        let mut metadata = ModifierMetadata::default();
        let mut scope = None;
        let mut current = None::<usize>;
        for (i, line) in markdown.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if let Some(head) = line.strip_prefix("## ").map(str::trim) {
                scope = None;
                current = None;
                if let Some(name) = head.strip_prefix("Modifiers for scope ") {
                    metadata.scope_names.insert(name.to_owned());
                    scope = Some(name);
                } else if identifier(head) || head.starts_with("<span id=\"") {
                    let name = head
                        .split_once("</span>")
                        .map_or(head, |(_, remainder)| remainder);
                    current = Some(metadata.sections.len());
                    metadata.sections.push(DocumentedModifier {
                        name_or_template: name.to_owned(),
                        heading_line: i + 1,
                        ..Default::default()
                    });
                }
            } else if let Some(scope) = scope {
                if let Some((name, _)) = line.strip_prefix("* [").and_then(|s| s.split_once("](")) {
                    if identifier(name) {
                        metadata
                            .scope_memberships
                            .entry(name.to_owned())
                            .or_default()
                            .insert(scope.to_owned());
                    }
                }
            } else if let Some(pos) = current {
                let m = &mut metadata.sections[pos];
                if let Some(s) = line.strip_prefix("* **Categories**:") {
                    m.categories.extend(comma_items(s).map(str::to_owned));
                } else if let Some(s) = line.strip_prefix("* **Description**:") {
                    m.description = Some(s.trim().to_owned());
                } else if let Some(s) = line.strip_prefix("* **Modified types**:") {
                    m.modified_types.extend(comma_items(s).map(str::to_owned));
                } else if line == "* Boolean" {
                    m.format = Some(ValueKind::Boolean);
                } else if let Some(d) = line
                    .strip_prefix("* Number with ")
                    .and_then(|s| s.strip_suffix(" decimal places"))
                    .and_then(|s| s.parse().ok())
                {
                    m.format = Some(ValueKind::Number {
                        display_decimals: d,
                    });
                } else if !line.is_empty() {
                    m.unrecognized_lines.push(line.to_owned());
                }
            }
        }
        let mut diagnostics = Vec::new();
        for (i, section) in metadata.sections.iter().enumerate() {
            for name in concrete_names(section) {
                let rows = metadata.names.entry(name.clone()).or_default();
                if let Some(&j) = rows.first() {
                    let prior = &metadata.sections[j];
                    if prior.format != section.format || prior.categories != section.categories {
                        diagnostics.push(Diagnostic::MetadataConflict {
                            name,
                            first_line: prior.heading_line,
                            repeated_line: section.heading_line,
                        });
                    }
                }
                if rows.last() != Some(&i) {
                    rows.push(i);
                }
            }
        }
        Self {
            metadata,
            sources: Vec::new(),
            diagnostics,
            files_parsed: 0,
            source_ids: BTreeMap::new(),
            source_keys: BTreeMap::new(),
        }
    }

    pub fn metadata_for(&self, name: &str) -> impl Iterator<Item = &DocumentedModifier> {
        self.metadata.get(name)
    }

    pub fn sources_named(
        &self,
        kind: SourceKind,
        id: &str,
    ) -> impl Iterator<Item = &ModifierSource> {
        self.source_ids
            .get(&(kind, id.to_owned()))
            .into_iter()
            .flatten()
            .map(|&i| &self.sources[i])
    }

    pub fn assignments_for(
        &self,
        key: &str,
    ) -> impl Iterator<Item = (&ModifierSource, &ModifierAssignment)> {
        self.source_keys
            .get(key)
            .into_iter()
            .flatten()
            .map(|&(i, j)| {
                let source = &self.sources[i];
                (source, &source.assignments[j])
            })
    }

    /// Look up the custom token, not a built-in evaluation or an assertion about scope validity.
    pub fn custom_definitions_for(&self, key: &str) -> impl Iterator<Item = &ModifierSource> {
        let id = ["modifier@", "leader_modifier@", "unit_modifier@"]
            .iter()
            .find_map(|prefix| key.strip_prefix(prefix))
            .unwrap_or(key);
        self.sources_named(SourceKind::ScriptedDefinition, id)
    }

    pub fn index_text(&mut self, kind: SourceKind, path: &Path, text: &str) -> Result<(), String> {
        let parsed = script::parse(text)?;
        self.files_parsed += 1;
        self.add_level(kind, path, &[], &[], parsed);
        Ok(())
    }

    fn add_level(
        &mut self,
        kind: SourceKind,
        path: &Path,
        ancestors: &[String],
        ancestry: &[usize],
        entries: Vec<Entry>,
    ) {
        for (i, entry) in entries.into_iter().enumerate() {
            let Entry::Assign {
                key,
                op,
                value: Value::Block(fields),
            } = entry
            else {
                continue;
            };
            if op != "=" {
                continue;
            }
            let mut entry_path = ancestry.to_vec();
            entry_path.push(i);
            let descend = match (kind, ancestors.len()) {
                (SourceKind::Idea, 0) => {
                    if key == "ideas" {
                        true
                    } else {
                        continue;
                    }
                }
                (SourceKind::Idea, 1) => true,
                (SourceKind::CountryLeaderTrait, 0) => {
                    if key == "leader_traits" {
                        true
                    } else {
                        continue;
                    }
                }
                _ => false,
            };
            if descend {
                let mut next = ancestors.to_vec();
                next.push(key);
                self.add_level(kind, path, &next, &entry_path, fields);
                continue;
            }
            let location = SourceLocation {
                kind,
                file: path.to_owned(),
                id: key.clone(),
                ancestors: ancestors.to_vec(),
                entry_path,
            };
            let mut source = ModifierSource {
                location,
                fields,
                assignments: Vec::new(),
            };
            match kind {
                SourceKind::Static | SourceKind::Dynamic => extract(
                    Slots::Direct,
                    &[],
                    &source.fields,
                    &source.location,
                    &self.metadata,
                    &mut source.assignments,
                    &mut self.diagnostics,
                ),
                SourceKind::ScriptedDefinition => (),
                SourceKind::Occupation | SourceKind::Idea | SourceKind::ScientistTrait => extract(
                    Slots::NamedOnly,
                    &[],
                    &source.fields,
                    &source.location,
                    &self.metadata,
                    &mut source.assignments,
                    &mut self.diagnostics,
                ),
                SourceKind::CountryLeaderTrait => extract(
                    Slots::NamedOrDocumented,
                    &[],
                    &source.fields,
                    &source.location,
                    &self.metadata,
                    &mut source.assignments,
                    &mut self.diagnostics,
                ),
            }
            // Records without declarations are still meaningful idea/trait IDs and retain raw fields.
            let positions = self.source_ids.entry((kind, key)).or_default();
            if let Some(&prior) = positions.first() {
                self.diagnostics.push(Diagnostic::DuplicateSource {
                    first: self.sources[prior].location.clone(),
                    repeated: source.location.clone(),
                });
            }
            let i = self.sources.len();
            positions.push(i);
            for (j, assignment) in source.assignments.iter().enumerate() {
                self.source_keys
                    .entry(assignment.key.clone())
                    .or_default()
                    .push((i, j));
            }
            self.sources.push(source);
        }
    }

    fn index_installed_text(
        &mut self,
        kind: SourceKind,
        path: &Path,
        text: &str,
    ) -> Result<(), String> {
        match self.index_text(kind, path, text) {
            Err(original_error)
                if kind == SourceKind::Idea && original_error.ends_with(": unterminated block") =>
            {
                // Some installed documents leave the outer `ideas` wrapper open at EOF.
                // Add one wrapper terminator to a transient copy, never any content or source edit.
                // Keep the result only when it is a single wrapper containing well-formed categories;
                // report the assumption as a diagnostic rather than claim a successful strict parse.
                let repaired =
                    script::parse(&format!("{text}\n}}\n")).map_err(|_| original_error.clone())?;
                let [
                    Entry::Assign {
                        key,
                        op,
                        value: Value::Block(categories),
                    },
                ] = &repaired[..]
                else {
                    return Err(original_error);
                };
                if key != "ideas" || op != "=" || categories.is_empty() || !categories.iter().all(|e| {
                    matches!(e, Entry::Assign { op, value: Value::Block(_), .. } if op == "=")
                }) { return Err(original_error); }
                self.diagnostics.push(Diagnostic::RecoveredIdeaWrapper {
                    file: path.to_owned(),
                    original_error,
                });
                self.files_parsed += 1;
                self.add_level(kind, path, &[], &[], repaired);
                Ok(())
            }
            result => result,
        }
    }

    /// Index only verified directory schemas. Does not read runtime state or infer application.
    pub fn load_original(root: &Path) -> Result<Self, String> {
        let doc = root.join("documentation/modifiers_documentation.md");
        let markdown =
            fs::read_to_string(&doc).map_err(|error| format!("{}: {error}", doc.display()))?;
        let mut index = Self::new(&markdown);
        for (relative, kind) in [
            (
                "common/modifier_definitions",
                SourceKind::ScriptedDefinition,
            ),
            ("common/modifiers", SourceKind::Static),
            ("common/dynamic_modifiers", SourceKind::Dynamic),
            (
                "common/resistance_compliance_modifiers",
                SourceKind::Occupation,
            ),
            ("common/ideas", SourceKind::Idea),
            ("common/country_leader", SourceKind::CountryLeaderTrait),
            ("common/scientist_traits", SourceKind::ScientistTrait),
        ] {
            let mut paths = Vec::new();
            list_scripts(&root.join(relative), &mut paths)
                .map_err(|e| format!("{relative}: {e}"))?;
            paths.sort();
            for path in paths {
                let relative = path.strip_prefix(root).unwrap_or(&path);
                match fs::read(&path) {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        if matches!(&text, std::borrow::Cow::Owned(_)) {
                            index.diagnostics.push(Diagnostic::LossyUtf8 {
                                file: relative.to_owned(),
                            });
                        }
                        if let Err(error) = index.index_installed_text(kind, relative, &text) {
                            index.diagnostics.push(Diagnostic::FileError {
                                file: relative.to_owned(),
                                error,
                            });
                        }
                    }
                    Err(error) => index.diagnostics.push(Diagnostic::FileError {
                        file: relative.to_owned(),
                        error: error.to_string(),
                    }),
                }
            }
        }
        Ok(index)
    }
}

fn list_scripts(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for child in fs::read_dir(dir)? {
        let child = child?;
        let kind = child.file_type()?;
        let path = child.path();
        if kind.is_dir() {
            list_scripts(&path, files)?;
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("txt"))
        {
            files.push(path);
        }
    }
    Ok(())
}

fn decimal_atom(s: &str) -> bool {
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let mut digits = 0;
    let mut point = false;
    for c in s.bytes() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if c == b'.' && !point {
            point = true;
        } else {
            return false;
        }
    }
    digits > 0
}

#[derive(Clone, Copy)]
enum Slots {
    Direct,
    NamedOnly,
    NamedOrDocumented,
}

fn literal_group(kind: SourceKind, key: &str) -> bool {
    match kind {
        SourceKind::Occupation => key == "state_modifier",
        SourceKind::Idea | SourceKind::CountryLeaderTrait => {
            matches!(key, "modifier" | "targeted_modifier" | "hidden_modifier")
        }
        SourceKind::ScientistTrait => key == "modifier",
        _ => false,
    }
}

fn custom_key(key: &str) -> bool {
    ["modifier@", "leader_modifier@", "unit_modifier@"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

#[allow(clippy::too_many_arguments)]
fn extract(
    slots: Slots,
    path: &[usize],
    entries: &[Entry],
    loc: &SourceLocation,
    metadata: &ModifierMetadata,
    assignments: &mut Vec<ModifierAssignment>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut seen = BTreeMap::<&str, Vec<usize>>::new();
    for (i, entry) in entries.iter().enumerate() {
        let Entry::Assign { key, op, value } = entry else {
            continue;
        };
        let mut entry_path = path.to_vec();
        entry_path.push(i);
        if literal_group(loc.kind, key) && op == "=" {
            if let Value::Block(block) = value {
                extract(
                    Slots::Direct,
                    &entry_path,
                    block,
                    loc,
                    metadata,
                    assignments,
                    diagnostics,
                );
                continue;
            }
        }
        let candidate = match slots {
            Slots::NamedOnly => false,
            Slots::NamedOrDocumented => metadata.is_documented(key) || custom_key(key),
            Slots::Direct => true,
        };
        if !candidate || matches!(key.as_str(), "custom_modifier_tooltip") {
            continue;
        }
        if loc.kind == SourceKind::Dynamic
            && path.is_empty()
            && matches!(
                key.as_str(),
                "enable" | "remove_trigger" | "icon" | "attacker_modifier"
            )
        {
            continue;
        }
        // A nonnumeric selector/metadata field is not a stat declaration. Its raw entry survives.
        if matches!(loc.kind, SourceKind::Idea | SourceKind::CountryLeaderTrait)
            && matches!(key.as_str(), "tag" | "target" | "compare_to")
        {
            continue;
        }
        if let Some(first) = seen.get(key.as_str()) {
            diagnostics.push(Diagnostic::DuplicateAssignment {
                source: loc.clone(),
                key: key.clone(),
                first: first.clone(),
                repeated: entry_path.clone(),
            });
        } else {
            seen.insert(key, entry_path.clone());
        }
        let number = match value {
            Value::Atom(atom) if op == "=" && decimal_atom(atom) => Some(atom.clone()),
            _ => None,
        };
        assignments.push(ModifierAssignment {
            key: key.clone(),
            number,
            entry_path,
        });
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn original_idea_wrapper_recovery_is_diagnosed_and_schema_bounded() {
        let file = Path::new("fixture.txt");
        let mut index = ModifierIndex::new("");
        let missing_one = "ideas={country={fixture={modifier={local_org=0.1}}}";
        assert!(
            index
                .index_text(SourceKind::Idea, file, missing_one)
                .is_err()
        );
        index
            .index_installed_text(SourceKind::Idea, file, missing_one)
            .unwrap();
        assert!(matches!(
            index.diagnostics.as_slice(),
            [Diagnostic::RecoveredIdeaWrapper { .. }]
        ));
        assert_eq!(index.assignments_for("local_org").count(), 1);
        assert!(
            index
                .index_installed_text(
                    SourceKind::Idea,
                    file,
                    "ideas={country={fixture={modifier={local_org=0.1}}"
                )
                .is_err()
        );
        assert!(
            index
                .index_installed_text(SourceKind::Idea, file, "ideas={country=no")
                .is_err()
        );
        assert!(
            index
                .index_installed_text(SourceKind::Static, file, "fixture={local_org=0.1")
                .is_err()
        );
        assert_eq!(index.files_parsed, 1);
    }
}
