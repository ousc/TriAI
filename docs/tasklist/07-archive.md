# 07　实现本地对象与原子发布

[执行清单](index.html#s07) · [本组依赖图](implementation-order.md#g07) · [验证记录](verification-log.md)

## 目标

实现本地对象与原子发布。

## 当前依据

存储规范要求目录与原文可独立恢复。

## 实施步骤

- 实现不可变对象创建、内容比对、来源多对多、暂存和 Head 事务。
- 对文件与目录同步分别注入故障。

## 验收

- 缺对象或校验失败不能移动 Head。
- 移除一个来源保留事实，撤回最后一个才删除。
- 同父提交仅一个成功。
- 验证入口　`cargo test --locked -p triai-store --test publication`

## 基线验证记录

本地不可变对象读写、区间、内容冲突及缺失已测试。Head 事务及与完整包的集成待验证。 见[验证日志](verification-log.md)。
