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

/// 在线的 HID 接口路径里属于本鼠标或其接收器的，有线排前面。只看路径不打开设备，可以频繁调用。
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
            for pid in [PID_WIRED, PID_RECEIVER] {
                if text.contains(&format!("vid_{VID:04x}&pid_{pid:04x}")) {
                    found.push(Hid { pid, path: path.clone() });
                }
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    found.sort_by_key(|h| h.pid);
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
    fn open(&self) -> Result<Handle> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = unsafe { CreateFileW(self.path.as_ptr(), 0, share, null(), OPEN_EXISTING, 0, null_mut()) };
        if h == INVALID_HANDLE_VALUE { Err(os_error()) } else { Ok(Handle(h)) }
    }
    fn feature_len(&self) -> Option<u16> {
        let h = self.open().ok()?;
        unsafe {
            let mut data = std::mem::zeroed();
            if HidD_GetPreparsedData(h.0, &mut data) == 0 {
                return None;
            }
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let status = HidP_GetCaps(data, &mut caps);
            HidD_FreePreparsedData(data);
            (status == HIDP_STATUS_SUCCESS).then_some(caps.FeatureReportByteLength)
        }
    }
}

impl Link for Hid {
    fn wired(&self) -> bool {
        self.pid == PID_WIRED
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        let h = self.open()?;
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
