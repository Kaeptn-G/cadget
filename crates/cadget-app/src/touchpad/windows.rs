//! Where the fingers are on a precision touchpad, from raw input. Windows
//! itself only turns pulling apart into coarse steps of the wheel with Ctrl,
//! and tells nothing about turning.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidP_GetCaps, HidP_GetUsageValue,
    HidP_GetUsages, HidP_GetValueCaps, HidP_Input, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDI_PREPARSEDDATA, RIM_TYPEHID, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_INPUT};
use winit::platform::windows::EventLoopBuilderExtWindows;

use super::fingers::{Fingers, Points};
use super::{Gesture, Shared};

// Pages and usages of the HID standard.
const DESKTOP: u16 = 0x01;
const X: u16 = 0x30;
const Y: u16 = 0x31;
const DIGITIZER: u16 = 0x0D;
const TOUCHPAD: u16 = 0x05;
const TIP: u16 = 0x42;
/// It is a finger, not the palm.
const CONFIDENCE: u16 = 0x47;
const CONTACT: u16 = 0x51;
const CONTACT_COUNT: u16 = 0x54;

/// How long after a gesture the wheel may still come from it.
const ECHO: Duration = Duration::from_millis(300);

/// Lets `shared` see the raw input of the window.
pub fn prepare(shared: &Arc<Shared>, options: &mut eframe::NativeOptions) {
    let shared = shared.clone();
    options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_msg_hook(move |msg| {
            // SAFETY: winit passes a valid message.
            let msg = unsafe { &*msg.cast::<MSG>() };
            if msg.message == WM_INPUT && shared.on() {
                let gestures = (shared.reader.lock().unwrap()).input(msg.lParam as HRAWINPUT);
                gestures.into_iter().for_each(|g| shared.push(g));
            }
            // Windows wants to see it as well.
            false
        });
    }));
}

/// Asks for the raw input of touchpads.
pub fn listen(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let device = RAWINPUTDEVICE {
        usUsagePage: DIGITIZER,
        usUsage: TOUCHPAD,
        dwFlags: 0,
        hwndTarget: handle.hwnd.get() as _,
    };
    // SAFETY: one device, of the size given. Without it, pinching still
    // arrives as a wheel.
    unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) };
}

#[derive(Default)]
pub struct Reader {
    /// By handle; `None` for those that cannot be read.
    devices: HashMap<isize, Option<Device>>,
    fingers: Fingers,
    /// When the last gesture was seen.
    twisted: Option<Instant>,
}

impl Reader {
    /// Whether there is a gesture, or was just now.
    pub fn busy(&self) -> bool {
        self.twisted.is_some_and(|t| t.elapsed() < ECHO)
    }

    fn input(&mut self, input: HRAWINPUT) -> Vec<Gesture> {
        let mut gestures = Vec::new();
        let Some((device, length, mut reports)) = reports(input) else {
            return gestures;
        };
        let device = (self.devices.entry(device as isize)).or_insert_with(|| Device::open(device));
        let Some(device) = device else {
            return gestures;
        };
        for report in reports.chunks_exact_mut(length) {
            if let Some(points) = device.report(report) {
                gestures.extend(self.fingers.moved(&points));
            }
        }
        if self.fingers.twisting() {
            self.twisted = Some(Instant::now());
        }
        gestures
    }
}

/// The device `input` comes from, the length of a report, and the reports.
fn reports(input: HRAWINPUT) -> Option<(HANDLE, usize, Vec<u8>)> {
    const HEADER: usize = size_of::<RAWINPUTHEADER>();
    let mut size = 0;
    // SAFETY: without a buffer it only tells the size.
    unsafe { GetRawInputData(input, RID_INPUT, null_mut(), &mut size, HEADER as u32) };
    // After the header: length of a report, how many, and the reports.
    if (size as usize) < HEADER + 8 {
        return None;
    }
    // Of u64, so that it is aligned.
    let mut buffer = vec![0_u64; (size as usize).div_ceil(8)];
    let to = buffer.as_mut_ptr().cast::<c_void>();
    // SAFETY: the buffer holds `size` bytes.
    let got = unsafe { GetRawInputData(input, RID_INPUT, to, &mut size, HEADER as u32) };
    if got == u32::MAX || (got as usize) < HEADER + 8 {
        return None;
    }
    // SAFETY: the buffer is longer than a header, aligned, and was filled.
    let (header, bytes) = unsafe {
        (
            &*buffer.as_ptr().cast::<RAWINPUTHEADER>(),
            std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), got as usize),
        )
    };
    if header.dwType != RIM_TYPEHID {
        return None;
    }
    let number = |at: usize| Some(u32::from_ne_bytes(bytes[at..at + 4].try_into().ok()?) as usize);
    let (length, count) = (number(HEADER)?, number(HEADER + 4)?);
    let all = bytes[HEADER + 8..].get(..length.checked_mul(count)?)?;
    (length > 0).then(|| (header.hDevice, length, all.to_vec()))
}

/// How the reports of a touchpad are read.
struct Device {
    preparsed: Vec<u64>,
    /// The part of a report for each finger, and mm per step in x and y.
    slots: Vec<(u16, [f64; 2])>,
    /// Fingers that come with the next reports, and those already here.
    missing: usize,
    points: Points,
}

impl Device {
    fn open(handle: HANDLE) -> Option<Self> {
        let mut size = 0;
        // SAFETY: without a buffer it only tells the size.
        unsafe { GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, null_mut(), &mut size) };
        if size == 0 {
            return None;
        }
        let mut preparsed = vec![0_u64; (size as usize).div_ceil(8)];
        let to = preparsed.as_mut_ptr().cast();
        // SAFETY: the buffer holds `size` bytes.
        let got = unsafe { GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, to, &mut size) };
        if got == u32::MAX {
            return None;
        }
        let data = preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
        let mut caps = HIDP_CAPS::default();
        // SAFETY: the data are those of the device.
        if unsafe { HidP_GetCaps(data, &mut caps) } != HIDP_STATUS_SUCCESS {
            return None;
        }
        let mut count = caps.NumberInputValueCaps;
        let mut values = vec![HIDP_VALUE_CAPS::default(); count.into()];
        // SAFETY: there is room for `count` values.
        let status =
            unsafe { HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut count, data) };
        if status != HIDP_STATUS_SUCCESS {
            return None;
        }
        values.truncate(count.into());
        let find = |usage: u16, slot: Option<u16>| {
            values.iter().filter(move |v| {
                // SAFETY: a range begins with its first usage, where a single one is.
                let is = unsafe { v.Anonymous.NotRange.Usage };
                v.UsagePage == DESKTOP
                    && is == usage
                    && slot.is_none_or(|slot| v.LinkCollection == slot)
            })
        };
        let slots: Vec<_> = find(X, None)
            .filter_map(|x| {
                let y = find(Y, Some(x.LinkCollection)).next()?;
                Some((x.LinkCollection, [mm_per_step(x)?, mm_per_step(y)?]))
            })
            .collect();
        (!slots.is_empty()).then(|| Device {
            preparsed,
            slots,
            missing: 0,
            points: Points::new(),
        })
    }

    /// All fingers on the touchpad, once the last of them is here: a report
    /// may have room for fewer than there are.
    fn report(&mut self, report: &mut [u8]) -> Option<Points> {
        // Only the first of several reports says how many come.
        let count = self.value(DIGITIZER, 0, CONTACT_COUNT, report)? as usize;
        if count > 0 {
            self.missing = count;
            self.points.clear();
        }
        for i in 0..self.slots.len().min(self.missing) {
            let (slot, [mm_x, mm_y]) = self.slots[i];
            self.missing -= 1;
            let pressed = self.pressed(slot, report);
            if !pressed.contains(&TIP) || !pressed.contains(&CONFIDENCE) {
                continue;
            }
            let id = self.value(DIGITIZER, slot, CONTACT, report)?;
            let x = self.value(DESKTOP, slot, X, report)?;
            let y = self.value(DESKTOP, slot, Y, report)?;
            let at = [f64::from(x) * mm_x, f64::from(y) * mm_y];
            self.points.insert(id, at);
        }
        (self.missing == 0).then(|| std::mem::take(&mut self.points))
    }

    fn data(&self) -> PHIDP_PREPARSED_DATA {
        self.preparsed.as_ptr() as PHIDP_PREPARSED_DATA
    }

    fn value(&self, page: u16, slot: u16, usage: u16, report: &mut [u8]) -> Option<u32> {
        let mut value = 0;
        let (at, length) = (report.as_mut_ptr(), report.len() as u32);
        // SAFETY: report and data are of the same device.
        let status = unsafe {
            HidP_GetUsageValue(
                HidP_Input,
                page,
                slot,
                usage,
                &mut value,
                self.data(),
                at.cast(),
                length,
            )
        };
        (status == HIDP_STATUS_SUCCESS).then_some(value)
    }

    /// The switches of a finger that are on.
    fn pressed(&self, slot: u16, report: &mut [u8]) -> Vec<u16> {
        let mut usages = vec![0; 16];
        let mut count = usages.len() as u32;
        let (at, length) = (report.as_mut_ptr(), report.len() as u32);
        // SAFETY: there is room for `count` usages.
        let status = unsafe {
            HidP_GetUsages(
                HidP_Input,
                DIGITIZER,
                slot,
                usages.as_mut_ptr(),
                &mut count,
                self.data(),
                at.cast(),
                length,
            )
        };
        let count = if status == HIDP_STATUS_SUCCESS {
            count
        } else {
            0
        };
        usages.truncate(count as usize);
        usages
    }
}

fn mm_per_step(v: &HIDP_VALUE_CAPS) -> Option<f64> {
    let steps = f64::from(v.LogicalMax) - f64::from(v.LogicalMin);
    let size = f64::from(v.PhysicalMax) - f64::from(v.PhysicalMin);
    // Four bits with a sign.
    let exponent = match v.UnitsExp & 0xF {
        e @ 0..8 => e as i32,
        e => e as i32 - 16,
    };
    let unit = match v.Units {
        0x11 => 10.0, // cm
        0x13 => 25.4, // inch
        _ => return None,
    };
    let mm = size / steps * unit * 10_f64.powi(exponent);
    (mm.is_finite() && mm > 0.0).then_some(mm)
}
