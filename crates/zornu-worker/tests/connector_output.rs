use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Barrier,
};
use tempfile::{TempDir, tempdir};
use zornu_core::project_files::ProjectOutput;
use zornu_types::{AssetManifest, ConnectorReceipt};
use zornu_worker::{WorkerError, sandbox};

struct Fixture {
    _temp: TempDir,
    project: PathBuf,
    library: PathBuf,
    package: PathBuf,
    marker: PathBuf,
    asset: AssetManifest,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let library = project.join("Library Data").join("Active Assets");
        fs::create_dir_all(&library).unwrap();
        let marker = temp.path().join("connector-started");
        let package = temp.path().join("pkg");
        fs::create_dir_all(package.join("files")).unwrap();
        fs::write(
            package.join("files/render.cjs"),
            r#"
const fs = require('node:fs');
const { marker } = JSON.parse(fs.readFileSync(0, 'utf8'));
fs.writeFileSync(marker, process.cwd());
fs.writeFileSync(process.env.ZORNU_OUTPUT_PATH, 'fixture output');
"#,
        )
        .unwrap();
        let asset = serde_json::from_value(serde_json::json!({
            "id":"fixture","version":"1.0.0","name":"connector","role":"generator","form":"connector",
            "category":"声音与文字","modality":"audio","tags":[],"summary":"test",
            "params":{"marker":{"type":"string","default":""}},
            "execution":{"driver":"node_script","entry":"files/render.cjs","timeout_sec":10},"files":[]
        })).unwrap();
        Self {
            _temp: temp,
            project,
            library,
            package,
            marker,
            asset,
        }
    }

    async fn run(&self, output: &str) -> zornu_worker::Result<ConnectorReceipt> {
        sandbox::call_in(
            &self.library,
            &self.package,
            &self.asset,
            &self.project,
            BTreeMap::from([("marker".into(), self.marker.to_str().unwrap().into())]),
            &output.parse().unwrap(),
            BTreeMap::new(),
        )
        .await
    }
}

#[cfg(windows)]
fn short_name(path: &Path) -> Option<String> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let size = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    assert_ne!(size, 0, "{}", io::Error::last_os_error());
    let mut out = vec![0; size as usize];
    let len = unsafe { GetShortPathNameW(wide.as_ptr(), out.as_mut_ptr(), size) };
    assert!(len > 0 && len < size, "{}", io::Error::last_os_error());
    let short = PathBuf::from(std::ffi::OsString::from_wide(&out[..len as usize]));
    let short = short.file_name().unwrap();
    (!short.eq_ignore_ascii_case(path.file_name().unwrap()))
        .then(|| short.to_str().unwrap().to_owned())
}

#[tokio::test]
async fn protected_paths_are_rejected_before_directory_creation_or_connector_execution() {
    let fixture = Fixture::new();
    let project = &fixture.project;
    fs::create_dir(project.join(".zornu")).unwrap();
    fs::create_dir_all(project.join("raw/.git")).unwrap();
    let mirror = project.join("mirror");
    #[cfg(unix)]
    std::os::unix::fs::symlink(project.join("raw"), &mirror).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&mirror)
            .arg(project.join("raw"))
            .status()
            .unwrap()
            .success()
    );
    fs::write(project.join("zornu.json"), b"project fixture").unwrap();
    fs::write(fixture.library.join("index"), b"library fixture").unwrap();
    let paths = [
        "mirror/new/clip.wav",
        ".GiT/new/clip.wav",
        "untouched/.GiT/new/clip.wav",
        "raw/.git/new/clip.wav",
        ".ZoRnu/new/clip.wav",
        "ZORNU.JSON",
        "zornu.json/new/clip.wav",
        "Library Data/Active Assets/new/clip.wav",
        "Library Data",
        "folder/",
    ];
    for path in paths {
        assert!(
            matches!(fixture.run(path).await, Err(WorkerError::Workspace)),
            "{path}"
        );
    }
    #[cfg(windows)]
    {
        assert!(matches!(
            fixture.run("library DATA/active ASSETS/new/clip.wav").await,
            Err(WorkerError::Workspace)
        ));
        let mut count = 0;
        for (base, child, suffix) in [
            ("", ".zornu", "/new/clip.wav"),
            ("raw", ".git", "/new/clip.wav"),
            ("", "zornu.json", ""),
            ("Library Data", "Active Assets", "/new/clip.wav"),
        ] {
            if let Some(short) = short_name(&project.join(base).join(child)) {
                let relative = Path::new(base).join(format!("{short}{suffix}"));
                let relative = relative.to_str().unwrap();
                assert!(
                    matches!(fixture.run(relative).await, Err(WorkerError::Workspace)),
                    "{relative}"
                );
                count += 1;
            }
        }
        println!("checked {count} filesystem-provided short names");
    }
    assert!(!fixture.marker.exists());
    for missing in [
        "untouched",
        "raw/new",
        ".zornu/new",
        "raw/.git/new",
        "Library Data/Active Assets/new",
        "folder",
    ] {
        assert!(!project.join(missing).exists(), "{missing}");
    }
    assert_eq!(
        fs::read(project.join("zornu.json")).unwrap(),
        b"project fixture"
    );
    assert_eq!(
        fs::read(fixture.library.join("index")).unwrap(),
        b"library fixture"
    );
    // Only the root control directory is reserved.
    let dest = "raw/.zornu/output.wav";
    assert_eq!(fixture.run(dest).await.unwrap().output.as_str(), dest);
    assert_eq!(fs::read(project.join(dest)).unwrap(), b"fixture output");
    let stage = fs::read_to_string(&fixture.marker).unwrap();
    assert!(!Path::new(&stage).exists());
    fs::remove_file(&fixture.marker).unwrap();
    assert!(
        matches!(fixture.run(dest).await, Err(WorkerError::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists)
    );
    assert!(!fixture.marker.exists());
    assert_eq!(fs::read(project.join(dest)).unwrap(), b"fixture output");
}

#[test]
fn no_replace_publication_cleans_interrupted_writes_and_the_concurrent_loser() {
    struct InterruptedSource;
    impl Read for InterruptedSource {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("fixture source closed"))
        }
    }

    let project = tempdir().unwrap();
    let library = project.path().join("store");
    let dest = "exports/render.wav".parse().unwrap();
    let open = || ProjectOutput::open(project.path(), &library, &dest).unwrap();
    let output = project.path().join("exports");
    let target = output.join("render.wav");
    let mut partial = b"partial bytes".as_slice().chain(InterruptedSource);
    assert!(open().publish(&mut partial).is_err());
    assert_eq!(fs::read_dir(&output).unwrap().count(), 0);

    // Both calls have already observed the same vacant name when the publishers race.
    let competitors = [
        (open(), b"first data".as_slice()),
        (open(), b"second data".as_slice()),
    ];
    let barrier = Barrier::new(competitors.len());
    let results = std::thread::scope(|scope| {
        competitors
            .map(|(out, bytes)| {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    let mut source = bytes;
                    (bytes, out.publish(&mut source))
                })
            })
            .map(|thread| thread.join().unwrap())
    });
    let bytes = fs::read(&target).unwrap();
    let mut wins = 0;
    for (expected, result) in results {
        match result {
            Ok(()) => {
                wins += 1;
                assert_eq!(bytes, expected);
            }
            Err(err) => assert_eq!(err.kind(), io::ErrorKind::AlreadyExists),
        }
    }
    assert_eq!(wins, 1);
    let occupied = "exports/occupied".parse().unwrap();
    let late = ProjectOutput::open(project.path(), &library, &occupied).unwrap();
    fs::create_dir(output.join("occupied")).unwrap();
    let keep = output.join("occupied/keep");
    fs::write(&keep, b"directory contents").unwrap();
    assert!(late.publish(&mut b"fixture".as_slice()).is_err());
    assert_eq!(fs::read(&keep).unwrap(), b"directory contents");
    let mut files: Vec<_> = fs::read_dir(&output)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["occupied", "render.wav"]);
}
