//! Requests a professional types for one control unit (expert mode): what a
//! service does, and which ones never go out.
//!
//! Everything here is a list of what is known. What reads goes out at once;
//! what changes the unit needs a yes from the user for every single request.
//! Flashing stays out altogether (the programming session, 34 to 38, writing
//! memory, erasing flash): single requests cannot do it, they only leave a
//! unit without a program. Reading memory by address is left out as in
//! [`caruspex_link::guard`]. Nobody computes a key for 27 here, it is typed.
//!
//! The services are those of ISO 14229-1 and ISO 14230-3.

use caruspex_i18n::l;
use caruspex_link::guard::only_reads;

use crate::uds::never_sent;

/// A request that may go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    /// What it does, in the active language.
    pub name: &'static str,
    /// It changes something in the unit, so the user is asked first.
    pub changes: bool,
}

/// Longest message of classic ISO-TP.
const LONGEST: usize = 0xFFF;

fn not_allowed() -> String {
    l(
        "Nicht gesendet: Flashen, Speicherzugriff und unbekannte Dienste sind auch im Expertenmodus gesperrt.",
        "Not sent: flashing, memory access and unknown services are blocked in the expert mode too.",
    )
    .to_string()
}

/// "2E F1 90 01" as bytes; `None` for anything but whole hex bytes.
pub fn parse(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| (b as char).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let (pairs, rest) = digits.as_chunks::<2>();
    (rest.is_empty() && !pairs.is_empty()).then(|| pairs.iter().map(|p| p[0] << 4 | p[1]).collect())
}

/// What the request is, or why it is not sent.
pub fn check(bytes: &[u8]) -> Result<Service, String> {
    if bytes.is_empty() || bytes.len() > LONGEST {
        return Err(l(
            "Nicht gesendet: Bitte ganze Hex-Bytes eingeben, zum Beispiel 22 F1 90.",
            "Not sent: please type whole hex bytes, for example 22 F1 90.",
        )
        .to_string());
    }
    let flashing = match bytes {
        // The programming sessions of UDS and of KWP2000.
        [0x10, 0x02 | 0x82 | 0x85, ..] => true,
        // Start routine FF00: erase memory.
        [0x31, 0x01, 0xFF, 0x00, ..] => true,
        _ => false,
    };
    if flashing || never_sent(bytes) {
        return Err(not_allowed());
    }
    let name = match bytes[0] {
        0x10 => l("Diagnosesitzung wechseln", "change the diagnostic session"),
        0x11 => l("Steuergerät neu starten", "restart the control unit"),
        0x14 => l("Fehlerspeicher löschen", "clear the fault memory"),
        0x27 => l("Security Access (Freischaltung)", "security access"),
        0x28 => l(
            "Kommunikation des Steuergeräts schalten",
            "switch the communication of the unit",
        ),
        0x2E => l("Daten schreiben (Kennung)", "write data (identifier)"),
        0x2F | 0x30 => l("Stellglied ansteuern", "control an actuator"),
        0x31..=0x33 => l("Routine", "routine"),
        0x3B => l("Daten schreiben (lokal)", "write data (local)"),
        0x3E => l("Verbindung halten", "tester present"),
        0x85 => l("Fehleraufzeichnung schalten", "switch fault recording"),
        _ if only_reads(bytes) => l("Lesen", "read"),
        _ => return Err(not_allowed()),
    };
    Ok(Service {
        name,
        // Asking for a seed (odd sub-function) changes nothing yet, but
        // starts the counter of attempts: it is asked for like the key.
        changes: !only_reads(bytes),
    })
}

/// Whether the request leaves the unit in another session than the default
/// one, which it only keeps while somebody talks to it.
pub fn opens_session(bytes: &[u8]) -> bool {
    matches!(bytes, [0x10, session, ..] if !matches!(session & 0x7F, 0x01) )
}

/// A readable line for an answer: positive, or the refusal in plain words.
pub fn answer_text(answer: &[u8]) -> String {
    match answer {
        [0x7F, _, 0x78, ..] => l(
            "Das Steuergerät arbeitet noch, die endgültige Antwort kam nicht rechtzeitig. Die Anfrage wurde nicht wiederholt, bitte das Ergebnis zurücklesen.",
            "The unit is still working, its final answer did not come in time. The request was not repeated, please read the result back.",
        )
        .to_string(),
        [0x7F, _, nrc, ..] => crate::uds::uds_refusal_text(*nrc),
        _ => l("Positive Antwort", "Positive answer").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_hex_bytes_only() {
        assert_eq!(parse("2e F190 01"), Some(vec![0x2E, 0xF1, 0x90, 0x01]));
        for bad in ["", "  ", "2E F", "22 F1 9G", "ATZ", "22,F190"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    /// Every first byte, written out: a change of the list has to be made
    /// here as well.
    #[test]
    fn what_reads_what_asks_and_what_stays_out() {
        let changing = [
            0x11, 0x14, 0x27, 0x28, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x3B, 0x85,
        ];
        for service in 0..=0xFFu8 {
            // 10 01 only reads, that is checked below.
            if service == 0x10 {
                continue;
            }
            let got = check(&[service, 0x05, 0x10, 0x20]);
            if changing.contains(&service) {
                assert!(got.unwrap().changes, "{service:02X}");
            } else if only_reads(&[service, 0x05]) {
                assert!(!got.unwrap().changes, "{service:02X}");
            } else {
                assert!(got.is_err(), "{service:02X}");
            }
        }
    }

    #[test]
    fn flashing_stays_out() {
        for blocked in [
            &[0x10, 0x02][..],
            &[0x10, 0x82],
            &[0x10, 0x85],
            &[0x31, 0x01, 0xFF, 0x00, 0x01],
            &[0x34, 0x00, 0x44],
            &[0x23, 0x14],
            &[0x3D, 0x14],
            &[0x22, 0xEE, 0x13],
            &[],
        ] {
            assert!(check(blocked).is_err(), "{blocked:02X?}");
        }
        assert!(!check(&[0x10, 0x03]).unwrap().changes);
        assert!(check(&[0x10, 0x4F]).unwrap().changes);
        assert!(opens_session(&[0x10, 0x03]) && opens_session(&[0x10, 0x92]));
        assert!(!opens_session(&[0x10, 0x01]) && !opens_session(&[0x10, 0x81]));
        assert!(!opens_session(&[0x22, 0xF1, 0x90]));
    }
}
