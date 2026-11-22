# Day-of Rehearsal Log

Date: 2026-11-22 CET
Branch: `t3/w3-day-of-rehearsal`
Data: synthetic values from the checked-in Hardegsen demo forecast, served by `mwe-mock`; no live weather or organizer credentials were used.

The timed drill steps follow `scripts/day-of.md`: probe, review/apply mapping, emit and validate MWE deeplink plus normalized forecast, import and validate task deeplink, then run `check-cases`. Each timed value is `/usr/bin/time -p` `real` seconds. The two mock processes were ready in under 1 second and are pre-drill setup, excluded from totals.

## Pre-drill Setup

The surprise generator played the role of an organizer changing the response shape, time representation, variable IDs, and units. The mock was started from the generated `mwe-mock.toml` for each seed:

```sh
cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 1 --out /tmp/w3-seed-1-r3
cargo run -p hackstem-devtools --bin mwe-mock -- --config /tmp/w3-seed-1-r3/mwe-mock.toml --bind 127.0.0.1:8891
cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 5 --out /tmp/w3-seed-5-r3
cargo run -p hackstem-devtools --bin mwe-mock -- --config /tmp/w3-seed-5-r3/mwe-mock.toml --bind 127.0.0.1:8895
```

## Seed 1

Surprise: seed `1`; shape `columns`; time `iso_offset`; field `valid_at_28a`; wind `km/h`, temperature `K`, lightning `0-1`; numeric opaque IDs. Extra `wave_h` ID `8384`, unit `m`, warn `1.5`, limit `1.8`. The mock sample curve returns `1.5` at 12:00–13:00 and `2.16` at 14:00–15:00; the normalized forecast also contains the fixture's other wave samples. The evaluator reports `wave_h` for the over-limit period.

| Step (in `scripts/day-of.md` order) | Command / result | Time |
|---|---|---:|
| Probe | `cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint http://127.0.0.1:8891/forecast --site hardegsen --out-toml /tmp/w3-seed-1-r3/probe-mapping.toml`; detected columns, ISO offset, 162 hours. | 0.24 s |
| Review/apply mapping | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 1 --out /tmp/w3-seed-1-r3 --apply-probe /tmp/w3-seed-1-r3/probe-mapping.toml --mapping-out /tmp/w3-seed-1-r3/mwe.toml`; consumed probe output and applied the simulated organizer catalogue, including IDs and units. | 0.22 s |
| MWE deeplink + forecast | `cargo run -p hackstem-devtools --bin mwe-probe -- --mwe-config /tmp/w3-seed-1-r3/mwe.toml --out-deeplink /tmp/w3-seed-1-r3/mwe.deeplink --out-forecast /tmp/w3-seed-1-r3/forecast-series.json`; wrote the deeplink and parsed 162 hours with `MyWeatherEnergyProvider`. The end-to-end test decodes and parses the MWE deeplink. | 0.21 s |
| Threshold import + deeplink | `cargo run -p hackstem-devtools --bin thresholds-import -- /tmp/w3-seed-1-r3/thresholds.csv --out /tmp/w3-seed-1-r3/tasks.toml --deeplink`; wrote one task and the `fieldsafety://config?tasks=...` deeplink. The end-to-end test decodes and parses it and confirms `extra.wave_h`. | 0.22 s |
| Check cases | `cargo run -p hackstem-devtools --bin check-cases -- /tmp/w3-seed-1-r3/cases.json --tasks /tmp/w3-seed-1-r3/tasks.toml --forecast /tmp/w3-seed-1-r3/forecast-series.json`; normal `Go`, warning `Go/Caution`, over-limit `Delay`, all expected hazards matched. | 0.19 s |

Timed total: **1.08 s**, plus mock readiness under 1 second. `check-cases`: **3/3 passed**.

## Seed 5

Surprise: seed `5`; shape `nested`; time `epoch_ms`; field `valid_at_b0d`; wind `knots`, temperature `C`, lightning `0-1`; numeric opaque IDs. Extra `icing_idx` ID `8823`, unit `index`, warn `0.3`, limit `0.5`. The normalized forecast contains `icing_idx=0.6` at 14:00 and 15:00, despite the fixture temperatures being above 9 °C; the configured samples trigger the actual extra threshold and hazard.

| Step (in `scripts/day-of.md` order) | Command / result | Time |
|---|---|---:|
| Probe | `cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint http://127.0.0.1:8895/forecast --site hardegsen --out-toml /tmp/w3-seed-5-r3/probe-mapping.toml`; detected nested, epoch milliseconds, custom field, 162 hours. | 0.22 s |
| Review/apply mapping | `cargo run -p hackstem-devtools --bin day-of-surprise -- --seed 5 --out /tmp/w3-seed-5-r3 --apply-probe /tmp/w3-seed-5-r3/probe-mapping.toml --mapping-out /tmp/w3-seed-5-r3/mwe.toml`; consumed probe output and applied the simulated organizer catalogue. | 0.30 s |
| MWE deeplink + forecast | `cargo run -p hackstem-devtools --bin mwe-probe -- --mwe-config /tmp/w3-seed-5-r3/mwe.toml --out-deeplink /tmp/w3-seed-5-r3/mwe.deeplink --out-forecast /tmp/w3-seed-5-r3/forecast-series.json`; wrote the deeplink and parsed 162 hours with `MyWeatherEnergyProvider`. The end-to-end test decodes and parses the MWE deeplink. | 0.22 s |
| Threshold import + deeplink | `cargo run -p hackstem-devtools --bin thresholds-import -- /tmp/w3-seed-5-r3/thresholds.csv --out /tmp/w3-seed-5-r3/tasks.toml --deeplink`; wrote one task and the task deeplink. The end-to-end test decodes and parses it and confirms `extra.icing_idx`. | 0.19 s |
| Check cases | `cargo run -p hackstem-devtools --bin check-cases -- /tmp/w3-seed-5-r3/cases.json --tasks /tmp/w3-seed-5-r3/tasks.toml --forecast /tmp/w3-seed-5-r3/forecast-series.json`; normal `Go`, warning `Go/Caution`, over-limit `Delay`, all expected hazards matched. | 0.23 s |

Timed total: **1.16 s**, plus mock readiness under 1 second. `check-cases`: **3/3 passed**.

## Automated Coverage

`cargo test -p hackstem-devtools --test day_of_pipeline_tests` launches actual `mwe-mock`, `mwe-probe`, `day-of-surprise`, `thresholds-import`, and `check-cases` processes for seeds 1, 5, and 8. It consumes each probe-emitted mapping, applies the simulated organizer catalogue, decodes and parses both deeplinks, exports a provider-parsed `ForecastSeries`, verifies the configured extra sample curve and hazard cases, and requires 3/3 cases for each run. The three seeds cover `wave_h`, `icing_idx`, and `wind_shear`.

## Findings

- The previous `icing_idx` generator expected a 14:00–16:00 violation while the mock's temperature/humidity formula emitted zero. `mwe-mock` now accepts configured per-extra hourly samples; generated packages place warning values at 12:00–13:00 and values above the task limit at 14:00–15:00. Seed 5 now passes the actual CLI chain with the `icing_idx` hazard.
- The old rehearsal forecast fetch read the generator's prewritten mapping. The corrected flow probes the running mock, consumes the emitted mapping, applies the simulated organizer catalogue to its opaque IDs and units, and uses that mapping for deeplink and forecast export.
- `mwe-probe` previously rejected CSV when the timestamp header used an unfamiliar custom name. It now treats the first CSV column as the timestamp fallback; a regression test covers an ISO-offset timestamp under `valid_at_x7`.
- `scripts/day-of.md` now gives the generic command for reading a reviewed organizer MWE TOML and writing both a deeplink file and `/tmp/forecast-series.json`.

## Commits

- `f9dfb22` `feat(devtools): add seeded day-of surprise generator`
- `c6305e3` `docs(day-of): pass imported tasks and parsed forecast to cases`
- `dc46ff6` `docs(rehearsal): record two seeded day-of drills` (superseded by this log update)
- `a229de0` `test(devtools): cover both rehearsal seed deeplinks`
- `2c3b960` `feat(devtools): export forecast from reviewed MWE config`
- `a1d3ef0` `fix(devtools): detect custom CSV timestamp headers`
- `323c281` `fix(devtools): guarantee seeded extra threshold samples`
