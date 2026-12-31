//! 期望值是逐条写死的事务顺序，不是由被测代码推出来的。
use super::*;
use std::{collections::HashMap, vec, vec::Vec};

#[derive(Default)]
struct Fake {
    regs: HashMap<(u8, u8), u8>,
    bank: u8,
    log: Vec<(char, u8, u8, u8)>, // (操作, bank, reg, 值)
    fail_at: Option<usize>,
    slot: Slot,
    offline: bool,
    flash_broken: bool,
    reentered: Vec<Slot>, // 每次重新进入模式时槽里的内容
}

impl Sensor for Fake {
    fn write(&mut self, reg: u8, val: u8) -> bool {
        if self.fail_at == Some(self.log.len()) {
            self.fail_at = None;
            return false;
        }
        self.log.push(('w', self.bank, reg, val));
        if reg == 0x7F { self.bank = val } else { self.regs.insert((self.bank, reg), val); }
        true
    }
    fn read(&mut self, reg: u8) -> Option<u8> {
        if self.fail_at == Some(self.log.len()) {
            self.fail_at = None;
            return None;
        }
        let v = self.regs.get(&(self.bank, reg)).copied().unwrap_or(0);
        self.log.push(('r', self.bank, reg, v));
        Some(v)
    }
}
impl Device for Fake {
    type Spi = Self;
    fn with_sensor<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        (!self.offline).then(|| f(self))
    }
    fn load(&self) -> Slot { self.slot }
    fn store(&mut self, slot: Slot) -> bool {
        self.slot = slot;
        !self.flash_broken
    }
    fn reenter(&mut self) { self.reentered.push(self.slot) }
}

/// 原厂 Mode A 结束时的寄存器
fn after_mode() -> Fake {
    let mut f = Fake::default();
    f.regs.extend([
        ((0, 0x40), 0x83), ((0, 0x56), 0), ((5, 0x44), 0x44), ((6, 0x6B), 0xE8),
        ((6, 0x57), 0x64), ((6, 0x53), 2), ((12, 0x4D), 2), ((24, 0x54), 0x20),
        ((24, 0x40), 0x41), ((24, 0x41), 0x11), ((24, 0x46), 0x80), ((7, 0x40), 0x40),
    ]);
    f
}
fn slot(flags: u8, fps: u8) -> Slot {
    Slot { magic: 0xA5, flags, deadzone: 0x20, land_a: 2, land_b: 4, fps, reserved: [0; 2] }
}
/// (b24:40, b24:41, b24:46, b6:57, b6:53)
fn live(f: &Fake) -> [u8; 5] {
    [(24, 0x40), (24, 0x41), (24, 0x46), (6, 0x57), (6, 0x53)].map(|k| f.regs[&k])
}

#[test]
fn inactive_slot_touches_nothing() {
    let mut f = after_mode();
    assert!(apply(&mut f, Slot::EMPTY));
    assert!(f.log.is_empty());
}

#[test]
fn replay_trace() {
    let mut f = after_mode();
    assert!(apply(&mut f, slot(flag::ALL & !flag::NO_DOWNSHIFT, 0)));
    // 帧同步和 16K 不在这里处理，bank 24 的 0x40、0x41 一次都不碰
    assert_eq!(f.log, vec![
        ('w', 0, 0x7F, 0), ('r', 0, 0x40, 0x83), ('w', 0, 0x40, 0x83), ('w', 0, 0x56, 0x0D),
        ('w', 0, 0x7F, 5), ('r', 5, 0x44, 0x44), ('w', 5, 0x44, 0x04),
        ('w', 5, 0x7F, 6), ('r', 6, 0x6B, 0xE8), ('w', 6, 0x6B, 0xE0),
        ('w', 6, 0x7F, 12), ('w', 12, 0x4D, 2),
        ('w', 12, 0x7F, 24), ('w', 24, 0x54, 4), ('w', 24, 0x7F, 0),
    ]);
}

/// 原厂打开帧同步的五次写，逐档核对实际写进去的值
#[test]
fn sync_steps() {
    let (off, fast) = (flag::SYNC_OFF, flag::SCAN_16K);
    for div in 0x11..=0x14 {
        let steps = [(0x40, 0x11), (0x43, 0x80), (0x43, 0), (0x41, div), (0x40, 0x41)];
        let got = |s: Slot| steps.map(|(reg, val)| sync(s, reg, val));
        let fast_div = if div == 0x11 { 0x10 } else { div }; // 只有 8K 档能升到 16K
        assert_eq!(got(slot(0, 4)), [0x11, 0x80, 0, div, 0x41]);
        assert_eq!(got(slot(fast, 0)), [0x11, 0x80, 0, fast_div, 0x41]);
        assert_eq!(got(slot(off, 0)), [0, 0, 0, div, 0]);
        assert_eq!(got(slot(off | fast, 0)), [0, 0, 0, fast_div, 0]);
        // 空槽里就算残留了标志也按原厂来
        assert_eq!(got(Slot { magic: 0, ..slot(flag::ALL, 0) }), [0x11, 0x80, 0, div, 0x41]);
    }
}

/// 保存后要不要马上重新进入模式：(原来的, 新的, 要不要)，都是 (标志, fps)
#[test]
fn reenter_when_needed() {
    let (off, fast) = (flag::SYNC_OFF, flag::SCAN_16K);
    let feel = flag::DISABLE_REST | flag::ANGLE_SNAP | flag::NO_DOWNSHIFT;
    for (old, new, want) in [
        ((0, 0), (off, 0), true),               // 关帧同步
        ((off, 0), (off | fast, 4), true),      // 帧同步关着，换扫描率
        ((0, 0), (fast, 4), true),              // 帧同步开着，换扫描率
        ((fast, 4), (0, 3), true),
        ((0, 0), (0, 2), true),
        ((off, 0), (0, 0), false),              // 开回帧同步要等重启
        ((off | fast, 4), (fast, 4), false),
        ((off, 0), (flag::CLEAR, 0), false),
        ((fast, 4), (flag::CLEAR, 0), true),
        ((0, 0), (feel, 0), false),             // 只改手感
        ((off | fast, 4), (off | fast | feel, 4), false),
        ((0, 0), (flag::CLEAR, 0), false),
    ] {
        let mut f = after_mode();
        f.slot = slot(old.0, old.1);
        assert_eq!(call(&mut f, 0x86, 6, &[3, new.0, 1, 2, 3, new.1]).0, Ok(()));
        assert_eq!(f.reentered.len(), want as usize, "{old:?} -> {new:?}");
    }
    // 空槽等于原厂设置，里面残留的内容不算
    let mut f = after_mode();
    f.slot = Slot { magic: 0, ..slot(flag::ALL, 4) };
    assert_eq!(call(&mut f, 0x86, 6, &[3, off, 1, 2, 3, 0]).0, Ok(()));
    assert_eq!(f.reentered.len(), 1);
}

#[test]
fn spi_failure_stops_and_restores_bank() {
    let total = {
        let mut f = after_mode();
        apply(&mut f, slot(0x1F, 0));
        f.log.len()
    };
    for n in 0..total {
        let mut f = after_mode();
        f.fail_at = Some(n);
        assert!(!apply(&mut f, slot(0x1F, 0)), "step {n}");
        // 出错之后至多只剩一次切回 bank 0
        assert!(f.log.len() <= n + 1, "step {n}");
        assert!(n + 1 == total || f.bank == 0, "step {n}");
    }
}

#[test]
fn dispatch_never_lowers_sensor_rate() {
    for m in 0..4 {
        assert_eq!(dispatch(m, Slot::EMPTY), m);
        for fps in 0..=255u8 {
            let got = dispatch(m, slot(0, fps));
            assert!(got <= m);
            let want = match fps { 2 => m.min(1), 3 | 4 => 0, _ => m };
            assert_eq!(got, want, "mode {m} fps {fps}");
        }
    }
}

fn call(dev: &mut Fake, cmd: u8, len: u8, args: &[u8]) -> (Result<(), Status>, [u8; ARGS]) {
    let mut a = [0; ARGS];
    a[..args.len()].copy_from_slice(args);
    let r = handle(Request { cmd, len, args: &mut a }, dev);
    (r, a)
}

#[test]
fn register_ops() {
    let mut f = after_mode();
    let (r, a) = call(&mut f, 0x86, 4, &[2, 24, 0x41, 0]);
    assert_eq!((r, &a[..4]), (Ok(()), &[0xAA, 24, 0x41, 0x11][..]));
    let (r, a) = call(&mut f, 0x86, 4, &[1, 24, 0x41, 0x10]);
    assert_eq!((r, &a[..4]), (Ok(()), &[0xAA, 24, 0x41, 0x10][..]));
    assert_eq!((f.regs[&(24, 0x41)], f.bank), (0x10, 0));
    for bad in [[1, 0x20, 0, 0], [1, 0, 0x7F, 0], [2, 0, 0xFF, 0]] {
        assert_eq!(call(&mut f, 0x86, 4, &bad).0, Err(Status::Failed));
    }
    assert_eq!(call(&mut f, 0x86, 3, &[1, 0, 0x40, 0]).0, Err(Status::Failed));
    f.offline = true;
    assert_eq!(call(&mut f, 0x86, 4, &[2, 0, 0, 0]).0, Err(Status::Failed));
}

#[test]
fn store_load_clear() {
    let mut f = after_mode();
    let (r, a) = call(&mut f, 0x86, 6, &[3, 0x18, 0x3F, 7, 9, 4]);
    assert_eq!((r, a[0]), (Ok(()), 0xAA));
    assert_eq!(call(&mut f, 0x86, 7, &[4]).1[..7], [0xAA, 0xA5, 0x18, 0x3F, 7, 9, 4]);
    assert_eq!(live(&f), [0x41, 0x11, 0x80, 0x64, 2]); // 这几个只由模式函数写
    assert_eq!(f.reentered, [f.slot]); // 先保存，再重新进入模式

    // 清槽：8 字节全 0，手感寄存器立即回到原厂
    assert_eq!(call(&mut f, 0x86, 5, &[3, 0xFF]).0, Ok(()));
    assert_eq!(f.slot, Slot::EMPTY);
    let regs = [(0, 0x40), (0, 0x56), (5, 0x44), (6, 0x6B), (12, 0x4D), (24, 0x54)].map(|k| f.regs[&k]);
    assert_eq!(regs, [0x83, 0, 0x44, 0xE8, 2, 0x20]);

    // 非法参数不得落盘
    for bad in [[3, 0x20, 0, 0, 0, 0], [3, 0, 0x40, 0, 0, 0], [3, 0, 0, 0, 0, 5]] {
        assert_eq!(call(&mut f, 0x86, 6, &bad).0, Err(Status::Failed));
    }
    assert_eq!(call(&mut f, 0x86, 5, &[3, 1, 0, 0, 0, 0]).0, Err(Status::Failed));
    assert_eq!(call(&mut f, 0x86, 1, &[3, 0xFF]).0, Err(Status::Failed));
    assert_eq!(f.slot, Slot::EMPTY);

    // 传感器没就绪时照样保存
    f.offline = true;
    assert_eq!(call(&mut f, 0x86, 6, &[3, 1, 0, 0, 0, 0]).0, Ok(()));
    assert!(f.slot.active());

    // Flash 没写成必须报错，不能让面板显示“已保存”
    f.flash_broken = true;
    assert_eq!(call(&mut f, 0x86, 6, &[3, 1, 0, 0, 0, 0]).0, Err(Status::Failed));
}

#[test]
fn stock_8e_reply_and_unknown_ops() {
    let mut f = after_mode();
    for first in 0..=255 {
        let (r, a) = call(&mut f, 0x8E, 6, &[first, 1, 2, 3]);
        assert_eq!((r, &a[..6]), (Ok(()), &[4, 0, 0, 0, 8, 0x12][..]));
    }
    assert!(f.log.is_empty());
    for op in (5..=255).chain([0]) {
        assert_eq!(call(&mut f, 0x86, 6, &[op]).0, Err(Status::Unsupported));
    }
}

#[test]
fn slot_layout() {
    let s = Slot { magic: 1, flags: 2, deadzone: 3, land_a: 4, land_b: 5, fps: 6, reserved: [7, 8] };
    assert_eq!(s.to_words(), [0x04030201, 0x08070605]);
    assert_eq!(Slot::from_words(s.to_words()), s);
}
