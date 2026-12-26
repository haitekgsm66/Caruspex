//! BMW D-CAN through a K+DCAN cable ("INPA cable") with its switch on D-CAN,
//! for the cars from about 03/2007 that carry diagnosis on the CAN pins 6
//! and 14.
//!
//! The cable is a USB serial chip with a small controller behind it. The
//! computer sends whole messages in the frame of BMW-FAST at 115200 baud
//! 8N1, the controller does the ISO-TP on the bus (6F1 to the unit, 6xx
//! back) and hands the answer over in the same frame:
//!
//! ```text
//!   [80+length] [target] [source] [data ...] [sum]         1 to 63 bytes
//!   [80] [target] [source] [length] [data ...] [sum]       up to 255
//!   [80] [target] [source] [00] [hi] [lo] [data ...] [sum] longer answers
//! ```
//!
//! The sum is the plain sum of all bytes before it. The cable repeats what
//! it is sent, like on the K-line. That echo has target and tester the other
//! way round from an answer, so the session works with or without it.
//!
//! Protocol facts after the open source EdiabasLib (EdInterfaceObd, concept
//! D-CAN), read as protocol knowledge only. Not yet tried on a car.
//!
//! For the rest of the program the car looks as over ENET, see
//! [`crate::enet::EnetElm`]: units are reached by address, and the ones of
//! the E series that speak KWP2000 on D-CAN are read with its services.

use caruspex_i18n::l;
use caruspex_link::Serial;
use caruspex_link::timing::now_ms;

use crate::enet::{
    DRAIN_READS, DiagAnswer, DiagLink, EnetElm, Flavor, NetStream, PENDING_EXTRA_MS,
    PENDING_LIMIT_MS, answers_request, hsfz,
};

pub const BAUD: u32 = 115_200;
/// The tester on D-CAN and on the K-line.
pub const TESTER: u8 = 0xF1;
/// An ISO-TP message.
const MAX_MESSAGE: usize = 0xFFF;
const ELM_ABOUT: &str = "Caruspex D-CAN (K+DCAN cable)";

/// Units nearly every car has, asked to find out whether the cable reaches
/// one at all: engine, car access, instruments, junction box, brakes,
/// gateway of the F series.
const PROBE_UNITS: [u8; 6] = [0x12, 0x40, 0x60, 0x00, 0x29, 0x10];
const PROBE_MS: u64 = 300;

/// A request to one unit, `None` when it is empty or longer than the length
/// byte can say (255).
pub fn encode(target: u8, source: u8, data: &[u8]) -> Option<Vec<u8>> {
    let length = u8::try_from(data.len()).ok().filter(|&n| n > 0)?;
    let mut out = Vec::with_capacity(data.len() + 5);
    if length <= 0x3F {
        out.extend_from_slice(&[0x80 | length, target, source]);
    } else {
        out.extend_from_slice(&[0x80, target, source, length]);
    }
    out.extend_from_slice(data);
    out.push(sum(&out));
    Some(out)
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |a, &b| a.wrapping_add(b))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub target: u8,
    pub source: u8,
    pub data: Vec<u8>,
}

/// Cuts the bytes of the cable into frames. A byte that begins no frame, or
/// a frame whose sum is wrong, is stepped over one byte at a time.
#[derive(Debug, Default)]
pub struct Parser {
    buffer: Vec<u8>,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }
}

/// Header and data length of the frame at the start of `b`: `None` while
/// bytes are missing, `Some(None)` when no frame begins here.
fn measure(b: &[u8]) -> Option<Option<(usize, usize)>> {
    let format = *b.first()?;
    if format & 0x80 == 0 {
        return Some(None); // no address bytes
    }
    let short = usize::from(format & 0x3F);
    if short > 0 {
        return Some(Some((3, short)));
    }
    let length = usize::from(*b.get(3)?);
    if length > 0 {
        return Some(Some((4, length)));
    }
    let long = usize::from(u16::from_be_bytes([*b.get(4)?, *b.get(5)?]));
    Some((1..=MAX_MESSAGE).contains(&long).then_some((6, long)))
}

impl Iterator for Parser {
    type Item = Frame;

    fn next(&mut self) -> Option<Frame> {
        loop {
            let Some((header, length)) = measure(&self.buffer)? else {
                self.buffer.remove(0);
                continue;
            };
            let end = header + length;
            let expected = *self.buffer.get(end)?;
            if sum(&self.buffer[..end]) != expected {
                self.buffer.remove(0);
                continue;
            }
            let frame = Frame {
                target: self.buffer[1],
                source: self.buffer[2],
                data: self.buffer[header..end].to_vec(),
            };
            self.buffer.drain(..=end);
            return Some(frame);
        }
    }
}

/// Requests to single units through the cable.
pub struct DcanSession {
    stream: Box<dyn NetStream>,
    parser: Parser,
    closed: bool,
    echo_seen: bool,
}

impl DcanSession {
    pub fn new(stream: Box<dyn NetStream>) -> Self {
        Self {
            stream,
            parser: Parser::new(),
            closed: false,
            echo_seen: false,
        }
    }

    /// The cable repeated a request: it is alive and has power.
    pub fn echo_seen(&self) -> bool {
        self.echo_seen
    }

    /// Takes in what the cable has within `timeout_ms`; false when nothing
    /// came.
    fn receive(&mut self, timeout_ms: u64) -> bool {
        let mut buffer = [0u8; 512];
        match self.stream.receive(&mut buffer, timeout_ms) {
            None => {
                self.closed = true;
                false
            }
            Some(got) => {
                self.parser.feed(&buffer[..got]);
                got > 0
            }
        }
    }

    fn read_frame(&mut self, deadline: u64) -> Option<Frame> {
        loop {
            if let Some(frame) = self.parser.next() {
                return Some(frame);
            }
            let now = now_ms();
            if self.closed || now >= deadline {
                return None;
            }
            self.receive(deadline - now);
        }
    }

    /// Whether any of the usual units answers. A refusal is an answer too.
    pub fn car_answers(&mut self) -> bool {
        // 3E first; a unit that keeps quiet on it names itself on 1A 80.
        let questions: [&[u8]; 2] = [&[0x3E, 0x00], &[0x1A, 0x80]];
        for question in questions {
            for unit in PROBE_UNITS {
                if self.request(u16::from(unit), question, PROBE_MS).is_ok() {
                    return true;
                }
                if self.closed {
                    return false;
                }
            }
        }
        false
    }
}

impl DiagLink for DcanSession {
    fn lost(&mut self) -> bool {
        // Between two requests nothing comes in; the look only asks the
        // system whether the cable is still plugged in.
        self.receive(0);
        self.closed
    }

    fn request(
        &mut self,
        target: u16,
        data: &[u8],
        timeout_ms: u64,
    ) -> Result<Vec<DiagAnswer>, String> {
        let no_answer = || {
            l(
                "Keine Antwort vom Steuergerät.",
                "No answer from the control unit.",
            )
            .to_string()
        };
        // The address for all units is one of the ENET gateway, nothing is
        // known of the cable passing one on: the units are asked one by one.
        let Some(unit) = u8::try_from(target)
            .ok()
            .filter(|&unit| unit != hsfz::FUNCTIONAL)
        else {
            return Err(no_answer());
        };
        let Some(frame) = encode(unit, TESTER, data) else {
            return Err(l(
                "Nicht gesendet: Die Anfrage ist zu lang für das K+DCAN-Kabel.",
                "Not sent: the request is too long for the K+DCAN cable.",
            )
            .into());
        };
        // A late answer of the request before must not pass for this one's.
        for _ in 0..DRAIN_READS {
            if !self.receive(0) {
                break;
            }
        }
        self.parser.clear();
        if self.closed || !self.stream.send(&frame) {
            self.closed = true;
            return Err(l(
                "Das K+DCAN-Kabel ist nicht mehr erreichbar.",
                "The K+DCAN cable can no longer be reached.",
            )
            .into());
        }

        let start = now_ms();
        let mut deadline = start + timeout_ms.max(PROBE_MS);
        while let Some(input) = self.read_frame(deadline) {
            if input.target == unit && input.source == TESTER {
                self.echo_seen = true;
                continue;
            }
            if input.target != TESTER || input.source != unit || !answers_request(data, &input.data)
            {
                continue;
            }
            if matches!(input.data[..], [0x7F, _, 0x78, ..]) {
                // Still working: wait longer, up to an overall limit.
                deadline = (now_ms() + PENDING_EXTRA_MS).min(start + PENDING_LIMIT_MS);
                continue;
            }
            return Ok(vec![DiagAnswer {
                source: target,
                data: input.data,
            }]);
        }
        Err(no_answer())
    }
}

/// The serial port of the cable.
struct CablePort(Serial);

impl NetStream for CablePort {
    fn send(&mut self, data: &[u8]) -> bool {
        self.0.write(data)
    }

    fn receive(&mut self, buffer: &mut [u8], timeout_ms: u64) -> Option<usize> {
        if self.0.lost() {
            return None;
        }
        // Serial::read hands out at most 512 bytes, the size of the buffer
        // DcanSession reads with.
        let chunk = self.0.read(timeout_ms);
        let got = chunk.len().min(buffer.len());
        buffer[..got].copy_from_slice(&chunk[..got]);
        Some(got)
    }
}

/// Puts the ELM327 front end on a cable that reaches the car, or says why
/// it does not.
pub fn connect_dcan(stream: Box<dyn NetStream>, device: &str) -> Result<EnetElm, String> {
    let mut session = DcanSession::new(stream);
    if session.car_answers() {
        return Ok(
            EnetElm::new(Box::new(session), format!("K+DCAN {device}"), Flavor::Bmw)
                .with_about(ELM_ABOUT),
        );
    }
    Err(if session.echo_seen() {
        l(
            "Das Kabel arbeitet, aber kein Steuergerät antwortet über D-CAN. Steht der Schalter auf D-CAN, und ist die Zündung an? BMW bis etwa 03/2007 gehen über die K-Line, auf der Seite BMW über K-Line.",
            "The cable works, but no control unit answers over D-CAN. Is the switch on D-CAN and the ignition on? BMWs up to about 03/2007 use the K-line, on the page BMW via K-line.",
        )
    } else {
        l(
            "Vom Kabel kommt nichts zurück. Steckt es in der OBD-Buchse (es bekommt seinen Strom vom Auto), und ist es der richtige Anschluss?",
            "Nothing comes back from the cable. Is it plugged into the OBD socket (the car powers it), and is this the right port?",
        )
    }
    .into())
}

/// Opens the K+DCAN cable on a serial port and checks that the car answers.
/// DTR and RTS stay off, as on the K-line ([`caruspex_link::KLineStream`]).
pub fn open_dcan_cable(device: &str) -> Result<EnetElm, String> {
    let mut port = Serial::new();
    port.open(device, BAUD)?;
    port.set_control_lines(false, false);
    port.flush_input();
    connect_dcan(Box::new(CablePort(port)), device)
}
