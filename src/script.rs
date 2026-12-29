//! Structural reader for Clausewitz-style text; this does not evaluate game effects.
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Debug, PartialEq, Eq)]
pub enum Value {
    Atom(String),
    Block(Vec<Entry>),
    Tagged(String, Vec<Entry>),
}
#[derive(Debug, PartialEq, Eq)]
pub enum Entry {
    Bare(Value),
    Assign {
        key: String,
        op: String,
        value: Value,
    },
}
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Atom(String),
    Open,
    Close,
    Op(String),
}
fn lex(text: &str) -> Result<Vec<(Token, usize)>, String> {
    let mut out = Vec::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut line = 1;
    while let Some(c) = chars.next() {
        let start = line;
        let tok = match c {
            '\n' => {
                line += 1;
                continue;
            }
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    line += 1;
                }
                continue;
            }
            c if c.is_whitespace() => continue,
            '#' => {
                while chars.peek().is_some_and(|&n| n != '\n' && n != '\r') {
                    chars.next();
                }
                continue;
            }
            '{' => Token::Open,
            '}' => Token::Close,
            '"' => {
                let mut val = String::new();
                let mut closed = false;
                while let Some(n) = chars.next() {
                    if n == '\n' || (n == '\r' && chars.peek() != Some(&'\n')) {
                        line += 1;
                    }
                    match n {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' if matches!(chars.peek(), Some('"' | '\\')) => {
                            val.push(chars.next().unwrap());
                        }
                        _ => val.push(n),
                    }
                }
                if !closed {
                    return Err(format!("line {start}: unterminated quoted string"));
                }
                Token::Atom(val)
            }
            '=' | '<' | '>' => {
                let mut op = String::from(c);
                if chars.peek() == Some(&'=') {
                    op.push(chars.next().unwrap());
                }
                Token::Op(op)
            }
            '!' | '?' | '+' | '-' if chars.peek() == Some(&'=') => {
                let mut op = String::from(c);
                op.push(chars.next().unwrap());
                Token::Op(op)
            }
            c => {
                let mut atom = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || matches!(n, '#' | '{' | '}' | '=' | '<' | '>' | '"') {
                        break;
                    }
                    if matches!(n, '!' | '?' | '+' | '-') {
                        let mut look = chars.clone();
                        look.next();
                        if look.peek() == Some(&'=') {
                            break;
                        }
                    }
                    atom.push(chars.next().unwrap());
                }
                Token::Atom(atom)
            }
        };
        out.push((tok, start));
    }
    Ok(out)
}
const MAX_DEPTH: usize = 256;

// Hold incomplete blocks on the heap so deeply nested inputs cannot exhaust
// the parser's call stack. Keep the depth cap for downstream AST consumers.
struct BlockFrame {
    parent: Vec<Entry>,
    assignment: Option<(String, String)>,
    tag: Option<String>,
    line: usize,
}

fn entry(assignment: Option<(String, String)>, value: Value) -> Entry {
    match assignment {
        Some((key, op)) => Entry::Assign { key, op, value },
        None => Entry::Bare(value),
    }
}

pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut tokens = lex(text)?.into_iter().peekable();
    let mut blocks: Vec<BlockFrame> = Vec::new();
    let mut entries = Vec::new();
    while let Some((token, line)) = tokens.next() {
        let (assignment, value, line) = match token {
            Token::Close => {
                let Some(frame) = blocks.pop() else {
                    return Err(format!("line {line}: unexpected closing brace"));
                };
                let value = match frame.tag {
                    Some(tag) => Value::Tagged(tag, entries),
                    None => Value::Block(entries),
                };
                entries = frame.parent;
                entries.push(entry(frame.assignment, value));
                continue;
            }
            Token::Op(_) => return Err(format!("line {line}: operator without left operand")),
            Token::Atom(key) if matches!(tokens.peek(), Some((Token::Op(_), _))) => {
                let Some((Token::Op(op), op_line)) = tokens.next() else {
                    unreachable!()
                };
                let Some((value, value_line)) = tokens.next() else {
                    return Err(format!("line {op_line}: expected scalar or block"));
                };
                (Some((key, op)), value, value_line)
            }
            other => (None, other, line),
        };
        let (tag, open_line) = match value {
            Token::Open => (None, line),
            Token::Atom(atom) if matches!(tokens.peek(), Some((Token::Open, _))) => {
                (Some(atom), tokens.next().unwrap().1)
            }
            Token::Atom(atom) => {
                entries.push(entry(assignment, Value::Atom(atom)));
                continue;
            }
            _ => return Err(format!("line {line}: expected scalar or block")),
        };
        if blocks.len() >= MAX_DEPTH {
            return Err(format!(
                "line {open_line}: nested block depth exceeds limit"
            ));
        }
        blocks.push(BlockFrame {
            parent: std::mem::take(&mut entries),
            assignment,
            tag,
            line: open_line,
        });
    }
    if let Some(frame) = blocks.last() {
        return Err(format!("line {}: unterminated block", frame.line));
    }
    Ok(entries)
}
#[derive(Debug, Default)]
pub struct Audit {
    pub attempted: usize,
    pub parsed: usize,
    pub non_utf8: usize,
    pub errors: Vec<String>,
}
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let ft = e.file_type().map_err(|e| e.to_string())?;
        let p = e.path();
        if ft.is_dir() {
            collect(&p, out)?;
        } else if ft.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")) {
            out.push(p);
        }
    }
    Ok(())
}
pub fn audit_original_scripts(root: &Path) -> Result<Audit, String> {
    let mut a = Audit::default();
    for d in ["common", "events", "history"] {
        let mut paths = Vec::new();
        collect(&root.join(d), &mut paths)?;
        paths.sort();
        for path in paths {
            a.attempted += 1;
            let relative = path.strip_prefix(root).unwrap_or(&path);
            match fs::read(&path) {
                Err(e) => a.errors.push(format!("{}: {e}", relative.display())),
                Ok(bytes) => {
                    if std::str::from_utf8(&bytes).is_err() {
                        a.non_utf8 += 1;
                    }
                    match parse(&String::from_utf8_lossy(&bytes)) {
                        Ok(_) => a.parsed += 1,
                        Err(e) => a.errors.push(format!("{}: {e}", relative.display())),
                    }
                }
            }
        }
    }
    Ok(a)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_repeated_keys_and_relations() {
        let v = parse("x={ owner=AAA owner=BBB score>=2 value < 3 }").unwrap();
        let Entry::Assign {
            value: Value::Block(c),
            ..
        } = &v[0]
        else {
            panic!("block")
        };
        assert_eq!(c.len(), 4);
        assert!(matches!(&c[2],Entry::Assign{op,..} if op==">="));
        assert!(matches!(&c[3],Entry::Assign{op,..} if op=="<"));
    }
    #[test]
    fn preserves_tagged_values_and_comments() {
        let v = parse("color=rgb { 1 2 3 } # ignore\n text=\"a # b\"").unwrap();
        assert!(
            matches!(&v[0],Entry::Assign{value:Value::Tagged(tag,c),..} if tag=="rgb"&&c.len()==3)
        );
        assert!(matches!(&v[1],Entry::Assign{value:Value::Atom(a),..} if a=="a # b"));
    }
    #[test]
    fn malformed_script_is_rejected() {
        assert!(parse("x={ y=2").is_err());
        assert!(parse("x=").is_err());
        assert!(parse("}").is_err());
    }
    #[test]
    fn nesting_limit_is_inclusive_and_large_inputs_are_rejected() {
        let at_limit = format!("{}{}", "k=tag {".repeat(MAX_DEPTH), "}".repeat(MAX_DEPTH));
        assert!(parse(&at_limit).is_ok());
        assert_eq!(
            parse(&"{\n".repeat(10_000)).unwrap_err(),
            format!("line {}: nested block depth exceeds limit", MAX_DEPTH + 1)
        );
    }

    #[test]
    fn errors_point_to_the_offending_token_or_unmatched_open() {
        assert_eq!(
            parse("a =\n}\nnext").unwrap_err(),
            "line 2: expected scalar or block"
        );
        assert_eq!(
            parse("a={\nb=tag {\nc=1").unwrap_err(),
            "line 2: unterminated block"
        );
        assert_eq!(
            parse("a =\n>\nb").unwrap_err(),
            "line 2: expected scalar or block"
        );
    }

    #[test]
    fn supports_mixed_line_endings_and_preserves_quoted_text() {
        let input = "# skip\ra=\"one\\\ntwo\r\nthree\rfour\"";
        let parsed = parse(input).unwrap();
        assert!(
            matches!(&parsed[..], [Entry::Assign { value: Value::Atom(s), .. }] if s == "one\\\ntwo\r\nthree\rfour")
        );
        assert_eq!(
            parse(&format!("{input}\r\n}}")).unwrap_err(),
            "line 6: unexpected closing brace"
        );
    }
}
