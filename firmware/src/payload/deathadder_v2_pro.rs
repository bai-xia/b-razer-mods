//! 炼狱蝰蛇 V2 Pro：注入原厂镜像的载荷入口。
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
#[path = "common.rs"]
mod common;

#[cfg(target_os = "none")]
mod payload {
    use super::common::*;
    use vv4_firmware::{PAYLOAD_MAGIC, Slot, dav2, stock::deathadder_v2_pro as stock, trio::Board as _};

    unsafe extern "C" {
        fn sensor_write(reg: u32, val: u32);
        fn sensor_read(reg: u32) -> u32;
        fn stock_command();
        fn stock_select();
        fn normal_mode();
        fn fast_mode();
        fn stock_rest();
        fn stock_wake();
        fn save_mark(kind: u32, index: u32);
        fn save_now();
    }

    /// 顺序和 `stock::EDITS` 里的 entry 一致。
    #[repr(C)]
    pub struct Entries {
        magic: [u8; 4],
        entries: [unsafe extern "C" fn(); 5],
    }
    #[used]
    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".entries")]
    static ENTRIES: Entries = Entries { magic: PAYLOAD_MAGIC, entries: [command, select, normal, sleep, wake] };

    struct Board;
    impl vv4_firmware::trio::Board for Board {
        /// 中断都不碰传感器，不用挡。
        fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            f(self)
        }
        fn write(&mut self, reg: u8, val: u8) -> bool {
            unsafe { sensor_write(reg.into(), val.into()) };
            true
        }
        fn read(&mut self, reg: u8) -> u8 {
            unsafe { sensor_read(reg.into()) as u8 }
        }
        fn load(&self) -> Slot {
            load(stock::SLOT_ADDR)
        }
        fn store(&mut self, slot: Slot) -> bool {
            put_words(stock::SLOT_ADDR, slot.to_words());
            unsafe {
                save_mark(2, 0);
                core::ptr::write_volatile(stock::SAVE_DELAY as *mut u16, 0);
                save_now();
            }
            peek(stock::DIRTY) & 1 == 0
        }
        fn reenter(&mut self) {
            unsafe { select() };
        }
        /// 和传感器初始化时一样。
        fn rest(&mut self) {
            if peek(stock::REST_AT_BOOT) != 0 {
                return unsafe { stock_rest() };
            }
            let old = self.read(0x40);
            self.write(0x40, old | 0x80);
        }
    }

    /// 现在是不是用插线的模式代替了无线的
    fn fast_now() -> bool {
        dav2::fast(Board.load()) && peek(stock::CURRENT_MODE) == 1
    }

    unsafe extern "C" fn command() {
        if !answer(stock::REPORT, |len, args| dav2::handle(len, args, &mut Board)) {
            unsafe { stock_command() };
        }
    }
    unsafe extern "C" fn select() {
        unsafe { stock_select() };
        dav2::replay(&mut Board);
    }
    unsafe extern "C" fn normal() {
        unsafe { if dav2::fast(Board.load()) { fast_mode() } else { normal_mode() } }
    }
    /// 原厂没有在插线的模式下休息过，睡前先换回来。不看槽：恢复出厂会清掉槽，传感器却还在插线的模式。
    unsafe extern "C" fn sleep() {
        unsafe {
            if peek(stock::CURRENT_MODE) == 1 {
                normal_mode();
            }
            stock_rest();
        }
    }
    unsafe extern "C" fn wake() {
        unsafe {
            stock_wake();
            if fast_now() {
                fast_mode();
            }
        }
        dav2::replay(&mut Board);
    }
}
