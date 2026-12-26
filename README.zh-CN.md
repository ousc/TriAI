<p align="center">
  <a href="spec/README.md"><img src="assets/triai.svg" alt="TriAI — 先知也需要蜂蜜。" width="100%"></a>
</p>

<h1 align="center">TriAI</h1>

<p align="center">
  连接代码、文档与设计决策的版本化知识库<br>
  离线追踪调用、检查变更、查阅设计理由的原始证据
</p>

<p align="center">
  <a href="spec/README.md">系统规范</a> &ensp;·&ensp;
  <a href="spec/storage.md">存储设计</a> &ensp;·&ensp;
  <a href="spec/field-audit.md">字段审计</a> &ensp;·&ensp;
  <a href="lean/README.md">Lean 证明</a> &ensp;·&ensp;
  <a href="README.md">English</a>
</p>

```lean
import TriAI.System
open TriAI.System

-- 工作区 0 是否选中了仓库 0 的修订 1？
#eval execute demoDB demoQ []                            -- some false
#eval execute demoDB demoQ [attach]                      -- some true
#eval execute demoDB demoQ [attach, malformed]           -- some true
#eval execute demoDB demoQ [attach, dropRef]             -- some false
```

第一次更新加入分支引用。第三行尝试在同一批次里删除这条引用，再写入格式错误的替代记录。整个批次被拒绝，读者仍能查到原引用。最后一行合法删除引用，查询结果随之改变。

## 为什么用 TriAI？

- **跨仓库追踪调用。** 从工作区锁定的修订出发，沿声明、可能的派发目标和协议绑定追踪调用，再查一次运行实际走过的路径。
- **查清 API 为什么这样设计。** 从一个符号找到相关决策、采纳的方案和解释理由的原文。存在相反证据时，可以同时回看双方的出处。
- **评估变更影响。** 固定两个发布版本，找出受影响的调用方和文档引用。一个声明拆成多个目标时，逐个检查调用点该迁往哪里。
- **离线复现历史版本。** 把源码、文档、构建输入和审阅过的 Agent 输出保存在一起。查询历史版本时无需重新请求模型。

## 运行参考模型

仓库提供 v1 设计和可执行的 Lean 模型。生产索引器与数据库服务仍需实现。安装 Git 和 Lean 4.19.0 后，在仓库根目录运行以下命令。

```sh
cd lean
lake build
lake env lean --run Demo.lean
```

示例输出六个结果。最后一个 `none` 表示初始库校验失败。合法数据库中查不到指定元组时返回 `some false`。

## 已经验证了什么？

[System.fromInput](lean/TriAI/System.lean) 将初始化、任意有限次更新和最终查询连在一起。[System.rebuild](lean/TriAI/System.lean) 证明缓存答案与按提交终态重算一致。[85 项关系](spec/relations.md)各有一项求值等价证明和一项读取范围证明。

证明从给定事实开始。语言适配器是否忠实、提取的主张是否真实、存储引擎能否持久保存数据，仍需按[发布协议](spec/protocol.md)验收。

```sh
# 在 lean/ 目录中执行
bash check.sh
lake env lean -DwarningAsError=true Projection.lean
```

## 为什么是一滴蜂蜜？

《荷马颂歌·致赫尔墨斯》中，阿波罗提到帕尔纳索斯山上的三位有翼姐妹。她们吃了蜂蜜，才会说出真话。颂歌没有写出她们的名字，她们或许就是 Thriai。TriAI 的名字由此而来。

投石者众，解读者寡。TriAI 为每个答案保留可供查证的依据。

[Apache License 2.0](LICENSE)
