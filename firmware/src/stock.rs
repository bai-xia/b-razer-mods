// 原厂 v1.04.01_r1 Suit2.bin 的地址与特征值。build.rs 也会 include! 本文件，
// 链接脚本里的符号、载荷、补丁器共用这一份常量。
//
// 每个地址都用反汇编核对过。

/// 镜像文件偏移 0 对应的运行时地址。
pub const FLASH_BASE: u32 = 0x0801_C000;
/// MCUboot 头长度。
pub const HEADER_LEN: u32 = 0x200;
/// 原厂 MCUboot img_size。
pub const IMAGE_LEN: u32 = 0xC_95D8;
/// 载荷落点：原厂镜像末尾（覆盖旧 TLV）。
pub const PAYLOAD_ADDR: u32 = FLASH_BASE + HEADER_LEN + IMAGE_LEN;
/// 载荷上限：不越过下一个 4 KiB 页边界（0x080E6000）。
pub const PAYLOAD_MAX: u32 = 0x800;

/// `int sensor_write(handle, reg, val)`，返回 0 为成功。
pub const SENSOR_WRITE: u32 = 0x0807_9AE0;
/// `int sensor_read(handle, reg, u8 *out)`，返回 0 为成功；失败时不写 out。
pub const SENSOR_READ: u32 = 0x0807_9D0C;
/// 唤醒 SPI 总线，无参数。
pub const SENSOR_WAKE: u32 = 0x0807_9B5C;
/// 释放 SPI 总线，无参数。
pub const SENSOR_SLEEP: u32 = 0x0807_9C3C;
/// Zephyr `k_sched_lock()` / `k_sched_unlock()`：按线程计数，可嵌套，只能在线程上下文成对调用。
/// 调度线程（优先级 11）会抢占处理 HID 命令的工作队列（14）。原厂每个 Mode 函数都用这一对
/// 包住唤醒到释放之间的全部 SPI 操作，载荷照做，否则换到一半的 bank 会被别人改掉。
pub const SCHED_LOCK: u32 = 0x0809_0AB8;
pub const SCHED_UNLOCK: u32 = 0x0809_0B54;
/// Zephyr `k_sem_give()`。
pub const SEM_GIVE: u32 = 0x0808_F7C0;
/// 主循环 0x08052A50 等的信号量。每醒一次，就把当前模式和该用的模式比一遍，不同才调用模式函数。
/// 原厂的定时器和回报率切换都给它发信号。传感器休眠时它不比较，醒来后的那一轮再比。
pub const LOOP_SEM: u32 = 0x0400_442C;
/// u8 当前模式：Mode A..E = 0x14..0x18，开机时是 0。只有主循环读写它，清零就会重新进入模式。
pub const CURRENT_MODE: u32 = 0x0400_BDEE;
/// `void flash_save(block)`：只在 FLASH_DIRTY 里置位。主循环平时只有 A001 也脏时才落盘，
/// 所以单独用它保存 A102，马上断电会丢。
pub const FLASH_SAVE: u32 = 0x0805_5F24;
/// `void flash_flush()`：立即把脏块算好 CRC16 写入 Flash，成功才清脏位。
/// 原厂 HID 命令 FE:73 就是 flash_save(2) 后紧跟它，同一线程、同一块。
pub const FLASH_FLUSH: u32 = 0x0805_6184;
/// u16 脏位图；bit0 = Block_A102。
pub const FLASH_DIRTY: u32 = 0x0400_BC3C;
/// 传感器句柄指针。
pub const SENSOR_HANDLE: u32 = 0x0400_AA9C;
/// Block_A102（RAM 0x04008BB0，84 字节）+0x34：8 字节零引用区，出厂默认全 0。
pub const SLOT_ADDR: u32 = 0x0400_8BE4;
/// flash_save 的块号，对应 Block_A102。
pub const SLOT_BLOCK: u32 = 2;

/// 四个活动模式的入口，顺序 A(8K) B(4K) C(2K) D(1K)。Mode E（低电/充电，0x0807A888）故意不挂钩。
pub const MODE_ENTRY: [u32; 4] = [0x0807_9DE8, 0x0807_A09C, 0x0807_A340, 0x0807_A5E4];
/// 要替换的 `bl sensor_sleep`：Mode A..D 末尾，以及空闲唤醒函数 0x0807AC28 末尾。
/// 后者会无条件把 b0:40 bit7（禁用休息模式）置回 1，而且不会重新进入任何 Mode。
pub const MODE_EXIT_CALL: [u32; 5] = [0x0807_A080, 0x0807_A31E, 0x0807_A5C4, 0x0807_A868, 0x0807_AC54];
/// Mode A..D 打开帧同步的 `bl sensor_write`，每档依次是启动（b24:40=0x11）、对齐（b24:43=0x80）、锁定（b24:40=0x41）；
/// 最后一个是 Mode A 写 8K 分频（b24:41=0x11）的地方，只有这一档能换成 16K。
pub const SYNC_WRITE_CALL: [u32; 13] = [
    0x0807_9FF2, 0x0807_9FFC, 0x0807_A04E,
    0x0807_A2A0, 0x0807_A2AA, 0x0807_A2EC,
    0x0807_A544, 0x0807_A54E, 0x0807_A592,
    0x0807_A7E8, 0x0807_A7F2, 0x0807_A836,
    0x0807_A044,
];
/// (调用点, 模式下标)。Mode A 的两处（0x08052AA0、0x08052B00）不用挂：8K 不会再被改道。
pub const MODE_CALL: [(u32, usize); 4] = [
    (0x0805_2B38, 1),
    (0x0805_2B4E, 2),
    (0x0805_2B7C, 3),
    (0x0805_2BA8, 3),
];

/// Class 0x0B 读命令 TBH 表里 cmd 0x86 的表项（原值 0x001C = 不支持）。
pub const CMD86_TBH: u32 = 0x0805_55C6;
/// cmd 0x8E 的 12 字节处理体；0x86 借道于此，0x8E 的原有应答由载荷补回。
pub const CMD8E_BODY: u32 = 0x0805_56E2;
/// 固件版本号 4 字节 `01 04 01 00`。
pub const VERSION_ADDR: u32 = FLASH_BASE + 0xC_2125;
