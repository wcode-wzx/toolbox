# Toolbox

Toolbox 是一款基于 **Tauri 2、Rust 和 Vue 3** 的插件式桌面工具箱。首页集中管理插件和小组件，每个工具都有独立的工作区。侧栏的任务中心可以查看各插件的后台任务和运行状态。

[下载 macOS Apple Silicon 版](https://github.com/wcode-wzx/toolbox/releases/tag/v1.1.2) · 需要 macOS 13 或更高版本。v1.1.2 使用本地临时签名，未经 Apple 公证，首次打开可能被系统拦截。请核对发布页和 SHA-256。

## 整体架构

Toolbox 采用桌面宿主与内置插件协作的方式。Rust 后端通过 Cargo Workspace 组织，Vue 前端按需加载各插件的页面和小组件。各插件的 Vue 工作区共享同一个 WebView。六个原生插件分别在独立进程中按需运行，宿主通过标准输入输出转发命令和状态。独立 Web 文本工具使用宿主提供的界面，在 WebAssembly 沙箱内按需运行。

| 模块 | 职责 |
| --- | --- |
| [桌面宿主](apps/desktop/src/) | 管理窗口和托盘，检查平台支持，负责插件启停、命令分发和退出协调。 |
| [插件接口](crates/plugin-api/src/lib.rs) | 通过 `PluginManifest` 声明插件信息和支持平台，通过 `PluginRuntime` 统一启动、状态查询和关闭流程。 |
| [更新中心](updates/README.md) | 从 GitHub 获取签名清单，批量校验、更新和逐项回滚主程序及原生插件。 |
| [插件商店](registry/README.md) | 在同一仓库维护官方和社区清单。商店按需读取 GitHub 索引，检查版本、兼容性和权限，管理 Web 工具的安装、更新、回滚和卸载。 |
| [公共界面](web/src/) | 使用 Vue 3、TypeScript、Pinia 和 Vue Router 管理导航、主题、工作区缓存、任务中心和运行诊断。 |
| [插件后端](plugins/) 与 [插件界面](web/plugins/) | 每个原生工具用相同的 ID 对应一个 Rust 包和一套 Vue 页面，自行管理业务逻辑、数据和后台任务。 |

**页面和后台任务分别管理。** 以 Frameport 为例，用户发起照片传输后，宿主将界面发出的 Tauri 命令转给 Frameport 的 Rust 后端。切换到其他插件时，图库页面暂停刷新，传输仍会继续。宿主收到状态变化通知后，更新任务中心和托盘。

## 随附插件

| 插件 | 主要功能 |
| --- | --- |
| [ProxyGo](plugins/proxygo/README.md) | 管理 SSH 反向隧道、监控连接与流量，配置远程镜像源并生成 Docker 配置。 |
| [Frameport](plugins/frameport/README.md) | 无线连接索尼 α6700，同步照片、选片评分并批量导入。 |
| [Codex 账号管家](plugins/codex/README.md) | 管理和切换 Codex 账号，查看额度，备份与恢复工作区目录入口。 |
| [本机体检](plugins/health/README.md) | 检查 Clash / Mihomo 的网络出口、DNS、分流和网站可达性，支持定时监测。 |
| [垃圾清理](plugins/cache/README.md) | 检查开发缓存、构建产物、系统和应用垃圾，按需清理或查找大文件。 |
| [键鼠共享](plugins/keyshare/README.md) | 用 Mac 键鼠通过 SSH 控制保留独立屏幕的 Ubuntu 电脑，可双向复制粘贴文字和图片。 |

## 按需安装的原生插件

- [ClipFlow · 剪贴板](plugins/clipboard/README.md) 搜索、收藏和快速复制文本与链接，支持双栏预览。通过插件商店独立安装和更新，记录默认关闭。透明度和弹窗位置设置需要 Toolbox 1.1.1 及以上版本。

## 独立 Web 插件

在「插件商店」中点击「检查更新」，选择工具并确认安装。已安装的工具会出现在首页和侧栏。

- [文本去重](plugins/dedup/README.md) 按行去除重复文本，保留首次出现的顺序和空格。

## 开发文档

- [Web 插件 SDK](sdk/README.md) 介绍文本工具开发、测试和自动发布。

- [桌面端指南](docs/desktop.md)涵盖本地运行、构建打包和测试。
- [插件开发规范](docs/plugins.md)介绍插件注册、生命周期、状态通知和接入示例。各插件的使用说明、版本记录和专属开发规范可从上表进入。
