//! 炼狱蝰蛇 V4 Pro，鼠标固件 v1.21.00 的射频核镜像（nRF54H20）。代码大多原地执行，少数搬到 0x23020000 之后。
use super::{Edits, Hook, Jump::*};

/// `u8 sensor_write(u8 reg, u8 val)`，返回非 0 为成功。
pub const SENSOR_WRITE: u32 = 0x0E09_77F8;
/// `u8 sensor_read(u8 reg)`
pub const SENSOR_READ: u32 = 0x0E09_77A8;
/// Zephyr `k_mutex_lock(mutex, u64 ticks)` / `k_mutex_unlock(mutex)`，同一线程可以重复上锁。
/// 读位移的工作队列会抢占主循环，拿不到锁就跳过这一次。
pub const MUTEX_LOCK: u32 = 0x0E09_4D84;
pub const MUTEX_UNLOCK: u32 = 0x0E09_4E80;
pub const SENSOR_MUTEX: u32 = 0x2300_67C8;
/// 原厂上锁时等的拍数，5 毫秒
pub const MUTEX_TICKS: u64 = 0x9D;
/// 处理 0B 类 HID 命令，没有参数。
pub const COMMAND: u32 = 0x0E07_C4C4;
/// 打开休息模式
pub const REST: u32 = 0x0E08_49AC;
/// 14 个模式函数和传感器复位最后都走这里：对称、不对称抬起高度各一个出口。这时已经上锁。
pub const FINISH: [u32; 2] = [0x0E08_06C4, 0x0E08_0724];
/// `void select(u32 dpi_x, u32 dpi_y)`，主循环每圈都调：该用的模式和 CURRENT_MODE 不同，就调模式函数再更新它。
pub const SELECT: u32 = 0x0E08_47C0;
/// 模式 11、12、13：插线或 8000 Hz 时用，按 DPI 分。
pub const FAST_MODE: [u32; 3] = [0x0E08_3920, 0x0E08_3D84, 0x0E08_41E8];
/// `void save_mark(u32 block)`、`void save_now()`
pub const SAVE_MARK: u32 = 0x0E07_D638;
pub const SAVE_NOW: u32 = 0x0E07_D71C;

/// 90 字节 HID 报文
pub const REPORT: u32 = 0x2300_3F3C;
pub const CURRENT_MODE: u32 = 0x2300_7818;
/// u8：传感器配置好了才是 1，SELECT 在这之前什么都不做。
pub const READY: u32 = 0x2300_7806;
/// u8：1 无线 4 插线
pub const LINK: u32 = 0x2300_777B;
/// u8 低电量阈值和当前电量，都是 0..=255
pub const THRESHOLD: u32 = 0x2300_49A3;
pub const BATTERY: u32 = 0x2300_778B;
/// 设置块 A002（0x23004998，84 字节）+0x34：没有代码用到的 8 字节，出厂全 0。
pub const SLOT_ADDR: u32 = 0x2300_49CC;
/// u8 脏位，存好后清掉；bit0 是 A002。
pub const DIRTY: u32 = 0x2300_777E;

pub const EDITS: Edits = Edits {
    base: 0x0E06_C000,
    payload: 0x0E07_CDDC,
    room: 1312,
    head: [0x70, 0xB5, 0x6E, 0x4C, 0x82, 0xB0, 0xE3, 0x79],
    factory: Some((0x0E07_D35A, [0x16, 0xD1], [0x16, 0xE0])),
    version: (0x0E09_9208, [1, 21, 0, 0]),
    hooks: &[
        Hook { at: 0x0E07_D3B4, kind: Call, to: COMMAND, entry: 0 },
        Hook { at: 0x0E08_084A, kind: Tail, to: FINISH[0], entry: 1 },
        Hook { at: 0x0E08_0850, kind: Tail, to: FINISH[1], entry: 2 },
        // 醒来后把 b0:40 bit7 置 1 的函数，最后尾跳去解锁
        Hook { at: 0x0E08_49A4, kind: Tail, to: MUTEX_UNLOCK, entry: 3 },
        Hook { at: 0x0E07_8DE0, kind: Pointer, to: SELECT, entry: 4 },
        // 换连接方式时在模式函数之后打开帧同步：b13:48 = 0xFD
        Hook { at: 0x0E08_0492, kind: Call, to: SENSOR_WRITE, entry: 5 },
    ],
};
