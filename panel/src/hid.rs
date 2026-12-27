//! Windows HID 传输：枚举 91 字节特征报告接口，收发报文。
use crate::mouse::*;
use std::{ptr::null, ptr::null_mut, thread::sleep, time::Duration, time::Instant};
use windows_sys::Win32::Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;

/// 固件处理一条命令的等待预算。无线链路的真实延迟要等实机才能标定。
const REPLY_BUDGET: Duration = Duration::from_millis(400);

#[derive(Clone, PartialEq, Eq)]
pub struct Hid {
    pub pid: u16,
    path: Vec<u16>,
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn os_error() -> Error {
    Error::Io(std::io::Error::last_os_error().to_string())
}

/// 在线的 HID 接口路径里属于受支持的鼠标或其接收器的，有线排前面。只看路径不打开设备，可以频繁调用。
fn candidates() -> Vec<Hid> {
    let mut found = vec![];
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set as isize == -1 {
            return found;
        }
        for i in 0.. {
            let mut iface: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            iface.cbSize = size_of_val(&iface) as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &guid, i, &mut iface) == 0 {
                break;
            }
            let mut size = 0;
            SetupDiGetDeviceInterfaceDetailW(set, &iface, null_mut(), 0, &mut size, null_mut());
            // u32 缓冲保证对齐；结构体后面紧跟以 0 结尾的路径
            let mut buf = vec![0u32; size.div_ceil(4) as usize + 1];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &iface, detail, size, null_mut(), null_mut()) == 0 {
                continue;
            }
            let start = &raw const (*detail).DevicePath as *const u16;
            let path: Vec<u16> = (0..).map(|n| *start.add(n)).take_while(|&c| c != 0).chain([0]).collect();
            let text = String::from_utf16_lossy(&path).to_ascii_lowercase();
            for pid in PRODUCTS.iter().flat_map(|p| [p.wired, p.receiver]) {
                if text.contains(&format!("vid_{VID:04x}&pid_{pid:04x}")) {
                    found.push(Hid { pid, path: path.clone() });
                }
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    found.sort_by_key(|h| (!h.wired(), h.pid));
    found
}

/// 设备插拔指纹：变化时才需要重新枚举。
pub fn fingerprint() -> Vec<Hid> {
    candidates()
}

/// 可用的控制接口（特征报告长度 91），有线在前。
pub fn discover() -> Vec<Hid> {
    candidates().into_iter().filter(|h| h.feature_len() == Some(REPORT as u16)).collect()
}

impl Hid {
    /// access=0：鼠标集合被系统独占，但仍允许收发特征报告。
    fn open(&self, access: u32) -> Result<Handle> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = unsafe { CreateFileW(self.path.as_ptr(), access, share, null(), OPEN_EXISTING, 0, null_mut()) };
        if h == INVALID_HANDLE_VALUE { Err(os_error()) } else { Ok(Handle(h)) }
    }
    /// 报告长度，以及这个接口会不会发 5 号报告（通知）
    fn caps(&self) -> Option<(HIDP_CAPS, bool)> {
        let h = self.open(0).ok()?;
        unsafe {
            let mut data = std::mem::zeroed();
            if HidD_GetPreparsedData(h.0, &mut data) == 0 {
                return None;
            }
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let status = HidP_GetCaps(data, &mut caps);
            let mut r = vec![0; caps.InputReportByteLength as usize];
            let notifies = HidP_InitializeReportForID(HidP_Input, 5, data, r.as_mut_ptr(), r.len() as u32) == HIDP_STATUS_SUCCESS;
            HidD_FreePreparsedData(data);
            (status == HIDP_STATUS_SUCCESS).then_some((caps, notifies))
        }
    }
    fn feature_len(&self) -> Option<u16> {
        self.caps().map(|(caps, _)| caps.FeatureReportByteLength)
    }
    /// 打开发通知的接口，附带一块大小合适的缓冲
    fn open_events(&self) -> Option<(Handle, Vec<u8>)> {
        let (caps, _) = self.caps().filter(|c| c.1)?;
        Some((self.open(GENERIC_READ).ok()?, vec![0; caps.InputReportByteLength as usize]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// 鼠标连上或断开
    Link,
    /// 用鼠标上的按键换了 DPI 或回报率
    Changed,
}

/// 接收器发来的通知：5 号报告，第二个字节是事件编号
fn heard_in(r: &[u8]) -> Option<Heard> {
    match r {
        [5, 9, ..] => Some(Heard::Link),
        [5, 2 | 88, ..] => Some(Heard::Changed),
        _ => None,
    }
}

/// 接收器会主动发通知，每收到一条面板关心的就调用 `heard`。
/// 刚开始听时也调用一次，补上之前没听到的；听不了时每两秒调用一次。不会返回，要放在单独的线程里。
pub fn listen(heard: impl Fn(Heard)) -> ! {
    loop {
        let events = candidates().iter().filter(|h| !h.wired()).find_map(Hid::open_events);
        heard(Heard::Link);
        if let Some((h, mut r)) = events {
            // 一直等到下一条通知；拔掉接收器时会读失败
            while unsafe { ReadFile(h.0, r.as_mut_ptr(), r.len() as u32, &mut 0, null_mut()) } != 0 {
                if let Some(what) = heard_in(&r) {
                    heard(what);
                }
            }
        }
        sleep(Duration::from_secs(2));
    }
}

impl Link for Hid {
    fn product(&self) -> &'static Product {
        PRODUCTS.iter().find(|p| [p.wired, p.receiver].contains(&self.pid)).unwrap() // 枚举时只收了表里的
    }
    fn wired(&self) -> bool {
        self.pid == self.product().wired
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        let h = self.open(0)?;
        let mut last = Error::Timeout;
        for attempt in 0..if is_read(req) { 3 } else { 1 } {
            if unsafe { HidD_SetFeature(h.0, req.as_ptr().cast(), REPORT as u32) } == 0 {
                return Err(os_error());
            }
            let sent = Instant::now();
            sleep(Duration::from_millis(if attempt == 0 { 22 } else { 55 }));
            while sent.elapsed() < REPLY_BUDGET {
                let mut r: Report = [0; REPORT];
                if unsafe { HidD_GetFeature(h.0, r.as_mut_ptr().cast(), REPORT as u32) } == 0 {
                    return Err(os_error());
                }
                if is_reply(req, &r) {
                    match r[1] {
                        0 | 1 => {} // 还没处理完，不代表没执行
                        2 => return Ok(r[9..89].try_into().unwrap()),
                        4 => {
                            last = Error::Asleep;
                            break;
                        }
                        s => return Err(Error::Status(s)),
                    }
                }
                sleep(Duration::from_millis(12));
            }
        }
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::{Heard::*, heard_in};

    /// 除了换回报率那条，都是真鼠标的接收器发来过的
    #[test]
    fn notifications() {
        assert_eq!(heard_in(&[5, 9, 2, 1, 0]), Some(Link)); // 断开
        assert_eq!(heard_in(&[5, 9, 3, 1, 0]), Some(Link)); // 连上
        assert_eq!(heard_in(&[5, 2, 4, 0xB0, 4, 0xB0]), Some(Changed)); // 换 DPI
        assert_eq!(heard_in(&[5, 88, 8]), Some(Changed)); // 换回报率
        assert_eq!(heard_in(&[5, 0x31, 0x91, 0, 0, 1]), None); // 电量
    }
}
