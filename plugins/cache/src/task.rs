//! Cooperative cancellation for directory walks and bounded waits for cache CLIs.
use std::{
    io::{Read, Seek},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Task {
    cancelled: AtomicBool,
}

impl Task {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("操作已取消".into());
        }
        Ok(())
    }

    pub fn run(&self, program: &Path, args: &[&str]) -> Result<String, String> {
        let seconds = if args.contains(&"prune") { 120 } else { 10 };
        self.run_until(program, args, Duration::from_secs(seconds))
    }

    fn run_until(
        &self,
        program: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<String, String> {
        self.check()?;
        // File-backed streams avoid full pipes and waiting on inherited handles.
        let stdout = tempfile::tempfile().map_err(|e| e.to_string())?;
        let stderr = tempfile::tempfile().map_err(|e| e.to_string())?;
        let mut command = Command::new(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .args(args)
            .stdin(Stdio::null())
            .stdout(stdout.try_clone().map_err(|e| e.to_string())?)
            .stderr(stderr.try_clone().map_err(|e| e.to_string())?)
            .spawn()
            .map_err(|e| format!("{} 执行失败：{e}", program.display()))?;
        let start = Instant::now();
        let status = loop {
            let check = match child.try_wait() {
                Ok(Some(status)) => break status,
                Err(e) => Err(e.to_string()),
                Ok(None) if start.elapsed() >= timeout => {
                    Err(format!("{} 执行超时", program.display()))
                }
                Ok(None) => self.check(),
            };
            if let Err(err) = check {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
            thread::sleep(Duration::from_millis(50));
        };
        let mut file = if status.success() { stdout } else { stderr };
        file.rewind().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let output = String::from_utf8_lossy(&bytes);
        if !status.success() {
            return Err(if output.trim().is_empty() {
                format!("{} 退出码 {status}", program.display())
            } else {
                output.trim().to_owned()
            });
        }
        Ok(output.into_owned())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn command_timeout_and_cancellation_are_bounded() {
        let task = Task::default();
        let start = Instant::now();
        let err = task
            .run_until(Path::new("/bin/sleep"), &["10"], Duration::from_millis(70))
            .unwrap_err();
        assert!(err.contains("超时"));
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(70));
                task.cancel()
            });
            let err = task.run(Path::new("/bin/sleep"), &["10"]).unwrap_err();
            assert!(err.contains("已取消"));
        });
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
