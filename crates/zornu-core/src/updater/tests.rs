use super::*;
use std::{
    collections::HashMap,
    net::{TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};

fn artifact(name: &str, executable: &[u8]) -> Vec<u8> {
    if name.ends_with(".zip") {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("zornu.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(executable).unwrap();
        return zip.finish().unwrap().into_inner();
    }
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(gzip);
    let mut head = tar::Header::new_gnu();
    head.set_size(executable.len() as u64);
    head.set_mode(0o755);
    tar.append_data(&mut head, "zornu", executable).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

struct Mock {
    url: Url,
    alive: Arc<AtomicBool>,
    requests: Arc<AtomicUsize>,
    server: Option<thread::JoinHandle<()>>,
}
impl Mock {
    fn new(bytes: Vec<u8>, hash_matches: bool) -> Self {
        let name = package_name(std::env::consts::OS, std::env::consts::ARCH).unwrap();
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let url = Url::parse(&format!("http://{addr}/latest")).unwrap();
        let hash: String = Sha256::digest(if hash_matches {
            bytes.as_slice()
        } else {
            b"tampered"
        })
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
        let metadata=serde_json::to_vec(&serde_json::json!({"tag_name":"v94.2.0","assets":[
            {"name":name,"browser_download_url":format!("http://{addr}/{name}")},
            {"name":"SHA256SUMS.txt","browser_download_url":format!("http://{addr}/SHA256SUMS.txt")}]})).unwrap();
        let resources = HashMap::from([
            ("/latest".into(), metadata),
            (format!("/{name}"), bytes),
            (
                "/SHA256SUMS.txt".into(),
                format!("{hash}  {name}\n").into_bytes(),
            ),
        ]);
        let requests = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&requests);
        let alive = Arc::new(AtomicBool::new(true));
        let running = Arc::clone(&alive);
        let server = thread::spawn(move || {
            for conn in socket.incoming() {
                let mut conn = conn.unwrap();
                if !running.load(Ordering::Acquire) {
                    break;
                }
                let mut text = String::new();
                use io::BufRead;
                io::BufReader::new(&mut conn).read_line(&mut text).unwrap();
                let path = text.split_whitespace().nth(1).unwrap();
                let bytes = &resources[path];
                count.fetch_add(1, Ordering::SeqCst);
                write!(
                    conn,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                conn.write_all(bytes).unwrap();
            }
        });
        Self {
            url,
            alive,
            requests,
            server: Some(server),
        }
    }
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        let _ = TcpStream::connect(("127.0.0.1", self.url.port().unwrap()));
        self.server.take().unwrap().join().unwrap();
    }
}

#[test]
fn four_release_targets_extract_the_single_expected_executable() {
    let fixtures = [
        ("windows", "x86_64", "zornu-x86_64-pc-windows-msvc.zip"),
        ("macos", "aarch64", "zornu-aarch64-apple-darwin.tar.gz"),
        ("macos", "x86_64", "zornu-x86_64-apple-darwin.tar.gz"),
        ("linux", "x86_64", "zornu-x86_64-unknown-linux-gnu.tar.gz"),
    ];
    for (os, arch, expected) in fixtures {
        assert_eq!(package_name(os, arch).unwrap(), expected);
        let archive = artifact(expected, b"release fixture");
        let mut file = tempfile::tempfile().unwrap();
        extract(expected, &archive, &mut file).unwrap();
        use io::Seek;
        file.rewind().unwrap();
        let mut actual = String::new();
        file.read_to_string(&mut actual).unwrap();
        assert_eq!(actual, "release fixture");
    }
    assert!(package_name("linux", "arm").is_err());
}

#[tokio::test]
async fn explicit_checks_use_fresh_cache_apply_refetches_and_rejects_tampering() {
    let tmp = tempfile::tempdir().unwrap();
    let mock = Mock::new(vec![1, 2, 3], false);
    let updater = Updater::with_source(tmp.path(), mock.url.clone()).unwrap();
    fs::write(tmp.path().join("config.toml"), "check_updates = false\n").unwrap();
    assert_eq!(
        updater.check(true).await.unwrap().state,
        UpdateState::Disabled
    );
    assert_eq!(mock.requests.load(Ordering::SeqCst), 0);
    assert_eq!(
        updater.check(false).await.unwrap().state,
        UpdateState::Available
    );
    let other = Updater::with_source(tmp.path(), mock.url.clone()).unwrap();
    assert_eq!(
        other.check(false).await.unwrap().latest.as_deref(),
        Some("94.2.0")
    );
    assert_eq!(mock.requests.load(Ordering::SeqCst), 1);
    fs::write(
        tmp.path().join("update_cache.json"),
        br#"{"checked_at":0,"latest":"0.0.1"}"#,
    )
    .unwrap();
    assert_eq!(
        other.check(false).await.unwrap().state,
        UpdateState::Available
    );
    assert!(matches!(other.apply().await, Err(UpdateError::Checksum)));
    assert_eq!(
        other.check(false).await.unwrap().state,
        UpdateState::Available
    );
    assert_eq!(mock.requests.load(Ordering::SeqCst), 5);
    drop(mock);
    fs::remove_file(tmp.path().join("update_cache.json")).unwrap();
    assert_eq!(
        updater.check(false).await.unwrap().state,
        UpdateState::Offline
    );
}

#[test]
fn replaces_a_disposable_running_executable() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join(if cfg!(windows) {
        "zornu-update-fixture.exe"
    } else {
        "zornu-update-fixture"
    });
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    #[cfg(windows)]
    let installed = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
    #[cfg(unix)]
    let installed = Path::new("/usr/bin/true");
    let bytes = fs::read(installed).unwrap();
    let name = package_name(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let mock = Mock::new(artifact(name, &bytes), true);
    let mut child = Command::new(&exe);
    child
        .args([
            "--ignored",
            "--exact",
            "updater::tests::replace_inside_temp_copy",
        ])
        .env("ZORNU_TEST_RELEASE_SOURCE", mock.url.as_str())
        .env("ZORNU_TEST_COPY_PATH", &exe)
        .current_dir(tmp.path());
    let other = fs::File::create(tmp.path().join("update.lock")).unwrap();
    other.lock().unwrap();
    assert!(
        child
            .env("ZORNU_TEST_EXPECT_BUSY", "1")
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(mock.requests.load(Ordering::SeqCst), 0);
    drop(other);
    assert!(
        child
            .env_remove("ZORNU_TEST_EXPECT_BUSY")
            .status()
            .unwrap()
            .success()
    );
    // Only the first apply may fetch the release, checksum and archive.
    assert_eq!(mock.requests.load(Ordering::SeqCst), 3);
    assert_eq!(fs::read(&exe).unwrap(), bytes);
    #[cfg(windows)]
    assert_eq!(
        Command::new(&exe)
            .args(["/d", "/c", "exit", "7"])
            .status()
            .unwrap()
            .code(),
        Some(7)
    );
    #[cfg(unix)]
    assert!(Command::new(&exe).status().unwrap().success());

    // A fresh service compares its own running build to the published version.
    let mut restarted = Updater::with_source(tmp.path(), mock.url.clone()).unwrap();
    restarted.current = Version::new(94, 2, 0);
    let status = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(restarted.check(false))
        .unwrap();
    assert_eq!(status.state, UpdateState::Current);
    assert_eq!(status.current, "94.2.0");
}

#[test]
#[ignore = "helper called only inside a private copy of the test executable"]
fn replace_inside_temp_copy() {
    let expected = PathBuf::from(std::env::var_os("ZORNU_TEST_COPY_PATH").expect("test copy path"));
    let exe = dunce::canonicalize(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(exe, dunce::canonicalize(&expected).unwrap());
    assert!(
        exe.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("zornu-update-fixture")
    );
    let source = Url::parse(&std::env::var("ZORNU_TEST_RELEASE_SOURCE").unwrap()).unwrap();
    let home = expected.parent().unwrap();
    let updater = Updater::with_source(home, source).unwrap();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let result = updater.apply().await;
        if std::env::var_os("ZORNU_TEST_EXPECT_BUSY").is_some() {
            assert!(matches!(result, Err(UpdateError::Busy)));
            return;
        }
        let applied = result.unwrap();
        assert_eq!(applied.state, UpdateState::Applied);
        assert_eq!(applied.current, env!("CARGO_PKG_VERSION"));
        assert_eq!(applied.latest.as_deref(), Some("94.2.0"));
        fs::write(home.join("config.toml"), "check_updates = false\n").unwrap();
        assert_eq!(updater.check(false).await.unwrap(), applied);
        assert_eq!(updater.check(true).await.unwrap(), applied);
        assert_eq!(updater.apply().await.unwrap(), applied);
    });
}
