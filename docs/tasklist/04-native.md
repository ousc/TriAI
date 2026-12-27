# 04　验证 LadybugDB 与原生依赖组合

[执行清单](index.html#s04) · [本组依赖图](implementation-order.md#g04) · [验证记录](verification-log.md)

## 目标

验证 LadybugDB 与原生依赖组合。

## 当前依据

存储方案尚未在目标平台链接。

## 实施步骤

- 在 crates/store 创建 triai-store，单建受控集成样本，验证 lbug 的建表、复合唯一键、参数查询、事务、重开及超时。
- 记录 C++、CMake、Arrow 与运行库冲突。

## 验收

- 四个目标分别报告结果，重复键和回滚无残留。
- 无法链接的目标保持失败，禁止跳过真实库。
- 可以和 05 并行开发，四目标检查必须在 05 工作流上线后通过。19、22 分别补语法库与模型加载验证。
- 验证入口　`cargo test --locked -p triai-store --features native --test native`

## 基线验证记录

Mac Intel 动态库测试 3 项通过。Xcode 15.1 源码构建缺 C++20 支持，复现条件见 crates/store/README.md。其他平台待验证。 见[验证日志](verification-log.md)。
