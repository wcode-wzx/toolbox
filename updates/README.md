# Toolbox 更新与回滚

侧栏「更新中心」管理主程序、本机体检和缓存清理。默认选择稳定版，启动一分钟后检查是否距上次成功检查满一天。开启「后台下载」后自动下载兼容的已安装组件，所有安装、卸载和回滚均须确认。切回稳定版不会自动降级。

## 版本和发布包

各组件独立遵循 SemVer。主程序同步修改 `apps/desktop/Cargo.toml` 和 `tauri.conf.json`。插件按各自的 Cargo.toml 发版。调整随附基线时同步更新 `registry/registry.json`。旧版商店继续把随附插件作为内置项列出，宿主从原生插件安装记录读取实际版本。Vue 页面及小组件随宿主发布，单独更新的原生进程须兼容现有命令和页面。

| 组件 | GitHub Release 标签 | macOS 资产 |
| --- | --- | --- |
| Toolbox | `v<版本>` | `toolbox-<版本>-macos-<架构>.app.tar.gz`，根目录为 Toolbox.app |
| 本机体检 | `health-v<版本>` | `health-<版本>-macos-<架构>`，可执行文件 |
| 缓存清理 | `cache-v<版本>` | `cache-<版本>-macos-<架构>`，可执行文件 |

使用单仓库 `wcode-wzx/toolbox`。宿主只读取 main 分支 `updates/stable.json` 或 `updates/beta.json`。稳定版拒收预发布版本。每个通道的 revision 单调递增，同一平台和组件只能提升版本。更正已发布文件时发新版本，保留历史 Release 的原文件以供回滚。

## 本地准备

1. 安装[桌面端构建依赖](../docs/desktop.md)，更新对应版本记录。确认 `updates/public.key` 与 Tauri 配置中的公钥一致。用环境变量 `TOOLBOX_SIGNING_KEY_PATH` 指向仓库外受保护的签名私钥。私钥为未加密的 Minisign 密钥文件，限制读取权限并单独加密备份。日常构建、安装和验签只需公钥。
2. 运行下方对应命令。第三个参数是最低宿主版本。准备主程序前先构建并验证匹配版本的应用包。脚本在 Cargo 目标目录的 `update-assets` 中生成资产并更新本地通道清单。可设置 `TOOLBOX_CHANNEL_DIR` 指向隔离的通道目录，目录需含配套公钥。未配置发布身份时使用 macOS 本地临时签名。更新签名和 Apple Developer ID 签名、公证用途不同。
3. 检查清单、平台、版本、包大小和更新说明。先上传对应标签的 GitHub Release 资产，确认可下载后再提交并推送签名清单。脚本只准备文件，不会推送或发布。

```sh
scripts/package-macos.sh
scripts/prepare-update.sh stable toolbox 0.1.0 '主程序更新说明'
scripts/prepare-update.sh stable health 0.1.0 '体检插件更新说明'
scripts/prepare-update.sh stable cache 0.1.0 '缓存插件更新说明'
```

[签名工具](../crates/updater/src/main.rs)使用 Ed25519 签署清单和资产。首次搭建独立测试通道时，可设定全新的私钥路径并运行 `cargo run -p toolbox-updater -- keygen <新目录>/public.key`。更换正式公钥须先为旧客户端提供可信迁移版本。

## 安装边界和恢复

- 宿主对通道、签名、平台、最低宿主版本、文件大小、SHA-256 以及签名中的组件和版本进行校验。校验失败保留最近一次有效的清单。网络不可用时仍能管理已安装的原生插件。
- 原生插件通过标准输入输出传输协议 v1 的 JSON 行。每帧上限 8 MiB。宿主验证 ID、版本、协议、能力和启动响应后原子切换版本记录。原生进程具有用户权限，当前仅开放两个官方 ID。进程解耦不提供系统级沙箱。
- 插件在应用数据目录的 `native-plugins/<id>/` 下保留当前和上一个版本。忙碌或定时监测中禁止切换。启动校验失败时优先恢复上一版，其次使用随附版本。卸载会删除独立版本并隐藏入口，重新安装恢复随附版本。更新时会清空当前进程内的体检历史或扫描计划。
- 主程序通过 Tauri 更新器替换应用并重启。仅当签名清单中保留了本机实际升级前的那个版本，且该记录对应当前版本，才会显示主程序回滚入口。回滚需能下载该历史发布包，且目标宿主须满足已装插件的最低要求。跨过多个版本或首次从无签名记录的开发版升级时可能没有回滚入口。
- Web 插件继续使用[插件商店](../registry/README.md)。ProxyGo、Frameport 和 Codex 账号管家仍随主程序升级。

## 回归验证

macOS 下运行 `scripts/test-updates.sh`。脚本使用一次性密钥、独立用户目录、实际编译的两版插件、测试版 Tauri 应用和本地签名清单。两份应用包共用测试宿主代码，使用不同包版本标识。脚本分三次启动应用，验证下载、升级、跨启动回滚、卸载重装、错误身份、损坏文件和启动恢复，并在每次替换后检查 macOS 签名。测试不会向 GitHub 发布资产，也不会替换系统应用目录的程序。
