//! 雷蛇鼠标的 HID 协议：报文编解码、读写各项设置、按差异应用。
//! 命令格式以各款原厂固件的反汇编为准，并在模拟器里跑过。
use crate::patch::{self, Firmware};
use serde::{Deserialize, Serialize};
use std::{fmt, thread::sleep, time::Duration};
use vv4_firmware::{ACK, Slot, dav2, flag, op, trio};

/// 一款鼠标。设置命令的格式都一样，不一样的只有这些。
pub struct Product {
    pub name: &'static str,
    pub wired: u16,
    pub receiver: u16,
    pub max_dpi: u16,
    /// 自带的接收器能到的最高回报率。1000 的那款只用旧的回报率命令。
    pub max_rate: u32,
    /// 接收器上有三个能分别设置的灯
    pub leds: bool,
    /// 有旋转角度和动态灵敏度
    pub tuning: bool,
    /// Viper V4 Pro 以外有补丁的几款：能调的传感器设置不同，也没在真鼠标上试过。
    pub trio: bool,
    /// 官方还没发布固件的就没有补丁，只能改基本设置
    pub firmware: Option<&'static Firmware>,
}
pub static PRODUCTS: [Product; 7] = [
    Product {
        name: "Viper V4 Pro", wired: 0x00E5, receiver: 0x00E6, max_dpi: 50000, max_rate: 8000,
        leds: true, tuning: true, trio: false, firmware: Some(&patch::VIPER_V4_PRO),
    },
    Product {
        name: "Viper V3 Pro", wired: 0x00C0, receiver: 0x00C1, max_dpi: 35000, max_rate: 8000,
        leds: false, tuning: true, trio: true, firmware: Some(&patch::VIPER_V3_PRO),
    },
    Product {
        name: "DeathAdder V4 Pro", wired: 0x00BE, receiver: 0x00BF, max_dpi: 45000, max_rate: 8000,
        leds: true, tuning: true, trio: true, firmware: Some(&patch::DEATHADDER_V4_PRO),
    },
    Product {
        name: "DeathAdder V3 Pro", wired: 0x00B6, receiver: 0x00B7, max_dpi: 30000, max_rate: 1000,
        leds: false, tuning: false, trio: true, firmware: Some(&patch::DEATHADDER_V3_PRO),
    },
    Product {
        name: "DeathAdder V4 Pro\n碳纤维版", wired: 0x00EF, receiver: 0x00F0, max_dpi: 50000, max_rate: 8000,
        leds: true, tuning: true, trio: false, firmware: None,
    },
    Product {
        name: "Viper V2 Pro", wired: 0x00A5, receiver: 0x00A6, max_dpi: 30000, max_rate: 1000,
        leds: false, tuning: false, trio: true, firmware: Some(&patch::VIPER_V2_PRO),
    },
    Product {
        name: "DeathAdder V2 Pro", wired: 0x007C, receiver: 0x007D, max_dpi: 20000, max_rate: 1000,
        leds: false, tuning: false, trio: true, firmware: Some(&patch::DEATHADDER_V2_PRO),
    },
];
impl PartialEq for Product {
    fn eq(&self, other: &Self) -> bool {
        self.wired == other.wired
    }
}
impl fmt::Debug for Product {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name)
    }
}
impl Product {
    /// DeathAdder V2 Pro 比其他几款老：按键、板载档案、抬起高度和传感器设置都不一样。
    pub fn dav2(&self) -> bool {
        self.wired == 0x007C
    }
    /// 原厂手感对应的传感器设置
    pub fn stock_slot(&self) -> Slot {
        match self {
            p if p.dav2() => dav2::STOCK,
            p if p.trio => trio::STOCK,
            _ => Slot::STOCK,
        }
    }
    /// 按键编号，按固件里表的顺序。每款的前五个都一样；最后两个是滚轮，不能改。
    pub fn button_ids(&self) -> &'static [u8] {
        if self.dav2() { &[1, 2, 3, 4, 5, 0x0B, 0x0C, 0x0E, 9, 0x0A] } else { &[1, 2, 3, 4, 5, 0x60, 9, 0x0A] }
    }
    /// 每个键出厂时的动作
    pub fn stock_buttons(&self) -> Vec<Record> {
        let action = |&id| match id {
            0x60 => DPI_CYCLE,
            0x0B => [6, 1, 1, 0, 0, 0, 0], // DPI 加、减一档
            0x0C => [6, 1, 2, 0, 0, 0, 0],
            0x0E => PROFILE_CYCLE,
            _ => [1, 1, id, 0, 0, 0, 0],
        };
        self.button_ids().iter().map(action).collect()
    }
    /// 分别设置抬起、落下时，0B:85 的应答里抬起放在第几个字节，落下紧跟着。
    /// DeathAdder V3 Pro 和 Viper V2 Pro 前面多一个 4。
    pub fn lift_at(&self) -> usize {
        if [0x00B6, 0x00A5].contains(&self.wired) { 4 } else { 3 }
    }
    /// 这份传感器设置能不能写进这款鼠标
    pub fn takes(&self, s: &Slot) -> bool {
        let landing = (s.land_a, s.land_b);
        let follow = landing == (trio::FOLLOW, trio::FOLLOW);
        !s.active()
            || if self.dav2() {
                s.flags & !dav2::FLAGS == 0 && Slot { flags: 0, ..*s } == dav2::STOCK
            } else if self.trio {
                s.fps == 0 && s.flags & (flag::ANGLE_SNAP | flag::NO_DOWNSHIFT) == 0 && (follow || landing == (trio::NO_SMOOTHING, trio::NO_SMOOTHING))
            } else {
                !follow
            }
    }
}
pub const VID: u16 = 0x1532;
pub const NOT_FOUND: &str = "没有找到支持的鼠标";
const TX_MOUSE: u8 = 0x1F;
const TX_RECEIVER: u8 = 0xFF;

pub const REPORT: usize = 91;
pub type Report = [u8; REPORT];
pub type Args = [u8; 80];

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// 设备打不开或已拔出
    Io(String),
    /// 接收器在，但鼠标没连上
    Asleep,
    Timeout,
    /// 固件回了失败码（3 失败、5 不支持）
    Status(u8),
    /// 写完读回不一致
    Mismatch(&'static str),
    Invalid(String),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "设备读写失败：{e}"),
            Error::Asleep => write!(f, "鼠标休眠或未连接"),
            Error::Timeout => write!(f, "鼠标没有应答"),
            Error::Status(s) => write!(f, "鼠标拒绝了命令（状态 {s}）"),
            Error::Mismatch(what) => write!(f, "写入后读回不一致：{what}"),
            Error::Invalid(e) => write!(f, "{e}"),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

pub const MOVED: &str = "鼠标换了档案，请重新设置";

fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(msg.into()))
}

pub trait Link: Send {
    fn product(&self) -> &'static Product;
    fn wired(&self) -> bool;
    /// 发一条请求并取回应答参数区。
    fn exchange(&mut self, req: &Report) -> Result<Args>;
}

pub fn xor(r: &Report) -> u8 {
    r[3..=88].iter().fold(0, |a, b| a ^ b)
}

pub fn encode(tx: u8, class: u8, cmd: u8, len: u8, args: &[u8]) -> Report {
    let mut r = [0; REPORT];
    (r[2], r[6], r[7], r[8]) = (tx, len, class, cmd);
    r[9..9 + args.len()].copy_from_slice(args);
    r[89] = xor(&r);
    r
}

/// 只有读命令允许重发；写命令没等到应答时靠读回判断，不能重发。
pub fn is_read(req: &Report) -> bool {
    req[8] & 0x80 != 0 && !(req[7..9] == [0x0B, 0x86] && matches!(req[9], op::WRITE | op::STORE))
}

/// `r` 是不是 `q` 的应答。固件排队应答时只比对 class/cmd，
/// 连续发同一命令时可能拿到上一条的应答，所以成功应答还要核对回显的参数。
pub fn is_reply(q: &Report, r: &Report) -> bool {
    let echoed = match (q[7], q[8]) {
        _ if r[1] != 2 => 9..9,
        (0x00, 0xC0) | (0x04, 0x86) | (0x0B, 0x90 | 0x91 | 0x94) => 9..10,
        (0x0B, 0x92) | (0x02, 0x8C) => 9..11,
        (0x0B, 0x93) => 10..14,
        (0x0B, 0x86) if matches!(q[9], op::WRITE | op::READ) => 10..12,
        _ => 9..9,
    };
    r[0] == 0 && [2, 7, 8].iter().all(|&i| q[i] == r[i]) && r[89] == xor(r) && q[echoed.clone()] == r[echoed]
}

pub const RATES: [(u32, u8); 7] = [(8000, 1), (4000, 2), (2000, 4), (1000, 8), (500, 16), (250, 32), (125, 64)];
pub const MIN_DPI: u16 = 100;
pub const CURVE_POINTS: usize = 250;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub x: u16,
    pub y: u16,
    /// 含义未知，原样保留
    pub extra: u16,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dpi {
    /// 从 0 起
    pub active: usize,
    pub stages: Vec<Stage>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lod {
    /// 0 低 1 中 2 高
    Symmetric(u8),
    /// 抬起 2..=26，落下 1..抬起
    Asymmetric { lift: u8, land: u8 },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dynamic {
    pub enabled: bool,
    /// 0 经典 1 自然 2 跳跃 3 自定义曲线
    pub mode: u8,
    /// 每种模式各存一份
    pub thresholds: [u8; 4],
}
pub type Record = [u8; 7];
pub const DPI_CYCLE: Record = [6, 1, 6, 0, 0, 0, 0];
pub const PROFILE_CYCLE: Record = [7, 1, 4, 0, 0, 0, 0];

/// 能改的有几个键：除去最后两个，那是滚轮
pub fn editable(buttons: &[Record]) -> usize {
    buttons.len().saturating_sub(2)
}

pub fn is_left_click(r: &Record) -> bool {
    r[0] == 1 && r[2] == 1
}
/// 底部键只有保持 DPI 循环动作，长按关机的计时才会启动。
pub fn keeps_power_off(r: &Record) -> bool {
    r[0] == 6 && r[2] == 6
}

/// 能安全写入的记录。固件的执行器不检查参数，越界值会变成奇怪的按键位或 DPI 档位；
/// HyperShift（0C）要求第二层也写好，本面板不支持。原本就在鼠标里的记录不受此限制。
pub fn record_ok(r: &Record, product: &Product) -> bool {
    let dpi = |i| (MIN_DPI..=product.max_dpi).contains(&u16::from_be_bytes([r[i], r[i + 1]]));
    match r[0] {
        0 => true,
        1 => matches!(r[2], 1..=5 | 9 | 0x0A),
        2 => r[1] == 2,
        6 => match r[2] {
            1 | 2 | 4 | 6 | 7 => true,
            3 => (1..=5).contains(&r[3]),
            5 => dpi(3) && dpi(5),
            _ => false,
        },
        7 => product.dav2() && r[1] == 1 && matches!(r[2], 1 | 2 | 4 | 5), // 换板载档案
        0x0A => u16::from_be_bytes([r[2], r[3]]) <= 0x23C,
        0x0B => (1..=5).contains(&r[2]),
        _ => false,
    }
}

/// 鼠标的全部可调设置。None = 没读到（界面显示“未知”，也绝不写回）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub rate: Option<u32>,
    pub dpi: Option<Dpi>,
    pub lod: Option<Lod>,
    pub sleep_s: Option<u16>,
    pub low_battery: Option<u8>,
    pub leds: Option<[u8; 3]>,
    pub angle: Option<i8>,
    pub dynamic: Option<Dynamic>,
    /// 固件只能读回“本次开机后写入过”的曲线，断电后读不到是正常现象。
    pub curve: Option<Vec<f32>>,
    pub buttons: Option<Vec<Record>>,
    /// 固件补丁的持久槽；None = 没打补丁
    #[serde(with = "slot_serde")]
    pub slot: Option<Slot>,
    /// 只在导出的文件里有用：`slot` 是 `Product::trio` 那套。同一个数在两套设置里意思不同，不能混用。
    pub trio: bool,
}

/// 每个设置项展开一次，按界面上的顺序。true 表示断电后本来就读不到，读不到不等于没有。
macro_rules! each_field {
    ($go:ident) => {
        $go!(rate, "回报率", false);
        $go!(dpi, "DPI", false);
        $go!(lod, "抬起高度", false);
        $go!(angle, "旋转角度", false);
        $go!(sleep_s, "自动休眠", false);
        $go!(low_battery, "低电量阈值", false);
        $go!(leds, "接收器指示灯", false);
        $go!(slot, "传感器", false);
        $go!(dynamic, "动态灵敏度", false);
        $go!(curve, "自定义曲线", true);
        $go!(buttons, "按键", false);
    };
}
impl Settings {
    /// 设备重新读取后更新草稿：用户没改过的项、以及现在读不到的项跟随设备，改过的保留。
    pub fn follow(&mut self, old: &Settings, new: &Settings) {
        // 改了档位的 DPI 还没应用，又在鼠标上换了档：改动留着，选中的档跟着鼠标走
        if let (Some(d), Some(o), Some(n)) = (&mut self.dpi, &old.dpi, &new.dpi)
            && (d.active, d.stages.len()) == (o.active, o.stages.len())
            && n.active < d.stages.len()
            && d != o
        {
            d.active = n.active;
        }
        macro_rules! go {
            ($f:ident, $name:literal, $volatile:literal) => {
                if self.$f == old.$f || self.$f.is_none() || (new.$f.is_none() && !$volatile) {
                    self.$f.clone_from(&new.$f);
                }
            };
        }
        each_field!(go);
    }
    /// 有没有 `before` 里有、这次却没读到的项
    pub fn lacks(&self, before: &Settings) -> bool {
        let mut lacks = false;
        macro_rules! go {
            ($f:ident, $name:literal, $volatile:literal) => {
                lacks |= !$volatile && self.$f.is_none() && before.$f.is_some();
            };
        }
        each_field!(go);
        lacks
    }
    /// 导入配置：只取文件里有、当前鼠标也读得到的项。
    pub fn import(&mut self, file: &Settings, product: &Product) {
        let (slot, lod, buttons) = (self.slot, self.lod, self.buttons.clone());
        macro_rules! go {
            ($f:ident, $name:literal, $volatile:literal) => {
                if file.$f.is_some() && (self.$f.is_some() || $volatile && product.tuning) {
                    self.$f.clone_from(&file.$f);
                }
            };
        }
        each_field!(go);
        self.slot = self.slot.filter(|s| file.trio == product.trio && product.takes(s)).or(slot);
        if product.dav2() && matches!(self.lod, Some(Lod::Asymmetric { .. })) {
            self.lod = lod;
        }
        // 按键多少不一样的两款，只有前五个是同样的键
        if let (Some(new), Some(mut old)) = (&mut self.buttons, buttons)
            && new.len() != old.len()
        {
            old.iter_mut().zip(new.iter()).take(5).filter(|(_, n)| record_ok(n, product)).for_each(|(o, n)| *o = *n);
            *new = old;
        }
    }
    /// 与鼠标里不同的项目名
    pub fn changes(&self, device: &Settings) -> Vec<&'static str> {
        let mut names = vec![];
        macro_rules! go {
            ($f:ident, $name:literal, $volatile:literal) => {
                if self.$f != device.$f {
                    names.push($name);
                }
            };
        }
        each_field!(go);
        names
    }
}

const CURVE_NODES: [usize; 5] = [0, 62, 125, 187, 249];
/// 从 250 点曲线取出 5 个控制点，吸附到 0.05。
pub fn curve_nodes(curve: &[f32]) -> [f32; 5] {
    CURVE_NODES.map(|i| (curve[i] * 20.0).round() / 20.0)
}
/// 5 个控制点之间线性插值成 250 点。
pub fn curve_from(nodes: [f32; 5]) -> Vec<f32> {
    let at = |i: usize| {
        let t = i as f32 / (CURVE_POINTS - 1) as f32 * 4.0;
        let k = (t as usize).min(3);
        nodes[k] + (nodes[k + 1] - nodes[k]) * (t - k as f32)
    };
    (0..CURVE_POINTS).map(at).collect()
}

/// 落地平滑：滑块 0..=32 与寄存器 A/B 的换算。原厂 02/20 对应 32。
pub fn landing_regs(v: u8) -> (u8, u8) {
    if v < 32 { (v.min(16), v) } else { (0x02, 0x20) }
}

mod slot_serde {
    use super::Slot;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<Slot>, s: S) -> Result<S::Ok, S::Error> {
        v.map(Slot::to_words).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Slot>, D::Error> {
        // 标记字节不对的槽等于“关闭自定义设置”，统一成全 0，与清除后读回的一致
        let slot = Option::<[u32; 2]>::deserialize(d)?.map(Slot::from_words);
        Ok(slot.map(|s| if s.active() { s } else { Slot::EMPTY }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub product: &'static Product,
    pub wired: bool,
    /// 现在这种连接能用的最高回报率
    pub max_rate: u32,
    pub version: [u8; 3],
    /// 雷蛇的外观编号，每个编号的样子见 art.rs；读不到当成黑色
    pub edition: u8,
    /// 正在用的板载档案，见 `Mouse::profile`；读不到是 0
    pub profile: u8,
    pub receiver: Option<[u8; 3]>,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
}

/// 帧同步相关的 5 个寄存器：b24:40 b24:41 b24:46 b6:57 b6:53
pub const SYNC_REGS: [(u8, u8); 5] = [(24, 0x40), (24, 0x41), (24, 0x46), (6, 0x57), (6, 0x53)];

/// 识别传感器当前模式：(帧率, 是否锁相)
pub fn classify(regs: [u8; 5]) -> Option<(u32, bool)> {
    let (hz, lock) = match (regs[1], regs[3]) {
        (0x10, 0x64) => (16000, 0x80),
        (0x11, 0x64) => (8000, 0x80),
        (0x12, 0x32) => (4000, 0),
        (0x13, 0x19) => (2000, 0),
        (0x14, 0x19 | 0x0D) => (1000, 0),
        _ => return None,
    };
    match regs[0] {
        _ if (regs[2], regs[4]) != (lock, 2) => None,
        0x41 => Some((hz, true)),
        0x00 if regs[3] != 0x0D => Some((hz, false)), // 低电量模式的帧同步关不掉
        _ => None,
    }
}

/// 按持久槽推算传感器应处的模式。有线时原厂固件恒走 8K 模式。
pub fn expected_mode(rate: u32, wired: bool, slot: Slot) -> (u32, bool) {
    let requested = match rate {
        _ if wired => 0,
        8000.. => 0,
        4000.. => 1,
        2000.. => 2,
        _ => 3,
    };
    let mode = vv4_firmware::dispatch(requested, slot);
    let on = |f| slot.active() && slot.flags & f != 0;
    let hz = [8000, 4000, 2000, 1000][mode as usize];
    (if mode == 0 && on(flag::SCAN_16K) { 16000 } else { hz }, !on(flag::SYNC_OFF))
}

pub struct Mouse<'a>(pub &'a mut dyn Link);

impl Mouse<'_> {
    fn send(&mut self, class: u8, cmd: u8, len: u8, args: &[u8]) -> Result<Args> {
        self.0.exchange(&encode(TX_MOUSE, class, cmd, len, args))
    }
    fn cmd(&mut self, class: u8, cmd: u8, args: &[u8]) -> Result<Args> {
        self.send(class, cmd, args.len() as u8, args)
    }
    fn receiver(&mut self, class: u8, cmd: u8, args: &[u8]) -> Result<Args> {
        if self.0.wired() {
            return invalid("接收器设置只能在无线连接时读写");
        }
        self.0.exchange(&encode(TX_RECEIVER, class, cmd, args.len() as u8, args))
    }

    /// 鼠标关机、休眠或离得太远。由接收器自己回答，不会吵醒鼠标；有线时看插拔就够了。
    pub fn lost(&mut self) -> bool {
        match self.receiver(0x00, 0xB8, &[0]) {
            Ok(a) if matches!(self.0.product().wired, 0x007C | 0x00A5) => a[0] & 1 == 0, // 它们的接收器能配两个设备，每个占一位
            Ok(a) => a[0] == 0,
            Err(e) => e == Error::Asleep, // 没应答之类的不算，免得偶尔一次读不到就当成断开
        }
    }

    /// 正在用的板载档案，1 到 5。只有 DeathAdder V2 Pro 能换（底部的键），回报率、DPI 和按键每个档案各存一份。
    /// 固件不检查档案号，写到 5 以外会改坏内存。
    pub fn profile(&mut self) -> Result<u8> {
        if !self.0.product().dav2() {
            return Ok(1);
        }
        let n = self.cmd(0x05, 0x84, &[0])?[0];
        if (1..=5).contains(&n) { Ok(n) } else { Err(Error::Mismatch("板载档案")) }
    }

    pub fn info(&mut self) -> Result<Info> {
        let v = self.cmd(0x00, 0x87, &[0; 4])?;
        let product = self.0.product();
        Ok(Info {
            product,
            wired: self.0.wired(),
            max_rate: if self.old_rate() { 1000 } else { product.max_rate },
            version: [v[0], v[1], v[2]],
            edition: self.cmd(0x00, 0x86, &[0; 3]).map_or(0, |a| a[1]),
            profile: self.profile()?,
            receiver: self.receiver(0x00, 0x93, &[0; 8]).ok().map(|a| [a[0], a[1], a[2]]),
            battery: self.cmd(0x07, 0x80, &[0; 2]).ok().map(|a| percent(a[1])),
            charging: self.cmd(0x07, 0x84, &[0; 2]).ok().map(|a| a[1] != 0),
        })
    }

    pub fn settings(&mut self) -> Settings {
        let profile = self.profile().ok();
        Settings {
            rate: self.rate().ok(),
            dpi: profile.and_then(|p| self.dpi(p).ok()),
            lod: self.lod().ok(),
            sleep_s: self.sleep_s().ok(),
            low_battery: self.low_battery().ok(),
            leds: self.leds().ok(),
            angle: self.angle().ok(),
            dynamic: self.dynamic().ok(),
            curve: self.curve().ok(),
            buttons: profile.and_then(|p| self.buttons(p).ok()),
            slot: self.slot().ok(),
            trio: false,
        }
    }

    /// 把 `want` 与 `now` 的差异写进鼠标，每项写完都读回核对，遇错立即停下。返回改动的项目。
    pub fn apply(&mut self, now: &Settings, want: &Settings) -> std::result::Result<Vec<&'static str>, (Vec<&'static str>, Error)> {
        let mut done = vec![];
        // 只问一次：写到一半换了档案，剩下的也还是写进原来的档案
        let profile = self.profile().map_err(|e| (vec![], e))?;
        macro_rules! step {
            ($name:literal, $field:ident, $set:ident $(, $profile:ident)?) => {
                if let (Some(old), Some(new)) = (&now.$field, &want.$field)
                    && old != new
                {
                    if let Err(e) = self.$set($($profile,)? new) {
                        return Err((done, e));
                    }
                    done.push($name);
                }
            };
        }
        // 先写槽再改回报率：固件保证槽里任何取值都不会让传感器帧率低于回报率，
        // 而换挡时重新进入模式函数，新槽立刻生效。
        step!("传感器", slot, set_slot);
        step!("回报率", rate, set_rate, profile);
        step!("DPI", dpi, set_dpi, profile);
        step!("抬起高度", lod, set_lod);
        step!("自动休眠", sleep_s, set_sleep_s);
        step!("低电量阈值", low_battery, set_low_battery);
        step!("接收器指示灯", leds, set_leds);
        step!("旋转角度", angle, set_angle);
        step!("动态灵敏度", dynamic, set_dynamic);
        // 曲线放在动态灵敏度之后（0B:10 会清空固件的曲线缓冲区）；它读不到旧值也允许写。
        // 所以只改了动态灵敏度时，也要把原来的曲线再写一遍。
        if let Some(new) = &want.curve
            && (now.curve.as_ref() != Some(new) || done.contains(&"动态灵敏度"))
        {
            if let Err(e) = self.set_curve(new) {
                return Err((done, e));
            }
            done.push("自定义曲线");
        }
        step!("按键", buttons, set_buttons, profile);
        Ok(done)
    }

    // ---- 回报率 ----

    fn rate_code(&mut self, selector: u8) -> Result<u8> {
        Ok(self.cmd(0x00, 0xC0, &[selector, 0])?[1])
    }
    /// 上一代鼠标插线或配普通接收器时不认 00:C0，要用 00:85。它最高 1000 Hz，编号是新命令的 1/8。
    /// 最高就是 1000 Hz 的那款也认 00:C0，但它读到的不是实际在用的回报率。
    fn old_rate(&mut self) -> bool {
        self.0.product().max_rate == 1000 || self.rate_code(1) == Err(Error::Status(5))
    }
    fn rate(&mut self) -> Result<u32> {
        let code = if self.old_rate() {
            self.cmd(0x00, 0x85, &[0])?[0].saturating_mul(8)
        } else {
            match self.rate_code(0) {
                Ok(c) if c != 0 => c,
                _ => self.rate_code(1)?,
            }
        };
        RATES.iter().find(|r| r.1 == code).map(|r| r.0).ok_or(Error::Mismatch("回报率"))
    }
    fn set_rate(&mut self, profile: u8, hz: &u32) -> Result<()> {
        let Some(&(_, code)) = RATES.iter().find(|r| r.0 == *hz) else {
            return invalid(format!("不支持的回报率 {hz}"));
        };
        if self.old_rate() {
            if *hz > 1000 {
                return invalid(format!("当前连接最高 1000 Hz，设不了 {hz}"));
            }
            // 这条命令只改正在用的档案
            if self.profile()? != profile {
                return invalid(MOVED);
            }
            let _ = self.cmd(0x00, 0x05, &[code / 8]);
            let same = |_| {
                sleep(Duration::from_millis(150));
                self.rate() == Ok(*hz)
            };
            return if (0..6).any(same) { Ok(()) } else { Err(Error::Mismatch("回报率")) };
        }
        // 必须先写 selector 1：先写 0 会让固件认为“当前值已相同”而跳过落盘。
        // 除了明说不支持，应答结果都不看，以读回为准。
        if self.cmd(0x00, 0x40, &[1, code]) == Err(Error::Status(5)) {
            // 插线时这样的口上什么回报率都设不了，接收器还能用 1000 Hz 及以下
            return invalid(if self.0.wired() { "USB 口速度不够，请换一个" } else { "USB 口速度不够，请换一个或调低回报率" });
        }
        if self.wait_rate(code, 6, 150) {
            return Ok(());
        }
        let bump = if code == 4 { 2 } else { 4 };
        let _ = self.cmd(0x00, 0x40, &[0, bump]);
        sleep(Duration::from_millis(220));
        let _ = self.cmd(0x00, 0x40, &[1, code]);
        if self.wait_rate(code, 8, 160) { Ok(()) } else { Err(Error::Mismatch("回报率")) }
    }
    fn wait_rate(&mut self, code: u8, tries: u32, ms: u64) -> bool {
        (0..tries).any(|_| {
            sleep(Duration::from_millis(ms));
            self.rate_code(1) == Ok(code) && matches!(self.rate_code(0), Ok(c) if c == code || c == 0)
        })
    }

    // ---- DPI ----

    fn dpi(&mut self, profile: u8) -> Result<Dpi> {
        let a = self.send(0x04, 0x86, 80, &[profile])?;
        let (active, count) = (a[1] as usize, a[2] as usize);
        // 按键可以跳到档位数之外的档，这时 active > count；界面上不选中任何一档，重选即可修复
        if !(1..=5).contains(&count) || !(1..=5).contains(&active) {
            return Err(Error::Mismatch("DPI"));
        }
        let word = |i| u16::from_be_bytes([a[i], a[i + 1]]);
        let stages = (0..count).map(|i| 4 + 7 * i).map(|o| Stage { x: word(o), y: word(o + 2), extra: word(o + 4) });
        Ok(Dpi { active: active - 1, stages: stages.collect() })
    }
    fn set_dpi(&mut self, profile: u8, d: &Dpi) -> Result<()> {
        // 固件不检查 DPI 范围，必须在这里拦住
        let range = MIN_DPI..=self.0.product().max_dpi;
        if !(1..=5).contains(&d.stages.len())
            || d.active >= d.stages.len()
            || d.stages.iter().any(|s| !range.contains(&s.x) || !range.contains(&s.y))
        {
            return invalid("DPI 设置超出范围");
        }
        let mut a = [0; 80];
        a[..3].copy_from_slice(&[profile, d.active as u8 + 1, d.stages.len() as u8]);
        for (i, s) in d.stages.iter().enumerate() {
            let o = 3 + 7 * i;
            a[o] = i as u8 + 1;
            a[o + 1..o + 3].copy_from_slice(&s.x.to_be_bytes());
            a[o + 3..o + 5].copy_from_slice(&s.y.to_be_bytes());
            a[o + 5..o + 7].copy_from_slice(&s.extra.to_be_bytes());
        }
        self.cmd(0x04, 0x06, &a)?;
        check("DPI", self.dpi(profile)?, d)
    }

    // ---- 抬起高度 ----

    fn lod(&mut self) -> Result<Lod> {
        let a = self.cmd(0x0B, 0x8B, &[0, 4, 0, 0])?;
        if self.0.product().dav2() && a[2] == 0 {
            return Ok(Lod::Symmetric(1)); // 它不存抬起高度，每次开机都是中档，应答里却是 0
        }
        if a[2] != 4 {
            return if a[3] <= 2 { Ok(Lod::Symmetric(a[3])) } else { Err(Error::Mismatch("抬起高度")) };
        }
        let a = self.send(0x0B, 0x85, 11, &[0, 4])?;
        let at = self.0.product().lift_at();
        let (lift, land) = (a[at], a[at + 1]);
        if (lift, land) == (0, 0) {
            return Ok(Lod::Asymmetric { lift: 13, land: 12 }); // 从没设过，官方面板也这样显示
        }
        if lift > 25 || land >= lift {
            return Err(Error::Mismatch("抬起高度"));
        }
        Ok(Lod::Asymmetric { lift: lift + 1, land: land + 1 })
    }
    /// 也供界面单独调用：Viper V4 Pro 的原厂固件开机时只把对称档写进传感器，非对称值重启后要再发一次。
    pub fn set_lod(&mut self, l: &Lod) -> Result<()> {
        let dav2 = self.0.product().dav2();
        match *l {
            Lod::Symmetric(level @ 0..=2) => {
                if !dav2 { // 它收到这条，过几秒会把高度改回中档
                    self.cmd(0x0B, 0x03, &[0, 4, 1])?;
                }
                self.cmd(0x0B, 0x0B, &[0, 4, 1, level])?;
            }
            Lod::Asymmetric { lift: lift @ 2..=26, land } if land >= 1 && land < lift && !dav2 => {
                self.cmd(0x0B, 0x03, &[0, 4, 1])?;
                self.cmd(0x0B, 0x0B, &[0, 4, 4, 0])?;
                self.cmd(0x0B, 0x05, &[0, 4, lift - 1, land - 1])?;
            }
            _ => return invalid("抬起高度超出范围"),
        }
        check("抬起高度", self.lod()?, l)
    }

    // ---- 电源 ----

    fn sleep_s(&mut self) -> Result<u16> {
        let a = self.cmd(0x07, 0x83, &[0; 2])?;
        Ok(u16::from_be_bytes([a[0], a[1]]))
    }
    fn set_sleep_s(&mut self, s: &u16) -> Result<()> {
        if *s < 15 {
            return invalid("休眠时间不能小于 15 秒");
        }
        self.cmd(0x07, 0x03, &s.to_be_bytes())?;
        check("自动休眠", self.sleep_s()?, s)
    }
    fn low_battery(&mut self) -> Result<u8> {
        Ok(percent(self.cmd(0x07, 0x81, &[0])?[0]))
    }
    fn set_low_battery(&mut self, p: &u8) -> Result<()> {
        if !(5..=100).contains(p) {
            return invalid("低电量阈值应在 5% 到 100% 之间");
        }
        self.cmd(0x07, 0x01, &[((*p as u32 * 255 + 50) / 100) as u8])?;
        check("低电量阈值", self.low_battery()?, p)
    }
    fn leds(&mut self) -> Result<[u8; 3]> {
        if !self.0.product().leds {
            return Err(Error::Status(5));
        }
        let a = self.receiver(0x07, 0x95, &[0; 3])?;
        Ok([a[0], a[1], a[2]])
    }
    fn set_leds(&mut self, l: &[u8; 3]) -> Result<()> {
        if l.iter().any(|&m| m > 4) {
            return invalid("接收器灯模式超出范围");
        }
        self.receiver(0x07, 0x15, l)?;
        check("接收器指示灯", self.leds()?, l)
    }

    // ---- 角度、动态灵敏度、曲线 ----

    fn angle(&mut self) -> Result<i8> {
        let a = self.cmd(0x0B, 0x94, &[0; 3])?;
        Ok(if a[1] != 0 { a[2] as i8 } else { 0 })
    }
    fn set_angle(&mut self, deg: &i8) -> Result<()> {
        if !(-44..=44).contains(deg) {
            return invalid("旋转角度应在 ±44° 之内");
        }
        self.cmd(0x0B, 0x14, &[1, (*deg != 0) as u8, *deg as u8])?;
        check("旋转角度", self.angle()?, deg)
    }
    fn dynamic(&mut self) -> Result<Dynamic> {
        let enabled = self.cmd(0x0B, 0x90, &[0; 2])?[1] != 0;
        let mode = self.cmd(0x0B, 0x91, &[0; 2])?[1];
        if mode > 3 {
            return Err(Error::Mismatch("动态灵敏度"));
        }
        let mut thresholds = [0; 4];
        for (m, t) in thresholds.iter_mut().enumerate() {
            *t = self.cmd(0x0B, 0x92, &[0, m as u8, 0])?[2];
        }
        Ok(Dynamic { enabled, mode, thresholds })
    }
    fn set_dynamic(&mut self, d: &Dynamic) -> Result<()> {
        if d.mode > 3 || d.thresholds.iter().any(|&t| t > 250) {
            return invalid("动态灵敏度参数超出范围");
        }
        self.cmd(0x0B, 0x10, &[1, d.enabled as u8])?;
        self.cmd(0x0B, 0x11, &[1, d.mode])?;
        // 阈值的 selector 1 只写存储、0 只写运行态，两条都要发
        for (m, &t) in d.thresholds.iter().enumerate() {
            self.cmd(0x0B, 0x12, &[1, m as u8, t])?;
            self.cmd(0x0B, 0x12, &[0, m as u8, t])?;
        }
        check("动态灵敏度", self.dynamic()?, d)
    }
    fn curve(&mut self) -> Result<Vec<f32>> {
        let mut out = vec![];
        for start in (0..CURVE_POINTS).step_by(16) {
            let n = 16.min(CURVE_POINTS - start);
            let a = self.send(0x0B, 0x93, 5 + 4 * n as u8, &[0, 3, CURVE_POINTS as u8, start as u8, n as u8])?;
            out.extend(a[5..5 + 4 * n].chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())));
        }
        if curve_ok(&out) { Ok(out) } else { Err(Error::Mismatch("自定义曲线")) }
    }
    fn set_curve(&mut self, points: &Vec<f32>) -> Result<()> {
        if !curve_ok(points) {
            return invalid("自定义曲线必须是 250 个 0.10 到 5.00 之间的值");
        }
        let mode = self.cmd(0x0B, 0x91, &[0; 2])?[1];
        let sent = self.upload_curve(points);
        // 无论成败都切回原模式：传到一半的曲线会让固件一直等下去
        if mode != 3 || sent.is_err() {
            self.cmd(0x0B, 0x11, &[0, mode])?;
        }
        sent
    }
    fn upload_curve(&mut self, points: &Vec<f32>) -> Result<()> {
        // 0B:11 会把固件的分片序号归零；之后分片必须严格按顺序发
        self.cmd(0x0B, 0x11, &[0, 3])?;
        for (i, chunk) in points.chunks(16).enumerate() {
            let mut a = vec![1, 3, CURVE_POINTS as u8, i as u8 * 16, chunk.len() as u8];
            a.extend(chunk.iter().flat_map(|v| v.to_le_bytes()));
            self.cmd(0x0B, 0x13, &a)?;
        }
        check("自定义曲线", self.curve()?, points)
    }

    // ---- 按键 ----

    fn record(&mut self, profile: u8, id: u8) -> Result<Record> {
        // 固件按 ID 查表没有边界检查，ID 只能取自 button_ids
        let a = self.send(0x02, 0x8C, 80, &[profile, id, 0])?;
        Ok(a[3..10].try_into().unwrap())
    }
    fn buttons(&mut self, profile: u8) -> Result<Vec<Record>> {
        let ids = self.0.product().button_ids();
        let a = self.send(0x02, 0x84, 80, &[])?;
        if a[0] as usize != ids.len() || !a[1..].starts_with(ids) {
            return Err(Error::Mismatch("按键表"));
        }
        ids.iter().map(|&id| self.record(profile, id)).collect()
    }
    fn set_buttons(&mut self, profile: u8, want: &[Record]) -> Result<()> {
        let keys = editable(want);
        if !want[..keys].iter().any(is_left_click) {
            return invalid("至少要保留一个左键");
        }
        let now = self.buttons(profile)?;
        if now.len() != want.len() || now[keys..] != want[keys..] {
            return invalid("滚轮不支持改键");
        }
        let mut changed: Vec<usize> = (0..keys).filter(|&i| now[i] != want[i]).collect();
        let product = self.0.product();
        if !changed.iter().all(|&i| record_ok(&want[i], product)) {
            return invalid("按键动作无效");
        }
        // 先写会变成左键的，保证任何时刻断开都还有左键可用
        changed.sort_by_key(|&i| !is_left_click(&want[i]));
        for i in changed {
            let id = product.button_ids()[i];
            let mut put = |r: &Record| -> Result<()> {
                self.cmd(0x02, 0x0C, &[&[profile, id, 0], &r[..]].concat())?;
                check("按键", self.record(profile, id)?, r)
            };
            if let Err(e) = put(&want[i]) {
                let _ = put(&now[i]);
                return Err(e);
            }
        }
        Ok(())
    }

    // ---- 固件补丁 0B:86 ----

    fn hook(&mut self, args: &[u8]) -> Result<Args> {
        if self.0.product().firmware.is_none() {
            return Err(Error::Status(5)); // 没有补丁，不知道原厂固件会拿这条命令做什么
        }
        let a = self.cmd(0x0B, 0x86, args)?;
        if a[0] == ACK { Ok(a) } else { Err(Error::Status(5)) }
    }
    pub fn slot(&mut self) -> Result<Slot> {
        let a = self.hook(&[op::LOAD, 0, 0, 0, 0, 0, 0])?;
        let [magic, flags, deadzone, land_a, land_b, fps] = a[1..7].try_into().unwrap();
        let s = Slot { magic, flags, deadzone, land_a, land_b, fps, reserved: [0; 2] };
        Ok(if s.active() { s } else { Slot::EMPTY }) // 没有标记的残留字节不算设置
    }
    fn set_slot(&mut self, s: &Slot) -> Result<()> {
        if !s.active() {
            return self.clear_slot();
        }
        if !self.0.product().takes(s) {
            return invalid("这份传感器设置不是给这款鼠标的");
        }
        self.hook(&[op::STORE, s.flags, s.deadzone, s.land_a, s.land_b, s.fps])?;
        check("传感器设置", self.slot()?, s)
    }
    /// 救援：把高级传感器设置清回原厂。
    pub fn clear_slot(&mut self) -> Result<()> {
        self.hook(&[op::STORE, flag::CLEAR])?;
        check("传感器设置", self.slot()?.active(), &false)
    }
    /// 只有 Viper V4 Pro 弄清楚了怎么从寄存器看出扫描率。
    pub fn sensor_mode(&mut self) -> Result<[u8; 5]> {
        if self.0.product().trio {
            return Err(Error::Status(5));
        }
        let mut out = [0; 5];
        for (v, (bank, reg)) in out.iter_mut().zip(SYNC_REGS) {
            *v = self.hook(&[op::READ, bank, reg, 0])?[3];
        }
        Ok(out)
    }
}

fn percent(raw: u8) -> u8 {
    ((raw as u32 * 100 + 127) / 255) as u8
}
pub fn curve_ok(p: &[f32]) -> bool {
    p.len() == CURVE_POINTS && p.iter().all(|v| (0.10..=5.00).contains(v))
}
fn check<T: PartialEq>(what: &'static str, got: T, want: &T) -> Result<()> {
    if got == *want { Ok(()) } else { Err(Error::Mismatch(what)) }
}
