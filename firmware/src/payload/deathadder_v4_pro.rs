//! 炼狱蝰蛇 V4 Pro：注入原厂镜像的载荷入口。
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
#[path = "common.rs"]
mod common;

#[cfg(target_os = "none")]
mod payload {
    use super::common::*;
    use vv4_firmware::{PAYLOAD_MAGIC, Slot, stock::deathadder_v4_pro as stock, trio::{self, Board as _}};

    unsafe extern "C" {
        fn sensor_write(reg: u32, val: u32) -> u32;
        fn sensor_read(reg: u32) -> u32;
        fn mutex_lock(mutex: u32, ticks: u64) -> i32;
        fn mutex_unlock(mutex: u32) -> i32;
        fn stock_command();
        fn finish_a();
        fn finish_b();
        fn stock_select(x: u32, y: u32);
        fn fast_mode_0();
        fn fast_mode_1();
        fn fast_mode_2();
        fn save_mark(block: u32);
        fn save_now();
        fn stock_rest();
    }

    /// 顺序和 `stock::EDITS` 里的 entry 一致。
    #[repr(C)]
    pub struct Entries {
        magic: [u8; 4],
        command: unsafe extern "C" fn(),
        finish: [unsafe extern "C" fn(); 2],
        wake: unsafe extern "C" fn(u32) -> i32,
        select: unsafe extern "C" fn(u32, u32),
        sync_write: unsafe extern "C" fn(u32, u32) -> u32,
    }
    #[used]
    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".entries")]
    static ENTRIES: Entries = Entries { magic: PAYLOAD_MAGIC, command, finish: [tail_a, tail_b], wake, select, sync_write };

    struct Board;
    impl trio::Board for Board {
        fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            unsafe { mutex_lock(stock::SENSOR_MUTEX, stock::MUTEX_TICKS) };
            let r = f(self);
            unsafe { mutex_unlock(stock::SENSOR_MUTEX) };
            r
        }
        fn write(&mut self, reg: u8, val: u8) -> bool {
            unsafe { sensor_write(reg.into(), val.into()) as u8 != 0 }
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
        if !answer(stock::REPORT, |len, args| trio::handle(len, args, &mut Board)) {
            unsafe { stock_command() };
        }
    }

    /// 传感器出错时，原厂会复位它，却不重配模式。这里把当前模式改掉，主循环下一圈就会重配；
    /// 平时是模式函数走到这里，调用它的代码随后会写上新模式。
    #[inline(never)]
    fn finish() {
        if trio::replay(&mut Board) {
            Board.reenter();
        }
    }
    unsafe extern "C" fn tail_a() {
        unsafe { finish_a() };
        finish();
    }
    unsafe extern "C" fn tail_b() {
        unsafe { finish_b() };
        finish();
    }

    /// 替换唤醒函数最后的解锁；这时已经上锁。
    unsafe extern "C" fn wake(mutex: u32) -> i32 {
        trio::replay(&mut Board);
        unsafe { mutex_unlock(mutex) }
    }

    unsafe extern "C" fn select(x: u32, y: u32) {
        let fast = trio::always_fast(Board.load(), peek(stock::LINK), peek(stock::THRESHOLD), peek(stock::BATTERY));
        if !fast || peek(stock::READY) == 0 {
            return unsafe { stock_select(x, y) };
        }
        let (mode, enter) = match x.max(y) {
            0..=4000 => (11, fast_mode_0 as unsafe extern "C" fn()),
            4001..=10000 => (12, fast_mode_1 as _),
            _ => (13, fast_mode_2 as _),
        };
        if peek(stock::CURRENT_MODE) != mode {
            unsafe { enter() };
            poke(stock::CURRENT_MODE, mode);
        }
    }

    /// 替换原厂打开帧同步的那次写；选中的是 bank 13，已经上锁。
    unsafe extern "C" fn sync_write(reg: u32, val: u32) -> u32 {
        unsafe { sensor_write(reg, trio::sync(Board.load(), val as u8).into()) }
    }
}
