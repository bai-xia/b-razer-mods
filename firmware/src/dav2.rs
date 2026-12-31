//! 炼狱蝰蛇 V2 Pro 的逻辑。传感器和另外几款都不同，能改的只有休息模式、直线修正、扫描率和帧同步；
//! 没选的一律不碰，照原厂的来。命令格式不变。
use crate::{ACK, ARGS, Slot, Status, flag, op, trio::{self, Board, edit}};

/// 原厂手感对应的取值
pub const STOCK: Slot = Slot { magic: Slot::MAGIC, ..Slot::EMPTY };
/// 槽里出厂时的内容。没有标记，原厂也从来不读；关掉自定义设置时写回去。
pub const FACTORY: Slot = Slot { magic: 0x8C, flags: 0, deadzone: 0x8C, land_a: 0, land_b: 5, fps: 0, reserved: [0x75, 0] };
pub const FLAGS: u8 = flag::DISABLE_REST | flag::ANGLE_SNAP | flag::SCAN_16K | flag::SYNC_OFF;

fn on(slot: Slot, flag: u8) -> bool {
    slot.active() && slot.flags & flag != 0
}

/// 无线时要不要也用插线时的模式。低电量时原厂会换成省电的模式，那个不拦。
pub fn fast(slot: Slot) -> bool {
    on(slot, flag::SCAN_16K)
}

/// 重放存着的设置。扫描率不在这里，它靠选模式。
pub fn replay(dev: &mut impl Board) {
    let slot = dev.load();
    if on(slot, flag::DISABLE_REST) {
        edit(dev, 0, 0x40, 0x80, 0x80);
    }
    if on(slot, flag::ANGLE_SNAP) {
        edit(dev, 0, 0x56, 0xFF, 0x8D);
    }
    if on(slot, flag::SYNC_OFF) {
        edit(dev, 13, 0x48, 1, 0);
    }
}

/// 处理 0B:86。`Board::rest` 要把休息模式恢复成刚开机的样子，`Board::reenter` 要重配一遍模式再重放。
pub fn handle(len: u8, args: &mut [u8; ARGS], dev: &mut impl Board) -> Result<(), Status> {
    let [op, flags, rest @ ..] = *args;
    if op != op::STORE {
        return trio::handle(len, args, dev);
    }
    let slot = if flags == flag::CLEAR && len >= 2 {
        FACTORY
    } else if len >= 6 && flags & !FLAGS == 0 && rest[..4] == [0; 4] {
        Slot { flags, ..STOCK }
    } else {
        return Err(Status::Failed);
    };
    let old = dev.load();
    let saved = dev.store(slot);
    // 这两处原厂配模式时不会恢复
    if on(old, flag::ANGLE_SNAP) {
        edit(dev, 0, 0x56, 0xFF, 0x0D);
    }
    dev.rest();
    dev.reenter();
    if !saved {
        return Err(Status::Failed);
    }
    args[0] = ACK;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, vec, vec::Vec};

    struct Fake {
        regs: BTreeMap<(u8, u8), u8>,
        bank: u8,
        slot: Slot,
        flash_broken: bool,
    }
    impl Board for Fake {
        fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
            f(self)
        }
        fn write(&mut self, reg: u8, val: u8) -> bool {
            if reg == 0x7F { self.bank = val } else { self.regs.insert((self.bank, reg), val); }
            true
        }
        fn read(&mut self, reg: u8) -> u8 {
            self.regs[&(self.bank, reg)]
        }
        fn load(&self) -> Slot {
            self.slot
        }
        fn store(&mut self, slot: Slot) -> bool {
            self.slot = slot;
            !self.flash_broken
        }
        /// 原厂重配模式会写的，再重放
        fn reenter(&mut self) {
            self.regs.insert((13, 0x48), 0xDD);
            *self.regs.get_mut(&(0, 0x40)).unwrap() &= 0xFC;
            replay(self);
        }
        fn rest(&mut self) {
            *self.regs.get_mut(&(0, 0x40)).unwrap() |= 0x80;
        }
    }
    /// 睡过一次的样子：休息模式开着
    fn fake() -> Fake {
        Fake { regs: [((0, 0x40), 0), ((0, 0x56), 0x0D), ((13, 0x48), 0xDD)].into(), bank: 0, slot: FACTORY, flash_broken: false }
    }
    fn ask(dev: &mut Fake, len: u8, head: &[u8]) -> Result<[u8; 8], u8> {
        let mut args = [0; ARGS];
        args[..head.len()].copy_from_slice(head);
        handle(len, &mut args, dev).map(|()| args[..8].try_into().unwrap()).map_err(|s| s as u8)
    }

    #[test]
    fn store_replay_clear() {
        let mut f = fake();
        replay(&mut f);
        assert_eq!(f.regs, fake().regs); // 没有设置就不碰
        let regs = |f: &Fake| f.regs.values().copied().collect::<Vec<_>>(); // 休息、直线修正、帧同步
        for (flags, want) in [
            (0, [0x80, 0x0D, 0xDD]),
            (FLAGS, [0x80, 0x8D, 0xDC]),
            (flag::SYNC_OFF, [0x80, 0x0D, 0xDC]), // 关掉的那几项要恢复
            (flag::ANGLE_SNAP, [0x80, 0x8D, 0xDD]),
        ] {
            assert_eq!(ask(&mut f, 6, &[op::STORE, flags]).unwrap()[0], ACK);
            assert_eq!((f.slot, regs(&f)), (Slot { flags, ..STOCK }, want.to_vec()));
            assert_eq!(ask(&mut f, 7, &[op::LOAD]).unwrap()[..7], [ACK, Slot::MAGIC, flags, 0, 0, 0, 0]);
        }
        // 睡醒后原厂把休息模式留在打开的状态
        (f.slot.flags, f.regs) = (flag::DISABLE_REST, fake().regs);
        replay(&mut f);
        assert_eq!(regs(&f), [0x80, 0x0D, 0xDD]);
        f.slot.flags = flag::ANGLE_SNAP;
        assert!(ask(&mut f, 2, &[op::STORE, flag::CLEAR]).is_ok());
        assert_eq!((f.slot.to_words(), regs(&f)), ([0x008C_008C, 0x0075_0005], vec![0x80, 0x0D, 0xDD]));
        assert!(!fast(f.slot) && !fast(Slot { flags: FLAGS, ..FACTORY }) && fast(Slot { flags: flag::SCAN_16K, ..STOCK }));
        f.flash_broken = true;
        assert!(ask(&mut f, 6, &[op::STORE, 0]).is_err());
    }

    #[test]
    fn bad_requests_do_nothing() {
        for (len, head) in [
            (5, vec![op::STORE, 0]), (6, vec![op::STORE, flag::NO_DOWNSHIFT]), (6, vec![op::STORE, 0x20]), (1, vec![op::STORE, flag::CLEAR]),
            (6, vec![op::STORE, 0, 1]), (6, vec![op::STORE, 0, 0, 0, 0, 1]), (4, vec![op::WRITE, 0, 0x40, 0]),
        ] {
            let mut f = fake();
            assert!(ask(&mut f, len, &head).is_err(), "{head:?}");
            assert!(f.slot == FACTORY && f.regs == fake().regs);
        }
    }
}
