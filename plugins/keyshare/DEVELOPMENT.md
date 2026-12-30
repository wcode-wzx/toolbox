# 键鼠共享开发与验证

- 宿主通过 native-runtime 启动 macOS 子进程。keyshare_status、keyshare_access、keyshare_connect、keyshare_switch 和 keyshare_disconnect 需要 ssh、input-sharing 与 global-hotkey 权限。连接参数为 destination、edge（left 或 right）和 clipboard（布尔值）。仅保留进程内的最近目标，不在诊断或托盘输出地址和原始错误。
- 仅在「已连接 · 控制 Mac」时由宿主主线程注册 Carbon 全局快捷键 Fn + Tab。收到配对的按下和松开消息后触发一次 keyshare_switch。Ubuntu 控制期间，Quartz 在首次按下 Fn + Tab 或 Control + Option + Esc 时立即恢复本地控制，并检查实际按键状态作为补充。松开前仅过滤该键的重复事件和抬键，其他输入正常交给 Mac。
- 宿主收到「正在控制 Ubuntu」状态时，在指针所在显示器上用非激活式 NSPanel 提示一次。仅连接时不提示。退出远程控制时立即撤下提示，不依赖前端可见性或系统通知权限。
- 页面不依靠缓存的辅助功能状态决定能否点击。只有用户连接、手动重新检查或请求权限时才单独测试键盘与鼠标的活动事件 tap，测试期间不加入事件循环。普通状态查询只读取权限标记。权限不足时，页面显示当前应用或插件的实际路径，状态摘要不含路径。
- Rust 管理 SSH 和状态，单独线程驱动 Core Graphics 事件循环。收到接收端就绪响应后，本地模式根据鼠标移动计数变化采样指针位置，移动期间约每 3 毫秒检查，静止时恢复至 10 毫秒。Ubuntu 临近接缝时检查间隔由 8 毫秒降至 2 毫秒。SSH 应答通过 CFFileDescriptor 唤醒 Mac 事件循环，Rust 保持唯一读端，若无法注册则由原来的定时检查接管。点击切换或持续推到边缘后才创建转发用的事件 tap，返回 Mac 即移除。仅在本地模式允许图形会话信息暂时缺失，最长等待 1.5 秒，期间禁止切换。写入非阻塞管道失败、锁屏、事件 tap 被禁用或心跳超时时结束会话，并分别报告原因。停用时主动取消并等待回收。宿主状态事件驱动前端刷新。
- 系统 SSH 校验已知主机，关闭交互和转发。固定的 receiver.py 通过远端 Python 3 的 -c 参数运行，不写入远端文件。接收端只读 SSH 标准输入，无需网络监听。Linux uinput 结构按 Ubuntu 64 位原生 ABI 打包，键盘、鼠标分别创建设备。增加映射时同步更新两端按键表和测试。
- 协议沿用 SSH 有序字节流。接收端返回 X（支持 X11 双向切换）、R（仅快捷键返回）、A（权限不足）、U（设备错误）或 L（平台不支持）。发送端逐行发送 e（开始转发）、k（evdev 键码和 0/1）、m（相对位移）、w（横纵滚动）、r（全释放）或 p（心跳，响应 P）。不记录输入内容。
- e 携带有符号的切换编号和相对高度。编号绝对值为 1–255，负数表示 Ubuntu 位于左侧。高度为 0–65535，手动切入时为 -1。仅在收到向接缝移动的事件后短暂查询实际 X11 光标，抵达边缘且无按键或拖拽时回传 B、单字节编号和大端两字节高度。接收端停止处理后续在途输入，直到下次 e。Mac 忽略与当前切换编号不匹配的返回帧。

## 剪贴板通道

- `keyshare_clipboard` 只接收布尔值 `enabled`，除现有权限外需要 `clipboard-sharing`。连接参数 clipboard 默认为 true，前端在本机保存手动选择。连接和切换剪贴板开关均需 clipboard-sharing。只有从 connecting 首次进入已连接状态才按设置启动，断开、重试失败、切换控制权不会触发自动重启。状态为 off、starting、on、unavailable 或 failed。旧线程通过代次检查丢弃过期回复，前端只在页面可见且共享已开启时轮询状态。
- Rust 在独立线程启动经过相同主机校验的另一条 SSH 连接。两条连接均将 desktop.py 内联到各自的脚本。clipboard.py 用 GTK 3 持有 X11 CLIPBOARD 并监听所有权变化。只有剪贴板允许经 XWayland 工作，指针边缘检测仍限真实 X11。
- 接收端就绪返回 R，桌面或依赖不可用返回 U。每次请求与响应都带有一字节类型和四字节大端长度。P 用于读取、确认或保活，T 和 I 分别承载 UTF-8 与 PNG。Ubuntu 发生外部复制时会先异步发送空帧 N 唤醒 Mac，下一次响应前只允许一条通知。若通知与 Mac 的写请求交错，先消费 N 再读取应答。正文上限 8 MiB，空帧长度只能为零。Mac 每约 12 毫秒检查 NSPasteboard.changeCount，GTK 排除自己持有的选择区。无变化时每 2 秒保活，管道读写等待由 poll 唤醒。仅对剪贴板通道开启 SSH 压缩。收到回复时若 Mac 已有更新的复制则跳过覆盖。
- 使用两端独立的测试剪贴板验证。执行 `python3 -B plugins/keyshare/tests/live_clipboard.py 用户名@主机` 可在已验证的 Ubuntu X11 桌面用两个 GTK 客户端验证独立选择区传输，无需虚拟输入授权。

## 本机测试

在仓库根目录执行，界面测试需准备 Chromium。合成事件测试不安装全局事件 tap，不向用户会话发送输入。快捷键注册测试需在未连接共享时运行，会短暂申请并释放 Fn + Tab。

```sh
. ./env.sh
cargo test --locked -p plugin-keyshare
python3 -B -m unittest discover -s plugins/keyshare/tests
clang -isysroot "$SDKROOT" -fobjc-arc -Wall -Wextra -Werror plugins/keyshare/tests/clipboard.m -framework AppKit -framework ImageIO -o target/keyshare-clipboard-test
target/keyshare-clipboard-test
clang -isysroot "$SDKROOT" -Wall -Wextra -Werror plugins/keyshare/tests/capture_test.c -framework ApplicationServices -framework Carbon -o target/keyshare-capture-test
target/keyshare-capture-test
clang -isysroot "$SDKROOT" -Wall -Wextra -Werror apps/desktop/tests/keyshare_hotkey.c -framework Carbon -o target/keyshare-hotkey-test
target/keyshare-hotkey-test
clang -isysroot "$SDKROOT" -fobjc-arc -Wall -Wextra -Werror apps/desktop/tests/keyshare_notice.m -framework AppKit -framework QuartzCore -o target/keyshare-notice-test
target/keyshare-notice-test target/keyshare-notice-preview.png
npm --prefix web run build
npm --prefix web test -- keyshare.spec.ts
scripts/package-macos.sh debug
```

## 真机回归

在 Wayland 和 X11 分别验证。拒绝辅助功能、未知主机、错误地址和无 uinput 权限时，Mac 应可正常操作。连接后检查左右外侧边缘、Mac 多屏内部接缝、修饰键、拖放、双指滚动、键盘重复、中文输入法和快速返回。按住按键或拖动时断开网络，检查两端恢复和虚拟设备移除。再测窗口隐藏、锁屏、睡眠唤醒、停用重启与宿主退出。
