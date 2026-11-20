# 历史 Builder 与 Simulator 收据

以下摘录来自 2026-11-19 运行日志。仅保留版本、构建号、结果和与交互有关的字段；省略平台预览 URL、本机目录、模拟器标识等。未取得源码树哈希，不能把这些收据当作对当前提交的复跑。首次缓存未命中失败另有[独立收据摘录](CACHE_MISS_RECEIPTS.md)。

## Mac 工具链 (T01)

`bg_5fbeaa3e.log`，选择性摘录：

```text
• Build started in the Environment. Run: fe49be54-01fc-4f77-88c5-2fa0922f6432
✓ Build 403315cb-d1a7-4159-81d2-dae121003572 created.
Darwin; AIRBUILD_SIGN=0
ProductName:		macOS
ProductVersion:		27.2
arm64
Xcode 27.2
Build version 27B48
```

## 模板 init / check / test / build (T02)

`bg_e6330d29.log`，选择性摘录：

```text
• Build started in the Environment. Run: 908cbeb6-25d1-4d0c-904c-c5e1b8ecc3b7
✓ Build 8d04a0e7-8bac-42b7-9265-dacc50ececca created.
nsh 0.6.0 (5541637)
cargo 1.100.0 (3acc79c0c 2026-11-05)
rustc 1.100.0 (0ef1bc386 2026-11-09)
=== smoke init/check/test/build ===
✓ created wind-window: .gitignore, Cargo.toml, src/main.rs, src/lib.rs, App.test.tsx, tsconfig.json, README.md, nsh.json
✓ checked nsh-app-wind-window (42.6s)
✓ built the Rust crate nsh-app-wind-window (1m 0s)
✓ built the Rust crate nsh-app-wind-window (334ms)
✓ built the headless runner of nsh-app-wind-window (53.2s, 1 warning: -v shows it)
✓ App.test.tsx › counts taps (369ms)
✓ 1 test: 1 passed, 0 failed (1m 28s)
✓ built the Rust crate nsh-app-wind-window (669ms)
✓ built the Rust app nsh.json into .nsh/out (no bundle: its runners mount the root)
✓ Command succeeded in 3m 44s.
```

## 原型 check / test / build (T01、T04、T13)

`bg_8111a441.log`，选择性摘录：

```text
• Build started in the Environment. Run: 9b72fb78-9aaf-473b-b913-f72425f9da44
✓ Build cdbec999-9ee9-4c62-9853-ab0adfa6998e created.
rustc 1.100.0 (0ef1bc386 2026-11-09)
cargo 1.100.0 (3acc79c0c 2026-11-05)
nsh 0.6.0 (5541637)
✓ checked nsh-app-wind-window (37.8s, 2 warnings: -v shows them)
✓ built the Rust crate nsh-app-wind-window (40.3s, 1 warning: -v shows it)
✓ built the Rust crate nsh-app-wind-window (336ms, 1 warning: -v shows it)
✓ src/lib.rs › forecast::tests::model_thresholds_and_units
✓ src/lib.rs › forecast::tests::runs_have_distinct_times_and_preserve_missing_points
✓ built the headless runner of nsh-app-wind-window (38.5s, 2 warnings: -v shows them)
✓ App.test.tsx › opens the sample list and returns from a station forecast (383ms)
✓ App.test.tsx › changes units and height in the list and detail (695ms)
✓ App.test.tsx › switches to a distinct synthetic source and opens the about sheet (1.0s)
✓ 5 tests: 5 passed, 0 failed (1m 6s)
✓ built the Rust crate nsh-app-wind-window (563ms, 1 warning: -v shows it)
✓ built the Rust app nsh.json into .nsh/out (no bundle: its runners mount the root)
✓ Command succeeded in 2m 41s.
```

## 原型 iOS Simulator package 与先前缺目标失败 (T01、T02、T14)

`bg_4621b01f.log`，选择性摘录：

```text
• Build started in the Environment. Run: 47950514-43df-4cb8-b016-7f93d982089d
✓ Build 97c4a4b4-5474-4a84-84a1-18f6d8bb3fdd created.
rustc 1.100.0 (0ef1bc386 2026-11-09)
cargo 1.100.0 (3acc79c0c 2026-11-05)
nsh 0.6.0 (5541637)
✓ built the Rust crate nsh-app-wind-window (1m 5s, 1 warning: -v shows it)
warn app id `com.example.windwindow` is a placeholder: give the app an id under a domain you own before releasing it, as apps with one id share their data
✓ built the iOS simulator runner of nsh-app-wind-window (2m 3s, 1 warning: -v shows it)
✓ packaged .nsh/out/wind-window.app
✓ Command succeeded in 3m 30s.
✓ Artifact downloaded (9.0 MiB).
```

`bg_9c2c1fc3.log`，选择性摘录：

```text
• Build started in the Environment. Run: dcf037e6-7fe5-430b-8322-f500529fb8a0
✓ Build a09b43ef-9c88-4f8b-bd4f-b8074bd41d89 created.
error[E0463]: can't find crate for `core`
  = note: the `aarch64-apple-ios-sim` target may not be installed
✗ Command failed.
```

## Android 标记 Builder 未通过 (T15)

`bg_80f6122e.log`，选择性摘录：

```text
• Build started in the Environment. Run: 4056d998-14f0-4349-8ccd-5cbaee1438f6
✓ Build 3bae5d06-28d7-4b9c-8b0f-8a49ef3d1b77 created in Android.
[airbuild] running build script
✗ Build failed after 3s.
  Error: build_script_failed
  Build: 3bae5d06-28d7-4b9c-8b0f-8a49ef3d1b77
✗ Command failed.
  Build: 3bae5d06-28d7-4b9c-8b0f-8a49ef3d1b77
```

模板无空 App `nsh run --target ios` 启动日志；打包成功的是后来三屏原型，非上述空模板。Android 脚本失败不证明 `nsh run --target android` 已执行。

## 共享 iPhone 18 Pro Simulator (T07、T08、T10–T12)

`bg_9239a442.log`：模拟器上传 tar **26,398,720 B**；安装、启动 `com.example.windwindow` 均返回 `ok: true`，首屏可见五个站点、技术演示警示和设置。该上传大小不是 iPhone 真机 IPA。

下列交互由日志中的 `ok`、动作后可见文案和原图交叉印证。此表为节选，不是全量 UI 树。

| 日志 | 可确认 |
|---|---|
| `bg_079489ac.log`, `bg_0f5fceeb.log`, `bg_3eec55cd.log` | 风场返回及设置进入 |
| `bg_e639ea2a.log` | 大字号 |
| `bg_3eec55cd.log` | 深色 |
| `bg_5acc5598.log` | 详情截图 |
| `bg_a0580aac.log` | 切换高度及单位后截图 |
| `bg_846914a5.log` | 合成离线快照截图 |
| `bg_0f5fceeb.log` | 关于 Sheet 截图 |

原始 PNG 的逐字节副本和哈希见[截图索引](../screens/README.md)。
