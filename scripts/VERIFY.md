# Remote verification (iOS on Devin, Android on GitHub Actions)

Local machines only build and preview on macOS. Simulator and emulator runs go to the cloud.
Everything goes through the private GitHub repo `origin`.

## The script

`scripts/verify.sh ios|android [--no-build]` does five things:
- builds the app;
- starts the local `llm-mock` and waits for `GET /health`;
- boots iPhone 18 Pro (iOS) or an emulator (Android);
- opens each tab (decision, windows, assistant, alerts) plus the settings sheet;
- takes the baseline screenshots and eight Copilot scenarios in both light and dark appearance;
- writes each run to a unique `verify/<short-sha>/<platform>-<run-id>/` directory.

The output contains:

- `light-*.png`, `dark-*.png`: 34 screenshots (17 screens × light/dark).
  - Baseline: `decision`, `windows`, `windows-7d`, `assistant`, `alerts`, `settings`, `site-sheet`, `task-sheet`, `offline`.
  - Existing Copilot: `assistant-offline-move`, `assistant-mock-tool`, `assistant-mock-followup`, `assistant-weekly-why`.
  - Round 3: `assistant-mock-15-en`, `assistant-mock-15-de`, `assistant-manager-week`, `assistant-offline-verdict`.
  - The added scenarios cover deterministic assessment plus verified window recommendation in English and German, a manager's 7-day `plan_week`, and an offline verdict.
- `metrics.json`: device, OS, build seconds, artifact bytes, launch ms, `memory_footprint_mb`.
  - **Memory methodology (`memory_footprint_mb`)**:
    - **iOS**: `phys_footprint` in MB via `footprint -f bytes --noCategories -p <pid>` (dirty + compressed app footprint, excluding shared system libraries).
    - **Android**: `TOTAL PSS` in MB via `dumpsys meminfo <bundle_id>` (proportional share of shared libraries).
- `build.log`.
- `llm-mock.log`: local development server output. It uses only the public placeholder key configured by the app; no real API key is read or logged.

Screens are reached through `fieldsafety://open?tab=<name>&settings=<0|1>` (`crates/app/src/deeplink.rs`). Assistant scenarios use `ai=offline|mock`, `role=manager|technician`, `reset=1`, and one or more ordered `ask=` parameters; `why=weekly` calls the same store entry point as the weekly-plan Why button. On iOS each link arrives at launch as `FIELDSAFETY_LINK`; on Android it arrives as a VIEW intent. Keep this module and the `schemes` entry in `crates/app/nsh.json` when refactoring.

The mock defaults to `http://127.0.0.1:8788/v1`. Set `LLM_MOCK_PORT` to select another port, or set `FIELDSAFETY_LLM_MOCK_URL` to a loopback OpenAI base URL with an explicit port. `AI_SETTLE_SECONDS` controls how long assistant screenshots wait for tool calls and answers (default 6 seconds). `VERIFY_OUTPUT_DIR` and `VERIFY_BUILD_DIR` override the unique output and package directories. iOS simulators share host loopback. The local Android branch sets `adb reverse`; the remote Oracle branch opens a temporary SSH reverse tunnel and runs `adb reverse` inside the remote container. Both Android paths stop before creating a reverse when that local TCP port already appears in the device's reverse list, leaving the existing mapping intact. A mapping created by this script is removed on exit, and the mock is stopped.

`verify/` is git-ignored on working branches. Results travel on separate `verify/<sha>` branches.

## iOS: Devin (macOS cloud)

**One-time setup message to Devin:**

```text
Set up this machine to verify the HackSTEM-7 iOS app (private repo WenliangCao/HackSTEM-7):
1. Xcode with the latest iOS simulator runtime. Create a simulator named exactly "iPhone 18 Pro" if that device type exists; otherwise tell me which iPhone Pro models exist.
2. Rust via rustup, then: rustup target add aarch64-apple-ios-sim
3. nsh 0.6.1: curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.6.1 sh  (make sure ~/.local/bin is on PATH; `nsh --version` must say 0.6.1)
4. Clone the repo and run: scripts/verify.sh ios
Report the metrics.json it prints and any error. Do not change any source files.
```

**Per-run message to Devin** (replace `<sha>` with the commit Codex names):

```text
In HackSTEM-7: git fetch origin && git checkout --detach <sha> && scripts/verify.sh ios
Then publish the results without touching any other branch:
  git switch -c verify/<sha> && git add -f verify/ && git commit -m "verify <sha> ios" && git push origin verify/<sha>
Reply with the printed metrics.json. If the script fails, push verify/ anyway (build.log is in it) and paste the last 40 lines of the error.
```

If the device is not named "iPhone 18 Pro" on Devin's machine, add `IOS_DEVICE="<name>"` before `scripts/verify.sh`.

## Android: Oracle server (redroid ARM64 container, preferred)

The Oracle ARM64 server (`ssh oracle`) runs a native Android 15 (`arm64-v8a`, 1080×2400 @ 420dpi) Docker container (`hackstem-android`, bound to `127.0.0.1:5555`). Local Mac cross-compiles the APK, runs `llm-mock`, and sends it over SSH. The screenshot session forwards the mock port with SSH `-R`, then uses `adb reverse` so the remote app's loopback reaches the local mock:

```bash
ANDROID_REMOTE=oracle scripts/verify.sh android
```

## Android: GitHub Actions (fallback)

```bash
git push origin HEAD
gh workflow run android-verify.yml --ref <branch>
gh run watch "$(gh run list --workflow android-verify.yml --limit 1 --json databaseId -q '.[0].databaseId')"
gh run download --name verify-android --dir verify/
```

`workflow_dispatch` only works once `.github/workflows/android-verify.yml` exists on the default branch.

## Reading iOS results (Codex)

```bash
git fetch origin verify/<sha>
git checkout origin/verify/<sha> -- verify/
```

Then open `verify/<sha>/ios/*.png` and `metrics.json`, and compare them with `design/mockups/`.
