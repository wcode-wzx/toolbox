# 垃圾清理 · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 清理流程

1. [工作区](../../web/plugins/cache/Workspace.vue)通过 `cache_scan` 发送固定范围开关和排除项。[发现模块](src/discovery.rs)从用户目录推导路径。禁止接收任意清理根目录、命令或脚本。新目标必须有明确的识别标记。
2. [文件保护](src/safety.rs)检查路径组件和敏感内容。使用文件树元数据生成快照，不读取用户文件正文。不要跟随符号链接、跨卷遍历或在废纸篓失败时回退到直接删除。
3. [运行时](src/lib.rs)只在内存保留最近一次扫描。定位命令 `cache_reveal` 仅接受 `scan_id` 与项目 ID。清理命令 `cache_clean` 仅接受 `scan_id`、项目 ID 数组及两项确认标志 `confirm_review`、`confirm_prune`。后端必须独立检查只读、有效期、选择、策略和确认。旧版插件未提供保护协议时界面禁止清理。
4. [执行逻辑](src/cache_cleanup.rs)先检查整批目标，再按确认顺序逐项核对并执行。禁止自动替换目标或重试写操作。失败时停止，前端区分失败、跳过和取消。容器命令必须独立确认。
5. 通过 `cache:progress` 报告进度，完成后移除事件监听。清理记录只存聚合值，禁止保存路径、文件名、命令输出或扫描令牌。

## 任务与小组件

- 用 [Task](src/task.rs) 检查取消和外部命令超时。目录遍历和各清理项之间均需检查取消。当前查询上限为 10 秒，含 `prune` 的清理命令上限为 120 秒。
- `cache_cancel` 只发出取消请求。工作线程结束前保留任务占用，阻止并发执行、停用和退出。
- [小组件摘要](../../web/plugins/cache/summary.ts)只保存统计和状态。打开首页、添加小组件或切换布局都不得触发清理或扫描。

## 原生进程与更新

`plugin-cache` 通过 [native-runtime](../../crates/native-runtime/src/lib.rs) 使用标准输入输出传输协议 v1 消息，日志不得写到标准输出。进程版本来自本包的 Cargo.toml。涉及协议、命令权限或页面的修改要同步检查宿主适配器和最低宿主版本。切换版本前请等待扫描或清理结束。更换进程后需要重新扫描，旧清理计划会失效。

在 macOS 上运行 `scripts/test-updates.sh` 验证签名、进程替换和失败恢复。打包规则见[发布指南](../../updates/README.md)。

## 验证

按[测试准备](../../docs/plugins.md#测试准备)配置环境，在仓库根目录运行。

```sh
cargo test --locked -p plugin-cache
npm --prefix web test -- tests/local-tools.spec.ts
```

使用临时目录和模拟命令验证同路径替换、过期扫描、部分失败、超时、跨页面取消及重新扫描。测试数据必须与真实缓存、Docker 和 Kiri 环境隔离。
