//! The other ways to the car of a J2534 device, through a real driver DLL
//! (fake-j2534/, built here): the CAN on pins 3 and 11 and on pin 1
//! (J2534-2), and the OBD protocols before CAN. Windows only, like J2534.
#![cfg(windows)]

mod common;
mod fake_driver;

use caruspex_link::{StnBus, Transport};
use caruspex_net::can_bus::{CanElm, open_j2534};
use common::MiniElm;
use fake_driver::fake_driver;

#[test]
fn j2534_reaches_the_body_buses_and_the_cars_before_can() {
    let driver = fake_driver();
    let link = open_j2534(driver.to_str().unwrap(), 500000).unwrap();
    let mut elm = MiniElm::new(CanElm::new(link, "J2534 test", 500000));

    for (digit, name) in [
        ("1", "SAE J1850 PWM"),
        ("2", "SAE J1850 VPW"),
        ("3", "ISO 9141-2"),
        ("4", "ISO 14230-4 (KWP 5BAUD)"),
        ("5", "ISO 14230-4 (KWP FAST)"),
    ] {
        assert_eq!(elm.connect(digit).as_deref(), Ok(name));
        assert_eq!(elm.send("0100", 3000), ["4100BE3EB811"], "{name}");
        // The checksum is there with headers, whether the driver hands it
        // over or not.
        assert!(elm.set_headers(true));
        let line = elm.send("0100", 3000).remove(0);
        assert_eq!(line.len(), 20, "{name}: {line}");
        assert_eq!(elm.send("0105", 3000), ["NO DATA"]);
    }

    // Back on CAN, then over to the other pins and back once more.
    elm.connect("6").unwrap();
    assert!(elm.transport.has_other_can_buses());
    for bus in [StnBus::MediumSpeed, StnBus::SingleWire] {
        elm.transport.switch_can_bus(bus).unwrap();
        elm.send("ATSH726", 1000);
        assert_eq!(elm.send("3E00", 3000), ["7E00"], "{}", bus.name());
        elm.send("ATSH7E0", 1000);
        assert_eq!(elm.send("0100", 3000), ["NO DATA"], "{}", bus.name());
        elm.transport.switch_can_bus(StnBus::HighSpeed).unwrap();
        assert_eq!(elm.send("0100", 3000), ["4100BE3FA813"]);
    }
    assert_eq!(elm.read_vin(), "WAUZZZ8V5LA012345");
}
