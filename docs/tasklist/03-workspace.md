# 03　建立最小 Cargo 工作区

状态　已完成　·　100%

开发前置　[01](01-baseline.md)

独立交付　建立最小 Cargo 工作区与 CLI 自检。


[执行顺序](implementation-order.md) · [约束](00-design-locks.md) · [规范](../../spec/README.md) · [CI 矩阵](ci-matrix.md)

## 目标

建立最小 Cargo 工作区。

## 当前依据

根工作区包含 core、cli 和 xtask，Rust 1.86.0。

## 实施步骤

- 新建 crates/core、crates/cli 与 xtask。
- 固定 Rust 版本，提交 Cargo.lock。
- CLI 提供 version 与离线自检，工具命令共享测试入口。

## 验收

- 干净检出可编译，版本含提交标识。
- 核心不依赖 Tauri、前端或模型，工作树不产生已跟踪差异。
- 验证入口　`cargo test --workspace --locked`

## 验证记录

骨架测试 5 项、格式、Clippy 与离线自检通过。将提交、平台、结果及失败样本登记到[验证日志](verification-log.md)。
