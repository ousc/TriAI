# 16　实现蜜回放和灾后恢复

[执行清单](index.html#s16) · [本组依赖图](implementation-order.md#g16) · [验证记录](verification-log.md)

## 目标

实现蜜回放和灾后恢复。

## 当前依据

协议定义 explain、restore 与审核记录。

## 实施步骤

- 导出完整读取表、来源、活动域、规则与原文。
- 隔离重放 parent 链，对照身份和审批历史，支持分块传输。

## 验收

- 断网、断仓、清空索引仍能复算否定与 R62 引文。
- 损坏对象报错，重放不一致保留原发布。
- 本地复核　`cargo test --locked -p triai-core --test honey`

## 基线验证记录

离线蜜回放 5 项通过。重算摘要也需独立核对可信发布，parent 链故障恢复未测试。 见[验证日志](verification-log.md)。
