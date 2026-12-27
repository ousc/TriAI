# 并发与恢复的测量口径

[任务 26](../../docs/tasklist/26-stress.md) 使用固定轨迹。统计入口 `report.py` 只读观测记录，采集入口 `run.py` 启动独立的基准进程。两者均保留失败请求。

## Linux 路径查询基准

在干净工作树中构建，与运行数据一并保留实际提交号和构建命令。输出目录必须尚未创建。

```sh
cargo build --release --locked --offline -p triai-daemon --example bench_paths
cargo build --release --locked --offline -p triai-cli --bin triai
base=$(mktemp -d)
python3 -B tools/bench/dataset.py "$base/data"
python3 -B tools/bench/run.py "$base/data" "$base/run" --commit "$(git rev-parse HEAD)"
python3 -B tools/bench/report.py --measured-only "$base/run/observations.jsonl"
```

设置过 `CARGO_TARGET_DIR` 时向采集器提供 `--server` 和 `--cli` 两个可执行文件路径。脚本读取 Linux 的 `/proc`。每个场景单独启动服务。八路并发使用本地套接字协议，二十路 Agent 各持有一个 `triai mcp` 标准流子进程。宽扇出与深链使用每页 100 项的游标请求。预热阶段先构图并做版本探针，冷读在每页请求重建正反索引。通过控制流提交变更或重启时，计时持续到指定版本查询正确返回。

输入是 10,000 个已解析调用边文件。每个文件包含固定编号、调用边和合成原文，路径计算使用核心库的 `Paths`。反查定位一个调用者，宽扇出取 1,000 个被调点，深链取 256 层可达集，批量影响取共享目标的 32 个调用者。答案按编号构造，独立于遍历器。前十次变更各替换 100 个文件。另一次只变更原文，核对调用者不变且来源摘要更新。保留旧游标页与新旧来源探针至 `retention.json`。基准返回的蜜标识包含发布号、快照内容摘要和端点。完整的蜜重放、源语言解析、桌面 UI、向量检索、持久化写入耗时需要另外核验。

队深和等待时间取自采集器的单会话串行队列。`*.timings` 记录每页索引准备和路径求值纳秒数。`transfer_us` 为出队至接收并核对结果减去这两段后的时间，包括组帧、传输、分页和客户端处理。`*.rss` 每约 5 毫秒采集服务与 MCP 进程的驻留内存之和，短请求沿用入队前最近一次采样。共享页可能重复计入。`*.events` 保存逐场景请求终态。

## 故障实验

```sh
cargo test --locked --offline -p triai-store --lib restore::replay
cargo test --locked --offline -p triai-store --features native --test commit_crash -- --nocapture
cargo test --locked --offline -p triai-daemon --features native --lib connections::tests
```

原生存储实验在独立目录中强制结束写进程。每项恢复记录包含故障点、目标发布、重读包摘要和 R17 查询复核后的耗时。另以屏障触发同父竞争，区分旧代次和旧父提交，检查已固定的读者与重开后的发布链。连接中断实验独立验证取消、迟到的回调和连接复用。归档评审时将这三份日志与同一提交的六场景记录放在一起。

```sh
python3 -B tools/bench/report.py --check
python3 -B tools/bench/report.py --trace
python3 -B tools/bench/report.py observations.jsonl
```

`--check` 仅核对固定轨迹和模拟记录的统计结果。`--trace` 输出 JSONL，首行含工作负载与摘要，随后每行一项任务。输入报告的记录由执行器另行采集。

## 执行顺序

每个场景从同一数据集的发布 0 开始，独立使用单调时钟。执行器将清单中的查询名和文件序号映射到固定查询，归档数据集、查询参数、变更补丁及基准答案。数据集摘要覆盖这些内容。每个目标发布序号须对应唯一的不可变发布标识，核对返回值和蜜时均要记录实际版本。

- 10,000 个文件，单点反查、宽扇出、深调用链、批量影响分析按轮次和会话轮换。每轮间隔 100 毫秒，每个请求截止时间为 2 秒。
- 冷读每次清空引擎派生缓存，暖读预热后计时。用同一脚本记录 8 路并发和 20 个 Agent。按计划时间入队，超出容量照实记录限流或拒绝。
- 持续变更每 10 轮更新连续 100 个文件。先提交变更请求，再发出同轮新目标版本查询。目标未就绪时记录 `not_ready`，禁止自动读取旧版。恢复场景在第 50 轮发出查询前重启服务。
- 发布或重启开始后，执行器须等到目标版本可回答约定的查询并核对返回版本，才记录就绪。未完成的发布和查询也必须有终态记录。

## 测量文件

首行字段为 `format="triai-run/1"`、`source`（实测为 `measured`，测试数据为 `fixture`）、`machine`（设备、系统与资源配置）、`commit`（完整 Git 对象 ID）、`dataset_sha256` 及轨迹首行的 `trace_sha256`。摘要为小写十六进制。报告保留来源标记，执行器负责保证标记真实。

其余行按任务 `id` 一一匹配，允许乱序。任何缺行、重行或陌生 ID 都会导致整份报告无效。

| 适用范围 | 必填字段 |
|---|---|
| 所有任务 | `id`、`status`、`start_us`、`end_us`。起止是场景内相对时间，包含队列等待 |
| 所有查询 | `queue_us`、`queue_depth`、`rss_bytes`，包括失败请求。RSS 为请求窗口内所测进程组的峰值 |
| 返回答案的查询 | `observed` 为非空的实际发布序号数组，汇集所有返回片段和蜜。`expected`、`actual` 为规范编码的结果成员字符串数组，按集合核对。另记录 `scan_us`、`transfer_us`、`solve_us` 三段耗时 |
| 发布和恢复成功 | `ready_release` 须与轨迹目标序号一致。此时 `end_us` 取就绪检查完成时间 |

`status` 可取 `ok`、`rejected`、`rate_limited`、`timeout`、`not_ready`、`error`。时间、序号、计数均用非负整数。执行器对超时及失败提供真实观测值，不能把空答案代替失败。

## 报告解释

- 按场景和查询类型分别统计。返回答案先查混版，再查单一错版，最后核对答案。假阴性和假阳性按有缺失或多余成员的请求独立计数，可与版本错误重叠。无返回的请求不计入已核对答案数。
- 失败率的分母包含所有请求，分子包含所有未正确完成的请求。吞吐为正确完成数除以本组最早入队至最后结束的秒数。零时长时吞吐为空。
- 端到端延迟分全部请求、正确完成两组，分段延迟仅统计正确完成的请求。P95、P99 使用向上取整的最近秩，空样本为 `null`。就绪时间单列成功事件的分位数，并另报未就绪次数。
- `thresholds` 保持为空，回归线见[首轮评审](../../docs/tasklist/26.02.md)。脚本不验证硬件配置、外部执行器或答案来源的真实性。

## 实测入口

基线收集使用 `python3 -B tools/bench/report.py --measured-only observations.jsonl`，拒绝模拟来源。实测首行另含非空的 os、cpu、executor（采集器版本）、正整数 ram_bytes 以及 initial_releases（六个场景名分别映射到整数 0）。成功的发布和重启记录另含 `ready_probe="query_and_release"`，表示已完成查询和返回版本的双重核对。采集器和运行主机的真实性仍须由运行记录核实。

轨迹摘要逐行覆盖工作负载及所有任务，每行按键排序、无额外空白、以换行结尾。保持原始轨迹不变。任何任务不得提前入队，成功查询的截止点为计划时刻 at_us 加 deadline_us，调度迟到也占用预算。超时必须记录为失败。

## Linux 原生后台

`native.py` 启动实际安装布局中的 `triai-daemon`、同目录的 `triai-reader` 与 `triai mcp`。每轮默认间隔 100 毫秒，截止时间 2 秒。可先用四轮检查接线。

```sh
cargo build --locked --offline --release -p triai-daemon --features native --bin triai-daemon
cargo build --locked --offline --release -p triai-cli --bin triai
cargo build --locked --offline --release -p triai-daemon --bin triai-reader
base=$(mktemp -d)
bins="${CARGO_TARGET_DIR:-target}/release"
python3 -B tools/bench/native.py "$base/smoke" --bin "$bins" --commit "$(git rev-parse HEAD)" --rounds 4
python3 -B tools/bench/native.py "$base/run" --bin "$bins" --commit "$(git rev-parse HEAD)" > "$base/report.json"
python3 -B tools/bench/native.py "$base/run" --report
python3 -B tools/bench/native.py "$base/delay" --bin "$bins" --commit "$(git rev-parse HEAD)" --rounds 8 --delay-ms 350
```

采集器在专用临时目录内创建私有策略与初始包。发布 a 包含一处静态调用。采集先跑单路与八路 IPC，再用二十个独立 MCP 客户端轮询直接调用、反查、可达关系和精确检索。每条成功回复都对照预先构造的成员、版本、覆盖状态和蜜标识。停止后台并移除初始包后，再从同一目录重开。另以独立目录启动发布 b，比较声明变化。每次就绪均导出 R18 的蜜并调用 CLI 离线重放。

Linux 后台可同时保留 112 条连接，最多执行 16 个请求，执行与等待合计最多 48 个请求。空闲连接保留游标和蜜，不占执行名额。报告中的 `disconnected` 单列断连次数，属于错误统计的子集。出现请求错误、错版、答案不符或某阶段无成功请求时，统计程序输出结果并以非零状态退出。

`input.json` 包含完整输入包、请求、独立预期和时间表。`metadata.json` 记录输入、程序和采集脚本摘要。`native.jsonl` 保存逐任务排队、发出、收到、终态和原始响应。即使回复超过截止时间也核对答案。每路按序消费，提交线程按单调时钟独立入队。延迟实验可对照第一轮的结束与后续轮次的入队时刻。每阶段 `.rss` 约每 5 毫秒采样一次后台进程组和 MCP 子进程的 RSS 总和，共享页可能重复计数。重开耗时包括就绪探测和离线验证。

这组观测独立于一万文件路径基准。后台只读入口尚不能从客户端发布新版本，独立对照不计入在线热更新。请求往返包含真实读库、隔离求值与传输，内部阶段没有分别打点。桌面渲染和全文、向量索引未参与本次测量。统计保留拒绝、限流和超时，按[原生服务回归线](../../docs/tasklist/26.02.md)分阶段复核。
