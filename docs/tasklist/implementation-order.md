# 任务依赖与顺序

[依赖图](#graph) · [当前可领](#ready) · [任务总览](index.html)

<a id="graph"></a>

## 依赖图

箭头从前置指向使用方。测试任务单独标注。金色为当前可领，灰色为基线或图外输入。

### 交付主线

仅显示关键交付之间的先后关系，中间步骤已折叠。下方分图保留所有直接依赖。

```mermaid
flowchart TB
  T01["01 锁定仓库基线与本地构建环境"]
  T03["03 建立最小 Cargo 工作区"]
  T0501["05.01 测试 验收基础检查与失败汇总"]
  T06["06 实现发布包校验和稳定身份"]
  T0702["07.02 原子提交持久化发布"]
  T08["08 从规则源生成执行计划"]
  T0902["09.02 测试 对照持久化后端和参考解释器"]
  T1402["14.02 测试 完成 85 项关系的最终差分验收"]
  T1502["15.02 测试 逐版核对增量与全算"]
  T1602["16.02 测试 验证脱仓回放与灾后恢复"]
  T1702["17.02 测试 验证常驻服务与热切换"]
  T1802["18.02 测试 验证跨仓版本绑定与回放"]
  T1902["19.02 测试 验收仓颉跨仓查询与增量重建"]
  T1903["19.03 测试 验收 ArkTS 跨仓查询与增量重建"]
  T2002["20.02 测试 验证文档修订、否决与回放"]
  T2102["21.02 测试 验证协议路径与观测因果链"]
  T2202["22.02 测试 验证真实索引与断网检索"]
  T2302["23.02 测试 验证三种真实客户端"]
  T2402["24.02 测试 验证真实桌面完整流程"]
  T2502["25.02 测试 验证四平台离线安装与后台访问"]
  T2602["26.02 测试 验收真实服务性能与恢复基线"]
  T2702["27.02 独立复核五件最终制品与安装信任"]
  T2801["28.01 测试 演练受保护标签到正式发布的完整流程"]
  T01 --> T03
  T01 --> T2502
  T01 --> T2702
  T03 --> T0501
  T03 --> T06
  T06 --> T0702
  T06 --> T08
  T06 --> T2202
  T06 --> T2602
  T0702 --> T0902
  T0702 --> T1502
  T0702 --> T1602
  T0702 --> T1702
  T08 --> T0902
  T08 --> T1402
  T08 --> T1502
  T08 --> T1602
  T08 --> T1702
  T08 --> T1802
  T08 --> T1902
  T08 --> T1903
  T08 --> T2002
  T08 --> T2102
  T08 --> T2302
  T08 --> T2402
  T2702 --> T2801
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T03 external
  class T06 external
  class T08 external
```

定位　[01](01-baseline.md) [03](03-workspace.md) [05.01](05.01.md) [06](06-package.md) [07.02](07.02.md) [08](08-rules.md) [09.02](09.02.md) [14.02](14.02.md) [15.02](15.02.md) [16.02](16.02.md) [17.02](17.02.md) [18.02](18.02.md) [19.02](19.02.md) [19.03](19.03.md) [20.02](20.02.md) [21.02](21.02.md) [22.02](22.02.md) [23.02](23.02.md) [24.02](24.02.md) [25.02](25.02.md) [26.02](26.02.md) [27.02](27.02.md) [28.01](28.01.md)

### 分项依赖

按目标编号分组。图下编号可跳到相应任务。

[02](#g02) · [04](#g04) · [05](#g05) · [07](#g07) · [09](#g09) · [10](#g10) · [11](#g11) · [12](#g12) · [13](#g13) · [14](#g14) · [15](#g15) · [16](#g16) · [17](#g17) · [18](#g18) · [19](#g19) · [20](#g20) · [21](#g21) · [22](#g22) · [23](#g23) · [24](#g24) · [25](#g25) · [26](#g26) · [27](#g27) · [28](#g28)

<a id="g02"></a>

#### 02　裁定候选拒绝与撤回语义

[里程碑](02-review-semantics.md) · [返回主线](#graph)

<details><summary>展开 5 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T0201["02.01 锁定逐项拒绝与整组排除的判定表"]
  T0202["02.02 测试 核验审核规则的生成结果与反向依赖"]
  T0203["02.03 测试 验证审核不变量及缓存失效"]
  T0204["02.04 测试 验证候选来源与发布冲突的整包拒绝"]
  T0205["02.05 测试 回放撤回前后的审核历史"]
  T06["06"]
  T08["08"]
  T0901["09.01"]
  T01 --> T0201
  T0201 --> T0202
  T0201 --> T0203
  T0201 --> T0204
  T0201 --> T0205
  T06 --> T0204
  T06 --> T0205
  T08 --> T0202
  T0901 --> T0205
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T06 external
  class T08 external
  class T0901 external
```

定位　[01](01-baseline.md) [02.01](02.01.md) [02.02](02.02.md) [02.03](02.03.md) [02.04](02.04.md) [02.05](02.05.md) [06](06-package.md) [08](08-rules.md) [09.01](09.01.md)

</details>

<a id="g04"></a>

#### 04　验证 LadybugDB 与原生依赖组合

[里程碑](04-native.md) · [返回主线](#graph)

<details><summary>展开 4 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T0401["04.01 测试 验证原生数据库读写能力"]
  T0402["04.02 锁定原生构建与运行库组合"]
  T0403["04.03 测试 验证连接超时与取消隔离"]
  T0404["04.04 测试 核验四平台原生样本"]
  T03 --> T0401
  T03 --> T0402
  T0401 --> T0403
  T0401 --> T0404
  T0402 --> T0404
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
```

定位　[03](03-workspace.md) [04.01](04.01.md) [04.02](04.02.md) [04.03](04.03.md) [04.04](04.04.md)

</details>

<a id="g05"></a>

#### 05　建立 GitHub Actions 基础检查

[里程碑](05-checks.md) · [返回主线](#graph)

<details><summary>展开 6 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T03["03"]
  T0501["05.01 测试 验收基础检查与失败汇总"]
  T0502["05.02 约束拉取请求的权限与触发范围"]
  T0503["05.03 测试 验证生成物漂移与证明回归阻断"]
  T0504["05.04 测试 验证 Rust 与桌面检查的失败路径"]
  T0505["05.05 测试 核实四平台原生依赖与执行配额"]
  T0506["05.06 接入同提交参考结果差分检查"]
  T08["08"]
  T1401["14.01"]
  T01 --> T0502
  T03 --> T0501
  T03 --> T0504
  T03 --> T0505
  T0502 --> T0501
  T08 --> T0503
  T1401 --> T0506
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T03 external
  class T08 external
  class T1401 external
```

定位　[01](01-baseline.md) [03](03-workspace.md) [05.01](05.01.md) [05.02](05.02.md) [05.03](05.03.md) [05.04](05.04.md) [05.05](05.05.md) [05.06](05.06.md) [08](08-rules.md) [14.01](14.01.md)

</details>

<a id="g07"></a>

#### 07　实现本地对象与原子发布

[里程碑](07-archive.md) · [返回主线](#graph)

<details><summary>展开 13 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T0701["07.01 定义版本化存储接口"]
  T0702["07.02 原子提交持久化发布"]
  T0703["07.03 建立 162 项输入关系的物理映射"]
  T0704["07.04 测试 核验不可变原文归档"]
  T0705["07.05 测试 验证文件和目录的持久化屏障"]
  T0706["07.06 持久化活动域与身份分配历史"]
  T0707["07.07 维护事实的多来源贡献"]
  T0708["07.08 暂存并校验完整发布候选"]
  T03 --> T0701
  T03 --> T0703
  T03 --> T0704
  T03 --> T0708
  T06 --> T0701
  T06 --> T0706
  T06 --> T0707
  T0701 --> T0702
  T0701 --> T0703
  T0701 --> T0706
  T0701 --> T0707
  T0701 --> T0708
  T0703 --> T0708
  T0704 --> T0705
  T0706 --> T0708
  T0707 --> T0708
  T0708 --> T0702
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
```

定位　[03](03-workspace.md) [06](06-package.md) [07.01](07.01.md) [07.02](07.02.md) [07.03](07.03.md) [07.04](07.04.md) [07.05](07.05.md) [07.06](07.06.md) [07.07](07.07.md) [07.08](07.08.md)

```mermaid
flowchart LR
  T0701["07.01"]
  T0702["07.02"]
  T0703["07.03"]
  T0706["07.06"]
  T0707["07.07"]
  T0708["07.08"]
  T0709["07.09 隔离发布读者与暂存写入"]
  T0710["07.10 测试 验证提交中断的可见状态"]
  T07101["07.101 测试 发布切换与归档回收"]
  T0711["07.11 安全回收无引用归档"]
  T0712["07.12 测试 核对持久目录无损导出"]
  T0701 --> T0709
  T0702 --> T07101
  T0703 --> T0709
  T0703 --> T0712
  T0706 --> T0712
  T0707 --> T0712
  T0708 --> T0710
  T0708 --> T07101
  T0708 --> T0711
  T0709 --> T0710
  T0709 --> T0711
  T0709 --> T0712
  T0711 --> T07101
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0701 external
  class T0702 external
  class T0703 external
  class T0706 external
  class T0707 external
  class T0708 external
```

定位　[07.01](07.01.md) [07.02](07.02.md) [07.03](07.03.md) [07.06](07.06.md) [07.07](07.07.md) [07.08](07.08.md) [07.09](07.09.md) [07.10](07.10.md) [07.101](07.101.md) [07.11](07.11.md) [07.12](07.12.md)

</details>

<a id="g09"></a>

#### 09　实现普通查询与组合语义

[里程碑](09-query.md) · [返回主线](#graph)

<details><summary>展开 13 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T0701["07.01"]
  T0702["07.02"]
  T08["08"]
  T0901["09.01 固定版本化查询接口与错误边界"]
  T0902["09.02 测试 对照持久化后端和参考解释器"]
  T0903["09.03 补齐有序分页和游标续读"]
  T0904["09.04 测试 验证量词剪枝与预算传播"]
  T0905["09.05 测试 核对版本选择与文件生效条件"]
  T0906["09.06 生成目标内作用域与控制流后继"]
  T0907["09.07 测试 核对协议路由和共享区域匹配"]
  T0908["09.08 测试 核对观测覆盖和联合父组"]
  T1401["14.01"]
  T03 --> T0901
  T06 --> T0901
  T0701 --> T0902
  T0702 --> T0902
  T08 --> T0901
  T08 --> T0904
  T0901 --> T0902
  T0901 --> T0903
  T0901 --> T0904
  T0901 --> T0905
  T0901 --> T0906
  T0901 --> T0907
  T0901 --> T0908
  T0903 --> T0902
  T0906 --> T0902
  T1401 --> T0902
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
  class T0701 external
  class T0702 external
  class T08 external
  class T1401 external
```

定位　[03](03-workspace.md) [06](06-package.md) [07.01](07.01.md) [07.02](07.02.md) [08](08-rules.md) [09.01](09.01.md) [09.02](09.02.md) [09.03](09.03.md) [09.04](09.04.md) [09.05](09.05.md) [09.06](09.06.md) [09.07](09.07.md) [09.08](09.08.md) [14.01](14.01.md)

```mermaid
flowchart LR
  T0201["02.01"]
  T0901["09.01"]
  T0909["09.09 测试 核对契约投影和兼容性反例"]
  T0910["09.10 测试 核对双时间支持和决策引文"]
  T0911["09.11 测试 核对变更比较与复核依赖"]
  T0912["09.12 测试 核对文档适用性与概念映射"]
  T0913["09.13 测试 核对候选清单与任务状态"]
  T0201 --> T0913
  T0901 --> T0909
  T0901 --> T0910
  T0901 --> T0911
  T0901 --> T0912
  T0901 --> T0913
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0201 external
  class T0901 external
```

定位　[02.01](02.01.md) [09.01](09.01.md) [09.09](09.09.md) [09.10](09.10.md) [09.11](09.11.md) [09.12](09.12.md) [09.13](09.13.md)

</details>

<a id="g10"></a>

#### 10　实现路径与控制流算子

[里程碑](10-paths.md) · [返回主线](#graph)

<details><summary>展开 8 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T08["08"]
  T0901["09.01"]
  T0906["09.06"]
  T1001["10.01 按上下文构造可达边索引"]
  T1002["10.02 解析作用域遮蔽与唯一绑定"]
  T1003["10.03 测试 对照出口后支配与控制依赖"]
  T1004["10.04 按对象与字段传播到达定义"]
  T1005["10.05 重建同运行的因果路径"]
  T1006["10.06 裁定拆分后的迁移意见"]
  T1007["10.07 定位变更影响的旧使用点"]
  T1008["10.08 追踪文档引用与迁移失效"]
  T03 --> T1003
  T03 --> T1004
  T08 --> T1001
  T0901 --> T1006
  T0901 --> T1008
  T0906 --> T1003
  T1001 --> T1002
  T1001 --> T1003
  T1001 --> T1005
  T1002 --> T1007
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T08 external
  class T0901 external
  class T0906 external
```

定位　[03](03-workspace.md) [08](08-rules.md) [09.01](09.01.md) [09.06](09.06.md) [10.01](10.01.md) [10.02](10.02.md) [10.03](10.03.md) [10.04](10.04.md) [10.05](10.05.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md)

</details>

<a id="g11"></a>

#### 11　实现类型赋值与方法派发

[里程碑](11-types.md) · [返回主线](#graph)

<details><summary>展开 5 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T0906["09.06"]
  T1001["10.01"]
  T1002["10.02"]
  T1101["11.01 按目标复用全局类型解"]
  T1102["11.02 测试 核对泛型成员按位替换"]
  T1103["11.03 构造静态及动态派发集合"]
  T1104["11.04 生成函数非空调用闭包"]
  T1105["11.05 对齐调用参数与示例用法"]
  T03 --> T1101
  T0906 --> T1105
  T1001 --> T1103
  T1001 --> T1104
  T1002 --> T1102
  T1101 --> T1102
  T1101 --> T1103
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T0906 external
  class T1001 external
  class T1002 external
```

定位　[03](03-workspace.md) [09.06](09.06.md) [10.01](10.01.md) [10.02](10.02.md) [11.01](11.01.md) [11.02](11.02.md) [11.03](11.03.md) [11.04](11.04.md) [11.05](11.05.md)

</details>

<a id="g12"></a>

#### 12　实现过程摘要与配对切片

[里程碑](12-balanced.md) · [返回主线](#graph)

<details><summary>展开 4 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T0901["09.01"]
  T1201["12.01 构造配对求解的局部流与调用边"]
  T1202["12.02 测试 核对递归过程的输入输出摘要"]
  T1203["12.03 测试 对照前向与反向切片"]
  T1204["12.04 限制闭包空间并验证预算终止"]
  T03 --> T1202
  T03 --> T1203
  T03 --> T1204
  T0901 --> T1201
  T1201 --> T1202
  T1201 --> T1203
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T0901 external
```

定位　[03](03-workspace.md) [09.01](09.01.md) [12.01](12.01.md) [12.02](12.02.md) [12.03](12.03.md) [12.04](12.04.md)

</details>

<a id="g13"></a>

#### 13　实现规则推理与证明轨迹

[里程碑](13-horn.md) · [返回主线](#graph)

<details><summary>展开 4 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T08["08"]
  T1301["13.01 按可见窗口生成推理种子"]
  T1302["13.02 测试 核对规则适用性与推理饱和"]
  T1303["13.03 导出并重放可检查的推理轨迹"]
  T1304["13.04 重算撤回后的支持冲突"]
  T03 --> T1302
  T03 --> T1303
  T08 --> T1301
  T1301 --> T1302
  T1301 --> T1304
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T08 external
```

定位　[03](03-workspace.md) [08](08-rules.md) [13.01](13.01.md) [13.02](13.02.md) [13.03](13.03.md) [13.04](13.04.md)

</details>

<a id="g14"></a>

#### 14　完成全关系差分验收

[里程碑](14-oracle.md) · [返回主线](#graph)

<details><summary>展开 37 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T1401["14.01 定义跨后端差分输入和答案格式"]
  T01 --> T1401
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
```

定位　[01](01-baseline.md) [14.01](14.01.md)

```mermaid
flowchart LR
  T06["06"]
  T08["08"]
  T1001["10.01"]
  T1002["10.02"]
  T1004["10.04"]
  T1005["10.05"]
  T1006["10.06"]
  T1007["10.07"]
  T1008["10.08"]
  T1101["11.01"]
  T1103["11.03"]
  T1104["11.04"]
  T1105["11.05"]
  T1201["12.01"]
  T1204["12.04"]
  T1301["13.01"]
  T1303["13.03"]
  T1304["13.04"]
  T1401["14.01"]
  T1402["14.02 测试 完成 85 项关系的最终差分验收"]
  T1403["14.03"]
  T1404["14.04"]
  T1405["14.05"]
  T1406["14.06"]
  T1407["14.07"]
  T1408["14.08"]
  T1409["14.09"]
  T1410["14.10"]
  T1411["14.11"]
  T1482["14.82"]
  T06 --> T1402
  T08 --> T1402
  T1001 --> T1402
  T1002 --> T1402
  T1004 --> T1402
  T1005 --> T1402
  T1006 --> T1402
  T1007 --> T1402
  T1008 --> T1402
  T1101 --> T1402
  T1103 --> T1402
  T1104 --> T1402
  T1105 --> T1402
  T1201 --> T1402
  T1204 --> T1402
  T1301 --> T1402
  T1303 --> T1402
  T1304 --> T1402
  T1401 --> T1402
  T1403 --> T1402
  T1404 --> T1402
  T1405 --> T1402
  T1406 --> T1402
  T1407 --> T1402
  T1408 --> T1402
  T1409 --> T1402
  T1410 --> T1402
  T1411 --> T1402
  T1482 --> T1402
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T08 external
  class T1001 external
  class T1002 external
  class T1004 external
  class T1005 external
  class T1006 external
  class T1007 external
  class T1008 external
  class T1101 external
  class T1103 external
  class T1104 external
  class T1105 external
  class T1201 external
  class T1204 external
  class T1301 external
  class T1303 external
  class T1304 external
  class T1401 external
  class T1403 external
  class T1404 external
  class T1405 external
  class T1406 external
  class T1407 external
  class T1408 external
  class T1409 external
  class T1410 external
  class T1411 external
  class T1482 external
```

定位　[06](06-package.md) [08](08-rules.md) [10.01](10.01.md) [10.02](10.02.md) [10.04](10.04.md) [10.05](10.05.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.01](11.01.md) [11.03](11.03.md) [11.04](11.04.md) [11.05](11.05.md) [12.01](12.01.md) [12.04](12.04.md) [13.01](13.01.md) [13.03](13.03.md) [13.04](13.04.md) [14.01](14.01.md) [14.02](14.02.md) [14.03](14.03.md) [14.04](14.04.md) [14.05](14.05.md) [14.06](14.06.md) [14.07](14.07.md) [14.08](14.08.md) [14.09](14.09.md) [14.10](14.10.md) [14.11](14.11.md) [14.82](14.82.md)

```mermaid
flowchart LR
  T0701["07.01"]
  T0901["09.01"]
  T1401["14.01"]
  T1403["14.03 编制全关系固定样本"]
  T1404["14.04 生成可复现的小域查询集"]
  T1405["14.05 导出 Lean 核心参考答案"]
  T1406["14.06 采集 Rust 全量求值结果"]
  T1407["14.07 采集实际持久后端的独立读数"]
  T1408["14.08 识别成员、顺序和错误类型差异"]
  T1409["14.09 缩减并归档差分失败输入"]
  T1410["14.10 覆盖边界关系与非法查询"]
  T0701 --> T1407
  T0901 --> T1406
  T0901 --> T1407
  T1401 --> T1403
  T1401 --> T1404
  T1401 --> T1405
  T1401 --> T1406
  T1401 --> T1407
  T1401 --> T1408
  T1401 --> T1409
  T1401 --> T1410
  T1408 --> T1409
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0701 external
  class T0901 external
  class T1401 external
```

定位　[07.01](07.01.md) [09.01](09.01.md) [14.01](14.01.md) [14.03](14.03.md) [14.04](14.04.md) [14.05](14.05.md) [14.06](14.06.md) [14.07](14.07.md) [14.08](14.08.md) [14.09](14.09.md) [14.10](14.10.md)

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T1401["14.01"]
  T1411["14.11 接入托管差分检查与产物传递"]
  T1450["14.50 检验仓库修订与树清单"]
  T1451["14.51 检验构建选择与依赖挂载"]
  T1452["14.52 检验发布上下文与变更基线"]
  T1453["14.53 检验归档字节长度"]
  T1454["14.54 检验语法位置与声明特征"]
  T1455["14.55 检验调用位置与参数槽"]
  T1456["14.56 检验语句次序与跳转语法"]
  T03 --> T1411
  T06 --> T1450
  T06 --> T1451
  T06 --> T1452
  T06 --> T1453
  T06 --> T1454
  T06 --> T1455
  T06 --> T1456
  T1401 --> T1411
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
  class T1401 external
```

定位　[03](03-workspace.md) [06](06-package.md) [14.01](14.01.md) [14.11](14.11.md) [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md)

```mermaid
flowchart LR
  T06["06"]
  T1457["14.57 检验文档锚点与示例位置"]
  T1458["14.58 检验可见性与使用点分析报告"]
  T1459["14.59 检验类型约束与实例化输入"]
  T1460["14.60 检验方法分派与外部声明签名"]
  T1461["14.61 检验控制流与字段访问分析报告"]
  T1462["14.62 检验装载实例与导出符号"]
  T1463["14.63 检验协议描述与字段映射"]
  T1464["14.64 检验部署路由与内存区域记录"]
  T06 --> T1457
  T06 --> T1458
  T06 --> T1459
  T06 --> T1460
  T06 --> T1461
  T06 --> T1462
  T06 --> T1463
  T06 --> T1464
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
```

定位　[06](06-package.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.62](14.62.md) [14.63](14.63.md) [14.64](14.64.md)

```mermaid
flowchart LR
  T06["06"]
  T08["08"]
  T1465["14.65 检验运行事件与父输入记录"]
  T1466["14.66 检验条款与验证报告的对应关系"]
  T1467["14.67 检验设计决策与理由引文"]
  T1468["14.68 检验主张、推理规则与人工裁定"]
  T1469["14.69 检验任务候选与审核归档"]
  T1470["14.70 检验完整性证书的签发范围"]
  T1471["14.71 检验读取探测与订阅范围"]
  T1480["14.80 测试 核对 R50 候选与 R49 独立裁定"]
  T06 --> T1465
  T06 --> T1466
  T06 --> T1467
  T06 --> T1468
  T06 --> T1469
  T06 --> T1470
  T06 --> T1471
  T06 --> T1480
  T08 --> T1480
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T08 external
```

定位　[06](06-package.md) [08](08-rules.md) [14.65](14.65.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.69](14.69.md) [14.70](14.70.md) [14.71](14.71.md) [14.80](14.80.md)

```mermaid
flowchart LR
  T06["06"]
  T08["08"]
  T1481["14.81 测试 核对设计理由与相反证词"]
  T1482["14.82 审计辅助谓词与专用后端的读取范围"]
  T1483["14.83 测试 复核字段必要性和去重键"]
  T06 --> T1481
  T06 --> T1483
  T08 --> T1481
  T08 --> T1482
  T08 --> T1483
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T08 external
```

定位　[06](06-package.md) [08](08-rules.md) [14.81](14.81.md) [14.82](14.82.md) [14.83](14.83.md)

</details>

<a id="g15"></a>

#### 15　增量提交与失效传播

[里程碑](15-incremental.md) · [返回主线](#graph)

<details><summary>展开 9 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T0201["02.01"]
  T03["03"]
  T06["06"]
  T0701["07.01"]
  T0702["07.02"]
  T08["08"]
  T0901["09.01"]
  T1401["14.01"]
  T1471["14.71"]
  T1501["15.01 定义增量提交接口"]
  T1502["15.02 测试 逐版核对增量与全算"]
  T1503["15.03 计算来源贡献差集"]
  T1504["15.04 界定生产者重提取范围"]
  T1505["15.05 测试 校验整行补丁与拒绝顺序"]
  T1506["15.06 推导完整查询读集"]
  T1507["15.07 隔离答案复用与蜜重绑"]
  T1508["15.08 接通增量发布事务"]
  T1601["16.01"]
  T0201 --> T1504
  T03 --> T1501
  T06 --> T1501
  T0701 --> T1508
  T0702 --> T1502
  T08 --> T1501
  T0901 --> T1506
  T1401 --> T1502
  T1471 --> T1502
  T1501 --> T1503
  T1501 --> T1504
  T1501 --> T1505
  T1501 --> T1506
  T1501 --> T1508
  T1503 --> T1508
  T1504 --> T1508
  T1506 --> T1507
  T1507 --> T1502
  T1508 --> T1502
  T1601 --> T1507
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0201 external
  class T03 external
  class T06 external
  class T0701 external
  class T0702 external
  class T08 external
  class T0901 external
  class T1401 external
  class T1471 external
  class T1601 external
```

定位　[02.01](02.01.md) [03](03-workspace.md) [06](06-package.md) [07.01](07.01.md) [07.02](07.02.md) [08](08-rules.md) [09.01](09.01.md) [14.01](14.01.md) [14.71](14.71.md) [15.01](15.01.md) [15.02](15.02.md) [15.03](15.03.md) [15.04](15.04.md) [15.05](15.05.md) [15.06](15.06.md) [15.07](15.07.md) [15.08](15.08.md) [16.01](16.01.md)

```mermaid
flowchart LR
  T1501["15.01"]
  T1580["15.80 测试 校验跨仓变更对下游的影响"]
  T1801["18.01"]
  T1501 --> T1580
  T1801 --> T1580
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1501 external
  class T1801 external
```

定位　[15.01](15.01.md) [15.80](15.80.md) [18.01](18.01.md)

</details>

<a id="g16"></a>

#### 16　实现蜜回放和灾后恢复

[里程碑](16-honey.md) · [返回主线](#graph)

<details><summary>展开 10 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T0201["02.01"]
  T03["03"]
  T06["06"]
  T0701["07.01"]
  T0702["07.02"]
  T08["08"]
  T0901["09.01"]
  T1453["14.53"]
  T1601["16.01 定义蜜的导出与核验协议"]
  T1602["16.02 测试 验证脱仓回放与灾后恢复"]
  T1603["16.03 按版本定位蜜的原文"]
  T1604["16.04 导出完整读集与否定依据"]
  T1605["16.05 保留理由引文与审核原件"]
  T1606["16.06 测试 对照可信发布复核蜜"]
  T1607["16.07 分块传输可重放的蜜"]
  T1608["16.08 测试 校验恢复基线与父发布链"]
  T1609["16.09"]
  T1610["16.10"]
  T0201 --> T1605
  T03 --> T1603
  T06 --> T1601
  T06 --> T1608
  T0701 --> T1608
  T0702 --> T1602
  T08 --> T1601
  T0901 --> T1604
  T1453 --> T1602
  T1601 --> T1602
  T1601 --> T1603
  T1601 --> T1604
  T1601 --> T1605
  T1601 --> T1607
  T1603 --> T1605
  T1604 --> T1606
  T1605 --> T1606
  T1606 --> T1602
  T1607 --> T1602
  T1609 --> T1602
  T1610 --> T1602
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0201 external
  class T03 external
  class T06 external
  class T0701 external
  class T0702 external
  class T08 external
  class T0901 external
  class T1453 external
  class T1609 external
  class T1610 external
```

定位　[02.01](02.01.md) [03](03-workspace.md) [06](06-package.md) [07.01](07.01.md) [07.02](07.02.md) [08](08-rules.md) [09.01](09.01.md) [14.53](14.53.md) [16.01](16.01.md) [16.02](16.02.md) [16.03](16.03.md) [16.04](16.04.md) [16.05](16.05.md) [16.06](16.06.md) [16.07](16.07.md) [16.08](16.08.md) [16.09](16.09.md) [16.10](16.10.md)

```mermaid
flowchart LR
  T06["06"]
  T0701["07.01"]
  T0703["07.03"]
  T0706["07.06"]
  T0707["07.07"]
  T0709["07.09"]
  T1501["15.01"]
  T1609["16.09 逐版重放历史并核对差异"]
  T1610["16.10 安全切换恢复结果"]
  T06 --> T1609
  T0701 --> T1609
  T0703 --> T1609
  T0706 --> T1609
  T0707 --> T1609
  T0709 --> T1609
  T0709 --> T1610
  T1501 --> T1609
  T1609 --> T1610
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T0701 external
  class T0703 external
  class T0706 external
  class T0707 external
  class T0709 external
  class T1501 external
```

定位　[06](06-package.md) [07.01](07.01.md) [07.03](07.03.md) [07.06](07.06.md) [07.07](07.07.md) [07.09](07.09.md) [15.01](15.01.md) [16.09](16.09.md) [16.10](16.10.md)

</details>

<a id="g17"></a>

#### 17　实现本机服务与并发读取

[里程碑](17-daemon.md) · [返回主线](#graph)

<details><summary>展开 23 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T0701["07.01"]
  T0702["07.02"]
  T0901["09.01"]
  T1701["17.01 定义版本化本机服务协议"]
  T1702["17.02 测试 验证常驻服务与热切换"]
  T1703["17.03 落实本机单实例与端点保护"]
  T1704["17.04 实现分帧和连接生命周期"]
  T1705["17.05 执行会话授权与撤权"]
  T1706["17.06 绑定读租约与分页游标"]
  T1707["17.07 限制队列与大结果资源"]
  T1708["17.08 隔离数据库中断回调"]
  T1709["17.09"]
  T1710["17.10"]
  T1711["17.11"]
  T1712["17.12"]
  T03 --> T1701
  T03 --> T1708
  T06 --> T1701
  T0701 --> T1703
  T0701 --> T1706
  T0702 --> T1702
  T0901 --> T1706
  T1701 --> T1703
  T1701 --> T1704
  T1701 --> T1706
  T1701 --> T1707
  T1703 --> T1705
  T1704 --> T1705
  T1705 --> T1702
  T1706 --> T1702
  T1707 --> T1708
  T1708 --> T1702
  T1709 --> T1702
  T1710 --> T1702
  T1711 --> T1702
  T1712 --> T1702
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
  class T0701 external
  class T0702 external
  class T0901 external
  class T1709 external
  class T1710 external
  class T1711 external
  class T1712 external
```

定位　[03](03-workspace.md) [06](06-package.md) [07.01](07.01.md) [07.02](07.02.md) [09.01](09.01.md) [17.01](17.01.md) [17.02](17.02.md) [17.03](17.03.md) [17.04](17.04.md) [17.05](17.05.md) [17.06](17.06.md) [17.07](17.07.md) [17.08](17.08.md) [17.09](17.09.md) [17.10](17.10.md) [17.11](17.11.md) [17.12](17.12.md)

```mermaid
flowchart LR
  T0701["07.01"]
  T0901["09.01"]
  T1501["15.01"]
  T1601["16.01"]
  T1701["17.01"]
  T1704["17.04"]
  T1706["17.06"]
  T1707["17.07"]
  T1709["17.09 管理共享计算和断线取消"]
  T1710["17.10 防止旧构建覆盖新目标"]
  T1711["17.11 回收过期发布与引用"]
  T1712["17.12 隔离查询执行权限"]
  T1713["17.13 登记本机操作及跨端数据类型"]
  T1714["17.14 保存工作区与依赖配置"]
  T1715["17.15 编排首次构建和增量任务"]
  T1716["17.16 提供进度订阅与任务控制"]
  T1801["18.01"]
  T0701 --> T1710
  T0701 --> T1711
  T0901 --> T1709
  T0901 --> T1712
  T1501 --> T1710
  T1501 --> T1715
  T1601 --> T1712
  T1701 --> T1710
  T1701 --> T1712
  T1701 --> T1713
  T1701 --> T1714
  T1701 --> T1715
  T1701 --> T1716
  T1704 --> T1709
  T1706 --> T1711
  T1707 --> T1709
  T1801 --> T1710
  T1801 --> T1714
  T1801 --> T1715
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0701 external
  class T0901 external
  class T1501 external
  class T1601 external
  class T1701 external
  class T1704 external
  class T1706 external
  class T1707 external
  class T1801 external
```

定位　[07.01](07.01.md) [09.01](09.01.md) [15.01](15.01.md) [16.01](16.01.md) [17.01](17.01.md) [17.04](17.04.md) [17.06](17.06.md) [17.07](17.07.md) [17.09](17.09.md) [17.10](17.10.md) [17.11](17.11.md) [17.12](17.12.md) [17.13](17.13.md) [17.14](17.14.md) [17.15](17.15.md) [17.16](17.16.md) [18.01](18.01.md)

```mermaid
flowchart LR
  T0701["07.01"]
  T0901["09.01"]
  T1601["16.01"]
  T1701["17.01"]
  T1717["17.17 提供概览和发布历史读取"]
  T1718["17.18 接通符号、引用、调用与影响查询"]
  T1719["17.19 提供双版本比较与兼容性结果"]
  T1720["17.20 提供审核读写与提议隔离"]
  T1721["17.21 连接搜索、原文和蜜导出"]
  T1722["17.22 保存资源设置并生成脱敏诊断"]
  T2001["20.01"]
  T2201["22.01"]
  T0701 --> T1717
  T0901 --> T1718
  T0901 --> T1719
  T1601 --> T1721
  T1701 --> T1717
  T1701 --> T1718
  T1701 --> T1719
  T1701 --> T1720
  T1701 --> T1721
  T1701 --> T1722
  T2001 --> T1720
  T2201 --> T1721
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0701 external
  class T0901 external
  class T1601 external
  class T1701 external
  class T2001 external
  class T2201 external
```

定位　[07.01](07.01.md) [09.01](09.01.md) [16.01](16.01.md) [17.01](17.01.md) [17.17](17.17.md) [17.18](17.18.md) [17.19](17.19.md) [17.20](17.20.md) [17.21](17.21.md) [17.22](17.22.md) [20.01](20.01.md) [22.01](22.01.md)

```mermaid
flowchart LR
  T1713["17.13"]
  T1714["17.14"]
  T1715["17.15"]
  T1716["17.16"]
  T1717["17.17"]
  T1718["17.18"]
  T1719["17.19"]
  T1720["17.20"]
  T1721["17.21"]
  T1722["17.22"]
  T1723["17.23 测试 核对桌面和 Agent 的接口覆盖"]
  T2303["23.03"]
  T2408["24.08"]
  T1713 --> T1723
  T1714 --> T1723
  T1715 --> T1723
  T1716 --> T1723
  T1717 --> T1723
  T1718 --> T1723
  T1719 --> T1723
  T1720 --> T1723
  T1721 --> T1723
  T1722 --> T1723
  T2303 --> T1723
  T2408 --> T1723
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1713 external
  class T1714 external
  class T1715 external
  class T1716 external
  class T1717 external
  class T1718 external
  class T1719 external
  class T1720 external
  class T1721 external
  class T1722 external
  class T2303 external
  class T2408 external
```

定位　[17.13](17.13.md) [17.14](17.14.md) [17.15](17.15.md) [17.16](17.16.md) [17.17](17.17.md) [17.18](17.18.md) [17.19](17.19.md) [17.20](17.20.md) [17.21](17.21.md) [17.22](17.22.md) [17.23](17.23.md) [23.03](23.03.md) [24.08](24.08.md)

</details>

<a id="g18"></a>

#### 18　接入 Git 与跨仓依赖

[里程碑](18-workspace-input.md) · [返回主线](#graph)

<details><summary>展开 11 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T1450["14.50"]
  T1451["14.51"]
  T1452["14.52"]
  T1501["15.01"]
  T1801["18.01 定义工作区输入契约"]
  T1802["18.02 测试 验证跨仓版本绑定与回放"]
  T1803["18.03 建立不可变快照模型"]
  T1804["18.04 解析受权 Git 仓库与提交"]
  T1805["18.05 采集工作树字节差异"]
  T1806["18.06 规范构建与生产者清单"]
  T1807["18.07 解析跨仓依赖挂载槽"]
  T1808["18.08 组装可追溯的分析输入"]
  T1809["18.09"]
  T1810["18.10 测试"]
  T1811["18.11"]
  T03 --> T1801
  T06 --> T1803
  T1450 --> T1802
  T1451 --> T1802
  T1452 --> T1802
  T1501 --> T1808
  T1801 --> T1803
  T1801 --> T1804
  T1801 --> T1806
  T1803 --> T1807
  T1803 --> T1808
  T1804 --> T1805
  T1804 --> T1807
  T1805 --> T1808
  T1806 --> T1808
  T1807 --> T1802
  T1808 --> T1802
  T1809 --> T1802
  T1810 --> T1802
  T1811 --> T1802
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
  class T1450 external
  class T1451 external
  class T1452 external
  class T1501 external
  class T1809 external
  class T1810 external
  class T1811 external
```

定位　[03](03-workspace.md) [06](06-package.md) [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [15.01](15.01.md) [18.01](18.01.md) [18.02](18.02.md) [18.03](18.03.md) [18.04](18.04.md) [18.05](18.05.md) [18.06](18.06.md) [18.07](18.07.md) [18.08](18.08.md) [18.09](18.09.md) [18.10](18.10.md) [18.11](18.11.md)

```mermaid
flowchart LR
  T1701["17.01"]
  T1801["18.01"]
  T1803["18.03"]
  T1804["18.04"]
  T1806["18.06"]
  T1807["18.07"]
  T1809["18.09 实现监听与漏报复扫"]
  T1810["18.10 测试 复核构建目标代次"]
  T1811["18.11 代码仓定时更新与分支管理"]
  T1701 --> T1810
  T1701 --> T1811
  T1801 --> T1809
  T1803 --> T1810
  T1803 --> T1811
  T1804 --> T1809
  T1804 --> T1811
  T1806 --> T1810
  T1806 --> T1811
  T1807 --> T1811
  T1809 --> T1811
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1701 external
  class T1801 external
  class T1803 external
  class T1804 external
  class T1806 external
  class T1807 external
```

定位　[17.01](17.01.md) [18.01](18.01.md) [18.03](18.03.md) [18.04](18.04.md) [18.06](18.06.md) [18.07](18.07.md) [18.09](18.09.md) [18.10](18.10.md) [18.11](18.11.md)

</details>

<a id="g19"></a>

#### 19　接入仓颉与 ArkTS

[里程碑](19-languages.md) · [返回主线](#graph)

<details><summary>展开 29 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T06["06"]
  T1454["14.54"]
  T1455["14.55"]
  T1456["14.56"]
  T1458["14.58"]
  T1459["14.59"]
  T1460["14.60"]
  T1461["14.61"]
  T1470["14.70"]
  T1901["19.01 定义语言分析器输入与事实交付契约"]
  T1902["19.02 测试 验收仓颉跨仓查询与增量重建"]
  T1910["19.10"]
  T1917["19.17"]
  T1919["19.19"]
  T1922["19.22"]
  T1924["19.24"]
  T1925["19.25"]
  T1926["19.26"]
  T1927["19.27"]
  T1928["19.28"]
  T1929["19.29"]
  T03 --> T1901
  T06 --> T1901
  T1454 --> T1902
  T1455 --> T1902
  T1456 --> T1902
  T1458 --> T1902
  T1459 --> T1902
  T1460 --> T1902
  T1461 --> T1902
  T1470 --> T1902
  T1901 --> T1902
  T1910 --> T1902
  T1917 --> T1902
  T1919 --> T1902
  T1922 --> T1902
  T1924 --> T1902
  T1925 --> T1902
  T1926 --> T1902
  T1927 --> T1902
  T1928 --> T1902
  T1929 --> T1902
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T06 external
  class T1454 external
  class T1455 external
  class T1456 external
  class T1458 external
  class T1459 external
  class T1460 external
  class T1461 external
  class T1470 external
  class T1910 external
  class T1917 external
  class T1919 external
  class T1922 external
  class T1924 external
  class T1925 external
  class T1926 external
  class T1927 external
  class T1928 external
  class T1929 external
```

定位　[03](03-workspace.md) [06](06-package.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.70](14.70.md) [19.01](19.01.md) [19.02](19.02.md) [19.10](19.10.md) [19.17](19.17.md) [19.19](19.19.md) [19.22](19.22.md) [19.24](19.24.md) [19.25](19.25.md) [19.26](19.26.md) [19.27](19.27.md) [19.28](19.28.md) [19.29](19.29.md)

```mermaid
flowchart LR
  T03["03"]
  T1454["14.54"]
  T1455["14.55"]
  T1456["14.56"]
  T1458["14.58"]
  T1459["14.59"]
  T1460["14.60"]
  T1461["14.61"]
  T1470["14.70"]
  T1901["19.01"]
  T1903["19.03 测试 验收 ArkTS 跨仓查询与增量重建"]
  T1904["19.04 统一源码字节定位与出现点身份"]
  T1905["19.05 锁定仓颉语法来源并核实分发授权"]
  T1906["19.06 锁定 ArkTS 语法与扫描器依赖"]
  T1911["19.11"]
  T1918["19.18"]
  T1920["19.20"]
  T1923["19.23"]
  T1924["19.24"]
  T1925["19.25"]
  T1926["19.26"]
  T1927["19.27"]
  T1928["19.28"]
  T1929["19.29"]
  T03 --> T1905
  T03 --> T1906
  T1454 --> T1903
  T1455 --> T1903
  T1456 --> T1903
  T1458 --> T1903
  T1459 --> T1903
  T1460 --> T1903
  T1461 --> T1903
  T1470 --> T1903
  T1901 --> T1903
  T1901 --> T1904
  T1911 --> T1903
  T1918 --> T1903
  T1920 --> T1903
  T1923 --> T1903
  T1924 --> T1903
  T1925 --> T1903
  T1926 --> T1903
  T1927 --> T1903
  T1928 --> T1903
  T1929 --> T1903
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T1454 external
  class T1455 external
  class T1456 external
  class T1458 external
  class T1459 external
  class T1460 external
  class T1461 external
  class T1470 external
  class T1901 external
  class T1911 external
  class T1918 external
  class T1920 external
  class T1923 external
  class T1924 external
  class T1925 external
  class T1926 external
  class T1927 external
  class T1928 external
  class T1929 external
```

定位　[03](03-workspace.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.70](14.70.md) [19.01](19.01.md) [19.03](19.03.md) [19.04](19.04.md) [19.05](19.05.md) [19.06](19.06.md) [19.11](19.11.md) [19.18](19.18.md) [19.20](19.20.md) [19.23](19.23.md) [19.24](19.24.md) [19.25](19.25.md) [19.26](19.26.md) [19.27](19.27.md) [19.28](19.28.md) [19.29](19.29.md)

```mermaid
flowchart LR
  T1901["19.01"]
  T1904["19.04"]
  T1905["19.05"]
  T1906["19.06"]
  T1907["19.07 建立语法加载与增量解析边界"]
  T1908["19.08 解析仓颉声明与调用节点"]
  T1909["19.09 解析 ArkTS 声明与调用节点"]
  T1910["19.10 采集仓颉编译器语义与宏来源"]
  T1911["19.11 采集 ArkTS 编译器类型与模块报告"]
  T1912["19.12 提取仓颉词法作用域与符号"]
  T1913["19.13 提取 ArkTS 词法作用域与符号"]
  T1914["19.14 投影仓颉类型、签名与继承约束"]
  T1901 --> T1907
  T1901 --> T1910
  T1901 --> T1911
  T1904 --> T1907
  T1904 --> T1910
  T1904 --> T1911
  T1905 --> T1908
  T1906 --> T1909
  T1907 --> T1908
  T1907 --> T1909
  T1908 --> T1912
  T1909 --> T1913
  T1910 --> T1914
  T1912 --> T1914
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1901 external
  class T1904 external
  class T1905 external
  class T1906 external
```

定位　[19.01](19.01.md) [19.04](19.04.md) [19.05](19.05.md) [19.06](19.06.md) [19.07](19.07.md) [19.08](19.08.md) [19.09](19.09.md) [19.10](19.10.md) [19.11](19.11.md) [19.12](19.12.md) [19.13](19.13.md) [19.14](19.14.md)

```mermaid
flowchart LR
  T1801["18.01"]
  T1901["19.01"]
  T1904["19.04"]
  T1910["19.10"]
  T1911["19.11"]
  T1912["19.12"]
  T1913["19.13"]
  T1914["19.14"]
  T1915["19.15 投影 ArkTS 类型、成员与继承约束"]
  T1916["19.16 统一调用点、参数位置与方法槽"]
  T1917["19.17 生成仓颉控制流与异常事实"]
  T1918["19.18 生成 ArkTS 控制流与异常事实"]
  T1919["19.19 提取仓颉字段读写与过程值流"]
  T1920["19.20 提取 ArkTS 字段读写与过程值流"]
  T1921["19.21 测试 校验查找范围完整性与证书撤销"]
  T1922["19.22 解析仓颉跨仓导入与调用目标"]
  T1801 --> T1922
  T1901 --> T1916
  T1901 --> T1921
  T1901 --> T1922
  T1904 --> T1916
  T1904 --> T1921
  T1904 --> T1922
  T1910 --> T1917
  T1911 --> T1915
  T1911 --> T1918
  T1912 --> T1917
  T1912 --> T1922
  T1913 --> T1915
  T1913 --> T1918
  T1914 --> T1919
  T1914 --> T1922
  T1915 --> T1920
  T1916 --> T1919
  T1916 --> T1920
  T1916 --> T1922
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1801 external
  class T1901 external
  class T1904 external
  class T1910 external
  class T1911 external
  class T1912 external
  class T1913 external
  class T1914 external
```

定位　[18.01](18.01.md) [19.01](19.01.md) [19.04](19.04.md) [19.10](19.10.md) [19.11](19.11.md) [19.12](19.12.md) [19.13](19.13.md) [19.14](19.14.md) [19.15](19.15.md) [19.16](19.16.md) [19.17](19.17.md) [19.18](19.18.md) [19.19](19.19.md) [19.20](19.20.md) [19.21](19.21.md) [19.22](19.22.md)

```mermaid
flowchart LR
  T06["06"]
  T1501["15.01"]
  T1801["18.01"]
  T1901["19.01"]
  T1904["19.04"]
  T1905["19.05"]
  T1906["19.06"]
  T1907["19.07"]
  T1913["19.13"]
  T1915["19.15"]
  T1916["19.16"]
  T1923["19.23 解析 ArkTS 跨仓模块与重导出"]
  T1924["19.24 维护分析结果的增量失效与来源"]
  T1925["19.25 提取声明演化特征与使用点键"]
  T1926["19.26 提取注解、文档锚点与协议声明"]
  T1927["19.27 关联原生接口、导出符号与调试位置"]
  T1928["19.28 发布可脱仓重放的分析事实包"]
  T1929["19.29 交付无需用户编译的双语言解析组件"]
  T06 --> T1928
  T1501 --> T1924
  T1801 --> T1923
  T1801 --> T1924
  T1901 --> T1923
  T1901 --> T1924
  T1901 --> T1927
  T1901 --> T1928
  T1904 --> T1923
  T1904 --> T1925
  T1904 --> T1926
  T1904 --> T1927
  T1904 --> T1928
  T1905 --> T1929
  T1906 --> T1929
  T1907 --> T1929
  T1913 --> T1923
  T1915 --> T1923
  T1916 --> T1923
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T1501 external
  class T1801 external
  class T1901 external
  class T1904 external
  class T1905 external
  class T1906 external
  class T1907 external
  class T1913 external
  class T1915 external
  class T1916 external
```

定位　[06](06-package.md) [15.01](15.01.md) [18.01](18.01.md) [19.01](19.01.md) [19.04](19.04.md) [19.05](19.05.md) [19.06](19.06.md) [19.07](19.07.md) [19.13](19.13.md) [19.15](19.15.md) [19.16](19.16.md) [19.23](19.23.md) [19.24](19.24.md) [19.25](19.25.md) [19.26](19.26.md) [19.27](19.27.md) [19.28](19.28.md) [19.29](19.29.md)

</details>

<a id="g20"></a>

#### 20　接入文档与审核

[里程碑](20-documents.md) · [返回主线](#graph)

<details><summary>展开 13 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T0201["02.01"]
  T03["03"]
  T1457["14.57"]
  T1466["14.66"]
  T1467["14.67"]
  T1468["14.68"]
  T1469["14.69"]
  T1470["14.70"]
  T1501["15.01"]
  T1601["16.01"]
  T2001["20.01 定义文档与审核输入接口"]
  T2002["20.02 测试 验证文档修订、否决与回放"]
  T2003["20.03 解析 Markdown 片段与原文锚点"]
  T2004["20.04 判定文档适用区间与替代关系"]
  T2005["20.05"]
  T2006["20.06"]
  T2007["20.07"]
  T2010["20.10"]
  T2011["20.11"]
  T2012["20.12"]
  T2013["20.13"]
  T0201 --> T2001
  T03 --> T2001
  T1457 --> T2002
  T1466 --> T2002
  T1467 --> T2002
  T1468 --> T2002
  T1469 --> T2002
  T1470 --> T2002
  T1501 --> T2002
  T1601 --> T2002
  T2001 --> T2002
  T2001 --> T2003
  T2001 --> T2004
  T2003 --> T2002
  T2004 --> T2002
  T2005 --> T2002
  T2006 --> T2002
  T2007 --> T2002
  T2010 --> T2002
  T2011 --> T2002
  T2012 --> T2002
  T2013 --> T2002
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0201 external
  class T03 external
  class T1457 external
  class T1466 external
  class T1467 external
  class T1468 external
  class T1469 external
  class T1470 external
  class T1501 external
  class T1601 external
  class T2005 external
  class T2006 external
  class T2007 external
  class T2010 external
  class T2011 external
  class T2012 external
  class T2013 external
```

定位　[02.01](02.01.md) [03](03-workspace.md) [14.57](14.57.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.69](14.69.md) [14.70](14.70.md) [15.01](15.01.md) [16.01](16.01.md) [20.01](20.01.md) [20.02](20.02.md) [20.03](20.03.md) [20.04](20.04.md) [20.05](20.05.md) [20.06](20.06.md) [20.07](20.07.md) [20.10](20.10.md) [20.11](20.11.md) [20.12](20.12.md) [20.13](20.13.md)

```mermaid
flowchart LR
  T06["06"]
  T1501["15.01"]
  T1601["16.01"]
  T2001["20.01"]
  T2003["20.03"]
  T2004["20.04"]
  T2005["20.05 解析跨文档引用与示例调用"]
  T2006["20.06 导入显式契约及验证记录"]
  T2007["20.07 冻结提议任务与分类输出"]
  T2008["20.08 测试 核验人工裁定与撤回来源"]
  T2009["20.09 测试 核对候选全量清单与逐项否决"]
  T2010["20.10 导入概念映射与主张推导"]
  T2011["20.11 追溯设计决策和反对理由"]
  T2012["20.12 跟踪代码变更触发文档复核"]
  T06 --> T2008
  T1501 --> T2012
  T1601 --> T2008
  T2001 --> T2006
  T2001 --> T2007
  T2001 --> T2008
  T2001 --> T2010
  T2003 --> T2005
  T2003 --> T2011
  T2004 --> T2009
  T2005 --> T2012
  T2007 --> T2008
  T2007 --> T2009
  T2008 --> T2009
  T2010 --> T2011
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T1501 external
  class T1601 external
  class T2001 external
  class T2003 external
  class T2004 external
```

定位　[06](06-package.md) [15.01](15.01.md) [16.01](16.01.md) [20.01](20.01.md) [20.03](20.03.md) [20.04](20.04.md) [20.05](20.05.md) [20.06](20.06.md) [20.07](20.07.md) [20.08](20.08.md) [20.09](20.09.md) [20.10](20.10.md) [20.11](20.11.md) [20.12](20.12.md)

```mermaid
flowchart LR
  T06["06"]
  T2001["20.01"]
  T2013["20.13 归档跨版本对应与迁移裁定"]
  T06 --> T2013
  T2001 --> T2013
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T2001 external
```

定位　[06](06-package.md) [20.01](20.01.md) [20.13](20.13.md)

</details>

<a id="g21"></a>

#### 21　接入协议与运行记录

[里程碑](21-runtime.md) · [返回主线](#graph)

<details><summary>展开 11 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T1462["14.62"]
  T1463["14.63"]
  T1464["14.64"]
  T1465["14.65"]
  T1470["14.70"]
  T1601["16.01"]
  T2101["21.01 定义部署与运行报告接口"]
  T2102["21.02 测试 验证协议路径与观测因果链"]
  T2103["21.03 解析 RPC 操作与端点方向"]
  T2104["21.04 导入 IPC 端点与通道绑定"]
  T2105["21.05 测试 核验部署路由和门控"]
  T2106["21.06 追踪协议字段到消费者"]
  T2107["21.07 还原共享内存区间与对象代次"]
  T2108["21.08 关联外部声明与实际加载库"]
  T2109["21.09"]
  T03 --> T2101
  T1462 --> T2102
  T1463 --> T2102
  T1464 --> T2102
  T1465 --> T2102
  T1470 --> T2102
  T1601 --> T2102
  T2101 --> T2102
  T2101 --> T2103
  T2101 --> T2104
  T2101 --> T2105
  T2101 --> T2107
  T2101 --> T2108
  T2103 --> T2102
  T2103 --> T2105
  T2103 --> T2106
  T2104 --> T2102
  T2104 --> T2105
  T2106 --> T2102
  T2107 --> T2102
  T2108 --> T2102
  T2109 --> T2102
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T1462 external
  class T1463 external
  class T1464 external
  class T1465 external
  class T1470 external
  class T1601 external
  class T2109 external
```

定位　[03](03-workspace.md) [14.62](14.62.md) [14.63](14.63.md) [14.64](14.64.md) [14.65](14.65.md) [14.70](14.70.md) [16.01](16.01.md) [21.01](21.01.md) [21.02](21.02.md) [21.03](21.03.md) [21.04](21.04.md) [21.05](21.05.md) [21.06](21.06.md) [21.07](21.07.md) [21.08](21.08.md) [21.09](21.09.md)

```mermaid
flowchart LR
  T06["06"]
  T1601["16.01"]
  T2101["21.01"]
  T2109["21.09 归档运行事件与观测效应"]
  T2110["21.10 测试 校验联合父组和因果路径"]
  T2111["21.11 测试 验证采集覆盖证书和缺失状态"]
  T06 --> T2111
  T1601 --> T2110
  T1601 --> T2111
  T2101 --> T2109
  T2109 --> T2110
  T2109 --> T2111
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T06 external
  class T1601 external
  class T2101 external
```

定位　[06](06-package.md) [16.01](16.01.md) [21.01](21.01.md) [21.09](21.09.md) [21.10](21.10.md) [21.11](21.11.md)

</details>

<a id="g22"></a>

#### 22　实现离线混合检索

[里程碑](22-search.md) · [返回主线](#graph)

<details><summary>展开 10 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T0701["07.01"]
  T1701["17.01"]
  T1901["19.01"]
  T2001["20.01"]
  T2201["22.01 固定离线检索协议与索引身份"]
  T2202["22.02 测试 验证真实索引与断网检索"]
  T2203["22.03 生成可回放的检索分段"]
  T2204["22.04 构建 Tantivy 全文索引"]
  T2205["22.05 隔离本地向量模型与分词器"]
  T2206["22.06 构建 LanceDB 向量候选索引"]
  T2207["22.07 管理索引就绪、切换与回收"]
  T2208["22.08 合并同版排名与精确回退"]
  T2209["22.09"]
  T03 --> T2201
  T0701 --> T2207
  T1701 --> T2202
  T1901 --> T2202
  T2001 --> T2202
  T2201 --> T2202
  T2201 --> T2203
  T2201 --> T2205
  T2201 --> T2207
  T2201 --> T2208
  T2203 --> T2202
  T2203 --> T2204
  T2203 --> T2206
  T2204 --> T2202
  T2205 --> T2202
  T2206 --> T2202
  T2207 --> T2202
  T2208 --> T2202
  T2209 --> T2202
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T0701 external
  class T1701 external
  class T1901 external
  class T2001 external
  class T2209 external
```

定位　[03](03-workspace.md) [07.01](07.01.md) [17.01](17.01.md) [19.01](19.01.md) [20.01](20.01.md) [22.01](22.01.md) [22.02](22.02.md) [22.03](22.03.md) [22.04](22.04.md) [22.05](22.05.md) [22.06](22.06.md) [22.07](22.07.md) [22.08](22.08.md) [22.09](22.09.md)

```mermaid
flowchart LR
  T2001["20.01"]
  T2201["22.01"]
  T2205["22.05"]
  T2206["22.06"]
  T2207["22.07"]
  T2208["22.08"]
  T2209["22.09 归档进入审核的候选及原始得分"]
  T22101["22.101 测试 离线向量检索与索引切换"]
  T2001 --> T2209
  T2201 --> T2209
  T2205 --> T22101
  T2206 --> T22101
  T2207 --> T22101
  T2208 --> T22101
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T2001 external
  class T2201 external
  class T2205 external
  class T2206 external
  class T2207 external
  class T2208 external
```

定位　[20.01](20.01.md) [22.01](22.01.md) [22.05](22.05.md) [22.06](22.06.md) [22.07](22.07.md) [22.08](22.08.md) [22.09](22.09.md) [22.101](22.101.md)

</details>

<a id="g23"></a>

#### 23　交付 CLI、TUI、MCP 与 Skill

[里程碑](23-agent.md) · [返回主线](#graph)

<details><summary>展开 19 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T03["03"]
  T0901["09.01"]
  T1701["17.01"]
  T1713["17.13"]
  T2201["22.01"]
  T2301["23.01 冻结八个只读工具契约"]
  T2302["23.02 测试 验证三种真实客户端"]
  T2303["23.03 接入共享本机客户端"]
  T2304["23.04 交付本机 CLI 查询入口"]
  T2305["23.05 提供 rmcp 标准流代理"]
  T2306["23.06 实现上下文与检索工具"]
  T2307["23.07 实现引用与调用工具"]
  T2308["23.08"]
  T2309["23.09"]
  T2310["23.10"]
  T2311["23.11"]
  T2312["23.12"]
  T01 --> T2301
  T03 --> T2305
  T0901 --> T2307
  T1701 --> T2303
  T1713 --> T2303
  T2201 --> T2306
  T2301 --> T2302
  T2301 --> T2303
  T2301 --> T2305
  T2303 --> T2304
  T2303 --> T2306
  T2303 --> T2307
  T2304 --> T2302
  T2305 --> T2302
  T2306 --> T2302
  T2307 --> T2302
  T2308 --> T2302
  T2309 --> T2302
  T2310 --> T2302
  T2311 --> T2302
  T2312 --> T2302
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T03 external
  class T0901 external
  class T1701 external
  class T1713 external
  class T2201 external
  class T2308 external
  class T2309 external
  class T2310 external
  class T2311 external
  class T2312 external
```

定位　[01](01-baseline.md) [03](03-workspace.md) [09.01](09.01.md) [17.01](17.01.md) [17.13](17.13.md) [22.01](22.01.md) [23.01](23.01.md) [23.02](23.02.md) [23.03](23.03.md) [23.04](23.04.md) [23.05](23.05.md) [23.06](23.06.md) [23.07](23.07.md) [23.08](23.08.md) [23.09](23.09.md) [23.10](23.10.md) [23.11](23.11.md) [23.12](23.12.md)

```mermaid
flowchart LR
  T0901["09.01"]
  T1601["16.01"]
  T1703["17.03"]
  T1705["17.05"]
  T1713["17.13"]
  T1714["17.14"]
  T1811["18.11"]
  T2301["23.01"]
  T2303["23.03"]
  T2304["23.04"]
  T2305["23.05"]
  T2306["23.06"]
  T2307["23.07"]
  T2308["23.08 实现追踪与影响工具"]
  T2309["23.09 交付组合查询与蜜回放工具"]
  T2310["23.10 隔离 MCP 并发与取消"]
  T23101["23.101 测试 CLI 与 MCP 同版查询"]
  T2311["23.11 生成三种客户端配置"]
  T2312["23.12 交付可分发查询 Skill"]
  T2313["23.13 Linux TUI 入口与管理授权"]
  T2314["23.14 TUI 仓库、分支与定时同步"]
  T0901 --> T2308
  T0901 --> T2309
  T1601 --> T2309
  T1703 --> T2313
  T1705 --> T2313
  T1713 --> T2313
  T1714 --> T2314
  T1811 --> T2314
  T2301 --> T2311
  T2301 --> T2312
  T2303 --> T2308
  T2303 --> T2309
  T2303 --> T2310
  T2304 --> T23101
  T2305 --> T2310
  T2305 --> T23101
  T2306 --> T23101
  T2307 --> T23101
  T2308 --> T23101
  T2309 --> T23101
  T2310 --> T23101
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0901 external
  class T1601 external
  class T1703 external
  class T1705 external
  class T1713 external
  class T1714 external
  class T1811 external
  class T2301 external
  class T2303 external
  class T2304 external
  class T2305 external
  class T2306 external
  class T2307 external
```

定位　[09.01](09.01.md) [16.01](16.01.md) [17.03](17.03.md) [17.05](17.05.md) [17.13](17.13.md) [17.14](17.14.md) [18.11](18.11.md) [23.01](23.01.md) [23.03](23.03.md) [23.04](23.04.md) [23.05](23.05.md) [23.06](23.06.md) [23.07](23.07.md) [23.08](23.08.md) [23.09](23.09.md) [23.10](23.10.md) [23.101](23.101.md) [23.11](23.11.md) [23.12](23.12.md) [23.13](23.13.md) [23.14](23.14.md)

```mermaid
flowchart LR
  T1701["17.01"]
  T1716["17.16"]
  T1717["17.17"]
  T2301["23.01"]
  T2304["23.04"]
  T2313["23.13"]
  T2314["23.14"]
  T2315["23.15 TUI 构建任务与发布监控"]
  T2316["23.16 Linux 无桌面 TUI 安装包"]
  T2317["23.17 测试 SSH 终端管理全流程验证"]
  T2380["23.80 测试 贯通桌面与 Agent 的同版读取"]
  T2401["24.01"]
  T2501["25.01"]
  T1701 --> T2380
  T1716 --> T2315
  T1717 --> T2315
  T2301 --> T2380
  T2304 --> T2317
  T2313 --> T2316
  T2314 --> T2317
  T2315 --> T2317
  T2316 --> T2317
  T2401 --> T2380
  T2501 --> T2316
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1701 external
  class T1716 external
  class T1717 external
  class T2301 external
  class T2304 external
  class T2313 external
  class T2314 external
  class T2401 external
  class T2501 external
```

定位　[17.01](17.01.md) [17.16](17.16.md) [17.17](17.17.md) [23.01](23.01.md) [23.04](23.04.md) [23.13](23.13.md) [23.14](23.14.md) [23.15](23.15.md) [23.16](23.16.md) [23.17](23.17.md) [23.80](23.80.md) [24.01](24.01.md) [25.01](25.01.md)

</details>

<a id="g24"></a>

#### 24　交付 Tauri 工作区与阅读界面

[里程碑](24-desktop.md) · [返回主线](#graph)

<details><summary>展开 61 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T1717["17.17"]
  T1718["17.18"]
  T1719["17.19"]
  T1720["17.20"]
  T1721["17.21"]
  T2401["24.01 定义前端服务适配接口"]
  T2402["24.02 测试 验证真实桌面完整流程"]
  T2403["24.03 建立桌面设计系统"]
  T2404["24.04 统一页面路由与历史导航"]
  T2405["24.05 固化前端工作区与构建入口"]
  T2408["24.08"]
  T2410["24.10"]
  T2411["24.11"]
  T2412["24.12"]
  T2413["24.13"]
  T2414["24.14"]
  T2415["24.15"]
  T2416["24.16"]
  T2417["24.17"]
  T2418["24.18"]
  T2419["24.19"]
  T2420["24.20"]
  T01 --> T2401
  T01 --> T2403
  T01 --> T2404
  T01 --> T2405
  T1717 --> T2402
  T1718 --> T2402
  T1719 --> T2402
  T1720 --> T2402
  T1721 --> T2402
  T2401 --> T2402
  T2408 --> T2402
  T2410 --> T2402
  T2411 --> T2402
  T2412 --> T2402
  T2413 --> T2402
  T2414 --> T2402
  T2415 --> T2402
  T2416 --> T2402
  T2417 --> T2402
  T2418 --> T2402
  T2419 --> T2402
  T2420 --> T2402
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T1717 external
  class T1718 external
  class T1719 external
  class T1720 external
  class T1721 external
  class T2408 external
  class T2410 external
  class T2411 external
  class T2412 external
  class T2413 external
  class T2414 external
  class T2415 external
  class T2416 external
  class T2417 external
  class T2418 external
  class T2419 external
  class T2420 external
```

定位　[01](01-baseline.md) [17.17](17.17.md) [17.18](17.18.md) [17.19](17.19.md) [17.20](17.20.md) [17.21](17.21.md) [24.01](24.01.md) [24.02](24.02.md) [24.03](24.03.md) [24.04](24.04.md) [24.05](24.05.md) [24.08](24.08.md) [24.10](24.10.md) [24.11](24.11.md) [24.12](24.12.md) [24.13](24.13.md) [24.14](24.14.md) [24.15](24.15.md) [24.16](24.16.md) [24.17](24.17.md) [24.18](24.18.md) [24.19](24.19.md) [24.20](24.20.md)

```mermaid
flowchart LR
  T03["03"]
  T1701["17.01"]
  T1713["17.13"]
  T2401["24.01"]
  T2403["24.03"]
  T2405["24.05"]
  T2406["24.06 创建 Tauri 2 原生外壳"]
  T2407["24.07 限定宿主权限与资源来源"]
  T2408["24.08 连接宿主与常驻服务"]
  T2409["24.09 隔离样本适配器与测试数据"]
  T2410["24.10 隔离发布与工作区状态"]
  T24101["24.101 测试 检索、调用与蜜的版本一致性"]
  T2411["24.11 实现翻页与取消控制"]
  T2412["24.12 统一错误处理与重试交互"]
  T2425["24.25"]
  T2427["24.27"]
  T2429["24.29"]
  T2437["24.37"]
  T2438["24.38"]
  T2452["24.52"]
  T03 --> T2406
  T1701 --> T2408
  T1713 --> T2408
  T2401 --> T2408
  T2401 --> T2409
  T2401 --> T2410
  T2401 --> T2411
  T2401 --> T2412
  T2403 --> T2412
  T2405 --> T2406
  T2406 --> T2407
  T2406 --> T2408
  T2408 --> T24101
  T2425 --> T24101
  T2427 --> T24101
  T2429 --> T24101
  T2437 --> T24101
  T2438 --> T24101
  T2452 --> T24101
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T1701 external
  class T1713 external
  class T2401 external
  class T2403 external
  class T2405 external
  class T2425 external
  class T2427 external
  class T2429 external
  class T2437 external
  class T2438 external
  class T2452 external
```

定位　[03](03-workspace.md) [17.01](17.01.md) [17.13](17.13.md) [24.01](24.01.md) [24.03](24.03.md) [24.05](24.05.md) [24.06](24.06.md) [24.07](24.07.md) [24.08](24.08.md) [24.09](24.09.md) [24.10](24.10.md) [24.101](24.101.md) [24.11](24.11.md) [24.12](24.12.md) [24.25](24.25.md) [24.27](24.27.md) [24.29](24.29.md) [24.37](24.37.md) [24.38](24.38.md) [24.52](24.52.md)

```mermaid
flowchart LR
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2406["24.06"]
  T2409["24.09"]
  T2413["24.13 管理窗口与服务独立寿命"]
  T2414["24.14 统一键盘导航和焦点恢复"]
  T2415["24.15 补齐读屏与状态提示"]
  T2416["24.16 适配窗口缩放与分栏阅读"]
  T2417["24.17 隔离页面异常与诊断信息"]
  T2418["24.18 接入后台进度与状态同步"]
  T2419["24.19 建立桌面端到端回归入口"]
  T2420["24.20 汇合十二个业务页面与跨页阅读路径"]
  T2401 --> T2418
  T2401 --> T2420
  T2403 --> T2414
  T2403 --> T2415
  T2403 --> T2416
  T2403 --> T2417
  T2403 --> T2420
  T2404 --> T2414
  T2404 --> T2417
  T2404 --> T2419
  T2404 --> T2420
  T2406 --> T2413
  T2409 --> T2419
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T2401 external
  class T2403 external
  class T2404 external
  class T2406 external
  class T2409 external
```

定位　[24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.06](24.06.md) [24.09](24.09.md) [24.13](24.13.md) [24.14](24.14.md) [24.15](24.15.md) [24.16](24.16.md) [24.17](24.17.md) [24.18](24.18.md) [24.19](24.19.md) [24.20](24.20.md)

```mermaid
flowchart LR
  T0901["09.01"]
  T1801["18.01"]
  T2001["20.01"]
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2421["24.21 实现 Overview 工作区概览"]
  T2422["24.22 实现 Repositories 仓库管理"]
  T2423["24.23 编辑分支与依赖绑定"]
  T2424["24.24 实现历史发布选择与热更新提示"]
  T2425["24.25 实现 Knowledge 符号与引用阅读"]
  T2426["24.26 关联文档修订、概念与主张"]
  T0901 --> T2425
  T1801 --> T2422
  T1801 --> T2423
  T2001 --> T2426
  T2401 --> T2421
  T2401 --> T2422
  T2401 --> T2423
  T2401 --> T2424
  T2401 --> T2425
  T2401 --> T2426
  T2403 --> T2421
  T2403 --> T2422
  T2403 --> T2423
  T2403 --> T2424
  T2403 --> T2425
  T2403 --> T2426
  T2404 --> T2421
  T2404 --> T2422
  T2404 --> T2424
  T2404 --> T2425
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0901 external
  class T1801 external
  class T2001 external
  class T2401 external
  class T2403 external
  class T2404 external
```

定位　[09.01](09.01.md) [18.01](18.01.md) [20.01](20.01.md) [24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.21](24.21.md) [24.22](24.22.md) [24.23](24.23.md) [24.24](24.24.md) [24.25](24.25.md) [24.26](24.26.md)

```mermaid
flowchart LR
  T0901["09.01"]
  T2101["21.01"]
  T2201["22.01"]
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2427["24.27 实现 Search 跨来源检索"]
  T2428["24.28 展示检索通道与候选可信边界"]
  T2429["24.29 实现 Call Explorer 双向调用层级"]
  T2430["24.30 区分派发候选、跨仓绑定与协议跳转"]
  T2431["24.31 绘制跨进程事件时间轴"]
  T2432["24.32 标记运行覆盖和链路缺口"]
  T0901 --> T2429
  T0901 --> T2430
  T2101 --> T2431
  T2101 --> T2432
  T2201 --> T2427
  T2201 --> T2428
  T2401 --> T2427
  T2401 --> T2428
  T2401 --> T2429
  T2401 --> T2430
  T2401 --> T2431
  T2401 --> T2432
  T2403 --> T2427
  T2403 --> T2428
  T2403 --> T2429
  T2403 --> T2430
  T2403 --> T2431
  T2403 --> T2432
  T2404 --> T2427
  T2404 --> T2429
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0901 external
  class T2101 external
  class T2201 external
  class T2401 external
  class T2403 external
  class T2404 external
```

定位　[09.01](09.01.md) [21.01](21.01.md) [22.01](22.01.md) [24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.27](24.27.md) [24.28](24.28.md) [24.29](24.29.md) [24.30](24.30.md) [24.31](24.31.md) [24.32](24.32.md)

```mermaid
flowchart LR
  T0901["09.01"]
  T1601["16.01"]
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2433["24.33 实现 Impact 受影响对象清单"]
  T2434["24.34 展示契约影响与逐使用点迁移意见"]
  T2435["24.35 实现 Compare 双版本差异矩阵"]
  T2436["24.36 对照声明延续与拆分依据"]
  T2437["24.37 实现 Honey 结论与蜜阅读器"]
  T2438["24.38 定位蜜中源码、文档与运行原文"]
  T0901 --> T2433
  T0901 --> T2434
  T0901 --> T2435
  T0901 --> T2436
  T1601 --> T2437
  T1601 --> T2438
  T2401 --> T2433
  T2401 --> T2434
  T2401 --> T2435
  T2401 --> T2436
  T2401 --> T2437
  T2401 --> T2438
  T2403 --> T2433
  T2403 --> T2434
  T2403 --> T2435
  T2403 --> T2436
  T2403 --> T2437
  T2403 --> T2438
  T2404 --> T2433
  T2404 --> T2435
  T2404 --> T2437
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0901 external
  class T1601 external
  class T2401 external
  class T2403 external
  class T2404 external
```

定位　[09.01](09.01.md) [16.01](16.01.md) [24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.33](24.33.md) [24.34](24.34.md) [24.35](24.35.md) [24.36](24.36.md) [24.37](24.37.md) [24.38](24.38.md)

```mermaid
flowchart LR
  T1601["16.01"]
  T2001["20.01"]
  T2301["23.01"]
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2439["24.39 展示蜜导出与离线回放结果"]
  T2440["24.40 实现 Review 文档审核队列"]
  T2441["24.41 提交并复核人工审核决定"]
  T2442["24.42 追溯文档决定、冲突与复议"]
  T2443["24.43 实现 Integrations 客户端接入页"]
  T2444["24.44 实现 Tasks 构建与发布任务页"]
  T1601 --> T2439
  T2001 --> T2440
  T2001 --> T2441
  T2001 --> T2442
  T2301 --> T2443
  T2401 --> T2439
  T2401 --> T2440
  T2401 --> T2441
  T2401 --> T2442
  T2401 --> T2443
  T2401 --> T2444
  T2403 --> T2439
  T2403 --> T2440
  T2403 --> T2441
  T2403 --> T2442
  T2403 --> T2443
  T2403 --> T2444
  T2404 --> T2440
  T2404 --> T2443
  T2404 --> T2444
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1601 external
  class T2001 external
  class T2301 external
  class T2401 external
  class T2403 external
  class T2404 external
```

定位　[16.01](16.01.md) [20.01](20.01.md) [23.01](23.01.md) [24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.39](24.39.md) [24.40](24.40.md) [24.41](24.41.md) [24.42](24.42.md) [24.43](24.43.md) [24.44](24.44.md)

```mermaid
flowchart LR
  T2401["24.01"]
  T2403["24.03"]
  T2404["24.04"]
  T2424["24.24"]
  T2427["24.27"]
  T2429["24.29"]
  T2431["24.31"]
  T2435["24.35"]
  T2437["24.37"]
  T2438["24.38"]
  T2440["24.40"]
  T2445["24.45 实现 Settings 偏好与授权管理"]
  T2446["24.46 测试 验证专业视图键盘与非颜色表达"]
  T2447["24.47 测试 验证跨页状态、过期与授权隔离"]
  T2450["24.50"]
  T2457["24.57"]
  T2458["24.58"]
  T2401 --> T2445
  T2401 --> T2447
  T2403 --> T2445
  T2404 --> T2445
  T2404 --> T2447
  T2424 --> T2447
  T2427 --> T2447
  T2429 --> T2446
  T2431 --> T2446
  T2435 --> T2446
  T2437 --> T2447
  T2438 --> T2446
  T2440 --> T2447
  T2445 --> T2447
  T2450 --> T2446
  T2450 --> T2447
  T2457 --> T2446
  T2458 --> T2446
  T2458 --> T2447
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T2401 external
  class T2403 external
  class T2404 external
  class T2424 external
  class T2427 external
  class T2429 external
  class T2431 external
  class T2435 external
  class T2437 external
  class T2438 external
  class T2440 external
  class T2450 external
  class T2457 external
  class T2458 external
```

定位　[24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.24](24.24.md) [24.27](24.27.md) [24.29](24.29.md) [24.31](24.31.md) [24.35](24.35.md) [24.37](24.37.md) [24.38](24.38.md) [24.40](24.40.md) [24.45](24.45.md) [24.46](24.46.md) [24.47](24.47.md) [24.50](24.50.md) [24.57](24.57.md) [24.58](24.58.md)

```mermaid
flowchart LR
  T1811["18.11"]
  T2401["24.01"]
  T2404["24.04"]
  T2405["24.05"]
  T2427["24.27"]
  T2429["24.29"]
  T2431["24.31"]
  T2435["24.35"]
  T2444["24.44"]
  T2448["24.48 测试 核对长列表、密集事件和矩阵阅读性能"]
  T2449["24.49 接入 Kokonut UI 与桌面构建"]
  T2450["24.50 桌面导航与命令面板"]
  T2451["24.51 仓库文件树与分支选择"]
  T2452["24.52 知识来源、引用与蜜"]
  T2453["24.53 版本差异与审核操作"]
  T2457["24.57"]
  T2458["24.58"]
  T1811 --> T2451
  T2401 --> T2452
  T2401 --> T2453
  T2404 --> T2450
  T2405 --> T2449
  T2427 --> T2448
  T2429 --> T2448
  T2431 --> T2448
  T2435 --> T2448
  T2444 --> T2448
  T2449 --> T2450
  T2449 --> T2451
  T2449 --> T2452
  T2449 --> T2453
  T2450 --> T2448
  T2457 --> T2448
  T2458 --> T2448
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T1811 external
  class T2401 external
  class T2404 external
  class T2405 external
  class T2427 external
  class T2429 external
  class T2431 external
  class T2435 external
  class T2444 external
  class T2457 external
  class T2458 external
```

定位　[18.11](18.11.md) [24.01](24.01.md) [24.04](24.04.md) [24.05](24.05.md) [24.27](24.27.md) [24.29](24.29.md) [24.31](24.31.md) [24.35](24.35.md) [24.44](24.44.md) [24.48](24.48.md) [24.49](24.49.md) [24.50](24.50.md) [24.51](24.51.md) [24.52](24.52.md) [24.53](24.53.md) [24.57](24.57.md) [24.58](24.58.md)

```mermaid
flowchart LR
  T0201["02.01"]
  T1801["18.01"]
  T2001["20.01"]
  T2401["24.01"]
  T2404["24.04"]
  T2405["24.05"]
  T2408["24.08"]
  T2419["24.19"]
  T2420["24.20"]
  T2449["24.49"]
  T2450["24.50"]
  T2451["24.51"]
  T2452["24.52"]
  T2453["24.53"]
  T2454["24.54 测试 正式桌面十二页视觉与交互验证"]
  T2455["24.55 复用 README 品牌 SVG 与动效资源"]
  T2456["24.56 桌面场景插画与空状态"]
  T2457["24.57 桌面动效与状态联动"]
  T2458["24.58 精简界面文字，保留图标"]
  T2480["24.80 测试 验收首次添加到离线回放"]
  T2481["24.81 测试 核对审核对重建与历史查询的影响"]
  T0201 --> T2481
  T1801 --> T2480
  T2001 --> T2481
  T2401 --> T2480
  T2401 --> T2481
  T2404 --> T2458
  T2405 --> T2455
  T2408 --> T2454
  T2419 --> T2454
  T2420 --> T2454
  T2449 --> T2454
  T2449 --> T2457
  T2450 --> T2454
  T2451 --> T2454
  T2452 --> T2454
  T2453 --> T2454
  T2455 --> T2454
  T2455 --> T2456
  T2455 --> T2457
  T2456 --> T2454
  T2457 --> T2454
  T2458 --> T2454
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0201 external
  class T1801 external
  class T2001 external
  class T2401 external
  class T2404 external
  class T2405 external
  class T2408 external
  class T2419 external
  class T2420 external
  class T2449 external
  class T2450 external
  class T2451 external
  class T2452 external
  class T2453 external
```

定位　[02.01](02.01.md) [18.01](18.01.md) [20.01](20.01.md) [24.01](24.01.md) [24.04](24.04.md) [24.05](24.05.md) [24.08](24.08.md) [24.19](24.19.md) [24.20](24.20.md) [24.49](24.49.md) [24.50](24.50.md) [24.51](24.51.md) [24.52](24.52.md) [24.53](24.53.md) [24.54](24.54.md) [24.55](24.55.md) [24.56](24.56.md) [24.57](24.57.md) [24.58](24.58.md) [24.80](24.80.md) [24.81](24.81.md)

</details>

<a id="g25"></a>

#### 25　产出四个平台安装包

[里程碑](25-packaging.md) · [返回主线](#graph)

<details><summary>展开 10 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T2501["25.01 确定四目标打包清单与构建身份"]
  T2502["25.02 测试 验证四平台离线安装与后台访问"]
  T2503["25.03 封装同架构后台、CLI 与分析进程"]
  T2504["25.04 清点随包资源与第三方许可"]
  T2505["25.05 构建两种 macOS 磁盘镜像"]
  T2506["25.06 构建 Windows 离线安装器"]
  T2507["25.07 构建 Linux Deb 与 AppImage"]
  T2508["25.08 自动核验制品目录与清单一致性"]
  T2509["25.09"]
  T01 --> T2501
  T2501 --> T2502
  T2501 --> T2503
  T2501 --> T2504
  T2501 --> T2505
  T2501 --> T2506
  T2501 --> T2507
  T2501 --> T2508
  T2503 --> T2502
  T2504 --> T2502
  T2505 --> T2502
  T2506 --> T2502
  T2507 --> T2502
  T2509 --> T2502
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T2509 external
```

定位　[01](01-baseline.md) [25.01](25.01.md) [25.02](25.02.md) [25.03](25.03.md) [25.04](25.04.md) [25.05](25.05.md) [25.06](25.06.md) [25.07](25.07.md) [25.08](25.08.md) [25.09](25.09.md)

```mermaid
flowchart LR
  T2501["25.01"]
  T2509["25.09 串接无签名内部包构建与归档"]
  T2510["25.10 测试 建立干净系统安装测试基线"]
  T2501 --> T2509
  T2501 --> T2510
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T2501 external
```

定位　[25.01](25.01.md) [25.09](25.09.md) [25.10](25.10.md)

</details>

<a id="g26"></a>

#### 26　验收并发和恢复性能

[里程碑](26-stress.md) · [返回主线](#graph)

<details><summary>展开 10 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T03["03"]
  T1401["14.01"]
  T1701["17.01"]
  T2301["23.01"]
  T2601["26.01 冻结负载轨迹与观测契约"]
  T2602["26.02 测试 验收真实服务性能与恢复基线"]
  T2603["26.03 制作可重放的压力数据集和独立答案"]
  T2604["26.04 实现定时压测与原始观测采集"]
  T2605["26.05 测试 测量冷热缓存的查询成本"]
  T2606["26.06 测试 验证八路会话和二十个 Agent 的取消隔离"]
  T2607["26.07 测试 核对持续变更期间的版本与蜜"]
  T03 --> T2601
  T1401 --> T2603
  T1701 --> T2604
  T1701 --> T2606
  T1701 --> T2607
  T2301 --> T2606
  T2601 --> T2602
  T2601 --> T2603
  T2601 --> T2604
  T2601 --> T2606
  T2601 --> T2607
  T2603 --> T2602
  T2603 --> T2605
  T2603 --> T2606
  T2603 --> T2607
  T2604 --> T2602
  T2604 --> T2605
  T2604 --> T2606
  T2604 --> T2607
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T03 external
  class T1401 external
  class T1701 external
  class T2301 external
```

定位　[03](03-workspace.md) [14.01](14.01.md) [17.01](17.01.md) [23.01](23.01.md) [26.01](26.01.md) [26.02](26.02.md) [26.03](26.03.md) [26.04](26.04.md) [26.05](26.05.md) [26.06](26.06.md) [26.07](26.07.md)

```mermaid
flowchart LR
  T0701["07.01"]
  T0702["07.02"]
  T2601["26.01"]
  T2603["26.03"]
  T2604["26.04"]
  T2608["26.08 测试 测量重启与故障恢复的可用时间"]
  T2609["26.09 测试 检测同父写入竞争与旧写者回归"]
  T2610["26.10 测试 校验性能统计和失败分类"]
  T0701 --> T2608
  T0701 --> T2609
  T0702 --> T2608
  T0702 --> T2609
  T2601 --> T2608
  T2601 --> T2609
  T2601 --> T2610
  T2603 --> T2608
  T2604 --> T2608
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T0701 external
  class T0702 external
  class T2601 external
  class T2603 external
  class T2604 external
```

定位　[07.01](07.01.md) [07.02](07.02.md) [26.01](26.01.md) [26.03](26.03.md) [26.04](26.04.md) [26.08](26.08.md) [26.09](26.09.md) [26.10](26.10.md)

</details>

<a id="g27"></a>

#### 27　验证签名与平台信任

[里程碑](27-signing.md) · [返回主线](#graph)

<details><summary>展开 6 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T2501["25.01"]
  T2506["25.06"]
  T2701["27.01 确定签名输入与拒绝条件"]
  T2702["27.02 独立复核五件最终制品与安装信任"]
  T2703["27.03 完成两个 macOS 架构的签名公证"]
  T2704["27.04 测试 验证 Windows 安装器与内部程序签名"]
  T2705["27.05 签署并验证 Linux 双格式清单"]
  T2706["27.06 隔离签名环境与构建执行权限"]
  T2501 --> T2701
  T2506 --> T2704
  T2701 --> T2702
  T2701 --> T2703
  T2701 --> T2704
  T2701 --> T2705
  T2701 --> T2706
  T2706 --> T2704
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T2501 external
  class T2506 external
```

定位　[25.01](25.01.md) [25.06](25.06.md) [27.01](27.01.md) [27.02](27.02.md) [27.03](27.03.md) [27.04](27.04.md) [27.05](27.05.md) [27.06](27.06.md)

</details>

<a id="g28"></a>

#### 28　正式发布与回退演练

[里程碑](28-release.md) · [返回主线](#graph)

<details><summary>展开 6 项任务的直接依赖</summary>

```mermaid
flowchart LR
  T01["01"]
  T0506["05.06"]
  T06["06"]
  T0702["07.02"]
  T2301["23.01"]
  T2501["25.01"]
  T2702["27.02"]
  T2801["28.01 测试 演练受保护标签到正式发布的完整流程"]
  T2802["28.02 锁定候选标签与提交来源"]
  T2803["28.03 编写安装和 Agent 接入指南"]
  T2804["28.04 测试 验证离线备份与原文恢复指南"]
  T2805["28.05 测试 复核未公开发行资产并限制写入"]
  T2806["28.06 测试 演练停止分发与恢复安装"]
  T01 --> T2802
  T0506 --> T2801
  T06 --> T2804
  T0702 --> T2804
  T2301 --> T2803
  T2501 --> T2803
  T2501 --> T2805
  T2702 --> T2801
  T2702 --> T2805
  T2802 --> T2801
  T2802 --> T2805
  T2802 --> T2806
  T2803 --> T2801
  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342
  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652
  class T01 external
  class T0506 external
  class T06 external
  class T0702 external
  class T2301 external
  class T2501 external
  class T2702 external
```

定位　[01](01-baseline.md) [05.06](05.06.md) [06](06-package.md) [07.02](07.02.md) [23.01](23.01.md) [25.01](25.01.md) [27.02](27.02.md) [28.01](28.01.md) [28.02](28.02.md) [28.03](28.03.md) [28.04](28.04.md) [28.05](28.05.md) [28.06](28.06.md)

</details>


<a id="ready"></a>


[总览](index.html) · [规范覆盖](coverage.md) · [验证缺口](verification-gaps.md)

待开发任务的直接前置全部完成后即可领取。前置任务重新打开时，下游保留已有进度。开发与测试分别记账，每项完成计 1。受阻项写明原因。层号表示最长依赖链深度。

## 当前可领任务

0 项可领取。外部权限与平台资源见验证缺口。

| 编号 | 类型 | 交付 | 直接依赖此项的任务数 | 负责范围 |
|---|---|---|---:|---|

## 并行协作

每张卡独立分支或工作树。接口维护者合并共享类型和样本，消费者按固定输入并行开发。Cargo 与 pnpm 锁文件、模块注册、路由和工作流入口分别由工作区、桌面、CI 维护者串行合并。合并后复测受影响的功能。

下列上限通过依赖传递闭包的最大匹配计算，给出一组可复查的互不依赖任务。仅按卡间依赖计算，未计人手、机器、签名权限、同一模块写入冲突。理论最大集合与当前可领队列可能不同。

## 开发顺序

最大互不依赖集合共 212 项。

[02.02](02.02.md) [02.03](02.03.md) [02.04](02.04.md) [02.05](02.05.md) [04.01](04.01.md) [04.02](04.02.md) [05.02](05.02.md) [05.03](05.03.md) [05.04](05.04.md) [05.05](05.05.md) [05.06](05.06.md) [07.04](07.04.md) [07.10](07.10.md) [07.11](07.11.md) [07.12](07.12.md) [09.03](09.03.md) [09.04](09.04.md) [09.05](09.05.md) [09.07](09.07.md) [09.08](09.08.md) [09.09](09.09.md) [09.10](09.10.md) [09.11](09.11.md) [09.12](09.12.md) [09.13](09.13.md) [10.03](10.03.md) [10.04](10.04.md) [10.05](10.05.md) [10.06](10.06.md) [10.07](10.07.md) [10.08](10.08.md) [11.02](11.02.md) [11.03](11.03.md) [11.04](11.04.md) [11.05](11.05.md) [12.02](12.02.md) [12.03](12.03.md) [12.04](12.04.md) [13.02](13.02.md) [13.03](13.03.md) [13.04](13.04.md) [14.03](14.03.md) [14.04](14.04.md) [14.05](14.05.md) [14.06](14.06.md) [14.07](14.07.md) [14.08](14.08.md) [14.10](14.10.md) [14.11](14.11.md) [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.62](14.62.md) [14.63](14.63.md) [14.64](14.64.md) [14.65](14.65.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.69](14.69.md) [14.70](14.70.md) [14.71](14.71.md) [14.80](14.80.md) [14.81](14.81.md) [14.82](14.82.md) [14.83](14.83.md) [15.03](15.03.md) [15.04](15.04.md) [15.05](15.05.md) [15.06](15.06.md) [15.80](15.80.md) [16.03](16.03.md) [16.04](16.04.md) [16.07](16.07.md) [16.08](16.08.md) [16.09](16.09.md) [17.03](17.03.md) [17.04](17.04.md) [17.06](17.06.md) [17.07](17.07.md) [17.10](17.10.md) [17.12](17.12.md) [17.14](17.14.md) [17.15](17.15.md) [17.16](17.16.md) [17.17](17.17.md) [17.18](17.18.md) [17.19](17.19.md) [17.20](17.20.md) [17.21](17.21.md) [17.22](17.22.md) [18.03](18.03.md) [18.05](18.05.md) [18.06](18.06.md) [18.09](18.09.md) [19.17](19.17.md) [19.18](19.18.md) [19.19](19.19.md) [19.20](19.20.md) [19.21](19.21.md) [19.22](19.22.md) [19.23](19.23.md) [19.24](19.24.md) [19.25](19.25.md) [19.26](19.26.md) [19.27](19.27.md) [19.28](19.28.md) [19.29](19.29.md) [20.03](20.03.md) [20.04](20.04.md) [20.06](20.06.md) [20.07](20.07.md) [20.10](20.10.md) [20.13](20.13.md) [21.03](21.03.md) [21.04](21.04.md) [21.07](21.07.md) [21.08](21.08.md) [21.10](21.10.md) [21.11](21.11.md) [22.04](22.04.md) [22.05](22.05.md) [22.06](22.06.md) [22.07](22.07.md) [22.08](22.08.md) [22.09](22.09.md) [23.04](23.04.md) [23.05](23.05.md) [23.06](23.06.md) [23.07](23.07.md) [23.08](23.08.md) [23.09](23.09.md) [23.11](23.11.md) [23.12](23.12.md) [23.80](23.80.md) [24.07](24.07.md) [24.08](24.08.md) [24.09](24.09.md) [24.10](24.10.md) [24.11](24.11.md) [24.12](24.12.md) [24.13](24.13.md) [24.14](24.14.md) [24.15](24.15.md) [24.16](24.16.md) [24.17](24.17.md) [24.18](24.18.md) [24.20](24.20.md) [24.21](24.21.md) [24.22](24.22.md) [24.23](24.23.md) [24.24](24.24.md) [24.25](24.25.md) [24.26](24.26.md) [24.27](24.27.md) [24.28](24.28.md) [24.29](24.29.md) [24.30](24.30.md) [24.31](24.31.md) [24.32](24.32.md) [24.33](24.33.md) [24.34](24.34.md) [24.35](24.35.md) [24.36](24.36.md) [24.37](24.37.md) [24.38](24.38.md) [24.39](24.39.md) [24.40](24.40.md) [24.41](24.41.md) [24.42](24.42.md) [24.43](24.43.md) [24.44](24.44.md) [24.45](24.45.md) [24.50](24.50.md) [24.52](24.52.md) [24.53](24.53.md) [24.56](24.56.md) [24.57](24.57.md) [24.58](24.58.md) [24.80](24.80.md) [24.81](24.81.md) [25.03](25.03.md) [25.04](25.04.md) [25.05](25.05.md) [25.06](25.06.md) [25.07](25.07.md) [25.08](25.08.md) [25.09](25.09.md) [25.10](25.10.md) [26.02](26.02.md) [26.05](26.05.md) [26.06](26.06.md) [26.07](26.07.md) [26.08](26.08.md) [26.09](26.09.md) [26.10](26.10.md) [27.02](27.02.md) [27.03](27.03.md) [27.05](27.05.md) [27.06](27.06.md) [28.02](28.02.md) [28.03](28.03.md) [28.04](28.04.md)

| 层 | 任务 |
|---|---|
| 1 | [02.01](02.01.md) [04.01](04.01.md) [04.02](04.02.md) [05.02](05.02.md) [05.03](05.03.md) [05.04](05.04.md) [05.05](05.05.md) [07.01](07.01.md) [07.04](07.04.md) [09.01](09.01.md) [10.01](10.01.md) [10.04](10.04.md) [11.01](11.01.md) [12.04](12.04.md) [13.01](13.01.md) [13.03](13.03.md) [14.01](14.01.md) [14.50](14.50.md) [14.51](14.51.md) [14.52](14.52.md) [14.53](14.53.md) [14.54](14.54.md) [14.55](14.55.md) [14.56](14.56.md) [14.57](14.57.md) [14.58](14.58.md) [14.59](14.59.md) [14.60](14.60.md) [14.61](14.61.md) [14.62](14.62.md) [14.63](14.63.md) [14.64](14.64.md) [14.65](14.65.md) [14.66](14.66.md) [14.67](14.67.md) [14.68](14.68.md) [14.69](14.69.md) [14.70](14.70.md) [14.71](14.71.md) [14.80](14.80.md) [14.81](14.81.md) [14.82](14.82.md) [14.83](14.83.md) [15.01](15.01.md) [16.01](16.01.md) [17.01](17.01.md) [18.01](18.01.md) [19.01](19.01.md) [19.05](19.05.md) [19.06](19.06.md) [21.01](21.01.md) [22.01](22.01.md) [23.01](23.01.md) [24.01](24.01.md) [24.03](24.03.md) [24.04](24.04.md) [24.05](24.05.md) [25.01](25.01.md) [26.01](26.01.md) [28.02](28.02.md) |
| 2 | [02.02](02.02.md) [02.03](02.03.md) [02.04](02.04.md) [02.05](02.05.md) [04.03](04.03.md) [04.04](04.04.md) [05.01](05.01.md) [05.06](05.06.md) [07.03](07.03.md) [07.05](07.05.md) [07.06](07.06.md) [07.07](07.07.md) [09.03](09.03.md) [09.04](09.04.md) [09.05](09.05.md) [09.06](09.06.md) [09.07](09.07.md) [09.08](09.08.md) [09.09](09.09.md) [09.10](09.10.md) [09.11](09.11.md) [09.12](09.12.md) [09.13](09.13.md) [10.02](10.02.md) [10.05](10.05.md) [10.06](10.06.md) [10.08](10.08.md) [11.03](11.03.md) [11.04](11.04.md) [12.01](12.01.md) [13.02](13.02.md) [13.04](13.04.md) [14.03](14.03.md) [14.04](14.04.md) [14.05](14.05.md) [14.06](14.06.md) [14.07](14.07.md) [14.08](14.08.md) [14.10](14.10.md) [14.11](14.11.md) [15.03](15.03.md) [15.04](15.04.md) [15.05](15.05.md) [15.06](15.06.md) [15.80](15.80.md) [16.03](16.03.md) [16.04](16.04.md) [16.07](16.07.md) [16.08](16.08.md) [17.03](17.03.md) [17.04](17.04.md) [17.06](17.06.md) [17.07](17.07.md) [17.10](17.10.md) [17.12](17.12.md) [17.13](17.13.md) [17.14](17.14.md) [17.15](17.15.md) [17.16](17.16.md) [17.17](17.17.md) [17.18](17.18.md) [17.19](17.19.md) [17.21](17.21.md) [17.22](17.22.md) [18.03](18.03.md) [18.04](18.04.md) [18.06](18.06.md) [19.04](19.04.md) [19.24](19.24.md) [20.01](20.01.md) [21.03](21.03.md) [21.04](21.04.md) [21.07](21.07.md) [21.08](21.08.md) [21.09](21.09.md) [22.03](22.03.md) [22.05](22.05.md) [22.07](22.07.md) [22.08](22.08.md) [23.05](23.05.md) [23.11](23.11.md) [23.12](23.12.md) [23.80](23.80.md) [24.06](24.06.md) [24.09](24.09.md) [24.10](24.10.md) [24.11](24.11.md) [24.12](24.12.md) [24.14](24.14.md) [24.15](24.15.md) [24.16](24.16.md) [24.17](24.17.md) [24.18](24.18.md) [24.20](24.20.md) [24.21](24.21.md) [24.22](24.22.md) [24.23](24.23.md) [24.24](24.24.md) [24.25](24.25.md) [24.27](24.27.md) [24.28](24.28.md) [24.29](24.29.md) [24.30](24.30.md) [24.31](24.31.md) [24.32](24.32.md) [24.33](24.33.md) [24.34](24.34.md) [24.35](24.35.md) [24.36](24.36.md) [24.37](24.37.md) [24.38](24.38.md) [24.39](24.39.md) [24.43](24.43.md) [24.44](24.44.md) [24.45](24.45.md) [24.49](24.49.md) [24.55](24.55.md) [24.58](24.58.md) [24.80](24.80.md) [25.03](25.03.md) [25.04](25.04.md) [25.05](25.05.md) [25.06](25.06.md) [25.07](25.07.md) [25.08](25.08.md) [25.09](25.09.md) [25.10](25.10.md) [26.03](26.03.md) [26.04](26.04.md) [26.10](26.10.md) [27.01](27.01.md) [28.03](28.03.md) [28.06](28.06.md) |
| 3 | [07.08](07.08.md) [07.09](07.09.md) [10.03](10.03.md) [10.07](10.07.md) [11.02](11.02.md) [11.05](11.05.md) [12.02](12.02.md) [12.03](12.03.md) [14.09](14.09.md) [15.07](15.07.md) [15.08](15.08.md) [16.05](16.05.md) [17.05](17.05.md) [17.08](17.08.md) [17.09](17.09.md) [17.11](17.11.md) [17.20](17.20.md) [18.05](18.05.md) [18.07](18.07.md) [18.09](18.09.md) [18.10](18.10.md) [19.07](19.07.md) [19.10](19.10.md) [19.11](19.11.md) [19.16](19.16.md) [19.21](19.21.md) [19.25](19.25.md) [19.26](19.26.md) [19.27](19.27.md) [19.28](19.28.md) [20.03](20.03.md) [20.04](20.04.md) [20.06](20.06.md) [20.07](20.07.md) [20.10](20.10.md) [20.13](20.13.md) [21.05](21.05.md) [21.06](21.06.md) [21.10](21.10.md) [21.11](21.11.md) [22.04](22.04.md) [22.06](22.06.md) [22.09](22.09.md) [23.03](23.03.md) [23.15](23.15.md) [24.07](24.07.md) [24.08](24.08.md) [24.13](24.13.md) [24.19](24.19.md) [24.26](24.26.md) [24.40](24.40.md) [24.41](24.41.md) [24.42](24.42.md) [24.50](24.50.md) [24.52](24.52.md) [24.53](24.53.md) [24.56](24.56.md) [24.57](24.57.md) [24.81](24.81.md) [25.02](25.02.md) [26.02](26.02.md) [26.05](26.05.md) [26.06](26.06.md) [26.07](26.07.md) [27.02](27.02.md) [27.03](27.03.md) [27.05](27.05.md) [27.06](27.06.md) |
| 4 | [07.02](07.02.md) [07.10](07.10.md) [07.11](07.11.md) [07.12](07.12.md) [14.02](14.02.md) [16.06](16.06.md) [16.09](16.09.md) [17.23](17.23.md) [18.08](18.08.md) [18.11](18.11.md) [19.08](19.08.md) [19.09](19.09.md) [19.29](19.29.md) [20.05](20.05.md) [20.08](20.08.md) [20.11](20.11.md) [21.02](21.02.md) [22.02](22.02.md) [22.101](22.101.md) [23.04](23.04.md) [23.06](23.06.md) [23.07](23.07.md) [23.08](23.08.md) [23.09](23.09.md) [23.10](23.10.md) [23.13](23.13.md) [24.02](24.02.md) [24.101](24.101.md) [24.46](24.46.md) [24.47](24.47.md) [24.48](24.48.md) [27.04](27.04.md) [28.01](28.01.md) [28.05](28.05.md) |
| 5 | [07.101](07.101.md) [09.02](09.02.md) [15.02](15.02.md) [16.10](16.10.md) [17.02](17.02.md) [18.02](18.02.md) [19.12](19.12.md) [19.13](19.13.md) [20.09](20.09.md) [20.12](20.12.md) [23.02](23.02.md) [23.101](23.101.md) [23.14](23.14.md) [23.16](23.16.md) [24.51](24.51.md) [26.08](26.08.md) [26.09](26.09.md) [28.04](28.04.md) |
| 6 | [16.02](16.02.md) [19.14](19.14.md) [19.15](19.15.md) [19.17](19.17.md) [19.18](19.18.md) [20.02](20.02.md) [23.17](23.17.md) [24.54](24.54.md) |
| 7 | [19.19](19.19.md) [19.20](19.20.md) [19.22](19.22.md) [19.23](19.23.md) |
| 8 | [19.02](19.02.md) [19.03](19.03.md) |
