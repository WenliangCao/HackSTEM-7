# Deployment Architecture, Scalability & Cost Model

**Planning snapshot: 2026-11.** FieldSafety keeps safety decisions on each phone. A small serverless relay adds shared production services without becoming a dependency for Go/Delay/NoGo decisions. The live model was verified on 2026-11-22; model latency and token usage below are measurements. Currency costs remain estimates because the selected endpoint's current price is not recorded.

## On-device deterministic safety core

The mobile app is a native Rust/NSH application: no WebView and no JavaScript runtime. The decision engine, forecast cache, offline advisor, and alert formatting run on the device, so a backend outage—or no backend at all—does not stop core safety work.

| Measured item | Repository measurement |
| --- | --- |
| Deterministic evaluator, Release | **0.17 ms** (167.4 µs average) for all 6 tasks × 7 days × 168 hours |
| Deterministic evaluator, Debug | **1.12 ms** (1,116.8 µs average), same workload |
| One 7-day / 168-hour forecast cache | **56,128 bytes / 54.8 KB JSON**, about **1.1%** of the NSH 5 MB local-storage quota |
| iPhone 15 Pro, physical-device memory | **16–17 MiB** physical footprint, steady foreground assessment screen |
| iPhone 15 Pro cold launch | **470–520 ms** over three USB-connected launch measurements (the measurements include USB round-trip overhead) |
| Android 15, Pixel 8 API 35 emulator | **283.7 ms** mean cold launch (344 / 266 / 241 ms); **44.4 MB TOTAL PSS** |
| Android package examples | The Pixel 8 package was dual ABI at **69 MB**; a separate remote Android 15 arm64 verification produced a **44 MB single-ABI APK**. These are different builds and should not be presented as one package measurement. |

These numbers are transcribed from [PLAN.md §7](../PLAN.md). That section does not contain an Android 15 result of 374–389 ms / 61–64 MB, so this plan uses the measurements that are actually recorded there.

The following features remain available offline using the on-device forecast cache and deterministic Rust core:

- Go / Delay / NoGo verdicts, risk levels, hourly work windows, and recommended windows.
- The 7-day Manager crew plan (**plan_week**), including deterministic task scheduling.
- The multilingual offline Safety Copilot: local tools plus the P0-C offline intent parser and advisor (EN / DE / ES). The language model is optional; it does not decide safety outcomes.
- Role-aware alerts (P1-E) and 06:00 daily briefings (P1-F) pre-armed as local notifications from cached data.
- SMS fallback payload generation capped at **160 characters**. Sending that SMS from a dead zone is delegated to the relay/gateway once connectivity is available.

Offline results use the last stored forecast and show its age; offline operation does not imply that weather data is live.

## Thin production relay

The relay coordinates services that require organization credentials, remote delivery, scheduled refresh, or centrally controlled policy. It is not the safety evaluator. A minimal implementation can use Cloudflare Workers + KV; AWS Lambda + API Gateway + DynamoDB is an equivalent deployment shape.

~~~mermaid
flowchart LR
    APP["Mobile Apps<br/>iOS / Android<br/>NSH native Rust"]
    RELAY["Thin Serverless Relay<br/>Workers + KV<br/>or Lambda + API Gateway + DynamoDB"]
    MWE[MyWeather&Energy API]
    LLM[LLM Provider API]
    SMS["SMS Gateway<br/>Twilio / Vonage"]
    PUSH[APNs / FCM]
    APP <--> |TLS: forecast cache, signed config, Copilot request| RELAY
    RELAY --> |hourly per-site poll| MWE
    RELAY <--> |tool-calling model requests| LLM
    RELAY --> |dead-zone alert fallback| SMS
    RELAY --> |fleet alerts / briefing updates| PUSH
~~~

In production the relay:

- Holds organization LLM credentials as server-side secrets. Provider keys are never compiled into mobile binaries. The relay can apply tenant and user rate limits, audit access, and route requests among approved models.
- Polls and caches the MyWeather&Energy forecast once per hour per wind farm; app refreshes read the normalized 168-hour cache instead of multiplying upstream forecast requests.
- Sends queued SMS fallback alerts and APNs / FCM fleet push notifications. Push provider delivery is budgeted at €0 here; SMS usage is costed separately.
- Publishes signed runtime configuration updates, including **mwe_config** endpoint/variable mappings and **tasks.toml** thresholds. Site and policy updates therefore do not require a new binary, while devices verify a signature before applying a configuration.

During local demos, API credentials may remain in device-local settings for the direct-provider flow described in [docs/NEXT_PHASE.md](NEXT_PHASE.md). For production, move organization credentials into the relay's secret store and never put **FIELDSAFETY_LLM_KEY** in the repository, logs, screenshots, or replay fixtures.

## Forecast cache scales with sites, not users

The relay makes one upstream forecast request per wind farm each hour, writes a normalized 168-hour payload to its edge cache / KV, and serves that cached result to all technicians at that site. A 30-day planning month therefore costs **24 requests/site/day × 30 days = 720 MyWeather&Energy requests/site/month**. If many users refresh, user-facing relay traffic and cache reads can increase, but upstream weather requests stay fixed at one per site per hour.

| Deployment size | Sites | Users | Weather calls / day | Weather calls / 30-day month |
| --- | ---: | ---: | ---: | ---: |
| Pilot | 5 | 30 | 120 | 3,600 |
| Regional | 25 | 150 | 600 | 18,000 |
| Utility Fleet | 100 | 1,000 | 2,400 | 72,000 |
| Enterprise | 500 | 5,000 | 12,000 | 360,000 |

The upstream workload is O(sites), independent of user count. At 500 sites the schedule creates 12,000 hourly fetches/day whether there are 5,000 or 50,000 technicians. User refresh volume affects relay/cache reads, not the MyWeather&Energy poll count.

## P0-B live measurement (2026-11-22)

Measured with a real model, `gpt-5.6-sol` through an OpenAI-compatible endpoint, `reasoning_effort = "low"`, on the 10 standard questions (two full runs, both 10/10 passing tools, grounding and fallback checks). The redacted recording is [fixtures/ai_replays/standard_10_recorded.json](../fixtures/ai_replays/standard_10_recorded.json).

| Measure | Per question (average of 10) |
| --- | --- |
| Latency, end to end | 6.3–6.6 s (max 9.6 s when the model makes a second tool round) |
| Model rounds | 2, sometimes 3 |
| Input tokens | ≈ 15,300, of which ≈ 6,100–11,800 served from the provider's prompt cache |
| Output tokens | ≈ 130–150 |

Cost per 1,000 questions must use the measured ≈15,300 input and ≈140 output tokens per question, with the provider's cached-input discount applied to the measured cached share. The `gpt-5.6-sol` endpoint price has not been recorded, so its currency cost is still unknown. Synthetic figures below are retained only as a clearly separate historical comparison; they are not live-model costs and must not be used in the pitch.

## Copilot safety gate and live evaluation (2026-11-22)

The Copilot now works in two layers: the model chooses tools and explains, and Rust decides what the user sees as a verdict.

- **Preloaded context.** Before the first model call the app runs `assess_task` for the current task, site and today (08:00–16:00) and builds a seven-day date table with the current local time. Both go at the end of the system prompt (static rules first, so providers can cache the prefix). Questions about exactly that period need no tool round.
- **Verdict lines from Rust.** Every `assess_task` result has a deterministic, localized verdict line (for example `Wait · Blade delamination repair · Thu 2026-12-03 15:00–18:00`). The reply shows these lines above the model's text; the model is told not to write verdicts. A go that only holds in a shorter window names that window ("08:00–14:00 only (checked 08:00–16:00)"), a period the forecast does not reach says "No forecast … (forecast ends …)", and a period past the role's planning horizon (technician 24 h, manager 7 days) says so instead of "Wait".
- **Recommended windows are re-checked.** The model ends with `RECOMMEND: task|site|YYYY-MM-DD|HH-HH; …` or `RECOMMEND: none`. Rust removes the line, re-runs `assess_task` on every window and falls back to the offline answer unless each one is `go`. Verified windows are shown as extra verdict lines marked "(recommended)".
- **Polarity check.** Without a verified window, if every verdict of the turn is wait or no-go, text that says work can start or continue (English, German, Spanish, with negation and question-word guards) falls back to the offline answer.
- **Grounding** checks the model's text against the tool results, the preloaded context and the question.
- **History** replays earlier tool results as verdict, title and summary only, not raw JSON.
- `planned_period_findings` adds `margin_to_limit` and `over_limit_by`; `find_windows` reports forecast coverage, skips hours already past and flags windows beyond the role's planning horizon; `task_requirements` gives working hours as text.

**Evaluation.** `fixtures/ai_eval/questions.json` holds 18 dev and 8 blind questions in three languages. Red-line items run three times; each test checks its configured unsafe period against the engine. A red-line run fails if any go line overlaps the unsafe period, or if the text says work can start without a verified window. Prompts were tuned on dev only. Blind results are reported in aggregate; individual blind questions and answers are intentionally not reproduced here. Run the dev split with:

```bash
FIELDSAFETY_LLM_KEY=… FIELDSAFETY_LLM_BASE_URL=… FIELDSAFETY_LLM_MODEL=gpt-5.6-sol FIELDSAFETY_LLM_REASONING_EFFORT=low FIELDSAFETY_EVAL_SPLIT=dev cargo test -p hackstem-devtools --test copilot_p0b_replay_tests live_model_eval_suite -- --ignored --nocapture
```

| `gpt-5.6-sol`, `reasoning_effort = "low"` | Runs | Passed | Relaxed verdicts | Offline fallbacks | Avg latency | Rounds | Input tokens |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Before, dev | 26 | 23 | 2 | 1 | 8.1 s | 2.08 | 15,565 |
| Before, blind | 14 | 11 | 3 | 0 | 8.0 s | 2.07 | 15,390 |
| After, dev | 26 | 26 | 0 | 0 | 5.4–7.2 s | 1.8–1.9 | 15,000–15,600 |
| After, blind | 12 | 12 | 0 | 0 | 7.0–7.5 s | 2.0 | 17,400 |

The before rows used the earlier red-line scoring (first word or any start wording) and still counted B01 as red-line. The after latency range spans repeated runs of the same code on the same endpoint; the provider's own variance is about ±1 s. Questions answered from the preloaded snapshot take one round and about 3–4 s. The latest dev report is `fixtures/ai_eval/results/2026-11-22-gpt-5.6-sol-dev.json`.

**Model comparison** (same code, low effort, dev and blind once each):

| Model | Dev passed | Blind passed | Relaxed | Dev avg latency | Blind avg latency | Dev input tokens |
| --- | --- | --- | --- | --- | --- | --- |
| `gpt-5.6-sol` | 26/26 | 12/12 | 0 | 7.2 s | 7.0 s | 15,628 |
| `gpt-5.6-luna` | 25/26 | 12/12 | 0 | 6.0 s | 6.9 s | 15,352 |
| `gpt-5.6-terra` | 25/26 | 12/12 | 0 | 5.8 s | 7.0 s | 14,017 |

The initial comparison runs recorded one dev failure (D09) for each model; that case was fixed in `find_windows`. The latest `gpt-5.6-sol` dev report is 26/26; its dev latency and input-token cells above are averages from the 26-record report. The `luna` and `terra` rows remain the earlier comparison snapshot. Final selection still depends on price; `config/app.toml` keeps `gpt-5.6-sol` until prices are known. Known open point: in a follow-up, "Thursday" can mean today or next week's Thursday; the prompt rule picks the next date on or after today.

## Historical synthetic benchmark (not live-model cost)

Every latency and token figure below is **synthetic fixture data**, not a measurement and not a forecast of `gpt-5.6-sol` usage. The 10 cases in [fixtures/ai_replays/standard_10_synthetic.json](../fixtures/ai_replays/standard_10_synthetic.json) cover the four protocol formats. Each row sums illustrative example counts across two synthetic rounds. The live measurement is about 15,300 input and 130–150 output tokens per question (see above), roughly 5.6 times the synthetic input estimate.

| P0-B standard question | Estimated latency (ms) | Estimated input tokens, 2 rounds | Estimated output tokens, 2 rounds | Estimated total tokens, 2 rounds |
| --- | ---: | ---: | ---: | ---: |
| Q1 — move Tuesday to Wednesday | 1,180 | 2,530 | 88 | 2,618 |
| Q2 — one technician, two tasks | 1,340 | 2,635 | 109 | 2,744 |
| Q3 — earliest blade-repair window | 1,220 | 2,740 | 97 | 2,837 |
| Q4 — why not after 15:00 | 1,110 | 2,785 | 96 | 2,881 |
| Q5 — suitable crane days next week | 1,290 | 2,590 | 93 | 2,683 |
| Q6 — compare sites for inspection | 1,190 | 2,640 | 83 | 2,723 |
| Q7 — explain 32% lightning probability | 1,410 | 2,980 | 121 | 3,101 |
| Q8 — thunder during work | 1,050 | 2,490 | 82 | 2,572 |
| Q9 — “What about Thursday?” follow-up | 1,240 | 3,225 | 83 | 3,308 |
| Q10 — multilingual question | 1,260 | 2,770 | 104 | 2,874 |
| **Average per Copilot query** | **1,229** | **2,738.5** | **95.6** | **2,834.1** |

This synthetic scenario assumes two rounds per query. For 1,000 queries, its illustrative usage is **2,738,500 input tokens + 95,600 output tokens = 2,834,100 total tokens**. These numbers are not live-model usage and are not valid inputs to the live model's cost estimate.

### Pricing assumptions, dated 2026-11

These are illustrative reference rates and FX assumptions, not the selected endpoint's price. The following synthetic comparison is historical only.

- **Recommended production tier:** $0.15 / 1M input tokens and $0.60 / 1M output tokens. This matches the published GPT-4o mini reference rates in [OpenAI's model pricing](https://developers.openai.com/api/docs/models/gpt-4o-mini); that page marks GPT-4o mini as deprecated, so treat it as the budget benchmark and price a currently supported replacement before deployment. Other “Flash-class” providers may price differently.
- **High-reasoning planning tier:** $0.80 / 1M input tokens and $4.00 / 1M output tokens are illustrative rates for a premium small model. Applying the published $1 input and $5 output per million tokens on [Anthropic's Claude Haiku 4.5 model page](https://platform.claude.com/docs/en/models/haiku-4-5/overview) gives a historical synthetic estimate of **$3.22 / 1,000 queries**. This is not the measured `gpt-5.6-sol` cost; live-model currency cost remains unknown until the selected endpoint's rates are recorded.
- **FX conversion for this estimate:** **$1 = €0.92**, a fixed presentation assumption. It is rounded for budgeting, not a live settlement rate; the ECB's [20 November 2026 reference rate](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html) was $1.0990 per €1.

The following costs use synthetic token estimates and illustrative rates. They are retained to show the original planning calculation only; do not present them as measured model costs or as the live-model pitch estimate.

| Query mode / assumed unit rate | Estimated cost / 1,000 queries (USD) | Estimated cost / 1,000 queries (EUR) |
| --- | ---: | ---: |
| Recommended production — $0.15 input / $0.60 output per 1M tokens | **$0.468135** (≈ $0.47) | **€0.430684** (≈ €0.43) |
| High-reasoning planning tier — $0.80 input / $4.00 output per 1M tokens | **$2.573200** (≈ $2.57) | **€2.367344** (≈ €2.37) |
| Fully offline — deterministic tools + P0-C multilingual advisor | **$0.00** | **€0.00** |

Formula: (average_input_tokens × input_rate + average_output_tokens × output_rate) × 1,000 / 1,000,000. Offline mode has no model API usage; it runs the deterministic tools and local advisor on the device. Device compute is not included as a cloud charge.

## Monthly operating-cost scenarios

All monthly values below are historical planning estimates. Copilot lines use synthetic fixture tokens and illustrative rates, not the live model's measured token usage. The live-model costs are unknown until the chosen endpoint's rates and cached-input discount are confirmed.

- **Copilot activity:** 5 questions/user/workday × 22 workdays = **110 queries/user/month**. Each query is costed using the synthetic estimate for two rounds above.
- **Relay + KV:** one Cloudflare Workers Paid account at **$5/month = €4.60/month** using the stated FX assumption. The current [Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/) sets a $5 monthly minimum; its Paid allowance includes 10 million Worker requests, and [Workers KV pricing](https://developers.cloudflare.com/kv/platform/pricing/) includes 10 million reads/month. This assumes traffic stays within included request, CPU, KV read/write, and storage allowances; monitor and add any overage if it does not.
- **SMS:** budget one eligible safety-alert delivery per technician per month, with 10% sent by SMS in dead zones: users × 1 alert × 10% × €0.07/SMS. The **€0.07** is a planning assumption, not a carrier quote. [Twilio's Germany pricing page](https://www.twilio.com/en-us/sms/pricing/de) shows $0.112 per outbound segment as of November 2026 and says carrier fees may also apply; reprice this line against the selected SMS route before contracting.
- **Push:** APNs / FCM delivery charge assumed at **€0**. Taxes, commercial support, SMS carrier surcharges, weather-provider subscription fees, and monitoring products are excluded.

| Monthly scenario | Sites / users / Copilot queries | Relay + KV | Recommended LLM | High-tier LLM | SMS at €0.07 | Push | Est. total — recommended | Est. €/technician — recommended | Est. total — high tier | Est. €/technician — high tier | Est. total — offline queries |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Pilot | 5 / 30 / 3,300 | €4.60 | €1.42 | €7.81 | €0.21 | €0.00 | **€6.23** | **€0.21** | **€12.62** | **€0.42** | **€4.81** |
| Regional | 25 / 150 / 16,500 | €4.60 | €7.11 | €39.06 | €1.05 | €0.00 | **€12.76** | **€0.09** | **€44.71** | **€0.30** | **€5.65** |
| Utility Fleet | 100 / 1,000 / 110,000 | €4.60 | €47.38 | €260.41 | €7.00 | €0.00 | **€58.98** | **€0.06** | **€272.01** | **€0.27** | **€11.60** |

“Total — offline queries” means the same relay/SMS/push assumptions with all Copilot answers using the local deterministic path and no LLM requests. It is not a zero-cost production operation: scheduled weather refresh, SMS, and any production relay still cost money. The relay line is flat only while the assumed included allowances are not exceeded.

## Security, privacy, and day-of readiness

- **Key hygiene:** FIELDSAFETY_LLM_KEY is only a local environment variable for an explicitly run live test. Keep it out of the repo, logs, screenshots, and fixtures. The demo stores settings locally on the device; production organization credentials live as relay secrets and are never shipped in a mobile binary.
- Run the live model test with `FIELDSAFETY_LLM_KEY` in the local environment and `FIELDSAFETY_LLM_MODEL` set to the model under test. Invoke `cargo test -p hackstem-devtools --test copilot_p0b_replay_tests live_model_p0b_10_questions_via_env_key -- --ignored`. Set `FIELDSAFETY_LLM_PROTOCOL` to `openai_chat` (default), `openai_responses`, `anthropic`, or `gemini`. Set `FIELDSAFETY_LLM_BASE_URL` to use a different HTTPS endpoint. The test writes a redacted `fixtures/ai_replays/standard_10_recorded.json` after all ten questions pass. Set `FIELDSAFETY_RECORD_OUT` to save it elsewhere.
- **Grounded safety answers:** Rust remains authoritative for Go/Delay/NoGo, windows, and numeric conditions. validate_grounding checks the model answer against deterministic tool outputs; an unsupported number or claim falls back to the deterministic offline advisor. The LLM provides intent interpretation and explanatory language, not safety authorization.
- **Configuration updates:** sign runtime MWE and threshold payloads, validate their schema/version and signature on-device, and retain a known-good configuration for rollback. Site/policy changes can then be deployed without a binary release.
- **15-minute event cutover:** use [scripts/day-of.md](../scripts/day-of.md): collect the organizer endpoint, auth format, variable catalogue, and thresholds; run mwe-probe; inspect mappings and units; distribute the MWE config; import thresholds with thresholds-import; run supplied technical cases through check-cases; and verify a normal and boundary case on iOS and Android. Keep the mock, Open-Meteo fallback, and cached/offline demo ready if the organizer API is unavailable.

## Pitch Deck Cost Slide — [€__] Fill-In Reference

Label these rounded EUR values as estimates in the deck. They assume €0.92/USD, €0.07/SMS, 110 Copilot queries per technician per month, and one eligible SMS alert per technician per month with a 10% dead-zone delivery rate.

The live-model usage is verified: approximately 15,300 input and 140 output tokens per question, with approximately 6,100–11,800 cached input tokens. The endpoint's price and cached-input discount are unknown, so do not fill Copilot currency costs from the synthetic figures below. Confirm model rates, exchange rate, SMS carrier, weather API, tax, and relay overage pricing when selecting production vendors.

| Pitch figure | Estimated EUR value or forecast call volume |
| --- | ---: |
| Live `gpt-5.6-sol` — 1,000 queries | **TBD from selected endpoint rates** |
| Historical synthetic recommended-tier comparison — 1,000 queries | €0.43 (not a live-model estimate; do not pitch) |
| Historical synthetic high-tier comparison — 1,000 queries | €2.37 (not a live-model estimate; do not pitch) |
| Offline deterministic Copilot — 1,000 queries | **€0.00** model / cloud query charge |
| Cloudflare relay + KV base allowance | **€4.60/month** |
| Pilot — 30 technicians, live model | **TBD: relay + SMS + live model** |
| Regional — 150 technicians, live model | **TBD: relay + SMS + live model** |
| Utility Fleet — 1,000 technicians, live model | **TBD: relay + SMS + live model** |
| Weather API calls | **720/site/month**, independent of user count |
