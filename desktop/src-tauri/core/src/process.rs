//! Bounded helpers for the bundled command line tools. Never invoke a shell.
use super::Control;
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

pub fn command(exe: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}
pub fn wait(
    child: &mut Child,
    timeout: Duration,
    abort: impl Fn() -> bool,
) -> io::Result<ExitStatus> {
    let until = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        if abort() || Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn capture(
    cmd: &mut Command,
    input: Vec<u8>,
    seconds: u64,
    max: usize,
    control: &Control,
) -> io::Result<Vec<u8>> {
    if control.stopped() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if !input.is_empty() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let stdout = child.stdout.take().expect("piped output");
    let reader = thread::spawn(move || {
        let mut data = vec![];
        stdout.take(max as u64 + 1).read_to_end(&mut data)?;
        if data.len() > max {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(data)
    });
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    if !wait(&mut child, Duration::from_secs(seconds), || {
        control.stopped()
    })?
    .success()
    {
        return Err(io::Error::other("helper command failed"));
    }
    reader
        .join()
        .map_err(|_| io::Error::other("helper output unavailable"))?
}
