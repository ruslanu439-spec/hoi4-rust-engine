use jomini_verify::{Observation, compare, payload};
use std::{fs::File, io::Read, path::PathBuf, process::ExitCode};

fn show(label: &str, result: &Result<Observation, String>) {
    match result {
        Ok(stats) => println!(
            "{label}: fields={} bare={} blocks={} depth={}",
            stats.fields.len(),
            stats.bare_top_level,
            stats.blocks,
            stats.max_depth
        ),
        Err(error) => println!("{label}: rejected: {error}"),
    }
}

fn run() -> Result<bool, String> {
    let mut args = std::env::args_os().skip(1);
    let mut save = false;
    let mut max = 16 * 1024 * 1024usize;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--save") => save = true,
            Some("--max-bytes") => {
                max = args
                    .next()
                    .and_then(|s| s.to_str()?.parse().ok())
                    .ok_or("--max-bytes requires an integer")?;
                if max == 0 || max > 128 * 1024 * 1024 {
                    return Err("--max-bytes must be 1..=134217728".into());
                }
            }
            Some(flag) if flag.starts_with("--") => return Err(format!("unknown flag: {flag}")),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if paths.is_empty() {
        return Err("usage: jomini-verify [--save] [--max-bytes N] PATH [PATH ...]".into());
    }

    let mut agree = true;
    for path in paths {
        let mut bytes = Vec::new();
        File::open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > max {
            return Err(format!("{} exceeds {max} bytes", path.display()));
        }
        println!("{}: {} bytes", path.display(), bytes.len());
        let result = compare(payload(&bytes, save)?);
        show("native", &result.native);
        show("jomini", &result.jomini);
        println!(
            "parse only: native={} us; jomini={} us",
            result.native_parse.as_micros(),
            result.jomini_parse.as_micros()
        );
        let matches = result.agrees();
        if let (Ok(a), Ok(b)) = (&result.native, &result.jomini) {
            if let Some(first) = a.fields.iter().zip(&b.fields).position(|(x, y)| x != y) {
                println!("first differing field index (0-based): {first}");
            }
        }
        println!("projection agreement: {matches}");
        agree &= matches;
    }
    Ok(agree)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
