// The expert mode: requests a professional types for one unit of the last
// scan (27, 2E, 31 and others, caruspex_protocols::expert). Whatever changes
// the unit only goes out with a yes to that very request. A diagnostic
// session stays open between two requests, so that a key, a write and the
// check after it belong together.
use std::time::Instant;

use caruspex_data::ecu_addresses::ecu_from_ids;
use caruspex_link::StnBus;
use caruspex_protocols::{Uds, expert};
use serde_json::json;

use super::Worker;
use crate::texts::w;

/// Units fall back to the default session after five seconds of silence
/// (S3 of ISO 14229-2).
const KEEP_ALIVE_MS: u64 = 2000;
/// A session nobody uses is not kept open for longer.
const LEFT_ALONE_SECONDS: u64 = 600;

/// Request id, answer id, 29 bit.
pub(super) type UnitIds = (u32, u32, bool);

/// The session the expert mode keeps open.
pub(super) struct ExpertSession {
    unit: UnitIds,
    /// KWP2000 answers 3E 01, UDS 3E 00: whichever this unit took.
    keep_alive: u8,
    last_request: Instant,
}

fn hex(bytes: &[u8]) -> String {
    let all: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    all.join(" ")
}

impl Worker {
    pub(super) fn expert_send(&mut self, unit: UnitIds, text: &str, confirmed: bool) {
        let reply = |me: &Self, answer: &str, ok: bool, message: String| {
            me.emit(
                "expert_reply",
                json!({ "request": unit.0, "response": unit.1, "answer": answer, "ok": ok, "message": message }),
            );
        };
        let bytes = expert::parse(text).unwrap_or_default();
        let service = match expert::check(&bytes) {
            Ok(service) => service,
            Err(error) => return reply(self, "", false, error),
        };
        if service.changes && !confirmed {
            return reply(
                self,
                "",
                false,
                w(
                    "Nicht gesendet: Diese Anfrage braucht erst eine Bestätigung.",
                    "Not sent: this request needs a confirmation first.",
                ),
            );
        }
        if !self.obd_ready {
            return reply(self, "", false, w("Erst verbinden.", "Connect first."));
        }
        if !self.found_units.contains(&unit) {
            return reply(
                self,
                "",
                false,
                w(
                    "Nicht gesendet: Die letzte Suche hat dieses Steuergerät nicht gefunden. Bitte erst neu suchen.",
                    "Not sent: the last scan did not find this control unit. Please scan again first.",
                ),
            );
        }
        self.stop_live();
        self.voltage_timer.stop();
        // One session at a time: the one of another unit is closed first.
        if self.expert.as_ref().is_some_and(|s| s.unit != unit) {
            self.expert_end();
        }
        self.busy(true);
        let result = self.expert_exchange(unit, &bytes);
        match &result {
            Ok(answer) => {
                let ok = answer.first() != Some(&0x7F);
                if ok && bytes[0] == 0x10 {
                    if expert::opens_session(&bytes) {
                        self.expert = Some(ExpertSession {
                            unit,
                            keep_alive: 0x00,
                            last_request: Instant::now(),
                        });
                        self.expert_timer.set_interval(KEEP_ALIVE_MS);
                        self.emit("expert_session", json!({ "active": true }));
                    } else {
                        self.forget_expert_session();
                    }
                }
                if ok && bytes[0] == 0x11 {
                    self.forget_expert_session(); // restarted: default session
                }
                if ok && matches!(bytes[0], 0x04 | 0x14) {
                    self.watch.unit_cleared();
                }
                // Every request that changes something is in the log.
                self.log(format!("{:X}: {} -> {}", unit.0, hex(&bytes), hex(answer)));
                reply(self, &hex(answer), ok, expert::answer_text(answer));
            }
            Err(error) => {
                self.log(format!("{:X}: {} -> {error}", unit.0, hex(&bytes)));
                reply(self, "", false, error.clone());
            }
        }
        if let Some(session) = self.expert.as_mut() {
            session.last_request = Instant::now();
            self.expert_timer.start();
        }
        self.busy(false);
    }

    fn expert_exchange(
        &mut self,
        (request, response, extended29): UnitIds,
        bytes: &[u8],
    ) -> Result<Vec<u8>, String> {
        let def = ecu_from_ids(request, response, extended29, "");
        if self.uds_bus != StnBus::HighSpeed {
            self.elm.switch_stn_bus(self.uds_bus)?;
        }
        let result = {
            let mut uds = Uds::with_both_widths(&mut self.elm);
            uds.select(&def).and_then(|()| uds.expert_request(bytes))
        };
        self.back_to_high_speed();
        result
    }

    /// Tester present, so the unit stays in its session.
    pub(super) fn expert_tick(&mut self) {
        let Some(session) = self.expert.as_ref() else {
            self.expert_timer.stop();
            return;
        };
        if session.last_request.elapsed().as_secs() >= LEFT_ALONE_SECONDS {
            self.expert_end();
            return;
        }
        let (unit, form) = (session.unit, session.keep_alive);
        let answer = self.expert_exchange(unit, &[0x3E, form]);
        let refused = matches!(answer.as_deref(), Ok([0x7F, ..]));
        if refused && form == 0x00 {
            if let Some(session) = self.expert.as_mut() {
                session.keep_alive = 0x01;
            }
            return;
        }
        if refused || answer.is_err() {
            self.log(w(
                "Das Steuergerät hält die Diagnosesitzung nicht mehr.",
                "The control unit no longer keeps the diagnostic session.",
            ));
            self.forget_expert_session();
        }
    }

    /// Back to the default session: 10 01, or 10 81 on KWP2000.
    pub(super) fn expert_end(&mut self) {
        let Some(session) = self.expert.as_ref() else {
            return;
        };
        let (unit, kwp) = (session.unit, session.keep_alive == 0x01);
        let _ = self.expert_exchange(unit, &[0x10, if kwp { 0x81 } else { 0x01 }]);
        self.forget_expert_session();
    }

    pub(super) fn forget_expert_session(&mut self) {
        self.expert_timer.stop();
        if self.expert.take().is_some() {
            self.emit("expert_session", json!({ "active": false }));
        }
    }
}
