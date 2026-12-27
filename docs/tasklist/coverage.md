# 规范覆盖

[总览](index.html) · [输入签名](#输入签名) · [辅助谓词](#辅助谓词)

按规则计划与规范逐项列出负责卡。每个编号表示验收责任，执行结果见[验证日志](verification-log.md)。

输入校验 [06](06-package.md) · 物理映射 [07.03](07.03.md) · 列位审计 [14.83](14.83.md) · 求值计划 [08](08-rules.md) · 全量差分 [14.02](14.02.md) · 增量验证 [15.02](15.02.md) · 蜜回放 [16.02](16.02.md)。

## 知识关系

| 关系 | 主责实现 | 读取表数 | 生产方契约测试 |
|---|---|---:|---|
| [R01](../../spec/relations.md#R01) 工作区 → 锁定 → 仓库修订 | [09.05](09.05.md) | 2 | [14.50](14.50.md) |
| [R02](../../spec/relations.md#R02) 模块 → 依赖 → 模块修订 | [09.05](09.05.md) | 5 | [14.50](14.50.md) [14.51](14.51.md) |
| [R03](../../spec/relations.md#R03) 提交 → 父提交、目录与内容 | [09.05](09.05.md) | 3 | [14.50](14.50.md) |
| [R04](../../spec/relations.md#R04) 文件出现 → 包含 → 源码位置 | [09.05](09.05.md) | 3 | [14.50](14.50.md) [14.53](14.53.md) [14.54](14.54.md) |
| [R05](../../spec/relations.md#R05) 文件 → 生效于 → 构建目标 | [09.05](09.05.md) | 6 | [14.51](14.51.md) |
| [R06](../../spec/relations.md#R06) 工作区 → 可见依赖闭包 | [10.01](10.01.md) | 7 | [14.50](14.50.md) [14.51](14.51.md) [14.58](14.58.md) |
| [R07](../../spec/relations.md#R07) 作用域 → 包含 → 声明或引用 | [09.06](09.06.md) | 10 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) |
| [R08](../../spec/relations.md#R08) 作用域 → 父级或显式导入 → 作用域描述 | [09.06](09.06.md) | 8 | [14.51](14.51.md) [14.54](14.54.md) [14.58](14.58.md) |
| [R09](../../spec/relations.md#R09) 引用 → 候选 → 声明集合 | [10.02](10.02.md) | 14 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.58](14.58.md) |
| [R10](../../spec/relations.md#R10) 引用 → 绑定 → 声明 | [10.02](10.02.md) | 19 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.70](14.70.md) |
| [R11](../../spec/relations.md#R11) 声明 → 所有使用点 | [10.02](10.02.md) | 19 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.70](14.70.md) |
| [R12](../../spec/relations.md#R12) 类型 → 声明 → 成员 | [09.06](09.06.md) | 11 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) |
| [R13](../../spec/relations.md#R13) 声明 → 写明 → 类型表达式 | [09.06](09.06.md) | 11 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) |
| [R14](../../spec/relations.md#R14) 函数体 → 包含 → 调用点 | [09.06](09.06.md) | 11 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) |
| [R15](../../spec/relations.md#R15) 类型 → 直接子类型或实现 → 类型 | [10.02](10.02.md) | 24 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.70](14.70.md) |
| [R16](../../spec/relations.md#R16) 成员访问 → 类型替换 → 成员类型 | [11.02](11.02.md) | 29 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.70](14.70.md) |
| [R17](../../spec/relations.md#R17) 表达式 → 推断类型 → 类型集合 | [11.01](11.01.md) | 16 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.59](14.59.md) |
| [R18](../../spec/relations.md#R18) 调用点 → 可能派发到 → 实现集合 | [11.03](11.03.md) | 37 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.70](14.70.md) |
| [R19](../../spec/relations.md#R19) 函数 → 直接或间接调用 → 函数 | [11.04](11.04.md) | 37 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.70](14.70.md) |
| [R20](../../spec/relations.md#R20) 操作 → 具有 → 语法角色 | [09.06](09.06.md) | 10 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) |
| [R21](../../spec/relations.md#R21) 调用点 → 携带 → 实参 | [09.06](09.06.md) | 13 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) |
| [R22](../../spec/relations.md#R22) 操作 → 后继 → 操作 | [09.06](09.06.md) | 17 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.61](14.61.md) |
| [R23](../../spec/relations.md#R23) 条件 → 控制依赖 → 操作 | [10.03](10.03.md) | 18 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.61](14.61.md) |
| [R24](../../spec/relations.md#R24) 操作 → 读或写 → 存储位置 | [10.04](10.04.md) | 13 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.61](14.61.md) |
| [R25](../../spec/relations.md#R25) 定义点 → 值可到达 → 使用点 | [10.04](10.04.md) | 22 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.61](14.61.md) |
| [R26](../../spec/relations.md#R26) 实参 → 传入 → 形参 | [11.05](11.05.md) | 39 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.70](14.70.md) |
| [R27](../../spec/relations.md#R27) 过程输入 → 影响摘要 → 输出或效应 | [12.02](12.02.md) | 57 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.70](14.70.md) |
| [R28](../../spec/relations.md#R28) 值或语句 → 前向或后向切片 | [12.03](12.03.md) | 56 | [14.50](14.50.md) [14.51](14.51.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.70](14.70.md) |
| [R29](../../spec/relations.md#R29) 端点 → 声明使用 → 操作或资源 | [09.07](09.07.md) | 2 | [14.57](14.57.md) [14.63](14.63.md) |
| [R30](../../spec/relations.md#R30) 协议 → 定义 → 字段 | [09.07](09.07.md) | 2 | [14.63](14.63.md) |
| [R31](../../spec/relations.md#R31) 外部声明 → 候选链接 → 导出实现 | [09.07](09.07.md) | 4 | [14.60](14.60.md) [14.62](14.62.md) |
| [R32](../../spec/relations.md#R32) 调用或处理器 → 对应 → 协议操作 | [09.07](09.07.md) | 4 | [14.57](14.57.md) [14.63](14.63.md) |
| [R33](../../spec/relations.md#R33) 发送端 → 可能到达 → 接收端 | [09.07](09.07.md) | 12 | [14.57](14.57.md) [14.63](14.63.md) [14.64](14.64.md) |
| [R34](../../spec/relations.md#R34) 事件 → 观测到 → 实例或事件 | [09.08](09.08.md) | 2 | [14.65](14.65.md) |
| [R35](../../spec/relations.md#R35) 字段变化 → 潜在消费者集合 | [09.07](09.07.md) | 17 | [14.57](14.57.md) [14.61](14.61.md) [14.63](14.63.md) [14.64](14.64.md) |
| [R36](../../spec/relations.md#R36) 注释或注解 → 描述 → 声明 | [09.09](09.09.md) | 2 | [14.57](14.57.md) [14.66](14.66.md) |
| [R37](../../spec/relations.md#R37) 显式契约 → 约束 → 参数、结果或效应 | [09.09](09.09.md) | 2 | [14.66](14.66.md) |
| [R38](../../spec/relations.md#R38) 自然语言 → 候选契约 | [09.09](09.09.md) | 6 | [14.57](14.57.md) [14.66](14.66.md) [14.69](14.69.md) |
| [R39](../../spec/relations.md#R39) 验证结果 → 检查 → 条款 | [09.09](09.09.md) | 1 | [14.66](14.66.md) |
| [R40](../../spec/relations.md#R40) 运行事件 → 实际目标或效应 | [09.08](09.08.md) | 3 | [14.65](14.65.md) |
| [R41](../../spec/relations.md#R41) 契约变化 → 兼容性判断 | [09.09](09.09.md) | 3 | [14.66](14.66.md) [14.70](14.70.md) |
| [R42](../../spec/relations.md#R42) 证据 → 支持或反驳 → 断言 | [09.10](09.10.md) | 3 | [14.52](14.52.md) [14.68](14.68.md) |
| [R43](../../spec/relations.md#R43) 断言 → 适用 → 快照和条件 | [09.10](09.10.md) | 5 | [14.52](14.52.md) [14.68](14.68.md) |
| [R44](../../spec/relations.md#R44) 规则应用 → 读取 → 查询依赖 | [09.11](09.11.md) | 2 | [14.71](14.71.md) |
| [R45](../../spec/relations.md#R45) 规则应用 → 组合前提 → 结论 | [13.02](13.02.md) | 7 | [14.52](14.52.md) [14.68](14.68.md) |
| [R46](../../spec/relations.md#R46) 断言 → 当前证据状态 | [09.10](09.10.md) | 5 | [14.52](14.52.md) [14.68](14.68.md) |
| [R47](../../spec/relations.md#R47) 结论 → 可复核解释 | [13.03](13.03.md) | 7 | [14.52](14.52.md) [14.68](14.68.md) |
| [R48](../../spec/relations.md#R48) 变更集 → 比较 → 两份清单 | [09.11](09.11.md) | 3 | [14.52](14.52.md) |
| [R49](../../spec/relations.md#R49) 人工裁定 → 确认或否决 → 延续关系 | [09.11](09.11.md) | 6 | [14.52](14.52.md) [14.68](14.68.md) |
| [R50](../../spec/relations.md#R50) 旧声明 → 可能延续为 → 新声明 | [09.11](09.11.md) | 6 | [14.52](14.52.md) [14.54](14.54.md) |
| [R51](../../spec/relations.md#R51) 变更集 → 新增、撤回或改变 → 断言 | [09.11](09.11.md) | 8 | [14.52](14.52.md) [14.68](14.68.md) |
| [R52](../../spec/relations.md#R52) 变化 → 触发复核 → 查询和关系 | [09.11](09.11.md) | 12 | [14.52](14.52.md) [14.68](14.68.md) [14.71](14.71.md) |
| [R53](../../spec/relations.md#R53) 变化 → 影响 → 具体使用方 | [10.07](10.07.md) | 26 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R54](../../spec/relations.md#R54) 快照对 → 差异解释 | [09.11](09.11.md) | 8 | [14.52](14.52.md) [14.68](14.68.md) |
| [R55](../../spec/relations.md#R55) 文档版本 → 适用 → 代码快照 | [09.12](09.12.md) | 3 | [14.52](14.52.md) [14.66](14.66.md) [14.70](14.70.md) |
| [R56](../../spec/relations.md#R56) 片段 → 引用或提及 → 声明与其他文档 | [10.08](10.08.md) | 26 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.66](14.66.md) [14.70](14.70.md) |
| [R57](../../spec/relations.md#R57) 示例 → 展示用法 → 调用点与值流 | [11.05](11.05.md) | 42 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.66](14.66.md) [14.70](14.70.md) |
| [R58](../../spec/relations.md#R58) 领域概念 → 对应 → 代码或协议实体 | [09.12](09.12.md) | 3 | [14.52](14.52.md) [14.68](14.68.md) |
| [R59](../../spec/relations.md#R59) 行为主张 → 对照 → 运行证据 | [09.08](09.08.md) | 11 | [14.52](14.52.md) [14.62](14.62.md) [14.65](14.65.md) [14.66](14.66.md) [14.68](14.68.md) |
| [R60](../../spec/relations.md#R60) 片段 → 规定或约束 → 接口与需求 | [09.12](09.12.md) | 8 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.70](14.70.md) |
| [R61](../../spec/relations.md#R61) 片段 → 分类并表达 → 概念、主张与决策 | [09.12](09.12.md) | 10 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.69](14.69.md) [14.70](14.70.md) |
| [R62](../../spec/relations.md#R62) 理由 → 解释 → 决策 → 作用于 → 实体 | [09.10](09.10.md) | 14 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R63](../../spec/relations.md#R63) 新规范或决策 → 取代 → 旧版本 | [09.12](09.12.md) | 6 | [14.52](14.52.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R64](../../spec/relations.md#R64) 代码或文档差异 → 复核 → 关联主张 | [09.12](09.12.md) | 23 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.68](14.68.md) [14.69](14.69.md) [14.70](14.70.md) [14.71](14.71.md) |
| [R65](../../spec/relations.md#R65) 未观测与可证未发生 | [09.08](09.08.md) | 5 | [14.65](14.65.md) [14.70](14.70.md) |
| [R66](../../spec/relations.md#R66) 联合父组完整性 | [09.08](09.08.md) | 3 | [14.65](14.65.md) [14.70](14.70.md) |
| [R67](../../spec/relations.md#R67) 备选方案的反对依据 | [09.10](09.10.md) | 7 | [14.52](14.52.md) [14.67](14.67.md) [14.68](14.68.md) |
| [R68](../../spec/relations.md#R68) 已否决的提议 | [09.13](09.13.md) | 5 | [14.69](14.69.md) |
| [R69](../../spec/relations.md#R69) 同一主张的候选全部排除 | [09.13](09.13.md) | 10 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.69](14.69.md) [14.70](14.70.md) |
| [R70](../../spec/relations.md#R70) 旧使用点消失 | [10.07](10.07.md) | 27 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R71](../../spec/relations.md#R71) 潜在破坏的调用者 | [10.07](10.07.md) | 28 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.66](14.66.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R72](../../spec/relations.md#R72) 返回契约反例输入 | [09.09](09.09.md) | 2 | [14.66](14.66.md) |
| [R73](../../spec/relations.md#R73) 领域概念映射冲突 | [09.12](09.12.md) | 3 | [14.52](14.52.md) [14.68](14.68.md) |
| [R74](../../spec/relations.md#R74) 假设失效与决策复议 | [09.10](09.10.md) | 15 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R75](../../spec/relations.md#R75) 迁移后失效的文档引用 | [10.08](10.08.md) | 34 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.66](14.66.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R76](../../spec/relations.md#R76) 发布任务状态 | [09.13](09.13.md) | 5 | [14.69](14.69.md) |
| [R77](../../spec/relations.md#R77) 清单状态矛盾 | [09.13](09.13.md) | 5 | [14.69](14.69.md) |
| [R78](../../spec/relations.md#R78) 推导支持与反证并存 | [13.04](13.04.md) | 7 | [14.52](14.52.md) [14.68](14.68.md) |
| [R79](../../spec/relations.md#R79) 版本化的理由证据 | [09.10](09.10.md) | 5 | [14.52](14.52.md) [14.67](14.67.md) [14.68](14.68.md) |
| [R80](../../spec/relations.md#R80) 为什么当前版本采用这个方案 | [09.10](09.10.md) | 14 | [14.52](14.52.md) [14.57](14.57.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R81](../../spec/relations.md#R81) 发送到写入的观测链 | [10.05](10.05.md) | 5 | [14.65](14.65.md) [14.70](14.70.md) |
| [R82](../../spec/relations.md#R82) 观察到端点但证据链缺失 | [10.05](10.05.md) | 5 | [14.65](14.65.md) [14.70](14.70.md) |
| [R83](../../spec/relations.md#R83) 逐使用点迁移建议 | [10.06](10.06.md) | 26 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R84](../../spec/relations.md#R84) 迁移意见冲突 | [10.06](10.06.md) | 26 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.68](14.68.md) [14.70](14.70.md) |
| [R85](../../spec/relations.md#R85) 拆分后缺少迁移意见 | [10.06](10.06.md) | 26 | [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.58](14.58.md) [14.59](14.59.md) [14.68](14.68.md) [14.70](14.70.md) |

## 输入签名

| 表与有序列 | 生产方契约测试 | 读取关系 |
|---|---|---|
| [`accepts(receiver, ctx)`](../../spec/schema.md#accepts) | [14.64](14.64.md) | R33 R35 |
| [`adjacentStmt(x, y)`](../../spec/schema.md#adjacentStmt) | [14.56](14.56.md) | R22 R23 R25 R27 R28 |
| [`adopted(decision, choice)`](../../spec/schema.md#adopted) | [14.67](14.67.md) | R62 R74 R80 |
| [`allocation(origin, obj)`](../../spec/schema.md#allocation) | [14.61](14.61.md) | R24 R25 R27 R28 |
| [`annotates(frag, decl, kind)`](../../spec/schema.md#annotates) | [14.66](14.66.md) | R36 R38 |
| [`annotation(endpoint, attr)`](../../spec/schema.md#annotation) | [14.57](14.57.md) | R29 R32 R33 R35 |
| [`arguesAgainst(ev, reason, decision, alternative)`](../../spec/schema.md#arguesAgainst) | [14.67](14.67.md) | R67 |
| [`asOf(snap, valid, known)`](../../spec/schema.md#asOf) | [14.52](14.52.md) | R42 R43 R45 R46 R47 R49 R51 R52 R53 R54 R58 R59 R62 R63 R64 R67 R70 R71 R73 R74 R75 R78 R79 R80 R83 R84 R85 |
| [`assignVar(op, x, y)`](../../spec/schema.md#assignVar) | [14.56](14.56.md) | R24 R25 R27 R28 |
| [`attributeAt(old, key, v)`](../../spec/schema.md#attributeAt) | [14.52](14.52.md) | R52 R64 |
| [`baseClause(owner, expr)`](../../spec/schema.md#baseClause) | [14.54](14.54.md) | R15 R18 R19 R26 R27 R28 R57 |
| [`baseline(change, old)`](../../spec/schema.md#baseline) | [14.52](14.52.md) | R48 R49 R50 R51 R52 R53 R54 R64 R70 R71 R75 R83 R84 R85 |
| [`bodyScope(owner, scope)`](../../spec/schema.md#bodyScope) | [14.54](14.54.md) | R12 R16 R18 R19 R26 R27 R28 R57 |
| [`branchArm(x, y)`](../../spec/schema.md#branchArm) | [14.56](14.56.md) | R22 R23 R25 R27 R28 |
| [`buildPath(unitId, file, path)`](../../spec/schema.md#buildPath) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`byteSize(blob, size)`](../../spec/schema.md#byteSize) | [14.53](14.53.md) | R04 R07 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`callArity(ref, n)`](../../spec/schema.md#callArity) | [14.55](14.55.md) | R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`calleeName(site, ref)`](../../spec/schema.md#calleeName) | [14.55](14.55.md) | R18 R19 R26 R27 R28 R57 |
| [`candidateAt(snap, frag, claim, item)`](../../spec/schema.md#candidateAt) | [14.69](14.69.md) | R68 R69 |
| [`candidateItem(task, item, clause)`](../../spec/schema.md#candidateItem) | [14.69](14.69.md) | R38 R61 R64 R68 R69 R76 R77 |
| [`captured(snap, eventId)`](../../spec/schema.md#captured) | [14.65](14.65.md) | R65 |
| [`category(snap, label)`](../../spec/schema.md#category) | [14.52](14.52.md) | R61 R64 |
| [`childAt(site, i, arg)`](../../spec/schema.md#childAt) | [14.55](14.55.md) | R21 R26 R27 R28 |
| [`clauseSpan(clause, frag)`](../../spec/schema.md#clauseSpan) | [14.66](14.66.md) | R60 |
| [`closedGroup(eventId, group)`](../../spec/schema.md#closedGroup) | [14.70](14.70.md) | R66 R81 R82 |
| [`completeCandidates(snap, frag, claim)`](../../spec/schema.md#completeCandidates) | [14.70](14.70.md) | R69 |
| [`completeDocRefs(new, f2)`](../../spec/schema.md#completeDocRefs) | [14.70](14.70.md) | R75 |
| [`completeDomain(old, new)`](../../spec/schema.md#completeDomain) | [14.70](14.70.md) | R41 R71 |
| [`completeOccurrenceMap(change)`](../../spec/schema.md#completeOccurrenceMap) | [14.70](14.70.md) | R70 R75 |
| [`completeRanges(doc)`](../../spec/schema.md#completeRanges) | [14.70](14.70.md) | R55 R56 R57 R60 R61 R62 R63 R64 R69 R74 R75 R80 |
| [`completeScope(t, ref)`](../../spec/schema.md#completeScope) | [14.70](14.70.md) | R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`concrete(impl)`](../../spec/schema.md#concrete) | [14.60](14.60.md) | R18 R19 R26 R27 R28 R57 |
| [`considered(decision, alternative)`](../../spec/schema.md#considered) | [14.67](14.67.md) | R67 |
| [`contractRow(doc, clause, role, formula)`](../../spec/schema.md#contractRow) | [14.66](14.66.md) | R37 R60 |
| [`correlation(runId, parent, child, r)`](../../spec/schema.md#correlation) | [14.65](14.65.md) | R81 R82 |
| [`coveredInstance(scope, inst)`](../../spec/schema.md#coveredInstance) | [14.65](14.65.md) | R65 |
| [`debugOrigin(lib, symbol, impl)`](../../spec/schema.md#debugOrigin) | [14.62](14.62.md) | R31 |
| [`decisionObject(decision, obj)`](../../spec/schema.md#decisionObject) | [14.67](14.67.md) | R62 R74 R80 |
| [`declKind(old, leftId, k)`](../../spec/schema.md#declKind) | [14.54](14.54.md) | R50 |
| [`dependsOn(decision, assumption)`](../../spec/schema.md#dependsOn) | [14.67](14.67.md) | R74 |
| [`descriptor(op, service, verb, path, version)`](../../spec/schema.md#descriptor) | [14.63](14.63.md) | R32 R33 R35 |
| [`directQuote(frag, reason)`](../../spec/schema.md#directQuote) | [14.67](14.67.md) | R62 R74 R80 |
| [`docRange(doc, lo, hi)`](../../spec/schema.md#docRange) | [14.66](14.66.md) | R55 R56 R57 R60 R61 R62 R63 R64 R69 R74 R75 R80 |
| [`emits(sender, ctx)`](../../spec/schema.md#emits) | [14.64](14.64.md) | R33 R35 |
| [`enabledIn(snap, ctx)`](../../spec/schema.md#enabledIn) | [14.52](14.52.md) | R43 R45 R46 R47 R51 R52 R54 R59 R62 R64 R67 R74 R78 R79 R80 |
| [`enclosing(site, fn)`](../../spec/schema.md#enclosing) | [14.55](14.55.md) | R14 R18 R19 R21 R26 R27 R28 R57 |
| [`endpointSpec(endpoint, service, verb, path, version)`](../../spec/schema.md#endpointSpec) | [14.63](14.63.md) | R32 R33 R35 |
| [`envelope(ev, lo, hi, arrived, withdrawn)`](../../spec/schema.md#envelope) | [14.68](14.68.md) | R42 R43 R45 R46 R47 R49 R51 R52 R53 R54 R58 R59 R62 R63 R64 R67 R70 R71 R73 R74 R75 R78 R79 R80 R83 R84 R85 |
| [`eventKey(eventId, key)`](../../spec/schema.md#eventKey) | [14.65](14.65.md) | R65 |
| [`eventRow(runId, eventId, attempt, inst, stage)`](../../spec/schema.md#eventRow) | [14.65](14.65.md) | R34 R40 R59 R65 R66 R81 R82 |
| [`exampleSite(frag, site)`](../../spec/schema.md#exampleSite) | [14.57](14.57.md) | R57 |
| [`exitOf(t, exitId)`](../../spec/schema.md#exitOf) | [14.61](14.61.md) | R23 R27 R28 |
| [`expects(ref, i, typ)`](../../spec/schema.md#expects) | [14.59](14.59.md) | R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`expectsEffect(claim, obj, effect)`](../../spec/schema.md#expectsEffect) | [14.66](14.66.md) | R59 |
| [`exportSig(lib, symbol, abi, layout, ret)`](../../spec/schema.md#exportSig) | [14.62](14.62.md) | R31 |
| [`exported(decl)`](../../spec/schema.md#exported) | [14.58](14.58.md) | R09 R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`exposed(x, y)`](../../spec/schema.md#exposed) | [14.58](14.58.md) | R06 |
| [`failedTask(snap, task)`](../../spec/schema.md#failedTask) | [14.69](14.69.md) | R76 R77 |
| [`fallsThrough(kind)`](../../spec/schema.md#fallsThrough) | [14.61](14.61.md) | R22 R23 R25 R27 R28 |
| [`feature(leftId, part, content)`](../../spec/schema.md#feature) | [14.54](14.54.md) | R50 |
| [`fieldMapping(sender, receiver, field, target)`](../../spec/schema.md#fieldMapping) | [14.63](14.63.md) | R35 |
| [`fieldSlot(group, number, field)`](../../spec/schema.md#fieldSlot) | [14.63](14.63.md) | R30 R35 |
| [`fileIn(tree, file, path, obj)`](../../spec/schema.md#fileIn) | [14.50](14.50.md) | R03 R04 R07 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`finished(snap, task)`](../../spec/schema.md#finished) | [14.69](14.69.md) | R76 R77 |
| [`foreignSig(decl, symbol, abi, layout, ret)`](../../spec/schema.md#foreignSig) | [14.60](14.60.md) | R31 |
| [`formalArity(decl, n)`](../../spec/schema.md#formalArity) | [14.55](14.55.md) | R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`formalAt(method, i, param)`](../../spec/schema.md#formalAt) | [14.55](14.55.md) | R26 R27 R28 |
| [`fullCapture(snap, runId, scope, key)`](../../spec/schema.md#fullCapture) | [14.70](14.70.md) | R65 |
| [`gateValue(gate, ctx, 1)`](../../spec/schema.md#gateValue) | [14.64](14.64.md) | R33 R35 |
| [`handler(x, err, y)`](../../spec/schema.md#handler) | [14.56](14.56.md) | R22 R23 R25 R27 R28 |
| [`headToken(expr, ref)`](../../spec/schema.md#headToken) | [14.54](14.54.md) | R15 R18 R19 R26 R27 R28 R57 |
| [`inDeployment(ctx, deploy)`](../../spec/schema.md#inDeployment) | [14.64](14.64.md) | R33 R35 |
| [`inputOf(fn, x)`](../../spec/schema.md#inputOf) | [14.61](14.61.md) | R27 |
| [`instanceArg(receiver, i, typ)`](../../spec/schema.md#instanceArg) | [14.59](14.59.md) | R16 |
| [`instanceBuild(inst, build)`](../../spec/schema.md#instanceBuild) | [14.62](14.62.md) | R59 |
| [`judgement(ev, old, leftId, new, rightId, sign)`](../../spec/schema.md#judgement) | [14.68](14.68.md) | R49 R53 R70 R71 R75 R83 R84 R85 |
| [`jumpTo(x, label)`](../../spec/schema.md#jumpTo) | [14.56](14.56.md) | R22 R23 R25 R27 R28 |
| [`labelDef(label, y)`](../../spec/schema.md#labelDef) | [14.56](14.56.md) | R22 R23 R25 R27 R28 |
| [`lexical(occ, scope, role)`](../../spec/schema.md#lexical) | [14.54](14.54.md) | R07 R09 R10 R11 R12 R13 R15 R16 R17 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`linkToken(ref, anchor)`](../../spec/schema.md#linkToken) | [14.57](14.57.md) | R56 R75 |
| [`literalType(expr, typ)`](../../spec/schema.md#literalType) | [14.59](14.59.md) | R16 R17 R18 R19 R26 R27 R28 R57 |
| [`loaded(instId, decl, lib)`](../../spec/schema.md#loaded) | [14.62](14.62.md) | R31 |
| [`manifestAt(old, x)`](../../spec/schema.md#manifestAt) | [14.52](14.52.md) | R48 R49 R50 R51 R52 R53 R54 R64 R70 R71 R75 R83 R84 R85 |
| [`mappingRecord(ev, concept, obj, 1)`](../../spec/schema.md#mappingRecord) | [14.68](14.68.md) | R58 R73 |
| [`memberOf(unitId, file)`](../../spec/schema.md#memberOf) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`memberUse(access, receiver, ref)`](../../spec/schema.md#memberUse) | [14.55](14.55.md) | R16 |
| [`migrationAdvice(ev, change, use, dest, sign)`](../../spec/schema.md#migrationAdvice) | [14.68](14.68.md) | R53 R83 R84 R85 |
| [`normative(clause)`](../../spec/schema.md#normative) | [14.66](14.66.md) | R60 |
| [`observation(eventId, inst, obj, effect, value)`](../../spec/schema.md#observation) | [14.65](14.65.md) | R40 R59 R81 R82 |
| [`occurrenceKey(old, ref)`](../../spec/schema.md#occurrenceKey) | [14.58](14.58.md) | R70 |
| [`operand(op, mode, v, field)`](../../spec/schema.md#operand) | [14.61](14.61.md) | R24 R25 R27 R28 |
| [`operandAt(y, x)`](../../spec/schema.md#operandAt) | [14.56](14.56.md) | R27 R28 |
| [`optionAt(t, opt, val)`](../../spec/schema.md#optionAt) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`outputOf(method, x)`](../../spec/schema.md#outputOf) | [14.61](14.61.md) | R27 R28 |
| [`packageRepo(dep, repo)`](../../spec/schema.md#packageRepo) | [14.51](14.51.md) | R02 R06 |
| [`parameterType(decl, i, typ)`](../../spec/schema.md#parameterType) | [14.59](14.59.md) | R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`parentAt(rev, pos, obj)`](../../spec/schema.md#parentAt) | [14.50](14.50.md) | R03 |
| [`parentInput(eventId, group, role, target)`](../../spec/schema.md#parentInput) | [14.65](14.65.md) | R34 R40 R59 R66 R81 R82 |
| [`pending(snap, task)`](../../spec/schema.md#pending) | [14.69](14.69.md) | R76 R77 |
| [`picked(w, req, rev)`](../../spec/schema.md#picked) | [14.51](14.51.md) | R02 R06 |
| [`postCase(new, x, y)`](../../spec/schema.md#postCase) | [14.66](14.66.md) | R41 R71 R72 |
| [`preCase(old, x)`](../../spec/schema.md#preCase) | [14.66](14.66.md) | R41 R71 R72 |
| [`premise(snap, rule, atom)`](../../spec/schema.md#premise) | [14.68](14.68.md) | R45 R47 R78 |
| [`probe(step, kind, dep)`](../../spec/schema.md#probe) | [14.71](14.71.md) | R44 R52 R64 |
| [`proposed(change, new)`](../../spec/schema.md#proposed) | [14.52](14.52.md) | R48 R49 R50 R51 R52 R53 R54 R64 R70 R71 R75 R83 R84 R85 |
| [`protocolTag(attr, op, role)`](../../spec/schema.md#protocolTag) | [14.63](14.63.md) | R29 R32 R33 R35 |
| [`published(releaseId, item)`](../../spec/schema.md#published) | [14.69](14.69.md) | R38 R61 R64 R68 R69 R76 R77 |
| [`pureRole(role)`](../../spec/schema.md#pureRole) | [14.58](14.58.md) | R27 R28 |
| [`queryStep(query, step)`](../../spec/schema.md#queryStep) | [14.71](14.71.md) | R44 R52 R64 |
| [`quotedAt(ev, frag)`](../../spec/schema.md#quotedAt) | [14.67](14.67.md) | R62 R74 R80 |
| [`raises(x, err)`](../../spec/schema.md#raises) | [14.61](14.61.md) | R22 R23 R25 R27 R28 |
| [`rangeAt(pos, file, lo, hi)`](../../spec/schema.md#rangeAt) | [14.54](14.54.md) | R04 R07 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`rangeAtDoc(frag, doc)`](../../spec/schema.md#rangeAtDoc) | [14.57](14.57.md) | R36 R38 R56 R57 R60 R61 R62 R64 R69 R74 R75 R80 |
| [`rangeKey(key, fresh)`](../../spec/schema.md#rangeKey) | [14.71](14.71.md) | R52 R64 |
| [`readRegion(receiver, obj, gen, p, q, ctx)`](../../spec/schema.md#readRegion) | [14.64](14.64.md) | R33 R35 |
| [`readsField(receiver, target)`](../../spec/schema.md#readsField) | [14.61](14.61.md) | R35 |
| [`reasonStatement(ev, decision, choice, reason, sign)`](../../spec/schema.md#reasonStatement) | [14.67](14.67.md) | R62 R74 R79 R80 |
| [`receiverAt(site, receiver)`](../../spec/schema.md#receiverAt) | [14.55](14.55.md) | R18 R19 R26 R27 R28 R57 |
| [`recordBody(proto, group)`](../../spec/schema.md#recordBody) | [14.63](14.63.md) | R30 R35 |
| [`refAt(w, branch, repo, rev)`](../../spec/schema.md#refAt) | [14.50](14.50.md) | R01 R02 R06 |
| [`regionOwner(ctx, obj, gen)`](../../spec/schema.md#regionOwner) | [14.64](14.64.md) | R33 R35 |
| [`rejected(releaseId, item)`](../../spec/schema.md#rejected) | [14.69](14.69.md) | R38 R61 R64 R68 R69 |
| [`releaseNo(snap, v)`](../../spec/schema.md#releaseNo) | [14.52](14.52.md) | R55 R56 R57 R60 R61 R62 R63 R64 R69 R74 R75 R80 |
| [`renderedType(raw, n)`](../../spec/schema.md#renderedType) | [14.59](14.59.md) | R16 R17 R18 R19 R26 R27 R28 R57 |
| [`replacement(ev, newer, older)`](../../spec/schema.md#replacement) | [14.67](14.67.md) | R63 |
| [`requires(modId, req, dep)`](../../spec/schema.md#requires) | [14.51](14.51.md) | R02 R06 |
| [`requiresFlag(path, opt, val)`](../../spec/schema.md#requiresFlag) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`returnSlot(site, y)`](../../spec/schema.md#returnSlot) | [14.55](14.55.md) | R27 R28 |
| [`rootModule(w, root)`](../../spec/schema.md#rootModule) | [14.51](14.51.md) | R06 |
| [`route(deploy, op, sender, receiver, gate)`](../../spec/schema.md#route) | [14.64](14.64.md) | R33 R35 |
| [`ruleHead(snap, rule, claim)`](../../spec/schema.md#ruleHead) | [14.68](14.68.md) | R45 R47 R78 |
| [`sameType(expr, other)`](../../spec/schema.md#sameType) | [14.59](14.59.md) | R16 R17 R18 R19 R26 R27 R28 R57 |
| [`scopeFile(scope, file)`](../../spec/schema.md#scopeFile) | [14.54](14.54.md) | R08 R09 R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`scopeLink(scope, kind, outer)`](../../spec/schema.md#scopeLink) | [14.58](14.58.md) | R08 R09 R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`scopeOf(ev, ctx)`](../../spec/schema.md#scopeOf) | [14.68](14.68.md) | R43 R45 R46 R47 R51 R52 R54 R59 R62 R64 R67 R74 R78 R79 R80 |
| [`sealedType(parent)`](../../spec/schema.md#sealedType) | [14.60](14.60.md) | R15 R18 R19 R26 R27 R28 R57 |
| [`sectionAnchor(doc, anchor, target)`](../../spec/schema.md#sectionAnchor) | [14.57](14.57.md) | R56 R75 |
| [`sendsField(sender, proto, field)`](../../spec/schema.md#sendsField) | [14.61](14.61.md) | R35 |
| [`singletonObject(obj)`](../../spec/schema.md#singletonObject) | [14.61](14.61.md) | R25 R27 R28 |
| [`slotKey(impl, key)`](../../spec/schema.md#slotKey) | [14.60](14.60.md) | R18 R19 R26 R27 R28 R57 |
| [`snapshotBuild(snap, build)`](../../spec/schema.md#snapshotBuild) | [14.52](14.52.md) | R59 |
| [`spelling(ref, n, ns)`](../../spec/schema.md#spelling) | [14.54](14.54.md) | R09 R10 R11 R15 R16 R18 R19 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`statement(ev, claim, sign)`](../../spec/schema.md#statement) | [14.68](14.68.md) | R42 R43 R45 R46 R47 R51 R52 R54 R59 R62 R64 R67 R74 R78 R80 |
| [`staticMethod(slot)`](../../spec/schema.md#staticMethod) | [14.60](14.60.md) | R18 R19 R26 R27 R28 R57 |
| [`subjectOf(clause, obj)`](../../spec/schema.md#subjectOf) | [14.66](14.66.md) | R37 R60 |
| [`syntaxChild(decl, 2, expr)`](../../spec/schema.md#syntaxChild) | [14.54](14.54.md) | R13 R16 R17 R18 R19 R21 R26 R27 R28 R57 |
| [`tagAt(item, label)`](../../spec/schema.md#tagAt) | [14.69](14.69.md) | R61 R64 |
| [`targetUnit(t, unitId)`](../../spec/schema.md#targetUnit) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`taskInput(task, frag)`](../../spec/schema.md#taskInput) | [14.69](14.69.md) | R38 R61 R64 R68 R69 |
| [`textRef(frag, ref)`](../../spec/schema.md#textRef) | [14.57](14.57.md) | R56 R75 |
| [`tokenRole(site, 3)`](../../spec/schema.md#tokenRole) | [14.55](14.55.md) | R14 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R57 |
| [`tracks(query, frag)`](../../spec/schema.md#tracks) | [14.71](14.71.md) | R64 |
| [`treeOf(rev, tree)`](../../spec/schema.md#treeOf) | [14.50](14.50.md) | R01 R02 R03 R06 |
| [`typeArgs(expr, subst)`](../../spec/schema.md#typeArgs) | [14.54](14.54.md) | R15 R18 R19 R26 R27 R28 R57 |
| [`typeDecl(parent)`](../../spec/schema.md#typeDecl) | [14.59](14.59.md) | R15 R16 R17 R18 R19 R26 R27 R28 R57 |
| [`typeParameter(owner, n, i)`](../../spec/schema.md#typeParameter) | [14.54](14.54.md) | R16 |
| [`typeVariable(expr)`](../../spec/schema.md#typeVariable) | [14.59](14.59.md) | R16 R17 R18 R19 R26 R27 R28 R57 |
| [`unconditional(node)`](../../spec/schema.md#unconditional) | [14.61](14.61.md) | R25 R27 R28 |
| [`validTarget(t)`](../../spec/schema.md#validTarget) | [14.51](14.51.md) | R05 R07 R08 R09 R10 R11 R12 R13 R14 R15 R16 R17 R18 R19 R20 R21 R22 R23 R24 R25 R26 R27 R28 R53 R56 R57 R70 R71 R75 R83 R84 R85 |
| [`verification(report, build, clause, method, domain, verdict)`](../../spec/schema.md#verification) | [14.66](14.66.md) | R39 |
| [`weights(change, w1, w2, w3, threshold)`](../../spec/schema.md#weights) | [14.52](14.52.md) | R50 |
| [`writeRegion(sender, obj, gen, l, h, ctx)`](../../spec/schema.md#writeRegion) | [14.64](14.64.md) | R33 R35 |

## 辅助谓词

按执行计划展开调用。专用算子内部读取另由 [14.82](14.82.md) 审计。

| 谓词 | 关联实现 |
|---|---|
| [ancestorPath](../../spec/predicates.md#ancestorpath) | [11.03](11.03.md) [11.05](11.05.md) |
| [avoid](../../spec/predicates.md#avoid) | [14.82](14.82.md) |
| [avoidPath](../../spec/predicates.md#avoidpath) | [10.03](10.03.md) |
| [balanced](../../spec/predicates.md#balanced) | [12.02](12.02.md) [12.03](12.03.md) |
| [callEdge](../../spec/predicates.md#calledge) | [14.82](14.82.md) |
| [callPath](../../spec/predicates.md#callpath) | [11.04](11.04.md) |
| [causalEdge](../../spec/predicates.md#causaledge) | [14.82](14.82.md) |
| [causalPath](../../spec/predicates.md#causalpath) | [10.05](10.05.md) |
| [certificate](../../spec/predicates.md#certificate) | [13.03](13.03.md) [13.04](13.04.md) |
| [chooseMove](../../spec/predicates.md#choosemove) | [10.07](10.07.md) |
| [controlPath](../../spec/predicates.md#controlpath) | [10.03](10.03.md) |
| [copies](../../spec/predicates.md#copies) | [14.82](14.82.md) |
| [copyPath](../../spec/predicates.md#copypath) | [10.04](10.04.md) |
| [depEdge](../../spec/predicates.md#depedge) | [14.82](14.82.md) |
| [depPath](../../spec/predicates.md#deppath) | [10.01](10.01.md) |
| [diffKey](../../spec/predicates.md#diffkey) | [09.11](09.11.md) [09.12](09.12.md) |
| [dispatch](../../spec/predicates.md#dispatch) | [11.03](11.03.md) [11.05](11.05.md) |
| [docYes](../../spec/predicates.md#docyes) | [09.10](09.10.md) [09.12](09.12.md) [09.13](09.13.md) [10.08](10.08.md) [11.05](11.05.md) |
| [enterCall](../../spec/predicates.md#entercall) | [14.82](14.82.md) |
| [inherits](../../spec/predicates.md#inherits) | [14.82](14.82.md) |
| [kills](../../spec/predicates.md#kills) | [14.82](14.82.md) |
| [leaveCall](../../spec/predicates.md#leavecall) | [14.82](14.82.md) |
| [livePath](../../spec/predicates.md#livepath) | [10.04](10.04.md) |
| [liveStep](../../spec/predicates.md#livestep) | [14.82](14.82.md) |
| [localFlow](../../spec/predicates.md#localflow) | [14.82](14.82.md) |
| [methodAt](../../spec/predicates.md#methodat) | [11.03](11.03.md) [11.05](11.05.md) |
| [moveVote](../../spec/predicates.md#movevote) | [10.06](10.06.md) [10.07](10.07.md) |
| [nearer](../../spec/predicates.md#nearer) | [10.02](10.02.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.02](11.02.md) [11.03](11.03.md) [11.05](11.05.md) |
| [partValue](../../spec/predicates.md#partvalue) | [09.11](09.11.md) |
| [postDom](../../spec/predicates.md#postdom) | [10.03](10.03.md) |
| [proved](../../spec/predicates.md#proved) | [13.02](13.02.md) |
| [rawName](../../spec/predicates.md#rawname) | [10.02](10.02.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.02](11.02.md) [11.03](11.03.md) [11.05](11.05.md) |
| [reasonAttestation](../../spec/predicates.md#reasonattestation) | [09.10](09.10.md) |
| [samePart](../../spec/predicates.md#samepart) | [09.11](09.11.md) |
| [scopePath](../../spec/predicates.md#scopepath) | [10.02](10.02.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.02](11.02.md) [11.03](11.03.md) [11.05](11.05.md) |
| [supports](../../spec/predicates.md#supports) | [09.10](09.10.md) [09.11](09.11.md) [09.12](09.12.md) [13.04](13.04.md) |
| [typed](../../spec/predicates.md#typed) | [11.01](11.01.md) [11.02](11.02.md) [11.03](11.03.md) [11.05](11.05.md) |
| [viable](../../spec/predicates.md#viable) | [10.02](10.02.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.02](11.02.md) [11.03](11.03.md) [11.05](11.05.md) |
| [visibleAt](../../spec/predicates.md#visibleat) | [09.08](09.08.md) [09.10](09.10.md) [09.11](09.11.md) [09.12](09.12.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [13.04](13.04.md) |
