//! 本机工作台系统设置：无黑框快捷方式（桌面 / 开始菜单）、登录静默自启与 `config.toml` 偏好读写。
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use zornu_types::{DesktopSettings, DesktopSettingsPatch};

#[derive(Default, Deserialize)]
struct StoredConfig {
    check_updates: Option<bool>,
    app_window: Option<bool>,
}

#[derive(Clone)]
struct ShellDirs {
    desktop: PathBuf,
    start_menu: PathBuf,
    startup: PathBuf,
}

static OS_SHELL_DIRS: OnceLock<Option<ShellDirs>> = OnceLock::new();

fn read_stored_config(home: &Path) -> Result<(bool, bool)> {
    match fs::read_to_string(home.join("config.toml")) {
        Ok(raw) => {
            let parsed: StoredConfig = toml::from_str(&raw).context("解析 config.toml 失败")?;
            Ok((
                parsed.check_updates.unwrap_or(true),
                parsed.app_window.unwrap_or(true),
            ))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((true, true)),
        Err(e) => Err(e.into()),
    }
}

fn write_stored_config(home: &Path, check_updates: bool, app_window: bool) -> Result<()> {
    fs::create_dir_all(home)?;
    let path = home.join("config.toml");
    let existing = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut kept = Vec::new();
    for line in existing.lines() {
        let key = line.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
        if key != "check_updates" && key != "app_window" {
            kept.push(line.to_owned());
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    kept.push(format!("check_updates = {check_updates}"));
    kept.push(format!("app_window = {app_window}"));
    let mut out = kept.join("\n");
    out.push('\n');
    let mut tmp = tempfile::NamedTempFile::new_in(home)?;
    io::Write::write_all(&mut tmp, out.as_bytes())?;
    io::Write::flush(&mut tmp)?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn resolve_dirs(override_root: Option<&Path>) -> Result<ShellDirs> {
    let env_sandbox = env::var_os("ZORNU_DESKTOP_SANDBOX")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    if let Some(root) = override_root.or(env_sandbox.as_deref()) {
        let dirs = ShellDirs {
            desktop: root.join("Desktop"),
            start_menu: root.join("StartMenu"),
            startup: root.join("Startup"),
        };
        fs::create_dir_all(&dirs.desktop)?;
        fs::create_dir_all(&dirs.start_menu)?;
        fs::create_dir_all(&dirs.startup)?;
        return Ok(dirs);
    }
    let cached = OS_SHELL_DIRS.get_or_init(detect_os_dirs);
    cached
        .clone()
        .ok_or_else(|| anyhow::anyhow!("无法定位当前系统的用户桌面或启动目录"))
}

#[cfg(windows)]
fn detect_os_dirs() -> Option<ShellDirs> {
    use std::{os::windows::process::CommandExt, process::Command};
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
             Write-Output ([Environment]::GetFolderPath('Desktop')); \
             Write-Output ([Environment]::GetFolderPath('Programs')); \
             Write-Output ([Environment]::GetFolderPath('Startup'))",
        ])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if lines.len() >= 3 {
        return Some(ShellDirs {
            desktop: PathBuf::from(lines[0]),
            start_menu: PathBuf::from(lines[1]),
            startup: PathBuf::from(lines[2]),
        });
    }
    let user = env::home_dir()?;
    let appdata = env::var_os("APPDATA").map(PathBuf::from)?;
    Some(ShellDirs {
        desktop: user.join("Desktop"),
        start_menu: appdata.join(r"Microsoft\Windows\Start Menu\Programs"),
        startup: appdata.join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
    })
}

#[cfg(target_os = "macos")]
fn detect_os_dirs() -> Option<ShellDirs> {
    let home = env::home_dir()?;
    Some(ShellDirs {
        desktop: home.join("Desktop"),
        start_menu: home.join("Applications"),
        startup: home.join("Library/LaunchAgents"),
    })
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn detect_os_dirs() -> Option<ShellDirs> {
    let home = env::home_dir()?;
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Some(ShellDirs {
        desktop: home.join("Desktop"),
        start_menu: data.join("applications"),
        startup: config.join("autostart"),
    })
}

fn entry_paths(dirs: &ShellDirs) -> (PathBuf, PathBuf, PathBuf) {
    #[cfg(windows)]
    {
        (
            dirs.desktop.join("ZORNU.lnk"),
            dirs.start_menu.join("ZORNU.lnk"),
            dirs.startup.join("ZORNU Background Service.vbs"),
        )
    }
    #[cfg(target_os = "macos")]
    {
        (
            dirs.desktop.join("ZORNU.app"),
            dirs.start_menu.join("ZORNU.app"),
            dirs.startup.join("local.zornu.serve.plist"),
        )
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        (
            dirs.desktop.join("zornu-workbench.desktop"),
            dirs.start_menu.join("zornu-workbench.desktop"),
            dirs.startup.join("zornu-serve.desktop"),
        )
    }
}

fn path_exists(path: &Path) -> bool {
    path.exists()
}

fn remove_entry(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn resolve_binary(override_bin: Option<&Path>) -> Result<PathBuf> {
    let exe = match override_bin {
        Some(bin) => bin.to_owned(),
        None => env::current_exe().context("无法获取当前 zornu 可执行文件路径")?,
    };
    Ok(dunce::canonicalize(&exe).unwrap_or(exe))
}

pub(crate) fn status(
    home: &Path,
    port: u16,
    override_root: Option<&Path>,
    override_bin: Option<&Path>,
) -> Result<DesktopSettings> {
    let dirs = resolve_dirs(override_root)?;
    let (desktop_path, menu_path, startup_path) = entry_paths(&dirs);
    let (check_updates, app_window) = read_stored_config(home)?;
    let bin = resolve_binary(override_bin)?;
    Ok(DesktopSettings {
        autostart: path_exists(&startup_path),
        desktop_shortcut: path_exists(&desktop_path),
        start_menu_shortcut: path_exists(&menu_path),
        app_window,
        check_updates,
        binary_path: bin.to_string_lossy().into_owned(),
        data_home: home.to_string_lossy().into_owned(),
        workbench_url: format!("http://127.0.0.1:{port}"),
    })
}

pub(crate) fn apply(
    home: &Path,
    port: u16,
    patch: &DesktopSettingsPatch,
    override_root: Option<&Path>,
    override_bin: Option<&Path>,
) -> Result<DesktopSettings> {
    let dirs = resolve_dirs(override_root)?;
    let (desktop_path, menu_path, startup_path) = entry_paths(&dirs);
    let (cur_updates, cur_app_window) = read_stored_config(home)?;
    let next_updates = patch.check_updates.unwrap_or(cur_updates);
    let next_app_window = patch.app_window.unwrap_or(cur_app_window);
    if patch.check_updates.is_some() || patch.app_window.is_some() {
        write_stored_config(home, next_updates, next_app_window)?;
    }

    let bin = resolve_binary(override_bin)?;
    ensure_launcher_assets(home, &bin, port, next_app_window)?;

    if let Some(enable) = patch.autostart {
        if enable {
            install_autostart(home, &bin, port, &startup_path)?;
        } else {
            remove_entry(&startup_path)?;
        }
    }
    if let Some(enable) = patch.desktop_shortcut {
        if enable {
            install_shortcut(home, &bin, port, next_app_window, &desktop_path)?;
        } else {
            remove_entry(&desktop_path)?;
            #[cfg(windows)]
            let _ = remove_entry(&dirs.desktop.join("ZORNU 工作台.lnk"));
        }
    }
    if let Some(enable) = patch.start_menu_shortcut {
        if enable {
            install_shortcut(home, &bin, port, next_app_window, &menu_path)?;
        } else {
            remove_entry(&menu_path)?;
            #[cfg(windows)]
            let _ = remove_entry(&dirs.start_menu.join("ZORNU 工作台.lnk"));
        }
    }
    // Keep existing macOS/Linux shortcuts synchronized when app_window toggles.
    if patch.app_window.is_some() {
        if patch.desktop_shortcut.is_none() && path_exists(&desktop_path) {
            install_shortcut(home, &bin, port, next_app_window, &desktop_path)?;
        }
        if patch.start_menu_shortcut.is_none() && path_exists(&menu_path) {
            install_shortcut(home, &bin, port, next_app_window, &menu_path)?;
        }
    }

    status(home, port, override_root, override_bin)
}

fn check_no_control_chars(value: &str) -> Result<()> {
    if value.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        bail!("路径包含非法控制字符");
    }
    Ok(())
}

#[cfg(windows)]
fn vbs_quote(raw: &str) -> Result<String> {
    check_no_control_chars(raw)?;
    Ok(format!("\"{}\"", raw.replace('"', "\"\"")))
}

/// 生成 64x64 32-bit BGRA 原生 `.ico` 图标（石墨圆角底 `#1D1E22` + 绛红切角 Z 字标 `#C85A5E`）。
#[cfg(windows)]
fn build_brand_ico() -> Vec<u8> {
    const W: usize = 64;
    const H: usize = 64;
    let xor_len = W * H * 4;
    let and_len = H * (W / 8);
    let dib_len = 40 + xor_len + and_len;
    let mut out = Vec::with_capacity(22 + dib_len);
    // ICONDIR
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY
    out.push(W as u8);
    out.push(H as u8);
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&(dib_len as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(W as i32).to_le_bytes());
    out.extend_from_slice(&((H * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((xor_len + and_len) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);

    // Bottom-up BGRA pixels
    for row in (0..H).rev() {
        let y = row as f32 + 0.5;
        for col in 0..W {
            let x = col as f32 + 0.5;
            // Signed distance to rounded box [3..61] with radius 13
            let qx = (x - 32.0).abs() - 16.0;
            let qy = (y - 32.0).abs() - 16.0;
            let dist = (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - 13.0;
            if dist >= 0.8 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let alpha = ((0.8 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            // Geometric Z glyph inside [17..47, 17..47]
            let in_top = (17.0..=23.5).contains(&y)
                && (18.0..=46.0).contains(&x)
                && (x - 18.0 + y - 17.0 >= 4.0);
            let in_bot = (40.5..=47.0).contains(&y)
                && (18.0..=46.0).contains(&x)
                && (46.0 - x + 47.0 - y >= 4.0);
            // Diagonal from (44, 21) to (20, 43)
            let diag_x = 44.5 - (y - 20.5) * (25.0 / 23.0);
            let in_diag = (20.5..=43.5).contains(&y) && (x - diag_x).abs() <= 3.7;
            // Crimson accent dot at top-right of glyph
            let dot = (x - 44.0).hypot(y - 19.5) <= 3.4;

            let (r, g, b) = if dot || (in_top && x > 36.0) {
                (0xC8, 0x5A, 0x5E)
            } else if in_top || in_bot || in_diag {
                (0xF3, 0xF4, 0xF6)
            } else if dist > -1.4 {
                (0x32, 0x34, 0x3C)
            } else {
                (0x1D, 0x1E, 0x22)
            };
            out.extend_from_slice(&[b, g, r, alpha]);
        }
    }
    out.extend(std::iter::repeat_n(0u8, and_len));
    out
}

#[cfg(windows)]
fn ensure_launcher_assets(home: &Path, bin: &Path, port: u16, app_window: bool) -> Result<()> {
    let dir = home.join("launcher");
    fs::create_dir_all(&dir)?;
    let ico_path = dir.join("zornu.ico");
    if !ico_path.is_file() {
        fs::write(&ico_path, build_brand_ico())?;
    }
    let home_q = vbs_quote(&home.to_string_lossy())?;
    let cmd_str = format!("\"{}\" serve --port {port}", bin.to_string_lossy());
    let cmd_q = vbs_quote(&cmd_str)?;
    let url = format!("http://127.0.0.1:{port}");
    let url_q = vbs_quote(&url)?;
    let prefer_app = if app_window { "True" } else { "False" };

    let bg_vbs = format!(
        "Option Explicit\r\n\
         Dim shell, env, req\r\n\
         Set shell = CreateObject(\"WScript.Shell\")\r\n\
         On Error Resume Next\r\n\
         Set req = CreateObject(\"WinHttp.WinHttpRequest.5.1\")\r\n\
         req.SetTimeouts 400, 400, 400, 400\r\n\
         req.Open \"GET\", {url_q} & \"/api/health\", False\r\n\
         req.Send\r\n\
         If Err.Number = 0 And req.Status = 200 Then WScript.Quit 0\r\n\
         Err.Clear\r\n\
         On Error GoTo 0\r\n\
         Set env = shell.Environment(\"PROCESS\")\r\n\
         env(\"ZORNU_HOME\") = {home_q}\r\n\
         shell.Run {cmd_q}, 0, False\r\n"
    );
    fs::write(dir.join("start-background.vbs"), bg_vbs)?;

    let open_vbs = format!(
        "Option Explicit\r\n\
         Dim shell, fso, env, url, ready, i\r\n\
         Set shell = CreateObject(\"WScript.Shell\")\r\n\
         Set fso = CreateObject(\"Scripting.FileSystemObject\")\r\n\
         url = {url_q}\r\n\
         Function IsHealthy(u)\r\n\
           On Error Resume Next\r\n\
           Dim req\r\n\
           Set req = CreateObject(\"WinHttp.WinHttpRequest.5.1\")\r\n\
           req.SetTimeouts 400, 400, 400, 400\r\n\
           req.Open \"GET\", u & \"/api/health\", False\r\n\
           req.Send\r\n\
           IsHealthy = (Err.Number = 0 And req.Status = 200)\r\n\
           Err.Clear\r\n\
         End Function\r\n\
         ready = IsHealthy(url)\r\n\
         If Not ready Then\r\n\
           Set env = shell.Environment(\"PROCESS\")\r\n\
           env(\"ZORNU_HOME\") = {home_q}\r\n\
           shell.Run {cmd_q}, 0, False\r\n\
           For i = 1 To 25\r\n\
             WScript.Sleep 150\r\n\
             If IsHealthy(url) Then\r\n\
               ready = True\r\n\
               Exit For\r\n\
             End If\r\n\
           Next\r\n\
         End If\r\n\
         Sub OpenWorkbench(u, preferApp)\r\n\
           If preferApp Then\r\n\
             Dim candidates, p\r\n\
             candidates = Array( _\r\n\
               shell.ExpandEnvironmentStrings(\"%ProgramFiles(x86)%\\Microsoft\\Edge\\Application\\msedge.exe\"), _\r\n\
               shell.ExpandEnvironmentStrings(\"%ProgramFiles%\\Microsoft\\Edge\\Application\\msedge.exe\"), _\r\n\
               shell.ExpandEnvironmentStrings(\"%LocalAppData%\\Microsoft\\Edge\\Application\\msedge.exe\"), _\r\n\
               shell.ExpandEnvironmentStrings(\"%ProgramFiles%\\Google\\Chrome\\Application\\chrome.exe\"), _\r\n\
               shell.ExpandEnvironmentStrings(\"%LocalAppData%\\Google\\Chrome\\Application\\chrome.exe\") _\r\n\
             )\r\n\
             For Each p In candidates\r\n\
               If fso.FileExists(p) Then\r\n\
                 shell.Run \"\"\"\" & p & \"\"\" --app=\" & u, 1, False\r\n\
                 Exit Sub\r\n\
               End If\r\n\
             Next\r\n\
           End If\r\n\
           shell.Run u, 1, False\r\n\
         End Sub\r\n\
         OpenWorkbench url, {prefer_app}\r\n"
    );
    fs::write(dir.join("open-zornu.vbs"), open_vbs)?;
    Ok(())
}

#[cfg(windows)]
fn install_autostart(home: &Path, _bin: &Path, _port: u16, startup_path: &Path) -> Result<()> {
    if let Some(parent) = startup_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(
        home.join("launcher").join("start-background.vbs"),
        startup_path,
    )?;
    Ok(())
}

#[cfg(windows)]
fn install_shortcut(
    home: &Path,
    _bin: &Path,
    _port: u16,
    _app_window: bool,
    shortcut_path: &Path,
) -> Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let launcher_dir = home.join("launcher");
    let open_vbs = launcher_dir.join("open-zornu.vbs");
    let ico_path = launcher_dir.join("zornu.ico");
    let sys_root = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let wscript = sys_root.join(r"System32\wscript.exe");

    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$ErrorActionPreference='Stop'; \
             $ws = New-Object -ComObject WScript.Shell; \
             $sc = $ws.CreateShortcut($env:ZORNU_LNK_PATH); \
             $sc.TargetPath = $env:ZORNU_WSCRIPT; \
             $sc.Arguments = '//B //NoLogo \"' + $env:ZORNU_OPEN_VBS + '\"'; \
             $sc.WorkingDirectory = $env:ZORNU_HOME_DIR; \
             $sc.IconLocation = $env:ZORNU_ICO_PATH + ',0'; \
             $sc.Description = 'ZORNU Digital Creation Workbench'; \
             $sc.Save()",
        ])
        .env("ZORNU_LNK_PATH", shortcut_path)
        .env("ZORNU_WSCRIPT", wscript)
        .env("ZORNU_OPEN_VBS", open_vbs)
        .env("ZORNU_HOME_DIR", home)
        .env("ZORNU_ICO_PATH", ico_path)
        .creation_flags(0x0800_0000)
        .output()
        .context("调用 WScript.Shell 创建快捷方式失败")?;
    if !out.status.success() {
        let detail = String::from_utf8_lossy(&out.stderr);
        bail!(
            "创建快捷方式失败（{}）：{}",
            shortcut_path.display(),
            detail.trim()
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn shell_quote(raw: &str) -> Result<String> {
    check_no_control_chars(raw)?;
    Ok(format!("'{}'", raw.replace('\'', "'\\''")))
}

#[cfg(not(windows))]
fn write_executable(path: &Path, content: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(windows))]
fn ensure_launcher_assets(home: &Path, bin: &Path, port: u16, app_window: bool) -> Result<()> {
    let dir = home.join("launcher");
    fs::create_dir_all(&dir)?;
    let home_q = shell_quote(&home.to_string_lossy())?;
    let bin_q = shell_quote(&bin.to_string_lossy())?;
    let url = format!("http://127.0.0.1:{port}");
    let open_cmd = if cfg!(target_os = "macos") {
        if app_window {
            format!(
                "if [ -d '/Applications/Google Chrome.app' ]; then open -na 'Google Chrome' --args --app='{url}'; \
                 elif [ -d '/Applications/Microsoft Edge.app' ]; then open -na 'Microsoft Edge' --args --app='{url}'; \
                 else open '{url}'; fi"
            )
        } else {
            format!("open '{url}'")
        }
    } else if app_window {
        format!(
            "if command -v google-chrome >/dev/null 2>&1; then google-chrome --app='{url}' >/dev/null 2>&1 & \
             elif command -v chromium >/dev/null 2>&1; then chromium --app='{url}' >/dev/null 2>&1 & \
             else xdg-open '{url}' >/dev/null 2>&1 & fi"
        )
    } else {
        format!("xdg-open '{url}' >/dev/null 2>&1 &")
    };

    let script = format!(
        "#!/bin/sh\n\
         set -eu\n\
         export ZORNU_HOME={home_q}\n\
         if ! curl -fsS --max-time 1 '{url}/api/health' >/dev/null 2>&1; then\n\
           nohup {bin_q} serve --port {port} >/dev/null 2>&1 &\n\
           i=0\n\
           while [ \"$i\" -lt 25 ]; do\n\
             if curl -fsS --max-time 1 '{url}/api/health' >/dev/null 2>&1; then break; fi\n\
             sleep 0.15\n\
             i=$((i + 1))\n\
           done\n\
         fi\n\
         if [ \"${{1:-}}\" != \"--daemon-only\" ]; then\n\
           {open_cmd}\n\
         fi\n"
    );
    write_executable(&dir.join("open-zornu.sh"), &script)
}

#[cfg(target_os = "macos")]
fn xml_escape(raw: &str) -> Result<String> {
    check_no_control_chars(raw)?;
    Ok(raw
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;"))
}

#[cfg(target_os = "macos")]
fn install_autostart(home: &Path, bin: &Path, port: u16, plist_path: &Path) -> Result<()> {
    if let Some(parent) = plist_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bin_x = xml_escape(&bin.to_string_lossy())?;
    let home_x = xml_escape(&home.to_string_lossy())?;
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>Label</key><string>local.zornu.serve</string>\n\
           <key>ProgramArguments</key>\n\
           <array>\n\
             <string>{bin_x}</string>\n\
             <string>serve</string>\n\
             <string>--port</string>\n\
             <string>{port}</string>\n\
           </array>\n\
           <key>EnvironmentVariables</key>\n\
           <dict>\n\
             <key>ZORNU_HOME</key><string>{home_x}</string>\n\
           </dict>\n\
           <key>RunAtLoad</key><true/>\n\
         </dict>\n\
         </plist>\n"
    );
    fs::write(plist_path, plist)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_shortcut(
    home: &Path,
    _bin: &Path,
    _port: u16,
    _app_window: bool,
    app_bundle: &Path,
) -> Result<()> {
    let macos_dir = app_bundle.join("Contents/MacOS");
    fs::create_dir_all(&macos_dir)?;
    let info = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
        <plist version=\"1.0\"><dict>\n\
          <key>CFBundleExecutable</key><string>zornu-open</string>\n\
          <key>CFBundleIdentifier</key><string>local.zornu.workbench</string>\n\
          <key>CFBundleName</key><string>ZORNU</string>\n\
          <key>CFBundlePackageType</key><string>APPL</string>\n\
        </dict></plist>\n";
    fs::write(app_bundle.join("Contents/Info.plist"), info)?;
    let runner_q = shell_quote(&home.join("launcher/open-zornu.sh").to_string_lossy())?;
    write_executable(
        &macos_dir.join("zornu-open"),
        &format!("#!/bin/sh\nexec {runner_q}\n"),
    )
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn desktop_entry(launcher_sh: &Path, daemon_only: bool) -> Result<String> {
    check_no_control_chars(&launcher_sh.to_string_lossy())?;
    let escaped = launcher_sh.to_string_lossy().replace('"', "\\\"");
    let suffix = if daemon_only { " --daemon-only" } else { "" };
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=ZORNU 工作台\n\
         Comment=ZORNU 数字创作资产与多项目审阅工作台\n\
         Exec=\"{escaped}\"{suffix}\n\
         Terminal=false\n\
         Categories=Graphics;AudioVideo;Development;\n"
    ))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn install_autostart(home: &Path, _bin: &Path, _port: u16, desktop_path: &Path) -> Result<()> {
    let entry = desktop_entry(&home.join("launcher/open-zornu.sh"), true)?;
    write_executable(desktop_path, &entry)
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn install_shortcut(
    home: &Path,
    _bin: &Path,
    _port: u16,
    _app_window: bool,
    desktop_path: &Path,
) -> Result<()> {
    let entry = desktop_entry(&home.join("launcher/open-zornu.sh"), false)?;
    write_executable(desktop_path, &entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_shortcuts_autostart_and_preferences_in_isolated_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let shell = tmp.path().join("shell");
        let bin = tmp
            .path()
            .join(if cfg!(windows) { "zornu.exe" } else { "zornu" });
        fs::create_dir_all(&home).unwrap();
        fs::write(&bin, b"stub").unwrap();
        fs::write(
            home.join("config.toml"),
            "# custom comment\ncustom_flag = 1\n",
        )
        .unwrap();

        let initial = status(&home, 4260, Some(&shell), Some(&bin)).unwrap();
        assert!(!initial.autostart);
        assert!(!initial.desktop_shortcut);
        assert!(!initial.start_menu_shortcut);
        assert!(initial.app_window);
        assert!(initial.check_updates);

        let enabled = apply(
            &home,
            4260,
            &DesktopSettingsPatch {
                autostart: Some(true),
                desktop_shortcut: Some(true),
                start_menu_shortcut: Some(true),
                app_window: Some(false),
                check_updates: Some(false),
            },
            Some(&shell),
            Some(&bin),
        )
        .unwrap();
        assert!(enabled.autostart);
        assert!(enabled.desktop_shortcut);
        assert!(enabled.start_menu_shortcut);
        assert!(!enabled.app_window);
        assert!(!enabled.check_updates);

        let raw_cfg = fs::read_to_string(home.join("config.toml")).unwrap();
        assert!(raw_cfg.contains("custom_flag = 1"));
        assert!(raw_cfg.contains("check_updates = false"));
        assert!(raw_cfg.contains("app_window = false"));

        let cleaned = apply(
            &home,
            4260,
            &DesktopSettingsPatch {
                autostart: Some(false),
                desktop_shortcut: Some(false),
                start_menu_shortcut: Some(false),
                app_window: None,
                check_updates: Some(true),
            },
            Some(&shell),
            Some(&bin),
        )
        .unwrap();
        assert!(!cleaned.autostart);
        assert!(!cleaned.desktop_shortcut);
        assert!(!cleaned.start_menu_shortcut);
        assert!(!cleaned.app_window);
        assert!(cleaned.check_updates);
    }
}
