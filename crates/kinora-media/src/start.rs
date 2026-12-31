//! Starting FFmpeg's programs.
//!
//! On Android a new process is a copy of the app until it becomes the program,
//! and now and then the copy waits for a lock that a thread of the app held
//! when it was made. Nobody lets go of it in the copy, and `spawn` waits for
//! the copy, without an end and without a time limit that could help. So a
//! copy that stays a copy is ended, and the program is started again.

use std::io;
use std::process::Output;

use tokio::process::{Child, Command};

/// Start a program, and again when it got stuck on the way.
pub fn spawn(cmd: &mut Command) -> io::Result<Child> {
    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    return watched::spawn(cmd);
    #[cfg(not(any(target_os = "android", all(test, target_os = "linux"))))]
    cmd.spawn()
}

/// Like [`Command::output`], started with [`spawn`].
pub async fn output(cmd: &mut Command) -> io::Result<Output> {
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    spawn(cmd)?.wait_with_output().await
}

#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
mod watched {
    use std::collections::HashSet;
    use std::io;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
    use std::time::Duration;

    use tokio::process::{Child, Command};

    /// A copy usually becomes the program within milliseconds. One that is
    /// seen twice, this long apart, is stuck.
    const LOOK: Duration = Duration::from_secs(3);
    const TRIES: usize = 8;

    /// One start at a time: copies got stuck when a scan started several
    /// programs at once.
    pub(super) static STARTING: Mutex<()> = Mutex::new(());

    /// Copies that were ended: whoever started them has to start again.
    static ENDED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

    pub fn spawn(cmd: &mut Command) -> io::Result<Child> {
        let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        let _open = Open::new();
        for _ in 0..TRIES {
            let (started, watch) = channel::<()>();
            std::thread::Builder::new()
                .name("start-watch".into())
                .spawn(move || end_stuck(&watch))?;
            let child = cmd.spawn();
            drop(started);
            let child = child?;
            let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
            let Some(at) = ended.iter().position(|p| Some(*p) == child.id()) else {
                return Ok(child);
            };
            ended.swap_remove(at);
            tracing::warn!("a program got stuck while starting; starting it again");
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the program does not start",
        ))
    }

    /// While it lasts, this app sees its own processes in /proc. Android hides
    /// an app's processes even from the app, unless they may be dumped, which a
    /// copy inherits and a program that has started does not. Other apps see
    /// none of them either way.
    struct Open(libc::c_int);

    impl Open {
        fn new() -> Self {
            // SAFETY: both only read or set a flag of this process.
            unsafe {
                let before = libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0);
                libc::prctl(libc::PR_SET_DUMPABLE, 1, 0, 0, 0);
                Self(before)
            }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { libc::prctl(libc::PR_SET_DUMPABLE, self.0, 0, 0, 0) };
        }
    }

    /// Until the start is over, end every copy that is still one.
    fn end_stuck(watch: &Receiver<()>) {
        let mut before = HashSet::new();
        while let Err(RecvTimeoutError::Timeout) = watch.recv_timeout(LOOK) {
            let now = copies();
            for pid in now.intersection(&before) {
                let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
                if !ended.contains(pid) {
                    ended.push(*pid);
                    // SAFETY: a signal to a child of ours, which stays a
                    // process until the `spawn` that waits for it goes on.
                    unsafe { libc::kill(*pid as libc::pid_t, libc::SIGKILL) };
                }
            }
            before = now;
        }
    }

    /// Our children that still are our own program, by their command line: a
    /// copy has ours until it becomes the program.
    fn copies() -> HashSet<u32> {
        let own = std::process::id();
        let Ok(program) = std::fs::read("/proc/self/cmdline") else {
            return HashSet::new();
        };
        let Ok(all) = std::fs::read_dir("/proc") else {
            return HashSet::new();
        };
        all.flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|pid| {
                let dir = Path::new("/proc").join(pid.to_string());
                parent(&dir) == Some(own)
                    && std::fs::read(dir.join("cmdline")).is_ok_and(|c| c == program)
            })
            .collect()
    }

    /// The second field after the name, which can hold spaces and brackets.
    fn parent(process: &Path) -> Option<u32> {
        let stat = std::fs::read(process.join("stat")).ok()?;
        let stat = String::from_utf8_lossy(&stat);
        let (_, rest) = stat.rsplit_once(')')?;
        rest.split_whitespace().nth(1)?.parse().ok()
    }
}

/// Tests that simulate a stuck fork hold the shared launcher for up to
/// six seconds. Keep those simulations out of timed preview checks.
#[cfg(all(test, target_os = "linux"))]
pub(crate) static LAUNCH_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    /// `echo`, whose first `stuck` copies wait for ever before they become it.
    fn echo(stuck: u32) -> Command {
        let mut cmd = Command::new("echo");
        cmd.arg("started").kill_on_drop(true);
        // Memory the copies share: what they count is not lost with them.
        // SAFETY: a new mapping, checked below and never unmapped.
        let shared = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                4096,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(shared, libc::MAP_FAILED);
        // SAFETY: it is there for good, aligned, and starts as zero.
        let tries: &'static AtomicU32 = unsafe { &*(shared as *const AtomicU32) };
        // SAFETY: it only counts and waits.
        unsafe {
            cmd.pre_exec(move || {
                if tries.fetch_add(1, Ordering::SeqCst) < stuck {
                    loop {
                        libc::pause();
                    }
                }
                Ok(())
            });
        }
        cmd
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_that_gets_stuck_is_started_again() {
        let _one = LAUNCH_TEST.lock().await;
        // Closed to others in /proc, as an app is on Android.
        {
            // Other tests start programs too.
            let _none_starts = watched::STARTING.lock().unwrap();
            // SAFETY: it only sets a flag of this process.
            assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) }, 0);
        }
        let mut cmd = echo(1);
        let out = tokio::time::timeout(Duration::from_secs(30), output(&mut cmd))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(out.stdout, b"started\n");
        let _none_starts = watched::STARTING.lock().unwrap();
        // SAFETY: it only reads the flag.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE) }, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn others_that_start_meanwhile_are_left_alone() {
        let _one = LAUNCH_TEST.lock().await;
        let mut stuck = echo(1);
        // Runs on while the stuck one is ended.
        let mut long = Command::new("sleep");
        long.arg("8").kill_on_drop(true);
        let began = Instant::now();
        let (b, a) = tokio::join!(output(&mut long), output(&mut stuck));
        assert_eq!(a.unwrap().stdout, b"started\n");
        assert!(b.unwrap().status.success());
        assert!(began.elapsed() >= Duration::from_secs(8));
    }

    #[tokio::test]
    async fn a_program_that_does_not_exist_is_an_error_at_once() {
        let _one = LAUNCH_TEST.lock().await;
        let began = Instant::now();
        let e = output(&mut Command::new("no-such-program-here"))
            .await
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(began.elapsed() < Duration::from_secs(2));
    }
}
