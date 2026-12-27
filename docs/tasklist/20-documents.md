# 20　接入文档与审核

[执行清单](index.html#s20) · [本组依赖图](implementation-order.md#g20) · [验证记录](verification-log.md)

## 目标

接入文档与审核。

## 当前依据

领域概念、主张、决策及否决必须可恢复。

## 实施步骤

- 保留 Markdown 片段与原文锚点，导入提议、分类、审批与决定。
- 审核权限和采集证书权限分离。

## 验收

- 代码单独变化能触发复核。
- 否决重建后保留，候选相似不能自动确认为实现，矛盾理由不得返回 R62。
- 同任务的不同响应分别归档，任务指纹包含模型、输入片段、提示、工具和分类表。Agent 不能伪造人工裁定。
- 本地复核　`cargo test --locked -p triai-core --test documents`

## 基线验证记录

文档及审核固定输入 6 项通过。Markdown 导入和审核权限待验证。 见[验证日志](verification-log.md)。
