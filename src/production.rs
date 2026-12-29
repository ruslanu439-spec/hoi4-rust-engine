//! Read-only declarations from the original installed HOI4 construction, resources, technology,
//! and equipment definition files. No simulated arithmetic, inherited defaults or DLC decisions.
//! Every record refers back to its unmodified parsed source AST; duplicate definitions stay separate.
use crate::script::{Entry, Value, parse};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Building,
    Resource,
    Technology,
    Equipment,
    EquipmentModule,
    EquipmentUpgrade,
}
impl Kind {
    pub const ALL: [Kind; 6] = [
        Self::Building,
        Self::Resource,
        Self::Technology,
        Self::Equipment,
        Self::EquipmentModule,
        Self::EquipmentUpgrade,
    ];
    pub fn directory(self) -> &'static str {
        match self {
            Self::Building => "common/buildings",
            Self::Resource => "common/resources",
            Self::Technology => "common/technologies",
            Self::Equipment => "common/units/equipment",
            Self::EquipmentModule => "common/units/equipment/modules",
            Self::EquipmentUpgrade => "common/units/equipment/upgrades",
        }
    }
    pub fn container(self) -> &'static str {
        match self {
            Self::Building => "buildings",
            Self::Resource => "resources",
            Self::Technology => "technologies",
            Self::Equipment => "equipments",
            Self::EquipmentModule => "equipment_modules",
            Self::EquipmentUpgrade => "upgrades",
        }
    }
}
/// A scalar's literal reading only; script variables, expressions and unresolved strings stay atoms.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Number(f64),
    YesNo(bool),
    Atom(String),
}
impl Literal {
    fn parse(v: &str) -> Self {
        match v {
            "yes" => Self::YesNo(true),
            "no" => Self::YesNo(false),
            _ => finite(v).map_or_else(|| Self::Atom(v.to_owned()), Self::Number),
        }
    }
}
/// An explicitly declared edge or reference, with optional literal coefficient/level.
#[derive(Debug, Clone, PartialEq)]
pub struct Relation {
    pub field: String,
    pub target: String,
    pub coefficient: Option<f64>,
}
/// Immediate scalar fields and numeric subfields, preserving repetitions in encounter order.
/// `numeric_blocks` flattens only immediate numeric children of each named block; consult the
/// source AST instead for the boundaries, conditionals, dependencies and unknown mechanics.
/// Nothing here is an effective value after inheritance, modifiers, technology or DLC rules.
#[derive(Debug)]
pub struct Definition {
    pub id: String,
    pub kind: Kind,
    pub file: usize,
    pub outer: usize,
    pub inner: usize,
    pub literals: BTreeMap<String, Vec<Literal>>,
    pub numeric_blocks: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
    pub relations: Vec<Relation>,
}
#[derive(Debug)]
pub struct Source {
    pub path: String,
    pub ast: Vec<Entry>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFilter {
    pub name: String,
    pub values: Vec<String>,
    pub file: usize,
    pub outer: usize,
}
#[derive(Debug, Default)]
pub struct Catalog {
    pub files: Vec<Source>,
    pub definitions: Vec<Definition>,
    pub errors: Vec<String>,
    pub attempted: usize,
    pub non_utf8: usize,
    pub empty_files: Vec<String>,
    pub search_filters: Vec<SearchFilter>,
}
/// Exact metadata lookup for repeated queries against one immutably borrowed
/// catalog. It retains every definition reference in original encounter order,
/// indexed by kind and literal ID. It does not cache cost values, resolve
/// overrides or replace the raw source checks. The borrow prevents public
/// catalog fields from changing until this view is released.
#[derive(Debug)]
pub struct CatalogLookup<'a> {
    catalog: &'a Catalog,
    by_kind: BTreeMap<Kind, BTreeMap<&'a str, Vec<&'a Definition>>>,
}

impl<'a> CatalogLookup<'a> {
    fn candidates(&self, kind: Kind, id: &str) -> &[&'a Definition] {
        self.by_kind
            .get(&kind)
            .and_then(|ids| ids.get(id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Materialize all matches, in the same order as Catalog::find.
    pub fn find(&self, kind: Kind, id: &str) -> Vec<&'a Definition> {
        self.candidates(kind, id).to_vec()
    }

    /// Recheck the same exact raw source AST and cost field as the one-shot
    /// lookup. Only candidate discovery uses the index.
    pub fn declared_cost(&self, field: CostField, id: &str) -> CostLookup<'a> {
        self.catalog
            .declared_cost_candidates(field, self.candidates(field.kind(), id))
    }
}
fn finite(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|n| n.is_finite())
}
fn assignment(e: &Entry) -> Option<(&str, &Value)> {
    match e {
        Entry::Assign { key, op, value } if op == "=" => Some((key, value)),
        _ => None,
    }
}
fn block(v: &Value) -> Option<&[Entry]> {
    match v {
        Value::Block(items) => Some(items),
        _ => None,
    }
}
fn atom(v: &Value) -> Option<&str> {
    match v {
        Value::Atom(a) => Some(a),
        _ => None,
    }
}
fn named_atom<'a>(items: &'a [Entry], key: &str) -> Option<&'a str> {
    items
        .iter()
        .filter_map(assignment)
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| atom(v))
}
fn definition_key(key: &str) -> bool {
    !key.starts_with('@')
        && !matches!(
            key,
            "limit" | "allowed" | "dlc_allowed" | "conditional" | "if" | "else" | "else_if"
        )
}
fn relation(out: &mut Vec<Relation>, field: &str, target: &str, coefficient: Option<f64>) {
    out.push(Relation {
        field: field.to_owned(),
        target: target.to_owned(),
        coefficient,
    });
}
fn relations_for(field: &str, value: &Value, out: &mut Vec<Relation>) {
    if matches!(field, "archetype" | "parent") {
        if let Some(a) = atom(value) {
            relation(out, field, a, None)
        }
        return;
    }
    if matches!(field, "path" | "enable_building") {
        if let Some(items) = block(value) {
            let (target, coeff) = if field == "path" {
                ("leads_to_tech", "research_cost_coeff")
            } else {
                ("building", "level")
            };
            if let Some(a) = named_atom(items, target) {
                relation(out, field, a, named_atom(items, coeff).and_then(finite))
            }
        }
        return;
    }
    if matches!(
        field,
        "enable_equipments"
            | "enable_equipment_modules"
            | "enable_subunits"
            | "enable_buildings"
            | "XOR"
            | "xor"
            | "upgrades"
            | "dependencies"
    ) {
        match value {
            Value::Atom(a) => relation(out, field, a, None),
            Value::Block(items) => {
                for e in items {
                    match e {
                        Entry::Bare(Value::Atom(a)) => relation(out, field, a, None),
                        Entry::Assign {
                            key,
                            op,
                            value: Value::Atom(a),
                        } if field == "dependencies" && op == "=" => {
                            relation(out, field, key, finite(a))
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}
impl Definition {
    fn new(
        id: &str,
        kind: Kind,
        file: usize,
        outer: usize,
        inner: usize,
        entries: &[Entry],
    ) -> Self {
        let mut d = Self {
            id: id.into(),
            kind,
            file,
            outer,
            inner,
            literals: BTreeMap::new(),
            numeric_blocks: BTreeMap::new(),
            relations: Vec::new(),
        };
        for (field, val) in entries.iter().filter_map(assignment) {
            if let Some(a) = atom(val) {
                d.literals
                    .entry(field.to_owned())
                    .or_default()
                    .push(Literal::parse(a));
            }
            if let Some(items) = block(val) {
                for (key, v) in items.iter().filter_map(assignment) {
                    if let Some(n) = atom(v).and_then(finite) {
                        d.numeric_blocks
                            .entry(field.to_owned())
                            .or_default()
                            .entry(key.to_owned())
                            .or_default()
                            .push(n);
                    }
                }
            }
            relations_for(field, val, &mut d.relations);
        }
        d
    }
    /// A single last explicit numeric declaration. Returns None if absent or nonliteral.
    /// Repeated declarations are available uncollapsed via `literals`.
    pub fn last_number(&self, field: &str) -> Option<f64> {
        match self.literals.get(field)?.last()? {
            Literal::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn last_atom(&self, field: &str) -> Option<&str> {
        match self.literals.get(field)?.last()? {
            Literal::Atom(a) => Some(a),
            _ => None,
        }
    }
    pub fn last_boolean(&self, field: &str) -> Option<bool> {
        match self.literals.get(field)?.last()? {
            Literal::YesNo(v) => Some(*v),
            _ => None,
        }
    }
}
fn files_in(p: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()))? {
        let e = entry.map_err(|e| e.to_string())?;
        let ft = e.file_type().map_err(|e| e.to_string())?;
        if ft.is_file()
            && e.path()
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("txt"))
        {
            files.push(e.path())
        }
    }
    files.sort();
    Ok(files)
}
impl Catalog {
    pub fn from_text(kind: Kind, path: &str, text: &str) -> Self {
        let mut c = Self::default();
        c.add_text(kind, path, text);
        c
    }
    fn add_text(&mut self, kind: Kind, path: &str, text: &str) {
        self.attempted += 1;
        let ast = match parse(text) {
            Ok(x) => x,
            Err(e) => {
                self.errors.push(format!("{path}: {e}"));
                return;
            }
        };
        let file = self.files.len();
        let mut containers = 0;
        let mut filters = 0;
        if ast.is_empty() {
            self.empty_files.push(path.to_owned());
        }
        for (outer, e) in ast.iter().enumerate() {
            if let Some((name, v)) = assignment(e) {
                if kind == Kind::Equipment && name == "search_filters" {
                    filters += 1;
                    let parsed = block(v).and_then(|items| {
                        let name = named_atom(items, "name")?.to_owned();
                        let values = items
                            .iter()
                            .filter_map(assignment)
                            .find(|(k, _)| *k == "values")
                            .and_then(|(_, v)| block(v))?;
                        let values: Option<Vec<String>> = values
                            .iter()
                            .map(|e| {
                                if let Entry::Bare(Value::Atom(a)) = e {
                                    Some(a.clone())
                                } else {
                                    None
                                }
                            })
                            .collect();
                        Some(SearchFilter {
                            name,
                            values: values?,
                            file,
                            outer,
                        })
                    });
                    match parsed {
                        Some(filter) => self.search_filters.push(filter),
                        None => self
                            .errors
                            .push(format!("{path}: malformed search_filters block")),
                    };
                    continue;
                }
                if name != kind.container() {
                    continue;
                }
                if let Some(items) = block(v) {
                    containers += 1;
                    for (inner, i) in items.iter().enumerate() {
                        if let Some((id, v)) = assignment(i) {
                            if definition_key(id) {
                                if let Some(fields) = block(v) {
                                    self.definitions.push(Definition::new(
                                        id, kind, file, outer, inner, fields,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        if containers == 0 && filters == 0 && !ast.is_empty() {
            self.errors.push(format!(
                "{path}: expected {} block not found",
                kind.container()
            ));
        }
        self.files.push(Source {
            path: path.to_owned(),
            ast,
        });
    }
    /// Reads only the explicit original definition directories, separately by kind. Subdirectories
    /// under equipment belong to modules/upgrades, not equipment definitions. Malformed files are
    /// reported and left out instead of silently recovered. Never writes to the game directory.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut c = Self::default();
        for kind in Kind::ALL {
            let dir = root.join(kind.directory());
            for p in files_in(&dir)? {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy();
                match fs::read(&p) {
                    Ok(bytes) => match String::from_utf8(bytes) {
                        Ok(text) => c.add_text(kind, &rel, &text),
                        Err(_) => {
                            c.attempted += 1;
                            c.non_utf8 += 1;
                            c.errors
                                .push(format!("{rel}: invalid UTF-8, no lossy interpretation"));
                        }
                    },
                    Err(e) => {
                        c.attempted += 1;
                        c.errors.push(format!("{rel}: {e}"));
                    }
                }
            }
        }
        Ok(c)
    }
    /// Build an immutable lookup view when querying many IDs. One-shot calls
    /// can continue to use the original scan without paying setup cost.
    pub fn lookup_index(&self) -> CatalogLookup<'_> {
        let mut by_kind = BTreeMap::<Kind, BTreeMap<&str, Vec<&Definition>>>::new();
        for definition in &self.definitions {
            by_kind
                .entry(definition.kind)
                .or_default()
                .entry(definition.id.as_str())
                .or_default()
                .push(definition);
        }
        CatalogLookup {
            catalog: self,
            by_kind,
        }
    }
    /// All declarations with this ID. No override or DLC precedence guessed.
    pub fn find(&self, kind: Kind, id: &str) -> Vec<&Definition> {
        self.definitions
            .iter()
            .filter(|d| d.kind == kind && d.id == id)
            .collect()
    }
    pub fn raw_definition(&self, d: &Definition) -> Option<&[Entry]> {
        let entry = self.files.get(d.file)?.ast.get(d.outer)?;
        let (k, v) = assignment(entry)?;
        if k != d.kind.container() {
            return None;
        }
        let (k, v) = assignment(block(v)?.get(d.inner)?)?;
        if k != d.id {
            return None;
        }
        block(v)
    }
    pub fn count(&self, kind: Kind) -> usize {
        self.definitions.iter().filter(|d| d.kind == kind).count()
    }
    pub fn duplicate_ids(&self) -> BTreeMap<(Kind, String), usize> {
        let mut counts = BTreeMap::new();
        for d in &self.definitions {
            *counts.entry((d.kind, d.id.clone())).or_default() += 1
        }
        counts.retain(|_, n| *n > 1);
        counts
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loads_only_definitions_and_preserves_expression() {
        let c = Catalog::from_text(
            Kind::Building,
            "example.txt",
            "@factor=0.15 buildings={ limit={has_dlc=x} factory={base_cost=7200 level_cap={state_max=20 shares_slots=yes} repair_speed_factor=@factor dlc_allowed={has_dlc=x}}}",
        );
        assert_eq!(c.count(Kind::Building), 1);
        let ds = c.find(Kind::Building, "factory");
        assert_eq!(ds.len(), 1);
        let d = ds[0];
        assert_eq!(d.literals["base_cost"], vec![Literal::Number(7200.0)]);
        assert_eq!(
            d.literals["repair_speed_factor"],
            vec![Literal::Atom("@factor".into())]
        );
        assert_eq!(d.numeric_blocks["level_cap"]["state_max"], vec![20.0]);
        assert!(c.raw_definition(d).is_some());
        assert_eq!(c.files.len(), 1);
    }
    #[test]
    fn records_repeated_tech_paths_and_parent() {
        let c = Catalog::from_text(
            Kind::Technology,
            "tech.txt",
            "technologies={a={path={leads_to_tech=b research_cost_coeff=1} path={leads_to_tech=c research_cost_coeff=.5} enable_equipments={x y} dependencies={z=1}}}",
        );
        let ds = c.find(Kind::Technology, "a");
        let d = ds[0];
        assert_eq!(d.relations.len(), 5);
        assert!(
            d.relations
                .iter()
                .any(|r| r.field == "path" && r.target == "c" && r.coefficient == Some(0.5))
        );
        assert!(
            d.relations.iter().any(|r| r.field == "dependencies"
                && r.target == "z"
                && r.coefficient == Some(1.0))
        );
        let e = Catalog::from_text(
            Kind::Equipment,
            "eq.txt",
            "equipments={x={archetype=base parent=previous resources={steel=2}}}",
        );
        let d = e.find(Kind::Equipment, "x")[0];
        assert_eq!(d.relations.len(), 2);
        assert_eq!(d.numeric_blocks["resources"]["steel"], vec![2.0]);
    }
    #[test]
    fn malformed_script_not_silently_counted() {
        let c = Catalog::from_text(Kind::Building, "bad.txt", "buildings={x={cost=1}");
        assert_eq!(c.attempted, 1);
        assert_eq!(c.errors.len(), 1);
        assert_eq!(c.definitions.len(), 0);
    }
}

#[cfg(test)]
mod file_classification_tests {
    use super::*;
    #[test]
    fn comment_only_and_filters_are_legitimate_non_definition_sources() {
        let empty = Catalog::from_text(Kind::Equipment, "empty.txt", "#equipments={x={}}\n");
        assert_eq!(empty.empty_files.len(), 1);
        assert!(empty.errors.is_empty());
        assert_eq!(empty.files.len(), 1);
        let c = Catalog::from_text(
            Kind::Equipment,
            "filters.txt",
            "search_filters={name=air values={x y}} search_filters={name=second values={z}}",
        );
        assert_eq!(c.search_filters.len(), 2);
        assert_eq!(c.search_filters[0].name, "air");
        assert_eq!(c.search_filters[0].values, vec!["x", "y"]);
        assert!(c.errors.is_empty());
        assert!(c.definitions.is_empty());
    }
}

#[cfg(test)]
mod duplicate_tests {
    use super::*;
    #[test]
    fn repeated_fields_and_ids_are_not_merged() {
        let c = Catalog::from_text(
            Kind::Technology,
            "tech.txt",
            "technologies={a={research_cost=1 research_cost=2}} technologies={a={research_cost=3}}",
        );
        assert_eq!(c.count(Kind::Technology), 2);
        assert_eq!(
            c.duplicate_ids().get(&(Kind::Technology, "a".into())),
            Some(&2)
        );
        let found = c.find(Kind::Technology, "a");
        assert_eq!(
            found[0].literals["research_cost"],
            vec![Literal::Number(1.0), Literal::Number(2.0)]
        );
        assert_eq!(found[0].last_number("research_cost"), Some(2.0));
        assert_eq!(found[1].last_number("research_cost"), Some(3.0));
        assert!(c.raw_definition(found[0]).is_some());
        assert!(c.raw_definition(found[1]).is_some());
    }
}

/// Read-only numeric declarations in the directly assigned `NDefines.NProduction`
/// table of one caller-selected Lua source file. This is not a Lua evaluator,
/// mod override resolver, or a model of effective production, energy, or efficiency.
///
/// Only a single `NDefines = { ... }` constructor is accepted. Its sibling
/// sections are lexically skipped as balanced tables; strings and comments
/// do not create declarations. The direct NProduction entries must be unique
/// named finite decimal literals, with an optional unary minus. Expressions,
/// computed keys, nested production values and post-constructor statements
/// are errors, not interpreted values. Unlisted fields remain unknown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProductionParameters {
    values: BTreeMap<String, f64>,
}

impl ProductionParameters {
    /// Bound source size, including whitespace and comments.
    pub const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;

    pub fn load(path: &Path) -> Result<Self, String> {
        use std::io::Read;
        let input = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut buf = String::new();
        input
            .take(Self::MAX_SOURCE_BYTES as u64 + 1)
            .read_to_string(&mut buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&buf).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        if text.len() > Self::MAX_SOURCE_BYTES {
            return Err("production source exceeds size limit".into());
        }
        let mut lexer = DefinesLexer::new(text.strip_prefix('\u{feff}').unwrap_or(text));
        if lexer.required()? != DefinesToken::Name("NDefines") {
            return Err("expected NDefines constructor".into());
        }
        lexer.expect(b'=')?;
        lexer.expect(b'{')?;
        let mut sections = std::collections::BTreeSet::new();
        let mut result = None;
        loop {
            let key = lexer.required()?;
            if key == DefinesToken::Punct(b'}') {
                break;
            }
            let DefinesToken::Name(section) = key else {
                return Err("expected named NDefines section".into());
            };
            if !sections.insert(section) {
                return Err(format!("duplicate NDefines section: {section}"));
            }
            lexer.expect(b'=')?;
            lexer.expect(b'{')?;
            if section == "NProduction" {
                result = Some(Self::read_entries(&mut lexer)?);
            } else {
                lexer.skip_table()?;
            }
            match lexer.required()? {
                DefinesToken::Punct(b'}') => break,
                DefinesToken::Punct(b',' | b';') => (),
                _ => return Err("expected NDefines section separator".into()),
            }
        }
        while let Some(token) = lexer.next()? {
            if token != DefinesToken::Punct(b';') {
                return Err("unexpected statement after NDefines constructor".into());
            }
        }
        result.ok_or_else(|| "missing NProduction table".into())
    }

    fn read_entries(lexer: &mut DefinesLexer<'_>) -> Result<Self, String> {
        let mut values = BTreeMap::new();
        loop {
            let token = lexer.required()?;
            if token == DefinesToken::Punct(b'}') {
                break;
            }
            let DefinesToken::Name(name) = token else {
                return Err("expected literal named NProduction field".into());
            };
            lexer.expect(b'=')?;
            let token = lexer.required()?;
            let negative = token == DefinesToken::Punct(b'-');
            let token = if negative { lexer.required()? } else { token };
            let DefinesToken::Number(raw) = token else {
                return Err(format!("NProduction.{name} is not a numeric literal"));
            };
            let mut number = finite(raw)
                .ok_or_else(|| format!("NProduction.{name} has invalid numeric literal"))?;
            if negative {
                number = -number;
            }
            if values.insert(name.to_owned(), number).is_some() {
                return Err(format!("duplicate NProduction field: {name}"));
            }
            match lexer.required()? {
                DefinesToken::Punct(b'}') => break,
                DefinesToken::Punct(b',' | b';') => (),
                _ => {
                    return Err(format!(
                        "NProduction.{name} is not a single numeric literal"
                    ));
                }
            }
        }
        Ok(Self { values })
    }

    /// Literal value as declared, without unit conversion or inferred defaults.
    pub fn get(&self, field: &str) -> Option<f64> {
        self.values.get(field).copied()
    }

    pub fn values(&self) -> &BTreeMap<String, f64> {
        &self.values
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefinesToken<'a> {
    Name(&'a str),
    Number(&'a str),
    Quoted,
    Punct(u8),
}

struct DefinesLexer<'a> {
    source: &'a str,
    pos: usize,
}

impl<'a> DefinesLexer<'a> {
    const MAX_DEPTH: usize = 128;

    fn new(source: &'a str) -> Self {
        Self { source, pos: 0 }
    }

    fn next(&mut self) -> Result<Option<DefinesToken<'a>>, String> {
        let bytes = self.source.as_bytes();
        loop {
            while bytes.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
                self.pos += 1;
            }
            if !bytes[self.pos..].starts_with(b"--") {
                break;
            }
            self.pos += 2;
            if self.long_string()? {
                continue;
            }
            while bytes
                .get(self.pos)
                .is_some_and(|b| *b != b'\n' && *b != b'\r')
            {
                self.pos += 1;
            }
        }
        let Some(&byte) = bytes.get(self.pos) else {
            return Ok(None);
        };
        let start = self.pos;
        if byte == b'[' && self.long_string()? {
            return Ok(Some(DefinesToken::Quoted));
        }
        if byte == b'\'' || byte == b'"' {
            self.pos += 1;
            while let Some(&current) = bytes.get(self.pos) {
                self.pos += 1;
                if current == byte {
                    return Ok(Some(DefinesToken::Quoted));
                }
                if current == b'\\' {
                    if self.pos == bytes.len() {
                        break;
                    }
                    let escaped = bytes[self.pos];
                    self.pos += 1;
                    if escaped == b'\r' && bytes.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                } else if current == b'\r' || current == b'\n' {
                    return Err("unescaped newline in quoted defines string".into());
                }
            }
            return Err("unterminated quoted defines string".into());
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            self.pos += 1;
            while bytes
                .get(self.pos)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                self.pos += 1;
            }
            return Ok(Some(DefinesToken::Name(&self.source[start..self.pos])));
        }
        if byte.is_ascii_digit()
            || (byte == b'.' && bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit))
        {
            self.digits();
            if bytes.get(self.pos) == Some(&b'.') {
                self.pos += 1;
                self.digits();
            }
            if matches!(bytes.get(self.pos), Some(b'e' | b'E')) {
                self.pos += 1;
                if matches!(bytes.get(self.pos), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                let begin = self.pos;
                self.digits();
                if begin == self.pos {
                    return Err("invalid exponent in defines number".into());
                }
            }
            return Ok(Some(DefinesToken::Number(&self.source[start..self.pos])));
        }
        if !byte.is_ascii() {
            return Err(format!("non-ASCII token at byte {start}"));
        }
        self.pos += 1;
        Ok(Some(DefinesToken::Punct(byte)))
    }

    fn digits(&mut self) {
        while self
            .source
            .as_bytes()
            .get(self.pos)
            .is_some_and(u8::is_ascii_digit)
        {
            self.pos += 1;
        }
    }

    /// Consume a Lua long bracket string/comment if an opener is present.
    fn long_string(&mut self) -> Result<bool, String> {
        let bytes = self.source.as_bytes();
        if bytes.get(self.pos) != Some(&b'[') {
            return Ok(false);
        }
        let mut end = self.pos + 1;
        while bytes.get(end) == Some(&b'=') {
            end += 1;
        }
        if bytes.get(end) != Some(&b'[') {
            return Ok(false);
        }
        let equals = end - self.pos - 1;
        if equals > Self::MAX_DEPTH {
            return Err("long bracket delimiter too large".into());
        }
        self.pos = end + 1;
        while let Some(&byte) = bytes.get(self.pos) {
            if byte == b']' {
                let start = self.pos + 1;
                let end = start + equals;
                if bytes.get(end) == Some(&b']') && bytes[start..end].iter().all(|&b| b == b'=') {
                    self.pos = end + 1;
                    return Ok(true);
                }
            }
            self.pos += 1;
        }
        Err("unterminated long bracket string or comment".into())
    }

    fn required(&mut self) -> Result<DefinesToken<'a>, String> {
        self.next()?
            .ok_or_else(|| "unexpected end of defines source".into())
    }

    fn expect(&mut self, wanted: u8) -> Result<(), String> {
        if self.required()? == DefinesToken::Punct(wanted) {
            Ok(())
        } else {
            Err(format!(
                "expected '{}' at byte {}",
                char::from(wanted),
                self.pos
            ))
        }
    }

    /// Ignore an unrelated literal table's interior, never evaluating it.
    fn skip_table(&mut self) -> Result<(), String> {
        let mut closes = vec![b'}'];
        while !closes.is_empty() {
            match self.required()? {
                DefinesToken::Punct(open @ (b'{' | b'[' | b'(')) => {
                    if closes.len() >= Self::MAX_DEPTH {
                        return Err("defines nesting limit exceeded".into());
                    }
                    closes.push(match open {
                        b'{' => b'}',
                        b'[' => b']',
                        _ => b')',
                    });
                }
                DefinesToken::Punct(close @ (b'}' | b']' | b')')) => {
                    if closes.pop() != Some(close) {
                        return Err("mismatched defines delimiters".into());
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
}

/// Names the exact source field and matching definition category. Building base
/// and per-level extra cost are separate observations, never combined. Equipment
/// build IC belongs to its own category, not a shared construction budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostField {
    BuildingBase,
    BuildingPerLevelExtra,
    EquipmentIc,
}

impl CostField {
    pub const fn kind(self) -> Kind {
        match self {
            Self::BuildingBase | Self::BuildingPerLevelExtra => Kind::Building,
            Self::EquipmentIc => Kind::Equipment,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::BuildingBase => "base_cost",
            Self::BuildingPerLevelExtra => "per_level_extra_cost",
            Self::EquipmentIc => "build_cost_ic",
        }
    }
}

/// A directly observed decimal literal, in exact thousandths of its raw source
/// field units. Not an effective cost: no inheritance, module changes,
/// availability, level escalation, modifiers, or DLC precedence is evaluated.
#[derive(Debug)]
pub struct DeclaredCost<'a> {
    pub field: CostField,
    pub definition: &'a Definition,
    pub source_path: &'a str,
    pub raw: &'a str,
    pub milli_units: u64,
    /// Other catalog parse errors may conceal further definitions. This
    /// observation is unique only among successfully indexed definitions.
    pub catalog_errors: usize,
}

/// Preserve distinct reasons that no single exact literal can be observed.
#[derive(Debug)]
pub enum CostLookup<'a> {
    MissingDefinition,
    AmbiguousDefinition { count: usize },
    InvalidSource,
    MissingField,
    AmbiguousField { count: usize },
    NonLiteralField { raw: Option<&'a str> },
    UnrepresentableLiteral { raw: &'a str },
    Literal(DeclaredCost<'a>),
}

impl Catalog {
    /// Observe the exact selected definition's immediate cost field, checking
    /// source AST and repeated assignments. A missing child field remains
    /// unknown even when its archetype or parent declares a cost. Results do
    /// not validate whether the item can be built or selected in gameplay.
    pub fn declared_cost(&self, field: CostField, id: &str) -> CostLookup<'_> {
        let candidates = self.find(field.kind(), id);
        self.declared_cost_candidates(field, &candidates)
    }

    fn declared_cost_candidates<'a>(
        &'a self,
        field: CostField,
        candidates: &[&'a Definition],
    ) -> CostLookup<'a> {
        let definition = match candidates {
            [] => return CostLookup::MissingDefinition,
            [definition] => *definition,
            _ => {
                return CostLookup::AmbiguousDefinition {
                    count: candidates.len(),
                };
            }
        };
        let Some(source) = self.files.get(definition.file) else {
            return CostLookup::InvalidSource;
        };
        let Some(entries) = self.raw_definition(definition) else {
            return CostLookup::InvalidSource;
        };
        let fields: Vec<_> = entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Assign { key, .. } if key == field.key()))
            .collect();

        let entry = match fields.as_slice() {
            [] => return CostLookup::MissingField,
            [entry] => *entry,
            _ => {
                return CostLookup::AmbiguousField {
                    count: fields.len(),
                };
            }
        };
        let Entry::Assign { op, value, .. } = entry else {
            return CostLookup::InvalidSource;
        };
        let raw = atom(value);
        let Some(raw) = raw.filter(|_| op == "=") else {
            return CostLookup::NonLiteralField { raw };
        };
        let milli_units = match exact_cost_milli(raw) {
            Ok(n) => n,
            Err(CostParseIssue::NonDecimal) => {
                return CostLookup::NonLiteralField { raw: Some(raw) };
            }
            Err(CostParseIssue::Unrepresentable) => {
                return CostLookup::UnrepresentableLiteral { raw };
            }
        };
        CostLookup::Literal(DeclaredCost {
            field,
            definition,
            source_path: &source.path,
            raw,
            milli_units,
            catalog_errors: self.errors.len(),
        })
    }
}

enum CostParseIssue {
    NonDecimal,
    Unrepresentable,
}

/// Accept nonnegative ordinary decimal atoms exactly representable at 1/1000
/// resolution. Never round, truncate, or use floating arithmetic for the value.
fn exact_cost_milli(raw: &str) -> Result<u64, CostParseIssue> {
    use CostParseIssue::*;
    let unsigned = raw
        .strip_prefix('-')
        .or_else(|| raw.strip_prefix('+'))
        .unwrap_or(raw);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        // Other numeric spellings may be Lua/Clausewitz literals but are
        // intentionally unsupported in this exact decimal representation.
        return Err(if raw.parse::<f64>().is_ok() {
            Unrepresentable
        } else {
            NonDecimal
        });
    }
    if raw.starts_with('-') {
        return Err(Unrepresentable);
    }
    let fraction = fraction.trim_end_matches('0');
    if fraction.len() > 3 {
        return Err(Unrepresentable);
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| Unrepresentable)?
    };
    let fraction_value: u64 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().map_err(|_| Unrepresentable)?
    };
    let fraction_milli = fraction_value * [1_000, 100, 10, 1][fraction.len()];
    whole
        .checked_mul(1_000)
        .and_then(|n| n.checked_add(fraction_milli))
        .ok_or(Unrepresentable)
}

/// Exact arithmetic on explicitly supplied cost and available budget. The caller
/// establishes that both are observed amounts in the same accounting units.
/// No cost lookup, factory allocation, inheritance, production modifier,
/// resource/energy/efficiency penalty, construction level, clock, completed
/// equipment count, or game rule follows from this accounting identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedBudget {
    pub unit_cost_milli: u64,
    pub requested_quantity: u64,
    pub available_milli: u64,
    pub requested_cost_milli: u64,
    pub remaining_milli: u64,
    pub shortfall_milli: u64,
}

impl ObservedBudget {
    pub fn calculate(
        unit_cost_milli: u64,
        requested_quantity: u64,
        available_milli: u64,
    ) -> Result<Self, String> {
        let requested_cost_milli = unit_cost_milli
            .checked_mul(requested_quantity)
            .ok_or("requested cost exceeds exact accounting range")?;
        Ok(Self {
            unit_cost_milli,
            requested_quantity,
            available_milli,
            requested_cost_milli,
            remaining_milli: available_milli.saturating_sub(requested_cost_milli),
            shortfall_milli: requested_cost_milli.saturating_sub(available_milli),
        })
    }
}

/// Provenance of the unit cost used by the explicit credit arithmetic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressCostBasis {
    /// Effective cost supplied as an observation by the caller, not calculated.
    CallerObservedEffective,
    /// Direct raw equipment definition cost, not an effective game cost.
    CatalogRawEquipment {
        id: String,
        source_path: String,
        raw_literal: String,
    },
}

/// Credit explicitly supplied by the caller for the interval from the previous
/// accepted end hour to `end_hour`. Duration does not generate automatic credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreditSlice {
    pub end_hour: u64,
    pub credit_milli: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreditReceipt {
    pub start_hour: u64,
    pub end_hour: u64,
    pub credit_milli: u64,
    pub completed_in_slice: u64,
    pub completed_total: u64,
    pub residual_milli: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreditProgressError {
    ZeroCost,
    UnavailableDeclaredCost,
    IncompleteCatalog,
    NonMonotonicHour { previous_hour: u64, end_hour: u64 },
    CompletedQuantityOverflow,
}

impl std::fmt::Display for CreditProgressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroCost => f.write_str("unit cost must be positive"),
            Self::UnavailableDeclaredCost => {
                f.write_str("unique direct equipment cost is unavailable")
            }
            Self::IncompleteCatalog => f.write_str("catalog has unresolved definition errors"),
            Self::NonMonotonicHour {
                previous_hour,
                end_hour,
            } => {
                write!(
                    f,
                    "slice end hour {end_hour} must be later than {previous_hour}"
                )
            }
            Self::CompletedQuantityOverflow => f.write_str("completed numeric quantity overflow"),
        }
    }
}

impl std::error::Error for CreditProgressError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CreditState {
    last_hour: u64,
    completed_quantity: u64,
    residual_milli: u64,
}

/// Deterministic one-item accounting kernel for *explicitly provided* IC credit.
/// This does not simulate factory output, efficiency, modifiers, resources,
/// energy, stockpile creation, switching lines, game rounding or automatic time
/// ticks. The completed number is an arithmetic quantity at the fixed selected
/// unit cost. A catalog raw-cost scenario remains labelled raw throughout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditProgress {
    basis: ProgressCostBasis,
    unit_cost_milli: u64,
    state: CreditState,
}

impl CreditProgress {
    fn new(
        basis: ProgressCostBasis,
        unit_cost_milli: u64,
        start_hour: u64,
    ) -> Result<Self, CreditProgressError> {
        if unit_cost_milli == 0 {
            return Err(CreditProgressError::ZeroCost);
        }
        Ok(Self {
            basis,
            unit_cost_milli,
            state: CreditState {
                last_hour: start_hour,
                completed_quantity: 0,
                residual_milli: 0,
            },
        })
    }

    /// Start with a caller-observed positive effective unit cost, in thousandths
    /// of the same IC units as every later caller-supplied credit.
    pub fn from_observed_effective_cost(
        unit_cost_milli: u64,
        start_hour: u64,
    ) -> Result<Self, CreditProgressError> {
        Self::new(
            ProgressCostBasis::CallerObservedEffective,
            unit_cost_milli,
            start_hour,
        )
    }

    /// Start a nominal raw-cost scenario from a unique, positive, directly
    /// observed equipment IC cost in a clean parsed catalog. No archetype
    /// inheritance, module upgrades or buildability is inferred. This path
    /// deliberately does not accept construction base costs.
    pub fn from_catalog_equipment_cost(
        catalog: &Catalog,
        id: &str,
        start_hour: u64,
    ) -> Result<Self, CreditProgressError> {
        if !catalog.errors.is_empty() {
            return Err(CreditProgressError::IncompleteCatalog);
        }
        let CostLookup::Literal(cost) = catalog.declared_cost(CostField::EquipmentIc, id) else {
            return Err(CreditProgressError::UnavailableDeclaredCost);
        };
        Self::new(
            ProgressCostBasis::CatalogRawEquipment {
                id: cost.definition.id.clone(),
                source_path: cost.source_path.to_owned(),
                raw_literal: cost.raw.to_owned(),
            },
            cost.milli_units,
            start_hour,
        )
    }

    pub fn cost_basis(&self) -> &ProgressCostBasis {
        &self.basis
    }

    pub fn unit_cost_milli(&self) -> u64 {
        self.unit_cost_milli
    }

    pub fn last_hour(&self) -> u64 {
        self.state.last_hour
    }

    pub fn completed_quantity(&self) -> u64 {
        self.state.completed_quantity
    }

    pub fn residual_milli(&self) -> u64 {
        self.state.residual_milli
    }

    fn project_slice(
        unit_cost_milli: u64,
        state: CreditState,
        slice: CreditSlice,
    ) -> Result<(CreditState, CreditReceipt), CreditProgressError> {
        if slice.end_hour <= state.last_hour {
            return Err(CreditProgressError::NonMonotonicHour {
                previous_hour: state.last_hour,
                end_hour: slice.end_hour,
            });
        }
        // Both summands fit u64, but their sum may not. Use wider exact
        // intermediate arithmetic and independently check the stored quantity.
        let total = u128::from(state.residual_milli) + u128::from(slice.credit_milli);
        let cost = u128::from(unit_cost_milli);
        let completed_in_slice = u64::try_from(total / cost)
            .map_err(|_| CreditProgressError::CompletedQuantityOverflow)?;
        let residual_milli = (total % cost) as u64; // strictly less than positive u64 cost
        let completed_total = state
            .completed_quantity
            .checked_add(completed_in_slice)
            .ok_or(CreditProgressError::CompletedQuantityOverflow)?;
        Ok((
            CreditState {
                last_hour: slice.end_hour,
                completed_quantity: completed_total,
                residual_milli,
            },
            CreditReceipt {
                start_hour: state.last_hour,
                end_hour: slice.end_hour,
                credit_milli: slice.credit_milli,
                completed_in_slice,
                completed_total,
                residual_milli,
            },
        ))
    }

    /// Accept a strictly later end hour and nonnegative observed credit.
    /// Zero credit simply advances the hour. Failure leaves all state untouched.
    pub fn apply_slice(
        &mut self,
        slice: CreditSlice,
    ) -> Result<CreditReceipt, CreditProgressError> {
        let (next, receipt) = Self::project_slice(self.unit_cost_milli, self.state, slice)?;
        self.state = next;
        Ok(receipt)
    }

    /// Apply the supplied sequence as one transaction, preserving input order.
    /// A nonmonotonic hour or overflow anywhere rejects the whole batch and
    /// leaves the start state unchanged. No implicit ticks fill gaps in hours.
    pub fn apply_slices(
        &mut self,
        slices: &[CreditSlice],
    ) -> Result<Vec<CreditReceipt>, CreditProgressError> {
        let mut next = self.state;
        let mut receipts = Vec::with_capacity(slices.len());
        for &slice in slices {
            let (projected, receipt) = Self::project_slice(self.unit_cost_milli, next, slice)?;
            next = projected;
            receipts.push(receipt);
        }
        self.state = next;
        Ok(receipts)
    }
}

/// Caller-supplied identity for an arithmetic count. Tags and tokens are exact;
/// this key is not a country-scope lookup or an equipment availability check.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProductionKey {
    pub country: String,
    pub equipment: String,
}

impl ProductionKey {
    fn valid(&self) -> bool {
        self.country.len() == 3
            && self
                .country
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && !self.equipment.is_empty()
            && self.equipment.trim() == self.equipment
            && !self
                .equipment
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCredit<'a> {
    pub line: &'a str,
    pub credit_milli: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountReceipt {
    pub before: u64,
    pub added: u64,
    pub after: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BookSliceReceipt {
    pub start_hour: u64,
    pub end_hour: u64,
    /// Exact line receipts, keyed by caller-selected line name.
    pub lines: BTreeMap<String, CreditReceipt>,
    /// Arithmetic count receipts for each touched explicit identity.
    pub stock: BTreeMap<ProductionKey, CountReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductionBookError {
    InvalidKey {
        key: ProductionKey,
    },
    DuplicateStock {
        key: ProductionKey,
    },
    InvalidLineName,
    DuplicateLine {
        line: String,
    },
    InvalidInitialProgress {
        line: String,
    },
    CostIdentityMismatch {
        line: String,
    },
    NonMonotonicHour {
        previous_hour: u64,
        end_hour: u64,
    },
    DuplicateAllocation {
        line: String,
    },
    UnknownLine {
        line: String,
    },
    MissingAllocation {
        line: String,
    },
    MissingStock {
        key: ProductionKey,
    },
    LineCreditFailed {
        line: String,
        error: CreditProgressError,
    },
    StockOverflow {
        key: ProductionKey,
    },
}

impl std::fmt::Display for ProductionBookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ProductionBookError {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NamedCreditLine {
    key: ProductionKey,
    progress: CreditProgress,
    research_declaration: Option<ResearchLineEvidence>,
}

/// Deterministic multi-line arithmetic over *caller-provided* credits and
/// explicitly known starting stock counts. Counts are a separate scenario
/// ledger, not a game stockpile. There is no inferred zero, production schedule,
/// factory/resource/energy allocation, efficiency, equipment availability,
/// consumption, deployment or game tick. Every active line receives exactly
/// one explicit credit (possibly zero) per strictly later book slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductionBook {
    hour: u64,
    lines: BTreeMap<String, NamedCreditLine>,
    stock: BTreeMap<ProductionKey, u64>,
    next_stock_escrow_id: u64,
    pending_stock_escrows: BTreeMap<u64, PendingStockEscrow>,
}

impl ProductionBook {
    pub fn new(start_hour: u64) -> Self {
        Self {
            hour: start_hour,
            lines: BTreeMap::new(),
            stock: BTreeMap::new(),
            next_stock_escrow_id: 1,
            pending_stock_escrows: BTreeMap::new(),
        }
    }

    /// Supply a starting count once. A missing key is not a count of zero.
    /// A line may be registered before its observation, but no slice can
    /// commit while any active line lacks such a known count.
    pub fn observe_initial_stock(
        &mut self,
        key: ProductionKey,
        quantity: u64,
    ) -> Result<(), ProductionBookError> {
        if !key.valid() {
            return Err(ProductionBookError::InvalidKey { key });
        }
        if self.stock.contains_key(&key) {
            return Err(ProductionBookError::DuplicateStock { key });
        }
        self.stock.insert(key, quantity);
        Ok(())
    }

    /// Register a unique named line with pristine progress at this book hour.
    /// Raw catalog provenance must name exactly the selected equipment; caller-
    /// observed effective costs rely on the caller's supplied identity.
    pub fn add_line(
        &mut self,
        name: &str,
        key: ProductionKey,
        progress: CreditProgress,
    ) -> Result<(), ProductionBookError> {
        self.add_line_with_evidence(name, key, progress, None)
    }

    fn add_line_with_evidence(
        &mut self,
        name: &str,
        key: ProductionKey,
        progress: CreditProgress,
        research_declaration: Option<ResearchLineEvidence>,
    ) -> Result<(), ProductionBookError> {
        if !key.valid() {
            return Err(ProductionBookError::InvalidKey { key });
        }
        if name.is_empty() || name.trim() != name || name.chars().any(char::is_control) {
            return Err(ProductionBookError::InvalidLineName);
        }
        if self.lines.contains_key(name) {
            return Err(ProductionBookError::DuplicateLine {
                line: name.to_owned(),
            });
        }
        if progress.last_hour() != self.hour
            || progress.completed_quantity() != 0
            || progress.residual_milli() != 0
        {
            return Err(ProductionBookError::InvalidInitialProgress {
                line: name.to_owned(),
            });
        }
        if let ProgressCostBasis::CatalogRawEquipment { id, .. } = progress.cost_basis() {
            if id != &key.equipment {
                return Err(ProductionBookError::CostIdentityMismatch {
                    line: name.to_owned(),
                });
            }
        }
        self.lines.insert(
            name.to_owned(),
            NamedCreditLine {
                key,
                progress,
                research_declaration,
            },
        );
        Ok(())
    }

    pub fn last_hour(&self) -> u64 {
        self.hour
    }

    pub fn stock_count(&self, key: &ProductionKey) -> Option<u64> {
        self.stock.get(key).copied()
    }

    pub fn line(&self, name: &str) -> Option<&CreditProgress> {
        self.lines.get(name).map(|line| &line.progress)
    }

    pub fn line_key(&self, name: &str) -> Option<&ProductionKey> {
        self.lines.get(name).map(|line| &line.key)
    }

    /// Validate every line and all aggregated count additions before committing
    /// any change. Duplicate, missing or unknown allocations, absent stock,
    /// invalid time, arithmetic progress overflow or stock-count overflow
    /// reject the entire slice. Input allocation order is irrelevant; exact
    /// identities and names determine the sorted receipt order.
    pub fn apply_slice(
        &mut self,
        end_hour: u64,
        allocations: &[LineCredit<'_>],
    ) -> Result<BookSliceReceipt, ProductionBookError> {
        let prepared = self.prepare_slice(end_hour, allocations)?;
        Ok(self.commit_slice(prepared))
    }

    fn prepare_slice(
        &self,
        end_hour: u64,
        allocations: &[LineCredit<'_>],
    ) -> Result<PreparedProductionSlice, ProductionBookError> {
        use ProductionBookError::*;
        if end_hour <= self.hour {
            return Err(NonMonotonicHour {
                previous_hour: self.hour,
                end_hour,
            });
        }
        let mut credits = BTreeMap::new();
        for &allocation in allocations {
            if !self.lines.contains_key(allocation.line) {
                return Err(UnknownLine {
                    line: allocation.line.to_owned(),
                });
            }
            if credits
                .insert(allocation.line, allocation.credit_milli)
                .is_some()
            {
                return Err(DuplicateAllocation {
                    line: allocation.line.to_owned(),
                });
            }
        }
        let mut draft_states = Vec::with_capacity(self.lines.len());
        let mut line_receipts = BTreeMap::new();
        let mut additions = BTreeMap::<ProductionKey, u64>::new();
        for (name, line) in &self.lines {
            let credit_milli = credits
                .get(name.as_str())
                .copied()
                .ok_or_else(|| MissingAllocation { line: name.clone() })?;
            if !self.stock.contains_key(&line.key) {
                return Err(MissingStock {
                    key: line.key.clone(),
                });
            }
            let (state, receipt) = CreditProgress::project_slice(
                line.progress.unit_cost_milli,
                line.progress.state,
                CreditSlice {
                    end_hour,
                    credit_milli,
                },
            )
            .map_err(|error| LineCreditFailed {
                line: name.clone(),
                error,
            })?;
            let added = additions.entry(line.key.clone()).or_default();
            *added = added
                .checked_add(receipt.completed_in_slice)
                .ok_or_else(|| StockOverflow {
                    key: line.key.clone(),
                })?;
            draft_states.push((name.clone(), state));
            line_receipts.insert(name.clone(), receipt);
        }
        let mut stock_receipts = BTreeMap::new();
        for (key, added) in additions {
            let before = self.stock[&key];
            let after = before
                .checked_add(added)
                .ok_or_else(|| StockOverflow { key: key.clone() })?;
            stock_receipts.insert(
                key,
                CountReceipt {
                    before,
                    added,
                    after,
                },
            );
        }
        Ok(PreparedProductionSlice {
            draft_states,
            receipt: BookSliceReceipt {
                start_hour: self.hour,
                end_hour,
                lines: line_receipts,
                stock: stock_receipts,
            },
        })
    }

    /// Only called with a draft prepared from this same unmodified book.
    fn commit_slice(&mut self, prepared: PreparedProductionSlice) -> BookSliceReceipt {
        let PreparedProductionSlice {
            draft_states,
            receipt,
        } = prepared;
        for (name, state) in draft_states {
            self.lines
                .get_mut(&name)
                .expect("validated line")
                .progress
                .state = state;
        }
        for (key, count) in &receipt.stock {
            *self.stock.get_mut(key).expect("validated count") = count.after;
        }
        self.hour = receipt.end_hour;
        receipt
    }
}

/// Literal caller-selected state and building identity for a construction
/// observation. Neither the state nor building availability is inferred.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConstructionKey {
    pub state: u32,
    pub building: String,
}

impl ConstructionKey {
    fn valid(&self) -> bool {
        self.state > 0
            && !self.building.is_empty()
            && self.building.trim() == self.building
            && !self
                .building
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructionCostBasis {
    CallerObservedEffective,
    CatalogRawBuilding {
        id: String,
        source_path: String,
        raw_literal: String,
    },
}

/// Fixed positive per-completion cost, labelled by its evidence source.
/// Raw base-cost scenarios are not effective game costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstructionCost {
    basis: ConstructionCostBasis,
    unit_cost_milli: u64,
}

impl ConstructionCost {
    pub fn from_observed_effective(unit_cost_milli: u64) -> Result<Self, ConstructionError> {
        Self::new(
            ConstructionCostBasis::CallerObservedEffective,
            unit_cost_milli,
        )
    }

    /// Accept a clean, unique direct building base-cost declaration only
    /// when no direct per-level-extra field is declared. A present, ambiguous
    /// or unresolved such field prevents a raw-only fixed-cost scenario.
    /// The caller must instead provide an explicitly observed cost.
    pub fn from_catalog_building_base(
        catalog: &Catalog,
        id: &str,
    ) -> Result<Self, ConstructionError> {
        if !catalog.errors.is_empty() {
            return Err(ConstructionError::IncompleteCatalog);
        }
        let CostLookup::Literal(cost) = catalog.declared_cost(CostField::BuildingBase, id) else {
            return Err(ConstructionError::UnavailableDeclaredCost);
        };
        if !matches!(
            catalog.declared_cost(CostField::BuildingPerLevelExtra, id),
            CostLookup::MissingField
        ) {
            return Err(ConstructionError::RawLevelExtraPresentOrUnresolved);
        }
        Self::new(
            ConstructionCostBasis::CatalogRawBuilding {
                id: cost.definition.id.clone(),
                source_path: cost.source_path.to_owned(),
                raw_literal: cost.raw.to_owned(),
            },
            cost.milli_units,
        )
    }

    fn new(basis: ConstructionCostBasis, unit_cost_milli: u64) -> Result<Self, ConstructionError> {
        if unit_cost_milli == 0 {
            return Err(ConstructionError::ZeroCost);
        }
        Ok(Self {
            basis,
            unit_cost_milli,
        })
    }

    pub fn basis(&self) -> &ConstructionCostBasis {
        &self.basis
    }
    pub fn unit_cost_milli(&self) -> u64 {
        self.unit_cost_milli
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructionError {
    ZeroCost,
    IncompleteCatalog,
    UnavailableDeclaredCost,
    RawLevelExtraPresentOrUnresolved,
    InvalidKey {
        key: ConstructionKey,
    },
    DuplicateCount {
        key: ConstructionKey,
    },
    UnknownCount {
        key: ConstructionKey,
    },
    InvalidLineName,
    DuplicateLine {
        line: String,
    },
    DuplicateTarget {
        key: ConstructionKey,
    },
    InvalidTarget {
        key: ConstructionKey,
        current: u64,
        target: u64,
    },
    CostIdentityMismatch {
        line: String,
    },
    NonMonotonicHour {
        previous_hour: u64,
        end_hour: u64,
    },
    DuplicateAllocation {
        line: String,
    },
    UnknownLine {
        line: String,
    },
    MissingAllocation {
        line: String,
    },
    TargetOvershoot {
        line: String,
        remaining_target_credit_milli: u128,
    },
    BudgetOverflow,
    InsufficientBudget {
        available_milli: u64,
        requested_milli: u64,
    },
    CountOverflow {
        key: ConstructionKey,
    },
    CreditFailed {
        line: String,
        error: CreditProgressError,
    },
}

impl std::fmt::Display for ConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ConstructionError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstructionLine {
    key: ConstructionKey,
    initial_count: u64,
    target_count: u64,
    cost: ConstructionCost,
    progress: CreditState,
}

impl ConstructionLine {
    pub fn key(&self) -> &ConstructionKey {
        &self.key
    }
    pub fn target_count(&self) -> u64 {
        self.target_count
    }
    pub fn cost(&self) -> &ConstructionCost {
        &self.cost
    }
    pub fn current_count(&self) -> u64 {
        self.initial_count + self.progress.completed_quantity
    }
    pub fn residual_milli(&self) -> u64 {
        self.progress.residual_milli
    }

    /// Exact credit still needed to reach the caller-selected target at the
    /// selected fixed cost. Wider integer supports every u64 count/cost pair.
    pub fn remaining_target_credit_milli(&self) -> u128 {
        self.remaining_credit(self.current_count(), self.progress.residual_milli)
    }

    fn remaining_credit(&self, count: u64, residual: u64) -> u128 {
        u128::from(self.target_count - count) * u128::from(self.cost.unit_cost_milli)
            - u128::from(residual)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstructionLineReceipt {
    pub credit: CreditReceipt,
    pub before_count: u64,
    pub after_count: u64,
    pub target_count: u64,
    pub remaining_target_credit_milli: u128,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ConstructionSliceReceipt {
    pub start_hour: u64,
    pub end_hour: u64,
    pub budget_before_milli: u64,
    pub budget_used_milli: u64,
    pub remaining_budget_milli: u64,
    pub lines: BTreeMap<String, ConstructionLineReceipt>,
}

/// Explicit construction-accounting scenario. Counts, targets, available
/// budget and every time-slice credit are supplied by the caller. The book never
/// derives building slots, damage/repair, cost escalation, infrastructure
/// multipliers, factory output, energy/resource state or game ticks. One
/// active line per exact state/building key avoids ambiguous shared targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstructionBook {
    hour: u64,
    available_budget_milli: u64,
    counts: BTreeMap<ConstructionKey, u64>,
    lines: BTreeMap<String, ConstructionLine>,
}

impl ConstructionBook {
    pub fn new(start_hour: u64, observed_budget_milli: u64) -> Self {
        Self {
            hour: start_hour,
            available_budget_milli: observed_budget_milli,
            counts: BTreeMap::new(),
            lines: BTreeMap::new(),
        }
    }

    /// Record a known count once. Missing is not zero.
    pub fn observe_initial_count(
        &mut self,
        key: ConstructionKey,
        count: u64,
    ) -> Result<(), ConstructionError> {
        if !key.valid() {
            return Err(ConstructionError::InvalidKey { key });
        }
        if self.counts.contains_key(&key) {
            return Err(ConstructionError::DuplicateCount { key });
        }
        self.counts.insert(key, count);
        Ok(())
    }

    /// Create a new fixed-cost target at this book hour. Raw costs must
    /// refer exactly to the building in the explicit key.
    pub fn add_line(
        &mut self,
        name: &str,
        key: ConstructionKey,
        target_count: u64,
        cost: ConstructionCost,
    ) -> Result<(), ConstructionError> {
        use ConstructionError::*;
        if !key.valid() {
            return Err(InvalidKey { key });
        }
        if name.is_empty() || name.trim() != name || name.chars().any(char::is_control) {
            return Err(InvalidLineName);
        }
        if self.lines.contains_key(name) {
            return Err(DuplicateLine {
                line: name.to_owned(),
            });
        }
        if self.lines.values().any(|line| line.key == key) {
            return Err(DuplicateTarget { key });
        }
        let current = self
            .counts
            .get(&key)
            .copied()
            .ok_or_else(|| UnknownCount { key: key.clone() })?;
        if target_count < current {
            return Err(InvalidTarget {
                key,
                current,
                target: target_count,
            });
        }
        if let ConstructionCostBasis::CatalogRawBuilding { id, .. } = cost.basis() {
            if id != &key.building {
                return Err(CostIdentityMismatch {
                    line: name.to_owned(),
                });
            }
        }
        self.lines.insert(
            name.to_owned(),
            ConstructionLine {
                key,
                initial_count: current,
                target_count,
                cost,
                progress: CreditState {
                    last_hour: self.hour,
                    completed_quantity: 0,
                    residual_milli: 0,
                },
            },
        );
        Ok(())
    }

    pub fn last_hour(&self) -> u64 {
        self.hour
    }
    pub fn remaining_budget_milli(&self) -> u64 {
        self.available_budget_milli
    }
    pub fn count(&self, key: &ConstructionKey) -> Option<u64> {
        self.counts.get(key).copied()
    }
    pub fn line(&self, name: &str) -> Option<&ConstructionLine> {
        self.lines.get(name)
    }

    /// Apply a single later time slice, with exactly one explicit allocation
    /// (possibly zero) per active line. Credit beyond either the remaining
    /// target cost or the explicitly supplied shared budget is rejected, not
    /// spilled into another target. All arithmetic and identities are validated
    /// before any count, credit residue, budget or hour changes.
    pub fn apply_slice(
        &mut self,
        end_hour: u64,
        allocations: &[LineCredit<'_>],
    ) -> Result<ConstructionSliceReceipt, ConstructionError> {
        let prepared = self.prepare_slice(end_hour, allocations)?;
        Ok(self.commit_slice(prepared))
    }

    fn prepare_slice(
        &self,
        end_hour: u64,
        allocations: &[LineCredit<'_>],
    ) -> Result<PreparedConstructionSlice, ConstructionError> {
        use ConstructionError::*;
        if end_hour <= self.hour {
            return Err(NonMonotonicHour {
                previous_hour: self.hour,
                end_hour,
            });
        }
        let mut credits = BTreeMap::new();
        let mut budget_used_milli = 0u64;
        for &allocation in allocations {
            if !self.lines.contains_key(allocation.line) {
                return Err(UnknownLine {
                    line: allocation.line.to_owned(),
                });
            }
            if credits
                .insert(allocation.line, allocation.credit_milli)
                .is_some()
            {
                return Err(DuplicateAllocation {
                    line: allocation.line.to_owned(),
                });
            }
            budget_used_milli = budget_used_milli
                .checked_add(allocation.credit_milli)
                .ok_or(BudgetOverflow)?;
        }
        let budget_before_milli = self.available_budget_milli;
        let remaining_budget_milli =
            budget_before_milli
                .checked_sub(budget_used_milli)
                .ok_or(InsufficientBudget {
                    available_milli: budget_before_milli,
                    requested_milli: budget_used_milli,
                })?;
        let mut drafts = Vec::with_capacity(self.lines.len());
        let mut line_receipts = BTreeMap::new();
        for (name, line) in &self.lines {
            let credit_milli = credits
                .get(name.as_str())
                .copied()
                .ok_or_else(|| MissingAllocation { line: name.clone() })?;
            let before_count = self
                .counts
                .get(&line.key)
                .copied()
                .ok_or_else(|| UnknownCount {
                    key: line.key.clone(),
                })?;
            let remaining_target_credit_milli = line.remaining_target_credit_milli();
            if u128::from(credit_milli) > remaining_target_credit_milli {
                return Err(TargetOvershoot {
                    line: name.clone(),
                    remaining_target_credit_milli,
                });
            }
            let (state, credit) = CreditProgress::project_slice(
                line.cost.unit_cost_milli,
                line.progress,
                CreditSlice {
                    end_hour,
                    credit_milli,
                },
            )
            .map_err(|error| CreditFailed {
                line: name.clone(),
                error,
            })?;
            let after_count = before_count
                .checked_add(credit.completed_in_slice)
                .ok_or_else(|| CountOverflow {
                    key: line.key.clone(),
                })?;
            if after_count > line.target_count {
                return Err(TargetOvershoot {
                    line: name.clone(),
                    remaining_target_credit_milli,
                });
            }
            let remaining_target_credit_milli =
                line.remaining_credit(after_count, state.residual_milli);
            drafts.push((name.clone(), state, line.key.clone(), after_count));
            line_receipts.insert(
                name.clone(),
                ConstructionLineReceipt {
                    credit,
                    before_count,
                    after_count,
                    target_count: line.target_count,
                    remaining_target_credit_milli,
                },
            );
        }
        Ok(PreparedConstructionSlice {
            drafts,
            receipt: ConstructionSliceReceipt {
                start_hour: self.hour,
                end_hour,
                budget_before_milli,
                budget_used_milli,
                remaining_budget_milli,
                lines: line_receipts,
            },
        })
    }

    /// Only called with a draft prepared from this same unmodified book.
    fn commit_slice(&mut self, prepared: PreparedConstructionSlice) -> ConstructionSliceReceipt {
        let PreparedConstructionSlice { drafts, receipt } = prepared;
        for (name, state, key, count) in drafts {
            self.lines
                .get_mut(&name)
                .expect("validated construction line")
                .progress = state;
            *self
                .counts
                .get_mut(&key)
                .expect("validated construction count") = count;
        }
        self.available_budget_milli = receipt.remaining_budget_milli;
        self.hour = receipt.end_hour;
        receipt
    }
}

/// Explicit scenario manpower counts only. A missing country remains unknown,
/// not zero; no population/recruitment, modifier or replenishment is inferred.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObservedManpowerBook {
    counts: BTreeMap<String, u64>,
}

/// A selected canonical runtime observation cannot initialize the independent
/// scenario manpower ledger. A missing count is unknown, never zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManpowerObservationError {
    InvalidCountry {
        country: String,
    },
    DuplicateSelection {
        country: String,
    },
    MissingCountry {
        country: String,
    },
    WrongScope {
        country: String,
        observed: crate::triggers::Scope,
    },
    IdentityMismatch {
        country: String,
        observed: Option<String>,
    },
    UnknownManpower {
        country: String,
    },
    AlreadyObserved {
        country: String,
        existing: u64,
        runtime: u64,
    },
}

impl std::fmt::Display for ManpowerObservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ManpowerObservationError {}
fn valid_need_country(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

impl ObservedManpowerBook {
    pub fn observe_initial(
        &mut self,
        country: &str,
        quantity: u64,
    ) -> Result<(), NeedAllocationError> {
        if !valid_need_country(country) {
            return Err(NeedAllocationError::InvalidCountry {
                country: country.to_owned(),
            });
        }
        if self.counts.contains_key(country) {
            return Err(NeedAllocationError::DuplicateManpower {
                country: country.to_owned(),
            });
        }
        self.counts.insert(country.to_owned(), quantity);
        Ok(())
    }

    /// Initialize only explicitly selected, known canonical country manpower
    /// observations from this runtime snapshot. Exact current tag and country
    /// scope must match the selected key. Every selection is validated before
    /// any insertion; even an equal existing count rejects reimport, so an
    /// already spent balance in this book cannot silently be replenished.
    ///
    /// A successful receipt contains only newly observed initial balances.
    /// The runtime is read-only, and later runtime effects or ledger debits do
    /// not synchronize either direction. This is independent scenario input,
    /// not a transfer of game manpower, a recruitment rule, or a global
    /// reservation across separate scenario books.
    pub fn observe_initial_from_runtime(
        &mut self,
        world: &crate::runtime::RuntimeWorld,
        countries: &[&str],
    ) -> Result<BTreeMap<String, u64>, ManpowerObservationError> {
        use ManpowerObservationError::*;
        let mut staged = BTreeMap::new();
        for &country in countries {
            if !valid_need_country(country) {
                return Err(InvalidCountry {
                    country: country.to_owned(),
                });
            }
            if staged.contains_key(country) {
                return Err(DuplicateSelection {
                    country: country.to_owned(),
                });
            }
            let facts = &world
                .countries
                .get(country)
                .ok_or_else(|| MissingCountry {
                    country: country.to_owned(),
                })?
                .triggers;
            if facts.scope != crate::triggers::Scope::Country {
                return Err(WrongScope {
                    country: country.to_owned(),
                    observed: facts.scope,
                });
            }
            if facts.country.tag.as_deref() != Some(country) {
                return Err(IdentityMismatch {
                    country: country.to_owned(),
                    observed: facts.country.tag.clone(),
                });
            }
            let runtime = facts.country.manpower.ok_or_else(|| UnknownManpower {
                country: country.to_owned(),
            })?;
            if let Some(existing) = self.count(country) {
                return Err(AlreadyObserved {
                    country: country.to_owned(),
                    existing,
                    runtime,
                });
            }
            staged.insert(country.to_owned(), runtime);
        }
        self.counts
            .extend(staged.iter().map(|(tag, &count)| (tag.clone(), count)));
        Ok(staged)
    }
    pub fn count(&self, country: &str) -> Option<u64> {
        self.counts.get(country).copied()
    }
}

/// Exact declared demand and observed scenario availability. Unknown requirement
/// and unknown available count are independent. A known demand of zero has
/// zero shortfall even when availability is unknown; it never creates a count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeedBalance {
    pub required: Option<u64>,
    pub available: Option<u64>,
    pub shortfall: Option<u64>,
}

impl NeedBalance {
    fn new(required: Option<u64>, available: Option<u64>) -> Self {
        let shortfall = required
            .zip(available)
            .map(|(required, available)| required.saturating_sub(available))
            .or_else(|| (required == Some(0)).then_some(0));
        Self {
            required,
            available,
            shortfall,
        }
    }

    pub fn can_cover(&self) -> bool {
        self.shortfall == Some(0)
    }

    fn after(&self) -> Option<u64> {
        let required = self.required.expect("validated known requirement");
        self.available.map(|available| available - required)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedAssessment {
    pub country: String,
    pub requested_quantity: u64,
    pub manpower: NeedBalance,
    /// None means the entire declared equipment-need total is unresolved,
    /// rather than an empty set. Each known literal token remains exact.
    pub equipment: Option<BTreeMap<String, NeedBalance>>,
}

impl NeedAssessment {
    pub fn can_reserve(&self) -> bool {
        self.manpower.can_cover()
            && self
                .equipment
                .as_ref()
                .is_some_and(|needs| needs.values().all(NeedBalance::can_cover))
    }
}

/// Arithmetic debits from explicitly observed scenario counts only. No
/// deployed division, reinforcement, equipment choice or actual game action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedReservation {
    pub assessment: NeedAssessment,
    pub manpower_after: Option<u64>,
    pub equipment_after: BTreeMap<String, Option<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeedAllocationError {
    InvalidCountry { country: String },
    DuplicateManpower { country: String },
    CountryMismatch { requested: String, source: String },
    InvalidEquipmentToken { token: String },
    ZeroQuantity,
    RequirementOverflow { component: String },
    NotFulfillable { assessment: NeedAssessment },
}

impl std::fmt::Display for NeedAllocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for NeedAllocationError {}

impl ProductionBook {
    /// Evaluate a selected country's explicit template declaration against
    /// caller-observed manpower and exact stock keys. A requested quantity is
    /// positive and explicit. No archetype/variant substitution, partial
    /// equipment choice, effective needs, or game stock availability inferred.
    pub fn assess_template_needs(
        &self,
        manpower: &ObservedManpowerBook,
        country: &str,
        projection: &crate::units::DivisionTemplateRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        self.assess_exact_needs(
            manpower,
            country,
            projection.source.selected_country_tag,
            projection.declared_manpower,
            projection.declared_need.as_ref(),
            quantity,
        )
    }

    fn assess_exact_needs(
        &self,
        manpower: &ObservedManpowerBook,
        country: &str,
        source_country: &str,
        declared_manpower: Option<u64>,
        declared_need: Option<&BTreeMap<String, u64>>,
        quantity: u64,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        Self::assess_exact_needs_with_observations(
            country,
            source_country,
            declared_manpower,
            declared_need,
            quantity,
            |tag| manpower.count(tag),
            |key| self.stock_count(key),
        )
    }

    fn assess_exact_needs_with_observations(
        country: &str,
        source_country: &str,
        declared_manpower: Option<u64>,
        declared_need: Option<&BTreeMap<String, u64>>,
        quantity: u64,
        observed_manpower: impl Fn(&str) -> Option<u64>,
        observed_stock: impl Fn(&ProductionKey) -> Option<u64>,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        use NeedAllocationError::*;
        if !valid_need_country(country) {
            return Err(InvalidCountry {
                country: country.to_owned(),
            });
        }
        if country != source_country {
            return Err(CountryMismatch {
                requested: country.to_owned(),
                source: source_country.to_owned(),
            });
        }
        if quantity == 0 {
            return Err(ZeroQuantity);
        }

        let required_manpower = declared_manpower
            .map(|amount| {
                amount
                    .checked_mul(quantity)
                    .ok_or_else(|| RequirementOverflow {
                        component: "manpower".into(),
                    })
            })
            .transpose()?;
        let manpower_balance = NeedBalance::new(required_manpower, observed_manpower(country));
        let equipment = declared_need
            .map(|needs| {
                let mut balances = BTreeMap::new();
                for (token, amount) in needs {
                    let key = ProductionKey {
                        country: country.to_owned(),
                        equipment: token.clone(),
                    };
                    if !key.valid() {
                        return Err(InvalidEquipmentToken {
                            token: token.clone(),
                        });
                    }
                    let required =
                        amount
                            .checked_mul(quantity)
                            .ok_or_else(|| RequirementOverflow {
                                component: token.clone(),
                            })?;
                    balances.insert(
                        token.clone(),
                        NeedBalance::new(Some(required), observed_stock(&key)),
                    );
                }
                Ok::<_, NeedAllocationError>(balances)
            })
            .transpose()?;
        Ok(NeedAssessment {
            country: country.to_owned(),
            requested_quantity: quantity,
            manpower: manpower_balance,
            equipment,
        })
    }

    /// Reserve the exact declared requirements in the explicit arithmetic
    /// ledger. All positive needs must have known sufficient counts; both
    /// requirement totals must be known. Failure returns the assessment or a
    /// validation error and neither ledger changes. A caller wanting fewer
    /// items must explicitly request a different positive quantity.
    /// The production clock and line progress are not changed.
    pub fn reserve_template_needs(
        &mut self,
        manpower: &mut ObservedManpowerBook,
        country: &str,
        projection: &crate::units::DivisionTemplateRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedReservation, NeedAllocationError> {
        let assessment = self.assess_template_needs(manpower, country, projection, quantity)?;
        self.reserve_assessed_needs(manpower, assessment)
    }

    fn reserve_assessed_needs(
        &mut self,
        manpower: &mut ObservedManpowerBook,
        assessment: NeedAssessment,
    ) -> Result<NeedReservation, NeedAllocationError> {
        if !assessment.can_reserve() {
            return Err(NeedAllocationError::NotFulfillable { assessment });
        }
        // Every positive requirement is now validated as known and <= the
        // current observation. Calculate all exact post-reservation values
        // before mutating either ledger.
        let equipment = assessment
            .equipment
            .as_ref()
            .expect("validated known token map");
        let manpower_after = assessment.manpower.after();
        let equipment_after: BTreeMap<_, _> = equipment
            .iter()
            .map(|(token, balance)| (token.clone(), balance.after()))
            .collect();
        if assessment
            .manpower
            .required
            .is_some_and(|required| required > 0)
        {
            *manpower
                .counts
                .get_mut(&assessment.country)
                .expect("validated manpower observation") =
                manpower_after.expect("validated manpower balance");
        }
        for (token, balance) in equipment {
            if balance.required.is_some_and(|required| required > 0) {
                let key = ProductionKey {
                    country: assessment.country.clone(),
                    equipment: token.clone(),
                };
                *self
                    .stock
                    .get_mut(&key)
                    .expect("validated stock observation") =
                    equipment_after[token].expect("validated stock balance");
            }
        }
        Ok(NeedReservation {
            assessment,
            manpower_after,
            equipment_after,
        })
    }
}

impl ProductionBook {
    /// Assess a separately verified, caller-selected exact-equipment mapping.
    /// The same explicit selection applies to each requested template copy;
    /// no variant is chosen automatically and no availability is inferred.
    pub fn assess_mapped_template_needs(
        &self,
        manpower: &ObservedManpowerBook,
        country: &str,
        mapped: &crate::units::MappedEquipmentRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        self.assess_exact_needs(
            manpower,
            country,
            mapped.source().selected_country_tag,
            mapped.declared_manpower(),
            Some(mapped.exact_need()),
            quantity,
        )
    }

    /// Reserve only the already verified exact equipment IDs from the mapped
    /// declaration and explicit manpower requirement, atomically. There is
    /// no fallback to a category token or to another variant.
    pub fn reserve_mapped_template_needs(
        &mut self,
        manpower: &mut ObservedManpowerBook,
        country: &str,
        mapped: &crate::units::MappedEquipmentRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedReservation, NeedAllocationError> {
        let assessment = self.assess_mapped_template_needs(manpower, country, mapped, quantity)?;
        self.reserve_assessed_needs(manpower, assessment)
    }
}

impl ProductionBook {
    /// Reserve explicit mapped needs in caller order, against only the
    /// touched observed balances. A late error reports its original index and
    /// sequential assessment, with no debit to either live ledger.
    pub(crate) fn reserve_mapped_template_needs_batch<'m, 'a: 'm>(
        &mut self,
        manpower: &mut ObservedManpowerBook,
        requests: impl IntoIterator<
            Item = (
                &'a str,
                &'m crate::units::MappedEquipmentRequirements<'a>,
                u64,
            ),
        >,
    ) -> Result<Vec<NeedReservation>, (usize, NeedAllocationError)> {
        let mut stock_after = BTreeMap::<ProductionKey, u64>::new();
        let mut manpower_after = BTreeMap::<String, u64>::new();
        let mut reservations = Vec::new();
        for (index, (country, mapped, quantity)) in requests.into_iter().enumerate() {
            let assessment = Self::assess_exact_needs_with_observations(
                country,
                mapped.source().selected_country_tag,
                mapped.declared_manpower(),
                Some(mapped.exact_need()),
                quantity,
                |tag| {
                    manpower_after
                        .get(tag)
                        .copied()
                        .or_else(|| manpower.count(tag))
                },
                |key| {
                    stock_after
                        .get(key)
                        .copied()
                        .or_else(|| self.stock_count(key))
                },
            )
            .map_err(|error| (index, error))?;
            if !assessment.can_reserve() {
                return Err((index, NeedAllocationError::NotFulfillable { assessment }));
            }
            let after_manpower = assessment.manpower.after();
            if assessment.manpower.required.is_some_and(|n| n > 0) {
                manpower_after.insert(
                    country.to_owned(),
                    after_manpower.expect("validated manpower observation"),
                );
            }
            let mut after_equipment = BTreeMap::new();
            for (token, balance) in assessment
                .equipment
                .as_ref()
                .expect("validated known token map")
            {
                let after = balance.after();
                if balance.required.is_some_and(|n| n > 0) {
                    stock_after.insert(
                        ProductionKey {
                            country: country.to_owned(),
                            equipment: token.clone(),
                        },
                        after.expect("validated stock observation"),
                    );
                }
                after_equipment.insert(token.clone(), after);
            }
            reservations.push(NeedReservation {
                assessment,
                manpower_after: after_manpower,
                equipment_after: after_equipment,
            });
        }
        // No operation below can fail: every positive debit was established
        // against a known original observation or a prior validated debit.
        for (tag, after) in manpower_after {
            *manpower
                .counts
                .get_mut(&tag)
                .expect("validated manpower observation") = after;
        }
        for (key, after) in stock_after {
            *self
                .stock
                .get_mut(&key)
                .expect("validated stock observation") = after;
        }
        Ok(reservations)
    }
}
// Private validated slice drafts are never exposed to callers. Both standalone
// and synchronized entry points prepare against immutable books and commit
// only when no intervening mutation is possible.
struct PreparedProductionSlice {
    draft_states: Vec<(String, CreditState)>,
    receipt: BookSliceReceipt,
}

struct PreparedConstructionSlice {
    drafts: Vec<(String, CreditState, ConstructionKey, u64)>,
    receipt: ConstructionSliceReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObservedEconomyError {
    ClockMismatch {
        production_hour: u64,
        construction_hour: u64,
    },
    EquipmentBudgetOverflow,
    InsufficientEquipmentBudget {
        available_milli: u64,
        requested_milli: u64,
    },
    Production(ProductionBookError),
    Factory(FactoryAllocationError),
    Construction(ConstructionError),
}

impl std::fmt::Display for ObservedEconomyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ObservedEconomyError {}

#[derive(Debug, PartialEq, Eq)]
pub struct ObservedEconomySliceReceipt {
    pub start_hour: u64,
    pub end_hour: u64,
    pub equipment_budget_before_milli: u64,
    pub equipment_budget_used_milli: u64,
    pub remaining_equipment_budget_milli: u64,
    pub production: BookSliceReceipt,
    pub construction: ConstructionSliceReceipt,
}

/// Synchronized explicit scenario ledger. The equipment credit budget is a
/// separate caller observation from the contained construction budget. Both
/// books advance through the same caller-selected later hour or neither changes.
/// No credit is generated from elapsed time, factory counts, energy, resources
/// or game rules. The contained counts and manpower are scenario observations,
/// not game state. Explicit requirement reservations are separate transactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedEconomyBook {
    production: ProductionBook,
    construction: ConstructionBook,
    manpower: ObservedManpowerBook,
    available_equipment_budget_milli: u64,
}

impl ObservedEconomyBook {
    pub fn new(
        production: ProductionBook,
        construction: ConstructionBook,
        manpower: ObservedManpowerBook,
        observed_equipment_budget_milli: u64,
    ) -> Result<Self, ObservedEconomyError> {
        if production.last_hour() != construction.last_hour() {
            return Err(ObservedEconomyError::ClockMismatch {
                production_hour: production.last_hour(),
                construction_hour: construction.last_hour(),
            });
        }
        Ok(Self {
            production,
            construction,
            manpower,
            available_equipment_budget_milli: observed_equipment_budget_milli,
        })
    }

    pub fn last_hour(&self) -> u64 {
        self.production.last_hour()
    }
    pub fn remaining_equipment_budget_milli(&self) -> u64 {
        self.available_equipment_budget_milli
    }
    pub fn production(&self) -> &ProductionBook {
        &self.production
    }
    pub fn construction(&self) -> &ConstructionBook {
        &self.construction
    }
    pub fn manpower(&self) -> &ObservedManpowerBook {
        &self.manpower
    }

    /// Transaction over both books and the explicit equipment budget. All
    /// allocations and computed draft values for both books are validated
    /// before committing either. No whole-book clone is required; only the
    /// per-line states/receipts and touched counts are drafted.
    pub fn apply_credit_slice(
        &mut self,
        end_hour: u64,
        production_allocations: &[LineCredit<'_>],
        construction_allocations: &[LineCredit<'_>],
    ) -> Result<ObservedEconomySliceReceipt, ObservedEconomyError> {
        let EquipmentCreditBudgetPlan {
            before: equipment_budget_before_milli,
            used: equipment_budget_used_milli,
            remaining: remaining_equipment_budget_milli,
        } = self.prepare_equipment_credit_budget(production_allocations)?;

        let production_draft = self
            .production
            .prepare_slice(end_hour, production_allocations)
            .map_err(ObservedEconomyError::Production)?;
        let construction_draft = self
            .construction
            .prepare_slice(end_hour, construction_allocations)
            .map_err(ObservedEconomyError::Construction)?;
        let start_hour = self.last_hour();
        let production = self.production.commit_slice(production_draft);
        let construction = self.construction.commit_slice(construction_draft);
        self.available_equipment_budget_milli = remaining_equipment_budget_milli;
        Ok(ObservedEconomySliceReceipt {
            start_hour,
            end_hour,
            equipment_budget_before_milli,
            equipment_budget_used_milli,
            remaining_equipment_budget_milli,
            production,
            construction,
        })
    }

    pub fn assess_template_needs(
        &self,
        country: &str,
        projection: &crate::units::DivisionTemplateRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        self.production
            .assess_template_needs(&self.manpower, country, projection, quantity)
    }

    /// Explicit reservation at the current scenario hour, not part of the
    /// credit advance and not a game reinforcement or deployment.
    pub fn reserve_template_needs(
        &mut self,
        country: &str,
        projection: &crate::units::DivisionTemplateRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedReservation, NeedAllocationError> {
        self.production
            .reserve_template_needs(&mut self.manpower, country, projection, quantity)
    }

    pub fn assess_mapped_template_needs(
        &self,
        country: &str,
        mapped: &crate::units::MappedEquipmentRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedAssessment, NeedAllocationError> {
        self.production
            .assess_mapped_template_needs(&self.manpower, country, mapped, quantity)
    }

    pub fn reserve_mapped_template_needs(
        &mut self,
        country: &str,
        mapped: &crate::units::MappedEquipmentRequirements<'_>,
        quantity: u64,
    ) -> Result<NeedReservation, NeedAllocationError> {
        self.production
            .reserve_mapped_template_needs(&mut self.manpower, country, mapped, quantity)
    }
}

impl ObservedEconomyBook {
    /// Reserve explicitly mapped requirements and plan the selected declaration
    /// movements using this scenario's stock and manpower ledgers. The existing
    /// roster transaction validates the entire selection before publishing any
    /// debits. This does not advance the economy, alter construction, or make
    /// the independently advanced planned movement an actual game unit.
    pub fn reserve_and_plan_movement<'a>(
        &mut self,
        units: &'a crate::units::UnitsDataset,
        graph: &crate::navigation::NavigationGraph,
        selections: Vec<crate::units::ReservedUnitMovementSelection<'a, '_>>,
    ) -> Result<crate::units::ReservedUnitMovementRoster<'a>, crate::units::ReservedUnitMovementError>
    {
        crate::units::ReservedUnitMovementRoster::reserve_and_plan(
            units,
            graph,
            selections,
            &mut self.production,
            &mut self.manpower,
        )
    }
}

#[cfg(test)]
mod stock_escrow_tests {
    use super::*;

    fn stock(country: &str, equipment: &str) -> ProductionKey {
        ProductionKey {
            country: country.into(),
            equipment: equipment.into(),
        }
    }

    fn fixture_book(source: u64, destination: u64) -> ProductionBook {
        let mut book = ProductionBook::new(0);
        book.observe_initial_stock(stock("AAA", "item"), source)
            .unwrap();
        book.observe_initial_stock(stock("BBB", "item"), destination)
            .unwrap();
        book
    }

    #[test]
    fn stock_escrow_debits_once_and_exact_terminal_clock_imports_once() {
        let mut book = fixture_book(5, 0);
        let src = stock("AAA", "item");
        let dst = stock("BBB", "item");
        let ticket = book.reserve_stock_escrow(&src, &dst, 3, 0, 2).unwrap();
        assert_eq!(ticket.id(), 1);
        assert_eq!(ticket.quantity(), 3);
        assert_eq!(ticket.source(), &src);
        assert_eq!(ticket.destination(), &dst);
        assert_eq!(ticket.dispatch_hour(), 0);
        assert_eq!(ticket.due_hour(), 2);
        assert_eq!(ticket.source_before(), 5);
        assert_eq!(ticket.source_after(), 2);
        assert_eq!(ticket.destination_at_dispatch(), 0);
        assert_eq!(book.stock_count(&src), Some(2));
        assert_eq!(book.stock_count(&dst), Some(0));
        assert_eq!(book.pending_stock_escrow_count(), 1);
        let before = book.clone();
        assert_eq!(
            book.settle_stock_escrow(&ticket),
            Err(StockTransferError::SettlementClockMismatch { current: 0, due: 2 })
        );
        assert_eq!(book, before);
        book.apply_slice(1, &[]).unwrap();
        book.validate_pending_stock_escrow(&ticket).unwrap();
        assert_eq!(book.stock_count(&dst), Some(0));
        book.apply_slice(2, &[]).unwrap();
        let imported = book.settle_stock_escrow(&ticket).unwrap();
        assert_eq!(imported.quantity, 3);
        assert_eq!(imported.destination_before, 0);
        assert_eq!(imported.destination_after, 3);
        assert_eq!(book.stock_count(&dst), Some(3));
        assert_eq!(book.pending_stock_escrow_count(), 0);
        let before = book.clone();
        assert_eq!(
            book.settle_stock_escrow(&ticket),
            Err(StockTransferError::MissingOrSettledEscrow { id: 1 })
        );
        assert_eq!(book, before);
        let second = book.reserve_stock_escrow(&src, &dst, 1, 2, 3).unwrap();
        assert_eq!(second.id(), 2);
        drop(second);
        assert_eq!(book.stock_count(&src), Some(1));
        assert_eq!(book.stock_count(&dst), Some(3));
        assert_eq!(book.pending_stock_escrow_count(), 1);
    }

    #[test]
    fn stock_escrow_invalid_inputs_and_id_overflow_leave_book_unchanged() {
        let mut book = fixture_book(5, 0);
        let a = stock("AAA", "item");
        let b = stock("BBB", "item");
        let before = book.clone();
        for (src, dst, qty, dispatch, due) in [
            (a.clone(), b.clone(), 0, 0, 1),
            (a.clone(), b.clone(), 6, 0, 1),
            (a.clone(), b.clone(), 1, 1, 2),
            (a.clone(), b.clone(), 1, 0, 0),
            (a.clone(), stock("CCC", "item"), 1, 0, 1),
            (stock("CCC", "item"), b.clone(), 1, 0, 1),
            (a.clone(), a.clone(), 1, 0, 1),
            (a.clone(), stock("BBB", "other"), 1, 0, 1),
            (stock("bad", "item"), b.clone(), 1, 0, 1),
        ] {
            assert!(
                book.reserve_stock_escrow(&src, &dst, qty, dispatch, due)
                    .is_err()
            );
            assert_eq!(book, before);
        }
        book.next_stock_escrow_id = u64::MAX;
        let before = book.clone();
        assert!(matches!(
            book.reserve_stock_escrow(&a, &b, 1, 0, 1),
            Err(StockTransferError::EscrowIdOverflow)
        ));
        assert_eq!(book, before);

        let mut full = fixture_book(1, u64::MAX);
        let before = full.clone();
        assert!(matches!(
            full.reserve_stock_escrow(&a, &b, 1, 0, 1),
            Err(StockTransferError::DestinationOverflow { .. })
        ));
        assert_eq!(full, before);
    }

    #[test]
    fn stock_escrow_foreign_identical_numeric_id_rejected_but_explicit_branch_preserves_witness() {
        let mut first = fixture_book(5, 0);
        let mut foreign = fixture_book(5, 0);
        let src = stock("AAA", "item");
        let dst = stock("BBB", "item");
        let ticket = first.reserve_stock_escrow(&src, &dst, 3, 0, 1).unwrap();
        let foreign_ticket = foreign.reserve_stock_escrow(&src, &dst, 3, 0, 1).unwrap();
        assert_eq!(ticket.id(), foreign_ticket.id());
        assert_eq!(
            foreign.validate_pending_stock_escrow(&ticket),
            Err(StockTransferError::ForeignTicket { id: 1 })
        );
        foreign.apply_slice(1, &[]).unwrap();
        let before = foreign.clone();
        assert_eq!(
            foreign.settle_stock_escrow(&ticket),
            Err(StockTransferError::ForeignTicket { id: 1 })
        );
        assert_eq!(foreign, before);
        let mut branch = first.clone();
        first.apply_slice(1, &[]).unwrap();
        branch.apply_slice(1, &[]).unwrap();
        first.settle_stock_escrow(&ticket).unwrap();
        branch.settle_stock_escrow(&ticket).unwrap();
        assert_eq!(first, branch);
        assert_eq!(first.stock_count(&dst), Some(3));
    }

    #[test]
    fn stock_escrow_destination_overflow_at_import_keeps_pending_for_same_due_hour_retry() {
        let mut book = fixture_book(1, u64::MAX - 1);
        let src = stock("AAA", "item");
        let dst = stock("BBB", "item");
        let other = stock("CCC", "item");
        book.observe_initial_stock(other.clone(), 0).unwrap();
        book.add_line(
            "dest-credit",
            dst.clone(),
            CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
        )
        .unwrap();
        let ticket = book.reserve_stock_escrow(&src, &dst, 1, 0, 1).unwrap();
        book.apply_slice(
            1,
            &[LineCredit {
                line: "dest-credit",
                credit_milli: 1,
            }],
        )
        .unwrap();
        book.validate_pending_stock_escrow(&ticket).unwrap();
        let before = book.clone();
        assert!(matches!(
            book.settle_stock_escrow(&ticket),
            Err(StockTransferError::DestinationOverflow { .. })
        ));
        assert_eq!(book, before);
        assert_eq!(book.pending_stock_escrow_count(), 1);
        // Explicitly reserve another distinct export, freeing one count.
        let second = book.reserve_stock_escrow(&dst, &other, 1, 1, 2).unwrap();
        assert_eq!(second.id(), 2);
        book.settle_stock_escrow(&ticket).unwrap();
        assert_eq!(book.stock_count(&dst), Some(u64::MAX));
        assert_eq!(book.stock_count(&other), Some(0));
        assert_eq!(book.pending_stock_escrow_count(), 1);
    }
}

/// Errors for the explicit stock escrow arithmetic. Route/capacity/endpoint
/// checks belong to the separate transport projection; this ledger does not
/// infer game supply, access, replenishment or province stockpiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockTransferError {
    InvalidKey {
        key: ProductionKey,
    },
    IncompatibleKeys {
        source: ProductionKey,
        destination: ProductionKey,
    },
    ZeroQuantity,
    DispatchClockMismatch {
        current: u64,
        requested: u64,
    },
    InvalidDueHour {
        dispatch: u64,
        due: u64,
    },
    MissingStock {
        key: ProductionKey,
    },
    InsufficientSourceStock {
        key: ProductionKey,
        available: u64,
        requested: u64,
    },
    DestinationOverflow {
        key: ProductionKey,
        available: u64,
        incoming: u64,
    },
    EscrowIdOverflow,
    MissingOrSettledEscrow {
        id: u64,
    },
    ForeignTicket {
        id: u64,
    },
    SettlementClockMismatch {
        current: u64,
        due: u64,
    },
}

impl std::fmt::Display for StockTransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for StockTransferError {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StockEscrowData {
    id: u64,
    source: ProductionKey,
    destination: ProductionKey,
    quantity: u64,
    dispatch_hour: u64,
    due_hour: u64,
    source_before: u64,
    source_after: u64,
    destination_at_dispatch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingStockEscrow {
    data: StockEscrowData,
    // Value equality keeps a scenario's arithmetic state comparable. Actual
    // ticket authority additionally requires Arc::ptr_eq; unrelated books
    // cannot reuse an identical numeric id and metadata.
    witness: std::sync::Arc<()>,
}

/// Non-cloneable token issued only by a validated escrow debit. Transport owns
/// it privately; caller-created hop receipts cannot authorize an import.
/// Clones of an entire explicit book keep its witness for transactional drafts
/// or separate caller-created branches, never for double credit in one book.
#[derive(Debug)]
pub(crate) struct StockEscrowTicket {
    data: StockEscrowData,
    witness: std::sync::Arc<()>,
}

impl StockEscrowTicket {
    pub(crate) fn id(&self) -> u64 {
        self.data.id
    }
    pub(crate) fn quantity(&self) -> u64 {
        self.data.quantity
    }
    pub(crate) fn source(&self) -> &ProductionKey {
        &self.data.source
    }
    pub(crate) fn destination(&self) -> &ProductionKey {
        &self.data.destination
    }
    pub(crate) fn dispatch_hour(&self) -> u64 {
        self.data.dispatch_hour
    }
    pub(crate) fn due_hour(&self) -> u64 {
        self.data.due_hour
    }
    pub(crate) fn source_before(&self) -> u64 {
        self.data.source_before
    }
    pub(crate) fn source_after(&self) -> u64 {
        self.data.source_after
    }
    pub(crate) fn destination_at_dispatch(&self) -> u64 {
        self.data.destination_at_dispatch
    }
}

/// Settlement of one exact scenario stock transfer, not a game import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockImportReceipt {
    pub id: u64,
    pub source: ProductionKey,
    pub destination: ProductionKey,
    pub quantity: u64,
    pub dispatch_hour: u64,
    pub due_hour: u64,
    pub destination_before: u64,
    pub destination_after: u64,
}

impl ProductionBook {
    /// Number of outbound stock debits awaiting their one terminal settlement.
    /// Dropping a transport object never refunds or implicitly credits stock.
    pub fn pending_stock_escrow_count(&self) -> usize {
        self.pending_stock_escrows.len()
    }

    /// Exact positive same-item transfer between distinct explicitly known
    /// country stocks. The source is debited at the current book hour; the
    /// destination count is unchanged until terminal settlement at due_hour.
    /// Route validation, full observed capacity, and endpoint identity are
    /// prerequisites established separately by the transport caller.
    #[cfg(test)]
    pub(crate) fn reserve_stock_escrow(
        &mut self,
        source: &ProductionKey,
        destination: &ProductionKey,
        quantity: u64,
        dispatch_hour: u64,
        due_hour: u64,
    ) -> Result<StockEscrowTicket, StockTransferError> {
        Ok(self
            .prepare_stock_escrow(source, destination, quantity, dispatch_hour, due_hour)?
            .commit())
    }

    /// Validate the debit without changing the book. The returned guard's
    /// exclusive borrow prevents interleaving any mutation or committing the
    /// plan to a different/stale book. Dropping the guard does nothing.
    pub(crate) fn prepare_stock_escrow(
        &mut self,
        source: &ProductionKey,
        destination: &ProductionKey,
        quantity: u64,
        dispatch_hour: u64,
        due_hour: u64,
    ) -> Result<PreparedStockEscrow<'_>, StockTransferError> {
        use StockTransferError::*;
        for key in [source, destination] {
            if !key.valid() {
                return Err(InvalidKey { key: key.clone() });
            }
        }
        if source.country == destination.country || source.equipment != destination.equipment {
            return Err(IncompatibleKeys {
                source: source.clone(),
                destination: destination.clone(),
            });
        }
        if quantity == 0 {
            return Err(ZeroQuantity);
        }
        if dispatch_hour != self.hour {
            return Err(DispatchClockMismatch {
                current: self.hour,
                requested: dispatch_hour,
            });
        }
        if due_hour <= dispatch_hour {
            return Err(InvalidDueHour {
                dispatch: dispatch_hour,
                due: due_hour,
            });
        }
        let source_before = self.stock_count(source).ok_or_else(|| MissingStock {
            key: source.clone(),
        })?;
        let destination_at_dispatch =
            self.stock_count(destination).ok_or_else(|| MissingStock {
                key: destination.clone(),
            })?;
        let source_after =
            source_before
                .checked_sub(quantity)
                .ok_or_else(|| InsufficientSourceStock {
                    key: source.clone(),
                    available: source_before,
                    requested: quantity,
                })?;
        // Validate the observed receiver at dispatch as well as again at
        // terminal arrival, since later explicit credits can fill its count.
        destination_at_dispatch
            .checked_add(quantity)
            .ok_or_else(|| DestinationOverflow {
                key: destination.clone(),
                available: destination_at_dispatch,
                incoming: quantity,
            })?;
        let id = self.next_stock_escrow_id;
        let next_id = id.checked_add(1).ok_or(EscrowIdOverflow)?;
        let data = StockEscrowData {
            id,
            source: source.clone(),
            destination: destination.clone(),
            quantity,
            dispatch_hour,
            due_hour,
            source_before,
            source_after,
            destination_at_dispatch,
        };
        let witness = std::sync::Arc::new(());
        let ticket = StockEscrowTicket {
            data: data.clone(),
            witness: witness.clone(),
        };
        Ok(PreparedStockEscrow {
            book: self,
            ticket,
            pending: PendingStockEscrow { data, witness },
            next_id,
        })
    }

    /// Check only pending identity and exact immutable metadata, permitting
    /// transport to verify an in-transit ticket without crediting anything or
    /// requiring that the receiver's final-time state is already available.
    pub(crate) fn validate_pending_stock_escrow(
        &self,
        ticket: &StockEscrowTicket,
    ) -> Result<(), StockTransferError> {
        let id = ticket.id();
        let pending = self
            .pending_stock_escrows
            .get(&id)
            .ok_or(StockTransferError::MissingOrSettledEscrow { id })?;
        if !std::sync::Arc::ptr_eq(&pending.witness, &ticket.witness) || pending.data != ticket.data
        {
            return Err(StockTransferError::ForeignTicket { id });
        }
        Ok(())
    }

    /// Import only on behalf of the transport's validated terminal receipt.
    /// The caller must explicitly align the book's hour to the exact due
    /// hour; no late credit/backdate is inferred. A capacity or stock
    /// overflow leaves the escrow pending, permitting same-hour retry.
    /// A successful import removes the pending ticket permanently.
    #[cfg(test)]
    pub(crate) fn settle_stock_escrow(
        &mut self,
        ticket: &StockEscrowTicket,
    ) -> Result<StockImportReceipt, StockTransferError> {
        Ok(self.prepare_stock_import(ticket)?.commit())
    }

    /// Prepare an exact terminal import on the originating book. This guard
    /// holds its exclusive borrow until commit or drop, so the validated
    /// receiver count, hour and pending escrow cannot change in between.
    pub(crate) fn prepare_stock_import(
        &mut self,
        ticket: &StockEscrowTicket,
    ) -> Result<PreparedStockImport<'_>, StockTransferError> {
        use StockTransferError::*;
        self.validate_pending_stock_escrow(ticket)?;
        if self.hour != ticket.due_hour() {
            return Err(SettlementClockMismatch {
                current: self.hour,
                due: ticket.due_hour(),
            });
        }
        let destination = ticket.destination();
        let destination_before = self.stock_count(destination).ok_or_else(|| MissingStock {
            key: destination.clone(),
        })?;
        let destination_after = destination_before
            .checked_add(ticket.quantity())
            .ok_or_else(|| DestinationOverflow {
                key: destination.clone(),
                available: destination_before,
                incoming: ticket.quantity(),
            })?;
        let receipt = StockImportReceipt {
            id: ticket.id(),
            source: ticket.source().clone(),
            destination: destination.clone(),
            quantity: ticket.quantity(),
            dispatch_hour: ticket.dispatch_hour(),
            due_hour: ticket.due_hour(),
            destination_before,
            destination_after,
        };
        Ok(PreparedStockImport {
            book: self,
            receipt,
        })
    }
}

#[cfg(test)]
mod prepared_stock_guard_tests {
    use super::*;

    #[test]
    fn prepared_stock_guards_drop_without_mutation_and_commit_once() {
        let mut book = ProductionBook::new(0);
        let source = ProductionKey {
            country: "AAA".into(),
            equipment: "item".into(),
        };
        let destination = ProductionKey {
            country: "BBB".into(),
            equipment: "item".into(),
        };
        book.observe_initial_stock(source.clone(), 5).unwrap();
        book.observe_initial_stock(destination.clone(), 0).unwrap();
        let before = book.clone();
        let draft = book
            .prepare_stock_escrow(&source, &destination, 3, 0, 1)
            .unwrap();
        assert_eq!(draft.ticket().id(), 1);
        assert_eq!(draft.ticket().source_after(), 2);
        drop(draft);
        assert_eq!(book, before);
        let ticket = book
            .prepare_stock_escrow(&source, &destination, 3, 0, 1)
            .unwrap()
            .commit();
        assert_eq!(ticket.id(), 1);
        assert_eq!(book.stock_count(&source), Some(2));
        assert_eq!(book.stock_count(&destination), Some(0));
        assert_eq!(book.pending_stock_escrow_count(), 1);
        book.apply_slice(1, &[]).unwrap();
        let before = book.clone();
        let draft = book.prepare_stock_import(&ticket).unwrap();
        drop(draft);
        assert_eq!(book, before);
        let receipt = book.prepare_stock_import(&ticket).unwrap().commit();
        assert_eq!(receipt.destination_after, 3);
        assert_eq!(book.pending_stock_escrow_count(), 0);
        assert!(matches!(
            book.prepare_stock_import(&ticket),
            Err(StockTransferError::MissingOrSettledEscrow { id: 1 })
        ));
    }
}

/// An already validated export debit, tied to a single book by its exclusive
/// borrow. Its fields cannot be constructed by the transport caller.
pub(crate) struct PreparedStockEscrow<'a> {
    book: &'a mut ProductionBook,
    ticket: StockEscrowTicket,
    pending: PendingStockEscrow,
    next_id: u64,
}
impl PreparedStockEscrow<'_> {
    pub(crate) fn ticket(&self) -> &StockEscrowTicket {
        &self.ticket
    }

    /// Infallible accounting commit. No validated inputs can have changed.
    pub(crate) fn commit(self) -> StockEscrowTicket {
        let Self {
            book,
            ticket,
            pending,
            next_id,
        } = self;
        *book
            .stock
            .get_mut(ticket.source())
            .expect("validated source stock") = ticket.source_after();
        book.pending_stock_escrows.insert(ticket.id(), pending);
        book.next_stock_escrow_id = next_id;
        ticket
    }
}

/// An already validated import credit on the same exclusive book borrow.
pub(crate) struct PreparedStockImport<'a> {
    book: &'a mut ProductionBook,
    receipt: StockImportReceipt,
}
impl PreparedStockImport<'_> {
    pub(crate) fn commit(self) -> StockImportReceipt {
        let Self { book, receipt } = self;
        *book
            .stock
            .get_mut(&receipt.destination)
            .expect("validated destination stock") = receipt.destination_after;
        book.pending_stock_escrows.remove(&receipt.id);
        receipt
    }
}

impl ObservedEconomyBook {
    /// Dispatch an exact explicit rail cargo reservation at this synchronized
    /// economy hour. The existing transport projection verifies the rail
    /// route, observed capacity and supplied endpoint owner facts. It cannot
    /// advance either economy clock or alter the other ledgers.
    pub fn dispatch_rail_equipment_transfer(
        &mut self,
        capacity: &mut crate::logistics::SupplyCapacityLedger<'_>,
        world: &crate::runtime::RuntimeWorld,
        source: &ProductionKey,
        destination: &ProductionKey,
        quantity: u64,
        route: &[u32],
        travel_hours: &[u64],
    ) -> Result<crate::logistics::StockRailShipment, crate::logistics::StockRailError> {
        let dispatch_hour = self.last_hour();
        capacity.dispatch_equipment_transfer(
            world,
            &mut self.production,
            source,
            destination,
            quantity,
            route,
            travel_hours,
            dispatch_hour,
        )
    }

    /// Advance the separately clocked explicit route projection. Intermediate
    /// receipts never credit counts. A terminal import requires the caller
    /// to have explicitly advanced this synchronized book to the exact due
    /// hour; this method does not silently advance economy or construction.
    pub fn advance_rail_shipment(
        &mut self,
        shipment: &mut crate::logistics::StockRailShipment,
        world: &crate::runtime::RuntimeWorld,
        horizon: u64,
        max_arrivals: usize,
    ) -> Result<crate::logistics::StockRailBatch, crate::logistics::StockRailError> {
        shipment.advance_budgeted(world, &mut self.production, horizon, max_arrivals)
    }
}

/// The caller chooses the arithmetic cost source separately from research
/// declaration evidence. Neither choice establishes actual production cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResearchLineCost {
    CatalogRaw,
    CallerObservedEffective { unit_cost_milli: u64 },
}

/// Persistent evidence captured when an explicit credit line is registered.
/// It describes a canonical researched observation and the exact direct
/// technology token, plus a separately verified direct variant/archetype
/// relation. It is not an ongoing eligibility gate, a game unlock, or a
/// declaration that the item is actually buildable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchLineEvidence {
    pub country: String,
    pub technology: String,
    pub technology_source: String,
    pub declaration_path: [usize; 4],
    pub equipment: String,
    pub equipment_source: String,
    pub equipment_path: [usize; 2],
    pub archetype: String,
    pub archetype_source: String,
    pub archetype_path: [usize; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResearchLineResolutionIssue {
    MissingDefinition,
    AmbiguousDefinition { count: usize },
    InvalidSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResearchLineError {
    Projection(crate::tech_rules::ResearchEquipmentProjectionError),
    NotDirectlyDeclared {
        technology: String,
        equipment: String,
    },
    UnresolvedEquipment {
        equipment: String,
        issue: ResearchLineResolutionIssue,
    },
    VariantIdentity(crate::units::EquipmentIdentityError),
    ProvenanceMismatch,
    Cost(CreditProgressError),
    Line(ProductionBookError),
}

impl std::fmt::Display for ResearchLineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ResearchLineError {}

impl ProductionBook {
    /// Register a caller-selected exact variant only after freshly validating
    /// the same raw catalog and matching country's canonical researched fact.
    /// The technology must directly declare that exact token, not its category
    /// or another variant. The raw direct equipment source and independently
    /// checked variant/archetype relation must agree in exact identity and
    /// source path. No parent cost, unlock, inheritance, DLC or buildability is
    /// inferred. Initial stock remains unknown until explicitly observed, just
    /// like an ordinary credit line.
    pub fn add_line_from_researched_declaration(
        &mut self,
        name: &str,
        key: ProductionKey,
        catalog: &Catalog,
        technology_id: &str,
        facts: &crate::triggers::TriggerFacts,
        cost: ResearchLineCost,
    ) -> Result<(), ResearchLineError> {
        use crate::tech_rules::{
            DirectEquipmentResolution, project_researched_equipment_declarations,
        };
        use ResearchLineError::*;
        let projection =
            project_researched_equipment_declarations(catalog, &key.country, technology_id, facts)
                .map_err(Projection)?;
        let item = projection
            .direct_items
            .as_ref()
            .and_then(|items| items.iter().find(|item| item.token == key.equipment))
            .ok_or_else(|| NotDirectlyDeclared {
                technology: technology_id.to_owned(),
                equipment: key.equipment.clone(),
            })?;
        let (definition, source_path) = match item.equipment {
            DirectEquipmentResolution::Exact {
                definition,
                source_path,
            } => (definition, source_path),
            other => {
                let issue = match other {
                    DirectEquipmentResolution::MissingDefinition => {
                        ResearchLineResolutionIssue::MissingDefinition
                    }
                    DirectEquipmentResolution::AmbiguousDefinition { count } => {
                        ResearchLineResolutionIssue::AmbiguousDefinition { count }
                    }
                    DirectEquipmentResolution::InvalidSource => {
                        ResearchLineResolutionIssue::InvalidSource
                    }
                    DirectEquipmentResolution::Exact { .. } => unreachable!(),
                };
                return Err(UnresolvedEquipment {
                    equipment: key.equipment.clone(),
                    issue,
                });
            }
        };
        let identity = crate::units::declared_equipment_archetype(catalog, &key.equipment)
            .map_err(VariantIdentity)?;
        if identity.variant.id != key.equipment
            || identity.variant.source_path != source_path
            || identity.variant.ast_path != [definition.outer, definition.inner]
            || definition.id != key.equipment
        {
            return Err(ProvenanceMismatch);
        }
        let evidence = ResearchLineEvidence {
            country: key.country.clone(),
            technology: projection.technology.id.clone(),
            technology_source: projection.technology_source.to_owned(),
            declaration_path: item.raw_path,
            equipment: identity.variant.id.to_owned(),
            equipment_source: identity.variant.source_path.to_owned(),
            equipment_path: identity.variant.ast_path,
            archetype: identity.archetype.id.to_owned(),
            archetype_source: identity.archetype.source_path.to_owned(),
            archetype_path: identity.archetype.ast_path,
        };
        let progress = match cost {
            ResearchLineCost::CatalogRaw => {
                CreditProgress::from_catalog_equipment_cost(catalog, &key.equipment, self.hour)
            }
            ResearchLineCost::CallerObservedEffective { unit_cost_milli } => {
                CreditProgress::from_observed_effective_cost(unit_cost_milli, self.hour)
            }
        }
        .map_err(Cost)?;
        self.add_line_with_evidence(name, key, progress, Some(evidence))
            .map_err(Line)
    }

    /// Read-only provenance captured by this optional registration path, if
    /// present. Ordinary caller-observed lines have no research evidence.
    pub fn line_research_declaration(&self, name: &str) -> Option<&ResearchLineEvidence> {
        self.lines.get(name)?.research_declaration.as_ref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProductionFactoryKind {
    Military,
    Naval,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FactoryPoolKey {
    pub country: String,
    pub kind: ProductionFactoryKind,
}

/// A snapshot of an explicitly observed country factory count and a separate
/// caller-supplied usable subset. The latter is never derived from buildings,
/// ownership, occupation or the observed count itself. Missing counts cannot
/// create a pool, even if the caller wants to allocate zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedFactoryPool {
    key: FactoryPoolKey,
    observed_count: u32,
    usable_count: u32,
}

impl ObservedFactoryPool {
    pub fn from_country_facts(
        country: &str,
        facts: &crate::triggers::TriggerFacts,
        kind: ProductionFactoryKind,
        caller_observed_usable: u32,
    ) -> Result<Self, FactoryAllocationError> {
        use crate::triggers::Scope;
        use FactoryAllocationError::*;
        if !valid_need_country(country) {
            return Err(InvalidCountry {
                country: country.to_owned(),
            });
        }
        if facts.scope != Scope::Country || facts.country.tag.as_deref() != Some(country) {
            return Err(CountryScopeMismatch {
                requested: country.to_owned(),
                observed: facts.country.tag.clone(),
                scope: facts.scope,
            });
        }
        let key = FactoryPoolKey {
            country: country.to_owned(),
            kind,
        };
        let observed_count = match kind {
            ProductionFactoryKind::Military => facts.country.military_factories,
            ProductionFactoryKind::Naval => facts.country.naval_factories,
        }
        .ok_or_else(|| UnknownObservedCount { key: key.clone() })?;
        if caller_observed_usable > observed_count {
            return Err(UsableExceedsObserved {
                key,
                observed: observed_count,
                usable: caller_observed_usable,
            });
        }
        Ok(Self {
            key,
            observed_count,
            usable_count: caller_observed_usable,
        })
    }

    pub fn key(&self) -> &FactoryPoolKey {
        &self.key
    }
    pub fn observed_count(&self) -> u32 {
        self.observed_count
    }
    pub fn usable_count(&self) -> u32 {
        self.usable_count
    }
}

/// The category and count are explicitly selected by the caller; equipment
/// identity is not used to infer a category or a real assignment rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineFactoryAllocation<'a> {
    pub line: &'a str,
    pub kind: ProductionFactoryKind,
    pub assigned: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactoryPoolUsage {
    pub observed_count: u32,
    pub usable_count: u32,
    pub assigned_count: u32,
    pub unassigned_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineFactoryUsage {
    pub pool: FactoryPoolKey,
    pub assigned: u32,
    pub credit_milli: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FactoryCreditSliceReceipt {
    pub pools: BTreeMap<FactoryPoolKey, FactoryPoolUsage>,
    pub lines: BTreeMap<String, LineFactoryUsage>,
    pub production: BookSliceReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactoryAllocationError {
    InvalidCountry {
        country: String,
    },
    CountryScopeMismatch {
        requested: String,
        observed: Option<String>,
        scope: crate::triggers::Scope,
    },
    UnknownObservedCount {
        key: FactoryPoolKey,
    },
    UsableExceedsObserved {
        key: FactoryPoolKey,
        observed: u32,
        usable: u32,
    },
    DuplicatePool {
        key: FactoryPoolKey,
    },
    UnknownLine {
        line: String,
    },
    DuplicateAllocation {
        line: String,
    },
    MissingAllocation {
        line: String,
    },
    MissingPool {
        key: FactoryPoolKey,
    },
    AssignedOverflow {
        key: FactoryPoolKey,
    },
    AssignedExceedsUsable {
        key: FactoryPoolKey,
        assigned: u32,
        usable: u32,
    },
    PositiveCreditWithoutFactories {
        line: String,
    },
    Production(ProductionBookError),
}

impl std::fmt::Display for FactoryAllocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FactoryAllocationError {}

impl ProductionBook {
    /// Check explicit simultaneous factory assignments for one caller-selected
    /// credit slice. Pool country comes from the existing exact line key,
    /// category comes solely from the allocation. Every active line requires a
    /// unique allocation and corresponding observed pool (also for zero), and
    /// every pool's assigned sum must fit its independently supplied usable
    /// subset. Positive caller credit requires a positive assignment.
    ///
    /// The count does not calculate or limit the amount of positive credit;
    /// observed zero credit on positive assignment is valid. No rates, factory
    /// efficiency, output, working-capacity inference or game category
    /// selection are modeled. Pools are supplied explicitly for this slice,
    /// are neither consumed nor carried automatically. All checks happen before
    /// committing the existing production draft; no whole-book clone.
    pub fn apply_observed_factory_credit_slice(
        &mut self,
        end_hour: u64,
        observed_pools: &[ObservedFactoryPool],
        allocations: &[LineFactoryAllocation<'_>],
        credits: &[LineCredit<'_>],
    ) -> Result<FactoryCreditSliceReceipt, FactoryAllocationError> {
        let prepared = self.prepare_observed_factory_credit_slice(
            end_hour,
            observed_pools,
            allocations,
            credits,
        )?;
        Ok(self.commit_observed_factory_credit_slice(prepared))
    }

    fn prepare_observed_factory_credit_slice(
        &self,
        end_hour: u64,
        observed_pools: &[ObservedFactoryPool],
        allocations: &[LineFactoryAllocation<'_>],
        credits: &[LineCredit<'_>],
    ) -> Result<PreparedFactoryCreditSlice, FactoryAllocationError> {
        use FactoryAllocationError::*;
        let mut pools = BTreeMap::new();
        for observed in observed_pools {
            let usage = FactoryPoolUsage {
                observed_count: observed.observed_count,
                usable_count: observed.usable_count,
                assigned_count: 0,
                unassigned_count: observed.usable_count,
            };
            if pools.insert(observed.key.clone(), usage).is_some() {
                return Err(DuplicatePool {
                    key: observed.key.clone(),
                });
            }
        }
        let mut lines = BTreeMap::new();
        for &allocation in allocations {
            let line = self.lines.get(allocation.line).ok_or_else(|| UnknownLine {
                line: allocation.line.to_owned(),
            })?;
            if lines.contains_key(allocation.line) {
                return Err(DuplicateAllocation {
                    line: allocation.line.to_owned(),
                });
            }
            let key = FactoryPoolKey {
                country: line.key.country.clone(),
                kind: allocation.kind,
            };
            let usage = pools
                .get_mut(&key)
                .ok_or_else(|| MissingPool { key: key.clone() })?;
            let new_assigned = usage
                .assigned_count
                .checked_add(allocation.assigned)
                .ok_or_else(|| AssignedOverflow { key: key.clone() })?;
            if new_assigned > usage.usable_count {
                return Err(AssignedExceedsUsable {
                    key,
                    assigned: new_assigned,
                    usable: usage.usable_count,
                });
            }
            usage.assigned_count = new_assigned;
            usage.unassigned_count = usage.usable_count - new_assigned;
            lines.insert(
                allocation.line.to_owned(),
                LineFactoryUsage {
                    pool: key,
                    assigned: allocation.assigned,
                    credit_milli: 0,
                },
            );
        }
        for name in self.lines.keys() {
            if !lines.contains_key(name) {
                return Err(MissingAllocation { line: name.clone() });
            }
        }
        // Existing immutable draft validates exact credit rows, time,
        // arithmetic, known counts and all stock overflow before any commit.
        let prepared = self.prepare_slice(end_hour, credits).map_err(Production)?;
        for (name, receipt) in &prepared.receipt.lines {
            let usage = lines.get_mut(name).expect("validated line allocation");
            if usage.assigned == 0 && receipt.credit_milli > 0 {
                return Err(PositiveCreditWithoutFactories { line: name.clone() });
            }
            usage.credit_milli = receipt.credit_milli;
        }
        Ok(PreparedFactoryCreditSlice {
            pools,
            lines,
            production: prepared,
        })
    }

    /// Only commits a draft prepared on this same unmodified book.
    fn commit_observed_factory_credit_slice(
        &mut self,
        prepared: PreparedFactoryCreditSlice,
    ) -> FactoryCreditSliceReceipt {
        FactoryCreditSliceReceipt {
            pools: prepared.pools,
            lines: prepared.lines,
            production: self.commit_slice(prepared.production),
        }
    }
}

/// Private immutable factory+production draft; no stock, clocks or count
/// observations change until its owning book explicitly commits.
struct PreparedFactoryCreditSlice {
    pools: BTreeMap<FactoryPoolKey, FactoryPoolUsage>,
    lines: BTreeMap<String, LineFactoryUsage>,
    production: PreparedProductionSlice,
}

struct EquipmentCreditBudgetPlan {
    before: u64,
    used: u64,
    remaining: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ObservedEconomyFactorySliceReceipt {
    pub start_hour: u64,
    pub end_hour: u64,
    pub equipment_budget_before_milli: u64,
    pub equipment_budget_used_milli: u64,
    pub remaining_equipment_budget_milli: u64,
    pub factory: FactoryCreditSliceReceipt,
    pub construction: ConstructionSliceReceipt,
}

impl ObservedEconomyBook {
    fn prepare_equipment_credit_budget(
        &self,
        production_allocations: &[LineCredit<'_>],
    ) -> Result<EquipmentCreditBudgetPlan, ObservedEconomyError> {
        let before = self.available_equipment_budget_milli;
        let used = production_allocations
            .iter()
            .try_fold(0u64, |total, allocation| {
                total.checked_add(allocation.credit_milli)
            })
            .ok_or(ObservedEconomyError::EquipmentBudgetOverflow)?;
        let remaining =
            before
                .checked_sub(used)
                .ok_or(ObservedEconomyError::InsufficientEquipmentBudget {
                    available_milli: before,
                    requested_milli: used,
                })?;
        Ok(EquipmentCreditBudgetPlan {
            before,
            used,
            remaining,
        })
    }

    /// Advance both scenario books and separate explicit equipment/construction
    /// budgets as one transaction after additionally validating the caller's
    /// observed usable factory pools and exact line assignments. All three
    /// drafts are validated without mutation before either book commits.
    ///
    /// Pools are observations for this slice, not durable state. Caller
    /// credits remain independent of time, assigned count, efficiency and
    /// actual factory work; no game output or category selection is inferred.
    /// No consumption/reservation of manpower or stock beyond explicit
    /// arithmetic production follows from factory assignment.
    pub fn apply_observed_factory_credit_slice(
        &mut self,
        end_hour: u64,
        observed_pools: &[ObservedFactoryPool],
        factory_allocations: &[LineFactoryAllocation<'_>],
        production_credits: &[LineCredit<'_>],
        construction_credits: &[LineCredit<'_>],
    ) -> Result<ObservedEconomyFactorySliceReceipt, ObservedEconomyError> {
        let EquipmentCreditBudgetPlan {
            before: equipment_budget_before_milli,
            used: equipment_budget_used_milli,
            remaining: remaining_equipment_budget_milli,
        } = self.prepare_equipment_credit_budget(production_credits)?;
        let factory_draft = self
            .production
            .prepare_observed_factory_credit_slice(
                end_hour,
                observed_pools,
                factory_allocations,
                production_credits,
            )
            .map_err(ObservedEconomyError::Factory)?;
        let construction_draft = self
            .construction
            .prepare_slice(end_hour, construction_credits)
            .map_err(ObservedEconomyError::Construction)?;
        let start_hour = self.last_hour();
        let factory = self
            .production
            .commit_observed_factory_credit_slice(factory_draft);
        let construction = self.construction.commit_slice(construction_draft);
        self.available_equipment_budget_milli = remaining_equipment_budget_milli;
        Ok(ObservedEconomyFactorySliceReceipt {
            start_hour,
            end_hour,
            equipment_budget_before_milli,
            equipment_budget_used_milli,
            remaining_equipment_budget_milli,
            factory,
            construction,
        })
    }
}
#[cfg(test)]
mod sparse_need_batch_tests {
    use super::*;
    use crate::{
        country::{CountryDataset, read_country_snapshot},
        history::Date,
        units::*,
    };

    #[test]
    fn sparse_batch_matches_ordered_single_reservations_and_rolls_back_late_failure() {
        let mut countries = CountryDataset::default();
        countries.snapshots.insert(
            "AAA".into(),
            read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
        );
        let mut units = UnitsDataset::default();
        units.history.insert("chosen".into(), parse_history_file("chosen.txt".into(),"division_template={name=A regiments={one={x=0 y=0}}} division_template={name=Z regiments={zero={x=0 y=0}}} units={division={location=1 division_template=A} division={location=1 division_template=Z}}").unwrap());
        units.definition_files.insert(
            "one".into(),
            parse_definitions_file(
                "common/units/one.txt".into(),
                "sub_units={one={manpower=10 need={base=7}} zero={manpower=0 need={unused=0}}}",
            )
            .unwrap(),
        );
        units.definitions_attempted = 1;
        let OobResolution::Projected(oob) =
            units.project_country_oob(&countries, "AAA", OobCommand::Oob, "chosen")
        else {
            panic!()
        };
        let placements = oob.project_division_placements([1]);
        let a = units
            .project_template_requirements(&placements.placements()[0])
            .unwrap();
        let z = units
            .project_template_requirements(&placements.placements()[1])
            .unwrap();
        let cat = Catalog::from_text(
            Kind::Equipment,
            "equipment.txt",
            "equipments={base={is_archetype=yes} v0={archetype=base} v1={archetype=base}}",
        );
        let a = a
            .map_exact_equipment_needs(
                &cat,
                &[
                    EquipmentNeedSelection {
                        need_key: "base",
                        equipment_id: "v0",
                        quantity: 3,
                    },
                    EquipmentNeedSelection {
                        need_key: "base",
                        equipment_id: "v1",
                        quantity: 4,
                    },
                ],
            )
            .unwrap();
        let z = z.map_exact_equipment_needs(&cat, &[]).unwrap();
        let mut book = ProductionBook::new(5);
        let key = |equipment: &str| ProductionKey {
            country: "AAA".into(),
            equipment: equipment.into(),
        };
        book.observe_initial_stock(key("v0"), 6).unwrap();
        book.observe_initial_stock(key("v1"), 8).unwrap();
        for i in 0..100 {
            book.observe_initial_stock(key(&format!("unrelated_{i}")), i)
                .unwrap();
        }
        book.add_line(
            "untouched",
            key("v0"),
            CreditProgress::from_observed_effective_cost(9, 5).unwrap(),
        )
        .unwrap();
        let sender = ProductionKey {
            country: "BBB".into(),
            equipment: "pending".into(),
        };
        let receiver = ProductionKey {
            country: "CCC".into(),
            equipment: "pending".into(),
        };
        book.observe_initial_stock(sender.clone(), 10).unwrap();
        book.observe_initial_stock(receiver.clone(), 0).unwrap();
        let ticket = book
            .reserve_stock_escrow(&sender, &receiver, 2, 5, 9)
            .unwrap();
        let mut men = ObservedManpowerBook::default();
        men.observe_initial("AAA", 20).unwrap();
        men.observe_initial("BBB", 77).unwrap();
        let before = (book.clone(), men.clone());
        let requests = [("AAA", &a, 1), ("AAA", &z, 1), ("AAA", &a, 1)];
        let mut singles = before.clone();
        let expected: Vec<_> = requests
            .iter()
            .map(|&(country, mapping, count)| {
                singles
                    .0
                    .reserve_mapped_template_needs(&mut singles.1, country, mapping, count)
                    .unwrap()
            })
            .collect();
        let last_error = singles
            .0
            .reserve_mapped_template_needs(&mut singles.1, "AAA", &a, 1)
            .unwrap_err();
        assert_eq!(
            book.reserve_mapped_template_needs_batch(
                &mut men,
                requests.into_iter().chain([("AAA", &a, 1)])
            ),
            Err((3, last_error))
        );
        assert_eq!((book.clone(), men.clone()), before);
        assert_eq!(
            book.reserve_mapped_template_needs_batch(&mut men, requests)
                .unwrap(),
            expected
        );
        assert_eq!((book.clone(), men.clone()), singles);
        assert_eq!(book.last_hour(), 5);
        assert_eq!(book.pending_stock_escrow_count(), 1);
        book.validate_pending_stock_escrow(&ticket).unwrap();
        assert_eq!(men.count("BBB"), Some(77));
        let mut absent = ProductionBook::new(5);
        let mut absent_men = ObservedManpowerBook::default();
        let result = absent
            .reserve_mapped_template_needs_batch(&mut absent_men, [("AAA", &z, 1)])
            .unwrap();
        assert_eq!(result[0].manpower_after, None);
        assert_eq!(absent_men.count("AAA"), None);
        assert_eq!(absent.stock_count(&key("unused")), None);
    }
}
