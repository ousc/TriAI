# Linux 终端仓库管理

在 Linux x86_64 上，仓库模式把一个终端接到一个工作区的同步服务。服务从获准的本地 Git 提交读取文件，用仓颉和 ArkTS 语法包分析指定路径。每个跟踪目标保存独立的发布历史。

## 安装条件

- 按[终端安装与授权](terminal.md)准备同一构建的 `triai`、`triai-daemon` 和 `triai-reader`。守护进程需要 `native,repository-sync`，系统 Git 位于 `/usr/bin/git`。
- 使用已核验的 Linux 语法包原始目录，包含 `manifest.json`、二进制、Cargo.lock 和两份许可证。从独立构建记录取得清单与 CLI 的 SHA-256。只有桌面资源目录时，还需取得原始语法包。
- 先按[本机服务](README.md)准备可读的工作区与 `policy.json`。停止占用该库的进程。导出 `TRIAI_BIN`、`TRIAI_STORE` 与 `TRIAI_WORKSPACE`。库目录权限为 0700，配置文件权限为 0600，均由当前账户持有。程序、语法包、源码与库使用独立目录。
- 通过带终端的 SSH 会话启动。要在断开 SSH 后留住服务，可先进入持续运行的 tmux 会话。

## 绑定仓库

以下配置使用一个本地仓库和一个分支。准备一个干净的配置目录时，保留已有的发布和读取策略。若已为基础模式创建 `tui.json`，先移至受保护的备份目录。下列命令需要 Python 3.11，遇到已有配置就停止。

```bash
read -r -p '源码仓库绝对路径 ' SOURCE
read -r -p '分支名 ' BRANCH
read -r -p '分支中的 .cj 或 .ets 相对路径 ' UNIT
read -r -p '语法包绝对路径 ' GRAMMAR
read -r -p '获准的语法包清单 SHA-256 ' GRAMMAR_SHA
read -r -p '获准的 CLI SHA-256 ' CLI_SHA
export SOURCE BRANCH UNIT GRAMMAR GRAMMAR_SHA CLI_SHA
python3 - <<'PY'
import hashlib, json, os, pathlib
env = os.environ
root = pathlib.Path(env["TRIAI_STORE"]).resolve(strict=True)
ws, repo, branch = env["TRIAI_WORKSPACE"], "app", env["BRANCH"]
grammar = pathlib.Path(env["GRAMMAR"]).resolve(strict=True)
source = pathlib.Path(env["SOURCE"]).resolve(strict=True)
for path, expected in [(grammar / "manifest.json", env["GRAMMAR_SHA"]),
                       (pathlib.Path(env["TRIAI_BIN"]) / "triai", env["CLI_SHA"])]:
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise SystemExit("摘要不符")
install = dict(schema="triai-tui-install/1", workspace=ws, repository=repo,
               grammar=str(grammar), grammar_sha256=env["GRAMMAR_SHA"],
               sources=[dict(repository=repo, path=str(source))],
               files=[dict(slot=None, path=env["UNIT"])],
               targets=[dict(tracking="main", selection=dict(branch=branch))])
encode = lambda value: (json.dumps(value, ensure_ascii=False) + "\n").encode()
manifest = encode(install)
inputs = dict(workspace=ws, root=dict(repository=repo, selection=dict(Branch=branch)),
              dependencies={}, configuration=list(b"syntax"), producer="git-syntax/1",
              coverage=list(hashlib.sha256(manifest).digest()))
registry = dict(schema="triai-repository-sync/1", workspace=ws, repository=repo,
                allow_sync=True, interval_seconds=3600,
                recipes=[dict(profile="syntax", dependencies="base", inputs=inputs)])
grant = dict(workspace=ws, repository=repo, uid=os.getuid(), cli_sha256=env["CLI_SHA"])
files = {"tui-install.json": manifest, "registry.json": encode(registry), "tui.json": encode(grant)}
if any((root / name).exists() for name in files):
    raise SystemExit("已有安装配置")
os.umask(0o077)
for name, data in files.items():
    with (root / name).open("xb") as out:
        out.write(data)
PY
```

跟踪名固定为 `main`，实际分支取自输入的 `BRANCH`。两者可以不同。注册表使用核心模型的 `Branch`、`Commit`，安装清单使用管理协议的 `branch`、`commit`。固定提交填写完整的小写对象 ID。

## 同一工作区管理多个仓库

单仓继续沿用上面的配置。管理多个仓库时，先停止服务，在工作区库目录创建 `tui-repositories`，为每个获准仓库建立一个子目录。所有目录须为当前账户所有、权限 0700，文件使用 0600。目录和文件均不能是符号链接。每个仓库单独设置以下三份文件。

```text
$TRIAI_STORE/
  policy.json
  tui-repositories.json
  tui-repositories/
    app/
      tui.json
      registry.json
      tui-install.json
    lib/
      tui.json
      registry.json
      tui-install.json
```

可复用上面的配置脚本。每次为一个仓库重新输入路径、分支与分析文件，将 `repo` 改成对应仓库名，把脚本中的输出目录 `root` 设为 `root / "tui-repositories" / repo`。启动服务时 `TRIAI_STORE` 始终指向工作区库目录。沿用已有单仓配置时，先备份并将原三份配置移入对应子目录，保留根目录的查询策略、跟踪记录和历史发布。多仓模式拒绝根目录同时存在 `tui.json`。

最后写入根目录的 `tui-repositories.json`。把下方的 `workspace` 值替换成实际的 `TRIAI_WORKSPACE`。

```json
{
  "schema": "triai-tui-repositories/1",
  "workspace": "project",
  "repositories": ["app", "lib"]
}
```

清单按顺序列出 1 至 16 个不同的仓库名。每个名字最多 128 个 UTF-8 字节，可用字母、数字、点、下划线和连字符，不能是 `.` 或 `..`。子目录名、安装清单、同步注册表和终端授权中的仓库必须相符。宿主会在启动时逐一检查同一工作区、当前账户、CLI 摘要和各仓库的同步授权。任何一份不符都会阻止整组启动。

每仓独立设置 `targets`、`recipes` 和同步周期。同一仓库跟踪两个分支时，在该仓的 `targets` 中分别配置对应的跟踪名和分支，并在终端内分别添加。若一个仓库依赖另一个仓库，仍须在该仓的安装清单和配方中显式授权依赖来源及版本。列在同一个工作区内不会自动授予相互访问权限。

## 启动与同步

```bash
"$TRIAI_BIN/triai-daemon" --tui-repository "$TRIAI_BIN/triai"
```

1. 进入工作区，按 `b` 打开仓库，按 `a` 新增跟踪。填写 `main`、已授权的分支和 `syntax / base` 配置，核对预览后确认。清单只批准可选目标，首次启动时不会替你添加跟踪。
2. 按 `s` 立即同步，按 `m` 查看任务。仓库页分别显示分支提交和上次发布。按 `t` 设置周期，按 `p` 暂停或恢复。服务只读取本地提交，不拉取远端更新。
3. 按 `q` 回到宿主，后台继续同步。输入 `open` 重新进入，输入 `stop` 关闭服务。关闭宿主的标准输入也会结束服务。

多仓模式首次打开清单中的第一个仓库。按 `q` 返回宿主后，输入 `open lib` 切到 `lib`，输入 `open app` 切回。命令仅接受清单中的完整仓库名。切换时旧终端进程和管理连接已关闭，宿主重新核验选中仓库的授权，用新连接启动 CLI。其他仓库继续执行各自的同步计划。

修改仓库清单前先停止服务。清单被移除、替换，或授权目录缺失时，宿主拒绝回退到单仓授权。某仓库的 `tui.json` 撤销后，该仓管理会话失效，后台同步仍由自己的 `registry.json` 和 `tui-install.json` 控制。多仓清单本身不授予桌面权限。桌面入口还需每仓显式核准 desktop_sha256。

## 权限与版本

| 文件 | 控制范围 |
|---|---|
| `tui.json` | 当前账户、获准 CLI、工作区和仓库。撤销后管理会话失效，后台任务仍受独立同步授权约束 |
| `registry.json` | `allow_sync` 与配置、依赖的精确组合。撤销同步授权后需要重新启动服务 |
| `tui-install.json` | 本地 Git 来源、语法包、文件清单和 1 至 16 个允许的跟踪名与分支或提交组合 |
| `policy.json` | 查询端允许读取的发布。新构建存入独立的 `publication-*` 目录，查询端继续读取原有获批版本 |

增加依赖时，在 `sources` 中登记依赖仓库。每个配方的 `inputs.dependencies` 用槽名映射到仓库和版本。依赖中的文件使用同一个槽名填写 `files[].slot`，主仓库文件填 `null`。所有配方都要能解析清单中的槽。授权范围应覆盖全部待分析路径及其归档，语法事实只覆盖指定的仓颉和 ArkTS 文件。

安装清单按原始字节计算摘要，`coverage` 保存 32 个十进制字节。更改清单前，先在原服务里取消受影响的跟踪并保留历史，停止服务后重新核准清单和配方。切换到不同语法包或文件范围时使用独立库，保留原库及其语法包供历史回放。
