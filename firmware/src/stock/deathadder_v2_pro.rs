//! 炼狱蝰蛇 V2 Pro，鼠标固件 v2.05.01（nRF52840）。代码直接在 Flash 里跑。
use super::{Edits, Hook, Jump::*};

/// `void sensor_write(u8 reg, u8 val)`、`u8 sensor_read(u8 reg)`。
/// 靠 SPI 中断传完，不能在关中断时调用。所有中断都不碰传感器，不用防着读位移。
pub const SENSOR_WRITE: u32 = 0x5_07E4;
pub const SENSOR_READ: u32 = 0x5_0790;
/// 处理 0B 类 HID 命令，没有参数。
pub const COMMAND: u32 = 0x4_9A60;
/// 按连接方式调下面三个模式函数之一或蓝牙的，再打开帧同步（蓝牙下关）。
pub const SELECT: u32 = 0x2_8DBC;
/// 模式函数：插线、无线。低电量的那个不用管。
pub const FAST_MODE: u32 = 0x2_8A88;
pub const NORMAL_MODE: u32 = 0x2_8B3C;
/// 打开休息模式。睡前会调。
pub const REST: u32 = 0x4_E4D0;
/// 打开 SPI。睡醒后会调，只能调一次。
pub const WAKE: u32 = 0x2_894C;
/// `void save_mark(u32 kind, u32 index)`、`void save_now()`
pub const SAVE_MARK: u32 = 0x4_C85C;
pub const SAVE_NOW: u32 = 0x4_A738;

/// 90 字节 HID 报文
pub const REPORT: u32 = 0x2000_3B64;
/// 现在的模式：3 插线 1 无线 0 低电量 2 蓝牙。无线改用插线的模式后仍是 1。
pub const CURRENT_MODE: u32 = 0x2000_35BF;
/// u8：不是 0 就在开机时打开休息模式。出厂是 0。
pub const REST_AT_BOOT: u32 = 0x2000_3176;
/// 全局设置块（0x20003C18，34 字节）+0x14：没有代码用到的 8 字节。
pub const SLOT_ADDR: u32 = 0x2000_3C2C;
/// u8 脏位，存好后清掉；bit0 是全局设置块。
pub const DIRTY: u32 = 0x2000_3059;
/// u16 离存盘还差多久，不是 0 时 SAVE_NOW 什么都不做。
pub const SAVE_DELAY: u32 = 0x2000_305A;

pub const EDITS: Edits = Edits {
    base: 0x2_6000,
    // 蓝牙协议栈的 21 条日志文字，只有地址被用到，从来没人读内容
    payload: 0x5_5018,
    room: 1976,
    head: *b"PM_EVT_C",
    factory: None,
    version: (0x5_3F90, [2, 5, 1, 0]),
    hooks: &[
        Hook { at: 0x4_94CA, kind: Call, to: COMMAND, entry: 0 },
        // 传感器初始化；插拔 USB、换连接
        Hook { at: 0x4_E434, kind: Call, to: SELECT, entry: 1 },
        Hook { at: 0x3_C58C, kind: Call, to: SELECT, entry: 1 },
        // SELECT 里；低电量阈值是 0；电量恢复
        Hook { at: 0x2_8DF2, kind: Call, to: NORMAL_MODE, entry: 2 },
        Hook { at: 0x2_BF10, kind: Call, to: NORMAL_MODE, entry: 2 },
        Hook { at: 0x2_BF5E, kind: Call, to: NORMAL_MODE, entry: 2 },
        Hook { at: 0x3_C636, kind: Call, to: REST, entry: 3 },
        Hook { at: 0x3_C9F8, kind: Call, to: WAKE, entry: 4 },
    ],
};
