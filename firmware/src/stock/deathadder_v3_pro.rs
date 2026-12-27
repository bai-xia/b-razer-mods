//! 炼狱蝰蛇 V3 Pro，鼠标固件 v2.02.00（nRF52840）。整个镜像都在内存里跑。
use super::{Edits, Hook, Jump::*};

/// `void sensor_write(u8 reg, u8 val)`，总线忙时直接丢掉，不报告。
pub const SENSOR_WRITE: u32 = 0x2002_21DC;
/// `u8 sensor_read(u8 reg)`
pub const SENSOR_READ: u32 = 0x2002_2174;
/// 处理 0B 类 HID 命令，没有参数。
pub const COMMAND: u32 = 0x2001_F8F0;
/// 打开休息模式
pub const REST: u32 = 0x2002_1A80;
/// 四个模式函数最后都走这里。
pub const FINISH: u32 = 0x2002_1AF6;
/// 睡醒后把 b0:40 bit7（禁用休息模式）置 1。
pub const WAKE: u32 = 0x2002_1AD8;
/// `void select(u32 dpi_x, u32 dpi_y)`，主循环约 1.3 秒调一次：该用的模式和 CURRENT_MODE 不同，就调模式函数再更新它。
pub const SELECT: u32 = 0x2001_2CA8;
/// 模式 4、3：插线时用，DPI 到 7000 换成后一个。
pub const FAST_MODE: [u32; 2] = [0x2001_238A, 0x2001_2090];
/// `void save_mark(u32 block)`、`void save_now()`
pub const SAVE_MARK: u32 = 0x2002_0D78;
pub const SAVE_NOW: u32 = 0x2002_03A4;

/// 90 字节 HID 报文
pub const REPORT: u32 = 0x2000_0594;
/// 传感器初始化时会写成 0xFF，逼 SELECT 重来。
pub const CURRENT_MODE: u32 = 0x2000_0305;
/// u8：1 无线 3 插线
pub const LINK: u32 = 0x2000_0050;
/// u8 低电量阈值和当前电量，都是 0..=255
pub const THRESHOLD: u32 = 0x2000_062B;
pub const BATTERY: u32 = 0x2000_00DE;
/// 全局设置块（0x2000061C，67 字节）+0x30：没有代码用到的 8 字节，出厂全 0。
pub const SLOT_ADDR: u32 = 0x2000_064C;
/// u8 脏位，存好后清掉；bit0 是全局设置块。
pub const DIRTY: u32 = 0x2000_0042;
/// u16 离存盘还差多久，不是 0 时 SAVE_NOW 什么都不做。
pub const SAVE_DELAY: u32 = 0x2000_004A;
/// 挡住读位移的中断（优先级 5），不挡 SPI 传完的中断（3）。
pub const MASK: u32 = 0xA0;

pub const EDITS: Edits = Edits {
    base: 0x2001_0000,
    payload: 0x2001_FC44,
    room: 708,
    head: [0x2D, 0xE9, 0xF8, 0x43, 0xA2, 0x4C, 0xA3, 0x48],
    factory: Some((0x2001_F5A2, [0x14, 0xD0], [0x00, 0xBF])),
    version: (0x2002_4226, [2, 2, 0, 0]),
    hooks: &[
        Hook { at: 0x2001_F5C8, kind: Call, to: COMMAND, entry: 0 },
        Hook { at: 0x2001_2CA2, kind: Tail, to: FINISH, entry: 1 },
        Hook { at: 0x2002_27BC, kind: Call, to: WAKE, entry: 2 },
        Hook { at: 0x2001_498A, kind: Call, to: SELECT, entry: 3 },
    ],
};
