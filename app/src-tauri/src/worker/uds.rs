// Control units over UDS: the scan of every unit the family knows (also on
// the MS-CAN and SW-CAN of an OBDLink) and clearing a single unit.
use std::sync::atomic::Ordering;

use caruspex_data::dtc::{brand_family, brand_for_codes};
use caruspex_data::ecu_addresses;
use caruspex_data::ecu_addresses::{
    EcuDefinition, bmw_address_sweep, ecu_from_ids, ecu_names, ecu_scan_list, ford_ms_can_ecus,
    generic_ecu_sweep, gm_single_wire_ecus, is_partial_list, leave_out_alarm_units,
    name_swept_units,
};
use caruspex_link::StnBus;
use caruspex_protocols::{
    Uds, UdsEcu, bmw_survey, dcan_units, find_present_ecus, scan_ecus, scan_ecus_after_survey,
};
use caruspex_vehicles::catalog::{code_brand, match_vin, vin_never_over_can};
use caruspex_vehicles::vin::decode_vin;
use serde_json::json;

use super::Worker;
use crate::rows::*;
use crate::texts::{args, w};

/// What a control unit is told apart by.
fn unit_ids(def: &EcuDefinition) -> (u32, u32, bool) {
    (def.request, def.response, def.extended29)
}

fn uds_row(ecu: &UdsEcu, bus: StnBus) -> UdsEcuRow {
    UdsEcuRow {
        request: ecu.definition.request,
        response: ecu.definition.response,
        extended29: ecu.definition.extended29,
        kind: ecu.definition.kind as i32,
        name: ecu.definition.name.clone(),
        present: ecu.present,
        dtcs_read: ecu.dtcs_read,
        part_number: ecu.info.part_number.clone(),
        software_version: ecu.info.software_version.clone(),
        hardware_version: ecu.info.hardware_version.clone(),
        system_name: ecu.info.system_name.clone(),
        serial: ecu.info.serial.clone(),
        dtcs: ecu
            .dtcs
            .iter()
            .map(|d| UdsDtcRow {
                code: d.code.clone(),
                failure_text: d.failure_text.clone(),
                text: d.text.clone(),
                test_failed: d.test_failed,
                pending: d.pending,
                confirmed: d.confirmed,
                warning_lamp: d.warning_lamp,
            })
            .collect(),
        note: ecu.note.clone(),
        bus: bus.key().to_string(),
    }
}

impl Worker {
    /// Reads the VIN and remembers the brand family of the car, so that a
    /// scan knows which units to leave alone.
    pub(super) fn read_car_vin(&mut self) -> String {
        // A car without OBD (BMW ENET) is not asked: the VIN of the network
        // search stands in.
        let mut vin = if self.elm.without_obd() {
            String::new()
        } else {
            self.with_obd(|o| o.read_vin())
        };
        // A question the user or a lost link cut short was not answered.
        if !self.interrupted() {
            self.vin_asked = true;
        }
        if vin.trim().is_empty() {
            vin = self.network_vin.clone();
        }
        if !vin.trim().is_empty() {
            let info = decode_vin(&vin, 0);
            let brand = brand_for_codes(&info.brand, &info.brand_candidates);
            self.car_family = Some(brand_family(brand));
            self.built_by_another = match_vin(&info)
                .generation
                .is_some_and(|g| code_brand(g).is_empty());
            self.never_over_can |= vin_never_over_can(&vin);
            self.car_vin.clone_from(&vin);
        }
        vin
    }

    /// The family whose code texts fit the car. Empty for a car another
    /// maker builds, while what can set off the alarm still goes by the badge.
    pub(super) fn code_family(&self) -> &str {
        match &self.car_family {
            Some(family) if !self.built_by_another => family,
            _ => "",
        }
    }

    /// Takes the units out of the list that can set off the alarm, of the
    /// family the scan was started for and of the car's own: the sweep over
    /// all addresses and the list of another brand may hold them too.
    fn leave_out(&mut self, list: &mut Vec<EcuDefinition>, family: &str) {
        if self.car_family.is_none() {
            self.read_car_vin();
        }
        self.left_out = leave_out_alarm_units(list, family);
        if let Some(own) = self.car_family.as_deref() {
            self.left_out.extend(leave_out_alarm_units(list, own));
        }
    }

    pub(super) fn scan_uds(&mut self, family: &str) {
        let finished = |me: &Self,
                        present: usize,
                        with_faults: usize,
                        cancelled: bool,
                        note: String| {
            me.emit(
                "uds_scan_finished",
                json!({ "present": present, "withFaults": with_faults, "cancelled": cancelled, "note": note }),
            );
        };
        if !self.obd_ready {
            finished(self, 0, 0, false, w("Erst verbinden.", "Connect first."));
            return;
        }
        if self.elm.left_can_by_hand() {
            // That says something about the adapter, not about the car.
            finished(
                self,
                0,
                0,
                false,
                w(
                    "Nicht gesendet: Ein Adapterbefehl von Hand hat das Protokoll verstellt. Der Adapter bleibt nicht mehr sicher auf CAN. Bitte neu verbinden.",
                    "Not sent: an adapter command typed by hand changed the protocol. The adapter no longer stays on CAN for certain. Please reconnect.",
                ),
            );
            return;
        }
        if !self.elm.is_can() {
            finished(
                self,
                0,
                0,
                false,
                w(
                    "Das Auto spricht kein CAN. UDS gibt es erst bei CAN-Autos, bei älteren VW und Audi gehen die Steuergeräte über das KKL-Kabel.",
                    "This car does not speak CAN. UDS only exists on CAN cars; on older VW and Audi the control units go through the KKL cable.",
                ),
            );
            return;
        }
        // "FORD@MS" and "GM@SW": the body units on the medium speed or the
        // single wire CAN, through an OBDLink that switches buses.
        let bus = match family {
            "FORD@MS" => StnBus::MediumSpeed,
            "GM@SW" => StnBus::SingleWire,
            _ => StnBus::HighSpeed,
        };
        self.stop_live();
        self.voltage_timer.stop();
        self.cancel.store(false, Ordering::SeqCst);
        self.busy(true);
        if bus != StnBus::HighSpeed
            && let Err(error) = self.elm.switch_stn_bus(bus)
        {
            finished(self, 0, 0, false, error);
            self.busy(false);
            return;
        }
        self.uds_bus = bus;
        self.forget_expert_session();
        self.found_units.clear();

        // "BMW*" is the full sweep of the BMW diagnostic addresses.
        let mut list: Vec<EcuDefinition> = if family.is_empty() {
            generic_ecu_sweep()
        } else if family == "BMW*" {
            bmw_address_sweep()
        } else if bus == StnBus::MediumSpeed {
            ford_ms_can_ecus()
        } else if bus == StnBus::SingleWire {
            gm_single_wire_ecus()
        } else if family == "BMW" && self.route.kind == "dcan" {
            dcan_units()
        } else {
            ecu_scan_list(family)
        };
        let generic = family.is_empty() || list.is_empty() || is_partial_list(family);
        if list.is_empty() {
            list = generic_ecu_sweep();
        }
        if bus == StnBus::HighSpeed {
            self.leave_out(&mut list, family);
            if let Some(own) = self.car_family.as_deref() {
                name_swept_units(&mut list, own);
            }
        }
        // Over ENET the units that are there answer one functional request:
        // the ones the BMW list does not know are asked as well.
        let mut surveyed = Vec::new();
        if family == "BMW" && self.elm.network_car() {
            surveyed = bmw_survey(&mut self.elm);
            let named = ecu_names("BMW");
            for &address in &surveyed {
                let known = |d: &EcuDefinition| d.extended_address == i32::from(address);
                if list.iter().any(known) || self.left_out.iter().any(known) {
                    continue;
                }
                // A unit the list only names comes with its name.
                if let Some(unit) = named.iter().find(|d| known(d)) {
                    list.push(unit.clone());
                    continue;
                }
                let mut unit = ecu_from_ids(0x6F1, 0x600 + u32::from(address), false, "");
                unit.name = args(
                    &w(
                        "BMW-Steuergerät %1 (antwortet, Name unbekannt)",
                        "BMW unit %1 (answers, name unknown)",
                    ),
                    &[&format!("{address:02X}")],
                );
                list.push(unit);
            }
        }
        ecu_addresses::mark_saab_fault_lists(&mut list, &self.car_vin);
        let total = list.len();
        let left_out: Vec<LeftOutRow> = self
            .left_out
            .iter()
            .map(|d| LeftOutRow {
                request: d.request,
                response: d.response,
                kind: d.kind as i32,
                name: d.name.clone(),
            })
            .collect();
        self.emit(
            "uds_scan_started",
            json!({ "total": total, "generic": generic, "bus": bus.key(), "leftOut": left_out }),
        );

        // Over a raw CAN interface the missing units are found first, many
        // at once; the scan below then only reads the ones that answered.
        let presence = {
            let cancel = self.cancel.clone();
            let is_cancelled = move || cancel.load(Ordering::SeqCst);
            find_present_ecus(&mut self.elm, &list, Some(&is_cancelled))
        };

        // One unit at a time, so every answer reaches the page right away.
        let mut present = 0;
        let mut with_faults = 0;
        // Units the adapter could not ask, and why.
        let mut not_asked = 0;
        let mut refusal = String::new();
        for (index, def) in list.iter().enumerate() {
            if self.cancelled() {
                break;
            }
            self.emit(
                "uds_scan_progress",
                json!({
                    "name": def.name,
                    "index": index,
                    "total": total,
                    "request": def.request,
                    "kind": def.kind as i32,
                }),
            );
            if presence.as_ref().is_some_and(|found| !found[index]) {
                continue;
            }
            let cancel = self.cancel.clone();
            let is_cancelled = move || cancel.load(Ordering::SeqCst);
            // The units the survey heard are read straight away, the
            // others get one short question.
            let result = scan_ecus_after_survey(
                &mut self.elm,
                std::slice::from_ref(def),
                &surveyed,
                None,
                Some(&is_cancelled),
            );
            let Some(ecu) = result.first().filter(|e| e.present) else {
                if let Some(ecu) = result.first().filter(|e| e.refused_by_adapter) {
                    not_asked += 1;
                    refusal.clone_from(&ecu.note);
                }
                continue;
            };
            present += 1;
            self.found_units.push(unit_ids(&ecu.definition));
            // Old entries alone (a BMW keeps hundreds) are no fault.
            if ecu
                .dtcs
                .iter()
                .any(|d| d.test_failed || d.confirmed || d.pending)
            {
                with_faults += 1;
            }
            self.emit("uds_ecu_result", json!({ "row": uds_row(ecu, bus) }));
        }
        self.back_to_high_speed();
        // Nothing found and the adapter to blame: "no unit answered" would
        // put it on the car (issue 137).
        if present == 0 {
            finished(self, 0, 0, self.cancelled(), refusal);
        } else {
            // The count alone would read as if every unit had been asked.
            self.emit(
                "uds_scan_finished",
                json!({
                    "present": present,
                    "withFaults": with_faults,
                    "cancelled": self.cancelled(),
                    "note": "",
                    "notAsked": not_asked,
                    "reason": refusal,
                }),
            );
        }
        self.busy(false);
    }

    /// The user picked a unit the last scan left out: asks this one alone and
    /// adds it to what the scan found. Only units of that list are asked.
    pub(super) fn ask_left_out_unit(&mut self, request: u32) {
        let Some(at) = self.left_out.iter().position(|d| d.request == request) else {
            return;
        };
        if !self.obd_ready {
            return;
        }
        self.stop_live();
        self.voltage_timer.stop();
        self.busy(true);
        let def = self.left_out.remove(at);
        let never = || false;
        let result = scan_ecus(
            &mut self.elm,
            std::slice::from_ref(&def),
            None,
            Some(&never),
        );
        let found = result.first().filter(|e| e.present);
        if let Some(ecu) = found {
            self.found_units.push(unit_ids(&ecu.definition));
            self.emit(
                "uds_ecu_result",
                json!({ "row": uds_row(ecu, StnBus::HighSpeed) }),
            );
        }
        self.emit(
            "uds_left_out_result",
            json!({ "request": request, "name": def.name, "present": found.is_some() }),
        );
        self.busy(false);
    }

    /// After work on the MS-CAN or SW-CAN of an OBDLink: back to the bus of
    /// the OBD services, so live values and fault codes work again.
    pub(super) fn back_to_high_speed(&mut self) {
        if self.elm.stn_bus() == StnBus::HighSpeed {
            return;
        }
        if let Err(error) = self.elm.switch_stn_bus(StnBus::HighSpeed) {
            self.log(error);
        }
    }

    pub(super) fn clear_uds_ecu(
        &mut self,
        request: u32,
        response: u32,
        extended29: bool,
        name: &str,
    ) {
        if !self.obd_ready {
            return;
        }
        if !self.found_units.contains(&(request, response, extended29)) {
            self.emit(
                "uds_clear_result",
                json!({
                    "name": name,
                    "ok": false,
                    "message": w(
                        "Nicht gesendet: Die letzte Suche hat dieses Steuergerät nicht gefunden. Bitte erst neu suchen.",
                        "Not sent: the last scan did not find this control unit. Please scan again first.",
                    ),
                }),
            );
            return;
        }
        self.stop_live();
        self.busy(true);
        let mut def = ecu_from_ids(request, response, extended29, name);
        ecu_addresses::mark_saab_fault_lists(std::slice::from_mut(&mut def), &self.car_vin);
        // A unit found on the MS-CAN or SW-CAN is cleared there.
        if self.uds_bus != StnBus::HighSpeed
            && let Err(error) = self.elm.switch_stn_bus(self.uds_bus)
        {
            self.emit(
                "uds_clear_result",
                json!({ "name": name, "ok": false, "message": error }),
            );
            self.busy(false);
            return;
        }
        let result = {
            let mut uds = Uds::with_both_widths(&mut self.elm);
            uds.select(&def).and_then(|_| uds.clear_dtcs())
        };
        if result.is_ok() {
            self.watch.unit_cleared();
        }
        let message = match &result {
            Ok(()) => args(
                &w(
                    "Fehlerspeicher von %1 gelöscht.",
                    "Fault memory of %1 cleared.",
                ),
                &[&name],
            ),
            Err(error) => args(
                &w(
                    "Löschen bei %1 hat nicht geklappt: %2",
                    "Clearing %1 did not work: %2",
                ),
                &[&name, error],
            ),
        };
        self.emit(
            "uds_clear_result",
            json!({ "name": name, "ok": result.is_ok(), "message": message }),
        );
        // Read that unit again so the page shows what is left.
        let never = || false;
        let again = scan_ecus(
            &mut self.elm,
            std::slice::from_ref(&def),
            None,
            Some(&never),
        );
        if let Some(ecu) = again.first().filter(|e| e.present) {
            let mut row = uds_row(ecu, self.uds_bus);
            row.name = name.to_string();
            self.emit("uds_ecu_result", json!({ "row": row }));
        }
        self.back_to_high_speed();
        self.busy(false);
    }
}
