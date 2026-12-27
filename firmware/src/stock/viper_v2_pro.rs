//! 毒蝰 V2 Pro，鼠标固件 v2.01.01（nRF52840）。和炼狱蝰蛇 V3 Pro 是同一份源码，各地址的含义见那边。
//! 镜像在 Flash 0x26000，要改的都在开机时搬到内存 0x20020000 的那一段里，这里写的是搬过去之后的地址。
use super::{Edits, Hook, Jump::*};

pub const SENSOR_WRITE: u32 = 0x2002_D7F4;
pub const SENSOR_READ: u32 = 0x2002_D78C;
pub const COMMAND: u32 = 0x2002_B488;
pub const REST: u32 = 0x2002_D530;
pub const FINISH: u32 = 0x2002_D5A6;
pub const WAKE: u32 = 0x2002_D588;
pub const SELECT: u32 = 0x2002_2660;
pub const FAST_MODE: [u32; 2] = [0x2002_1DFA, 0x2002_1B40];
pub const SAVE_MARK: u32 = 0x2002_C874;
pub const SAVE_NOW: u32 = 0x2002_BF3C;

pub const REPORT: u32 = 0x2000_3594;
/// 和炼狱蝰蛇 V3 Pro 不同：传感器初始化时写成 1，不会逼 SELECT 重来。
pub const CURRENT_MODE: u32 = 0x2000_3305;
pub const LINK: u32 = 0x2000_3050;
pub const THRESHOLD: u32 = 0x2000_362B;
pub const BATTERY: u32 = 0x2000_30DE;
pub const SLOT_ADDR: u32 = 0x2000_364C;
pub const DIRTY: u32 = 0x2000_3042;
pub const SAVE_DELAY: u32 = 0x2000_304A;
pub const MASK: u32 = 0xA0;

pub const EDITS: Edits = Edits {
    base: 0x2001_A430,
    payload: 0x2002_B7DC,
    room: 708,
    head: [0x2D, 0xE9, 0xF8, 0x43, 0xA2, 0x4C, 0xA3, 0x48],
    factory: Some((0x2002_B13A, [0x14, 0xD0], [0x00, 0xBF])),
    version: (0x2002_EC16, [2, 1, 1, 0]),
    hooks: &[
        Hook { at: 0x2002_B160, kind: Call, to: COMMAND, entry: 0 },
        Hook { at: 0x2002_265A, kind: Tail, to: FINISH, entry: 1 },
        Hook { at: 0x2002_DD24, kind: Call, to: WAKE, entry: 2 },
        Hook { at: 0x2002_2E36, kind: Call, to: SELECT, entry: 3 },
        // 传感器初始化的最后一步，原本只是切回 bank 0。它前面刚把帧同步打开，要在这里再重放一遍
        Hook { at: 0x2002_D426, kind: Tail, to: SENSOR_WRITE, entry: 1 },
    ],
};
