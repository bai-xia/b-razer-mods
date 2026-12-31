//! 载荷的纯逻辑：命令解析、持久槽、传感器寄存器重放、模式重定向。
//! 不含任何地址访问，因此宿主机能直接单测；硬件访问都在 `payload/`。
//! 毒蝰 V4 Pro 的逻辑在这个文件，炼狱蝰蛇 V2 Pro 的在 `dav2.rs`，其余几款的在 `trio.rs`，命令格式都一样。
#![no_std]
#[cfg(test)]
extern crate std;

pub mod dav2;
pub mod stock;
pub mod trio;

/// 刷入后设备上报的版本，数字随便取，但要大于官方版本，第一段只能是一位数（更新器里只留了 7 个字符）。
pub const VERSION: [u8; 3] = [6, 94, 20];
/// 写在刷机包上的版本。官方更新器按字符串比较，只刷比设备更高的版本；比 `VERSION` 高，才能重刷和刷回原厂。
pub const PACKAGE_VERSION: [u8; 3] = [6, 94, 99];

pub const PAYLOAD_MAGIC: [u8; 4] = *b"VV4R";
/// 报文参数区长度（90 字节报文去掉头 8 字节、校验和与保留字节）。
pub const ARGS: usize = 80;
pub const ACK: u8 = 0xAA;

/// Class 0x0B cmd 0x86 的子命令。编号和已有的 V4 Pro 固件补丁一致，两边的工具都能读。
pub mod op {
    pub const WRITE: u8 = 1;
    pub const READ: u8 = 2;
    pub const STORE: u8 = 3;
    pub const LOAD: u8 = 4;
}

pub mod flag {
    pub const DISABLE_REST: u8 = 0x01;
    pub const ANGLE_SNAP: u8 = 0x02;
    /// 不在低速时降 CPI。就是 b5:44 的 bit 6，传感器上电默认是 1，原厂固件从不改它；清零才会降。
    pub const NO_DOWNSHIFT: u8 = 0x04;
    pub const SCAN_16K: u8 = 0x08;
    pub const SYNC_OFF: u8 = 0x10;
    pub const ALL: u8 = 0x1F;
    /// STORE 的特殊取值：清空持久槽。
    pub const CLEAR: u8 = 0xFF;
}

/// 板载 8 字节持久槽。字段顺序就是 Flash 布局，和已有的 V4 Pro 固件补丁一致，换着刷不会读错。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub magic: u8,
    pub flags: u8,
    pub deadzone: u8,
    pub land_a: u8,
    pub land_b: u8,
    /// 0=跟随回报率 2=4K 3=8K 4=16K；1 是历史遗留值，等同 0。
    pub fps: u8,
    pub reserved: [u8; 2],
}

impl Slot {
    pub const MAGIC: u8 = 0xA5;
    pub const EMPTY: Self = Self {
        magic: 0,
        flags: 0,
        deadzone: 0,
        land_a: 0,
        land_b: 0,
        fps: 0,
        reserved: [0; 2],
    };
    /// 毒蝰 V4 Pro 原厂手感对应的取值，清槽时用它把寄存器写回去。
    pub const STOCK: Self = Self {
        magic: Self::MAGIC,
        flags: flag::DISABLE_REST | flag::NO_DOWNSHIFT,
        deadzone: 0x28,
        land_a: 0x02,
        land_b: 0x20,
        fps: 0,
        reserved: [0; 2],
    };

    pub fn active(&self) -> bool {
        self.magic == Self::MAGIC
    }
    pub fn from_words([lo, hi]: [u32; 2]) -> Self {
        let [magic, flags, deadzone, land_a] = lo.to_le_bytes();
        let [land_b, fps, r0, r1] = hi.to_le_bytes();
        Self { magic, flags, deadzone, land_a, land_b, fps, reserved: [r0, r1] }
    }
    pub fn to_words(self) -> [u32; 2] {
        [
            u32::from_le_bytes([self.magic, self.flags, self.deadzone, self.land_a]),
            u32::from_le_bytes([self.land_b, self.fps, self.reserved[0], self.reserved[1]]),
        ]
    }
}

pub trait Sensor {
    /// 返回 false 表示 SPI 出错。
    fn write(&mut self, reg: u8, val: u8) -> bool;
    fn read(&mut self, reg: u8) -> Option<u8>;
}

pub trait Device {
    type Spi: Sensor;
    /// 在总线唤醒期间执行 `f`；传感器句柄还没就绪时返回 None。
    fn with_sensor<R>(&mut self, f: impl FnOnce(&mut Self::Spi) -> R) -> Option<R>;
    fn load(&self) -> Slot;
    /// 写入槽并立即落盘；返回 false 表示 Flash 没写成。
    fn store(&mut self, slot: Slot) -> bool;
    /// 让原厂主循环重新进入一次模式，扫描率和帧同步随之按槽里的设置重来。
    fn reenter(&mut self);
}

const BANK: u8 = 0x7F;
/// 原厂代码写过的最大 bank。
const BANK_MAX: u8 = 0x1F;

fn put(s: &mut impl Sensor, reg: u8, val: u8) -> Option<()> {
    s.write(reg, val).then_some(())
}

/// 读-改-写。读失败时放弃，不会把垃圾值写进传感器。
fn modify(s: &mut impl Sensor, reg: u8, mask: u8, bits: u8) -> Option<()> {
    let old = s.read(reg)?;
    put(s, reg, (old & !mask) | (bits & mask))
}

/// 把持久槽里的手感设置重放到传感器；扫描率和帧同步由 `dispatch` 和 `sync` 在进入模式时处理。要求总线已唤醒；无论成败都会切回 bank 0。
///
/// 任何一次写失败都立即停下：bank 切换失败后继续写，会写进错误的 bank。
pub fn apply(s: &mut impl Sensor, slot: Slot) -> bool {
    if !slot.active() {
        return true;
    }
    let done = replay(s, slot).is_some();
    s.write(BANK, 0) && done
}

fn replay(s: &mut impl Sensor, slot: Slot) -> Option<()> {
    let on = |f: u8| slot.flags & f != 0;
    let pick = |f: u8, v: u8| if on(f) { v } else { 0 };

    put(s, BANK, 0)?;
    modify(s, 0x40, 0x80, pick(flag::DISABLE_REST, 0x80))?;
    put(s, 0x56, pick(flag::ANGLE_SNAP, 0x0D))?;
    put(s, BANK, 5)?;
    modify(s, 0x44, 0x40, pick(flag::NO_DOWNSHIFT, 0x40))?;
    put(s, BANK, 6)?;
    modify(s, 0x6B, 0x3F, slot.deadzone)?;
    put(s, BANK, 12)?;
    put(s, 0x4D, slot.land_a)?;
    put(s, BANK, 24)?;
    put(s, 0x54, slot.land_b)
}

/// 原厂模式函数先在没有帧同步的状态下配好传感器，提交之后才另外打开它：启动、对齐 40 拍、写分频、锁定。
/// 这几步都是写 bank 24，这里决定每一步实际写什么：关帧同步就是从头不打开，16K 就是锁定前换掉 8K 的分频。
pub fn sync(slot: Slot, reg: u8, val: u8) -> u8 {
    let on = |f: u8| slot.active() && slot.flags & f != 0;
    match (reg, val) {
        (0x40 | 0x43, _) if on(flag::SYNC_OFF) => 0,
        (0x41, 0x11) if on(flag::SCAN_16K) => 0x10,
        _ => val,
    }
}

/// 保存后要不要马上重新进入模式：扫描率或帧同步变了就要。
/// 唯独把关着的帧同步开回来不要，等下次进入模式（重启，或无线下切换回报率）再生效。
fn needs_reenter(old: Slot, new: Slot) -> bool {
    let mode = |s: Slot| if s.active() { (s.fps, s.flags & (flag::SCAN_16K | flag::SYNC_OFF)) } else { (0, 0) };
    let off = |s| mode(s).1 & flag::SYNC_OFF != 0;
    mode(old) != mode(new) && (off(new) || !off(old))
}

/// 原厂主循环要进入模式 `requested`（0=8K 1=4K 2=2K 3=1K）时，实际该进哪个。
/// 只升不降：传感器帧率低于 USB 回报率会造成跳点。
pub fn dispatch(requested: u32, slot: Slot) -> u32 {
    match slot.fps {
        _ if !slot.active() => requested,
        2 if requested != 0 => 1,
        3 | 4 => 0,
        _ => requested,
    }
}

/// 写回报文 status 字节的错误码。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Failed = 3,
    Unsupported = 5,
}

pub struct Request<'a> {
    pub cmd: u8,
    pub len: u8,
    pub args: &'a mut [u8; ARGS],
}

pub fn handle(req: Request, dev: &mut impl Device) -> Result<(), Status> {
    let Request { cmd, len, args } = req;
    if cmd == 0x8E {
        // 0x86 借用了 0x8E 的处理体，这里补回原厂应答。
        args[..6].copy_from_slice(&[4, 0, 0, 0, 0x08, 0x12]);
        return Ok(());
    }
    match args[0] {
        op @ (op::WRITE | op::READ) => {
            let [_, bank, reg, val, ..] = *args;
            if len < 4 || bank > BANK_MAX || reg >= BANK {
                return Err(Status::Failed);
            }
            let done = dev
                .with_sensor(|s| {
                    let done = put(s, BANK, bank).and_then(|()| match op {
                        op::WRITE => put(s, reg, val).map(|()| val),
                        _ => s.read(reg),
                    });
                    done.filter(|_| s.write(BANK, 0))
                })
                .flatten();
            args[3] = done.ok_or(Status::Failed)?;
        }
        op::STORE => {
            let [_, flags, deadzone, land_a, land_b, fps, ..] = *args;
            let (slot, live) = if flags == flag::CLEAR && len >= 2 {
                (Slot::EMPTY, Slot::STOCK)
            } else {
                if len < 6 || flags & !flag::ALL != 0 || deadzone > 0x3F || fps > 4 {
                    return Err(Status::Failed);
                }
                let magic = Slot::MAGIC;
                let slot = Slot { magic, flags, deadzone, land_a, land_b, fps, reserved: [0; 2] };
                (slot, slot)
            };
            let old = dev.load();
            let saved = dev.store(slot);
            // 寄存器没写成不算失败：槽已保存，下次进入模式时会重放。
            dev.with_sensor(|s| apply(s, live));
            if needs_reenter(old, slot) {
                dev.reenter();
            }
            if !saved {
                return Err(Status::Failed);
            }
        }
        op::LOAD => {
            let s = dev.load();
            args[1..7].copy_from_slice(&[s.magic, s.flags, s.deadzone, s.land_a, s.land_b, s.fps]);
        }
        _ => return Err(Status::Unsupported),
    }
    args[0] = ACK;
    Ok(())
}

#[cfg(test)]
mod tests;
