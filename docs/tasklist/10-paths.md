# 10　实现路径与控制流算子

[执行清单](index.html#s10) · [本组依赖图](implementation-order.md#g10) · [验证记录](verification-log.md)

## 目标

实现路径与控制流算子。

## 当前依据

18 项以路径为最高依赖。

## 实施步骤

- 批量构造上下文内的边，复用 petgraph 做可达、作用域缩合、反向支配和到达定义。
- 观测边先校验同运行和父组。

## 验收

- 18 项与参考求值一致。
- 覆盖超过 30 跳、环、不可达出口、字段覆盖和缺父事件，截断不得返回 false。
- 验证入口　`cargo test --locked -p triai-core --test paths`

## 基线验证记录

路径测试 5 项通过，包含 1,024 跳和全部三节点图。待对照完整规则及后端。 见[验证日志](verification-log.md)。
