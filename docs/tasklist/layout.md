# 仓库目录与开源项目对照

对照时间为 2026-12-26。链接指向项目的公开目录，以下归纳只涉及可观察的组织方式。

| 参考项目 | 根目录中可见的分工 | triAI 采用的做法 |
|---|---|---|
| [GitNexus](https://github.com/abhigyanpatwari/GitNexus) · 代码智能 | `gitnexus/`、`gitnexus-shared/`、`gitnexus-web/`、`eval/` 和多个 Agent 插件 | 分开客户端和评测数据。CLI 与 MCP 共用协议，客户端只维护配置差异 |
| [codebase-memory-mcp](https://github.com/DeusData/codebase-memory-mcp) · 本地代码智能 | `src/`、`graph-ui/`、`plugin/`、`test-infrastructure/`、`tests/` | 分开核心、安装入口和测试设施。界面采用调用层级、矩阵和时间轴 |
| [rust-analyzer](https://github.com/rust-lang/rust-analyzer) · 语言分析 | `crates/`、`editors/code/`、`xtask/`、`bench_data/` | 将规则核对、差分测试和制品检查集中在 xtask，保持本地和 CI 命令一致 |
| [Tauri](https://github.com/tauri-apps/tauri) · Rust 与前端 | `crates/`、`packages/`、`.scripts/ci/`，根目录同时有 Cargo 和 pnpm 工作区 | 两份依赖锁各有归属，桌面外壳只负责进程、权限与窗口 |
| [Zed](https://github.com/zed-industries/zed) · 桌面工程 | `crates/`、`assets/`、`ci/`、`tooling/`、`extensions/` | 品牌资源独立保留，CI 编排与开发工具分开。暂不建插件市场或空壳扩展目录 |

## 目标目录

以下为实施完成后的建议布局。基线已有 assets、spec、lean 和根目录说明。其他目录随对应任务创建，禁止一次性提交空目录。

```text
TriAI/
├── Cargo.toml · Cargo.lock · rust-toolchain.toml
├── package.json · pnpm-workspace.yaml · pnpm-lock.yaml
├── crates/
│   ├── core/        triai-core    包校验、规则计划、算法与增量
│   ├── store/       triai-store   事务目录、对象、蜜、恢复
│   ├── analysis/    triai-analysis   Git、编译配置和语言、文档、运行记录
│   ├── search/      triai-search  全文索引与向量候选
│   ├── daemon/      triai-daemon  本地服务、调度、租约
│   └── cli/         triai-cli     命令行和 MCP stdio
├── apps/desktop/
│   ├── src/                       React + TypeScript
│   └── src-tauri/                 Tauri 宿主与安装配置
├── integrations/                  Skill、客户端配置模板
├── fixtures/                      跨模块共享的最小输入包与对照结果
├── xtask/                         构建、验证和制品清点命令
├── .github/workflows/             GitHub Actions 触发器与作业
├── docs/tasklist/                     本实施计划
├── spec/                           输入、关系、协议及引擎设计
├── lean/                           规则源、生成器、证明与判定程序
└── assets/                         品牌资源
```

## 依赖边界

1. 首批仅建立核心、CLI 与 xtask。后续按需引入存储、分析、检索和服务。工作区锁文件在根目录，前端随 24 建立，桌面包名约定为 `@triai/desktop`。
2. core 定义查询和事实接口，不读取 Git 或依赖 GUI。store、analysis、search 向内依赖 core，互不导入彼此的数据库内部类型。分析和模型在独立进程运行，服务负责交接已校验产物。
3. CLI、MCP 与桌面通过同一服务协议访问。协议类型先放 core，由生成的版本化模式同步到 TypeScript，禁止复制业务规则。只在编译隔离成为实际需求后才单独拆协议包。
4. 测试放各 crate 的 tests/，跨模块样本放 fixtures/。运行时数据库、模型缓存、私有样本、签名文件和本机临时目录不进版本库。
5. 通过 `cargo metadata --locked --format-version 1` 检查依赖方向。CI 只调用仓库命令和平台工具，工作流内不实现任何知识推导规则。
