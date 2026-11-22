# Hackathon day: data cutover (15 minutes)

Keep the mock, Open-Meteo fallback, and both test devices available throughout. Do not put organizer credentials in source control.

## Cutover checklist

1. **Collect organizer details**: API endpoint, required auth header/value, variable catalogue, and the threshold sheet (CSV/JSON; hand-transcribe a PDF into the template below).
2. **Probe the API** (about 2 minutes):

   ```sh
   cargo run -p hackstem-devtools --bin mwe-probe -- --endpoint 'https://HOST/forecast' --auth-header 'Authorization' --auth-value 'TOKEN' --site hardegsen
   ```

   Confirm response shape, timestamp field/format, units, horizon, and each suggested mapping. Do not accept numeric-only guesses without comparing sample ranges to the organizer's variable catalogue.
3. **Apply weather config**: send the printed `fieldsafety://config?mwe=...` link to the iOS and Android test devices. Alternatively, paste the emitted TOML in Settings → Weather Data Source → MyWeather&Energy. Confirm endpoint, credentials, mappings, timestamp field, and unit settings on both devices.
4. **Import thresholds** (about 3 minutes):

   ```sh
   cargo run -p hackstem-devtools --bin thresholds-import -- organizer-thresholds.csv --out /tmp/tasks.toml --deeplink
   ```

   Review `/tmp/tasks.toml`, then send the printed `fieldsafety://config?tasks=...` link to both devices. If deeplinks are unavailable, update `config/tasks.toml`, rebuild, and reinstall both apps.
5. **Run organizer technical cases** with `check-cases` (P1-G) using the exact supplied cases:

   ```sh
   cargo run -p hackstem-devtools --bin check-cases -- organizer-cases.json \
     --tasks /tmp/tasks.toml --forecast /tmp/forecast-series.json
   ```

   `/tmp/forecast-series.json` must contain the normalized `ForecastSeries` parsed by `MyWeatherEnergyProvider` from the same endpoint and mapping imported on the devices. Check that it covers every case date before running. Record pass/fail and any deviation before proceeding.
6. **Verify both devices**: inspect at least one normal and one threshold-boundary forecast, confirm hourly labels/units and task recommendations, and capture the requested screenshots. Keep Open-Meteo and the offline fixture fallback ready if the organizer endpoint is unavailable.

## Troubleshooting

| Symptom | Check | Action |
|---|---|---|
| HTTP 401 | Header spelling, token prefix, whitespace, token expiry | Re-run `mwe-probe` with the exact organizer header/value; keep secrets out of logs and commits. |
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
