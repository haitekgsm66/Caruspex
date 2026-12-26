//! BMW's K+DCAN cable on D-CAN: the frames of BMW-FAST, the session with
//! echo, response pending and late answers, and a whole scan of an E90 with
//! units that speak KWP2000 and one that speaks UDS. The byte examples are
//! worked out by hand from the frame layout.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use caruspex_i18n::{Language, set_language};
use caruspex_link::Elm327;
use caruspex_net::dcan_cable::{DcanSession, Parser, TESTER, connect_dcan, encode};
use caruspex_net::enet::{DiagLink, NetStream, hsfz};
use caruspex_protocols::{Uds, dcan_units, scan_ecus};

/// What the units behind the cable answer to a request, each a whole
/// message.
type Units = Box<dyn FnMut(u8, &[u8]) -> Vec<Vec<u8>> + Send>;

struct Cable {
    units: Units,
    echo: bool,
    inbound: VecDeque<u8>,
    asked: Vec<(u8, Vec<u8>)>,
    unplugged: bool,
}

#[derive(Clone)]
struct FakeCable(Arc<Mutex<Cable>>);

impl FakeCable {
    fn new(echo: bool, units: impl FnMut(u8, &[u8]) -> Vec<Vec<u8>> + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Cable {
            units: Box::new(units),
            echo,
            inbound: VecDeque::new(),
            asked: Vec::new(),
            unplugged: false,
        })))
    }

    fn asked(&self, unit: u8) -> Vec<Vec<u8>> {
        let cable = self.0.lock().unwrap();
        let to_unit = cable.asked.iter().filter(|(u, _)| *u == unit);
        to_unit.map(|(_, d)| d.clone()).collect()
    }
}

impl NetStream for FakeCable {
    fn send(&mut self, data: &[u8]) -> bool {
        let mut cable = self.0.lock().unwrap();
        if cable.unplugged {
            return false;
        }
        if cable.echo {
            cable.inbound.extend(data);
        }
        let mut parser = Parser::new();
        parser.feed(data);
        let request = parser.next().expect("a whole frame");
        assert_eq!(request.source, TESTER);
        cable.asked.push((request.target, request.data.clone()));
        for answer in (cable.units)(request.target, &request.data) {
            let frame = encode(TESTER, request.target, &answer).unwrap();
            cable.inbound.extend(frame);
        }
        true
    }

    fn receive(&mut self, buffer: &mut [u8], timeout_ms: u64) -> Option<usize> {
        let mut cable = self.0.lock().unwrap();
        if cable.unplugged {
            return None;
        }
        // In pieces, as a serial port hands them out.
        let n = buffer.len().min(3).min(cable.inbound.len());
        for slot in buffer.iter_mut().take(n) {
            *slot = cable.inbound.pop_front().unwrap();
        }
        drop(cable);
        if n == 0 {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms.min(5)));
        }
        Some(n)
    }
}

#[test]
fn frames_as_the_cable_takes_them() {
    // 82 12 F1 1A 80: the identification of the DME, sum 1F.
    assert_eq!(
        encode(0x12, TESTER, &[0x1A, 0x80]).unwrap(),
        [0x82, 0x12, 0xF1, 0x1A, 0x80, 0x1F]
    );
    // 64 bytes no longer fit the format byte.
    let long = encode(0x12, TESTER, &[0x36; 64]).unwrap();
    assert_eq!(long[..4], [0x80, 0x12, 0xF1, 64]);
    assert_eq!(long.len(), 4 + 64 + 1);
    assert_eq!(encode(0x12, TESTER, &[]), None);
    assert_eq!(encode(0x12, TESTER, &[0; 256]), None);
}

#[test]
fn frames_are_cut_from_a_noisy_stream() {
    let mut parser = Parser::new();
    parser.feed(&[0x00, 0x55]); // begins no frame
    parser.feed(&[0x82, 0xF1, 0x12, 0x7E, 0x00, 0x00]); // wrong sum
    let long = encode(TESTER, 0x12, &[0x62; 100]).unwrap();
    parser.feed(&long[..50]);
    assert_eq!(parser.next(), None, "half a frame");
    parser.feed(&long[50..]);
    let frame = parser.next().expect("the long frame");
    assert_eq!((frame.target, frame.source), (TESTER, 0x12));
    assert_eq!(frame.data, [0x62; 100]);

    // The form with a 16 bit length: 300 bytes.
    let mut big = vec![0x80, 0xF1, 0x40, 0x00, 0x01, 0x2C];
    big.extend([0x01; 300]);
    big.push(big.iter().fold(0u8, |a, &b| a.wrapping_add(b)));
    parser.feed(&big);
    assert_eq!(parser.next().expect("the big frame").data.len(), 300);
    assert_eq!(parser.next(), None);
}

#[test]
fn a_request_gets_its_answer_with_and_without_an_echo() {
    for echo in [true, false] {
        let cable = FakeCable::new(echo, |unit, data| match (unit, data) {
            // Busy first, then the answer.
            (0x12, [0x22, 0xF1, 0x90]) => {
                vec![vec![0x7F, 0x22, 0x78], vec![0x62, 0xF1, 0x90, 0x57]]
            }
            // An answer to something else before the right one.
            (0x40, [0x1A, 0x80]) => vec![vec![0x7E, 0x00], vec![0x5A, 0x80, 0x01]],
            _ => Vec::new(),
        });
        let mut session = DcanSession::new(Box::new(cable.clone()));
        let answer = session.request(0x12, &[0x22, 0xF1, 0x90], 500).unwrap();
        assert_eq!(answer[0].data, [0x62, 0xF1, 0x90, 0x57]);
        assert_eq!(answer[0].source, 0x12);
        let answer = session.request(0x40, &[0x1A, 0x80], 500).unwrap();
        assert_eq!(answer[0].data, [0x5A, 0x80, 0x01]);
        assert_eq!(session.echo_seen(), echo);

        // Nobody there; and nothing goes out for the address of all units.
        assert!(session.request(0x29, &[0x3E, 0x00], 300).is_err());
        let all = u16::from(hsfz::FUNCTIONAL);
        assert!(session.request(all, &[0x22, 0xF1, 0x8C], 300).is_err());
        assert!(cable.asked(hsfz::FUNCTIONAL).is_empty());

        assert!(!session.lost());
        cable.0.lock().unwrap().unplugged = true;
        assert!(session.lost());
        assert!(session.request(0x12, &[0x3E, 0x00], 300).is_err());
    }
}

#[test]
fn a_silent_car_and_a_dead_cable_are_told_apart() {
    set_language(Language::English);
    let cable = FakeCable::new(true, |_, _| Vec::new());
    let error = connect_dcan(Box::new(cable), "COM5").err().expect("no car");
    assert!(error.contains("switch on D-CAN"), "{error}");
    let cable = FakeCable::new(false, |_, _| Vec::new());
    let error = connect_dcan(Box::new(cable), "COM5")
        .err()
        .expect("no cable");
    assert!(error.contains("Nothing comes back"), "{error}");
}

/// An E90 after 03/2007: the engine and the junction box speak KWP2000 over
/// D-CAN, the instruments UDS. The rest is not fitted.
fn e90(unit: u8, data: &[u8]) -> Vec<Vec<u8>> {
    let answer = match (unit, data) {
        (0x12, [0x3E, ..]) => vec![0x7F, 0x3E, 0x12],
        (0x12, [0x1A, 0x80]) => {
            let mut d = vec![0x5A, 0x80, 0x00, 0x07];
            d.extend_from_slice(b"MSD80 7589138");
            d
        }
        // Two faults: 2A82 there and stored with the lamp on, 29CD stored.
        (0x12, [0x18, 0x02, 0xFF, 0xFF]) => {
            vec![0x58, 0x02, 0x2A, 0x82, 0xE0, 0x29, 0xCD, 0x20]
        }
        (0x12, [0x14, 0xFF, 0xFF]) => vec![0x54, 0xFF, 0xFF],
        (0x12, [0x14, ..]) => vec![0x7F, 0x14, 0x12],
        (0x00, [0x3E, ..]) => vec![0x7E],
        (0x00, [0x18, 0x02, 0xFF, 0xFF]) => vec![0x58, 0x00],
        (0x60, [0x3E, ..]) => vec![0x7E, 0x00],
        (0x60, [0x19, 0x02, ..]) => vec![0x59, 0x02, 0xFF, 0x93, 0x0A, 0x10, 0x2F],
        (0x60, [sid, ..]) => vec![0x7F, *sid, 0x31],
        (0x12 | 0x00, [sid, ..]) => vec![0x7F, *sid, 0x11],
        _ => return Vec::new(),
    };
    vec![answer]
}

#[test]
fn an_e90_is_scanned_and_cleared_over_the_cable() {
    set_language(Language::English);
    let cable = FakeCable::new(true, e90);
    let front = connect_dcan(Box::new(cable.clone()), "COM5").expect("the DME answers");
    let mut elm = Elm327::new();
    elm.connect(Box::new(front), "6").expect("without OBD");
    assert!(elm.is_can() && elm.without_obd() && elm.network_car());

    let list = dcan_units();
    let found = scan_ecus(&mut elm, &list, None, None);
    let present: Vec<i32> = found
        .iter()
        .filter(|u| u.present)
        .map(|u| u.definition.extended_address)
        .collect();
    assert_eq!(present.len(), 3, "{present:?}");
    let unit = |address: i32| {
        let mut all = found.iter();
        all.find(|u| u.definition.extended_address == address)
            .unwrap()
    };

    let engine = unit(0x12);
    assert!(engine.dtcs_read, "{}", engine.note);
    let codes: Vec<&str> = engine.dtcs.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["2A82", "29CD"]);
    assert!(engine.dtcs[0].test_failed && engine.dtcs[0].warning_lamp);
    assert!(engine.dtcs[1].confirmed && !engine.dtcs[1].test_failed);
    assert!(engine.info.system_name.contains("MSD80 7589138"));

    assert!(unit(0x00).dtcs_read && unit(0x00).dtcs.is_empty());
    assert!(unit(0x00).definition.name.contains("JBE"));
    assert_eq!(unit(0x60).dtcs[0].code, "930A10");

    let mut uds = Uds::new(&mut elm);
    uds.select(&engine.definition).unwrap();
    uds.clear_dtcs().expect("over 14 FF FF");
    let cleared = |d: &Vec<u8>| *d == [0x14, 0xFF, 0xFF];
    assert_eq!(cable.asked(0x12).iter().filter(|d| cleared(d)).count(), 1);
}
