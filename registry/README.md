# Toolbox 插件索引 v1

Toolbox 主程序、官方插件代码和商店索引都在 [wcode-wzx/toolbox](https://github.com/wcode-wzx/toolbox)。主程序发布标签使用 `v<版本>`。现有五个内置插件随主程序交付，各自保留版本号。社区作者继续在自己的 GitHub 仓库维护源码和发布包，只向此处提交清单。

## 维护索引

1. 在 `official/<id>.json` 或 `community/<owner>.<slug>.json` 修改一份清单，参考 [缓存清理](official/cache.json)。文件名必须和 ID 对应。
2. 从项目根目录运行以下命令，生成按 ID 排序的 [registry.json](registry.json)，并验证聚合结果。把清单和索引一起提交。

```sh
. ./env.sh
cargo run --locked -p plugin-store --example registry
cargo run --locked -p plugin-store --example registry -- --check
cargo test --locked -p plugin-store
cargo test --locked -p toolbox-desktop --lib store_matches_compiled_manifests_and_permissions
```

3. 合入 `main` 后，商店才可读到新版。首次打开商店使用上次校验成功的本地缓存或应用内置索引。首页、插件启动和切换菜单都不会自动请求 GitHub。

**检查更新** 通过系统 curl 读取 `raw.githubusercontent.com/wcode-wzx/toolbox/main/registry/registry.json`。**CLI 检查** 使用已登录的 GitHub CLI 读取同一文件，适用于私有仓库。Toolbox 不保存访问令牌。失败时保留原缓存并显示实际来源和上次成功检查时间。

## 清单协议

索引顶层为 `schemaVersion` 和 `plugins` 数组。索引上限 1 MiB，包含 1 至 512 个不重复的 ID。解析器和生成器共用 [Rust 协议定义](../crates/plugin-store/src/lib.rs)。未知字段、未知权限、缺少当前内置插件或校验失败的条目会使整个远端索引失效。

| 字段 | 约定 |
| --- | --- |
| `schemaVersion`、`apiVersion`、`minHostVersion` | 清单结构版本、插件接口版本和宿主最低版本。当前支持结构版本 1 和 API 1。其他 API 版本标记为不兼容。 |
| `id`、`official`、`repository` | 官方 ID 以小写字母开头，可含小写字母、数字、短横线，保留 `host`。官方来源固定为本仓库。社区 ID 为 `owner.slug`，前缀与仓库所有者一致。 |
| `name`、`category`、`description` | 展示名称、分类和简介，仅按纯文本显示。 |
| `version` | 插件版本和最低宿主版本均使用稳定版 SemVer，例如 `0.10.0` 高于 `0.9.9`。不接收预发布或构建后缀。 |
| `runtime`、`platforms` | 内置为 `builtin`，预留外部包为 `web` 或 `native`。平台支持 `macos`、`windows`、`linux`。 |
| `capabilities`、`background`、`widgets` | 权限 ID 数组、是否支持后台运行、小组件的 ID 与名称数组。 |
| `release` | 仅外部包需要。标签 `tag` 固定为 `<id>-v<version>`，`assets` 中每个目标系统和架构只对应一个包。 |

外部包的每个资源包含 `platform`、`arch`（`aarch64` 或 `x86_64`）、`name`（ZIP 文件名）、`size`（字节）和 `sha256`（64 位十六进制）。发布包先上传到清单仓库的 GitHub Releases，再将元数据提交到索引。宿主根据仓库和标签构造发布页地址。商店只展示这些元数据，尚未下载、校验包内容或执行外部代码。

## 权限边界

[权限表](../crates/plugin-api/src/permissions.rs) 定义能力说明和命令所需能力。宿主检查本机插件的启用状态、运行状态和编译时声明，再交给插件自己的处理器。商店会标记新版新增的权限，读取索引不会授权、安装或启动插件。所有内置工具仍共享同一 WebView，开发者须在命令内部检查参数和资源范围。
