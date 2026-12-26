//! Raw CAN interfaces: the ELM327 front end with its own ISO-TP over a
//! scripted car on 11 and 29 bit, the BMW raw frames, the bus monitor, and
//! the SLCAN text protocol. Frames worked out by hand from ISO 15765-2/-4.

mod common;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use caruspex_link::{HeaderFormat, IsoTpBatch, IsoTpRequest, Transport, split_messages};
use caruspex_net::can_bus::{BeforeCan, CanElm, CanFrame, CanLink, SlcanLink, open_can_interface};
use common::MiniElm;

const VIN: &str = "WVWZZZAUZLW000001";

/// A car on the bus: engine unit with OBD on 11 and 29 bit, a BMW style
/// unit 12 behind 6F1, and a broadcast frame 0x132.
#[derive(Default)]
struct FakeCar {
    out: VecDeque<CanFrame>,
    flow_controls: usize,
    pending_cf: Vec<CanFrame>,
}

impl FakeCar {
    fn reply(&mut self, id: u32, extended: bool, mut data: Vec<u8>) {
        data.resize(8, 0xAA);
        self.out.push_back(CanFrame { id, extended, data });
    }

    /// Answers a request payload; multi frame answers wait for flow control.
    fn answer(&mut self, id: u32, extended: bool, payload: &[u8], target: Option<u8>) {
        let lead: Vec<u8> = target.into_iter().collect();
        let room = 7 - lead.len();
        if payload.len() <= room {
            let mut d = lead.clone();
            d.push(payload.len() as u8);
            d.extend_from_slice(payload);
            self.reply(id, extended, d);
            return;
        }
        let mut ff = lead.clone();
        ff.push(0x10 | (payload.len() >> 8) as u8);
        ff.push((payload.len() & 0xFF) as u8);
        let first = 6 - lead.len();
        ff.extend_from_slice(&payload[..first]);
        self.reply(id, extended, ff);
        self.pending_cf.clear();
        let mut n = 1u8;
        let mut at = first;
        while at < payload.len() {
            let mut cf = lead.clone();
            cf.push(0x20 | (n & 0x0F));
            cf.extend_from_slice(&payload[at..(at + 7 - lead.len()).min(payload.len())]);
            cf.resize(8, 0xAA);
            self.pending_cf.push(CanFrame {
                id,
                extended,
                data: cf,
            });
            at += 7 - lead.len();
            n += 1;
        }
    }

    fn vin_payload(head: &[u8]) -> Vec<u8> {
        let mut out = head.to_vec();
        out.extend_from_slice(VIN.as_bytes());
        out
    }

    fn heard(&mut self, f: &CanFrame) {
        let d = &f.data;
        // Flow control from the tester: release the consecutive frames.
        let bmw = !f.extended && f.id == 0x6F1;
        let pci = usize::from(bmw);
        if d.len() > pci && (d[pci] >> 4) == 3 {
            self.flow_controls += 1;
            let frames = std::mem::take(&mut self.pending_cf);
            self.out.extend(frames);
            return;
        }
        if bmw {
            if d.len() >= 5 && d[0] == 0x12 && d[2] == 0x22 && d[3] == 0xF1 && d[4] == 0x90 {
                self.answer(
                    0x612,
                    false,
                    &Self::vin_payload(&[0x62, 0xF1, 0x90]),
                    Some(0xF1),
                );
            }
            if d.len() >= 4 && d[0] == 0x12 && d[2] == 0x3E {
                self.answer(0x612, false, &[0x7E, 0x00], Some(0xF1));
            }
            if d.len() >= 5 && d[0] == 0x12 && d[2] == 0x19 {
                self.answer(0x612, false, &[0x59, 0x02, 0xFF], Some(0xF1));
            }
            return;
        }
        let obd11 = !f.extended && (f.id == 0x7DF || f.id == 0x7E0);
        let obd29 = f.extended && (f.id == 0x18DB33F1 || f.id == 0x18DA10F1);
        if !obd11 && !obd29 {
            return;
        }
        let id = if obd11 { 0x7E8 } else { 0x18DAF110 };
        let req = d[1..1 + usize::from(d[0] & 0x0F)].to_vec();
        if req == [0x01, 0x00] {
            self.answer(id, f.extended, &[0x41, 0x00, 0xBE, 0x3F, 0xA8, 0x13], None);
        }
        if req == [0x09, 0x02] {
            self.answer(
                id,
                f.extended,
                &Self::vin_payload(&[0x49, 0x02, 0x01]),
                None,
            );
        }
        if req == [0x03] {
            self.answer(id, f.extended, &[0x43, 0x01, 0x01, 0x71], None);
        }
        if req == [0x07] || req == [0x0A] {
            self.answer(id, f.extended, &[req[0] + 0x40, 0x00], None);
        }
    }
}

type SharedCar = Arc<Mutex<FakeCar>>;

struct FakeLink {
    car: SharedCar,
    only29: bool,
    quiet: usize,
    sent: Arc<Mutex<Vec<CanFrame>>>,
}

impl FakeLink {
    fn new(car: SharedCar, extended_only: bool) -> Self {
        Self {
            car,
            only29: extended_only,
            quiet: 0,
            sent: Arc::default(),
        }
    }
}

impl CanLink for FakeLink {
    fn send(&mut self, frame: &CanFrame) -> bool {
        self.sent.lock().unwrap().push(frame.clone());
        if self.only29 && !frame.extended {
            return true; // an 11-bit request nobody answers
        }
        self.car.lock().unwrap().heard(frame);
        true
    }

    fn receive(&mut self, _timeout_ms: u64) -> Option<CanFrame> {
        let mut car = self.car.lock().unwrap();
        if let Some(frame) = car.out.pop_front() {
            return Some(frame);
        }
        // Between answers the car keeps broadcasting.
        self.quiet += 1;
        if self.quiet.is_multiple_of(3) {
            return Some(CanFrame {
                id: 0x132,
                extended: false,
                data: vec![0x10, 0x96, 0x38, 0xFF, 0, 0, 0, 0],
            });
        }
        None
    }

    fn name(&self) -> String {
        "fake".into()
    }

    fn battery_voltage(&mut self) -> Option<f64> {
        Some(12.6)
    }
}

/// An SLCAN stick on a serial port, wired to the same car.
struct FakeSlcanPort {
    car: SharedCar,
    line: String,
    reply: String,
    commands: Arc<Mutex<Vec<String>>>,
}

impl FakeSlcanPort {
    fn new(car: SharedCar) -> Self {
        Self {
            car,
            line: String::new(),
            reply: String::new(),
            commands: Arc::default(),
        }
    }
}

impl Transport for FakeSlcanPort {
    fn write(&mut self, data: &[u8]) -> bool {
        self.line += &String::from_utf8_lossy(data);
        while let Some(end) = self.line.find('\r') {
            let cmd: String = self.line[..end].to_string();
            self.line.drain(..=end);
            self.commands.lock().unwrap().push(cmd.clone());
            if cmd == "V" {
                self.reply += "V1013\r";
            } else if cmd.is_empty() {
                self.reply += "\x07";
            } else if cmd.starts_with('t') || cmd.starts_with('T') {
                let extended = cmd.starts_with('T');
                let n = if extended { 8 } else { 3 };
                let dlc = usize::from(cmd.as_bytes()[1 + n] - b'0');
                let frame = CanFrame {
                    extended,
                    id: u32::from_str_radix(&cmd[1..1 + n], 16).unwrap(),
                    data: (0..dlc)
                        .map(|i| {
                            u8::from_str_radix(&cmd[2 + n + 2 * i..4 + n + 2 * i], 16).unwrap()
                        })
                        .collect(),
                };
                self.car.lock().unwrap().heard(&frame);
                self.reply += if extended { "Z\r" } else { "z\r" };
            } else {
                self.reply += "\r";
            }
        }
        true
    }

    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.reply);
        let mut car = self.car.lock().unwrap();
        while let Some(f) = car.out.pop_front() {
            out += &if f.extended {
                format!("T{:08X}{}", f.id, f.data.len())
            } else {
                format!("t{:03X}{}", f.id, f.data.len())
            };
            for b in &f.data {
                out += &format!("{b:02X}");
            }
            out.push('\r');
        }
        out.into_bytes()
    }

    fn flush_input(&mut self) {}

    fn name(&self) -> String {
        "COM9".into()
    }
}

#[test]
fn can_front_end_obd_on_11_bit_with_iso_tp_and_flow_control() {
    for headers in [false, true] {
        let car = SharedCar::default();
        let link = FakeLink::new(car.clone(), false);
        let sent = link.sent.clone();
        let mut elm = MiniElm::new(CanElm::new(Box::new(link), "fake (500 kbit/s)", 500000));
        assert_eq!(elm.connect("6").unwrap(), "ISO 15765-4 (CAN 11/500)");
        if headers {
            assert!(elm.set_headers(true));
        }
        assert_eq!(elm.read_vin(), VIN, "headers {headers}");
        assert!(car.lock().unwrap().flow_controls >= 1);
        // The flow control went to the engine's request id.
        assert!(
            sent.lock()
                .unwrap()
                .iter()
                .any(|f| f.id == 0x7E0 && f.data.first() == Some(&0x30))
        );
        let faults = elm.read_faults();
        assert_eq!(faults.len(), 1, "headers {headers}");
        assert_eq!(faults[0].1, "P0171");
        assert_eq!(
            elm.send("ATRV", 1000).first().map(String::as_str),
            Some("12.6V")
        );
    }
}

#[test]
fn can_front_end_29_bit_cars_are_found_as_well() {
    let car = SharedCar::default();
    let mut elm = MiniElm::new(CanElm::new(
        Box::new(FakeLink::new(car, true)),
        "fake",
        500000,
    ));
    // The car ignores 11 bit; the protocol order tries 29 bit next.
    assert_eq!(elm.connect("67").unwrap(), "ISO 15765-4 (CAN 29/500)");
    assert_eq!(elm.read_vin(), VIN);
}

#[test]
fn can_front_end_bmw_raw_frames_and_the_bus_monitor() {
    let car = SharedCar::default();
    let mut elm = MiniElm::new(CanElm::new(
        Box::new(FakeLink::new(car, false)),
        "fake",
        500000,
    ));
    elm.connect("6").unwrap();
    // The BMW engine unit through 6F1, framing by the caller itself.
    assert!(elm.address_extended(0x6F1, 0x612));
    assert_eq!(
        elm.extended_request(0x12, 0xF1, &[0x3E, 0x00], 600),
        Some(vec![0x7E, 0x00])
    );
    let vin = elm
        .extended_request(0x12, 0xF1, &[0x22, 0xF1, 0x90], 1500)
        .unwrap();
    assert_eq!(&vin[3..], VIN.as_bytes());
    elm.restore_default();
    // Listening: the broadcast frame 0x132 through the receive filter.
    let frames = elm.capture_frames(0x132, 200, 3);
    assert!(!frames.is_empty());
    assert_eq!(frames[0].len(), 8);
    assert_eq!(frames[0][1], 0x96);
}

#[test]
fn can_front_end_answers_like_an_elm327() {
    let car = SharedCar::default();
    let mut elm = CanElm::new(
        Box::new(FakeLink::new(car, false)),
        "fake (500 kbit/s)",
        250000,
    );
    assert_eq!(elm.name(), "fake (500 kbit/s)");
    elm.write(b"ATZ\r");
    assert_eq!(elm.read(100), b"ATZ\rELM327 v2.1\r\r>");
    elm.write(b"ATE0\r");
    elm.read(100);
    elm.write(b"AT@1\r");
    assert_eq!(elm.read(100), b"fake (500 kbit/s)\r\r>");
    elm.write(b"ATDPN\r");
    assert_eq!(elm.read(100), b"8\r\r>");
    elm.write(b"ATSP3\r");
    assert_eq!(elm.read(100), b"?\r\r>");
    elm.write(b"ATSP7\r");
    elm.read(100);
    elm.write(b"ATDP\r");
    assert_eq!(elm.read(100), b"ISO 15765-4 (CAN 29/250)\r\r>");
    elm.write(b"ATCP1\r");
    assert_eq!(elm.read(100), b"?\r\r>");
    elm.write(b"ATRV\r");
    assert_eq!(elm.read(100), b"12.6V\r\r>");
    // A mask has no effect here, so it is not confirmed.
    for mask in [&b"ATCF5E8\r"[..], b"ATCM5FF\r"] {
        elm.write(mask);
        assert_eq!(elm.read(100), b"?\r\r>");
    }
    elm.write(b"ATCFC1\r");
    assert_eq!(elm.read(100), b"OK\r\r>");
}

#[test]
fn slcan_bit_rate_channel_and_frames_in_the_lawicel_text_protocol() {
    let car = SharedCar::default();
    let port = FakeSlcanPort::new(car.clone());
    let commands = port.commands.clone();
    let mut link = SlcanLink::new(Box::new(port));
    link.open(500000).unwrap();
    assert!(commands.lock().unwrap().iter().any(|c| c == "S6"));
    assert!(commands.lock().unwrap().iter().any(|c| c == "O"));
    assert_eq!(link.name(), "SLCAN COM9 V1013");

    let mut elm = MiniElm::new(CanElm::new(Box::new(link), "SLCAN", 500000));
    elm.connect("6").unwrap();
    assert_eq!(elm.read_vin(), VIN);
    // Requests went out as t7DF8 frames.
    assert!(
        commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("t7DF8"))
    );
    // Extended addressing passes as it is: the address byte, then the frame.
    assert!(elm.address_extended(0x6F1, 0x612));
    let vin = elm
        .extended_request(0x12, 0xF1, &[0x22, 0xF1, 0x90], 1500)
        .unwrap();
    assert_eq!(&vin[3..], VIN.as_bytes());
    assert!(
        commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("t6F181203"))
    );
    elm.restore_default();
    // Closing the link closes the channel.
    drop(elm);
    assert_eq!(
        commands.lock().unwrap().last().map(String::as_str),
        Some("C")
    );

    let mut wrong = SlcanLink::new(Box::new(FakeSlcanPort::new(car)));
    assert!(wrong.open(123456).is_err());
}

#[test]
fn can_interface_specs_are_parsed_and_refused_cleanly() {
    let no_serial = |port: &str, _baud: u32| -> Result<Box<dyn Transport>, String> {
        Err(format!("no port {port}"))
    };
    let error = open_can_interface("nonsense:x", &no_serial).err().unwrap();
    assert!(!error.is_empty());
    assert!(error.ends_with("nonsense:x"));
    // SLCAN opens its port at 115200 baud and passes the reason on.
    assert_eq!(
        open_can_interface("slcan:COM5@250000", &no_serial)
            .err()
            .unwrap(),
        "no port COM5"
    );
    // A port that does not speak SLCAN.
    let car = SharedCar::default();
    let silent = move |_: &str, baud: u32| -> Result<Box<dyn Transport>, String> {
        assert_eq!(baud, 115200);
        let mut port = FakeSlcanPort::new(car.clone());
        port.reply.clear();
        Ok(Box::new(Mute(port)))
    };
    assert!(open_can_interface("slcan:COM5", &silent).is_err());
    // A good one: the name carries the bit rate.
    let car = SharedCar::default();
    let good = move |_: &str, _: u32| -> Result<Box<dyn Transport>, String> {
        Ok(Box::new(FakeSlcanPort::new(car.clone())))
    };
    let elm = open_can_interface("slcan:COM5@250000", &good).unwrap();
    assert_eq!(elm.name(), "SLCAN COM9 V1013 (250 kbit/s)");
    #[cfg(not(target_os = "linux"))]
    assert!(open_can_interface("socketcan:can0", &no_serial).is_err());
    #[cfg(not(windows))]
    {
        assert!(open_can_interface("j2534:x.dll", &no_serial).is_err());
        assert!(caruspex_net::j2534_devices().is_empty());
    }
}

/// A serial port where nothing answers.
struct Mute(FakeSlcanPort);

impl Transport for Mute {
    fn write(&mut self, _data: &[u8]) -> bool {
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        Vec::new()
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        self.0.name()
    }
}

// ---------------------------------------------------------------------------
// Units with real timing
// ---------------------------------------------------------------------------

type Script = Box<dyn FnMut(&CanFrame) -> Vec<(u64, CanFrame)> + Send>;

/// A unit that answers on a clock: every frame sent gets a list of answer
/// frames, each with its delay in ms from the moment it was sent.
struct Timed {
    script: Script,
    queue: VecDeque<(Instant, CanFrame)>,
}

impl Timed {
    fn new(script: Script) -> Self {
        Self {
            script,
            queue: VecDeque::new(),
        }
    }
}

impl CanLink for Timed {
    fn send(&mut self, frame: &CanFrame) -> bool {
        let now = Instant::now();
        for (delay, f) in (self.script)(frame) {
            self.queue
                .push_back((now + Duration::from_millis(delay), f));
        }
        self.queue.make_contiguous().sort_by_key(|(at, _)| *at);
        true
    }
    fn receive(&mut self, timeout_ms: u64) -> Option<CanFrame> {
        let limit = Instant::now() + Duration::from_millis(timeout_ms);
        match self.queue.front() {
            Some((at, _)) if *at <= limit => {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                self.queue.pop_front().map(|(_, f)| f)
            }
            _ => {
                std::thread::sleep(limit.saturating_duration_since(Instant::now()));
                None
            }
        }
    }
    fn name(&self) -> String {
        "timed".into()
    }
}

fn frame(id: u32, d: &[u8]) -> CanFrame {
    let mut data = d.to_vec();
    data.resize(8, 0xAA);
    CanFrame {
        id,
        extended: false,
        data,
    }
}

/// Sends one command to the front end and returns the answer lines.
fn ask(elm: &mut CanElm, command: &str) -> Vec<String> {
    elm.write(format!("{command}\r").as_bytes());
    String::from_utf8_lossy(&elm.read(10))
        .split(['\r', '>'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// A front end without echo, talking to 7E0.
fn timed_elm(unit: Timed) -> CanElm {
    let mut elm = CanElm::new(Box::new(unit), "timed", 500000);
    ask(&mut elm, "ATE0");
    ask(&mut elm, "ATSH7E0");
    elm
}

#[test]
fn can_front_end_shows_response_pending_on_its_own_line() {
    // 7F 22 78 first, then a long answer: a real ELM327 shows the pending
    // line on its own, then the long answer from index 0.
    let unit = Timed::new(Box::new(|f: &CanFrame| match f.data[0] >> 4 {
        0 => vec![
            (0, frame(0x7E8, &[0x03, 0x7F, 0x22, 0x78])),
            (
                5,
                frame(0x7E8, &[0x10, 0x0A, 0x62, 0xF1, 0x90, b'W', b'V', b'W']),
            ),
        ],
        3 => vec![(0, frame(0x7E8, &[0x21, b'Z', b'Z', b'Z', b'1', b'2']))],
        _ => Vec::new(),
    }));
    let mut elm = timed_elm(unit);
    assert_eq!(
        ask(&mut elm, "22F190"),
        [
            "7F 22 78",
            "00A",
            "0: 62 F1 90 57 56 57",
            "1: 5A 5A 5A 31 32 AA AA"
        ]
    );

    // A first frame that starts over drops the one before.
    let unit = Timed::new(Box::new(|f: &CanFrame| match f.data[0] >> 4 {
        0 => vec![
            (0, frame(0x7E8, &[0x10, 0x0A, 0x62, 0xF1, 0x90, 1, 2, 3])),
            (
                5,
                frame(0x7E8, &[0x10, 0x0A, 0x62, 0xF1, 0x90, b'W', b'V', b'W']),
            ),
        ],
        3 => vec![(10, frame(0x7E8, &[0x21, b'Z', b'Z', b'Z', b'1', b'2']))],
        _ => Vec::new(),
    }));
    let mut elm = timed_elm(unit);
    assert_eq!(
        ask(&mut elm, "22F190"),
        ["00A", "0: 62 F1 90 57 56 57", "1: 5A 5A 5A 31 32 AA AA"]
    );
}

/// A unit that answers every request on 7E0 with 7F 22 78 every 300 ms
/// for a minute and never with the real answer.
fn forever_pending() -> Timed {
    Timed::new(Box::new(|f: &CanFrame| {
        if f.id != 0x7E0 || f.data[0] >> 4 != 0 {
            return Vec::new();
        }
        (0..200)
            .map(|n| (20 + 300 * n, frame(0x7E8, &[0x03, 0x7F, 0x22, 0x78])))
            .collect()
    }))
}

#[test]
fn can_front_end_gives_up_on_a_unit_that_stays_busy() {
    // ISO 14229 lets a unit repeat 7F xx 78, but not for ever; a unit that
    // does must not hold the request, and with it the whole program. Both
    // ways run at once, each on its own thread.
    let (tx, rx) = mpsc::channel();
    let single = tx.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut elm = timed_elm(forever_pending());
        let lines = ask(&mut elm, "22F190");
        let _ = single.send((
            "request",
            start.elapsed(),
            lines.iter().all(|l| l == "7F 22 78"),
        ));
    });
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut elm = CanElm::new(Box::new(forever_pending()), "timed", 500000);
        let request = IsoTpRequest {
            request: 0x7E0,
            response: 0x7E8,
            extended: false,
            target: None,
            data: vec![0x22, 0xF1, 0x90],
        };
        let out = elm.exchange_all(&[request], 500);
        let _ = tx.send(("batch", start.elapsed(), !out[0].is_empty()));
    });
    for _ in 0..2 {
        let (what, took, right) = rx
            .recv_timeout(Duration::from_secs(45))
            .expect("still waiting after 45 s");
        assert!(right, "{what}: wrong answer");
        assert!(took < Duration::from_secs(35), "{what} took {took:?}");
    }
}

/// A unit with a long answer (216 bytes) whose 30 consecutive frames come
/// 50 ms apart: slow, but each well within the 1000 ms N_Cr of ISO 15765-2.
fn slow_long_answer() -> Timed {
    Timed::new(Box::new(|f: &CanFrame| match f.data[0] >> 4 {
        0 => vec![(
            0,
            frame(0x7E8, &[0x10, 216, 0x62, 0xF1, 0x90, 0x11, 0x11, 0x11]),
        )],
        3 => (1..=30u8)
            .map(|n| {
                (
                    50 * u64::from(n),
                    frame(0x7E8, &[0x20 | (n & 0x0F), 1, 2, 3, 4, 5, 6, 7]),
                )
            })
            .collect(),
        _ => Vec::new(),
    }))
}

#[test]
fn can_front_end_waits_for_each_consecutive_frame_not_the_whole_answer() {
    let mut elm = timed_elm(slow_long_answer());
    let lines = ask(&mut elm, "22F190");
    assert_eq!(lines[0], "0D8");
    assert_eq!(lines.len(), 32, "{lines:?}");

    let mut elm = CanElm::new(Box::new(slow_long_answer()), "timed", 500000);
    let request = IsoTpRequest {
        request: 0x7E0,
        response: 0x7E8,
        extended: false,
        target: None,
        data: vec![0x22, 0xF1, 0x90],
    };
    let out = elm.exchange_all(&[request], 500);
    assert_eq!(out[0].len(), 1, "one whole answer");
    assert_eq!(out[0][0].len(), 216);
}

#[test]
fn can_front_end_waits_for_a_busy_unit_after_another_one_answered() {
    // 03 to all: 7E8 needs a moment, 7E9 has no faults, then 7E8 names one.
    for multi in [false, true] {
        let unit = Timed::new(Box::new(move |f: &CanFrame| match f.data[0] >> 4 {
            0 if multi => vec![
                (0, frame(0x7E8, &[0x10, 0x08, 0x43, 3, 1, 0x33, 1, 0x34])),
                (5, frame(0x7E9, &[0x02, 0x43, 0x00])),
            ],
            0 => vec![
                (0, frame(0x7E8, &[0x03, 0x7F, 0x03, 0x78])),
                (5, frame(0x7E9, &[0x02, 0x43, 0x00])),
                (250, frame(0x7E8, &[0x04, 0x43, 0x01, 0x01, 0x33])),
            ],
            3 => vec![(250, frame(0x7E8, &[0x21, 1, 0x35]))],
            _ => Vec::new(),
        }));
        let mut elm = timed_elm(unit);
        ask(&mut elm, "ATSH7DF");
        ask(&mut elm, "ATH1");
        let messages = split_messages(&ask(&mut elm, "03"), HeaderFormat::Can11);
        assert!(
            messages.iter().any(|m| m.source == "7E8"
                && m.complete
                && m.bytes.starts_with(&[0x43])
                && m.bytes.len() > 2),
            "{messages:?}"
        );
    }
}

#[test]
fn can_front_end_raw_frames_keep_coming_while_a_long_answer_runs() {
    // BMW addressing: twelve consecutive frames 20 ms apart, longer
    // together than the wait for one more frame.
    let unit = Timed::new(Box::new(|f: &CanFrame| {
        (1..=12u8)
            .filter(|_| f.data[1] == 0x30)
            .map(|n| {
                let data = [0xF1, 0x20 | n, 1, 2, 3, 4, 5, 6];
                (20 * u64::from(n), frame(0x612, &data))
            })
            .collect()
    }));
    let mut elm = timed_elm(unit);
    for command in ["ATSH6F1", "ATCRA612", "ATCAF0"] {
        assert_eq!(ask(&mut elm, command), ["OK"]);
    }
    assert_eq!(ask(&mut elm, "1230000000000000").len(), 12);
}

#[test]
fn slcan_frames_of_an_earlier_request_can_be_thrown_away() {
    let port = Pieces(VecDeque::from([b"\r".to_vec(), b"t7E8302AABB\r".to_vec()]));
    let mut link = SlcanLink::new(Box::new(port));
    assert!(link.receive(0).is_some(), "the waiting frame");
    assert!(link.receive(0).is_none());
}

/// The bytes 62 F1 90 and then a pattern in which no two frames are alike.
fn long_payload(length: usize) -> Vec<u8> {
    let mut out = vec![0x62, 0xF1, 0x90];
    out.extend((3..length).map(|i| (i / 7 + i % 7) as u8));
    out
}

/// A unit that answers with `payload` in frames of `width` bytes (8 on
/// classic CAN, 64 on CAN FD) and leaves out the consecutive frame `lost`.
fn unit_with(payload: Vec<u8>, width: usize, lost: Option<usize>) -> Timed {
    Timed::new(Box::new(move |f: &CanFrame| {
        let raw = |data: Vec<u8>| CanFrame {
            id: 0x7E8,
            extended: false,
            data,
        };
        let n = payload.len();
        let mut first = if n > 0xFFF {
            vec![0x10, 0, 0, 0, (n >> 8) as u8, n as u8]
        } else {
            vec![0x10 | (n >> 8) as u8, n as u8]
        };
        let (head, rest) = payload.split_at(width - first.len());
        match f.data[0] {
            0x01..=0x07 => {
                first.extend_from_slice(head);
                vec![(0, raw(first))]
            }
            0x30 => rest
                .chunks(width - 1)
                .enumerate()
                .filter(|(i, _)| Some(*i) != lost)
                .map(|(i, part)| {
                    let mut data = vec![0x20 | ((i + 1) & 0x0F) as u8];
                    data.extend_from_slice(part);
                    data.resize(width, 0xAA);
                    (0, raw(data))
                })
                .collect(),
            _ => Vec::new(),
        }
    }))
}

#[test]
fn can_front_end_reads_answers_of_more_than_4095_bytes() {
    let payload = long_payload(5000);
    for width in [8, 64] {
        for (headers, format) in [("ATH0", HeaderFormat::None), ("ATH1", HeaderFormat::Can11)] {
            let mut elm = timed_elm(unit_with(payload.clone(), width, None));
            ask(&mut elm, headers);
            let messages = split_messages(&ask(&mut elm, "22F190"), format);
            assert_eq!(messages.len(), 1, "{width} {headers}");
            assert!(messages[0].complete, "{width} {headers}");
            assert!(messages[0].bytes == payload, "{width} {headers}");
        }
    }
}

#[test]
fn can_front_end_shows_a_lost_frame_as_an_incomplete_answer() {
    // Renumbered (as classic frames of a CAN FD answer, or by counting the
    // lines without headers) the gap would be gone.
    for (width, lost) in [(8, 0), (8, 3), (64, 0), (64, 1)] {
        for (headers, format) in [("ATH0", HeaderFormat::None), ("ATH1", HeaderFormat::Can11)] {
            let payload = long_payload(180);
            let mut elm = timed_elm(unit_with(payload.clone(), width, Some(lost)));
            ask(&mut elm, headers);
            let messages = split_messages(&ask(&mut elm, "22F190"), format);
            assert_eq!(messages.len(), 1, "{width} {lost} {headers}");
            assert!(!messages[0].complete, "{width} {lost} {headers}");
            assert!(
                payload.starts_with(&messages[0].bytes),
                "nothing from behind the gap: {width} {lost} {headers}"
            );
        }
    }
}

#[test]
fn can_front_end_refuses_an_answer_that_announces_too_much() {
    // 4 GB announced: flow control "overflow", and no answer, at once.
    let flow = Arc::new(Mutex::new(Vec::new()));
    let unit = |flow: &Arc<Mutex<Vec<u8>>>| {
        let flow = Arc::clone(flow);
        Timed::new(Box::new(move |f: &CanFrame| {
            if f.data[0] >> 4 == 3 {
                flow.lock().unwrap().push(f.data[0]);
                return Vec::new();
            }
            let data = [0x10, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x62, 0xF1];
            vec![(0, frame(0x7E8, &data))]
        }))
    };
    let mut elm = timed_elm(unit(&flow));
    assert_eq!(ask(&mut elm, "22F190"), ["NO DATA"]);
    let mut elm = CanElm::new(Box::new(unit(&flow)), "timed", 500000);
    let request = IsoTpRequest {
        request: 0x7E0,
        response: 0x7E8,
        extended: false,
        target: None,
        data: vec![0x22, 0xF1, 0x90],
    };
    assert!(elm.exchange_all(&[request], 500)[0].is_empty());
    assert_eq!(*flow.lock().unwrap(), [0x32, 0x32]);
}

/// A serial port that hands out the given pieces, one per read.
struct Pieces(VecDeque<Vec<u8>>);

impl Transport for Pieces {
    fn write(&mut self, _data: &[u8]) -> bool {
        true
    }
    fn read(&mut self, _timeout_ms: u64) -> Vec<u8> {
        self.0.pop_front().unwrap_or_default()
    }
    fn flush_input(&mut self) {}
    fn name(&self) -> String {
        "pieces".into()
    }
}

#[test]
fn slcan_lines_with_other_than_hex_digits_are_not_frames() {
    // Line noise in the data field must not turn into bytes of 0.
    let port = Pieces(VecDeque::from([
        b"t7E88GG00000000000000\rt7E8302AABB\r".to_vec()
    ]));
    let mut link = SlcanLink::new(Box::new(port));
    assert_eq!(
        link.receive(100),
        Some(CanFrame {
            id: 0x7E8,
            extended: false,
            data: vec![0x02, 0xAA, 0xBB],
        })
    );
}

#[test]
fn can_front_end_keeps_the_priority_of_an_eight_digit_header_to_five_bits() {
    // ATSH with 8 digits: the top byte is the priority, of which a 29 bit
    // id has room for 5 bits, as with ATCP. More would set the flag bits
    // of SocketCAN and J2534 (error, remote frame) above the id.
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    let unit = Timed::new(Box::new(move |f: &CanFrame| {
        seen.lock().unwrap().push(f.id);
        Vec::new()
    }));
    let mut elm = CanElm::new(Box::new(unit), "timed", 500000);
    ask(&mut elm, "ATSP7");
    ask(&mut elm, "ATSHFFDA10F1");
    elm.write(b"3E00\r");
    let _ = elm.read(10);
    assert_eq!(*sent.lock().unwrap(), [0x1FDA_10F1]);
}

// ---------------------------------------------------------------------------
// Requests in several frames, and the protocols before CAN
// ---------------------------------------------------------------------------

/// A unit that takes a long 2E request: the flow controls it answers with,
/// and every frame it got.
fn writable(flow: Vec<Vec<u8>>, got: Arc<Mutex<Vec<Vec<u8>>>>) -> Timed {
    let mut flow = VecDeque::from(flow);
    let mut open = 0u8;
    let mut have = 0usize;
    let mut total = 0usize;
    Timed::new(Box::new(move |f: &CanFrame| {
        got.lock().unwrap().push(f.data.clone());
        let mut next = |open: &mut u8| -> Vec<(u64, CanFrame)> {
            let Some(fc) = flow.pop_front() else {
                return Vec::new();
            };
            *open = fc[1];
            vec![(0, frame(0x7E8, &fc))]
        };
        match f.data[0] >> 4 {
            1 => {
                total = usize::from(f.data[0] & 0x0F) << 8 | usize::from(f.data[1]);
                have = 6;
                next(&mut open)
            }
            2 => {
                have += 7;
                if have >= total {
                    return vec![(0, frame(0x7E8, &[0x03, 0x6E, 0xF1, 0x90]))];
                }
                if open == 1 {
                    return next(&mut open);
                }
                open = open.saturating_sub(1);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }))
}

#[test]
fn a_long_request_goes_out_in_blocks_as_the_unit_asks() {
    let got = Arc::new(Mutex::new(Vec::new()));
    // Two frames, then the rest.
    let flow = vec![vec![0x30, 0x02, 0x00], vec![0x30, 0x00, 0x05]];
    let mut elm = timed_elm(writable(flow, got.clone()));
    // 2E F1 90 and 23 bytes: 26 bytes, 6 + 7 + 7 + 6.
    let data: String = (1..=23u8).map(|b| format!("{b:02X}")).collect();
    assert_eq!(ask(&mut elm, &format!("2EF190{data}")), ["6E F1 90"]);
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 4);
    assert_eq!(got[0], [0x10, 0x1A, 0x2E, 0xF1, 0x90, 1, 2, 3]);
    assert_eq!(got[1], [0x21, 4, 5, 6, 7, 8, 9, 10]);
    assert_eq!(got[2], [0x22, 11, 12, 13, 14, 15, 16, 17]);
    assert_eq!(got[3], [0x23, 18, 19, 20, 21, 22, 23, 0]);
}

#[test]
fn the_frame_number_of_a_long_request_wraps() {
    let got = Arc::new(Mutex::new(Vec::new()));
    let mut elm = timed_elm(writable(vec![vec![0x30, 0, 0]], got.clone()));
    let data = "55".repeat(150);
    assert_eq!(ask(&mut elm, &format!("2EF190{data}")), ["6E F1 90"]);
    let numbers: Vec<u8> = got.lock().unwrap()[1..].iter().map(|d| d[0]).collect();
    let expected: Vec<u8> = (1..=21u8).map(|n| 0x20 | (n & 0x0F)).collect();
    assert_eq!(numbers, expected);
}

#[test]
fn a_long_request_ends_when_the_unit_refuses_or_stays_silent() {
    for (flow, line) in [
        (vec![vec![0x32, 0, 0]], "BUFFER FULL"),
        (Vec::new(), "NO DATA"),
    ] {
        let got = Arc::new(Mutex::new(Vec::new()));
        let mut elm = timed_elm(writable(flow, got.clone()));
        assert_eq!(ask(&mut elm, "2EF1900102030405060708"), [line]);
        assert_eq!(got.lock().unwrap().len(), 1, "only the first frame");
    }
    // To all units at once there is nobody whose flow control would count.
    let got = Arc::new(Mutex::new(Vec::new()));
    let mut elm = timed_elm(writable(Vec::new(), got.clone()));
    ask(&mut elm, "ATSH7DF");
    assert_eq!(ask(&mut elm, "2EF1900102030405060708"), ["?"]);
    assert!(got.lock().unwrap().is_empty());
}

/// An interface that reaches the protocols before CAN; one unit answers on
/// the protocol of the car, with the checksum a device would deliver.
struct OldCar {
    speaks: BeforeCan,
    open: Option<BeforeCan>,
    log: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl CanLink for OldCar {
    fn send(&mut self, _frame: &CanFrame) -> bool {
        true
    }
    fn receive(&mut self, _timeout_ms: u64) -> Option<CanFrame> {
        None
    }
    fn name(&self) -> String {
        "old".into()
    }
    fn reaches_before_can(&self) -> bool {
        true
    }
    fn open_before_can(&mut self, protocol: Option<BeforeCan>) -> bool {
        self.open = protocol;
        protocol.is_none_or(|p| p == self.speaks)
    }
    fn exchange_before_can(&mut self, message: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.log.lock().unwrap().push(message.to_vec());
        Some(match &message[3..] {
            [0x01, 0x00] => vec![vec![
                0x86, 0xF1, 0x10, 0x41, 0x00, 0xBE, 0x3E, 0xB8, 0x11, 0x4A,
            ]],
            _ => Vec::new(),
        })
    }
}

#[test]
fn a_car_before_can_answers_through_the_same_front_end() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let link = OldCar {
        speaks: BeforeCan::KwpFast,
        open: None,
        log: log.clone(),
    };
    let mut elm = CanElm::new(Box::new(link), "old", 500000);
    ask(&mut elm, "ATE0");
    // The wrong protocol: no unit wakes up, nothing is asked.
    assert_eq!(ask(&mut elm, "ATSP3"), ["OK"]);
    assert_eq!(ask(&mut elm, "0100"), ["BUS INIT: ...ERROR"]);
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(ask(&mut elm, "ATSP5"), ["OK"]);
    assert_eq!(ask(&mut elm, "ATDPN"), ["5"]);
    assert_eq!(ask(&mut elm, "ATDP"), ["ISO 14230-4 (KWP FAST)"]);
    assert_eq!(ask(&mut elm, "0100"), ["41 00 BE 3E B8 11"]);
    // The format byte carries the length of the request.
    assert_eq!(log.lock().unwrap()[0], [0xC2, 0x33, 0xF1, 0x01, 0x00],);
    ask(&mut elm, "ATH1");
    assert_eq!(ask(&mut elm, "0100"), ["86 F1 10 41 00 BE 3E B8 11 4A"]);
    assert_eq!(ask(&mut elm, "0105"), ["NO DATA"]);
    // Back on CAN the old header is gone.
    ask(&mut elm, "ATSP6");
    assert_eq!(ask(&mut elm, "ATDPN"), ["6"]);
    // An interface with CAN only refuses, as before.
    let mut can = timed_elm(Timed::new(Box::new(|_: &CanFrame| Vec::new())));
    assert_eq!(ask(&mut can, "ATSP5"), ["?"]);
}
