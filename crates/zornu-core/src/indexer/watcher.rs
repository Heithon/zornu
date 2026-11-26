use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use notify_debouncer_mini::{
    Config, DebounceEventResult, Debouncer, new_debouncer_opt,
    notify::{RecommendedWatcher, RecursiveMode},
};
use rusqlite::params;
use zornu_types::ProjectEvent;

use super::record;
use crate::{
    feedback,
    store::{AssetStore, Result, StoreError, plain_directory},
};

enum Signal {
    Files(DebounceEventResult),
    Stop,
}

/// 由服务实例持有。回调接收已提交事件以及项目外部写入的可展示索引错误。
pub struct ProjectWatcher {
    stop: Sender<Signal>,
    thread: Option<JoinHandle<()>>,
}

impl ProjectWatcher {
    pub fn start(home: &Path, on_event: impl Fn(ProjectEvent) + Send + 'static) -> Result<Self> {
        let store = AssetStore::open_in(home)?;
        let cursor =
            store
                .db
                .query_row("SELECT coalesce(max(seq),0) FROM project_events", [], |r| {
                    r.get(0)
                })?;
        let (stop, rx) = mpsc::channel();
        let sender = stop.clone();
        // Batch mode can add a second full timeout. The backend's target is 300 ms.
        let debouncer = new_debouncer_opt(
            Config::default()
                .with_timeout(Duration::from_millis(200))
                .with_batch_mode(false),
            move |res| {
                let _ = sender.send(Signal::Files(res));
            },
        )?;
        let mut monitor = Monitor {
            store,
            debouncer,
            paths: HashMap::new(),
            cursor,
            on_event,
        };
        monitor.reconcile()?;
        let thread = thread::Builder::new()
            .name("zornu-project-index".into())
            .spawn(move || {
                let mut inspection = Instant::now();
                loop {
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                        Ok(Signal::Files(Ok(changes))) => {
                            let mut touched = HashSet::new();
                            for change in changes {
                                let path = change.path;
                                if path
                                    .file_name()
                                    .is_some_and(|name| name.eq_ignore_ascii_case("zornu.json"))
                                    && let Some(root) = path.parent()
                                    && touched.insert(root.to_owned())
                                    && let Some(id) = monitor.paths.get(root).cloned()
                                {
                                    monitor.refresh(root, &id);
                                }
                            }
                        }
                        Ok(Signal::Files(Err(e))) => monitor.report(None, &e),
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    match monitor.emit() {
                        Ok(new_project)
                            if new_project || inspection.elapsed() >= Duration::from_secs(1) =>
                        {
                            if let Err(e) = monitor.reconcile() {
                                monitor.report(None, &e);
                            }
                            inspection = Instant::now();
                        }
                        Ok(_) => {}
                        Err(e) => {
                            monitor.report(None, &e);
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for ProjectWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(Signal::Stop);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("项目监听线程异常退出");
        }
    }
}

struct Monitor<F> {
    store: AssetStore,
    debouncer: Debouncer<RecommendedWatcher>,
    paths: HashMap<PathBuf, String>,
    cursor: i64,
    on_event: F,
}

impl<F: Fn(ProjectEvent)> Monitor<F> {
    fn report(&self, project: Option<&str>, e: &impl std::fmt::Display) {
        (self.on_event)(ProjectEvent::ProjectIndexError {
            project_id: project.map(str::to_owned),
            message: e.to_string(),
        });
    }

    fn emit(&mut self) -> Result<bool> {
        let mut stmt = self
            .store
            .db
            .prepare_cached("SELECT seq,event FROM project_events WHERE seq>?1 ORDER BY seq")?;
        let mut rows = stmt.query([self.cursor])?;
        let mut membership = false;
        while let Some(row) = rows.next()? {
            let event = serde_json::from_str(&row.get::<_, String>(1)?)?;
            if let ProjectEvent::ProjectUpdated { project_id } = &event {
                membership |= !self.paths.values().any(|id| id == project_id);
            }
            self.cursor = row.get(0)?;
            (self.on_event)(event);
        }
        Ok(membership)
    }

    fn reconcile(&mut self) -> Result<()> {
        let rows = self
            .store
            .db
            .prepare_cached("SELECT id,workspace_dir,dir_status='missing' FROM projects")?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    PathBuf::from(r.get::<_, String>(1)?),
                    r.get::<_, bool>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, root, missing) in rows {
            if let Err(e) = self.attach(&root, &id, missing) {
                self.report(Some(&id), &e);
            }
        }
        Ok(())
    }

    fn attach(&mut self, root: &Path, id: &str, missing: bool) -> Result<()> {
        match plain_directory(root) {
            Ok(()) => {}
            Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                if self.paths.remove(root).is_some()
                    && let Err(e) = self.debouncer.watcher().unwatch(root)
                    && !matches!(
                        e.kind,
                        notify_debouncer_mini::notify::ErrorKind::WatchNotFound
                            | notify_debouncer_mini::notify::ErrorKind::PathNotFound
                    )
                {
                    return Err(e.into());
                }
                return self.missing(id);
            }
            Err(e) => return Err(e),
        }
        if !self.paths.contains_key(root) {
            // Folder watches survive an editor's write-to-temporary/rename replacement.
            self.debouncer
                .watcher()
                .watch(root, RecursiveMode::NonRecursive)?;
            self.paths.insert(root.to_owned(), id.to_owned());
            self.refresh(root, id);
        } else if missing || !root.join("zornu.json").try_exists()? {
            self.refresh(root, id);
        }
        Ok(())
    }

    fn refresh(&mut self, root: &Path, id: &str) {
        let update = (|| -> Result<()> {
            let (work, doc) = self.store.project(root)?;
            work.sync(&mut self.store.db, &doc, &[])?;
            feedback::recover(&mut self.store.db, &work, id)
        })();
        if let Err(e) = update {
            if matches!(&e,StoreError::Io(err) if err.kind()==io::ErrorKind::NotFound)
                && root.join("zornu.json").try_exists().is_ok_and(|ok| !ok)
            {
                if let Err(e) = self.missing(id) {
                    self.report(Some(id), &e);
                }
            } else {
                self.report(Some(id), &e);
            }
        }
    }

    fn missing(&mut self, id: &str) -> Result<()> {
        let tx = self.store.db.transaction()?;
        if tx.execute(
            "UPDATE projects SET dir_status='missing' WHERE id=?1 AND dir_status='online'",
            params![id],
        )? > 0
        {
            record(
                &tx,
                &ProjectEvent::ProjectUpdated {
                    project_id: id.to_owned(),
                },
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
