# 本机体检 · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 接口与调度

- [运行时](src/lib.rs)管理监测线程和停用检查。[检测模块](src/local_health.rs)负责控制器读取、网络探测、报告生成和历史管理。保持独立运行，不能依赖 ProxyGo 已启动或存在 SSH 隧道。
- `health_action` 通过 `request.action` 区分 `read`、`run`、`stop` 和 `clear`。读取快照不发起探测。`run` 的 `minutes` 为 0 时只执行一次，定时值与[工作区](../../web/plugins/health/Workspace.vue)选项保持一致。
- 使用条件变量等待截止时间或配置变化。单轮检测期间禁止重叠执行。停止监测只取消后续调度，停用重启后用运行代次过滤迟到结果。
- 任务变化时通知宿主，离开页面后停止前端读取。历史记录只驻留内存，最新记录排在最前，当前上限 48 份。

## 报告与隐私

控制器密钥仅用于本机控制器请求，禁止附加到外部探测请求或写入错误、日志和历史记录。系统公网出口对照需由用户显式开启。新增报告字段时分别检查屏幕显示、复制结果和小组件摘要。

[网络体检小组件](../../web/plugins/health/Overview.vue)通过 `health_overview` 读取汇总。不要向摘要添加 IP、节点名称、分流详情或控制器设置。

## 原生进程与更新

`plugin-health` 通过 [native-runtime](../../crates/native-runtime/src/lib.rs) 使用标准输入输出传输协议 v1 消息，日志不得写到标准输出。进程版本来自本包的 Cargo.toml。涉及协议、命令权限或页面的修改要同步检查宿主适配器和最低宿主版本。切换版本前请停止定时监测，等待当前一轮结束。会话内的体检历史会随进程退出而清空。

在 macOS 上运行 `scripts/test-updates.sh` 验证签名、进程替换和失败恢复。打包规则见[发布指南](../../updates/README.md)。

## 验证

按[测试准备](../../docs/plugins.md#测试准备)配置环境，在仓库根目录运行。

```sh
cargo test --locked -p plugin-health
npm --prefix web test -- tests/local-tools.spec.ts
```

覆盖定时唤醒、停止后无新一轮、切页不中断、停用后清空、历史上限及报告脱敏。真实联网用例 `live_verge` 默认跳过，普通回归使用模拟数据和本机回环服务。
