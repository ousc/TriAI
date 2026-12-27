# 14　完成全关系差分验收

[执行清单](index.html#s14) · [本组依赖图](implementation-order.md#g14) · [验证记录](verification-log.md)

## 目标

完成全关系差分验收。

## 当前依据

现有证明不覆盖 Rust 的实际读取和持久化。

## 实施步骤

- 构建固定包和小域生成器。
- 托管 CI 生成 Lean 参考结果，Rust 逐项核对，再对照真实查询后端。
- 归档最小失败输入。

## 验收

- 85 项均有可追溯用例，成员与有序枚举零差异，区分非法输入和空集，未覆盖项明确失败。
- 须有 05 的托管运行记录。02 裁定后复查 schema、relations、evaluation 与规则源的计数及反向依赖，并重跑 06、08、09。
- 本地复核　`python3 -B tools/oracle/test_review.py`

## 基线验证记录

Python 与 Rust 均验证 400 组候选状态。待 Lean 编译及全关系跨后端差分。 见[验证日志](verification-log.md)。
