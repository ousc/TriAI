# 23　交付 CLI、TUI、MCP 与 Skill

[执行清单](index.html#s23) · [本组依赖图](implementation-order.md#g23) · [验证记录](verification-log.md)

## 目标

交付 CLI、MCP 与 Skill，并支持管理员通过 SSH 使用 Linux 终端管理知识库。

## 当前依据

Agent 需要统一入口及稳定版本。

## 实施步骤

- [Linux TUI](23.13.md) 共用本机服务，覆盖[仓库和分支](23.14.md)、[构建和发布](23.15.md)、[无桌面安装](23.16.md)及[SSH 测试](23.17.md)。

- 通过 rmcp stdio 暴露上下文、搜索、引用、调用、追踪、影响、查询与蜜，CLI 共用协议。
- 编写可安装 Skill 和三种客户端配置。

## 验收

- 协议客户端分页、取消和重连通过。
- Codex、Claude Code、Cursor 逐个记录连接结果，stdout 无日志。
- 无授权不能取原文。
- 本地复核　`node integrations/check.cjs`

## 基线验证记录

8 个工具、16 个 Schema、12 组正例、23 组反例及三种配置模板校验通过。CLI 有离线文件入口。尚未注册或实测 MCP。 见[验证日志](verification-log.md)。
