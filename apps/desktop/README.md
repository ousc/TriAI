# triAI 桌面前端

在仓库根目录使用锁定的 pnpm 8.15.9 安装依赖。前端与服务协议联动，需要同时保留仓库内的 integrations 目录。

| 入口 | 命令 | 预期 |
| --- | --- | --- |
| 正式浏览器入口 | `pnpm dev` | 无服务时显示不可用，保留指定发布 |
| 宿主可加载的静态文件 | `pnpm build` | `apps/desktop/dist/index.html`，资源相对寻址 |
| [网页版部署](../../docs/install/web.md) | `pnpm build:web` | `apps/desktop/dist-web/`，连接同域的只读知识库 |
| 内置样本 | `pnpm --filter @triai/desktop dev:sample` | 仅浏览内置数据，标题栏标明样本 |
| 独立样本构建 | `pnpm --filter @triai/desktop build:sample` | `apps/desktop/node_modules/.cache/triai-sample`，与宿主资源分离 |

正式入口接受宿主注入的 Service。尚未连接宿主时不会加载任何工作区。通过 `navigation/routes.ts` 的 `navigate` 导航，链接只记录页面、工作区、发布与选择标识。读取历史链接时由服务重新核验，失效发布保留在原地址。

## 验证

在干净副本执行 `pnpm install --frozen-lockfile`、`pnpm typecheck`、`pnpm test` 和两种构建。检查各输出目录的 `.vite/manifest.json`。正式构建应只有正式入口及依赖，配置会拒绝渲染出的样本模块。样本清单应包含 SampleApp。

在临时副本分别移走 `apps/desktop/src/ui/tokens.css`、向 `apps/desktop/src/main.tsx` 追加 `const badNumber: number = "x"`，每次执行 `pnpm build` 并还原对应文件。缺资源与类型错误均应阻止构建成功。
