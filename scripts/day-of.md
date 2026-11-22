# Hackathon day: data cutover (15 minutes)

Keep the mock, Open-Meteo fallback, and both test devices available throughout. Do not put organizer credentials in source control.

## Cutover checklist

1. **Collect organizer details**: API endpoint, required auth header/value, variable catalogue, and the threshold sheet (CSV/JSON; hand-transcribe a PDF into the template below).
2. **Probe the API** (about 2 minutes), saving the suggested mapping for review:

   ```sh
   : "${MWE_API_KEY:?Set MWE_API_KEY securely in the shell environment first}"
   cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint 'https://HOST/forecast' --auth-header 'Authorization' --site hardegsen --out-toml /tmp/mwe-probe.toml
   ```

   `mwe-probe` reads `MWE_API_KEY` when an auth header is configured. Use `--auth-env <VAR>` to select another environment variable. The legacy `--auth-value` option is deprecated and prints a warning.

   Confirm response shape, timestamp field/format, units, horizon, and each suggested mapping. Do not accept numeric-only guesses without comparing sample ranges to the organizer's variable catalogue.
3. **Review and write the MWE mapping**: compare every suggested variable and unit with the organizer catalogue and sample ranges. Edit `/tmp/mwe-probe.toml` to correct mappings, add every organizer extra variable under `[my_weather_energy.variables.extra]`, and set verified units. Save the reviewed file as `/tmp/mwe.toml`.
4. **Generate and validate the MWE deeplink and forecast** from the reviewed mapping:

   ```sh
   cargo run -p hackstem-devtools --bin mwe-probe -- --mwe-config /tmp/mwe.toml --out-deeplink /tmp/mwe.deeplink --out-forecast /tmp/forecast-series.json
   ```

   Decode `/tmp/mwe.deeplink`, verify it parses as `fieldsafety://config?mwe=...`, then send it to both test devices. `/tmp/forecast-series.json` is the `ForecastSeries` parsed by `MyWeatherEnergyProvider` using the exact reviewed mapping.
5. **Import thresholds** (about 3 minutes):

   ```sh
   cargo run -p hackstem-devtools --bin thresholds-import -- organizer-thresholds.csv --out /tmp/tasks.toml --deeplink
   ```

   Review `/tmp/tasks.toml`, then send the printed `fieldsafety://config?tasks=...` link to both devices. If deeplinks are unavailable, update `config/tasks.toml`, rebuild, and reinstall both apps.
6. **Run organizer technical cases** with `check-cases` (P1-G) using the exact supplied cases:

   ```sh
   cargo run -p hackstem-devtools --bin check-cases -- organizer-cases.json \
     --tasks /tmp/tasks.toml --forecast /tmp/forecast-series.json
   ```

   `/tmp/forecast-series.json` must contain the normalized `ForecastSeries` parsed by `MyWeatherEnergyProvider` from the same endpoint and mapping imported on the devices. Check that it covers every case date before running. Record pass/fail and any deviation before proceeding.
7. **Verify both devices**: inspect at least one normal and one threshold-boundary forecast, confirm hourly labels/units and task recommendations, and capture the requested screenshots. Keep Open-Meteo and the offline fixture fallback ready if the organizer endpoint is unavailable.

## Troubleshooting

| Symptom | Check | Action |
|---|---|---|
| HTTP 401 | Header spelling, token prefix, whitespace, token expiry | Set the exact credential in `MWE_API_KEY` (or the variable named by `--auth-env`) and retry; keep secrets out of logs and commits. |
| Implausible values | Wind (`m/s`, `km/h`, `knots`), temperature (`C`, `K`, `F`), lightning (`%` or `0-1`), precipitation accumulation interval | Compare probe samples with the organizer's documentation; correct `[my_weather_energy.units]`, then re-import on both devices. |
| Required variable absent | Empty `variables: []` response, variable ID spelling, nulls and horizon | Ask the organizer to confirm the ID/data availability; map the exact ID and confirm it is present for all needed hours. |
| Nested/columnar data not parsed | Probe's detected shape versus adapter build | Confirm the adapter version includes the reported shape; capture a redacted response sample and switch to mock/offline fallback until fixed. |

## CSV template for PDF transcription

Use one row per task. Leave absent thresholds blank. Warn values should be no more restrictive than limits; use `wind_unit`/`temp_unit` to identify source units before import.

```csv
id,name,role,priority,min_consecutive_hours,working_start_hour,working_end_hour,wind_unit,temp_unit,wind_speed_ms_limit,wind_speed_ms_warn,wind_gust_ms_limit,wind_gust_ms_warn,lightning_probability_pct_limit,lightning_probability_pct_warn,precipitation_mm_h_limit,precipitation_mm_h_warn,temperature_min_c_limit,temperature_min_c_warn,temperature_max_c_limit,temperature_max_c_warn,relative_humidity_pct_limit,relative_humidity_pct_warn,visibility_min_m_limit,visibility_min_m_warn,snowfall_cm_h_limit,snowfall_cm_h_warn,extra.icing_idx.limit,extra.icing_idx.warn,extra.icing_idx.direction,extra.icing_idx.unit,extra.icing_idx.label,rationale.wind_speed_ms
crane_operation,Crane operation,manager,medium,4,6,20,m/s,C,10,8.5,12,10.5,5,2,2,1,,,,,,,,,0.5,0.2,0.5,0.3,max,index,Icing index,Stop lifts in icing conditions
```

Use JSON for more complex extra threshold objects, for example `"extra":{"wave_h":{"limit":1.8,"warn":1.5,"direction":"max","unit":"m","label":"Wave height"}}`.
