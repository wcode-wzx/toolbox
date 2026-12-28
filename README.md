# Toolbox

Toolbox 是基于 Tauri 2、Rust Workspace 和 Vue 3 的桌面工具箱。首页只显示插件管理和用户选择的小组件。业务菜单、历史记录、诊断和配置留在各插件的工作区。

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
- 小组件默认留空。在「添加小组件」中可选择 ProxyGo 的隧道连接、实时流量、Frameport 的相机状态、Codex 账号概览、本机体检的网络体检和缓存清理的缓存概览。「编辑布局」可调整顺序、宽度和移除小组件。两个 ProxyGo 小组件共用一次状态读取，未启动插件时不会发起连接。
- 侧栏、管理插件列表和编辑中的小组件支持拖动排序。右键侧栏插件可取消固定或进入管理。按 `⌘ / Ctrl + 1–9` 按固定顺序打开插件，`⌘ / Ctrl + 0` 回首页。输入时和弹窗内不触发。
- 侧栏下方的「任务中心」显示进行中的任务、后台服务和最近结束的记录。可在支持取消的任务旁直接操作。「运行诊断」显示页面缓存、插件状态和本次会话的 IPC 次数、失败数、平均耗时，支持复制脱敏摘要。
- 工作区离开两分钟后或超出最近三个页面时自动休眠，释放长列表和缩略图，保留草稿。可在运行诊断中手动休眠，或确认释放页面并丢弃草稿。后台服务继续运行。
- 左下角设置控制浅色、深色、跟随系统和 Toolbox 登录启动。登录启动、插件随宿主启动、每台 SSH 主机的自动连接分别管理。
- 首次使用时，没有显式启动偏好的 ProxyGo 会根据原有自动连接配置判断是否随宿主启动。未启动的插件在首次打开时启动。手动停用会结束隧道、停止监控、卸载页面，并保留已保存的配置。
- 切换菜单保留已打开页面和草稿。隐藏工作区暂停页面轮询，Rust 后台任务继续执行。托盘可用时关闭窗口隐藏应用，通过托盘退出。正在写入远程配置、清理缓存或执行本机体检时，请等该操作完成再停用或退出。

## ProxyGo

- 「SSH 主机」支持新增、搜索、筛选和批量导入 SSH Config。点击主机名或「管理」进入隧道、Shell 和代理测试。编辑主机时可检测远程端口，配置自动连接、重连和测试目标。
- 「连接监控」显示连接状态、速率、流量曲线和 TCP 连接。可单独关闭连接，停止全部隧道前会再次确认。
- 「镜像源管理」可切换主机，扫描 APT 和 pip 配置，比较直连、代理和镜像，或用环境模板预检多台主机。预览中只应用勾选项。上次写入待核对时先重新扫描，按提示恢复原配置。
- 「Docker 配置」将镜像地址保存到当前主机记录，生成可复制的 Compose 和 daemon.json 片段。

## 本机体检

从首页或侧栏单独打开，停用 ProxyGo 不影响检测。打开页面只读取当前状态。可单次检测，也可按 5、15、30 或 60 分钟的间隔监测。切换插件后定时监测继续运行，停用本机体检或退出 Toolbox 会清空内存中的设置和历史记录。IP 默认隐藏，复制报告会省略 IP、节点名和密钥。首页的「网络体检」小组件通过 `health_overview` 只读获取网站可达数、TUN 状态和定时监测间隔，不会发起检测。

## 缓存清理

首次打开时扫描本机开发工具缓存。Docker 只检查当前 context，不会回退到其他环境。确认前请核对路径、Docker context 和预计释放空间。清理只接受最近一次扫描的结果，执行前会核对目录身份和 Docker 引擎。若目标已变动，请重新扫描后确认。

扫描和清理期间可点击「取消任务」。外部查询命令的超时为 10 秒，清理命令为 120 秒。取消会停止后续操作，当前目录操作可能需要时间结束，已完成的清理无法撤销。外部服务可能继续处理已提交的请求，请重新扫描确认结果。正常完成后会自动复扫。首页的「缓存概览」小组件显示本次使用期间最近一次扫描的可回收空间、项目数与扫描时间，不会触发扫描或删除。

## Frameport

- 在插件菜单打开「相机连接」即可体验演示相机，生成的 JPEG 保存到 `~/Pictures/Frameport-Demo`。点击「模拟拍一张」可验证自动同步。导入像素蛋糕会实际打开应用，演示相机也一样。
- 真实机身与 Mac 接入同一 Wi-Fi，开启访问身份验证和电脑遥控，插入可写的卡。搜索或手填局域网 IPv4，使用机身显示的用户名、密码与 SHA256 指纹登录。将保存目的地设为「目的地 + 拍摄装置」可开启自动同步。旧固件读卡会暂停拍摄，点「返回拍摄」恢复。传输结束后旧固件会自动退出读卡。
- 选片支持按日期、文件名和格式筛选。双击或空格预览，方向键翻页，F 切换全屏，P 喜欢，X 废片，数字键 0 至 5 评分。Shift 连选，⌘ A 全选已加载结果，⌘ Enter 导入所选，⌘ Shift Enter 导入筛选结果中喜欢的照片。选片标记不会修改原片。
- RAW 与 JPEG 或 HEIF 可配对显示。顶部筛选卡片，底部选择实际传输的文件格式。无线删除需要机身支持，会列出全部关联文件并再次校验，确认后无法撤销。导入像素蛋糕通过 macOS 发送打开文件请求，请到目标项目确认结果。
- 切换插件、关闭窗口到托盘期间，Rust 继续接收照片和执行传输。暂停、取消在文件边界生效，已归档文件保留。队列在内存中，未完成时会阻止正常停用和退出。掉线后需重新发起中断的下载，「待核对」基于断线前已读取的列表和本地文件比对。
- 真实图库沿用 `~/Pictures/Frameport/YYYY-MM-DD/`，缩略图和原片缓存沿用 `~/Library/Caches/app.frameport.desktop/photos-v1/`，上限 10 GiB。连接页可手动读取旧版钥匙串记录，忘记相机会一并移除独立版保存的凭据。自动连接默认关闭，开启后在首次打开工作区时连接，页面可见时自动重试。
- 独立版与 Toolbox 的 WebView 存储分开。先退出独立版，再到「偏好设置 → 导入标记」读取旧版 WebKit 的喜欢、废片和星级，只添加缺少的记录。旧版偏好开关不自动导入。请避免两款应用同时操作同一台相机。

## Codex 账号管家

账号管家沿用独立版 0.16.0 的本机数据目录，macOS 为 `~/Library/Application Support/Codex Workspace Restore/`，Linux 为 `$XDG_DATA_HOME/Codex Workspace Restore/`（默认 `~/.local/share` 下）。不需要复制登录库。状态目录读取 `CODEX_HOME`（默认 `~/.codex`）和 `CODEX_SQLITE_HOME`（默认与前者相同）。请避免两个版本同时管理同一工作区。

- **账号管理**。打开后先展示本机缓存，再通过本机 Codex CLI 查询当前会话和额度。缺失或已过重置时间的窗口不显示百分比。支持脱敏搜索、备注、分组、标签、置顶、到期筛选和取消隐藏。显示邮箱仅对当前页面生效，失焦后自动隐藏。
- **登录与切换**。添加账号会在临时目录中打开默认浏览器授权，成功后保存至本机登录库。切换前核对本机副本、客户端、进程列表及登录身份。请先保存任务，暂停其他设备写入。确认退出托管客户端可能关闭整个 ChatGPT。切换会改写共享登录并在必要时备份和同步桌面标记，客户端启动失败时保留成功切换的登录。
- **原始账号**。列表只读脱敏索引。查看保存字段需单独确认，15 秒后或失焦时隐藏，编辑器闲置 120 秒后清空并关闭。原始资料与登录副本分开保存，文件受本机权限保护，未额外加密。链接只作文本保存，资料不参与自动登录和导出。
- **工作区管理**。可载入、登记或移除路径组合。先在来源工作区保存快照，在目标工作区退出客户端、刷新、勾选可新增目录后执行「备份并恢复」。仅恢复目录入口，项目文件和聊天保持原样。操作历史支持撤销和未完成操作回滚。状态诊断显示进程、文件差异和备份位置，可按已核实的当前登录修复两份账号标记。
- **偏好设置**。按工作区选择客户端、退出提示和切换后自动启动。切换插件和子菜单会保留当前工作区的客户端设置草稿，切换工作区、进入示例或退出前请先保存。刷新时自动保存当前登录默认关闭，可在设置中启用，或在账号详情手动保存。清除账号数据会删除对应目录记录且不生成备份，无法撤销。导出通过系统文件选择器写入私密 JSON，不把登录令牌交给 WebView 或剪贴板。
- **隔离示例**。侧栏「体验示例」使用临时 JSON 和 SQLite，可练习保存快照、恢复和撤销。示例中禁用真实账号和进程操作。首页小组件只读取已加载的汇总，不启动 CLI 或读取凭据。

本机凭据操作沿用文件认证模式。浏览器登录需要联网。Linux 的系统确认和路径选择使用 `/usr/bin/zenity`，浏览器使用 `/usr/bin/xdg-open`。构建时若只需跳过 Frameport，可运行 `cargo run --locked -p toolbox-desktop --no-default-features --features codex`。

## macOS 打包

在仓库根目录执行 `scripts/package-macos.sh`，需要 Python 3 和系统签名工具。产物位于 `target/release/bundle/macos/Toolbox.app`。脚本从本次 Cargo 构建定位对应架构的 Go 相机桥，复制到 `Contents/MacOS`，加入局域网用途说明和依赖许可，执行本地临时签名及校验。可传入 `debug` 生成调试包。直接使用 Tauri 默认打包流程会缺少相机桥。

桌面图标源文件位于 `apps/desktop/icons/toolbox.svg`。安装 Playwright Chromium 后，在 macOS 上运行 `node web/build-icons.mjs` 可重新生成 PNG、ICO 和 ICNS。

## 结构

| 位置 | 职责 |
| --- | --- |
| `apps/desktop/src/main.rs`、`desktop.rs` | 单实例、托盘、窗口、登录启动、退出协调 |
| `apps/desktop/src/registry.rs`、`lib.rs` | 内置插件注册、平台筛选、状态持久化、命令分发 |
| `crates/plugin-api` | PluginManifest、PluginRuntime、PluginStatus |
| `plugins/proxygo` | SSH、镜像源、Docker 配置、后台监控和小组件摘要 |
| `plugins/health`、`web/plugins/health` | 本机网络体检、定时监测和报告，命令为 `health_action` |
| `plugins/cache`、`web/plugins/cache` | 缓存扫描和清理，命令为 `cache_scan`、`cache_clean`、`cache_cancel`，进度事件为 `cache:progress` |
| `plugins/frameport` | Go 相机桥、钥匙串、图库和缓存、后台同步与传输队列 |
| `web/plugins/frameport` | Vue 工作区、图库、预览、选片与相机状态小组件 |
| `plugins/codex` | CLI 会话、私有登录库、本机进程、双文件状态、备份和恢复 |
| `web/plugins/codex` | 账号卡片、资料编辑、工作区、偏好设置与只读汇总 |
| `web/src` | Vue、TypeScript、Pinia、Vue Router、主题和宿主界面 |
| `web/plugins/proxygo` | 插件入口、工作区、业务页面及小组件 |

五个插件均使用 Vue 和 TypeScript，共用工作区布局、侧栏、主题和基础控件。插件专用样式使用各自的类名前缀。宿主与插件共享同一个 WebView，命令前缀用于路由，清单的 capabilities 只描述能力。当前仅支持可信内置插件。

## 新增内置插件

详见[插件开发规范与接入示例](docs/plugins.md)，包括生命周期、状态事件、共享组件、任务上报和回归检查。

1. 在 Cargo workspace 中加入插件 crate，提供清单、默认启动策略、运行时工厂和命令处理器。在宿主的 `builtins()` 注册。平台专属依赖和构建步骤应配合 Cargo 目标条件。仅展示待迁入项时使用 `Plugin::catalog`，不注册命令。
2. 使用唯一的插件 ID，避免下划线和保留名 `host`。Rust 命令用 `#[tauri::command(rename = "插件ID_命令名")]` 声明对外名称，在插件内部用 `generate_handler!` 注册。前端统一经 `createApi(id)` 调用。未启动、已停用、未迁入或平台不支持的插件无法分发命令。
3. 工厂在首次启动时创建状态。实现 `start`、`status`、`can_shutdown`、`shutdown`，支持停用后再次启动。业务线程、子进程、资源回收归插件负责。执行不可中断的任务时通过 `can_shutdown` 告知宿主。
4. 在 `web/plugins/<id>/index.ts` 导出符合 `PluginUI` 的描述，清单 entry 与目录 ID 一致。使用 `defineAsyncComponent` 延迟加载工作区和小组件。工作区响应 active 变化，解除挂载时清理定时器和事件监听。小组件只读摘要，不启动后台检测。
5. 保留原始配置目录和凭据标识。变更数据格式前先备份并验证回滚。

宿主插件开关保存在 Tauri 应用配置目录的 `plugins.json`，损坏时暂停加载和写入。排序、固定、主题和小组件布局保存在本机 WebView 的 `toolbox.layout.v1`。ProxyGo 继续使用 `<config_dir>/proxygo/config.json`。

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

- ProxyGo 的工作区和小组件已迁入 Vue。主机配置和恢复记录沿用原生后端，镜像库及环境模板沿用原有本地存储键。本机体检和缓存清理已拆为独立插件。
- Frameport 已作为 macOS 内置插件接入。Codex 账号管家已接入 macOS 和 Linux 构建，保留独立版的存储格式、写锁及校验流程。独立版命令行入口不随 Toolbox 分发。
