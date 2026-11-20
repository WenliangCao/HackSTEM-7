# T16｜原生地图评估

**结果：✅（只读评估达成；未实现、未运行）**

NSH `native(name)` 提供 Rust 侧的 JSON props 与事件接口，但 UI 由宿主侧注册的原生工厂创建；iOS 与 Android 都可嵌原生视图。无对应注册的名字只呈现空容器。此机制是集成入口，**不是现成的地图组件**。同一 Rust UI 可使用一致组件名和数据协议，但平台工厂各自实现；视图的创建、属性更新及销毁须尊重平台生命周期与 UI 线程约束。

| 平台 / SDK | 粗略原生代码量（规划估算） | 覆盖范围与假设 |
|---|---:|---|
| iOS：MapKit / `MKMapView` | 约 35–55 行 Swift | 创建地图、设置初始区域、渲染标记、点选后发送事件、处理 props 更新与视图清理。 |
| Android：Google Maps SDK | 约 45–70 行 Kotlin | 创建地图、设置初始相机、渲染标记、点选后发送事件、处理 props 更新与 `MapView` 生命周期回调。 |

仅计精简组件/工厂主体，排除依赖与密钥配置、应用工程改动、错误与权限处理、集成测试、聚类和路线等高级功能；实际行数会随 SDK 与宿主结构变化。两套代码都是粗略计划数，不是已写代码或验证结果。Rust 可声明 `native("app.map")`、传递初始坐标并消费选择事件；Rust 胶水不消除 Swift/Kotlin 地图视图、工厂注册、SDK 配置及生命周期维护。**因此这不再是端到端纯 Rust 的实现。** 不假设桥接或跨线程访问自动安全。

**依据：**[NSH 官方 Native Components 文档](https://nsh.dev/docs/native-components.md)（Rust `native(name)` / props / events、宿主注册、生命周期及 iOS/Android 目标说明）；本项目版本化 NSH skill：[`tooling.md`](https://github.com/longbridge/nsh/blob/a13c0cc163ba4d42fb980a7402e280bdd1200723/skills/nsh/references/tooling.md) 原生组件平台限制、[`rust-recipe.md`](https://github.com/longbridge/nsh/blob/a13c0cc163ba4d42fb980a7402e280bdd1200723/skills/nsh/references/rust-recipe.md)。