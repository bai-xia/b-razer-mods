//! 除毒蝰 V4 Pro 外几款载荷共用的内存读写。
use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};
use vv4_firmware::{ARGS, Slot, Status};

pub fn peek(at: u32) -> u8 {
    unsafe { read_volatile(at as *const u8) }
}
pub fn poke(at: u32, val: u8) {
    unsafe { write_volatile(at as *mut u8, val) }
}
pub fn words(at: u32) -> [u32; 2] {
    let p = at as *const u32;
    unsafe { [read_volatile(p), read_volatile(p.add(1))] }
}
pub fn put_words(at: u32, [lo, hi]: [u32; 2]) {
    let p = at as *mut u32;
    unsafe {
        write_volatile(p, lo);
        write_volatile(p.add(1), hi);
    }
}
pub fn load(at: u32) -> Slot {
    Slot::from_words(words(at))
}

/// 收到的是 0B:86 就交给 `handle(参数长度, 参数)`；返回 false 表示要还给原厂。
/// `report` 是 90 字节 HID 报文：status 在 +0，长度在 +5，命令在 +7，参数在 +8。
#[inline(always)]
pub fn answer(report: u32, handle: impl FnOnce(u8, &mut [u8; ARGS]) -> Result<(), Status>) -> bool {
    if peek(report + 7) != 0x86 {
        return false;
    }
    let args = unsafe { &mut *((report + 8) as *mut [u8; ARGS]) };
    if let Err(status) = handle(peek(report + 5), args) {
        poke(report, status as u8);
    }
    true
}

/// 执行 `f` 期间不响应优先级数值不小于 `level` 的中断。
#[allow(dead_code)]
#[inline(always)]
pub fn masked<R>(level: u32, f: impl FnOnce() -> R) -> R {
    let old: u32;
    unsafe { asm!("mrs {old}, basepri", "msr basepri_max, {level}", "isb", old = out(reg) old, level = in(reg) level) };
    let r = f();
    unsafe { asm!("msr basepri, {}", in(reg) old) };
    r
}

unsafe extern "C" {
    /// 故意不定义：载荷里只要残留一条 panic 路径，链接就会失败。
    fn payload_must_not_panic() -> !;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { payload_must_not_panic() }
}
