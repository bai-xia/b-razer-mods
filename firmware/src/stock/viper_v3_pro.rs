//! 毒蝰 V3 Pro，鼠标固件 v1.14.00（nRF52840）。启动时把代码搬到内存里跑，下面是搬过去之后的地址，比 Flash 里高 0x2000A328。
use super::{Edits, Hook, Jump::*};

/// `u8 sensor_write(u8 reg, u8 val)`，返回 0 为成功。
pub const SENSOR_WRITE: u32 = 0x2003_0934;
/// `u8 sensor_read(u8 reg)`
pub const SENSOR_READ: u32 = 0x2003_08E8;
/// 处理 0B 类 HID 命令，没有参数。
pub const COMMAND: u32 = 0x2002_E97C;
/// 打开休息模式
pub const REST: u32 = 0x2003_063C;
/// 14 个模式函数和传感器复位最后都走这里：对称、不对称抬起高度各一个出口。
pub const FINISH: [u32; 2] = [0x2002_5C68, 0x2002_176C];
/// 睡醒后把 b0:40 bit7（禁用休息模式）置 1。
pub const WAKE: u32 = 0x2003_045C;
/// `void motion_sync(u32 on)`，写 b13:48。换连接方式时在模式函数之后调用，参数总是 1。
pub const MOTION_SYNC: u32 = 0x2003_04A0;
/// `void select(u32 dpi_x, u32 dpi_y)`，主循环每一拍都调：该用的模式和 CURRENT_MODE 不同，就调模式函数再更新它。
pub const SELECT: u32 = 0x2002_5820;
/// 模式 11、12、13：插线或 8000 Hz 时用，按 DPI 分。
pub const FAST_MODE: [u32; 3] = [0x2002_1EF2, 0x2002_235A, 0x2002_1AB0];
/// `void save_mark(u32 block)`、`void save_now()`
pub const SAVE_MARK: u32 = 0x2002_FC14;
pub const SAVE_NOW: u32 = 0x2002_F13C;

/// 90 字节 HID 报文
pub const REPORT: u32 = 0x2000_04B8;
pub const CURRENT_MODE: u32 = 0x2000_020A;
/// u8：1 无线 4 插线
pub const LINK: u32 = 0x2000_0044;
/// u8 低电量阈值和当前电量，都是 0..=255
pub const THRESHOLD: u32 = 0x2000_057F;
pub const BATTERY: u32 = 0x2000_00FA;
/// 全局设置块（0x20000574，62 字节）+0x34：没有代码用到的 8 字节，出厂全 0。
pub const SLOT_ADDR: u32 = 0x2000_05A8;
/// 它存盘后在 Flash 里的位置。存盘函数不报告失败，只能比对。
pub const SLOT_FLASH: u32 = 0x8_B034;
/// 挡住读位移的两个中断（优先级 4、5），不挡 SPI 传完的中断（3）。
pub const MASK: u32 = 0x80;

pub const EDITS: Edits = Edits {
    base: 0x2001_A328,
    payload: 0x2002_CF1C,
    room: 852,
    head: [0x2D, 0xE9, 0xF0, 0x47, 0xBF, 0x4C, 0xC0, 0x4E],
    factory: Some((0x2002_E640, [0x20, 0xD0], [0x00, 0xBF])),
    version: (0x2003_1B86, [1, 14, 0, 0]),
    hooks: &[
        Hook { at: 0x2002_E67E, kind: Call, to: COMMAND, entry: 0 },
        Hook { at: 0x2002_0E6A, kind: Tail, to: FINISH[0], entry: 1 },
        Hook { at: 0x2002_0E6E, kind: Tail, to: FINISH[1], entry: 2 },
        Hook { at: 0x2002_B928, kind: Call, to: WAKE, entry: 3 },
        Hook { at: 0x2002_63F0, kind: Call, to: SELECT, entry: 4 },
        Hook { at: 0x2002_5802, kind: Tail, to: MOTION_SYNC, entry: 5 },
    ],
};
