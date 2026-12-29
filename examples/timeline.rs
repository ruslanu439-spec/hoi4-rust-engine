use hoi4_data_engine::{scheduler::GameHour, timeline::Timeline};
use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    let result = match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    };
    use std::io::IsTerminal;
    if env::args_os().len() == 1 && std::io::stdin().is_terminal() {
        println!("Нажмите Enter, чтобы закрыть окно.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    result
}
fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let input = match args.next() {
        None => include_str!("bay.txt").to_owned(),
        Some(path) => fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?,
    };
    let until = args
        .next()
        .map(|a| a.to_string_lossy().parse::<u64>())
        .transpose()
        .map_err(|_| "invalid hour")?;
    if args.next().is_some() {
        return Err("usage: timeline [file [hour]]".into());
    }
    let mut t = Timeline::from_text(&input)?;
    while let Some(hour) = t.next_hour() {
        if until.is_some_and(|limit| hour.0 > limit) {
            break;
        }
        let receipts = t.advance_to(hour)?;
        println!("\nЧас {} | событий {}", hour.0, receipts.len());
        for (tag, f) in &t.world().countries {
            println!("  {tag}  {:?}  {:?}", f.variables, f.triggers.country.flags);
        }
        for (id, f) in &t.world().states {
            println!("  Область {id}  {:?}  {:?}", f.variables, f.state_flags);
        }
    }
    if let Some(h) = until {
        t.advance_to(GameHour(h))?;
    }
    println!("Час {}. Осталось событий: {}", t.now().0, t.pending());
    Ok(())
}
