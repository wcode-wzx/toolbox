# ProxyGo · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 独立进程

`plugin-proxygo` 使用 [协议 v1](../../crates/native-runtime/src/lib.rs)。标准输出专供 JSON 消息，日志不能混入。保留原有主机、自动连接选项和变更记录。试装使用 `--probe`，不会自动连接 SSH。切换版本前请先断开隧道。 执行 `scripts/test-updates.sh` 验证批量更新和恢复。

## 状态与配置

- [命令入口](src/lib.rs)负责主机配置、导入与命令注册。新增命令沿用 `proxygo_` 前缀。修改配置时先校验，持久化成功后再替换内存状态。保持主机 ID、既有恢复记录和自动连接设置兼容。
- [运行时](src/runtime.rs)负责监控线程。[隧道](src/tunnel.rs)维护连接、重连和停止状态，[流量模块](src/relay.rs)维护速率与采样。无活动连接或待重连任务时等待唤醒。启动、停止和删除隧道后通知运行时，退出时唤醒并回收线程。
- [镜像源操作](src/mirrors.rs)和远程配置写入须保留预检、确认、恢复记录及并发保护。批量应用前重新核对主机身份，主机已变化时跳过并提示重新预检。

## 页面读取策略

[工作区会话](../../web/plugins/proxygo/session.ts)统一管理当前主机、草稿、请求顺序和可见性。新增页面时按用途选择读取接口。

| 命令 | 使用场景 |
| --- | --- |
| `proxygo_list_hosts` | 初始加载、手动刷新、配置变更后重新读取完整主机信息 |
| `proxygo_host_states` | 按主机 ID 合并动态状态，连接监控页才请求 `detailed: true` |
| `proxygo_overview` | 两个首页小组件共用，只返回数量和汇总速率 |

编辑表单和隐藏页面暂停定时读取。避免旧请求覆盖新状态。远程主机检测保留在本插件，本机检测和清理分别由[本机体检](../health/README.md)和[缓存清理](../cache/README.md)维护。

## 验证

按[测试准备](../../docs/plugins.md#测试准备)配置环境，在仓库根目录运行。

```sh
cargo test --locked -p plugin-proxygo
npm --prefix web test -- tests/proxygo.spec.ts tests/desktop.spec.ts
```

覆盖配置写入失败、停用重启、主机身份变化、编辑时无轮询、摘要不含主机配置、移除一个小组件后另一张卡片仍能更新。界面测试使用模拟主机。
