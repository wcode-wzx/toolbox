use super::{Edge, Phase, State, Target};
#[path = "clipboard.rs"]
mod clipboard;
use std::{
    ffi::c_void,
    io::{ErrorKind, Read, Write},
    os::fd::{AsRawFd, RawFd},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

extern "C" {
    fn ks_access(prompt: bool) -> bool;
    fn ks_can_capture() -> bool;
    fn ks_run(
        fd: RawFd,
        replies_fd: RawFd,
        left: bool,
        tick: extern "C" fn(*mut c_void, bool, u8) -> i32,
        context: *mut c_void,
    ) -> i32;
}

pub fn access(prompt: bool) -> bool {
    unsafe { ks_access(prompt) }
}

pub fn can_capture() -> bool {
    unsafe { ks_can_capture() }
}

fn command(destination: &str) -> Command {
    script_command(destination, include_str!("../receiver.py"), false)
}

fn script_command(destination: &str, payload: &str, compress: bool) -> Command {
    let mut ssh = Command::new("/usr/bin/ssh");
    if compress {
        ssh.arg("-C");
    }
    // Only the bundled script is interpreted by a remote shell. The destination
    // is a validated argv element and never becomes part of the command.
    let script = format!("{}\n{payload}", include_str!("../desktop.py")).replace('\'', "'\\''");
    ssh.args([
        "-T",
        "-a",
        "-x",
        "-S",
        "none",
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oClearAllForwardings=yes",
        "-oConnectTimeout=6",
        "-oServerAliveInterval=2",
        "-oServerAliveCountMax=2",
        "--",
        destination,
    ])
    .arg(format!("exec /usr/bin/python3 -I -u -c '{script}'"))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    ssh
}

struct Ssh(Child);
impl Drop for Ssh {
    fn drop(&mut self) {
        // Closing stdin lets the receiver release keys and close both devices.
        for _ in 0..12 {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn nonblocking(fd: RawFd) -> Result<(), &'static str> {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err("无法配置 SSH 通道");
        }
    }
    Ok(())
}

fn receive(out: &mut impl Read) -> Result<Option<u8>, &'static str> {
    let mut byte = [0];
    match out.read(&mut byte) {
        Ok(1) => Ok(Some(byte[0])),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(None),
        _ => Err("SSH 连接中断，已恢复 Mac 控制"),
    }
}

fn ready(byte: u8) -> Result<bool, &'static str> {
    match byte {
        b'R' => Ok(false),
        b'X' => Ok(true),
        b'A' => Err("Ubuntu 用户没有 /dev/uinput 写权限，请按准备步骤授权"),
        b'U' => Err("无法创建虚拟键鼠，请检查 Ubuntu 的 uinput 模块"),
        b'L' => Err("接收端需要 64 位 Ubuntu 系统"),
        _ => Err("接收端响应异常，请检查 SSH 登录脚本是否输出了额外内容"),
    }
}

// P is one byte. B carries a transfer ID and a big-endian vertical fraction.
// An SSH read can end anywhere, even between those two height bytes.
#[derive(Default)]
struct Replies {
    frame: [u8; 4],
    filled: usize,
}

#[derive(Debug, PartialEq)]
enum Reply {
    Heartbeat,
    Return(u8, u16),
}

impl Replies {
    fn push(&mut self, byte: u8) -> Result<Option<Reply>, &'static str> {
        if self.filled == 0 {
            match byte {
                b'P' => return Ok(Some(Reply::Heartbeat)),
                b'B' => (),
                _ => return Err("接收端响应异常，已停止共享"),
            }
        }
        self.frame[self.filled] = byte;
        self.filled += 1;
        if self.filled < self.frame.len() {
            return Ok(None);
        }
        self.filled = 0;
        let [_, id, hi, lo] = self.frame;
        if id == 0 {
            return Err("屏幕切换编号无效，已恢复 Mac 控制");
        }
        Ok(Some(Reply::Return(id, u16::from_be_bytes([hi, lo]))))
    }
}

impl Reply {
    fn return_level(&self, remote: bool, transfer: u8) -> Option<u16> {
        match self {
            Self::Return(id, level) if remote && *id == transfer => Some(*level),
            _ => None,
        }
    }
}

struct Link<'a> {
    input: ChildStdin,
    replies: Replies,
    output: ChildStdout,
    cancel: &'a AtomicBool,
    state: &'a State,
    phase: Phase,
    last_sent: Instant,
    last_reply: Instant,
    error: Option<&'static str>,
}

impl Link<'_> {
    fn poll(&mut self, remote: bool, transfer: u8) -> Result<Option<u16>, &'static str> {
        let phase = if remote { Phase::Remote } else { Phase::Local };
        if phase != self.phase {
            self.state.update(phase, None);
            self.phase = phase;
        }
        if self.last_reply.elapsed() > Duration::from_secs(2) {
            return Err("Ubuntu 响应超时，已恢复 Mac 控制");
        }
        // Bound work per tick so the event loop cannot be starved by a bad receiver.
        for _ in 0..8 {
            let Some(byte) = receive(&mut self.output)? else {
                break;
            };
            if let Some(reply) = self.replies.push(byte)? {
                if reply == Reply::Heartbeat {
                    self.last_reply = Instant::now();
                } else if let Some(level) = reply.return_level(remote, transfer) {
                    return Ok(Some(level));
                }
            }
        }
        if self.last_sent.elapsed() >= Duration::from_millis(450) {
            self.input
                .write_all(b"p\n")
                .map_err(|_| "输入通道中断，已停止共享")?;
            self.last_sent = Instant::now();
        }
        Ok(None)
    }
}

extern "C" fn tick(context: *mut c_void, remote: bool, transfer: u8) -> i32 {
    // ks_run calls this synchronously on the owning thread and never stores context.
    let link = unsafe { &mut *context.cast::<Link>() };
    if link.cancel.load(Ordering::Acquire) {
        return 0;
    }
    match link.poll(remote, transfer) {
        Ok(Some(level)) => return 3 + i32::from(level),
        Ok(None) => (),
        Err(error) => {
            link.error = Some(error);
            return 0;
        }
    }
    if !remote && std::mem::take(&mut link.state.current.lock().unwrap().switch_requested) {
        return 2;
    }
    1
}

pub fn session(target: Target, state: &State, cancel: &AtomicBool) -> Result<(), &'static str> {
    let mut child = Ssh(command(&target.destination)
        .spawn()
        .map_err(|_| "无法启动系统 SSH")?);
    let input = child.0.stdin.take().unwrap();
    let mut output = child.0.stdout.take().unwrap();
    nonblocking(input.as_raw_fd())?;
    nonblocking(output.as_raw_fd())?;
    let start = Instant::now();
    let bidirectional = loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(12) {
            return Err("连接超时，请检查 Ubuntu 地址与 SSH 服务");
        }
        if let Some(byte) = receive(&mut output)
            .map_err(|_| "连接失败，请检查 SSH 免密登录、主机指纹和 Ubuntu Python 3")?
        {
            break ready(byte)?;
        }
        thread::sleep(Duration::from_millis(30));
    };
    state.current.lock().unwrap().bidirectional = bidirectional;
    let mut link = Link {
        input,
        replies: Replies::default(),
        output,
        cancel,
        state,
        phase: Phase::Connecting,
        last_sent: Instant::now(),
        last_reply: Instant::now(),
        error: None,
    };
    let stop_clipboard = AtomicBool::new(false);
    let code = thread::scope(|scope| {
        scope.spawn(|| clipboard::supervise(&target.destination, state, &stop_clipboard, cancel));
        let result = unsafe {
            ks_run(
                link.input.as_raw_fd(),
                link.output.as_raw_fd(),
                target.edge == Edge::Left,
                tick,
                (&mut link as *mut Link).cast(),
            )
        };
        stop_clipboard.store(true, Ordering::Release);
        result
    });
    if let Some(error) = link.error {
        return Err(error);
    }
    if code == 1 {
        state.current.lock().unwrap().verified = Some((access(false), false));
    }
    capture_result(code)
}

// Keep in sync with CaptureError in capture.c. Do not expose event data.
fn capture_result(code: i32) -> Result<(), &'static str> {
    match code {
        0 => Ok(()),
        1 => Err("切换时 macOS 拒绝接管键盘或鼠标，请重新检查辅助功能权限"),
        2 => Err("无法读取 Mac 的图形会话，请在本机登录桌面后重试"),
        3 => Err("Mac 已锁屏，请解锁后重新连接"),
        4 => Err("Mac 正在使用安全输入，请退出密码输入框后重新连接"),
        5 => Err("Mac 键鼠监听超时，已恢复本机控制，请重新连接"),
        6 => Err("macOS 已停用键鼠监听，已恢复本机控制，请重新连接"),
        7 => Err("SSH 输入管道已关闭，请检查 Ubuntu 接收进程并重新连接"),
        8 => Err("SSH 输入管道已满，请检查网络延迟并重新连接"),
        9 => Err("无法启动 Mac 键鼠事件循环，请重启应用"),
        10 => Err("Mac 当前用户的桌面不在前台，请切回后重试"),
        11 => Err("切换时有按键或鼠标键未松开，请松开后重试"),
        _ => Err("Mac 键鼠组件异常退出，请重启应用"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_destination_and_fixed_receiver() {
        let cmd = command("local-test");
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.contains(&"-oStrictHostKeyChecking=yes"));
        assert!(args.contains(&"-oBatchMode=yes"));
        assert!(!args.contains(&"-C"));
        let clipboard = script_command("local-test", include_str!("../clipboard.py"), true);
        assert!(clipboard.get_args().any(|s| s == "-C"));
        assert_eq!(&args[args.len() - 3..args.len() - 1], ["--", "local-test"]);
        let script = args.last().unwrap();
        assert!(!script.contains("local-test"));
        // Running the quoted payload locally should only emit the unsupported OS byte.
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"L");
    }

    #[test]
    fn accepts_only_ready_handshake() {
        for byte in 0..=255 {
            assert_eq!(ready(byte).is_ok(), matches!(byte, b'R' | b'X'))
        }
        assert!(receive(&mut &b""[..]).is_err());
        assert_eq!(receive(&mut &b"P"[..]), Ok(Some(b'P')));
    }

    #[test]
    fn return_frames_survive_fragmentation_and_ignore_previous_transfers() {
        assert_eq!(ready(b'R'), Ok(false));
        assert_eq!(ready(b'X'), Ok(true));
        let mut stream = Replies::default();
        for byte in *b"BPB" {
            assert_eq!(stream.push(byte), Ok(None));
        }
        let reply = stream.push(b'P').unwrap().unwrap();
        assert_eq!(reply.return_level(true, b'P'), Some(0x4250));
        assert_eq!(reply.return_level(true, 1), None);
        assert_eq!(reply.return_level(false, b'P'), None);
        assert_eq!(stream.push(b'P'), Ok(Some(Reply::Heartbeat)));
        assert!(stream.push(b'Z').is_err());
    }

    #[test]
    fn capture_errors_distinguish_session_tap_and_pipe_failures() {
        assert_eq!(capture_result(0), Ok(()));
        let fallback = capture_result(-1).unwrap_err();
        let mut messages = std::collections::HashSet::new();
        for code in 1..=11 {
            let message = capture_result(code).unwrap_err();
            assert_ne!(message, fallback);
            assert!(messages.insert(message));
        }
    }
}
