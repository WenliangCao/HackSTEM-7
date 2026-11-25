# SPIKE-NSH · HackSTEM-7 风场预报技术验证

**结论：No-Go（本轮选型验收与 AppDrop 交付）。** Rust/NSH 0.6.0 已在 Mac Builder 生成 iOS 模拟器包，三屏合成数据演示可运行。这只证明基本构建与交互可行：真实 HTTP/数据适配、异步与离线链路、原生导航/图表、真机和 Android 均未达到原验收。不等于 NSH 本身不可用。原型不提供实际预报，也不用于现场安全决策。

范围：项目聊天 `1489` 的 `SPIKE-NSH-prompt.md` §4，原验收不降级。✅＝满足该行（T16/T17 仅要求评估）；⚠️＝部分满足或尚无验证条件；❌＝指定路径缺失或本次尝试未过。**3 ✅ / 5 ⚠️ / 9 ❌**。证据取自 2026-11-19 的实际运行与后续源码复核。源码快照 `f5ae341`、测试驱动 `121b083` 为事后归档；历史构建没有记录 Git 哈希，不能把结果当成对这些提交的重新构建。

## 环境与关键数字

- **本地 Linux 工作区**：编辑、审计、截图归档与 Git；初始没有 `nsh` / `cargo` / Xcode，未在此编译 iOS。不能由此推断 Builder 不可用。
- **专用 macOS arm64 Builder**：macOS 27.2、Xcode 27.2 (`27B48`)、iOS Simulator SDK 27.2；`nsh --version` = `0.6.0 (5541637)`，Rust / Cargo `1.100.0`。模板和 app 依赖声明包含 `nsh-core`、`nsh-base` 及各桌面 `nsh-platform-*` 0.6.0；编译诊断中可见 `nsh-core-0.6.0`。`Cargo.toml` 仍是 Cargo 兼容范围，未归档完整 `Cargo.lock`，不承诺依赖树逐字节重现。工具版本、命令结果与 Build/Run ID 见[历史收据](evidence/BUILDER_AND_SIMULATOR.md)。
- **运行设备**：共享 iPhone 18 Pro **模拟器**、iOS 27.2；不是 Mac Builder 内空模板的 `nsh run`，也不是真机。Android 标记的 Linux Builder 有一次项目上传/失败收据，无成功启动。
- **用时与体积**：模板 `init/check/test/build` 整次 **3m44s**（其中 Rust crate 首段 **1m00s**，模板测试 **1/1**）；原型 `check/test/build` 整次 **2m41s**（check **37.8s**，测试 **5/5 / 1m06s**）；原型 iOS Simulator package 整次 **3m30s**（其中 simulator runner **2m03s**）。压缩返回物 **9.0 MiB**，模拟器安装上传 tar **26,398,720 B**。受控首次 iOS 启动构建、改一行 Rust 后重建/重启、真机冷启动、真机 IPA 体积、真机内存均 **未测**；同次运行内 334/336/563 ms 不是该增量实验。

## T01–T17 结果

| 项 | 做法 | 原通过标准 | 结果与边界 | 证据 |
|---|---|---|---|---|
| T01 工具链 | Mac Builder 安装 Rust/NSH、检查 Xcode，与 iOS simulator package | 记录 CLI、Cargo、Xcode、crate 版本；Mac iOS 构建成功 | ✅ 模拟器 iOS 构建成功，有版本收据；不包含签名和零警告 lint | [环境与打包](evidence/BUILDER_AND_SIMULATOR.md)、[Cargo.toml](../../wind-window/Cargo.toml) |
| T02 Rust 模板 | `nsh init --template rust` 后 check/test/build；另装并启动**原型** | `nsh run --target ios` 启动空 App；首构和改一行后重建重启计时 | ⚠️ 模板 1/1，原型启动；没有空模板 iOS `run` 收据和配对计时 | [模板及安装](evidence/BUILDER_AND_SIMULATOR.md)、[原型启动图](screens/T07-forecast.png) |
| T03 Rust HTTP | 对照官方 Networking 与 app 配置、数据调用路径 | iOS 上 Open-Meteo/NSURLSession 成功；非白名单域名被拒；断网和 DNS `Err`、500 `ok()`，记录 ATS | ❌ 本版无 `fetch`、无域名白名单、无 HTTP 或 ATS 实测。合成样本不是 Open-Meteo；未测不意味无 ATS 问题 | [nsh.json](../../wind-window/nsh.json)、[合成源](../../wind-window/src/forecast.rs)、[Networking](https://nsh.dev/docs/networking.md) |
| T04 JSON → 领域 | 纯 Rust 站点、预报、缺测 `Option`、阈值与单位测试 | fixture 解析测试通过；不同长度 hourly、字段缺失优雅降级 | ❌ 两个领域/缺测单测通过，但没有 JSON fixture、解析降级测试、`WindDataSource` 或两个适配实现；当前模型只有持续风速分类，没有阵风输入，也没有 ≥25 m/s `CutOutRisk` 模型或测试 | [领域及单测](../../wind-window/src/forecast.rs)、[测试收据](evidence/BUILDER_AND_SIMULATOR.md) |
| T05 异步状态 | 运行期信号更新设置；详情同步生成样本 | `resource` 加载/错误/刷新，离页取消有日志，只重跑依赖变化的绑定 | ❌ 无请求、`resource/refetch`、加载/错误/空数据演练、离页取消证据或绑定重跑 trace | [Rust App](../../wind-window/src/lib.rs)、[设置联动图](screens/T08-forecast-kmh-80m.png) |
| T06 列表性能 | `scroll_view` 加按钮行，5 个硬编码站点 | `List` 中临时 200 站滚动顺滑，行状态按 ID 组织而非行内 signal | ❌ 未接 `List`，无 200 站运行、帧/手势延迟或行状态压力证据 | [列表](../../wind-window/src/lib.rs)、[大字滚动图](screens/T10-forecast-accessibility-large-scrolled.png) |
| T07 导航 | signal 路由，模拟器点站进入详情、点返回 | `NavStack` push/pop，iOS 原生边缘右滑返回、列表位置保留 | ❌ 证实自定义显式返回，未实测要求的 `NavStack`、边缘右滑或滚动位置保持 | [交互收据](evidence/BUILDER_AND_SIMULATOR.md)、[详情图](screens/T07-site-detail.png) |
| T08 Tab | 按钮切换两个保留的页面，切高度/单位后回列表 | `nsh/mobile` `TabBar` 或 `Tabs` 可用，切换不丢各页状态 | ❌ 80 m / km/h 联动可见；按钮切换不能代替 `TabBar`/`Tabs`，各页独立状态未完整测 | [设置图](screens/T08-settings.png)、[切换后](screens/T08-forecast-kmh-80m.png)、[测试驱动](../../wind-window/App.test.tsx) |
| T09 Plot | 合成 72 小时×4 高度（含缺测），以范围及估算功率文本呈现 | 4 线×72 点、轴与图例可读、触摸交互有则测，无可见卡顿；另画功率 | ❌ 未用 `Plot` 或功率图；轴/图例/触摸/帧延迟未评估，不能说 NSH 不支持触摸 | [详情图](screens/T07-site-detail.png)、[Plot 文档](https://nsh.dev/docs/elements/plot.md) |
| T10 主题与系统 | `appearance: system`、语义 token、`safe_area()`，Simulator 采集浅/深、大字号 | 深色随系统、安全区和状态栏、中文和德文 ä ö ü ß、系统大字号 | ⚠️ 首屏中文、浅深及无障碍大字/滚动可见；无德文字形独立样例、全页安全区/状态栏、运行中无重启外观切换或 VoiceOver 通过证据 | [主题](../../wind-window/theme.json)、[深色图](screens/T10-forecast-dark.png)、[大字图](screens/T10-forecast-accessibility-large.png) |
| T11 控件/浮层 | 语义 Button 及关于 Sheet，选项为按钮组 | Select、Switch/Toggle、Button、Sheet/Dialog、Toast 各至少一次且评级 | ⚠️ Button 和 Sheet 有交互证据；未用 Select、Switch/Toggle、Toast，不把按钮组计为这些组件 | [组件源码](../../wind-window/src/ui/mod.rs)、[关于 Sheet](screens/T11-about.png)、下方评级 |
| T12 存储/离线 | 设置内存信号，手动切换合成离线快照；查框架存储源码 | 重启保留设置；飞行模式下读取最近成功缓存和离线标记 | ❌ 未接 `Storage`，无成功响应可缓存、重启或飞行模式测试；快照不是缓存 | [快照图](screens/T12-fixture-offline.png)、[0.6.0 Storage](https://docs.rs/crate/nsh-core/0.6.0/source/src/storage.rs) |
| T13 无头/trace | Mac Builder `nsh test`：2 个 Rust 单测 + 3 个 Rust 根 UI 驱动测试 | `cargo test` 涵盖领域和解析；UI 无头并 stub 网络；跑一次 trace | ⚠️ 历史 5/5；无单独 `cargo test` 调用收据、JSON 解析、网络 stub、trace；`.tsx` 测试驱动是约束偏差 | [日志](evidence/BUILDER_AND_SIMULATOR.md)、[测试驱动](../../wind-window/App.test.tsx)、[Testing and Trace](https://nsh.dev/docs/testing-and-trace.md) |
| T14 iOS 真机 | 已取得 simulator `.app`，未取得真机安装链 | Apple Development/免费账号等证书配 profile，签名 IPA、iPhone 安装启动、冷启动/体积/内存 | ⚠️ 真机全未验证；占位 Bundle ID 发布前必须替换；压缩 simulator 下载与安装 tar 不是 IPA。未上传 AppDrop | [打包日志](evidence/BUILDER_AND_SIMULATOR.md)、[官方包装说明](https://nsh.dev/docs/packaging.md) |
| T15 Android 零改动 | Android 标记 Builder 单次项目提交，3 s 失败 | Linux 上零改动 `nsh run --target android`，模拟器截图与逐条 iOS 差异 | ❌ `build_script_failed`；日志没有命令开始和失败根因，无法证明 NSH 命令已执行或同源零改动运行；未补跑，无法比较 | [Android 收据](evidence/BUILDER_AND_SIMULATOR.md) |
| T16 地图 | 官方 native-components 文档，比较 MapKit/Android 原生地图嵌入和语言边界 | 只评估双端 Swift/Kotlin 代码量及纯 Rust 影响 | ✅ **只读评估**：共用 Rust 规格，逐目标注册原生工厂；桥接工作量为估算，不是编译或运行证明 | [地图评估](T16_NATIVE_MAP.md) |
| T17 能力 | 读 0.6.0 Rust 公共 API、capabilities 与生命周期说明 | 盘点定位、远程推送、系统后台刷新，不实现 | ✅ **只读盘点**：有本地通知接口；在核对范围内未找到现成定位/APNs/FCM 及 OS 调度接口；不能据此断言平台完全不能做 | [能力盘点](T17_CAPABILITIES.md) |

## 组件评级（只评实际用法）

| 组件/路径 | 评级 | 依据 |
|---|---|---|
| `text` / `view` / `scroll_view` / `safe_area` | 开箱即用（基础行为） | 原型能渲染、滚动，有安全区容器；视觉仍用最薄 token，不是 `List` 性能结论 |
| `nsh-base` `Button`（含站点行） | 只加 token 样式（按钮行为） | 原生 NSH 语义按钮；补最小触控区、标签、选中/焦点视觉，站点行用自定义布局 |
| `nsh-base` `Sheet` | 只加 token 样式（本例） | 关于面板使用 Sheet 本身和常规受控开关；自定义内容和皮肤，不重新造模态行为 |
| 当前按钮路由、切页、选项组、样本快照 | 要自己补行为（当前替代方案） | 由 app signal/显式点击实现，不证明原 `NavStack`、`Tabs`、`Select` 或存储 API 本身要补行为 |
| `List`、`NavStack`、`TabBar`/`Tabs`、`Plot`、`Select`、Switch/Toggle、Toast | 未评级 | 没有在本 app 中实际使用；文档与浏览器设计稿不计入 |

## 踩坑与约束偏差

- `Button::selected` 需要 `IntoProp<bool>`，不是这里原来传入的泛型 `IntoReactive<bool>`；改为闭包。`surface()` 的不透明返回令 `.child` 不可用；返回明确的 `View`。未修改 NSH。初次两次 Mac Builder 运行在缓存未命中后未生成声明输出并失败；这支持该次流水线的失败顺序，但不单独证明缓存 miss 是代码根因，完整字段见[缓存失败收据](evidence/CACHE_MISS_RECEIPTS.md)。随后因缺 `aarch64-apple-ios-sim` 标准库报 `E0463`，补齐 Apple Rust target 后成功。真实失败和恢复顺序见[收据](evidence/BUILDER_AND_SIMULATOR.md)。
- 官方 `nsh` 和 `nsh-design-guides` 已安装，版本见[技能锁](../../skills-lock.json)。未收录“通读完成早于任何代码”的完整时间证据。应用入口和 UI 是 Rust，无项目 Swift/Kotlin；但 [App.test.tsx](../../wind-window/App.test.tsx) 虽只驱动 Rust 根，仍偏离附件字面的“不写 TSX”，不能隐去。`#![forbid(unsafe_code)]` 在 [lib.rs](../../wind-window/src/lib.rs) 有，独立 [main.rs](../../wind-window/src/main.rs) 未单独声明；NSH check/build 有警告，未取得 `cargo clippy --all-targets` 零 warning 证据。
- 没有可复查的“所有失败项均尝试三种思路”或逐项用时记录；保留已发生的运行/失败，不为了补记录重复 Android 尝试。九张[截图与索引](screens/README.md) 是已有模拟器原图，不是缺失功能的替代证据。

## 更换主办方 API 的改动面

目前 `src/forecast.rs` 直接生成 `Site`/`Forecast` 和功率输出，`src/lib.rs` 直接消费合成 `Source` 与同步结果，所以**不能只加一个实现**。先在 `src/forecast.rs` 拆出与传输无关的领域模型、异步 `WindDataSource` 和错误类型；增加 Open-Meteo 与文件 fixture 适配器及解析测试，调整 `src/lib.rs` 只消费 trait/resource，并接真实失败、缓存和来源/时间戳。`nsh.json` 增加精确 HTTPS 域名白名单，依赖/fixture 与版权署名一并管理。当前未使用 Open-Meteo，不能冒充其数据；接入时在设置放 `Weather data by Open-Meteo.com`，按[使用条款](https://open-meteo.com/en/terms)与[许可](https://open-meteo.com/en/license)标明非商业免费层和 CC BY 4.0。在这个接缝建立并测试后，换主办方 API 的预期范围才是**新增一个 source 实现与 fixture、替换来源配置和署名**；主办方模型/阈值未发布，不承诺零领域变化。

## Go 门槛与分发状态

1. **先做数据纵切**：T03–T05、T12、T13；真实请求和失败分支/取消/缓存可复查，补直接 Cargo/lint 与 trace。没有这条链，静态演示不能证明框架满足需求。
2. **再验证原组件与平台**：T06–T11 补原生导航、图表、列表压力和组件缺口；T02 留受控构建对照。Android 本轮停止于失败，不以再次提交冒充已过；需要下一轮环境具备后重新规划。
3. **独立设备门槛**：T14 需正式 Bundle ID、适用的证书/profile、已授权设备签名与实际安装记录，才有可审查的 IPA、包大小与运行指标。当前 **无签名 IPA，无 AppDrop 上传或安装链接**，不能用 Simulator 包顶替。待 Ato 审核、签名与分发条件查清后再推进；这一报告不是发布授权。

所有变更留在 `SPIKE-NSH`，不合并 `main`。本 PR 供审核 No-Go 证据与后续条件，不是产品发布稿。
