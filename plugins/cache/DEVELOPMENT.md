# 缓存清理 · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 清理流程

1. [工作区](../../web/plugins/cache/Workspace.vue)调用 `cache_scan`。由 [Rust 运行时](src/lib.rs)保存本次扫描的清理计划，向前端返回 `scan_id` 和可展示的目标列表。
2. 在[目标定义与执行逻辑](src/cache_cleanup.rs)中为每类缓存分配稳定 ID。新增目标时明确路径来源、可回收空间算法、可用条件及清理范围。无法确定身份的项目须禁用清理。
3. 用户确认后，`cache_clean` 只接收 `scan_id` 和选中 ID 列表。执行时去重，按原计划核对整批目标。遇到过期计划、目录被替换、Docker context 或引擎变化时，要求重新扫描。禁止从前端接收任意删除路径或命令。
4. 通过 `cache:progress` 报告进度。清理结束后移除事件监听，按实际返回结果区分失败、取消和完成。取消或计划失效后清空旧选择，正常完成后复扫。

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
