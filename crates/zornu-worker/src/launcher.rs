//! 显式启动注册项目入口；索引器不引用这个执行入口。
use crate::{Result, WorkerError, supervisor::ProcessTree};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use std::{
    collections::HashMap,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use zornu_types::{EntryReceipt, EntryState, ProjectEntry, SafeRelPath};

// These normally start programs, installers, interpreters or shortcut handlers. Other
// document formats keep their system associations, including custom DCC project files.
const LAUNCH_EXTENSIONS: &str = "
    exe com scr pif dll cpl sys ocx msi msp msix msixbundle appx appxbundle appinstaller application
    appref-ms msc reg inf hta
    bat cmd ps1 psm1 psd1 psc1 vbs vbe js jse mjs cjs wsf wsh sct sh bash zsh fish ksh csh tcsh
    command run py pyw pyz rb pl scpt applescript jar jnlp class
    elf so appimage flatpak flatpakref snap deb rpm dylib pkg
    lnk url desktop webloc inetloc fileloc alias scf settingcontent-ms search-ms searchconnector-ms library-ms
";
const APPLICATION_BUNDLES: &str =
    "app action workflow scptd bundle plugin kext xpc saver prefpane mpkg";

fn listed_extension(path: &Path, list: &str) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    // Splitting the last component also catches names consisting solely of ".desktop", etc.
    let bytes = name.as_encoded_bytes();
    bytes.iter().rposition(|&c| c == b'.').is_some_and(|dot| {
        list.split_ascii_whitespace()
            .any(|ext| bytes[dot + 1..].eq_ignore_ascii_case(ext.as_bytes()))
    })
}

fn check_document_name(path: &Path) -> Result<()> {
    if listed_extension(path, LAUNCH_EXTENSIONS)
        || path
            .ancestors()
            .any(|p| listed_extension(p, APPLICATION_BUNDLES))
    {
        return Err(WorkerError::FileEntry);
    }
    Ok(())
}

fn launcher_header(prefix: &[u8]) -> bool {
    // DOS/PE, ELF, Mach-O (thin/fat, both byte orders), and a Windows Shell Link header.
    const SIGNATURES: &[&[u8]] = &[
        b"MZ",
        b"\x7fELF",
        b"\xfe\xed\xfa\xce",
        b"\xce\xfa\xed\xfe",
        b"\xfe\xed\xfa\xcf",
        b"\xcf\xfa\xed\xfe",
        b"\xca\xfe\xba\xbe",
        b"\xbe\xba\xfe\xca",
        b"\xca\xfe\xba\xbf",
        b"\xbf\xba\xfe\xca",
        b"L\0\0\0\x01\x14\x02\0\0\0\0\0\xc0\0\0\0\0\0\0\x46",
    ];
    let text = prefix.strip_prefix(b"\xef\xbb\xbf").unwrap_or(prefix);
    SIGNATURES.iter().any(|magic| prefix.starts_with(magic))
        || text.starts_with(b"#!")
        || text
            .split(|&c| c == b'\n')
            .map(<[u8]>::trim_ascii)
            .find(|line| !line.is_empty() && !line.starts_with(b"#") && !line.starts_with(b";"))
            .is_some_and(|line| {
                line.eq_ignore_ascii_case(b"[Desktop Entry]")
                    || line.eq_ignore_ascii_case(b"[InternetShortcut]")
            })
}

fn document_opener(root: &Path, declared: &SafeRelPath) -> Result<Command> {
    let declared = Path::new(declared.as_str());
    check_document_name(declared)?;
    let root = std::path::absolute(root)?;
    let target = dunce::canonicalize(root.join(declared))?;
    // Registration stored a canonical root. Re-resolving that root here would accept
    // a project directory that has since been replaced with a link to another location.
    let relative = target
        .strip_prefix(&root)
        .map_err(|_| WorkerError::Workspace)?;
    check_document_name(&target)?;

    // The OS opener receives this canonical pathname. Inspect its file in the project
    // capability, reopening without following a swapped final link or blocking on a FIFO.
    let dir = Dir::open_ambient_dir(root, ambient_authority())?;
    if !dir.symlink_metadata(relative)?.is_file() {
        return Err(WorkerError::FileEntry);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = dir.open_with(relative, &options)?.into_std();
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(WorkerError::FileEntry);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Unsuffixed executable names can dispatch directly on Unix. A mount-wide
        // execute mask on .blend, .ts or another named document keeps its association.
        if relative.extension().is_none() && metadata.permissions().mode() & 0o111 != 0 {
            return Err(WorkerError::FileEntry);
        }
    }
    #[cfg(target_os = "macos")]
    {
        use rustix::{fs::fgetxattr, io::Errno};
        // Finder aliases and classic APPL files can carry an ordinary filename.
        let mut info = [0u8; 32];
        match fgetxattr(&file, "com.apple.FinderInfo", &mut info) {
            Ok(n) if n >= 10 && (info[8] & 0x80 != 0 || &info[..4] == b"APPL") => {
                return Err(WorkerError::FileEntry);
            }
            Ok(_) | Err(Errno::NOATTR | Errno::NOTSUP | Errno::OPNOTSUPP) => {}
            Err(err) => return Err(std::io::Error::from(err).into()),
        }
    }
    let mut prefix = Vec::new();
    file.take(4096).read_to_end(&mut prefix)?;
    if launcher_header(&prefix) {
        return Err(WorkerError::FileEntry);
    }

    #[cfg(windows)]
    let mut open = {
        let windows = std::env::var_os("SystemRoot").ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "缺少 Windows 系统目录")
        })?;
        Command::new(Path::new(&windows).join("explorer.exe"))
    };
    #[cfg(target_os = "macos")]
    let mut open = Command::new("/usr/bin/open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut open = Command::new("xdg-open");
    open.arg(target);
    Ok(open)
}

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
        match entry {
            ProjectEntry::File { id, target, .. } => {
                let mut child = document_opener(workspace, target)?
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
                let root = dunce::canonicalize(workspace)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, fs};
    use tempfile::tempdir;

    fn rejected(root: &Path, name: &str) -> WorkerError {
        let target = name.parse().unwrap();
        // If the boundary regresses, fail before the public call can start a desktop app.
        assert!(
            document_opener(root, &target).is_err(),
            "{name} reached the system opener"
        );
        Launcher::default()
            .launch(
                "film",
                root,
                &ProjectEntry::File {
                    id: "scene".into(),
                    label: "scene".into(),
                    target,
                },
            )
            .unwrap_err()
    }

    #[test]
    fn file_entry_prepares_regular_project_documents_without_opening_a_gui() {
        let temp = tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        for (name, contents) in [
            ("scene.BlEnD", "BLENDER-v405"),
            ("scene.ts", "export const scene = {};"),
            ("scene.customproject", "original studio project"),
            ("model.bin", "\0\0\0\0"),
            ("manual.md", "Project manual\n[Desktop Entry]\n"),
        ] {
            let path = root.join(name);
            fs::write(&path, contents).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o777))
                .unwrap();
            let open = document_opener(&root, &name.parse().unwrap()).unwrap();
            assert_eq!(open.get_args().collect::<Vec<&OsStr>>(), [path.as_os_str()]);
        }
        // A private, relative workspace on the current drive also works on Windows.
        let relative = tempfile::tempdir_in(".").unwrap();
        fs::write(relative.path().join("scene.ts"), b"").unwrap();
        let workspace = Path::new(relative.path().file_name().unwrap());
        let open = document_opener(workspace, &"scene.ts".parse().unwrap()).unwrap();
        let expected = dunce::canonicalize(relative.path().join("scene.ts")).unwrap();
        assert_eq!(open.get_args().collect::<Vec<_>>(), [expected.as_os_str()]);
    }

    #[test]
    fn file_entry_rejects_launchers_shortcuts_and_non_documents_at_launch() {
        let temp = tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        // Each file contains only inert bytes or a format marker, never executable code.
        for (name, header) in [
            ("setup.eXe", b"".as_slice()),
            ("render.sh", b""),
            ("run.PS1", b""),
            ("jump.LnK", b""),
            ("visit.URL", b""),
            (".desktop", b""),
            ("darwin.CoMmAnD", b""),
            ("scene.APPIMAGE", b""),
            ("dos.png", b"MZ"),
            ("linux.blend", b"\x7fELF"),
            ("LinuxProgram.bin", b"\x7fELF"),
            ("darwin.ts", b"\xcf\xfa\xed\xfe"),
            ("universal.custom", b"\xca\xfe\xba\xbf"),
            ("script.txt", b"#!"),
            ("shortcut.md", b"; description\r\n[InternetShortcut]\r\n"),
            ("desktop.ts", b"\xef\xbb\xbf# comment\n[Desktop Entry]\n"),
            (
                "windows.custom",
                b"L\0\0\0\x01\x14\x02\0\0\0\0\0\xc0\0\0\0\0\0\0\x46",
            ),
        ] {
            fs::write(root.join(name), header).unwrap();
            assert!(
                matches!(rejected(&root, name), WorkerError::FileEntry),
                "{name}"
            );
        }
        fs::create_dir(root.join("frames.ts")).unwrap();
        fs::create_dir_all(root.join("Viewer.aPp/Contents")).unwrap();
        fs::write(root.join("Viewer.aPp/Contents/scene.ts"), b"").unwrap();
        for name in ["frames.ts", "Viewer.aPp", "Viewer.aPp/Contents/scene.ts"] {
            assert!(
                matches!(rejected(&root, name), WorkerError::FileEntry),
                "{name}"
            );
        }
    }

    #[cfg(unix)]
    fn directory_link(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[cfg(windows)]
    fn directory_link(target: &Path, link: &Path) {
        use std::os::windows::process::CommandExt;
        // Directory junctions work on Windows runners without symlink privileges.
        let status = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command",
            "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ZORNU_LINK -Target $env:ZORNU_TARGET | Out-Null"])
            .env("ZORNU_LINK", link).env("ZORNU_TARGET", target)
            .creation_flags(0x08000000).status().unwrap();
        assert!(status.success());
    }

    #[test]
    fn file_entry_checks_both_declared_and_resolved_link_targets() {
        let temp = tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap().join("project");
        let outside = temp.path().join("outside");
        fs::create_dir_all(root.join("Preview.APP")).unwrap();
        fs::create_dir(root.join("assets")).unwrap();
        fs::create_dir(&outside).unwrap();
        for folder in [&outside, &root.join("assets"), &root.join("Preview.APP")] {
            fs::write(folder.join("scene.blend"), b"BLENDER").unwrap();
        }
        directory_link(&outside, &root.join("linked-out"));
        directory_link(&root.join("Preview.APP"), &root.join("linked-in"));
        directory_link(&root.join("assets"), &root.join("named.APP"));
        assert!(matches!(
            rejected(&root, "linked-out/scene.blend"),
            WorkerError::Workspace
        ));
        assert!(matches!(
            rejected(&root.join("linked-out"), "scene.blend"),
            WorkerError::Workspace
        ));
        assert!(matches!(
            rejected(&root.join("Preview.APP"), "scene.blend"),
            WorkerError::FileEntry
        ));
        for name in ["linked-in/scene.blend", "named.APP/scene.blend"] {
            assert!(matches!(rejected(&root, name), WorkerError::FileEntry));
        }
        #[cfg(unix)]
        {
            fs::write(root.join("inert.cmd"), b"").unwrap();
            std::os::unix::fs::symlink("inert.cmd", root.join("scene.ts")).unwrap();
            assert!(matches!(
                rejected(&root, "scene.ts"),
                WorkerError::FileEntry
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_entry_rejects_unsuffixed_executables_and_special_files() {
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};
        let temp = tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let tool = root.join("helper");
        fs::write(&tool, b"").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        let _socket = UnixListener::bind(root.join("control.ts")).unwrap();
        for name in ["helper", "control.ts"] {
            assert!(matches!(rejected(&root, name), WorkerError::FileEntry));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn file_entry_rejects_finder_alias_metadata_with_a_document_name() {
        use rustix::fs::{XattrFlags, fsetxattr};
        let temp = tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let file = fs::File::create(root.join("scene.ts")).unwrap();
        let mut info = [0; 32];
        info[8] = 0x80;
        fsetxattr(&file, "com.apple.FinderInfo", &info, XattrFlags::empty()).unwrap();
        assert!(matches!(
            rejected(&root, "scene.ts"),
            WorkerError::FileEntry
        ));
    }
}
