//! 显式启动注册项目入口；索引器不引用这个执行入口。
use crate::{Result, WorkerError, supervisor::ProcessTree};
use std::{
    collections::HashMap,
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use zornu_types::{EntryReceipt, EntryState, ProjectEntry};

#[derive(Default)]
pub struct Launcher {
    active: Mutex<HashMap<(String, String), Running>>,
}

struct Running {
    stop: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<std::io::Result<()>>>,
}

impl Running {
    fn spawn(command: &mut Command) -> Result<Self> {
        let mut tree = ProcessTree::spawn(command)?;
        let (stop, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("zornu-entry".into())
            .spawn(move || {
                while tree.child.try_wait()?.is_none()
                    && matches!(
                        receiver.recv_timeout(Duration::from_millis(30)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    )
                {}
                tree.stop().map(|_| ())
            })?;
        Ok(Self {
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    fn finish(&mut self) -> Result<()> {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| WorkerError::Unavailable)??;
        }
        Ok(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl Launcher {
    pub fn launch(
        &self,
        project_id: &str,
        workspace: &Path,
        entry: &ProjectEntry,
    ) -> Result<EntryReceipt> {
        let root = dunce::canonicalize(workspace)?;
        match entry {
            ProjectEntry::File { id, target, .. } => {
                let file = dunce::canonicalize(root.join(target.as_str()))?;
                if !file.starts_with(&root) {
                    return Err(WorkerError::Workspace);
                }
                // File 由本机图形环境处理，command 只有下方托管分支可以启动。
                #[cfg(windows)]
                let mut open = Command::new("explorer.exe");
                #[cfg(target_os = "macos")]
                let mut open = Command::new("open");
                #[cfg(all(unix, not(target_os = "macos")))]
                let mut open = Command::new("xdg-open");
                let mut child = open
                    .arg(file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                Ok(EntryReceipt {
                    entry_id: id.clone(),
                    state: EntryState::Opened,
                })
            }
            ProjectEntry::Command { id, command, .. } => {
                let key = (project_id.to_owned(), id.clone());
                let mut active = self.active.lock().map_err(|_| WorkerError::Unavailable)?;
                if let Some(running) = active.get(&key)
                    && running
                        .worker
                        .as_ref()
                        .is_some_and(|worker| !worker.is_finished())
                {
                    return Ok(EntryReceipt {
                        entry_id: id.clone(),
                        state: EntryState::Running,
                    });
                }
                if let Some(mut finished) = active.remove(&key) {
                    finished.finish()?;
                }
                #[cfg(windows)]
                let mut shell = {
                    let mut c = Command::new("cmd.exe");
                    use std::os::windows::process::CommandExt;
                    c.args(["/D", "/S", "/C"]).raw_arg(format!("\"{command}\""));
                    c
                };
                #[cfg(unix)]
                let mut shell = {
                    let mut c = Command::new("/bin/sh");
                    c.args(["-c", command]);
                    c
                };
                shell
                    .current_dir(root)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                active.insert(key, Running::spawn(&mut shell)?);
                Ok(EntryReceipt {
                    entry_id: id.clone(),
                    state: EntryState::Running,
                })
            }
        }
    }

    pub fn stop(&self, project_id: &str, entry_id: &str) -> Result<EntryReceipt> {
        let mut active = self.active.lock().map_err(|_| WorkerError::Unavailable)?;
        let key = (project_id.to_owned(), entry_id.to_owned());
        if let Some(mut running) = active.remove(&key) {
            running.finish()?;
        }
        Ok(EntryReceipt {
            entry_id: entry_id.to_owned(),
            state: EntryState::Stopped,
        })
    }
}
