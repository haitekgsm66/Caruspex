// Link between the interface and the diagnostic core (Session.cpp).
//
// One thread owns the ELM327 and runs the jobs the commands put into its
// channel, one after another, like the Qt Worker in its own thread. Results
// go out as events through a Sink. The timers of the Qt version (live loop,
// basic settings, voltage) are deadlines checked between two jobs, so a stop
// request always gets through before the next tick.
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use caruspex_advice::connect_help::{ConnectFacts, LinkKind, connect_help};
use caruspex_data::ecu_addresses::EcuDefinition;
use caruspex_i18n::l;
use caruspex_link::{AdaptiveTiming, Elm327, StnBus, Transport};
use caruspex_net::SharedCanLink;
use caruspex_protocols::{Obd2, VagDiagnosis};
use caruspex_record::{CustomPid, ExtendedSessions};
use serde::Serialize;
use serde_json::{Value, json};

use crate::rows::*;
use crate::settings::AppSettings;

mod adapter;
/// Bluetooth LE and classic Bluetooth through caruspex-link, as the worker
/// needs it (android.rs has the same functions for the phone).
#[cfg(not(target_os = "android"))]
mod ble;
mod bmw;
mod car_values;
mod connect;
mod convert;
mod expert;
mod faults;
mod health;
mod kkl;
pub(crate) mod kkl_test;
mod link;
mod live;
mod reconnect;
mod truck;
mod truck_check;
mod uds;
mod used_car;
mod watch;
use truck::TruckLink;
use used_car::USED_CAR_LIVE_SECONDS;

/// Seconds since the program started, monotonic (appSeconds()).
pub fn app_seconds() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// The port choice of the KKL pages for TP 2.0 on the connected CAN interface.
pub const TP20_DEVICE: &str = "tp20";
/// The port choice of the KKL pages for the K-line of a J2534 device:
/// this prefix and the driver.
pub const J2534_DEVICE_PREFIX: &str = "j2534:";

/// The live loop sends its values at most this often.
const LIVE_GAP: Duration = Duration::from_millis(100);

/// Where the worker's events go: the Tauri window, or a list in the tests.
pub trait Sink: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
    /// Every live value, before it goes out as an event (the trip computer
    /// listens here).
    fn live(&self, _row: &LiveRow) {}
    /// The live values that came in together (one tick of the live loop, up
    /// to 24) as one `live_values` event: every event is a script of its own
    /// for the window. The most frequent event, so the window's sink
    /// serializes the rows straight to JSON instead of building a `Value`
    /// first.
    fn live_values(&self, rows: &[LiveRow]) {
        self.emit("live_values", json!(LiveEvent { rows }));
    }
    /// While on, the log lines may wait for `send_lines`: they come from
    /// the live loop, one for every request.
    fn hold_lines(&self, _on: bool) {}
    fn send_lines(&self) {}
}

pub enum Job {
    OpenSerial {
        device: String,
        baud: i32,
        protocol_order: String,
    },
    OpenTcp {
        host: String,
        port: i32,
        protocol_order: String,
    },
    OpenDemo,
    OpenEnet {
        host: String,
    },
    /// A BMW K+DCAN cable with its switch on D-CAN; an empty device looks
    /// at every USB serial port.
    OpenDcan {
        device: String,
    },
    OpenCan {
        spec: String,
    },
    /// The chosen way leads over CAN, but the car must never be asked over it.
    RefuseCan,
    ScanBle {
        milliseconds: i32,
    },
    OpenBle {
        id: String,
        name: String,
        kinds: i32,
        protocol_order: String,
    },
    OpenReplay {
        path: String,
        real_time: bool,
        protocol_order: String,
    },
    /// First the way that worked last time for this car, quietly; only if
    /// no adapter answers there, `then` (the search the user asked for).
    OpenRemembered {
        route: ConnectRoute,
        then: Box<Job>,
    },
    /// Any ready transport; the tests hand in a DemoTransport without delays.
    OpenTransport {
        transport: Box<dyn Transport>,
        protocol_order: String,
    },
    Close,
    StartRecording(String),
    StopRecording,
    ReadFaults,
    ClearFaults,
    ReadDetails,
    /// The number of the start or stop that follows, for `live_state`.
    LiveRun(u32),
    StartLive(Vec<i32>),
    /// Live values for a time measurement: nothing else gets a tick, not
    /// even the look for new fault codes.
    StartTiming(Vec<i32>),
    StopLive,
    SendRaw(String),
    ReadMonitors,
    ReadLifetime,
    HealthCheck(i32),
    /// The VIN from the papers, may be empty.
    UsedCarCheck(String),
    ProbeAdapter,
    BruteForceClear(i32),
    StartVoltagePoll(i32),
    StopVoltagePoll,
    ReadCustom(Vec<i32>),
    /// Everything known for this car, one control unit after the other.
    ReadCarValues(Vec<i32>),
    StartCustomPoll(Vec<i32>),
    ImportCustomCsv(String),
    ScanUds(String),
    /// Asks one unit the last scan left out, by its request id.
    AskLeftOutUnit(u32),
    ClearUdsEcu {
        request: u32,
        response: u32,
        extended29: bool,
        name: String,
    },
    /// One request typed in the expert mode for a unit of the last scan.
    ExpertSend {
        request: u32,
        response: u32,
        extended29: bool,
        hex: String,
        /// The user said yes to this very request.
        confirmed: bool,
    },
    /// Ends the session the expert mode keeps open.
    ExpertEnd,
    OpenKkl {
        device: String,
        ecu_address: i32,
    },
    CloseKkl,
    StartBasicSetting(i32),
    /// Only reads the measuring block, over and over.
    WatchGroup(i32),
    StopBasicSetting,
    ScanAllEcus {
        device: String,
        clear_attempts: i32,
    },
    ReadAdaptation(i32),
    ActuatorTest,
    /// The test of a KKL cable on USB only (worker/kkl_test.rs).
    KklCableCheck(String),
    /// The guided, read-only first test of a KKL cable on the car.
    KklFirstTest(String),
    /// BMW E series on the K-line: every known unit; with `clear` every
    /// unit with entries is cleared (the page asked first).
    ScanBmw {
        device: String,
        clear: bool,
    },
    /// Clears one BMW unit found by the scan ("ds2", "kwp2000",
    /// "bmw-fast").
    ClearBmwUnit {
        device: String,
        address: i32,
        protocol: String,
    },
    ApplySettings(AppSettings),
    /// Trucks over SAE J1939 for the connect jobs that follow: the bit rate
    /// in kbit/s (250, 500, or 0 for both in turn); `None` for cars.
    SetTruck(Option<u32>),
    Shutdown,
}

/// The commands' end of the worker.
#[derive(Clone)]
pub struct WorkerHandle {
    tx: Sender<Job>,
    cancel: Arc<AtomicBool>,
    /// The interrupt flag of the worker's ELM327 (`Elm327::set_interrupt`).
    interrupt: Arc<AtomicBool>,
    /// True while the worker tries by itself to get a lost connection back.
    trying: Arc<Mutex<bool>>,
    /// Closed when the worker thread has ended (also after a panic).
    done: Arc<Mutex<Option<Receiver<()>>>>,
}

impl WorkerHandle {
    pub fn send(&self, job: Job) {
        let opens = job.opens_something();
        let _ = self.tx.send(job);
        // The user connects while the worker still tries on its own: that
        // try ends now instead of after its whole wait.
        if opens {
            let trying = self.trying.lock().unwrap_or_else(|e| e.into_inner());
            if *trying {
                self.interrupt.store(true, Ordering::SeqCst);
            }
        }
    }
    /// Cancels a running scan. Allowed from any thread; the scan blocks the
    /// worker's loop, so a job would not get through.
    pub fn cancel_scan(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
    /// Disconnect. A running scan or check is cancelled and the request in
    /// flight cut short, so the close does not wait behind a job that may
    /// take minutes, or behind a live round on an adapter that went silent,
    /// where every request costs its whole timeout. The worker lowers the
    /// flags again when it gets to the close.
    pub fn close(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.interrupt.store(true, Ordering::SeqCst);
        self.send(Job::Close);
    }
    /// Ends the worker like `close` ends a job, and waits up to `wait` for
    /// it to close the adapter and let go of the port. True if it ended.
    pub fn shutdown(&self, wait: Duration) -> bool {
        self.cancel.store(true, Ordering::SeqCst);
        self.interrupt.store(true, Ordering::SeqCst);
        self.send(Job::Shutdown);
        let done = self.done.lock().ok().and_then(|mut d| d.take());
        match done {
            Some(rx) => !matches!(rx.recv_timeout(wait), Err(RecvTimeoutError::Timeout)),
            // Another caller is waiting already or has waited.
            None => false,
        }
    }
}

/// Starts the worker thread.
pub fn spawn(sink: Arc<dyn Sink>, settings: AppSettings) -> WorkerHandle {
    let mut worker = Worker::new(sink, Arc::new(AtomicBool::new(false)));
    worker.apply_settings(settings);
    start(worker)
}

fn start(worker: Worker) -> WorkerHandle {
    let (tx, rx) = channel();
    let (done_tx, done_rx) = channel::<()>();
    let cancel = worker.cancel.clone();
    let interrupt = worker.interrupt.clone();
    let trying = worker.trying.clone();
    std::thread::Builder::new()
        .name("caruspex-worker".into())
        .spawn(move || {
            // Dropped when the thread ends, also by a panic: that is the
            // signal `shutdown` waits for.
            let _done = done_tx;
            worker.run(rx);
        })
        .expect("worker thread starts");
    WorkerHandle {
        tx,
        cancel,
        interrupt,
        trying,
        done: Arc::new(Mutex::new(Some(done_rx))),
    }
}

#[derive(Default)]
struct Timer {
    active: bool,
    interval_ms: u64,
    next: Option<Instant>,
}

impl Timer {
    fn start(&mut self) {
        self.active = true;
        self.next = Some(Instant::now() + Duration::from_millis(self.interval_ms));
    }
    fn stop(&mut self) {
        self.active = false;
        self.next = None;
    }
    fn set_interval(&mut self, ms: u64) {
        self.interval_ms = ms;
    }
    fn due(&self, now: Instant) -> bool {
        self.active && self.next.is_some_and(|n| n <= now)
    }
    fn rearm(&mut self) {
        if self.active {
            self.next = Some(Instant::now() + Duration::from_millis(self.interval_ms));
        }
    }
    /// The next tick one interval after `start`, at once if that is past.
    fn rearm_from(&mut self, start: Instant) {
        if self.active {
            self.next = Some(start + Duration::from_millis(self.interval_ms));
        }
    }
}

pub struct Worker {
    sink: Arc<dyn Sink>,
    cancel: Arc<AtomicBool>,
    /// Raised by `WorkerHandle::close` and `shutdown` from another thread:
    /// the ELM327 stops waiting for its adapter (`Elm327::set_interrupt`).
    interrupt: Arc<AtomicBool>,
    elm: Elm327,
    // The Qt worker kept an Obd2 next to the Elm327 while connected. Obd2
    // borrows the driver here, so only its batch memory is kept.
    obd_ready: bool,
    batch_refused: BTreeSet<i32>,
    poll_timer: Timer,
    poll_pids: Vec<i32>,
    poll_index: usize,
    /// Values of the live loop that wait for the next event (send_polled).
    live_waiting: Vec<LiveRow>,
    live_sent: Option<Instant>,
    /// The loop times an acceleration: every value goes out at once.
    live_timing: bool,
    /// The number the interface gave the last start or stop it asked for.
    live_run: u32,
    /// New fault codes while values are read (worker/watch.rs).
    watch: watch::FaultWatch,
    /// The bus of the last control unit scan, so clearing a unit found on
    /// the MS-CAN or SW-CAN of an OBDLink goes to the same bus.
    uds_bus: StnBus,
    /// The brand family of the connected car once its VIN was read, and what
    /// the last scan did not ask because it can set off that car's alarm.
    car_family: Option<String>,
    /// The VIN belongs to a car another maker builds for the brand.
    built_by_another: bool,
    /// The VIN of the car, as far as it was read.
    car_vin: String,
    /// The car was asked for its VIN on this connection. One that has none
    /// to give (older cars) is not asked again with every read of its codes.
    vin_asked: bool,
    /// The VIN the car sent with the network search (ENET, DoIP), for a car
    /// that answers no OBD.
    network_vin: String,
    /// The VIN belongs to a car that must never be asked over CAN.
    never_over_can: bool,
    left_out: Vec<EcuDefinition>,
    /// Request, response and 29-bit flag of the units the last scan found; only these
    /// are cleared one by one.
    found_units: Vec<(u32, u32, bool)>,
    custom_poll_keys: Vec<i32>,
    custom_turn: bool,
    user_pids: Vec<CustomPid>,
    /// Control units the live values put into the extended diagnostic
    /// session, kept between ticks and left when no such value is read.
    sessions: ExtendedSessions,
    /// The VAG control unit session of the KKL pages: K-line (KKL cable or
    /// J2534) or TP 2.0 on the CAN interface of the connection.
    kwp: Option<Box<dyn VagDiagnosis>>,
    /// The session runs on `can_link` (TP 2.0).
    kkl_on_can: bool,
    /// The raw CAN interface of the current connection, shared with its ELM
    /// front end, for TP 2.0.
    can_link: Option<SharedCanLink>,
    kkl_keep_alive_timer: Timer,
    basic_setting_timer: Timer,
    basic_setting_group: i32,
    /// The timer only reads the group instead of running its basic settings.
    basic_setting_watch: bool,
    voltage_timer: Timer,
    /// Looks every two seconds whether the way to the adapter is still
    /// there (worker/link.rs). Runs while connected.
    link_timer: Timer,
    /// The next try to get a lost Bluetooth or Wi-Fi connection back
    /// (worker/reconnect.rs).
    reconnect_timer: Timer,
    /// Tester present for the session of the expert mode.
    expert_timer: Timer,
    expert: Option<expert::ExpertSession>,
    reconnect: Option<reconnect::Reconnect>,
    /// The pauses before the tries (shorter in tests).
    reconnect_pauses: Vec<u64>,
    /// Such a try is running; see `WorkerHandle::send`.
    trying: Arc<Mutex<bool>>,
    coming_back: bool,
    /// When a connection last came back by itself.
    came_back: Option<Instant>,
    /// The protocol order of the last connect job.
    protocol_order: String,
    settings: AppSettings,
    /// What the running connection attempt found out, for the connection
    /// assistant (caruspex_advice::connect_help).
    facts: ConnectFacts,
    /// Seconds of live values in the used car check (shorter in tests).
    used_car_live_seconds: i32,
    /// The way the running connection attempt takes, reported with
    /// "connected" so the garage can remember it.
    route: ConnectRoute,
    /// The remembered protocol, tried first while `Job::OpenRemembered`
    /// runs (also in the search after it).
    prefer_protocol: String,
    /// While the remembered way is tried quietly: a failure is only noted
    /// here instead of reported.
    quiet: Option<Option<String>>,
    /// The simulated BMWs of the BMW page, kept so a cleared fault memory
    /// stays cleared until the program ends.
    bmw_sims: Vec<(caruspex_demo::bmw::BmwCar, caruspex_demo::bmw::BmwSimLine)>,
    /// Connected to a truck: how its J1939 bus is reached.
    truck: Option<TruckLink>,
    /// What was heard on the J1939 bus, and the tester's address.
    truck_session: caruspex_protocols::J1939Session,
    /// The connect jobs go to a truck at this rate (see `Job::SetTruck`).
    truck_request: Option<u32>,
    #[cfg(mobile)]
    screen_kept_on: bool,
}

impl Job {
    /// One job that reads values for up to minutes while the user watches.
    #[cfg(any(mobile, test))]
    fn measures_long(&self) -> bool {
        matches!(
            self,
            Job::HealthCheck(_)
                | Job::UsedCarCheck(_)
                | Job::ScanUds(_)
                | Job::BruteForceClear(_)
                | Job::ReadCarValues(_)
        )
    }
}

impl Worker {
    pub fn new(sink: Arc<dyn Sink>, cancel: Arc<AtomicBool>) -> Self {
        let interrupt = Arc::new(AtomicBool::new(false));
        let mut elm = Elm327::new();
        elm.set_interrupt(interrupt.clone());
        Self {
            sink,
            cancel,
            interrupt,
            elm,
            obd_ready: false,
            batch_refused: BTreeSet::new(),
            poll_timer: Timer::default(),
            poll_pids: Vec::new(),
            poll_index: 0,
            live_waiting: Vec::new(),
            live_sent: None,
            live_timing: false,
            live_run: 0,
            watch: watch::FaultWatch::default(),
            uds_bus: StnBus::HighSpeed,
            car_family: None,
            built_by_another: false,
            car_vin: String::new(),
            vin_asked: false,
            network_vin: String::new(),
            never_over_can: false,
            left_out: Vec::new(),
            found_units: Vec::new(),
            custom_poll_keys: Vec::new(),
            custom_turn: false,
            user_pids: Vec::new(),
            sessions: ExtendedSessions::new(),
            kwp: None,
            kkl_on_can: false,
            can_link: None,
            kkl_keep_alive_timer: Timer::default(),
            basic_setting_timer: Timer::default(),
            basic_setting_group: 60,
            basic_setting_watch: false,
            voltage_timer: Timer::default(),
            link_timer: Timer::default(),
            reconnect_timer: Timer::default(),
            expert_timer: Timer::default(),
            expert: None,
            reconnect: None,
            reconnect_pauses: reconnect::PAUSES_MS.to_vec(),
            trying: Arc::new(Mutex::new(false)),
            coming_back: false,
            came_back: None,
            protocol_order: String::new(),
            settings: AppSettings::default(),
            facts: ConnectFacts::default(),
            used_car_live_seconds: USED_CAR_LIVE_SECONDS,
            route: ConnectRoute::default(),
            prefer_protocol: String::new(),
            quiet: None,
            bmw_sims: Vec::new(),
            truck: None,
            truck_session: caruspex_protocols::J1939Session::new(),
            truck_request: None,
            #[cfg(mobile)]
            screen_kept_on: false,
        }
    }

    // --- Plumbing -----------------------------------------------------------

    fn emit(&self, event: &str, payload: impl Serialize) {
        self.sink
            .emit(event, serde_json::to_value(payload).unwrap_or(Value::Null));
    }
    // The frequent events hand their json! straight to the sink: through
    // `emit` the finished Value would be copied once more by to_value.
    fn log(&self, line: impl Into<String>) {
        self.sink.emit("log_line", json!({ "line": line.into() }));
    }
    fn busy(&self, active: bool) {
        // Nobody asked for the tries to get a connection back, and nothing
        // in the interface has to wait for them.
        if self.coming_back {
            return;
        }
        self.sink.emit("busy", json!({ "active": active }));
    }
    fn failed(&self, error: impl Into<String>) {
        self.emit("failed", json!({ "error": error.into() }));
    }
    /// A connection attempt starts: forget what the last one found out.
    fn begin_connect(&mut self, kind: LinkKind) {
        self.forget_can_link();
        self.network_vin.clear();
        self.facts = ConnectFacts {
            kind,
            ..ConnectFacts::default()
        };
    }
    /// Connecting failed: the error line and the checklist of the
    /// connection assistant, built from what the attempt found out.
    fn connect_failed(&mut self, error: impl Into<String>) {
        if let Some(quiet) = self.quiet.as_mut() {
            *quiet = Some(error.into());
            return;
        }
        // Cancelled by the user: that is no failure.
        if self.interrupted() {
            self.log(l("Verbinden abgebrochen.", "Connecting cancelled."));
            return;
        }
        let help = crate::advice::help_json(&connect_help(&self.facts));
        let link = match self.facts.kind {
            LinkKind::Usb => "serial",
            LinkKind::Bluetooth => "ble",
            LinkKind::Wifi => "tcp",
            LinkKind::Network => "enet",
            LinkKind::DcanCable => "dcan",
            LinkKind::Can => "can",
            LinkKind::Replay => "replay",
        };
        self.emit(
            "failed",
            json!({ "error": error.into(), "help": help, "link": link }),
        );
    }
    /// A port or interface did not open. Windows reports a port held by
    /// another program with its own sentence (serial.rs).
    fn port_failed(&mut self, error: &str) {
        self.facts.port_opened = Some(false);
        self.facts.port_busy = error.contains(l(
            ": belegt ein anderes Programm den Port?",
            ": is another program using the port?",
        ));
    }
    fn emit_live(&self, rows: &[LiveRow]) {
        if rows.is_empty() {
            return;
        }
        for row in rows {
            self.sink.live(row);
        }
        self.sink.live_values(rows);
    }
    /// The values of one tick of the live loop. The loop reads every 20 ms,
    /// but nobody reads a display that fast, and every event wakes the whole
    /// browser: the first goes out at once, the next ones together, ten
    /// times a second. No value is lost, each keeps the time it was read
    /// at, and the trip computer gets it right away.
    fn send_polled(&mut self, mut rows: Vec<LiveRow>) {
        // Read together, so one time for all: a recording puts them in one
        // line.
        if let Some(time) = rows.last().map(|r| r.time) {
            rows.iter_mut().for_each(|r| r.time = time);
        }
        for row in &rows {
            self.sink.live(row);
        }
        self.live_waiting.append(&mut rows);
    }
    /// After every tick of the live loop: sends what came in, or keeps it
    /// for the next tick.
    fn end_tick(&mut self) {
        // Held back only when the next tick comes within the gap, so a slow
        // adapter or a long interval never waits for another round.
        let next = Duration::from_millis(self.poll_timer.interval_ms);
        let hold = !self.live_timing
            && self
                .live_sent
                .is_some_and(|sent| sent.elapsed() + next <= LIVE_GAP);
        if !hold {
            self.send_waiting();
        }
    }
    /// Sends what the live loop still holds back.
    fn send_waiting(&mut self) {
        self.sink.send_lines();
        if self.live_waiting.is_empty() {
            return;
        }
        self.sink.live_values(&self.live_waiting);
        self.live_waiting.clear();
        self.live_sent = Some(Instant::now());
    }
    fn kkl_message(&self, message: impl Into<String>, is_error: bool) {
        self.emit(
            "kkl_message",
            json!({ "message": message.into(), "isError": is_error }),
        );
    }
    /// A scan or check should end: the user cancelled it, or the adapter it
    /// talks to is gone.
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst) || self.elm.known_lost()
    }

    fn set_elm_log(&mut self) {
        let sink = self.sink.clone();
        self.elm.set_log(Box::new(move |m: &str| {
            sink.emit("log_line", json!({ "line": m }));
        }));
    }

    /// Runs `f` with an Obd2 on the driver, keeping its batch memory.
    fn with_obd<R>(&mut self, f: impl FnOnce(&mut Obd2<'_>) -> R) -> R {
        let refused = std::mem::take(&mut self.batch_refused);
        let mut obd = Obd2::with_batch_memory(&mut self.elm, refused);
        let result = f(&mut obd);
        self.batch_refused = obd.into_batch_memory();
        result
    }

    // --- The loop -------------------------------------------------------------

    fn next_deadline(&self) -> Option<Instant> {
        [
            &self.poll_timer,
            &self.basic_setting_timer,
            &self.voltage_timer,
            &self.kkl_keep_alive_timer,
            &self.link_timer,
            &self.reconnect_timer,
            &self.expert_timer,
        ]
        .iter()
        .filter(|t| t.active)
        .filter_map(|t| t.next)
        .min()
    }

    pub fn run(mut self, rx: Receiver<Job>) {
        loop {
            let job = match self.next_deadline() {
                None => match rx.recv() {
                    Ok(job) => Some(job),
                    Err(_) => break,
                },
                Some(deadline) => {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    match rx.recv_timeout(wait) {
                        Ok(job) => Some(job),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            };
            #[cfg(mobile)]
            if job.as_ref().is_some_and(Job::measures_long) {
                self.keep_screen_on(true);
            }
            match job {
                Some(Job::Shutdown) => break,
                Some(job) => self.handle(job),
                None => {
                    self.guarded(Self::run_due_timers);
                }
            }
            #[cfg(mobile)]
            self.keep_screen_on(self.measuring());
        }
        self.shutdown();
    }

    /// Values come in one after another: live values, driving mode, own
    /// values, basic settings.
    #[cfg(any(mobile, test))]
    fn measuring(&self) -> bool {
        self.poll_timer.active || self.basic_setting_timer.active
    }

    /// The phone's screen stays on while something is measured. Only a
    /// change goes over to the system.
    #[cfg(mobile)]
    fn keep_screen_on(&mut self, on: bool) {
        if self.screen_kept_on != on {
            self.screen_kept_on = on;
            #[cfg(target_os = "android")]
            crate::android::keep_screen_on(on);
            #[cfg(target_os = "ios")]
            crate::ios::keep_screen_on(on);
        }
    }

    fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        // What was in flight has ended; the adapter still gets its close.
        self.interrupt.store(false, Ordering::SeqCst);
        self.stop_live();
        self.elm.disconnect();
        if let Some(mut kwp) = self.kwp.take() {
            kwp.disconnect();
        }
    }

    /// Runs every timer whose time has come (one tick each).
    pub fn run_due_timers(&mut self) {
        let now = Instant::now();
        if self.poll_timer.due(now) {
            self.poll_tick();
            // The interval counts from the start of the tick: a slow adapter
            // goes straight on to the next round instead of idling another
            // interval, a fast one still gets no more ticks than the
            // interval allows.
            self.poll_timer.rearm_from(now);
        }
        if self.basic_setting_timer.due(now) {
            self.basic_setting_tick();
            self.basic_setting_timer.rearm();
        }
        if self.voltage_timer.due(now) {
            self.voltage_tick();
            self.voltage_timer.rearm();
        }
        if self.kkl_keep_alive_timer.due(now) {
            self.kkl_keep_alive_tick();
            self.kkl_keep_alive_timer.rearm();
        }
        if self.link_timer.due(now) {
            self.link_tick();
            self.link_timer.rearm();
        }
        if self.expert_timer.due(now) {
            self.expert_tick();
            self.expert_timer.rearm();
        }
        if self.reconnect_timer.due(now) {
            self.reconnect_tick();
        }
        self.check_link();
    }

    pub fn handle(&mut self, job: Job) {
        // A scan page waits for the end of its scan; after a panic that
        // end has to come from here.
        let finished = scan_finished_event(&job);
        let ran = self.guarded(|worker| {
            if job.opens_something() || matches!(job, Job::Close | Job::Shutdown) {
                worker.forget_reconnect();
            }
            worker.send_waiting();
            worker.carry_out(job);
            worker.check_link();
        });
        if !ran && let Some((event, payload)) = finished {
            self.sink.emit(event, payload);
        }
    }

    /// Runs one job or timer round. A panic in it (a decoder that trips
    /// over a reply nobody expected) ends that job only: without this the
    /// worker thread would be gone, the interface would stay busy and
    /// every later click would be dropped without a word. False after a
    /// panic.
    fn guarded(&mut self, work: impl FnOnce(&mut Self)) -> bool {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(self)));
        if run.is_err() {
            self.recover_from_panic();
        }
        run.is_ok()
    }

    /// After a panic: the drivers may be half way through an exchange, so
    /// they are dropped without another word to the adapter (that word could
    /// trip over the same reply). The crash report comes from the panic hook.
    fn recover_from_panic(&mut self) {
        let mut elm = Elm327::new();
        elm.set_interrupt(self.interrupt.clone());
        let old_elm = std::mem::replace(&mut self.elm, elm);
        // Over CAN the end of the connection closes it below.
        let kkl_was_open = self.kwp.is_some() && !self.kkl_on_can;
        let kwp = self.kwp.take();
        let truck = self.truck.take();
        // Some links say goodbye to the car when dropped; a second panic
        // there is caught as well.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            drop(kwp);
            drop(truck);
            drop(old_elm);
        }));
        self.set_elm_log();
        self.apply_settings(self.settings.clone());
        self.abandon_try();
        self.interrupt.store(false, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.end_connection())).is_err()
        {
            self.can_link = None;
            self.obd_ready = false;
        }
        if kkl_was_open {
            // The pages of the K-line only listen to this.
            self.close_kkl();
        }
        self.busy(false);
        self.emit("closed", json!({}));
    }

    fn carry_out(&mut self, job: Job) {
        match job {
            Job::OpenSerial {
                device,
                baud,
                protocol_order,
            } => self.open_serial(&device, baud, &protocol_order),
            Job::OpenTcp {
                host,
                port,
                protocol_order,
            } => self.open_tcp(&host, port, &protocol_order),
            Job::OpenDemo => self.open_demo(),
            Job::OpenEnet { host } => self.open_enet(&host),
            Job::OpenDcan { device } => self.open_dcan(&device),
            Job::OpenCan { spec } => self.open_can(&spec),
            Job::RefuseCan => self.refuse_can(),
            Job::ScanBle { milliseconds } => self.scan_ble(milliseconds),
            Job::OpenBle {
                id,
                name,
                kinds,
                protocol_order,
            } => self.open_ble(&id, &name, kinds, &protocol_order),
            Job::OpenReplay {
                path,
                real_time,
                protocol_order,
            } => self.open_replay(&path, real_time, &protocol_order),
            Job::OpenRemembered { route, then } => self.open_remembered(route, *then),
            Job::OpenTransport {
                transport,
                protocol_order,
            } => {
                self.route = ConnectRoute {
                    kind: "transport".into(),
                    ..ConnectRoute::default()
                };
                self.busy(true);
                self.set_elm_log();
                self.begin_connect(LinkKind::Usb);
                let ok = self.finish_connect(transport, &protocol_order, true);
                self.busy(false);
                if ok {
                    self.refresh_status_and_faults();
                }
            }
            Job::Close => {
                // WorkerHandle::close cut short what ran before; the close
                // itself talks to the adapter normally again.
                self.interrupt.store(false, Ordering::SeqCst);
                self.cancel.store(false, Ordering::SeqCst);
                self.close_adapter();
            }
            Job::StartRecording(path) => self.start_recording(&path),
            Job::StopRecording => self.stop_recording(),
            Job::ReadFaults => self.refresh_status_and_faults(),
            Job::ClearFaults => self.clear_faults(),
            Job::ReadDetails => self.read_details(),
            Job::LiveRun(run) => self.live_run = run,
            Job::StartLive(pids) => {
                self.watch.allowed = true;
                self.live_timing = false;
                self.start_live(pids);
            }
            Job::StartTiming(pids) => {
                self.watch.allowed = false;
                self.live_timing = true;
                self.start_live(pids);
            }
            Job::StopLive => self.stop_live(),
            Job::SendRaw(command) => self.send_raw(&command),
            Job::ReadMonitors => self.read_monitors(),
            Job::ReadLifetime => self.read_lifetime(),
            Job::HealthCheck(seconds) => self.run_health_check(seconds),
            Job::UsedCarCheck(papers_vin) => self.run_used_car_check(&papers_vin),
            Job::ProbeAdapter => self.probe_adapter(),
            Job::BruteForceClear(attempts) => self.brute_force_clear(attempts),
            Job::StartVoltagePoll(ms) => self.start_voltage_poll(ms),
            Job::StopVoltagePoll => self.voltage_timer.stop(),
            Job::ReadCustom(keys) => self.read_custom(&keys),
            Job::ReadCarValues(keys) => self.read_car_values(&keys),
            Job::StartCustomPoll(keys) => {
                self.live_timing = false;
                self.start_custom_poll(keys);
            }
            Job::ImportCustomCsv(path) => self.import_custom_csv(&path),
            Job::ScanUds(family) => self.scan_uds(&family),
            Job::AskLeftOutUnit(request) => self.ask_left_out_unit(request),
            Job::ClearUdsEcu {
                request,
                response,
                extended29,
                name,
            } => self.clear_uds_ecu(request, response, extended29, &name),
            Job::ExpertSend {
                request,
                response,
                extended29,
                hex,
                confirmed,
            } => self.expert_send((request, response, extended29), &hex, confirmed),
            Job::ExpertEnd => self.expert_end(),
            Job::OpenKkl {
                device,
                ecu_address,
            } => self.open_kkl(&device, ecu_address),
            Job::CloseKkl => self.close_kkl(),
            Job::StartBasicSetting(group) => self.start_basic_setting(group),
            Job::WatchGroup(group) => self.watch_group(group),
            Job::StopBasicSetting => self.stop_basic_setting(),
            Job::ScanAllEcus {
                device,
                clear_attempts,
            } => self.scan_all_ecus(&device, clear_attempts),
            Job::ReadAdaptation(channel) => self.read_adaptation_channel(channel),
            Job::ActuatorTest => self.run_actuator_test(),
            Job::KklCableCheck(device) => self.kkl_cable_check(&device),
            Job::KklFirstTest(device) => self.kkl_first_test(&device),
            Job::ScanBmw { device, clear } => self.scan_bmw(&device, clear),
            Job::ClearBmwUnit {
                device,
                address,
                protocol,
            } => self.clear_bmw_unit(&device, address, &protocol),
            Job::ApplySettings(values) => self.apply_settings(values),
            Job::SetTruck(rate) => self.truck_request = rate,
            Job::Shutdown => self.shutdown(),
        }
    }

    /// Applies the settings. Called at startup and after every change; also
    /// takes effect during a running measurement.
    pub fn apply_settings(&mut self, values: AppSettings) {
        self.settings = values;
        if !self.settings.watch_faults {
            let unread = self.watch.switched_off();
            if unread {
                self.emit("fault_watch", json!({ "read": true }));
            }
        }
        // Update running timers right away, otherwise a change would only
        // take effect after the next connection.
        self.poll_timer
            .set_interval(self.settings.poll_interval_ms.max(0) as u64);
        self.basic_setting_timer
            .set_interval(self.settings.basic_setting_interval_ms.max(0) as u64);

        self.elm
            .set_timeout_scale(f64::from(self.settings.timeout_percent) / 100.0);
        self.elm
            .set_adaptive_timing(match self.settings.adaptive_timing {
                2 => AdaptiveTiming::Aggressive,
                1 => AdaptiveTiming::Auto,
                _ => AdaptiveTiming::Standard,
            });
        self.elm.set_verbose(self.settings.log_raw);
        self.apply_session_setting();
    }

    #[cfg(test)]
    pub fn live_running(&self) -> bool {
        self.poll_timer.active
    }
}

#[cfg(test)]
mod no_can_tests;
#[cfg(test)]
mod reconnect_tests;
#[cfg(test)]
mod tests;

/// The event that ends a scan page's run, as a cancelled scan sends it.
fn scan_finished_event(job: &Job) -> Option<(&'static str, Value)> {
    let counts = |extra: Option<(&str, &str)>| {
        let mut payload = json!({ "present": 0, "withFaults": 0, "cancelled": true });
        if let Some((key, text)) = extra {
            payload[key] = json!(text);
        }
        payload
    };
    match job {
        Job::ScanAllEcus { .. } => Some(("scan_finished", counts(None))),
        Job::ScanUds(_) => Some(("uds_scan_finished", counts(Some(("note", ""))))),
        Job::ScanBmw { .. } => Some(("bmw_scan_finished", counts(Some(("error", ""))))),
        Job::ReadCarValues(_) => Some(("car_values_finished", json!({ "cancelled": true }))),
        Job::ScanBle { .. } => Some(("ble_scan_finished", json!({ "devices": [], "error": "" }))),
        _ => None,
    }
}
