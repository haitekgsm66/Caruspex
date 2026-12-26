//! A PassThru driver DLL of SAE J2534-1 05.00 loaded into this program.
//!
//! 05.00 is no superset of 04.04: a message points to its data instead of
//! holding it, PassThruConnect is told the pins, PassThruWriteMsgs became
//! PassThruQueueMsgs, a device is opened by the name the driver gives, and
//! the structures are packed to one byte. Calling such a driver the old way
//! crashes it, so it has its own calls here behind the same [`PassThru`].
//! Written after two independent open implementations of 05.00 (December
//! 2026); not yet tried on a device.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_void};
use std::time::{Duration, Instant};

use libloading::Library;

use crate::api::constants::{
    ERR_DEVICE_NOT_CONNECTED, ERR_NOT_SUPPORTED, J1962_PINS, MESSAGE_ROOM, NO_ERROR, PROTOCOL_CAN,
    PROTOCOL_CAN_PS, PROTOCOL_FD_CAN, PROTOCOL_J1850PWM, PROTOCOL_J1850VPW, PROTOCOL_SW_CAN_PS,
};
use crate::api::{Ioctl, IoctlOut, Message, PassThru};
use crate::dll::{LastErrorFn, LoadError, open_library, read_last_error, symbol};

/// RxStatus: a sent message went out, or could not be sent. Both are
/// indications without data of the car.
const TX_INDICATION_SUCCESS: u32 = 0x08;
const TX_FAILED: u32 = 0x200;
/// RESOURCE_STRUCT: the pins of the OBD socket.
const J1962_CONNECTOR: u32 = 1;
/// The name that asks for any device of the driver.
const ANY_DEVICE: &CStr = c"J2534-1:";

#[repr(C, packed)]
struct Msg {
    protocol_id: u32,
    msg_handle: u32,
    rx_status: u32,
    tx_flags: u32,
    timestamp: u32,
    data_length: u32,
    extra_data_index: u32,
    data_buffer: *mut u8,
    data_buffer_size: u32,
}

/// One message with the buffer it points to.
struct Buffered {
    msg: Msg,
    data: Vec<u8>,
}

impl Buffered {
    fn from(m: &Message) -> Buffered {
        let mut data = vec![0u8; MESSAGE_ROOM];
        let size = m.data.len().min(MESSAGE_ROOM);
        data[..size].copy_from_slice(&m.data[..size]);
        // The heap buffer stays where it is when Buffered moves.
        let msg = Msg {
            protocol_id: m.protocol_id,
            msg_handle: 0,
            rx_status: m.rx_status,
            tx_flags: m.tx_flags,
            timestamp: m.timestamp,
            data_length: size as u32,
            extra_data_index: m.extra_data_index,
            data_buffer: data.as_mut_ptr(),
            data_buffer_size: MESSAGE_ROOM as u32,
        };
        Buffered { msg, data }
    }

    fn empty() -> Buffered {
        Self::from(&Message::default())
    }

    fn to_message(&self) -> Message {
        let size = (self.msg.data_length as usize).min(self.data.len());
        Message {
            protocol_id: self.msg.protocol_id,
            rx_status: self.msg.rx_status,
            tx_flags: self.msg.tx_flags,
            timestamp: self.msg.timestamp,
            extra_data_index: self.msg.extra_data_index,
            data: self.data[..size].to_vec(),
        }
    }
}

#[repr(C, packed)]
struct Device {
    name: [c_char; 80],
    /// Availability, firmware state, medium, speed, quality, strength.
    state: [u32; 6],
}

/// Passed by value; packing changes nothing in its layout.
#[repr(C)]
struct Resources {
    connector: u32,
    count: u32,
    pins: *mut u32,
}

#[repr(C, packed)]
struct Bytes {
    count: u32,
    bytes: *mut u8,
}

#[repr(C, packed)]
struct Config {
    parameter: u32,
    value: u32,
}

#[repr(C, packed)]
struct ConfigList {
    count: u32,
    configs: *mut Config,
}

type ScanFn = unsafe extern "system" fn(*mut u32) -> i32;
type NextFn = unsafe extern "system" fn(*mut Device) -> i32;
type OpenFn = unsafe extern "system" fn(*const c_char, *mut u32) -> i32;
type IdFn = unsafe extern "system" fn(u32) -> i32;
type ConnectFn = unsafe extern "system" fn(u32, u32, u32, u32, Resources, *mut u32) -> i32;
type ReadFn = unsafe extern "system" fn(u32, *mut Msg, *mut u32, u32) -> i32;
type QueueFn = unsafe extern "system" fn(u32, *mut Msg, *mut u32) -> i32;
type FilterFn = unsafe extern "system" fn(u32, u32, *mut Msg, *mut Msg, *mut u32) -> i32;
type IoctlFn = unsafe extern "system" fn(u32, u32, *mut c_void, *mut c_void) -> i32;

/// The driver DLL of 05.00, loaded into this program.
pub(crate) struct Dll05 {
    scan: Option<ScanFn>,
    next: Option<NextFn>,
    open: OpenFn,
    close: IdFn,
    connect: ConnectFn,
    disconnect: IdFn,
    read: ReadFn,
    queue: QueueFn,
    filter: FilterFn,
    ioctl: Option<IoctlFn>,
    last_error: Option<LastErrorFn>,
    library_path: String,
    // Dropped last; whoever opened devices closes them before.
    _library: Library,
}

// The driver handles are plain numbers; a driver is used by one thread at a time.
unsafe impl Send for Dll05 {}

impl Dll05 {
    /// Loads a driver that has the functions of 05.00.
    pub(crate) fn load(path: &str) -> Result<Dll05, LoadError> {
        let library = open_library(path)?;
        // SAFETY: the types follow SAE J2534-1 05.00, and PassThruQueueMsgs
        // only exists there.
        let functions = unsafe {
            (
                symbol::<QueueFn>(&library, b"PassThruQueueMsgs\0"),
                symbol::<OpenFn>(&library, b"PassThruOpen\0"),
                symbol::<IdFn>(&library, b"PassThruClose\0"),
                symbol::<ConnectFn>(&library, b"PassThruConnect\0"),
                symbol::<IdFn>(&library, b"PassThruDisconnect\0"),
                symbol::<ReadFn>(&library, b"PassThruReadMsgs\0"),
                symbol::<FilterFn>(&library, b"PassThruStartMsgFilter\0"),
            )
        };
        let (
            Some(queue),
            Some(open),
            Some(close),
            Some(connect),
            Some(disconnect),
            Some(read),
            Some(filter),
        ) = functions
        else {
            return Err(LoadError::Incomplete);
        };
        // SAFETY: as above.
        let (scan, next, ioctl, last_error) = unsafe {
            (
                symbol::<ScanFn>(&library, b"PassThruScanForDevices\0"),
                symbol::<NextFn>(&library, b"PassThruGetNextDevice\0"),
                symbol::<IoctlFn>(&library, b"PassThruIoctl\0"),
                symbol::<LastErrorFn>(&library, b"PassThruGetLastError\0"),
            )
        };
        Ok(Dll05 {
            scan,
            next,
            open,
            close,
            connect,
            disconnect,
            read,
            queue,
            filter,
            ioctl,
            last_error,
            library_path: path.to_string(),
            _library: library,
        })
    }

    /// The first device the driver finds, as the text PassThruOpen wants.
    /// `Ok(None)`: the driver cannot say.
    fn first_device(&self) -> Result<Option<Vec<c_char>>, i32> {
        let (Some(scan), Some(next)) = (self.scan, self.next) else {
            return Ok(None);
        };
        let mut count = 0u32;
        // SAFETY: the count is written to `count`.
        if unsafe { scan(&mut count) } != NO_ERROR {
            return Ok(None);
        }
        if count == 0 {
            return Err(ERR_DEVICE_NOT_CONNECTED);
        }
        let mut device = Device {
            name: [0; 80],
            state: [0; 6],
        };
        // SAFETY: room for one device.
        if unsafe { next(&mut device) } != NO_ERROR {
            return Ok(None);
        }
        let mut name = device.name.to_vec();
        name.push(0);
        Ok(Some(name))
    }

    fn call_ioctl(&self, target: u32, id: u32, input: *mut c_void, output: *mut c_void) -> i32 {
        match self.ioctl {
            // SAFETY: the callers pass the structures 05.00 names for the id.
            Some(ioctl) => unsafe { ioctl(target, id, input, output) },
            None => ERR_NOT_SUPPORTED,
        }
    }
}

fn answer<T>(status: i32, value: T) -> Result<T, i32> {
    if status == NO_ERROR {
        Ok(value)
    } else {
        Err(status)
    }
}

impl PassThru for Dll05 {
    fn open(&mut self) -> Result<u32, i32> {
        let found = self.first_device()?;
        let name = found.as_ref().map_or(ANY_DEVICE.as_ptr(), |n| n.as_ptr());
        let mut device = 0u32;
        // SAFETY: a terminated name; the id is written to `device`.
        let status = unsafe { (self.open)(name, &mut device) };
        answer(status, device)
    }

    fn close(&mut self, device: u32) -> i32 {
        // SAFETY: the id came from this driver.
        unsafe { (self.close)(device) }
    }

    fn connect(&mut self, device: u32, protocol: u32, flags: u32, baud: u32) -> Result<u32, i32> {
        // The pins of the OBD socket: CAN on 6 and 14, the K-line on 7,
        // J1850 PWM on 2 and 10, VPW on 2. The protocols with a choice of
        // pins are 04.04 only: here the pins are named when connecting.
        let mut pins = match protocol {
            PROTOCOL_CAN | PROTOCOL_FD_CAN => vec![6u32, 14],
            PROTOCOL_CAN_PS => vec![3, 11],
            PROTOCOL_J1850PWM => vec![2, 10],
            PROTOCOL_J1850VPW => vec![2],
            PROTOCOL_SW_CAN_PS => return Err(ERR_NOT_SUPPORTED),
            _ => vec![7],
        };
        let resources = Resources {
            connector: J1962_CONNECTOR,
            count: pins.len() as u32,
            pins: pins.as_mut_ptr(),
        };
        let protocol = match protocol {
            PROTOCOL_CAN_PS => PROTOCOL_CAN,
            other => other,
        };
        let mut channel = 0u32;
        // SAFETY: `pins` outlives the call; the id is written to `channel`.
        let status =
            unsafe { (self.connect)(device, protocol, flags, baud, resources, &mut channel) };
        answer(status, channel)
    }

    fn disconnect(&mut self, channel: u32) -> i32 {
        // SAFETY: the id came from this driver.
        unsafe { (self.disconnect)(channel) }
    }

    fn read(&mut self, channel: u32, timeout_ms: u32) -> Result<Option<Message>, i32> {
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        let mut m = Buffered::empty();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut count = 1u32;
            m.msg.data_length = 0;
            // SAFETY: room for one message with its buffer.
            let status =
                unsafe { (self.read)(channel, &mut m.msg, &mut count, left.as_millis() as u32) };
            if status != NO_ERROR {
                return Err(status);
            }
            if count != 1 {
                return Ok(None);
            }
            // Every queued message is confirmed; that is no message of the car.
            if m.msg.rx_status & (TX_INDICATION_SUCCESS | TX_FAILED) == 0 {
                return Ok(Some(m.to_message()));
            }
        }
    }

    fn write(&mut self, channel: u32, message: &Message, _timeout_ms: u32) -> Result<u32, i32> {
        let mut m = Buffered::from(message);
        let mut count = 1u32;
        // SAFETY: one valid message; the driver copies it into its queue.
        let status = unsafe { (self.queue)(channel, &mut m.msg, &mut count) };
        answer(status, count)
    }

    fn start_filter(
        &mut self,
        channel: u32,
        kind: u32,
        mask: &Message,
        pattern: &Message,
        flow: Option<&Message>,
    ) -> Result<u32, i32> {
        if flow.is_some() {
            return Err(ERR_NOT_SUPPORTED); // only logical channels do that in 05.00
        }
        let mut mask = Buffered::from(mask);
        let mut pattern = Buffered::from(pattern);
        let mut id = 0u32;
        // SAFETY: two valid messages; the id is written to `id`.
        let status =
            unsafe { (self.filter)(channel, kind, &mut mask.msg, &mut pattern.msg, &mut id) };
        answer(status, id)
    }

    fn ioctl(&mut self, target: u32, request: &Ioctl) -> Result<IoctlOut, i32> {
        let id = request.id();
        let null = std::ptr::null_mut::<c_void>();
        match request {
            // The pins were named when connecting.
            Ioctl::SetConfig(pairs) if matches!(pairs[..], [(J1962_PINS, _)]) => {
                Ok(IoctlOut::Nothing)
            }
            Ioctl::SetConfig(pairs) => {
                let mut configs: Vec<Config> = pairs
                    .iter()
                    .map(|&(parameter, value)| Config { parameter, value })
                    .collect();
                let mut list = ConfigList {
                    count: configs.len() as u32,
                    configs: configs.as_mut_ptr(),
                };
                let status = self.call_ioctl(target, id, (&raw mut list).cast(), null);
                answer(status, IoctlOut::Nothing)
            }
            Ioctl::GetConfig(parameters) => {
                let mut configs: Vec<Config> = parameters
                    .iter()
                    .map(|&parameter| Config {
                        parameter,
                        value: 0,
                    })
                    .collect();
                let mut list = ConfigList {
                    count: configs.len() as u32,
                    configs: configs.as_mut_ptr(),
                };
                let status = self.call_ioctl(target, id, (&raw mut list).cast(), null);
                let values = configs.iter().map(|c| (c.parameter, c.value)).collect();
                answer(status, IoctlOut::Config(values))
            }
            Ioctl::ReadVbatt => {
                // READ_PIN_VOLTAGE in 05.00, the same number with the pin as input.
                let mut pin = 16u32;
                let mut resources = Resources {
                    connector: J1962_CONNECTOR,
                    count: 1,
                    pins: &raw mut pin,
                };
                let mut millivolts = 0u32;
                let status = self.call_ioctl(
                    target,
                    id,
                    (&raw mut resources).cast(),
                    (&raw mut millivolts).cast(),
                );
                answer(status, IoctlOut::Value(millivolts))
            }
            Ioctl::FiveBaudInit(address, room) => {
                let mut address = address.clone();
                let mut keys = vec![0u8; (*room).clamp(1, 255) as usize];
                let mut input = Bytes {
                    count: address.len() as u32,
                    bytes: address.as_mut_ptr(),
                };
                let mut output = Bytes {
                    count: keys.len() as u32,
                    bytes: keys.as_mut_ptr(),
                };
                let status = self.call_ioctl(
                    target,
                    id,
                    (&raw mut input).cast(),
                    (&raw mut output).cast(),
                );
                keys.truncate(output.count as usize);
                answer(status, IoctlOut::Bytes(keys))
            }
            Ioctl::FastInit(start) => {
                let mut input = Buffered::from(start);
                let mut output = Buffered::empty();
                let status = self.call_ioctl(
                    target,
                    id,
                    (&raw mut input.msg).cast(),
                    (&raw mut output.msg).cast(),
                );
                answer(status, IoctlOut::Message(output.to_message()))
            }
            Ioctl::AddFunctionalAddress(addresses) => {
                let mut bytes = addresses.clone();
                let mut input = Bytes {
                    count: bytes.len() as u32,
                    bytes: bytes.as_mut_ptr(),
                };
                let status = self.call_ioctl(target, id, (&raw mut input).cast(), null);
                answer(status, IoctlOut::Nothing)
            }
            Ioctl::ClearTxBuffer | Ioctl::ClearRxBuffer => {
                answer(self.call_ioctl(target, id, null, null), IoctlOut::Nothing)
            }
        }
    }

    fn last_error(&mut self) -> String {
        read_last_error(self.last_error)
    }

    fn library(&self) -> &str {
        &self.library_path
    }
}

// The sizes of the packed structures of 05.00.
const _: () = {
    assert!(size_of::<Msg>() == 32 + size_of::<usize>());
    assert!(size_of::<Resources>() == 8 + size_of::<usize>());
    assert!(size_of::<Device>() == 104);
};
