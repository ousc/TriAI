# S14 约束对齐与 VA1 离线验收

生产入口为 Rust 的 `triai-alignment`。导入时需要固定 Git 镜像、树、配置、仓库槽位和源码范围。现有调用导航只作为检索输入。没有经过 S02 闭合目标核验的调用不能传递跨函数确证。原始导航记录不得自行标真。源码位置锚点只描述局部操作，不能证明调用发生、实现覆盖全部入口或用户可见诊断已发出。

## 从冻结包复跑

在开发树根目录运行。需要设置 A 指向证据目录，包含 input、baseline、calls.json、eval/gold.json 和 va/spec。验收使用 macOS 的 sandbox-exec、Python 3.11、Rust 和本地 Cargo 依赖。run.sh 使用新目录，不会覆盖已有轮次。保持 reference 和生产输入分离。

```sh
export A="$HOME/.local/share/triai-mac-dev/alignment-28194b6"
cargo build --release --offline -p triai-analysis --bin triai-alignment
cargo test --offline -p triai-analysis --lib production::alignment
python3 tools/alignment/baseline.py --out "$A/baseline"
bash tools/alignment/va/run.sh "$A" rerun-01 target/release/triai-alignment
(cd "$A/va" && python3 spec/varray_score.py rerun-01/report.json)
```

每轮保存生产命令、检查器摘要、八组明细、隔离变换、计分输入和独立证据。官方汇总器退出 1 表示未达标，2 表示数据格式非法。report.json 中每个 evidence 字符串是 evidence.json 的键，内容按 Rust serde_json 规范序列化后取 SHA-256。执行前可用 git show 2dcdb78:spec/varray_score.py 与包中脚本逐字节对照。公开参考仅存在于工具和验收进程中。

## 查询与复查

```sh
n="$A/va/zero2"
"$n/prod" query "$n/full" duty 0
"$n/prod" query "$n/full" point 0
"$n/prod" query "$n/full" concept VArray 0 17
"$n/prod" query "$n/full" spec docs/Chapter_02_Types.md:2099
"$n/prod" query "$n/full" source compiler:src/Sema/TypeCheckBuiltinExpr.cpp:347
python3 tools/alignment/va/coverage.py "$n/full" "$A/input"
python3 tools/alignment/evaluate.py score "$A/eval/gold.json" "$n/full" "$A/ranks.json"
python3 tools/alignment/incremental.py "$n/prod" "$A/changes-01"
```

迁移到新目录后若修改时间变化，在解压副本运行 `"$n/prod" index "$n/full"` 重建本地分页索引。跨版本用 file、commit、字节区间和规则摘要识别来源，数字 ID 只在同次导出内使用。先沿 pairs.jsonl 中的 duty 和 point 定位两端，再核对 slices.jsonl、tasks.jsonl、reads.jsonl 和原始输入。reads.jsonl 保留冻结读取轨迹字节。roles、controls、sources 使用 UTF-8 左闭右开区间。候选池截断情况见 tasks.cuts。迁移记录基于源行重叠，不代表义务等价。阶段比较使用同一次生产的各阶段排名，公开样本不能代替独立盲验。

G1 和 G2 的调度、回退测试在固定归档中的两章规范和四份源码上进行。每次独立改变一个条件，按文件复用未变的点摘要，重算检索及配对，并与干净构建对比。未测试整个四仓变更或并发调度。所有模型实验独立保存。未决提案进入证据核验前不得确证。clang_audit.py 只对现有调用位置核查单个翻译单元的静态声明与槽位，不能为缺失的图边赋值。
