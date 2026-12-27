# 06　实现发布包校验和稳定身份

状态　已完成　·　100%

开发前置　[03](03-workspace.md)

独立交付　独立实现发布包解码、身份与来源校验。


[执行顺序](implementation-order.md) · [约束](00-design-locks.md) · [规范](../../spec/README.md) · [CI 矩阵](ci-matrix.md)

## 目标

实现发布包校验和稳定身份。

## 当前依据

protocol 列出输入字段及身份编码。

## 实施步骤

- 实现严格 JSON 与自然数解析、身份分配日志、域与来源校验。
- 用同一测试包覆盖 162 个签名、12 个首列唯一键及 R77。

## 验收

- 重复字段、越域值、错误字节范围、任务冲突按协议报错。
- 大整数往返无损，历史标识不复用。
- 验证入口　`cargo test --locked -p triai-core --test package`

## 验证记录

包结构校验 12 项通过，包括所有输入签名、冲突键、候选来源错配、审核回调和身份分配。真实性仍依赖接入方提供验证器。 复核命令　`cargo test --locked -p triai-core --test package`。 见[验证日志](verification-log.md)。
