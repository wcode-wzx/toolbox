# Toolbox 插件索引 v1

Toolbox 主程序、官方插件代码和商店索引都在 [wcode-wzx/toolbox](https://github.com/wcode-wzx/toolbox)。主程序发布标签使用 `v<版本>`。六个原生插件随主程序提供基线，独立发布和更新。为兼容旧客户端，商店继续标记为 `builtin`，实际运行版本及可安装版本取自本机记录和[签名通道](../updates/README.md)。社区作者继续在自己的 GitHub 仓库维护源码和发布包，只向此处提交清单。

## 维护索引

1. 在 `official/<id>.json` 或 `community/<owner>.<slug>.json` 修改一份清单，参考 [垃圾清理](official/cache.json)。文件名必须和 ID 对应。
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
| `runtime`、`platforms` | 内置为 `builtin`，独立文本工具为 `web`，外部 `native` 仅展示。平台支持 `macos`、`windows`、`linux`。 |
| `capabilities`、`background`、`widgets` | 权限 ID 数组、是否支持后台运行、小组件的 ID 与名称数组。 |
| `release` | 仅外部包需要。标签 `tag` 固定为 `<id>-v<version>`，`assets` 中每个目标系统和架构只对应一个包。 |

外部包的每个资源包含 `platform`、`arch`（`aarch64` 或 `x86_64`）、`name`（ZIP 文件名）、`size`（字节）和 `sha256`（64 位十六进制）。发布包先上传到清单仓库的 GitHub Releases，再将元数据提交到索引。宿主根据仓库和标签构造发布页地址。安装时仅下载当前平台和架构的一个资源。公开发布包通过 HTTPS 下载，私有包可在确认框勾选 GitHub CLI。

## 权限边界

[权限表](../crates/plugin-api/src/permissions.rs) 定义能力说明和命令所需能力。宿主检查本机插件的启用状态、运行状态和编译时声明，再交给插件自己的处理器。商店会标记新版新增的权限，读取索引不会授权、安装或启动插件。所有内置工具仍共享同一 WebView，开发者须在命令内部检查参数和资源范围。

## 独立 Web 工具

商店详情中可安装符合条件的 Web 工具。安装后首页、侧栏和插件管理会出现新工具。停用后会关闭工作区并阻止执行。卸载会删除本地安装记录及当前、上一版本的包。应用不会自动发布、安装或更新任何插件。

- 第一版仅支持单次输入和输出 UTF-8 文本的工具。`runtime` 为 `web`，`capabilities` 和 `widgets` 均为空数组，`background` 为 `false`。宿主渲染输入框和结果，插件不能提供脚本、HTML 或原生程序。
- ZIP 大小上限 4 MiB。根目录仅放 `plugin.json`（不超过 4 KiB）及 `main.wasm`（解压后不超过 2 MiB）。不支持链接或嵌套目录。示例身份文件为 `{"id":"sample.text","version":"1.0.0","apiVersion":1}`，三项均须与索引一致。
- 使用无导入的 WebAssembly 模块，导出 `memory`、`alloc(len: i32) -> i32` 和 `transform(ptr: i32, len: i32) -> i64`。宿主调用 `alloc`，在返回地址写入输入，随后调用 `transform`。返回值低 32 位是结果地址，高 32 位是字节长度。可参考[英文大写转换示例](../crates/plugin-store/fixtures/uppercase.wat)。
- 每次运行都创建独立的 [Wasmi 实例](../crates/plugin-store/src/sandbox.rs)，不提供 WASI、网络、文件、宿主命令或持久内存。输入输出各限 256 KiB，线性内存限 16 MiB，执行预算为 1000 万个 Wasmi fuel 单位。
- 下载前宿主重新核对当前索引中的 ID、版本和目标包摘要。先在内存中校验大小、SHA-256、包内身份、资源限制与导出接口，再保存 ZIP 并原子替换安装记录。运行和回滚都会重新校验本地包。SHA-256 的可信度依赖索引，当前没有独立的开发者签名验证。
- 更新只接受同一来源的更高版本，保留启停状态和上一版。回滚验证成功后移除被替换的版本，可再次手动更新。远端条目下架后仍可管理本机版本。应用数据目录下的 `web-plugins/installed.json` 记录当前版本和回滚版本，ZIP 按摘要命名。

## 验证

`cargo test --release --locked -p plugin-store` 会在临时目录生成两个版本的示例包，测试安装、读回、停用、更新、回滚、卸载以及错误输入。macOS 的[原生测试](../apps/desktop/examples/smoke.rs)也使用隔离目录执行这两个包。示例仅用于测试，无需创建 GitHub Release。

## 可选原生插件索引

从 Toolbox 1.1.0 开始，插件商店另行读取同仓库 `registry/optional/stable.json`。签名清单独立于旧版商店索引与主程序更新清单，使用现有更新公钥和资产验签流程。首版仅接受剪贴板，详情中的权限来自宿主本地策略。普通索引中的外部 native 条目仍不能授权执行。断网时保留已验证记录，也可在商店导入离线签名清单和同目录的 ZIP。确认安装前不会执行包内文件。

参见 [独立打包与验证](../plugins/clipboard/DEVELOPMENT.md)。
