# 11　实现类型赋值与方法派发

[执行清单](index.html#s11) · [本组依赖图](implementation-order.md#g11) · [验证记录](verification-log.md)

## 目标

实现类型赋值与方法派发。

## 当前依据

typed.inc 约束变量、类型域、常量和相等式。

## 实施步骤

- 用并查集聚合同型变量，检查全局合法域，结合继承遮蔽、位置替换及真实调用点生成派发集合。

## 验收

- R16–R19、R26、R57 与参考结果一致。
- 孤立矛盾导致全局无解，删除等式后可拆分，保留全部合法类型。
- 本地复核　`cargo test --locked -p triai-core --lib typed::tests`

## 基线验证记录

类型约束 6 项单测通过，含 2,048 组小域对照。派发与真实语言适配器仍需测试。 见[验证日志](verification-log.md)。
