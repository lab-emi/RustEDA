// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    error::{Error, Result},
    process::{ProcessLimits, ProcessReceipt},
};
use std::path::Path;

pub(crate) fn run(
    program: &Path,
    args: &[String],
    cwd: &Path,
    log: &Path,
    limits: &ProcessLimits,
    inherit_environment: bool,
) -> Result<ProcessReceipt> {
    if args.len() > crate::process::MAX_ARGUMENTS
        || args.iter().map(String::len).sum::<usize>() > 1024 * 1024
    {
        return Err(Error::new(
            "DESIGN_COMMAND",
            "tool argument count or size exceeds its bound",
        ));
    }
    #[cfg(target_os = "macos")]
    return macos::run(program, args, cwd, log, limits, inherit_environment);
    #[cfg(not(target_os = "macos"))]
    crate::process::run_with_environment(program, args, cwd, log, limits, inherit_environment)
}

pub(super) fn require_native(path: &Path) -> Result<()> {
    use std::{fs::File, io::Read};
    let mut magic = [0; 4];
    File::open(path)?.read_exact(&mut magic).map_err(|error| {
        Error::new(
            "DESIGN_TOOL_FORMAT",
            format!(
                "cannot read native executable magic at {}: {error}",
                path.display()
            ),
        )
    })?;
    #[cfg(target_os = "macos")]
    let valid = matches!(
        u32::from_be_bytes(magic),
        0xfeedface
            | 0xfeedfacf
            | 0xcefaedfe
            | 0xcffaedfe
            | 0xcafebabe
            | 0xbebafeca
            | 0xcafebabf
            | 0xbfbafeca
    );
    #[cfg(not(target_os = "macos"))]
    let valid = magic == *b"\x7fELF";
    if !valid {
        return Err(Error::new(
            "DESIGN_TOOL_FORMAT",
            format!("tool must be a native executable: {}", path.display()),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
        process::{Command, Stdio},
        sync::atomic::{AtomicBool, AtomicU64, Ordering},
        thread,
        time::{Duration, Instant},
    };

    const POLL: Duration = Duration::from_millis(1);
    const READ_TIMEOUT: Duration = Duration::from_millis(25);

    pub(crate) fn run(
        program: &Path,
        args: &[String],
        cwd: &Path,
        log: &Path,
        limits: &ProcessLimits,
        inherit_environment: bool,
    ) -> Result<ProcessReceipt> {
        fs::create_dir(log)?;
        let stdout = log.join("stdout.log");
        let stderr = log.join("stderr.log");
        let create = |path| OpenOptions::new().write(true).create_new(true).open(path);
        let stdout_file = create(&stdout)?;
        let stderr_file = create(&stderr)?;
        let (out, out_child) = UnixStream::pair()?;
        let (err, err_child) = UnixStream::pair()?;
        out.set_read_timeout(Some(READ_TIMEOUT))?;
        err.set_read_timeout(Some(READ_TIMEOUT))?;
        let start = Instant::now();
        let mut command = Command::new(program);
        if !inherit_environment {
            command.env_clear();
        }
        let mut child = command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(out_child)))
            .stderr(Stdio::from(OwnedFd::from(err_child)))
            .spawn()
            .map_err(|e| Error::new("DESIGN_TOOL_SPAWN", format!("{}: {e}", program.display())))?;
        let done = AtomicBool::new(false);
        let exceeded = AtomicBool::new(false);
        let read_error = AtomicBool::new(false);
        let bytes = AtomicU64::new(0);
        let deadline = Duration::from_secs(limits.timeout_secs);
        let (exit, timed_out) = thread::scope(|scope| {
            let drain = |read, file| {
                let result = capture(read, file, &bytes, &done, &exceeded, limits.max_log_bytes);
                if result.is_err() {
                    read_error.store(true, Ordering::Release);
                }
                result
            };
            let out = scope.spawn(move || drain(out, stdout_file));
            let err = scope.spawn(move || drain(err, stderr_file));
            let status = loop {
                match child.try_wait() {
                    Ok(Some(exit)) => break Ok((exit, false)),
                    Ok(None) => {}
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break Err(error);
                    }
                }
                let timed_out = start.elapsed() >= deadline;
                if timed_out
                    || exceeded.load(Ordering::Acquire)
                    || read_error.load(Ordering::Acquire)
                {
                    let _ = child.kill();
                    break child.wait().map(|status| (status, timed_out));
                }
                thread::sleep(POLL);
            };
            done.store(true, Ordering::Release);
            for reader in [out, err] {
                reader
                    .join()
                    .map_err(|_| Error::new("DESIGN_TOOL_LOG", "log reader failed"))??;
            }
            status.map_err(Error::from)
        })?;
        Ok(ProcessReceipt {
            program: program.to_string_lossy().into_owned(),
            arguments: args.to_vec(),
            elapsed_seconds: start.elapsed().as_secs_f64(),
            peak_rss_kib: None,
            exit_code: exit.code(),
            timed_out,
            log_limit_exceeded: exceeded.load(Ordering::Relaxed),
            stdout,
            stderr,
        })
    }

    fn capture(
        mut pipe: UnixStream,
        file: File,
        bytes: &AtomicU64,
        done: &AtomicBool,
        exceeded: &AtomicBool,
        limit: u64,
    ) -> io::Result<()> {
        let mut writer = io::BufWriter::with_capacity(256 * 1024, file);
        let mut buffer = [0u8; 65536];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    let old = bytes.fetch_add(n as u64, Ordering::AcqRel);
                    let count = n.min(limit.saturating_sub(old) as usize);
                    writer.write_all(&buffer[..count])?;
                    if count != n {
                        exceeded.store(true, Ordering::Release);
                        break;
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if done.load(Ordering::Acquire) {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        writer.flush()
    }
}
