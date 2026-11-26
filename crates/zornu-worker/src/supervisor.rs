use crate::{Result, WorkerError, scrubber::Scrubber};
use std::{
    io,
    process::{Child, Command, ExitStatus},
};
use std::{
    io::{Read, Write},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) fn collect(
    mut command: Command,
    input: Vec<u8>,
    scrubber: &Arc<Scrubber>,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
) -> Result<(String, String)> {
    if cancel.load(Ordering::Acquire) {
        return Err(WorkerError::Cancelled);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut tree = ProcessTree::spawn(&mut command)?;
    drop(command);
    let mut stdin = tree.child.stdin.take().expect("piped");
    let stdout = capture(tree.child.stdout.take().expect("piped"), scrubber);
    let stderr = capture(tree.child.stderr.take().expect("piped"), scrubber);
    let writer = thread::spawn(move || stdin.write_all(&input));
    let status = wait(&mut tree, cancel, timeout);
    // 管道可能仍由孙进程持有。回收整棵树后再等待读取线程。
    tree.stop()?;
    let stdout = stdout.join().map_err(|_| WorkerError::Unavailable)??;
    let stderr = stderr.join().map_err(|_| WorkerError::Unavailable)??;
    let status = status?;
    if !status.success() {
        return Err(WorkerError::Failed { status, stderr });
    }
    match writer.join().map_err(|_| WorkerError::Unavailable)? {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => return Err(err.into()),
        _ => {}
    }
    Ok((stdout, stderr))
}

fn capture(
    reader: impl Read + Send + 'static,
    scrubber: &Arc<Scrubber>,
) -> thread::JoinHandle<io::Result<String>> {
    let scrubber = Arc::clone(scrubber);
    thread::spawn(move || scrubber.filtered(reader))
}

fn wait(
    tree: &mut ProcessTree,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
) -> Result<ExitStatus> {
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) || timeout.is_some_and(|t| start.elapsed() >= t) {
            return Err(WorkerError::Cancelled);
        }
        if let Some(status) = tree.child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(4));
    }
}

/// 持有整棵进程树；丢弃调用 Future 或退出服务也会回收它。
pub(crate) struct ProcessTree {
    pub(crate) child: Child,
    group: platform::Group,
    stopped: bool,
}

impl ProcessTree {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        let (child, group) = platform::spawn(command)?;
        Ok(Self {
            child,
            group,
            stopped: false,
        })
    }

    pub(crate) fn stop(&mut self) -> io::Result<ExitStatus> {
        if !self.stopped {
            self.group.terminate()?;
            self.stopped = true;
        }
        self.child.wait()
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        if !self.stopped {
            // Drop 无法返回错误；显式 stop 路径向调用者报告终止错误。
            let _ = self.stop();
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::os::unix::process::CommandExt;

    pub(super) struct Group(Pid);
    pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Group)> {
        let child = command.process_group(0).spawn()?;
        let group = Group(Pid::from_child(&child));
        Ok((child, group))
    }
    impl Group {
        pub(super) fn terminate(&self) -> io::Result<()> {
            match kill_process_group(self.0, Signal::KILL) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
                Err(err) => Err(err.into()),
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        mem::size_of,
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        ptr::null,
    };
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
            },
        },
    };

    pub(super) struct Group(OwnedHandle);

    fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // Each caller hands over a newly-created kernel handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Group)> {
        let job = Group(owned(unsafe { CreateJobObjectW(null(), null()) })?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // The suspended child cannot create grandchildren before it belongs to the job.
        let mut child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        if let Err(err) = job.attach_and_resume(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        Ok((child, job))
    }

    impl Group {
        fn attach_and_resume(&self, child: &Child) -> io::Result<()> {
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
            let mut item = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut available = unsafe { Thread32First(snapshot.as_raw_handle(), &mut item) };
            while available != 0 {
                if item.th32OwnerProcessID == child.id() {
                    let thread =
                        owned(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, item.th32ThreadID) })?;
                    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                        return Err(io::Error::last_os_error());
                    }
                    return Ok(());
                }
                available = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut item) };
            }
            Err(io::Error::other("找不到新进程的挂起线程"))
        }

        pub(super) fn terminate(&self) -> io::Result<()> {
            if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}
