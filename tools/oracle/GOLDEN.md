# 固定样本与持久化对照

在仓库根目录执行。使用当前待验提交构建原生后端。动态库路径须为绝对路径，导入和查询进程分别在临时工作区启动。

```sh
set -eu
out=$(mktemp -d)
cargo build --locked --offline -p triai-store --features native --example oracle_persistent
worker="${CARGO_TARGET_DIR:-target}/debug/examples/oracle_persistent"
python3 -B tools/oracle/persistent.py "$worker" --self-test
python3 -B tools/oracle/test_golden.py
python3 -B tools/oracle/golden.py collect "$worker" "$out/native" "$(git rev-parse HEAD)"
TRIAI_ORACLE_INPUT="$out/native/inputs" TRIAI_ORACLE_OUTPUT="$out/rust" \
  cargo test --locked --offline -p triai-core --test oracle_reference collect_external_batch
python3 -B tools/oracle/golden.py pair "$out/native" "$out/rust"
```

每个批次包含固定成员查询和同一关系的全参数枚举。收集阶段比对独立记录的预期成员，并检查枚举中的绑定、顺序与重复项。Rust 全量求值器独立分页。pair 对每个有序结果逐行比对。若只采集成员，可传 `--members-only`，这份输出不能通过枚举验收。

- 170 个核心样本保留 Lean 的原始活动域，使用独立的 LadybugDB 数据库，按发布分别存放 OracleDomain 与 Fact、Keyed。R77 的矛盾任务输入预期返回 INVALID_BASE。
- 四个生产样本验证完整包的身份和来源。有效包走 Native 发布事务，两个错误包分别保留 BAD_PACKAGE、BAD_SOURCE。查询子进程只接收操作、发布、标识和参数。样本验证器只信任与完整行清单逐字节相同的 fixture/1 报告。
- `inputs` 保存规范批次，`reports` 保存持久后端读数，`audit` 保存实际扫描路径和重开后重建的包摘要。`pair.json` 按关系记录包、查询批次和各端输出摘要。持久后端中的 BoundQuery 和 Rust 全量端共用解释器，两端一致仅表明本批次持久化和查询结果一致。

独立 Lean 收集器须对同一批次中的 170 个核心文件提供 exchange 报告，每个报告包含成员和完整枚举，后端标识为 lean 或 lean-core。已有报告目录时可运行以下命令。

```sh
python3 -B tools/oracle/golden.py three "$out/native" "$out/rust" "$lean_reports"
```

三方检查为核心样本生成 `three.json`，生产包仍由两个支持完整协议的后端对照。托管验收另需保留实际提交对应的运行链接、回归日志及失败样本。
