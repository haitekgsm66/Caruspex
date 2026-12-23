//! Runs the built `caruspex_cli` binary. The files in `tests/golden/` are what
//! the C++ version printed for the same command line (line endings
//! normalised), so a difference here is a difference to the old tool.

use std::path::PathBuf;
use std::process::Command;

struct Run {
    out: String,
    err: String,
    code: i32,
}

fn run(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_caruspex_cli"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("the binary starts");
    Run {
        out: String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        err: String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        code: output.status.code().unwrap_or(-1),
    }
}

fn golden(name: &str) -> String {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "golden", name]
        .iter()
        .collect();
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
        // The demo pack shows the name of this program (brand.json).
        .replace("Caruspex demo", &demo_title())
}

fn demo_title() -> String {
    format!("{} demo", caruspex_i18n::BRAND)
}

fn check(args: &[&str], golden_name: &str) {
    let r = run(args);
    assert_eq!(r.out, golden(golden_name), "{args:?}");
}

const DEMO_REC: &str = "tests/data/demo.jsonl";
const UDS_REC: &str = "tests/data/demo-uds.jsonl";

// ---------------------------------------------------------------------------
// Text of the tool itself
// ---------------------------------------------------------------------------

#[test]
fn help_is_the_old_help() {
    check(&["help"], "help.txt");
    check(&["--help"], "help.txt");
    check(&["-h"], "help.txt");
    assert_eq!(run(&["help"]).code, 0);
}

#[test]
fn version_names_the_tool() {
    let r = run(&["version"]);
    assert_eq!(
        r.out,
        format!("caruspex_cli {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(run(&["--version"]).out, r.out);
}

#[test]
fn unknown_command_and_option_print_the_usage_and_exit_1() {
    check(&["bogus"], "unknown_command.txt");
    assert_eq!(run(&["bogus"]).code, 1);
    check(&["read", "--bogus"], "unknown_option.txt");
    assert_eq!(run(&["read", "--bogus"]).code, 1);
}

#[test]
fn option_without_value_is_an_unknown_option() {
    let r = run(&["read", "--tcp"]);
    assert!(
        r.out
            .starts_with("Unknown option: --tcp\n\nUsage: caruspex_cli")
    );
    assert_eq!(r.code, 1);
}

#[test]
fn bad_number_is_reported() {
    check(&["read", "--baud", "x"], "not_a_number.txt");
    assert_eq!(run(&["read", "--baud", "x"]).code, 1);
    assert_eq!(
        run(&["health", "--seconds", "1x2", "--demo"])
            .out
            .lines()
            .next(),
        Some("Adapter    : ELM327 v1.5"),
        "like std::stoi, trailing text after the digits is ignored"
    );
}

// ---------------------------------------------------------------------------
// The demo car, against what the C++ tool printed
// ---------------------------------------------------------------------------

#[test]
fn demo_read() {
    check(&["read", "--demo"], "demo_read.txt");
    check(&["read", "--demo", "--json"], "demo_read_json.txt");
}

#[test]
fn demo_vin() {
    check(&["vin", "--demo"], "demo_vin.txt");
    check(&["vin", "--demo", "--json"], "demo_vin_json.txt");
}

#[test]
fn demo_freeze() {
    check(&["freeze", "--demo"], "demo_freeze.txt");
    check(&["freeze", "--demo", "--json"], "demo_freeze_json.txt");
}

#[test]
fn demo_info_and_clear() {
    check(&["info", "--demo"], "demo_info.txt");
    check(&["clear", "--demo"], "demo_clear.txt");
    assert_eq!(run(&["clear", "--demo"]).code, 0);
}

#[test]
fn clearing_that_fails_ends_with_code_4() {
    // The recording has no answer to 04, and reading back still finds the
    // two faults: a script must see that nothing was cleared.
    let r = run(&["clear", "--replay", DEMO_REC]);
    assert!(r.out.contains("Clearing failed."), "{}", r.out);
    assert_eq!(r.code, 4);
}

#[test]
fn a_fault_memory_that_was_not_read_is_not_an_empty_one() {
    // The demo recording, with a checksum error in the answer to 03.
    let recording = std::fs::read_to_string(DEMO_REC).unwrap();
    let damaged = recording.replace("430201710420\\r", "4302017104 <DATA ERROR\\r");
    assert_ne!(damaged, recording);
    let path = std::env::temp_dir().join(format!("caruspex-damaged-{}.jsonl", std::process::id()));
    std::fs::write(&path, damaged).unwrap();
    let file = path.to_str().unwrap();
    let text = run(&["read", "--replay", file]);
    let json = run(&["read", "--replay", file, "--json"]);
    std::fs::remove_file(&path).unwrap();
    assert!(!text.out.contains("No faults stored"), "{}", text.out);
    assert!(text.out.contains("Fault memory not read"), "{}", text.out);
    assert_eq!(text.code, 4);
    assert!(json.out.contains("\"error\""), "{}", json.out);
    assert_eq!(json.code, 4);
}

#[test]
fn demo_live_prints_the_usual_values() {
    let r = run(&["live", "--demo"]);
    assert_eq!(r.code, 0);
    let rows: Vec<&str> = r.out.lines().skip_while(|l| !l.starts_with("  ")).collect();
    assert_eq!(rows.len(), 12);
    assert!(rows.iter().any(|l| l.contains("Engine speed")));
    // "  %-40s %10.2f %s"
    let rpm = rows.iter().find(|l| l.contains("Engine speed")).unwrap();
    assert!(rpm.ends_with(" 1/min"));
    assert!(rpm.contains('.'));
}

#[test]
fn demo_ecus_lists_every_unit() {
    let r = run(&["ecus", "--demo"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains(" MIL "));
    assert!(r.out.contains("CALID"));
    assert!(r.out.contains("spark ignition"));
}

#[test]
fn clear_live_info_and_ecus_give_json_too() {
    let json = |args: &[&str]| -> (serde_json::Value, i32) {
        let r = run(args);
        let v = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("{args:?}: {e}\n{}", r.out));
        (v, r.code)
    };
    let (v, code) = json(&["clear", "--demo", "--json"]);
    assert_eq!((&v["cleared"], code), (&true.into(), 0));
    let (v, code) = json(&["clear", "--replay", DEMO_REC, "--json"]);
    assert_eq!((&v["cleared"], code), (&false.into(), 4));
    assert!(!v["error"].as_str().unwrap().is_empty());

    let (v, code) = json(&["live", "--demo", "--json"]);
    assert_eq!(code, 0);
    let values = v["values"].as_array().unwrap();
    assert_eq!(values.len(), 12);
    assert!(values.iter().any(|v| v["name"] == "Engine speed"));

    let (v, code) = json(&["info", "--demo", "--json"]);
    assert_eq!((&v["vin"], code), (&"YCXDE15C7MC048217".into(), 0));
    assert_eq!(v["freezeFrame"]["dtc"], "P0171");
    assert_eq!(v["freezeFrame"]["values"].as_array().unwrap().len(), 9);

    let (v, code) = json(&["ecus", "--demo", "--json"]);
    assert_eq!(code, 0);
    assert!(v["status"].as_array().unwrap().len() > 1);
    assert!(!v["faults"].as_array().unwrap().is_empty());
    let units = v["units"].as_array().unwrap();
    assert!(!units[0]["calibrationIds"].as_array().unwrap().is_empty());
    assert!(!v["values"].as_array().unwrap().is_empty());
}

#[test]
fn demo_lifetime_values() {
    let r = run(&["lifetime", "--demo"]);
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(r.out.contains("Since the car was new:\n"));
    assert!(r.out.contains(" 7.2 l/100 km\n"), "{}", r.out);
    assert!(r.out.contains(" 42 km/h\n"), "{}", r.out);
    assert!(r.out.contains("unconfirmed"));
    // The bytes for a test report, with the number of items in front.
    assert!(r.out.contains("  17  7E8      01 00 00 "), "{}", r.out);

    let json = run(&["lifetime", "--demo", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    assert_eq!(v["layoutConfirmed"], false);
    assert_eq!(v["ecuSource"], "7E8");
    let km = v["distanceKm"]["lifetime"].as_f64().unwrap();
    assert!((48_207.0..48_400.0).contains(&km), "{km}");
    assert_eq!(v["raw"][0]["infoType"], "17");
}

#[test]
fn a_car_without_lifetime_values_says_so() {
    let r = run(&["lifetime", "--replay", DEMO_REC]);
    assert_eq!(r.code, 4, "{}", r.out);
    assert!(
        r.out.contains("does not give out lifetime values"),
        "{}",
        r.out
    );
}

#[test]
fn demo_probe() {
    let r = run(&["probe", "--demo"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("\nCommands:\n"));
    assert!(r.out.contains("\nVerdict: "));
    let json = run(&["probe", "--demo", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    assert_eq!(v["reachable"], true);
    assert!(v["checks"].as_array().unwrap().len() > 5);
}

#[test]
fn demo_health_has_the_report_and_valid_json() {
    let r = run(&["health", "--demo", "--seconds", "1"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("Reading readiness and warning lamp ...\n"));
    assert!(r.out.contains("Collecting 18 live values for 1 s ...\n"));
    assert!(r.out.contains("/100 ("));
    let j = run(&["health", "--demo", "--seconds", "1", "--json"]);
    // Progress lines stay out of the JSON.
    let v: serde_json::Value = serde_json::from_str(&j.out).unwrap();
    assert_eq!(v["liveSeries"]["seconds"], 1);
    assert!(v["liveSeries"]["snapshots"].as_i64().unwrap() >= 1);
    assert!(v["brand"].as_str().is_some());
}

#[test]
fn json_keys_keep_the_old_order() {
    let j = run(&["read", "--demo", "--json"]);
    let keys: Vec<&str> = j
        .out
        .lines()
        .filter(|l| l.starts_with("  \""))
        .map(|l| l.trim_start().split('"').nth(1).unwrap())
        .collect();
    // The keys of the C++ version first, then what is new.
    assert_eq!(
        keys,
        [
            "adapter",
            "vin",
            "brand",
            "status",
            "faults",
            "thisDriveCycle"
        ]
    );
}

// ---------------------------------------------------------------------------
// UDS
// ---------------------------------------------------------------------------

/// The time of the run is the only thing that differs between two runs.
fn without_timing(text: &str) -> String {
    text.lines()
        .filter(|l| !l.contains(" s.") && !l.trim_start().starts_with("\"seconds\""))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn uds_from_a_recording_matches_the_old_output() {
    let r = run(&["uds", "--replay", UDS_REC]);
    assert_eq!(
        without_timing(&r.out),
        without_timing(&golden("replay_uds.txt"))
    );
    let r = run(&["uds", "--replay", UDS_REC, "--json"]);
    assert_eq!(
        without_timing(&r.out),
        without_timing(&golden("replay_uds_json.txt"))
    );
}

#[test]
fn uds_demo_finds_its_six_units() {
    let r = run(&["uds", "--demo", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!(v["asked"], 6);
    assert_eq!(v["present"], 6);
    // Progress goes to stderr, only without --json.
    assert!(r.err.is_empty());
    let r = run(&["uds", "--demo"]);
    assert!(r.err.contains("[1/6] Engine ..."));
    assert!(r.out.contains("6 of 6 control units answered, "));
}

#[test]
fn uds_ids_are_parsed_like_before() {
    let r = run(&["uds", "--demo", "--ids", "760,b12,18DA28F1,0x737"]);
    assert!(r.out.contains("ECU 760 (760/768): present"));
    assert!(
        r.out
            .contains("ECU 18DA28F1 (18DA28F1/18DAF128): no answer")
    );
    assert!(r.out.contains("Engine control (DME) (6F1/612): no answer"));
    assert!(r.out.contains("ECU 737 (737/73F)"));
    assert!(r.out.contains("of 4 control units answered"));
    check(
        &["uds", "--demo", "--ids", "zz", "--json"],
        "uds_bad_id.txt",
    );
    assert_eq!(
        run(&["uds", "--demo", "--ids", "zz"]).out,
        "Not a hex id: zz\n"
    );
    assert_eq!(
        run(&["uds", "--demo", "--ids", "bzz"]).out,
        "Not a BMW address: bzz\n"
    );
    assert_eq!(run(&["uds", "--demo", "--ids", "zz"]).code, 1);
}

// ---------------------------------------------------------------------------
// Custom values
// ---------------------------------------------------------------------------

#[test]
fn custom_without_a_pack_lists_the_packs() {
    check(&["custom"], "custom_nothing.txt");
    check(
        &["custom", "--demo", "--pack", "nope"],
        "custom_unknown_pack.txt",
    );
    assert_eq!(run(&["custom"]).code, 1);
}

#[test]
fn custom_lists_and_reads_obdb_packs() {
    let r = run(&["custom", "--pack", "obdb:hyundai ioniq 5 2024"]);
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(r.out.contains("CC BY-SA 4.0"));
    let id = r
        .out
        .lines()
        .find_map(|l| l.trim().strip_prefix("obdb-hyundai-ioniq-5"))
        .map(|rest| format!("obdb-hyundai-ioniq-5{}", rest.split(' ').next().unwrap()))
        .expect("the IONIQ 5 pack is listed");
    let j = run(&["custom", "--pack", "obdb:ioniq 5", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&j.out).unwrap();
    assert!(
        v["packs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == id.as_str())
    );
    assert_eq!(run(&["custom", "--pack", "obdb:trabant 601"]).code, 1);
    // The demo car does not answer the IONIQ 5, but the pack is loaded and
    // every value is asked for.
    let read = run(&["custom", "--demo", "--pack", &id, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&read.out).unwrap();
    assert!(
        v["title"].as_str().unwrap().contains("(OBDb)"),
        "{}",
        read.out
    );
    assert!(v["values"].as_array().unwrap().len() > 50);
}

/// The values of the body control unit of an MG are only read when --ids
/// names it: it can set off the alarm.
#[test]
fn custom_leaves_the_body_unit_of_an_mg_out() {
    let list = run(&["custom", "--pack", "obdb:MG ZS EV", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&list.out).unwrap();
    let id = v["packs"][0]["id"].as_str().unwrap();
    let read = |extra: &[&str]| {
        let mut args = vec!["custom", "--demo", "--json", "--pack", id];
        args.extend(extra);
        run(&args)
    };
    let at_the_body_unit = |v: &serde_json::Value| {
        v["values"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["header"] == "740" || v["name"] == "Headlights on")
            .count()
    };

    let r = read(&[]);
    assert!(r.err.contains("the alarm can go off"), "{}", r.err);
    let without: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!(at_the_body_unit(&without), 0);
    assert_eq!(without["leftOut"][0]["request"], "740");
    let left_out = without["leftOut"][0]["values"].as_u64().unwrap() as usize;
    assert!(left_out >= 9, "{left_out}");

    let with: serde_json::Value = serde_json::from_str(&read(&["--ids", "740"]).out).unwrap();
    assert_eq!(at_the_body_unit(&with), left_out);
    assert!(with["leftOut"].is_null());
    assert_eq!(
        with["values"].as_array().unwrap().len(),
        without["values"].as_array().unwrap().len() + left_out
    );
}

#[test]
fn custom_demo_reads_the_demo_pack() {
    let r = run(&["custom", "--demo"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains(&format!("{}\n", demo_title())));
    assert!(r.out.contains("9 of 9 values read, "), "{}", r.out);
    let j = run(&["custom", "--demo", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&j.out).unwrap();
    assert_eq!(v["title"], demo_title());
    assert_eq!(v["read"], 9);
    assert_eq!(v["failed"], 0);
    assert_eq!(v["values"].as_array().unwrap().len(), 9);
}

#[test]
fn custom_csv_import_reports_what_it_skipped() {
    let dir = std::env::temp_dir().join(format!("caruspex_cli_csv_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("values.csv");
    std::fs::write(
        &file,
        "Name,ShortName,ModeAndPID,Equation,Min Value,Max Value,Units,Header\n\
         Engine speed,RPM,010C,((A*256)+B)/4,0,8000,rpm,\n\
         Broken,BRK,zz,A,0,1,,\n",
    )
    .unwrap();
    let r = run(&["custom", "--demo", "--csv", file.to_str().unwrap()]);
    assert!(r.out.contains("Skipped: "));
    assert!(r.out.contains("Engine speed"));
    assert!(r.out.contains("1 of 1 values read, "));
    let missing = run(&[
        "custom",
        "--demo",
        "--csv",
        dir.join("none.csv").to_str().unwrap(),
    ]);
    assert!(missing.out.starts_with("Cannot open "));
    assert_eq!(missing.code, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Recording and replay
// ---------------------------------------------------------------------------

#[test]
fn replay_matches_the_old_output() {
    for (args, name) in [
        (vec!["read"], "replay_read.txt"),
        (vec!["read", "--json"], "replay_read_json.txt"),
        (vec!["vin"], "replay_vin.txt"),
        (vec!["freeze", "--json"], "replay_freeze_json.txt"),
        (vec!["health", "--seconds", "0"], "replay_health.txt"),
        (
            vec!["health", "--seconds", "0", "--json"],
            "replay_health_json.txt",
        ),
        (vec!["probe"], "replay_probe.txt"),
        (vec!["ecus"], "replay_ecus.txt"),
    ] {
        let mut full = args.clone();
        full.extend(["--replay", DEMO_REC]);
        check(&full, name);
    }
}

#[test]
fn replay_of_a_missing_file_fails_with_code_2() {
    let r = run(&["read", "--replay", "tests/data/none.jsonl"]);
    assert!(r.out.starts_with("Cannot open the recording: "));
    assert_eq!(r.code, 2);
    let j = run(&["read", "--replay", "tests/data/none.jsonl", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&j.out).unwrap();
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .starts_with("Cannot open the recording")
    );
}

#[test]
fn a_recorded_session_plays_back_the_same() {
    let dir = std::env::temp_dir().join(format!("caruspex_cli_rec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("session.jsonl");
    let path = file.to_str().unwrap();

    let live = run(&["read", "--demo", "--record", path]);
    assert_eq!(live.code, 0);
    assert!(live.out.contains(&format!("Recording  : {path}\n")));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("{\"format\":\"caruspex-recording\""));

    let played = run(&["read", "--replay", path]);
    assert_eq!(played.code, 0);
    // Same fault list and status, apart from the header of the replay.
    let tail = |s: &str| s.split("\nVIN: ").nth(1).map(str::to_string);
    assert_eq!(tail(&played.out), tail(&live.out));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn verbose_log_goes_to_stderr_with_json() {
    let r = run(&["read", "--demo", "--json", "-v"]);
    assert!(r.err.contains("ATZ"));
    serde_json::from_str::<serde_json::Value>(&r.out).unwrap();
    let r = run(&["read", "--demo", "-v"]);
    assert!(r.out.contains("ATZ"));
}

#[test]
fn fast_timing_is_shown() {
    let r = run(&["read", "--demo", "--fast-timing"]);
    assert!(r.out.contains("Timing     : ATAT"));
}

// ---------------------------------------------------------------------------
// Connections that cannot work
// ---------------------------------------------------------------------------

#[test]
fn missing_connections_fail_with_the_old_messages() {
    let r = run(&["read", "--tcp", "127.0.0.1:1"]);
    assert!(
        r.out
            .starts_with("Connection failed: No connection to 127.0.0.1:1")
    );
    assert_eq!(r.code, 2);
    let r = run(&["read", "--tcp", "127.0.0.1:1", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .starts_with("Connection failed: ")
    );
    let r = run(&["read", "--tcp", "127.0.0.1:x"]);
    assert_eq!(r.code, 2);
}

#[test]
fn kklcheck_without_the_port_stops_at_once() {
    let r = run(&["kklcheck", "--port", "NO_SUCH_PORT"]);
    assert!(r.out.starts_with(
        "KKL self-test on NO_SUCH_PORT\nThe cable does NOT need to be plugged into the car for this.\n\n[fail]  Cannot open the port: "
    ));
    assert_eq!(r.code, 2);
}

#[test]
fn interfaces_prints_something() {
    let r = run(&["interfaces"]);
    assert_eq!(r.code, 0);
    assert!(!r.out.is_empty());
}

#[test]
fn j1939_reads_the_demo_truck() {
    let r = run(&["j1939", "--demo", "--json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!(v["vin"], "YCXTR42H4NC051739");
    assert_eq!(v["units"].as_array().unwrap().len(), 5);
    let engine = &v["active"].as_array().unwrap()[0];
    assert_eq!(engine["mil"], true);
    assert_eq!(engine["faults"][0]["spn"], 105);
    assert_eq!(engine["faults"][0]["fmi"], 3);
    assert!(v["previous"].as_array().unwrap().len() >= 2);
    assert!(
        v["values"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["spn"] == 190)
    );
    // At 500 kbit/s nothing is heard.
    let r = run(&["j1939", "--demo", "--rate", "500"]);
    assert_eq!(r.code, 2);
    assert!(
        r.out
            .starts_with("Connection failed: Nothing can be heard on the J1939 bus.")
    );
}

// ---------------------------------------------------------------------------
// report: the PDF
// ---------------------------------------------------------------------------

/// A file in the temp directory that is removed again.
struct TempPdf(PathBuf);

impl TempPdf {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("caruspex-cli-{}-{name}.pdf", std::process::id())))
    }
    fn arg(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.0).unwrap()
    }
}

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn page_count(pdf: &str) -> usize {
    let at = pdf.find("/Type /Pages").expect("page tree");
    let count = &pdf[at..][pdf[at..].find("/Count ").unwrap() + 7..];
    count
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap()
}

/// The text pdftotext reads from the file, if it is installed.
fn pdftotext(path: &std::path::Path) -> Option<String> {
    let out = Command::new("pdftotext")
        .args(["-enc", "UTF-8"])
        .arg(path)
        .arg("-")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn report_of_the_demo_car_is_a_pdf_with_its_faults() {
    let file = TempPdf::new("demo");
    // No live series: the findings, and so the page count, do not depend
    // on how fast the machine is.
    let r = run(&["report", "--demo", "--seconds", "0", file.arg()]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.err.is_empty(), "{}", r.err);
    assert!(r.out.contains("Report     : "), "{}", r.out);
    assert!(r.out.trim_end().ends_with("(4 pages)"), "{}", r.out);

    let bytes = file.bytes();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.ends_with(b"%%EOF\n"));
    let pdf = String::from_utf8_lossy(&bytes);
    assert_eq!(page_count(&pdf), 4);
    assert_eq!(pdf.matches("/Type /Page /Parent").count(), 4);
    for code in ["P0171", "P0420", "P0300"] {
        assert!(pdf.contains(&format!("({code}) Tj")), "{code}");
    }
    assert!(pdf.contains("(YCXDE15C7MC048217) Tj"));
    assert!(pdf.contains("(Diagnostic report) Tj"));
    assert!(pdf.contains("(Page 4 of 4) Tj"));
    assert!(pdf.contains("(Freeze frame data) Tj"));
    assert!(pdf.contains("(Since the car was new) Tj"));

    // A real reader, where one is installed, sees the same.
    if let Some(text) = pdftotext(&file.0) {
        assert!(text.contains("P0420"), "{text}");
        assert!(text.contains("Catalyst system efficiency below threshold"));
        assert!(text.contains("Page 1 of 4"));
    }
}

#[test]
fn report_in_german_keeps_its_umlauts() {
    let file = TempPdf::new("de");
    let r = run(&[
        "report",
        "--demo",
        "--seconds",
        "0",
        "--lang",
        "de",
        file.arg(),
    ]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.err.is_empty(), "nothing replaced: {}", r.err);
    let pdf = String::from_utf8_lossy(&file.bytes()).into_owned();
    // "Prüfbericht" with ü as WinAnsi 0xFC.
    assert!(pdf.contains("(Pr\\374fbericht) Tj"));
    assert!(pdf.contains("(gespeichert) Tj"));
    if let Some(text) = pdftotext(&file.0) {
        assert!(text.contains("Prüfbericht"), "{text}");
        assert!(text.contains("Bereitschaftstests"));
    }
}

#[test]
fn report_falls_back_to_english_for_other_scripts() {
    let file = TempPdf::new("ja");
    let r = run(&[
        "report",
        "--demo",
        "--seconds",
        "0",
        "--lang",
        "ja",
        "--json",
        file.arg(),
    ]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(
        r.err,
        "Note: the PDF fonts cannot show \u{65E5}\u{672C}\u{8A9E} (ja), so the report is in English.\n"
    );
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!(v["language"], "en");
    assert_eq!(v["pages"], 4);
    assert_eq!(v["faults"], 3);
    assert!(String::from_utf8_lossy(&file.bytes()).contains("(Diagnostic report) Tj"));
}

#[test]
fn a_recording_is_not_read_faster_than_a_car_answers() {
    let r = run(&["health", "--replay", DEMO_REC, "--seconds", "1", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    let taken = v["liveSeries"]["snapshots"].as_i64().unwrap();
    assert!((1..=21).contains(&taken), "{taken} rounds in a second");
}

#[test]
fn report_from_a_recording() {
    let file = TempPdf::new("replay");
    let r = run(&["report", "--replay", DEMO_REC, "--seconds", "0", file.arg()]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let pdf = String::from_utf8_lossy(&file.bytes()).into_owned();
    assert!(pdf.contains("(P0171) Tj"));
}

#[test]
fn a_car_that_answers_nothing_gets_no_score() {
    let replay = ["--replay", "tests/data/no-answers.jsonl", "--seconds", "1"];
    let r = run(&[&["health"], &replay[..]].concat());
    assert!(
        r.out.contains("No score, no check could be made"),
        "{}",
        r.out
    );
    assert!(!r.out.contains("/100"), "{}", r.out);
    assert!(!r.out.contains("green"), "{}", r.out);
    assert_eq!(r.code, 4);

    let r = run(&[&["health", "--json"], &replay[..]].concat());
    let v: serde_json::Value = serde_json::from_str(&r.out).unwrap();
    assert!(v["score"].is_null(), "{}", r.out);
    assert!(v["grade"].is_null(), "{}", r.out);
    assert_eq!(v["checksRun"], 0);
    assert_eq!(r.code, 4);

    let file = TempPdf::new("no-answers");
    run(&[&["report"], &replay[..], &[file.arg()]].concat());
    let pdf = String::from_utf8_lossy(&file.bytes()).into_owned();
    assert!(pdf.contains("there is no rating"));
    assert!(!pdf.contains("(100) Tj"));
}

#[test]
fn report_errors() {
    let r = run(&["report", "--demo"]);
    assert_eq!(r.code, 1);
    assert!(r.out.starts_with("report needs the name of the PDF file"));
    let r = run(&["report", "--demo", "--lang", "xx", "x.pdf"]);
    assert_eq!(r.code, 1);
    assert!(r.out.starts_with("Unknown language: xx"));
    // Other commands still refuse a stray argument.
    let r = run(&["read", "--demo", "x.pdf"]);
    assert_eq!(r.code, 1);
    assert!(
        r.out
            .starts_with("Unknown option: x.pdf\n\nUsage: caruspex_cli")
    );
    let r = run(&["report", "--demo", "--seconds", "0", "no/such/dir/x.pdf"]);
    assert_eq!(r.code, 5);
    assert!(
        r.out.contains("Cannot write no/such/dir/x.pdf"),
        "{}",
        r.out
    );
}

// ---------------------------------------------------------------------------
// A car without OBD over ENET (issue 117), from a recording of the way
// ---------------------------------------------------------------------------

const ENET_NO_OBD_REC: &str = "tests/data/enet-no-obd.jsonl";

#[test]
fn obd_commands_on_a_car_without_obd_say_that_uds_is_the_way() {
    for command in [
        "read", "live", "log", "pids", "freeze", "ecus", "health", "clear",
    ] {
        let r = run(&[command, "--replay", ENET_NO_OBD_REC]);
        assert_eq!(r.code, 4, "{command}: {}{}", r.out, r.err);
        let text = format!("{}{}", r.out, r.err);
        assert!(text.contains("does not answer OBD"), "{command}: {text}");
        assert!(text.contains("use uds"), "{command}: {text}");
    }
    let r = run(&["read", "--json", "--replay", ENET_NO_OBD_REC]);
    assert_eq!(r.code, 4);
    assert!(r.out.contains("does not answer OBD"), "{}", r.out);
}

#[test]
fn uds_replays_a_recording_of_a_car_without_obd() {
    let r = run(&["uds", "--replay", ENET_NO_OBD_REC]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("without OBD"), "{}", r.out);
    assert!(r.out.contains("control units answered"), "{}", r.out);
}

#[test]
fn enet_takes_an_address_and_refuses_anything_else() {
    let r = run(&["enet", "not-an-address"]);
    assert_eq!(r.code, 1);
    assert!(r.out.contains("Not an IPv4 address"), "{}", r.out);
}

// ---------------------------------------------------------------------------
// log: live values as CSV
// ---------------------------------------------------------------------------

#[test]
fn log_writes_only_csv_to_the_standard_output() {
    let r = run(&[
        "log",
        "--demo",
        "--pids",
        "0C,0D,05",
        "--every",
        "100",
        "--seconds",
        "1",
    ]);
    assert_eq!(r.code, 0, "{}", r.err);
    let mut lines = r.out.lines();
    assert_eq!(
        lines.next(),
        Some("time_s,utc,Engine speed (1/min),Vehicle speed (km/h),Coolant temperature (°C)")
    );
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
    assert!((2..=10).contains(&rows.len()), "{} rows", rows.len());
    let mut before = -1.0;
    for row in &rows {
        assert_eq!(row.len(), 5, "{row:?}");
        let at: f64 = row[0].parse().unwrap();
        // 0.9996 s is written as 1.000.
        assert!(at > before && at <= 1.0, "{row:?}");
        before = at;
        assert!(row[1].ends_with('Z'), "{row:?}");
        assert!(row[2..].iter().all(|v| v.parse::<f64>().is_ok()), "{row:?}");
    }
}

#[test]
fn log_writes_a_file_and_never_over_an_old_one() {
    let path = std::env::temp_dir().join(format!("caruspex-cli-{}-log.csv", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let name = path.to_str().unwrap();
    let args = ["log", "--demo", "--every", "200", "--seconds", "1", name];
    let r = run(&args);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("Connection : "), "{}", r.out);
    let text = std::fs::read_to_string(&path).unwrap();
    let again = run(&args);
    let kept = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(text.starts_with("time_s,utc,"), "{text}");
    assert!(text.lines().count() >= 2 && text.ends_with('\n'), "{text}");
    assert_eq!(again.code, 1);
    assert!(again.out.contains("already exists"), "{}", again.out);
    assert_eq!(kept, text);
}

#[test]
fn pids_lists_what_the_car_offers() {
    let r = run(&["pids", "--demo"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.starts_with("pid,name,unit\n"), "{}", r.out);
    assert!(r.out.contains("\n0C,Engine speed,1/min\n"), "{}", r.out);
    let json = run(&["pids", "--demo", "--json"]);
    assert_eq!(json.code, 0, "{}", json.err);
    assert!(json.out.contains("\"Engine speed\""), "{}", json.out);
}

#[test]
fn log_refuses_what_is_no_live_value() {
    let r = run(&["log", "--demo", "--pids", "0C,zz"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.out, "");
    assert!(r.err.contains("Not a mode 01 value: zz"), "{}", r.err);
}

#[test]
fn without_can_nothing_goes_over_can() {
    // The demo car only speaks CAN, so without it there is no contact.
    let r = run(&["read", "--demo", "--no-can", "-v"]);
    assert_eq!(r.code, 3, "{}", r.out);
    assert!(r.out.contains("ATSP3"), "{}", r.out);
    for protocol in 6..=9 {
        assert!(!r.out.contains(&format!("ATSP{protocol}")), "{}", r.out);
    }
    for args in [
        &["read", "--no-can", "--can", "slcan:none"][..],
        &["j1939", "--no-can", "--demo"],
        &["tp20", "--no-can"],
    ] {
        let r = run(args);
        assert_eq!(r.code, 1);
        assert!(r.out.contains("--no-can does not go together"), "{}", r.out);
    }
}
