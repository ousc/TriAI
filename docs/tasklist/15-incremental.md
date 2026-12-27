# 15　增量提交与失效传播

[执行清单](index.html#s15) · [本组依赖图](implementation-order.md#g15) · [验证记录](verification-log.md)

## 目标

增量提交与失效传播。

## 当前依据

System.lean 给出缓存复用条件。

## 实施步骤

- 实现先删后增、读集相交、活动域变化全算、仅来源变化刷新蜜。
- 保留可关闭缓存的全算路径。

## 验收

- 逐次对照增量和全算。
- 空查询变非空、重命名、审核变化、负依赖翻转和非法补丁均符合协议。
- 验证入口　`cargo test --locked -p triai-core --test incremental`

## 基线验证记录

6 项增量测试通过。覆盖同长度域变化、短路和否定、来源重绑与非法补丁，未接入发布事务。 见[验证日志](verification-log.md)。
