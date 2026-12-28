# 桌面首次索引

桌面端从空配置启动，选择本地 Git 主仓和可选的依赖仓，核对分支和提交，保存。首次索引由同一用户的受信主机执行。安装目标为 Linux x86_64、macOS arm64 和 x86_64、Windows x86_64。需要启用 native、repository-sync、search-text 的 triai-bootstrap 和 triai-daemon，以及独立的 triai-reader 和校验过的双语法包。

## 安装版首次构建

安装版从应用目录核对程序和资源摘要。在当前窗口选择主仓库和分支，可再添加一个依赖仓库。保存后点击「构建索引」。从磁盘恢复的配置不授予源码读取权限，未完成构建时需重新选仓。

双仓保存后可选「ArkTS · api → api.ets」。该模式将主仓的裸模块 `api` 绑定到依赖仓根目录的 `api.ets`。当前支持每仓一个语言文件、单个具名导入、顶层无参直接调用，且被调函数返回非负整数字面量。其他项目保留默认语法索引。绑定模式构建失败时可关闭开关后重新构建。

绑定模式的工作区标识包含安装资源摘要和两仓提交。重开时按发布记录校验绑定，离线读取无需重新访问仓库。进入「集成」可复制[当前桌面知识库的 MCP 配置](../../integrations/README.md)。

## 源码调用

仓颉和 ArkTS 使用随包语法分析器，读取已固定提交的源码。用户无需安装被分析语言的 SDK。知识页、调用页、CLI 和 MCP 使用同一发布版本的 `source_symbols` 查询。

静态分析按依赖槽位和语言分组。顶层函数的导入、参数和返回值能确定时，索引记录调用目标。重载、接收者或作用域无法确定时，保留候选或未解析位置。实际执行由运行记录单独回答。增量发布仅复用输入、符号和分析规则版本一致的分组。

## 安装版分支同步

以下配置由宿主在私有工作区目录中提供。配置来源独立于被分析的仓库。未配置时，桌面保留首次构建与已发布版本读取。

- `repository-install.json` 使用 `triai-repository-install/1`，指定 workspace、repository、grammar_sha256、sources、files、targets 和可选的 initial。grammar_sha256 对应安装资源清单。sources 逐项指定仓库身份和本地检出目录，files 指定依赖槽位和仓内相对路径，targets 指定跟踪标识和分支或提交。
- `registry.json` 的配方使用 `git-syntax/1`。coverage 绑定上述安装清单原始字节的 SHA-256。首次跟踪需明确给出 initial 的 tracking、selection、profile 和 dependencies。已有检查点或发布历史时保留原跟踪与暂停状态。
- `repository-control.json` 仅含 workspace 和 repository。它向当前系统用户授予该仓库的分支管理及同步任务操作权限。绑定指定桌面程序摘要的注册表只接受原有的程序身份验证。控制通道按服务会话和顺序号处理请求，超时后先查当前状态。
- 新发布的读取需独立批准。宿主可写入私有文件 `read-<发布标识>.json`，内容为 workspace、release 和 sha256。仅允许当前分支路由的精确发布标识及包摘要，撤销后未交付的回复也须重新核对权限。读取原文另需原文授权。

## Linux 显式主机配置

启动器可在首次打开桌面时通过 `TRIAI_INITIAL_HOST` 提供一份 JSON 配置。仅在这个进程中设置，保持 `TRIAI_STORE`、`TRIAI_WORKSPACE` 和 `TRIAI_REPOSITORY_SYNC_FD` 未设置。配置由受信启动器生成，禁止从待索引仓库导入。

| 字段 | 取值 |
|---|---|
| program | 受信 triai-bootstrap 可执行文件绝对路径 |
| store | 即将创建的库目录绝对路径，父目录属于当前用户，权限 0700 |
| workspace、release | 工作区名和首次发布标识 |
| grammar、sha256 | 双语法包目录绝对路径及其 manifest.json 的 64 位小写十六进制摘要 |
| allow | 独立授权的本地 Git 仓库绝对路径数组，主仓在前，可选依赖仓在后 |
| libs | 可省略的私有动态库目录绝对路径，供构建进程和本地服务使用 |
| daemon | 可选的受信 triai-daemon 绝对路径，与 triai-reader 同目录。启用后构建成功自动启动该服务并在原窗口打开概览 |

在「添加仓库」中选择相同顺序的目录和分支，保存后点击「构建索引」。桌面将完整选择记录通过标准输入交给构建进程，核对磁盘记录、仓库身份和提交。成功后显示文件数和可检索片段数。当前桌面构建限时 120 秒。若窗口中断，先核对目标目录是否已经发布，再决定是否重新构建。

## 重新打开

保留桌面选择记录。启动器再次向桌面进程传入首次发布时的配置，其中包含 daemon。即使仓库已经移走，allow 仍填写当初授权的路径。点击「打开知识库」即可读取已发布版本。此流程不访问原仓库，也不重新运行分析器。

首次发布会在库目录写入 selection.sha256，绑定两个仓库的顺序、位置与身份、分支与提交，以及工作区、发布、语法清单摘要和检索策略。这个摘要用于核对记录是否对应，访问权限仍由受信启动器和私有文件权限控制。当前策略文件上限为 16 MiB。记录不匹配或缺少摘要时，桌面不会显示打开按钮。清空选择会移除重开所需的记录，已发布的库仍可通过独立服务读取。

## 从命令行构建

设置 BIN 为上述程序的目录，GRAMMAR 为语法包目录，SHA256 为受信清单提供的 manifest.json 摘要。ROOT、DEP 是此次授权的仓库绝对路径，顺序与桌面选择一致。单仓时去掉第二个 --allow。BASE 指向仓库外已有的个人私有目录，权限 0700。STORE 必须是尚不存在的路径。

```bash
PROFILE="${XDG_CONFIG_HOME:-$HOME/.config}/com.ousc.triai/selection/profile.json"
STORE="$BASE/catalog"
"$BIN/triai-bootstrap" --profile "$PROFILE" --store "$STORE" \
  --workspace local --release first --grammar "$GRAMMAR" --sha256 "$SHA256" \
  --allow "$ROOT" --allow "$DEP"
```

每个授权涵盖选定提交的受支持源码归档，以及声明和引用标识符的词法索引。仓库目录身份、分支或提交发生变化时重新核对选择。安装程序发布到全新目录，返回文件数和索引区间数。清空桌面选择不会删除已发布的归档。

## 离线读取

配置 daemon 后，桌面校验服务进程、工作区和发布标识，随后可直接查询。这个服务随桌面进程退出。独立运行的服务不受桌面退出影响。

确认安装成功后，让服务和桌面使用同一组环境变量。服务输出 READY 后，在另一终端使用相同的 TRIAI_STORE、TRIAI_WORKSPACE 启动 triai-desktop。

```bash
export TRIAI_STORE="$STORE" TRIAI_WORKSPACE=local
"$BIN/triai-daemon"
```

在搜索页选择「词法」，输入已归档的标识符。两处同名命中各自对应源码位置，调用关系还需要符号解析。
