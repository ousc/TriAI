# 02　裁定候选拒绝与撤回语义

[执行清单](index.html#s02) · [本组依赖图](implementation-order.md#g02) · [验证记录](verification-log.md)

## 目标

当前候选被直接拒绝即可查到。只有适用文档下同一片段、同一主张的候选清单完整、非空且全被明确否决，才返回全部排除。

## 当前依据

依据用户裁定、[审核协议](../../spec/protocol.md)与[规则源](../../lean/model/G.rules)。candidateAt 确定快照里的成员，completeCandidates 证明清单覆盖。每项要有同一任务的来源。仍在使用 triai/1。

| 当前输入 | R68 查甲 | R69 查该组 |
|---|---:|---:|
| 无候选 | 0 | 0 |
| 甲直接拒绝 | 1 | 1 |
| 甲拒绝，乙待审 | 1 | 0 |
| 甲明确撤回，乙仍有效 | 1 | 0 |
| 甲乙均拒绝 | 1 | 1 |
| 甲拒绝，缺完整性见证 | 1 | 0 |
| 文档不适用，甲明确被拒 | 1 | 0 |

## 实施步骤

- 已修订规则、生成物、签名、读集和说明。已补审核不变量及 Demo 用例。
- 运行托管证明检查和完整包测试。与 06 测试同一候选同时发布和拒绝时整包失败。

## 验收

- 两项都有合规正反例，R61 与审核历史可独立回放。待审、缺失和过期不等于拒绝。
- 验证入口　`cd lean && python3 model/generate.py && git diff --exit-code -- model TriAI && bash check.sh && lake env lean --run Demo.lean`。

## 基线验证记录

生成幂等与静态读集检查通过。Lean 执行和外围包测试待补，见[日志](verification-log.md)。
