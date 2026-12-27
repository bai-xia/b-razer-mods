//! 毒蝰 V4 Pro：注入原厂镜像的载荷入口。只在 thumbv7m-none-eabi 下有意义，宿主机编译时是空壳。
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod payload {
    use core::ffi::c_void;
    use core::ptr::{read_volatile, write_volatile};
    use vv4_firmware::{ARGS, Request, Sensor, Slot, apply, dispatch, handle, stock::viper_v4_pro as stock, sync};

    unsafe extern "C" {
        fn sensor_write(handle: *mut c_void, reg: u32, val: u32) -> i32;
        fn sensor_read(handle: *mut c_void, reg: u32, out: *mut u8) -> i32;
        fn sensor_wake();
        fn sensor_sleep();
        fn sched_lock();
        fn sched_unlock();
        fn sem_give(sem: *mut c_void);
        fn flash_save(block: u32, index: u32);
        fn flash_flush();
        fn stock_mode_a();
        fn stock_mode_b();
        fn stock_mode_c();
        fn stock_mode_d();
        /// 故意不定义：载荷里只要残留一条 panic 路径，链接就会失败。
        fn payload_must_not_panic() -> !;
    }

    /// 补丁器从载荷开头读这张表来定位各入口（顺序即 ABI）。
    #[repr(C)]
    pub struct Entries {
        magic: [u8; 4],
        command: unsafe extern "C" fn(*mut u8),
        mode_exit: unsafe extern "C" fn(),
        /// Mode B、C、D
        mode: [unsafe extern "C" fn(); 3],
        sync_write: unsafe extern "C" fn(*mut c_void, u32, u32) -> i32,
    }
    #[used]
    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".entries")]
    static ENTRIES: Entries = Entries {
        magic: vv4_firmware::PAYLOAD_MAGIC,
        command,
        mode_exit,
        mode: [mode::<1>, mode::<2>, mode::<3>],
        sync_write,
    };

    struct Spi(*mut c_void);

    impl Spi {
        fn get() -> Option<Self> {
            let handle = unsafe { read_volatile(stock::SENSOR_HANDLE as *const *mut c_void) };
            (!handle.is_null()).then_some(Self(handle))
        }
    }

    impl Sensor for Spi {
        #[inline(never)]
        fn write(&mut self, reg: u8, val: u8) -> bool {
            unsafe { sensor_write(self.0, reg.into(), val.into()) == 0 }
        }
        #[inline(never)]
        fn read(&mut self, reg: u8) -> Option<u8> {
            let mut out = 0;
            (unsafe { sensor_read(self.0, reg.into(), &mut out) } == 0).then_some(out)
        }
    }

    fn load_slot() -> Slot {
        let p = stock::SLOT_ADDR as *const u32;
        Slot::from_words(unsafe { [read_volatile(p), read_volatile(p.add(1))] })
    }

    fn store_slot(slot: Slot) -> bool {
        let p = stock::SLOT_ADDR as *mut u32;
        let [lo, hi] = slot.to_words();
        unsafe {
            write_volatile(p, lo);
            write_volatile(p.add(1), hi);
            flash_save(stock::SLOT_BLOCK, 0);
            flash_flush();
            read_volatile(stock::FLASH_DIRTY as *const u16) & 1 == 0
        }
    }

    struct Device;
    impl vv4_firmware::Device for Device {
        type Spi = Spi;
        fn with_sensor<R>(&mut self, f: impl FnOnce(&mut Spi) -> R) -> Option<R> {
            let mut spi = Spi::get()?;
            unsafe {
                sched_lock();
                sensor_wake();
            }
            let r = f(&mut spi);
            unsafe {
                sensor_sleep();
                sched_unlock();
            }
            Some(r)
        }
        fn load(&self) -> Slot {
            load_slot()
        }
        fn store(&mut self, slot: Slot) -> bool {
            store_slot(slot)
        }
        fn reenter(&mut self) {
            unsafe {
                write_volatile(stock::CURRENT_MODE as *mut u8, 0);
                sem_give(stock::LOOP_SEM as *mut c_void);
            }
        }
    }

    /// 由 cmd 0x8E 处理体改写成的 `mov r0, r4; bl command; pop {r4,r5,r6,pc}` 调用。
    /// `report` 指向 90 字节 HID 报文缓冲（status 在 +0，args 在 +8）。
    unsafe extern "C" fn command(report: *mut u8) {
        let req = Request {
            cmd: unsafe { read_volatile(report.add(7)) },
            len: unsafe { read_volatile(report.add(5)) },
            args: unsafe { &mut *report.add(8).cast::<[u8; ARGS]>() },
        };
        if let Err(status) = handle(req, &mut Device) {
            unsafe { write_volatile(report, status as u8) };
        }
    }

    /// 替换 Mode A..D 和空闲唤醒函数末尾的 `bl sensor_sleep`；此刻总线已唤醒。
    /// Mode 函数已经上了锁（锁可嵌套），唤醒函数没有。
    unsafe extern "C" fn mode_exit() {
        unsafe { sched_lock() };
        if let Some(mut spi) = Spi::get() {
            apply(&mut spi, load_slot());
        }
        unsafe {
            sensor_sleep();
            sched_unlock();
        }
    }

    /// 替换主循环里对 Mode B..D 的调用。
    unsafe extern "C" fn mode<const REQUESTED: u32>() {
        unsafe {
            match dispatch(REQUESTED, load_slot()) {
                0 => stock_mode_a(),
                1 => stock_mode_b(),
                2 => stock_mode_c(),
                _ => stock_mode_d(),
            }
        }
    }

    /// 替换 Mode A..D 打开帧同步的那几处 `bl sensor_write`；此刻总线已唤醒并上锁，选中的是 bank 24。
    unsafe extern "C" fn sync_write(handle: *mut c_void, reg: u32, val: u32) -> i32 {
        unsafe { sensor_write(handle, reg, sync(load_slot(), reg as u8, val as u8).into()) }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        unsafe { payload_must_not_panic() }
    }
}
