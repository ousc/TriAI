# 25　产出四个平台安装包

[执行清单](index.html#s25) · [本组依赖图](implementation-order.md#g25) · [验证记录](verification-log.md)

## 目标

产出四个平台安装包。

## 当前依据

仓库无多平台打包流程。

## 实施步骤

- 按 CI 矩阵配置 Tauri、同架构后台服务与 CLI、语法和资源。
- 归档各目标校验和、许可与版本清单。

## 验收

- 四个目标都能在干净机器安装和启动，版本标识一致。
- 无 Rust、Node 或 C 编译器也能打开工作区和连接 MCP。
- 附四平台干净主机或虚拟机的安装日志，证明关闭桌面窗口后 MCP 仍可读取同一版本。仅检查制品清单不算通过。
- 本地复核　`python3 -B tools/release/test_verify_artifacts.py`

## 基线验证记录

离线制品检查 8 项通过。未生成安装包。 见[验证日志](verification-log.md)。
