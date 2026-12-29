use hoi4_data_engine::{WorldMap, script::audit_original_scripts, topology::Topology};
use std::{path::PathBuf, process::ExitCode, time::Instant};
const PULSE_PLAN_USAGE: &str = "Usage: hoi4-data-engine <installation> --pulse-plan-calendar <plan.txt> <epoch YYYY.M.D> <gregorian|noleap>\nPlan lines: <declaration_index> <TAG> <first_hour> <interval_hours> <last_hour>. Optional first directive: routing literal (explicit literal country/state wrappers in root and selected branch bodies; default local-only; directly nested/dynamic scopes unsupported). Optional explicit scripted_effect NAME FILENAME and scripted_trigger NAME FILENAME mappings before observations/selections (exact direct .txt basename in common/scripted_effects or common/scripted_triggers; quote a basename containing spaces, no implicit name resolution). Optional caller observations BEFORE selections: global_flag NAME yes|no; country_flag TAG NAME yes|no; country_surrender TAG DECIMAL (0..1); country_variable TAG NAME DECIMAL (signed, abs<=999999.999); country_idea TAG NAME yes|no (observation only); country_political_power TAG DECIMAL (-500..2000); country_completed_focus TAG NAME yes|no; country_original_tag TAG ORIGINAL_TAG; country_technology TAG NAME yes|no; country_dynamic_modifier TAG NAME yes|no; country_has_war_with TAG OTHER yes|no; country_capitulated TAG yes|no; country_manpower TAG U64; country_fuel_ratio TAG DECIMAL (0..1); country_fuel TAG DECIMAL (0..4294967295.999, no capacity inference); state_dynamic_modifier ID NAME yes|no; state_fully_controlled_by ID TAG yes|no; dlc \"NAME\" yes|no (uniform caller observation, not installed entitlement; max 64). Decimal values use an integer part and at most 3 fractional digits; do not infer missing observations or override known history. Zero interval requires equal first/last (one shot); blank and # comment lines allowed. Explicit caller order for ties; no original dispatch inferred. Limits: 1 MiB plan, 1024 combined scripted-effect/trigger mappings, 4096 observations, 4096 selections, 1000000 occurrences; receipt batches <= 4096.";
const EVENT_CLI_USAGE: &str = "Usage: hoi4-data-engine <installation> --event-list <offset> <limit 1..256> | --event-inspect <call-index> <TAG> <history-epoch YYYY.M.D> | --event-run <call-index> <TAG> <history-epoch YYYY.M.D> <start-hour> <through-hour> confirmed [option-ordinal] [--observations FILE]\nOptional observations-only file: global_flag NAME yes|no, country_flag TAG NAME yes|no, country_surrender TAG DECIMAL, country_variable TAG NAME DECIMAL, country_idea TAG NAME yes|no, country_political_power TAG DECIMAL, country_completed_focus TAG NAME yes|no, country_original_tag TAG ORIGINAL_TAG, country_technology TAG NAME yes|no, country_dynamic_modifier TAG NAME yes|no, country_has_war_with TAG OTHER yes|no, country_capitulated TAG yes|no, country_manpower TAG U64, country_fuel_ratio TAG DECIMAL, country_fuel TAG DECIMAL, dlc \"NAME\" yes|no (uniform caller observation, max 64); country facts must target TAG; max 1 MiB/4096 observations.\nThe literal confirmed token declares that the caller reached the exact indexed invocation in this country scope. Explicit hours only, no random draws, automatic dispatch, or automatic option choice. Epoch loads history; no runtime calendar or date observation inferred. Options are zero-based and require an observed true gate.";
const SCENARIO_CLI_USAGE: &str = "Usage: hoi4-data-engine <installation> --scenario-calendar <plan.txt> <epoch YYYY.M.D> <gregorian|noleap>\nFinite ordered rows: pulse DECLARATION TAG HOUR; event CALL TAG SCHEDULED_HOUR DUE_HOUR confirmed OPTION; focus_complete ID TAG HOUR confirmed; research_complete ID TAG HOUR time_confirmed slot_confirmed tree_confirmed root_selected|root_unbound; root_literal CURRENT_SCOPE ROOT_SCOPE HOUR confirmed SCRIPT (typed country:TAG or state:ID, caller-provided single-line script, <=64KiB, no inferred context). Focus confirmation means normal selected tree/time/cost paid, not bypassed; research confirmations are explicit elapsed time, eligible slot and chosen tree, not simulated. Known incomplete facts required. OPTION is explicit zero-based ordinal or none for no-option event. Due hours nondecreasing, equal-hour file order. Same observation and optional routing/scripted-binding headers as pulse plans (bindings/routing affect pulses only). Limits: 1 MiB, 4096 rows, 4096 observations including <=64 DLC, 1024 combined bindings. No random draws, inferred dispatch, or auto choices. Failed row rolls back; prior successful rows retained in memory.";
const AI_OBSERVE_USAGE: &str = "Usage: hoi4-data-engine <installation> --ai-observe <plan|strategy|focus> <exact filename.txt> <id> <TAG> <history epoch YYYY.M.D> [--observations FILE]\nObservations file: common event-observation directives for selected TAG, plus country_original_tag TAG ORIGINAL_TAG, historical_focus yes|no and game_rule RULE OPTION. Explicit caller facts only; no settings or original identity inferred. Exact UTF-8 source <=16 MiB; max 1 MiB observation file/4096 directives/128 rules/64 DLC, up to 64 ordered focus rows shown with omitted count. Read-only; no assignment, ranking or selection.";
const PULSE_DRAW_USAGE: &str = "Usage: hoi4-data-engine <installation> --pulse-preview-draw INDEX TAG EPOCH DRAWS.txt [--observations FILE]\nDraw rows: draw BLOCK ENTRY VARIABLE MIN MAX VALUE (zero-based effect block/entry; exact signed integer witness, min inclusive/max exclusive). Max 1 MiB/64 draw witnesses. Optional existing selected-country observation file excludes global_flag: this preview is local-only, no world globals. History epoch only; no clock advancement. All selected declaration blocks must complete. Read-only projected named or changed local variables only; no RNG, automatic dispatch or world mutation.";
const RECURRING_SCENARIO_USAGE: &str = "Usage: hoi4-data-engine <installation> --recurring-scenario-calendar PLAN EPOCH gregorian|noleap\nRows: pulse_series INDEX TAG FIRST INTERVAL LAST (zero interval only when FIRST==LAST; positive recurrence only for supported daily/weekly hooks); pulse_monthly INDEX TAG YYYY.M.D HOUR COUNT (explicit same day 1..28/hour 0..23 under caller calendar, monthly hooks only); event CALL TAG SCHEDULED DUE confirmed OPTION (zero-based ordinal or none). Rows may also include root_literal CURRENT_SCOPE ROOT_SCOPE HOUR confirmed SCRIPT (typed country:TAG/state:ID, one caller inline block). Rows need not be chronological: due hour then full caller row ordinal. Same strict observation/routing/script-binding headers as pulse plans, routing/bindings pulse-only. Optional recurring-only integer_draw SELECTION DUE INDEX TAG FILENAME WRAPPER MEMBER BLOCK ENTRY VARIABLE MIN MAX VALUE headers before selections; fully explicit zero-based caller selection/source coordinates. Draw mode local-only (no routing/script bindings unless partitioned, no global_flag/state observations), <=4096 witnessed occurrences/16384 witnesses; no inferred RNG. To combine modes explicitly, scripted_selection INDEX headers identify the full caller row ordinals to expand/route; disjoint declarations from draw witnesses, exact binding(s) and draw(s) required. All other pulses raw local. Optional report_country_variable TAG NAME, report_country_fuel TAG, report_country_fuel_ratio TAG headers before rows (read-only initial/final names, combined max128). Max 1 MiB, 4096 selections, 1000000 occurrences including events; bounded 128 receipt batches and first 128 detailed receipts, aggregate all rows. No auto dispatch or inferred recurrence; failed row rolls back.";
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(arg) = args.next() else {
        eprintln!(
            "Usage: hoi4-data-engine <original HOI4 installation directory> [--all | --catalogs | --snapshot | --country-history | --characters | --audit-scripts | --runtime-check | --map-preview <new.bmp> | --save-info <save> | --save-scan <save> [max_bytes] | --save-observe <save> | --timeline-save <save> <script> <hour> | --timeline <script> <hour> | --timeline-layered <script> <hour> --layer <root> <descriptor> ... | --pulse-catalog | --pulse-run <index> <tag> <first> <interval> <last> | --pulse-run-save <save> <index> <tag> <first> <interval> <last> | --pulse-run-calendar <index> <tag> <epoch> <gregorian|noleap> <first> <interval> <last> | --pulse-plan-calendar <plan.txt> <epoch> <gregorian|noleap>]"
        );
        eprintln!("{PULSE_PLAN_USAGE}");
        eprintln!("{EVENT_CLI_USAGE}");
        eprintln!("{SCENARIO_CLI_USAGE}");
        eprintln!("{AI_OBSERVE_USAGE}");
        eprintln!("{PULSE_DRAW_USAGE}");
        eprintln!("{RECURRING_SCENARIO_USAGE}");
        return ExitCode::from(2);
    };
    let flags: Vec<_> = args.collect();
    if flags.iter().any(|a| a == "--recurring-scenario-calendar") {
        if flags.len() != 4 || flags[0] != "--recurring-scenario-calendar" {
            eprintln!("{RECURRING_SCENARIO_USAGE}");
            return ExitCode::from(2);
        }
        match run_recurring_scenario_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Recurring scenario CLI failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--pulse-preview-draw") {
        if flags.first().is_none_or(|a| a != "--pulse-preview-draw")
            || !(flags.len() == 5 || (flags.len() == 7 && flags[5] == "--observations"))
        {
            eprintln!("{PULSE_DRAW_USAGE}");
            return ExitCode::from(2);
        }
        match run_pulse_preview_draw_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Pulse draw preview failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--ai-observe") {
        if flags.first().is_none_or(|a| a != "--ai-observe")
            || !(flags.len() == 6 || (flags.len() == 8 && flags[6] == "--observations"))
        {
            eprintln!("{AI_OBSERVE_USAGE}");
            return ExitCode::from(2);
        }
        match run_ai_observe_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("AI observer failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags
        .iter()
        .any(|a| a == "--event-list" || a == "--event-inspect" || a == "--event-run")
    {
        let valid = match flags.first().and_then(|v| v.to_str()) {
            Some("--event-list") => flags.len() == 3,
            Some("--event-inspect") => flags.len() == 4,
            Some("--event-run") => event_run_flags_valid(&flags),
            _ => false,
        };
        if !valid {
            eprintln!("{EVENT_CLI_USAGE}");
            return ExitCode::from(2);
        }
        match run_event_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Event CLI failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--scenario-calendar") {
        if flags.len() != 4 || flags[0] != "--scenario-calendar" {
            eprintln!("{SCENARIO_CLI_USAGE}");
            return ExitCode::from(2);
        }
        match run_scenario_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Scenario CLI failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--pulse-plan-calendar") {
        if flags.len() != 4 || flags[0] != "--pulse-plan-calendar" {
            eprintln!("{PULSE_PLAN_USAGE}");
            return ExitCode::from(2);
        }
        match run_pulse_plan_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Pulse plan CLI failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| {
        a == "--pulse-catalog"
            || a == "--pulse-run"
            || a == "--pulse-run-save"
            || a == "--pulse-run-calendar"
    }) {
        if !((flags.len() == 1 && flags[0] == "--pulse-catalog")
            || (flags.len() == 6 && flags[0] == "--pulse-run")
            || (flags.len() == 7 && flags[0] == "--pulse-run-save")
            || (flags.len() == 8 && flags[0] == "--pulse-run-calendar"))
        {
            eprintln!(
                "Usage: hoi4-data-engine <installation> --pulse-catalog | --pulse-run <index> <tag> <first> <interval> <last> | --pulse-run-save <save> <index> <tag> <first> <interval> <last> | --pulse-run-calendar <index> <tag> <epoch> <gregorian|noleap> <first> <interval> <last>"
            );
            return ExitCode::from(2);
        }
        match run_pulse_cli(std::path::Path::new(&arg), &flags) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Pulse CLI failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags
        .iter()
        .any(|a| a == "--save-observe" || a == "--timeline-save")
    {
        let observe = flags.len() == 2 && flags[0] == "--save-observe";
        let timeline = flags.len() == 4 && flags[0] == "--timeline-save";
        if !observe && !timeline {
            eprintln!(
                "Usage: hoi4-data-engine <installation> --save-observe <save> | --timeline-save <save> <script> <hour>"
            );
            return ExitCode::from(2);
        }
        let hour = if timeline {
            let Some(hour) = flags[3].to_str().and_then(|v| v.parse::<u64>().ok()) else {
                eprintln!("--timeline-save requires a nonnegative whole hour");
                return ExitCode::from(2);
            };
            hour
        } else {
            0
        };
        let observed = match hoi4_data_engine::saves::restore_save(
            std::path::Path::new(&flags[1]),
            &Default::default(),
        ) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("Save observation failed: {error}");
                return ExitCode::FAILURE;
            }
        };
        println!(
            "Save format: {:?}; recorded date: {:?}; recorded version: {:?}",
            observed.format, observed.summary.metadata.date, observed.summary.metadata.version
        );
        println!(
            "Observed save scopes: {} countries, {} states",
            observed.world.countries.len(),
            observed.world.states.len()
        );
        println!(
            "Explicit supported observations only; partial world, not a restored campaign. No version or mod compatibility implied."
        );
        if observe {
            return ExitCode::SUCCESS;
        }
        match run_timeline_world(
            observed.world,
            std::path::Path::new(&flags[2]),
            hour,
            "Observed save timeline",
        ) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Save timeline failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--timeline-layered") {
        if flags.len() < 6
            || flags[0] != "--timeline-layered"
            || (flags.len() - 3) % 3 != 0
            || flags[3..].chunks_exact(3).any(|part| part[0] != "--layer")
        {
            eprintln!(
                "Usage: hoi4-data-engine <installation> --timeline-layered <script> <hour> --layer <root> <descriptor> ..."
            );
            return ExitCode::from(2);
        }
        let Some(hour) = flags[2].to_str().and_then(|v| v.parse::<u64>().ok()) else {
            eprintln!("--timeline-layered requires a nonnegative whole hour");
            return ExitCode::from(2);
        };
        match run_layered_timeline(
            std::path::Path::new(&arg),
            std::path::Path::new(&flags[1]),
            hour,
            &flags[3..],
        ) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Layered timeline failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--timeline") {
        if flags.len() != 3 || flags[0] != "--timeline" {
            eprintln!("Usage: hoi4-data-engine <installation> --timeline <script> <hour>");
            return ExitCode::from(2);
        }
        let Some(hour) = flags[2].to_str().and_then(|v| v.parse::<u64>().ok()) else {
            eprintln!("--timeline requires a nonnegative whole hour");
            return ExitCode::from(2);
        };
        match run_original_timeline(
            std::path::Path::new(&arg),
            std::path::Path::new(&flags[1]),
            hour,
        ) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Timeline failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if flags.iter().any(|a| a == "--save-scan") {
        if !matches!(flags.len(), 2 | 3) || flags[0] != "--save-scan" {
            eprintln!("Usage: hoi4-data-engine <installation> --save-scan <save> [max_bytes]");
            return ExitCode::from(2);
        }
        let limit = if let Some(raw) = flags.get(2) {
            let Some(bytes) = raw
                .to_str()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|b| *b > 0)
            else {
                eprintln!("--save-scan requires a positive byte budget");
                return ExitCode::from(2);
            };
            bytes
        } else {
            512 * 1024 * 1024
        };
        match hoi4_data_engine::saves::scan_text_save(std::path::Path::new(&flags[1]), limit) {
            Ok(summary) => {
                println!("HOI4 text save structural validation");
                println!("Bytes: {}", summary.bytes);
                println!("Top-level entries: {}", summary.top_level_entries);
                println!("Entries: {}", summary.entries);
                println!("Blocks: {}", summary.blocks);
                println!("Maximum depth: {}", summary.max_depth);
                println!(
                    "Recorded date: {:?}; recorded version: {:?}",
                    summary.metadata.date, summary.metadata.version
                );
                println!(
                    "Structural validation only; --save-observe reads supported explicit facts."
                );
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("Save scan failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(i) = flags.iter().position(|a| a == "--save-info") {
        let Some(path) = flags.get(i + 1) else {
            eprintln!("--save-info requires a save path");
            return ExitCode::from(2);
        };
        match hoi4_data_engine::saves::inspect_save(std::path::Path::new(path)) {
            Ok(info) => {
                println!(
                    "Save format: {:?}; recorded-version check: {:?}",
                    info.format,
                    info.compatibility_for("1.20.2.1")
                );
                if let Some(meta) = info.metadata {
                    println!(
                        "Recorded date: {:?}; recorded version: {:?}",
                        meta.date, meta.version
                    );
                }
                println!("Game-state restore not implemented; original save unchanged.");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("Save inspection failed: {e:?}");
                return ExitCode::FAILURE;
            }
        }
    }
    let export_path = if let Some(i) = flags.iter().position(|a| a == "--map-preview") {
        match flags.get(i + 1) {
            Some(p) => Some(PathBuf::from(p)),
            None => {
                eprintln!("--map-preview requires a new output file path");
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };
    let runtime_check = flags.iter().any(|a| a == "--runtime-check");
    let all = flags.iter().any(|a| a == "--all");
    let catalogs = all || flags.iter().any(|a| a == "--catalogs");
    let audit = all || flags.iter().any(|a| a == "--audit-scripts");
    let snapshot = all || flags.iter().any(|a| a == "--snapshot");
    let country_history = all || flags.iter().any(|a| a == "--country-history");
    let characters = all || flags.iter().any(|a| a == "--characters");
    let root = PathBuf::from(arg);
    let start = Instant::now();
    let world = match WorldMap::load(&root) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("Load failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "Original HOI4 map: {} x {} pixels",
        world.raster.width, world.raster.height
    );
    println!("Province definitions: {}", world.provinces.len());
    println!(
        "Provinces present on raster: {}",
        world.pixels_by_province.len()
    );
    println!("State records: {}", world.states.len());
    println!("Province-to-state links: {}", world.province_to_state.len());
    println!("Unknown pixel colors: {}", world.unknown_colors.len());
    println!("Data warnings: {}", world.warnings.len());
    for w in world.warnings.iter().take(20) {
        println!("  {w}");
    }
    println!(
        "Map load and validate: {:.3} s",
        start.elapsed().as_secs_f64()
    );
    let ts = Instant::now();
    let topo = match Topology::load(&root, &world) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Topology load failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("Shared physical borders: {}", topo.physical_borders.len());
    println!(
        "Original special adjacency records: {}",
        topo.special_links.len()
    );
    println!("Original railway records: {}", topo.railways.len());
    println!("Original supply nodes: {}", topo.supply_nodes.len());
    println!("Topology warnings: {}", topo.warnings.len());
    for w in topo.warnings.iter().take(20) {
        println!("  {w}");
    }
    println!("Topology load: {:.3} s", ts.elapsed().as_secs_f64());
    let mut errors = world.warnings.len() + world.unknown_colors.len() + topo.warnings.len();
    if audit {
        let t = Instant::now();
        match audit_original_scripts(&root) {
            Ok(a) => {
                println!("Script structural parse: {} / {}", a.parsed, a.attempted);
                println!("Non UTF-8 files (lossy decode): {}", a.non_utf8);
                println!("Script parse errors: {}", a.errors.len());
                for e in a.errors.iter().take(40) {
                    println!("  {e}");
                }
                println!("Script audit: {:.3} s", t.elapsed().as_secs_f64());
                errors += a.errors.len();
            }
            Err(e) => {
                eprintln!("Script audit failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if snapshot {
        let t = Instant::now();
        match hoi4_data_engine::history::Snapshot::load(
            &root,
            hoi4_data_engine::history::Date(1936, 1, 1),
        ) {
            Ok(s) => {
                println!(
                    "1936-01-01 original history state records: {}",
                    s.states.len()
                );
                println!("Country tags: {}", s.country_tags.len());
                println!(
                    "States with explicit owner: {}",
                    s.states.values().filter(|v| v.owner.is_some()).count()
                );
                println!("Unknown owner tags: {:?}", s.unknown_owners);
                println!(
                    "States with declared resources: {}",
                    s.states
                        .values()
                        .filter(|v| !v.resources.is_empty())
                        .count()
                );
                println!(
                    "States with declared buildings: {}",
                    s.states
                        .values()
                        .filter(|v| !v.declared_buildings.is_empty())
                        .count()
                );
                println!(
                    "Province-level declared building records: {}",
                    s.states
                        .values()
                        .map(|v| v.declared_province_buildings.len())
                        .sum::<usize>()
                );
                println!(
                    "Deferred unimplemented history commands: {}",
                    s.deferred_commands
                );
                println!("Snapshot: {:.3} s", t.elapsed().as_secs_f64());
                errors += s.unknown_owners.len();
            }
            Err(e) => {
                eprintln!("Snapshot failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if country_history {
        let t = Instant::now();
        match hoi4_data_engine::country::CountryDataset::load(
            &root,
            hoi4_data_engine::history::Date(1936, 1, 1),
        ) {
            Ok(c) => {
                println!(
                    "Country history files parsed: {} / {}",
                    c.snapshots.len(),
                    c.files
                );
                println!(
                    "Countries with explicit capital: {}",
                    c.snapshots
                        .values()
                        .filter(|v| v.explicit.contains_key("capital"))
                        .count()
                );
                println!(
                    "Countries with declared political data: {}",
                    c.snapshots
                        .values()
                        .filter(|v| !v.politics.is_empty())
                        .count()
                );
                println!(
                    "Declared recruited character tokens: {}",
                    c.snapshots
                        .values()
                        .map(|v| v.recruited_character_tokens.len())
                        .sum::<usize>()
                );
                println!(
                    "Initialized numeric country variables: {}",
                    c.snapshots
                        .values()
                        .map(|v| v.numeric_variables.len())
                        .sum::<usize>()
                );
                println!(
                    "Declared grand doctrine assignments: {}",
                    c.snapshots
                        .values()
                        .map(|v| v.declared_doctrines.len())
                        .sum::<usize>()
                );
                println!("Country history diagnostics: {}", c.errors.len());
                for e in &c.errors {
                    println!("  {e}");
                }
                let mut deferred = c.deferred.iter().collect::<Vec<_>>();
                deferred.sort_by_key(|(k, v)| (std::cmp::Reverse(**v), *k));
                println!(
                    "Unsupported country command occurrences: {}",
                    c.deferred.values().sum::<usize>()
                );
                for (k, v) in deferred.into_iter().take(12) {
                    println!("  {k}: {v}");
                }
                errors += c.errors.len();
            }
            Err(e) => {
                eprintln!("Country history failed: {e}");
                return ExitCode::FAILURE;
            }
        }
        for (file, kind) in [
            ("effects_documentation.md", "Effects"),
            ("triggers_documentation.md", "Triggers"),
        ] {
            match std::fs::read_to_string(root.join("documentation").join(file)) {
                Ok(md) => {
                    let r = hoi4_data_engine::registry::parse_registry(&md, kind);
                    println!(
                        "Documented {kind}: {} (scope entries: {})",
                        r.commands.len(),
                        r.commands.values().map(|s| s.len()).sum::<usize>()
                    );
                }
                Err(e) => {
                    eprintln!("Registry failed: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        println!(
            "Country history and registry: {:.3} s",
            t.elapsed().as_secs_f64()
        );
    }
    if characters {
        let t = Instant::now();
        match hoi4_data_engine::characters::CharacterDataset::load(&root) {
            Ok(c) => {
                println!("Original character files: {}", c.files);
                println!("Unique original character tokens: {}", c.definitions.len());
                println!("Original character declarations: {}", c.declaration_count());
                println!("Repeated character tokens: {}", c.repeated_tokens());
                let roles = c
                    .definitions
                    .values()
                    .flatten()
                    .map(|d| d.roles.values().sum::<usize>())
                    .sum::<usize>();
                println!("Explicit character role declarations: {}", roles);
                println!("Character file diagnostics: {}", c.issues.len());
                for e in c.issues.iter().take(20) {
                    println!("  {e}");
                }
                errors += c.issues.len();
                match hoi4_data_engine::country::CountryDataset::load(
                    &root,
                    hoi4_data_engine::history::Date(1936, 1, 1),
                ) {
                    Ok(countries) => {
                        let declared = countries
                            .snapshots
                            .values()
                            .flat_map(|s| s.recruited_character_tokens.iter())
                            .collect::<std::collections::BTreeSet<_>>();
                        let resolved = declared
                            .iter()
                            .filter(|token| c.definitions.contains_key(token.as_str()))
                            .count();
                        println!(
                            "Distinct country history character references matched: {} / {}",
                            resolved,
                            declared.len()
                        );
                        println!(
                            "Unresolved character references: {}",
                            declared.len() - resolved
                        );
                    }
                    Err(e) => {
                        eprintln!("Country reference check: {e}");
                        errors += 1;
                    }
                }
            }
            Err(e) => {
                eprintln!("Character data failed: {e}");
                return ExitCode::FAILURE;
            }
        }
        println!(
            "Character data and reference audit: {:.3} s",
            t.elapsed().as_secs_f64()
        );
    }
    if catalogs {
        match report_catalogs(&root, &world, &topo) {
            Ok(n) => errors += n,
            Err(e) => {
                eprintln!("Catalog load failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if runtime_check {
        let t = Instant::now();
        match hoi4_data_engine::runtime::RuntimeWorld::load(
            &root,
            hoi4_data_engine::history::Date(1936, 1, 1),
        ) {
            Ok(w) => {
                let script = hoi4_data_engine::script::parse("tag=GER has_government=fascism")
                    .expect("valid built-in check");
                let state = hoi4_data_engine::script::parse("is_owned_by=GER")
                    .expect("valid built-in check");
                println!(
                    "Explicit runtime: {} countries, {} states",
                    w.countries.len(),
                    w.states.len()
                );
                println!(
                    "Original 1936 check GER declared government: {:?}; state 64 owner GER: {:?}",
                    w.eval_country("GER", &script),
                    w.eval_state(64, &state)
                );
                println!(
                    "Unresolved history declarations: country={}, state={}; unreadable country files={}",
                    w.unimplemented_country_commands,
                    w.unimplemented_state_commands,
                    w.country_diagnostics.len()
                );
                println!(
                    "Initial facts and trigger checks: {:.3} s (no game tick performed)",
                    t.elapsed().as_secs_f64()
                );
            }
            Err(e) => {
                eprintln!("Runtime initialization failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(path) = export_path {
        use hoi4_data_engine::{
            history::{Date, Snapshot},
            map_preview::{CountryPalette, render_bmp},
        };
        let result = (|| -> Result<(), String> {
            let snapshot = Snapshot::load(&root, Date(1936, 1, 1))?;
            let palette = CountryPalette::load(&root, &snapshot)?;
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let stats = render_bmp(&world, &snapshot, &palette, std::io::BufWriter::new(file))?;
            println!(
                "Original data map: {}x{}, {} owner tags; created {}",
                stats.width,
                stats.height,
                stats.owner_pixels.len(),
                path.display()
            );
            println!("Data visualization, not an original renderer or simulation.");
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("Map preview failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    }
}

fn report_catalogs(
    root: &std::path::Path,
    world: &WorldMap,
    topo: &Topology,
) -> Result<usize, String> {
    use hoi4_data_engine::{
        events,
        navigation::{NavigationGraph, PathLayer},
        production::{Catalog as Production, Kind},
        ui_resources::{InterfaceIndex, LocalisationIndex},
        units::{DeclarationKind, UnitsDataset},
    };
    let mut diagnostics = 0usize;
    {
        let t = Instant::now();
        let c = events::Catalog::load(root)?;
        println!(
            "Original events: {} IDs; {} namespaces; focus IDs: {}; event files: {}/{}; focus files: {}/{}",
            c.events.len(),
            c.namespaces.len(),
            c.focuses.len(),
            c.parsed_event_files,
            c.attempted_event_files,
            c.parsed_focus_files,
            c.attempted_focus_files
        );
        println!(
            "Event/focus structural diagnostics: {} (not automatically runtime errors)",
            c.diagnostics.len()
        );
        diagnostics += c.diagnostics.len();
        println!("Events/focus catalog: {:.3} s", t.elapsed().as_secs_f64());
    }
    {
        let t = Instant::now();
        let u = UnitsDataset::load(root)?;
        println!(
            "OOB data files: {}/{}; subunit definition files: {}/{}",
            u.history.len(),
            u.history_attempted,
            u.definition_files.len(),
            u.definitions_attempted
        );
        println!(
            "Declared division templates: {}, divisions: {}, ships: {}, air equipment: {} (all alternatives, not active units)",
            u.history_count(DeclarationKind::DivisionTemplate),
            u.history_count(DeclarationKind::Division),
            u.history_count(DeclarationKind::Ship),
            u.history_count(DeclarationKind::AirEquipment)
        );
        println!(
            "Subunit definitions: {}; unit file diagnostics: {}",
            u.definitions_count(),
            u.diagnostics.len()
        );
        diagnostics += u.diagnostics.len();
        println!("Units catalog: {:.3} s", t.elapsed().as_secs_f64());
    }
    {
        let t = Instant::now();
        let p = Production::load(root)?;
        println!(
            "Production files: {}/{}; definitions: {}",
            p.files.len(),
            p.attempted,
            p.definitions.len()
        );
        for kind in [
            Kind::Building,
            Kind::Resource,
            Kind::Technology,
            Kind::Equipment,
            Kind::EquipmentModule,
            Kind::EquipmentUpgrade,
        ] {
            println!("  {kind:?}: {}", p.count(kind));
        }
        println!(
            "Production diagnostics: {}; duplicate groups: {}",
            p.errors.len(),
            p.duplicate_ids().len()
        );
        diagnostics += p.errors.len();
        println!("Production catalog: {:.3} s", t.elapsed().as_secs_f64());
    }
    {
        let t = Instant::now();
        let n = NavigationGraph::load(root, world, topo)?;
        println!(
            "Graph vertices: {}; edges (physical): {}; edges (rail): {}",
            n.province_count(),
            n.edge_count(PathLayer::Physical),
            n.edge_count(PathLayer::Rail)
        );
        println!(
            "Special declarations: {}; adjacency rules: {}; graph diagnostics: {}",
            n.special_links.len(),
            n.rules.len(),
            n.diagnostics.len()
        );
        diagnostics += n.diagnostics.len();
        println!(
            "Static navigation graph: {:.3} s",
            t.elapsed().as_secs_f64()
        );
    }
    {
        let t = Instant::now();
        for lang in ["english", "russian"] {
            let l = LocalisationIndex::load(root, lang)?;
            println!(
                "Localisation {lang}: {}/{} files, {} unique keys, {} diagnostics",
                l.files_parsed,
                l.files_seen,
                l.entries.len(),
                l.diagnostics.len()
            );
            diagnostics += l.diagnostics.len();
        }
        let i = InterfaceIndex::load(root)?;
        println!(
            "GUI: {}/{}; GFX: {}/{}; controls: {}; sprite declarations: {}",
            i.gui_parsed,
            i.gui_files,
            i.gfx_parsed,
            i.gfx_files,
            i.controls.len(),
            i.sprites.len()
        );
        println!(
            "UI diagnostic files: {}; distinct unresolved sprite references: {}",
            i.diagnostics.len(),
            i.unresolved_sprite_refs().len()
        );
        diagnostics += i.diagnostics.len();
        println!("Original UI metadata: {:.3} s", t.elapsed().as_secs_f64());
    }
    println!("Catalog data diagnostics total: {diagnostics}");
    Ok(diagnostics)
}

fn run_original_timeline(
    root: &std::path::Path,
    script: &std::path::Path,
    end: u64,
) -> Result<(), String> {
    use hoi4_data_engine::{history::Date, runtime::RuntimeWorld};
    let world = RuntimeWorld::load(root, Date(1936, 1, 1))?;
    run_timeline_world(world, script, end, "Original timeline")
}

fn run_layered_timeline(
    base: &std::path::Path,
    script: &std::path::Path,
    end: u64,
    args: &[std::ffi::OsString],
) -> Result<(), String> {
    use hoi4_data_engine::{
        history::Date,
        mod_overlay::{SubtreeLayer, parse_descriptor_replace_paths},
        runtime::RuntimeWorld,
    };
    use std::io::Read;
    let mut layers = Vec::new();
    // Root and descriptor are explicitly selected by the caller; no launcher
    // path, dependency order, or DLC is inferred. Only literal masks apply.
    for item in args.chunks_exact(3) {
        let descriptor = std::path::Path::new(&item[2]);
        let read = || -> Result<String, String> {
            let file = std::fs::File::open(descriptor).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            file.take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            String::from_utf8(bytes).map_err(|e| e.to_string())
        };
        let paths = read()
            .and_then(|text| parse_descriptor_replace_paths(&text))
            .map_err(|e| format!("descriptor {}: {e}", descriptor.display()))?;
        layers.push(SubtreeLayer {
            root: PathBuf::from(&item[1]),
            replace_subtrees: paths,
        });
    }
    let world = RuntimeWorld::load_with_subtree_replacements(base, &layers, Date(1936, 1, 1))?;
    run_timeline_world(world, script, end, "Explicit layered timeline")
}

fn run_timeline_world(
    world: hoi4_data_engine::runtime::RuntimeWorld,
    script: &std::path::Path,
    end: u64,
    label: &str,
) -> Result<(), String> {
    use hoi4_data_engine::{scheduler::GameHour, timeline::Timeline};
    let source =
        std::fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    println!(
        "{label}: {} countries, {} states",
        world.countries.len(),
        world.states.len()
    );
    println!(
        "Deferred history commands: {} country, {} state; country diagnostics: {}",
        world.unimplemented_country_commands,
        world.unimplemented_state_commands,
        world.country_diagnostics.len()
    );
    let mut timeline = Timeline::from_world(world, &source)?;
    let mut applied = 0u64;
    loop {
        let batch = timeline.advance_budgeted(GameHour(end), 4096)?;
        applied = applied
            .checked_add(batch.receipts.len() as u64)
            .ok_or("action count overflow")?;
        for receipt in &batch.receipts {
            println!(
                "  hour {}, script line {}: {} primitive effects",
                receipt.hour.0, receipt.line, receipt.applied
            );
        }
        if batch.reached_end {
            break;
        }
    }
    println!(
        "Hour {}: {} actions applied, {} pending",
        timeline.now().0,
        applied,
        timeline.pending()
    );
    println!("In-memory explicit effects only; no gameplay ticks, original game files unchanged.");
    Ok(())
}

fn run_pulse_cli(root: &std::path::Path, flags: &[std::ffi::OsString]) -> Result<(), String> {
    use hoi4_data_engine::{
        history::Date,
        on_actions::{PulseRunner, PulseScope, Schedule, Selection},
        runtime::RuntimeWorld,
        scheduler::GameHour,
    };
    let catalog = load_pulse_catalog(root)?;
    if flags[0] == "--pulse-catalog" {
        for (i, d) in catalog.declarations().iter().enumerate() {
            println!(
                "{i}: {:?} {:?}; {} effect blocks; shape={}; {} [{}:{}]",
                d.hook.period,
                d.hook.tag,
                d.effect_members.len(),
                d.verified_shape(),
                d.source.path.display(),
                d.source.wrapper,
                d.source.member
            );
        }
        println!("Read-only declaration index. CLI order is not original hook dispatch order.");
        return Ok(());
    }
    let save_mode = flags[0] == "--pulse-run-save";
    let calendar_mode = flags[0] == "--pulse-run-calendar";
    let shift = usize::from(save_mode);
    let parsed = |i: usize| {
        flags[i]
            .to_str()
            .and_then(|x| x.parse::<u64>().ok())
            .ok_or_else(|| format!("invalid integer argument {i}"))
    };
    let index: usize = parsed(1 + shift)?
        .try_into()
        .map_err(|_| "declaration index overflow")?;
    let tag = flags[2 + shift].to_str().ok_or("non-UTF-8 country tag")?;
    let time_start = if calendar_mode { 5 } else { 3 + shift };
    let first = GameHour(parsed(time_start)?);
    let interval = parsed(time_start + 1)?;
    let last = GameHour(parsed(time_start + 2)?);
    let calendar_config = if calendar_mode {
        Some(parse_pulse_calendar(&flags[3], &flags[4])?)
    } else {
        None
    };
    let schedule = if interval == 0 && first == last {
        Schedule::Once(first)
    } else if interval > 0 && first <= last {
        Schedule::Repeat {
            first,
            interval_hours: interval,
            last,
        }
    } else {
        return Err(
            "invalid schedule; use zero interval only for a one-shot equal first/last hour".into(),
        );
    };
    let world = if save_mode {
        let observed = hoi4_data_engine::saves::restore_save(
            std::path::Path::new(&flags[1]),
            &Default::default(),
        )
        .map_err(|e| format!("save observation failed: {e}"))?;
        println!(
            "Partial observed save world: {} countries, {} states; recorded date {:?}, version {:?}",
            observed.world.countries.len(),
            observed.world.states.len(),
            observed.summary.metadata.date,
            observed.summary.metadata.version
        );
        println!(
            "Caller-selected installation scripts; saved version/mod compatibility not established."
        );
        observed.world
    } else {
        RuntimeWorld::load(
            root,
            calendar_config
                .as_ref()
                .map(|(epoch, _)| *epoch)
                .unwrap_or(Date(1936, 1, 1)),
        )?
    };
    let selections = vec![Selection {
        declaration: index,
        scope: PulseScope::Country(tag.to_owned()),
        schedule,
    }];
    let mut runner = match calendar_config {
        Some((_, calendar)) => {
            PulseRunner::new_with_calendar(world, &catalog, selections, calendar)
        }
        None => PulseRunner::new(world, &catalog, selections),
    }
    .map_err(|e| format!("invalid selected pulse: {e:?}"))?;
    let (mut count, mut effects) = (0u64, 0u64);
    loop {
        let batch = runner
            .advance_budgeted(last, 4096)
            .map_err(|e| format!("explicit pulse stopped: {e:?}"))?;
        count = count
            .checked_add(batch.receipts.len() as u64)
            .ok_or("pulse count overflow")?;
        for receipt in batch.receipts {
            effects = effects
                .checked_add(receipt.applied as u64)
                .ok_or("effect count overflow")?;
        }
        if batch.reached_end {
            break;
        }
    }
    println!(
        "Committed pulses: {count}; primitive effects: {effects}; hour: {}; pending series: {}",
        runner.now().0,
        runner.pending_series()
    );
    println!(
        "Explicit caller schedule and modeled local effects only. No original game tick equivalence or autonomous hook dispatch."
    );
    Ok(())
}

fn load_pulse_catalog(
    root: &std::path::Path,
) -> Result<hoi4_data_engine::on_actions::PulseCatalog, String> {
    use hoi4_data_engine::on_actions::PulseCatalog;
    let directory = root.join("common/on_actions");
    let mut paths = Vec::new();
    for entry in
        std::fs::read_dir(&directory).map_err(|e| format!("{}: {e}", directory.display()))?
    {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
            paths.push(p);
        }
    }
    paths.sort(); // Explicit stable CLI listing order, not game load semantics.
    if paths.is_empty() {
        return Err("no on_actions files".into());
    }
    let mut catalog = PulseCatalog::default();
    for p in paths {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        catalog
            .add_text(&p, &text)
            .map_err(|e| format!("{}: {e:?}", p.display()))?;
    }
    println!(
        "Pulse declarations: {}; other hooks: {}",
        catalog.declarations().len(),
        catalog.other_hooks()
    );
    Ok(catalog)
}

fn parse_pulse_calendar(
    epoch: &std::ffi::OsStr,
    policy: &std::ffi::OsStr,
) -> Result<
    (
        hoi4_data_engine::history::Date,
        hoi4_data_engine::scheduler::CivilCalendar,
    ),
    String,
> {
    use hoi4_data_engine::{
        history::Date,
        scheduler::{CivilCalendar, DateLabel, LeapPolicy},
    };
    let mut components = epoch.to_str().ok_or("invalid calendar epoch")?.split('.');
    let year = components
        .next()
        .and_then(|x| x.parse::<u32>().ok())
        .ok_or("invalid epoch year")?;
    let month = components
        .next()
        .and_then(|x| x.parse::<u8>().ok())
        .ok_or("invalid epoch month")?;
    let day = components
        .next()
        .and_then(|x| x.parse::<u8>().ok())
        .ok_or("invalid epoch day")?;
    if components.next().is_some() {
        return Err("epoch must be YYYY.M.D".into());
    }
    let policy = match policy.to_str() {
        Some("gregorian") => LeapPolicy::Gregorian,
        Some("noleap") => LeapPolicy::NoLeap,
        _ => return Err("calendar policy must be gregorian or noleap".into()),
    };
    let calendar = CivilCalendar::new(DateLabel::new(year, month, day), policy)
        .map_err(|e| format!("invalid caller calendar: {e:?}"))?;
    println!(
        "Explicit caller calendar: {policy:?}, epoch {year}.{month}.{day}; original game calendar not inferred."
    );
    Ok((Date(year, u32::from(month), u32::from(day)), calendar))
}

const PULSE_PLAN_MAX_BYTES: u64 = 1024 * 1024;
const PULSE_PLAN_MAX_SELECTIONS: usize = 4096;
const PULSE_PLAN_MAX_OBSERVATIONS: usize = 4096;
const PULSE_PLAN_MAX_OCCURRENCES: u64 = 1_000_000;
const PULSE_PLAN_BATCH_SIZE: usize = 4096;

struct PulsePlanRow {
    line: usize,
    selection: hoi4_data_engine::on_actions::Selection,
    last: hoi4_data_engine::scheduler::GameHour,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PulseObservation {
    GlobalFlag {
        name: String,
        value: bool,
    },
    CountryFlag {
        tag: String,
        name: String,
        value: bool,
    },
    CountrySurrender {
        tag: String,
        scaled: i64,
    },
    CountryVariable {
        tag: String,
        name: String,
        scaled: i64,
    },
    CountryIdea {
        tag: String,
        name: String,
        value: bool,
    },
    CountryPoliticalPower {
        tag: String,
        scaled: i64,
    },
    CountryCompletedFocus {
        tag: String,
        name: String,
        value: bool,
    },
    Dlc {
        name: String,
        value: bool,
    },
    CountryOriginalTag {
        tag: String,
        original_tag: String,
    },
    CountryTechnology {
        tag: String,
        name: String,
        value: bool,
    },
    CountryDynamicModifier {
        tag: String,
        name: String,
        value: bool,
    },
    StateDynamicModifier {
        id: u32,
        name: String,
        value: bool,
    },
    StateFullyControlledBy {
        id: u32,
        tag: String,
        value: bool,
    },
    CountryHasWarWith {
        tag: String,
        other: String,
        value: bool,
    },
    CountryCapitulated {
        tag: String,
        value: bool,
    },
    CountryManpower {
        tag: String,
        value: u64,
    },
    CountryFuelRatio {
        tag: String,
        scaled: i64,
    },
    CountryFuel {
        tag: String,
        scaled: i64,
    },
}
impl PulseObservation {
    fn key(&self) -> (u8, String, String) {
        match self {
            Self::GlobalFlag { name, .. } => (0, String::new(), name.clone()),
            Self::CountryFlag { tag, name, .. } => (1, tag.clone(), name.clone()),
            Self::CountrySurrender { tag, .. } => (2, tag.clone(), String::new()),
            Self::CountryVariable { tag, name, .. } => (3, tag.clone(), name.clone()),
            Self::CountryIdea { tag, name, .. } => (4, tag.clone(), name.clone()),
            Self::CountryPoliticalPower { tag, .. } => (5, tag.clone(), String::new()),
            Self::CountryCompletedFocus { tag, name, .. } => (6, tag.clone(), name.clone()),
            Self::Dlc { name, .. } => (7, String::new(), name.clone()),
            Self::CountryOriginalTag { tag, .. } => (8, tag.clone(), String::new()),
            Self::CountryTechnology { tag, name, .. } => (9, tag.clone(), name.clone()),
            Self::CountryDynamicModifier { tag, name, .. } => (10, tag.clone(), name.clone()),
            Self::StateDynamicModifier { id, name, .. } => (11, id.to_string(), name.clone()),
            Self::StateFullyControlledBy { id, tag, .. } => (12, id.to_string(), tag.clone()),
            Self::CountryHasWarWith { tag, other, .. } => (13, tag.clone(), other.clone()),
            Self::CountryCapitulated { tag, .. } => (14, tag.clone(), String::new()),
            Self::CountryManpower { tag, .. } => (15, tag.clone(), String::new()),
            Self::CountryFuelRatio { tag, .. } => (16, tag.clone(), String::new()),
            Self::CountryFuel { tag, .. } => (17, tag.clone(), String::new()),
        }
    }
}
struct PulseObservationRow {
    line: usize,
    value: PulseObservation,
}
struct PulseScriptedBinding {
    line: usize,
    name: String,
    source: PathBuf,
}
struct ScenarioPlanRow {
    line: usize,
    tag: String,
    step: hoi4_data_engine::on_actions::GovernanceStep,
}
struct RecurringPlanRow {
    line: usize,
    tag: String,
    selection: hoi4_data_engine::on_actions::RecurringScenarioSelection,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum PlanMode {
    Pulse,
    Scenario,
    Recurring,
}
struct IntegerDrawPlanGroup {
    line: usize,
    // Source path is a literal basename until verified against the chosen catalog.
    witness: hoi4_data_engine::on_actions::PulseIntegerDrawSelection,
}
enum CountryReportField {
    Variable(String),
    Fuel,
    FuelRatio,
}
impl CountryReportField {
    fn read(&self, facts: &hoi4_data_engine::effects::RuntimeFacts) -> Option<f64> {
        match self {
            Self::Variable(name) => facts.variables.get(name).copied(),
            Self::Fuel => facts.triggers.country.fuel,
            Self::FuelRatio => facts.triggers.country.fuel_ratio,
        }
    }
}
struct VariableReportRow {
    line: usize,
    tag: String,
    field: CountryReportField,
}
struct PulsePlanInput {
    rows: Vec<PulsePlanRow>,
    scenario_rows: Vec<ScenarioPlanRow>,
    recurring_rows: Vec<RecurringPlanRow>,
    draw_groups: Vec<IntegerDrawPlanGroup>,
    scripted_selections: Vec<(usize, usize)>,
    variable_reports: Vec<VariableReportRow>,
    observations: Vec<PulseObservationRow>,
    literal_routing: bool,
    scripted_bindings: Vec<PulseScriptedBinding>,
    scripted_trigger_bindings: Vec<PulseScriptedBinding>,
}
fn parse_pulse_scripted_binding(
    line: &str,
    line_number: usize,
    directive: &str,
) -> Result<PulseScriptedBinding, String> {
    let fail = |message: &str| format!("plan line {line_number}: {message}");
    let (label, directory) = match directive {
        "scripted_effect" => ("scripted-effect", "common/scripted_effects"),
        "scripted_trigger" => ("scripted-trigger", "common/scripted_triggers"),
        _ => return Err(fail("invalid scripted binding directive")),
    };
    let tail = line
        .strip_prefix(directive)
        .unwrap_or_default()
        .trim_start();
    let (name, raw) = tail
        .split_once(char::is_whitespace)
        .ok_or_else(|| fail(&format!("expected {directive} NAME FILENAME")))?;
    let mut identifier = name.bytes();
    if !identifier
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !identifier.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(fail(&format!("invalid {label} literal identifier")));
    }
    let raw = raw.trim();
    let filename = if raw.starts_with('"') {
        raw.strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| fail(&format!("invalid quoted {label} filename")))?
    } else {
        if raw.chars().any(char::is_whitespace) {
            return Err(fail(
                "expected one basename; quote a filename containing spaces",
            ));
        }
        raw
    };
    let path = std::path::Path::new(filename);
    if filename.is_empty()
        || filename.trim() != filename
        || filename.contains("..")
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' '))
        || path.components().count() != 1
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        || path.file_stem().is_none_or(|s| s.is_empty())
    {
        return Err(fail(&format!(
            "expected an exact .txt {label} basename (no path or traversal)"
        )));
    }
    Ok(PulseScriptedBinding {
        line: line_number,
        name: name.to_owned(),
        source: PathBuf::from(directory).join(filename),
    })
}

fn pulse_plan_tag(tag: &str) -> bool {
    tag.len() == 3
        && tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
fn pulse_observation_symbol(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn pulse_observation_decimal(value: &str) -> Result<i64, String> {
    // Same exact thousandths and bounded magnitude as local modeled effects.
    // Strict CLI numeric grammar requires integer digits, optional sign, and
    // (if present) one to three decimal digits; no exponent/NaN/rounding.
    let (sign, digits) = if let Some(body) = value.strip_prefix('-') {
        (-1_i64, body)
    } else {
        (1_i64, value.strip_prefix('+').unwrap_or(value))
    };
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
        Some(_) => {
            return Err("invalid decimal observation: expected 1-3 fractional digits".into());
        }
        None => (digits, ""),
    };
    if whole.is_empty()
        || whole.len() > 6
        || fraction.len() > 3
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid decimal observation: expected bounded literal with at most 3 fractional digits".into());
    }
    let integer = whole
        .parse::<i64>()
        .map_err(|_| "decimal observation overflow")?;
    let fraction_scaled = if fraction.is_empty() {
        0
    } else {
        fraction
            .parse::<i64>()
            .map_err(|_| "invalid decimal fraction")?
            * 10_i64.pow(3 - fraction.len() as u32)
    };
    let magnitude = integer
        .checked_mul(1000)
        .and_then(|n| n.checked_add(fraction_scaled))
        .filter(|&n| n <= 999_999_999)
        .ok_or("decimal observation overflow")?;
    Ok(sign * magnitude)
}
fn pulse_observation_fuel_scaled(text: &str) -> Result<i64, String> {
    // Explicit bounded decimal observation only; this is not a game fuel cap.
    const ERROR: &str = "expected nonnegative bounded fuel decimal (0..4294967295.999, at most three fractional digits)";
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
        Some(_) => return Err(ERROR.into()),
        None => (text, ""),
    };
    if whole.is_empty()
        || whole.len() > 10
        || fraction.len() > 3
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(ERROR.into());
    }
    let whole = whole.parse::<u64>().map_err(|_| ERROR.to_owned())?;
    let fractional = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u64>().map_err(|_| ERROR.to_owned())?
            * 10u64.pow(3 - fraction.len() as u32)
    };
    let scaled = whole
        .checked_mul(1000)
        .and_then(|n| n.checked_add(fractional))
        .filter(|n| *n <= u64::from(u32::MAX) * 1000 + 999)
        .ok_or(ERROR)?;
    i64::try_from(scaled).map_err(|_| ERROR.into())
}
fn parse_pulse_observation(
    line: &str,
    fields: &[&str],
) -> Option<Result<PulseObservation, String>> {
    let directive = *fields.first()?;
    if !matches!(
        directive,
        "global_flag"
            | "country_flag"
            | "country_surrender"
            | "country_variable"
            | "country_idea"
            | "country_political_power"
            | "country_completed_focus"
            | "country_original_tag"
            | "country_technology"
            | "country_dynamic_modifier"
            | "state_dynamic_modifier"
            | "state_fully_controlled_by"
            | "country_has_war_with"
            | "country_capitulated"
            | "country_manpower"
            | "country_fuel_ratio"
            | "country_fuel"
            | "dlc"
    ) {
        return None;
    }
    let parse = || -> Result<PulseObservation, String> {
        let yes_no = |value: &str| match value {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err("expected yes or no".to_owned()),
        };
        let tag = |value: &str| {
            if pulse_plan_tag(value) {
                Ok(value.to_owned())
            } else {
                Err("expected a three-character uppercase country tag".to_owned())
            }
        };
        let symbol = |value: &str| {
            if pulse_observation_symbol(value) {
                Ok(value.to_owned())
            } else {
                Err("invalid observation symbol; expected an unqualified literal name".to_owned())
            }
        };
        let modifier = |value: &str| -> Result<String, String> {
            let name = symbol(value)?;
            if [
                "THIS",
                "ROOT",
                "PREV",
                "FROM",
                "OWNER",
                "CONTROLLER",
                "OCCUPIED",
                "CAPITAL",
                "RANDOM",
                "GLOBAL",
                "VAR",
                "EVENT_TARGET",
            ]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
            {
                return Err("reserved or dynamic modifier name".into());
            }
            Ok(name)
        };
        let state_id = |value: &str| -> Result<u32, String> {
            if value.is_empty()
                || value.starts_with('0')
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return Err("expected canonical positive state ID".into());
            }
            value
                .parse::<u32>()
                .map_err(|_| "expected canonical positive state ID".into())
        };
        if directive == "dlc" {
            let rest = line.strip_prefix("dlc").unwrap_or_default().trim_start();
            let Some(rest) = rest.strip_prefix('"') else {
                return Err("expected quoted DLC name followed by yes or no".into());
            };
            let Some((name, tail)) = rest.split_once('"') else {
                return Err("expected quoted DLC name followed by yes or no".into());
            };
            if name.is_empty()
                || name.len() > 128
                || name.trim() != name
                || !name.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(b, b' ' | b'-' | b'_' | b':' | b'\'' | b'&' | b'.')
                })
            {
                return Err("invalid DLC name; expected 1-128 bytes of literal name".into());
            }
            if !tail.starts_with(char::is_whitespace) {
                return Err("expected whitespace after quoted DLC name".into());
            }
            return Ok(PulseObservation::Dlc {
                name: name.to_owned(),
                value: yes_no(tail.trim())?,
            });
        }
        match (directive, fields) {
            ("global_flag", [_, name, value]) => Ok(PulseObservation::GlobalFlag {
                name: symbol(name)?,
                value: yes_no(value)?,
            }),
            ("country_flag", [_, country, name, value]) => Ok(PulseObservation::CountryFlag {
                tag: tag(country)?,
                name: symbol(name)?,
                value: yes_no(value)?,
            }),
            ("country_idea", [_, country, name, value]) => Ok(PulseObservation::CountryIdea {
                tag: tag(country)?,
                name: symbol(name)?,
                value: yes_no(value)?,
            }),
            ("country_has_war_with", [_, country, other, value]) => {
                let tag = tag(country)?;
                if !pulse_plan_tag(other)
                    || !other.bytes().any(|b| b.is_ascii_uppercase())
                    || !tag.bytes().any(|b| b.is_ascii_uppercase())
                {
                    return Err("expected literal country tags".into());
                }
                if tag == *other {
                    return Err("war observation requires distinct country tags".into());
                }
                Ok(PulseObservation::CountryHasWarWith {
                    tag,
                    other: (*other).to_owned(),
                    value: yes_no(value)?,
                })
            }
            ("country_capitulated", [_, country, value]) => {
                Ok(PulseObservation::CountryCapitulated {
                    tag: tag(country)?,
                    value: yes_no(value)?,
                })
            }
            ("country_fuel_ratio", [_, country, value]) => {
                let scaled = pulse_observation_decimal(value)?;
                if !(0..=1000).contains(&scaled) {
                    return Err("country_fuel_ratio must be in the range 0..1".into());
                }
                Ok(PulseObservation::CountryFuelRatio {
                    tag: tag(country)?,
                    scaled,
                })
            }
            ("country_fuel", [_, country, value]) => Ok(PulseObservation::CountryFuel {
                tag: tag(country)?,
                scaled: pulse_observation_fuel_scaled(value)?,
            }),
            ("country_manpower", [_, country, value]) => {
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("expected unsigned integer manpower observation".into());
                }
                let value = value
                    .parse::<u64>()
                    .map_err(|_| "overflowing manpower observation")?;
                Ok(PulseObservation::CountryManpower {
                    tag: tag(country)?,
                    value,
                })
            }
            ("country_dynamic_modifier", [_, country, name, value]) => {
                Ok(PulseObservation::CountryDynamicModifier {
                    tag: tag(country)?,
                    name: modifier(name)?,
                    value: yes_no(value)?,
                })
            }
            ("state_dynamic_modifier", [_, state, name, value]) => {
                Ok(PulseObservation::StateDynamicModifier {
                    id: state_id(state)?,
                    name: modifier(name)?,
                    value: yes_no(value)?,
                })
            }
            ("state_fully_controlled_by", [_, state, country, value]) => {
                if !country.bytes().any(|b| b.is_ascii_uppercase()) {
                    return Err(
                        "expected literal country tag with at least one uppercase letter".into(),
                    );
                }
                Ok(PulseObservation::StateFullyControlledBy {
                    id: state_id(state)?,
                    tag: tag(country)?,
                    value: yes_no(value)?,
                })
            }
            ("country_technology", [_, country, name, value]) => {
                Ok(PulseObservation::CountryTechnology {
                    tag: tag(country)?,
                    name: symbol(name)?,
                    value: yes_no(value)?,
                })
            }
            ("country_original_tag", [_, country, original]) => {
                Ok(PulseObservation::CountryOriginalTag {
                    tag: tag(country)?,
                    original_tag: tag(original)?,
                })
            }
            ("country_completed_focus", [_, country, name, value]) => {
                Ok(PulseObservation::CountryCompletedFocus {
                    tag: tag(country)?,
                    name: symbol(name)?,
                    value: yes_no(value)?,
                })
            }
            ("country_political_power", [_, country, value]) => {
                let scaled = pulse_observation_decimal(value)?;
                if !(-500_000..=2_000_000).contains(&scaled) {
                    return Err("country_political_power must be in the range -500..2000".into());
                }
                Ok(PulseObservation::CountryPoliticalPower {
                    tag: tag(country)?,
                    scaled,
                })
            }
            ("country_surrender", [_, country, value]) => {
                let scaled = pulse_observation_decimal(value)?;
                if !(0..=1000).contains(&scaled) {
                    return Err("country_surrender must be in the range 0..1".into());
                }
                Ok(PulseObservation::CountrySurrender {
                    tag: tag(country)?,
                    scaled,
                })
            }
            ("country_variable", [_, country, name, value]) => {
                let name = symbol(name)?;
                if matches!(
                    name.as_str(),
                    "random"
                        | "ROOT"
                        | "THIS"
                        | "FROM"
                        | "PREV"
                        | "OWNER"
                        | "CONTROLLER"
                        | "OCCUPIED"
                        | "CAPITAL"
                ) {
                    return Err("reserved or dynamic variable name".into());
                }
                Ok(PulseObservation::CountryVariable {
                    tag: tag(country)?,
                    name,
                    scaled: pulse_observation_decimal(value)?,
                })
            }
            _ => Err(format!(
                "invalid {directive} directive; see pulse plan usage"
            )),
        }
    };
    Some(parse())
}

fn parse_root_literal_action(
    line: &str,
    current: &str,
    root: &str,
) -> Result<hoi4_data_engine::on_actions::RootBoundLiteralActionSelection, String> {
    use hoi4_data_engine::on_actions::{PulseScope, RootBoundLiteralActionSelection};
    let scope = |token: &str| -> Result<PulseScope, String> {
        if let Some(tag) = token.strip_prefix("country:") {
            if pulse_plan_tag(tag) && tag.bytes().any(|b| b.is_ascii_uppercase()) {
                return Ok(PulseScope::Country(tag.to_owned()));
            }
        } else if let Some(id) = token.strip_prefix("state:") {
            if !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(id) = id.parse::<u32>() {
                    return Ok(PulseScope::State(id));
                }
            }
        }
        Err("expected typed scope country:TAG or state:ID".into())
    };
    let mut tail = line;
    for _ in 0..5 {
        let (_, rest) = tail
            .trim_start()
            .split_once(char::is_whitespace)
            .ok_or("missing root literal source text")?;
        tail = rest;
    }
    let source_text = tail.trim();
    if source_text.is_empty() || source_text.len() > 64 * 1024 {
        return Err("root literal source text must be nonempty and <=64 KiB".into());
    }
    Ok(RootBoundLiteralActionSelection {
        current: scope(current)?,
        root: scope(root)?,
        source_text: source_text.to_owned(),
    })
}
fn exact_root_scope_exists(
    world: &hoi4_data_engine::runtime::RuntimeWorld,
    scope: &hoi4_data_engine::on_actions::PulseScope,
) -> bool {
    use hoi4_data_engine::{on_actions::PulseScope, triggers::Scope};
    match scope {
        PulseScope::Country(tag) => world.countries.get(tag).is_some_and(|f| {
            f.triggers.scope == Scope::Country && f.triggers.country.tag.as_deref() == Some(tag)
        }),
        PulseScope::State(id) => world
            .states
            .get(id)
            .is_some_and(|f| f.triggers.scope == Scope::State && f.triggers.state.id == Some(*id)),
    }
}
fn read_pulse_plan(
    path: &std::path::Path,
    calendar: &hoi4_data_engine::scheduler::CivilCalendar,
    mode: PlanMode,
) -> Result<PulsePlanInput, String> {
    use hoi4_data_engine::{
        on_actions::{PulseScope, Schedule, Selection},
        scheduler::{ClockLabel, GameHour},
    };
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(PULSE_PLAN_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > PULSE_PLAN_MAX_BYTES {
        return Err("plan exceeds 1 MiB byte limit".into());
    }
    let source = std::str::from_utf8(&bytes).map_err(|e| format!("invalid UTF-8 plan: {e}"))?;
    let mut rows = Vec::new();
    let mut scenario_rows = Vec::<ScenarioPlanRow>::new();
    let mut recurring_rows = Vec::<RecurringPlanRow>::new();
    let mut draw_groups = Vec::<IntegerDrawPlanGroup>::new();
    let mut draw_group_indices = std::collections::BTreeMap::<(usize, GameHour), usize>::new();
    let mut draw_coordinates =
        std::collections::BTreeMap::<(usize, GameHour, usize, usize), usize>::new();
    let mut draw_count = 0usize;
    let mut scripted_selections = Vec::<(usize, usize)>::new();
    let mut scripted_selection_lines = std::collections::BTreeMap::<usize, usize>::new();
    let mut variable_reports = Vec::<VariableReportRow>::new();
    let mut variable_report_lines =
        std::collections::BTreeMap::<(u8, String, String), usize>::new();
    let mut observations: Vec<PulseObservationRow> = Vec::new();
    let mut literal_routing = false;
    let mut scripted_bindings = Vec::<PulseScriptedBinding>::new();
    let mut scripted_trigger_bindings = Vec::<PulseScriptedBinding>::new();
    let mut binding_lines = std::collections::BTreeMap::<String, usize>::new();
    let mut trigger_binding_lines = std::collections::BTreeMap::<String, usize>::new();
    let mut seen = std::collections::BTreeMap::<(u8, String, String), usize>::new();
    let mut dlc_count = 0usize;
    let mut total = 0u64;
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fail = |message: &str| format!("plan line {line_number}: {message}");
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.first() == Some(&"scripted_selection") {
            if mode != PlanMode::Recurring {
                return Err(fail(
                    "scripted_selection is only allowed in recurring scenario plans",
                ));
            }
            if !recurring_rows.is_empty() {
                return Err(fail("scripted_selection headers must precede selections"));
            }
            let ["scripted_selection", ordinal] = fields.as_slice() else {
                return Err(fail("expected scripted_selection INDEX"));
            };
            if ordinal.is_empty() || !ordinal.bytes().all(|b| b.is_ascii_digit()) {
                return Err(fail("invalid scripted selection ordinal"));
            }
            let ordinal = ordinal
                .parse::<usize>()
                .map_err(|_| fail("overflowing scripted selection ordinal"))?;
            if scripted_selections.len() >= 4096 {
                return Err(fail("scripted_selection count exceeds 4096"));
            }
            if let Some(previous) = scripted_selection_lines.insert(ordinal, line_number) {
                return Err(fail(&format!(
                    "duplicate scripted_selection (previous plan line {previous})"
                )));
            }
            scripted_selections.push((line_number, ordinal));
            continue;
        }
        if fields.first().is_some_and(|f| {
            matches!(
                *f,
                "report_country_variable" | "report_country_fuel" | "report_country_fuel_ratio"
            )
        }) {
            if mode != PlanMode::Recurring {
                return Err(fail(
                    "country report selectors are only allowed in recurring scenario plans",
                ));
            }
            if !recurring_rows.is_empty() {
                return Err(fail("variable report headers must precede selections"));
            }
            let (tag, field, key) = match fields.as_slice() {
                ["report_country_variable", tag, name]
                    if pulse_observation_symbol(name) && name.len() <= 128 =>
                {
                    (
                        *tag,
                        CountryReportField::Variable((*name).to_owned()),
                        (0, (*tag).to_owned(), (*name).to_owned()),
                    )
                }
                ["report_country_fuel", tag] => (
                    *tag,
                    CountryReportField::Fuel,
                    (1, (*tag).to_owned(), String::new()),
                ),
                ["report_country_fuel_ratio", tag] => (
                    *tag,
                    CountryReportField::FuelRatio,
                    (2, (*tag).to_owned(), String::new()),
                ),
                _ => {
                    return Err(fail(
                        "expected report_country_variable TAG NAME, report_country_fuel TAG or report_country_fuel_ratio TAG",
                    ));
                }
            };
            if !pulse_plan_tag(tag) {
                return Err(fail("invalid literal report country"));
            }
            if variable_reports.len() >= 128 {
                return Err(fail("combined country report count exceeds 128"));
            }
            if let Some(previous) = variable_report_lines.insert(key, line_number) {
                return Err(fail(&format!(
                    "duplicate variable report (previous plan line {previous})"
                )));
            }
            variable_reports.push(VariableReportRow {
                line: line_number,
                tag: tag.to_owned(),
                field,
            });
            continue;
        }
        if fields.first() == Some(&"integer_draw") {
            use hoi4_data_engine::{
                effects::ExplicitIntegerVariableDraw,
                on_actions::{PulseIntegerDrawSelection, SourceRef},
            };
            if mode != PlanMode::Recurring {
                return Err(fail(
                    "integer_draw is only allowed in recurring scenario plans",
                ));
            }
            if !recurring_rows.is_empty() {
                return Err(fail("integer_draw headers must precede selections"));
            }
            if draw_count >= 16384 {
                return Err(fail("integer draw witness count exceeds 16384"));
            }
            let [
                "integer_draw",
                selection,
                due,
                declaration,
                country,
                filename,
                wrapper,
                member,
                block,
                entry,
                variable,
                min,
                max,
                value,
            ] = fields.as_slice()
            else {
                return Err(fail(
                    "expected integer_draw SELECTION DUE INDEX TAG FILENAME WRAPPER MEMBER BLOCK ENTRY VARIABLE MIN MAX VALUE",
                ));
            };
            let ordinal = |token: &str, label: &str| -> Result<usize, String> {
                if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(fail(&format!(
                        "invalid {label}; expected unsigned decimal integer"
                    )));
                }
                token
                    .parse()
                    .map_err(|_| fail(&format!("overflowing {label}")))
            };
            let due = GameHour(
                due.parse::<u64>()
                    .ok()
                    .filter(|_| !due.is_empty() && due.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or_else(|| fail("invalid due hour"))?,
            );
            ClockLabel::from_hour(due, calendar)
                .map_err(|e| fail(&format!("hour {} outside caller calendar: {e:?}", due.0)))?;
            if !pulse_plan_tag(country) {
                return Err(fail("expected a three-character uppercase country tag"));
            }
            let path = std::path::Path::new(filename);
            if filename.is_empty()
                || filename.len() > 255
                || filename.contains("..")
                || !filename
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                || path.components().count() != 1
                || !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
                || path.file_stem().is_none_or(|s| s.is_empty())
            {
                return Err(fail(
                    "expected an exact .txt source basename (no path or traversal)",
                ));
            }
            if !pulse_observation_symbol(variable) || variable.len() > 128 {
                return Err(fail("invalid literal draw variable"));
            }
            let integer = |token: &str| -> Result<i64, String> {
                let digits = token
                    .strip_prefix('-')
                    .or_else(|| token.strip_prefix('+'))
                    .unwrap_or(token);
                if digits.is_empty()
                    || digits.len() > 6
                    || !digits.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(fail("expected bounded signed integer (up to six digits)"));
                }
                token
                    .parse()
                    .map_err(|_| fail("invalid bounded signed integer"))
            };
            let selection = ordinal(selection, "selection ordinal")?;
            let declaration = ordinal(declaration, "declaration index")?;
            let source = SourceRef {
                path: PathBuf::from(*filename),
                wrapper: ordinal(wrapper, "wrapper")?,
                member: ordinal(member, "member")?,
            };
            let scope = PulseScope::Country((*country).to_owned());
            let draw = ExplicitIntegerVariableDraw {
                block: ordinal(block, "effect block")?,
                entry: ordinal(entry, "entry")?,
                variable: (*variable).to_owned(),
                min: integer(min)?,
                max: integer(max)?,
                value: integer(value)?,
            };
            if let Some(&group_index) = draw_group_indices.get(&(selection, due)) {
                let group = &mut draw_groups[group_index];
                if group.witness.declaration != declaration
                    || group.witness.source != source
                    || group.witness.scope != scope
                {
                    return Err(fail(&format!(
                        "conflicting draw occurrence witness (previous plan line {})",
                        group.line
                    )));
                }
                if let Some(previous) =
                    draw_coordinates.insert((selection, due, draw.block, draw.entry), line_number)
                {
                    return Err(fail(&format!(
                        "duplicate draw coordinate in occurrence (previous plan line {previous})"
                    )));
                }
                group.witness.draws.push(draw);
            } else {
                if draw_groups.len() >= 4096 {
                    return Err(fail("integer draw occurrence count exceeds 4096"));
                }
                draw_group_indices.insert((selection, due), draw_groups.len());
                draw_coordinates.insert((selection, due, draw.block, draw.entry), line_number);
                draw_groups.push(IntegerDrawPlanGroup {
                    line: line_number,
                    witness: PulseIntegerDrawSelection {
                        selection,
                        due,
                        declaration,
                        source,
                        scope,
                        draws: vec![draw],
                    },
                });
            }
            draw_count += 1;
            continue;
        }
        if fields.first() == Some(&"routing") {
            if literal_routing {
                return Err(fail("duplicate routing directive"));
            }
            if !observations.is_empty()
                || !rows.is_empty()
                || !scenario_rows.is_empty()
                || !recurring_rows.is_empty()
                || !draw_groups.is_empty()
                || !scripted_selections.is_empty()
                || !variable_reports.is_empty()
                || !scripted_bindings.is_empty()
                || !scripted_trigger_bindings.is_empty()
            {
                return Err(fail(
                    "routing directive must precede observations and selections (and scripted_effect/scripted_trigger mappings)",
                ));
            }
            if fields.as_slice() != ["routing", "literal"] {
                return Err(fail("expected routing literal"));
            }
            literal_routing = true;
            continue;
        }
        if let Some(&directive @ ("scripted_effect" | "scripted_trigger")) = fields.first() {
            if !rows.is_empty()
                || !scenario_rows.is_empty()
                || !recurring_rows.is_empty()
                || !observations.is_empty()
                || !draw_groups.is_empty()
                || !scripted_selections.is_empty()
                || !variable_reports.is_empty()
            {
                return Err(fail(&format!(
                    "{directive} mappings must precede observations and selections"
                )));
            }
            if scripted_bindings.len() + scripted_trigger_bindings.len() >= 1024 {
                let label =
                    if scripted_trigger_bindings.is_empty() && directive == "scripted_effect" {
                        "scripted-effect"
                    } else if scripted_bindings.is_empty() && directive == "scripted_trigger" {
                        "scripted-trigger"
                    } else {
                        "combined scripted"
                    };
                return Err(fail(&format!("{label} mapping count exceeds 1024")));
            }
            let binding = parse_pulse_scripted_binding(line, line_number, directive)?;
            let (bindings, lines, label) = if directive == "scripted_effect" {
                (
                    &mut scripted_bindings,
                    &mut binding_lines,
                    "scripted-effect",
                )
            } else {
                (
                    &mut scripted_trigger_bindings,
                    &mut trigger_binding_lines,
                    "scripted-trigger",
                )
            };
            if let Some(previous) = lines.insert(binding.name.clone(), line_number) {
                return Err(fail(&format!(
                    "duplicate {label} binding (previous plan line {previous})"
                )));
            }
            bindings.push(binding);
            continue;
        }
        if let Some(value) = parse_pulse_observation(line, &fields) {
            if !rows.is_empty() || !scenario_rows.is_empty() || !recurring_rows.is_empty() {
                return Err(fail("observation directives must precede selections"));
            }
            if observations.len() >= PULSE_PLAN_MAX_OBSERVATIONS {
                return Err(fail("observation count exceeds 4096"));
            }
            let value = value.map_err(|e| fail(&e))?;
            let key = value.key();
            if let Some(&previous) = seen.get(&key) {
                let previous = &observations[previous];
                let kind = if previous.value == value {
                    "duplicate"
                } else {
                    "conflicting"
                };
                return Err(fail(&format!(
                    "{kind} observation (previous plan line {})",
                    previous.line
                )));
            }
            if matches!(&value, PulseObservation::Dlc { .. }) {
                if dlc_count >= 64 {
                    return Err(fail("DLC observation count exceeds 64"));
                }
                dlc_count += 1;
            }
            seen.insert(key, observations.len());
            observations.push(PulseObservationRow {
                line: line_number,
                value,
            });
            continue;
        }
        let num = |token: &str, name: &str| -> Result<u64, String> {
            if !token.bytes().all(|b| b.is_ascii_digit()) {
                return Err(fail(&format!(
                    "invalid {name}; expected an unsigned decimal integer"
                )));
            }
            token
                .parse()
                .map_err(|_| fail(&format!("invalid or overflowing {name}")))
        };
        if mode != PlanMode::Pulse {
            use hoi4_data_engine::{
                event_runtime::{EventScope, ExplicitEventOccurrence},
                focus_rules::FocusProgress,
                on_actions::{
                    GovernanceStep, MAX_RECURRING_SCENARIO_OCCURRENCES, MAX_SCENARIO_STEPS,
                    RecurringScenarioSelection, ScenarioStep,
                },
                tech_rules::ResearchCompletionConfirmation,
                triggers::Truth,
            };
            if scenario_rows.len() + recurring_rows.len() >= MAX_SCENARIO_STEPS {
                return Err(fail("scenario row count exceeds 4096"));
            }
            let tag = |token: &str| -> Result<String, String> {
                if pulse_plan_tag(token) {
                    Ok(token.to_owned())
                } else {
                    Err(fail("expected a three-character uppercase country tag"))
                }
            };
            let index = |token: &str, name: &str| -> Result<usize, String> {
                num(token, name)?
                    .try_into()
                    .map_err(|_| fail(&format!("{name} overflow")))
            };
            let hour = |token: &str, name: &str| -> Result<GameHour, String> {
                let hour = GameHour(num(token, name)?);
                ClockLabel::from_hour(hour, calendar).map_err(|e| {
                    fail(&format!("hour {} outside caller calendar: {e:?}", hour.0))
                })?;
                Ok(hour)
            };
            let parse_event =
                |call: &str,
                 country: &str,
                 start: &str,
                 due: &str,
                 option: &str|
                 -> Result<(String, GameHour, ExplicitEventOccurrence), String> {
                    let tag = tag(country)?;
                    let scheduled_at = hour(start, "scheduled hour")?;
                    let at = hour(due, "due hour")?;
                    if at < scheduled_at {
                        return Err(fail("due hour precedes scheduled hour"));
                    }
                    let option = if option == "none" {
                        None
                    } else {
                        Some(index(option, "option ordinal")?)
                    };
                    let request = ExplicitEventOccurrence {
                        call_index: index(call, "call index")?,
                        scope: EventScope::Country(tag.clone()),
                        scheduled_at,
                        caller_reached: Truth::True,
                        draws: None,
                        option,
                    };
                    Ok((tag, at, request))
                };
            if mode == PlanMode::Recurring {
                let (tag, selection, count) = match fields.as_slice() {
                    ["pulse_series", declaration, country, first, interval, last] => {
                        let tag = tag(country)?;
                        let first = hour(first, "first hour")?;
                        let last = hour(last, "last hour")?;
                        let interval = num(interval, "interval hours")?;
                        if first > last || (interval == 0 && first != last) {
                            return Err(fail(
                                "invalid schedule; zero interval requires equal first/last hour",
                            ));
                        }
                        let (schedule, count) = if interval == 0 {
                            (Schedule::Once(first), 1)
                        } else {
                            let count = ((last.0 - first.0) / interval)
                                .checked_add(1)
                                .ok_or_else(|| fail("occurrence count overflow"))?;
                            (
                                Schedule::Repeat {
                                    first,
                                    interval_hours: interval,
                                    last,
                                },
                                count,
                            )
                        };
                        let selection = RecurringScenarioSelection::Pulse(Selection {
                            declaration: index(declaration, "declaration index")?,
                            scope: PulseScope::Country(tag.clone()),
                            schedule,
                        });
                        (tag, selection, count)
                    }
                    ["pulse_monthly", declaration, country, first, at_hour, count] => {
                        use hoi4_data_engine::scheduler::{CalendarMonthSeries, DateLabel};
                        let tag = tag(country)?;
                        let date = event_epoch(std::ffi::OsStr::new(first))
                            .map_err(|e| fail(&format!("invalid calendar monthly label: {e}")))?;
                        let at_hour = num(at_hour, "monthly hour")?;
                        if at_hour >= 24 {
                            return Err(fail("monthly hour must be 0..23"));
                        }
                        let count = num(count, "monthly count")?;
                        if count > MAX_RECURRING_SCENARIO_OCCURRENCES {
                            return Err(fail("total occurrences exceed 1000000 limit"));
                        }
                        let label = ClockLabel::new(
                            DateLabel::new(date.0, date.1 as u8, date.2 as u8),
                            at_hour as u8,
                        );
                        let series =
                            CalendarMonthSeries::new(*calendar, label, count).map_err(|e| {
                                fail(&format!("invalid calendar monthly series: {e:?}"))
                            })?;
                        let selection = RecurringScenarioSelection::Pulse(Selection {
                            declaration: index(declaration, "declaration index")?,
                            scope: PulseScope::Country(tag.clone()),
                            schedule: Schedule::CalendarMonthly(series),
                        });
                        (tag, selection, count)
                    }
                    ["event", call, country, start, due, "confirmed", option] => {
                        let (tag, at, request) = parse_event(call, country, start, due, option)?;
                        (
                            tag,
                            RecurringScenarioSelection::Event {
                                at,
                                request,
                                progress: FocusProgress::default(),
                            },
                            1,
                        )
                    }
                    ["root_literal", current, root, at, "confirmed", ..] => {
                        let action =
                            parse_root_literal_action(line, current, root).map_err(|e| fail(&e))?;
                        (
                            String::new(),
                            RecurringScenarioSelection::RootBoundLiteral {
                                at: hour(at, "root literal hour")?,
                                caller_confirmed: Truth::True,
                                actions: vec![action],
                            },
                            1,
                        )
                    }
                    _ => {
                        return Err(fail(
                            "expected pulse_series INDEX TAG FIRST INTERVAL LAST, pulse_monthly INDEX TAG YYYY.M.D HOUR COUNT, event CALL TAG SCHEDULED DUE confirmed OPTION, or root_literal CURRENT_SCOPE ROOT_SCOPE HOUR confirmed SCRIPT",
                        ));
                    }
                };
                total = total
                    .checked_add(count)
                    .filter(|&n| n <= MAX_RECURRING_SCENARIO_OCCURRENCES)
                    .ok_or_else(|| fail("total occurrences exceed 1000000 limit"))?;
                recurring_rows.push(RecurringPlanRow {
                    line: line_number,
                    tag,
                    selection,
                });
                continue;
            }
            let (tag, step) = match fields.as_slice() {
                ["pulse", declaration, country, at] => {
                    let tag = tag(country)?;
                    let step = ScenarioStep::Pulse {
                        at: hour(at, "pulse hour")?,
                        declaration: index(declaration, "declaration index")?,
                        scope: PulseScope::Country(tag.clone()),
                    };
                    (tag, GovernanceStep::Scenario(step))
                }
                ["event", call, country, start, due, "confirmed", option] => {
                    let (tag, at, request) = parse_event(call, country, start, due, option)?;
                    let step = ScenarioStep::Event {
                        at,
                        request,
                        progress: FocusProgress::default(),
                    };
                    (tag, GovernanceStep::Scenario(step))
                }
                ["root_literal", current, root, at, "confirmed", ..] => {
                    let action =
                        parse_root_literal_action(line, current, root).map_err(|e| fail(&e))?;
                    (
                        String::new(),
                        GovernanceStep::RootBoundLiteral {
                            at: hour(at, "root literal hour")?,
                            caller_confirmed: Truth::True,
                            actions: vec![action],
                        },
                    )
                }
                ["focus_complete", id, country, at, "confirmed"] => {
                    let tag = tag(country)?;
                    if !pulse_observation_symbol(id) || id.len() > 128 {
                        return Err(fail("invalid literal focus ID"));
                    }
                    let step = GovernanceStep::Focus {
                        at: hour(at, "focus completion hour")?,
                        country: tag.clone(),
                        id: (*id).to_owned(),
                        caller_confirmed: Truth::True,
                    };
                    (tag, step)
                }
                [
                    "research_complete",
                    id,
                    country,
                    at,
                    "time_confirmed",
                    "slot_confirmed",
                    "tree_confirmed",
                    root @ ("root_selected" | "root_unbound"),
                ] => {
                    let tag = tag(country)?;
                    if !pulse_observation_symbol(id) || id.len() > 128 {
                        return Err(fail("invalid literal technology ID"));
                    }
                    let step = GovernanceStep::Research {
                        at: hour(at, "research completion hour")?,
                        country: tag.clone(),
                        id: (*id).to_owned(),
                        confirmation: ResearchCompletionConfirmation {
                            time_completed: true,
                            slot_confirmed: true,
                            tree_selection_confirmed: true,
                            bind_root_to_selected_country: *root == "root_selected",
                        },
                    };
                    (tag, step)
                }
                _ => {
                    return Err(fail(
                        "expected pulse DECLARATION TAG HOUR, event CALL TAG SCHEDULED_HOUR DUE_HOUR confirmed OPTION, focus_complete ID TAG HOUR confirmed, research_complete ID TAG HOUR time_confirmed slot_confirmed tree_confirmed root_selected|root_unbound, or root_literal CURRENT_SCOPE ROOT_SCOPE HOUR confirmed SCRIPT",
                    ));
                }
            };
            if scenario_rows
                .last()
                .is_some_and(|r| r.step.at() > step.at())
            {
                return Err(fail(
                    "scenario due hours must be nondecreasing; equal-hour file order is explicit",
                ));
            }
            scenario_rows.push(ScenarioPlanRow {
                line: line_number,
                tag,
                step,
            });
            continue;
        }
        if rows.len() >= PULSE_PLAN_MAX_SELECTIONS {
            return Err(fail("selection count exceeds 4096"));
        }
        if fields.len() != 5 {
            return Err(fail(
                "expected index TAG first_hour interval_hours last_hour",
            ));
        }
        let declaration: usize = num(fields[0], "declaration index")?
            .try_into()
            .map_err(|_| fail("declaration index overflow"))?;
        let tag = fields[1];
        if !pulse_plan_tag(tag) {
            return Err(fail("expected a three-character uppercase country tag"));
        }
        let first = GameHour(num(fields[2], "first hour")?);
        let interval = num(fields[3], "interval hours")?;
        let last = GameHour(num(fields[4], "last hour")?);
        if first > last || (interval == 0 && first != last) {
            return Err(fail(
                "invalid schedule; zero interval requires equal first/last hour",
            ));
        }
        for hour in [first, last] {
            ClockLabel::from_hour(hour, calendar)
                .map_err(|e| fail(&format!("hour {} outside caller calendar: {e:?}", hour.0)))?;
        }
        let (schedule, count) = if interval == 0 {
            (Schedule::Once(first), 1)
        } else {
            let count = ((last.0 - first.0) / interval)
                .checked_add(1)
                .ok_or_else(|| fail("occurrence count overflow"))?;
            (
                Schedule::Repeat {
                    first,
                    interval_hours: interval,
                    last,
                },
                count,
            )
        };
        total = total
            .checked_add(count)
            .filter(|&n| n <= PULSE_PLAN_MAX_OCCURRENCES)
            .ok_or_else(|| fail("total occurrences exceed 1000000 limit"))?;
        rows.push(PulsePlanRow {
            line: line_number,
            selection: Selection {
                declaration,
                scope: PulseScope::Country(tag.to_owned()),
                schedule,
            },
            last,
        });
    }
    if !scripted_selections.is_empty() {
        let line = scripted_selections[0].0;
        if draw_groups.is_empty()
            || (scripted_bindings.is_empty() && scripted_trigger_bindings.is_empty())
        {
            return Err(format!(
                "plan line {line}: partitioned scripted_selection mode requires exact scripted bindings and integer_draw witnesses"
            ));
        }
    }
    if !draw_groups.is_empty() {
        let line = draw_groups[0].line;
        let scoped_observations = observations.iter().any(|r| {
            matches!(
                &r.value,
                PulseObservation::GlobalFlag { .. }
                    | PulseObservation::StateDynamicModifier { .. }
                    | PulseObservation::StateFullyControlledBy { .. }
            )
        });
        if scoped_observations {
            return Err(format!(
                "plan line {line}: integer_draw mode is local-only; global/state observations cannot mix"
            ));
        }
        if scripted_selections.is_empty()
            && (literal_routing
                || !scripted_bindings.is_empty()
                || !scripted_trigger_bindings.is_empty())
        {
            return Err(format!(
                "plan line {line}: integer_draw mode is local-only; routing/scripted bindings require explicit scripted_selection partition"
            ));
        }
    }
    if mode == PlanMode::Scenario && scenario_rows.is_empty() {
        return Err("plan contains no scenario rows".into());
    }
    if mode == PlanMode::Recurring && recurring_rows.is_empty() {
        return Err("plan contains no recurring selections".into());
    }
    if mode == PlanMode::Pulse && rows.is_empty() {
        return Err("plan contains no selections".into());
    }
    Ok(PulsePlanInput {
        rows,
        scenario_rows,
        recurring_rows,
        draw_groups,
        scripted_selections,
        variable_reports,
        observations,
        literal_routing,
        scripted_bindings,
        scripted_trigger_bindings,
    })
}

fn apply_pulse_observations(
    world: &mut hoi4_data_engine::runtime::RuntimeWorld,
    observations: &[PulseObservationRow],
    line_kind: &str,
) -> Result<(), String> {
    use hoi4_data_engine::{effects::RuntimeFacts, runtime::RuntimeWorld, triggers::Scope};
    use std::collections::btree_map::Entry;
    fn insert<K: Ord, V: PartialEq>(
        map: &mut std::collections::BTreeMap<K, V>,
        key: K,
        value: V,
    ) -> Result<(), String> {
        match map.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(value);
                Ok(())
            }
            Entry::Occupied(entry) if entry.get() == &value => {
                Err("duplicate known observation from initialized history/world".into())
            }
            Entry::Occupied(_) => {
                Err("conflicting known observation from initialized history/world".into())
            }
        }
    }
    fn country<'w>(world: &'w mut RuntimeWorld, tag: &str) -> Result<&'w mut RuntimeFacts, String> {
        let facts = world
            .countries
            .get_mut(tag)
            .ok_or_else(|| format!("unknown country {tag}"))?;
        if facts.triggers.scope != Scope::Country
            || facts.triggers.country.tag.as_deref() != Some(tag)
        {
            return Err(format!("unverified initialized country scope {tag}"));
        }
        Ok(facts)
    }
    fn state(world: &mut RuntimeWorld, id: u32) -> Result<&mut RuntimeFacts, String> {
        let facts = world
            .states
            .get_mut(&id)
            .ok_or_else(|| format!("unknown state {id}"))?;
        if facts.triggers.scope != Scope::State || facts.triggers.state.id != Some(id) {
            return Err(format!("unverified initialized state scope {id}"));
        }
        Ok(facts)
    }
    for row in observations {
        let mut apply = || -> Result<(), String> {
            match &row.value {
                PulseObservation::GlobalFlag { name, value } => {
                    insert(&mut world.global_flags, name.clone(), *value)
                }
                PulseObservation::CountryFlag { tag, name, value } => insert(
                    &mut country(world, tag)?.triggers.country.flags,
                    name.clone(),
                    *value,
                ),
                PulseObservation::CountryIdea { tag, name, value } => insert(
                    &mut country(world, tag)?.triggers.country.ideas,
                    name.clone(),
                    *value,
                ),
                PulseObservation::CountryHasWarWith { tag, other, value } => {
                    let reciprocal = country(world, other)?
                        .triggers
                        .country
                        .wars_with
                        .get(tag)
                        .copied();
                    if reciprocal.is_some_and(|known| known != *value) {
                        return Err("conflicting reciprocal war observation".into());
                    }
                    // Record exactly the named direction, never the reciprocal.
                    insert(
                        &mut country(world, tag)?.triggers.country.wars_with,
                        other.clone(),
                        *value,
                    )
                }
                PulseObservation::CountryCapitulated { tag, value } => {
                    let slot = &mut country(world, tag)?.triggers.country.capitulated;
                    match *slot {
                        Some(old) if old == *value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(*value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountryFuelRatio { tag, scaled } => {
                    let slot = &mut country(world, tag)?.triggers.country.fuel_ratio;
                    let value = *scaled as f64 / 1000.0;
                    match *slot {
                        Some(old) if old == value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountryFuel { tag, scaled } => {
                    let slot = &mut country(world, tag)?.triggers.country.fuel;
                    let value = *scaled as f64 / 1000.0;
                    match *slot {
                        Some(old) if old == value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountryManpower { tag, value } => {
                    let slot = &mut country(world, tag)?.triggers.country.manpower;
                    match *slot {
                        Some(old) if old == *value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(*value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountryDynamicModifier { tag, name, value } => insert(
                    &mut country(world, tag)?.triggers.country.dynamic_modifiers,
                    name.clone(),
                    *value,
                ),
                PulseObservation::StateDynamicModifier { id, name, value } => insert(
                    &mut state(world, *id)?.triggers.state.dynamic_modifiers,
                    name.clone(),
                    *value,
                ),
                PulseObservation::StateFullyControlledBy { id, tag, value } => {
                    // Full controller membership is independent of ownership.
                    // The named country and exact state must both exist.
                    let _ = country(world, tag)?;
                    let map = &mut state(world, *id)?.triggers.state.fully_controlled_by;
                    if *value && map.iter().any(|(other, known)| other != tag && *known) {
                        return Err(format!("conflicting full controllers for state {id}"));
                    }
                    insert(map, tag.clone(), *value)
                }
                PulseObservation::CountryTechnology { tag, name, value } => insert(
                    &mut country(world, tag)?.triggers.country.technologies,
                    name.clone(),
                    *value,
                ),
                PulseObservation::CountryCompletedFocus { tag, name, value } => insert(
                    &mut country(world, tag)?.triggers.country.completed_focuses,
                    name.clone(),
                    *value,
                ),
                PulseObservation::CountryOriginalTag { tag, original_tag } => {
                    let slot = &mut country(world, tag)?.triggers.country.original_tag;
                    match slot {
                        Some(old) if old == original_tag => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(original_tag.clone());
                            Ok(())
                        }
                    }
                }
                PulseObservation::Dlc { name, value } => {
                    // Validate every already loaded canonical scope before touching any map.
                    let mut known = false;
                    for facts in world.countries.values().chain(world.states.values()) {
                        if let Some(old) = facts.triggers.dlc.get(name) {
                            if old != value {
                                return Err("conflicting known DLC observation from initialized history/world".into());
                            }
                            known = true;
                        }
                    }
                    if known {
                        return Err(
                            "duplicate known DLC observation from initialized history/world".into(),
                        );
                    }
                    for facts in world
                        .countries
                        .values_mut()
                        .chain(world.states.values_mut())
                    {
                        facts.triggers.dlc.insert(name.clone(), *value);
                    }
                    Ok(())
                }
                PulseObservation::CountryPoliticalPower { tag, scaled } => {
                    let slot = &mut country(world, tag)?.country_political_power;
                    let value = *scaled as f64 / 1000.0;
                    match *slot {
                        Some(old) if old == value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountrySurrender { tag, scaled } => {
                    let slot = &mut country(world, tag)?.triggers.country.surrender_progress;
                    let value = *scaled as f64 / 1000.0;
                    match *slot {
                        Some(old) if old == value => {
                            Err("duplicate known observation from initialized history/world".into())
                        }
                        Some(_) => Err(
                            "conflicting known observation from initialized history/world".into(),
                        ),
                        None => {
                            *slot = Some(value);
                            Ok(())
                        }
                    }
                }
                PulseObservation::CountryVariable { tag, name, scaled } => insert(
                    &mut country(world, tag)?.variables,
                    name.clone(),
                    *scaled as f64 / 1000.0,
                ),
            }
        };
        apply().map_err(|e| format!("{line_kind} line {}: {e}", row.line))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default)]
struct PulsePlanStats {
    pulses: u64,
    effects: u64,
    branches: u64,
}
impl PulsePlanStats {
    fn add(&mut self, pulses: u64, effects: u64, branches: u64) -> Result<(), String> {
        self.pulses = self
            .pulses
            .checked_add(pulses)
            .ok_or("pulse count overflow")?;
        self.effects = self
            .effects
            .checked_add(effects)
            .ok_or("effect count overflow")?;
        self.branches = self
            .branches
            .checked_add(branches)
            .ok_or("branch count overflow")?;
        Ok(())
    }
}
fn record_pulse_plan_receipts(
    stats: &mut [PulsePlanStats],
    receipts: Vec<hoi4_data_engine::on_actions::PulseReceipt>,
) -> Result<(), String> {
    for receipt in receipts {
        stats
            .get_mut(receipt.occurrence.selection)
            .ok_or("invalid receipt selection")?
            .add(1, receipt.applied as u64, receipt.selected_branches as u64)?;
    }
    Ok(())
}
fn print_pulse_plan_stats(
    rows: &[PulsePlanRow],
    stats: &[PulsePlanStats],
    runner: &hoi4_data_engine::on_actions::PulseRunner<'_>,
) -> Result<(), String> {
    let mut total = PulsePlanStats::default();
    for (index, (row, stat)) in rows.iter().zip(stats).enumerate() {
        total.add(stat.pulses, stat.effects, stat.branches)?;
        println!(
            "Plan line {} selection {index} declaration {}: committed pulses: {}; primitive effects: {}; selected branches: {}",
            row.line, row.selection.declaration, stat.pulses, stat.effects, stat.branches
        );
    }
    println!(
        "Committed pulses: {}; primitive effects: {}; hour: {}; pending series: {}",
        total.pulses,
        total.effects,
        runner.now().0,
        runner.pending_series()
    );
    Ok(())
}
fn run_pulse_plan_cli(root: &std::path::Path, flags: &[std::ffi::OsString]) -> Result<(), String> {
    use hoi4_data_engine::{
        on_actions::{PulsePlan, PulseRunError, PulseRunner},
        runtime::RuntimeWorld,
    };
    let (epoch, calendar) = parse_pulse_calendar(&flags[2], &flags[3])?;
    let PulsePlanInput {
        rows,
        observations,
        literal_routing,
        scripted_bindings,
        scripted_trigger_bindings,
        ..
    } = read_pulse_plan(std::path::Path::new(&flags[1]), &calendar, PlanMode::Pulse)?;
    let catalog = load_pulse_catalog(root)?;
    // Validate each explicit selection before any execution, with line-specific diagnostics.
    for row in &rows {
        PulsePlan::new(&catalog, vec![row.selection.clone()])
            .map_err(|e| format!("plan line {}: invalid selected pulse: {e:?}", row.line))?;
    }
    let mut world = RuntimeWorld::load(root, epoch)?;
    apply_pulse_observations(&mut world, &observations, "plan")?;
    if !observations.is_empty() {
        println!(
            "Explicit caller observations: {}; supplied input facts only, missing observations remain unknown. No campaign or historical accuracy inferred.",
            observations.len()
        );
    }
    let end = rows
        .iter()
        .map(|r| r.last)
        .max()
        .ok_or("plan contains no selections")?;
    let mut runner = PulseRunner::new_with_calendar(
        world,
        &catalog,
        rows.iter().map(|r| r.selection.clone()).collect(),
        calendar,
    )
    .map_err(|e| format!("invalid pulse plan: {e:?}"))?;
    if literal_routing {
        runner = runner.with_literal_scope_blocks();
        println!(
            "Explicit caller routing: literal country/state wrappers in root and selected branch bodies; directly nested/dynamic scopes are unsupported. No automatic game routing inferred."
        );
    }
    if let Some(inputs) =
        load_plan_scripted_inputs(root, &scripted_bindings, &scripted_trigger_bindings)?
    {
        if let Some(triggers) = &inputs.triggers {
            runner
                .prepare_scripted_effects_and_triggers(
                    &inputs.scripted,
                    &inputs.mapping,
                    triggers,
                    &inputs.trigger_mapping,
                    Default::default(),
                )
                .map_err(|e| {
                    format!("scripted-effect/trigger preflight failed before execution: {e:?}")
                })?;
            println!(
                "Explicit caller scripted-effect bindings: {}; scripted-trigger bindings: {}; combined prepared usage {:?}. No implicit file/name resolution or parameter substitution.",
                inputs.mapping.len(),
                inputs.trigger_mapping.len(),
                runner.scripted_effect_usage()
            );
        } else {
            runner
                .prepare_scripted_effects(&inputs.scripted, &inputs.mapping, Default::default())
                .map_err(|e| format!("scripted-effect preflight failed before execution: {e:?}"))?;
            println!(
                "Explicit caller scripted-effect bindings: {}; prepared usage {:?}. No implicit file/name resolution or parameter substitution.",
                inputs.mapping.len(),
                runner.scripted_effect_usage()
            );
        }
    }
    let mut stats = vec![PulsePlanStats::default(); rows.len()];
    loop {
        match runner.advance_budgeted(end, PULSE_PLAN_BATCH_SIZE) {
            Ok(batch) => {
                record_pulse_plan_receipts(&mut stats, batch.receipts)?;
                if batch.reached_end {
                    break;
                }
            }
            Err(PulseRunError::Halted { failure, receipts }) => {
                record_pulse_plan_receipts(&mut stats, receipts)?;
                print_pulse_plan_stats(&rows, &stats, &runner)?;
                let line = rows
                    .get(failure.occurrence.selection)
                    .ok_or("invalid failed selection")?
                    .line;
                return Err(format!(
                    "explicit pulse stopped at plan line {line}: {failure:?}; prior pulses retained in memory, no replay"
                ));
            }
            Err(e) => return Err(format!("explicit pulse plan stopped: {e:?}")),
        }
    }
    print_pulse_plan_stats(&rows, &stats, &runner)?;
    println!(
        "Explicit caller schedule and modeled local effects only. No original game tick equivalence or autonomous hook dispatch."
    );
    Ok(())
}

struct PlanScriptedInputs {
    scripted: hoi4_data_engine::scripted_effects::ScriptedEffectCatalog,
    mapping: std::collections::BTreeMap<String, PathBuf>,
    triggers: Option<hoi4_data_engine::scripted_triggers::ScriptedTriggerCatalog>,
    trigger_mapping: std::collections::BTreeMap<String, PathBuf>,
}
fn load_plan_scripted_inputs(
    root: &std::path::Path,
    scripted_bindings: &[PulseScriptedBinding],
    scripted_trigger_bindings: &[PulseScriptedBinding],
) -> Result<Option<PlanScriptedInputs>, String> {
    use hoi4_data_engine::{
        script::{Entry, Value},
        scripted_effects::ScriptedEffectCatalog,
        scripted_triggers::ScriptedTriggerCatalog,
    };
    if scripted_bindings.is_empty() && scripted_trigger_bindings.is_empty() {
        return Ok(None);
    }
    let scripted = if scripted_bindings.is_empty() {
        ScriptedEffectCatalog::default()
    } else {
        ScriptedEffectCatalog::load_original(root)
            .map_err(|e| format!("scripted-effect source index failed: {e}"))?
    };
    let mut mapping = std::collections::BTreeMap::new();
    for binding in scripted_bindings {
        let call = Entry::Assign {
            key: binding.name.clone(),
            op: "=".into(),
            value: Value::Atom("yes".into()),
        };
        let resolved = scripted.resolve(&binding.source, &call).map_err(|e| {
            format!(
                "plan line {}: scripted-effect {} in {}: {e:?}",
                binding.line,
                binding.name,
                binding.source.display()
            )
        })?;
        println!(
            "Plan line {} scripted-effect binding {} -> {} [root {}]",
            binding.line,
            binding.name,
            binding.source.display(),
            resolved.definition.root_index
        );
        mapping.insert(binding.name.clone(), binding.source.clone());
    }
    let mut trigger_mapping = std::collections::BTreeMap::new();
    let triggers = if scripted_trigger_bindings.is_empty() {
        None
    } else {
        let triggers = ScriptedTriggerCatalog::load_original(root)
            .map_err(|e| format!("scripted-trigger source index failed: {e}"))?;
        for binding in scripted_trigger_bindings {
            let call = Entry::Assign {
                key: binding.name.clone(),
                op: "=".into(),
                value: Value::Atom("yes".into()),
            };
            let resolved = triggers.resolve(&binding.source, &call).map_err(|e| {
                format!(
                    "plan line {}: scripted-trigger {} in {}: {e:?}",
                    binding.line,
                    binding.name,
                    binding.source.display()
                )
            })?;
            println!(
                "Plan line {} scripted-trigger binding {} -> {} [root {}]",
                binding.line,
                binding.name,
                binding.source.display(),
                resolved.definition.root_index
            );
            trigger_mapping.insert(binding.name.clone(), binding.source.clone());
        }
        Some(triggers)
    };
    Ok(Some(PlanScriptedInputs {
        scripted,
        mapping,
        triggers,
        trigger_mapping,
    }))
}
fn run_recurring_scenario_cli(
    root: &std::path::Path,
    flags: &[std::ffi::OsString],
) -> Result<(), String> {
    use hoi4_data_engine::{
        events::Catalog,
        on_actions::{
            IntegerDrawPrepareError, PartitionedPulsePrepareError, PulseScope,
            RecurringScenarioBuildError, RecurringScenarioReceipt, RecurringScenarioRunError,
            RecurringScenarioRunner, RecurringScenarioSelection,
        },
        runtime::RuntimeWorld,
        triggers::Scope,
    };
    let (epoch, calendar) = parse_pulse_calendar(&flags[2], &flags[3])?;
    let PulsePlanInput {
        recurring_rows: rows,
        mut draw_groups,
        scripted_selections,
        variable_reports,
        observations,
        literal_routing,
        scripted_bindings,
        scripted_trigger_bindings,
        ..
    } = read_pulse_plan(
        std::path::Path::new(&flags[1]),
        &calendar,
        PlanMode::Recurring,
    )?;
    let has_pulses = rows
        .iter()
        .any(|r| matches!(&r.selection, RecurringScenarioSelection::Pulse(_)));
    let has_events = rows
        .iter()
        .any(|r| matches!(&r.selection, RecurringScenarioSelection::Event { .. }));
    let has_root_bound = rows.iter().any(|r| {
        matches!(
            &r.selection,
            RecurringScenarioSelection::RootBoundLiteral { .. }
        )
    });
    let pulses = if has_pulses {
        load_pulse_catalog(root)?
    } else {
        Default::default()
    };
    let events = if has_events {
        Catalog::load(root)?
    } else {
        Catalog::default()
    };
    if !has_pulses
        && (literal_routing
            || !scripted_bindings.is_empty()
            || !scripted_trigger_bindings.is_empty())
    {
        return Err("pulse-only routing/scripted bindings require a pulse row".into());
    }
    let mut world = RuntimeWorld::load(root, epoch)?;
    apply_pulse_observations(&mut world, &observations, "plan")?;
    for row in &rows {
        if let RecurringScenarioSelection::RootBoundLiteral { actions, .. } = &row.selection {
            for action in actions {
                if !exact_root_scope_exists(&world, &action.current) {
                    return Err(format!(
                        "plan line {}: unknown or unverified current scope {:?}",
                        row.line, action.current
                    ));
                }
                if !exact_root_scope_exists(&world, &action.root) {
                    return Err(format!(
                        "plan line {}: unknown or unverified root scope {:?}",
                        row.line, action.root
                    ));
                }
            }
            continue;
        }
        if !world.countries.get(&row.tag).is_some_and(|f| {
            f.triggers.scope == Scope::Country
                && f.triggers.country.tag.as_deref() == Some(&row.tag)
        }) {
            return Err(format!(
                "plan line {}: unknown or unverified country {}",
                row.line, row.tag
            ));
        }
    }
    let mut variable_before = Vec::with_capacity(variable_reports.len());
    for report in &variable_reports {
        let facts = world
            .countries
            .get(&report.tag)
            .filter(|f| {
                f.triggers.scope == Scope::Country
                    && f.triggers.country.tag.as_deref() == Some(&report.tag)
            })
            .ok_or_else(|| {
                format!(
                    "plan line {}: unknown or unverified report country {}",
                    report.line, report.tag
                )
            })?;
        variable_before.push(report.field.read(facts));
    }
    let mut runner = RecurringScenarioRunner::new(
        world,
        &pulses,
        &events,
        rows.iter().map(|r| r.selection.clone()).collect(),
        Some(calendar),
    )
    .map_err(|e| {
        let selection = match &e {
            RecurringScenarioBuildError::Pulse { selection, .. }
            | RecurringScenarioBuildError::Event { selection, .. }
            | RecurringScenarioBuildError::WrongDue { selection, .. }
            | RecurringScenarioBuildError::RootBound { selection, .. } => Some(*selection),
            _ => None,
        };
        match selection.and_then(|i| rows.get(i)) {
            Some(r) => format!("plan line {}: invalid recurring selection: {e:?}", r.line),
            None => format!("invalid recurring scenario: {e:?}"),
        }
    })?;
    println!(
        "Explicit caller recurring scenario: {} selections; {} finite occurrences; {} observations. Due hour then full caller row ordinal. No original dispatch or inferred recurrence.",
        rows.len(),
        runner.total_occurrences(),
        observations.len()
    );
    let partitioned = !scripted_selections.is_empty();
    if literal_routing {
        runner = runner.with_literal_scope_blocks();
        if partitioned {
            println!(
                "Explicit literal routing applies only to scripted_selection rows in this partition."
            );
        } else {
            println!("Explicit literal routing applies to pulse rows only.");
        }
    }
    let scripted_inputs =
        load_plan_scripted_inputs(root, &scripted_bindings, &scripted_trigger_bindings)?;
    if let Some(inputs) = scripted_inputs.as_ref().filter(|_| !partitioned) {
        if let Some(triggers) = &inputs.triggers {
            runner
                .prepare_scripted_effects_and_triggers(
                    &inputs.scripted,
                    &inputs.mapping,
                    triggers,
                    &inputs.trigger_mapping,
                    Default::default(),
                )
                .map_err(|e| {
                    format!("scripted-effect/trigger preflight failed before execution: {e:?}")
                })?;
        } else {
            runner
                .prepare_scripted_effects(&inputs.scripted, &inputs.mapping, Default::default())
                .map_err(|e| format!("scripted-effect preflight failed before execution: {e:?}"))?;
        }
        println!(
            "Explicit caller pulse-only scripted-effect bindings: {}; scripted-trigger bindings: {}; bounded preflight usage {:?}.",
            inputs.mapping.len(),
            inputs.trigger_mapping.len(),
            runner.scripted_effect_usage()
        );
    }
    let mut draw_baselines =
        std::collections::BTreeMap::<String, std::collections::BTreeMap<String, f64>>::new();
    let draw_mode = !draw_groups.is_empty();
    if draw_mode {
        for group in &mut draw_groups {
            let w = &mut group.witness;
            let actual = pulses
                .declarations()
                .get(w.declaration)
                .map(|d| &d.source)
                .ok_or_else(|| {
                    format!(
                        "plan line {}: integer draw WitnessMismatch: unknown declaration {}",
                        group.line, w.declaration
                    )
                })?;
            if actual.path.file_name() != Some(w.source.path.as_os_str())
                || actual.wrapper != w.source.wrapper
                || actual.member != w.source.member
            {
                return Err(format!(
                    "plan line {}: integer draw WitnessMismatch: exact source basename/wrapper/member differs from selected declaration",
                    group.line
                ));
            }
            // Only after checking the complete CLI source witness, use the
            // indexed path itself so platform-specific path spelling is exact.
            w.source = actual.clone();
        }
        let draw_error = |e: &IntegerDrawPrepareError| {
            let key = match e {
                IntegerDrawPrepareError::MissingSelection { selection } => Some((*selection, None)),
                IntegerDrawPrepareError::WitnessMismatch { selection, due }
                | IntegerDrawPrepareError::OutsideSchedule { selection, due }
                | IntegerDrawPrepareError::DuplicateOccurrence { selection, due }
                | IntegerDrawPrepareError::InvalidDraw { selection, due, .. } => {
                    Some((*selection, Some(*due)))
                }
                _ => None,
            };
            let line = key
                .and_then(|(selection, due)| {
                    draw_groups.iter().find(|g| {
                        g.witness.selection == selection && due.is_none_or(|d| g.witness.due == d)
                    })
                })
                .map_or(draw_groups[0].line, |g| g.line);
            format!("plan line {line}: integer draw preflight failed before execution: {e:?}")
        };
        let draws = draw_groups.iter().map(|g| g.witness.clone()).collect();
        if partitioned {
            let inputs = scripted_inputs
                .as_ref()
                .ok_or("missing partitioned scripted bindings")?;
            let empty_triggers =
                hoi4_data_engine::scripted_triggers::ScriptedTriggerCatalog::default();
            let triggers = inputs.triggers.as_ref().unwrap_or(&empty_triggers);
            runner.prepare_partitioned_scripted_and_draws(scripted_selections.iter().map(|(_,ordinal)|*ordinal).collect(),&inputs.scripted,&inputs.mapping,triggers,&inputs.trigger_mapping,Default::default(),draws)
                .map_err(|e|{
                    if let PartitionedPulsePrepareError::Draw(error)=&e{return draw_error(error);}
                    let ordinal=match &e{
                        PartitionedPulsePrepareError::MissingScriptedSelection{selection}|PartitionedPulsePrepareError::DuplicateScriptedSelection{selection}=>Some(*selection),
                        PartitionedPulsePrepareError::Overlap{scripted_selection,..}=>Some(*scripted_selection),
                        _=>None,
                    };
                    let line=ordinal.and_then(|n|scripted_selections.iter().find(|(_,selection)|*selection==n)).map_or(scripted_selections[0].0,|(line,_)|*line);
                    format!("plan line {line}: partitioned scripted/draw preflight failed before execution: {e:?}")
                })?;
            println!(
                "Explicit partitioned scripted/draw preflight: {} scripted selections; {} effect bindings; {} trigger bindings; prepared usage {:?}.",
                scripted_selections.len(),
                inputs.mapping.len(),
                inputs.trigger_mapping.len(),
                runner.scripted_effect_usage()
            );
        } else {
            runner
                .prepare_integer_draws(draws)
                .map_err(|e| draw_error(&e))?;
        } // Only touched caller-selected draw country scopes, never the whole
        // world. Bound the extra snapshot used to describe changes across
        // this in-memory scenario (not causal attribution to any one draw).
        let (mut baseline_count, mut baseline_bytes) = (0usize, 0usize);
        for group in &draw_groups {
            let PulseScope::Country(tag) = &group.witness.scope else {
                return Err("unexposed draw scope".into());
            };
            if draw_baselines.contains_key(tag) {
                continue;
            }
            let facts = runner
                .world()
                .countries
                .get(tag)
                .ok_or("invalid draw baseline country")?;
            baseline_count = baseline_count.saturating_add(facts.variables.len());
            for name in facts.variables.keys() {
                baseline_bytes = baseline_bytes.saturating_add(name.len());
            }
            if baseline_count > 65536 || baseline_bytes > 16 * 1024 * 1024 {
                return Err("draw-scope reporting baseline exceeds bounded size".into());
            }
            draw_baselines.insert(tag.clone(), facts.variables.clone());
        }
        println!(
            "Explicit local-only integer draw preflight: {} occurrences, {} witnesses; no inferred RNG.",
            draw_groups.len(),
            draw_groups
                .iter()
                .map(|g| g.witness.draws.len())
                .sum::<usize>()
        );
    }
    const DETAIL_LIMIT: u64 = 128;
    let mut details = 0u64;
    let (mut draw_occurrences, mut draw_witnesses, mut draw_details) = (0u64, 0u64, 0u64);
    let mut stats = vec![PulsePlanStats::default(); rows.len()];
    let (mut pulse_count, mut event_count, mut effects) = (0u64, 0u64, 0u64);
    let mut root_count = 0u64;
    loop {
        let (receipts, complete, failure) = match runner.advance_budgeted(128) {
            Ok(batch) => (batch.receipts, batch.complete, None),
            Err(RecurringScenarioRunError::Halted { failure, receipts }) => {
                (receipts, false, Some(failure))
            }
            Err(e) => return Err(format!("explicit recurring scenario stopped: {e:?}")),
        };
        for receipt in receipts {
            match receipt {
                RecurringScenarioReceipt::Pulse { selection, receipt } => {
                    let row = rows
                        .get(selection)
                        .ok_or("invalid pulse receipt selection")?;
                    let declaration = receipt.occurrence.declaration;
                    let source = &pulses
                        .declarations()
                        .get(declaration)
                        .ok_or("invalid pulse declaration")?
                        .source;
                    stats[selection].add(
                        1,
                        receipt.applied as u64,
                        receipt.selected_branches as u64,
                    )?;
                    pulse_count += 1;
                    effects = effects
                        .checked_add(receipt.applied as u64)
                        .ok_or("effect count overflow")?;
                    if details < DETAIL_LIMIT {
                        println!(
                            "Recurring line {} pulse declaration {declaration} hour {}: primitive effects: {}; selected branches: {}; source {} [{}:{}]",
                            row.line,
                            receipt.occurrence.due.0,
                            receipt.applied,
                            receipt.selected_branches,
                            source.path.display(),
                            source.wrapper,
                            source.member
                        );
                        details += 1;
                    }
                    if let Some(draws) =
                        runner.committed_integer_draws(selection, receipt.occurrence.due)
                    {
                        draw_occurrences += 1;
                        draw_witnesses = draw_witnesses
                            .checked_add(draws.len() as u64)
                            .ok_or("draw count overflow")?;
                        for draw in draws.iter().take((DETAIL_LIMIT - draw_details) as usize) {
                            println!(
                                "Committed draw selection {selection} hour {} block {} entry {}: {} bounds {}..{} supplied={}",
                                receipt.occurrence.due.0,
                                draw.block,
                                draw.entry,
                                draw.variable,
                                draw.min,
                                draw.max,
                                draw.value
                            );
                            draw_details += 1;
                        }
                    }
                }
                RecurringScenarioReceipt::Event { selection, receipt } => {
                    let row = rows
                        .get(selection)
                        .ok_or("invalid event receipt selection")?;
                    stats[selection].add(
                        1,
                        receipt.applied as u64,
                        receipt.selected_branches as u64,
                    )?;
                    event_count += 1;
                    effects = effects
                        .checked_add(receipt.applied as u64)
                        .ok_or("effect count overflow")?;
                    if details < DETAIL_LIMIT {
                        println!(
                            "Recurring line {} event call {} {} hour {} option {:?}: primitive effects: {}; selected branches: {}; call source {:?}; event source {:?}",
                            row.line,
                            receipt.call_index,
                            receipt.event_id,
                            receipt.due.0,
                            receipt.option,
                            receipt.applied,
                            receipt.selected_branches,
                            receipt.call_source,
                            receipt.event_source
                        );
                        details += 1;
                    }
                }
                RecurringScenarioReceipt::RootBoundLiteral {
                    selection,
                    receipts,
                } => {
                    let row = rows
                        .get(selection)
                        .ok_or("invalid root literal receipt ordinal")?;
                    let RecurringScenarioSelection::RootBoundLiteral { at, actions, .. } =
                        &row.selection
                    else {
                        return Err("invalid root literal selection".into());
                    };
                    if receipts.len() != actions.len() {
                        return Err("invalid root literal receipt block count".into());
                    }
                    root_count += 1;
                    let mut applied = 0u64;
                    let mut branches = 0u64;
                    for receipt in receipts {
                        applied = applied
                            .checked_add(receipt.applied as u64)
                            .ok_or("effect count overflow")?;
                        branches = branches
                            .checked_add(receipt.selected_branches as u64)
                            .ok_or("branch count overflow")?;
                    }
                    effects = effects
                        .checked_add(applied)
                        .ok_or("effect count overflow")?;
                    stats[selection].add(1, applied, branches)?;
                    if details < DETAIL_LIMIT {
                        println!(
                            "Recurring line {} root literal hour {} current {:?} root {:?}: caller-confirmed text; primitive effects: {applied}; selected branches: {branches}",
                            row.line, at.0, actions[0].current, actions[0].root
                        );
                        details += 1;
                    }
                }
                RecurringScenarioReceipt::ExplicitHook { .. } => {
                    return Err("unexpected unexposed explicit-hook receipt".into());
                }
            }
        }
        if complete || failure.is_some() {
            for (index, (row, stat)) in rows.iter().zip(&stats).enumerate() {
                match &row.selection {
                    RecurringScenarioSelection::Pulse(p) => {
                        let source = &pulses.declarations()[p.declaration].source;
                        println!(
                            "Aggregate plan line {} selection {index} pulse declaration {} TAG {}: committed occurrences: {}; primitive effects: {}; selected branches: {}; source {} [{}:{}]",
                            row.line,
                            p.declaration,
                            row.tag,
                            stat.pulses,
                            stat.effects,
                            stat.branches,
                            source.path.display(),
                            source.wrapper,
                            source.member
                        );
                    }
                    RecurringScenarioSelection::Event { request, .. } => {
                        let call = &events.event_calls[request.call_index];
                        let file = events
                            .files
                            .get(call.source.file)
                            .ok_or("invalid event source file index")?;
                        println!(
                            "Aggregate plan line {} selection {index} event call {} TAG {}: committed occurrences: {}; primitive effects: {}; selected branches: {}; call source {} {:?}",
                            row.line,
                            request.call_index,
                            row.tag,
                            stat.pulses,
                            stat.effects,
                            stat.branches,
                            file.path.display(),
                            call.source.entry_path
                        );
                    }
                    RecurringScenarioSelection::RootBoundLiteral { at, actions, .. } => {
                        println!(
                            "Aggregate plan line {} selection {index} root literal hour {} current {:?} root {:?}: committed occurrences: {}; primitive effects: {}; selected branches: {}",
                            row.line,
                            at.0,
                            actions[0].current,
                            actions[0].root,
                            stat.pulses,
                            stat.effects,
                            stat.branches
                        );
                    }
                    RecurringScenarioSelection::ExplicitHook { .. } => {
                        return Err("unexpected unexposed explicit-hook selection".into());
                    }
                }
            }
            let completed = runner.completed_occurrences();
            println!(
                "Detailed receipts: shown {details}; omitted {}",
                completed.saturating_sub(details)
            );
            if has_root_bound {
                println!(
                    "Committed recurring occurrences: {completed}; pulses: {pulse_count}; events: {event_count}; root literal rows: {root_count}; primitive effects: {effects}; hour: {}; pending pulse series: {}; pending events: {}; pending root literal rows: {}",
                    runner.now().0,
                    runner.pending_pulse_series(),
                    runner.pending_events(),
                    runner.pending_root_bound_rows()
                );
            } else {
                println!(
                    "Committed recurring occurrences: {completed}; pulses: {pulse_count}; events: {event_count}; primitive effects: {effects}; hour: {}; pending pulse series: {}; pending events: {}",
                    runner.now().0,
                    runner.pending_pulse_series(),
                    runner.pending_events()
                );
            }
            if draw_mode {
                println!(
                    "Draw receipts: committed occurrences {draw_occurrences}; witnesses {draw_witnesses}; pending occurrences {}; detailed shown {draw_details}; omitted {}",
                    runner.pending_integer_draw_occurrences(),
                    draw_witnesses.saturating_sub(draw_details)
                );
                let (mut changed, mut shown) = (0usize, 0usize);
                for (tag, before) in &draw_baselines {
                    let after = &runner
                        .world()
                        .countries
                        .get(tag)
                        .ok_or("invalid final draw scope")?
                        .variables;
                    let names: std::collections::BTreeSet<_> =
                        before.keys().chain(after.keys()).collect();
                    for name in names {
                        let (old, new) = (before.get(name), after.get(name));
                        if old != new {
                            changed += 1;
                            if shown < 128 {
                                println!(
                                    "Draw-scope variable {tag} {name}: before={old:?}; after={new:?}"
                                );
                                shown += 1;
                            }
                        }
                    }
                }
                println!(
                    "Draw-scope local variable changes across committed scenario (may include other rows, not solely draw effects): {changed}; shown {shown}; omitted {}",
                    changed.saturating_sub(shown)
                );
            }
            for (report, before) in variable_reports.iter().zip(&variable_before) {
                let after = runner
                    .world()
                    .countries
                    .get(&report.tag)
                    .and_then(|f| report.field.read(f));
                match &report.field {
                    CountryReportField::Variable(name) => println!(
                        "Reported country variable {} {name}: before={before:?}; after={after:?}",
                        report.tag
                    ),
                    CountryReportField::Fuel => println!(
                        "Reported country fuel {}: before={before:?}; after={after:?}",
                        report.tag
                    ),
                    CountryReportField::FuelRatio => println!(
                        "Reported country fuel ratio {}: before={before:?}; after={after:?}",
                        report.tag
                    ),
                }
            }
            if !observations.is_empty() {
                print_event_observation_outcomes(runner.world(), &observations);
            }
            if let Some(failure) = failure {
                let row = rows
                    .get(failure.selection)
                    .ok_or("invalid failed selection")?;
                return Err(format!(
                    "explicit recurring scenario stopped at plan line {}: {failure:?}; failed occurrence rolled back, prior occurrences retained in memory, no replay",
                    row.line
                ));
            }
            println!(
                "Explicit caller schedule and modeled projection only. No original game tick equivalence, automatic dispatch or inferred recurrence."
            );
            return Ok(());
        }
    }
}
fn run_scenario_cli(root: &std::path::Path, flags: &[std::ffi::OsString]) -> Result<(), String> {
    use hoi4_data_engine::{
        events::Catalog,
        on_actions::{
            GovernanceBuildError, GovernanceReceipt, GovernanceRunError, GovernanceScenarioRunner,
            GovernanceStep, PulseScope, ScenarioStep,
        },
        production::Catalog as ProductionCatalog,
        runtime::RuntimeWorld,
        tech_rules::TechnologyCatalog,
        triggers::Scope,
    };
    let (epoch, calendar) = parse_pulse_calendar(&flags[2], &flags[3])?;
    let PulsePlanInput {
        scenario_rows: rows,
        observations,
        literal_routing,
        scripted_bindings,
        scripted_trigger_bindings,
        ..
    } = read_pulse_plan(
        std::path::Path::new(&flags[1]),
        &calendar,
        PlanMode::Scenario,
    )?;
    // A pulse-only scenario need not contain an events directory, and event-only
    // scenarios need not contain a pulse directory. No unused source indexing.
    let has_pulses = rows.iter().any(|r| {
        matches!(
            &r.step,
            GovernanceStep::Scenario(ScenarioStep::Pulse { .. })
        )
    });
    let has_events = rows.iter().any(|r| {
        matches!(
            &r.step,
            GovernanceStep::Scenario(ScenarioStep::Event { .. })
        )
    });
    let has_focuses = rows
        .iter()
        .any(|r| matches!(&r.step, GovernanceStep::Focus { .. }));
    let has_research = rows
        .iter()
        .any(|r| matches!(&r.step, GovernanceStep::Research { .. }));
    let has_root_literal = rows
        .iter()
        .any(|r| matches!(&r.step, GovernanceStep::RootBoundLiteral { .. }));
    let has_governance = has_focuses || has_research || has_root_literal;
    let pulses = if has_pulses {
        load_pulse_catalog(root)?
    } else {
        Default::default()
    };
    let events = if has_events || has_focuses {
        Catalog::load(root)?
    } else {
        Catalog::default()
    };
    let technology = if has_research {
        TechnologyCatalog::from_catalog(&ProductionCatalog::load(root)?)
    } else {
        TechnologyCatalog::default()
    };
    if !has_pulses
        && (literal_routing
            || !scripted_bindings.is_empty()
            || !scripted_trigger_bindings.is_empty())
    {
        return Err("pulse-only routing/scripted bindings require a pulse row".into());
    }
    let mut world = RuntimeWorld::load(root, epoch)?;
    apply_pulse_observations(&mut world, &observations, "plan")?;
    for row in &rows {
        if let GovernanceStep::RootBoundLiteral { actions, .. } = &row.step {
            let valid = |scope: &PulseScope| match scope {
                PulseScope::Country(tag) => world.countries.get(tag).is_some_and(|f| {
                    f.triggers.scope == Scope::Country
                        && f.triggers.country.tag.as_deref() == Some(tag)
                }),
                PulseScope::State(id) => world.states.get(id).is_some_and(|f| {
                    f.triggers.scope == Scope::State && f.triggers.state.id == Some(*id)
                }),
            };
            for action in actions {
                if !valid(&action.current) {
                    return Err(format!(
                        "plan line {}: unknown or unverified current scope {:?}",
                        row.line, action.current
                    ));
                }
                if !valid(&action.root) {
                    return Err(format!(
                        "plan line {}: unknown or unverified root scope {:?}",
                        row.line, action.root
                    ));
                }
            }
            continue;
        }
        if !world.countries.get(&row.tag).is_some_and(|f| {
            f.triggers.scope == Scope::Country
                && f.triggers.country.tag.as_deref() == Some(&row.tag)
        }) {
            return Err(format!(
                "plan line {}: unknown or unverified country {}",
                row.line, row.tag
            ));
        }
    }
    let mut runner = GovernanceScenarioRunner::new(
        world,
        &pulses,
        &events,
        &technology,
        rows.iter().map(|r| r.step.clone()).collect(),
        Some(calendar),
    )
    .map_err(|e| {
        let index = match &e {
            GovernanceBuildError::Backwards { index, .. }
            | GovernanceBuildError::FocusUnconfirmed { index, .. }
            | GovernanceBuildError::ResearchUnconfirmed { index, .. }
            | GovernanceBuildError::RootBoundUnconfirmed { index, .. }
            | GovernanceBuildError::RootBoundBounds { index, .. }
            | GovernanceBuildError::RootBoundScopeSyntax { index, .. }
            | GovernanceBuildError::RootBoundParse { index, .. } => Some(*index),
            GovernanceBuildError::Scenario { index, .. } => *index,
            _ => None,
        };
        match index.and_then(|i| rows.get(i)) {
            Some(r) => format!("plan line {}: invalid explicit scenario row: {e:?}", r.line),
            None => format!("invalid explicit scenario: {e:?}"),
        }
    })?;
    println!(
        "Explicit caller scenario: {} ordered steps; {} observations; equal-hour file order. No automatic dispatch, random draws or option choices.",
        rows.len(),
        observations.len()
    );
    if literal_routing {
        runner = runner.with_literal_scope_blocks();
        println!("Explicit literal routing applies to pulse rows only.");
    }
    if let Some(inputs) =
        load_plan_scripted_inputs(root, &scripted_bindings, &scripted_trigger_bindings)?
    {
        if let Some(triggers) = &inputs.triggers {
            runner
                .prepare_scripted_effects_and_triggers(
                    &inputs.scripted,
                    &inputs.mapping,
                    triggers,
                    &inputs.trigger_mapping,
                    Default::default(),
                )
                .map_err(|e| {
                    format!("scripted-effect/trigger preflight failed before execution: {e:?}")
                })?;
        } else {
            runner
                .prepare_scripted_effects(&inputs.scripted, &inputs.mapping, Default::default())
                .map_err(|e| format!("scripted-effect preflight failed before execution: {e:?}"))?;
        }
        println!(
            "Explicit caller pulse-only scripted-effect bindings: {}; scripted-trigger bindings: {}; bounded preflight complete.",
            inputs.mapping.len(),
            inputs.trigger_mapping.len()
        );
    }
    let (mut pulse_count, mut event_count, mut focus_count, mut research_count, mut effects) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut root_literal_count = 0usize;
    loop {
        let (receipts, complete, failure) = match runner.advance_budgeted(128) {
            Ok(batch) => (batch.receipts, batch.complete, None),
            Err(GovernanceRunError::Halted { failure, receipts }) => {
                (receipts, false, Some(failure))
            }
            Err(e) => return Err(format!("explicit scenario stopped: {e:?}")),
        };
        for receipt in receipts {
            #[allow(unreachable_patterns)]
            match receipt {
                GovernanceReceipt::Pulse { index, receipt } => {
                    let row = rows.get(index).ok_or("invalid pulse receipt index")?;
                    let declaration = receipt.occurrence.declaration;
                    let source = &pulses
                        .declarations()
                        .get(declaration)
                        .ok_or("invalid pulse receipt declaration")?
                        .source;
                    pulse_count += 1;
                    effects = effects
                        .checked_add(receipt.applied)
                        .ok_or("effect count overflow")?;
                    println!(
                        "Scenario line {} pulse declaration {declaration} hour {}: primitive effects: {}; selected branches: {}; source {} [{}:{}]",
                        row.line,
                        receipt.occurrence.due.0,
                        receipt.applied,
                        receipt.selected_branches,
                        source.path.display(),
                        source.wrapper,
                        source.member
                    );
                }
                GovernanceReceipt::Event { index, receipt } => {
                    let row = rows.get(index).ok_or("invalid event receipt index")?;
                    event_count += 1;
                    effects = effects
                        .checked_add(receipt.applied)
                        .ok_or("effect count overflow")?;
                    println!(
                        "Scenario line {} event call {} {} hour {} option {:?}: primitive effects: {}; selected branches: {}; call source {:?}; event source {:?}",
                        row.line,
                        receipt.call_index,
                        receipt.event_id,
                        receipt.due.0,
                        receipt.option,
                        receipt.applied,
                        receipt.selected_branches,
                        receipt.call_source,
                        receipt.event_source
                    );
                }
                GovernanceReceipt::Focus { index, receipt } => {
                    let row = rows.get(index).ok_or("invalid focus receipt index")?;
                    focus_count += 1;
                    effects = effects
                        .checked_add(receipt.applied)
                        .ok_or("effect count overflow")?;
                    println!(
                        "Scenario line {} focus {} {} hour {}: primitive effects: {}; selected branches: {}; completed=true; checks {:?}; source {:?}",
                        row.line,
                        receipt.id,
                        row.tag,
                        row.step.at().0,
                        receipt.applied,
                        receipt.selected_branches,
                        receipt.checks,
                        receipt.source
                    );
                }
                GovernanceReceipt::Research { index, receipt } => {
                    let row = rows.get(index).ok_or("invalid research receipt index")?;
                    research_count += 1;
                    println!(
                        "Scenario line {} research {} {} hour {}: previous_researched={}; researched={}; prerequisites={:?}; allow={:?}; allow_branch={:?}; source {}",
                        row.line,
                        receipt.technology,
                        receipt.country,
                        row.step.at().0,
                        receipt.previous_researched,
                        receipt.researched,
                        receipt.prerequisites,
                        receipt.allow,
                        receipt.allow_branch,
                        receipt.source
                    );
                }
                GovernanceReceipt::RootBoundLiteral { index, receipts } => {
                    let row = rows
                        .get(index)
                        .ok_or("invalid root literal receipt index")?;
                    let GovernanceStep::RootBoundLiteral { actions, .. } = &row.step else {
                        return Err("invalid root literal receipt row".into());
                    };
                    if receipts.len() != actions.len() {
                        return Err("invalid root literal receipt block count".into());
                    }
                    root_literal_count += 1;
                    for (action, receipt) in actions.iter().zip(receipts) {
                        effects = effects
                            .checked_add(receipt.applied)
                            .ok_or("effect count overflow")?;
                        println!(
                            "Scenario line {} root literal hour {} current {:?} root {:?}: caller-confirmed text; primitive effects: {}; selected branches: {}",
                            row.line,
                            row.step.at().0,
                            action.current,
                            action.root,
                            receipt.applied,
                            receipt.selected_branches
                        );
                    }
                }
                _ => return Err("unexpected unexposed governance receipt".into()),
            }
        }
        if complete || failure.is_some() {
            if has_root_literal {
                println!(
                    "Committed scenario steps: {}; pulses: {pulse_count}; events: {event_count}; focuses: {focus_count}; research: {research_count}; root literal rows: {root_literal_count}; primitive effects: {effects}; hour: {}",
                    runner.completed_steps(),
                    runner.now().0
                );
            } else if has_governance {
                println!(
                    "Committed scenario steps: {}; pulses: {pulse_count}; events: {event_count}; focuses: {focus_count}; research: {research_count}; primitive effects: {effects}; hour: {}",
                    runner.completed_steps(),
                    runner.now().0
                );
            } else {
                println!(
                    "Committed scenario steps: {}; pulses: {pulse_count}; events: {event_count}; primitive effects: {effects}; hour: {}",
                    runner.completed_steps(),
                    runner.now().0
                );
            }
            if !observations.is_empty() {
                print_event_observation_outcomes(runner.world(), &observations);
            }
            if let Some(failure) = failure {
                let line = rows.get(failure.index).ok_or("invalid failed row")?.line;
                return Err(format!(
                    "explicit scenario stopped at plan line {line}: {failure:?}; failed row rolled back, prior rows retained in memory, no replay"
                ));
            }
            if has_focuses || has_research {
                println!(
                    "Focus/research completions are caller-confirmed projections, not simulated costs, tree choice, elapsed research or auto completion. Research changes only explicit technology membership."
                );
            }
            println!(
                "Explicit caller schedule and modeled projection only. No original game tick equivalence or automatic hook/event dispatch."
            );
            return Ok(());
        }
    }
}
fn read_explicit_draws(
    path: &std::path::Path,
) -> Result<Vec<hoi4_data_engine::effects::ExplicitIntegerVariableDraw>, String> {
    use hoi4_data_engine::effects::ExplicitIntegerVariableDraw;
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(PULSE_PLAN_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > PULSE_PLAN_MAX_BYTES {
        return Err("draw file exceeds 1 MiB byte limit".into());
    }
    let source =
        std::str::from_utf8(&bytes).map_err(|e| format!("invalid UTF-8 draw file: {e}"))?;
    let mut draws = Vec::new();
    let mut seen = std::collections::BTreeMap::new();
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fail = |message: &str| format!("draw line {line_number}: {message}");
        if draws.len() >= 64 {
            return Err(fail("draw witness count exceeds 64"));
        }
        let fields: Vec<_> = line.split_whitespace().collect();
        let ["draw", block, entry, variable, min, max, value] = fields.as_slice() else {
            return Err(fail("expected draw BLOCK ENTRY VARIABLE MIN MAX VALUE"));
        };
        let ordinal = |token: &str| -> Result<usize, String> {
            if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
                return Err(fail("expected unsigned decimal block/entry index"));
            }
            token
                .parse()
                .map_err(|_| fail("overflowing block/entry index"))
        };
        let integer = |token: &str| -> Result<i64, String> {
            let digits = token
                .strip_prefix('-')
                .or_else(|| token.strip_prefix('+'))
                .unwrap_or(token);
            if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(fail("expected bounded signed integer (up to six digits)"));
            }
            token
                .parse::<i64>()
                .map_err(|_| fail("invalid bounded signed integer"))
        };
        let block = ordinal(block)?;
        let entry = ordinal(entry)?;
        if !pulse_observation_symbol(variable) || variable.len() > 128 {
            return Err(fail("invalid literal draw variable"));
        }
        if let Some(previous) = seen.insert((block, entry), line_number) {
            return Err(fail(&format!(
                "duplicate coordinate (previous draw line {previous})"
            )));
        }
        draws.push(ExplicitIntegerVariableDraw {
            block,
            entry,
            variable: (*variable).to_owned(),
            min: integer(min)?,
            max: integer(max)?,
            value: integer(value)?,
        });
    }
    Ok(draws)
}
fn run_pulse_preview_draw_cli(
    root: &std::path::Path,
    flags: &[std::ffi::OsString],
) -> Result<(), String> {
    use hoi4_data_engine::{on_actions::PulseScope, runtime::RuntimeWorld};
    let declaration: usize = event_number(&flags[1], "declaration index")?;
    let tag = flags[2].to_str().ok_or("invalid country tag")?;
    if !pulse_plan_tag(tag) {
        return Err("expected a three-character uppercase country tag".into());
    }
    let epoch = event_epoch(&flags[3])?;
    let draws = read_explicit_draws(std::path::Path::new(&flags[4]))?;
    let observations = if flags.len() == 7 {
        read_country_observations(std::path::Path::new(&flags[6]), tag, false)?.0
    } else {
        Vec::new()
    };
    if let Some(row) = observations.iter().find(|r| {
        matches!(
            &r.value,
            PulseObservation::GlobalFlag { .. }
                | PulseObservation::StateDynamicModifier { .. }
                | PulseObservation::StateFullyControlledBy { .. }
        )
    }) {
        return Err(format!(
            "observation line {}: local-only draw preview does not accept global_flag",
            row.line
        ));
    }
    let catalog = load_pulse_catalog(root)?;
    let source = catalog
        .declarations()
        .get(declaration)
        .ok_or("unknown pulse declaration index")?;
    let mut world = RuntimeWorld::load(root, epoch)?;
    apply_pulse_observations(&mut world, &observations, "observation")?;
    let facts = world
        .countries
        .get(tag)
        .ok_or_else(|| format!("unknown country {tag}"))?;
    let scope = PulseScope::Country(tag.to_owned());
    let preview = catalog
        .preview_with_explicit_integer_draws(declaration, &scope, facts, &draws)
        .map_err(|e| {
            format!(
                "declaration {declaration} source {} [{}:{}]: {e:?}",
                source.source.path.display(),
                source.source.wrapper,
                source.source.member
            )
        })?;
    println!(
        "Explicit pulse declaration {declaration} {:?} scope {tag}; source {} [{}:{}]; history epoch {}.{}.{}. No runtime date/clock inferred.",
        source.hook,
        source.source.path.display(),
        source.source.wrapper,
        source.source.member,
        epoch.0,
        epoch.1,
        epoch.2
    );
    println!(
        "Explicit caller observations: {}; draw witnesses: {}.",
        observations.len(),
        preview.draws.len()
    );
    for draw in &preview.draws {
        let member = source
            .effect_members
            .get(draw.block)
            .ok_or("invalid preview draw receipt block")?;
        println!(
            "Draw block {} entry {} (source effect member {}): {} bounds {}..{} supplied={}",
            draw.block, draw.entry, member, draw.variable, draw.min, draw.max, draw.value
        );
    }
    let mut names = std::collections::BTreeSet::new();
    for draw in &preview.draws {
        names.insert(draw.variable.as_str());
    }
    for row in &observations {
        if let PulseObservation::CountryVariable { name, .. } = &row.value {
            names.insert(name.as_str());
        }
    }
    // Include changed local variables as named source results, not unrelated
    // initialized facts. A caller cannot be forced to re-supply an already
    // known history variable in order to inspect its projected change.
    for (name, value) in &preview.projected.variables {
        if facts.variables.get(name) != Some(value) {
            names.insert(name.as_str());
        }
    }
    for name in facts.variables.keys() {
        if !preview.projected.variables.contains_key(name) {
            names.insert(name.as_str());
        }
    }
    const LIMIT: usize = 128;
    println!(
        "Named or changed projected variables: {}; shown: {}; omitted: {}",
        names.len(),
        names.len().min(LIMIT),
        names.len().saturating_sub(LIMIT)
    );
    for name in names.into_iter().take(LIMIT) {
        println!(
            "Projected variable {name}: before={:?}; after={:?}",
            facts.variables.get(name),
            preview.projected.variables.get(name)
        );
    }
    println!(
        "Previewed primitive effects: {}; selected branches: {}; verified caller draws: {}.",
        preview.applied,
        preview.selected_branches,
        preview.draws.len()
    );
    println!(
        "Read-only local projection. No RNG, original game dispatch, time progression or world mutation."
    );
    Ok(())
}
fn run_ai_observe_cli(root: &std::path::Path, flags: &[std::ffi::OsString]) -> Result<(), String> {
    use hoi4_data_engine::{
        ai_index::{AiGateFacts, AiIndex, AiKind},
        ai_runtime::{AiCallerSettings, query_selected_ai},
        events::Catalog,
        runtime::RuntimeWorld,
    };
    use std::io::Read;
    let (kind, directory) = match flags[1].to_str() {
        Some("plan") => (AiKind::Plan, "common/ai_strategy_plans"),
        Some("strategy") => (AiKind::Strategy, "common/ai_strategy"),
        Some("focus") => (AiKind::Focus, "common/ai_focuses"),
        _ => return Err("expected AI kind plan, strategy or focus".into()),
    };
    let filename = flags[2].to_str().ok_or("invalid AI source filename")?;
    let path = std::path::Path::new(filename);
    if filename.is_empty()
        || filename.len() > 255
        || filename.trim() != filename
        || filename.contains("..")
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' '))
        || path.components().count() != 1
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        || path.file_stem().is_none_or(|s| s.is_empty())
    {
        return Err("expected an exact .txt basename in the selected AI directory".into());
    }
    let id = flags[3].to_str().ok_or("invalid AI definition ID")?;
    if id.len() > 128 || !pulse_observation_symbol(id) {
        return Err("invalid literal AI definition ID".into());
    }
    let tag = flags[4].to_str().ok_or("invalid country tag")?;
    if !pulse_plan_tag(tag) {
        return Err("expected a three-character uppercase country tag".into());
    }
    let epoch = event_epoch(&flags[5])?;
    let (observations, settings) = if flags.len() == 8 {
        read_country_observations(std::path::Path::new(&flags[7]), tag, true)?
    } else {
        (Vec::new(), AiCallerSettings::default())
    };
    let source = PathBuf::from(directory).join(filename);
    // Match exactly the requested basename (including case on Windows),
    // without recursive traversal or consulting alternative files.
    let dir = root.join(directory);
    let mut exact = None;
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name() == std::ffi::OsStr::new(filename)
            && entry.file_type().map_err(|e| e.to_string())?.is_file()
        {
            exact = Some(entry.path());
            break;
        }
    }
    let exact = exact.ok_or_else(|| format!("missing exact AI source {}", source.display()))?;
    let mut bytes = Vec::new();
    const MAX: u64 = 16 * 1024 * 1024;
    std::fs::File::open(&exact)
        .map_err(|e| e.to_string())?
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX {
        return Err("AI source exceeds 16 MiB limit".into());
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|e| format!("AI source is not exact UTF-8: {e}"))?;
    let mut index = AiIndex::default();
    index
        .add_text(kind, &source, text)
        .map_err(|e| format!("AI source index failed: {e}"))?;
    let mut world = RuntimeWorld::load(root, epoch)?;
    apply_pulse_observations(&mut world, &observations, "observation")?;
    let facts = AiGateFacts::from_world_country(&world, tag, &settings)
        .map_err(|e| format!("AI fact query failed: {e:?}"))?;
    let initial = query_selected_ai(&index, kind, id, &source, &facts, None)
        .map_err(|e| format!("AI declaration query failed: {e:?}"))?;
    // No focus catalog read when the selected definition has no literal focus rows.
    let focus_catalog = if initial.focuses.iter().any(|row| row.id.is_some()) {
        Some(Catalog::load(root)?)
    } else {
        None
    };
    let report = if let Some(catalog) = &focus_catalog {
        query_selected_ai(&index, kind, id, &source, &facts, Some(catalog))
            .map_err(|e| format!("AI declaration query failed: {e:?}"))?
    } else {
        initial
    };
    println!(
        "Selected AI {:?} {} in {} [root {}]; country {tag}; history epoch {}.{}.{}.",
        kind,
        id,
        report.definition.source.display(),
        report.definition.root_index,
        epoch.0,
        epoch.1,
        epoch.2
    );
    println!(
        "Explicit caller observations: {}; historical_focus={:?}; game_rule count={}; original_tag={:?}. No launcher settings or original identity inferred.",
        observations.len(),
        settings.historical_focus,
        settings.game_rules.len(),
        facts.original_tag
    );
    println!(
        "Declared gates: allowed={:?}; enable={:?}; abort={:?}; enable_reverse={:?}; candidate={:?}",
        report.gates.allowed,
        report.gates.enable,
        report.gates.abort,
        report.gates.enable_reverse,
        report.candidate
    );
    const FOCUS_LIMIT: usize = 64;
    println!(
        "Written focus list: {:?}; rows: {}; shown: {}; omitted: {}",
        report.focus_list,
        report.focuses.len(),
        report.focuses.len().min(FOCUS_LIMIT),
        report.focuses.len().saturating_sub(FOCUS_LIMIT)
    );
    for row in report.focuses.iter().take(FOCUS_LIMIT) {
        let label = row
            .id
            .map(|id| {
                if id.len() > 128 {
                    format!("{}... ({} bytes)", &id[..128], id.len())
                } else {
                    id.to_owned()
                }
            })
            .unwrap_or_else(|| "<opaque>".into());
        println!(
            "Written member {} item {:?}: focus {label} completion={:?}; checks={:?}",
            row.member_index, row.item_index, row.completion, row.checks
        );
    }
    println!(
        "Read-only represented written checks. No AI activation, selection, ranking, completion or dispatch; runtime variables/global observations not evaluated by this AI query."
    );
    Ok(())
}
fn event_number<T: std::str::FromStr>(arg: &std::ffi::OsStr, label: &str) -> Result<T, String> {
    let value = arg.to_str().ok_or_else(|| format!("invalid {label}"))?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "invalid {label}; expected nonnegative whole number"
        ));
    }
    value
        .parse()
        .map_err(|_| format!("invalid or overflowing {label}"))
}
fn event_epoch(arg: &std::ffi::OsStr) -> Result<hoi4_data_engine::history::Date, String> {
    use hoi4_data_engine::{
        history::Date,
        scheduler::{CivilCalendar, DateLabel, LeapPolicy},
    };
    let text = arg.to_str().ok_or("invalid history epoch")?;
    let parts: Vec<_> = text.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("history epoch must be YYYY.M.D".into());
    }
    let year = parts[0]
        .parse::<u32>()
        .map_err(|_| "invalid history epoch year")?;
    let month = parts[1]
        .parse::<u8>()
        .map_err(|_| "invalid history epoch month")?;
    let day = parts[2]
        .parse::<u8>()
        .map_err(|_| "invalid history epoch day")?;
    // Validate the explicit civil label only, not an engine/calendar policy.
    CivilCalendar::new(DateLabel::new(year, month, day), LeapPolicy::Gregorian)
        .map_err(|e| format!("invalid history epoch: {e:?}"))?;
    Ok(Date(year, u32::from(month), u32::from(day)))
}
fn event_source(
    catalog: &hoi4_data_engine::events::Catalog,
    source: &hoi4_data_engine::events::SourceRef,
) -> Result<String, String> {
    let file = catalog
        .files
        .get(source.file)
        .ok_or("indexed event source file missing")?;
    Ok(format!(
        "{} AST {:?}",
        file.path.display(),
        source.entry_path
    ))
}
fn print_event_call(
    catalog: &hoi4_data_engine::events::Catalog,
    index: usize,
) -> Result<(), String> {
    let call = catalog.event_calls.get(index).ok_or("MissingCall")?;
    println!(
        "Event call {index}: kind={:?}; target={:?}; source={}; base_hours={:?}; random_hours_exclusive={:?}; random_days_hours_exclusive={:?}; timing uncertainties={}",
        call.kind,
        call.target,
        event_source(catalog, &call.source)?,
        call.delay.base_hours,
        call.delay.random_hours_exclusive,
        call.delay.random_days_hours_exclusive,
        call.delay.uncertainties.len()
    );
    Ok(())
}
fn print_event_report(phase: &str, report: &hoi4_data_engine::effects::ExecutionReport<'_>) {
    println!(
        "{phase}: primitive effects applied: {}; selected branches: {}",
        report.applied, report.selected_branches
    );
    if let Some(halt) = &report.halt {
        println!(
            "{phase} halted: {:?} at AST {:?}; pending entries {}; enclosing continuation blocks {}. Supported prefix retained in memory; not rolled back, replayed or persisted.",
            halt.reason,
            halt.path,
            halt.pending.len(),
            halt.continuations.len()
        );
    }
}
fn run_event_cli(root: &std::path::Path, flags: &[std::ffi::OsString]) -> Result<(), String> {
    use hoi4_data_engine::{
        event_runtime::{EventRuntime, EventScope, Step},
        events::Catalog,
        focus_rules::FocusProgress,
        runtime::RuntimeWorld,
        scheduler::GameHour,
        triggers::{Scope, Truth},
    };
    let list = flags[0] == "--event-list";
    let inspect = flags[0] == "--event-inspect";
    let index_or_offset: usize =
        event_number(&flags[1], if list { "offset" } else { "call index" })?;
    let limit = if list {
        let n: usize = event_number(&flags[2], "list limit")?;
        if !(1..=256).contains(&n) {
            return Err("event list limit must be 1..256".into());
        }
        n
    } else {
        0
    };
    let catalog = Catalog::load(root)?;
    println!(
        "Indexed event calls: {}; parsed files: {}; diagnostics: {}",
        catalog.event_calls.len(),
        catalog.files.len(),
        catalog.diagnostics.len()
    );
    if list {
        if index_or_offset > catalog.event_calls.len() {
            return Err("event list offset exceeds call count".into());
        }
        let end = index_or_offset
            .saturating_add(limit)
            .min(catalog.event_calls.len());
        for index in index_or_offset..end {
            print_event_call(&catalog, index)?;
        }
        println!(
            "Listed calls {index_or_offset}..{end} (exclusive); no implicit lookup or invocation."
        );
        return Ok(());
    }
    let index = index_or_offset;
    let tag = flags[2].to_str().ok_or("invalid country tag")?;
    if !pulse_plan_tag(tag) {
        return Err("expected a three-character uppercase country tag".into());
    }
    let epoch = event_epoch(&flags[3])?;
    let (start, through, option, observation_path) = if inspect {
        (GameHour(0), GameHour(0), None, None)
    } else {
        let start = GameHour(event_number(&flags[4], "start hour")?);
        let through = GameHour(event_number(&flags[5], "through hour")?);
        if through < start {
            return Err("through hour precedes start hour".into());
        }
        let option = flags
            .get(7)
            .filter(|v| *v != "--observations")
            .map(|v| event_number(v, "zero-based option ordinal"))
            .transpose()?;
        let observation_path = if flags.get(7).is_some_and(|v| v == "--observations") {
            flags.get(8)
        } else if flags.get(8).is_some_and(|v| v == "--observations") {
            flags.get(9)
        } else {
            None
        };
        (
            start,
            through,
            option,
            observation_path.map(std::path::Path::new),
        )
    };
    let mut world = RuntimeWorld::load(root, epoch)?;
    let facts = world
        .countries
        .get(tag)
        .ok_or_else(|| format!("unknown country {tag}"))?;
    if facts.triggers.scope != Scope::Country || facts.triggers.country.tag.as_deref() != Some(tag)
    {
        return Err(format!("unverified country scope {tag}"));
    }
    println!(
        "Explicit country scope {tag}; initialized history epoch {}.{}.{}; queue hours do not infer runtime dates or simulation ticks.",
        epoch.0, epoch.1, epoch.2
    );
    let scope = EventScope::Country(tag.to_owned());
    let mut runtime = EventRuntime::new(&catalog);
    print_event_call(&catalog, index)?;
    let info = runtime
        .inspect_call(index, &scope)
        .map_err(|e| format!("call inspection rejected: {e:?}"))?;
    let defs = catalog.events.get(&info.event_id).ok_or("MissingEvent")?;
    let [definition] = defs.as_slice() else {
        return Err("AmbiguousEvent".into());
    };
    println!(
        "Verified call index {} event {}: definition={}; delay_hours={}; options={}",
        info.call_index,
        info.event_id,
        event_source(&catalog, &definition.source)?,
        info.delay_hours,
        info.option_count
    );
    if inspect {
        println!(
            "Read-only call inspection; does not establish caller reachability or event eligibility."
        );
        return Ok(());
    }
    let observations = if let Some(path) = observation_path {
        let observations = read_event_observations(path, tag)?;
        apply_pulse_observations(&mut world, &observations, "observation")?;
        println!(
            "Explicit caller observations: {}; supplied input facts only, missing observations remain unknown. No campaign or historical accuracy inferred.",
            observations.len()
        );
        observations
    } else {
        Vec::new()
    };
    println!(
        "Caller explicitly confirmed this indexed invocation was reached; scheduling only that call, no automatic dispatch or option selection."
    );
    let invocation = runtime
        .enqueue_verified(start, index, scope, Truth::True)
        .map_err(|e| format!("event scheduling rejected: {e:?}"))?;
    println!(
        "Explicit schedule: start_hour={}; due_hour={}; through_hour={}; sequence={}",
        start.0, invocation.due.0, through.0, invocation.sequence
    );
    let progress = FocusProgress::default();
    let step = runtime
        .run_due(through, &mut world, &progress)
        .map_err(|e| format!("event projection rejected: {e:?}"))?;
    match step {
        None => {
            println!(
                "Event not due; no effects applied. In-memory pending invocation is not persisted."
            );
            if option.is_some() {
                return Err("option ordinal not applicable before event is due".into());
            }
        }
        Some(Step::Blocked { issue, .. }) => {
            println!("Event gate blocked; no effects applied.");
            return Err(format!("event gate blocked: {issue:?}"));
        }
        Some(Step::Halted { phase, report, .. }) => {
            print_event_report(&format!("{phase:?}"), &report);
            return Err("event halted; supported prefix retained only in memory".into());
        }
        Some(Step::Complete { phase, report, .. }) => {
            print_event_report(&format!("{phase:?}"), &report);
            println!(
                "Event completed without a pending option; total primitive effects: {}",
                report.applied
            );
            if option.is_some() {
                return Err("option ordinal not applicable to completed event".into());
            }
        }
        Some(Step::AwaitingOption {
            option_count,
            immediate,
            ..
        }) => {
            print_event_report("Immediate", &immediate);
            println!(
                "Awaiting explicit option; {} available ordinals. No option effects applied yet.",
                option_count
            );
            let Some(ordinal) = option else {
                println!(
                    "No option ordinal supplied; event remains incomplete, pending choice not persisted."
                );
                print_event_observation_outcomes(&world, &observations);
                return Ok(());
            };
            let gate=runtime.check_option_with_progress(ordinal,&world,&progress).map_err(|e|format!("explicit option {ordinal} rejected: {e:?}; immediate prefix retained only in memory"))?;
            if gate != Truth::True {
                return Err(format!(
                    "explicit option {ordinal} blocked: OptionGate({gate:?}); immediate prefix retained only in memory, no option effects"
                ));
            }
            println!("Explicit option {ordinal} has observed true gate.");
            match runtime
                .choose_option_with_progress(ordinal, &mut world, &progress)
                .map_err(|e| format!("explicit option {ordinal} rejected: {e:?}"))?
            {
                Step::Complete { phase, report, .. } => {
                    print_event_report(&format!("{phase:?}"), &report);
                    let total = immediate
                        .applied
                        .checked_add(report.applied)
                        .ok_or("event effect count overflow")?;
                    println!(
                        "Event completed with explicit option {ordinal}; total primitive effects: {total}"
                    );
                }
                Step::Halted { phase, report, .. } => {
                    print_event_report(&format!("{phase:?}"), &report);
                    return Err(format!(
                        "explicit option {ordinal} halted; immediate and supported option prefix retained only in memory"
                    ));
                }
                _ => {
                    return Err("unexpected event option phase; no further action attempted".into());
                }
            }
        }
    }
    print_event_observation_outcomes(&world, &observations);
    println!(
        "In-memory event projection only; no original game files changed, no automatic game ticks or campaign equivalence."
    );
    Ok(())
}

fn event_run_flags_valid(flags: &[std::ffi::OsString]) -> bool {
    if flags.len() < 7 || flags[6] != "confirmed" {
        return false;
    }
    match &flags[7..] {
        [] => true,
        [option] => option != "--observations",
        [flag, _] => flag == "--observations",
        [option, flag, _] => option != "--observations" && flag == "--observations",
        _ => false,
    }
}
fn read_event_observations(
    path: &std::path::Path,
    selected_tag: &str,
) -> Result<Vec<PulseObservationRow>, String> {
    read_country_observations(path, selected_tag, false).map(|(rows, _)| rows)
}
fn read_country_observations(
    path: &std::path::Path,
    selected_tag: &str,
    ai: bool,
) -> Result<
    (
        Vec<PulseObservationRow>,
        hoi4_data_engine::ai_runtime::AiCallerSettings,
    ),
    String,
> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(PULSE_PLAN_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > PULSE_PLAN_MAX_BYTES {
        return Err(if ai {
            "AI observations exceed 1 MiB byte limit"
        } else {
            "event observations exceed 1 MiB byte limit"
        }
        .into());
    }
    let source =
        std::str::from_utf8(&bytes).map_err(|e| format!("invalid UTF-8 observations: {e}"))?;
    let mut observations = Vec::<PulseObservationRow>::new();
    let mut seen = std::collections::BTreeMap::<(u8, String, String), usize>::new();
    let mut dlc_count = 0usize;
    let mut directive_count = 0usize;
    let mut settings = hoi4_data_engine::ai_runtime::AiCallerSettings::default();
    for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fail = |message: &str| format!("observation line {line_number}: {message}");
        if directive_count >= PULSE_PLAN_MAX_OBSERVATIONS {
            return Err(fail("observation count exceeds 4096"));
        }
        directive_count += 1;
        let fields: Vec<_> = line.split_whitespace().collect();
        if ai {
            match fields.first().copied() {
                Some("historical_focus") => {
                    let value = match fields.as_slice() {
                        ["historical_focus", "yes"] => true,
                        ["historical_focus", "no"] => false,
                        _ => return Err(fail("expected historical_focus yes or no")),
                    };
                    if let Some(old) = settings.historical_focus {
                        return Err(fail(if old == value {
                            "duplicate historical_focus"
                        } else {
                            "conflicting historical_focus"
                        }));
                    }
                    settings.historical_focus = Some(value);
                    continue;
                }
                Some("game_rule") => {
                    let ["game_rule", name, option] = fields.as_slice() else {
                        return Err(fail("expected game_rule RULE OPTION"));
                    };
                    let valid = |s: &str| {
                        !s.is_empty()
                            && s.len() <= 128
                            && s.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    };
                    if !valid(name) || !valid(option) {
                        return Err(fail("expected literal game-rule name and option"));
                    }
                    if let Some(old) = settings.game_rules.get(*name) {
                        return Err(fail(if old.as_str() == *option {
                            "duplicate game_rule"
                        } else {
                            "conflicting game_rule"
                        }));
                    }
                    if settings.game_rules.len() >= 128 {
                        return Err(fail("game_rule observation count exceeds 128"));
                    }
                    settings
                        .game_rules
                        .insert((*name).to_owned(), (*option).to_owned());
                    continue;
                }
                _ => (),
            }
        }
        let value=parse_pulse_observation(line, &fields).ok_or_else(||fail("only global_flag, country_flag, country_surrender, country_variable, country_idea, country_political_power, country_completed_focus, country_original_tag, country_technology, country_dynamic_modifier, country_has_war_with, country_capitulated, country_manpower, country_fuel_ratio, country_fuel or dlc directives are allowed"))?.map_err(|e|fail(&e))?;
        if matches!(
            &value,
            PulseObservation::StateDynamicModifier { .. }
                | PulseObservation::StateFullyControlledBy { .. }
        ) {
            return Err(fail(
                "state-only observation is not supported in a selected-country local observation file",
            ));
        }
        match &value {
            PulseObservation::CountryFlag { tag, .. }
            | PulseObservation::CountryVariable { tag, .. }
            | PulseObservation::CountrySurrender { tag, .. }
            | PulseObservation::CountryIdea { tag, .. }
            | PulseObservation::CountryPoliticalPower { tag, .. }
            | PulseObservation::CountryCompletedFocus { tag, .. }
            | PulseObservation::CountryOriginalTag { tag, .. }
            | PulseObservation::CountryTechnology { tag, .. }
            | PulseObservation::CountryDynamicModifier { tag, .. }
            | PulseObservation::CountryHasWarWith { tag, .. }
            | PulseObservation::CountryCapitulated { tag, .. }
            | PulseObservation::CountryManpower { tag, .. }
            | PulseObservation::CountryFuelRatio { tag, .. }
            | PulseObservation::CountryFuel { tag, .. }
                if tag != selected_tag =>
            {
                return Err(fail(&format!(
                    "country observation must target selected country {selected_tag}"
                )));
            }
            _ => {}
        }
        let key = value.key();
        if let Some(&previous) = seen.get(&key) {
            let previous = &observations[previous];
            let kind = if previous.value == value {
                "duplicate"
            } else {
                "conflicting"
            };
            return Err(fail(&format!(
                "{kind} observation (previous observation line {})",
                previous.line
            )));
        }
        if matches!(&value, PulseObservation::Dlc { .. }) {
            if dlc_count >= 64 {
                return Err(fail("DLC observation count exceeds 64"));
            }
            dlc_count += 1;
        }
        seen.insert(key, observations.len());
        observations.push(PulseObservationRow {
            line: line_number,
            value,
        });
    }
    if directive_count == 0 {
        return Err(if ai {
            "AI observations file contains no observations"
        } else {
            "event observations file contains no observations"
        }
        .into());
    }
    Ok((observations, settings))
}
fn print_event_observation_outcomes(
    world: &hoi4_data_engine::runtime::RuntimeWorld,
    observations: &[PulseObservationRow],
) {
    // Report only the input facts explicitly named in this file, not unrelated
    // initialized country history. Outcomes describe the current in-memory facts.
    for row in observations {
        match &row.value {
            PulseObservation::GlobalFlag { name, value } => println!(
                "Caller observation global_flag {name}: supplied={value}; resulting={:?}",
                world.global_flags.get(name)
            ),
            PulseObservation::CountryFlag { tag, name, value } => println!(
                "Caller observation country_flag {tag} {name}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.flags.get(name))
            ),
            PulseObservation::CountryIdea { tag, name, value } => println!(
                "Caller observation country_idea {tag} {name}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.ideas.get(name))
            ),
            PulseObservation::CountryHasWarWith { tag, other, value } => println!(
                "Caller observation country_has_war_with {tag} {other}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.wars_with.get(other))
            ),
            PulseObservation::CountryCapitulated { tag, value } => println!(
                "Caller observation country_capitulated {tag}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.capitulated)
            ),
            PulseObservation::CountryFuelRatio { tag, scaled } => println!(
                "Caller observation country_fuel_ratio {tag}: supplied={}; resulting={:?}",
                *scaled as f64 / 1000.0,
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.fuel_ratio)
            ),
            PulseObservation::CountryFuel { tag, scaled } => println!(
                "Caller observation country_fuel {tag}: supplied={}; resulting={:?}",
                *scaled as f64 / 1000.0,
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.fuel)
            ),
            PulseObservation::CountryManpower { tag, value } => println!(
                "Caller observation country_manpower {tag}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.manpower)
            ),
            PulseObservation::CountryDynamicModifier { tag, name, value } => println!(
                "Caller observation country_dynamic_modifier {tag} {name}: supplied={value}; resulting={:?}",
                world.countries.get(tag).and_then(|f| f
                    .triggers
                    .country
                    .dynamic_modifiers
                    .get(name))
            ),
            PulseObservation::StateDynamicModifier { id, name, value } => println!(
                "Caller observation state_dynamic_modifier {id} {name}: supplied={value}; resulting={:?}",
                world
                    .states
                    .get(id)
                    .and_then(|f| f.triggers.state.dynamic_modifiers.get(name))
            ),
            PulseObservation::StateFullyControlledBy { id, tag, value } => println!(
                "Caller observation state_fully_controlled_by {id} {tag}: supplied={value}; resulting={:?}",
                world
                    .states
                    .get(id)
                    .and_then(|f| f.triggers.state.fully_controlled_by.get(tag))
            ),
            PulseObservation::CountryTechnology { tag, name, value } => println!(
                "Caller observation country_technology {tag} {name}: supplied={value}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.technologies.get(name))
            ),
            PulseObservation::CountryCompletedFocus { tag, name, value } => println!(
                "Caller observation country_completed_focus {tag} {name}: supplied={value}; resulting={:?}",
                world.countries.get(tag).and_then(|f| f
                    .triggers
                    .country
                    .completed_focuses
                    .get(name))
            ),
            PulseObservation::CountryOriginalTag { tag, original_tag } => println!(
                "Caller observation country_original_tag {tag}: supplied={original_tag}; resulting={:?}",
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.original_tag.as_deref())
            ),
            PulseObservation::Dlc { name, value } => {
                let mut count = 0usize;
                let uniform = world
                    .countries
                    .values()
                    .chain(world.states.values())
                    .all(|f| {
                        count += 1;
                        f.triggers.dlc.get(name) == Some(value)
                    });
                println!(
                    "Caller observation dlc {name:?}: supplied={value}; uniform_in_loaded_scopes={uniform}; checked_scopes={count}"
                );
            }
            PulseObservation::CountryPoliticalPower { tag, scaled } => println!(
                "Caller observation country_political_power {tag}: supplied={}; resulting={:?}",
                *scaled as f64 / 1000.0,
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.country_political_power)
            ),
            PulseObservation::CountrySurrender { tag, scaled } => println!(
                "Caller observation country_surrender {tag}: supplied={}; resulting={:?}",
                *scaled as f64 / 1000.0,
                world
                    .countries
                    .get(tag)
                    .and_then(|f| f.triggers.country.surrender_progress)
            ),
            PulseObservation::CountryVariable { tag, name, scaled } => println!(
                "Caller observation country_variable {tag} {name}: supplied={}; resulting={:?}",
                *scaled as f64 / 1000.0,
                world.countries.get(tag).and_then(|f| f.variables.get(name))
            ),
        }
    }
}
