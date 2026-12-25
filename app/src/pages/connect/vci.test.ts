import { describe, expect, it } from "vitest";
import { brandOf, driverFor, vciDrivers } from "./vci";

const row = (name: string, vendor = "", library = "C:\\x\\driver.dll", usable = true) => ({ name, vendor, library, usable, bridged: false });

describe("the VCI menu", () => {
  it("knows the drivers by name, maker or file", () => {
    expect(brandOf(row("OpenPort 2.0 J2534 ISO/CAN/VPW/PWM", "Tactrix Inc."))).toBe("openport");
    expect(brandOf(row("VCX Passthru"))).toBe("vxdiag");
    expect(brandOf(row("MaxiFlash Pro", "Autel"))).toBe("autel");
    expect(brandOf(row("Launch J2534"))).toBe("launch");
    expect(brandOf(row("MDI 2", "Bosch"))).toBe("mdi");
    expect(brandOf(row("MTS 6531", "Bosch"))).toBe("bosch");
    expect(brandOf(row("PassThru", "", "C:\\Windows\\SysWOW64\\op20pt32.dll"))).toBe("openport");
    expect(brandOf(row("Mongoose Pro VW", "Drew Technologies"))).toBe("other");
  });

  it("never starts with the driver of another maker or an unusable one", () => {
    const drivers = vciDrivers([row("Launch J2534", "", "C:\\l.dll", false), row("MDI 2", "", "C:\\m.dll")]);
    expect(driverFor(drivers, "mdi")).toBe("j2534:C:\\m.dll");
    expect(driverFor(drivers, "launch")).toBe("");
    expect(driverFor(drivers, "openport")).toBe("");
  });
});
