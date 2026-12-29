//! Read-only indices for the original base-game localisation and interface metadata.
//! No assets are copied, no GUI is rendered, and duplicate lookup order is explicit
//! deterministic index order rather than a claim about Clausewitz runtime precedence.
use crate::script::{self, Entry, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocEntry {
    pub key: String,
    pub version: Option<u32>,
    pub raw_text: String,
    pub source: String,
    pub line: usize,
}
#[derive(Debug, Default)]
pub struct LocFile {
    pub language: String,
    pub entries: Vec<LocEntry>,
    pub errors: Vec<String>,
}

fn parse_loc_header(line: &str) -> Option<&str> {
    let t = line.trim_start_matches('\u{feff}').trim();
    let (left, right) = t.split_once(':')?;
    if !(right.trim().is_empty() || right.trim_start().starts_with('#')) {
        return None;
    }
    let lang = left.trim().strip_prefix("l_")?;
    (!lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then_some(lang)
}
fn quoted_payload(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('"')?;
    let mut escaped = false;
    for (i, c) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == '"' {
            let tail = inner[i + 1..].trim_start();
            if tail.is_empty() || tail.starts_with('#') {
                return Some(&inner[..i]);
            }
        }
    }
    None
}
fn parse_loc_row(line: &str, source: &str, n: usize) -> Result<LocEntry, &'static str> {
    let (key, rest) = line.split_once(':').ok_or("missing key separator")?;
    let key = key.trim();
    if key.is_empty() || key.chars().any(char::is_whitespace) {
        return Err("invalid localisation key");
    }
    let rest = rest.trim_start();
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    let (version, rest) = if digits == 0 {
        (None, rest)
    } else {
        let v = rest[..digits]
            .parse()
            .map_err(|_| "invalid localisation version")?;
        (Some(v), rest[digits..].trim_start())
    };
    let raw_text =
        quoted_payload(rest).ok_or("missing or unterminated quoted localisation text")?;
    Ok(LocEntry {
        key: key.to_owned(),
        version,
        raw_text: raw_text.to_owned(),
        source: source.to_owned(),
        line: n,
    })
}
/// Keeps exact inner quoted text, including formatting codes and substitution tokens.
pub fn parse_localisation(text: &str, source: &str) -> LocFile {
    let mut out = LocFile::default();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let n = i + 1;
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if out.language.is_empty() {
            if let Some(lang) = parse_loc_header(t) {
                out.language = lang.to_owned();
                continue;
            }
            out.errors
                .push(format!("{source}:{n}: missing or invalid language header"));
            return out;
        }
        match parse_loc_row(t, source, n) {
            Ok(r) => out.entries.push(r),
            Err(e) => out.errors.push(format!("{source}:{n}: {e}")),
        }
    }
    out
}
/// Display helper for common escapes only; source raw_text remains authoritative.
/// Dynamic substitutions, color codes, and unknown escape sequences are not evaluated.
pub fn decode_localisation(raw: &str) -> String {
    let mut chars = raw.chars();
    let mut out = String::with_capacity(raw.len());
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(v) => {
                out.push('\\');
                out.push(v)
            }
            None => out.push('\\'),
        }
    }
    out
}
#[derive(Debug, Default)]
pub struct LocalisationIndex {
    pub language: String,
    pub files_seen: usize,
    pub files_parsed: usize,
    pub files_ignored_empty: usize,
    pub records: usize,
    pub entries: BTreeMap<String, Vec<LocEntry>>,
    pub diagnostics: Vec<String>,
}
fn collect_files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let p = e.path();
        let ty = e.file_type().map_err(|e| format!("{}: {e}", p.display()))?;
        if ty.is_dir() {
            collect_files(&p, exts, out)?
        } else if ty.is_file()
            && p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| exts.iter().any(|e| s.eq_ignore_ascii_case(e)))
        {
            out.push(p)
        }
    }
    Ok(())
}
fn relative(install: &Path, p: &Path) -> String {
    p.strip_prefix(install)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}
fn is_replace(p: &Path) -> bool {
    p.components().any(|p| {
        p.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("replace")
    })
}
impl LocalisationIndex {
    /// `language` is e.g. english or russian. Accepts l_english as well.
    /// Loads candidate base-install files selected by language directory or _l_LANGUAGE.yml suffix.
    /// Keeps all duplicate definitions; base files precede replace paths and files sort by path.
    /// This is index ordering only, not verified in-game mod/DLC override fidelity.
    pub fn load(install: &Path, language: &str) -> Result<Self, String> {
        let language = language
            .strip_prefix("l_")
            .unwrap_or(language)
            .to_ascii_lowercase();
        if language.is_empty()
            || !language
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err("invalid localisation language".into());
        }
        let mut files = Vec::new();
        collect_files(&install.join("localisation"), &["yml"], &mut files)?;
        let suffix = format!("_l_{language}.yml");
        files.retain(|p| {
            p.strip_prefix(install).unwrap_or(p).components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&language)
            }) || p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(&suffix)
        });
        files.sort_by_key(|p| {
            (
                is_replace(p.strip_prefix(install).unwrap_or(p)),
                relative(install, p).to_ascii_lowercase(),
                relative(install, p),
            )
        });
        let mut index = Self {
            language: language.clone(),
            ..Self::default()
        };
        for p in files {
            index.files_seen += 1;
            let source = relative(install, &p);
            let text = match fs::read_to_string(&p) {
                Ok(s) => s,
                Err(e) => {
                    index.diagnostics.push(format!("{source}: {e}"));
                    continue;
                }
            };
            let f = parse_localisation(&text, &source);
            if f.language.is_empty() && f.errors.is_empty() && f.entries.is_empty() {
                index.files_ignored_empty += 1;
                continue;
            }
            index.diagnostics.extend(f.errors);
            if f.language != language {
                if !f.language.is_empty() {
                    index.diagnostics.push(format!(
                        "{source}: declared language does not match selected language"
                    ));
                }
                continue;
            }
            index.files_parsed += 1;
            index.records += f.entries.len();
            for entry in f.entries {
                index
                    .entries
                    .entry(entry.key.clone())
                    .or_default()
                    .push(entry);
            }
        }
        if index.files_seen == 0 {
            return Err(format!("no localisation candidates for {language}"));
        }
        Ok(index)
    }
    /// Last record in deterministic index order; callers can examine all records via candidates().
    pub fn get(&self, key: &str) -> Option<&LocEntry> {
        self.entries.get(key)?.last()
    }
    pub fn candidates(&self, key: &str) -> &[LocEntry] {
        self.entries.get(key).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn duplicate_keys(&self) -> usize {
        self.entries.values().filter(|v| v.len() > 1).count()
    }
}

#[derive(Debug, Default)]
pub struct InterfaceIndex {
    pub controls: Vec<Control>,
    pub sprites: Vec<Sprite>,
    pub gui_files: usize,
    pub gui_parsed: usize,
    pub gfx_files: usize,
    pub gfx_parsed: usize,
    pub diagnostics: Vec<String>,
}
#[derive(Debug)]
pub struct Control {
    pub name: String,
    pub kind: String,
    pub source: String,
    pub parent: Option<usize>,
    pub properties: BTreeMap<String, String>,
    pub sprite_refs: Vec<String>,
}
#[derive(Debug)]
pub struct Sprite {
    pub name: String,
    pub kind: String,
    pub source: String,
    pub properties: BTreeMap<String, String>,
}
fn fields(entries: &[Entry]) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Assign {
                key,
                op,
                value: Value::Atom(v),
            } if op == "=" => Some((key.to_ascii_lowercase(), v.clone())),
            _ => None,
        })
        .collect()
}
fn block(v: &Value) -> Option<&[Entry]> {
    match v {
        Value::Block(b) | Value::Tagged(_, b) => Some(b),
        _ => None,
    }
}
fn walk_gui(entries: &[Entry], source: &str, parent: Option<usize>, out: &mut Vec<Control>) {
    for e in entries {
        if let Entry::Assign { key, op, value } = e {
            if op != "=" {
                continue;
            }
            let Some(children) = block(value) else {
                continue;
            };
            let properties = fields(children);
            let next = if let Some(name) = properties.get("name") {
                let mut sprite_refs = Vec::new();
                for e in children {
                    if let Entry::Assign {
                        key,
                        op,
                        value: Value::Atom(v),
                    } = e
                    {
                        if op == "="
                            && !key.eq_ignore_ascii_case("name")
                            && (v.len() >= 4
                                && v.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("GFX_"))
                                || matches!(
                                    key.to_ascii_lowercase().as_str(),
                                    "spritetype" | "quadtexturesprite" | "buttonsprite"
                                ))
                        {
                            if !v.is_empty() {
                                sprite_refs.push(v.clone())
                            }
                        }
                    }
                }
                let id = out.len();
                out.push(Control {
                    name: name.clone(),
                    kind: key.clone(),
                    source: source.to_owned(),
                    parent,
                    properties,
                    sprite_refs,
                });
                Some(id)
            } else {
                parent
            };
            walk_gui(children, source, next, out);
        }
    }
}
fn walk_gfx(entries: &[Entry], source: &str, in_sprite_types: bool, out: &mut Vec<Sprite>) {
    for e in entries {
        if let Entry::Assign { key, op, value } = e {
            if op != "=" {
                continue;
            }
            let Some(children) = block(value) else {
                continue;
            };
            if in_sprite_types {
                let properties = fields(children);
                if let Some(name) = properties.get("name") {
                    out.push(Sprite {
                        name: name.clone(),
                        kind: key.clone(),
                        source: source.to_owned(),
                        properties,
                    });
                    continue;
                }
            }
            walk_gfx(
                children,
                source,
                key.eq_ignore_ascii_case("spriteTypes"),
                out,
            )
        }
    }
}
impl InterfaceIndex {
    pub fn add_gui(&mut self, text: &str, source: &str) -> Result<(), String> {
        let entries = script::parse(text)?;
        walk_gui(&entries, source, None, &mut self.controls);
        Ok(())
    }
    pub fn add_gfx(&mut self, text: &str, source: &str) -> Result<(), String> {
        let entries = script::parse(text)?;
        walk_gfx(&entries, source, false, &mut self.sprites);
        Ok(())
    }
    pub fn load(install: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        collect_files(&install.join("interface"), &["gui", "gfx"], &mut files)?;
        files.sort();
        let mut out = Self::default();
        for p in files {
            let source = relative(install, &p);
            let is_gui = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("gui"));
            if is_gui {
                out.gui_files += 1
            } else {
                out.gfx_files += 1
            };
            let res = fs::read_to_string(&p)
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    if is_gui {
                        out.add_gui(&s, &source)
                    } else {
                        out.add_gfx(&s, &source)
                    }
                });
            match res {
                Ok(()) => {
                    if is_gui {
                        out.gui_parsed += 1
                    } else {
                        out.gfx_parsed += 1
                    }
                }
                Err(e) => out.diagnostics.push(format!("{source}: {e}")),
            }
        }
        Ok(out)
    }
    pub fn controls_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Control> + 'a {
        self.controls.iter().filter(move |c| c.name == name)
    }
    pub fn sprites_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Sprite> + 'a {
        self.sprites.iter().filter(move |s| s.name == name)
    }
    pub fn distinct_sprite_names(&self) -> usize {
        self.sprites
            .iter()
            .map(|s| s.name.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }
    /// Targets not declared by parsed base .gfx files; this is not an asset-missing/error verdict.
    pub fn unresolved_sprite_refs(&self) -> BTreeSet<&str> {
        let names: BTreeSet<_> = self.sprites.iter().map(|s| s.name.as_str()).collect();
        self.controls
            .iter()
            .flat_map(|c| c.sprite_refs.iter().map(String::as_str))
            .filter(|r| !names.contains(r))
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn localisation_raw_and_version() {
        let f = parse_localisation(
            "\u{feff}l_english:\n KEY:0 \"Hello \\n\\\"world\\\" §Y$VAR$§!\" # note\n NEXT: \"A # literal\"\n",
            "fixture",
        );
        assert_eq!(f.language, "english");
        assert!(f.errors.is_empty());
        assert_eq!(f.entries.len(), 2);
        assert_eq!(f.entries[0].version, Some(0));
        assert_eq!(f.entries[0].raw_text, "Hello \\n\\\"world\\\" §Y$VAR$§!");
        assert_eq!(
            decode_localisation(&f.entries[0].raw_text),
            "Hello \n\"world\" §Y$VAR$§!"
        );
        assert_eq!(f.entries[1].version, None);
        assert_eq!(f.entries[1].raw_text, "A # literal");
    }
    #[test]
    fn localisation_bad_rows() {
        let f = parse_localisation(
            "l_english:\n unclosed: \"oops\n OK:3 \"yes\"\n invalid: xyz\n",
            "fixture",
        );
        assert_eq!(f.entries.len(), 1);
        assert_eq!(f.errors.len(), 2);
        assert_eq!(f.entries[0].line, 3);
    }
    #[test]
    fn gui_hierarchy_and_sprite_refs() {
        let mut i = InterfaceIndex::default();
        i.add_gui("guiTypes={ containerWindowType={ name=screen iconType={ name=icon spriteType=GFX_icon } buttonType={ name=b quadTextureSprite=GFX_b } } }","screen.gui").unwrap();
        assert_eq!(i.controls.len(), 3);
        assert_eq!(i.controls[1].parent, Some(0));
        assert_eq!(i.controls[2].sprite_refs, vec!["GFX_b"]);
    }
    #[test]
    fn gfx_variants() {
        let mut i = InterfaceIndex::default();
        i.add_gfx("spriteTypes={ SpriteType={ name=GFX_test texturefile=\"gfx/test.dds\" } corneredTileSpriteType={name=GFX_tile textureFile=\"gfx/tile.dds\"} }","sprite.gfx").unwrap();
        assert_eq!(i.sprites.len(), 2);
        assert_eq!(i.sprites[1].properties["texturefile"], "gfx/tile.dds");
    }
}
#[cfg(test)]
mod duplicate_tests {
    use super::*;
    #[test]
    fn duplicate_records_remain_queryable_in_order() {
        let first = parse_localisation("l_english:\n KEY:0 \"one\"", "base.yml")
            .entries
            .pop()
            .unwrap();
        let last = parse_localisation("l_english:\n KEY:1 \"two\"", "replace/extra.yml")
            .entries
            .pop()
            .unwrap();
        let mut i = LocalisationIndex::default();
        i.entries.insert("KEY".into(), vec![first, last]);
        assert_eq!(i.duplicate_keys(), 1);
        assert_eq!(i.candidates("KEY").len(), 2);
        assert_eq!(i.get("KEY").unwrap().raw_text, "two");
        assert_eq!(i.get("KEY").unwrap().version, Some(1));
        assert!(i.candidates("unknown").is_empty());
    }
}
#[cfg(test)]
mod empty_loc_tests {
    use super::*;
    #[test]
    fn entirely_commented_file_is_inert() {
        let f = parse_localisation(
            "\u{feff}# l_french:\n # KEY:0 \"disabled\"\n",
            "disabled.yml",
        );
        assert!(f.language.is_empty());
        assert!(f.entries.is_empty());
        assert!(f.errors.is_empty());
    }
}
