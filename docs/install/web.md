# 部署 triAI 网页版

网页版通过同一站点的 `/mcp` 读取已经发布的知识库，可查看工作区、搜索并追踪引用和调用。建库、导入、同步以及本机 Agent 仍在客户端运行。网页左下角「下载客户端」打开[客户端发布页](https://github.com/ousc/TriAI/releases)。

## 前端

使用发行包中的 `index.html` 和 `assets/`，或在仓库根目录用 Node.js 24、pnpm 8.15.9 构建。

```bash
pnpm install --frozen-lockfile
pnpm build:web
```

将 `apps/desktop/dist-web/` 下的 `index.html` 和 `assets/` 部署到独立站点根目录，例如 `/srv/triai/web/`。工作区 ID 如需预填，可在构建前设置 `VITE_TRIAI_WORKSPACE`。它会公开嵌入前端，不能放入密钥。不要公开整个源码目录、开发端口 5178 或存储目录。

## 仅浏览本机知识包

如果站点不提供 MCP 服务，用 `VITE_TRIAI_OFFLINE=1 pnpm build:web` 构建。将同样的静态文件部署到 HTTPS 站点，省略下方的网关和 `location = /mcp` 配置。网页只显示本机知识包入口和客户端下载，不接收访问令牌。导入的知识包保留在当前浏览器的站点存储中，清除站点数据会移除副本。

## 只读服务

按[安装说明](README.md)启动已授权工作区的守护进程。以下示例使用 Python 3.10+ 和同一用户下的 CLI。将 `knowledge.example.org` 替换为实际域名。通过服务环境或密钥管理器设置 `TRIAI_HTTP_TOKEN`，使用至少 32 字节随机数的十六进制表示。网关只监听回环地址。更换令牌后重启网关使旧会话失效。

```bash
python3 tools/triai_http.py --triai "$TRIAI_EXE" \
  --workspace "$TRIAI_WORKSPACE" --store "$TRIAI_STORE" \
  --public-host knowledge.example.org --web-origin https://knowledge.example.org
```

桌面工作区可用 `--desktop` 替换 `--store "$TRIAI_STORE"`，并使用完整的 `local-` 工作区 ID。详见 [HTTP 网关](../../tools/triai_http.md)。

## HTTPS

为独立域名配置 TLS 证书，在 Nginx 的 `http` 块加载 `mime.types`（含 `application/wasm`），并在该域名的 `server` 块内引入 [web.nginx.conf](web.nginx.conf)。按实际目录调整 `root`。仅向受信访问者开放站点，禁止记录授权头、会话头和请求内容。非标准 HTTPS 端口需要同时写入 `--public-host` 和 `--web-origin`。检查 `nginx -t` 通过后再重新加载。

访问首页并输入工作区 ID 和访问令牌。连接成功后在「概览」核对发布标识，使用「查找」查询。页面刷新或断开后重新输入令牌。若返回 403，检查站点域名、端口、工作区及授权。若提示令牌错误，检查网关环境和代理转发的 Authorization。切勿把访问令牌放入 URL 或前端环境变量。
