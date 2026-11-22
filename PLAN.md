# HackSTEM Field Safety Assistant — Pure Rust + NSH 架构与实施计划

> **当前状态优先级**：第 4 节列出当前项目结构，第 9 节是当前实现与验证快照，第 8 节记录分阶段路线图。成本与性能的最新结论见 [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md)。

> **核心命题**：*Can I safely perform this task, at this place, at this time?*
> **技术栈**：全 Rust（`Cargo Workspace` + `longbridge/nsh` 0.6.1 原生 UI 框架；目标平台 **iOS 15.0+（主演示）/ Android 8.0 API 26+ / macOS（开发迭代）**，最低系统版本沿用 NSH 默认不提高，不做 Web 端）
> **目标成熟度**：直冲官方 **Level 4（Resilient / Offline Alerting + AI Decision Support）**
> **比赛日期**：2026-12-03（1 天冲刺，面向 Siemens Energy 评委团）
> **核心卖点**：原生 Rust 端侧计算带来的**极高性能、极低资源占用**（无 JS 运行时、无 WebView），配合确定性安全内核 + 多协议 LLM。

---

## 1. 官方需求与评审对齐

### 1.1 两类角色与六个作业场景

| 角色 | 规划视野 | 优先级 | 作业任务 | 最小连续安全窗 | 核心风险约束 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Site Manager** | 未来 7 天 | Critical | Site access and work authorization | 整个计划工作时段 | 雷电、强风、强降水、冰雪、极端温度、低能见度 |
| **Site Manager** | 未来 7 天 | High | Major corrective maintenance | ≥ 5 h | 吊机失稳、风/阵风、雷电、冷热应激、降水、结冰 |
| **Site Manager** | 未来 7 天 | Medium | Crane operation | ≥ 4 h | 吊载失稳、阵风敏感、雷电、低能见度、降水、结冰 |
| **Site Technician** | 未来 24 小时 | Critical | Blade replacement (severe damage/burnout) | ≥ 5 h | 全场最严风速与阵风限制、雷电、降水、结冰、能见度 |
| **Site Technician** | 未来 24 小时 | High | Blade delamination repair | ≥ 3 h | 高空阵风、雷电、降水、湿度/水分、温度（固化条件） |
| **Site Technician** | 未来 24 小时 | Medium | Tower and nacelle inspection / troubleshooting | ≥ 2 h | 雷电、进场强风、坠冰、降水、冷热暴露（最宽松） |

### 1.2 输出模型：风险等级与推荐动作分开

官方要求的输出是三件事：**Risk level + Recommended action + Suitable working window**（slides 第 12 页；brief 4.2 节示例为 `Safety status: Caution` + `Perform the task between 08:00 and 12:00`）。两者在 `crates/core` 中是独立字段：

- `Action`：`Go` / `Delay` / `NoGo`，判定规则写死并覆盖单元测试：
  1. 计划时段内存在满足连续时长的安全窗口 → **Go**（并给出该窗口）；
  2. 计划时段不行，但规划视野（Technician 24h / Manager 7d）内存在窗口 → **Delay**（给出最早窗口）；
  3. 整个视野内都没有窗口 → **NoGo**（给出主要阻断因子和预计改善时间，如有）。
- **变量级警戒带**：`tasks.toml` 中每个变量配置绝对值 `(warn, limit)`，不用统一百分比（百分比在温度、雷电、湿度上会失真）。例如风 8.5 / 10.0 m/s、阵风 10.5 / 12.0 m/s、雷电 2.0 / 5.0 %、降水 0.5 / 1.0 mm/h、温度 7.0 / 5.0 °C、湿度 88 / 95 %。当天官方只给 `limit` 时，按物理量用默认缓冲推出 `warn`：风 −1.5 m/s、温度 +2 °C、雷电取 limit 的 50 %、湿度 −5 个百分点。
- `RiskLevel`：`Low` / `Caution` / `High`，任务级判定：
  - **High**：`Action == NoGo`。
  - **Caution**（满足任一条，原因写入解释）：
    1. `Action == Delay`，或计划时段只能压缩到其中一个子窗口作业（对齐 brief 4.2 示例：08–12 可作业但 14:00 后雷电升高，状态为 Caution）；
    2. 推荐窗口内任一变量落入 warn 带；
    3. 推荐窗口结束后 2 h 内出现超限（撤离缓冲不足）；
    4. 使用的离线缓存超过新鲜度阈值（默认 6 h，可配置）。
  - **Low**：计划时段全段达标、无变量进入 warn 带、窗口后 2 h 内无超限、数据新鲜。
- `Site access` 任务的“连续时长”即整个计划时段长度。
- Presentation PDF 第 20 页和 workshop transcript 都将示例温度阈值写为 **2 m 温度 > −5 °C**；`config/tasks.toml` 当前 delamination 示例却配置为 **> 5 °C**。这是来源与配置间尚未解决的差异，不能把任一值当作主办方最终阈值；比赛当天应以主办方正式任务阈值为准。PDF 示例的其他值为风 < 10 m/s、阵风 < 12 m/s、雷电概率 < 5%、降水 < 1 mm/h、相对湿度 < 95%。

### 1.3 评委 6 项评分标准与本方案的对应设计

1. **Innovation & Creativity**：确定性安全内核 + LLM 意图解析/解释的 What-if 推演 + 离线预置告警与模拟 SMS 兜底。
2. **Technical Feasibility**：全 Rust 单代码库，NSH 原生编译到 iOS（UIKit）/ Android（原生 View）/ macOS（AppKit），核心逻辑与 UI 解耦，4 个月可演进为生产 MVP。
3. **Cost & Scalability**：以性能为卖点——Rust App 不链接 QuickJS、无 WebView，安装包体积、内存、冷启动、整周评估耗时都给出**实测数字**（见第 7 节）；规则与窗口计算全部端侧完成，LLM 只在解释/追问时按需调用。
4. **User Experience**：Mobile-First，3 秒内看懂结论；弱网缓存与离线降级；EN / DE / ES 三语。
5. **Safety & Business Impact**：按任务精细化窗口查找减少空等，雷电/阵风硬红线保障人身安全。
6. **Pitch & Vision**：覆盖 4 项官方交付物（可运行原型、User Journey、技术架构说明、规模化部署方案）。

---

## 2. 比赛当天“缺失项”审查与一键替换策略

所有比赛当天才公布、或我们手上没有的外部依赖，全部通过 **Rust Trait + 编译期嵌入的配置文件** 解耦。

> **配置加载方式**：iOS/Android 运行时没有项目目录可读，`config/*.toml` 通过 `include_str!` 编译进二进制（或作为 NSH asset 打包）。改配置**不改代码**，但需重新 `nsh run`（秒级增量编译）。

| 序号 | 当天才给 / 暂缺项 | 赛前替代方案 | 比赛当天替换方式 |
| :--- | :--- | :--- | :--- |
| 1 | **MyWeather&Energy API**：endpoint、鉴权、变量 ID（官方文档只给了 `[API_ENDPOINT]` 占位的 Python 示例） | **Open-Meteo** 逐小时预报 + 内置 **Hardegsen 离线演示 Fixture**（含 14:00 后雷电突增场景）；按 PDF 示例的请求格式预写 `MyWeatherEnergyProvider` 骨架 | 在 `config/providers.toml` 填入 endpoint、鉴权头和变量 ID 映射，切换 `provider = "my_weather_energy"`；若响应结构与预期不同，只改 `my_weather_energy.rs` 的 `parse` |
| 2 | **6 个任务的官方阈值** | `config/tasks.toml`，以 slides 第 20 页为基准补全 6 个任务的工程默认值 | 改 `config/tasks.toml` 数值 |
| 3 | **官方风场经纬度与评估时段** | `config/sites.toml` 预置 Hardegsen (`51.65°N, 9.83°E`, `Europe/Berlin`)、北海海上风场、西班牙陆上风场；UI 支持手动输入经纬度 | 更新 `config/sites.toml` 或界面输入 |
| 4 | **AI 模型与额度**（官方明确不提供） | 4 种云端协议适配器（填 `base_url` / `api_key` / `model`）+ 纯 Rust 离线确定性解释器兜底；演示用我们自己的 Key | 设置页或配置文件填入 |
| 5 | **告警触达通道**（官方不要求真实电信网关） | 见第 5 节：应用内告警 + 离线预置告警 + 模拟 Site Alert Service（SMS / 广播） | 生产替换为真实推送 / 短信 / 卫星短信网关 |
| 6 | **多语言文案** | NSH 内置 i18n（rust-i18n 文件格式，`t!` 宏），`crates/app/locales/{en,de,es}.toml` | 补充语种文件即可 |

### 2.1 MyWeather&Energy 已知请求格式（brief 10.4 节 Python 示例）

```text
POST [API_ENDPOINT]
Content-Type: application/json
{
  "from": <epoch 毫秒>,
  "to":   <epoch 毫秒>,
  "coordinates": [{"lat": 52.27, "lon": 8.444}],   // 数组：一次请求可带多个站点
  "variables": []                                   // 空数组 = 全部变量；当天给出变量 ID
}
→ JSON（或 CSV）
```

据此 `config/providers.toml` 预留：

```toml
[my_weather_energy]
endpoint = ""                 # 当天填入
auth_header = ""              # 如 "Authorization" / "x-api-key"，当天确认
auth_value = "${MWE_API_KEY}"
time_unit = "epoch_ms"
[my_weather_energy.variables] # 统一字段名 -> 官方变量 ID（当天填）
wind_speed_ms = ""
wind_gust_ms = ""
lightning_probability_pct = ""
precipitation_mm_h = ""
temperature_2m_c = ""
relative_humidity_pct = ""
visibility_m = ""
[my_weather_energy.units]     # 单位换算系数，避免 km/h 与 m/s 混用
wind = "m/s"
```

### 2.2 Open-Meteo 替代源的注意点（已实测 Hardegsen）

- **单位**：Open-Meteo 风速默认是 **km/h**，请求必须带 `wind_speed_unit=ms`，否则与 m/s 阈值比较会全错。
- **时区**：请求带 `timezone=Europe/Berlin`（取自 `sites.toml`）；core 内部统一用站点本地时间计算窗口与跨午夜。
- **雷电**：
  - 优先使用 `models=icon_d2` 的 `lightning_potential`（DWD ICON-D2 雷电潜势指数 LPI，单位 J/kg，覆盖德国，实测可用）。它衡量的是电荷分离潜能，**不是概率**；严格的概率需要集合预报或经观测校准。这里只做保守的启发式分段映射，结果标记 `is_estimated = true`，UI 与 Pitch 明确说明，比赛当天切换到官方的真实雷电概率。分段表放在 `config/providers.toml`，可调：

    | LPI (J/kg) | 估算概率 | 含义 |
    | :--- | :--- | :--- |
    | 0 | 0 % | 无对流充电潜能 |
    | (0, 1) | 1–4 %（线性） | 弱潜能，低于 5 % 红线 |
    | [1, 3) | 5–15 % | 跨过 5 % 阈值 |
    | [3, 8) | 15–35 % | 中等雷电风险 |
    | [8, 15) | 35–60 % | 较强雷暴 |
    | [15, 30) | 60–85 % | 强对流 |
    | ≥ 30 | 85–95 %（封顶 95 %） | 极端对流 |

    （分档参考 DWD 业务图常用的 1/3/8/15/30 J/kg 档位，未经我们独立核实，仅作工程默认值。）
  - ICON-D2 只有约 48 h 视野；Manager 的 7 天视图在 48 h 之后回退到 `weather_code`（WMO 95/96/99 雷暴）+ `cape` 合成估算。
- 其余变量直接可取：`wind_speed_10m`、`wind_gusts_10m`、`precipitation`、`temperature_2m`、`relative_humidity_2m`、`visibility`、`snowfall`、`weather_code`、`cape`。

---

## 3. 多协议 AI 适配层（填 URL / Key / Model 即通）

```toml
[ai]
protocol = "openai_chat" # openai_chat | openai_responses | anthropic | gemini | offline
base_url = "https://api.openai.com/v1"
api_key  = "${AI_API_KEY}"
model    = "<model-id>"
timeout_secs = 20
```

| 协议枚举 | 请求形态 | 鉴权方式 | 典型兼容服务 |
| :--- | :--- | :--- | :--- |
| `openai_chat` | `POST {base_url}/chat/completions` | `Authorization: Bearer <key>` | OpenAI、DeepSeek、OpenRouter、Groq、vLLM、各类中转 |
| `openai_responses` | `POST {base_url}/responses` | `Authorization: Bearer <key>` | OpenAI Responses API 及兼容网关 |
| `anthropic` | `POST {base_url}/messages`（`system` + `messages` + `max_tokens`） | `x-api-key` + `anthropic-version: 2023-06-01` | Anthropic 官方及兼容代理 |
| `gemini` | `POST {base_url}/models/{model}:generateContent` | `x-goog-api-key` | Google Gemini API |
| `offline`（自动降级） | 纯 Rust 本地模板与归因引擎 | 无 | 断网、超时、模拟离线时自动接管 |

**适配器只做纯函数**：每个协议实现 `build_request(&Prompt) -> HttpRequest` 与 `parse_response(&[u8]) -> Result<String>`，真正的网络 IO 统一由 app 层通过 NSH 的 `fetch` 执行（见 4.1 节）。四种协议共用同一套 Prompt 和 JSON 输出约定，不依赖各家不同的 tool-calling 格式；全部非流式，每个协议约 60–80 行。

保留原生协议而不只做 OpenAI 兼容层的理由：Anthropic 虽然有官方 OpenAI SDK 兼容端点，但原生 `/v1/messages` 是主路径，功能也最全；部分网关只暴露 `/responses`，字段与 Chat Completions 不同；Gemini 原生 `generateContent` 支持 `responseMimeType: "application/json"`，输出意图 JSON 更稳。

### 3.1 AI 的三个职责（Deterministic Core + LLM）

1. **意图解析（What-if 的关键一步）**：用户的自由文本（如 “Can I move this to Wednesday?”）→ LLM 按固定 JSON Schema 输出结构化意图：

   ```json
   {"intent": "reschedule" | "earliest_window" | "chain_tasks" | "explain",
    "task": "blade_delamination_repair", "site": "hardegsen",
    "target_day": "2026-12-09", "second_task": null}
   ```

   Rust 端严格校验（serde + 枚举），校验失败则回退到快捷芯片的选择 UI。**LLM 不做任何阈值判断或窗口计算。**
2. **确定性求解**：`crates/core::what_if` 根据意图算出 `WhatIfResult`（窗口、阻断因子、余量）。
3. **角色化解释**：把 `AssessmentReport` / `WhatIfResult`、角色、语言注入 Prompt，生成 What / Why / Who / When-to-improve 的简明建议（Manager 偏排班，Technician 偏现场安全）。

断网、超时或 JSON 不合法时，`OfflineAdvisor` 输出同结构的结论（意图解析退化为快捷芯片），保证**永不白屏、永不报错**。

---

## 4. 纯 Rust + NSH 0.6.1 项目结构

```text
HackSTEM-7/
├── Cargo.toml                      # Cargo Workspace (edition 2024)
├── PLAN.md
├── config/                         # 通过 include_str! 编译进 app
│   ├── app.toml                    # 默认数据源、AI 协议、缓存策略
│   ├── providers.toml              # MyWeather&Energy endpoint / 鉴权 / 变量 ID 映射 / 单位
│   ├── sites.toml                  # 风场清单（经纬度 + 时区）
│   └── tasks.toml                  # 2 角色 × 6 任务的阈值与连续窗口
├── fixtures/
│   ├── hardegsen_demo.json         # 离线演示数据（上午安全、14:00 后雷电升高）
│   ├── sample_cases.json           # check-cases CLI 的确定性回归用例
│   ├── ai_eval/                    # 18 dev + 8 blind 评测项及结果汇总
│   └── ai_replays/                 # 真实脱敏记录与合成协议样例
└── crates/
    ├── core/                       # 纯 Rust 领域与决策引擎（无 UI / 无网络 / 无 IO）
    │   └── src/
    │       ├── model.rs            # Role, TaskId, Site, HourlyWeather, RiskLevel, Action
    │       ├── config.rs           # toml 解析与校验
    │       ├── evaluator.rs        # 逐小时判定 + 连续窗口搜索 + 余量评分 + Go/Delay/NoGo 规则
    │       ├── what_if.rs          # 改期 / 最早窗口 / 单人双任务串联
    │       ├── intent.rs           # LLM 意图 JSON 的类型与校验
    │       ├── offline_intent.rs   # 离线自然语言意图解析
    │       ├── planner.rs          # 多任务/多班组周计划
    │       ├── tools.rs            # Copilot 确定性工具及输出格式
    │       ├── tool_types.rs       # 工具卡片与执行记录类型
    │       ├── agent.rs            # Agent 回合驱动、提示与 grounding 安全闸门
    │       ├── cache.rs            # 缓存新鲜度与降级状态计算（纯逻辑）
    │       ├── alerts.rs           # 告警时间线与角色化文案
    │       ├── briefing.rs         # 基于本地缓存的每日简报
    │       ├── sms.rs              # ≤160 字符应急 SMS 编码器
    │       └── offline_advisor.rs  # 多语言确定性解释器
    ├── providers/                  # 纯函数适配器：构造请求 + 解析响应，不做 IO
    │   └── src/
    │       ├── http.rs             # HTTP 请求/响应数据类型
    │       ├── error.rs            # provider 错误类型
    │       ├── weather/
    │       │   ├── mod.rs          # WeatherProvider trait
    │       │   ├── open_meteo.rs   # 含风速单位转换、ICON-D2 LPI 映射与回退
    │       │   ├── fixture.rs      # 离线演示 forecast provider
    │       │   └── my_weather_energy.rs # MyWeather&Energy 请求与响应映射
    │       └── ai/
    │           ├── mod.rs          # AiProtocol trait + AiConfig
    │           ├── openai_chat.rs
    │           ├── openai_responses.rs
    │           ├── anthropic.rs
    │           ├── gemini.rs
    │           ├── tools.rs        # 多协议工具调用编码/解析
    │           └── prompt.rs       # 意图解析与角色化解释 Prompt
    ├── devtools/                   # 本地 API mock、探测与用例回归工具
    │   └── src/
    │       ├── mwe_mock.rs         # MyWeather&Energy API mock
    │       ├── mwe_probe.rs        # API 样例探测与映射建议
    │       ├── thresholds_import.rs # 阈值导入与 deeplink 生成
    │       ├── llm_mock.rs         # 本地 LLM 协议 mock
    │       └── check_cases.rs      # 确定性案例批量检查
    └── app/                        # NSH 0.6.1 原生 UI（iOS / Android / macOS）
        ├── Cargo.toml
        ├── locales/                # NSH 要求放在 app crate 的 Cargo.toml 旁边
        │   ├── en.toml
        │   ├── de.toml
        │   └── es.toml
        ├── src/
        │   ├── lib.rs              # NSH Root / App
        │   ├── main.rs             # macOS 本地预览入口
        │   ├── net.rs              # 执行 providers 构造的请求
        │   ├── store.rs            # 用 NSH storage 持久化预报缓存与设置
        │   ├── state.rs            # 响应式状态与安全评估协调
        │   ├── deeplink.rs         # 配置、页面与演示 deeplink
        │   ├── ios_notif.rs        # iOS 本地定时通知
        │   ├── ui/                 # 统一主题、控件、图标与动效封装
        │   └── views/              # top_bar, decision, windows, assistant, alerts, settings
        └── tests/                  # nsh-testing 无头 UI 测试（cargo test）
```

### 4.1 NSH 0.6.1 使用要点（已对照 nsh.dev 文档）

- **网络**：iOS/Android 上必须用 NSH 的 `fetch`（底层是 NSURLSession / HttpURLConnection），在 task 或 `resource` 里 await；不引入 reqwest/tokio。providers 保持纯函数，便于单测和替换。
- **i18n**：`crates/app/locales/` 下放 rust-i18n 格式文件，用 NSH 的 `t!` 和 `set_locale` 实现运行时切换。`nsh-i18n` crate 只是数字/日期格式化的 CLDR 数据，不是翻译 API。
- **Tab 栏**：系统 TabBar 在 `nsh/mobile`（仅 iOS/Android）；macOS 预览用自绘底部 Tab 作为回退。
- **测试**：`nsh_testing::Headless` 跑在 `cargo test` 里，不需要 QuickJS。
- **系统通知**：`nsh_core::prelude` 提供 `request_notification_permission` / `show_notification` / `close_notification` / `set_badge` / `next_notification_press`；iOS 走 Notification Center，Android 需允许 `notifications` 能力（`nsh package` 会自动写入 `POST_NOTIFICATIONS`）。`Notification` 只有 `id/title/body/silent/sound`，**没有定时触发字段**，只能立即弹出。macOS 上在 `nsh run` 的未打包宿主中不可用，需用签名的 app bundle 测试。
- **独立打包的 App 没有 host channel**（只有嵌入原生宿主时才有），所以 iOS 后台定时通知在 `crates/app/src/ios_notif.rs` 用 `#[cfg(target_os = "ios")]` + `objc2-user-notifications 0.3.2` 直接调用 `UNUserNotificationCenter`（零 `unsafe`）。
- **能力配置**：因用户需在比赛当天自由填写任意 AI `base_url` 与官方 `MyWeather&Energy` endpoint，`nsh.json` 省略 `capabilities` 白名单（NSH 默认放行 HTTPS `fetch` 与 `notifications`，同时继续限制 sockets/host/webview.input）。
- **Phase 0 实测结论（2026-11-20 已验证）**：
  - **已通过**：`nsh 0.6.1 (2f51d86)` 安装成功；`fetch`（已实测 Open-Meteo Hardegsen 返回 `m/s` 与 `icon_d2` `lightning_potential` J/kg）、`Storage`（5 MB 配额）、`t!` + `set_locale`（`locales/{en,de,es}.toml` 自动编译为 `translations.json`）、`nsh_core::mobile::tab_bar`、`show_notification`、`objc2-user-notifications`（`UNCalendarNotificationTrigger` + `removePendingNotificationRequestsWithIdentifiers` 在 `ios-simulator` 打包中成功链接 `UserNotifications.framework`）全部通过。
  - **全平台模拟器实机验收已全部通过**：
    - **iOS**：已安装 `iOS 27.2 (24B8117)` Simulator Runtime，在 **iPhone 18 Pro**（1206×2622，非 Pro Max）完成 `nsh package crates/app --target ios-simulator` 安装运行及亮/暗双色截图视觉验收；最低系统版本保持 NSH 默认 **iOS 15.0+**。
    - **Android**：已安装 `android-commandlinetools`、`platforms;android-35`、`build-tools;35.0.1`、`platform-tools`、`emulator`、`ndk;30.0.16248370`、`system-images;android-35;google_apis;arm64-v8a` 及 `system-images;android-26;google_apis;arm64-v8a`；完成 `hackstem-api35`（Pixel 8 / Android 15）亮/暗双色截图验收与 `hackstem-api26`（Android 8.0 / API 26）最低版本兼容性冒烟测试（0 崩溃）；`AndroidManifest.xml` 实测 `minSdkVersion=26`、`targetSdkVersion=35`、`POST_NOTIFICATIONS` 已声明。
    - **无头测试注意点**：`Headless` 默认 `Os::Ios` + `tab_bar: true`，原生 `TabBar` 不接受无头点击事件，无头切换 Tab 测试传 `Os::MacOs`；`Locale::parse` 直接返回 `Option<Locale>`。

---

## 5. 告警与弱网韧性设计（Level 4）

官方要求（brief 5.4 节）：*展示告警如何到达用户；可考虑应用通知、fallback 逻辑或模拟 SMS / 广播；不需要真实电信实现。* 我们把告警分成三层，逻辑上自洽：

1. **在线：实时告警**。拉取新预报后由 `core::alerts` 重算，变化即弹出 App 内强告警横幅，并通过 NSH `show_notification` 发出系统通知。
2. **离线：预置告警（Pre-armed alerts）**。在线时就把未来 24 h / 7 d 的告警时间线（如“14:00 雷电概率超阈值”）算好并随缓存保存。断网后 App 按本地时钟照常倒计时，到点时在前台用横幅加 `show_notification` 触发，界面标明“基于 X 小时前的缓存预报”。这是**手机端真正能离线工作**的部分。
   - **P1（iOS 加分项）**：把预置告警通过 `objc2-user-notifications` 提交给 `UNUserNotificationCenter`（`UNCalendarNotificationTrigger`），App 挂起或被杀后也能离线定时弹出。每次刷新预报时先撤销旧的计划通知，再重新提交。
   - **Android 后台定时**（AlarmManager / WorkManager）需要注册 Manifest 组件，列入 Incubathon MVP 路线图，比赛中不做。
3. **手机完全失联：模拟 Site Alert Service**。现实中 SMS / 广播必须由服务端发出。演示时在 Tab 4 内用同一个 `core::alerts` + `core::sms` 模拟“风场告警服务”的发件箱，明确标注为**服务端角色的模拟**。展示的报文如：
   `[SAFE-ALERT] Hardegsen | Blade Repair: DELAY | Safe 08-12 | Lightning >5% after 14h`
   因为 core 无 IO、可移植，生产时同一个 crate 可原样放到服务端运行。

---

## 6. Mobile-First 界面与交互设计

1. **顶部紧凑状态栏**：风场选择器（`Hardegsen · 51.65°N, 9.83°E`）；角色分段器（`Technician · 24h` / `Manager · 7d`）；网络模式胶囊（`Online` / `Cached Offline` / `SMS Fallback`）；语言切换 `EN / DE / ES`。
2. **Tab 1 — Decision**：
   - 任务选择 + 计划时段选择；
   - **结论卡**：`Action` 大徽章（GO / DELAY / NO-GO）+ `RiskLevel` 小标签（Low / Caution / High）+ 推荐窗口 + 一句话动作；
   - AI 解读卡（标注来源：云端模型名 / Offline）；
   - 风险因子状态条（只展示与当前任务相关的变量，显示当前值、阈值与余量）。
3. **Tab 2 — Windows**：Technician 看 24 h 逐小时条带，点击红/黄小时显示违例项（`14:00 · Lightning 18% > 5%`）；Manager 看 7 天每日最佳窗口矩阵。
4. **Tab 3 — Assistant**：3 个快捷芯片（*Move to tomorrow?* / *Two tasks tomorrow?* / *Earliest safe window?*）+ 自由提问。自由提问走第 3.1 节的“意图解析 → 确定性求解 → 解释”链路。
5. **Tab 4 — Alerts & Resilience**：按角色过滤的告警流；缓存时间与剩余可离线评估小时数；预置告警时间线；模拟 Site Alert Service 发件箱。
6. **Settings**：天气源切换（`Open-Meteo` / `Hardegsen Fixture` / `MyWeather&Energy`）；AI 协议表单 + 测试连接；`Simulate Offline` 开关。

---

## 7. 性能指标（Pitch 卖点，用实测数字说话）

以下全部为本仓库在 Apple M5（16 GB RAM）上于 2026-11-20 实测得到的数据：

- **iOS 真机（iPhone 15 Pro，v2 UI，`main` fb855e4，Apple Development 签名）**——Pitch 首选数据：
  - `.ipa` 体积 **10.7 MB**（解压后 `.app` 29 MB）。
  - 冷启动：`xcrun devicectl device process launch --terminate-existing` 3 次 **520 / 470 / 474 ms**（含 USB 往返开销，App 自身启动更短）。
  - 内存：Instruments Activity Monitor `memory-physical-footprint` **16–17 MiB**（判定页前台稳态；含共享库的 Real Memory 为 55 MiB，不作对外口径）。
- **远程验收（`scripts/verify.sh`，v2 UI，963da3c）**：iOS 模拟器（Devin，iPhone 18 Pro / iOS 27.0）启动 441 ms、`footprint` 21 MB；Android 15 arm64（Oracle redroid）启动 318 ms、TOTAL PSS 164 MB、单 ABI APK 44 MB。

- **iOS（iPhone 18 Pro，iOS 27.2 Simulator，最低支持 iOS 15.0+）**：
  - `.app` 体积：未压缩 **28 MB**，ZIP 压缩后（近似 `.ipa` 分发体积）**9.7 MB**（链接 `UserNotifications.framework`，无 QuickJS / 无 WebView）。
  - 冷启动耗时：`xcrun simctl launch` 3 次均值 **244.0 ms**（228.6 / 244.4 / 259.0 ms）。
  - 常驻物理内存（`footprint` 前台渲染稳态）：**22–26 MB**（峰值 **26 MB**）。
- **Android（Pixel 8 模拟器，最低支持 Android 8.0 API 26+）**：
  - `.apk` 体积（双 ABI `arm64-v8a` + `armeabi-v7a`，16 KB 页对齐未压缩 `.so`）：**69 MB（72,671,840 bytes）**；其中 `classes.dex` 仅 **510 KB**、`lib/arm64-v8a/libnsh.so` 41.5 MB、`lib/armeabi-v7a/libnsh.so` 27.5 MB。
  - **Android 15（API 35，`hackstem-api35`）**：冷启动 `am start -W TotalTime` 3 次均值 **283.7 ms**（344 / 266 / 241 ms；增量重装后实测 167 ms）；常驻内存 `dumpsys meminfo` **TOTAL PSS 44.4 MB**（Native Heap **13.1 MB**，Dalvik Heap **1.79 MB**）。
  - **Android 8.0（API 26，`hackstem-api26` 最低版本冒烟）**：冷启动 `TotalTime` **88 ms**；常驻内存 **TOTAL PSS 42.3 MB**；`logcat` 零崩溃。
- **macOS（开发预览）**：`.app` 体积 **31 MB**。
- **核心端侧计算与离线缓存**：
  - 全量安全评估耗时（`evaluator::evaluate` 覆盖全部 6 任务 × 7 天 × 168 小时，100 次均值，`crates/providers/tests/end_to_end_tests.rs`）：Release **167.4 µs（0.17 ms）**，Debug **1,116.8 µs（1.12 ms）**。
  - 单次 7 天（168 h）预报缓存体积：JSON 序列化 **56,128 bytes（54.8 KB）**，支持完整 168 小时离线评估（仅占 NSH 5 MB Storage 配额约 1.1%）。

---

## 8. 分阶段执行路线图

### Phase 0：NSH 0.6.1 环境验证（最先做）
- 安装 `nsh` CLI，`nsh init --template rust`，在 iOS 模拟器、Android 模拟器、macOS 跑通 Hello。
- 验证 `fetch`（请求 Open-Meteo）、storage 读写、`t!` 运行时切换语言、`nsh/mobile` TabBar、`show_notification`（iOS 模拟器 + Android 模拟器）。
- 验证 `objc2-user-notifications` 能否在 NSH 独立打包的 iOS App 中提交定时通知（决定 P1 是否可做）。
- 任何一项不通，先记录下来，再决定补丁或绕行方案。

### Phase 1：确定性安全内核
- Workspace、`config/*.toml`、`fixtures/hardegsen_demo.json`。
- `crates/core`：模型、阈值判定、连续窗口搜索、RiskLevel / Action 判定规则、What-if 求解、意图校验、告警时间线、SMS 编码、离线解释器。
- 单元测试：6 个任务、跨午夜、时区、雷电突增、刚好凑足 N 小时、Go / Delay / NoGo 三分支、Caution 的 4 条触发条件、warn 默认缓冲推导、LPI 分段映射。

### Phase 2：适配器层
- `OpenMeteoProvider`（m/s、时区、ICON-D2 LPI 映射与 48 h 后回退）、`FixtureProvider`、`MyWeatherEnergyProvider` 骨架（按 brief 10.4 请求格式）。
- 4 种 AI 协议的请求构造与响应解析 + 超时降级；意图解析 Prompt 与 JSON 校验。
- 用按官方格式合成的响应样本做解析单测，拿到 key 后再录制真模型响应。

### Phase 3：NSH 原生界面
- 顶部栏、4 个 Tab、Settings、三语切换。
- `nsh-testing` 无头测试；在 iOS 模拟器（主）与 Android 模拟器上完成视觉与交互验收。
- 采集第 7 节的性能数字。

### Phase 4：比赛当天（2026-12-03）切换清单
1. **接入官方 API**：在 `config/providers.toml` 填入 endpoint、鉴权和变量 ID 映射，核对单位与时间格式。目标 15 分钟，预留 1 小时应对响应结构差异（只改 `parse`）。
2. **更新阈值与风场**：替换 `config/tasks.toml`、`config/sites.toml`，重新 `nsh run`。
3. **验证官方测试用例**：逐一跑通 Manager（7 天）与 Technician（24 小时），核对窗口与解释一致。
4. **Pitch 演示流**：在线查询 → What-if 自由提问 → 一键模拟断网（缓存 + 预置告警继续工作）→ 模拟 SMS → 切换 DE/ES → 展示性能实测数字。

---

## 9. 赛前准备阶段进展（`docs/NEXT_PHASE.md` P0 → P1）

| 工作包 | 状态 | 关键交付与验证 |
| :--- | :--- | :--- |
| **P0-0 主办方 API 无缝切换准备** | ✅ 已完成 | 新增独立开发工具 crate `crates/devtools`（不进 App 依赖），提供 `mwe-mock`（支持 `rows`/`columns`/`nested`/`csv`、`epoch_ms`/`epoch_s`/`iso`/`iso_offset`、不透明及数字变量 ID、全变量单位换算与 6 种故障注入）、`mwe-probe`（自动探测并输出 TOML + `fieldsafety://config?mwe=...` deeplink）、`thresholds-import`（CSV/JSON 阈值导入 + `extra.<var>` + 自定义任务 + `?tasks=...` deeplink）及 `scripts/day-of.md` 15 分钟演练清单。加固 `MyWeatherEnergyProvider`（`nested`、可配 `timestamp_field`、全变量单位、数字 ID、数据缺口不中断整次解析）；App 默认走 MWE 路径，MWE 请求/解析失败时自动降级请求 Open-Meteo，再失败才回退本地缓存或演示预报；顶部状态栏三语实时展示生效数据源（如 `Open-Meteo (fallback)` / `Ersatz` / `respaldo`），仅在明确设备断网时才显示 `Network unavailable`。 |
| **P0-C 离线意图解析升级** | ✅ 已完成 | 新增 `crates/core/src/offline_intent.rs` 并接入 `crates/app/src/state.rs`，支持 EN/DE/ES 星期几（含“从周二挪到周三”目标日优先）、“后天”“下周”、动态站点与运行时任务列表（含自定义任务）及双任务串联；助手页快捷问题替换为 brief 6.1 三道原题（EN/DE/ES 三语），点击直接走确定性 Copilot 工具链路并在三语断网下全部端到端通过。 |
| **P0-A Safety Copilot（工具调用 Agent）** | ✅ 已完成 | 4 个子模块集成落地：`crates/core/src/tools.rs`（7 个纯函数确定性工具：`assess_task`、`find_windows`、`plan_week`、`compare_sites`、`hourly_conditions`、`task_requirements`、`safety_guidance`，支持自定义任务、额外变量与缺失数据标记）、`crates/providers/src/ai/`（4 种协议 OpenAI Chat / Responses / Anthropic / Gemini 的纯函数 tool calling 请求构造与响应/token 解析）、`crates/core/src/agent.rs`（最多 4 轮工具调用循环、最近 6 轮多轮上下文继承、单次超时降级、用户输入数据隔离及严格数字/时间/结论防编造校验 `validate_grounding`）、`crates/app/src/views/assistant.rs`（对齐 NSH 官方 Gallery `AI Chat` 组件：`virtual_list`、`TextView` Markdown、`Collapsible` 弹簧展开工具卡片、一体化胶囊输入栏与柔和语义结论徽章，清除卡片及逐小时列表左侧彩色竖条）。 |
| **P0-B 内置 AI Provider 与真模型验证** | ✅ 真模型验证通过（2026-11-22） | 真模型 `gpt-5.6-sol`（OpenAI 兼容接口，`reasoning_effort = "low"`）跑 10 道标准题，两轮完整运行均 10/10 通过（工具调用、防编造校验、无离线降级）；平均延迟 6.3–6.6 s，每题输入约 15.3k tokens（大部分命中缓存）、输出约 140。脱敏录制见 `fixtures/ai_replays/standard_10_recorded.json`，测量见 `docs/DEPLOYMENT.md`。同时重写 Copilot 系统提示（先结论、再依据〈数值/限值/时间〉、再行动；≤80 词；按问题选工具；预报覆盖不到时如实说明），`assess_task` 新增所问时段的逐项证据 `planned_period_findings`、预报覆盖范围与星期名；防编造校验允许复述用户问题中的数字；思考强度由 `config/app.toml` 统一配置。 |
| **P0-B2 Copilot 安全闸门与评测集** | ✅ 已完成（2026-11-22） | 预加载“今日当前任务评估 + 7 天日期表 + 当前时刻”放在提示末尾（静态规则在前，便于前缀缓存）；判定行由 Rust 从 `assess_task` 生成（窄窗口写明“仅 08–14”，预报不覆盖写“无预报”，超出角色规划视野写明），模型不写判定；模型声明的 `RECOMMEND` 窗口由 Rust 逐个复核为 go，否则降级；无已复核窗口且判定全为 wait/no-go 时，“可以开工”类措辞（英/德/西，含否定与疑问词保护）降级；历史只回放工具摘要；`planned_period_findings` 增加 `margin_to_limit`/`over_limit_by`，`find_windows` 报告预报覆盖、跳过已过去的小时并标注规划视野。评测集 `fixtures/ai_eval/questions.json`（18 dev + 8 blind，红线题跑 3 次，危险时段由测试对照引擎）：`gpt-5.6-sol` dev 23/26→26/26、blind 11/14→12/12，放宽判定 5→0，平均延迟 8.1 s→5.4–7.2 s；sol/luna/terra 三者无显著差异，按价格定。详见 `docs/DEPLOYMENT.md`。 |
| **P0-D 经理周计划** | ✅ 已完成 | `crates/core/src/planner.rs` 实现确定性贪心排班（Critical > High > Medium 优先级、多班组无冲突窗口、未排期明确原因）；`crates/app/src/views/windows.rs` 经理 7 天视图顶部新增“本周计划 / This Week's Plan”卡片（支持 1/2/3 班组即时重排、EN/DE/ES 三语班组单复数准确区分、按天展示任务/优先级/窗口/班组徽章/未排期原因，点击“为什么”直跳 Safety Copilot 调用 `plan_week` 解释）。 |
| **P1-E 按角色区分告警** | ✅ 已完成 | `crates/core/src/alerts.rs` 新增 `RoleAlertCopy`、`format_role_alert_copy` 与 `generate_role_aware_alert_timeline`（三语确定性模板：技术员“立即下撤”，经理“改期任务，影响 N 名技术员”且经理徽章支持三语班组单复数）；`crates/providers/src/ai/prompt.rs` 新增 `build_alert_polish_prompt`；`crates/app` 接入告警页角色区分与可选在线防幻觉润色，保留同时间戳合并原因。 |
| **P1-F 06:00 离线每日简报** | ✅ 已完成 | `crates/core/src/briefing.rs` 基于本地缓存生成每日 06:00 简报（技术员“今天能不能干”、经理“本周计划状态/变化”及 7 天预置日程），`crates/app/src/ios_notif.rs` 新增 `sync_daily_briefing_notifications` 预置 iOS 06:00 本地定时通知，告警页新增离线每日简报卡片。 |
| **P1-G `check-cases` 用例批量检查** | ✅ 已完成 | `crates/devtools` 新增 `check-cases` CLI 与 `fixtures/sample_cases.json`（8/8 实测全绿），支持自定义 `--forecast`/`--tasks`/`--sites`、Markdown 对照表与 JSON 输出、详细不一致诊断及失败非零退出码。 |
| **P1-H 部署与成本方案** | 部署方案完成；真模型使用量已实测；具体模型费用待选定 endpoint 定价 | `docs/DEPLOYMENT.md` 记录真模型均值约 15,300 input / 140 output tokens、6.3–6.6 s（安全闸门评测 5.4–7.5 s）。旧合成估算 2,834.1 tokens/次、€0.43 / €2.37 仅保留为历史对比，不能用于 pitch。成本须按选定 endpoint 的 input/output 与缓存价重新计算。 |
| **C1–C3 清理、格式化与 NSH 官方组件迁移** | ✅ 已完成（Android + iOS 验收通过） | C1 清理全部 45 个 `t3/*` 历史分支与工作目录；C2 完成全仓 `cargo fmt --all`（`0e8bac5`）并采集 Android 15 26 张亮/暗基准截图；C3a 通过 `crates/app/src/ui/controls.rs` 将 6 处单选组（`windows.rs` 24h/7d 与班组 1/2/3、`settings.rs` 语言/角色/AI 协议/天气源）统一迁移至官方 `nsh_base::RadioGroup` / `Radio`（`1a67ca4`，同时暴露 `checked` 与 `selected` 供读屏播报“已选中”并支持方向键切换）；C3b 在 `ui/controls.rs` 封装统一 `collapsible_section` / `disclosure_trigger`（`nsh_base::Collapsible` + `reveal(true)` + `Spring::new(FAST_MS)`），替换 `decision.rs` 与 `settings.rs` 指定的 4 处展开收起并同步更新 `crates/app/DESIGN.md` 控件清单与 Motion Inventory（`19d90eb`）。全量 `cargo test`、`cargo clippy`、`cargo fmt --check` 通过；C3a/C3b 各自 26 张 Android 15 亮/暗截图与 `0e8bac5` 基准正文区域零像素差异（仅状态栏时钟变化）。Round 3 W2 后续已在 `1632372` 将 `windows.rs` 逐小时详情行迁移到 `ui/controls.rs` 的 `hour_disclosure_section`，由 app-owned 触发器配合 `nsh_base::Collapsible` 展开；该事项现已完成。 |
| **iOS 验收 `fb455b6`** | ✅ 通过 | Devin：iPhone 18 Pro 模拟器 / iOS 27.0，26 张截图（含 Copilot 离线问答、llm-mock 工具卡片、追问、周计划 Why）全部正常；启动 688 ms，内存 footprint 22 MB，`.app` 43.1 MB。结果在 `origin/verify/fb455b6`。 |
| **iOS 原生滚动与 Copilot 分层回答 `54a46f1`** | ✅ 已完成 | iOS 内容可滚动到浮动原生 TabBar 下方，使用原生下拉刷新并支持拖动收起键盘；Copilot 后台任务由 app owner 承载并有超时，避免页面生命周期结束后卡在 evaluating。回答按 `core` 评估数据驱动的 `VerdictCard` 结论卡、解释正文、静默可折叠证据行呈现；正文移除重复的结论行。 |
| **Round 4 W1 凭据脱敏与 MWE 环境变量 `8613fd7`** | ✅ 已完成 | `mwe-probe` stdout、deeplink、错误诊断和 `ProbeReport` 手写 `Debug` 对凭据使用 `***`；HTTPS 认证头经 stdin 传给 `curl`；默认读取 `MWE_API_KEY`，也可通过 `--auth-env` 指定变量。`AiConfig`、`MyWeatherEnergyConfig`、`HttpRequest` 使用手写脱敏 `Debug`，HTTP 头仅按安全白名单显示；相关代码新增 7 项单元测试。 |
| **Round 4 W2 三项 P1 修复 `4b507a5`** | ✅ 已完成 | DE/ES 安全通知改为本地化任务、动作与摘要；TopBar 过期缓存文案与真实 `is_stale` 状态对齐，逐小时/周计划使用有效当前时间；跨本地午夜时，默认计划日期从下一个有效预报小时所在本地日期推导，并保留 fixture 的演示日期。 |
