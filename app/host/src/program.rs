//! Other programs that may be slow, hang or write too much.

use std::io::Read;
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub use patient::{GaveUp, Patient};

/// Everything that a program writes, up to its end. `None` if it is too slow or writes more than `most` bytes.
#[cfg(target_os = "linux")]
pub fn read_all(pipe: std::io::PipeReader, most: u64, until: Instant) -> Option<Vec<u8>> {
    all_of(Patient { pipe, stopped: &|| false, until: Some(until), gave_up: None }, most)
}

/// Windows can't wait for a pipe and a clock at once, so another thread reads. It ends with the program.
#[cfg(not(target_os = "linux"))]
pub fn read_all(pipe: std::io::PipeReader, most: u64, until: Instant) -> Option<Vec<u8>> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || send.send(all_of(pipe, most))).ok()?;
    receive.recv_timeout(until.saturating_duration_since(Instant::now())).ok()?
}

fn all_of(pipe: impl Read, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let came = pipe.take(most).read_to_end(&mut bytes).ok()?;
    u64::try_from(came).is_ok_and(|came| came < most).then_some(bytes)
}

#[cfg(target_os = "linux")]
mod patient {
    use std::io::{self, ErrorKind, Read};
    use std::os::fd::AsFd;
    use std::time::Instant;

    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::io::Errno;

    /// How often we look whether the user wants to stop.
    const LOOK: Timespec = Timespec { tv_sec: 0, tv_nsec: 100_000_000 };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum GaveUp {
        Stopped,
        TooSlow,
    }

    /// Reads the output of a program, but never waits longer than allowed.
    pub struct Patient<'a, P> {
        pub pipe: P,
        pub stopped: &'a dyn Fn() -> bool,
        /// `None` waits as long as it takes.
        pub until: Option<Instant>,
        /// Why reading failed, if it was not the fault of the program.
        pub gave_up: Option<GaveUp>,
    }

    impl<P: Read + AsFd> Read for Patient<'_, P> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            loop {
                if (self.stopped)() {
                    self.gave_up = Some(GaveUp::Stopped);
                } else if self.until.is_some_and(|until| Instant::now() >= until) {
                    self.gave_up = Some(GaveUp::TooSlow);
                }
                if self.gave_up.is_some() {
                    return Err(ErrorKind::TimedOut.into());
                }
                match poll(&mut [PollFd::new(&self.pipe, PollFlags::IN)], Some(&LOOK)) {
                    Ok(0) | Err(Errno::INTR) => {}
                    Ok(_) => return self.pipe.read(buffer),
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}

/// A started program. It never outlives this value for long.
pub struct Running(Option<Child>);

impl Running {
    pub fn new(child: Child) -> Self {
        Running(Some(child))
    }

    #[cfg(target_os = "linux")]
    pub fn child(&mut self) -> Option<&mut Child> {
        self.0.as_mut()
    }

    /// `None` if it still runs after this time.
    pub fn end(&mut self, within: Duration) -> Option<ExitStatus> {
        let until = Instant::now().checked_add(within)?;
        loop {
            match self.0.as_mut()?.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
                _ => return None,
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            // Fails for a program that runs as administrator. That one is our own helper, and
            // it ends when nobody listens any more.
            let _ = child.kill();
        }
        if self.end(Duration::from_millis(200)).is_none() {
            if let Some(mut child) = self.0.take() {
                let _ = std::thread::Builder::new().spawn(move || child.wait());
            }
        }
    }
}
