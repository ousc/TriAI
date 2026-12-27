# triAI Agent 接口

CLI 与 rmcp 代理共用八个只读工具。下方的 demo-attach 是协议样本，安装指南中的空库使用 demo。规则语义见[发布与查询协议](../spec/protocol.md)、[关系目录](../spec/relations.md)和[读租约](../spec/engine.md)。真实客户端验收进度见[任务 23](../docs/tasklist/23-agent.md)。

## 连接知识库

默认手工连接方式不变。按[安装与 Agent 接入指南](../docs/install/README.md)核对程序，启动独立服务，将 `TRIAI_STORE` 设为库根目录的绝对路径，使用 `triai mcp`。

### Linux 桌面首建的知识库

用创建知识库的同一 Linux 账户打开已安装的 triAI 桌面客户端，进入目标工作区并保持客户端运行。终端和启动 MCP 的 Agent 都要沿用桌面进程的 `XDG_DATA_HOME` 和 `HOME` 设置。使用 `--desktop` 时必须取消设置 `TRIAI_STORE`，包括客户端配置中注入的同名变量。确认 `triai` 在各自的 `PATH` 中，或直接指定已安装的 CLI 绝对路径。

把下方的 `local-<64小写hex>` 整体替换为工作区标识（`local-` 加 64 位小写十六进制字符）。先核对返回的 `workspace` 和 `release`，再让 Agent 通过标准输入输出启动代理。

```sh
triai context --desktop 'local-<64小写hex>' --json '{}'
triai mcp --desktop 'local-<64小写hex>'
```

使用 [render.py](clients/render.py) 为客户端生成桌面工作区配置。将 `$PREFIX` 设为安装前缀的绝对路径，`$WORKSPACE` 设为上一步核对的完整标识。将 `codex` 换为 `claude-code` 或 `cursor` 可预览另两种格式。

```sh
python3 -B "$PREFIX/share/triai/clients/render.py" codex "$PREFIX/bin/triai" --desktop "$WORKSPACE"
```

生成的 `command` 是 CLI 的绝对路径，`args` 是 `["mcp", "--desktop", "local-<64小写hex>"]`。桌面模式复用已打开的知识库，配置不注入 `TRIAI_STORE`。`--desktop` 与 `--store` 互斥。

### Linux AppImage

将 `$IMAGE` 设为已安装且可执行的 triAI AppImage 的固定绝对路径。临时挂载目录会随进程退出失效。使用随包的 `usr/share/triai/clients/render.py` 或从仓库根目录运行以下预览，客户端可选 `codex`、`claude-code` 和 `cursor`。

```sh
python3 -B integrations/clients/render.py codex "$IMAGE" --appimage --desktop "$WORKSPACE"
python3 -B integrations/clients/render.py cursor "$IMAGE" --appimage --store "$TRIAI_STORE"
```

`--appimage` 让预览工具在 `mcp` 前加上 `--cli`，以便 AppImage 启动代理。桌面工作区使用 `["--cli", "mcp", "--desktop", "local-<64小写hex>"]`，独立服务使用 `["--cli", "mcp"]`。Python 调用可传 `appimage=True`。直接调用已安装的 `triai` 时省略此选项。

## 目录与接口

[v1/tools](v1/tools) 每份 JSON 是一项 MCP Tool 定义，含相互独立的 Draft 2020-12 inputSchema 和成功 outputSchema。目录 v1 标识 Agent 传输格式，与 MCP 协议修订、知识 release、规则版本分开。CLI 使用去掉 `triai_` 的动词和同一份参数 JSON。服务器通过 rmcp stdio 暴露 tools/list 和 tools/call，按双方支持的 MCP 版本协商。日志只写 stderr。

| 工具 | 输入与语义 |
|---|---|
| [triai_context](v1/tools/context.json) | 选择有权访问的工作区与发布。省略 workspace 仅限上下文唯一，省略 release 仅在首次选择时解析 Head |
| [triai_search](v1/tools/search.json) | exact、text、vector、hybrid 只提供候选。score 仅用于同一检索内排序 |
| [triai_references](v1/tools/references.json) | 指定目标和声明，按 R11 反查引用 |
| [triai_calls](v1/tools/calls.json) | direct 由 R14 和 R18 连接，按 site 区分。reachable 用 R19，不承诺单条直接边 |
| [triai_trace](v1/tools/trace.json) | 按运行批次与发送事件枚举 R81 和 R82。静态的 R33 交给 query |
| [triai_impact](v1/tools/impact.json) | 在同一个 release 的 R48 两侧枚举 R53。迁移建议、冲突和缺失用 R83–R85 |
| [triai_query](v1/tools/query.json) | request.op 为 ask 或 select。所有 85 项原子均可用。服务按发布、语法、参数次序检查，核对元数及 witness 绑定 |
| [triai_explain](v1/tools/explain.json) | subject 传已绑定原子或服务签发的 honey_id。summary 返回成员判断和出处句柄。replay 在授权后按 part 从 0 递增交付，逐块解码 Base64 后拼接为完整可重放包 |

### 格式约束

MCP 代理会为分页和蜜句柄保留原连接。每个代理最多保留四条空闲连接，空闲 25 秒后释放。分页期间先取完当前页序列，再用同一连接签发的蜜句柄获取摘要。跨代理、重连或超时后，重新指定原发布和关系参数获取摘要。一次性 CLI 查询结束后连接关闭，下一次 explain 使用完整关系参数。

- workspace 是服务签发的工作区引用，不是路径。release 为不透明字符串。Agent 表面上的实体标识、快照号、原子常量和结果列用无前导零的十进制字符串，桥接层无损还原为协议自然数。不得改变发布包的原生整数格式。变量层数、页大小和块号为小整数。select 的每个 null 独立枚举。查询参数里不接受 SQL、Cypher 或任何写操作。
- 所有页面都要绑定授权、工作区、发布、规则与参数。limit 范围 1 至 100。next_cursor 为 null 表示本次枚举结束。coverage 表示来源覆盖，独立于翻页进度。release 或授权变化时不得拼接结果。撤权后停止交付，拒绝未经授权的原文或回放。句柄只引用服务端不可变记录，不授予权限。
- replay 以完整 explain 结果为准，包含活动域、规则版本、所读基础关系的所有行、来源以及重放所需归档，不能只发命中记录。分块未齐时不能宣称已复算。R62 的直接引文另查 R80。
- 每条连接独立映射请求 ID。取消、断线或超时只影响本请求及其租约。未完成计算不写成 false，也不缓存为否定。重连显式传原 release，从第一页开始。授权范围由服务端判断，工具的 readOnlyHint 只是提示。
- MCP 成功时将 [requests.json](v1/requests.json) 的 expected 放入 structuredContent，并用同值 JSON 文本提供 content。合法无匹配是 false 或空数组。工具错误用 isError 与可恢复的短错误信息，如 NO_RELEASE、BAD_QUERY、INDEX_NOT_READY。未知工具和协议层错误走 JSON-RPC 错误。错误消息不得泄露原文、路径或凭据。

## 对照样本

以下共用 [Lean 最小样本](../lean/Demo.lean) 添加引用之后的 R01(0,0,1)。fixture 和 demo-attach 只是本目录的合成标签，不对应任何用户工作区。下列消息展示已协商的传统 MCP 会话中的一次调用，新版请求元数据交由 SDK 处理。

```json
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"triai_query","arguments":{"workspace":"fixture","release":"demo-attach","request":{"op":"ask","query":["atom","R01","0","0","1"]}}}}
```

```sh
triai context --json '{}'
triai query --json '{"workspace":"fixture","release":"demo-attach","request":{"op":"ask","query":["atom","R01","0","0","1"]}}'
triai explain --json '{"workspace":"fixture","release":"demo-attach","subject":{"relation":"R01","args":["0","0","1"]},"view":"summary"}'
```

[v1/requests.json](v1/requests.json) 覆盖八个工具。request.params.arguments 同时是 CLI 的 JSON 参数，expected 是接口形状样本。目录没有真实发布包或运行追踪，空列表不能充当实测结论。[invalid.json](v1/invalid.json) 给出每个工具的拒绝样本。

## 客户端与 Skill

独立服务可用 [render.py](clients/render.py) 的 `--store` 参数将库根目录写入预览中的服务器环境。追加 `--existing 配置文件路径` 可检查合并结果。标准错误报告 `add`、`replace` 或 `unchanged`，标准输出仅含 triAI 条目。脚本不会写入用户配置。Python 调用 `preview(client, executable, existing, desktop=workspace)` 可通过 `.merged` 取得保留其他服务器的完整配置，重复预览同一配置会保留原文。

工具发现只需要代理，实际查询还要求后台服务与授权。接入后通过[同版读取场景](../tests/scenarios/pinned-read/pinned.test.ts)核对游标和撤权边界，该场景使用模拟服务。

使用 [Codex](clients/codex.toml)、[Claude Code](clients/claude-code.json)、[Cursor](clients/cursor.json) 模板时，将 __TRIAI_EXE__ 替换为已安装且可执行的稳定绝对路径，参数 mcp 独立传递。按各自格式转义路径，仅合并 triai 条目，不能覆盖其他服务器。Codex 使用 config.toml，Claude Code 项目配置使用 .mcp.json，Cursor 项目配置使用 .cursor/mcp.json。客户端只启动代理，由独立用户服务持库。Skill 以 [skills/triai](skills/triai/SKILL.md) 为单元，随客户端支持的技能目录分发。模板与技能均未注册。

## 静态核验

开发机可用 Node.js 和 Ajv 8（需可解析 ajv/dist/2020）从仓库根运行 `node integrations/check.cjs`。脚本校验 16 份模式、正反输入输出、关系名与模板形状。业务规则、原文权限、分页、取消、重连和真实连接仍按任务 17、23、25 记录验收。

## 原生服务联验

### 按模板启动代理

在 Linux x86_64 上准备同一构建的 triai、triai-daemon、triai-reader，放在同一目录。以下命令从仓库根目录执行，需要 Python 3.11 或 Python 3.10 加 tomli。使用已核验的绝对路径。使用源码构建时，供联验的程序可这样生成。

```bash
cargo build --locked -p triai-cli -p triai-daemon --features triai-daemon/native --bins
python3 -B integrations/clients/stdio.py --bin "$PWD/target/debug"
```

默认顺序核验三份配置。追加 `--client codex`、`--client claude-code` 或 `--client cursor` 可单独定位。脚本在临时目录建立独立样本库和技能目录，生成配置再读取其中的 command、args 和 env，按参数数组启动真实代理。逐帧核对初始化、工具定义、[技能的九步调用](skills/triai/references/queries.json)、无效发布、跨工作区和未授权回放。输出只有各模板的检查结果，不会写入用户配置或启动产品客户端。

样本库的固定发布为 `sample / pinned`。局部调用和引用允许在覆盖范围未知时继续取蜜。若任务要求完整清单，则在缺少范围依据时停止完整性判断。`node integrations/skills/check.cjs` 可单独核对这个分支及正文夹带指令的处理。

### 会话与重启

Linux x86_64 上先构建同一提交的守护进程和读取进程，再执行[标准流协议用例](../crates/cli/tests/mcp.rs)。用例在临时库中独立建立带两条分支记录的合成包，启动服务和两个代理。该包只在测试期间存在，不能用上面的 demo-attach 参数替代其测试输入。

```bash
cargo build --locked -p triai-daemon --features native --bins
TRIAI_TEST_DAEMON="$PWD/target/debug/triai-daemon" cargo test --locked -p triai-cli --test mcp live_daemon -- --ignored --nocapture
```

使用自定义构建目录时将 TRIAI_TEST_DAEMON 指向对应的绝对路径。检查查询第一页和续页、蜜摘要与重放、一个代理退出后另一个继续读取、服务重启后恢复同一发布，以及撤销授权后拒绝读取。测试对端直接使用标准流协议。

### 产品客户端记录

在隔离的验收环境里让 Codex、Claude Code、Cursor 连接同一份已批准的可分发样本。分别保存客户端版本、triAI 提交、制品摘要、样本摘要、固定发布和协商的协议版本。按下表记录每个客户端的结果，并附 CLI 对照。只保留已脱敏的请求顺序、字段、状态、分片长度和摘要。

| 记录项 | 核对内容 |
|---|---|
| 发现与定位 | 启动代理，完成初始化，列出八个只读工具。用 context 固定版本，用 search 找到已知实体 |
| 关系 | 对 references、calls、trace、impact 各取一条已知结果，按蜜句柄反查，比较关系、参数和成员值 |
| 分页与取消 | query 每页取一条，对照完整结果。取消在途查询，再从另一客户端读取同一发布，检查无迟到响应串入 |
| 回放与撤权 | 用 explain 取摘要，在获授权的演练环境完成一次回放。由授权管理者撤权后，用旧句柄再取分块，应无原文交付 |
| 断线与恢复 | 关闭一个代理，另一个继续读取。重连显式指定原发布，重取第一页并与 CLI 核对。标准输出逐帧均应为协议消息 |

三款产品的验收状态分别见[任务 23.02](../docs/tasklist/23.02.md)。安装指南中的空库用于首次接入检查，非空关系和多页查询需要带对应数据的验收样本。
