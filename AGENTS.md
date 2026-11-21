# AGENTS.md

## 必读 Skill（NSH 官方规范）

本项目基于 **Pure Rust + Native Shell (NSH) 0.6.1** 构建，**所有主代理与子代理（含实现与审核）在编写、修改或审查任何 NSH 应用代码、状态、响应式信号、多语言、路由/深链或界面组件时，必须同时启用并遵循 NSH 官方的两个 Skill**（不要只看 `microsoft-rust-guidelines`）：

1. **`nsh`**（NSH 编码、响应式、组件、样式、测试与打包规范）
   - 路径：`/Users/wenliang/.agents/skills/nsh/SKILL.md`（及同目录 `references/`）
2. **`nsh-design-guides`**（NSH 官方界面设计规范：布局、间距、层级、色彩、密度、组件选型、交互态、动效与界面文案）
   - 路径：`/Users/wenliang/.agents/skills/nsh-design-guides/SKILL.md`（及同目录 `references/`）

如果当前运行环境未自动挂载上述两个 skill，请直接先读取上述两个 `SKILL.md` 及其相关 `references/` 再动手编码或审核。

## 先用官方组件，不要自己造

写或改任何界面之前，先按顺序查下面两处。有对应的，必须照着用，不许用 `view` 加点击事件自己拼：

1. **官方组件**：<https://nsh.dev/elements.md>（单个组件见 `https://nsh.dev/elements/{name}.md`；本地源码在 `~/.cargo/registry/src/*/nsh-base-0.6.1/src/`）。`nsh_base` 只提供行为（焦点、键盘、读屏、展开收起、单选等），外观由 `crates/app/src/ui/` 统一定义。
2. **官方示例**：NSH 仓库的 `examples/gallery-rs/native/src/demos/`（<https://github.com/longbridge/nsh/tree/v0.6.1/examples/gallery-rs/native/src/demos>）。例如 AI 聊天参照 `demos/chat/`，列表参照 `demos/lists.rs`，表单参照 `demos/form.rs`。

常见对应：

| 需求 | 用这个 |
|---|---|
| 分段选择、几个选项选一个 | `ToggleGroup`（单选）或 `RadioGroup` |
| 展开 / 收起 | `Collapsible` 或 `Accordion` |
| 底部弹窗、对话框、菜单、提示 | `Sheet`、`Dialog` / `AlertDialog`、`Menu`、`Toast` |
| 会增长的列表（聊天、历史） | `virtual_list` |
| AI 回复里的 Markdown | `TextView` |
| 底部 Tab、系统日期选择 | `nsh_mobile` 的 `TabBar`、`DateTimePicker` |

规则：

- 外观只在 `crates/app/src/ui/` 里包一次，界面文件只调用 `ui/` 里的控件。缺少的外观先在 `ui/` 里加一个 variant。
- 确实没有官方组件或示例可用时，才允许自己写，并在提交说明里写明查过哪些组件、为什么不适用。
- 审核时要检查有没有重复造官方已有的组件；有的话判为不通过。
- 只做任务清单里的事。清单外的改动（比如顺手重做某个页面）先报告，不要直接做。

## 构建与检查规范

- 所有 Rust 构建、检查、测试、运行和 lint 一律使用普通 `cargo`（本机为 `huacnlee/cargo`，跨 worktree 共享构建缓存）：
  - `cargo test --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`
- 禁止使用 `mbx`，禁止设置 `--target-dir`、`CARGO_TARGET_DIR` 或 `build.target-dir`，禁止执行 `cargo clean` 或删除 `target`。
- 安全底线：`Go` / `Delay` / `NoGo`、安全窗口和气象/阈值数值只能来自 `crates/core` 的 Rust 确定性计算；严禁编造数据或把估算标为实测；API key 严禁进入仓库、日志、截图或测试 fixture。
