# Day-of Rehearsal Log

Date: 2026-11-22 (CET)
Branch: `t3/w3-day-of-rehearsal`
Forecast source: checked-in Hardegsen demo fixture served by `mwe-mock`; all values are synthetic rehearsal data, not live observations.

Timings below are `/usr/bin/time -p` `real` seconds for each foreground command. The mock server is a persistent process; its `listening` line appeared within the 1-second startup wait and its lifetime is excluded from the command-time subtotal. Deeplink validation ran the generator round-trip unit test, which decodes and parses both MWE and task configuration links.

## Seed 1

Run: 2026-11-22 CET. Seed: `1`.

Generated surprise: `columns`, `iso_offset`, timestamp field `valid_at_28a`; wind `km/h`, temperature `K`, lightning `0-1`; numeric opaque provider IDs. Extra variable `wave_h` uses ID `8384`, unit `m`, warn `1.5`, limit `1.8`; provider-parsed maximum was `2.4`, and the extra threshold appeared in evaluator hazards.

| Step | Command / result | Time |
|---|---|---:|
| Generate package | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 1 --out /tmp/w3-seed-1`; wrote mock config, provider mapping TOML, threshold CSV and cases JSON. | 0.38 s |
| Start mock | `cargo run -p hackstem-devtools --bin mwe-mock -- --config /tmp/w3-seed-1/mwe-mock.toml --bind 127.0.0.1:8871`; listening confirmed. | <1.00 s to ready; excluded |
| Probe | `cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint http://127.0.0.1:8871/forecast --site hardegsen`; detected columns, ISO offset, 162 hours. Reviewed unit/range guesses against the generated provider catalogue and used the generated mapping (IDs: wind `361`/`1848`, temperature `4420`, lightning `2545`, extra `8384`). | 0.32 s |
| Parse deeplinks | `cargo test -p hackstem-devtools generated_mapping_and_threshold_deeplinks_parse_back`; decoded and parsed MWE mapping and imported tasks. | 0.19 s |
| Import thresholds | `cargo run -p hackstem-devtools --bin thresholds-import -- /tmp/w3-seed-1/thresholds.csv --out /tmp/w3-seed-1/tasks.toml --deeplink`; wrote one task and task deeplink. | 0.32 s |
| Fetch and parse forecast | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 1 --out /tmp/w3-seed-1 --fetch http://127.0.0.1:8871/forecast --forecast-out /tmp/w3-seed-1/forecast.json`; `MyWeatherEnergyProvider` parsed 162 hours and `wave_h`. | 0.23 s |
| Check cases | `cargo run -p hackstem-devtools --bin check-cases -- /tmp/w3-seed-1/cases.json --tasks /tmp/w3-seed-1/tasks.toml --forecast /tmp/w3-seed-1/forecast.json`; 3/3 passed. | 0.34 s |

Foreground subtotal: **1.78 s** (plus mock readiness under 1 second). All three expected outcomes agreed with the deterministic core: normal `Go`, warn/limit boundary `Delay`, and over-limit `Delay` because a later safe window exists.

## Seed 8

Run: 2026-11-22 CET. Seed: `8`.

Generated surprise: `nested`, `epoch_s`, timestamp field `valid_at_a66`; wind `m/s`, temperature `C`, lightning `0-1`; alphanumeric opaque provider IDs. Extra variable `wind_shear` uses ID `q872di`, unit `m/s`, warn `2.0`, limit `2.5`; provider-parsed maximum was `5.6`, and the extra threshold appeared in evaluator hazards.

| Step | Command / result | Time |
|---|---|---:|
| Generate package | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 8 --out /tmp/w3-seed-8`; wrote mock config, provider mapping TOML, threshold CSV and cases JSON. | 0.21 s |
| Start mock | `cargo run -p hackstem-devtools --bin mwe-mock -- --config /tmp/w3-seed-8/mwe-mock.toml --bind 127.0.0.1:8872`; listening confirmed. | <1.00 s to ready; excluded |
| Probe | `cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint http://127.0.0.1:8872/forecast --site hardegsen`; detected nested, epoch seconds, 162 hours. Reviewed range guesses against the generated provider catalogue and used the generated mapping (wind `q44caa`/`qc010b`, temperature `qb803e`, lightning `qd62bc`, extra `q872di`). | 0.17 s |
| Parse deeplinks | `cargo test -p hackstem-devtools generated_mapping_and_threshold_deeplinks_parse_back`; decoded and parsed MWE mapping and imported tasks. | 0.20 s |
| Import thresholds | `cargo run -p hackstem-devtools --bin thresholds-import -- /tmp/w3-seed-8/thresholds.csv --out /tmp/w3-seed-8/tasks.toml --deeplink`; wrote one task and task deeplink. | 0.20 s |
| Fetch and parse forecast | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 8 --out /tmp/w3-seed-8 --fetch http://127.0.0.1:8872/forecast --forecast-out /tmp/w3-seed-8/forecast.json`; `MyWeatherEnergyProvider` parsed 162 hours and `wind_shear`. | 0.22 s |
| Check cases | `cargo run -p hackstem-devtools --bin check-cases -- /tmp/w3-seed-8/cases.json --tasks /tmp/w3-seed-8/tasks.toml --forecast /tmp/w3-seed-8/forecast.json`; 3/3 passed. | 0.23 s |

Foreground subtotal: **1.23 s** (plus mock readiness under 1 second). All three expected outcomes agreed with the deterministic core: normal `Go`, warn-band `Go/Caution`, and over-limit `Delay` because a later safe window exists.

## Findings

- The first generated CSV had a header/row width mismatch and was rejected by `thresholds-import`. The generator was corrected to build aligned columns before its feature commit; no existing importer bug was found.
- The first draft expected `NoGo` for a storm-period case. `check-cases` correctly returned `Delay` because the forecast contains a later safe window. The generated expected truth was changed to `Delay`; this was a case expectation correction, not an engine change.
- `scripts/day-of.md` omitted the `--tasks` and `--forecast` arguments needed to test imported organizer thresholds against a normalized provider-parsed forecast. The command and input contract were added in commit `c6305e3` (`docs(day-of): pass imported tasks and parsed forecast to cases`).
- `mwe-probe` reports heuristic mappings for opaque IDs. Several random opaque values cannot be reliably assigned by range alone, so this rehearsal cross-checked them against the generated variable catalogue. The existing checklist already requires comparing numeric-only guesses with the organizer catalogue; no probe behavior was changed.
- No pre-existing tool bug required a separate repair commit.

## Commits

- `f9dfb22` `feat(devtools): add seeded day-of surprise generator`
- `c6305e3` `docs(day-of): pass imported tasks and parsed forecast to cases`
