use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GracefulStopKind {
    /// Send `q\n` to stdin (used by ffmpeg to finalize container cleanly).
    FfmpegStdinQ,
    /// Send Ctrl+Break console event on Windows (used by yt-dlp / gallery-dl).
    CtrlBreak,
}

#[cfg(windows)]
struct WinJobHandle {
    handle: isize,
}

#[cfg(windows)]
impl WinJobHandle {
    fn create_kill_on_close() -> CoreResult<Self> {
        use std::ffi::c_void;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(CoreError::Process(format!(
                    "CreateJobObjectW failed: {}",
                    std::io::Error::last_os_error()
                )));
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                windows_sys::Win32::Foundation::CloseHandle(job);
                return Err(CoreError::Process(format!(
                    "SetInformationJobObject failed: {err}"
                )));
            }

            Ok(Self {
                handle: job as isize,
            })
        }
    }

    fn assign_process(&self, raw_proc_handle: *mut std::ffi::c_void) -> CoreResult<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        unsafe {
            let ok = AssignProcessToJobObject(
                self.handle as *mut std::ffi::c_void,
                raw_proc_handle,
            );
            if ok == 0 {
                return Err(CoreError::Process(format!(
                    "AssignProcessToJobObject failed: {}",
                    std::io::Error::last_os_error()
                )));
            }
        }
        Ok(())
    }

    fn terminate(&self, exit_code: u32) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        unsafe {
            TerminateJobObject(self.handle as *mut std::ffi::c_void, exit_code);
        }
    }
}

#[cfg(windows)]
impl Drop for WinJobHandle {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(
                    self.handle as *mut std::ffi::c_void,
                );
            }
        }
    }
}

// Raw Windows handles are kernel objects safe to send/share across threads.
#[cfg(windows)]
unsafe impl Send for WinJobHandle {}
#[cfg(windows)]
unsafe impl Sync for WinJobHandle {}

#[derive(Clone)]
pub struct ProcessController {
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<Arc<WinJobHandle>>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
}

impl ProcessController {
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn send_graceful_stop(&self, kind: GracefulStopKind) {
        match kind {
            GracefulStopKind::FfmpegStdinQ => {
                let mut guard = self.stdin.lock().await;
                if let Some(stdin) = guard.as_mut() {
                    let _ = stdin.write_all(b"q\n").await;
                    let _ = stdin.flush().await;
                }
            }
            GracefulStopKind::CtrlBreak => {
                #[cfg(windows)]
                {
                    if let Some(pid) = self.pid {
                        use windows_sys::Win32::System::Console::{
                            GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT,
                        };
                        unsafe {
                            let _ = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    let _ = self.pid;
                }
            }
        }
    }

    pub fn force_kill(&self) {
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                job.terminate(1);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = self.pid;
        }
    }
}

pub struct ManagedProcess {
    pub child: Child,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    pub controller: ProcessController,
    #[cfg(windows)]
    _job_keepalive: Option<Arc<WinJobHandle>>,
}

impl ManagedProcess {
    pub async fn take_stdin(&self) -> Option<ChildStdin> {
        self.controller.stdin.lock().await.take()
    }
}

pub fn format_command_line(program: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_arg(program));
    for a in args {
        parts.push(quote_arg(a));
    }
    parts.join(" ")
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        "\"\"".to_string()
    } else if arg.contains([' ', '\t', '"']) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

pub fn spawn_managed_command(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    env_extra: &[(String, String)],
    pipe_stdin: bool,
) -> CoreResult<ManagedProcess> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if pipe_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .kill_on_drop(true);

    // Force UTF-8 I/O across Python-based extractors (yt-dlp, gallery-dl, custom_cli)
    // to prevent CP949 Errno 22 / exit 120 crashes on Windows when printing emojis/CJK.
    cmd.env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8:replace")
        .env("LANG", "C.UTF-8");

    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in env_extra {
        cmd.env(k, v);
    }

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| CoreError::Process(format!("failed to spawn '{program}': {e}")))?;

    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdin = child.stdin.take();
    let stdin_arc = Arc::new(Mutex::new(stdin));

    #[cfg(windows)]
    let job = {
        match WinJobHandle::create_kill_on_close() {
            Ok(j) => {
                if let Some(raw) = child.raw_handle() {
                    if let Err(err) = j.assign_process(raw as *mut std::ffi::c_void) {
                        tracing::warn!("failed to assign child process to job object: {err}");
                    }
                }
                Some(Arc::new(j))
            }
            Err(err) => {
                tracing::warn!("failed to create Windows job object: {err}");
                None
            }
        }
    };

    let controller = ProcessController {
        pid,
        #[cfg(windows)]
        job: job.clone(),
        stdin: stdin_arc,
    };

    Ok(ManagedProcess {
        child,
        stdout,
        stderr,
        controller,
        #[cfg(windows)]
        _job_keepalive: job,
    })
}

/// Reads newline-delimited bytes from a child pipe using `from_utf8_lossy` so
/// stray CP949 / invalid UTF-8 sequences never abort the stream or drop later lines.
pub async fn read_lossy_lines<R, F>(reader: R, mut on_line: F)
where
    R: AsyncRead + Unpin,
    F: FnMut(String),
{
    let mut buf_reader = BufReader::new(reader);
    let mut raw = Vec::with_capacity(512);
    loop {
        raw.clear();
        match buf_reader.read_until(b'\n', &mut raw).await {
            Ok(0) => break,
            Ok(_) => {
                while matches!(raw.last(), Some(b'\n' | b'\r')) {
                    raw.pop();
                }
                let line = String::from_utf8_lossy(&raw).into_owned();
                on_line(line);
            }
            Err(_) => break,
        }
    }
}

/// Reads byte chunks from a child pipe splitting on both `\r` and `\n`,
/// decoding each segment with `from_utf8_lossy` so real-time carriage-return
/// progress updates (e.g. `gallery-dl` stderr) arrive immediately while preserving
/// normal CRLF/LF log lines.
///
/// `on_segment(text, is_live_cr)`:
/// - `is_live_cr == false`: complete line terminated by `\n` (or `\r\n` / EOF).
/// - `is_live_cr == true`: carriage-return overwrite segment or live `\r`-prefixed chunk.
pub async fn read_lossy_cr_lf<R, F>(mut reader: R, mut on_segment: F)
where
    R: AsyncRead + Unpin,
    F: FnMut(String, bool),
{
    use tokio::io::AsyncReadExt;

    let mut buf = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::with_capacity(512);
    let mut saw_cr = false;
    let mut in_cr_line = false;
    let mut last_peeked: Option<Vec<u8>> = None;

    loop {
        match reader.read(&mut buf).await {
            Ok(0) => {
                if !pending.is_empty() {
                    let line = String::from_utf8_lossy(&pending).into_owned();
                    on_segment(line, false);
                    pending.clear();
                }
                break;
            }
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' {
                        if !pending.is_empty() {
                            let line = String::from_utf8_lossy(&pending).into_owned();
                            on_segment(line, false);
                            pending.clear();
                        }
                        saw_cr = false;
                        in_cr_line = false;
                        last_peeked = None;
                    } else if b == b'\r' {
                        if !pending.is_empty() {
                            saw_cr = true;
                        } else {
                            in_cr_line = true;
                        }
                    } else {
                        if saw_cr {
                            if !pending.is_empty()
                                && last_peeked.as_deref() != Some(pending.as_slice())
                            {
                                let seg = String::from_utf8_lossy(&pending).into_owned();
                                on_segment(seg, true);
                            }
                            pending.clear();
                            saw_cr = false;
                            in_cr_line = true;
                            last_peeked = None;
                        }
                        pending.push(b);
                    }
                }

                if (in_cr_line || saw_cr)
                    && !pending.is_empty()
                    && last_peeked.as_deref() != Some(pending.as_slice())
                {
                    let seg = String::from_utf8_lossy(&pending).into_owned();
                    on_segment(seg, true);
                    last_peeked = Some(pending.clone());
                }
            }
            Err(_) => break,
        }
    }
}

/// Collects the entire byte stream from a child pipe using `from_utf8_lossy`.
pub async fn read_lossy_to_string<R>(reader: R) -> String
where
    R: AsyncRead + Unpin,
{
    let mut out = String::new();
    read_lossy_lines(reader, |line| {
        out.push_str(&line);
        out.push('\n');
    })
    .await;
    out
}
