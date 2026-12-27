//! 炼狱蝰蛇 V3 Pro：注入原厂镜像的载荷入口。
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
#[path = "common.rs"]
mod common;

#[cfg(target_os = "none")]
mod payload {
    use super::common::*;
    use vv4_firmware::{PAYLOAD_MAGIC, Slot, stock::deathadder_v3_pro as stock, trio::{self, Board as _}};

    unsafe extern "C" {
        fn sensor_write(reg: u32, val: u32);
        fn sensor_read(reg: u32) -> u32;
        fn stock_command();
        fn finish_a();
        fn stock_wake();
        fn stock_select(x: u32, y: u32);
        fn fast_mode_0();
        fn fast_mode_1();
        fn save_mark(block: u32);
        fn save_now();
        fn stock_rest();
    }

    /// 顺序和 `stock::EDITS` 里的 entry 一致。
    #[repr(C)]
    pub struct Entries {
        magic: [u8; 4],
        command: unsafe extern "C" fn(),
        finish: unsafe extern "C" fn(),
        wake: unsafe extern "C" fn(),
        select: unsafe extern "C" fn(u32, u32),
    }
    #[used]
    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".entries")]
    static ENTRIES: Entries = Entries { magic: PAYLOAD_MAGIC, command, finish, wake, select };

    struct Board;
    impl trio::Board for Board {
        fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            masked(stock::MASK, || f(self))
        }
        /// 读位移都在被挡住的中断里，总会跑完才回到这里，所以总线不会正忙，写不会失败。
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
                save_mark(2);
                core::ptr::write_volatile(stock::SAVE_DELAY as *mut u16, 0);
                save_now();
            }
            peek(stock::DIRTY) & 1 == 0
        }
        fn reenter(&mut self) {
            poke(stock::CURRENT_MODE, 0xFF);
        }
        fn rest(&mut self) {
            unsafe { stock_rest() };
        }
    }

    unsafe extern "C" fn command() {
        if !answer(stock::REPORT, &mut Board) {
            unsafe { stock_command() };
        }
    }
    unsafe extern "C" fn finish() {
        unsafe { finish_a() };
        trio::replay(&mut Board);
    }
    unsafe extern "C" fn wake() {
        unsafe { stock_wake() };
        trio::replay(&mut Board);
    }

    unsafe extern "C" fn select(x: u32, y: u32) {
        if !trio::always_fast(Board.load(), peek(stock::LINK), peek(stock::THRESHOLD), peek(stock::BATTERY)) {
            return unsafe { stock_select(x, y) };
        }
        let (mode, enter) = match x.max(y) {
            0..7000 => (4, fast_mode_0 as unsafe extern "C" fn()),
            _ => (3, fast_mode_1 as _),
        };
        if peek(stock::CURRENT_MODE) != mode {
            unsafe { enter() };
            poke(stock::CURRENT_MODE, mode);
        }
    }
}
