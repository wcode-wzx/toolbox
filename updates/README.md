# Toolbox 更新与回滚

侧栏「更新中心」管理主程序和六个随附原生插件。默认选择稳定版，启动一分钟后检查是否距上次成功检查满一天。开启「后台下载」后自动下载兼容的已安装组件，所有安装、卸载和回滚均须确认。切回稳定版不会自动降级。

## 版本和发布包

各组件独立遵循 SemVer。主程序同步修改 `apps/desktop/Cargo.toml` 和 `tauri.conf.json`。插件按各自的 Cargo.toml 发版。调整随附基线时同步更新 `registry/official/<id>.json`，运行 `cargo run --release --locked -p plugin-store --example registry` 重新生成索引。旧版商店继续把随附插件作为内置项列出，宿主从原生插件安装记录读取实际版本。Vue 页面及小组件随宿主发布，单独更新的原生进程须兼容现有命令和页面。

| 组件 | GitHub Release 标签 | macOS 资产 |
| --- | --- | --- |
| Toolbox | `v<版本>` | `toolbox-<版本>-macos-<架构>.app.tar.gz`，根目录为 Toolbox.app |
| ProxyGo | `proxygo-v<版本>` | `proxygo-<版本>-macos-<架构>` |
| Frameport | `frameport-v<版本>` | `frameport-<版本>-macos-<架构>`，内含相机桥 |
| Codex 账号管家 | `codex-v<版本>` | `codex-<版本>-macos-<架构>` |
| 本机体检 | `health-v<版本>` | `health-<版本>-macos-<架构>`，可执行文件 |
| 垃圾清理 | `cache-v<版本>` | `cache-<版本>-macos-<架构>`，可执行文件 |
| 键鼠共享 | `keyshare-v<版本>` | `keyshare-<版本>-macos-<架构>`，内含 Ubuntu 接收程序 |

使用单仓库 `wcode-wzx/toolbox`。宿主读取 main 分支 `updates/v1/stable.json` 或 `updates/v1/beta.json`。原 `updates/stable.json` 保留主程序条目，供 0.1.0 客户端升级。稳定版拒收预发布版本。每个通道的 revision 单调递增，同一平台和组件只能提升版本。更正已发布文件时发新版本，保留历史 Release 的原文件以供回滚。

## 发布流程

1. 更新 Cargo 版本、索引和版本说明，在干净的 main 分支执行完整回归。设置 `TOOLBOX_SIGNING_KEY_PATH` 指向仓库外的私钥。它是未加密文件，限制本机读取权限，单独加密备份。更新签名和 Apple 签名相互独立。
2. 推荐设置 `TOOLBOX_MACOS_IDENTITY` 和 `TOOLBOX_NOTARY_PROFILE`。构建脚本对内嵌相机桥、插件和 .app 签名，提交公证后装订应用票据。无 Developer ID 时须显式设置 `TOOLBOX_ALLOW_ADHOC=yes`，发布说明会标注未公证。
3. 依次运行以下命令。首发使用 `all`，后续可指定一个组件 ID。使用 `frameport+toolbox` 或 `cache+toolbox` 可将 Frameport 或垃圾清理与主程序一起发布，保留其他插件的现有版本。脚本在 Cargo 目标目录的 `release-dist` 中暂存包和清单。下一次发布使用新的构建目录。单独发布插件时可指定 `TOOLBOX_MIN_HOST`，默认 1.0.0。Frameport、垃圾清理与键鼠共享采用各自插件清单声明的最低宿主版本。

```sh
scripts/build-release.sh all
scripts/publish-native.py --check
scripts/publish-native.py --publish
scripts/publish-native.py --verify
```

脚本检查版本、产物 SHA-256、更新签名、macOS 签名和进程握手。在发布草稿的全部资产摘要匹配后才公开。主程序最后发布，作为最新版本。匿名回下载入的内容通过验签后才提交并推送通道。已发布的同名资产不能覆盖。若网络中断，在同一源码提交和暂存目录下重试。推送清单后可独立使用 `--verify`。

[GitHub Actions](../.github/workflows/release-native.yml) 仅允许 main 手动触发。默认 check 模式运行测试和本地打包。正式任务需要仓库密钥 `TOOLBOX_UPDATE_KEY_BASE64`。公证模式还需 `APPLE_CERT_BASE64`（P12）、`APPLE_CERT_PASSWORD`、`APPLE_ID`、`APPLE_APP_PASSWORD` 和 `APPLE_TEAM_ID`。该流程使用临时钥匙串，敏感文件仅在签名步骤使用。首次发布采用本机执行，未上传私钥。

[签名工具](../crates/updater/src/main.rs)使用 Ed25519 签署清单和资产。首次搭建独立测试通道时，可设定全新的私钥路径并运行 `cargo run -p toolbox-updater -- keygen <新目录>/public.key`。更换正式公钥须先为旧客户端提供可信迁移版本。

## 数据迁移

首次启动 v1 时，宿主从 `plugins.json` 读取已有的启用和启动开关，保留原文件并写入一次 `plugins.before-native-v1.json`。不复制账号令牌、相机凭据或 SSH 私钥。插件使用原来的数据目录。随附版本超过已安装的旧插件时，将签名有效的旧版本留作回滚。用户主动回滚后，同一宿主版本不会在下次启动时再次升级。

## 安装边界和恢复

- 宿主对通道、签名、平台、最低宿主版本、文件大小、SHA-256 以及签名中的组件和版本进行校验。校验失败保留最近一次有效的清单。网络不可用时仍能管理已安装的原生插件。
- 原生插件通过标准输入输出传输协议 v1 的 JSON 行。每帧上限 8 MiB。宿主验证 ID、版本、协议、能力和启动响应后原子切换版本记录。原生进程具有用户权限，随附插件 ID 由宿主预先注册。进程解耦不提供系统级沙箱。
- 插件在应用数据目录的 `native-plugins/<id>/` 下保留当前和上一个版本。忙碌或定时监测中禁止切换。启动校验失败时优先恢复上一版，其次使用随附版本。卸载会删除独立版本并隐藏入口，重新安装恢复随附版本。更新时会清空当前进程内的体检历史或扫描计划。
- 主程序通过 Tauri 更新器替换应用并重启。仅当签名清单中保留了本机实际升级前的那个版本，且该记录对应当前版本，才会显示主程序回滚入口。回滚需能下载该历史发布包，且目标宿主须满足已装插件的最低要求。跨过多个版本或首次从无签名记录的开发版升级时可能没有回滚入口。
- Web 插件继续使用[插件商店](../registry/README.md)。新增 Web 工具权限须在商店单独查看并确认。

## 回归验证

macOS 下运行 `scripts/test-updates.sh`。脚本使用一次性密钥、独立用户目录、实际编译的两版插件、测试版 Tauri 应用和本地签名清单。两份应用包共用测试宿主代码，使用不同包版本标识。脚本分三次启动应用，验证下载、升级、跨启动回滚、卸载重装、错误身份、损坏文件和启动恢复，并在每次替换后检查 macOS 签名。测试不会向 GitHub 发布资产，也不会替换系统应用目录的程序。
