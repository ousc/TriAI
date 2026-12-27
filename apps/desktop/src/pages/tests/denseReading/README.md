# 密集阅读回归

在仓库根目录运行。测试使用独立输入和专用入口，不进入桌面应用构建。

```sh
pnpm --filter @triai/desktop test src/pages/tests/denseReading
node apps/desktop/src/pages/tests/denseReading/browser.cjs /tmp/triai-dense.json
```

第一条在 jsdom 核对选择、重复页边界、滚出与返回、版本切换和挂载上限。第二条需要预装 Playwright 与 Chromium，使用 CHROMIUM_PATH 时选择指定的可执行文件。脚本临时启动仅限本机访问的 Vite 开发服务器。运行结束后关闭浏览器和服务器，输出 Chromium 版本与测量记录。完整运行的 complete 才会为 true。

- 事件分布在 64 条进程与线程泳道，包含同刻、零时长和超出 JavaScript 安全整数的纳秒时间。读到末项后选中、滚出视口、再返回，核对选中事件。
- 差异矩阵包含 8,192 行带长限定名的成员。过滤后保留 4,096 行，交换比较方向后核对同一行的版本来源。
- 调用列表每页 64 条，后续各页重复上一页末项。六页去重为 384 项，展开末项下的十层调用。每个独立列表的内容窗口至多挂载 32 行，嵌套分支单独计数。

浏览器首屏从创建 React 根节点前的标记开始，交互从执行动作前开始，终点为断言目标出现后的两次动画帧。ms 包含开发构建、驱动调度和等待时间。比较结果时应保持系统、浏览器、构建方式和窗口尺寸一致。jsdom 的日志用于回归诊断，浏览器的 JSON 用于比较渲染实测。
