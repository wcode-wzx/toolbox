# 剪贴板开发规范

## 边界

- Rust 包位于 `plugins/clipboard`，前端位于 `web/optional/clipboard`。用独立 Vite 配置编译，禁止从主程序的模块入口导入业务组件。安装包仅含 `plugin.json`、`plugin-clipboard`、`ui/main.js` 和 `ui/style.css`。
- 宿主只接受官方签名且 ID、平台、版本、最低宿主、API 和能力匹配的包。新增权限必须同时审查宿主策略、Worker 握手、打包清单和确认提示。独立进程具有登录用户权限。
- 页面使用无同源权限的 sandbox iframe 和独享 MessagePort。宿主根据窗口与视图白名单转发请求。小组件只允许统计和暂停。面板仅可读取列表、预览、状态，执行复制、关闭以及下述三种窗口操作。初始化路径由宿主传入，界面不得构造。禁止将内容、关键词、前台应用或密钥写入日志、状态事件或诊断。
- 使用 Native Runtime v1 和 `clipboard_action`。启动探测不得访问系统剪贴板、钥匙串或用户数据。后台仅在用户主动授权后检查变更，暂停时等待条件变量，恢复时重设变化计数。复制操作在 Worker 内完成，插件窗口关闭时释放内容。
- 数据目录为 `optional-plugins/clipboard/data/`。SQLite 保存密文、随机 nonce、带密钥的去重摘要和元数据。AES-256-GCM 与 HMAC-SHA256 分用不同密钥字节。检索不建立明文索引。升级须保持上一版本可读，新增破坏性迁移前准备备份和降级测试。

## 快捷面板

- 宿主入口为 `web/panel.html`，业务 UI 留在可选包的 `Panel.vue`。握手包含 `appearance` 时才发送窗口指令，兼容旧版宿主。主窗口和小组件均不可调用这些指令。
- `panelLayout` 仅接受布尔展开状态，`panelDrag` 请求系统拖动，尺寸和坐标由宿主决定。`panelAppearance` 在提交时保存整数透明度 0～45 和位置模式 center、cursor 或 remember。宿主将偏好和需要记忆的窗口中心保存在 `data/panel.json`。
- 每次打开先请求一页摘要。历史变更事件不会重排当前快捷键。仅在展开且选中记录时请求 `preview`，带 `compact: true` 时返回含 text 和 truncated 的对象，省略或为 false 时沿用全文字符串响应。复制只传记录 ID。关闭时销毁窗口，不缓存明文或搜索词。

## 构建与验证

在仓库根目录加载 `env.sh` 并按桌面指南安装依赖。

```sh
. ./env.sh
cargo test --locked -p plugin-clipboard
npm --prefix web run build
npm --prefix web test -- tests/clipboard.spec.ts
scripts/test-clipboard.sh
```

隔离测试使用临时签名密钥、独立 HOME、两个真实编译版本、模拟业务记录和一次性命名的 NSPasteboard。覆盖拒绝篡改、商店安装、窗口握手、越权操作拒绝、启停、更新、回滚、卸载和重装。不要用真实剪贴板内容或用户密码做测试。

正式构建在仓库外配置 `TOOLBOX_SIGNING_KEY_PATH`，使用 `TOOLBOX_MACOS_IDENTITY` 或显式设置 `TOOLBOX_ALLOW_ADHOC=yes`，运行 `scripts/package-clipboard.py`。脚本只在本机生成签名文件。正式分发时先上传 `inbox/clipboard-<版本>-macos-aarch64.zip` 到本仓库 `clipboard-v<版本>` Release，保持 Toolbox 主程序为 Latest。匿名回下载验签通过后再将同次构建的 `inbox/stable.json` 提交到 `registry/optional/stable.json`。不要覆盖已分发版本。插件签名不代替 Apple 公证。
