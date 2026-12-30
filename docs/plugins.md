# Toolbox 原生插件开发规范

[插件目录](../README.md) · [桌面端开发与验证](desktop.md)

## 插件文档

在 `plugins/<id>/` 下与 `Cargo.toml` 同级维护三份文件。根目录的 [README](../README.md) 介绍整体架构，简述各插件功能，并链接到各插件说明。

| 文件 | 更新时机 |
| --- | --- |
| `README.md` | 功能、平台、使用流程或数据影响发生变化时，更新用户说明 |
| `CHANGELOG.md` | 按插件自身的 Cargo 版本记录变化。未发布的改动单列，保留真实日期和提交号 |
| `DEVELOPMENT.md` | 接口、状态管理、外部依赖或测试方式变化时，更新插件专属约定和回归用例 |

## 测试准备

各插件的开发文档列出了专项测试命令。执行前在仓库根目录加载 `env.sh`，首次运行按[桌面端指南](desktop.md#本地运行)安装 Web 依赖。界面测试使用 Vite 预览构建结果，先执行 `npm --prefix web run build`，再运行对应测试。首次使用 Playwright 时按[验证步骤](desktop.md#验证)准备 Chromium。

## 注册与权限

1. 独立原生插件参考 `plugins/health` 或 `plugins/cache`，加入根工作区，使用 [原生进程协议](../crates/native-runtime/src/lib.rs)，在宿主的打包脚本和原生适配器登记。只有进程内插件才加入 `apps/desktop/Cargo.toml`。平台限定的依赖、构建脚本和注册代码使用一致的目标条件。
2. 使用唯一的小写字母数字 ID，避开 `host` 和下划线。让 `PluginManifest.id`、前端入口目录、IPC 前缀保持一致。版本取自 crate，能力清单写明实际涉及的资源。
3. 在 `apps/desktop/src/registry.rs` 的 `builtins()` 中注册清单、工厂、命令处理器和默认启动策略。仅供展示的条目用 `Plugin::catalog`。进程内插件在插件内部通过 `generate_handler!` 白名单注册命令。宿主拒绝向未启动、停用或不支持当前平台的插件分发命令。
4. 所有随附插件的页面共享 WebView。在 [命令权限表](../crates/plugin-api/src/permissions.rs) 登记每条 IPC 所需能力，未登记的命令默认拒绝。每个 Rust 后端在独立进程中再次校验命令，具有当前用户权限。Rust 负责参数校验、状态检查、冲突检测和文件写入。阻塞任务移入工作线程，开始执行时再次检查插件是否有效。保留历史配置和凭据标识，迁移数据前验证备份和回滚。
5. 同步维护 [商店清单](../registry/README.md) 和插件版本。内置清单与 Rust 注册表必须一致，更新后执行索引生成和检查命令。平台特有插件还要同步更新其他平台的占位信息。

## 运行时与事件

| 接口 | 约定 |
| --- | --- |
| 工厂 | 首次启动时创建并注册状态，允许同一运行时停用后重启 |
| `start` | 可重复调用，工作线程至多启动一次，失败时回收已创建的资源 |
| `status` | 从内存快速读取。仅返回简短、安全的摘要，避免磁盘、网络、WebView 调用和持有长任务锁 |
| `can_shutdown` | 有不可中断操作时返回用户可理解的原因，由宿主阻止停用或退出 |
| `shutdown` | 停止接收新任务，唤醒并回收工作线程、子进程和临时数据，重启时隔离上一次运行的延迟回包 |

运行时从 `app.state::<plugin_api::StatusSignal>().inner().clone()` 获取通知句柄。在任务开始、结束、失败、取消以及服务状态变化后调用 `signal.notify()`。无工作时用通道或条件变量等待，定时任务等待真实截止时间。命令和工作线程都应覆盖结束通知，优先用作用域守卫处理异常返回。

宿主用容量为 1 的通道合并突发通知，约 60 ms 后读取状态，并每 60 秒复核一次。托盘与 `host:status` 共用一次快照。事件包含全部已启动插件，状态未变化时不发送。初始状态随 `host_list_plugins` 返回，窗口恢复和手动刷新用 `host_runtime_status`。事件可能合并，不能用作每个业务步骤的完成凭证。细粒度进度使用插件事件，结果仍以命令返回值或业务快照为准。

## 前端入口示例

将以下描述放在 `web/plugins/example/index.ts`，在同目录实现 `Workspace.vue`。

```ts
import {defineAsyncComponent} from 'vue'
import {Box} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon: Box,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: []
} satisfies PluginUI
```

工作区用 `defineProps<{active:boolean}>()` 接收可见性。通过 `createApi('example')` 调用本插件命令，自动统计次数、耗时和失败数。单页工具使用 `ToolPage`，多菜单工具沿用 `plugin-workspace` 与 `plugin-nav`。统一使用主题变量、`Notice`、`ConfirmDialog` 和 `PluginBadge`。危险操作列明作用对象、影响和恢复方式，默认焦点放在取消。快捷键避开输入框和已打开的对话框。

| 页面状态 | 插件行为 |
| --- | --- |
| 前台 | 激活时按需同步，异步请求使用序号防止旧响应覆盖新结果 |
| 缓存 | `active` 变为假时停止轮询、快捷键和昂贵渲染，隐藏敏感信息，保留草稿和筛选 |
| 休眠 | 最近三个访问过的页面可短时保留。离开两分钟或被挤出缓存时，`useSleeping()` 返回真，清空图片数据并暂停长列表渲染。保留恢复页面所需的状态 |
| 释放 | 用户确认后卸载页面，清理监听器和定时器，保留原生服务。正在执行任务或仍有 IPC 请求时禁止手动释放 |
| 停用 | 宿主先检查运行时，再停止服务和卸载页面，保留已保存配置和布局 |

## 任务与小组件

- `PluginStatus::Running` 表示持续服务，`Busy` 表示任务，`Error` 表示需处理的问题。工作区可用 `useTask('example', () => busy.value ? {label:'正在导入', percent:progress.value, cancel} : undefined)` 补充进度与取消操作。取消只在后端支持时提供，并等待工作线程真正结束后再清空忙碌状态。
- 任务中心以插件为单位合并展示。最近结束列表只记录插件 ID 和时间，最多保留 50 条，关闭进程即清空。业务结果、失败原因和重试入口留在插件内。诊断复制使用字段白名单，禁止包含参数、响应正文、账号、地址、文件路径、令牌和原始错误。
- 同一插件的多个小组件在模块作用域共用 `createWidgetSource(id, read, interval)`。传入 `visible` 和 `started`，仅在首页可见且插件已启动时读取。无变化时可返回 0 停止轮询。小组件只展示汇总，避免触发扫描、登录、连接或写入。卡片标题负责跳转，编辑模式保留按钮和拖动两种排序方式。

## 合入检查

- Rust 覆盖重复启动、停用后重启、任务冲突、退出阻止、失败清理与摘要脱敏。检查无任务时线程等待，启动任务能唤醒，关闭无死锁。
- Playwright 使用模拟数据覆盖打开、切换、休眠、释放、停用、恢复、迟到回包、取消、深色主题、键盘操作和最小窗口。首页无小组件时只请求插件清单。
- 按[桌面端验证步骤](desktop.md#验证) 运行格式检查、Clippy、工作区测试、前端构建与界面测试。macOS 运行隔离的原生 smoke 验证路由和事件。外部设备和真实账号另行验证。

## 商店独立安装的官方原生插件

Toolbox 1.1.0 增加 [按需安装的原生插件](../apps/desktop/src/optional/) 支持。首个允许安装的 ID 为 `clipboard`。宿主内保留权限策略、导航图标、视图容器和快捷键管理。独立包内的界面不进入 `web/dist`，Worker 不加入六个随附程序的构建、迁移或回退列表。停用时关闭面板、注销快捷键、停止进程。没有安装记录时不创建插件入口。

[剪贴板开发规范](../plugins/clipboard/DEVELOPMENT.md) 说明签名、离线导入、事件、测试与发布。新原生插件需审查宿主允许的 ID、命令及权限，不能通过远端元数据直接注册可执行程序。
