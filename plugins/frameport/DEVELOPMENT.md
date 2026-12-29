# Frameport · 开发规范

[使用说明](README.md) · [版本记录](CHANGELOG.md) · [通用开发规范](../../docs/plugins.md)

## 独立进程

`plugin-frameport` 使用 [协议 v1](../../crates/native-runtime/src/lib.rs)。标准输出专供 JSON 消息，日志不能混入。签名插件内嵌对应架构的 Go 相机桥。隐藏窗口时由宿主通知插件恢复读卡状态。更新前请结束传输并断开相机。 执行 `scripts/test-updates.sh` 验证批量更新和恢复。

## 构建与模块

宿主通过 `frameport` 特性在 macOS 上集成插件。[构建脚本](build.rs)调用 Go 1.27.1 或更高版本，按目标架构构建[相机桥](bridge/)。打包时使用仓库的 [macOS 打包脚本](../../scripts/package-macos.sh)，确保相机桥、许可和签名一起进入应用包。

| 入口 | 维护约定 |
| --- | --- |
| [运行时](src/runtime.rs)与[相机操作](src/lib.rs) | `frameport_action` 统一接收 `op` 和 `data`，`frameport_fullscreen` 负责全屏。相机通信在后台串行执行，窗口回调仅提交请求并唤醒工作线程。 |
| [传输队列](src/transfer.rs) | 下载和导入通过 `enqueue` 排队。暂停、继续和取消遵循任务状态，在文件边界生效。未完成任务应阻止正常停用和退出。 |
| [图库](src/library.rs)与[缓存](src/cache.rs) | 区分归档原片和可重建缓存。清理缓存不得删除归档文件。演示图库与真实图库隔离。 |
| [像素蛋糕联动](src/pixcake.rs) | 只发送完成归档的文件。首批使用独立的同名目录，后续传递文件路径。不要将系统接受请求当作导入成功。禁止在测试中自动发送真实照片。 |
| [选片逻辑](../../web/plugins/frameport/photos.ts)与[图库页面](../../web/plugins/frameport/Gallery.vue) | 配对照片的显示分组与实际传输文件分开处理。翻页、筛选、刷新时保留已选文件，休眠时释放缩略图并丢弃迟到结果。 |

## 状态切换

- 无自动同步且无可推进的任务时等待唤醒。连接、读卡、队列控制和窗口隐藏都可能改变下一次唤醒时机。
- 旧固件读卡会占用拍摄能力。切走页面、隐藏窗口或完成传输后，需在传输允许时恢复拍摄。恢复失败时保留错误提示，避免连续重试。
- 无线删除前核对机身能力和关联文件清单。凭据留在[钥匙串模块](src/credentials.rs)，禁止写入日志、选片记录和小组件。

## 验证

按[测试准备](../../docs/plugins.md#测试准备)配置环境，在 macOS 的仓库根目录运行。

```sh
cargo test --locked -p plugin-frameport
(cd plugins/frameport/bridge && go test -mod=readonly ./...)
npm --prefix web test -- tests/frameport.spec.ts tests/photos.spec.ts
cargo run --locked -p toolbox-desktop --example smoke --features custom-protocol
```

优先用演示相机测试预览、配对、选片与后台传输。界面测试可通过 `FRAMEPORT_TEST_BRIDGE` 指向构建出的相机桥。真实机身、旧固件和外部应用联动需要单独验证。
