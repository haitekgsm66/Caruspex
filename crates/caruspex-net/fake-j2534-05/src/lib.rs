//! A J2534-1 05.00 driver DLL for the tests: no hardware.
//!
//! It takes only what 05.00 asks for: the device name it gave out itself,
//! CAN on pins 6 and 14, the K-line on pin 7, messages that point to their
//! data, structures packed to one byte. On CAN an engine unit answers 0100
//! and the VIN (after flow control); every queued message is confirmed by an
//! indication first, as real devices do.
#![cfg(windows)]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;

const NAME: &CStr = c"J2534-1:Fake 05.00";
const CAN_CHANNEL: u32 = 2;
const KLINE_CHANNEL: u32 = 4;
const ERR_FAILED: i32 = 0x07;
const ERR_BUFFER_EMPTY: i32 = 0x10;
const ERR_RESOURCE_CONFLICT: i32 = 0x14;
const ERR_OPEN_FAILED: i32 = 0x22;

#[repr(C, packed)]
pub struct Msg {
    protocol_id: u32,
    handle: u32,
    rx_status: u32,
    tx_flags: u32,
    timestamp: u32,
    length: u32,
    extra: u32,
    data: *mut u8,
    room: u32,
}

#[repr(C, packed)]
pub struct Device {
    name: [c_char; 80],
    state: [u32; 6],
}

#[repr(C)]
pub struct Resources {
    connector: u32,
    count: u32,
    pins: *const u32,
}

#[repr(C, packed)]
pub struct Bytes {
    count: u32,
    bytes: *mut u8,
}

struct State {
    /// RxStatus and data.
    inbox: VecDeque<(u32, Vec<u8>)>,
    held: Vec<Vec<u8>>,
    filtered: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    inbox: VecDeque::new(),
    held: Vec::new(),
    filtered: false,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn frame(id: u32, data: &[u8]) -> (u32, Vec<u8>) {
    let mut bytes = id.to_be_bytes().to_vec();
    bytes.extend_from_slice(data);
    bytes.resize(12, 0xAA);
    (0, bytes)
}

unsafe fn pins(r: &Resources) -> &[u32] {
    if r.connector != 1 || r.pins.is_null() {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(r.pins, r.count as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruScanForDevices(count: *mut u32) -> i32 {
    unsafe { *count = 1 };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruGetNextDevice(device: *mut Device) -> i32 {
    let device = unsafe { &mut *device };
    for (to, from) in device.name.iter_mut().zip(NAME.to_bytes_with_nul()) {
        *to = *from as c_char;
    }
    device.state = [1; 6];
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruOpen(name: *const c_char, device: *mut u32) -> i32 {
    if name.is_null() || unsafe { CStr::from_ptr(name) } != NAME {
        return ERR_OPEN_FAILED;
    }
    unsafe { *device = 1 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruClose(_device: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruConnect(
    _device: u32,
    protocol: u32,
    _flags: u32,
    baud: u32,
    resources: Resources,
    channel: *mut u32,
) -> i32 {
    let id = match (protocol, unsafe { pins(&resources) }) {
        (5, [6, 14]) if baud == 500000 => CAN_CHANNEL,
        (3 | 4, [7]) => KLINE_CHANNEL,
        (5, [6, 14]) => return ERR_FAILED,
        _ => return ERR_RESOURCE_CONFLICT,
    };
    unsafe { *channel = id };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruDisconnect(_channel: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruReadMsgs(
    _channel: u32,
    msg: *mut Msg,
    count: *mut u32,
    _timeout: u32,
) -> i32 {
    let mut s = state();
    let next = if s.filtered { s.inbox.pop_front() } else { None };
    let msg = unsafe { &mut *msg };
    let Some((status, data)) = next.filter(|(_, d)| d.len() <= msg.room as usize) else {
        unsafe { *count = 0 };
        return ERR_BUFFER_EMPTY;
    };
    msg.protocol_id = 5;
    msg.rx_status = status;
    msg.length = data.len() as u32;
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), msg.data, data.len());
        *count = 1;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruQueueMsgs(
    channel: u32,
    msg: *mut Msg,
    count: *mut u32,
) -> i32 {
    if channel != CAN_CHANNEL || unsafe { *count } != 1 {
        return ERR_FAILED;
    }
    let msg = unsafe { &*msg };
    let bytes = unsafe { std::slice::from_raw_parts(msg.data, msg.length as usize) };
    let mut s = state();
    s.inbox.push_back((0x08, Vec::new())); // TX_INDICATION_SUCCESS
    let (id, d) = bytes.split_at(4);
    match (id, d) {
        ([0, 0, 0x07, 0xE0], [0x30..=0x3F, ..]) => {
            for data in std::mem::take(&mut s.held) {
                s.inbox.push_back(frame(0x7E8, &data));
            }
        }
        ([0, 0, 0x07, 0xDF | 0xE0], [2, 1, 0, ..]) => {
            s.inbox
                .push_back(frame(0x7E8, &[0x06, 0x41, 0x00, 0xBE, 0x3F, 0xA8, 0x13]));
        }
        ([0, 0, 0x07, 0xDF | 0xE0], [2, 9, 2, ..]) => {
            s.inbox
                .push_back(frame(0x7E8, b"\x10\x14\x49\x02\x01WAU"));
            s.held = vec![b"\x21ZZZ8V5L".to_vec(), b"\x22A012345".to_vec()];
        }
        _ => {}
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruStartMsgFilter(
    _channel: u32,
    kind: u32,
    mask: *mut Msg,
    pattern: *mut Msg,
    id: *mut u32,
) -> i32 {
    if unsafe { (*mask).length != (*pattern).length || (*mask).data.is_null() } {
        return ERR_FAILED;
    }
    state().filtered = kind == 1;
    unsafe { *id = 3 };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruIoctl(
    channel: u32,
    ioctl: u32,
    input: *mut c_void,
    out: *mut c_void,
) -> i32 {
    match ioctl {
        // READ_PIN_VOLTAGE, on pin 16.
        0x03 if !input.is_null() && unsafe { pins(&*input.cast::<Resources>()) } == [16] => {
            unsafe { *out.cast::<u32>() = 12480 };
            0
        }
        // FIVE_BAUD_INIT: address in, key bytes out.
        0x04 if channel == KLINE_CHANNEL => {
            let input = unsafe { &*input.cast::<Bytes>() };
            let output = unsafe { &mut *out.cast::<Bytes>() };
            if input.count != 1 || output.count < 2 || unsafe { *input.bytes } != 0x01 {
                return ERR_FAILED;
            }
            unsafe {
                *output.bytes = 0xEF;
                *output.bytes.add(1) = 0x8F;
            }
            output.count = 2;
            0
        }
        _ => ERR_FAILED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PassThruGetLastError(text: *mut c_char) -> i32 {
    let message = c"fake 05.00 driver".to_bytes_with_nul();
    unsafe { std::ptr::copy_nonoverlapping(message.as_ptr().cast(), text, message.len()) };
    0
}
