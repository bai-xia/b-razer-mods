//! 模拟鼠标：没有硬件时用于界面演示和协议测试。0B:86 直接跑真正的固件逻辑。
use crate::mouse::*;
use std::collections::HashMap;
use vv4_firmware::{Device, Request, Sensor, Slot, apply, dav2, dispatch, handle, sync, trio};

pub struct Sim {
    pub product: &'static Product,
    pub wired: bool,
    /// None = 原厂固件
    pub hook: Option<Slot>,
    pub regs: HashMap<(u8, u8), u8>,
    bank: u8,
    pub rate: u8,
    dpi: [u8; 80],
    lod: [u8; 4], // 模式 对称档 抬起 落下
    power: [u8; 3],
    leds: [u8; 3],
    dynamic: [u8; 2],
    threshold: [u8; 4],
    angle: [u8; 2],
    curve: (usize, Vec<u8>),
    buttons: Vec<Record>,
    /// 正在用的板载档案，只有 DeathAdder V2 Pro 会换；这里不分开存
    pub profile: u8,
    /// 收到的写命令 (class, cmd, 首个参数)，测试用
    pub writes: Vec<(u8, u8, u8)>,
    /// 命中的写命令返回失败，测试用
    pub fail: Option<(u8, u8)>,
    /// 鼠标关机，只剩接收器，测试用
    pub off: bool,
}

impl Sim {
    pub fn new(wired: bool, hooked: bool) -> Self {
        Self::of(&PRODUCTS[0], wired, hooked)
    }
    pub fn of(product: &'static Product, wired: bool, hooked: bool) -> Self {
        let mut dpi = [0; 80];
        dpi[..3].copy_from_slice(&[1, 3, 5]);
        for (i, v) in [400u16, 800, 1600, 3200, 6400].iter().enumerate() {
            let [h, l] = v.to_be_bytes();
            dpi[3 + 7 * i..10 + 7 * i].copy_from_slice(&[i as u8 + 1, h, l, h, l, h, l]);
        }
        Sim {
            product,
            wired,
            hook: hooked.then_some(Slot::EMPTY),
            // Mode A 结束时的寄存器
            regs: [
                ((0, 0x40), 0x83), ((5, 0x44), 0x44), ((6, 0x6B), 0x28), ((12, 0x4D), 2), ((24, 0x54), 0x20),
                ((24, 0x40), 0x41), ((24, 0x41), 0x11), ((24, 0x46), 0x80), ((6, 0x57), 0x64), ((6, 0x53), 2),
            ].into(),
            bank: 0,
            rate: if product.max_rate == 1000 { 8 } else { 1 },
            dpi,
            lod: if product.dav2() { [0; 4] } else { [1, 1, 10, 2] },
            power: [1, 44, 77],
            leds: [1, 2, 3],
            dynamic: [0, 0],
            threshold: [0; 4],
            angle: [0; 2],
            curve: (0, vec![0; 1000]),
            buttons: product.stock_buttons(),
            profile: 1,
            writes: vec![],
            fail: None,
            off: false,
        }
    }

    /// 相当于重启鼠标：传感器按回报率重新进入原厂模式，再重放一遍自定义设置
    pub fn restart(&mut self) {
        if self.product.dav2() {
            self.regs.insert((13, 0x48), 0xDD); // 原厂选模式时会写
            return dav2::replay(self);
        }
        if self.product.trio {
            trio::replay(self);
            return;
        }
        let slot = self.hook.unwrap_or(Slot::EMPTY);
        let asked = match self.rate {
            _ if self.wired => 0,
            1 => 0,
            2 => 1,
            4 => 2,
            _ => 3,
        };
        let (div, lock, period) = [(0x11, 0x80, 0x64), (0x12, 0, 0x32), (0x13, 0, 0x19), (0x14, 0, 0x19)][dispatch(asked, slot) as usize];
        self.regs.extend([((24, 0x40), sync(slot, 0x40, 0x41)), ((24, 0x41), sync(slot, 0x41, div)), ((24, 0x46), lock), ((6, 0x57), period), ((6, 0x53), 2)]);
        apply(self, slot);
    }

    fn old_rate(&self) -> bool {
        self.product.max_rate == 1000 || self.wired && self.product.wired == 0x00C0
    }

    fn run(&mut self, q: &Report) -> std::result::Result<Args, u8> {
        let (class, cmd) = (q[7], q[8]);
        let mut a: Args = q[9..89].try_into().unwrap();
        if !is_read(q) {
            self.writes.push((class, cmd, a[0]));
            if self.fail == Some((class, cmd)) {
                return Err(3);
            }
        }
        if q[2] == 0xFF && self.wired {
            return Err(4);
        }
        if q[2] != 0xFF && self.off {
            return Err(4);
        }
        match (class, cmd) {
            // 这两款的接收器还能配一个设备，占第二位；这里当它一直在线
            (0x00, 0xB8) => a[0] = !self.off as u8 | (matches!(self.product.wired, 0x007C | 0x00A5) as u8) << 1,
            (0x00, 0x86) => a[..3].fill(0), // 黑色款
            (0x00, 0x87) => a[..3].copy_from_slice(&if self.hook.is_some() { vv4_firmware::VERSION } else { self.product.firmware.map_or([1, 0, 0], |f| f.stock) }),
            (0x00, 0x93) => a[..4].copy_from_slice(&[1, 4, 1, 0]),
            (0x00, 0xC0 | 0x40) if self.old_rate() => return Err(5),
            (0x00, 0x85 | 0x05) if !self.old_rate() => return Err(5),
            (0x00, 0x85) => a[0] = self.rate / 8,
            (0x00, 0x05) => self.rate = a[0] * 8,
            (0x00, 0xC0) => a[1] = self.rate,
            (0x00, 0x40) => self.rate = a[1],
            (0x02, 0x84) => {
                let ids = self.product.button_ids();
                a[0] = ids.len() as u8;
                a[1..=ids.len()].copy_from_slice(ids);
            }
            (0x02, 0x8C | 0x0C) => {
                assert_eq!(a[0], self.profile);
                let r = &mut self.buttons[self.product.button_ids().iter().position(|&b| b == a[1]).expect("真固件会查表越界")];
                if cmd == 0x0C { r.copy_from_slice(&a[3..10]) } else { a[3..10].copy_from_slice(r) }
            }
            (0x04, _) if a[0] != self.profile => panic!("档案号不对"),
            (0x04, 0x86) => a[1..].copy_from_slice(&self.dpi[1..]),
            (0x04, 0x06) => self.dpi = a,
            (0x05, 0x84) if self.product.dav2() => a[0] = self.profile,
            (0x07, 0x80) => a[1] = 171,
            (0x07, 0x84) => a[1] = self.wired as u8,
            (0x07, 0x83) => a[..2].copy_from_slice(&self.power[..2]),
            (0x07, 0x03) if u16::from_be_bytes([a[0], a[1]]) < 15 => return Err(3),
            (0x07, 0x03) => self.power[..2].copy_from_slice(&a[..2]),
            (0x07, 0x81) => a[0] = self.power[2],
            (0x07, 0x01) => self.power[2] = a[0],
            (0x07, 0x95) => a[..3].copy_from_slice(&self.leds),
            (0x07, 0x15) => self.leds.copy_from_slice(&a[..3]),
            (0x0B, 0x03) => {}
            (0x0B, 0x8B) => a[2..4].copy_from_slice(&self.lod[..2]),
            (0x0B, 0x0B) => self.lod[..2].copy_from_slice(&a[2..4]),
            (0x0B, 0x85) => {
                let at = self.product.lift_at();
                a[2] = 4;
                a[at..at + 2].copy_from_slice(&self.lod[2..]);
            }
            (0x0B, 0x05) if self.lod[0] != 4 || self.product.dav2() => return Err(3),
            (0x0B, 0x05) => self.lod[2..].copy_from_slice(&a[2..4]),
            (0x0B, 0x10..=0x14 | 0x90..=0x94) if !self.product.tuning => return Err(3),
            (0x0B, 0x90) => a[1] = self.dynamic[0],
            (0x0B, 0x10) => {
                self.dynamic[0] = a[1];
                self.curve = (0, vec![0; 1000]);
            }
            (0x0B, 0x91) => a[1] = self.dynamic[1],
            (0x0B, 0x11) => {
                self.dynamic[1] = a[1];
                self.curve.0 = 0;
            }
            (0x0B, 0x92) => a[2] = self.threshold[a[1] as usize],
            // selector 1 只进存储，运行态要靠 selector 0
            (0x0B, 0x12) if a[0] != 0 => {}
            (0x0B, 0x12) => self.threshold[a[1] as usize] = a[2],
            (0x0B, 0x94) => a[1..3].copy_from_slice(&self.angle),
            (0x0B, 0x14) => self.angle.copy_from_slice(&a[1..3]),
            (0x0B, 0x93) => {
                let (s, n) = (a[3] as usize * 4, a[4] as usize * 4);
                a[5..5 + n].copy_from_slice(&self.curve.1[s..s + n]);
            }
            (0x0B, 0x13) => {
                let (s, n) = (a[3] as usize, a[4] as usize);
                if s == self.curve.0 {
                    self.curve.1[s * 4..(s + n) * 4].copy_from_slice(&a[5..5 + n * 4]);
                    self.curve.0 += n;
                }
            }
            (0x0B, 0x86) if self.hook.is_some() && self.product.dav2() => dav2::handle(q[6], &mut a, self).map_err(|s| s as u8)?,
            (0x0B, 0x86) if self.hook.is_some() && self.product.trio => trio::handle(q[6], &mut a, self).map_err(|s| s as u8)?,
            (0x0B, 0x86) if self.hook.is_some() => {
                handle(Request { cmd, len: q[6], args: &mut a }, self).map_err(|s| s as u8)?;
            }
            (0x0B, _) => return Err(3),
            _ => return Err(5),
        }
        Ok(a)
    }
}

impl Link for Sim {
    fn product(&self) -> &'static Product {
        self.product
    }
    fn wired(&self) -> bool {
        self.wired
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        assert_eq!(req[89], xor(req));
        // 走一遍真正的应答匹配，保证 is_reply 的回显规则与命令定义相符
        let args = self.run(req).map_err(|s| if s == 4 { Error::Asleep } else { Error::Status(s) })?;
        let mut r = *req;
        r[1] = 2;
        r[9..89].copy_from_slice(&args);
        r[89] = xor(&r);
        assert!(is_reply(req, &r), "应答没有回显请求参数：{:02x?}", &req[..14]);
        Ok(args)
    }
}

impl Sensor for Sim {
    fn write(&mut self, reg: u8, val: u8) -> bool {
        if reg == 0x7F { self.bank = val } else { self.regs.insert((self.bank, reg), val); }
        true
    }
    fn read(&mut self, reg: u8) -> Option<u8> {
        Some(self.regs.get(&(self.bank, reg)).copied().unwrap_or(0))
    }
}
impl trio::Board for Sim {
    fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        f(self)
    }
    fn write(&mut self, reg: u8, val: u8) -> bool {
        Sensor::write(self, reg, val)
    }
    fn read(&mut self, reg: u8) -> u8 {
        Sensor::read(self, reg).unwrap()
    }
    fn load(&self) -> Slot {
        self.hook.unwrap_or(Slot::EMPTY)
    }
    fn store(&mut self, slot: Slot) -> bool {
        self.hook = Some(slot);
        true
    }
    fn reenter(&mut self) {
        self.restart();
    }
    fn rest(&mut self) {
        // DeathAdder V2 Pro 是恢复成开机时的样子，也就是关着
        let bits = self.regs.entry((0, 0x40)).or_default();
        *bits = *bits & 0x7F | (self.product.dav2() as u8) << 7;
    }
}
impl Device for Sim {
    type Spi = Self;
    fn with_sensor<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        Some(f(self))
    }
    fn load(&self) -> Slot {
        self.hook.unwrap()
    }
    fn store(&mut self, slot: Slot) -> bool {
        self.hook = Some(slot);
        true
    }
    fn reenter(&mut self) {
        self.restart();
    }
}
