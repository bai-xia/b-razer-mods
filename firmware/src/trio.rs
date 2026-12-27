//! 毒蝰 V2 Pro、毒蝰 V3 Pro、炼狱蝰蛇 V3 Pro、炼狱蝰蛇 V4 Pro 共用的逻辑。
//! 这几款的传感器寄存器一样，和毒蝰 V4 Pro 不同：没有依据说明直线修正和降 CPI 怎么开关，所以不碰；
//! 原厂会按模式改落地平滑，所以只能选“跟随原厂”或固定一个值。
//! 载荷要塞进七八百字节，写法处处迁就体积。
use crate::{ACK, ARGS, BANK, BANK_MAX, Slot, Status, flag, op};

/// 落地平滑跟随原厂
pub const FOLLOW: u8 = 0xFF;
/// 落地平滑关到最低，也是原厂在 DPI 不超过 4000 时用的值
pub const NO_SMOOTHING: u8 = 0x02;

/// 原厂手感对应的取值
pub const STOCK: Slot = Slot {
    magic: Slot::MAGIC,
    flags: flag::DISABLE_REST,
    deadzone: 0x20,
    land_a: FOLLOW,
    land_b: FOLLOW,
    fps: 0,
    reserved: [0; 2],
};

pub trait Board {
    /// 执行 `f` 期间不让读位移的代码碰传感器，否则它会读错 bank。
    fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R;
    /// 返回 false 表示没写成。
    fn write(&mut self, reg: u8, val: u8) -> bool;
    fn read(&mut self, reg: u8) -> u8;
    fn load(&self) -> Slot;
    /// 写入槽并立即落盘；返回 false 表示 Flash 没写成。
    fn store(&mut self, slot: Slot) -> bool;
    /// 让原厂主循环重配一遍模式。
    fn reenter(&mut self);
    /// 原厂打开休息模式的函数：清掉 b0:40 最高位，再写好进入休息的时间（b0:77 到 7C）。
    fn rest(&mut self);
}

/// 把 `bank` 里一个寄存器的 `mask` 那几位改成 `bits`，返回改之前的值；`mask` 是 0 就只读。最后总是切回 bank 0。
#[inline(never)]
pub(crate) fn edit(dev: &mut impl Board, bank: u8, reg: u8, mask: u8, bits: u8) -> u8 {
    dev.guard(|d| {
        let mut old = 0;
        if d.write(BANK, bank) {
            old = d.read(reg);
            if mask != 0 {
                d.write(reg, old & !mask | bits);
            }
        }
        d.write(BANK, 0);
        old
    })
}

/// 把槽里的设置写进传感器。扫描率不在这里，它靠选模式，见 `always_fast`。
#[inline(never)]
fn apply(dev: &mut impl Board, words: u64) {
    let slot = unpack(words);
    if slot.flags & flag::DISABLE_REST != 0 {
        edit(dev, 0, 0x40, 0x80, 0x80);
    } else {
        dev.guard(|d| d.rest());
    }
    edit(dev, 6, 0x6B, 0x3F, slot.deadzone);
    edit(dev, 13, 0x48, 0xFF, sync(slot, 0xFD));
    if slot.land_a != FOLLOW {
        edit(dev, 12, 0x4D, 0xFF, slot.land_a);
        edit(dev, 24, 0x54, 0xFF, slot.land_b);
    }
}

/// 重放存着的设置；返回 false 表示没有设置，什么都没动。
#[inline(never)]
pub fn replay(dev: &mut impl Board) -> bool {
    let slot = dev.load();
    if slot.active() {
        apply(dev, pack(slot));
    }
    slot.active()
}

// 拼成一个整数，传参时才走寄存器
fn pack(s: Slot) -> u64 {
    let [lo, hi] = s.to_words();
    u64::from(hi) << 32 | u64::from(lo)
}
fn unpack(v: u64) -> Slot {
    Slot::from_words([v as u32, (v >> 32) as u32])
}

/// 原厂往 b13:48 写 `val` 打开帧同步时，实际该写什么。原厂关它时写 0xFC，只差最低位。
pub fn sync(slot: Slot, val: u8) -> u8 {
    if slot.active() && slot.flags & flag::SYNC_OFF != 0 { val & !1 } else { val }
}

/// 无线时要不要也进插线时的高速模式。插线时原厂自己会进；电量低于阈值时让原厂进低电量模式。
pub fn always_fast(slot: Slot, link: u8, threshold: u8, battery: u8) -> bool {
    slot.active() && slot.flags & flag::SCAN_16K != 0 && link == 1 && threshold != 0xFF && threshold <= battery
}

/// 处理 0B:86。`len` 是报文写明的参数长度。
#[inline(always)]
pub fn handle(len: u8, args: &mut [u8; ARGS], dev: &mut impl Board) -> Result<(), Status> {
    match args[0] {
        op::READ => {
            let [_, bank, reg, ..] = *args;
            if len < 4 || bank > BANK_MAX || reg >= BANK {
                return Err(Status::Failed);
            }
            args[3] = edit(dev, bank, reg, 0, 0);
        }
        op::STORE => {
            let [_, flags, deadzone, land_a, land_b, fps, ..] = *args;
            let (slot, live) = if flags == flag::CLEAR && len >= 2 {
                (Slot::EMPTY, STOCK)
            } else {
                // 扫描率只看标志位，fps 必须是 0
                if len < 6 || flags & !flag::ALL != 0 || deadzone > 0x3F || fps != 0 {
                    return Err(Status::Failed);
                }
                let slot = Slot { magic: Slot::MAGIC, flags, deadzone, land_a, land_b, ..Slot::EMPTY };
                (slot, slot)
            };
            let saved = dev.store(slot);
            // 先写原厂模式函数不会恢复的寄存器，再重配一遍模式：原厂的落地平滑只有重配才回得来。
            apply(dev, pack(live));
            dev.reenter();
            if !saved {
                return Err(Status::Failed);
            }
        }
        op::LOAD => {
            let [lo, hi] = dev.load().to_words();
            args[1..5].copy_from_slice(&lo.to_le_bytes());
            args[5..7].copy_from_slice(&(hi as u16).to_le_bytes());
        }
        _ => return Err(Status::Unsupported),
    }
    args[0] = ACK;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, vec, vec::Vec};

    #[derive(Default)]
    struct Fake {
        regs: HashMap<(u8, u8), u8>,
        bank: u8,
        log: Vec<(char, u8, u8, u8)>, // (操作, bank, 寄存器, 值)；重配模式记成 ('m', 0, 0, 0)
        guarded: bool,
        stuck: bool, // 切不动 bank
        slot: Slot,
        flash_broken: bool,
    }
    impl Board for Fake {
        fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            assert!(!self.guarded);
            self.guarded = true;
            let r = f(self);
            self.guarded = false;
            assert_eq!(self.bank, 0);
            r
        }
        fn write(&mut self, reg: u8, val: u8) -> bool {
            assert!(self.guarded);
            self.log.push(('w', self.bank, reg, val));
            if reg != BANK {
                self.regs.insert((self.bank, reg), val);
            } else if self.stuck && val != 0 {
                return false;
            } else {
                self.bank = val;
            }
            true
        }
        fn read(&mut self, reg: u8) -> u8 {
            assert!(self.guarded);
            let v = self.regs.get(&(self.bank, reg)).copied().unwrap_or(0);
            self.log.push(('r', self.bank, reg, v));
            v
        }
        fn load(&self) -> Slot {
            self.slot
        }
        fn store(&mut self, slot: Slot) -> bool {
            self.slot = slot;
            !self.flash_broken
        }
        fn reenter(&mut self) {
            self.log.push(('m', 0, 0, 0));
        }
        fn rest(&mut self) {
            assert!(self.guarded && self.bank == 0);
            *self.regs.get_mut(&(0, 0x40)).unwrap() &= 0x7F;
            self.log.push(('z', 0, 0, 0));
        }
    }
    fn fake(slot: Slot) -> Fake {
        Fake { regs: [((0, 0x40), 0x83), ((6, 0x6B), 0xE0), ((13, 0x48), 0xFD)].into(), slot, ..Default::default() }
    }
    fn ask(dev: &mut Fake, len: u8, head: &[u8]) -> Result<[u8; 8], Status> {
        let mut args = [0; ARGS];
        args[..head.len()].copy_from_slice(head);
        handle(len, &mut args, dev).map(|()| args[..8].try_into().unwrap())
    }
    const TUNED: Slot = Slot { flags: flag::SYNC_OFF, deadzone: 0x11, land_a: 2, land_b: 2, ..STOCK };

    #[test]
    fn replay_trace() {
        let mut f = fake(Slot::EMPTY);
        assert!(!replay(&mut f) && f.log.is_empty());
        let mut f = fake(TUNED);
        assert!(replay(&mut f));
        let head = vec![
            ('z', 0, 0, 0),
            ('w', 0, 0x7F, 6), ('r', 6, 0x6B, 0xE0), ('w', 6, 0x6B, 0xD1), ('w', 6, 0x7F, 0),
            ('w', 0, 0x7F, 13), ('r', 13, 0x48, 0xFD), ('w', 13, 0x48, 0xFC), ('w', 13, 0x7F, 0),
        ];
        assert_eq!(f.log[..9], head);
        assert_eq!(f.log[9..], [
            ('w', 0, 0x7F, 12), ('r', 12, 0x4D, 0), ('w', 12, 0x4D, 2), ('w', 12, 0x7F, 0),
            ('w', 0, 0x7F, 24), ('r', 24, 0x54, 0), ('w', 24, 0x54, 2), ('w', 24, 0x7F, 0),
        ]);
        // 跟随原厂就不碰落地平滑
        let mut f = fake(STOCK);
        replay(&mut f);
        assert_eq!(f.log.len(), 12);
        assert_eq!((f.regs[&(0, 0x40)], f.regs[&(6, 0x6B)], f.regs[&(13, 0x48)]), (0x83, 0xE0, 0xFD));
    }

    /// 切不过去就什么都不写，否则会写到别的 bank 里
    #[test]
    fn failed_bank_switch_writes_nothing() {
        let mut f = fake(TUNED);
        f.stuck = true;
        replay(&mut f);
        assert_eq!((f.regs[&(0, 0x40)], f.regs[&(6, 0x6B)], f.regs[&(13, 0x48)]), (0x03, 0xE0, 0xFD));
        assert!(f.log.iter().all(|w| w.0 == 'z' || w.0 == 'w' && w.2 == BANK));
    }

    #[test]
    fn store_load_clear() {
        let mut f = fake(Slot::EMPTY);
        assert_eq!(ask(&mut f, 6, &[op::STORE, flag::SYNC_OFF, 0x11, 2, 2, 0]).unwrap()[0], ACK);
        assert_eq!((f.slot, f.log.last()), (TUNED, Some(&('m', 0, 0, 0))));
        assert_eq!(ask(&mut f, 7, &[op::LOAD]).unwrap()[..7], [ACK, Slot::MAGIC, flag::SYNC_OFF, 0x11, 2, 2, 0]);
        assert_eq!(ask(&mut f, 4, &[op::READ, 6, 0x6B]).unwrap()[3], 0xD1);
        // 关掉：寄存器回到原厂的值，落地平滑靠重配模式
        ask(&mut f, 2, &[op::STORE, flag::CLEAR]).unwrap();
        assert_eq!((f.slot, f.log.last()), (Slot::EMPTY, Some(&('m', 0, 0, 0))));
        assert_eq!((f.regs[&(0, 0x40)], f.regs[&(6, 0x6B)], f.regs[&(13, 0x48)]), (0x83, 0xE0, 0xFD));
        f.flash_broken = true;
        assert!(ask(&mut f, 6, &[op::STORE, 0, 0, 2, 2, 0]).is_err());
    }

    #[test]
    fn bad_requests_do_nothing() {
        for (len, head, status) in [
            (5, vec![op::STORE, 0, 0, 2, 2, 0], Status::Failed),
            (6, vec![op::STORE, 0x80, 0, 2, 2, 0], Status::Failed),
            (6, vec![op::STORE, 0, 0x40, 2, 2, 0], Status::Failed),
            (6, vec![op::STORE, 0, 0, 2, 2, 3], Status::Failed),
            (3, vec![op::READ, 0, 0x40], Status::Failed),
            (4, vec![op::READ, BANK_MAX + 1, 0x40], Status::Failed),
            (4, vec![op::READ, 0, BANK], Status::Failed),
            (4, vec![op::WRITE, 0, 0x40, 0], Status::Unsupported),
            (1, vec![0], Status::Unsupported),
        ] {
            let mut f = fake(TUNED);
            assert_eq!(ask(&mut f, len, &head).map_err(|s| s as u8), Err(status as u8), "{head:?}");
            assert!(f.log.is_empty() && f.slot == TUNED);
        }
    }

    #[test]
    fn fast_only_when_it_should() {
        let fast = Slot { flags: flag::SCAN_16K, ..STOCK };
        for (slot, link, threshold, battery, want) in [
            (fast, 1, 77, 200, true), (fast, 1, 77, 77, true), (fast, 1, 0, 0, true),
            (fast, 1, 77, 76, false), (fast, 1, 0xFF, 0xFF, false), // 阈值拉满就是一直低电量模式
            (fast, 4, 77, 200, false), (fast, 0, 77, 200, false),
            (STOCK, 1, 77, 200, false), (Slot { magic: 0, ..fast }, 1, 77, 200, false),
        ] {
            assert_eq!(always_fast(slot, link, threshold, battery), want, "{slot:?} {link} {threshold} {battery}");
        }
        assert_eq!([(TUNED, 0xFD), (TUNED, 0xFC), (STOCK, 0xFD), (Slot::EMPTY, 0xFD)].map(|(s, v)| sync(s, v)), [0xFC, 0xFC, 0xFD, 0xFD]);
    }
}
