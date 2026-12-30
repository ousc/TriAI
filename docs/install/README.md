# triAI 安装与 Agent 接入

先确认本机服务能回答一次固定版本查询，再连接 Agent。CLI 与 MCP 都连接当前用户的服务。关闭桌面窗口后，服务需要继续运行。

## 选择安装方式

已经拿到同一构建的 Linux 原生程序，可以直接按下文建一个空的演练库。使用发行包前，核对[制品清单、签名和构建身份](../../tools/release/README.md)。每个目标的干净系统验收记录见[安装验收要求](../../tools/release/install/README.md)。当前还没有覆盖全部平台的最低系统实测结论。

| 目标 | 系统与离线依赖 | 安装位置与可用范围 |
|---|---|---|
| Linux x86_64 | 以 Ubuntu 24.04 为构建基线。原生读取进程需要内核支持 seccomp 与 close_range。桌面还需要兼容的 glibc、GTK 3、WebKitGTK 4.1 | Deb 由系统包管理器安装，AppImage 放在固定目录。命令行联调可独立运行，程序目录需包含 triai、triai-daemon 和 triai-reader |
| macOS arm64、Intel | 两套 DMG 分别以 macOS 14.0 为部署目标 | 内部验证使用当前用户独占的 `~/Applications`。系统目录若允许管理员组写入，后台将拒绝启动。参见[安装位置](../../tools/release/macos/README.md)。原生读取链仍需平台适配 |
| Windows x64 | 核对 MSVC 运行库与随 NSIS 安装程序提供的离线 WebView2。最低 Windows 版本待安装验收 | 使用安装目录的 triai.exe。命名管道客户端已接入，完整服务仍需 Windows 适配 |

桌面运行库、分析器、语法资源和模型应随受信安装物或经核验的离线资源包取得。模型与向量索引缺失时仍可使用精确检索。仅下文的配置预览脚本需要 Python 3.11+，Python 3.10 需要 tomli。发行程序不依赖 Python、Rust、Node 或本机编译器。

[部署网页版](web.md)可通过 HTTPS 访问已有知识库。

## Linux 原生程序

通过 SSH 管理 Linux 工作区，见[终端安装与授权](terminal.md)。在图形会话中[查看发布历史](desktop-publications.md)。

已有桌面选仓记录时，可按[首次索引](first-import.md)发布自己的仓库。

在 Bash 中输入已核验的程序目录绝对路径。保持三个程序来自同一次构建，放在同一目录。测试原生服务时使用启用了 native 的守护进程。安装位置应在升级后仍可找到，避免临时解包目录、源码构建目录和用户可替换的共享路径。

```bash
read -r -p 'triAI 程序目录绝对路径 ' TRIAI_BIN
TRIAI_EXE="$TRIAI_BIN/triai"
"$TRIAI_EXE" version
"$TRIAI_EXE" self-check
test -x "$TRIAI_BIN/triai-daemon" && test -x "$TRIAI_BIN/triai-reader"
```

任一命令失败时先修复安装。记录版本、提交与程序路径。自检核对内置规则目录，服务连接在后一步验证。

### 建立独立演练库

下列命令使用仓库的[最小发布包](../../fixtures/packages/minimal.json)，固定工作区为 `fixture`，发布为 `demo`。在全新私有目录生成同样的规范 JSON 字节，不接触已有工作区。生产库应由授权的发布方提供包和独立审批的摘要，不能直接信任待导入文件自己给出的摘要。

```bash
umask 077
export TRIAI_STORE="$(mktemp -d /tmp/triai-demo.XXXXXXXX)"
export TRIAI_WORKSPACE=fixture
printf '%s\n' "$TRIAI_STORE"
(
  set -eu
  cd "${TRIAI_STORE:?}"
  set -C
  printf '%s' '{"schema":"triai/1","release":"demo","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}' > initial.json
  digest="$(sha256sum initial.json)"
  printf '{"workspace":"fixture","replay":false,"approved":{"demo":"%s"}}\n' "${digest%% *}" > policy.json
)
```

临时库只供演练。日常使用时把 TRIAI_STORE 指向已经建好的持久库根目录，不填源码仓库、数据库文件、套接字或工作区名。库目录由当前用户独占，目录权限为 0700，策略和初始包权限为 0600。路径太长时应选择更短的私有目录，为本机套接字留出空间。演练策略仅开放查询和摘要，未授权原文回放。

### 启动与首次查询

完成上一步后，在同一个终端启动服务。保留该终端和进程号。等待输出 READY，再执行后续命令。服务进程退出、未显示就绪或读取进程不可用时，先检查依赖与审批记录。

```bash
"$TRIAI_BIN/triai-daemon" &
TRIAI_PID=$!
```

```bash
"$TRIAI_EXE" context --json '{}'
"$TRIAI_EXE" query --json '{"workspace":"fixture","release":"demo","request":{"op":"ask","query":["atom","R01","0","0","1"]}}'
"$TRIAI_EXE" explain --json '{"workspace":"fixture","release":"demo","subject":{"relation":"R01","args":["0","0","1"]},"view":"summary"}'
```

首条命令应返回 fixture、demo 和规则版本 triai/1。最小包没有分支引用，因此 R01 返回 false，蜜摘要应给出相同的成员判断。实际查询先固定 context 返回的 workspace 和 release，后续原样使用。当前 Linux 服务每个库只绑定一个工作区。切换库时重启对应的代理，再调用 context。分页使用同一 MCP 连接，其他查询条件保持不变。一次性 CLI 进程退出后不要跨进程复用游标和蜜句柄。

### Linux 后台热发布

独立宿主可用 `triai-daemon --publish-stdin` 启动后台。标准输入和输出均使用匿名管道。只传入 `TRIAI_STORE` 和 `TRIAI_WORKSPACE` 两个 triAI 环境变量。普通启动方式、桌面窗口、TUI 和 MCP 查询通道不接受写入。

启动前在 `policy.json` 的 `approved` 中登记父版和子版的发布标识及规范包 SHA-256。收到 `READY` 后，宿主依次发送四字节大端无符号长度和对应的完整规范 JSON 字节，单包上限 64 MiB。每次等待一行回复后再发送下一包。

- `PUBLISHED` 表示提交成功。新连接可读取新版本，旧游标继续绑定原版本和原连接。
- `REJECTED` 表示本次未获发布确认。重新查询当前版本并核对审批摘要和父版本。连接中断时也应先核对当前版本。

管道结束或长度越界后停止接收更新，读服务继续运行。更改授权文件会使在用连接失效。预先批准的版本切换无需改写该文件。

### Linux 服务的查询范围

| 工具 | 当前服务行为 |
|---|---|
| context | 读取经批准的发布、目标、快照和变更标识。演练库的三个标识列表均为空 |
| search | exact 比对完整的字典规范键。匹配区分大小写，普通名称或子串可能返回空。text、vector、hybrid 暂未接入服务，返回 INDEX_NOT_READY |
| references、calls | 返回引用和调用。直接调用保留调用点，可达调用返回函数对。对照查询时保持相同的构建目标 |
| trace | R81 表示发送与写入之间有已记录的因果路径。R82 仅确认两个端点，不能据此认定有因果关系 |
| impact | 指定已登记的比较，返回失去绑定的旧使用点。空库没有合法比较，随意指定变更标识会得到 BAD_QUERY |
| query | ask 作成员判断，select 可按关系分页。需要完整枚举某项关系时使用 select |
| explain | 有读取权限时可取摘要。回放还需要策略允许。MCP 使用同一会话下刚签发的蜜句柄，CLI 使用明确的关系与参数 |

搜索和四个关系工具只交付有界结果。即使 next_cursor 为空，也要查看 coverage。partial 表示只覆盖一部分，unknown 表示覆盖范围尚未确认。

## 接入 Agent

在包含 integrations 目录的发行资源或仓库根目录运行预览命令。脚本只把 triAI 条目写到标准输出。若需要在合并前校验已有配置，追加 `--existing` 和文件路径。预览不会写入用户配置，也不会启动任何客户端。

```bash
python3 -B integrations/clients/render.py codex "$TRIAI_EXE" --store "$TRIAI_STORE"
python3 -B integrations/clients/render.py claude-code "$TRIAI_EXE" --store "$TRIAI_STORE"
python3 -B integrations/clients/render.py cursor "$TRIAI_EXE" --store "$TRIAI_STORE"
```

| 客户端 | 配置位置 | 需要合并的内容 |
|---|---|---|
| [Codex](https://developers.openai.com/codex/mcp/) | 用户配置 ~/.codex/config.toml 或受信项目的 .codex/config.toml | mcp_servers.triai 及其 env 子表 |
| [Claude Code](https://code.claude.com/docs/en/mcp) | 项目根目录 .mcp.json | mcpServers 内的 triai 对象，保留 stdio 类型 |
| [Cursor](https://cursor.com/docs/context/mcp) | 项目目录 .cursor/mcp.json | mcpServers 内的 triai 对象 |

只合并对应条目，保留其他工具配置。不要提交个人路径、凭据或原文。如果没有 Python，参照[现有模板](../../integrations/clients)，将 command 填成 triai 的稳定绝对路径，args 保持单项数组 `["mcp"]`。把库目录的绝对路径写入该服务器的 env.TRIAI_STORE。图形客户端可能不会继承终端变量。配置中不填密码，也不要在参数中添加权限字段。

重新加载客户端的 MCP 配置，核对八个[工具名与参数](../../integrations/README.md)。将 [triai 技能目录](../../integrations/skills/triai)完整放入客户端支持的技能目录，保留 references 子目录。技能描述使用顺序，授权由服务端决定。

1. 让 Agent 先调用 triai_context，再用上面的参数调用 triai_query 和 triai_explain，核对固定发布、成员值与 CLI 相同。
2. 关闭桌面窗口，保留后台服务。再次在原会话查询 demo，并从另一客户端重复查询。关闭其中一个代理后另一端应继续正常读取。
3. 使用演练策略请求 replay，应收到 FORBIDDEN。不要改成更宽松的授权来完成检查。关闭代理后重连时重新指定 demo，从第一页开始。

## 故障处理

| 现象 | 处理 |
|---|---|
| 连接后能看到工具，但调用返回 UNAVAILABLE | 检查 TRIAI_STORE、服务进程的 READY 和启动用户。能枚举工具只说明代理已启动 |
| UNAUTHORIZED 或 FORBIDDEN | 停止请求，由工作区管理者核对当前授权。保留现有文件权限与隔离策略 |
| NO_RELEASE | 确认发布记录是否保留。需要恢复时按[恢复指南](../recovery/README.md)处理，不能自动改查新版 |
| BAD_CURSOR | 重开原发布，从第一页重新查询，丢弃旧游标及不完整的蜜 |
| BAD_PROTOCOL 或 BAD_FRAME | 核对 CLI、服务和读取进程的版本、架构与来源 |
| INDEX_NOT_READY | 明确选择同版 exact 检索，核对索引构建和资源状态 |
| 查询返回 false 或空列表 | 先区分查询成功与工具错误，再核对来源覆盖和未读取的分页 |

## 停止、卸载与重装

先记录版本与工作区，暂停写入并核验[备份](../recovery/README.md)。在各客户端停用 triAI 条目，退出代理。对本次演练启动的进程，在原终端确认进程号仍对应自己的服务后执行下列命令。

```bash
kill -TERM "$TRIAI_PID"
wait "$TRIAI_PID"
"$TRIAI_EXE" context --json '{}'
```

最后一条应提示服务不可用。使用平台卸载入口移除程序，保留数据和备份。重装后使用原持久目录，核对固定发布与查询结果。临时目录可能被系统清理，不承担备份职责。按[干净系统验收记录](../../tools/release/install/README.md)保存制品摘要、运行库、CLI 版本、三个客户端各自版本、查询与失败恢复结果。不要在验收日志中保存原文、原始游标或访问凭据。

## 指南校验

在仓库根目录运行 `python3 -B docs/install/check.py` 可比对演练包、策略、查询参数和本地链接。Linux x86_64 上追加 `--bin "$TRIAI_BIN"`，可在独立临时目录启动已核验的原生程序，检查首次查询、拒绝回放和停服提示。脚本退出时清理自己的演练目录。桌面关闭行为和三款 Agent 的接入结果仍按上文逐项记录。
