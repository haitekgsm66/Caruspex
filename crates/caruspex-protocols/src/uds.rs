//! Unified Diagnostic Services (ISO 14229) over an ELM327, read-only plus
//! clearing fault codes.
//!
//! Almost every car since about 2008 speaks UDS on CAN, not only the engine
//! but also ABS, airbag, gearbox, instrument cluster, climate and the body
//! units. Standard OBD-II (modes 01 to 0A) only reaches the emission related
//! units; UDS reaches all of them, as long as the gateway lets the diagnostic
//! socket talk to them. Caruspex only reads: fault memory, identification.
//! The one writing service is clearing faults, with the same warnings as
//! everywhere.
//!
//! The ELM327 is told whom to talk to with ATSH (request id) and ATCRA
//! (response id); for 29-bit ids ATCP/ATSH and ATCRA work the same way.
//! BMW style extended addressing (one target byte in front of every frame)
//! is done in raw mode (ATCAF0) with the ISO-TP framing in Caruspex itself,
//! because many ELM327 clones handle ATCEA badly or not at all.
//! Afterwards the default OBD addressing is restored.

use caruspex_data::dtc::{decode_dtc, lookup_dtc};
use caruspex_data::ecu_addresses::{BMW_TESTER, EcuDefinition};
use caruspex_data::failure_types::failure_type_text;
use caruspex_i18n::l;
use caruspex_link::timing::{now_ms, sleep_ms};
use caruspex_link::{
    Elm327, ElmStatus, HeaderFormat, IsoTpRequest, decode_messages, split_messages,
};

use crate::bmw_kline::{bmw_fault_text, identification_text};
use crate::kwp2000::session_not_opened;

/// How long an ECU may keep answering 7F xx 78 ("still working") before we
/// give up. ISO 14229 allows 5 s per pending answer (P2* server); clearing a
/// big fault memory can need a few of them.
const PENDING_LIMIT_MS: u64 = 10000;
const MAX_ROUNDS: usize = 25;

// Timeouts on the PC side. The adapter itself gives up after its own ATST
// timer and prints "NO DATA", which normally comes much earlier.
const AT_TIMEOUT_MS: u64 = 2000;
const SHORT_REQUEST_MS: u64 = 1000;
const CLEAR_REQUEST_MS: u64 = 5000;
/// A unit behind a CAN interface may say "still working" for half a minute.
const EXPERT_WAIT_MS: u64 = 35000;

/// The usual wait of [`Uds::request`].
pub const DEFAULT_UDS_TIMEOUT_MS: u64 = 2000;

/// One fault from service 19: the two-byte SAE code plus the failure type
/// byte (what kind of fault) and the status byte (how current it is).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UdsDtc {
    /// "C0035", "B1000", "U0100"
    pub code: String,
    /// Third byte, SAE J2012-DA failure type.
    pub failure_type: u8,
    /// "Kurzschluss nach Masse" / "circuit short to ground"
    pub failure_text: String,
    /// ISO 14229 status byte.
    pub status: u8,
    /// Bit 0: failing right now.
    pub test_failed: bool,
    /// Bit 2.
    pub pending: bool,
    /// Bit 3: stored.
    pub confirmed: bool,
    /// Bit 7.
    pub warning_lamp: bool,
    /// Description from the DTC database.
    pub text: String,
}

/// What an ECU says about itself (service 22), empty where it does not answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UdsEcuInfo {
    /// F187 spare part number
    pub part_number: String,
    /// F189 or F195
    pub software_version: String,
    /// F191 or F193
    pub hardware_version: String,
    /// F197
    pub system_name: String,
    /// F18C
    pub serial: String,
    /// F190
    pub vin: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UdsEcu {
    pub definition: EcuDefinition,
    /// Answered at all.
    pub present: bool,
    /// Never asked, because the adapter refused the address; `note` says so.
    pub refused_by_adapter: bool,
    /// Service 19 worked.
    pub dtcs_read: bool,
    pub info: UdsEcuInfo,
    pub dtcs: Vec<UdsDtc>,
    /// Plain text if something went wrong, active language.
    pub note: String,
}

fn hex_id(value: u32, digits: usize) -> String {
    format!("{value:0digits$X}")
}

/// True if the adapter answered the AT command with OK.
pub(crate) fn at_ok(elm: &mut Elm327, command: &str) -> bool {
    let r = elm.send(command, AT_TIMEOUT_MS);
    if r.status == ElmStatus::AdapterError {
        return false;
    }
    r.lines
        .iter()
        .any(|line| line.to_ascii_uppercase().contains("OK"))
}

/// Plain text for a negative response code (ISO 14229-1 annex A).
pub(crate) fn nrc_text(nrc: u8) -> String {
    let text: Option<&str> = match nrc {
        0x10 => Some(l("allgemeine Ablehnung", "general reject")),
        0x11 => Some(l("Dienst wird nicht unterstützt", "service not supported")),
        0x12 => Some(l(
            "Unterfunktion wird nicht unterstützt",
            "sub-function not supported",
        )),
        0x13 => Some(l(
            "falsche Länge oder falsches Format",
            "incorrect message length or format",
        )),
        0x14 => Some(l("Antwort wäre zu lang", "response too long")),
        0x21 => Some(l("beschäftigt, bitte wiederholen", "busy, repeat request")),
        0x22 => Some(l(
            "Bedingungen nicht erfüllt (Zündung, Motorzustand, Geschwindigkeit?)",
            "conditions not correct (ignition, engine state, speed?)",
        )),
        0x24 => Some(l(
            "falsche Reihenfolge der Anfragen",
            "request sequence error",
        )),
        0x31 => Some(l(
            "Kennung oder Wert außerhalb des Bereichs",
            "request out of range",
        )),
        0x33 => Some(l(
            "Zugriff gesperrt, braucht eine Freischaltung (Security Access)",
            "security access denied",
        )),
        0x35 => Some(l("falscher Schlüssel", "invalid key")),
        0x36 => Some(l("zu viele Versuche", "exceeded number of attempts")),
        0x37 => Some(l(
            "Wartezeit noch nicht abgelaufen",
            "required time delay not expired",
        )),
        0x72 => Some(l(
            "allgemeiner Programmierfehler",
            "general programming failure",
        )),
        0x78 => Some(l("Antwort noch in Arbeit", "response pending")),
        0x7E => Some(l(
            "Unterfunktion in der aktiven Sitzung nicht unterstützt",
            "sub-function not supported in active session",
        )),
        0x7F => Some(l(
            "Dienst in der aktiven Sitzung nicht unterstützt",
            "service not supported in active session",
        )),
        _ => None,
    };
    let code = format!("0x{nrc:02X}");
    let out = l("Steuergerät lehnt ab: ", "Control unit refuses: ");
    match text {
        Some(text) => format!("{out}{text} ({code})"),
        None => format!("{out}{}{code}", l("Code ", "code ")),
    }
}

fn still_busy() -> String {
    l(
        "Steuergerät bleibt beschäftigt und liefert keine Antwort.",
        "Control unit stays busy and never delivers the answer.",
    )
    .to_string()
}

pub(crate) fn no_data() -> String {
    l(
        "Keine Antwort vom Steuergerät (NO DATA).",
        "No answer from the control unit (NO DATA).",
    )
    .to_string()
}

/// What came back for one request.
#[derive(Default)]
struct Exchange {
    /// Any answer at all, negative ones included.
    answered: bool,
    positive: bool,
    /// Positive response without the service id.
    data: Vec<u8>,
    error: String,
    /// The negative response code of a refusal.
    nrc: Option<u8>,
    /// Part of the answer got lost, also when asked again: `data` ends there.
    cut: bool,
}

/// Why a fault list with a gap is not handed on as if it were the whole one,
/// with the codes that did arrive.
pub(crate) fn cut_list_error<'a>(codes: impl Iterator<Item = &'a str>) -> String {
    let mut text = long_answer_lost();
    let codes: Vec<&str> = codes.collect();
    if !codes.is_empty() {
        text.push(' ');
        text.push_str(l(
            "Gelesen wurden nur diese Codes: ",
            "Only these codes were read: ",
        ));
        text.push_str(&codes.join(", "));
    }
    text
}

fn long_answer_lost() -> String {
    l(
        "Lange Antwort kam nicht vollständig an.",
        "A long answer did not arrive completely.",
    )
    .to_string()
}

/// Hex bytes of one raw adapter line, the 11-bit id dropped when headers
/// are on. Spaces may be on or off.
fn raw_line_bytes(line: &str, headers: bool) -> Vec<u8> {
    let mut hex = String::new();
    for c in line.chars() {
        if c.is_ascii_hexdigit() {
            hex.push(c);
        } else if c != ' ' {
            return Vec::new(); // "NO DATA", "CAN ERROR", "0:" ...
        }
    }
    if headers {
        if hex.len() < 3 {
            return Vec::new();
        }
        hex.drain(..3);
    }
    if !hex.len().is_multiple_of(2) {
        return Vec::new();
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
        .collect()
}

pub(crate) fn raw_frame(bytes: &[u8]) -> String {
    (0..8)
        .map(|i| format!("{:02X}", bytes.get(i).copied().unwrap_or(0x00)))
        .collect()
}

/// One request with BMW style extended addressing: the reassembled answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendedReply {
    pub answered: bool,
    /// Reassembled ISO-TP payload, service byte first.
    pub payload: Vec<u8>,
    pub error: String,
}

/// ISO-TP reassembly of raw frames that start with the tester address.
struct Reassembly {
    tester: u8,
    headers: bool,
    payload: Vec<u8>,
    expected: usize,
    next_index: u32,
    first_frame_seen: bool,
    answered: bool,
}

impl Reassembly {
    // Every frame of the unit starts with the tester address, then the PCI.
    fn take(&mut self, lines: &[String]) {
        for line in lines {
            let b = raw_line_bytes(line, self.headers);
            if b.len() < 2 || b[0] != self.tester {
                continue;
            }
            let pci = b[1];
            let kind = pci >> 4;
            if kind == 0 && !self.first_frame_seen {
                let length = usize::from(pci & 0x0F);
                if length == 0 || b.len() < 2 + length {
                    continue;
                }
                // A pending answer (7F xx 78) may come before the real one;
                // the last single frame wins.
                self.payload = b[2..2 + length].to_vec();
                self.expected = length;
                self.answered = true;
            } else if kind == 1 && b.len() >= 3 {
                self.expected = (usize::from(pci & 0x0F) << 8) | usize::from(b[2]);
                let mut start = 3;
                if self.expected == 0 && b.len() >= 7 {
                    // More than 4095 bytes: the length in four more bytes.
                    self.expected = u32::from_be_bytes([b[3], b[4], b[5], b[6]]) as usize;
                    start = 7;
                }
                self.payload = b[start..].to_vec();
                self.first_frame_seen = true;
                self.next_index = 1;
                self.answered = true;
            } else if kind == 2 && self.first_frame_seen {
                if u32::from(pci & 0x0F) != (self.next_index & 0x0F) {
                    continue; // repeated or out of order
                }
                self.next_index += 1;
                self.payload.extend_from_slice(&b[2..]);
            }
        }
    }
}

/// One request with BMW style extended addressing, the framing done here:
/// the ISO-TP frames as the raw lines of the adapter (CAN auto formatting
/// off). `target` is the unit's address, the answer has to start with
/// `tester`. Requests up to six bytes (one single frame).
pub fn extended_request(
    elm: &mut Elm327,
    target: u8,
    tester: u8,
    bytes: &[u8],
    timeout_ms: u64,
) -> ExtendedReply {
    let mut reply = ExtendedReply::default();
    if bytes.is_empty() || bytes.len() > 6 {
        reply.error = l(
            "Anfrage zu lang (höchstens 6 Bytes mit erweiterter Adresse).",
            "Request too long (at most 6 bytes with extended addressing).",
        )
        .to_string();
        return reply;
    }
    let headers = elm.header_format() == HeaderFormat::Can11;
    let mut frame = vec![target, bytes.len() as u8];
    frame.extend_from_slice(bytes);
    let raw = elm.send(&raw_frame(&frame), timeout_ms);
    if raw.status == ElmStatus::AdapterError {
        reply.error = raw.message;
        return reply;
    }

    let mut r = Reassembly {
        tester,
        headers,
        payload: Vec::new(),
        expected: 0,
        next_index: 1,
        first_frame_seen: false,
        answered: false,
    };
    r.take(&raw.lines);

    if r.first_frame_seen {
        // Flow control from the tester: send everything, no pause. The
        // consecutive frames come back as the answer to this frame.
        let mut round = 0;
        while round < 4 && r.payload.len() < r.expected {
            let more = elm.send(&raw_frame(&[target, 0x30, 0x00, 0x00]), timeout_ms);
            if more.status == ElmStatus::AdapterError {
                break;
            }
            let before = r.payload.len();
            r.take(&more.lines);
            if r.payload.len() == before {
                break;
            }
            round += 1;
        }
        if r.payload.len() < r.expected {
            reply.answered = r.answered;
            reply.error = long_answer_lost();
            return reply;
        }
    }
    r.payload.truncate(r.expected);
    reply.answered = r.answered;
    reply.payload = r.payload;
    if !reply.answered {
        reply.error = no_data();
    }
    reply
}

/// The same rounds as `exchange`, for BMW style extended addressing.
fn exchange_extended(
    elm: &mut Elm327,
    (target, tester): (u8, u8),
    bytes: &[u8],
    timeout_ms: u64,
) -> Exchange {
    let mut ex = Exchange::default();
    let sid = bytes.first().copied().unwrap_or(0);
    let start = now_ms();
    for _ in 0..MAX_ROUNDS {
        let r = extended_request(elm, target, tester, bytes, timeout_ms);
        if !r.answered || r.payload.is_empty() {
            ex.error = r.error;
            return ex;
        }
        let b = &r.payload;
        ex.answered = true;
        if u32::from(b[0]) == u32::from(sid) + 0x40 {
            ex.positive = true;
            ex.data = b[1..].to_vec();
            return ex;
        }
        if b[0] == 0x7F && b.len() >= 3 && b[1] == sid {
            if b[2] == 0x78 || b[2] == 0x21 {
                if now_ms() - start > PENDING_LIMIT_MS {
                    ex.error = still_busy();
                    return ex;
                }
                sleep_ms(if b[2] == 0x21 { 100 } else { 20 });
                continue;
            }
            ex.error = nrc_text(b[2]);
            ex.nrc = Some(b[2]);
            return ex;
        }
        ex.error = l(
            "Keine verwertbare Antwort erhalten.",
            "No usable response received.",
        )
        .to_string();
        return ex;
    }
    ex.error = still_busy();
    ex
}

/// Reading these took a control unit off the network. EE13 and EE14 at the
/// driver assistance unit (1301) of a Polestar 4: the unit was gone for a
/// minute, the airbag lamp blinked and the gateway took no connection until
/// the adapter was plugged in again (one source, catalogue/hazards.yaml,
/// MIT). No value here needs them, so they are never sent, to any unit and
/// also not to all at once.
const NEVER_READ: [u16; 2] = [0xEE13, 0xEE14];

/// Whether a request reads data by one of the identifiers in [`NEVER_READ`].
pub fn never_sent(bytes: &[u8]) -> bool {
    match bytes {
        [0x22, ids @ ..] => ids
            .as_chunks::<2>()
            .0
            .iter()
            .any(|id| NEVER_READ.contains(&u16::from_be_bytes(*id))),
        _ => false,
    }
}

/// Whether a request opens a session other than the default one (01) and the
/// extended one (03) of ISO 14229, such as the programming session (02).
fn opens_other_session(bytes: &[u8]) -> bool {
    matches!(bytes, [0x10, rest @ ..] if !matches!(rest, [0x01] | [0x03]))
}

/// One request with all its rounds (7F xx 78 / 21 asks again). `extended`
/// holds the target and tester bytes of extended addressing, None for normal
/// addressing. With `only_from` (the id as the adapter prints it) the
/// answers of other control units do not count.
fn exchange(
    elm: &mut Elm327,
    bytes: &[u8],
    timeout_ms: u64,
    extended: Option<(u8, u8)>,
    only_from: Option<&str>,
) -> Exchange {
    let mut ex = Exchange::default();
    if never_sent(bytes) {
        ex.error = l(
            "Diese Anfrage wird nie gesendet: sie hat bei einem Auto ein Steuergerät lahmgelegt.",
            "This request is never sent: it took a control unit of one car off the network.",
        )
        .to_string();
        return ex;
    }
    if opens_other_session(bytes) {
        ex.error = session_not_opened();
        return ex;
    }
    if let Some(bytes_in_front) = extended {
        return exchange_extended(elm, bytes_in_front, bytes, timeout_ms);
    }
    if bytes.is_empty() || bytes.len() > 7 {
        // The ELM327 only sends single frames: at most seven data bytes.
        ex.error = l(
            "Anfrage zu lang für den Adapter (höchstens 7 Bytes).",
            "Request too long for the adapter (at most 7 bytes).",
        )
        .to_string();
        return ex;
    }
    let command: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    let sid = bytes[0];

    let start = now_ms();
    let mut asked_again = false;
    for _ in 0..MAX_ROUNDS {
        let raw = elm.send(&command, timeout_ms);
        if raw.status == ElmStatus::AdapterError {
            ex.error = raw.message;
            return ex;
        }
        // decode_messages knows the adapter's status lines (NO DATA, CAN
        // ERROR, ...). The service filter does not matter for that part.
        let status = decode_messages(&raw.lines, sid, elm.header_format());
        if status.status == ElmStatus::BusError {
            ex.error = status.message;
            return ex;
        }
        let mut pending = false;
        let mut busy = false;
        let mut refusal: Option<u8> = None;
        let mut lost = false;
        for msg in split_messages(&raw.lines, elm.header_format()) {
            let b = &msg.bytes;
            if only_from.is_some_and(|unit| unit != msg.source) {
                continue;
            }
            if !msg.complete && (b.is_empty() || !asked_again) {
                lost = true;
                continue;
            }
            if b.is_empty() {
                continue;
            }
            if u32::from(b[0]) == u32::from(sid) + 0x40 {
                ex.answered = true;
                ex.positive = true;
                ex.data = b[1..].to_vec();
                ex.cut = !msg.complete;
                return ex; // a positive answer wins over a pending one before it
            }
            if b[0] == 0x7F && b.len() >= 3 && b[1] == sid {
                ex.answered = true;
                if b[2] == 0x78 {
                    pending = true;
                } else if b[2] == 0x21 {
                    busy = true;
                } else if refusal.is_none() {
                    refusal = Some(b[2]);
                }
            }
        }
        if lost {
            // A frame seldom gets lost twice.
            if !asked_again {
                asked_again = true;
                continue;
            }
            ex.error = long_answer_lost();
            return ex;
        }
        if let Some(nrc) = refusal {
            ex.error = nrc_text(nrc);
            ex.nrc = Some(nrc);
            return ex;
        }
        if pending || busy {
            // The ECU is still working. The adapter stopped listening at its
            // own timeout, so the late answer can only be had by asking
            // again. Every service used here may be repeated safely.
            if now_ms() - start > PENDING_LIMIT_MS {
                ex.error = still_busy();
                return ex;
            }
            sleep_ms(if busy && !pending { 100 } else { 20 });
            continue;
        }
        if status.status == ElmStatus::NoData
            && raw
                .lines
                .first()
                .is_some_and(|line| line.to_ascii_uppercase().starts_with("NO DATA"))
        {
            ex.error = no_data();
            return ex;
        }
        ex.error = l(
            "Keine verwertbare Antwort erhalten.",
            "No usable response received.",
        )
        .to_string();
        return ex;
    }
    ex.error = still_busy();
    ex
}

/// Printable ASCII only, trimmed. Identification strings are often padded
/// with spaces, zero bytes or 0xFF.
fn clean_ascii(bytes: &[u8]) -> String {
    let out: String = bytes
        .iter()
        .filter(|&&b| (0x20..=0x7E).contains(&b))
        .map(|&b| b as char)
        .collect();
    out.trim_matches(' ').to_string()
}

/// GM sends a part number as four bytes, the number itself. Empty for any
/// other length and for an unwritten one (all zero or all FF).
fn gm_part_number(bytes: &[u8]) -> String {
    match <[u8; 4]>::try_from(bytes).map(u32::from_be_bytes) {
        Ok(0 | u32::MAX) | Err(_) => String::new(),
        Ok(number) => number.to_string(),
    }
}

fn status_bits(dtc: &mut UdsDtc, status: u8) {
    dtc.status = status;
    dtc.test_failed = (status & 0x01) != 0;
    dtc.pending = (status & 0x04) != 0;
    dtc.confirmed = (status & 0x08) != 0;
    dtc.warning_lamp = (status & 0x80) != 0;
}

/// Decodes the three-byte DTC of service 19 ("C0035" plus failure type).
pub fn decode_uds_dtc(b1: u8, b2: u8, b3: u8, status: u8) -> UdsDtc {
    let mut dtc = UdsDtc {
        code: decode_dtc(i32::from(b1), i32::from(b2)),
        ..UdsDtc::default()
    };
    if dtc.code.is_empty() {
        dtc.code = "P0000".to_string();
    }
    dtc.failure_type = b3;
    dtc.failure_text = failure_type_text(i32::from(b3));
    status_bits(&mut dtc, status);
    dtc.text = lookup_dtc(&dtc.code, "").text;
    dtc
}

/// The answer to 18 02 FF 00 without the service byte: the number of faults,
/// then three bytes each. False when it holds fewer than it announces.
/// `bmw`: the two bytes are one of BMW's own codes, shown as four hex digits
/// the way INPA does ("2A82").
fn decode_kwp_dtcs(data: &[u8], bmw: bool) -> (Vec<UdsDtc>, bool) {
    let Some((&count, records)) = data.split_first() else {
        return (Vec::new(), false);
    };
    let count = usize::from(count);
    let records = records.as_chunks::<3>().0;
    let dtcs = records
        .iter()
        .take(count)
        .filter(|r| r[0] != 0 || r[1] != 0)
        .map(|&[b1, b2, status]| {
            let (code, text) = if bmw {
                (format!("{b1:02X}{b2:02X}"), bmw_fault_text())
            } else {
                let code = decode_dtc(i32::from(b1), i32::from(b2));
                let text = lookup_dtc(&code, "").text;
                (code, text)
            };
            // ISO 14230-3: bit 7 the lamp, bits 6 and 5 the state (01 stored
            // but not there now, 10 not confirmed yet, 11 there and stored).
            // Other bits than in UDS, so the status byte is not passed on.
            let state = (status >> 5) & 0x03;
            UdsDtc {
                text,
                code,
                test_failed: state == 3,
                pending: state == 2,
                confirmed: state & 1 != 0,
                warning_lamp: status & 0x80 != 0,
                ..UdsDtc::default()
            }
        })
        .collect();
    (dtcs, records.len() >= count)
}

/// BMW stores its own codes in the three bytes, shown as six hex digits the
/// way ISTA does ("480A10"), without an SAE meaning or failure type.
pub(crate) fn decode_bmw_dtc(b1: u8, b2: u8, b3: u8, status: u8) -> UdsDtc {
    let mut dtc = UdsDtc {
        code: format!("{b1:02X}{b2:02X}{b3:02X}"),
        ..UdsDtc::default()
    };
    status_bits(&mut dtc, status);
    dtc.text = lookup_dtc(&dtc.code, "BMW").text;
    dtc
}

/// Plain text for a negative response code, "Steuergerät lehnt ab: ...".
pub fn uds_refusal_text(nrc: u8) -> String {
    nrc_text(nrc)
}

/// Why a request of the extended session path got no positive answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdsRefusal {
    /// The negative response code, when the control unit sent one.
    pub nrc: Option<u8>,
    pub message: String,
}

/// The only requests the live values send to a control unit they put into
/// the extended diagnostic session (ISO 14229): enter it (10 03), go back to
/// the default session (10 01), keep it (3E 00, or 3E 80 without an answer)
/// and read data by identifier (22 with one to three identifiers). Nothing
/// that writes, unlocks, resets, controls or starts a routine (27, 2E, 2F,
/// 31, 34 to 37, 11, 14, 28, 85, other sessions) gets past this, so the path
/// stays read only whatever a data file asks for.
pub fn session_request_allowed(bytes: &[u8]) -> bool {
    match bytes {
        [0x10, 0x01] | [0x10, 0x03] | [0x3E, 0x00] | [0x3E, 0x80] => true,
        [0x22, ids @ ..] => !ids.is_empty() && ids.len() <= 6 && ids.len() % 2 == 0,
        _ => false,
    }
}

/// UDS on one control unit at a time. Dropping it restores the default OBD
/// addressing.
pub struct Uds<'a> {
    elm: &'a mut Elm327,
    addressed: bool,
    /// Target and tester byte with extended addressing.
    extended: Option<(u8, u8)>,
    /// Units with the other address width may be asked too.
    both_widths: bool,
    /// The width of the OBD connection while the other one is set.
    home_29bit: Option<bool>,
    /// Asked at the OBD broadcast address or without a receive filter, but
    /// only this unit's answer is meant: its id as the adapter prints it
    /// ("7ED").
    only_from: Option<String>,
    /// Headers were switched on for that and go off again.
    headers_added: bool,
    /// The code of the last refusal, `None` after any other answer.
    refused: Option<u8>,
}

/// The unit that a request to the OBD broadcast address is meant for, by its
/// answer id: where its flow control goes (7E5 for 7ED, as ISO 15765-4 says)
/// and its id as the adapter prints it. `None` for a request to one unit.
fn broadcast_unit(ecu: &EcuDefinition) -> Option<(u32, String)> {
    if ecu.extended29 {
        let unit = ecu.response & 0xFF;
        return (ecu.request & 0x1FFF_FFFF == 0x18DB_33F1
            && ecu.response & 0x1FFF_FF00 == 0x18DA_F100)
            .then(|| (0x18DA_00F1 | (unit << 8), hex_id(0x18DA_F100 | unit, 8)));
    }
    (ecu.request == 0x7DF && (0x7E8..=0x7EF).contains(&ecu.response))
        .then(|| (ecu.response - 8, hex_id(ecu.response, 3)))
}

/// Whether an adapter hears this unit without a receive filter: the answers
/// 7E8 to 7EF of OBD come through on their own. Engine and gearbox of most
/// cars are among them.
fn heard_without_filter(ecu: &EcuDefinition) -> bool {
    !ecu.extended29 && (0x7E0..=0x7E7).contains(&ecu.request) && ecu.response == ecu.request + 8
}

impl<'a> Uds<'a> {
    pub fn new(elm: &'a mut Elm327) -> Self {
        Self {
            elm,
            addressed: false,
            extended: None,
            both_widths: false,
            home_29bit: None,
            only_from: None,
            headers_added: false,
            refused: None,
        }
    }

    /// Like [`Uds::new`], but a unit whose address is wider or narrower than
    /// those of the OBD connection is reached as well: the adapter changes
    /// the CAN protocol for it and back afterwards. Every change costs two
    /// commands, so ask the units of one width one after another.
    pub fn with_both_widths(elm: &'a mut Elm327) -> Self {
        let mut uds = Self::new(elm);
        uds.both_widths = true;
        uds
    }

    /// The adapter underneath.
    pub fn elm(&mut self) -> &mut Elm327 {
        self.elm
    }

    /// Points the adapter at one ECU. `Err` if the adapter refused the setup.
    pub fn select(&mut self, ecu: &EcuDefinition) -> Result<(), String> {
        if !self.elm.connected() {
            return Err(l("Kein Adapter verbunden.", "No adapter connected.").to_string());
        }
        if self.elm.left_can_by_hand() {
            return Err(l(
                "Nicht gesendet: Ein Adapterbefehl von Hand hat das Protokoll verstellt. Der Adapter bleibt nicht mehr sicher auf CAN. Bitte neu verbinden.",
                "Not sent: an adapter command typed by hand changed the protocol. The adapter no longer stays on CAN for certain. Please reconnect.",
            )
            .to_string());
        }
        if !self.elm.is_can() {
            return Err(l(
                "UDS geht über den ELM327 nur auf CAN; dieses Auto spricht ein anderes Protokoll.",
                "UDS through the ELM327 needs CAN; this car speaks another protocol.",
            )
            .to_string());
        }
        if self.both_widths && ecu.extended29 != self.elm.can_29bit() {
            let home = self.home_29bit.unwrap_or(self.elm.can_29bit());
            // Filter and flow control of the last unit go first.
            if self.addressed {
                self.restore_default();
            }
            if ecu.extended29 != home {
                self.elm.set_can_29bit(ecu.extended29)?;
                self.home_29bit = Some(home);
            }
        }
        if ecu.extended29 != self.elm.can_29bit() {
            return Err(if ecu.extended29 {
                l(
                    "Steuergerät mit 29-Bit-Adresse, das Auto ist aber mit 11 Bit verbunden.",
                    "Control unit with a 29-bit address, but the car is connected with 11 bit.",
                )
            } else {
                l(
                    "Steuergerät mit 11-Bit-Adresse, das Auto ist aber mit 29 Bit verbunden.",
                    "Control unit with an 11-bit address, but the car is connected with 29 bit.",
                )
            }
            .to_string());
        }

        // From here on the adapter is changed, so dropping puts it back even
        // if a step fails halfway.
        self.addressed = true;
        self.extended = None;
        self.only_from = None;
        if ecu.extended_address >= 0 {
            if ecu.extended29 {
                self.restore_default();
                return Err(l(
                    "Erweiterte Adressierung gibt es hier nur mit 11-Bit-Adressen.",
                    "Extended addressing is only supported with 11-bit ids.",
                )
                .to_string());
            }
            // Raw frames: the adapter neither adds the PCI byte nor sends flow
            // control, Caruspex does both (see extended_request).
            let ok = at_ok(self.elm, &format!("ATSH{}", hex_id(ecu.request & 0x7FF, 3)))
                && at_ok(
                    self.elm,
                    &format!("ATCRA{}", hex_id(ecu.response & 0x7FF, 3)),
                )
                && at_ok(self.elm, "ATCAF0");
            if !ok {
                self.restore_default();
                return Err(l(
                    "Der Adapter nimmt die Adresse nicht an (ATSH/ATCRA/ATCAF0).",
                    "The adapter does not accept the address (ATSH/ATCRA/ATCAF0).",
                )
                .to_string());
            }
            self.extended = Some(((ecu.extended_address & 0xFF) as u8, ecu.extended_tester));
            return Ok(());
        }
        let mut filtered = true;
        let ok = if ecu.extended29 {
            // ATSH takes the lower three bytes, ATCP the priority byte on top.
            at_ok(
                self.elm,
                &format!("ATCP{}", hex_id((ecu.request >> 24) & 0x1F, 2)),
            ) && at_ok(
                self.elm,
                &format!("ATSH{}", hex_id(ecu.request & 0xFF_FFFF, 6)),
            ) && at_ok(
                self.elm,
                &format!("ATCRA{}", hex_id(ecu.response & 0x1FFF_FFFF, 8)),
            )
        } else {
            at_ok(self.elm, &format!("ATSH{}", hex_id(ecu.request & 0x7FF, 3))) && {
                filtered = at_ok(
                    self.elm,
                    &format!("ATCRA{}", hex_id(ecu.response & 0x7FF, 3)),
                );
                // An OBD-Diag AGV4000B has no receive filter (issue 137).
                filtered || heard_without_filter(ecu)
            }
        };
        if !ok {
            self.restore_default();
            return Err(l(
                "Der Adapter nimmt die Adresse nicht an (ATSH/ATCRA).",
                "The adapter does not accept the address (ATSH/ATCRA).",
            )
            .to_string());
        }
        // After a request to the broadcast address any unit may answer. The
        // receive filter keeps the others out, but some clones say OK to it
        // and filter nothing, so the sender is checked here as well. The same
        // for an adapter without the filter.
        let mut flow = ecu.request;
        let unfiltered = (!filtered).then(|| (ecu.request, hex_id(ecu.response, 3)));
        if let Some((unit, answer_id)) = broadcast_unit(ecu).or(unfiltered) {
            if !self.elm.headers_on() {
                if !self.elm.set_headers(true) {
                    self.restore_default();
                    return Err(l(
                        "Der Adapter zeigt nicht an, welches Steuergerät antwortet (ATH1).",
                        "The adapter does not show which control unit answers (ATH1).",
                    )
                    .to_string());
                }
                self.headers_added = true;
            }
            flow = unit;
            self.only_from = Some(answer_id);
        }
        // Flow control for multi-frame answers goes to the unit that answers.
        // In its automatic mode the adapter guesses the id from the "+8"
        // convention, which not every maker follows, so it is set explicitly.
        // Older clones without these commands still work for ECUs that follow
        // the convention, which is why a refusal is not an error.
        let digits = if ecu.extended29 { 8 } else { 3 };
        if at_ok(self.elm, &format!("ATFCSH{}", hex_id(flow, digits)))
            && at_ok(self.elm, "ATFCSD300000")
        {
            at_ok(self.elm, "ATFCSM1");
        }
        // CAN auto formatting (PCI bytes handled by the adapter) is the
        // default, and the ISO-TP parsing relies on it.
        at_ok(self.elm, "ATCAF1");
        Ok(())
    }

    /// Back to the functional OBD address (7DF/7E8 or 18DB33F1).
    pub fn restore_default(&mut self) {
        self.addressed = false;
        self.only_from = None;
        let home = self.home_29bit.take();
        let headers_added = std::mem::take(&mut self.headers_added);
        if !self.elm.connected() || !self.elm.is_can() {
            return;
        }
        if self.extended.is_some() {
            at_ok(self.elm, "ATCAF1");
        }
        self.extended = None;
        at_ok(self.elm, "ATFCSM0");
        if let Some(wide) = home {
            // An adapter that took the one protocol takes the other as well.
            let _ = self.elm.set_can_29bit(wide);
        }
        if self.elm.can_29bit() {
            at_ok(self.elm, "ATCP18");
            at_ok(self.elm, "ATSHDB33F1");
        } else {
            at_ok(self.elm, "ATSH7DF");
        }
        // ATCRA without an address came with v1.4b; clones with an older
        // command set reset the receive filter with ATAR.
        if !at_ok(self.elm, "ATCRA") {
            at_ok(self.elm, "ATAR");
        }
        if headers_added {
            self.elm.set_headers(false);
        }
    }

    fn exchange(&mut self, bytes: &[u8], timeout_ms: u64) -> Exchange {
        let ex = exchange(
            self.elm,
            bytes,
            timeout_ms,
            self.extended,
            self.only_from.as_deref(),
        );
        self.refused = ex.nrc;
        ex
    }

    /// The faults of a Saab 9-3 unit after it refused 19 02, over the older
    /// service A9 81. `None` for every other unit and every other answer.
    fn older_fault_list(&mut self, unit: &EcuDefinition) -> Option<Result<Vec<UdsDtc>, String>> {
        if !unit.gm_fault_list || self.refused != Some(0x11) {
            return None;
        }
        let list = crate::gmlan::read_fault_list(self.elm, unit);
        at_ok(self.elm, SCAN_WAIT);
        Some(list)
    }

    /// Raw request/response for one service, handles 7F xx 78 (still busy).
    /// Returns the positive response without the service id byte.
    /// [`DEFAULT_UDS_TIMEOUT_MS`] is the usual `timeout_ms`.
    pub fn request(&mut self, bytes: &[u8], timeout_ms: u64) -> Result<Vec<u8>, String> {
        let ex = self.exchange(bytes, timeout_ms);
        if !ex.positive {
            return Err(ex.error);
        }
        Ok(ex.data)
    }

    /// A request of the extended session path: only what
    /// [`session_request_allowed`] lets through goes to the adapter, anything
    /// else is refused without sending. A refusal of the control unit keeps
    /// its negative response code.
    pub fn session_request(
        &mut self,
        bytes: &[u8],
        timeout_ms: u64,
    ) -> Result<Vec<u8>, UdsRefusal> {
        if !session_request_allowed(bytes) {
            return Err(UdsRefusal {
                nrc: None,
                message: l(
                    "Dieser Dienst ist beim Lesen in der erweiterten Sitzung gesperrt.",
                    "This service is blocked while reading in the extended session.",
                )
                .to_string(),
            });
        }
        let ex = self.exchange(bytes, timeout_ms);
        if ex.positive {
            Ok(ex.data)
        } else {
            Err(UdsRefusal {
                nrc: ex.nrc,
                message: ex.error,
            })
        }
    }

    /// 3E 00. True if the selected ECU answered.
    pub fn tester_present(&mut self) -> bool {
        // Any answer counts, a refusal too: then the ECU is there but does not
        // like the service in its current session.
        self.exchange(&[0x3E, 0x00], SHORT_REQUEST_MS).answered
    }

    /// 19 02 with the given status mask (0xFF: everything the ECU reports).
    /// `Err` also when a part of the list got lost twice.
    pub fn read_dtcs(&mut self, status_mask: u8) -> Result<Vec<UdsDtc>, String> {
        let ex = self.exchange(&[0x19, 0x02, status_mask], DEFAULT_UDS_TIMEOUT_MS);
        if !ex.positive {
            return Err(ex.error);
        }
        let response = ex.data;
        // 59 02 <availability mask> then four bytes per fault.
        if response.len() < 2 || response[0] != 0x02 {
            return Err(l(
                "Unerwartete Antwort auf 19 02.",
                "Unexpected answer to 19 02.",
            )
            .to_string());
        }
        let mut out = Vec::new();
        let mut i = 2;
        while i + 3 < response.len() {
            let r = &response[i..i + 4];
            i += 4;
            if r[0] == 0 && r[1] == 0 && r[2] == 0 {
                continue;
            }
            if self.bmw() {
                out.push(decode_bmw_dtc(r[0], r[1], r[2], r[3]));
            } else {
                out.push(decode_uds_dtc(r[0], r[1], r[2], r[3]));
            }
        }
        if ex.cut {
            return Err(cut_list_error(out.iter().map(|d| d.code.as_str())));
        }
        Ok(out)
    }

    /// One identifier, empty if the ECU does not have it.
    fn did(&mut self, id: u16) -> String {
        let [high, low] = id.to_be_bytes();
        let Ok(response) = self.request(&[0x22, high, low], SHORT_REQUEST_MS) else {
            return String::new();
        };
        if response.len() < 2 || response[0] != high || response[1] != low {
            return String::new();
        }
        clean_ascii(&response[2..])
    }

    /// 22 F187, F189, F191, F197, F18C, F190, each optional.
    pub fn read_info(&mut self) -> UdsEcuInfo {
        let mut info = UdsEcuInfo {
            part_number: self.did(0xF187),
            software_version: self.did(0xF189),
            ..UdsEcuInfo::default()
        };
        if info.software_version.is_empty() {
            info.software_version = self.did(0xF195);
        }
        info.hardware_version = self.did(0xF191);
        if info.hardware_version.is_empty() {
            info.hardware_version = self.did(0xF193);
        }
        info.system_name = self.did(0xF197);
        info.serial = self.did(0xF18C);
        info.vin = self.did(0xF190);
        info
    }

    /// The identification of a control unit with GM's older protocol (Saab
    /// 9-3): it refuses service 22 with 7F 22 11 and names itself on service
    /// 1A, which only reads. `None` when the unit knows 22, or not 1A either.
    fn read_info_gm(&mut self) -> Option<UdsEcuInfo> {
        let ex = self.exchange(&[0x22, 0xF1, 0x87], SHORT_REQUEST_MS);
        if ex.nrc != Some(0x11) {
            return None;
        }
        let info = UdsEcuInfo {
            vin: clean_ascii(&self.gm_did(0x90)),
            system_name: clean_ascii(&self.gm_did(0x97)),
            part_number: gm_part_number(&self.gm_did(0xCB)),
            hardware_version: gm_part_number(&self.gm_did(0xC1)),
            software_version: gm_part_number(&self.gm_did(0xC2)),
            ..UdsEcuInfo::default()
        };
        (info != UdsEcuInfo::default()).then_some(info)
    }

    /// One identifier of service 1A, empty if the ECU does not have it.
    fn gm_did(&mut self, id: u8) -> Vec<u8> {
        match self.request(&[0x1A, id], SHORT_REQUEST_MS) {
            Ok(response) if response.first() == Some(&id) => response[1..].to_vec(),
            _ => Vec::new(),
        }
    }

    /// Addressed the way only BMW does it.
    fn bmw(&self) -> bool {
        self.extended
            .is_some_and(|(_, tester)| tester == BMW_TESTER)
    }

    /// The faults of a unit that speaks KWP2000 (ISO 14230-3) over ISO-TP,
    /// the services of the K-line on CAN: Mercedes, Chrysler, Mitsubishi and
    /// others until about 2010. Such a unit refuses 19 with "service not
    /// supported"; `None` for every other answer. 18 02 FF 00 asks for all
    /// stored faults, 18 00 FF 00 is the same list of units that do not know
    /// the first form (KWP2000 requirements of DaimlerChrysler, release 2.2).
    /// BMW writes the group of all faults FF FF (see `bmw_kline`).
    fn kwp_fault_list(&mut self) -> Option<Result<Vec<UdsDtc>, String>> {
        if self.refused != Some(0x11) {
            return None;
        }
        let bmw = self.bmw();
        let forms: &[[u8; 3]] = if bmw {
            &[[0x02, 0xFF, 0xFF], [0x02, 0xFF, 0x00]]
        } else {
            &[[0x02, 0xFF, 0x00], [0x00, 0xFF, 0x00]]
        };
        let mut last = String::new();
        for &[status, high, low] in forms {
            let ex = self.exchange(&[0x18, status, high, low], DEFAULT_UDS_TIMEOUT_MS);
            if ex.positive {
                let (dtcs, whole) = decode_kwp_dtcs(&ex.data, bmw);
                return Some(if whole && !ex.cut {
                    Ok(dtcs)
                } else {
                    Err(cut_list_error(dtcs.iter().map(|d| d.code.as_str())))
                });
            }
            let refused = ex.nrc;
            last = ex.error;
            match refused {
                // Neither protocol: what 19 said is the better reason.
                Some(0x11) => return None,
                Some(_) => {}
                None => break,
            }
        }
        Some(Err(last))
    }

    /// The identification of a KWP2000 unit on CAN, over 1A: the VIN (90)
    /// and the record 87, which ends with the part number. Asked only after
    /// the unit refused service 22 altogether.
    fn read_info_kwp(&mut self) -> UdsEcuInfo {
        // BMW's units name themselves on 1A 80, each with its own layout:
        // the readable part of it, as on the K-line.
        if self.bmw() {
            let record = self.gm_did(0x80);
            return UdsEcuInfo {
                system_name: if record.is_empty() {
                    String::new()
                } else {
                    identification_text(&record)
                },
                ..UdsEcuInfo::default()
            };
        }
        let mut info = UdsEcuInfo {
            vin: clean_ascii(&self.gm_did(0x90)),
            ..UdsEcuInfo::default()
        };
        // Origin, supplier, two bytes diagnostic version, one reserved,
        // two bytes hardware, three bytes software, ten characters.
        let record = self.gm_did(0x87);
        if record.len() == 20 && record[10..].iter().all(|b| (0x20..=0x7E).contains(b)) {
            let hex = |bytes: &[u8]| {
                let all: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                all.join(".")
            };
            info.hardware_version = hex(&record[5..7]);
            info.software_version = hex(&record[7..10]);
            info.part_number = clean_ascii(&record[10..]);
        }
        info
    }

    /// 14 FF FF FF: clears all groups of the selected ECU. A unit that
    /// speaks KWP2000 wants two bytes, 14 FF 00 (BMW: 14 FF FF); it is told apart by
    /// refusing service 19.
    pub fn clear_dtcs(&mut self) -> Result<(), String> {
        let ex = self.exchange(&[0x14, 0xFF, 0xFF, 0xFF], CLEAR_REQUEST_MS);
        if ex.positive {
            return Ok(());
        }
        if matches!(ex.nrc, Some(0x10 | 0x12 | 0x13 | 0x31))
            && self.exchange(&[0x19, 0x02, 0xFF], SHORT_REQUEST_MS).nrc == Some(0x11)
        {
            let group = if self.bmw() { 0xFF } else { 0x00 };
            return self
                .request(&[0x14, 0xFF, group], CLEAR_REQUEST_MS)
                .map(|_| ());
        }
        Err(ex.error)
    }

    /// One request somebody typed in the expert mode, sent exactly once:
    /// what changes something must not go out a second time because an
    /// answer was late. The answer as it came, service byte first. The
    /// caller has asked [`crate::expert::check`] and, for anything that
    /// changes the unit, the user.
    pub fn expert_request(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        crate::expert::check(bytes)?;
        if let Some((target, tester)) = self.extended {
            let r = extended_request(self.elm, target, tester, bytes, DEFAULT_UDS_TIMEOUT_MS);
            return if r.answered && !r.payload.is_empty() {
                Ok(r.payload)
            } else {
                Err(r.error)
            };
        }
        if self.only_from.is_some() {
            return Err(l(
                "Nicht gesendet: Dieses Steuergerät hat keine eigene Adresse, die Anfrage ginge an alle.",
                "Not sent: this control unit has no address of its own, the request would go to all of them.",
            )
            .to_string());
        }
        if bytes.len() > 7 && !self.elm.allow_long_requests() {
            return Err(l(
                "Nicht gesendet: Mehr als 7 Bytes gehen nur über ein J2534- oder CAN-Gerät, DoIP oder einen OBDLink, nicht über einen ELM327.",
                "Not sent: more than 7 bytes only go through a J2534 or CAN interface, DoIP or an OBDLink, not through an ELM327.",
            )
            .to_string());
        }
        // The longest wait an ELM327 knows (about a second): the answer may
        // come late, and it cannot be asked for again.
        at_ok(self.elm, "ATAT0");
        at_ok(self.elm, "ATSTFF");
        let command: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        let raw = self.elm.send(&command, EXPERT_WAIT_MS);
        at_ok(self.elm, "ATST64");
        if self.elm.adaptive_timing_level() > 0 {
            let level = format!("ATAT{}", self.elm.adaptive_timing_level());
            at_ok(self.elm, &level);
        }
        if raw.status == ElmStatus::AdapterError {
            return Err(raw.message);
        }
        let status = decode_messages(&raw.lines, bytes[0], self.elm.header_format());
        if status.status == ElmStatus::BusError {
            return Err(status.message);
        }
        let mut pending = None;
        for msg in split_messages(&raw.lines, self.elm.header_format()) {
            let b = msg.bytes;
            let refusal = b.len() >= 3 && b[0] == 0x7F && b[1] == bytes[0];
            if !refusal && b.first() != Some(&bytes[0].wrapping_add(0x40)) {
                continue;
            }
            if !msg.complete {
                return Err(long_answer_lost());
            }
            if refusal && b[2] == 0x78 {
                pending = Some(b);
                continue;
            }
            return Ok(b);
        }
        pending.ok_or_else(no_data)
    }
}

impl Drop for Uds<'_> {
    fn drop(&mut self) {
        if self.addressed {
            self.restore_default();
        }
    }
}

/// BMW over ENET: the diagnostic addresses that answer one 22 F18C (serial
/// number) to the functional address DF, sorted. The gateway passes it to
/// every unit; on a BMW i4 all 28 units answered it (issue 117), while the
/// address list from the VIN knew only nine of them. Empty when nothing
/// answers, and without asking anything on other ways to the car: an
/// adapter on the OBD socket would need flow control for every answer.
pub fn bmw_survey(elm: &mut Elm327) -> Vec<u8> {
    let mut found = Vec::new();
    if !elm.connected() || !elm.is_can() || !elm.network_car() {
        return found;
    }
    let headers = elm.headers_on();
    let ready = at_ok(elm, "ATSH6F1")
        && (at_ok(elm, "ATCRA") || at_ok(elm, "ATAR"))
        && at_ok(elm, "ATCAF0")
        && (headers || elm.set_headers(true));
    if ready {
        let answer = elm.send("DF0322F18C", DEFAULT_UDS_TIMEOUT_MS);
        for line in &answer.lines {
            let hex: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            // "607" then the tester F1, the PCI and the answer.
            if hex.len() < 9 || !hex.is_ascii() {
                continue;
            }
            let (Ok(id), Ok(tester)) = (
                u32::from_str_radix(&hex[..3], 16),
                u8::from_str_radix(&hex[3..5], 16),
            ) else {
                continue;
            };
            if id & 0xF00 == 0x600 && tester == BMW_TESTER {
                found.push((id & 0xFF) as u8);
            }
        }
    }
    at_ok(elm, "ATCAF1");
    at_ok(elm, "ATSH7DF");
    if !headers {
        elm.set_headers(false);
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// How long the adapter waits for an answer during a scan.
const SCAN_WAIT: &str = "ATST32";

/// Progress callback of [`scan_ecus`]: index, total, name of the ECU.
pub type ScanProgress<'a> = dyn FnMut(usize, usize, &str) + 'a;

/// How many control units are asked at once over a raw CAN interface.
/// Gateways pass a burst of this size on without losing frames.
const PARALLEL_SESSIONS: usize = 16;

/// How long a unit gets for its first answer in the parallel check: what
/// the scan gives a unit on an ELM327 (ATST32).
const PARALLEL_WAIT_MS: u64 = 200;

/// The request of the parallel check for one ECU, or `None` when the ECU
/// cannot be reached at all (the scan then tells why). A raw CAN interface
/// sends and hears both address widths side by side.
fn batch_request(def: &EcuDefinition, data: &[u8]) -> Option<IsoTpRequest> {
    if def.extended_address >= 0 {
        // The answers of a batch begin with BMW's tester address.
        if def.extended29 || def.extended_tester != BMW_TESTER {
            return None;
        }
        return Some(IsoTpRequest {
            request: def.request & 0x7FF,
            response: def.response & 0x7FF,
            extended: false,
            target: Some((def.extended_address & 0xFF) as u8),
            data: data.to_vec(),
        });
    }
    let mask = if def.extended29 { 0x1FFF_FFFF } else { 0x7FF };
    Some(IsoTpRequest {
        request: def.request & mask,
        response: def.response & mask,
        extended: def.extended29,
        target: None,
        data: data.to_vec(),
    })
}

/// Which ECUs of the list answer at all, asked many at a time: "3E 00",
/// and "22 F1 87" for those that stay silent (some ignore 3E outside an
/// extended session), the same questions and the same verdict as the scan
/// one by one. Only over raw CAN interfaces, which can listen to many units
/// at once (several ISO-TP sessions side by side); `None` through an
/// ELM327. A missing unit then costs one wait per sixteen, not two per unit.
pub fn find_present_ecus(
    elm: &mut Elm327,
    ecus: &[EcuDefinition],
    cancelled: Option<&dyn Fn() -> bool>,
) -> Option<Vec<bool>> {
    if !elm.connected() || !elm.is_can() {
        return None;
    }
    let batch = elm.iso_tp_batch()?;
    let mut present = vec![false; ecus.len()];
    let questions: [&[u8]; 2] = [&[0x3E, 0x00], &[0x22, 0xF1, 0x87]];
    for question in questions {
        let sid = question[0];
        let ask: Vec<(usize, IsoTpRequest)> = ecus
            .iter()
            .enumerate()
            .filter(|(i, _)| !present[*i])
            .filter_map(|(i, def)| batch_request(def, question).map(|r| (i, r)))
            .collect();
        for chunk in ask.chunks(PARALLEL_SESSIONS) {
            if cancelled.is_some_and(|c| c()) {
                return Some(present);
            }
            let requests: Vec<IsoTpRequest> = chunk.iter().map(|(_, r)| r.clone()).collect();
            let replies = batch.exchange_all(&requests, PARALLEL_WAIT_MS);
            for ((i, r), messages) in chunk.iter().zip(replies) {
                // As one by one: with extended addressing any answer counts,
                // otherwise the positive one or a refusal of this service.
                present[*i] = messages.iter().any(|m| {
                    !m.is_empty()
                        && (r.target.is_some()
                            || m[0] == sid.wrapping_add(0x40)
                            || (m[0] == 0x7F && m.len() >= 3 && m[1] == sid))
                });
            }
        }
    }
    Some(present)
}

/// Asks every ECU of the list once: is it there, what is it, what does it
/// have stored. `progress(index, total, name)` is called before each ECU;
/// `cancelled()` is checked between ECUs. The adapter ends up on the default
/// OBD addressing again.
pub fn scan_ecus(
    elm: &mut Elm327,
    ecus: &[EcuDefinition],
    progress: Option<&mut ScanProgress<'_>>,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Vec<UdsEcu> {
    scan(elm, ecus, &[], progress, cancelled)
}

/// [`scan_ecus`] after [`bmw_survey`] found the units in `surveyed`: those
/// answered seconds ago and are read without asking whether they are
/// there. A unit of the list the survey did not hear (one without the
/// serial number F18C keeps quiet on a functional request) is asked once,
/// with the identification that every UDS unit answers, a refusal
/// included. An absent unit costs one short wait instead of three (issue
/// 117: five units of the BMW list are not on an i4). With an empty
/// survey it is [`scan_ecus`].
pub fn scan_ecus_after_survey(
    elm: &mut Elm327,
    ecus: &[EcuDefinition],
    surveyed: &[u8],
    progress: Option<&mut ScanProgress<'_>>,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Vec<UdsEcu> {
    scan(elm, ecus, surveyed, progress, cancelled)
}

fn scan(
    elm: &mut Elm327,
    ecus: &[EcuDefinition],
    surveyed: &[u8],
    mut progress: Option<&mut ScanProgress<'_>>,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Vec<UdsEcu> {
    let mut out = Vec::with_capacity(ecus.len());
    let can = elm.connected() && elm.is_can();

    // Over a raw CAN interface the missing units are found first, all at
    // once; then only the present ones are read one by one.
    let presence = if ecus.len() > 1 {
        find_present_ecus(elm, ecus, cancelled)
    } else {
        None
    };

    // A missing ECU costs the adapter's full answer timeout ("NO DATA"),
    // twice per address. 200 ms instead of the 400 ms set at connect is
    // still four times what UDS gives an ECU for its first answer (P2 =
    // 50 ms), and a slow ECU says 7F xx 78 well within it.
    let shortened = can && at_ok(elm, SCAN_WAIT);

    {
        let mut uds = Uds::with_both_widths(elm);
        let total = ecus.len();
        for (i, def) in ecus.iter().enumerate() {
            if cancelled.is_some_and(|c| c()) {
                break;
            }
            if let Some(p) = progress.as_mut() {
                p(i, total, &def.name);
            }

            let mut ecu = UdsEcu {
                definition: def.clone(),
                ..UdsEcu::default()
            };
            if let Err(error) = uds.select(def) {
                ecu.note = error;
                ecu.refused_by_adapter = true;
                out.push(ecu);
                continue;
            }
            let heard =
                u8::try_from(def.extended_address).is_ok_and(|address| surveyed.contains(&address));
            ecu.present = match &presence {
                Some(found) => found[i],
                None if heard => true,
                None if !surveyed.is_empty() => {
                    uds.exchange(&[0x22, 0xF1, 0x87], SHORT_REQUEST_MS).answered
                }
                None => {
                    // Some ECUs ignore 3E outside an extended session but
                    // do answer the identification.
                    uds.tester_present()
                        || uds.exchange(&[0x22, 0xF1, 0x87], SHORT_REQUEST_MS).answered
                }
            };
            if !ecu.present {
                ecu.note = l(
                    "Keine Antwort: nicht verbaut, oder das Gateway lässt die Anfrage nicht durch.",
                    "No answer: not fitted, or the gateway does not pass the request on.",
                )
                .to_string();
                out.push(ecu);
                continue;
            }
            // Only the units of the Saab list are asked with 1A.
            let older = if def.family == "SAAB" {
                uds.read_info_gm()
            } else {
                None
            };
            let by_older_service = older.is_some();
            ecu.info = older.unwrap_or_else(|| uds.read_info());
            // Refused as a service: such a unit speaks KWP2000.
            if def.family != "SAAB" && uds.refused == Some(0x11) {
                ecu.info = uds.read_info_kwp();
            }
            match uds.read_dtcs(0xFF) {
                Ok(dtcs) => {
                    ecu.dtcs = dtcs;
                    ecu.dtcs_read = true;
                }
                Err(error) => match uds.older_fault_list(def) {
                    Some(Ok(dtcs)) => {
                        ecu.dtcs = dtcs;
                        ecu.dtcs_read = true;
                        ecu.note = l(
                            "Die Fehlerliste kam über den älteren GM-Dienst A9. Am Auto noch nicht geprüft.",
                            "The fault list came over GM's older service A9. Not yet checked on a car.",
                        )
                        .to_string();
                    }
                    older => match older.is_none().then(|| uds.kwp_fault_list()).flatten() {
                        Some(Ok(dtcs)) => {
                            ecu.dtcs = dtcs;
                            ecu.dtcs_read = true;
                            ecu.note = l(
                            "Dieses Steuergerät spricht KWP2000 über CAN. Am Auto noch nicht geprüft.",
                            "This control unit speaks KWP2000 over CAN. Not yet checked on a car.",
                        )
                        .to_string();
                        }
                        kwp => {
                            let error = older
                                .and_then(Result::err)
                                .or_else(|| kwp.and_then(Result::err))
                                .unwrap_or(error);
                            ecu.dtcs_read = false;
                            ecu.note = format!(
                                "{}{}",
                                l(
                                    "Fehlerspeicher nicht lesbar. ",
                                    "Fault memory not readable. "
                                ),
                                error
                            );
                        }
                    },
                },
            }
            if by_older_service {
                if !ecu.note.is_empty() {
                    ecu.note.push(' ');
                }
                ecu.note.push_str(l(
                    "Die Kennungen kamen über den älteren GM-Dienst 1A. Was Systemname und Teilenummer bedeuten, sagt nur eine Quelle.",
                    "The identification came over GM's older service 1A. Only one source says what system name and part number mean.",
                ));
            }
            out.push(ecu);
        }
        uds.restore_default();
    }

    if shortened {
        at_ok(elm, "ATST64"); // the value Elm327::connect sets
    }
    out
}
