# Remote verification (iOS on Devin, Android on GitHub Actions)

Local machines only build and preview on macOS. Simulator and emulator runs go to the cloud.
Everything goes through the private GitHub repo `origin`.

## The script

`scripts/verify.sh ios|android [--no-build]` does five things:
- builds the app;
- boots iPhone 18 Pro (iOS) or an emulator (Android);
- opens each tab (decision, windows, assistant, alerts) plus the settings sheet;
- takes a screenshot of each, in both light and dark appearance;
- writes the output to `verify/<short-sha>/<platform>/`.

The output contains:

- `light-*.png`, `dark-*.png`: 18 screenshots (9 screens × light/dark: decision, windows, windows-7d, assistant, alerts, settings, site-sheet, task-sheet, offline).
- `metrics.json`: device, OS, build seconds, artifact bytes, launch ms, `memory_footprint_mb`.
  - **Memory methodology (`memory_footprint_mb`)**:
    - **iOS**: `phys_footprint` in MB via `footprint -f bytes --noCategories -p <pid>` (dirty + compressed app footprint, excluding shared system libraries).
    - **Android**: `TOTAL PSS` in MB via `dumpsys meminfo <bundle_id>` (proportional share of shared libraries).
- `build.log`.

Screens are reached through `fieldsafety://open?tab=<name>&settings=<0|1>` (`crates/app/src/deeplink.rs`). On iOS the link arrives at launch as `FIELDSAFETY_LINK`; on Android it arrives as a VIEW intent. Keep this module and the `schemes` entry in `crates/app/nsh.json` when refactoring.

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

The Oracle ARM64 server (`ssh oracle`) runs a native Android 15 (`arm64-v8a`, 1080×2400 @ 420dpi) Docker container (`hackstem-android`, bound to `127.0.0.1:5555`). Local Mac only cross-compiles the APK (no local emulator) and sends it over SSH:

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
