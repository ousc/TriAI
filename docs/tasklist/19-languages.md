# 19　接入仓颉与 ArkTS

[执行清单](index.html#s19) · [本组依赖图](implementation-order.md#g19) · [验证记录](verification-log.md)

## 目标

接入仓颉与 ArkTS。

## 当前依据

语法包和 Rust 调用边界已有方向，未验证 ABI。

## 实施步骤

- 分别锁定语法源、许可证和 ABI，接入增量解析、字节区间与编译器语义输出。
- 两种语言各存一套固定样本。

## 验收

- 两套样本均能定位声明、调用和修改后的引用。
- 语法错误、未知宏、缺类型时不能签发完整证书。
- 用户无需安装 C 编译器。
- 本地复核　`python3 -B fixtures/languages/check.py`

## 基线验证记录

已核对语法源和 ABI 声明，4 份源码、16 处字节范围和 2 次重命名复核通过。仓颉语法的许可材料仍需确认，尚未验证真实加载。 见[验证日志](verification-log.md)。
