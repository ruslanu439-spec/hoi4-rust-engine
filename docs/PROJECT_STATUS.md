# Project status

Independent Rust compatibility research for data files from a locally installed, legitimate Hearts of Iron IV copy. This repository contains original Rust implementation, synthetic fixtures, and tests. It does not distribute original game binaries/assets, saved games, extracted/decompiled code, or local analysis artifacts.

At the verified 2026-12-29 checkpoint: 539 release tests passed, comprising 433 ordinary and 106 optional tests. The optional tests require local original installation files; point `HOI4_DIR`, `HOI4_INSTALL`, and `HOI4_ROOT` at your own installation.

Implemented bounded capabilities:
- State/map extraction, explicit history and country facts, strict diagnostic for the incomplete future-dated NOR block (safe 1936 prefix only).
- Selected text/ZIP save observations; no binary-save conversion or complete campaign restore.
- Explicit calendar, local event/effect/trigger execution, observed shared global flags, selected pulse plans and sticky rollback diagnostics.
- Declared economy and costs, observed-budget arithmetic, explicit static-route movement projection, and verified Jomini fast-path with native fallback.

Example on installed data:

```powershell
cargo run --release --locked --offline -- 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV' --pulse-plan-calendar examples/original_1936_pulses.txt 1936.1.1 gregorian
```

The plan selects eight explicitly scheduled pulse occurrences. Known guards yielded no effect on the initial facts. A separate test demonstrates a stock GER rule changing explicitly supplied synthetic observations. These are bounded projections, not original-engine parity or a full playable simulation. Actual production, supply, combat, AI, original hook dispatch and late-game performance remain unresolved.

Jomini 0.39.0 is enabled by default; `--no-default-features` retains the native loader. Jomini state extraction matched all 1,081 installed original state files with guarded fast path/fallback; performance results apply to parsing only, not the full game.

Further bounded kernels now include transactional shared global flag writes, declared OOB division placements linked to caller-directed static movement, exact production credit/remainder calculation, shared explicit rail-capacity allocations, and a strict selected-source scripted-effect catalogue. No game formula, actual unit spawning, dynamic supply, automatic dispatch or complete scripted execution is inferred. The explicit GER observation plan in `examples/ger_1941_observed_pulses.txt` performs one primitive effect across three chosen occurrences; it is a synthetic-input projection of a stock rule, not a historical campaign replay.
The next checkpoint integrates optional literal top-level country/state effect routing, bounded explicitly selected scripted-effect expansion with provenance (not automatic pulse dispatch), exact timed rail shipments with caller-owned capacities, a multi-line production credit book and a deterministic multi-unit movement schedule. All use caller-supplied facts, not original game rates or actual combat/AI simulation. Tested original tagged pulses with initial known facts and selected calendar: four no-op complete; unknown or unsupported others halt rather than inventing state.
Explicit scripted-effect plan bindings now prepare and cache bounded expansions before advancing; aggregate limits and source error ancestry retained, no automatic definition selection. An isolated stock ROM definition produced three primitive effects with deliberately supplied synthetic observations, not a full original campaign or hook.

Additional bounded primitives: explicit known literal scopes inside selected IF branches; selected-source scripted trigger catalogue; caller-confirmed event CLI, read-only original call inspection; exact caller-confirmed paid decision preview; construction book on observed credits and costs; exact raw template manpower/equipment needs from direct stock definitions. These preserve Unknown on missing observations and do not infer actual game activation, modifiers, reinforcement, generation, calendar or AI.

The latest checkpoint adds combined selected scripted-effect/trigger preparation with exact IF-ladder limits, provenance, cached bounded plan and atomic failure; explicit untargeted dynamic-modifier membership observations; a selected event CLI with bounded observation inputs; typed exact equipment-variant mapping and atomic declared-needs reservation. Original event call 30 (DEN), tested with a deliberately synthetic flag observation, applied one effect at hour 48. Original ARG declared 9,000 manpower and 900 infantry equipment; caller-selected 400/500 concrete variants were validated and reserved against synthetic explicitly observed budgets. These are isolated arithmetic and script projections, not actual stock, reinforcement, campaign or engine equivalence.

The coordinated headless checkpoint adds explicit scripted-trigger CLI bindings, atomic caller-confirmed events between selected pulses, strict single-effect hook source selection, canonical observed political-power comparisons and literal leader presence. The observed economy now synchronizes production and construction credit slices with separate budgets, and can reserve exact verified template needs before projecting caller-selected movement.

A reproducible executable example uses original ARG declarations, caller-supplied synthetic credits and directly verified map adjacency: see `cargo run --release --locked --offline --example headless_arg -- <installation>`. At hour 24 the example produced counts 400/500, moved the observed infrastructure count from 1 to 2, and reserved the 900 units plus 9,000 observed manpower. The caller-supplied three-hour route projected province 12364 to 1555 at hour 27, with economy clock unchanged. This is not an autonomous game tick or playable campaign, and it provides no evidence of original late-game speed.

The next verified checkpoint adds explicit exact rail stock dispatch/one-time terminal accounting, strict observed country ideas/political power in CLI, bounded hidden effects and nonexecuting presentation tooltips, and selection of one exact caller-observed on_actions event AST entry. Two original-file examples are reproducible: `examples/headless_rail.rs` uses synthetic stock, capacities and durations with actual declared route 6402 → 3380 → 362, and `examples/mtg_observed_pulse.txt` runs a single selected original pulse with synthetic negative observations and no applied effects. The isolated original Finnish event projection, using an explicitly selected call, applies two supported effects and does not execute tooltip bodies. No automatic campaign, simulation speed or actual supply is inferred.
