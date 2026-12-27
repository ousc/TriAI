# 桌面组件来源

通过 shadcn 4.24.1 在隔离的 Vite 工作目录安装，保留注册表输出后适配正式组件目录。依赖由根 pnpm-lock.yaml 锁定。发布构建使用仓内源码和本地资源，禁止运行时访问注册表。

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
