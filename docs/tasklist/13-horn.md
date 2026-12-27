# 13　实现规则推理与证明轨迹

[执行清单](index.html#s13) · [本组依赖图](implementation-order.md#g13) · [验证记录](verification-log.md)

## 目标

实现规则推理与证明轨迹。

## 当前依据

proved 与 certificate 已有 Lean 定义。

## 实施步骤

- 建立前提倒排、计数和见证顺序。
- 区分当前支持、反证与推导支持，撤回时重算受影响快照。

## 验收

- R45、R47、R78 覆盖空前提、无种子环、反证并存与撤回。
- 重放轨迹可重复核对。
- 本地复核　`cargo test --locked -p triai-core --lib horn::tests`

## 基线验证记录

Horn 推理 4 项单测通过，包括伪造轨迹、空前提和循环。待联合差分。 见[验证日志](verification-log.md)。
