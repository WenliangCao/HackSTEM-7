# T17｜定位、推送与后台能力盘点

**结果：✅（只读文档/源码盘点达成；未做运行时验证）**

在所检查的 NSH 0.6.0 Rust crate 源码与本项目 NSH skill 参考范围内，没有找到可直接调用的 geolocation API，亦未发现 iOS/Android 定位权限、位置更新或围栏的公开 Rust 接口。NSH core 的平台环境接口覆盖通用设备与 UI 环境信息，不等于定位能力。应用可自行通过原生宿主/组件集成系统 API；此调查不证明所有外部集成或依赖都不具备相关能力。

`notifications.rs` 和 `element/ambient.rs` 可见**本地系统通知**接口：查询/请求通知权限、显示与关闭通知、徽标，以及接收通知按下事件。检查到的接口说明本身不能确认远程推送（如 APNs/FCM 注册、token 或投递）支持情况；在所查公开 Rust 接口中未找到这类入口，若需远程推送需另行评估宿主集成。

`lifecycle()` 只报告前台/非活跃/后台状态；`background(future)` 将 `Send` future 派发到 Tokio 运行时线程。这是应用进程存活期间的任务机制，不是操作系统授予的后台执行时间，也不是 iOS `BGTaskScheduler` 或 Android `WorkManager` 的计划、唤醒或投递接口。在所查资料中未找到 NSH 0.6.0 的这些集成 API。操作系统可能暂停后台应用，不能据此承诺定时刷新。

**检查边界：**检查 `/tmp/wind-window-nsh06/nsh-core-0.6.0/src/element/ambient.rs`（通知、生命周期、`background`）、`notifications.rs`、`platform.rs`，以及项目 `agent/skills/nsh/SKILL.md` 与 `agent/skills/nsh/references/` 中的版本化参考资料；这是有限范围源码/API 搜索，不代表审计所有 crate、平台宿主或依赖。

**版本化源码：**[`ambient.rs`：通知 API](https://docs.rs/crate/nsh-core/0.6.0/source/src/element/ambient.rs#L999)、[`notifications.rs`：通知命令与事件](https://docs.rs/crate/nsh-core/0.6.0/source/src/notifications.rs#L153)、[`ambient.rs`：生命周期](https://docs.rs/crate/nsh-core/0.6.0/source/src/element/ambient.rs#L438)、[`ambient.rs`：`background`](https://docs.rs/crate/nsh-core/0.6.0/source/src/element/ambient.rs#L1648)、[`platform.rs`：生命周期与通知 capability](https://docs.rs/crate/nsh-core/0.6.0/source/src/platform.rs#L212)。项目参考：[`rust.md`](https://github.com/longbridge/nsh/blob/a13c0cc163ba4d42fb980a7402e280bdd1200723/skills/nsh/references/rust.md) 中 async / `background` 说明。
