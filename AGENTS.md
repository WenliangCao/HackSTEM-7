# AGENTS.md

## 必读 Skill（NSH 官方规范）

本项目基于 **Pure Rust + Native Shell (NSH) 0.6.1** 构建，**所有主代理与子代理（含实现与审核）在编写、修改或审查任何 NSH 应用代码、状态、响应式信号、多语言、路由/深链或界面组件时，必须同时启用并遵循 NSH 官方的两个 Skill**（不要只看 `microsoft-rust-guidelines`）：

1. **`nsh`**（NSH 编码、响应式、组件、样式、测试与打包规范）
   - 路径：`/Users/wenliang/.agents/skills/nsh/SKILL.md`（及同目录 `references/`）
2. **`nsh-design-guides`**（NSH 官方界面设计规范：布局、间距、层级、色彩、密度、组件选型、交互态、动效与界面文案）
   - 路径：`/Users/wenliang/.agents/skills/nsh-design-guides/SKILL.md`（及同目录 `references/`）

如果当前运行环境未自动挂载上述两个 skill，请直接先读取上述两个 `SKILL.md` 及其相关 `references/` 再动手编码或审核。

## 构建与检查规范

- 所有 Rust 构建、检查、测试、运行和 lint 一律使用普通 `cargo`（本机为 `huacnlee/cargo`，跨 worktree 共享构建缓存）：
  - `cargo test --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`
- 禁止使用 `mbx`，禁止设置 `--target-dir`、`CARGO_TARGET_DIR` 或 `build.target-dir`，禁止执行 `cargo clean` 或删除 `target`。
- 安全底线：`Go` / `Delay` / `NoGo`、安全窗口和气象/阈值数值只能来自 `crates/core` 的 Rust 确定性计算；严禁编造数据或把估算标为实测；API key 严禁进入仓库、日志、截图或测试 fixture。
