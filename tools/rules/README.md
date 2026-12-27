# 规则执行计划

[规则源](../../lean/model/) · [输入与反向依赖](../../spec/schema.md) · [求值语义](../../spec/evaluation.md)

运行 `cargo run --locked -p xtask -- check-rules` 在内存中重新生成计划，对比已提交的 [plan.json](plan.json) 并执行 Python 反例。仅依赖 Python 3 标准库，可用环境变量 `PYTHON` 指定解释器。规则改变后先按规范重新生成 Lean 产物和依赖清单，再从仓库根目录运行 `python3 tools/rules/compile_plan.py --write`。检查模式不会改写产物。

## Rust 加载约定

构建时从仓库内的 `tools/rules/plan.json` 嵌入 UTF-8 字节。运行时无需 Python 或 Git。顶层格式是 `triai-plan/1`，配合 `schema = triai/1`。规则版本仍需由发布清单固定，格式号不能作为规则内容的唯一身份。

- `tables` 按名称排序，记录基础表的 `name`、`arity` 和传递依赖它的全部原子查询 `readers`。
- `rules` 按定义顺序排列，含 85 个对外原子与 39 个内部辅助谓词。每项有 `name`、有序形参 `params`、表达式 `body` 和去重排序后的完整基础读集 `reads`。运行到短路分支时仍保留整个读集。
- 建议用带 `op` 标签的 Rust 枚举拆分自然数项与布尔谓词。加载时拒绝未知格式、算子和字段、重复定义、越界槽位、未知或前向引用、元数错误及读集冲突。对外只暴露 R01–R85。此计划描述逻辑求值，不含具体数据库查询文本。

| op | 字段 | 执行语义 |
|---|---|---|
| var | slot | 从当前调用帧读取零起始绝对槽位 |
| nat | value | 十进制非负整数串，按自然数精确解码 |
| add、mul | args | 两个自然数项相加或相乘 |
| eq、lt、le | args | 两个自然数项做等于、小于、小于等于比较 |
| scan、call | name、args | 基础表成员判定或已定义谓词调用。后一种使用新的调用帧 |
| and、or | args | 两项以上的布尔合取或析取 |
| not | body | 已完整求值的逻辑否定 |
| exists | names、body | 按名字顺序在当前帧尾追加变量，每个变量独立枚举活动域。退出时回收局部槽位 |
| special | name、inputs | 按名称派发到专用算法，inputs 为按顺序提供的子谓词名，参数来自当前形参 |

调用帧开头依次放置形参。嵌套量词可读取外层变量，同级分支可以重复使用同一个槽位。计划内部的绝对槽位与发布协议中从最近一层向外计数的 witness 变量分属不同层次。

[编译器](compile_plan.py)沿用 Lean 生成器的 Python 表达式语法，额外拒绝未绑定变量和未声明的基础输入。13 个特殊入口由显式白名单约束，路径、类型、配对和推理的含义分别以对应的 Lean 实现为准。计划一致性检查覆盖结构和读集，Rust 求值结果仍由差分测试验收。
