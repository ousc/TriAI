# BP1 · 仓颉 SDK 过程文档公开验收

[提取和验证合同](procedural-documents.md) · [工作区版本](history.md)

BP1 独立于 VA1。保留原四仓基线，新增 cangjie_build 的不可变修订，按主机和目标拆分适用上下文。不得将本页中的仓名、路径、单词、编号、参数值或原文位置作为生产识别白名单。用通用结构提取器处理未见过的章节。

## 1　参考材料

本页使用[官方仓](https://gitcode.com/Cangjie/cangjie_build)对应主题与 [GitHub 公开快照](https://github.com/cangjielanguage/cangjie_build/tree/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8)交叉查阅。下表行号以 GitHub 固定快照为准。开发侧从 GitCode 取回输入后，核对内容再使用，不能假定两个远端或浮动分支相同。

| 公开参考 | 检查范围 |
|---|---|
| [工具矩阵](https://github.com/cangjielanguage/cangjie_build/blob/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8/docs/env.md) | 平台、行列、版本区间与图例 |
| [Linux](https://github.com/cangjielanguage/cangjie_build/blob/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8/docs/linux.md#L145-L248) | 环境赋值、源码请求、三段构建、安装和复制 |
| [OHOS](https://github.com/cangjielanguage/cangjie_build/blob/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8/docs/linux_ohos.md#L231-L299) | 主机版与两个交叉目标、工具链和安装粒度 |
| [Android](https://github.com/cangjielanguage/cangjie_build/blob/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8/docs/linux_android.md#L258-L288) | 目标 API、安装与复制的路径一致性 |
| [macOS](https://github.com/cangjielanguage/cangjie_build/blob/e8a0d7bfe6848ab5d53b9532e29c7f70c4f2c5d8/docs/macos.md#L148-L178) | 留出平台，检查原生路径与跨平台泛化 |

以下为上传源码中各组件根目录的 SHA-256。它们只确定内容，不能证明与指南同版。核对时按字节比较，不自动变换换行。实际修订不同须分别保存原参考和新观测。先锁定文件，再提取结果。

| 组件 | Python 构建入口 | 顶层 CMake |
|---|---|---|
| compiler | 6bb42c642f4f0f0f276b3ea13b9e401701a30cee403092526152fafef9e59ac5 | 3682bf194e9a627c5a5ecd6ac8d734e041b31a902dc213df8bf1b8883ccdedda |
| runtime | 65a26f63fb84ea1aa4291f39f4c359afa8fae78994e2042275f36c14a8b354af | fc06aa1a99aecb127a9a29c320358aff75e4f00f4e1a4f3cac48d3d332f92f37 |
| stdlib | bc460b35c58a67b42250408f9cafb17111436d6b90b2e96bfb26451c6cca82a8 | c96c479a2c2b15b4d8c2d56149150773476151f4aee2ab7c648c724a0d31ce06 |

## 2　独立对照集

每一行均须输出来源区间、条件、对象身份、程序消费位置或缺口。对比结构化元组和完整有序列表，不能只比较关键词或总数。代码定位以组件入口的行号及语义锚点为准。

| ID | 自动检查的预期 |
|---|---|
| P01 | Linux 表格给出 cjc、runtime、std 的 CMake 区间 [3.16.5,4)。三个组件的最低要求分别为 3.16.5、3.16.3、3.16.5。较严格的联合要求与单组件下界相容。不能从最低版本推出支持所有更高版本 |
| P02 | Linux 145–160 的镜像方案中，注释意图区分 x86_64 的 lib64 与 aarch64 的 lib。逐字连续执行两次赋值时后值覆盖前值。另一个自定义路径仍是待替换的输入。保留两个视角，不生成虚假的 if |
| P03 | Linux 186–197 识别工作区根与四个 main 分支请求。tools 和 stdx 不在本次五仓范围内时报告两个外部请求，不阻断已有三组件。规范仓不可因同工作区被认作 SDK 构建依赖 |
| P04 | Linux 213–248 按 cwd 区分三个同名 Python 入口。compiler 161–181 将禁用测试、构建调试器及版本分别传入 CANGJIE_BUILD_TESTS、CANGJIE_BUILD_CJDB、CJ_SDK_VERSION。另一个 CANGJIE_VERSION 来自目标派生逻辑。命令中的 SDK 字符串不可作源码提交 |
| P05 | Linux 225–226 是加载环境与请求检查版本。没有环境脚本内容和实际解析记录时不得声称运行的是刚安装的编译器。出现版本查询命令不等于已经检查版本相等 |
| P06 | Linux 232–236 与 macOS 162–166 的运行时前缀分别为 linux_release 和 darwin_release 加规范架构后缀。Bash 花括号生成 lib、runtime 两个源。比较主机架构规范化与文档 ARCH，不从 ARCH 自动反推主机 |
| P07 | Linux 244–246 先传运行时输出根再传 OpenSSL 路径。stdlib 400 的 append 保留两次出现，129 有序分号连接至 CANGJIE_TARGET_LIB。标准库 CMake 181–183 又对各项添加 -L。不得将查找选中与所有链接搜索目录混为一谈 |
| P08 | 标准库 CMake 34–75 按平台、模式、处理器和后端生成两个目录分量。依次查找 common/模式目录/lib/平台目录/*cangjie-aio*，首个非空停止，全部为空才走 CANGJIE_HOME 回退。缓存已有 RUNTIME_COMMON_LIB_DIR 且没有覆盖时保留原值，单列本次计算值 |
| P09 | OHOS 231–249、261–277、283–299 各组件分别有主机、x86_64、aarch64 三次 build。编译器与运行时各三次 install，标准库只有一次 install。stdlib 232–278 枚举已存在的原生和 build-libs-* 目录。runtime 77–90、355–366 复用并清理构建目录。不得按最近一次 build 推断所有安装对象 |
| P10 | OHOS 下运行时接收工具链根并转成 OHOS_ROOT。编译器和标准库接收工具二进制目录与 sysroot。相同选项名的输入角色不同，按各入口代码验证。主机工具架构与产物架构独立 |
| P11 | Android 265–271 指定 android26-aarch64 与 release。上传 runtime 38–74、245–268、417–419 在无覆盖时推得 output/common/linux_android26_release_aarch64，而指南复制源使用 linux_android_release_aarch64。标准库 CMake 41–50 的无后缀特例是 API 23 aarch64 或 API 26 x86_64。输出跨快照路径差异，未确认同版、别名和目录存在性前不得断言构建一定失败 |
| P12 | compiler CMake 71–73 在没有外部指定时使用 third_party/llvm-project。只有目录名时不得绑定五仓中的 LLVM 修订。分别测试覆盖路径、已证实的挂载和未知内容 |

## 3　自动化和增量

验收器与生产器分开运行。冻结上述预期及其输入身份后，才运行生产。查全部指南与链接，逐篇报告识别块、可解析动作、适用分支、命令词覆盖、已匹配参数、已证消费、产物映射、开放端点及未知副作用。将语法失败和超预算分开，禁止省略零结果文档。

| ID | 隔离变化 | 判定 |
|---|---|---|
| M01 | 在副本中改工作区根、变量名、入口名称并同步引用，再插入无关段落 | 重定位后语义等价，证据位置更新 |
| M02 | 在 Bash 与不支持花括号展开的方言间切换，加入有空格的路径及引号 | 参数数量与未决范围按方言和引用状态变化 |
| M03 | 分别构造首目录命中、次目录命中、都命中、全空、首目录未知五个目录快照 | 依次首、次、首、回退、条件未决。次目录在最后一种中保持命中。新增更早匹配项必须使原选择失效 |
| M04 | 对 M03 加入旧缓存，再清除缓存或交换参数顺序 | 保留有序搜索、计算值和生效缓存值的差异 |
| M05 | 修改目标架构、API、工具链根与安装前缀，提供或删除显式路径别名 | 只重算受影响分区。命名差异与已验证路径同一性分别判定 |
| M06 | 两个同名入口切换 cwd，加入先前不存在的优先工具、失败的 cd 和独立子 Shell | 身份与控制流正确失效，不把子进程状态写回父会话 |
| M07 | 保留配置记录但撤除安装清单，加入同名旧文件 | 降级为计划或未知，不再断言当前动作产生该文件 |
| M08 | 加入命令替换、动态求值、不支持的脚本和外部下载指令 | 导入过程无执行、无外部请求，未知效应阻断受影响的确定派生 |

M03–M08 使用隔离虚拟输入，无需运行真实 SDK。每次同时执行增量和从头构建，按同一身份记录比较结果、条件、支持组、反证及未决状态。导出访问轨迹和重算范围。关闭仓库、网络及模型后复算历史版本。

**静态合格**要求固定参考内容可比、P01–P12 和 M01–M08 逐项通过、无错误确证、离线及增量对照一致、默认模型调用为零。正确保留规定的未知可得通过。缺证、跳过、非预期未知及输入不相容分别列出，不得按通过处理。源版本变化时分开报告参考回归与当前版本重新核查。没有真实构建证据时只报告静态结果。产物实证另列覆盖范围、实际动作和差异，不能由静态合格自动推出。

每项报告包含输入与规则身份、预期、实际元组、证据位置、状态和差异原因。记录首建、热查询、增量耗时、索引大小、模型调用及 token。保留可复跑命令、机器报告和冻结导出。既有 VA1 的分母、评分与门槛不变。
