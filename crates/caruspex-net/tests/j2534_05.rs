//! A driver of J2534-1 05.00 end to end (fake-j2534-05/): found by its
//! functions, opened by its own name, CAN with ISO-TP, the battery voltage
//! and the 5-baud init. Windows only, like J2534 itself.
#![cfg(windows)]

mod common;
mod fake_driver;

use caruspex_j2534::{Ioctl, IoctlOut, load_driver};
use caruspex_net::can_bus::{CanElm, open_j2534};
use common::MiniElm;
use fake_driver::fake_driver_05;

#[test]
fn j2534_a_driver_of_05_00_carries_obd_on_can() {
    let driver = fake_driver_05();
    let driver = driver.to_str().unwrap();
    let mut link = open_j2534(driver, 500000).unwrap();
    assert!(link.battery_voltage().unwrap() > 12.4);
    let mut elm = MiniElm::new(CanElm::new(link, "J2534 05.00 test", 500000));
    elm.connect("6").unwrap();
    assert_eq!(elm.read_vin(), "WAUZZZ8V5LA012345");
    drop(elm);

    let error = open_j2534(driver, 250000).err().unwrap();
    assert!(error.ends_with("fake 05.00 driver"), "{error}");

    let mut api = load_driver(driver).unwrap();
    let device = api.open().unwrap();
    let line = api.connect(device, 3, 0x1200, 10400).unwrap();
    assert_eq!(
        api.ioctl(line, &Ioctl::FiveBaudInit(vec![0x01], 2)),
        Ok(IoctlOut::Bytes(vec![0xEF, 0x8F]))
    );
}
