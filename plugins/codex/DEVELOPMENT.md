# Codex 账号管家 · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 独立进程

`plugin-codex` 使用 [协议 v1](../../crates/native-runtime/src/lib.rs)。标准输出专供 JSON 消息，日志不能混入。沿用原有账号库和工作区路径。登录、切换和恢复操作支持进度查询，系统确认和文件选择在独立辅助进程的主线程执行。 执行 `scripts/test-updates.sh` 验证批量更新和恢复。

## 模块与边界

宿主通过 `codex` 特性在 macOS 和 Linux 上集成插件。需要单独运行不含 Frameport 的宿主时，在仓库根目录执行 `cargo run --locked -p toolbox-desktop --no-default-features --features codex`。

- [运行时](src/runtime.rs)通过 `codex_action` 接收操作。普通任务串行执行。进度、取消和摘要查询应能在长任务运行期间响应，结束时清理运行标记并通知宿主。
- [模型](src/model.rs)负责校验请求版本和构造界面数据。操作使用当前工作区的 `revision`，遇到状态变化先刷新再确认。切换工作区和示例时清理旧工作区的临时状态。
- [工作区状态](src/state.rs)与[恢复逻辑](src/recovery.rs)负责 JSON、SQLite 一致性、备份、恢复与撤销。变更存储格式时保留旧数据读取和回滚路径。恢复范围限定在用户已勾选的目录入口。
- [前端会话](../../web/plugins/codex/session.ts)先显示本机扫描结果，再按需刷新额度。首次扫描在隐藏期间结束时，回到前台只补做一次刷新。刷新不得覆盖用户未保存的客户端偏好。

## 隐私与交互

[原始账号页面](../../web/plugins/codex/OriginalAccounts.vue)默认仅显示脱敏索引，失焦、离开页面或超时后收起敏感字段。任务文案和诊断摘要不得包括账号标识、路径、授权链接或登录凭据。[账号概览](../../web/plugins/codex/Overview.vue)只读取已加载的统计，禁止启动 CLI 或触发登录。

小组件与账号列表共用 `Card::limits` 选择额度来源。Rust 在每次读取摘要时排除已重置的窗口，分别合计 10080 分钟和 300 分钟的剩余百分比。前端只接收 `weeklyRemaining` 和 `fiveHourRemaining` 两个额度总数，保留 `null` 与零的区别。

保持示例环境隔离。涉及退出客户端、删除本机记录及恢复工作区的操作，应明确列出影响范围并等待用户确认。切换任务只在可取消阶段提供取消入口。

## 验证

按[测试准备](../../docs/plugins.md#测试准备)配置环境，在仓库根目录运行。

```sh
cargo test --locked -p plugin-codex
npm --prefix web test -- tests/codex.spec.ts
```

使用临时工作区、示例账号和合成数据，覆盖脱敏、失焦收起、首次刷新、草稿保留、过期请求、备份恢复和撤销。默认测试不应改写开发者的真实登录库或关闭正在使用的客户端。
