# Jomini comparison tool

Independent read-only text parsing verifier. The root crate now uses guarded Jomini state loading by default;
`--no-default-features` selects its dependency-free native fallback. Pins cached Jomini 0.39.0 with default features disabled
(MIT, https://github.com/rakaly/jomini, https://docs.rs/jomini/). This tool
does not decode binary token tables or restore HOI4 campaigns.

From the project root in PowerShell:

```powershell
cargo test --manifest-path tools/jomini_verify/Cargo.toml --release --locked --offline
$env:HOI4_DIR = 'C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV'
cargo test --manifest-path tools/jomini_verify/Cargo.toml --release --locked --offline -- --include-ignored --nocapture
$state = Get-ChildItem -LiteralPath "$env:HOI4_DIR\history\states" -File -Filter *.txt | Select-Object -First 1
cargo run --release --locked --offline --manifest-path tools/jomini_verify/Cargo.toml -- $state.FullName
cargo run --release --locked --offline --manifest-path tools/jomini_verify/Cargo.toml -- --save --max-bytes 67108864 'C:\path\to\plaintext-save.hoi4'
```

Compare the ordered top-level fields (duplicates retained), operators and scalar
contents or block/header classification, and total block count and nesting depth.
This does not establish complete nested-field equivalence. Bare top-level entries
are never certified equivalent. Independent parse errors and differences are
reported, not repaired or normalized into agreement. Only strict UTF-8 inputs
are accepted; the optional save mode requires the exact plaintext header.
Default input limit 16 MiB, maximum 128 MiB. Parse timings cover two different
representations (root AST and Jomini tape); they are not a gameplay benchmark.
CLI returns 0 for agreement across all inputs, 1 for divergent results, 2 for
invalid arguments or input. No files are modified by reading them.
