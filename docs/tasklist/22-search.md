# 22　实现离线混合检索

[执行清单](index.html#s22) · [本组依赖图](implementation-order.md#g22) · [验证记录](verification-log.md)

## 目标

实现离线混合检索。

## 当前依据

精确查询与候选检索各有版本要求。

## 实施步骤

- Tantivy 分词和 LanceDB 索引分别登记版本。
- 验证本地模型许可、权重、维度、分段与离线加载，记录候选得分。

## 验收

- 向量缺失返回 INDEX_NOT_READY，精确查询不受影响。
- 旧版向量不会串入新版，查询过程无下载。
- 断网执行并隔离嵌入进程，禁止精确查询进程自行加载模型。
- 本地复核　`cargo test --locked -p triai-core --test offline`

## 基线验证记录

6 项检索测试通过，覆盖版本隔离、通道降级和结果合并。真实索引、模型及离线加载待核对。 见[验证日志](verification-log.md)。
