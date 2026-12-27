# 01　锁定仓库基线与本地构建环境

状态　已完成　·　100%

开发前置　无

独立交付　清点跟踪文件与本机环境。


[执行顺序](implementation-order.md) · [约束](00-design-locks.md) · [规范](../../spec/README.md) · [CI 矩阵](ci-matrix.md)

## 目标

锁定仓库基线与本地构建环境。

## 当前依据

基线 bc201d7 共 74 个跟踪文件。根目录的 LICENSE 和两份 README 共 3 个，assets 有 1 个，lean 有 61 个，spec 有 9 个。基线无 Cargo 或前端入口。原仓库许可证见 [LICENSE](../../LICENSE)，该基线没有新增产品依赖。每次接入原生库、语法包和模型须登记版本、许可证、再分发条件和来源。

| 环境 | 已核对版本 | 后续用途 |
|---|---|---|
| Darwin x86_64 会话 | Rust 与 Cargo 1.86.0、Node 24.13.0、pnpm 8.15.9 | 只说明本次命令的执行架构，物理芯片和原生加载另验 |
| Linux x64 测试机 | Rust 1.101.0、Node 26.15.1、pnpm 12.31.0、TypeScript 7.1.2 | 独立工作目录中的最小编译验证通过，不能据此锁定跨平台版本 |

根目录提交 Cargo.lock 与 pnpm-lock.yaml，保留原有 lean/lake-manifest.json。忽略本机 work/、outputs/、.DS_Store、构建输出和本地凭据，禁止删除已有文件。按[四目标矩阵](ci-matrix.md)核对平台，记录工具差异。

## 实施步骤

- 列出已跟踪文件，记录工具版本、目标与依赖许可。
- 确定根工作区、忽略规则和锁文件策略，保护未跟踪工作资料。

## 验收

- git ls-files 与基线差异逐项可解释，未纳入密钥、机器路径、临时产物或测试缓存。
- 验证入口　`git ls-files`

## 验证记录

已运行 git ls-tree、git ls-files 和工具版本命令。清单与路径筛查见[验证日志](verification-log.md)。已用 git check-ignore 验证工作目录、产物及本机凭据样本。
