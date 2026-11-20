# iOS 模拟器截图索引

设备：共享 iPhone 18 Pro，iOS 27.2。2026-11-19 UTC 从安装后的 `com.example.windwindow` 捕获。以下是 `simulator screenshot` 原始 PNG 的逐字节副本，仅重命名；未使用生成图、未裁剪。`sha256sum -c SHA256SUMS` 可核对。截图不等于性能、无障碍或真机实测。

| 图 | 看到了什么 | 不证明什么 |
|---|---|---|
| [T07-forecast](T07-forecast.png) | 五个合成站点、默认高度与单位、技术演示警示 | NSH `List` 或 200 项性能 |
| [T07-site-detail](T07-site-detail.png) | 详情、显式返回、72 小时范围及示例功率文本 | `NavStack`、边缘右滑、滚动保持或 `Plot` |
| [T08-settings](T08-settings.png) | 高度、单位、样本来源及关于入口 | 原生 `TabBar`/`Tabs`、重启保留 |
| [T08-forecast-kmh-80m](T08-forecast-kmh-80m.png) | 切换设置后列表显示 80 m、km/h | 系统持久化 |
| [T10-forecast-dark](T10-forecast-dark.png) | 深色时的首屏，和默认浅色图对照 | 全页面、全系统尺寸或对比度审查 |
| [T10-forecast-accessibility-large](T10-forecast-accessibility-large.png) | 系统无障碍大字号首屏 | 达到了最大字号、完整 VoiceOver 流程 |
| [T10-forecast-accessibility-large-scrolled](T10-forecast-accessibility-large-scrolled.png) | 大字号下可以继续滚动到后部站点 | 200 项滚动性能 |
| [T11-about](T11-about.png) | Sheet 的关于内容 | Select、Switch/Toggle、Toast |
| [T12-fixture-offline](T12-fixture-offline.png) | 手动选择的合成离线快照与标签 | 断网探测、飞行模式读取真实成功缓存 |

没有空模板启动、请求状态、Plot、200 项列表、真机、Android 的独立截图；对应行不得用现有登记图替代。采集走共享 Simulator CLI，不是附件建议的 Builder 本机 `xcrun simctl io booted screenshot`。
