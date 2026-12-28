# Toolbox Web 插件 SDK v1

面向纯文本工具。开发者实现 AssemblyScript 函数，宿主提供输入框、执行、复制、错误反馈和沙箱。每次执行使用一个新实例。当前不支持网络、文件、后台任务、任意前端脚本和原生二进制。

## 从示例开始

需要 Node.js 22 或更新版本、npm、Rust、Cargo 和 Bash。发布额外使用 GitHub CLI 与 jq。从仓库根目录运行以下命令。

```sh
scripts/release-plugin.sh dedup 1.0.0 --check
```

只在本机编译、打包时也可运行以下命令。已发布的版本可重复检查，内容改变时必须提升版本。

```sh
npm --prefix sdk ci --ignore-scripts
npm --prefix sdk test
npm --prefix sdk run pack:plugin -- dedup
cargo run --locked --release -p plugin-store --example verify_package -- target/plugin-dist/dedup-v1.0.0/dedup.json
```

1. 复制 [文本去重](../plugins/dedup/) 至 `plugins/<id>/`。官方 ID 以小写字母开头，可使用小写字母、数字和短横线。保留 `host` 和 `registry`。
2. 修改 `plugin.json`，版本采用稳定版 SemVer。在 `transform.ts` 中实现 `export function process(input: string): string`，只使用 AssemblyScript 标准库。SDK 自动完成 UTF-8 和 Wasm 内存接口转换。
3. 在 `cases.json` 中提供至少一组 `[输入, 预期输出]`，更新 README、开发说明和版本记录。测试会在 Node 和宿主实际使用的 Wasmi 解释器中执行。
4. 运行 `scripts/release-plugin.sh <id> <版本> --check`。候选索引、清单和 ZIP 均位于 `target/plugin-dist/<id>-v<版本>/`。同一个可移植模块按平台和架构命名，兼容 v1 客户端。包内只含 `plugin.json` 和 `main.wasm`。

## 发布官方插件

将源码合入 main 后，使用 GitHub Actions 中的 **Publish Toolbox plugin**，填写插件 ID 和版本。勾选 `check_only` 可进行构建演练，不会写入仓库或创建发布。工作流仅在官方仓库 main 上手动触发，发布过程自动执行。也可通过 GitHub CLI 触发。

```sh
gh workflow run publish-plugin.yml --ref main -f plugin=dedup -f version=1.0.1
```

这里的版本仅作示例，必须和已合入的清单一致。流水线在发布前检查 main、版本、包内容和用例，把插件包发到同一仓库的 GitHub Releases，逐个下载比对，再写入官方清单和总索引。遇到已存在的 Release 只接受内容完全一致的重试。不会强推、覆盖发布包或替换内置插件。若远端分支已前进，请在最新 main 重新执行。

仓库维护者也可以在干净的 main 检出中使用 `scripts/release-plugin.sh <id> <版本> --publish` 执行同一流程。此命令会发布、提交并推送索引。社区插件请参照[索引协议](../registry/README.md)使用独立命名空间。

## 验证线上分发

在 main 同步至最新索引后运行下列命令。该测试会在临时目录中下载、安装、重新加载、执行并卸载文本去重。私有仓库将 `public` 改成 `private` 以使用已登录的 GitHub CLI。

```sh
. ./env.sh
TOOLBOX_TEST_SOURCE=public cargo test --locked --release -p toolbox-desktop --lib live_distribution -- --ignored --nocapture
```

macOS 还可用以下命令在临时 HOME 和隐私 WebView 中验证真实公开商店。测试依次点击检查更新、安装、运行和卸载，退出后自动清理。

```sh
TOOLBOX_TEST_SOURCE=public cargo run --release --locked -p toolbox-desktop --example smoke --features custom-protocol
```
