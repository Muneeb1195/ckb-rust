//! First lighting bring-up on real hardware.
//!
//! Mirrors ckb-next `device_bragi.c` (`setactive_bragi`) and `led_bragi.c`:
//! switch to software mode, open the lighting handle (falling back to the
//! alt-lighting resource), write a frame, hold it, then restore the previous
//! mode. Restoration runs even if the write fails.

use std::time::Duration;

use ckb_devices::find;
use ckb_devices::protocol::bragi::{self, DeviceError};

use crate::device::{BragiDevice, Error};
use crate::effects::hsv_to_rgb;
use crate::transport::Transport;
use crate::usb::UsbTransport;

/// Corsair K100 RGB (Optical-Mechanical).
const VID: u16 = 0x1b1c;
const PID: u16 = 0x1bc5;
const LEDS: usize = 193;

/// Apply a rainbow gradient, hold it for `hold`, then restore the mode.
pub fn run<T: Transport>(dev: &mut BragiDevice<T>, hold: Duration) -> Result<(), Error> {
    let previous_mode = dev.get(bragi::property::MODE)? as u16;
    println!("mode before: {previous_mode}");

    dev.set(bragi::property::MODE, bragi::mode::SOFTWARE)?;

    // Open the lighting handle; some K100 firmware answers 0x01/0x06 and
    // needs the alternate lighting resource instead (see ckb-next).
    let alt = match dev.open_handle(bragi::handle::LIGHTING, bragi::resource::LIGHTING) {
        Ok(()) => false,
        Err(Error::Device(DeviceError(0x01))) | Err(Error::Device(DeviceError(0x06))) => {
            println!("primary lighting resource not supported, trying alt");
            dev.open_handle(bragi::handle::LIGHTING, bragi::resource::ALT_LIGHTING)?;
            match dev.open_handle(
                bragi::handle::SECOND_LIGHTING,
                bragi::resource::LIGHTING_EXTRA,
            ) {
                Ok(()) => println!("second lighting handle opened"),
                Err(e) => println!("second lighting handle failed ({e:?}), continuing"),
            }
            true
        }
        Err(e) => {
            let _ = dev.set(bragi::property::MODE, previous_mode);
            return Err(e);
        }
    };

    let colors: Vec<[u8; 3]> = (0..LEDS)
        .map(|i| hsv_to_rgb(i as f32 / LEDS as f32, 1.0, 1.0))
        .collect();
    let payload = if alt {
        bragi::lighting_payload_alt_headed(&colors)
    } else {
        bragi::lighting_payload(&colors)
    };

    let result = dev.write(bragi::handle::LIGHTING, &payload);
    match &result {
        Ok(()) => println!(
            "lighting written ({} bytes), holding {}s",
            payload.len(),
            hold.as_secs()
        ),
        Err(e) => println!("lighting write failed: {e:?}"),
    }

    if hold > Duration::ZERO {
        std::thread::sleep(hold);
    }

    // Restore: close handles first, then switch back to the previous mode.
    let _ = dev.close_handle(bragi::handle::SECOND_LIGHTING);
    let _ = dev.close_handle(bragi::handle::LIGHTING);
    dev.set(bragi::property::MODE, previous_mode)?;
    println!("mode restored to {previous_mode}");

    result
}

/// Entry point for `ckb-rust-daemon --lighting-test [seconds]`.
pub fn run_real(hold: Duration) -> Result<(), Box<dyn std::error::Error>> {
    let entry = find(VID, PID).ok_or("K100 not in device table")?;
    let transport = UsbTransport::open(entry.vid, entry.pid)?;
    let mut dev = BragiDevice::new(transport);
    run(&mut dev, hold)?;
    Ok(())
}
