# 尚缺的验证

已完成 304 / 327 项。下表列出其余 23 项的关闭条件，实测记录见[验证日志](verification-log.md)。

| 缺口 | 关闭条件 | 负责任务 |
|---|---|---|
| 审核不变量与缓存失效 | 在同一提交运行 Lean 审核模块和 Demo，核对拒绝与发布互斥、待审项或完整性见证撤回使 R69 失效、快照间互不干扰。保留托管日志和退出码 | [02.03](02.03.md) |
| 四目标原生事务与取消 | [207cea5 四平台构建](https://github.com/ousc/TriAI/actions/runs/52102469442) 的 Linux 和 [Windows](https://github.com/ousc/TriAI/actions/runs/52102469442/job/161106387459) 原生作业已通过。Windows 四组原生用例共 10 项通过，零忽略、零过滤，COFF 归档核对通过。同提交 [Apple Silicon](https://github.com/ousc/TriAI/actions/runs/52102469442/job/161106387123) 已通过 9 项，仍待 Intel Mac 原生结果 | [04.04](04.04.md) |
| 托管检查与失败阻断 | 保存同组失败和修复后的运行链接。覆盖缺项、跳过、取消、生成物漂移、证明与审核预期错误、锁和构建错误、四目标矩阵缺跑 | [05.01](05.01.md)、[05.03](05.03.md)、[05.04](05.04.md)、[05.05](05.05.md) |
| Windows 目录持久性 | 在 Windows 执行断电重启，核对目录恢复与发布状态。Linux 已完成提交中断和重开检查 | [07.05](07.05.md) |
| 85 项关系三方差分 | 持久化后端和 Rust 全量结果已核对。补同提交 Lean 独立结果、85 行正反例与有序枚举对照、回归和故意漏项失败日志 | [14.02](14.02.md) |
| 仓颉与 ArkTS 跨仓发布 | 用真实编译器各做两次发布，核对仓颉宏出处、实参与返回，ArkTS 重导出、SDK 声明变化与控制流。保存失效范围、断仓回放和全量差分 | [19.02](19.02.md)、[19.03](19.03.md) |
| 三款客户端互通 | Codex CLI 0.180.0 已实连脱仓后台，核对 R18 蜜和 R04 四页。补有数据的 trace 与 impact、取消、撤权、断线恢复和跨权限隔离。Codex 两次同伴退出后原会话可查询，Claude Code 已连接待调用，Cursor 待接入，需同一发布和脱敏分帧 | [23.02](23.02.md) |
| 随包后台与受限读取器 | [Intel Mac](https://github.com/ousc/TriAI/actions/runs/52091743521/job/161071952267) 在沙箱中执行固定系统程序被拒，隔离握手与空输入退出通过。[Apple Silicon](https://github.com/ousc/TriAI/actions/runs/52094808713/job/161081835358) 与 [Intel](https://github.com/ousc/TriAI/actions/runs/52094808713/job/161081835587) 同提交通过启动及输入拒绝，签名配对与实际查询待验。[Windows Server 2022 与 2025 对照](https://github.com/ousc/TriAI/actions/runs/52110436350) 中，两个系统查询主令牌和识别令牌的信息类 46 均返回错误 87，临时配置清理均返回 0。读取器仍未获准接收数据。需验证原生受限启动、Windows 多线程句柄隔离及实际数据读取，核对后台、CLI、分析器与读取器配对 | [25.03](25.03.md) |
| macOS 双架构镜像 | Intel 与 Apple Silicon 宿主已通过编译与架构检查。Intel 已完成临时宿主 DMG 只读回检。Apple Silicon 待执行。两个架构均须核验带完整后台和资源的正式镜像 | [25.05](25.05.md) |
| Windows x64 安装 | 分支读取回归已通过。仍需核准运行库，离线安装并验证已安装的桌面与受限服务协同读取 | [25.06](25.06.md) |
| 随包资源与许可 | scope188c 已核对生产脚本的 9 个锁条目，licenses186 已收录 selectors 全文、Intel Mac OpenSSL 候选及 random_word 英文词表声明，85 个缺根许可项均保留。核实 htmlescape、random_word 本身的许可、内嵌的 `@tybys/wasm-util` 与各目标实际链接和分发清单 | [25.04](25.04.md) |
| 干净系统离线安装 | 在四目标最低系统记录复位基线，逐件核验五种正式安装包的安装、重装、仓库管理与重开。桌面、CLI、MCP 应读到同一发布，移走后台应明确报错 | [25.02](25.02.md)、[25.10](25.10.md) |
| 隔离签署与平台信任 | 核实审批、输入制品和拒绝日志。实签并离线核验两套 macOS 应用与公证记录，检查 Windows 安装器及内部文件签名和时间戳 | [27.03](27.03.md)、[27.04](27.04.md)、[27.06](27.06.md) |
| 发布与回退演练 | 在隔离环境验证受保护标签、未公开资产回读、拒绝覆盖及停止分发与恢复数据。真实公开另需授权 | [28.01](28.01.md)、[28.05](28.05.md)、[28.06](28.06.md) |

## 已核验的范围

- [性能与恢复基线](26.02.md) 已核对 4512 次路径查询与 3100 次原生请求，回归线按场景分列。

- 1452a32 的 [Linux 正式窗口与离线 CLI](https://github.com/ousc/TriAI/actions/runs/52086033780) 通过。[私用安装](25.02.md) 的 run136 覆盖中文路径、断网双仓首建、移走仓库后重开与桌面、CLI、MCP 同一条蜜。noexec147 验证禁止执行的目标在写入前被拒。
- 同一提交的 [Intel Mac](https://github.com/ousc/TriAI/actions/runs/52086033787/job/161053591939)、[Apple Silicon](https://github.com/ousc/TriAI/actions/runs/52086033787/job/161053592243) 与 [Windows x64](https://github.com/ousc/TriAI/actions/runs/52086033703/job/161053591942) 均通过生产宿主编译、架构检查、48 项桥接与动效检查及 446 项前端测试。Mac 各通过 62 项宿主测试，Windows 通过 36 项。
- [审核入包](02.04.md)与[撤回回放](02.05.md)通过。文档改绑后重解析、人工否决保留与离线重开见 [20.02](20.02.md)。
- [普通关系差分](09.02.md) 的 stage132 在热切版与重开后核对 55 项发布命中、R77 暂存冲突命中和 56 项发布未命中，冲突事务回滚无残行。
- [增量重算](15.02.md)和[双仓依赖切换](15.80.md)已与全量结果对照。[21.02](21.02.md) 覆盖回环 TCP、子进程管道、进程内共享字节及停采后的蜜回放。
- [旧读回收](17.02.md)与[切版续页和撤权](23.80.md)已有 Linux 实测。断网向量检索见 [22.02](22.02.md)，桌面首建使用独立批准的测试模型，见 [24.02](24.02.md)。
- [24.54](24.54.md) 已完成 Linux 正式窗口十二页宽窄布局与交互验收。[24.46](24.46.md) 记录键盘回焦、非颜色标签和 GTK 组字，[24.81](24.81.md) 记录审核决定与历史查询。

## 工程建立后必跑

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- `python3 -B tools/oracle/test_review.py`，完整差分见 [14.02](14.02.md)，另运行 `python3 tools/ci/check_tasks.py`
- `pnpm install --frozen-lockfile` 和 `pnpm --filter @triai/desktop test`
- `actionlint` 和[四目标安装包验收](ci-matrix.md)
