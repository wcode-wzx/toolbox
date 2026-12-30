# Toolbox 桌面端指南

[插件目录](../README.md) · [内置插件开发规范](plugins.md)

Toolbox 使用 Tauri 2、Rust Workspace 和 Vue 3。首页用于管理插件和小组件，每个插件有独立工作区。下面的命令均在仓库根目录执行。

## 本地运行

macOS 需要 Rust、Cargo、Command Line Tools、Node.js 22.12+ 和 npm。默认包含账号管家和 Frameport，还需要 Go 1.27.1+ 和 macOS 13+。省略 Frameport 和账号管家时可使用 `cargo run --locked -p toolbox-desktop --no-default-features`。本机用 `env.sh` 选择 26.5 SDK。

```sh
. ./env.sh
npm ci --prefix web
cargo run --locked -p toolbox-desktop
```

初次安装和前端依赖变化时运行 `npm ci`。Cargo 构建宿主时自动执行前端类型检查和 Vite 构建，Tauri 只打包 `web/dist`。浏览器单独运行前端时没有 Tauri 命令接口，界面测试通过 Playwright 注入测试数据。

## 使用

- 在「管理插件」中调整顺序、固定到侧栏、启用或停用插件，并选择是否随 Toolbox 启动。取消固定后仍能通过首页卡片打开插件。
- 小组件默认留空。在「添加小组件」中可选择 ProxyGo 的隧道连接、实时流量、Frameport 的相机状态、Codex 账号概览、本机体检的网络体检和垃圾清理的清理概览。「编辑布局」可调整顺序、宽度和移除小组件。两个 ProxyGo 小组件共用一次状态读取，未启动插件时不会发起连接。
- 侧栏、管理插件列表和编辑中的小组件支持拖动排序。右键侧栏插件可取消固定或进入管理。按 `⌘ / Ctrl + 1–9` 按固定顺序打开插件，`⌘ / Ctrl + 0` 回首页。输入时和弹窗内不触发。
- 在「更新中心」检查主程序、六个原生插件的更新，切换发布通道，设置后台下载，或回滚到上一版。详见[更新和签名](../updates/README.md)。
- 侧栏下方的「任务中心」显示进行中的任务、后台服务和最近结束的记录。可在支持取消的任务旁直接操作。「运行诊断」显示页面缓存、插件状态和本次会话的 IPC 次数、失败数、平均耗时，支持复制脱敏摘要。
- 工作区离开两分钟后或超出最近三个页面时自动休眠，释放长列表和缩略图，保留草稿。可在运行诊断中手动休眠，或确认释放页面并丢弃草稿。后台服务继续运行。
- 左下角设置控制浅色、深色、跟随系统和 Toolbox 登录启动。登录启动、插件随宿主启动、每台 SSH 主机的自动连接分别管理。
- 首次使用时，没有显式启动偏好的 ProxyGo 会根据原有自动连接配置判断是否随宿主启动。未启动的插件在首次打开时启动。手动停用会结束隧道、停止监控、卸载页面，并保留已保存的配置。
- 切换菜单保留已打开页面和草稿。隐藏工作区暂停页面轮询，Rust 后台任务继续执行。托盘可用时关闭窗口隐藏应用，通过托盘退出。正在写入远程配置、清理缓存或执行本机体检时，请等该操作完成再停用或退出。

宿主把插件开关保存在 Tauri 应用配置目录的 `plugins.json` 中。文件损坏时会暂停读写插件设置。排序、固定、主题和小组件布局保存在本机 WebView 的 `toolbox.layout.v1` 中。

## macOS 打包

在仓库根目录执行 `scripts/package-macos.sh`，需要 Python 3 和系统签名工具。产物位于 `target/release/bundle/macos/Toolbox.app`。脚本从本次 Cargo 构建定位六个原生插件的可执行文件（Frameport 内含对应架构的 Go 相机桥），复制到 `Contents/MacOS`，加入局域网用途说明和依赖许可，执行代码签名及校验。可传入 `debug` 生成调试包。直接使用 Tauri 默认打包流程会缺少这些子进程。

桌面图标源文件位于 `apps/desktop/icons/toolbox.svg`。安装 Playwright Chromium 后，在 macOS 上运行 `node web/build-icons.mjs` 可重新生成 PNG、ICO 和 ICNS。

## 结构

| 位置 | 职责 |
| --- | --- |
| `apps/desktop/src/main.rs`、`desktop.rs` | 单实例、托盘、窗口、登录启动、退出协调 |
| `apps/desktop/src/registry.rs`、`lib.rs` | 内置插件注册、平台筛选、状态持久化、命令分发 |
| `crates/plugin-api` | PluginManifest、PluginRuntime、PluginStatus、StatusSignal |
| `plugins/proxygo` | SSH、镜像源、Docker 配置、后台监控和小组件摘要 |
| `plugins/health`、`web/plugins/health` | 本机网络体检、定时监测和报告，命令为 `health_action` 和 `health_overview` |
| `plugins/cache`、`web/plugins/cache` | 分类扫描、文件定位和清理，命令为 `cache_scan`、`cache_reveal`、`cache_clean`、`cache_cancel`，进度事件为 `cache:progress` |
| `plugins/keyshare`、`web/plugins/keyshare` | macOS 事件切换、SSH 连接、Ubuntu 虚拟输入设备与可选的双向剪贴板共享 |
| `plugins/frameport` | Go 相机桥、钥匙串、图库和缓存、后台同步与传输队列 |
| `web/plugins/frameport` | Vue 工作区、图库、预览、选片与相机状态小组件 |
| `plugins/codex` | CLI 会话、私有登录库、本机进程、双文件状态、备份和恢复 |
| `web/plugins/codex` | 账号卡片、资料编辑、工作区、偏好设置与只读汇总 |
| `web/src` | Vue、TypeScript、Pinia、Vue Router、主题和宿主界面 |
| `web/plugins/proxygo` | 插件入口、工作区、业务页面及小组件 |

六个插件均使用 Vue 和 TypeScript，共用工作区布局、侧栏、主题和基础控件。插件专用样式使用各自的类名前缀。宿主与插件共享同一个 WebView，宿主对命令进行权限检查。原生子进程再次校验命令，仍具有当前用户的系统权限，只接收官方签名包。

## 验证

```sh
. ./env.sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
(cd plugins/frameport/bridge && go test -mod=readonly ./...)
cargo build --locked -p toolbox-desktop --features custom-protocol
npm run build --prefix web
(cd web && npx playwright install chromium && npm test)
cargo run --locked -p toolbox-desktop --example smoke --features custom-protocol
```

Rust 回环测试需要允许监听本机临时端口。真实 Clash 联网测试与三项依赖本机环境的 Codex 测试默认跳过。已安装 Chromium 时可设置 `TOOLBOX_CHROMIUM` 指向可执行文件，跳过 Playwright 的浏览器下载。macOS 原生 smoke 使用临时 HOME 和隐私 WebView，短暂打开测试窗口，检查托盘关窗与恢复、命令路由、临时主机保存和删除、插件停用与重启，并使用演示相机检查高清预览、后台传输和临时图库。账号管家测试会移除继承的工作区路径变量，在示例中验证保存快照、按选择恢复及撤销。测试不连接真实 SSH 服务器、相机、钥匙串或真实 Codex 会话。

## 迁移边界

- ProxyGo 的工作区和小组件已迁入 Vue。主机配置和恢复记录沿用原生后端，镜像库及环境模板沿用原有本地存储键。本机体检和垃圾清理已拆为独立插件。
- Frameport 已作为 macOS 原生插件接入。Codex 账号管家已接入 macOS 和 Linux 构建，保留独立版的存储格式、写锁及校验流程。独立版命令行入口不随 Toolbox 分发。
