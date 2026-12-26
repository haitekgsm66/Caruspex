use std::sync::Mutex;

use caruspex_demo::{DemoOptions, DemoTransport};
use caruspex_record::built_in_packs;

use super::watch::LOOK_EVERY;
use super::*;

#[derive(Default)]
pub struct Collect(pub Mutex<Vec<(String, Value)>>);

impl Sink for Collect {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}

impl Collect {
    pub fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
    pub fn named(events: &[(String, Value)], name: &str) -> Vec<Value> {
        events
            .iter()
            .filter(|(e, _)| e == name)
            .map(|(_, p)| p.clone())
            .collect()
    }
    /// The rows of every `live_values` event.
    fn live_rows(events: &[(String, Value)]) -> Vec<Value> {
        Self::named(events, "live_values")
            .iter()
            .flat_map(|v| v["rows"].as_array().cloned().unwrap_or_default())
            .collect()
    }
}

fn demo_worker() -> (Worker, Arc<Collect>) {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    let options = DemoOptions {
        latency_scale: 0.0,
        // The engine runs from the start, so the live values move.
        engine_start_seconds: 0.0,
        ..DemoOptions::default()
    };
    worker.handle(Job::OpenTransport {
        transport: Box::new(DemoTransport::new(options)),
        protocol_order: "6".into(),
    });
    (worker, sink)
}

#[test]
fn connects_and_reads_status_and_faults() {
    let (_worker, sink) = demo_worker();
    let events = sink.take();
    let connected = Collect::named(&events, "connected");
    assert_eq!(connected.len(), 1, "{events:?}");
    assert!(!connected[0]["protocol"].as_str().unwrap().is_empty());
    let status = Collect::named(&events, "status");
    assert_eq!(status[0]["row"]["valid"], true);
    let faults = Collect::named(&events, "faults");
    let rows = faults[0]["rows"].as_array().unwrap();
    assert!(!rows.is_empty(), "the demo car has stored codes");
    assert!(rows.iter().any(|r| r["stored"] == true));
    assert!(
        !Collect::named(&events, "supported_pids")[0]["pids"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // busy goes on and off in pairs.
    let busy = Collect::named(&events, "busy");
    assert_eq!(busy.last().unwrap()["active"], false);
}

pub fn quick_demo() -> Box<dyn Transport> {
    Box::new(DemoTransport::new(DemoOptions {
        latency_scale: 0.0,
        ..DemoOptions::default()
    }))
}

fn log_lines(events: &[(String, Value)]) -> Vec<String> {
    Collect::named(events, "log_line")
        .iter()
        .filter_map(|v| v["line"].as_str().map(str::to_string))
        .collect()
}

/// What the phone keeps its screen on for.
#[test]
fn measuring_is_reading_values_and_nothing_else() {
    let (mut worker, _sink) = demo_worker();
    assert!(!worker.measuring(), "connected alone does not count");
    worker.handle(Job::StartLive(vec![0x0D, 0x0C, 0x05, 0x42]));
    assert!(worker.measuring());
    worker.handle(Job::StopLive);
    assert!(!worker.measuring());
    worker.handle(Job::StartLive(vec![0x0D]));
    worker.handle(Job::Close);
    assert!(!worker.measuring());
    assert!(Job::HealthCheck(60).measures_long());
    assert!(!Job::ReadFaults.measures_long());
}

#[test]
fn connected_reports_the_way_it_went() {
    let (_worker, sink) = demo_worker();
    let events = sink.take();
    let route = &Collect::named(&events, "connected")[0]["route"];
    assert_eq!(route["kind"], "transport");
    assert_eq!(route["protocol"], "6");
}

#[test]
fn a_remembered_port_that_is_gone_falls_back_to_the_search() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    // A port that does not exist on any computer; the fallback is the
    // demo car, with the remembered protocol in front of the order.
    worker.handle(Job::OpenRemembered {
        route: ConnectRoute {
            kind: "serial".into(),
            device: "caruspex-no-such-port".into(),
            baud: 38400,
            protocol: "6".into(),
            ..ConnectRoute::default()
        },
        then: Box::new(Job::OpenTransport {
            transport: quick_demo(),
            protocol_order: "16".into(),
        }),
    });
    let events = sink.take();
    assert!(
        Collect::named(&events, "failed").is_empty(),
        "the quiet attempt reports nothing: {events:?}"
    );
    assert_eq!(Collect::named(&events, "connected").len(), 1);
    let lines = log_lines(&events);
    assert!(lines.iter().any(|l| l.contains("caruspex-no-such-port")));
    // Protocol 6 first: the K-line protocol 1 was never tried.
    assert!(!lines.iter().any(|l| l.contains(" 1 (")), "{lines:?}");
    assert!(worker.prefer_protocol.is_empty());
    assert!(worker.quiet.is_none());
}

#[test]
fn without_a_remembered_way_failures_are_reported_as_before() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::OpenRemembered {
        route: ConnectRoute {
            kind: "serial".into(),
            device: "caruspex-no-such-port".into(),
            ..ConnectRoute::default()
        },
        then: Box::new(Job::OpenSerial {
            device: "caruspex-no-such-port-either".into(),
            baud: 38400,
            protocol_order: "6".into(),
        }),
    });
    let events = sink.take();
    // Only the search the user asked for says it failed.
    let failed = Collect::named(&events, "failed");
    assert_eq!(failed.len(), 1, "{events:?}");
    assert!(failed[0]["help"].is_object() || failed[0]["help"].is_array());
}

#[test]
fn details_bring_vin_and_freeze_frames() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::ReadDetails);
    let events = sink.take();
    let info = &Collect::named(&events, "vehicle_info")[0];
    assert_eq!(info["vin"], DemoTransport::vin());
    assert!(
        !Collect::named(&events, "freeze_frames")[0]["frames"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!Collect::live_rows(&events).is_empty());
}

/// The pages show whether the measurement runs. A scan or a check ends it
/// without any page having asked for that.
#[test]
fn the_pages_hear_when_the_measurement_ends() {
    let (mut worker, sink) = demo_worker();
    let states = |events: &[(String, Value)]| -> Vec<bool> {
        Collect::named(events, "live_state")
            .iter()
            .map(|e| e["running"].as_bool().unwrap())
            .collect()
    };
    sink.take();
    worker.handle(Job::LiveRun(7));
    worker.handle(Job::StartLive(vec![0x0C]));
    let events = sink.take();
    assert_eq!(states(&events), [true]);
    assert_eq!(Collect::named(&events, "live_state")[0]["run"], 7);
    worker.handle(Job::HealthCheck(0));
    let events = sink.take();
    assert_eq!(states(&events), [false]);
    assert_eq!(Collect::named(&events, "live_state")[0]["run"], 7);
    // Nothing runs any more, so nothing ends.
    worker.handle(Job::StopLive);
    assert!(states(&sink.take()).is_empty());
    // A lost link says so itself. If the measurement ended first, the pages
    // could not tell which values go on when the link is back.
    worker.handle(Job::StartLive(vec![0x0C]));
    sink.take();
    worker.lose_link("out of range");
    let events = sink.take();
    assert!(!worker.live_running());
    assert!(states(&events).is_empty(), "{events:?}");
    assert_eq!(Collect::named(&events, "closed").len(), 1);
}

#[test]
fn live_loop_reads_values_and_stops() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::StartLive(vec![0x0C, 0x0D, 0x05]));
    assert!(worker.live_running());
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(25));
        worker.run_due_timers();
    }
    worker.handle(Job::StopLive);
    assert!(!worker.live_running());
    let events = sink.take();
    // Whole ticks with all their values, not one event per value.
    let ticks = Collect::named(&events, "live_values");
    assert!((1..=3).contains(&ticks.len()), "{ticks:?}");
    assert!(
        ticks
            .iter()
            .all(|t| t["rows"].as_array().unwrap().len() % 3 == 0)
    );
    let values = Collect::live_rows(&events);
    assert!(values.iter().any(|v| v["pid"] == 0x0C), "{values:?}");
    assert!(values.iter().all(|v| v["time"].as_f64().unwrap() > 0.0));
}

/// The loop reads every 20 ms, the window hears of it ten times a second:
/// the first tick at once, what came in since then together, and the rest
/// with the stop. Every value arrives, with the time it was read at.
#[test]
fn the_live_loop_sends_ten_events_a_second_and_loses_nothing() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    let ticks = |worker: &mut Worker, job: Job| {
        worker.handle(job);
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(5));
            worker.poll_tick();
        }
        let sent = Collect::named(&sink.take(), "live_values").len();
        worker.handle(Job::StopLive);
        (sent, sink.take())
    };
    worker.handle(Job::StartLive(vec![0x0C, 0x0D]));
    worker.poll_tick();
    let first = sink.take();
    assert_eq!(Collect::live_rows(&first).len(), 2, "{first:?}");
    worker.poll_tick();
    worker.poll_tick();
    worker.handle(Job::StopLive);
    let events = sink.take();
    let rows = Collect::live_rows(&events);
    assert_eq!(rows.len(), 4, "{events:?}");
    let time = |n: usize| rows[n]["time"].as_f64().unwrap();
    assert!(time(0) == time(1) && time(1) < time(2) && time(2) == time(3));
    // The values come before the word that the loop has ended.
    let at = |name: &str| events.iter().position(|(e, _)| e == name).unwrap();
    assert!(at("live_values") < at("live_state"));

    // An acceleration is timed with every value at once.
    let (sent, _) = ticks(&mut worker, Job::StartTiming(vec![0x0D]));
    assert_eq!(sent, 12);
    // Ticks further apart than the gap wait for nothing.
    let slow = AppSettings {
        poll_interval_ms: 500,
        ..AppSettings::default()
    };
    worker.apply_settings(slow);
    let (sent, _) = ticks(&mut worker, Job::StartLive(vec![0x0D]));
    assert_eq!(sent, 12);
}

/// The window's way of the log lines: held while the live loop reads.
#[derive(Default)]
struct HoldingSink {
    lines: crate::line_hold::LineHold,
    shown: Mutex<Vec<usize>>,
}

impl Sink for HoldingSink {
    fn emit(&self, event: &str, payload: Value) {
        if event == "log_line" {
            self.show(self.lines.add(payload["line"].as_str().unwrap()));
        }
    }
    fn hold_lines(&self, on: bool) {
        self.lines.set(on);
    }
    fn send_lines(&self) {
        self.show(self.lines.release());
    }
}

impl HoldingSink {
    fn show(&self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.shown.lock().unwrap().push(lines.len());
        }
    }
    fn take(&self) -> Vec<usize> {
        std::mem::take(&mut *self.shown.lock().unwrap())
    }
}

/// The raw log writes a line for every request: those of the live loop
/// reach the window together, and none stays back.
#[test]
fn the_log_lines_of_the_live_loop_come_together() {
    let sink = Arc::new(HoldingSink::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: quick_demo(),
        protocol_order: "6".into(),
    });
    worker.handle(Job::StartLive(vec![0x0C, 0x0D]));
    worker.poll_tick();
    assert_eq!(sink.take().last(), Some(&1), "the first tick goes at once");
    worker.poll_tick();
    worker.poll_tick();
    assert!(sink.take().is_empty());
    worker.handle(Job::StopLive);
    // Both ticks, then the line that the measurement stopped.
    assert_eq!(sink.take(), [2, 1]);
}

/// The battery page keeps asking for the voltage and the EV page for its
/// values until somebody stops them: a new measurement ends both, so every
/// round of the adapter is its own.
#[test]
fn a_new_measurement_ends_the_one_before() {
    let (mut worker, _sink) = demo_worker();
    worker.handle(Job::StartVoltagePoll(400));
    assert!(worker.voltage_timer.active);
    worker.handle(Job::StartLive(vec![0x0c]));
    assert!(!worker.voltage_timer.active, "still asks for the voltage");
    assert!(worker.poll_timer.active);

    let key = built_in_packs()[0].key;
    worker.handle(Job::StartCustomPoll(vec![key]));
    assert_eq!(worker.custom_poll_keys, vec![key]);
    worker.handle(Job::StartLive(vec![0x0d]));
    assert!(worker.custom_poll_keys.is_empty(), "still polls old values");
    assert!(worker.poll_timer.active);
}

#[test]
fn clearing_empties_the_demo_memory() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::ClearFaults);
    let events = sink.take();
    let faults = Collect::named(&events, "faults");
    let stored = faults[0]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["stored"] == true)
        .count();
    assert_eq!(stored, 0);
}

#[test]
fn health_check_reports_a_score() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::HealthCheck(1));
    let events = sink.take();
    let result = &Collect::named(&events, "health_result")[0]["row"];
    let score = result["score"].as_i64().unwrap();
    assert!((0..=100).contains(&score), "{result}");
    assert!(result["checksRun"].as_i64().unwrap() > 0);
    let progress = Collect::named(&events, "health_progress");
    assert_eq!(progress.last().unwrap()["percent"], 100);
    // The component tests go out as well, for the history of the garage.
    let tests = Collect::named(&events, "monitor_results");
    assert_eq!(tests.len(), 1);
    let rows = tests[0]["rows"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["id"] == "21:80"), "{rows:?}");
}

#[test]
fn the_same_test_of_two_units_keeps_two_ids() {
    let test = |test_id, ecu: &str| caruspex_protocols::MonitorResult {
        component_id: 0x21,
        test_id,
        ecu_source: ecu.into(),
        ..Default::default()
    };
    let rows =
        super::convert::monitor_rows(&[test(0x80, "7E8"), test(0x80, "7E9"), test(0x81, "7E8")]);
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["21:80:7E8", "21:80:7E9", "21:81"]);
}

/// The adapter and the bus work, but the car answers no question.
struct Unanswered(Vec<u8>);

impl Transport for Unanswered {
    fn write(&mut self, data: &[u8]) -> bool {
        let answer = match String::from_utf8_lossy(data).trim() {
            "ATZ" | "ATI" => "ELM327 v1.5",
            "ATDPN" => "6",
            "ATDP" => "ISO 15765-4 (CAN 11/500)",
            "0100" => "410000000000",
            line if line.starts_with("AT") => "OK",
            _ => "NO DATA",
        };
        self.0 = format!("{answer}\r\r>").into_bytes();
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        "unanswered".into()
    }
}

#[test]
fn a_car_that_answers_nothing_gets_no_points_and_no_colour() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.used_car_live_seconds = 1;
    worker.handle(Job::OpenTransport {
        transport: Box::new(Unanswered(Vec::new())),
        protocol_order: "6".into(),
    });
    sink.take();
    worker.handle(Job::HealthCheck(1));
    let events = sink.take();
    let row = &Collect::named(&events, "health_result")[0]["row"];
    assert_eq!(row["score"], -1, "{row}");
    assert_eq!(row["grade"], -1, "{row}");
    assert_eq!(row["checksRun"], 0, "{row}");
    assert!(row["findings"].as_array().unwrap().is_empty(), "{row}");
    worker.handle(Job::UsedCarCheck(String::new()));
    let events = sink.take();
    let row = &Collect::named(&events, "used_car_result")[0]["row"];
    assert_eq!(row["healthScore"], -1, "{row}");
    assert_eq!(row["light"], -1, "{row}");
}

fn items(row: &Value) -> Vec<String> {
    row["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn used_car_check_on_the_demo_car() {
    let (mut worker, sink) = demo_worker();
    worker.used_car_live_seconds = 1;
    sink.take();
    worker.handle(Job::UsedCarCheck("YCX DE15C7 MC048217".into()));
    let events = sink.take();
    let row = &Collect::named(&events, "used_car_result")[0]["row"];
    assert_eq!(row["vin"], DemoTransport::vin());
    assert_eq!(row["papersVin"], DemoTransport::vin());
    assert!(!row["vehicle"].as_str().unwrap().is_empty());
    assert_eq!(row["modelYear"], 2021);
    // PID A6, the cluster and the ABS, and they agree.
    let mileage = row["mileage"].as_array().unwrap();
    assert_eq!(mileage.len(), 3, "{row}");
    assert!(mileage[2]["km"].as_f64().unwrap() > 48_000.0);
    let ids = items(row);
    for id in [
        "vehicle",
        "vin_matches_papers",
        "mileage_consistent",
        "mileage_fits_age",
        "not_cleared_recently",
        "readiness_open",
        "faults_stored",
        "health",
    ] {
        assert!(ids.iter().any(|i| i == id), "{id} missing in {ids:?}");
    }
    assert!(ids.iter().any(|i| i == "lifetime_fits_odometer"), "{ids:?}");
    assert_eq!(row["lifetime"]["confirmed"], false);
    assert!(row["lifetime"]["distanceKm"].as_f64().unwrap() > 48_000.0);
    // Stored faults and open monitors, but nothing hidden: yellow.
    assert_eq!(row["light"], 1, "{ids:?}");
    assert_eq!(row["storedFaults"], 2);
    assert!(row["distanceSinceClearKm"].as_f64().unwrap() > 1800.0);
    assert!(row["healthScore"].as_i64().unwrap() >= 0);
    assert!(!row["electric"].as_bool().unwrap());
    assert!(!row["questions"].as_array().unwrap().is_empty());
    let progress = Collect::named(&events, "used_car_progress");
    assert_eq!(progress.last().unwrap()["percent"], 100);
}

#[test]
fn lifetime_values_of_the_demo_car() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::ReadLifetime);
    let events = sink.take();
    let row = &Collect::named(&events, "lifetime")[0]["row"];
    let near = |key: &str, value: f64, margin: f64| {
        let got = row[key].as_f64().unwrap();
        assert!((got - value).abs() < margin, "{key}: {got}");
    };
    near("consumption", 7.2, 0.1);
    near("recentConsumption", 6.8, 0.2);
    near("engineHours", 1148.0, 1.0);
    near("averageSpeed", 42.0, 0.5);
}

#[test]
fn lifetime_values_without_a_car_are_null() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::ReadLifetime);
    let events = sink.take();
    assert!(Collect::named(&events, "lifetime")[0]["row"].is_null());
}

#[test]
fn used_car_check_after_clearing_is_red() {
    let (mut worker, sink) = demo_worker();
    worker.used_car_live_seconds = 1;
    worker.handle(Job::ClearFaults);
    sink.take();
    worker.handle(Job::UsedCarCheck(String::new()));
    let events = sink.take();
    let row = &Collect::named(&events, "used_car_result")[0]["row"];
    let ids = items(row);
    assert!(ids.iter().any(|i| i == "cleared_recently"), "{ids:?}");
    // P0171 and P0420 are permanent: they survive mode 04.
    assert!(ids.iter().any(|i| i == "cleared_but_permanent"), "{ids:?}");
    assert_eq!(row["permanentFaults"], 2);
    assert_eq!(row["light"], 2);
    // No VIN from the papers: listed as not checked.
    assert_eq!(row["notChecked"].as_array().unwrap().len(), 1);
}

#[test]
fn used_car_check_needs_a_connection() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::UsedCarCheck(String::new()));
    let events = sink.take();
    assert_eq!(Collect::named(&events, "failed").len(), 1);
    assert!(Collect::named(&events, "used_car_result").is_empty());
}

#[test]
fn uds_scan_finds_the_demo_units() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    // The generic sweep asks the engine first; the demo answers on
    // 7E0, 7E1 and four body units.
    worker.handle(Job::ScanUds("".into()));
    let events = sink.take();
    let started = &Collect::named(&events, "uds_scan_started")[0];
    assert_eq!(started["generic"], true);
    let found = Collect::named(&events, "uds_ecu_result");
    assert!(found.len() >= 4, "{found:?}");
    assert!(found.iter().any(|r| r["row"]["request"] == 0x7E0));
    let finished = &Collect::named(&events, "uds_scan_finished")[0];
    assert_eq!(finished["present"].as_u64().unwrap() as usize, found.len());
    assert_eq!(finished["cancelled"], false);
}

/// A protocol typed by hand says nothing about the car: its faults can still
/// be read, and the scan asks for a new connection.
#[test]
fn a_protocol_typed_by_hand_is_not_blamed_on_the_car() {
    let (mut worker, sink) = demo_worker();
    worker.handle(Job::SendRaw("ATSP0".into()));
    sink.take();
    worker.handle(Job::ReadFaults);
    let events = sink.take();
    let faults = Collect::named(&events, "faults");
    assert!(!faults[0]["rows"].as_array().unwrap().is_empty());
    worker.handle(Job::ScanUds("".into()));
    let finished = &Collect::named(&sink.take(), "uds_scan_finished")[0];
    let note = finished["note"].as_str().unwrap();
    assert!(note.contains("neu verbinden"), "{note}");
}

/// The page cannot name an address of its own: only what the last scan found
/// is cleared.
#[test]
fn only_a_unit_of_the_last_scan_is_cleared() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    let clear = |worker: &mut Worker, request: u32, response: u32| {
        worker.handle(Job::ClearUdsEcu {
            request,
            response,
            extended29: false,
            name: "Engine".into(),
        });
        Collect::named(&sink.take(), "uds_clear_result")[0]["ok"] == true
    };
    assert!(!clear(&mut worker, 0x7E0, 0x7E8), "before any scan");
    worker.handle(Job::ScanUds("".into()));
    sink.take();
    assert!(!clear(&mut worker, 0x123, 0x12B));
    assert!(!clear(&mut worker, 0x7E0, 0x123));
    assert!(clear(&mut worker, 0x7E0, 0x7E8));
}

/// The unit that can set off the alarm of an MG is not asked by any scan, the
/// page learns that it was left out, and it is asked when the user picks it.
#[test]
fn a_scan_leaves_out_what_can_set_off_the_alarm() {
    let (mut worker, sink) = demo_worker();
    let asks_740 = |events: &[(String, Value)]| {
        Collect::named(events, "uds_scan_progress")
            .iter()
            .any(|p| p["request"] == 0x740)
    };
    let total = |events: &[(String, Value)]| {
        let started = &Collect::named(events, "uds_scan_started")[0];
        (
            started["total"].as_u64().unwrap(),
            started["leftOut"].as_array().unwrap().clone(),
        )
    };
    // The demo car is no MG: the sweep asks every address.
    sink.take();
    worker.handle(Job::ScanUds("".into()));
    let events = sink.take();
    assert!(asks_740(&events));
    let (all, left_out) = total(&events);
    assert!(left_out.is_empty());

    // An MG by its VIN: the sweep, its own list and the list of another
    // brand that holds the same address.
    worker.car_family = Some("MG".into());
    for family in ["", "MG", "HYUNDAI"] {
        worker.handle(Job::ScanUds(family.into()));
        let events = sink.take();
        assert!(!asks_740(&events), "{family}");
        if family.is_empty() {
            let (asked, left_out) = total(&events);
            assert_eq!(asked, all - 1);
            assert_eq!(left_out.len(), 1);
            assert_eq!(left_out[0]["request"], 0x740);
        }
    }
    // Its VIN could not be read, but its list was chosen.
    worker.car_family = None;
    worker.handle(Job::ScanUds("MG".into()));
    let events = sink.take();
    assert!(!asks_740(&events));
    assert_eq!(total(&events).1.len(), 1);

    // Picked: asked once. The demo car has nothing there.
    worker.handle(Job::AskLeftOutUnit(0x740));
    let events = sink.take();
    let result = &Collect::named(&events, "uds_left_out_result")[0];
    assert_eq!(result["request"], 0x740);
    assert_eq!(result["present"], false);
    // Nothing the scan did not leave out is asked this way.
    worker.handle(Job::AskLeftOutUnit(0x740));
    worker.handle(Job::AskLeftOutUnit(0x760));
    assert!(Collect::named(&sink.take(), "uds_left_out_result").is_empty());
    // One that answers comes with its faults, like a unit of the scan.
    worker.left_out = vec![caruspex_data::ecu_addresses::ecu_from_ids(
        0x760, 0x768, false, "ABS",
    )];
    worker.handle(Job::AskLeftOutUnit(0x760));
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "uds_left_out_result")[0]["present"],
        true
    );
    assert_eq!(
        Collect::named(&events, "uds_ecu_result")[0]["row"]["request"],
        0x760
    );
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false
    );
}

/// The values of the app that ask the body control unit of an MG are marked,
/// so the pages do not read them by themselves; nothing else is marked.
#[test]
fn values_that_can_set_off_the_alarm_are_marked() {
    use caruspex_vehicles::catalog;
    let mut marked = 0;
    for (id, g) in catalog::all().iter().enumerate() {
        if !["MG", "Hyundai", "Subaru"].contains(&g.brand) {
            continue;
        }
        for pack in crate::knowledge::obdb_packs(Some(id), 0)
            .as_array()
            .unwrap()
        {
            for v in pack["values"].as_array().unwrap() {
                let alarm = v["alarm"] == true;
                if g.brand != "MG" {
                    assert!(!alarm, "{} {v}", g.brand);
                    continue;
                }
                if v["header"] == "740" {
                    assert!(alarm, "{v}");
                }
                marked += usize::from(alarm);
                // The battery, charger and motor values stay as they were.
                let name = v["name"].as_str().unwrap();
                assert!(!(alarm && name.contains("attery")), "{name}");
            }
        }
    }
    assert!(marked > 30, "{marked}");
    assert!(crate::knowledge::alarm_notice("MG").contains("MG"));
    assert!(crate::knowledge::alarm_notice("Hyundai").is_empty());
    assert!(crate::knowledge::alarm_notice("").is_empty());
}

fn demo_worker_with(adapter: caruspex_demo::DemoAdapter) -> (Worker, Arc<Collect>) {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    let options = DemoOptions {
        adapter,
        latency_scale: 0.0,
        engine_start_seconds: 0.0,
        ..DemoOptions::default()
    };
    worker.handle(Job::OpenTransport {
        transport: Box::new(DemoTransport::new(options)),
        protocol_order: "6".into(),
    });
    (worker, sink)
}

#[test]
fn an_obdlink_ex_reaches_the_body_unit_on_the_ms_can_and_comes_back() {
    use caruspex_demo::DemoAdapter;
    let (mut worker, sink) = demo_worker_with(DemoAdapter::ObdLinkEx);
    let events = sink.take();
    let connected = &Collect::named(&events, "connected")[0];
    assert_eq!(connected["stnBuses"], json!(["ms"]));

    worker.handle(Job::ScanUds("FORD@MS".into()));
    let events = sink.take();
    let found = Collect::named(&events, "uds_ecu_result");
    assert_eq!(found.len(), 1, "{events:?}");
    assert_eq!(found[0]["row"]["request"], 0x726);
    // The row and the start of the scan name the bus, for the X-ray view.
    assert_eq!(found[0]["row"]["bus"], "ms");
    assert_eq!(Collect::named(&events, "uds_scan_started")[0]["bus"], "ms");
    assert_eq!(worker.elm.stn_bus(), StnBus::HighSpeed);
    assert!(worker.elm.request("0100", 0x01, 2000).ok());

    // The SW-CAN is not there on the EX: the scan says why.
    worker.handle(Job::ScanUds("GM@SW".into()));
    let events = sink.take();
    let finished = &Collect::named(&events, "uds_scan_finished")[0];
    assert_eq!(finished["present"], 0);
    assert!(!finished["note"].as_str().unwrap().is_empty());

    // A plain ELM327 offers no extra bus.
    let (_plain, sink) = demo_worker();
    let connected = &Collect::named(&sink.take(), "connected")[0];
    assert_eq!(connected["stnBuses"], json!([]));
}

/// Cancels the scan once it reaches the sixth unit, from inside the
/// event stream, the way the interface's cancel button would.
struct CancelAt {
    events: Collect,
    cancel: Arc<AtomicBool>,
}

impl Sink for CancelAt {
    fn emit(&self, event: &str, payload: Value) {
        if event == "uds_scan_progress" && payload["index"] == 5 {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.events.emit(event, payload);
    }
}

#[test]
fn uds_scan_can_be_cancelled() {
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(CancelAt {
        events: Collect::default(),
        cancel: cancel.clone(),
    });
    let mut worker = Worker::new(sink.clone(), cancel);
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: Box::new(DemoTransport::new(DemoOptions {
            latency_scale: 0.0,
            ..DemoOptions::default()
        })),
        protocol_order: "6".into(),
    });
    worker.handle(Job::ScanUds("".into()));
    let events = sink.events.take();
    let progress = Collect::named(&events, "uds_scan_progress");
    assert_eq!(
        progress.len(),
        6,
        "stops right after the unit it was cancelled at"
    );
    let finished = &Collect::named(&events, "uds_scan_finished")[0];
    assert_eq!(finished["cancelled"], true);
}

#[test]
fn adapter_probe_and_raw_command() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::ProbeAdapter);
    worker.handle(Job::SendRaw("ATI".into()));
    let events = sink.take();
    let report = &Collect::named(&events, "adapter_report")[0]["row"];
    assert_eq!(report["reachable"], true);
    assert!(!report["verdict"].as_str().unwrap().is_empty());
    let reply = &Collect::named(&events, "raw_reply")[0]["reply"];
    assert!(reply.as_str().unwrap().contains("ELM327"), "{reply}");
}

// The field for raw commands reads. What writes, clears or hides something
// gets the reason as its answer, and the codes of the car stay.
#[test]
fn raw_commands_only_read() {
    let (mut worker, sink) = demo_worker();
    let mut ask = |command: &str| {
        sink.take();
        worker.handle(Job::SendRaw(command.into()));
        let events = sink.take();
        let replies = Collect::named(&events, "raw_reply");
        assert_eq!(replies.len(), 1, "{command:?}");
        replies[0]["reply"].as_str().unwrap().to_string()
    };
    let before = ask("03");
    // The adapter shows headers here: 7E8, the length, then the service.
    assert!(before.contains("7E80643"), "{before}");
    for refused in ["04", "0100\r04", "2EF19001", "3101FF00", "ATCAF0", ""] {
        let reply = ask(refused);
        assert!(reply.starts_with("Nicht gesendet"), "{refused:?}: {reply}");
    }
    assert_eq!(ask("03"), before);
}

#[test]
fn custom_values_of_the_demo_pack() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    let keys: Vec<i32> = built_in_packs()
        .iter()
        .filter(|p| p.pack == "caruspex-demo")
        .map(|p| p.key)
        .collect();
    assert!(!keys.is_empty());
    worker.handle(Job::ReadCustom(keys.clone()));
    let events = sink.take();
    let read = &Collect::named(&events, "custom_read")[0];
    assert!(read["ok"].as_u64().unwrap() > 0, "{read}");
    assert!(
        Collect::live_rows(&events)
            .iter()
            .any(|v| keys.contains(&(v["pid"].as_i64().unwrap() as i32)))
    );
}

// Everything known for a car: each control unit reports once, what it gave
// comes as live values, and the end comes also after a cancel.
#[test]
fn car_values_come_unit_by_unit() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    let demo: Vec<i32> = built_in_packs()
        .iter()
        .filter(|p| p.pack == "caruspex-demo")
        .map(|p| p.key)
        .collect();
    // A battery unit the demo car does not have.
    let leaf: Vec<i32> = built_in_packs()
        .iter()
        .filter(|p| p.pack == "nissan-leaf-ze0-aze0")
        .map(|p| p.key)
        .collect();
    assert!(leaf.len() > 1);
    let keys: Vec<i32> = leaf.iter().chain(&demo).copied().collect();
    worker.handle(Job::ReadCarValues(keys.clone()));
    let events = sink.take();
    let units = Collect::named(&events, "car_values_unit");
    let count = |field: &str| -> usize {
        units
            .iter()
            .map(|u| u[field].as_array().unwrap().len())
            .sum()
    };
    assert_eq!(count("read") + count("missing"), keys.len());
    assert!(units.iter().any(|u| u["answer"] == "silent"), "{units:?}");
    assert!(units.iter().any(|u| u["answer"] == "yes"), "{units:?}");
    assert_eq!(
        Collect::live_rows(&events)
            .iter()
            .filter(|r| r["text"] == "")
            .count(),
        count("read")
    );
    assert_eq!(
        Collect::named(&events, "car_values_finished"),
        [json!({ "cancelled": false })]
    );
    let busy = Collect::named(&events, "busy");
    assert_eq!(busy.last().unwrap()["active"], false);

    // Without a connection the page still gets its end.
    worker.handle(Job::Close);
    sink.take();
    worker.handle(Job::ReadCarValues(keys));
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "car_values_finished"),
        [json!({ "cancelled": true })]
    );
}

// The tire unit of a Toyota behind extended addressing: four pressures, and
// a spare wheel without one. That is neither a number nor a failure, the row
// says so with the reason.
#[test]
fn a_value_the_car_does_not_have_is_shown_as_such() {
    let tires: Vec<_> = caruspex_record::obdb_packs_for("Toyota", "Camry", 2020)
        .iter()
        .map(|p| caruspex_record::obdb_pack_pids(&p.id))
        .map(|pids| {
            let tires = pids.into_iter().filter(|p| p.request == "2130");
            tires.map(|p| p.key).collect::<Vec<i32>>()
        })
        .find(|keys| !keys.is_empty())
        .expect("OBDb has the tire pressures");
    assert_eq!(tires.len(), 5);
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::ReadCustom(tires));
    let events = sink.take();
    let read = &Collect::named(&events, "custom_read")[0];
    assert_eq!((&read["ok"], &read["failed"]), (&json!(4), &json!(0)));
    let rows = Collect::live_rows(&events);
    assert_eq!(rows.len(), 5);
    let missing: Vec<_> = rows.iter().filter(|r| r["text"] != "").collect();
    assert_eq!(missing.len(), 1, "{rows:?}");
    assert_eq!(missing[0]["text"], "kein Wert");
    assert!(!missing[0]["reason"].as_str().unwrap().is_empty());
}

// A VAG diesel value from OBDb that needs the extended session, read from
// the demo engine (which keeps 22 114E in that session): only in pro mode,
// marked as read in the session, and the session is left when the value is
// no longer polled.
#[test]
fn extended_session_values_in_pro_mode_only_and_left_afterwards() {
    let key = caruspex_record::obdb_packs()
        .iter()
        .flat_map(|p| caruspex_record::obdb_pack_pids(&p.id))
        .find(|p| p.session == 0x03 && p.request == "22114E" && p.header == "7E0")
        .expect("an OBDb soot mass value")
        .key;
    let (mut worker, sink) = demo_worker();
    sink.take();

    // Beginner mode (the default): shown as unavailable, with the reason.
    worker.handle(Job::ReadCustom(vec![key]));
    let rows = Collect::live_rows(&sink.take());
    assert_eq!(rows.len(), 1);
    assert!(rows[0].get("session").is_none());
    assert!(
        rows[0]["reason"].as_str().unwrap().contains("Profimodus"),
        "{}",
        rows[0]
    );
    assert!(!worker.sessions.any_active());

    // Pro mode: read in the session; read once only, so it is left again.
    worker.apply_settings(AppSettings {
        pro_mode: true,
        ..AppSettings::default()
    });
    worker.handle(Job::ReadCustom(vec![key]));
    let rows = Collect::live_rows(&sink.take());
    assert_eq!(rows[0]["session"], true, "{}", rows[0]);
    assert!(rows[0].get("reason").is_none());
    assert!(!worker.sessions.any_active());

    // Polled: the engine stays in the session between ticks ...
    worker.handle(Job::StartCustomPoll(vec![key]));
    worker.poll_tick();
    assert!(worker.sessions.any_active());
    // ... until the values change to ones without it, or the measurement stops.
    worker.handle(Job::StartCustomPoll(vec![]));
    assert!(!worker.sessions.any_active());
    worker.handle(Job::StartCustomPoll(vec![key]));
    worker.poll_tick();
    assert!(worker.sessions.any_active());
    worker.handle(Job::StopLive);
    assert!(!worker.sessions.any_active());

    // Switched off in the settings: left at once, then shown as unavailable.
    worker.handle(Job::StartCustomPoll(vec![key]));
    worker.poll_tick();
    assert!(worker.sessions.any_active());
    worker.apply_settings(AppSettings {
        pro_mode: true,
        extended_session_values: false,
        ..AppSettings::default()
    });
    assert!(!worker.sessions.any_active());
    sink.take();
    worker.handle(Job::ReadCustom(vec![key]));
    // What the loop still held back comes first.
    let rows = Collect::live_rows(&sink.take());
    let row = rows.last().unwrap();
    assert!(
        row["reason"].as_str().unwrap().contains("Einstellungen"),
        "{row}"
    );
}

/// An adapter that answers, in front of a car that does not.
#[derive(Default)]
struct SilentCar {
    reply: Vec<u8>,
}

impl Transport for SilentCar {
    fn write(&mut self, data: &[u8]) -> bool {
        let command = String::from_utf8_lossy(data).trim().to_ascii_uppercase();
        let answer = match command.as_str() {
            "" => "",
            "ATZ" => "ELM327 v1.5",
            "STI" => "?",
            "0100" => "UNABLE TO CONNECT",
            _ => "OK",
        };
        self.reply = format!("{answer}\r\r>").into_bytes();
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        std::mem::take(&mut self.reply)
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        "silent".into()
    }
}

#[test]
fn a_failed_connect_comes_with_the_checklist() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::OpenTransport {
        transport: Box::new(SilentCar::default()),
        protocol_order: "3".into(),
    });
    let events = sink.take();
    let failed = Collect::named(&events, "failed");
    assert_eq!(failed.len(), 1);
    let help = &failed[0]["help"];
    let state = |id: &str| {
        help["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .map(|i| i["state"].as_str().unwrap_or_default().to_string())
    };
    assert_eq!(state("bus").as_deref(), Some("problem"));
    assert_eq!(state("ignition").as_deref(), Some("problem"));
    assert_eq!(state("clone").as_deref(), Some("check"));
    assert_eq!(state("power").as_deref(), Some("fine"));
    assert!(
        help["found"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("UNABLE TO CONNECT"))
    );
}

#[test]
fn not_connected_answers() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::ScanUds("VAG".into()));
    worker.handle(Job::BruteForceClear(3));
    worker.handle(Job::ReadMonitors);
    worker.handle(Job::StartRecording("x.jsonl".into()));
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "uds_scan_finished")[0]["present"],
        0
    );
    assert_eq!(
        Collect::named(&events, "clear_finished")[0]["everythingGone"],
        false
    );
    assert_eq!(
        Collect::named(&events, "monitor_results")[0]["rows"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        Collect::named(&events, "recording_state")[0]["active"],
        false
    );
}

#[test]
fn closing_reports_closed() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    worker.handle(Job::Close);
    let events = sink.take();
    assert_eq!(Collect::named(&events, "closed").len(), 1);
    worker.handle(Job::ReadFaults);
    assert!(Collect::named(&sink.take(), "faults").is_empty());
}

/// A VAG engine unit behind TP 2.0, just enough for the KKL pages: the
/// channel, short KWP2000 answers, the fault memory. Other units refuse
/// the channel at once, so the scan stays quick.
#[derive(Default)]
struct Tp20Engine {
    out: std::collections::VecDeque<caruspex_net::CanFrame>,
    inbound: Vec<u8>,
    seq: u8,
    faults: bool,
}

impl Tp20Engine {
    fn say(&mut self, id: u32, data: Vec<u8>) {
        self.out.push_back(caruspex_net::CanFrame {
            id,
            extended: false,
            data,
        });
    }
}

impl caruspex_net::CanLink for Tp20Engine {
    fn send(&mut self, f: &caruspex_net::CanFrame) -> bool {
        let first = f.data[0];
        if f.id == 0x200 {
            let reply = if first == 0x01 {
                vec![0x00, 0xD0, 0x00, 0x03, 0x40, 0x07, 0x01]
            } else {
                vec![0x00, 0xD6, 0x00, 0x10, 0x00, 0x10, 0x01]
            };
            self.say(0x200 + u32::from(first), reply);
            return true;
        }
        match first {
            0xA0 | 0xA3 => self.say(0x300, vec![0xA1, 0x0F, 0x8A, 0xFF, 0x32, 0xFF]),
            0xA8 => self.say(0x300, vec![0xA8]),
            _ if first >> 4 <= 3 => {
                self.inbound.extend_from_slice(&f.data[1..]);
                self.say(0x300, vec![0xB0 | ((first + 1) & 0x0F)]);
                if first >> 4 == 1 {
                    let request = std::mem::take(&mut self.inbound);
                    let answer = match request[2] {
                        0x10 => vec![0x50, request[3]],
                        0x1A => [&[0x5A, 0x9B][..], b"1K0907115"].concat(),
                        0x18 if self.faults => vec![0x58, 0x01, 0x40, 0x66, 0xE0],
                        0x18 => vec![0x58, 0x00],
                        0x14 => {
                            self.faults = false;
                            vec![0x54, 0xFF, 0x00]
                        }
                        0x21 => vec![0x61, request[3], 0x01, 0xC8, 0x14],
                        service => vec![service + 0x40],
                    };
                    let mut data = (answer.len() as u16).to_be_bytes().to_vec();
                    data.extend_from_slice(&answer);
                    let chunks: Vec<Vec<u8>> = data.chunks(7).map(<[u8]>::to_vec).collect();
                    for (i, chunk) in chunks.iter().enumerate() {
                        let kind: u8 = if i + 1 == chunks.len() { 0x1 } else { 0x2 };
                        let mut packet = vec![(kind << 4) | self.seq];
                        self.seq = (self.seq + 1) & 0x0F;
                        packet.extend_from_slice(chunk);
                        self.say(0x300, packet);
                    }
                }
            }
            _ => {}
        }
        true
    }
    fn receive(&mut self, _timeout_ms: u64) -> Option<caruspex_net::CanFrame> {
        self.out.pop_front()
    }
    fn name(&self) -> String {
        "TP 2.0 test".into()
    }
}

#[test]
fn kkl_pages_use_tp20_on_the_can_interface() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));

    // Without a CAN connection TP 2.0 says what is missing.
    worker.handle(Job::OpenKkl {
        device: TP20_DEVICE.into(),
        ecu_address: 0x01,
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "kkl_message")[1]["isError"], true);

    worker.can_link = Some(SharedCanLink::new(Box::new(Tp20Engine {
        faults: true,
        ..Tp20Engine::default()
    })));
    worker.handle(Job::OpenKkl {
        device: TP20_DEVICE.into(),
        ecu_address: 0x01,
    });
    let events = sink.take();
    let connected = Collect::named(&events, "kkl_connected");
    assert_eq!(connected.last().unwrap()["connected"], true);
    assert_eq!(connected.last().unwrap()["identification"], "1K0907115");
    assert_eq!(
        Collect::named(&events, "kkl_protocol")[0]["protocolName"],
        "KWP2000 (TP 2.0)"
    );
    assert!(worker.kkl_keep_alive_timer.active);
    worker.kkl_keep_alive_tick();
    assert!(worker.kkl_connected());

    worker.handle(Job::StartBasicSetting(1));
    worker.basic_setting_tick();
    let events = sink.take();
    // Closed over KWP2000: nothing starts, and the page learns why.
    assert!(!worker.basic_setting_timer.active);
    assert!(Collect::named(&events, "basic_setting_values").is_empty());
    assert_eq!(Collect::named(&events, "kkl_message")[0]["isError"], true);
    worker.handle(Job::CloseKkl);
    assert!(!worker.kkl_connected());

    // The scan of all units: the engine with its fault, cleared.
    worker.handle(Job::ScanAllEcus {
        device: TP20_DEVICE.into(),
        clear_attempts: 2,
    });
    let events = sink.take();
    let finished = &Collect::named(&events, "scan_finished")[0];
    assert_eq!(finished["present"], 1);
    assert_eq!(finished["withFaults"], 0);
    let engine = &Collect::named(&events, "scan_ecu_result")[0]["row"];
    assert_eq!(engine["present"], true);
    assert!(
        engine["identification"]
            .as_str()
            .unwrap()
            .contains("TP 2.0")
    );

    // Closing the adapter lets go of the interface.
    worker.handle(Job::Close);
    assert!(worker.can_link.is_none());
}

fn bare_worker() -> (Worker, Arc<Collect>) {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    (worker, sink)
}

#[test]
fn the_bmw_scan_runs_on_the_simulated_e46_and_clears_only_when_asked() {
    let (mut worker, sink) = bare_worker();
    worker.handle(Job::ScanBmw {
        device: "sim:e46".into(),
        clear: false,
    });
    let events = sink.take();
    let finished = &Collect::named(&events, "bmw_scan_finished")[0];
    assert_eq!(finished["present"], 9, "{events:?}");
    assert_eq!(finished["withFaults"], 4);
    assert_eq!(finished["error"], "");
    let units = Collect::named(&events, "bmw_unit");
    let dme = units
        .iter()
        .map(|u| &u["row"])
        .find(|r| r["address"] == 0x12)
        .unwrap();
    assert_eq!(dme["protocol"], "ds2");
    assert_eq!(dme["protocolLabel"], "DS2");
    assert_eq!(dme["faults"][0]["code"], "0x2A");
    assert!(dme["faults"][0]["present"].is_null());
    assert!(Collect::named(&events, "bmw_clear_result").is_empty());
    assert!(Collect::named(&events, "bmw_scan_progress").len() >= 9);

    // One unit cleared: the airbag is empty afterwards.
    worker.handle(Job::ClearBmwUnit {
        device: "sim:e46".into(),
        address: 0xA4,
        protocol: "ds2".into(),
    });
    let events = sink.take();
    let result = &Collect::named(&events, "bmw_clear_result")[0];
    assert_eq!(result["ok"], true);
    assert_eq!(result["remaining"], 0);
    let row = &Collect::named(&events, "bmw_unit")[0]["row"];
    assert_eq!(row["faults"].as_array().unwrap().len(), 0);

    // The simulated car remembers it in the next scan.
    worker.handle(Job::ScanBmw {
        device: "sim:e46".into(),
        clear: false,
    });
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "bmw_scan_finished")[0]["withFaults"],
        3
    );
}

#[test]
fn the_bmw_scan_with_clearing_leaves_only_faults_with_a_cause() {
    let (mut worker, sink) = bare_worker();
    worker.handle(Job::ScanBmw {
        device: "sim:e60".into(),
        clear: true,
    });
    let events = sink.take();
    let finished = &Collect::named(&events, "bmw_scan_finished")[0];
    assert_eq!(finished["present"], 8);
    // The engine keeps the fault whose cause is still there.
    assert_eq!(finished["withFaults"], 1);
    let clears = Collect::named(&events, "bmw_clear_result");
    assert_eq!(clears.len(), 4);
    assert!(clears.iter().all(|c| c["ok"] == true));
    assert!(clears.iter().any(|c| c["remaining"] == 1));
}

#[test]
fn the_bmw_page_needs_a_serial_cable() {
    let (mut worker, sink) = bare_worker();
    worker.handle(Job::ScanBmw {
        device: TP20_DEVICE.into(),
        clear: false,
    });
    let events = sink.take();
    let finished = &Collect::named(&events, "bmw_scan_finished")[0];
    assert_eq!(finished["present"], 0);
    assert!(finished["error"].as_str().unwrap().contains("K+DCAN"));
    worker.handle(Job::ClearBmwUnit {
        device: "j2534:x.dll".into(),
        address: 0x12,
        protocol: "ds2".into(),
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "bmw_clear_result")[0]["ok"], false);
}

// --- Threads: closing and ending while something runs -----------------------------

/// The demo car behind an adapter that can fall silent, like a Bluetooth
/// adapter out of range or a cable pulled: writes vanish and every read
/// waits its whole time for nothing.
struct Muted {
    inner: DemoTransport,
    mute: Arc<AtomicBool>,
}

impl Transport for Muted {
    fn write(&mut self, data: &[u8]) -> bool {
        if self.mute.load(Ordering::SeqCst) {
            return true;
        }
        self.inner.write(data)
    }
    fn read(&mut self, timeout_ms: u64) -> Vec<u8> {
        if self.mute.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(timeout_ms));
            return Vec::new();
        }
        self.inner.read(timeout_ms)
    }
    fn flush_input(&mut self) {
        self.inner.flush_input();
    }
    fn name(&self) -> String {
        "muted".into()
    }
}

/// Waits up to `limit` until the sink has `count` events named `name`.
pub fn wait_for(sink: &Collect, name: &str, count: usize, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        let seen = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(e, _)| e == name)
            .count();
        if seen >= count {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn spawned_demo(transport: Box<dyn Transport>) -> (WorkerHandle, Arc<Collect>) {
    let sink = Arc::new(Collect::default());
    let handle = spawn(sink.clone(), AppSettings::default());
    handle.send(Job::OpenTransport {
        transport,
        protocol_order: "6".into(),
    });
    assert!(wait_for(&sink, "connected", 1, Duration::from_secs(10)));
    (handle, sink)
}

#[test]
fn disconnect_on_a_silent_adapter_does_not_wait_for_the_live_round() {
    let mute = Arc::new(AtomicBool::new(false));
    let (handle, sink) = spawned_demo(Box::new(Muted {
        inner: DemoTransport::new(DemoOptions {
            latency_scale: 0.0,
            ..DemoOptions::default()
        }),
        mute: mute.clone(),
    }));
    handle.send(Job::StartLive(vec![0x0C, 0x0D, 0x05, 0x11, 0x04, 0x0F]));
    assert!(wait_for(&sink, "live_values", 3, Duration::from_secs(10)));
    // The adapter falls silent: the live request in flight waits for its
    // four seconds, and the next ones would wait as long.
    mute.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    handle.close();
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(20)));
    let took = started.elapsed();
    // What is left is the adapter's ATPC (at most 2 s; whether the adapter
    // is gone or only had not answered yet is not known when the request
    // was cut short). Before, the close waited for the request in flight
    // (4 s), the six single requests the round fell back to (4 s each) and
    // then the ATPC: about 30 s.
    assert!(took < Duration::from_millis(2600), "took {took:?}");

    // The flags are down again: the next connection works as usual.
    sink.take();
    handle.send(Job::OpenTransport {
        transport: quick_demo(),
        protocol_order: "6".into(),
    });
    assert!(wait_for(&sink, "connected", 1, Duration::from_secs(10)));
    handle.send(Job::StartLive(vec![0x0C, 0x0D]));
    assert!(wait_for(&sink, "live_values", 4, Duration::from_secs(10)));
    assert!(handle.shutdown(Duration::from_secs(5)));
}

#[test]
fn ending_the_program_during_a_health_check_frees_the_worker() {
    let (handle, sink) = spawned_demo(quick_demo());
    handle.send(Job::HealthCheck(60));
    assert!(wait_for(&sink, "live_values", 3, Duration::from_secs(10)));
    let started = Instant::now();
    assert!(handle.shutdown(Duration::from_secs(5)), "the worker ended");
    let took = started.elapsed();
    assert!(took < Duration::from_millis(1500), "took {took:?}");
    // A second caller does not wait again.
    assert!(!handle.shutdown(Duration::from_millis(10)));
}

#[test]
fn commands_from_many_threads_at_once_cannot_hang_the_worker() {
    let (handle, sink) = spawned_demo(quick_demo());
    let threads: Vec<_> = (0..4)
        .map(|n| {
            let handle = handle.clone();
            std::thread::spawn(move || {
                for i in 0..40 {
                    match (i + n) % 8 {
                        0 => handle.send(Job::StartLive(vec![0x0C, 0x0D, 0x05])),
                        1 => handle.send(Job::StopLive),
                        2 => handle.send(Job::ReadFaults),
                        3 => handle.close(),
                        4 => handle.cancel_scan(),
                        5 => handle.send(Job::OpenTransport {
                            transport: quick_demo(),
                            protocol_order: "6".into(),
                        }),
                        6 => handle.send(Job::SendRaw("ATI".into())),
                        _ => handle.send(Job::StartVoltagePoll(20)),
                    }
                    if i % 5 == 0 {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    // Everything queued gets through and the worker still answers.
    handle.close();
    assert!(wait_for(&sink, "closed", 21, Duration::from_secs(60)));
    assert!(handle.shutdown(Duration::from_secs(10)));
}

/// The demo car as an older one that has no VIN to give, and how often it
/// was asked for it.
struct WithoutVin {
    inner: DemoTransport,
    asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl Transport for WithoutVin {
    fn write(&mut self, data: &[u8]) -> bool {
        if data.starts_with(b"0902") {
            self.asked.fetch_add(1, Ordering::SeqCst);
            // A vehicle information no car has: "NO DATA".
            return self.inner.write(b"09FE\r");
        }
        self.inner.write(data)
    }
    fn read(&mut self, timeout_ms: u64) -> Vec<u8> {
        self.inner.read(timeout_ms)
    }
    fn flush_input(&mut self) {
        self.inner.flush_input();
    }
    fn name(&self) -> String {
        "without VIN".into()
    }
}

/// Asking takes seconds on such a car, so the codes do not ask every time.
#[test]
fn a_car_without_vin_is_asked_once_per_connection() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let connect = |worker: &mut Worker| {
        worker.handle(Job::OpenTransport {
            transport: Box::new(WithoutVin {
                inner: DemoTransport::new(DemoOptions {
                    latency_scale: 0.0,
                    ..DemoOptions::default()
                }),
                asked: asked.clone(),
            }),
            protocol_order: "6".into(),
        });
    };
    connect(&mut worker);
    worker.handle(Job::ReadFaults);
    worker.handle(Job::ReadFaults);
    let read = Collect::named(&sink.take(), "faults");
    assert!(read.len() >= 2);
    assert!(!read[0]["rows"].as_array().unwrap().is_empty());
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // The next car may have one.
    connect(&mut worker);
    worker.handle(Job::ReadFaults);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    // Whoever opens the page of the car wants to see it, so that one asks.
    worker.handle(Job::ReadDetails);
    assert_eq!(asked.load(Ordering::SeqCst), 3);
}

// --- The way to the adapter goes away ---------------------------------------------

/// The demo car on a cable that can be pulled: the transport says so, every
/// write fails and every read waits for nothing.
struct Pulled {
    inner: DemoTransport,
    gone: Arc<AtomicBool>,
}

impl Transport for Pulled {
    fn write(&mut self, data: &[u8]) -> bool {
        !self.gone.load(Ordering::SeqCst) && self.inner.write(data)
    }
    fn read(&mut self, timeout_ms: u64) -> Vec<u8> {
        if self.gone.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(timeout_ms));
            return Vec::new();
        }
        self.inner.read(timeout_ms)
    }
    fn flush_input(&mut self) {
        self.inner.flush_input();
    }
    fn name(&self) -> String {
        "pulled".into()
    }
    fn lost(&mut self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }
}

fn pulled_demo() -> (Pulled, Arc<AtomicBool>) {
    let gone = Arc::new(AtomicBool::new(false));
    let cable = Pulled {
        inner: DemoTransport::new(DemoOptions {
            latency_scale: 0.0,
            ..DemoOptions::default()
        }),
        gone: gone.clone(),
    };
    (cable, gone)
}

fn lost_reason(sink: &Collect) -> String {
    let events = sink.0.lock().unwrap();
    let closed = Collect::named(&events, "closed");
    assert_eq!(closed.len(), 1, "{closed:?}");
    closed[0]["lost"].as_str().unwrap_or_default().to_string()
}

#[test]
fn a_pulled_cable_is_noticed_while_nothing_runs() {
    let (cable, gone) = pulled_demo();
    let (handle, sink) = spawned_demo(Box::new(cable));
    assert!(wait_for(
        &sink,
        "supported_pids",
        1,
        Duration::from_secs(10)
    ));
    gone.store(true, Ordering::SeqCst);
    let started = Instant::now();
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(10)));
    let took = started.elapsed();
    assert!(took < Duration::from_millis(3500), "took {took:?}");
    assert!(!lost_reason(&sink).is_empty());
    // It is reported once, and the next connection works as usual.
    std::thread::sleep(Duration::from_millis(300));
    lost_reason(&sink);
    sink.take();
    handle.send(Job::OpenTransport {
        transport: quick_demo(),
        protocol_order: "6".into(),
    });
    assert!(wait_for(&sink, "connected", 1, Duration::from_secs(10)));
    assert!(handle.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_pulled_cable_is_noticed_at_once_while_values_are_read() {
    let (cable, gone) = pulled_demo();
    let (handle, sink) = spawned_demo(Box::new(cable));
    handle.send(Job::StartLive(vec![0x0C, 0x0D, 0x05, 0x11, 0x04, 0x0F]));
    assert!(wait_for(&sink, "live_values", 3, Duration::from_secs(10)));
    gone.store(true, Ordering::SeqCst);
    let started = Instant::now();
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(10)));
    let took = started.elapsed();
    // Before: never. The live loop went on with a timeout per round.
    assert!(took < Duration::from_millis(1000), "took {took:?}");
    assert!(!lost_reason(&sink).is_empty());
    assert!(handle.shutdown(Duration::from_secs(5)));
}

#[test]
fn an_adapter_that_fell_silent_is_noticed() {
    let mute = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(Collect::default());
    let settings = AppSettings {
        timeout_percent: 10,
        ..AppSettings::default()
    };
    let handle = spawn(sink.clone(), settings);
    handle.send(Job::OpenTransport {
        transport: Box::new(Muted {
            inner: DemoTransport::new(DemoOptions {
                latency_scale: 0.0,
                ..DemoOptions::default()
            }),
            mute: mute.clone(),
        }),
        protocol_order: "6".into(),
    });
    assert!(wait_for(&sink, "connected", 1, Duration::from_secs(10)));
    handle.send(Job::StartLive(vec![0x0C, 0x0D]));
    assert!(wait_for(&sink, "live_values", 2, Duration::from_secs(10)));
    mute.store(true, Ordering::SeqCst);
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(10)));
    assert!(!lost_reason(&sink).is_empty());
    assert!(handle.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_link_lost_while_reading_faults_is_not_an_empty_fault_memory() {
    let (cable, gone) = pulled_demo();
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::OpenTransport {
        transport: Box::new(cable),
        protocol_order: "6".into(),
    });
    sink.take();
    gone.store(true, Ordering::SeqCst);
    worker.handle(Job::ReadFaults);
    let events = sink.take();
    // Before: "faults" with no rows, shown as "no entries".
    assert!(Collect::named(&events, "faults").is_empty(), "{events:?}");
    assert_eq!(Collect::named(&events, "closed").len(), 1);
    assert!(Collect::named(&events, "failed").is_empty());
}

#[test]
fn a_link_lost_while_clearing_is_not_an_empty_fault_memory() {
    let (cable, gone) = pulled_demo();
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::OpenTransport {
        transport: Box::new(cable),
        protocol_order: "6".into(),
    });
    sink.take();
    gone.store(true, Ordering::SeqCst);
    worker.handle(Job::BruteForceClear(5));
    let events = sink.take();
    // Before: "Memory is empty" and everythingGone true.
    let finished = Collect::named(&events, "clear_finished");
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["everythingGone"], false);
    assert_eq!(Collect::named(&events, "closed").len(), 1);
}

#[test]
fn a_link_lost_in_a_check_gives_no_result() {
    let (cable, gone) = pulled_demo();
    let (handle, sink) = spawned_demo(Box::new(cable));
    handle.send(Job::HealthCheck(60));
    assert!(wait_for(&sink, "live_values", 3, Duration::from_secs(10)));
    gone.store(true, Ordering::SeqCst);
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(10)));
    assert!(!lost_reason(&sink).is_empty());
    let events = sink.take();
    assert!(Collect::named(&events, "health_result").is_empty());
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false
    );
    assert!(handle.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_recording_that_ends_with_the_link_is_kept() {
    let (cable, gone) = pulled_demo();
    let (handle, sink) = spawned_demo(Box::new(cable));
    let path =
        std::env::temp_dir().join(format!("caruspex-link-lost-{}.jsonl", std::process::id()));
    handle.send(Job::StartRecording(path.to_string_lossy().into_owned()));
    handle.send(Job::StartLive(vec![0x0C]));
    assert!(wait_for(&sink, "live_values", 3, Duration::from_secs(10)));
    gone.store(true, Ordering::SeqCst);
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(10)));
    let states = Collect::named(&sink.take(), "recording_state");
    let last = states.last().unwrap();
    assert_eq!(last["active"], false);
    assert!(last["exchanges"].as_u64().unwrap() > 0);
    assert!(std::fs::metadata(&path).unwrap().len() > 0);
    std::fs::remove_file(&path).ok();
    assert!(handle.shutdown(Duration::from_secs(5)));
}

/// A car that answers the adapter only, and slowly: every protocol search
/// takes its whole time.
struct Searching;

impl Transport for Searching {
    fn write(&mut self, _data: &[u8]) -> bool {
        true
    }
    fn read(&mut self, timeout_ms: u64) -> Vec<u8> {
        std::thread::sleep(Duration::from_millis(timeout_ms));
        Vec::new()
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        "searching".into()
    }
}

fn cancel_after(job: Job, wait: Duration, limit: Duration) -> Vec<(String, Value)> {
    let sink = Arc::new(Collect::default());
    let handle = spawn(sink.clone(), AppSettings::default());
    handle.send(job);
    std::thread::sleep(wait);
    assert!(wait_for(&sink, "busy", 1, Duration::from_secs(5)));
    let started = Instant::now();
    handle.close();
    assert!(wait_for(&sink, "closed", 1, Duration::from_secs(30)));
    let took = started.elapsed();
    assert!(took < limit, "took {took:?}");
    let events = sink.take();
    // Cancelling is no failure, and it was asked for, so it is no lost link.
    assert!(Collect::named(&events, "failed").is_empty(), "{events:?}");
    assert!(Collect::named(&events, "closed")[0]["lost"].is_null());
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false
    );
    // The flags are down again: the next connection works.
    handle.send(Job::OpenTransport {
        transport: quick_demo(),
        protocol_order: "6".into(),
    });
    assert!(wait_for(&sink, "connected", 1, Duration::from_secs(10)));
    assert!(handle.shutdown(Duration::from_secs(5)));
    events
}

#[test]
fn connecting_can_be_cancelled_while_the_adapter_is_silent() {
    cancel_after(
        Job::OpenTransport {
            transport: Box::new(Searching),
            protocol_order: "54312678".into(),
        },
        Duration::from_millis(400),
        Duration::from_millis(700),
    );
}

#[test]
fn connecting_can_be_cancelled_while_nobody_answers_on_the_network() {
    // TEST-NET-1 (RFC 5737): routed nowhere, five seconds until it gives up.
    cancel_after(
        Job::OpenTcp {
            host: "192.0.2.1".into(),
            port: 35000,
            protocol_order: "6".into(),
        },
        Duration::from_millis(300),
        Duration::from_millis(700),
    );
}

#[test]
fn cancelling_the_remembered_way_does_not_start_the_search() {
    let events = cancel_after(
        Job::OpenRemembered {
            route: ConnectRoute {
                kind: "tcp".into(),
                device: "192.0.2.1:35000".into(),
                ..ConnectRoute::default()
            },
            then: Box::new(Job::OpenTransport {
                transport: quick_demo(),
                protocol_order: "6".into(),
            }),
        },
        Duration::from_millis(300),
        Duration::from_millis(700),
    );
    assert!(Collect::named(&events, "connected").is_empty());
}

/// A car that answers no request and only broadcasts frames, like a Tesla.
#[derive(Default)]
struct Broadcasting {
    reply: Vec<u8>,
    monitoring: bool,
}

impl Transport for Broadcasting {
    fn write(&mut self, data: &[u8]) -> bool {
        if std::mem::take(&mut self.monitoring) {
            self.reply.extend_from_slice(b"STOPPED\r\r>");
            return true;
        }
        let command = String::from_utf8_lossy(data).trim().to_ascii_uppercase();
        let answer = match command.as_str() {
            "" => "",
            "ATZ" => "ELM327 v1.5",
            "ATMA" => {
                self.monitoring = true;
                self.reply = b"132 10 96 38 FF\r".repeat(12);
                return true;
            }
            c if c.starts_with("AT") => "OK",
            "STI" => "?",
            _ => "NO DATA",
        };
        self.reply = format!("{answer}\r\r>").into_bytes();
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        std::mem::take(&mut self.reply)
    }
    fn flush_input(&mut self) {
        self.reply.clear();
    }
    fn name(&self) -> String {
        "broadcasting".into()
    }
}

#[test]
fn a_car_that_only_broadcasts_is_no_failed_fault_memory() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: Box::new(Broadcasting::default()),
        protocol_order: "6".into(),
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "connected").len(), 1, "{events:?}");
    assert!(worker.elm.listen_only());
    // Neither a failure (it has no fault memory over OBD) nor "no entries".
    assert!(Collect::named(&events, "failed").is_empty(), "{events:?}");
    assert!(Collect::named(&events, "faults").is_empty());
    assert_eq!(Collect::named(&events, "supported_pids").len(), 1);
    assert!(Collect::named(&events, "closed").is_empty());
}

/// An OBD-Diag AGV4000B on an Audi A4 B8 (issue 137): it refuses ATSP and
/// searches the protocol itself, and it knows no ATCRA.
#[derive(Default)]
struct PicksItself {
    pending: Vec<u8>,
    /// The engine answers UDS at its own address.
    engine: bool,
    address: String,
    headers: bool,
}

impl Transport for PicksItself {
    fn write(&mut self, data: &[u8]) -> bool {
        let command = String::from_utf8_lossy(data).trim().replace(' ', "");
        if let Some(address) = command.strip_prefix("ATSH") {
            self.address = address.into();
        }
        if let Some(on) = command.strip_prefix("ATH") {
            self.headers = on == "1";
        }
        let line = match command.as_str() {
            "ATZ" => "OBD-Diag AGV4000B v1.3",
            "3E00" if self.engine && self.address == "7E0" => {
                assert!(self.headers, "nobody could tell who answers");
                "7E8 02 7E 00"
            }
            "ATDP" => "ISO 15765-4, CAN (11/500)",
            "0100" => "41 00 98 3B A0 11",
            c if c.starts_with("ATCRA") => "? WRONG HEXCHAR COUNT",
            c if ["ATE", "ATL", "ATH", "ATST", "ATSH"]
                .iter()
                .any(|known| c.starts_with(known)) =>
            {
                "OK"
            }
            c if c.starts_with("AT") || c.starts_with("ST") => "? UNKNOWN COMMAND",
            _ => "NO DATA",
        };
        self.pending = format!("{line}\r\r>").into_bytes();
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }
    fn flush_input(&mut self) {
        self.pending.clear();
    }
    fn name(&self) -> String {
        "AGV4000B".into()
    }
}

#[test]
fn a_scan_blames_the_adapter_and_not_the_car() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: Box::new(PicksItself::default()),
        protocol_order: "54312678".into(),
    });
    let events = sink.take();
    // The route remembers the protocol the adapter found, not the one that
    // would have been tried first.
    let connected = &Collect::named(&events, "connected")[0];
    assert_eq!(connected["route"]["protocol"], "6", "{connected}");
    worker.handle(Job::ScanUds("VAG".into()));
    let events = sink.take();
    let finished = &Collect::named(&events, "uds_scan_finished")[0];
    assert_eq!(finished["present"], 0);
    let note = finished["note"].as_str().unwrap();
    assert!(note.contains("ATSH/ATCRA"), "{note}");
}

#[test]
fn a_scan_says_how_many_units_the_adapter_could_not_ask() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: Box::new(PicksItself {
            engine: true,
            ..PicksItself::default()
        }),
        protocol_order: "6".into(),
    });
    sink.take();
    worker.handle(Job::ScanUds("VAG".into()));
    let events = sink.take();
    let finished = &Collect::named(&events, "uds_scan_finished")[0];
    assert_eq!(finished["present"], 1, "{finished}");
    assert_eq!(finished["note"], "");
    assert!(finished["notAsked"].as_u64().unwrap() > 5, "{finished}");
    let reason = finished["reason"].as_str().unwrap();
    assert!(reason.contains("ATSH/ATCRA"), "{reason}");
}

/// A car for the KKL scan of all units: the units fitted, the ones that stay
/// silent at their first wake-up (issue 133) and whether the way has a baud
/// rate to choose (K-line) or not (TP 2.0).
struct ScanCar {
    present: Vec<u8>,
    deaf_once: Vec<u8>,
    kline: bool,
    /// Every wake-up, in order.
    tries: Vec<u8>,
    /// The units asked to wake at 10400 baud next time.
    retried: Vec<u8>,
}

impl ScanCar {
    fn new(present: &[u8], deaf_once: &[u8], kline: bool) -> Self {
        Self {
            present: present.to_vec(),
            deaf_once: deaf_once.to_vec(),
            kline,
            tries: Vec::new(),
            retried: Vec::new(),
        }
    }
}

impl caruspex_protocols::VagDiagnosis for ScanCar {
    fn connect(&mut self, ecu: caruspex_protocols::Ecu) -> Result<(), String> {
        let address = ecu.address();
        self.tries.push(address);
        let first = self.tries.iter().filter(|&&a| a == address).count() == 1;
        if self.present.contains(&address) && !(first && self.deaf_once.contains(&address)) {
            Ok(())
        } else {
            Err("does not answer".into())
        }
    }
    fn disconnect(&mut self) {}
    fn connected(&self) -> bool {
        false
    }
    fn protocol(&self) -> caruspex_protocols::KLineProtocol {
        caruspex_protocols::KLineProtocol::Kwp1281
    }
    fn protocol_name(&self) -> &'static str {
        "KWP1281"
    }
    fn identification(&self) -> Vec<String> {
        vec!["8N0 000 000".into()]
    }
    fn read_faults(&mut self) -> Result<Vec<caruspex_protocols::Kwp1281Fault>, String> {
        Ok(Vec::new())
    }
    fn clear_faults(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn read_group(&mut self, _: u8) -> Result<Vec<caruspex_protocols::MeasuringValue>, String> {
        Err("no".into())
    }
    fn basic_setting(&mut self, _: u8) -> Result<Vec<caruspex_protocols::MeasuringValue>, String> {
        Err("no".into())
    }
    fn keep_alive(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn read_adaptation(&mut self, _: u8) -> Result<i32, String> {
        Err("no".into())
    }
    fn actuator_test(&mut self) -> Result<String, String> {
        Err("no".into())
    }
    fn try_first_at(&mut self, ecu: caruspex_protocols::Ecu, baud: u32) -> bool {
        if self.kline {
            assert_eq!(baud, 10400);
            self.retried.push(ecu.address());
        }
        self.kline
    }
}

/// The addresses of the `scan_ecu_result` rows that answered, in order.
fn answered_rows(events: &[(String, Value)]) -> Vec<i64> {
    Collect::named(events, "scan_ecu_result")
        .iter()
        .filter(|r| r["row"]["present"] == true)
        .map(|r| r["row"]["address"].as_i64().unwrap())
        .collect()
}

/// Issue 133: engine and ABS silent at the first wake-up, found in a second
/// round at 10400 baud after the others. Their rows come again to replace
/// the "does not respond" ones, and the progress counts on past the list.
#[test]
fn the_kkl_scan_asks_a_silent_engine_and_abs_again_at_the_end() {
    let (mut worker, sink) = bare_worker();
    let total = caruspex_protocols::kwp1281::known_ecus().len();
    let mut car = ScanCar::new(&[0x01, 0x03, 0x15], &[0x01, 0x03], true);
    assert_eq!(worker.scan_vag_units(&mut car, 0), (3, 0));
    assert_eq!(car.retried, vec![0x01, 0x03]);
    assert_eq!(car.tries.len(), total + 2);
    assert_eq!(car.tries[total..], [0x01, 0x03]);

    let events = sink.take();
    assert_eq!(answered_rows(&events), vec![0x15, 0x01, 0x03]);
    // One row per wake-up, the last two for units already listed.
    assert_eq!(Collect::named(&events, "scan_ecu_result").len(), total + 2);
    let progress = Collect::named(&events, "scan_progress");
    assert_eq!(progress.len(), total + 2);
    let last = &progress[total + 1];
    assert_eq!(last["index"], total + 2);
    assert_eq!(last["total"], total + 2);
    assert_eq!(last["again"], true);
    assert_eq!(progress[0]["again"], false);
    assert_eq!(progress[0]["total"], total);
}

/// A unit that is not fitted costs one wake-up, as before: the optional
/// units get no second try, engine and ABS only when the car answered at
/// all, and a cancel stops before the second round.
#[test]
fn the_kkl_scan_retries_nothing_when_nothing_answered() {
    let (mut worker, sink) = bare_worker();
    let total = caruspex_protocols::kwp1281::known_ecus().len();

    let mut silent_car = ScanCar::new(&[], &[], true);
    assert_eq!(worker.scan_vag_units(&mut silent_car, 0), (0, 0));
    assert!(silent_car.retried.is_empty());
    assert_eq!(silent_car.tries.len(), total);

    // Engine and ABS not there at all: one more try each, the eight absent
    // optional units none.
    let mut no_engine = ScanCar::new(&[0x15], &[], true);
    assert_eq!(worker.scan_vag_units(&mut no_engine, 0), (1, 0));
    assert_eq!(no_engine.retried, vec![0x01, 0x03]);
    assert_eq!(no_engine.tries.len(), total + 2);
    sink.take();

    let mut cancelled = ScanCar::new(&[0x01, 0x03, 0x15], &[0x01, 0x03], true);
    worker.cancel.store(true, Ordering::SeqCst);
    assert_eq!(worker.scan_vag_units(&mut cancelled, 0), (0, 0));
    assert!(cancelled.tries.is_empty());
    assert!(cancelled.retried.is_empty());
}

/// Over TP 2.0 there is no baud rate to change, so a silent engine is not
/// asked the same thing again.
#[test]
fn the_kkl_scan_has_no_second_round_over_tp20() {
    let (mut worker, sink) = bare_worker();
    let total = caruspex_protocols::kwp1281::known_ecus().len();
    let mut car = ScanCar::new(&[0x01, 0x03, 0x15], &[0x01, 0x03], false);
    assert_eq!(worker.scan_vag_units(&mut car, 0), (1, 0));
    assert_eq!(car.tries.len(), total);
    let events = sink.take();
    assert_eq!(Collect::named(&events, "scan_progress").len(), total);
    assert!(
        Collect::named(&events, "scan_progress")
            .iter()
            .all(|p| p["again"] == false && p["total"] == total)
    );
}

/// An adapter whose driver panics on the first answer, as a decoder bug on
/// a malformed reply would.
struct PanicsOnRead;

impl Transport for PanicsOnRead {
    fn write(&mut self, _data: &[u8]) -> bool {
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        panic!("a decoder bug on a malformed reply");
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        "panics".into()
    }
}

#[test]
fn a_panic_in_a_job_ends_the_job_but_not_the_worker() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings::default());
    worker.handle(Job::OpenTransport {
        transport: Box::new(PanicsOnRead),
        protocol_order: "6".into(),
    });
    let events = sink.take();
    // The interface must not stay busy, and it hears that the adapter is
    // closed (the crash report itself comes from the panic hook).
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false,
        "{events:?}"
    );
    assert!(!Collect::named(&events, "closed").is_empty(), "{events:?}");
    // The next job still runs.
    worker.handle(Job::OpenTransport {
        transport: quick_demo(),
        protocol_order: "6".into(),
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "connected").len(), 1, "{events:?}");
}

#[test]
fn a_panic_with_an_open_kline_session_ends_it_for_the_pages_too() {
    let (mut worker, sink) = demo_worker();
    worker.kwp = Some(Box::new(GroupUnit(Arc::default())));
    worker.kkl_keep_alive_timer.start();
    sink.take();
    worker.guarded(|_| panic!("a decoder bug on a malformed reply"));
    let events = sink.take();
    let told = Collect::named(&events, "kkl_connected");
    assert_eq!(told.len(), 1, "{events:?}");
    assert_eq!(told[0]["connected"], false);
    assert!(!worker.kkl_connected());
    assert!(!worker.kkl_keep_alive_timer.active);
}

#[test]
fn a_panic_in_a_scan_still_ends_the_scan() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    // The connection is gone under the scan, through a driver that panics.
    worker.elm.wrap_transport(|_| Some(Box::new(PanicsOnRead)));
    worker.handle(Job::ScanUds("vag".into()));
    let events = sink.take();
    let finished = Collect::named(&events, "uds_scan_finished");
    assert_eq!(finished.len(), 1, "{events:?}");
    assert_eq!(finished[0]["cancelled"], true);
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false
    );
}

/// Counts which of the two ways a measuring block is asked for.
struct GroupUnit(Arc<Mutex<Vec<(&'static str, u8)>>>);

impl caruspex_protocols::VagDiagnosis for GroupUnit {
    fn connect(&mut self, _: caruspex_protocols::Ecu) -> Result<(), String> {
        Ok(())
    }
    fn disconnect(&mut self) {}
    fn connected(&self) -> bool {
        true
    }
    fn protocol(&self) -> caruspex_protocols::KLineProtocol {
        caruspex_protocols::KLineProtocol::Kwp1281
    }
    fn protocol_name(&self) -> &'static str {
        "KWP1281"
    }
    fn identification(&self) -> Vec<String> {
        Vec::new()
    }
    fn read_faults(&mut self) -> Result<Vec<caruspex_protocols::Kwp1281Fault>, String> {
        Ok(Vec::new())
    }
    fn clear_faults(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn read_group(&mut self, group: u8) -> Result<Vec<caruspex_protocols::MeasuringValue>, String> {
        self.0.lock().unwrap().push(("read", group));
        Ok(Vec::new())
    }
    fn basic_setting(
        &mut self,
        group: u8,
    ) -> Result<Vec<caruspex_protocols::MeasuringValue>, String> {
        self.0.lock().unwrap().push(("basic", group));
        Ok(Vec::new())
    }
    fn keep_alive(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn read_adaptation(&mut self, _: u8) -> Result<i32, String> {
        Err("no".into())
    }
    fn actuator_test(&mut self) -> Result<String, String> {
        Err("no".into())
    }
}

#[test]
fn watching_a_measuring_block_never_starts_basic_settings() {
    let (mut worker, sink) = demo_worker();
    sink.take();
    let asked = Arc::new(Mutex::new(Vec::new()));
    worker.kwp = Some(Box::new(GroupUnit(asked.clone())));
    worker.handle(Job::WatchGroup(115));
    worker.basic_setting_tick();
    assert_eq!(*asked.lock().unwrap(), [("read", 115)]);
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "basic_setting_values")[0]["watch"],
        true
    );
    worker.handle(Job::StopBasicSetting);
    assert!(!worker.basic_setting_timer.active);

    worker.handle(Job::StartBasicSetting(60));
    worker.basic_setting_tick();
    assert_eq!(asked.lock().unwrap().last(), Some(&("basic", 60)));
}

/// A demo car that stays the same car over several connections, on a clock
/// the test moves. `pending` answers mode 07 in its place while it is set,
/// `vin` the VIN.
#[derive(Clone)]
pub struct KeptCar {
    car: Arc<Mutex<DemoTransport>>,
    pending: Arc<Mutex<Option<&'static str>>>,
    vin: Arc<Mutex<Option<&'static str>>>,
    reply: Vec<u8>,
}

impl KeptCar {
    pub fn new(clock: &caruspex_demo::DemoClock) -> Self {
        Self {
            car: Arc::new(Mutex::new(DemoTransport::new(DemoOptions::with_clock(
                clock,
            )))),
            pending: Arc::default(),
            vin: Arc::default(),
            reply: Vec::new(),
        }
    }

    pub fn answers_07(&self, line: Option<&'static str>) {
        *self.pending.lock().unwrap() = line;
    }

    fn answers_vin(&self, line: Option<&'static str>) {
        *self.vin.lock().unwrap() = line;
    }
}

impl Transport for KeptCar {
    fn write(&mut self, data: &[u8]) -> bool {
        let set = match data {
            b"07\r" => *self.pending.lock().unwrap(),
            d if d.starts_with(b"0902") => *self.vin.lock().unwrap(),
            _ => None,
        };
        if let Some(line) = set {
            self.reply = format!("{line}\r\r>").into_bytes();
            return true;
        }
        self.car.lock().unwrap().write(data)
    }
    fn read(&mut self, timeout_ms: u64) -> Vec<u8> {
        if !self.reply.is_empty() {
            return std::mem::take(&mut self.reply);
        }
        self.car.lock().unwrap().read(timeout_ms)
    }
    fn flush_input(&mut self) {
        self.car.lock().unwrap().flush_input();
    }
    fn name(&self) -> String {
        "kept car".into()
    }
}

/// Connected to such a car with an empty fault memory, the watch switched on
/// and looking on every tick, one value running, the start already noted.
fn watching(clock: &caruspex_demo::DemoClock) -> (Worker, Arc<Collect>, KeptCar) {
    let car = KeptCar::new(clock);
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings {
        watch_faults: true,
        ..AppSettings::default()
    });
    worker.handle(Job::OpenTransport {
        transport: Box::new(car.clone()),
        protocol_order: "6".into(),
    });
    worker.handle(Job::ReadDetails);
    worker.handle(Job::ClearFaults);
    worker.watch.every = Duration::ZERO;
    worker.handle(Job::StartLive(vec![0x0C]));
    worker.poll_tick();
    (worker, sink, car)
}

pub fn new_codes(events: &[(String, Value)]) -> Vec<String> {
    Collect::named(events, "new_faults")
        .iter()
        .filter(|v| v["before"] != true)
        .flat_map(|v| v["rows"].as_array().cloned().unwrap_or_default())
        .map(|r| r["code"].as_str().unwrap().to_string())
        .collect()
}

/// How often mode 07 went out.
fn asked_07(sink: &Collect) -> usize {
    log_lines(&sink.take())
        .iter()
        .filter(|l| l.contains("> 07 "))
        .count()
}

#[test]
fn a_code_that_appears_while_measuring_is_reported_once() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, _car) = watching(&clock);
    assert!(new_codes(&sink.take()).is_empty());

    // The misfire is back after 180 s of running, the lean mixture after
    // 240 s: that one was still there as a permanent code, but its fault
    // coming back is news.
    clock.advance(200.0);
    worker.poll_tick();
    let events = sink.take();
    assert_eq!(new_codes(&events), ["P0300"]);
    let row = &Collect::named(&events, "new_faults")[0]["rows"][0];
    assert_eq!(row["stored"], false);
    assert!(!row["text"].as_str().unwrap().is_empty());
    assert_eq!(Collect::named(&events, "status").len(), 1);
    assert!(Collect::named(&events, "busy").is_empty());
    clock.advance(60.0);
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0171"]);
    worker.poll_tick();
    // Read by hand in between, it is still the same fault.
    worker.handle(Job::ReadFaults);
    worker.poll_tick();
    assert!(new_codes(&sink.take()).is_empty(), "said once");
}

#[test]
fn a_new_code_has_the_meaning_of_the_brand() {
    use caruspex_data::dtc::lookup_dtc;
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, car) = watching(&clock);
    // P1127 is another fault for each maker.
    worker.car_family = Some("TOYOTA".into());
    sink.take();
    car.answers_07(Some("7E80447011127"));
    worker.poll_tick();
    let events = sink.take();
    assert_eq!(new_codes(&events), ["P1127"]);
    let text = &Collect::named(&events, "new_faults")[0]["rows"][0]["text"];
    assert_eq!(*text, lookup_dtc("P1127", "TOYOTA").text);
    assert_ne!(*text, lookup_dtc("P1127", "").text);
}

#[test]
fn a_car_without_obd_is_not_asked_for_new_codes() {
    /// BMW ENET without OBD: the adapter side answers, no unit does.
    struct NoObd(Vec<u8>);
    impl Transport for NoObd {
        fn write(&mut self, data: &[u8]) -> bool {
            let answer = match String::from_utf8_lossy(data).trim() {
                "ATZ" | "ATI" => "ELM327 v1.5",
                "ATDPN" => "6",
                l if l.starts_with("AT") => "OK",
                _ => "NO DATA",
            };
            self.0 = format!("{answer}\r\r>").into_bytes();
            true
        }
        fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
            std::mem::take(&mut self.0)
        }
        fn flush_input(&mut self) {}
        fn name(&self) -> String {
            "no obd".into()
        }
        fn reaches_units_without_obd(&self) -> bool {
            true
        }
    }
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings {
        watch_faults: true,
        ..AppSettings::default()
    });
    worker.handle(Job::OpenTransport {
        transport: Box::new(NoObd(Vec::new())),
        protocol_order: "6".into(),
    });
    assert!(worker.elm.without_obd());
    worker.watch.every = Duration::ZERO;
    worker.watch.allowed = true;
    sink.take();
    assert!(!worker.look_for_new_faults());
    assert_eq!(asked_07(&sink), 0);
}

#[test]
fn a_code_a_check_has_shown_is_not_news() {
    for job in [Job::HealthCheck(0), Job::UsedCarCheck(String::new())] {
        let clock = caruspex_demo::DemoClock::new(20.0);
        let (mut worker, sink, _car) = watching(&clock);
        worker.used_car_live_seconds = 0;
        clock.advance(200.0);
        worker.handle(job);
        let events = sink.take();
        let shown = Collect::named(&events, "faults")[0].to_string();
        assert!(shown.contains("P0300"), "{shown}");
        worker.handle(Job::StartLive(vec![0x0C]));
        worker.poll_tick();
        let events = sink.take();
        assert!(new_codes(&events).is_empty(), "{events:?}");
    }
}

#[test]
fn a_code_that_comes_back_after_one_unit_was_cleared_is_news() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, car) = watching(&clock);
    car.answers_07(Some("7E80447010300"));
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0300"]);
    worker.found_units = vec![(0x7E0, 0x7E8, false)];
    worker.handle(Job::ClearUdsEcu {
        request: 0x7E0,
        response: 0x7E8,
        extended29: false,
        name: "Engine".into(),
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "uds_clear_result")[0]["ok"], true);
    // Another unit still has a code: that is none of the news.
    car.answers_07(Some("7E90447010700"));
    worker.handle(Job::StartLive(vec![0x0C]));
    worker.poll_tick();
    assert!(new_codes(&sink.take()).is_empty());
    car.answers_07(Some("7E80647020300 0700"));
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0300"]);
}

#[test]
fn a_pending_code_that_is_confirmed_later_is_no_second_one() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, car) = watching(&clock);
    sink.take();
    car.answers_07(Some("7E80447010300"));
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0300"]);
    // Confirmed: it moved from the pending codes to the stored ones, and
    // later it is in both.
    car.answers_07(Some("7E8024700"));
    worker.poll_tick();
    car.answers_07(Some("7E80447010300"));
    worker.poll_tick();
    assert!(new_codes(&sink.take()).is_empty());
}

#[test]
fn codes_from_before_the_start_are_no_news() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let car = KeptCar::new(&clock);
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.apply_settings(AppSettings {
        watch_faults: true,
        ..AppSettings::default()
    });
    // The first reading misses the pending codes.
    car.answers_07(Some("NO DATA"));
    worker.handle(Job::OpenTransport {
        transport: Box::new(car.clone()),
        protocol_order: "6".into(),
    });
    worker.handle(Job::StartLive(vec![0x0C]));
    car.answers_07(Some("7E80447010420"));
    sink.take();
    worker.poll_tick();
    let events = sink.take();
    assert!(new_codes(&events).is_empty(), "{events:?}");
    // The list still gets what it did not show yet, marked as such.
    for event in Collect::named(&events, "new_faults") {
        assert_eq!(event["before"], true);
    }
}

#[test]
fn an_answer_that_could_not_be_read_is_not_no_faults() {
    // Silence, a refusal, and four codes of which one frame arrived.
    for (line, seen) in [
        ("NO DATA", vec![]),
        ("7E8037F0722", vec![]),
        ("7E8100A470401710300", vec!["P0171", "P0300"]),
    ] {
        let clock = caruspex_demo::DemoClock::new(20.0);
        let (mut worker, sink, car) = watching(&clock);
        assert!(Collect::named(&sink.take(), "fault_watch").is_empty());
        car.answers_07(Some(line));
        worker.poll_tick();
        worker.poll_tick();
        let events = sink.take();
        let told = Collect::named(&events, "fault_watch");
        assert_eq!(told.len(), 1, "{line}: said once: {events:?}");
        assert_eq!(told[0]["read"], false, "{line}");
        // What stands in front of the gap is right and counts.
        assert_eq!(new_codes(&events), seen, "{line}");

        // Readable again: nothing is reported a second time.
        car.answers_07(None);
        worker.poll_tick();
        let events = sink.take();
        assert_eq!(Collect::named(&events, "fault_watch")[0]["read"], true);
        assert!(new_codes(&events).is_empty(), "{line}");
    }
}

#[test]
fn half_an_answer_is_no_start() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, car) = watching(&clock);
    // Off and on again: the start is noted anew.
    for watch_faults in [false, true] {
        worker.apply_settings(AppSettings {
            watch_faults,
            ..AppSettings::default()
        });
    }
    car.answers_07(Some("7E8100A470401710300"));
    worker.poll_tick();
    car.answers_07(Some("7E806470201710300"));
    sink.take();
    worker.poll_tick();
    assert!(new_codes(&sink.take()).is_empty(), "they were there before");
}

#[test]
fn the_watch_goes_on_after_a_break_without_old_codes() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, car) = watching(&clock);
    clock.advance(200.0);
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0300"]);

    // The link breaks, the lean mixture comes back during the gap, and the
    // connection is back the way reconnect_tick does it.
    worker.end_connection();
    clock.advance(60.0);
    worker.coming_back = true;
    worker.carry_out(Job::OpenTransport {
        transport: Box::new(car),
        protocol_order: "6".into(),
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "connected")[0]["again"], true);
    assert_eq!(new_codes(&events), ["P0171"], "{events:?}");
    // The page starts its values again.
    worker.handle(Job::StartLive(vec![0x0C]));
    worker.poll_tick();
    worker.handle(Job::ReadFaults);
    worker.poll_tick();
    assert!(new_codes(&sink.take()).is_empty());
}

#[test]
fn without_the_same_vin_after_a_break_the_watch_starts_anew() {
    for other_vin in [true, false] {
        let clock = caruspex_demo::DemoClock::new(20.0);
        let (mut worker, sink, car) = watching(&clock);
        assert_eq!(worker.watch.vin, DemoTransport::vin());
        // Before the break the adapter sat in a car with another VIN, or the
        // car does not tell its VIN any more.
        if other_vin {
            worker.watch.vin = "WVWZZZ1KZ6W000001".into();
        } else {
            car.answers_vin(Some("NO DATA"));
        }
        worker.end_connection();
        clock.advance(200.0);
        sink.take();
        worker.coming_back = true;
        worker.carry_out(Job::OpenTransport {
            transport: Box::new(car),
            protocol_order: "6".into(),
        });
        worker.handle(Job::ReadDetails);
        worker.handle(Job::StartLive(vec![0x0C]));
        worker.poll_tick();
        assert!(
            new_codes(&sink.take()).is_empty(),
            "its codes were there before"
        );
        // From here on it is watched like any other.
        clock.advance(60.0);
        worker.poll_tick();
        assert_eq!(new_codes(&sink.take()), ["P0171"]);
    }
}

#[test]
fn the_watch_also_runs_beside_manufacturer_values_alone() {
    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, _car) = watching(&clock);
    // The EV page: an empty list, then its own values.
    let key = built_in_packs()[0].key;
    worker.handle(Job::StopLive);
    worker.handle(Job::StartLive(Vec::new()));
    assert!(!worker.poll_timer.active);
    worker.handle(Job::StartCustomPoll(vec![key]));
    assert!(worker.poll_timer.active);
    clock.advance(200.0);
    worker.poll_tick();
    assert_eq!(new_codes(&sink.take()), ["P0300"]);
}

#[test]
fn a_silent_k_line_unit_has_no_codes_as_long_as_the_car_answers() {
    let (mut worker, sink) = {
        let sink = Arc::new(Collect::default());
        let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
        worker.apply_settings(AppSettings {
            watch_faults: true,
            ..AppSettings::default()
        });
        (worker, sink)
    };
    // An ELM327 on ISO 9141-2: mode 07 stays without an answer.
    struct KLine(Vec<u8>, Arc<AtomicBool>);
    impl Transport for KLine {
        fn write(&mut self, data: &[u8]) -> bool {
            let line = String::from_utf8_lossy(data);
            let answer = match line.trim() {
                "ATZ" | "ATI" => "ELM327 v1.4b",
                "ATDPN" => "3",
                l if l.starts_with("0100") && !self.1.load(Ordering::SeqCst) => "4100BE3EB811",
                l if l.starts_with("010C") => "410C0FA0",
                l if l.starts_with("AT") => "OK",
                _ => "NO DATA",
            };
            self.0 = format!("{answer}\r\r>").into_bytes();
            true
        }
        fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
            std::mem::take(&mut self.0)
        }
        fn flush_input(&mut self) {}
        fn name(&self) -> String {
            "k-line".into()
        }
    }
    let silent = Arc::new(AtomicBool::new(false));
    worker.handle(Job::OpenTransport {
        transport: Box::new(KLine(Vec::new(), silent.clone())),
        protocol_order: "3".into(),
    });
    assert!(worker.obd_ready && !worker.elm.is_can());
    worker.watch.every = Duration::ZERO;
    worker.handle(Job::StartLive(vec![0x0C]));
    sink.take();
    worker.poll_tick();
    assert!(Collect::named(&sink.take(), "fault_watch").is_empty());
    // Nothing answers any more: that is not an empty fault memory.
    silent.store(true, Ordering::SeqCst);
    worker.poll_tick();
    assert_eq!(
        Collect::named(&sink.take(), "fault_watch")[0]["read"],
        false
    );
}

#[test]
fn the_look_for_new_codes_comes_every_30_seconds_and_only_when_wanted() {
    // Off until somebody switches it on.
    let (mut worker, sink) = demo_worker();
    worker.handle(Job::StartLive(vec![0x0C]));
    sink.take();
    worker.poll_tick();
    assert_eq!(asked_07(&sink), 0);

    let clock = caruspex_demo::DemoClock::new(20.0);
    let (mut worker, sink, _car) = watching(&clock);
    worker.watch.every = LOOK_EVERY;
    assert_eq!(LOOK_EVERY, Duration::from_secs(30));
    sink.take();
    // It asked a moment ago: every tick reads values.
    for _ in 0..5 {
        worker.poll_tick();
    }
    assert_eq!(asked_07(&sink), 0);
    worker.watch.every = Duration::ZERO;
    worker.poll_tick();
    assert_eq!(asked_07(&sink), 1);

    // While the acceleration is timed nothing gets in between.
    worker.handle(Job::StartTiming(vec![0x0D]));
    worker.poll_tick();
    assert_eq!(asked_07(&sink), 0);

    // Without a measurement and without a car no timer is set for it.
    worker.handle(Job::StopLive);
    assert!(!worker.poll_timer.active);
}

fn expert(worker: &mut Worker, sink: &Collect, hex: &str, confirmed: bool) -> serde_json::Value {
    sink.take();
    worker.handle(Job::ExpertSend {
        request: 0x7E0,
        response: 0x7E8,
        extended29: false,
        hex: hex.into(),
        confirmed,
    });
    Collect::named(&sink.take(), "expert_reply")[0].clone()
}

/// The page asks before it sends; the worker does not rely on that.
#[test]
fn the_expert_mode_sends_changes_only_with_a_yes_and_only_to_a_found_unit() {
    let (mut worker, sink) = demo_worker();
    let reply = expert(&mut worker, &sink, "22 F1 90", false);
    assert_eq!(reply["ok"], false, "before any scan");
    worker.found_units = vec![(0x7E0, 0x7E8, false)];
    let reply = expert(&mut worker, &sink, "22 F1 90", false);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply["answer"].as_str().unwrap().starts_with("62 F1 90"));
    let reply = expert(&mut worker, &sink, "14 FF FF FF", false);
    assert_eq!(
        (&reply["ok"], &reply["answer"]),
        (&false.into(), &"".into())
    );
    let reply = expert(&mut worker, &sink, "14 FF FF FF", true);
    assert_eq!(reply["answer"], "54", "{reply}");
    // No yes opens what is blocked.
    let reply = expert(&mut worker, &sink, "10 02", true);
    assert_eq!(
        (&reply["ok"], &reply["answer"]),
        (&false.into(), &"".into())
    );
}

#[test]
fn the_expert_mode_keeps_a_session_and_ends_it() {
    let (mut worker, sink) = demo_worker();
    worker.found_units = vec![(0x7E0, 0x7E8, false)];
    sink.take();
    worker.handle(Job::ExpertSend {
        request: 0x7E0,
        response: 0x7E8,
        extended29: false,
        hex: "10 03".into(),
        confirmed: false,
    });
    let events = sink.take();
    assert_eq!(Collect::named(&events, "expert_session")[0]["active"], true);
    assert!(worker.expert.is_some());
    worker.expert_tick();
    assert!(worker.expert.is_some(), "tester present was answered");
    worker.handle(Job::ExpertEnd);
    assert!(worker.expert.is_none());
    let events = sink.take();
    assert_eq!(
        Collect::named(&events, "expert_session")[0]["active"],
        false
    );
    // Live values run as before.
    worker.handle(Job::StartLive(vec![0x0C]));
    worker.poll_tick();
    assert!(!Collect::named(&sink.take(), "live_values").is_empty());
}

#[test]
fn a_dcan_cable_on_a_port_that_is_not_there_says_so() {
    let sink = Arc::new(Collect::default());
    let mut worker = Worker::new(sink.clone(), Arc::new(AtomicBool::new(false)));
    worker.handle(Job::OpenDcan {
        device: "COM_NO_SUCH_PORT".into(),
    });
    let events = sink.take();
    let failed = &Collect::named(&events, "failed")[0];
    assert_eq!(failed["link"], "dcan");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("COM_NO_SUCH_PORT")
    );
    assert_eq!(
        Collect::named(&events, "busy").last().unwrap()["active"],
        false
    );
}
