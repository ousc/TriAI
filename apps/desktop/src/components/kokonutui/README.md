# 桌面组件来源

通过 shadcn 从 Kokonut UI 官方注册表安装。依赖由根 pnpm-lock.yaml 锁定。发布构建使用仓内源码和本地资源，禁止运行时访问注册表。

| 组件 | 来源与版本 | 正式入口与调整 |
|---|---|---|
| [Loader](https://kokonutui.com/docs/feedback/loader) | [注册表](https://kokonutui.com/r/loader.json) · 安装后源码 SHA-256 80640068a1d8572796ceb9e143ff253b7199058dd01be2473fed76563c0fc38e · [MIT](LICENSE) | App.tsx 本机连接和工作区核对。移除英文示例，接入品牌色和减弱动效，保留状态播报。 |

样式使用 Tailwind CSS 4 的主题与工具类，组件目录单独扫描。保留原有全局排版，不引入 Preflight。

## 业务组件

以下源码同样由 shadcn 4.24.1 从 Kokonut UI 注册表导入，使用同一 MIT 许可。下表为本地适配前的 SHA-256。业务界面改用本机数据，移除外链和示例操作，复用已有图标与权限检查。

| 组件 | 适配范围 | SHA-256 |
|---|---|---|
| [Command Palette](https://kokonutui.com/docs/navigation/action-search-bar) | 桌面导航 | 834b0bff39dfe7f535f74b81840aa43e21426e5bb68f176bcc966112dbad4a96 |
| [AI File Tree](https://kokonutui.com/docs/ai/ai-file-tree) | 授权仓库与分支 | 5432e06248e61cf3d78ab4d4d4721371e98fd38cdad42ae57ed468eac7ecb3d3 |
| [AI Sources](https://kokonutui.com/docs/ai/ai-sources) | 蜜的来源 | 4e827c2a159c5cf51d8068679ba39b7dae01fccbba186d55e6883f0d6bc7e874 |
| [AI Inline Citations](https://kokonutui.com/docs/ai/ai-citations) | 行内引用 | 226b738aba1e3ec83e1e37b138bb36cf2e839839b9597d09e88f5fb42c8fbfee |
| [AI Diff Review](https://kokonutui.com/docs/ai/ai-diff-review) | 版本比较与审核 | 914d9da9e0fb5c64d48d2b039582553376b88f14ecd3dfae1179397d47960e6b |

[Gradient Button](https://kokonutui.com/docs/buttons/gradient-button) · shadcn 4.24.1 安装，使用 Radix 按钮和官方 orange 主题。用于仓库、知识检索和 MCP 检查。

[Smooth Tab](https://kokonutui.com/docs/navigation/smooth-tab) · shadcn 4.24.1 安装。Agent 配置页使用本地模板，移除演示内容和第三方头像，使用 Radix 按钮。

## 工作区

在 `apps/desktop` 下使用 `pnpm dlx shadcn@latest add @kokonutui/<name>` 安装。组件接收工作区状态，运行时无需连接注册表。

| 官方组件 | 客户端入口 |
|---|---|
| [Morphic Navbar](https://kokonutui.com/r/morphic-navbar.json) | 工作区导航 |
| [Liquid Glass Button](https://kokonutui.com/r/liquid-glass-button.json) | 版本工具 |
| [Status Island](https://kokonutui.com/r/status-island.json) | 底部任务进度 |
| [Notification Stack](https://kokonutui.com/docs/cards/notification-stack) | Agent 实时调用 |
| [AI Todo](https://kokonutui.com/docs/ai/ai-todo) · [AI Plan](https://kokonutui.com/docs/ai/ai-plan) | 索引步骤与任务详情 |
| [AI Code Run](https://kokonutui.com/docs/ai/ai-code-run) | 分析进度 |
| [AI Tool Approval](https://kokonutui.com/docs/ai/ai-tool-approval) | 工作区授权 |
| [AI Connect](https://kokonutui.com/docs/ai/ai-connect) | Agent 接入 |
| [AI Schedule](https://kokonutui.com/docs/ai/ai-schedule) | 仓库定时同步 |
| [Command Button](https://kokonutui.com/docs/buttons/command-button) | 工作区命令面板的快捷键 |
| [Wheel Picker](https://kokonutui.com/docs/inputs/wheel-picker) | 同步间隔，天、时、分、秒 |
| [Empty State](https://kokonutui.com/docs/feedback/empty-state) | 空仓库添加入口 |
| [Particle Button](https://kokonutui.com/docs/buttons/particle-button) | Agent 配置复制结果 |
| [Helpful Rating](https://kokonutui.com/docs/feedback/helpful-rating) | 本次会话中的查询反馈 |
| [Apple Activity Card](https://kokonutui.com/docs/cards/apple-activity-card) | 已加载任务的状态分布 |
