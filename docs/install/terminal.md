# Linux 终端安装与授权

## 普通用户安装

使用 Linux x86_64，程序和持久库分目录存放。通过 SSH 登录时分配终端，使用 `ssh -t`。程序无需 DISPLAY 或 Wayland。若出现 `TTY_REQUIRED`，检查标准输入和标准错误是否连接终端。

从同一次受保护构建取得 `unsigned-linux-headless.tar.gz` 和独立的归档 SHA-256。核对提交、架构与构建身份后，在归档所在目录运行下列命令。每次安装使用新目录。

```bash
set -eu
umask 077
read -r -p '构建记录里的 SHA-256 ' expected
[[ "$expected" =~ ^[0-9a-f]{64}$ ]]
printf '%s  unsigned-linux-headless.tar.gz\n' "$expected" | sha256sum -c -
mkdir -p "$HOME/.local/opt/triai"
TRIAI_BIN=$(mktemp -d "$HOME/.local/opt/triai/build.XXXXXXXX")
tar --no-same-owner -xzf unsigned-linux-headless.tar.gz -C "$TRIAI_BIN"
chmod 755 "$TRIAI_BIN"/{triai,triai-daemon,triai-reader}
"$TRIAI_BIN/triai" version
"$TRIAI_BIN/triai" self-check
printf '%s\n' "$TRIAI_BIN"
```

保留 `headless.json` 与 `LICENSE`。重新登录后，将 TRIAI_BIN 设为上面记录的绝对路径。按[本机服务](README.md)准备已有政策和已发布数据的工作区，使用同一账户，库目录权限 0700。将 TRIAI_STORE 设为持久库绝对路径，TRIAI_WORKSPACE 设为策略中的工作区名称。

## 登录与授权

已有读取服务时，只读登录使用以下命令。按方向键选择工作区，Enter 连接，问号查看帮助，q 退出。

```bash
"$TRIAI_BIN/triai" tui --workspace "${TRIAI_WORKSPACE:?}"
```

首次为工作区所有者开通独立终端会话时，先正常停止占用该库的服务。使用 Python 3.11+，先将受信构建记录中的 CLI 摘要导出为 TRIAI_APPROVED_CLI_SHA256。以下命令以独占方式创建授权文件，遇到原有授权会停止。

```bash
python3 - "${TRIAI_STORE:?}" "${TRIAI_WORKSPACE:?}" "$TRIAI_BIN/triai" <<'PY'
import hashlib, json, os, pathlib, sys
root, workspace, cli = sys.argv[1:]
with open(cli, "rb") as src:
    digest = hashlib.file_digest(src, "sha256").hexdigest()
if input_digest := os.environ.get("TRIAI_APPROVED_CLI_SHA256"):
    if input_digest != digest:
        raise SystemExit("CLI digest mismatch")
else:
    raise SystemExit("Set TRIAI_APPROVED_CLI_SHA256 from the trusted build record")
os.umask(0o077)
with (pathlib.Path(root) / "tui.json").open("x") as out:
    json.dump(dict(workspace=workspace, uid=os.getuid(), cli_sha256=digest), out)
PY
"$TRIAI_BIN/triai-daemon" --tui "$TRIAI_BIN/triai"
```

上述会话核验身份与发布读取权限，退出后随附的读取服务关闭。仓库写操作另需宿主绑定真实仓库和获准的分析资源。不要把终端权限文件提供给 Agent。

## 升级、回退和卸载

升级前记录原程序目录并备份持久库及策略。正常退出终端、停止对应服务。将新包安装到另一目录，检查版本和数据格式兼容性，移走旧的 tui.json 并按新摘要重新授权。回退时将 TRIAI_BIN 改回旧目录，使用兼容的库或升级前备份，重新核对该版本授权。

卸载时停止服务，撤销 tui.json，逐个移除已确认的程序版本目录。保留 TRIAI_STORE、归档、策略与备份。再次安装后用原账户选择同一工作区。

分支、同步与构建任务使用[仓库管理会话](tui-repository.md)。
