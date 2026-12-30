# HOI4 Rust Engine

Independent, AI-assisted Rust compatibility research for Hearts of Iron IV data. The goal is a faster, reproducible headless implementation of existing data-driven mechanics, not a fictional clone. **Work in progress: this is not a playable replacement for HOI4 or an official Paradox project.**

[Current verification and limitations](docs/PROJECT_STATUS.md) | [Examples](examples/) | [Issues and feedback](https://github.com/ruslanu439-spec/hoi4-rust-engine/issues)

## Quick start (no game installation needed)

Install stable Rust and Git, then run:

```powershell
git clone https://github.com/ruslanu439-spec/hoi4-rust-engine.git
cd hoi4-rust-engine
cargo test --release --locked
cargo run --release --locked --example timeline -- examples/bay.txt 12
cargo run --release --locked --example bench_reserved_unit_roster
```

The first build may download the pinned Cargo dependencies. Subsequent builds can use `--offline`. The timeline and benchmark are synthetic, local demonstrations; they do not contain game assets. A marked asset-free browser demonstration uses the same native Rust map session and can be launched with the following command; it uses only authored fictional test data, not an installed game:
```powershell
cargo run --release --locked --example interactive_map -- --demo 8766
```

Open http://127.0.0.1:8766/. Choose AAA, select province 1 and 3, plan a two-hour-per-edge route and advance four hours. The synthetic OOB declarations, focus, explicitly selected event and independent production scenario also use the native APIs. On the original-install map, event search returns bounded exact source candidates; explicit confirmation, selected recipient and exact due hour are required. The separate production panel uses a verified raw declared catalog cost and caller-supplied stock, budget and credit slices; it does not calculate real factory output or synchronize map time. Stop with Ctrl+C. This is a demonstration of the implementation, not HOI4 gameplay. The first public alpha tag predates the interactive map; use current main to try it.


## Try with your installed HOI4 data

Point this read-only prototype at your own legitimate installation:

```powershell
$env:HOI4_DIR = 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV'
$env:HOI4_INSTALL = $env:HOI4_DIR
$env:HOI4_ROOT = $env:HOI4_DIR
cargo run --release --locked -- $env:HOI4_DIR
cargo run --release --locked --example headless_arg_economy -- $env:HOI4_DIR
cargo run --release --locked --example interactive_map -- $env:HOI4_DIR 8765
cargo test --release --locked --no-fail-fast -- --include-ignored
```

Implemented subsets include map and history loading, streaming text/ZIP save observations, selected script and event projections, caller-confirmed calendar scheduling, observed production and construction budget arithmetic, and transactional stock reservation/static movement. Missing or unsupported facts deliberately halt or remain Unknown; actual gameplay ticks, combat, AI, complete save restoration and a full game UI are not implemented. **No measured claim about overall game speed or late-game FPS is made.**


### First interactive map prototype

Run the interactive_map example above and open http://127.0.0.1:8765/ in your browser. The local-only server reads the original map from your own installation at runtime, exposes 364 country tags, and lets you select provinces, inspect known explicit facts, plan a static route, and advance a manually controlled clock. The route marker represents a caller-provided travel duration, not a division or simulated battle. The selected-country OOB panel displays only verified static original declarations, with source identity; unresolved or conditional sources are not guessed. One explicitly selected declaration can bind a separate scenario marker, whose current position moves at caller-supplied route arrivals without changing the original declaration, ownership, or world facts. The raw template requirements panel reports declared manpower and equipment needs only, not actual strength or stock. The focus panel includes exact selected original focus inspection, known/unknown written gates, explicit related observations, and caller-confirmed completion with atomic rewards. This is not active-tree selection, focus timing, or automatic gameplay. The read-only economy panel displays confirmed independent observations and leaves missing facts unknown. The server requires loopback Host/Origin checks and bounded request fields. No original game assets are shipped or modified.

The unit data loader now offers bounded parallel workers (1 to 8, serial remains default). Five warm alternating rounds on 654 original files reproduced exact AST, declaration, provenance and ordered diagnostics: first 148.060 to 41.825 ms (3.540x) with six workers; independent repeat 340.567 to 106.453 ms (3.199x) while other checks were running. This measures loading, not game ticks.
## What the measurements mean

- Exact sparse unit reservation: approximately 273–307x faster than full-ledger cloning in a synthetic 50,000-unrelated-key test, with identical receipts and balances.
- Jomini state extraction: measured 2.727x parse-only acceleration with exact parity across 1,081 installed state files; unsupported shapes fall back to the native parser.
- Original unit requirement projection: tested 640 placements, first median 28.178 to 5.212 ms (5.407x), independent repeat 16.608 to 4.026 ms (4.125x), exact result and provenance parity.
- Original OOB placement projection: 89 resolved sources across 13,414 known province keys, reproduced 13.36 to 16.77x acceleration by avoiding repeated membership-set construction, exact index and provenance parity.
- Every checkpoint reports the verified test split and bounded capabilities in [project status](docs/PROJECT_STATUS.md).

These are specific subsystem benchmarks, not gameplay benchmarks. Please report reproducible issues with the command, expected result and actual result; do not attach proprietary game binaries, assets, raw decompiled scripts or private saves. This repository distributes original implementation code and synthetic examples only. It never writes to the original game installation or replaces `hoi4.exe`.

## Detailed examples and API notes

## Standalone timeline demo

Run `cargo run --offline --release --example timeline` for the embedded Northern Bay scenario, or pass `-- examples/bay.txt 12` to run the editable file through hour 12 inclusive. No game installation required.

Declare a country with `country BAY` or a region with `state 7`. Each subsequent action has an absolute hour, declared target and one line of effects. Equal hours preserve insertion order. Only explicit actions change facts. The scenario schedules both sides of a shipment separately. There is no automatic trade, production or combat model. A failed action rolls back its own changes and stops that timeline. Run `cargo test --offline --test timeline` for the regression suite.

To run all installation-dependent checks in PowerShell, set `$env:HOI4_DIR` to the installation folder, then run:

```powershell
$env:HOI4_INSTALL = $env:HOI4_DIR
$env:HOI4_ROOT = $env:HOI4_DIR
cargo test --release --offline --no-fail-fast -- --include-ignored
```

## Run explicit timeline on original 1936 data

```powershell
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --timeline examples/original_1936.txt 24
```

This mode loads the original country and state history before scheduling effects. Scenario lines refer to existing tags and state IDs; `country` and `state` declarations are rejected to prevent replacing original data. The included example runs two explicitly supplied actions and checks original country/state predicates. It reports deferred history and script-action counts, runs in memory only, and does not implement autonomous ticks, AI, original event firing, or save restoration.

## Periodic explicit actions

`every 24 24 8760 GER add_to_variable={counter=1}` schedules one action every 24 hours from hour 24 through the last occurrence at or before 8760. Initialize variables explicitly first. A recurring series holds only its next occurrence in the queue and reuses its parsed effects. Ties use queue insertion order (new recurrence occurrences follow already queued actions). Failed effects roll back and halt. `pending` counts queued entries, not total future occurrences; receipt collection uses memory proportional to executed actions.

Reproducible comparison of eager and periodic scheduling on the installed country roster:

```powershell
cargo run --release --offline --example timeline_bench -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' 365
```

## Explicit merge-only history layers (library API)

`RuntimeWorld::load_merge_only(base, &[mod_a, mod_b], date)` resolves direct `.txt` files in `common/country_tags`, `history/countries`, and `history/states`: later supplied roots replace identical relative file paths. It refuses ambiguous paths, file/directory collisions, traversal and symbolic-link/reparse escapes; different files declaring duplicate state IDs still error. The no-mod mode is regression-tested against the original initialized history. This is not launcher mod loading: descriptor `replace_path`, dependencies, DLC precedence and other directories remain unsupported. Do not use it as an equivalent loader for a total conversion requiring those rules.

## Streaming save structure scan

```powershell
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --save-scan 'C:\path\to\save.hoi4' 536870912
```

The last optional argument is a positive byte budget (default 512 MiB), including the signature. Scans HOI4txt streams without building a complete AST; counts entries, blocks, maximum depth and recorded metadata. Binary and ZIP are rejected, no campaign restore. The `--timeline` runner processes at most 4096 actions per receipt batch, including periodic actions; API `advance_budgeted` supports other positive budgets, preserving the clock/queue and exact tie order across batches.

## Explicit subtree replacement and atomic runtime actions

`RuntimeWorld::load_with_subtree_replacements(base, layers, date)` accepts caller-ordered `mod_overlay::SubtreeLayer` entries with root-relative directory masks. The masks discard earlier files in the selected subtrees before merging; later layers may add files back. The existing merge-only API remains available. No launcher order, DLC precedence, or original descriptor behavior is inferred.

`RuntimeWorld::execute_batch(&actions)` executes explicit ordered country/state effect blocks against draft copies of only the touched scopes. Missing targets or halted effects abandon the whole batch. This is a caller-controlled transaction, not original game tick behavior.

`EventQueue::checkpoint` (cloning) and `into_checkpoint` (consuming) retain explicitly queued events and the next insertion sequence; `from_checkpoint` validates unique sequence numbers and preserves FIFO ties. This is an in-memory structural API, not the original save format.

`economy::EconomyIndex` incrementally updates explicit state declarations over a fixed roster. It recomputes only affected owners and preserves reference aggregation order, diagnostics and unknowns. It does not calculate actual production, trade or output.

An explicit layered CLI run (only literal `replace_path` masks are read from each descriptor):

```powershell
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --timeline-layered examples/original_1936.txt 24 --layer 'C:\path\to\mod' 'C:\path\to\mod\descriptor.mod'
```

Supply additional `--layer <root> <descriptor>` triples in the exact desired order; both paths are caller-selected. The scenario must reference tags and state IDs in the selected history. The CLI rejects unsafe or unsupported mask declarations; it does not infer launcher settings, dependencies, DLC, or compatibility of arbitrary mods.

## Read supported observations from a saved file

```powershell
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --save-observe 'C:\path\to\text-or-zip-save.hoi4'
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --timeline-save 'C:\path\to\text-or-zip-save.hoi4' 'C:\path\to\explicit-scenario.txt' 24
```

These modes read only supported explicit observations into a partial `RuntimeWorld`; the latter runs caller-provided effects against known scopes in memory. ZIP32 Store and DEFLATE text containers are accepted by the save API; HOI4bin and unverified formats are rejected. Missing facts remain unknown; an unknown condition will stop the explicit scenario rather than infer a result. No save is rewritten or original campaign resumed.

Explicit timeline relation observations can be scheduled as one-shot actions, separately from ordinary effect execution:

```text
relation 1 FRA set_state_controller=28
relation 2 DEN transfer_state=99
```

The relationship projection recognizes validated literal forms only. Owner changes and controller changes are distinct; unknown facts remain unknown, unsafe/ambiguous scopes stop the timeline atomically, and secondary game effects are not simulated. The caller selects these observations and their hours; no autonomous war or conquest occurs.

## Explicit pulse runner (bounded first headless execution path)

```powershell
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-catalog
cargo run --release --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-run <declaration-index> <country-tag> <first-hour> <interval-hours> <last-hour>
```

Pick a declaration index from the read-only catalogue. The caller provides the country scope, start and interval; `0` interval is valid only for a one-shot (`first == last`). The executor uses batches of at most 4096 occurrences, advances monotonically, commits only fully supported local effect blocks, and stops atomically at a missing or unknown condition. It does not infer calendar/DLC/scope dispatch, auto-run all game hooks, or replicate original gameplay ticks. A `shape=true` declaration may still contain unsupported effects.

## Jomini parser acceleration

Jomini 0.39.0 is pinned and now enabled by default via `jomini-fast`. The guarded state-file extractor uses Jomini only on proved-compatible input shapes; it checks the selected values and falls back to the native parser for unsupported shapes. Exact state/map parity was verified on all 1,081 original files plus 5,000 deterministic mutations. Median parse-only acceleration of this extraction was 2.727x; other game files and simulation are not implicitly accelerated.

Use `cargo test --release --locked --offline --no-default-features -- --include-ignored` for the native-only comparison, or `cargo test --release --locked --offline -- --include-ignored` for the default Jomini build. An uncached dependency must be fetched before offline building. The separate `tools/jomini_verify` CLI compares original script-file structural projections without replacing the full script parser.

A selected pulse can also run against supported save observations using `--pulse-run-save <text-or-zip-save> <index> <tag> <first-hour> <interval-hours> <last-hour>`. The caller explicitly selects the installed scripts, date scheduling and scope; no version/mod compatibility or actual campaign resume is implied, and the save is never rewritten.

Calendar-selected headless pulse prototype:

```powershell
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-run-calendar 57 AST 1936.1.1 gregorian 24 24 72
$env:HOI4_DIR = 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV'
cargo test --release --locked --offline --test pulse_calendar -- --include-ignored --nocapture
```

The caller chooses `gregorian` or `noleap`; these are explicit civil calendars, not inferred original HOI4 behavior. Observed dates are injected only into a pulse draft and cleared before commit. Actual installed `on_daily_GER` is verified with deliberately supplied synthetic surrender/flag observations: zero/one/zero primitive effects across 0/24/48 hours; this proves limited execution of the actual local rule, not an actual campaign replay.

The read-only Economy::from_runtime bridge totals original declared resources and buildings under explicit current RuntimeWorld state owners, excluding absent/invalid ownership from known country totals with diagnostics. A validated sample GER-to-POL transfer of state 64 was verified against independently recomputed history declarations. It does not infer working factories, production or supply.

Multi-selection plans can include explicit caller observations before the ordered selections:

```powershell
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-plan-calendar examples/original_1936_pulses.txt 1936.1.1 gregorian
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-plan-calendar examples/ger_1941_observed_pulses.txt 1941.6.22 gregorian
```

Plan rows are `declaration_index TAG first_hour interval_hours last_hour`; zero interval is a one-shot. Optional caller observations before selections are `global_flag NAME yes|no`, `country_flag TAG NAME yes|no`, `country_surrender TAG DECIMAL` and `country_variable TAG NAME DECIMAL`. The latter example deliberately supplies synthetic surrender/flag observations to an actual installed GER rule, not an actual late-game campaign. Duplicate/conflicting observations and invalid fields are rejected. No user save is accessed by these original-history plan modes.

Optional `routing literal` may be the first non-comment line in a calendar pulse-plan file. It enables only validated top-level literal country-tag and positive state-ID scope blocks in explicitly selected pulse actions; all touched scopes and global writes commit atomically, or the occurrence rolls back. Dynamic/nested scope handlers and loops remain unsupported; the default remains scope-local. A selected original GER weekly wrapper reaches the unsupported `every_core_state` child and halts without mutation.

Explicit headless primitives also support multiple caller-specified production-credit lines and known starting numeric inventories, observed rail capacities with prevalidated timed dispatch and final-only delivery receipts, and multiple declared-unit route movements merged by arrival hour/caller order. These consume caller-supplied observations, not inferred real game rates, capacity, speed, occupancy, or combat. Selected scripted-effect expansion is a separate static bounded operation with explicit file/name bindings, preserved provenance and conservative rejection of parameters, ambiguous names, malformed ladders and cycles. There is no automatic source selection in the pulse runner; only explicit mappings are prepared.

Optional `scripted_effect NAME FILENAME.txt` lines before observations/selections explicitly bind a literal scripted-effect name to one exact file basename from the installed `common/scripted_effects` directory (quote an existing basename with spaces). No path traversal, ambiguous binding, late directive, automatic source choice, parameter substitution or opaque-scope expansion. Selected pulse blocks are expanded once before advancing, aggregate budgets are enforced, and failure reports preserve source provenance. Legacy plans with no mappings still use the original local/scoped path. Unknown predicates and unsupported effects remain halt conditions; this does not simulate original complete scripted-effect dispatch.

## Explicit event calls

```powershell
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --event-list 0 20
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --event-inspect 0 DEN 1936.1.1
cargo run --release --locked --offline -- '<installation>' --event-run <index> <tag> <epoch> <start-hour> <through-hour> confirmed [option-index] [--observations FILE]
```

Event CLI does not infer that an original event call is reached. The `confirmed` token explicitly asserts the caller's observation, scopes and delay must validate, unknown/false gates block execution, random delays without required observations are rejected, and no option is chosen automatically. Read-only original call 0 points to `denmark_political_events.2`, deterministic 24-hour delay with five options; this inspection is not original event execution.

Opt-in literal routing additionally handles exact country/state scope blocks reached inside a supported selected IF/ELSE ladder, using one atomic world draft. Unknown conditions or unsupported nested/dynamic scope/loop still halt without committing. Independently selected scripted trigger definitions may be projected using explicit same-scope AND grouping; no automatic dispatch or opaque scope evaluation.

The optional event observations file uses the four observation directives described above, restricted to the selected country except for shared global flags. For example, the installed stock event call 30 (DEN) has an explicit 48-hour delay. The following projects option 0 against a deliberately synthetic observed country flag; its receipt records one primitive effect and the flag changing from true to false.

```powershell
cargo run --release --locked --offline -- '<installation>' --event-run 30 DEN 1936.1.1 0 48 confirmed 0 --observations examples/den_event_observed.txt
```

An explicitly selected, bounded scripted-trigger catalogue can now prepare exact same-scope IF/ELSE_IF limits alongside scripted effects through the Rust pulse API. Both use a combined expansion budget and preserve provenance; ambiguous or malformed input and unknown conditions halt atomically. Opaque contexts such as OVERLORD remain unexpanded. The country/state predicate `has_dynamic_modifier` reads only an explicitly observed untargeted modifier membership; missing membership remains unknown, and mutations, targets, duration and magnitude are not inferred.

The typed equipment mapping API validates caller-selected concrete variant allocations against unique direct stock archetype definitions and exact declared requirements. It does not discover available equipment or select variants automatically. Observed manpower/equipment allocation can check an explicit budget and atomically reserve declared requirements using exact keys. Missing stock observations remain unknown rather than zero; no actual unit spawning or reinforcement is performed.

### Coordinated headless scenario primitives

Pulse plans can additionally contain `scripted_trigger NAME FILENAME.txt` before observations and selections. This identifies a direct basename in `common/scripted_triggers`; trigger-only and mixed effect/trigger plans use the same bounded preparation, exact source binding and aggregate limits. There is no automatic scripted identifier lookup or execution inside opaque scopes. Built-in predicates cannot be replaced by a selected script.

`ObservedEconomyBook` coordinates caller-supplied production and construction credits with separate budgets and a common monotone clock. Each slice prepares both sets of changes before committing either. The stock and construction counts, residual credit, budgets and clock remain unchanged if either calculation is rejected. Explicit manpower/equipment reservation is a separate operation; no original tick formulas or effective rates are assumed.

`ReservedUnitMovementRoster` verifies distinct selected declared unit origins, exact template needs/variant allocations and caller-provided static routes before reserving known observed budgets atomically. Only the resulting arithmetic reservation and explicit movement projection are modeled; original unit activation and simulation are not implied.

`PulseRunner::project_explicit_event` is an opt-in atomic projection at the caller's already-reached computed due hour. The caller nominates the exact call and explicit option. The event and option gates observe the staged scope/global facts, and both phases commit together or roll back. No event is automatically scheduled or dispatched. This is distinct from the existing queue-driven event API, which retains its documented prefix behavior.

`ExplicitHook` is a narrow read-only selector for an exact original file, wrapper and member index containing one ordinary effect block; it rejects ambiguous or stale source shapes. It does not dispatch nonperiodic hooks. An isolated original Nordic hook can be projected via the explicit scripted-trigger preparation API against deliberately supplied facts.

### Run the coordinated original-data example

```powershell
cargo run --release --locked --offline --example headless_arg -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV'
```

The executable reads one original ARG declaration and verifies the exact equipment mapping. It supplies synthetic initial counts, credit amounts, one effective cost and a 3-hour adjacent-route duration. In the verified run, hour 24 produced known counts of 400/500 for the two selected equipment variants and increased the observed infrastructure count from 1 to 2 in state 278. The exact reservation then consumed those 900 units and 9,000 observed manpower; the separate movement projection completed province 12364 to 1555 at hour 27 without changing the economy clock. This is a reproducible bounded workflow, not an autonomous original campaign or actual stock/production speed.

### Explicit rail stock transfer and original-rule projections

```powershell
cargo run --release --locked --offline --example headless_rail -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV'
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-plan-calendar examples/mtg_observed_pulse.txt 1936.1.1 gregorian
```

The first example uses the original declared route 6402 → 3380 → 362 and verifies current explicit endpoint state owners. All stock counts (10 and 3), edge capacities (10 each), reserved quantity (4), and travel times (3 and 2 hours) are synthetic caller inputs. Hour 100 reserves cargo and debits the source to 6; hour 103 intermediate arrival leaves destination at 3; hour 105 exact terminal settlement raises destination to 7 once. Unknown ownership or stock, insufficient capacity, incorrect book hour, overflow, or a mismatched reservation rejects the operation; no inferred actual supply, access, controller, trains, throughput, or automatic refund.

The second example explicitly binds three original scripted effects and two scripted triggers, supplies four synthetic negative country-idea observations and chooses stock pulse 9. The verified result commits one pulse, with no applied effects. CLI observation directives now also include `country_idea TAG NAME yes|no` and `country_political_power TAG DECIMAL`, using exact existing canonical observations and conflict checks; idea observation alone never proves a mutating idea definition safe.

The runtime executes bounded exact same-scope `hidden_effect` blocks; `effect_tooltip` block contents and exact literal `custom_effect_tooltip` are presentation-only and are never executed. The prepared expansion preserves visible and hidden AST provenance, leaves tooltips opaque, and rejects invalid shapes. A caller can select one exact event invocation in a provided direct on_actions source using `Catalog::select_on_action_call_text`; this verifies exact source/path, literal ID and documented delay without scanning other hooks, inferring caller scope or dispatching a single event automatically. Original Finnish event AAT_finland_national_defense.01 was projected from an explicitly selected original call and synthetic recipient observations: two real local effects, no modifier changes from presentation-only content.

### Finite scenarios and measured ledger optimization

The `ScenarioRunner` Rust API accepts a finite caller-ordered list of exact one-shot pulses and explicitly confirmed events. It validates source, scope, due hour and option before execution, preserves caller order for equal hours, and returns bounded ordered receipts. A failed row rolls back its own state and stops the scenario; earlier committed rows remain. A stock MTG no-op followed independently by the original Finnish event at hour 1 was verified with synthetic supplied facts (0 then 2 primitive effects, no causal link). The original INS event definition also projected one literal arithmetic update (12 to 8) against synthetic facts and a synthetic caller; actual oil transfer is not modeled.

Named local `add_to_variable`, `subtract_from_variable`, `multiply_variable`, and `divide_variable` accept strictly validated literal `var`/`value` fields with the existing checked arithmetic. Selected explicit scripted-trigger `no` negates the complete implicit conjunction, preserving nested predicate provenance and Unknown. CLI `dlc "NAME" yes|no` is a uniform bounded caller observation, not an installed entitlement or game setting, and `country_completed_focus TAG NAME yes|no` is an explicit canonical focus observation, not inferred progression.

```powershell
cargo run --release --locked --offline -- '<installation>' --pulse-plan-calendar examples/observed_dlc_focus_pulses.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example bench_rail_transfer
```

The first example explicitly selects three stock original pulse declarations, all completing with no effects under the supplied synthetic negatives. The second isolates exact rail inventory dispatch and terminal accounting using 20,002 synthetic stock keys and 20,002 capacity edges, 200 transfers, setup excluded. Before removing full-ledger and static-route copies, the median of three rounds was 2494.396 ms. After switching to checked touched-entry preparations and commits, the same benchmark's median was 0.410 ms (repeat medians 0.411 and 0.412 ms), with identical count/capacity/escrow invariants checked. This roughly 6,000x result is for this specifically adversarial synthetic workload, not ordinary game speed or a full campaign benchmark.

The composite observed economy can now dispatch/advance an exact rail shipment while retaining independently explicit production and construction clocks/budgets. Final delivery still requires the caller to advance the synchronized economy to the exact due hour; intermediate travel never credits the destination.

### Caller-confirmed governance and scenario CLI

```powershell
cargo run --release --locked --offline --example headless_governance -- '<installation>'
cargo run --release --locked --offline -- '<installation>' --scenario-calendar examples/original_ordered_scenario.txt 1936.1.1 gregorian
```

The governance example reads original data and projects deliberately synthetic caller observations: HUN_balanced_budget confirms normal completion only after explicitly checking the represented prerequisites/exclusive/available gates and produces its one supported reward (+120 political power, 50 to 170). A separate caller-confirmed construction2 research completion marks only that known-incomplete technology after explicit construction1 and written gates. A selected original IRQ grant records ENG access to IRQ, never the reverse or inferred access. Selected original German_historical has true written allowed/enable and Unknown abort; ENG_unit_production passes the represented written checks. The CHI plan's literal factor terms 1 and 2.0 support a caller-requested arithmetic product of 2; this is not a verified effective engine score or automatic plan selection.

The exact finite scenario CLI accepts header observations and explicit source bindings followed by ordered rows `pulse DECLARATION TAG HOUR` or `event CALL TAG SCHEDULED_HOUR DUE_HOUR confirmed OPTION` (explicit zero-based choice or `none` only for an optionless event). Equal-hour order is file order, the failed row rolls back and previous successful rows are retained in memory. Bindings/routing affect the selected pulses only; no random draw, unconfirmed option or automatic event dispatch. The example runs three independently selected stock pulses at hour 0 (zero effects), then the independently selected stock DEN call 30 at hour 48 (one effect), using explicitly synthetic observations. It records the country flag true to false. This is a bounded headless projection, not a playable or historical campaign.

### Timed governance, direct declarations, and explicit AI queries

```powershell
cargo run --release --locked --offline --example headless_governance_timed -- '<installation>'
cargo run --release --locked --offline -- '<installation>' --ai-observe strategy ENG.txt ENG_unit_production ENG 1936.1.1 --observations examples/eng_ai_observed.txt
```

The additive `GovernanceScenarioRunner` accepts exact caller-confirmed focus and research rows alongside the previous finite pulse/event steps, retains equal-hour file/caller order, and atomically stages only the affected country and shared global observations. It preserves prior successful rows and halts stickily on a failed row. The directly executed timed example deliberately supplies synthetic completion prerequisites and times: the original SPA_sin_paquito reward adds 60 PP (50 to 110) and one shared global flag; HUN_balanced_budget adds 120 PP (50 to 170); construction2 is marked researched after caller confirmation. A deliberately synthetic consumer pulse at hour 24 verifies the HUN focus, research, and shared flag together. No actual historical causal link, timer or research rate is inferred.

Direct researched-technology equipment declarations expose exact literal `enable_equipments` and typed equipment-source resolution only when the technology is explicitly observed as researched. Original infantry_weapons1 directly declares infantry_equipment_1; this is not automatically buildable availability, inherited equipment, or an original unlock simulation. Explicit literal diplomatic transitions update only canonical selected relations, with directional access/guarantee validation, reciprocal pact requirements and full rollback of invalid batches. AI preference extraction retains exact source-ordered documented literal strategy rows and focus factors, never merges duplicate declarations, and does not infer actual activation or select a plan.

### Exact caller draws, connected research and production, and governance CLI

```powershell
cargo run --release --locked --offline --example headless_ins_pulse -- '<installation>'
cargo run --release --locked --offline --example headless_research_production -- '<installation>'
cargo run --release --locked --offline -- '<installation>' --scenario-calendar examples/original_governance_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline -- '<installation>' --pulse-plan-calendar examples/mex_observed_pulse.txt 1936.1.1 gregorian
```

The installed original complete selected `on_monthly_INS` declaration is projected with an explicitly supplied integer draw 42, witnessed by effect block, entry, variable and exact documented bounds. It applies two primitives (seed 42 and a synthetic observed variable 0.25 to 0.26). Missing, extra, stale or out-of-range witnesses are rejected; normal execution still does not generate RNG. The example is an isolated projection, not original hook occurrence, gameplay speed or actual production modification.

The researched line example requires actual direct declared `infantry_equipment_1` from caller-confirmed `infantry_weapons1` and independently verified raw equipment source/archetype and direct cost 500 thousandths. Explicit synthetic credit 1250 yields two numeric completions and residual 250 after explicitly observing starting stock 0; _0 is not substituted or altered. This is not original game buildability or an inferred rate.

The finite scenario CLI also accepts `focus_complete ID TAG HOUR confirmed` and `research_complete ID TAG HOUR time_confirmed slot_confirmed tree_confirmed root_selected|root_unbound`, with strict explicit `country_technology TAG NAME yes|no` observations. The verified loaded-world HUN example executes one focus reward and one explicit research membership update at hour24. The exact MEX pulse 11 with explicitly selected `has_aat` and synthetic positive DLC observation completes one no-op. No original tree selection, timing, installed entitlements or automatic dispatch is inferred.

Literal scope transactions now support checked guarantee/access transitions and later selected guards see staged changes, while malformed/unsupported/contradictory batches roll back local, relation and global state. GovernanceScenarioRunner also accepts separately caller-confirmed literal diplomatic rows. Predicate `custom_override_tooltip` and `custom_trigger_tooltip` evaluate actual conjunction children with strictly checked literal presentation metadata; metadata is not executed and no tooltip is rendered or new scope inferred. Original League/Balkan predicate fixtures verify isolated positive, negative and Unknown results.

### Selected original daily hooks and lazy recurring scenarios

```powershell
cargo run --release --locked --offline --example headless_sov_pulse -- '<installation>'
cargo run --release --locked --offline -- '<installation>' --pulse-preview-draw 55 INS 1936.1.1 examples/ins_explicit_draws.txt --observations examples/ins_explicit_observations.txt
cargo run --release --locked --offline --example headless_recurring -- '<installation>'
```

The complete selected original daily SOV rule is prepared against seven explicitly selected original scripted triggers and a deliberately synthetic matching date/flag-age observation. The verified medium-paranoia input applies two primitives (bucket 10 to 60, medium days 2 to 3; high days unchanged). The verified age 15 boundary applies zero effects, missing age produces Unknown and a sticky rollback, and the independent random branch is not selected. Exact days-since flag observations require known true membership and matching explicit date; writes invalidate them without automatic aging or expiry.

The INS CLI explicitly supplies a witnessed integer draw and preserves the actual loaded local variable from the selected history epoch: initialized -0.1 to projected -0.09, seed 42, two effects. Conflicting replacement with 0.25 is rejected; the separate isolated Rust example with deliberately synthetic 0.25 still projects 0.26. Neither generates RNG or changes the actual world.

The recurring API merges caller-selected lazy pulse series and individually confirmed events by exact explicit occurrence hour and caller selection ordinal, with a checked finite occurrence limit and bounded advancement. The direct original GER example independently selects the original Finnish event at hour24 before the equal-hour GER pulse, yielding effects 0/2/1/0 at hours0/24/24/48. No actual historical causal link or recurrence rule is inferred.

Opted-in literal-scope guards now read verified literal country/positive state targets and staged/base observations, preserving three-valued AND/OR/NOT and rejecting missing/dynamic/invalid scopes without world copies or leaked dates. The observed factory-pool projection validates caller-assigned capacities against independently observed usable counts; explicit credit remains a separate input, with no inferred rate, efficiency or working factory count.


### Recurring calendar CLI

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/original_recurring_cli.txt 1941.6.22 gregorian
```

This explicit finite plan schedules three selected original GER pulses and one independently confirmed original DEN event. Rows are merged by due hour and full caller row order. The verified example commits four occurrences at hours 0/24/48/48, two primitive effects, no pending series or events, and changes the deliberately supplied GER flag from false to true and DEN flag from true to false. It does not infer a historical relationship, dispatch, or the real game calendar. The CLI reports at most 128 individual receipts plus all per-selection aggregates, and validates the bounded occurrence count before executing the plan.

The caller can explicitly witness integer draws for a particular recurring pulse occurrence (full row ordinal, due hour, source and scope). Each witness is consumed only after a successful local commit; a failed occurrence remains sticky and its witness pending. Ordinary unbound random effects remain unsupported. The isolated selected original INS pulse commits draw 42 and changes its loaded initial variable from -0.1 to -0.09, without generating RNG.

An explicitly bound ROOT now resolves exact scope blocks and predicates in the transactional Rust API. No ROOT identity is inferred, and it remains fixed through nested scopes. An isolated original subject-free block cleared a known DEN flag while the separately selected FRA current scope retained its flag. This is not an original hook dispatch. Exact effect `custom_override_tooltip` executes the same-scope body while preserving validated literal presentation metadata and source paths. An original INS wrapper projects three effects before an unsupported fourth; no partial state is committed by the enclosing transaction.

An observed factory allocation may now be applied in the same checked atomic slice as construction credits. With explicitly synthetic GER capacity (five observed factories, two usable) and credits 140,000/12,000,000, the original raw declared train and infrastructure costs yield two numeric train completions and infrastructure 1 to 3. No rates or original factory availability are inferred; invalid allocations or construction targets roll back the entire slice, budgets included.

### Explicit recurring draw witnesses and state-control example

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/ins_recurring_draw_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example headless_narvik_pulse -- '<installation>'
```

The recurring INS CLI validates the exact declaration, source file/member, occurrence hour, scope, draw position and integer bounds before executing anything. The verified example commits one pulse at hour 24 with draw 42, seed `None` to `42`, initialized variable -0.1 to -0.09, two primitives and no pending witness. The changed-variable report covers the whole committed scenario, not necessarily draw effects alone. No random generator is used.

The selected original German monthly Narvik rule reads a distinct explicit full-control observation for state 144, not inferred from owner/controller, and an independent modifier observation for state 666. In the verified synthetic sequence, four explicit caller times (0/744/1440/2184 hours) produce three successful counter updates (2 to 5); the fourth attempts an unsupported factory operation, halts with source path `[0,2,1]`, and preserves counter 5 and all earlier commits. Contradictory or missing full-control observations remain Unknown, and projected coarse owner/controller changes invalidate them. No real resource shipments, factory construction or monthly hook dispatch is simulated.

### Sparse reservation benchmark

```powershell
cargo run --release --locked --offline --example bench_reserved_unit_roster
```

Exact atomic reservation now touches only stock and manpower keys required by the caller-selected declarations instead of cloning whole ledgers. In the isolated synthetic benchmark with 50,000 unrelated stock keys and three selected declarations, all five alternating runs matched the previous clone-and-sequential reference receipts and entire final ledgers. The first five-round median was 20.322 ms vs 0.066 ms (about 307x); an independent post-test five-round repeat was 10.793 ms vs 0.040 ms (about 273x). Setup and parity comparisons are outside the timed sections. The reference reproduces the former validation/debit path and returns receipts rather than retaining the finished roster. This is not a game-tick or campaign performance measurement. In the original ARG declaration test, explicit factory and construction credits produce 500 of a verified direct infantry equipment variant and infrastructure 1 to 2, then exact 400/500 stock and 9,000 manpower are reserved for a static caller-selected route. No actual output rate or unit spawn is inferred.

### Calendar-labelled monthly series and template lookup cache

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/ins_monthly_draw_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/ger_narvik_monthly_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example bench_template_requirements -- '<installation>'
cargo run --release --locked --offline --example headless_arg_economy -- '<installation>'
```

A caller-labelled month series preserves the same day (1 through 28) and hour under the selected Gregorian or no-leap calendar. Each series retains only its next occurrence, not a materialized future schedule; exact date/membership/count and draw source checks remain mandatory. The directly verified INS example independently supplies three draw42 witnesses at hours 0/744/1440, applies six primitives, and evolves initialized -0.1 to -0.07. The directly verified GER Narvik example uses known initial counters without overwriting them and explicit synthetic full-control/modifier observations; three selected months increase shipments 0 to 3 while civs remain 0. A sixth occurrence in the test hits an unsupported operation and preserves the earlier five commits. These are caller-selected dates, not original dispatch rules.

The immutable template-requirement projector caches complete and unresolved subunit definition results by exact token for one borrowed dataset. On 101 explicit original 1936 OOB choices, 89 resolved sources, 640 projected placements and 11 distinct subunit tokens, 7,040 complete comparisons matched results, diagnostics, slots and source provenance. First five-round median 28.178 to 5.212 ms (5.407x); independent repeat 16.608 to 4.026 ms (4.125x). This measures projection including result materialization, excluding discovery/loading/comparison/destruction, not game speed. The original ARG executable integrates explicit synthetic factory credits, production, construction, shortage rollback, reservation and a static selected route. The selected original SWE weekly hook also completes with a synthetic manpower cap correction 120 to 100 and exact script bindings; selected SYR/LEB hooks remove a known cosmetic tag without changing country identity. No actual recruitment, cosmetic rendering, automatic game schedule or campaign parity is implied.

### Exact manpower observations, mixed selected projections and OOB placement speed

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/swe_sheltered_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example bench_oob_placement -- '<installation>'
```

The original SWE weekly CLI now directly verifies the complete selected prepared rule (five exact scripted-effect and one scripted-trigger mappings, 13 explicit synthetic observations); the supplied manpower counter changes 120 to 100 with one primitive while the cap remains 100. Conditional history that the loader defers is not inferred or overridden. Independently selected SWE and INS occurrences can also share one native recurring calendar with explicitly partitioned scripted and local integer-draw preparation: the original SWE correction and three original INS draw42 occurrences were verified together, initialized INS -0.1 to -0.07. Disjoint declaration modes are checked atomically; unsupported or missing witnesses still halt and no automatic RNG or scheduling is inferred. The finite governance CLI accepts `root_literal country:TAG|state:ID country:TAG|state:ID HOUR confirmed SCRIPT...` as one explicitly caller-written bounded block, with fixed ROOT binding and sticky rollback.

Exact signed literal `add_manpower` adjusts an independently known observed country count. Missing, fractional, dynamic, overflowing and underflowing values are rejected. The actual original indexed `china.11` selected option writes synthetic PP150 to 75 and manpower10000 to 5000; insufficient or unknown manpower rolls back both. The isolated selected original SEA_warlords.20 option adds 5000 (10000 to 15000) with an explicitly chosen recipient; the dynamic invoking decision is not emulated. A caller may explicitly import known canonical manpower into the economy book once, without refilling spent balances or automatically synchronizing later world changes. No real recruitment, population formula, campaign activation or original decision dispatch is inferred.

The map-backed OOB placement projection avoids reconstructing the known-province membership set per source while preserving the original iterator API. On installed original 1936 data: 101 explicit choices, 89 resolved sources, 13,414 province keys and 640 direct placements; all 979 whole-index and identity-pointer comparisons matched. First five-round median 18.089 to 1.354 ms (13.358x), independent repeat 12.407 to 0.740 ms (16.773x). Timed work includes membership setup and result materialization but excludes source discovery/loading/comparison/destruction. This is placement projection speed only, not gameplay.

### Combined prepared calendar, explicit ROOT, and borrowed lookup indexes

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/swe_ins_partitioned_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example bench_catalog_lookup -- '<installation>'
cargo run --release --locked --offline --example bench_template_layout -- '<installation>'
```

The directly verified combined CLI explicitly assigns SWE to prepared scripted selection 0 and INS to selection 1 with three exact independent draw witnesses. Four selected occurrences, seven primitive effects, SWE synthetic counter120 to100 and INS loaded -0.1 to -0.07, no pending witnesses. Same declaration across modes, mixed unsupported scope behavior, missing or stale draw and malformed preparation fail closed. Explicit typed ROOT rows can now interleave with lazy monthly/daily/weekly pulses and confirmed events by exact due hour and caller ordinal. The isolated stock DEN source test clears its known flag at a selected hour, later explicit consumers observe the result; a late failure rolls back only that row and leaves earlier commits. No original dispatch or inferred causal relationship.

Exact COUNTRY `set_fuel_ratio` writes a literal observed ratio in [0,1] and invalidates the independent absolute fuel observation (including an idempotent setter), without calculating capacity or amount. Selected original GER/JAP history setters 0.8/1.0 verify canonical scope and rollback; ordinary history execution is not inferred. A separately selected original Italy state454 category setter changes rural to town only; executing its enclosing unsupported capacity change rolls back the transaction. No actual infrastructure, fuel capacity, or event effects are inferred from these isolated selections.

- Borrowed catalog lookup index retains complete definition order, ambiguity, source proof and exact raw-cost results. Original data: 1,273 definitions, 364 exact equipment/building IDs, 420 raw cost fields per pass; 157,584 full comparisons matched. Five-round medians: build 0.382 ms, lookup 8.843 to 1.346 ms (6.570x), raw cost 12.733 to 2.282 ms (5.579x); independent repeat build 0.285 ms, lookup 8.213 to 0.768 ms (10.690x), raw cost 10.082 to 1.862 ms (5.415x). Index setup is reported separately from materialized query timings.
- The full physical-template layout cache borrows the immutable dataset and retains the exact caller placement source independently. 640 original placements, 118 cached physical layouts, 11 subunit tokens; 7,040 report/provenance comparisons match. Five-round median token-only 7.476 to 3.487 ms (2.144x), independent repeat 4.102 to 2.575 ms (1.593x). Cold setup and result materialization are included. Both benchmarks are isolated projections/queries, not gameplay.

### Exact selected nonperiodic hooks and producer-aware stock observations

```powershell
cargo run --release --locked --offline -- '<installation>' --recurring-scenario-calendar examples/fuel_ratio_cli.txt 1936.1.1 gregorian
cargo run --release --locked --offline --example headless_fin_equipment_event -- '<installation>'
cargo run --release --locked --offline --example bench_equipment_need_mapper -- '<installation>'
```

The caller may explicitly select a verified immutable nonperiodic on-action source in the native recurring API, with exact path, wrapper/member/name and confirmed current/ROOT identity. Separate bounded scripted hook preparation preserves source and limit provenance; unrelated pulses or events do not acquire a hook trigger or context. The selected original NOR `on_leave_faction` source and explicit `NORDIC_is_nordic` binding clear four supplied flags; an independent same-hour consumer sees the result, while faction membership stays unchanged. Missing original identity halts atomically. No actual faction leave or automatic hook dispatch is inferred.

The producer-aware stock projection records an independently verified caller-confirmed exact `(recipient, concrete type, producer)` bucket. Literal checked add/remove operations reject unknown buckets, omitted/dynamic producers, ambiguous types, custom variant names and malformed fields. The original selected FIN event `AAT_Sweden_flashpoints.15`, exact literal call delay 96h, credits synthetic FIN infantry_equipment_1/SWE count1000 to1500; FIN/FIN200, alternate type/SWE300 and SWE's own700 stay unchanged. Early calls and missing/overflowing buckets fail atomically. This does not debit producers or aggregate stock into the distinct economy book. Explicit fuel CLI observation/reporting likewise never infers capacity: two caller-written ROOT rows change synthetic GER/JAP ratios to .625/.75 and invalidate absolute amount observations; failed later rows preserve prior commits.

The immutable equipment need mapper caches exact verified source results (including unresolved results), without caching caller choices or quantity checks. On 640 original placements, 343 eligible complete single-infantry-need reports used an explicitly synthetic floor-half split between two exact concrete variants; 297 were excluded and all 3,773 comparisons matched complete results, quantities and source evidence. Five-round medians 68.273 to 1.806 ms (37.793x); independent repeat 31.814 to 0.877 ms (36.276x). Cold mapper/index setup and result materialization are included. This is mapping projection speed, not availability, actual production or gameplay.
