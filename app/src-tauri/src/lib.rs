// Caruspex app: the frameless main window with the web interface, and
// behind it the worker thread that talks to the car (worker.rs, ported from
// the Qt version). The commands and events are the ones of
// app/src/api/contract.ts. On the desktop main.rs calls run(); on Android
// the Tauri activity loads this library and calls the mobile entry point,
// on iOS the small main of the Xcode project does.
#![deny(unsafe_code)]

mod advice;
mod ai;
#[cfg(target_os = "android")]
mod android;
mod carplay;
mod cli;
mod commands;
mod compare;
mod crash;
mod garage;
#[cfg(not(target_os = "ios"))]
mod https;
#[cfg(target_os = "ios")]
mod ios;
mod kkl_report;
mod knowledge;
mod line_hold;
mod measure;
mod pdf;
mod problem;
mod rows;
mod settings;
mod texts;
mod tune;
mod update;
#[cfg(target_os = "linux")]
mod webview_gtk;
#[cfg(target_os = "macos")]
mod webview_mac;
#[cfg(windows)]
mod webview_win;
mod wipe;
mod worker;

/// The worker as tests/perf.rs measures it (docs/performance.md). Not an
/// interface for anything else.
#[doc(hidden)]
pub mod bench {
    pub use crate::knowledge::{dtc_lexicon, live_name};
    pub use crate::rows::{LiveEvent, LiveRow};
    pub use crate::settings::AppSettings;
    pub use crate::texts::w;
    pub use crate::worker::{Job, Sink, Worker};
}

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

use crate::cli::Cli;
use crate::measure::{Trip, TripState};
use crate::rows::{LiveEvent, LiveRow, LogLines};
use crate::settings::AppSettings;
use crate::worker::{Sink, WorkerHandle};

/// Everything the commands share.
pub struct AppState {
    pub worker: WorkerHandle,
    pub config_dir: PathBuf,
    pub garage_path: PathBuf,
    pub settings: Mutex<AppSettings>,
    pub trip: Arc<TripState>,
    pub log_file: Arc<Mutex<Option<(PathBuf, File)>>>,
    pub cli: Cli,
    /// Set by the first app_info: the interface is up and listening.
    pub ready: AtomicBool,
    /// How far --report got (REPORT_* in commands.rs), named in the
    /// message when it gives up, so a failed run says where it stopped.
    pub report_stage: std::sync::atomic::AtomicU8,
    /// The newer release check_for_update found, for install_update.
    pub update: Mutex<Option<update::Found>>,
    pub installing: AtomicBool,
    /// The last exchanges and the problem reports (problem.rs).
    pub problems: Arc<problem::Problems>,
    /// A CarPlay/Android-Auto retrofit tool running right now (carplay.rs).
    pub carplay_child: Mutex<Option<std::process::Child>>,
}

/// The worker's events into the window, the live values into the trip
/// computer, the log lines into the log file.
struct TauriSink {
    app: AppHandle,
    trip: Arc<TripState>,
    log_file: Arc<Mutex<Option<(PathBuf, File)>>>,
    problems: Arc<problem::Problems>,
    lines: line_hold::LineHold,
}

/// One line into the log file, if one is open, stamped like
/// MainWindow::appendLog. Used for the worker's lines and for the ones the
/// interface logs itself (the write_log command).
pub fn write_log_line(log_file: &Mutex<Option<(PathBuf, File)>>, line: &str) {
    if let Ok(mut file) = log_file.lock()
        && let Some((_, file)) = file.as_mut()
    {
        let stamped = format!(
            "{}  {line}\n",
            jiff::ZonedDateTime::now().strftime("%H:%M:%S")
        );
        let _ = file.write_all(stamped.as_bytes());
        let _ = file.flush();
    }
}

impl TauriSink {
    fn show_lines(&self, lines: Vec<String>) {
        if !lines.is_empty() {
            let _ = self.app.emit("log_lines", LogLines { lines });
        }
    }
}

impl Sink for TauriSink {
    fn emit(&self, event: &str, payload: Value) {
        if event == "log_line"
            && let Some(line) = payload["line"].as_str()
        {
            write_log_line(&self.log_file, line);
            self.problems.on_event(event, &payload);
            self.show_lines(self.lines.add(line));
            return;
        }
        self.problems.on_event(event, &payload);
        commands::on_worker_event(&self.app, event, &payload);
        let _ = self.app.emit(event, payload);
    }

    fn live(&self, row: &LiveRow) {
        if let Ok(mut trip) = self.trip.lock() {
            trip.feed(row);
        }
    }

    // Tauri serializes the payload to JSON anyway; going through a Value
    // first cost about 15 allocations per live value. Nothing in
    // on_worker_event looks at live values.
    fn live_values(&self, rows: &[LiveRow]) {
        let _ = self.app.emit("live_values", LiveEvent { rows });
    }

    fn hold_lines(&self, on: bool) {
        self.lines.set(on);
    }

    fn send_lines(&self) {
        self.show_lines(self.lines.release());
    }
}

/// A folder of its own for settings, garage, crash reports and WebView2:
/// test and measuring runs set CARUSPEX_PROFILE_DIR, so that they neither
/// touch the data of the person at this computer nor their open window.
fn profile_dir() -> Option<PathBuf> {
    std::env::var_os("CARUSPEX_PROFILE_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// The pauses in milliseconds before the window is tried again while
/// WebView2 still holds its folder, about six seconds in all.
#[cfg(windows)]
const BUSY_PAUSES_MS: [u64; 6] = [100, 250, 500, 1_000, 1_500, 2_500];
#[cfg(not(windows))]
const BUSY_PAUSES_MS: [u64; 0] = [];

/// WebView2 processes of the run before are still ending, right after
/// Caruspex was killed or crashed: ERROR_BUSY, or ERROR_INVALID_STATE when
/// they were started with other options. The error comes as text only; the
/// number in it is the same in every language.
fn webview_busy(error: &str) -> bool {
    error.contains("0x800700AA") || error.contains("0x8007139F")
}

/// Runs `open` again after each pause as long as WebView2 is busy.
fn when_webview_is_free<T, E: std::fmt::Display>(
    pauses_ms: &[u64],
    mut open: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    for &pause in pauses_ms {
        match open() {
            Err(e) if webview_busy(&e.to_string()) => {
                eprintln!("WebView2 is still busy, trying again in {pause} ms");
                std::thread::sleep(std::time::Duration::from_millis(pause));
            }
            other => return other,
        }
    }
    open()
}

/// The WebView2 folder of a command-line driven run, see main().
static WEBVIEW_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Gives a window the run's own WebView2 folder when there is one; every
/// window of one process has to use the same folder.
pub fn isolate<'a, R: tauri::Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    match WEBVIEW_DIR.get() {
        Some(dir) => builder.data_directory(dir.clone()),
        None => builder,
    }
}

fn print_and_exit(text: &str, code: i32) -> ! {
    if code == 0 {
        println!("{text}");
    } else {
        eprintln!("{text}");
    }
    std::process::exit(code);
}

/// Tauri starts its tokio runtime with one worker thread per core (16 on a
/// common desktop) for the few async commands of the app; they wait on
/// `spawn_blocking` or on the window, so two workers are plenty and the
/// others would only sit there. Blocking work still gets its own threads,
/// which end when idle.
fn use_small_runtime() {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("caruspex-async")
            .enable_all()
            .build()
            .expect("the async runtime starts")
    });
    tauri::async_runtime::set(runtime.handle().clone());
}

/// Starts the app: the desktop main() and the Android activity both land here.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = worker::app_seconds();
    use_small_runtime();
    let cli = match cli::parse(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(error) => print_and_exit(&error, 2),
    };

    // Answers that need no window come first: on a machine without a display
    // (a server, the CI) the window system cannot even start.
    if cli.help || cli.version || cli.build_info || (cli.report.is_some() && !cli.connects()) {
        // The same folder Tauri uses for app_config_dir: <config>/<identifier>.
        let config_dir = dirs::config_dir()
            .unwrap_or_default()
            .join("dev.senseiissei.caruspex");
        let values = settings::load_settings(&config_dir);
        let code = cli
            .language
            .clone()
            .unwrap_or_else(|| values.language.clone());
        commands::apply_language(&commands::effective_language(&code));
        if cli.help {
            print_and_exit(&cli::help_text(), 0);
        }
        if cli.version {
            print_and_exit(&format!("Caruspex {}", env!("CARGO_PKG_VERSION")), 0);
        }
        if cli.build_info {
            let updates = if update::official_build() {
                "on"
            } else {
                "off"
            };
            print_and_exit(
                &format!("Caruspex {}\nupdates: {updates}", env!("CARGO_PKG_VERSION")),
                0,
            );
        }
        print_and_exit(
            &texts::main_text(
                "--report braucht eine Verbindung: --demo, --port, --tcp, --enet, --bluetooth oder --replay",
                "--report needs a connection: --demo, --port, --tcp, --enet, --bluetooth or --replay",
            ),
            2,
        );
    }

    // Runs driven by the command line (a screenshot, a report) get their own
    // WebView2 folder, so they work next to an open window and next to each
    // other. A normal second start brings the open window to the front
    // instead, like most programs do.
    let automated = cli.shot.is_some() || cli.report.is_some();
    if automated {
        let dir = std::env::temp_dir().join(format!("caruspex-webview-{}", std::process::id()));
        let _ = WEBVIEW_DIR.set(dir);
    } else if let Some(dir) = profile_dir() {
        let _ = WEBVIEW_DIR.set(dir.join("webview"));
    }
    let mut builder = tauri::Builder::default();
    // A phone starts one app at a time by itself.
    #[cfg(desktop)]
    if !automated && profile_dir().is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }
    // USB and classic Bluetooth adapters through the Java side.
    #[cfg(target_os = "android")]
    {
        builder = builder.plugin(android::plugin());
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(pdf::ReportPages::default())
        .register_uri_scheme_protocol(pdf::SCHEME, pdf::serve)
        .setup(move |app| {
            let handle = app.handle().clone();
            #[cfg(target_os = "ios")]
            ios::set_app(handle.clone());
            let (config_dir, data_dir) = match profile_dir() {
                Some(dir) => (dir.join("config"), dir.join("data")),
                None => (app.path().app_config_dir()?, app.path().data_dir()?),
            };
            // From here on a panic leaves a report on this computer (and
            // nothing else); the interface offers it.
            crash::install(crash::reports_dir(&data_dir), handle.clone());
            let _ = std::fs::remove_file(ai::old_key_path(&config_dir));
            let values = settings::load_settings(&config_dir);

            // The language of the command line and of the settings, for the
            // help text and everything the backend says before the interface
            // has sent its own.
            let code = cli.language.clone().unwrap_or_else(|| values.language.clone());
            commands::apply_language(&commands::effective_language(&code));

            let trip: Arc<TripState> = Arc::new(Mutex::new(Trip::default()));
            let log_file = Arc::new(Mutex::new(None));
            let problems = Arc::new(problem::Problems::new(problem::reports_dir(&data_dir)));
            let sink = Arc::new(TauriSink {
                app: handle.clone(),
                trip: trip.clone(),
                log_file: log_file.clone(),
                problems: problems.clone(),
                lines: line_hold::LineHold::default(),
            });
            let worker = worker::spawn(sink, values.clone());
            app.manage(AppState {
                worker,
                config_dir: config_dir.clone(),
                garage_path: garage::garage_path(&data_dir),
                settings: Mutex::new(values.clone()),
                trip,
                log_file,
                cli: cli.clone(),
                ready: AtomicBool::new(false),
                report_stage: std::sync::atomic::AtomicU8::new(0),
                update: Mutex::new(None),
                installing: AtomicBool::new(false),
                problems,
                carplay_child: Mutex::new(None),
            });
            commands::open_log_file(&handle, &values);

            // The main window, from the configuration, with the start
            // options of the command line in its address.
            let mut config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .ok_or("main window missing in tauri.conf.json")?;
            if let Some((w, h)) = cli.size {
                config.width = w;
                config.height = h;
                // A phone-sized window (--size 420x900) for checking the
                // phone layout on the desktop.
                config.min_width = config.min_width.map(|m| m.min(w));
                config.min_height = config.min_height.map(|m| m.min(h));
            }
            if let Some((x, y)) = cli.window_pos {
                // Placed before it is shown, and without taking the focus.
                config.center = false;
                config.x = Some(x);
                config.y = Some(y);
                config.focus = false;
            }
            let query = cli::start_query(&cli);
            let window = when_webview_is_free(&BUSY_PAUSES_MS, || {
                let mut builder = isolate(WebviewWindowBuilder::from_config(&handle, &config)?);
                if !query.is_empty() {
                    // Set before the page's own scripts run, so main.tsx finds the
                    // options in location.search like in a browser.
                    let script = format!(
                        "try {{ if (window.top === window && !location.search) history.replaceState(null, '', location.pathname + {} + location.hash); }} catch (e) {{}}",
                        serde_json::to_string(&query).unwrap_or_default()
                    );
                    builder = builder.initialization_script(&script);
                }
                builder.build()
            })?;
            #[cfg(desktop)]
            commands::restore_geometry(&window, &config_dir, &values, &cli);
            #[cfg(mobile)]
            let _ = window;
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(windows)]
            if window.label() == "main"
                && let tauri::WindowEvent::Resized(_) = event
            {
                webview_win::shrink_while_minimized(window);
            }
            if window.label() == "main"
                && let tauri::WindowEvent::CloseRequested { .. } = event
            {
                commands::save_geometry(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::set_language,
            commands::set_zoom,
            commands::set_system_bars,
            commands::speak,
            commands::stop_speaking,
            commands::check_for_update,
            commands::install_update,
            commands::open_url,
            commands::open_system_settings,
            commands::load_settings,
            commands::save_settings,
            commands::open_config_location,
            commands::write_log,
            commands::save_text_file,
            commands::save_pdf,
            commands::write_report,
            commands::cli_report_failed,
            commands::open_text_file,
            commands::pick_save_path,
            commands::pick_open_path,
            commands::read_model_file,
            commands::garage_load,
            commands::garage_save,
            commands::garage_damaged,
            commands::garage_damaged_seen,
            commands::delete_all_data,
            commands::list_serial_ports,
            commands::list_j2534_devices,
            commands::list_socketcan_interfaces,
            commands::list_can_vendor_channels,
            commands::open_serial,
            commands::open_tcp,
            commands::open_demo,
            commands::open_enet,
            commands::open_dcan,
            commands::open_can,
            commands::scan_ble,
            commands::bluetooth_access,
            commands::request_bluetooth_access,
            commands::open_ble,
            commands::open_replay,
            commands::close_adapter,
            commands::start_recording,
            commands::stop_recording,
            commands::share_recording,
            commands::crash_report_pending,
            commands::crash_report_done,
            problem::problem_draft,
            problem::problem_send,
            problem::problem_retry,
            problem::problem_reports,
            problem::problem_forget,
            commands::read_faults,
            commands::clear_faults,
            commands::read_details,
            commands::start_live,
            commands::stop_live,
            commands::send_raw,
            commands::read_monitors,
            commands::read_lifetime,
            commands::run_health_check,
            commands::run_used_car_check,
            commands::probe_adapter,
            commands::bruteforce_clear,
            commands::cancel_scan,
            commands::start_voltage_poll,
            commands::stop_voltage_poll,
            commands::read_custom,
            commands::read_car_values,
            commands::start_custom_poll,
            commands::import_custom_csv,
            commands::trip_reset,
            commands::trip_start,
            commands::trip_stop,
            commands::trip_summary,
            commands::analyze_performance,
            commands::evaluate_battery,
            commands::battery_test_steps,
            commands::tune_simulate,
            commands::tune_compare_log,
            commands::tune_compare_example,
            commands::compare_drives,
            commands::ecu_families,
            commands::scan_uds,
            commands::ask_left_out_unit,
            commands::alarm_notice,
            commands::clear_uds_ecu,
            commands::expert_check,
            commands::expert_send,
            commands::expert_end,
            commands::open_kkl,
            commands::close_kkl,
            commands::start_basic_setting,
            commands::watch_measuring_group,
            commands::stop_basic_setting,
            commands::scan_all_ecus,
            commands::scan_bmw,
            commands::clear_bmw_unit,
            commands::read_adaptation_channel,
            commands::run_actuator_test,
            commands::kkl_ecus,
            commands::kkl_cable_check,
            commands::kkl_first_test,
            commands::kkl_test_save_report,
            commands::kkl_test_reveal,
            commands::lookup_dtc,
            commands::ai_request,
            commands::locate_dtc,
            commands::what_to_do,
            commands::dtc_lexicon,
            commands::brand_families,
            commands::brand_family,
            commands::pid_table,
            commands::default_live_pids,
            commands::pid_packs,
            commands::obdb_packs,
            commands::packs_for_car,
            commands::catalog_brands,
            commands::catalog_models,
            commands::catalog_generations,
            commands::catalog_search,
            commands::catalog_size,
            commands::catalog_diagnosis,
            commands::vehicle_recalls,
            commands::vehicle_anatomy,
            commands::decode_vin,
            commands::match_vin,
            carplay::carplay_tool_pick,
            carplay::carplay_tool_status,
            carplay::carplay_tool_run,
            carplay::carplay_tool_stop,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Caruspex")
        .run(move |app, event| {
            if let tauri::RunEvent::Exit = event {
                // The window is gone already. The worker gets a moment to
                // close the adapter (ATPC) and let go of the port before the
                // process ends; a job in flight is cut short for that.
                if let Some(state) = app.try_state::<AppState>() {
                    state
                        .worker
                        .shutdown(std::time::Duration::from_millis(3000));
                }
                // The WebView2 folder of a command-line run; what the browser
                // processes still hold is left to the temp folder cleanup.
                if automated && let Some(dir) = WEBVIEW_DIR.get() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
        });
}

#[cfg(test)]
mod start_tests {
    use super::when_webview_is_free;

    const BUSY: &str = "failed to create webview: WebView2 error: \
        WindowsError(Error { code: HRESULT(0x800700AA), message: \"busy\" })";
    const OTHER_OPTIONS: &str = "failed to create webview: WebView2 error: \
        WindowsError(Error { code: HRESULT(0x8007139F), message: \"state\" })";

    #[test]
    fn a_busy_webview_is_tried_again() {
        let mut calls = 0;
        let opened = when_webview_is_free(&[0, 0, 0], || {
            calls += 1;
            match calls {
                1 => Err(BUSY),
                2 => Err(OTHER_OPTIONS),
                _ => Ok(calls),
            }
        });
        assert_eq!(opened, Ok(3));
    }

    #[test]
    fn it_gives_up_after_the_last_pause_and_on_other_errors() {
        let mut calls = 0;
        let opened: Result<(), _> = when_webview_is_free(&[0, 0], || {
            calls += 1;
            Err(BUSY)
        });
        assert_eq!((opened, calls), (Err(BUSY), 3));

        let mut calls = 0;
        let opened: Result<(), _> = when_webview_is_free(&[0, 0], || {
            calls += 1;
            Err("no WebView2 on this computer")
        });
        assert!(opened.is_err());
        assert_eq!(calls, 1);
    }
}
