// Running a CarPlay/Android-Auto retrofit tool from inside the window.
//
// The retrofit projects (NBT, CIC, MIB2) ship their own small command-line
// tools. Caruspex itself never writes to a head unit; instead the user
// points the program once at the official tool they downloaded, and from
// then on Caruspex launches that unchanged third-party binary as a child
// process, with no window of its own, and shows its output here on the page.
// That is mere aggregation: no code from those (mostly GPL) tools is copied
// into this MIT program.
//
// Read-only actions ("check", "logs") run freely. Anything that writes to
// the unit ("install", "uninstall", "reboot") is gated in the interface
// behind a confirmation and a backup reminder; the backend still refuses any
// action outside the allow-list below.

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;
use crate::commands::FileFilter;

type Result<T> = std::result::Result<T, String>;

/// The actions the backend will pass on to the tool. "check" and "logs"
/// only read; the rest change the unit and are confirmed in the interface.
fn action_is_known(action: &str) -> bool {
    matches!(
        action,
        "check" | "logs" | "install" | "uninstall" | "reboot" | "cic-stick"
    )
}

#[derive(Serialize)]
pub struct ToolStatus {
    /// The stored path to the tool, or empty if none was chosen yet.
    pub path: String,
    /// Whether that file is there now.
    pub present: bool,
    /// Whether a run is going on right now.
    pub running: bool,
}

/// Shows an open dialog for the tool's program file and remembers the path
/// in the settings. Returns the chosen path, or null if cancelled.
#[tauri::command]
pub async fn carplay_tool_pick(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>> {
    let filters = vec![FileFilter {
        name: "Programm".into(),
        extensions: vec!["exe".into()],
    }];
    let picked =
        crate::commands::pick_open_path(app.clone(), "Werkzeug wählen".into(), filters).await?;
    if let Some(path) = picked.clone() {
        let values = {
            let mut settings = state.settings.lock().unwrap();
            settings.carplay_tool_path = path;
            settings.clone()
        };
        let _ = crate::settings::save_settings(&state.config_dir, &values);
    }
    Ok(picked)
}

/// Whether a tool is set, present, and whether one is running now.
#[tauri::command]
pub fn carplay_tool_status(state: State<'_, AppState>) -> ToolStatus {
    let path = state.settings.lock().unwrap().carplay_tool_path.clone();
    let present = !path.is_empty() && std::path::Path::new(&path).is_file();
    let running = state.carplay_child.lock().unwrap().is_some();
    ToolStatus {
        path,
        present,
        running,
    }
}

/// Spawns the chosen tool with the given action, streaming its output as
/// `carplay_line` events and finishing with `carplay_done`. A write action
/// must already have been confirmed in the interface; the backend only
/// guards the action name and that nothing else is running.
#[tauri::command]
pub fn carplay_tool_run(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    host: Option<String>,
) -> Result<()> {
    if !action_is_known(&action) {
        return Err(format!("unbekannte Aktion: {action}"));
    }
    let path = state.settings.lock().unwrap().carplay_tool_path.clone();
    if path.is_empty() || !std::path::Path::new(&path).is_file() {
        return Err("kein Werkzeug gewählt".into());
    }
    if state.carplay_child.lock().unwrap().is_some() {
        return Err("es läuft schon ein Vorgang".into());
    }

    let mut cmd = Command::new(&path);
    cmd.arg(&action).arg("--yes");
    if let Some(host) = host.as_ref().filter(|h| !h.trim().is_empty()) {
        cmd.arg("--host").arg(host.trim());
    }
    // The child's own folder, so it finds the files it ships next to it.
    if let Some(dir) = std::path::Path::new(&path).parent() {
        cmd.current_dir(dir);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    // No stdin: the tool runs non-interactive with --yes (every prompt it has
    // is gated behind that flag), so any stray read must see EOF, never block.
    cmd.stdin(Stdio::null());
    // No console window pops up next to ours on Windows.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Werkzeug ließ sich nicht starten: {e}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *state.carplay_child.lock().unwrap() = Some(child);

    // One reader thread per stream emits each line; stderr is marked so the
    // page can colour it.
    let pump = |app: AppHandle, reader: Option<Box<dyn Read + Send>>, err: bool| {
        if let Some(reader) = reader {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(reader);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                            let _ = app.emit("carplay_line", json!({ "line": line, "err": err }));
                        }
                    }
                }
            });
        }
    };
    pump(
        app.clone(),
        stdout.map(|s| Box::new(s) as Box<dyn Read + Send>),
        false,
    );
    pump(
        app.clone(),
        stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
        true,
    );

    // A waiter polls so the child mutex is only held briefly; that lets a
    // stop request get in. It reports the exit code and clears the child.
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let code = loop {
            let status = {
                let mut guard = state.carplay_child.lock().unwrap();
                match guard.as_mut() {
                    Some(child) => child.try_wait().ok().flatten(),
                    // Stopped and cleared elsewhere.
                    None => break None,
                }
            };
            match status {
                Some(status) => {
                    *state.carplay_child.lock().unwrap() = None;
                    break status.code();
                }
                None => std::thread::sleep(Duration::from_millis(200)),
            }
        };
        let _ = app.emit("carplay_done", json!({ "code": code }));
    });
    Ok(())
}

/// Stops a running tool.
#[tauri::command]
pub fn carplay_tool_stop(state: State<'_, AppState>) -> Result<()> {
    let mut guard = state.carplay_child.lock().unwrap();
    if let Some(child) = guard.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    *guard = None;
    Ok(())
}
