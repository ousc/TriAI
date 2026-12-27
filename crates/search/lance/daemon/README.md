# Linux 本地向量检索

此构建与常规后台共享 Linux 入口。LanceDB 和 Arrow 使用独立锁文件。构建需要已配置的原生存储依赖、Protobuf 编译器和 Rust 工具链。读取器单独构建，保持进程隔离。

```sh
cargo +stable rustc --locked --offline --manifest-path crates/search/lance/daemon/Cargo.toml --bin triai-daemon -- -C "linker=$PWD/tools/ci/linux_link.py"
cargo build --locked --offline -p triai-daemon --bin triai-reader
```

把两个程序放在同一个受信目录。桌面安装时须按实际文件重新绑定摘要。

## 模型与授权

在私有知识库的 `search-models/<sha256>/` 放置已独立核准的 `installation.json` 和它列出的许可、权重、分词器、运行库与启动器。目录名是清单原始字节的 SHA-256 小写十六进制。目录权限 0700，清单权限 0600，启动器保留执行权限。全部文件由服务用户持有，禁止链接与其他用户写入。

在 `policy.json` 的目标 `text_search` 条目中增加 `vector_manifest`，值为同一核准摘要。修改策略后重启后台。索引只覆盖该条目允许的发布、构建和片段。清单或授权片段变化时重新生成索引。首次启动会逐段调用离线模型。

未配置模型时可继续使用精确和词法检索。向量索引不可用时，语义请求返回 `INDEX_NOT_READY`，混合检索标记覆盖不完整。
