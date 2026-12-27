# 24　交付 Tauri 工作区与阅读界面

[执行清单](index.html#s24) · [本组依赖图](implementation-order.md#g24) · [验证记录](verification-log.md)

## 目标

交付 Tauri 工作区与阅读界面。

## 当前依据

已有 Tauri 窗口与部分服务测试。正式界面仍需接入 [Kokonut UI](24.49.md)、[README 品牌动效与插画](24.55.md)，并[精简文字，保留图标](24.58.md)。

## 实施步骤

- 创建 pnpm 工作区和 Tauri 2 外壳。
- 实现添加仓库、选分支与绑定依赖。
- 提供调用层级、版本差异矩阵、事件时间轴和蜜原文定位。

## 验收

- [十二页真实窗口测试](24.54.md) 单独跟踪。
- 从空目录到首个可查版本全程可操作。
- 键盘导航和错误重试可用。Tauri 窗口关闭后后台服务仍可读取，附真实桌面记录。跨客户端 MCP 测试在 25 完成。
- 验证入口　`pnpm --filter @triai/desktop test`

## 基线验证记录

React 样本界面通过类型检查、4 项交互测试和生产构建。尚未连接 Tauri 宿主和持久化服务。 复核命令　`pnpm test`。 见[验证日志](verification-log.md)。
