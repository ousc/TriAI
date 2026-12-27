# 09　实现普通查询与组合语义

[执行清单](index.html#s09) · [本组依赖图](implementation-order.md#g09) · [验证记录](verification-log.md)

## 目标

实现普通查询与组合语义。

## 当前依据

23 项正向匹配及 33 项含否定可优先用集合运算。

## 实施步骤

- 先实现 Rust 参考求值，再下推等价查询。
- 覆盖 ask、select、both、either、absent、witness 和独立空位枚举。

## 验收

- 56 项按规则源逐项对照，含空结果、嵌套否定、域外常量与数字排序。
- 版本错误先于语法错误。
- 验证入口　`cargo test --locked -p triai-core --test relational`

## 基线验证记录

查询接口 7 项及解释器 3 项测试通过。覆盖最小域的 85 个入口和 400 组审核状态。仍缺数据库等价性比对。 见[验证日志](verification-log.md)。
