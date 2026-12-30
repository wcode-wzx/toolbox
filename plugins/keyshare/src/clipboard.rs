// The clipboard has its own SSH process. Image transfers must never block the
// event tap, share the input protocol, or delay emergency return to the Mac.
use super::{nonblocking, script_command, Ssh, State};
use crate::Clipboard;
use std::{
    io::{self, ErrorKind, Read, Write},
    os::fd::{AsRawFd, RawFd},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 8 * 1024 * 1024;
const IDLE: [u8; 5] = [b'P', 0, 0, 0, 0];
const NOTICE: [u8; 5] = [b'N', 0, 0, 0, 0];
const LOCAL_CHECK_MS: i32 = 12;
const KEEPALIVE: Duration = Duration::from_secs(2);
type Result<T> = std::result::Result<T, Clipboard>;

extern "C" {
    fn ks_clip_count() -> i64;
    fn ks_clip_read(expected: i64, limit: usize, kind: *mut u8, len: *mut usize) -> *mut u8;
    fn ks_clip_write(expected: i64, kind: u8, data: *const u8, len: usize) -> i64;
}

struct Session<'a> {
    state: &'a State,
    generation: u64,
    stopped: &'a AtomicBool,
    cancelled: &'a AtomicBool,
}

pub(super) fn supervise(
    destination: &str,
    state: &State,
    stopped: &AtomicBool,
    cancelled: &AtomicBool,
) {
    while !stopped.load(Ordering::Acquire) && !cancelled.load(Ordering::Acquire) {
        let generation = {
            let snapshot = state.current.lock().unwrap();
            (snapshot.clipboard == Clipboard::Starting).then_some(snapshot.clipboard_generation)
        };
        if let Some(generation) = generation {
            let session = Session {
                state,
                generation,
                stopped,
                cancelled,
            };
            if let Err(status) = session.sync(destination) {
                let _ = session.publish(status);
            }
        }
        thread::sleep(Duration::from_millis(60));
    }
}

fn frame_length(header: [u8; 5]) -> Result<usize> {
    let len = u32::from_be_bytes(header[1..].try_into().unwrap()) as usize;
    match (header[0], len) {
        (b'P', 0) | (b'T' | b'I', 1..=LIMIT) => Ok(len),
        _ => Err(Clipboard::Failed),
    }
}

fn wait_pipe(fd: RawFd, events: i16, timeout_ms: i32) -> Result<bool> {
    let mut desc = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut desc, 1, timeout_ms) };
    if ready < 0 && io::Error::last_os_error().kind() != ErrorKind::Interrupted {
        return Err(Clipboard::Failed);
    }
    if desc.revents & events != 0 {
        return Ok(true);
    }
    if desc.revents & (libc::POLLNVAL | libc::POLLERR | libc::POLLHUP) != 0 {
        return Err(Clipboard::Failed);
    }
    Ok(false)
}

fn local_frame(count: &mut i64) -> Option<Vec<u8>> {
    let latest = unsafe { ks_clip_count() };
    if latest == *count {
        return None;
    }
    *count = latest;
    let (mut kind, mut len) = (0, 0);
    let bytes = unsafe { ks_clip_read(latest, LIMIT, &mut kind, &mut len) };
    if bytes.is_null() {
        return None;
    }
    let mut data = Vec::with_capacity(5 + len);
    data.push(kind);
    data.extend_from_slice(&(len as u32).to_be_bytes());
    unsafe {
        data.extend_from_slice(std::slice::from_raw_parts(bytes, len));
        libc::free(bytes.cast());
    }
    Some(data)
}

impl Session<'_> {
    fn active(&self) -> Result<()> {
        if self.stopped.load(Ordering::Acquire)
            || self.cancelled.load(Ordering::Acquire)
            || self.state.current.lock().unwrap().clipboard_generation != self.generation
        {
            return Err(Clipboard::Off);
        }
        Ok(())
    }

    fn publish(&self, status: Clipboard) -> Result<()> {
        let mut current = self.state.current.lock().unwrap();
        if current.clipboard_generation != self.generation {
            return Err(Clipboard::Off);
        }
        current.clipboard = status;
        Ok(())
    }

    // Cap both response time and allocation. Check cancellation between partial
    // reads and writes, including when the other side stops consuming the pipe.
    fn transfer(
        &self,
        fd: RawFd,
        events: i16,
        len: usize,
        mut step: impl FnMut(usize) -> io::Result<usize>,
    ) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut offset = 0;
        while offset < len {
            self.active()?;
            if Instant::now() > deadline {
                return Err(Clipboard::Failed);
            }
            match step(offset) {
                Ok(0) => return Err(Clipboard::Failed),
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => (),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    wait_pipe(fd, events, 40)?;
                }
                Err(_) => return Err(Clipboard::Failed),
            }
        }
        Ok(())
    }

    fn sync(&self, destination: &str) -> Result<()> {
        self.active()?;
        let mut ssh = Ssh(
            script_command(destination, include_str!("../clipboard.py"), true)
                .spawn()
                .map_err(|_| Clipboard::Failed)?,
        );
        let mut input = ssh.0.stdin.take().unwrap();
        let mut output = ssh.0.stdout.take().unwrap();
        nonblocking(input.as_raw_fd()).map_err(|_| Clipboard::Failed)?;
        nonblocking(output.as_raw_fd()).map_err(|_| Clipboard::Failed)?;
        let read_fd = output.as_raw_fd();
        let mut read = |buf: &mut [u8]| {
            self.transfer(read_fd, libc::POLLIN, buf.len(), |pos| {
                output.read(&mut buf[pos..])
            })
        };
        let mut ready = [0];
        read(&mut ready)?;
        match ready[0] {
            b'R' => (),
            b'U' => return Err(Clipboard::Unavailable),
            _ => return Err(Clipboard::Failed),
        }
        self.active()?;
        // Only observe copies made after the channel is ready.
        let mut count = unsafe { ks_clip_count() };
        self.publish(Clipboard::On)?;
        let mut last = Instant::now();
        loop {
            self.active()?;
            // A Linux notification wakes this wait immediately. Local probes
            // use only changeCount and generate no SSH traffic when idle.
            let notified = wait_pipe(read_fd, libc::POLLIN, LOCAL_CHECK_MS)?;
            self.active()?;
            let local = local_frame(&mut count);
            if !notified && local.is_none() && last.elapsed() < KEEPALIVE {
                continue;
            }
            let frame = local.as_deref().unwrap_or(&IDLE);
            self.transfer(input.as_raw_fd(), libc::POLLOUT, frame.len(), |pos| {
                input.write(&frame[pos..])
            })?;
            let mut header = [0; 5];
            read(&mut header)?;
            // A notice can precede the reply, including when a Mac copy or
            // heartbeat crossed it in flight. Exactly one may be outstanding.
            if header == NOTICE {
                read(&mut header)?;
            }
            let size = frame_length(header)?;
            if size != 0 {
                if local.is_some() {
                    return Err(Clipboard::Failed);
                }
                let mut bytes = vec![0; size];
                read(&mut bytes)?;
                self.active()?;
                match unsafe { ks_clip_write(count, header[0], bytes.as_ptr(), size) } {
                    -1 => (), // a newer local copy wins
                    -2 => return Err(Clipboard::Failed),
                    written => count = written,
                }
            }
            last = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_wakes_for_notices_without_consuming_the_frame() {
        use std::os::unix::net::UnixStream;
        let (mut sender, mut receiver) = UnixStream::pair().unwrap();
        let fd = receiver.as_raw_fd();
        assert_eq!(wait_pipe(fd, libc::POLLIN, 0), Ok(false));
        sender.write_all(&NOTICE).unwrap();
        assert_eq!(wait_pipe(fd, libc::POLLIN, 100), Ok(true));
        let mut frame = [0; 5];
        receiver.read_exact(&mut frame).unwrap();
        assert_eq!(frame, NOTICE);
        assert_eq!(wait_pipe(fd, libc::POLLIN, 0), Ok(false));
        assert!(frame_length(NOTICE).is_err());
    }

    #[test]
    fn bounds_and_generation_fence() {
        assert_eq!(frame_length(IDLE), Ok(0));
        assert_eq!(frame_length([b'I', 0, 128, 0, 0]), Ok(LIMIT));
        for head in [
            [b'T', 0, 128, 0, 1],
            [b'P', 0, 0, 0, 1],
            [b'I', 0, 0, 0, 0],
            [b'X', 0, 0, 0, 0],
        ] {
            assert_eq!(frame_length(head), Err(Clipboard::Failed));
        }
        let service = crate::Service::new(Default::default());
        let stop = AtomicBool::new(false);
        let old = Session {
            state: &service.state,
            generation: 0,
            stopped: &stop,
            cancelled: &stop,
        };
        old.transfer(-1, libc::POLLIN, 8, |_| Ok(1)).unwrap();
        assert!(old.transfer(-1, libc::POLLIN, 1, |_| Ok(0)).is_err());
        service.disconnect();
        assert!(old.publish(Clipboard::On).is_err());
        assert!(old
            .transfer(-1, libc::POLLIN, 1, |_| panic!("stale write"))
            .is_err());
    }
}
