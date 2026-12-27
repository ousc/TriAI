# 跨后端差分

可执行样本见 test_exchange.py 的 sample()。仅依赖 Python 3.9+ 标准库。仓库根目录运行 `python3 -B -m unittest discover -s tools/oracle`。

批次由 exchange.batch 构造。scope 为 core 时 package 携带 release、ids、rows，Lean 仅读取后两项。production 使用 spec/protocol.md 的完整包。这里校验交换结构，实际合法性由各执行端独立判定。rules 标记规则版本，commit 为完整提交，seed 为自然数。package_sha256 是包的摘要。摘要均使用 UTF-8 JSON，键排序、无额外空白、不转义非 ASCII 字符，数组顺序不变，按 SHA-256 计算小写十六进制。数字只接受无符号十进制整数字面量，禁止转为浮点。

cases 数组每项含唯一字符串 id、请求 release、op 和 input。ask 直接携带查询数组，select 携带 [关系名,参数数组]，保留非法查询以测试错误顺序。报告携带整批 batch_sha256、backend、version 和 answers 数组。每项原样返回 id、请求 release。kind 为 member 时 value 为布尔值，rows 为完整原序行数组，error 为协议错误码。核心无效初态记 INVALID_BASE。漏项由比较器判定失败，不用 null、false 或空集代替。每个后端单独固定执行版本。

## 执行与复核

small_domain.generate 按规则目录与显式 ids 穷举。元数 k、域大小 n 时分别产生 n 的 k 次方条 ask 和 (n+1) 的 k 次方条 select。种子决定关系遍历顺序，默认上限 100000 条，超限直接报错。check_coverage 用独立指定的关系列表重建批次并核对摘要。

运行 `python3 -B tools/oracle/compare.py batch.json reference.json actual.json`。成功返回零差异，失败返回首个不同用例和两份答案，位置从 0 开始。顺序错误记录首个逆序对的第二行。报告只对比给定两端，三方验收还需分别核对执行端身份、版本与覆盖清单。

reduce_failure.reduce(batch, legal, run, directory) 要求独立提供合法性函数 legal 和双端执行函数 run。前者验证包与保留查询的合法性，后者按固定顺序返回两份完整报告。每次删除后重新验证并实际执行。拒绝非法初态，按用例、请求发布、差异类型和执行端版本保留反例，结果为单步删除无法继续缩小的样本。新目录中 original.json 和 reduced.json 保存原始和缩减后的输入、执行身份、输出与差异。离线使用相同函数调用 replay(directory, legal, run)，逐份核对结果。测试中的函数只适用于固定小域样本，生产包需接入完整校验器。

在 tools/oracle 目录可运行以下离线回放。目标目录须尚不存在。

```sh
python3 -B -c 'from test_reduce_failure import fixture,legal,run,reduce; reduce(fixture(),legal,run,"failure")'
python3 -B -c 'from test_reduce_failure import legal,run,replay; print(replay("failure",legal,run))'
```
