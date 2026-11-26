use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tempfile::tempdir;
use zeroize::Zeroizing;
use zornu_types::{AssetManifest, EntryState, ProjectEntry};
use zornu_worker::{launcher::Launcher, sandbox};

#[test]
fn archive_runtime_probe_discovers_the_host_node() {
    // The repository's CI installs Node on every supported OS.
    let actual = zornu_worker::runtime::probe().unwrap();
    let expected = std::process::Command::new("node")
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        actual["node"].to_string(),
        String::from_utf8(expected.stdout)
            .unwrap()
            .trim()
            .trim_start_matches('v')
    );
}

fn connector(root: &Path, script: &str) -> AssetManifest {
    fs::create_dir_all(root.join("files")).unwrap();
    fs::write(root.join("files/run.cjs"), script).unwrap();
    serde_json::from_value(serde_json::json!({
       "id":"fixture","version":"1.0.0","name":"connector","role":"generator","form":"connector",
       "category":"声音与文字","modality":"audio","tags":[],"summary":"test",
       "params":{"mode":{"type":"string","default":"render"},"dir":{"type":"string","default":""}},
       "execution":{"driver":"node_script","entry":"files/run.cjs","timeout_sec":20},"files":[]
    }))
    .unwrap()
}

#[tokio::test]
async fn connector_redacts_split_streams_and_publishes_only_clean_output() {
    let tmp = tempdir().unwrap();
    let package = tmp.path().join("pkg");
    let project = tmp.path().join("project");
    fs::create_dir(&project).unwrap();
    let asset = connector(
        &package,
        r#"
const fs=require('node:fs');
const {mode}=JSON.parse(fs.readFileSync(0,'utf8'));
const key=process.env.ZORNU_CRED_KEY;
process.stdout.write(key.slice(0,5)); process.stderr.write(key.slice(0,2));
setTimeout(()=>{
  process.stdout.write(key.slice(5));process.stderr.write(key.slice(2));
  if(mode==='fail'){process.exitCode=4;return;}
  fs.writeFileSync(process.env.ZORNU_OUTPUT_PATH,mode==='bad-output'?key:'media');
},30);
"#,
    );
    let dest = "audio/test.wav".parse().unwrap();
    let token = "synthetic-connector-79-cross-chunk";
    let secrets = || BTreeMap::from([("ZORNU_CRED_KEY".into(), Zeroizing::new(token.to_owned()))]);
    let receipt = sandbox::call(
        &package,
        &asset,
        &project,
        BTreeMap::new(),
        &dest,
        secrets(),
    )
    .await
    .unwrap();
    assert_eq!(receipt.stdout, "[REDACTED]");
    assert_eq!(receipt.stderr, "[REDACTED]");
    assert_eq!(fs::read(project.join(dest.as_str())).unwrap(), b"media");
    for mode in ["fail", "bad-output"] {
        let output = format!("{mode}.wav").parse().unwrap();
        let err = sandbox::call(
            &package,
            &asset,
            &project,
            BTreeMap::from([("mode".into(), mode.into())]),
            &output,
            secrets(),
        )
        .await
        .unwrap_err();
        assert!(!err.to_string().contains(token));
        assert!(!project.join(output.as_str()).exists());
    }
}

const TREE: &str = r#"
const fs=require('node:fs'),p=require('node:path'),{spawn}=require('node:child_process');
const base=process.argv[2]||JSON.parse(fs.readFileSync(0,'utf8')).dir;
const n=Number(process.argv[3]||0);
fs.writeFileSync(p.join(base,'pid'+n),String(process.pid));
if(n<2) spawn(process.execPath,[__filename,base,String(n+1)],{stdio:'ignore',windowsHide:true});
setInterval(()=>{},1000);
"#;

async fn pids(dir: &Path) -> Vec<u32> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let ids: Option<Vec<_>> = (0..3)
                .map(|n| {
                    fs::read_to_string(dir.join(format!("pid{n}")))
                        .ok()?
                        .parse()
                        .ok()
                })
                .collect();
            if let Some(ids) = ids {
                return ids;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .expect("fixture descendants did not start")
}

#[cfg(windows)]
fn alive(id: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
    if handle.is_null() {
        return false;
    }
    let mut code = 0;
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
    unsafe { CloseHandle(handle) };
    ok != 0 && code == 259
}
#[cfg(unix)]
fn alive(id: u32) -> bool {
    rustix::process::test_kill_process(rustix::process::Pid::from_raw(id as i32).unwrap()).is_ok()
}

fn assert_cleaned(operation: &str, start: Instant, ids: &[u32]) {
    while ids.iter().copied().any(alive) && start.elapsed() < Duration::from_millis(100) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let elapsed = start.elapsed();
    assert!(
        ids.iter().copied().all(|id| !alive(id)) && elapsed <= Duration::from_millis(100),
        "process tree still present after {:?}: {:?}",
        start.elapsed(),
        ids
    );
    println!("{operation}: all three generations stopped in {elapsed:?}");
}

#[tokio::test]
async fn cancelled_connector_and_stopped_entry_remove_three_generations() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let package = temp.path().join("pkg");
    let logs = project.join("connector-ids");
    fs::create_dir_all(&logs).unwrap();
    let asset = connector(&package, TREE);
    let file = package.join("files/run.cjs");
    let work = project.clone();
    let arg = BTreeMap::from([("dir".into(), logs.display().to_string().into())]);
    let transport = tokio::spawn(async move {
        sandbox::call(
            &package,
            &asset,
            &work,
            arg,
            &"audio.wav".parse().unwrap(),
            BTreeMap::new(),
        )
        .await
    });
    let ids = pids(&logs).await;
    let start = Instant::now();
    transport.abort();
    let _ = transport.await;
    assert_cleaned("connector cancellation", start, &ids);

    let ui_logs = project.join("entry-ids");
    fs::create_dir(&ui_logs).unwrap();
    let launcher = Launcher::default();
    let entry = ProjectEntry::Command {
        id: "demo".into(),
        label: "demo".into(),
        command: format!("node \"{}\" \"{}\"", file.display(), ui_logs.display()),
        url: None,
    };
    assert_eq!(
        launcher.launch("movie", &project, &entry).unwrap().state,
        EntryState::Running
    );
    let ids = pids(&ui_logs).await;
    let start = Instant::now();
    assert_eq!(
        launcher.stop("movie", "demo").unwrap().state,
        EntryState::Stopped
    );
    assert_cleaned("entry stop", start, &ids);
}
