# 08　从规则源生成执行计划

状态　已完成　·　100%

开发前置　[03](03-workspace.md)

独立交付　从规则源生成执行计划并检查签名。


[执行顺序](implementation-order.md) · [约束](00-design-locks.md) · [规范](../../spec/README.md) · [CI 矩阵](ci-matrix.md)

## 目标

从规则源生成执行计划。

## 当前依据

现有生成器产生 Lean 和索引，缺 Rust 可执行计划。

## 实施步骤

- 复用规则 AST，导出参数、作用域、依赖和特殊谓词入口。
- 检查所有引用与每项反向读取范围。

## 验收

- 85 项关系、39 个辅助谓词、13 个特殊入口齐全，162 表读集与 schema 双向一致。
- 未知算子应拒绝加载。
- 验证入口　`cargo run --locked -p xtask -- check-rules`

## 验证记录

规则生成器六组测试及计划加载四项测试通过，覆盖未知算子、作用域、前向引用及依赖清单。 复核命令　`cargo run --locked -p xtask -- check-rules`。 见[验证日志](verification-log.md)。
