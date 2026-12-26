//! Diagnosis protocols over the ELM327 and the K-line: OBD-II (EOBD), UDS
//! (ISO 14229), KWP2000 (ISO 14230) and VAG's KWP1281.
//!
//! [`obd2::Obd2`] and [`uds::Uds`] borrow a connected
//! [`caruspex_link::Elm327`]; the K-line protocols own a
//! [`caruspex_link::ByteStream`] (a KKL cable or a simulated control unit)
//! and hand it back with `into_stream`. KWP2000 over VAG TP 2.0 on CAN
//! ([`vag_tp20::VagTp20`]) owns a [`caruspex_link::MessageLink`] instead.
//! BMW's E series on the K-line (DS2, KWP2000 in BMW style, BMW-FAST) is
//! [`bmw_kline::BmwKLine`].
#![forbid(unsafe_code)]

pub mod bmw_kline;
pub mod ecu_address;
pub mod expert;
mod gmlan;
pub mod j1939;
pub mod kwp1281;
pub mod kwp2000;
pub mod lifetime;
pub mod obd2;
pub mod uds;
pub mod vag_kline;
pub mod vag_tp20;

pub use bmw_kline::{BmwFault, BmwKLine, BmwProtocol, BmwUnit, dcan_units};
pub use ecu_address::{EcuRole, ecu_display_name};
pub use j1939::{J1939Session, J1939Unit, UnitFaults};
pub use kwp1281::{
    Ecu, KLineLog, Kwp1281, Kwp1281Fault, MeasuringValue, decode_header_body, decode_measurement,
};
pub use kwp2000::{
    KLineProtocol, Kwp2000, WakeFailure, header_addresses, key_word, negative_response_text,
    no_basic_setting, protocol_from_key_bytes, protocol_label, wake_up_kline,
    wake_up_kline_detailed,
};
pub use lifetime::LifetimeValues;
pub use obd2::{
    CycleMonitor, EcuInfo, Fault, FreezeFrame, InUseCounter, InUsePerformance, LiveValue,
    MisfireCount, MonitorResult, Obd2, OxygenSensorTest, ReadinessItem, VehicleIdentity,
    VehicleStatus, batchable_pid, misfire_counts, mode01_answer_values, split_multi_pid_answer,
};
pub use uds::{
    ExtendedReply, Uds, UdsDtc, UdsEcu, UdsEcuInfo, UdsRefusal, bmw_survey, decode_uds_dtc,
    extended_request, find_present_ecus, never_sent, scan_ecus, scan_ecus_after_survey,
    session_request_allowed, uds_refusal_text,
};
pub use vag_kline::{
    KLINE_BAUDS, SCAN_SECOND_ROUND, SCAN_SECOND_ROUND_BAUD, VagDiagnosis, VagKLine,
};
pub use vag_tp20::VagTp20;
