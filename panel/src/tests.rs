use crate::{mouse::*, sim::Sim};
use std::collections::BTreeMap;
use vv4_firmware::stock::{self, Edits, Jump};
use vv4_firmware::{Slot, dav2, flag, trio};

/// 期望字节来自对两份独立客户端源码和原厂固件的比对，不是由被测代码算出来的。
#[test]
fn report_vectors() {
    let v = |r: Report| (r[..13].to_vec(), r[89]);
    assert_eq!(v(encode(0x1F, 0, 0x87, 4, &[])), (vec![0, 0, 0x1F, 0, 0, 0, 4, 0, 0x87, 0, 0, 0, 0], 0x83));
    assert_eq!(v(encode(0xFF, 0, 0x93, 8, &[])), (vec![0, 0, 0xFF, 0, 0, 0, 8, 0, 0x93, 0, 0, 0, 0], 0x9B));
    assert_eq!(encode(0x1F, 0, 0x40, 2, &[1, 1])[89], 0x42);
    assert_eq!(encode(0x1F, 0x0B, 0x86, 4, &[1, 0x18, 0x41, 0x11])[89], 0xC0);
    assert_eq!(encode(0x1F, 0x0B, 0x86, 6, &[3, 0, 0, 2, 2, 4])[89], 0x8C);
    assert_eq!(encode(0x1F, 2, 0x0C, 10, &[1, 0x60, 0, 6, 1, 6])[89], 0x64);
}

#[test]
fn unset_lift_height() {
    let mut sim = Sim::new(false, true);
    for (cmd, args) in [(0x0B, [0, 4, 4, 0]), (0x05, [0, 4, 0, 0])] {
        sim.exchange(&encode(0x1F, 0x0B, cmd, 4, &args)).unwrap();
    }
    assert_eq!(Mouse(&mut sim).settings().lod, Some(Lod::Asymmetric { lift: 13, land: 12 }));
}

/// 第 `left` 条命令没有应答，其余正常
struct Flaky(Sim, usize);
impl Link for Flaky {
    fn product(&self) -> &'static Product {
        self.0.product
    }
    fn wired(&self) -> bool {
        self.0.wired()
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        self.1 = self.1.wrapping_sub(1);
        if self.1 == 0 { Err(Error::Timeout) } else { self.0.exchange(req) }
    }
}

#[test]
fn dropped_reply_keeps_edits() {
    for product in [&PRODUCTS[0], &PRODUCTS[6]] {
        let full = Mouse(&mut Sim::of(product, false, true)).settings();
        let last = (product, false, full.clone());
        std::thread::scope(|s| {
            for n in 1..70 {
                let (full, last) = (&full, &last);
                s.spawn(move || {
                    if let Ok(state) = crate::worker::read(&mut Flaky(Sim::of(product, false, true), n), Some(last)) {
                        assert!(!state.settings.lacks(full) && state.info.profile == 1, "第 {n} 条");
                    }
                });
            }
        });
    }
}

#[test]
fn stage_follows_mouse() {
    let old = Mouse(&mut Sim::new(false, true)).settings();
    let (mut draft, mut new) = (old.clone(), old.clone());
    draft.dpi.as_mut().unwrap().stages[3].x = 3000;
    new.dpi.as_mut().unwrap().active = 3;
    draft.follow(&old, &new);
    let dpi = draft.dpi.unwrap();
    assert_eq!((dpi.active, dpi.stages[3].x), (3, 3000));
}

#[test]
fn stale_reply_is_rejected() {
    let q = encode(0x1F, 0x0B, 0x86, 4, &[2, 24, 0x41, 0]);
    let mut r = encode(0x1F, 0x0B, 0x86, 4, &[0xAA, 24, 0x40, 0x41]);
    r[1] = 2;
    assert!(!is_reply(&q, &r)); // 上一条读的是 0x40
    r = encode(0x1F, 0x0B, 0x86, 4, &[0xAA, 24, 0x41, 0x11]);
    r[1] = 2;
    assert!(is_reply(&q, &r));
    r[20] ^= 1;
    assert!(!is_reply(&q, &r)); // 校验和不对
    assert!(is_read(&q));
    assert!(!is_read(&encode(0x1F, 0x0B, 0x86, 6, &[3])));
    assert!(!is_read(&encode(0x1F, 0, 0x40, 2, &[1, 1])));
}

fn changed(old: &Settings) -> Settings {
    let mut want = old.clone();
    want.rate = Some(4000);
    let dpi = want.dpi.as_mut().unwrap();
    dpi.stages.pop();
    dpi.stages[1] = Stage { x: 1234, y: 4321, extra: 800 };
    dpi.active = 1;
    want.lod = Some(Lod::Asymmetric { lift: 11, land: 3 });
    want.sleep_s = Some(600);
    want.low_battery = Some(20);
    want.leds = want.leds.map(|_| [3, 2, 0]);
    want.angle = want.angle.map(|_| -6);
    if want.dynamic.is_some() {
        want.dynamic = Some(Dynamic { enabled: true, mode: 3, thresholds: [5, 0, 250, 15] });
        want.curve = Some((0..250).map(|i| 0.5 + i as f32 / 100.0).collect());
    }
    want.buttons.as_mut().unwrap()[4] = [2, 2, 1, 6, 0, 0, 0];
    want
}

#[test]
fn apply_everything_and_read_back() {
    for wired in [true, false] {
        let mut sim = Sim::new(wired, true);
        let mut m = Mouse(&mut sim);
        let now = m.settings();
        assert_eq!(now.leds.is_some(), !wired);
        assert_eq!(now.curve, None); // 出厂读不到曲线
        assert!([now.rate.is_some(), now.dpi.is_some(), now.lod.is_some(), now.sleep_s.is_some(), now.low_battery.is_some(),
            now.angle.is_some(), now.dynamic.is_some(), now.buttons.is_some(), now.slot.is_some()].iter().all(|&b| b));
        let mut want = changed(&now);
        want.slot = Some(Slot { flags: 0x1D, deadzone: 0, land_b: 2, fps: 4, ..Slot::STOCK });
        let done = m.apply(&now, &want).unwrap();
        assert_eq!(done.len(), 10 + !wired as usize);
        assert_eq!(m.settings(), want);
        assert_eq!(classify(m.sensor_mode().unwrap()), Some((16000, false)));

        // 没有差异就一个写命令都不发
        sim.writes.clear();
        assert_eq!(Mouse(&mut sim).apply(&want, &want), Ok(vec![]));
        assert_eq!(sim.writes, []);
    }
}

/// 上一代鼠标插线时只能用老的回报率命令
#[test]
fn viper_v3_pro() {
    for wired in [true, false] {
        let mut sim = Sim::of(&PRODUCTS[1], wired, false);
        sim.rate = 8;
        let mut m = Mouse(&mut sim);
        let info = m.info().unwrap();
        assert_eq!((info.product.name, info.max_rate, info.edition), ("Viper V3 Pro", if wired { 1000 } else { 8000 }, 0));
        let now = m.settings();
        assert_eq!((now.leds, now.slot), (None, None));
        let rate = |hz| Settings { rate: Some(hz), ..now.clone() };
        assert_eq!(m.apply(&now, &rate(500)), Ok(vec!["回报率"]));
        assert_eq!(m.settings(), rate(500));
        assert_eq!(m.apply(&rate(500), &rate(8000)).is_err(), wired);
        let mut fast = now.clone();
        fast.dpi.as_mut().unwrap().stages[0].x = 35050; // V4 Pro 可以，它不行
        assert!(m.apply(&now, &fast).is_err());
    }
}

/// 另外几款的补丁：能存、能读、能关掉；毒蝰 V4 Pro 的设置写不进去
#[test]
fn trio_slot() {
    for product in PRODUCTS.iter().filter(|p| p.trio && !p.dav2()) {
        let mut sim = Sim::of(product, false, true);
        let mut m = Mouse(&mut sim);
        assert_eq!(m.info().unwrap().version, vv4_firmware::VERSION);
        let now = m.settings();
        assert_eq!(now.slot, Some(Slot::EMPTY));
        let with = |slot| Settings { slot: Some(slot), ..now.clone() };
        let tuned = Slot { flags: flag::SYNC_OFF, deadzone: 3, land_a: 2, land_b: 2, ..trio::STOCK };
        m.apply(&now, &with(tuned)).unwrap();
        assert_eq!(m.settings(), with(tuned));
        for bad in [Slot::STOCK, Slot { fps: 3, ..trio::STOCK }, Slot { land_a: 9, ..trio::STOCK }] {
            assert!(matches!(m.apply(&with(tuned), &with(bad)), Err((_, Error::Invalid(_)))), "{bad:?}");
        }
        m.apply(&with(tuned), &now).unwrap();
        assert_eq!(m.settings().slot, Some(Slot::EMPTY));
        assert_eq!((sim.regs[&(6, 0x6B)] & 0x3F, sim.regs[&(13, 0x48)]), (32, 0xFD));
    }
}

/// DeathAdder V2 Pro 和别的几款不一样的地方：传感器设置、抬起高度、多出来的键、板载档案
#[test]
fn deathadder_v2_pro() {
    let product = &PRODUCTS[6];
    let mut sim = Sim::of(product, false, true);
    sim.profile = 2;
    let mut m = Mouse(&mut sim);
    assert_eq!((m.info().unwrap().profile, m.info().unwrap().max_rate), (2, 1000));
    let now = m.settings();
    assert_eq!((now.slot, now.lod, now.buttons.as_ref().unwrap().len()), (Some(Slot::EMPTY), Some(Lod::Symmetric(1)), 10));

    let mut want = Settings { rate: Some(500), lod: Some(Lod::Symmetric(2)), ..changed(&now) };
    want.slot = Some(Slot { flags: dav2::FLAGS, ..dav2::STOCK });
    want.buttons.as_mut().unwrap()[5..8].copy_from_slice(&[PROFILE_CYCLE, DPI_CYCLE, [1, 1, 1, 0, 0, 0, 0]]);
    m.apply(&now, &want).unwrap();
    assert_eq!(m.settings(), want);
    let back = Settings { slot: Some(Slot::EMPTY), ..want.clone() };
    m.apply(&want, &back).unwrap();
    assert_eq!(m.settings(), back);
    // 做不到的不写
    for bad in [
        Settings { slot: Some(trio::STOCK), ..back.clone() },
        Settings { slot: Some(Slot { flags: flag::NO_DOWNSHIFT, ..dav2::STOCK }), ..back.clone() },
        Settings { lod: Some(Lod::Asymmetric { lift: 12, land: 11 }), ..back.clone() },
    ] {
        assert!(matches!(m.apply(&back, &bad), Err((_, Error::Invalid(_)))), "{bad:?}");
    }
    assert!(!sim.writes.iter().any(|w| (w.0, w.1) == (0x0B, 0x03)));
    // 固件不查档案号，读到不对的就什么都不能写
    for profile in [0, 6] {
        sim.profile = profile;
        sim.writes.clear();
        assert!(Mouse(&mut sim).apply(&back, &want).is_err() && sim.writes.is_empty());
    }

    // 和按键多少不一样的鼠标互相导入，只有前五个键跟着走；换档案只有它能用
    let other = Mouse(&mut Sim::new(true, true)).settings();
    let mut file = other.clone();
    file.buttons.as_mut().unwrap()[4] = [0; 7];
    file.lod = Some(Lod::Asymmetric { lift: 12, land: 11 });
    let mut draft = back.clone();
    draft.import(&file, product);
    let (keys, old) = (draft.buttons.unwrap(), back.buttons.as_ref().unwrap());
    assert_eq!((keys[4], &keys[5..], draft.lod), ([0; 7], &old[5..], back.lod));
    let mut file = back.clone();
    file.buttons.as_mut().unwrap()[3] = PROFILE_CYCLE;
    let mut draft = other.clone();
    draft.import(&file, &PRODUCTS[0]);
    draft.import(&Settings { buttons: Some(vec![]), ..Default::default() }, &PRODUCTS[0]); // 坏文件
    let (keys, old) = (draft.buttons.unwrap(), other.buttons.as_ref().unwrap());
    assert_eq!((keys[3], keys[4], &keys[5..]), (old[3], back.buttons.as_ref().unwrap()[4], &old[5..]));
}

#[test]
fn unknown_values_are_never_written() {
    let mut sim = Sim::new(true, false);
    let mut want = changed(&Mouse(&mut sim).settings());
    want.slot = Some(Slot::STOCK);
    want.curve = None;
    let blind = Settings::default();
    assert_eq!(Mouse(&mut sim).apply(&blind, &want), Ok(vec![]));
    assert_eq!(sim.writes, []);
}

#[test]
fn failure_stops_the_batch() {
    let mut sim = Sim::new(true, true);
    let now = Mouse(&mut sim).settings();
    sim.fail = Some((4, 6));
    let (done, e) = Mouse(&mut sim).apply(&now, &changed(&now)).unwrap_err();
    assert_eq!((done, e), (vec!["回报率"], Error::Status(3)));
    assert_eq!(sim.writes.last(), Some(&(4, 6, 1)));
}

#[test]
fn out_of_range_values_are_refused_before_sending() {
    let mut sim = Sim::new(false, true);
    let now = Mouse(&mut sim).settings();
    let bad: [fn(&mut Settings); 16] = [
        |s| s.buttons.as_mut().unwrap()[3] = [0x0C, 1, 1, 0, 0, 0, 0], // HyperShift
        |s| s.buttons.as_mut().unwrap()[3] = [6, 2, 3, 0, 0, 0, 0],    // 跳到第 0 档
        |s| s.buttons.as_mut().unwrap()[3] = [1, 1, 17, 0, 0, 0, 0],
        |s| s.rate = Some(3000),
        |s| s.dpi.as_mut().unwrap().stages[0].x = 99,
        |s| s.dpi.as_mut().unwrap().stages.clear(),
        |s| s.dpi.as_mut().unwrap().active = 5,
        |s| s.lod = Some(Lod::Asymmetric { lift: 5, land: 5 }),
        |s| s.sleep_s = Some(14),
        |s| s.low_battery = Some(4),
        |s| s.leds = Some([5, 0, 0]),
        |s| s.angle = Some(45),
        |s| s.dynamic = Some(Dynamic { enabled: true, mode: 4, thresholds: [0; 4] }),
        |s| s.curve = Some(vec![1.0; 249]),
        |s| s.curve = Some(vec![f32::NAN; 250]),
        |s| s.buttons.as_mut().unwrap()[0] = [0; 7], // 没有左键了
    ];
    for (i, f) in bad.iter().enumerate() {
        let mut want = now.clone();
        f(&mut want);
        sim.writes.clear();
        assert!(matches!(Mouse(&mut sim).apply(&now, &want), Err((_, Error::Invalid(_)))), "用例 {i}");
        assert_eq!(sim.writes, [], "用例 {i}");
    }
    // 固件自己也会拒绝非法的槽
    let want = Settings { slot: Some(Slot { deadzone: 0x40, ..Slot::STOCK }), ..now.clone() };
    assert_eq!(Mouse(&mut sim).apply(&now, &want).unwrap_err().1, Error::Status(3));
    assert_eq!(sim.hook, Some(Slot::EMPTY));
}

/// 改动态灵敏度会清空固件里的曲线，没改过的曲线要跟着重写
#[test]
fn curve_survives_a_dynamic_change() {
    let mut sim = Sim::new(true, false);
    let mut m = Mouse(&mut sim);
    let mut want = m.settings();
    want.curve = Some(curve_from([0.5, 1.0, 1.5, 2.0, 2.5]));
    let now = m.settings();
    m.apply(&now, &want).unwrap();
    let now = m.settings();
    let mut want = now.clone();
    want.dynamic.as_mut().unwrap().thresholds[0] ^= 1;
    m.apply(&now, &want).unwrap();
    assert!(now.curve.is_some() && m.settings() == want);
}

#[test]
fn left_click_moves_without_a_gap() {
    let mut sim = Sim::new(true, false);
    let now = Mouse(&mut sim).settings();
    let mut want = now.clone();
    let b = want.buttons.as_mut().unwrap();
    (b[0], b[1]) = (b[1], b[0]);
    Mouse(&mut sim).apply(&now, &want).unwrap();
    assert_eq!(Mouse(&mut sim).settings().buttons, want.buttons);
    // 第一条写的是右键 -> 左键
    let mut sim = Sim::new(true, false);
    sim.fail = Some((2, 0x0C));
    assert!(Mouse(&mut sim).apply(&now, &want).is_err());
    assert_eq!(Mouse(&mut sim).settings().buttons, now.buttons);
}

#[test]
fn stock_firmware_has_no_slot() {
    let mut sim = Sim::new(true, false);
    let mut m = Mouse(&mut sim);
    assert_eq!(m.settings().slot, None);
    assert_eq!(m.clear_slot(), Err(Error::Status(3)));
}

/// 关掉鼠标时接收器还插着，要靠问接收器才知道
#[test]
fn switched_off_mouse_is_noticed() {
    for (wired, product) in [(true, 0), (false, 0), (false, 5), (false, 6)] {
        let mut sim = Sim::of(&PRODUCTS[product], wired, false);
        assert!(!Mouse(&mut sim).lost());
        sim.off = true;
        assert_eq!(Mouse(&mut sim).lost(), !wired);
        assert_eq!(Mouse(&mut sim).info().err(), Some(Error::Asleep));
    }
}

#[test]
fn clear_slot_rescues() {
    let mut sim = Sim::new(true, true);
    let mut m = Mouse(&mut sim);
    let now = m.settings();
    let want = Settings { slot: Some(Slot { flags: 0x18, ..Slot::STOCK }), ..now.clone() };
    m.apply(&now, &want).unwrap();
    m.clear_slot().unwrap();
    assert_eq!(m.settings().slot, Some(Slot::EMPTY));
}

#[test]
fn flash_messages() {
    use crate::worker::flash_result;
    let (stock, ours) = ([1, 4, 1], vv4_firmware::VERSION);
    let ok = |v: &str| Ok(format!("刷入成功：v{v}"));
    assert_eq!(flash_result(ours, stock, ours, Some(true)), ok("6.94.20"));
    assert_eq!(flash_result(ours, stock, ours, Some(false)), ok("6.94.20")); // 版本变了就够了
    assert_eq!(flash_result(ours, ours, ours, Some(true)), ok("6.94.20"));
    assert_eq!(flash_result(stock, ours, stock, Some(true)), ok("1.04.01"));
    assert_eq!(flash_result(ours, ours, ours, Some(false)), Err("没查到刷入记录，当前是 v6.94.20".into()));
    assert_eq!(flash_result(ours, stock, stock, Some(false)), Err("没有刷入，仍是 v1.04.01".into()));
    // 另外几款的更新器不写日志：版本没变就只说现在是什么
    assert_eq!(flash_result(ours, stock, ours, None), ok("6.94.20"));
    assert_eq!(flash_result(ours, ours, ours, None), Ok("当前固件 v6.94.20".into()));
    assert_eq!(flash_result(ours, stock, stock, None), Err("没有刷入，仍是 v1.04.01".into()));
}

#[test]
fn simulated_restart_matches_expectation() {
    for (hz, code) in RATES {
        for (wired, fps, off) in (0..16).map(|i| (i & 1 != 0, [0, 2, 3, 4][i >> 2], i & 2 != 0)) {
            let flags = if off { flag::SYNC_OFF } else { 0 } | if fps == 4 { flag::SCAN_16K } else { 0 };
            let slot = Slot { flags, fps, ..Slot::STOCK };
            let mut sim = Sim::new(wired, true);
            (sim.rate, sim.hook) = (code, Some(slot));
            sim.restart();
            assert_eq!(classify(Mouse(&mut sim).sensor_mode().unwrap()), Some(expected_mode(hz, wired, slot)), "{hz} {wired} {slot:?}");
        }
    }
}

#[test]
fn sensor_mode_table() {
    for (regs, want) in [
        ([0x41, 0x10, 0x80, 0x64, 2], Some((16000, true))), ([0x00, 0x10, 0x80, 0x64, 2], Some((16000, false))),
        ([0x41, 0x11, 0x80, 0x64, 2], Some((8000, true))), ([0x00, 0x11, 0x80, 0x64, 2], Some((8000, false))),
        ([0x41, 0x12, 0, 0x32, 2], Some((4000, true))), ([0x00, 0x12, 0, 0x32, 2], Some((4000, false))),
        ([0x41, 0x13, 0, 0x19, 2], Some((2000, true))), ([0x00, 0x13, 0, 0x19, 2], Some((2000, false))),
        ([0x41, 0x14, 0, 0x19, 2], Some((1000, true))), ([0x00, 0x14, 0, 0x19, 2], Some((1000, false))),
        ([0x41, 0x14, 0, 0x0D, 2], Some((1000, true))),
        ([0x41, 0x11, 0, 0x64, 2], None), ([0x00, 0x11, 0, 0x64, 2], None), ([0x00, 0x14, 0, 0x0D, 2], None), ([0x41, 0x11, 0x80, 0x32, 2], None), ([0; 5], None),
    ] {
        assert_eq!(classify(regs), want, "{regs:02x?}");
    }
    let slot = |flags, fps| Slot { flags, fps, ..Slot::STOCK };
    for (rate, wired, s, want) in [
        (8000, false, Slot::EMPTY, (8000, true)),
        (1000, false, Slot::EMPTY, (1000, true)),
        (1000, true, Slot::EMPTY, (8000, true)),
        (4000, false, slot(flag::SCAN_16K, 4), (16000, true)),
        (4000, false, slot(flag::SCAN_16K | flag::SYNC_OFF, 4), (16000, false)),
        (2000, false, slot(flag::SYNC_OFF, 2), (4000, false)),
        (8000, false, slot(0, 2), (8000, true)),
        (1000, false, slot(flag::SYNC_OFF, 3), (8000, false)),
    ] {
        assert_eq!(expected_mode(rate, wired, s), want, "{rate} {wired} {s:?}");
    }
}

#[test]
fn profile_round_trip() {
    let mut sim = Sim::new(false, true);
    let mut s = changed(&Mouse(&mut sim).settings());
    s.slot = Some(Slot { flags: 0x1D, ..Slot::STOCK });
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
    // 标记无效的槽等于关闭
    assert_eq!(serde_json::from_str::<Settings>(r#"{"slot":[1,0]}"#).unwrap().slot, Some(Slot::EMPTY));
    assert_eq!(serde_json::from_str::<Settings>(r#"{"rate":1000}"#).unwrap(), Settings { rate: Some(1000), ..Default::default() });
}

/// 把协议层接到 tools/emu.py：应答来自打过补丁的真实固件镜像，而不是 sim.rs 里我们自己的理解。
struct Emu {
    product: &'static Product,
    wired: bool,
    child: std::process::Child,
    out: std::io::BufReader<std::process::ChildStdout>,
    path: std::path::PathBuf,
}
impl Emu {
    fn new(product: &'static Product, patched: bool, link: &str) -> Self {
        use std::process::*;
        let firmware = product.firmware.unwrap();
        let updater = crate::patch::tests::updater(firmware);
        let mut image = firmware.extract_image(&updater).unwrap();
        if patched {
            image = firmware.patch_image(&image).unwrap();
        }
        let path = std::env::temp_dir().join(format!("{}-{}-{:?}-{patched}-{link}.bin", firmware.stem, std::process::id(), std::thread::current().id()));
        std::fs::write(&path, image).unwrap();
        let script = if product.trio { "emu_trio.py" } else { "emu.py" };
        let python = std::env::var("VV4_PYTHON").expect("设置 VV4_PYTHON 为装了 unicorn 的 python");
        let mut child = Command::new(python)
            .args(["-I", &format!(concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/{}"), script)])
            .arg(&path)
            .args(["--serve", link])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        Emu { product, wired: link == "wired", child, out, path }
    }
    fn ok(&mut self, text: &str) {
        assert_eq!(self.line(text), "ok", "{text}");
    }
    fn peek<const N: usize>(&mut self, at: u32) -> [u8; N] {
        let hex = self.line(&format!("peek {at:x} {N:x}"));
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }
    fn poke(&mut self, at: u32, val: u8) {
        self.ok(&format!("poke {at:x} {val:02x}"));
    }
    /// (bank, 寄存器) -> 值
    fn regs(&mut self) -> BTreeMap<(u8, u8), u8> {
        let all = self.line("regs");
        all.split(' ').map(|r| u32::from_str_radix(r, 16).unwrap().to_be_bytes()).map(|[_, b, r, v]| ((b, r), v)).collect()
    }
    fn line(&mut self, text: &str) -> String {
        use std::io::{BufRead, Write};
        writeln!(self.child.stdin.as_mut().unwrap(), "{text}").unwrap();
        let mut s = String::new();
        self.out.read_line(&mut s).unwrap();
        s.trim().to_owned()
    }
}
impl Drop for Emu {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.path);
    }
}
impl Link for Emu {
    fn product(&self) -> &'static Product {
        self.product
    }
    fn wired(&self) -> bool {
        self.wired
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        if req[2] == 0xFF {
            return Err(Error::Asleep); // 接收器是另一颗芯片，这里没有模拟
        }
        let hex: String = req.iter().map(|b| format!("{b:02x}")).collect();
        let reply = self.line(&hex);
        assert!(!reply.starts_with("error"), "{:02x?} -> {reply}", &req[..16]);
        let r: Vec<u8> = (0..REPORT).map(|i| u8::from_str_radix(&reply[2 * i..2 * i + 2], 16).unwrap()).collect();
        let r: Report = r.try_into().unwrap();
        assert!(is_reply(req, &r), "应答不匹配 {:02x?} -> {:02x?}", &req[..16], &r[..16]);
        if r[1] == 2 { Ok(r[9..89].try_into().unwrap()) } else { Err(Error::Status(r[1])) }
    }
}

/// 另外几款：每种连接、原厂和打过补丁的，设置都能写进去、读回来、重启后还在。
/// `limits` 是三种连接的 (面板列出的最高回报率, 固件实际接受的)。
fn trio_end_to_end(product: &'static Product, limits: [(u32, u32); 3]) {
    let mut tuned = Slot { flags: flag::SYNC_OFF | flag::SCAN_16K, deadzone: 0, land_a: trio::NO_SMOOTHING, land_b: trio::NO_SMOOTHING, ..trio::STOCK };
    let mut lods = vec![Lod::Symmetric(0), Lod::Symmetric(2), Lod::Asymmetric { lift: 26, land: 25 }, Lod::Asymmetric { lift: 2, land: 1 }, Lod::Symmetric(1)];
    if product.dav2() {
        tuned = Slot { flags: dav2::FLAGS, ..dav2::STOCK };
        lods.retain(|l| matches!(l, Lod::Symmetric(_)));
    }
    for (link, (listed, max_rate)) in ["wired", "dongle", "wireless"].into_iter().zip(limits) {
        for patched in [false, true] {
            let case = format!("{} {link} {patched}", product.name);
            let mut emu = Emu::new(product, patched, link);
            let mut m = Mouse(&mut emu);
            let info = m.info().unwrap();
            let version = if patched { vv4_firmware::VERSION } else { product.firmware.unwrap().stock };
            assert_eq!((info.version, info.max_rate), (version, listed), "{case}");
            let now = m.settings();
            assert_eq!((now.rate, now.sleep_s, now.slot), (Some(1000), Some(300), patched.then_some(Slot::EMPTY)), "{case}");
            assert_eq!((now.angle.is_some(), now.dynamic.is_some()), (product.tuning, product.tuning), "{case}");
            assert_eq!(now.dpi.as_ref().unwrap().stages.iter().map(|s| s.x).collect::<Vec<_>>(), [400, 800, 1600, 3200, 6400]);
            let mut want = changed(&now);
            want.rate = Some(if max_rate == 1000 { 500 } else { 4000 });
            want.lod = want.lod.map(|l| if lods.contains(&Lod::Asymmetric { lift: 2, land: 1 }) { l } else { lods[1] });
            want.slot = patched.then_some(tuned);
            let done = m.apply(&now, &want).unwrap_or_else(|e| panic!("{case}: {e:?}"));
            assert_eq!(done.len(), 6 + 3 * product.tuning as usize + patched as usize, "{case} {done:?}");
            assert_eq!(m.settings(), want, "{case}");
            for (hz, _) in RATES {
                let now = m.settings();
                let done = m.apply(&now, &Settings { rate: Some(hz), ..now.clone() });
                assert_eq!(done.is_ok(), hz <= max_rate, "{case} {hz}: {done:?}");
            }
            for &lod in &lods {
                let now = m.settings();
                m.apply(&now, &Settings { lod: Some(lod), ..now.clone() }).unwrap_or_else(|e| panic!("{case} {lod:?}: {e:?}"));
            }
            // 正常关机再开机后，除曲线外都还在
            let before = m.settings();
            emu.ok("reboot");
            let mut m = Mouse(&mut emu);
            let after = m.settings();
            assert_eq!(after, Settings { curve: after.curve.clone(), ..before }, "{case}");
            if patched {
                // 工厂测试命令让位给了载荷，只能回“不支持”；改寄存器的命令这几款都没有
                let mut ask = |class, cmd, args: &[u8]| m.0.exchange(&encode(0x1F, class, cmd, args.len() as u8, args));
                if !product.dav2() {
                    assert_eq!(ask(0xFE, 0x80, &[0]), Err(Error::Status(5)), "{case}");
                }
                assert_eq!(ask(0x0B, 0x86, &[1, 0, 0x40, 0]), Err(Error::Status(5)), "{case}");
                m.apply(&after, &Settings { slot: Some(Slot::EMPTY), ..after.clone() }).unwrap();
                emu.ok("reboot");
                assert_eq!(Mouse(&mut emu).settings().slot, Some(Slot::EMPTY), "{case}");
            }
        }
    }
}

/// 原厂固件里和挂钩有关、能单独拿出来跑的几处
struct Spots {
    edits: &'static Edits,
    select: u32,
    mode: u32,
    link: u32,
    /// 插线时 `link` 是几；无线都是 1
    plugged: u8,
    threshold: u32,
    battery: u32,
    /// 跑之前先写的内存：没有模拟的中断本来会写它们
    setup: Option<(u32, u8)>,
    /// 要跑的代码（分号隔开几段），以及载荷要不要让主循环重配一遍模式
    runs: &'static [(&'static str, bool)],
}

/// 挂钩点逐个跑一遍，和原厂比每一个传感器寄存器：没有设置时完全一样，有设置时只差设置的那几项。
fn trio_hooks(product: &'static Product, s: Spots) {
    let mut stock = Emu::new(product, false, "wireless");
    let mut ours = Emu::new(product, true, "wireless");
    let hook = s.edits.hooks.iter().find(|h| h.to == s.select).unwrap();
    let select = |e: &mut Emu| match hook.kind {
        Jump::Pointer => format!("{:x} 0", u32::from_le_bytes(e.peek(hook.at)) & !1),
        _ => format!("{:x} {:x}", hook.at, hook.at + 4),
    };
    let tuned = Slot { flags: flag::SYNC_OFF | flag::SCAN_16K, deadzone: 0x11, land_a: trio::NO_SMOOTHING, land_b: trio::NO_SMOOTHING, ..trio::STOCK };
    let resting = |slot: Slot| slot.active() && slot.flags & flag::DISABLE_REST == 0;
    // 进入休息的时间，原厂打开休息模式时一起写。关掉后还留着，原厂睡过一次后也是这样，所以休息关着时不比
    let regs_of = |e: &mut Emu, slot| {
        let mut regs = e.regs();
        regs.retain(|k, _| resting(slot) || !matches!(k, (0, 0x77 | 0x7A..=0x7C)));
        regs
    };
    let expect = |mut regs: BTreeMap<(u8, u8), u8>, slot: Slot| {
        if resting(slot) {
            regs.extend((0x77..=0x7C).map(|r| (0, r)).zip([0x28, 1, 0x9C, 1, 0x4F, 5]));
        }
        if slot.active() {
            let old = |k| regs.get(&k).copied().unwrap_or(0);
            let rest = old((0, 0x40)) & 0x7F | (slot.flags & flag::DISABLE_REST) << 7;
            let still = old((6, 0x6B)) & 0xC0 | slot.deadzone;
            let sync = if slot.flags & flag::SYNC_OFF != 0 { 0xFC } else { 0xFD };
            regs.extend([((0, 0x40), rest), ((6, 0x6B), still), ((13, 0x48), sync)]);
            if slot.land_a != trio::FOLLOW {
                regs.extend([((12, 0x4D), 2), ((24, 0x54), 2)]);
            }
        }
        regs
    };
    for (lod, slot) in [Lod::Symmetric(1), Lod::Asymmetric { lift: 11, land: 3 }]
        .into_iter()
        .flat_map(|lod| [Slot::EMPTY, trio::STOCK, tuned, Slot::EMPTY].map(|slot| (lod, slot)))
    {
        for (e, slot) in [(&mut stock, None), (&mut ours, Some(slot))] {
            let mut m = Mouse(e);
            let now = m.settings();
            m.apply(&now, &Settings { lod: Some(lod), slot, ..now.clone() }).unwrap();
        }
        if slot.active() {
            assert_eq!(ours.peek(s.mode), [0xFF], "{slot:?}"); // 保存后马上重配，不用等重启
        }
        for &(run, again) in s.runs {
            for e in [&mut stock, &mut ours] {
                if let Some((at, val)) = s.setup {
                    e.poke(at, val);
                }
                e.poke(s.link, s.plugged);
                e.poke(s.mode, 1);
                run.split(';').for_each(|r| e.ok(&format!("run {r}")));
            }
            assert_eq!(regs_of(&mut ours, slot), expect(regs_of(&mut stock, slot), slot), "{run} {lod:?} {slot:?}");
            let mode = if again && slot.active() { [0xFF] } else { stock.peek(s.mode) };
            assert_eq!(ours.peek(s.mode), mode, "{run} {lod:?} {slot:?}");
        }
        for (link, battery, dpi) in [(1, 200, 800), (1, 200, 5000), (1, 200, 12000), (1, 1, 800), (s.plugged, 200, 800), (1, 200, 800)] {
            // 选了“始终最高”，无线又有电时，该和原厂插线时一样
            let fast = slot.active() && slot.flags & flag::SCAN_16K != 0 && battery == 200;
            for (e, link) in [(&mut stock, if fast { s.plugged } else { link }), (&mut ours, link)] {
                for (at, val) in [(s.link, link), (s.battery, battery), (s.threshold, 50), (s.mode, 0xFF)] {
                    e.poke(at, val);
                }
                let run = format!("run {} {dpi:x} {dpi:x}", select(e));
                e.ok(&run);
            }
            let case = format!("{link} {battery} {dpi} {lod:?} {slot:?}");
            assert_eq!(regs_of(&mut ours, slot), expect(regs_of(&mut stock, slot), slot), "{case}");
            assert_eq!(ours.peek::<1>(s.mode), stock.peek(s.mode), "{case}");
            assert_ne!(ours.peek(s.mode), [0xFF], "{case}"); // 否则每一圈都会重配
        }
    }
}

#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn viper_v3_pro_firmware() {
    trio_end_to_end(&PRODUCTS[1], [(1000, 1000), (1000, 1000), (8000, 8000)]);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v4_pro_firmware() {
    trio_end_to_end(&PRODUCTS[2], [(8000, 8000), (8000, 1000), (8000, 8000)]);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v3_pro_firmware() {
    trio_end_to_end(&PRODUCTS[3], [(1000, 1000); 3]);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn viper_v3_pro_hooks() {
    use stock::viper_v3_pro::*;
    trio_hooks(&PRODUCTS[1], Spots {
        edits: &EDITS, select: SELECT, mode: CURRENT_MODE, link: LINK, plugged: 4, threshold: THRESHOLD, battery: BATTERY, setup: None,
        // 传感器复位的后半段、高速模式、睡醒、换连接方式。复位的前半段要等定时器中断，没有模拟
        runs: &[("20020e3c 0", true), ("20021ef2 0", true), ("2002b928 2002b92c", false), ("20025802 0 1", false)],
    });
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v4_pro_hooks() {
    use stock::deathadder_v4_pro::*;
    trio_hooks(&PRODUCTS[2], Spots {
        edits: &EDITS, select: SELECT, mode: CURRENT_MODE, link: LINK, plugged: 4, threshold: THRESHOLD, battery: BATTERY,
        setup: Some((READY, 1)),
        // 传感器复位、高速模式、睡醒、换连接方式
        runs: &[("e084c94 0", true), ("e083920 0", true), ("e08497c 0", false), ("e080470 0 1", false)],
    });
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v3_pro_hooks() {
    use stock::deathadder_v3_pro::*;
    trio_hooks(&PRODUCTS[3], Spots {
        edits: &EDITS, select: SELECT, mode: CURRENT_MODE, link: LINK, plugged: 3, threshold: THRESHOLD, battery: BATTERY,
        setup: Some((0x2000_0025, 0x80)),
        // 传感器复位、高速模式、睡醒。这款复位时原厂自己会让模式重配，到那时才重放设置
        runs: &[("20021840 0;2001498a 2001498e 320 320", false), ("2001238a 0", false), ("200227bc 200227c0", false)],
    });
}

#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn viper_v2_pro_firmware() {
    trio_end_to_end(&PRODUCTS[5], [(1000, 1000); 3]);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn viper_v2_pro_hooks() {
    use stock::viper_v2_pro::*;
    trio_hooks(&PRODUCTS[5], Spots {
        edits: &EDITS, select: SELECT, mode: CURRENT_MODE, link: LINK, plugged: 3, threshold: THRESHOLD, battery: BATTERY,
        setup: Some((0x2000_3025, 0x80)),
        // 传感器复位、高速模式、睡醒
        runs: &[("2002d2f8 0", false), ("20021dfa 0", false), ("2002dd24 2002dd28", false)],
    });
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v2_pro_firmware() {
    trio_end_to_end(&PRODUCTS[6], [(1000, 1000); 3]);
    // 换到第 2 个板载档案，改的就是第 2 个
    let mut emu = Emu::new(&PRODUCTS[6], true, "wired");
    let mut ask = |class, cmd, args: &[u8]| emu.exchange(&encode(0x1F, class, cmd, args.len() as u8, args)).unwrap();
    ask(5, 2, &[2]);
    ask(5, 4, &[2]);
    let mut m = Mouse(&mut emu);
    assert_eq!(m.info().unwrap().profile, 2);
    let now = m.settings();
    let want = Settings { rate: Some(500), lod: Some(Lod::Symmetric(2)), slot: Some(dav2::STOCK), ..changed(&now) };
    m.apply(&now, &want).unwrap();
    assert_eq!(m.settings(), want);
    m.0.exchange(&encode(0x1F, 5, 4, 1, &[1])).unwrap();
    let first = m.settings();
    assert_eq!((&first.rate, &first.dpi, &first.buttons), (&now.rate, &now.dpi, &now.buttons));

    // 读到一半、写到一半按了底部键，两个档案的设置都不能串
    let to = |emu: &mut Emu, n| emu.exchange(&encode(0x1F, 5, 4, 1, &[n])).unwrap();
    for n in 1..=30 {
        to(&mut emu, 1);
        let state = crate::worker::read(&mut Pressed(&mut emu, n), None).unwrap();
        assert_eq!(state.settings, if state.info.profile == 1 { first.clone() } else { want.clone() }, "第 {n} 条");
    }
    let mine = Settings { rate: Some(250), ..changed(&first) };
    let mine = Settings { lod: first.lod, dpi: Some(Dpi { active: 0, ..mine.dpi.unwrap() }), ..mine };
    for n in 2..=20 {
        to(&mut emu, 1);
        let old = Mouse(&mut emu).settings();
        let _ = Mouse(&mut Pressed(&mut emu, n)).apply(&old, if n % 2 == 0 { &mine } else { &first });
        to(&mut emu, 2);
        let second = Mouse(&mut emu).settings();
        assert_eq!((second.dpi, second.buttons), (want.dpi.clone(), want.buttons.clone()), "第 {n} 条");
    }
}

/// 第几条命令之前按一下 DeathAdder V2 Pro 的底部键，换到档案 2
struct Pressed<'a>(&'a mut Emu, usize);
impl Link for Pressed<'_> {
    fn product(&self) -> &'static Product {
        self.0.product
    }
    fn wired(&self) -> bool {
        self.0.wired
    }
    fn exchange(&mut self, req: &Report) -> Result<Args> {
        self.1 = self.1.wrapping_sub(1);
        if self.1 == 0 {
            self.0.exchange(&encode(0x1F, 5, 4, 1, &[2]))?;
        }
        self.0.exchange(req)
    }
}

/// 挂钩点逐个跑一遍，和原厂比每一个传感器寄存器：没有设置时完全一样，有设置时只差设置的那几项。
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn deathadder_v2_pro_hooks() {
    use stock::deathadder_v2_pro::*;
    const LINK: u32 = 0x2000_305C;
    let mut stock = Emu::new(&PRODUCTS[6], false, "dongle");
    let mut ours = Emu::new(&PRODUCTS[6], true, "dongle");
    let regs_of = |e: &mut Emu| {
        let mut regs = e.regs();
        regs.entry((0, 0x56)).or_insert(0x0D); // 原厂从来不写它，这是芯片的初值
        regs
    };
    let all = [flag::DISABLE_REST, flag::ANGLE_SNAP, flag::SCAN_16K, flag::SYNC_OFF, dav2::FLAGS];
    let tuned = all.map(|flags| Slot { flags, ..dav2::STOCK });
    for slot in [Slot::EMPTY, dav2::STOCK].into_iter().chain(tuned).chain([Slot::EMPTY]) {
        let mut m = Mouse(&mut ours);
        let now = m.settings();
        m.apply(&now, &Settings { slot: Some(slot), ..now.clone() }).unwrap();
        // 保存后马上生效，和重启后一样。进入休息的时间留着上次的，不比
        let [saved, again] = ["regs", "reboot"].map(|run| {
            stock.line(run); // 后面还要接着比，两边走一样的路
            ours.line(run);
            let mut regs = regs_of(&mut ours);
            regs.retain(|k, _| !matches!(k, (0, 0x77..=0x7C)));
            regs
        });
        assert_eq!(saved, again, "{slot:?}");
        for link in [1, 4, 1] {
            let has = |bit| slot.active() && slot.flags & bit != 0;
            let fast = has(flag::SCAN_16K) && link == 1;
            let swap = |run: &str, more: &str| if fast { format!("{run};{more}") } else { run.to_owned() };
            for (name, run, same) in [
                ("传感器复位", "4e2e4 0", swap("4e2e4 0", "28a88 0")),
                ("换连接", "3c58c 3c590", swap("3c58c 3c590", "28a88 0")),
                ("阈值是 0", "2bf10 2bf14", swap("2bf10 2bf14", "28a88 0")),
                ("电量恢复", "2bf5e 2bf62", swap("2bf5e 2bf62", "28a88 0")),
                ("睡前", "3c636 3c63a", if fast { "28b3c 0;3c636 3c63a".into() } else { "3c636 3c63a".into() }),
                ("睡醒", "28910 0;3c9f8 3c9fc", swap("28910 0;3c9f8 3c9fc", "28a88 0")), // 先关掉 SPI，原厂睡着时是关的
            ] {
                if link == 4 && ["阈值是 0", "电量恢复"].contains(&name) {
                    continue; // 插着线时走不到
                }
                for (e, runs) in [(&mut stock, same.as_str()), (&mut ours, run)] {
                    e.poke(LINK, link);
                    runs.split(';').for_each(|r| e.ok(&format!("run {r}")));
                }
                let mut want = regs_of(&mut stock);
                if has(flag::DISABLE_REST) && name != "睡前" {
                    *want.get_mut(&(0, 0x40)).unwrap() |= 0x80;
                }
                if has(flag::ANGLE_SNAP) {
                    want.insert((0, 0x56), 0x8D);
                }
                if has(flag::SYNC_OFF) {
                    *want.get_mut(&(13, 0x48)).unwrap() &= 0xFE;
                }
                assert_eq!(regs_of(&mut ours), want, "{name} {link} {slot:?}");
                assert_eq!(ours.peek::<1>(CURRENT_MODE), stock.peek(CURRENT_MODE), "{name} {link} {slot:?}");
            }
        }
    }
}

fn end_to_end(wired: bool, patched: bool) {
    let mut emu = Emu::new(&PRODUCTS[0], patched, if wired { "wired" } else { "wireless" });
    let mut m = Mouse(&mut emu);
    let info = m.info().unwrap();
    assert_eq!(info.version, if patched { vv4_firmware::VERSION } else { [1, 4, 1] });
    assert_eq!(info.edition, 0);
    let now = m.settings();
    assert_eq!(now.slot, patched.then_some(Slot::EMPTY));
    assert_eq!(now.rate, Some(1000));
    assert_eq!(now.dpi.as_ref().unwrap().stages.len(), 5);
    let mut want = changed(&Settings { leds: Some([0; 3]), ..now.clone() });
    want.leds = None;
    if patched {
        want.slot = Some(Slot { flags: 0x1D, deadzone: 0, land_b: 2, fps: 4, ..Slot::STOCK });
    }
    m.apply(&now, &want).unwrap();
    let got = m.settings();
    assert_eq!(got, want);
    if patched {
        assert_eq!(classify(m.sensor_mode().unwrap()), Some((16000, false)));
    }
    // 按键把当前档位跳到档位数之外：仍要读得出来，重选一档就能修好
    if patched && !wired {
        assert_eq!(emu.line("stage 5"), "ok");
        m = Mouse(&mut emu);
        let now = m.settings();
        let dpi = now.dpi.clone().unwrap();
        assert_eq!((dpi.active, dpi.stages.len()), (4, 4));
        m.apply(&now, &Settings { dpi: Some(Dpi { active: 3, ..dpi }), ..now.clone() }).unwrap();
    }
    // 每个回报率、每种高度模式来回切
    for (hz, _) in RATES {
        let now = m.settings();
        m.apply(&now, &Settings { rate: Some(hz), ..now.clone() }).unwrap_or_else(|e| panic!("{hz}: {e:?}"));
    }
    // 扫描率和关帧同步保存后马上生效，开回帧同步要等重启
    let (off, fast) = (flag::SYNC_OFF, flag::SCAN_16K);
    for (rate, flags, fps, now) in [
        (1000, off, 0, true), (1000, off, 2, true), (4000, off | fast, 4, true), (4000, fast, 4, false),
        (4000, 0, 3, true), (2000, 0, 0, true), (8000, fast, 4, true), (8000, off, 3, true), (8000, 0, 0, false),
    ] {
        if !patched {
            break;
        }
        let (old, slot) = (m.settings(), Slot { flags, fps, ..Slot::STOCK });
        m.apply(&old, &Settings { rate: Some(rate), slot: Some(slot), ..old.clone() }).unwrap();
        let want = expected_mode(rate, wired, slot);
        assert_eq!(classify(m.sensor_mode().unwrap()) == Some(want), now, "{rate} {slot:?}");
        assert_eq!(emu.line("reboot"), "ok");
        m = Mouse(&mut emu);
        assert_eq!(classify(m.sensor_mode().unwrap()), Some(want), "{rate} {slot:?}");
    }
    for lod in [Lod::Symmetric(0), Lod::Symmetric(2), Lod::Asymmetric { lift: 26, land: 25 }, Lod::Asymmetric { lift: 2, land: 1 }, Lod::Symmetric(1)] {
        let now = m.settings();
        m.apply(&now, &Settings { lod: Some(lod), ..now.clone() }).unwrap_or_else(|e| panic!("{lod:?}: {e:?}"));
    }
    // 不在自定义曲线模式时也能写曲线，且模式不变
    let now = m.settings();
    let want = Settings {
        dynamic: Some(Dynamic { mode: 1, ..now.dynamic.unwrap() }),
        curve: Some(curve_from([0.5, 1.0, 1.5, 2.0, 2.5])),
        ..now.clone()
    };
    m.apply(&now, &want).unwrap();
    let after = m.settings();
    assert_eq!(after, want);
    // 正常关机再开机后，除曲线外都还在
    let before = m.settings();
    assert_eq!(emu.line("reboot"), "ok");
    let after = Mouse(&mut emu).settings();
    assert_eq!(after, Settings { curve: after.curve.clone(), ..before });
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn emulated_custom_wired() {
    end_to_end(true, true);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn emulated_custom_wireless() {
    end_to_end(false, true);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn emulated_stock_wired() {
    end_to_end(true, false);
}
#[test]
#[ignore = "需要 UPDATERS 和 VV4_PYTHON"]
fn emulated_stock_wireless() {
    end_to_end(false, false);
}

#[test]
fn draft_follows_device_and_imports() {
    let old = Mouse(&mut Sim::new(false, true)).settings();
    let mut draft = old.clone();
    draft.sleep_s = Some(900);
    let new = Settings { rate: Some(500), sleep_s: Some(60), leds: None, ..old.clone() };
    draft.follow(&old, &new);
    assert_eq!((draft.rate, draft.sleep_s, draft.leds), (Some(500), Some(900), None));
    assert_eq!(draft.changes(&new).len(), 1);

    let file = Settings { angle: Some(3), leds: Some([0; 3]), curve: Some(vec![1.0; 250]), ..Default::default() };
    draft.import(&file, &PRODUCTS[0]);
    assert_eq!((draft.angle, draft.leds, draft.curve.is_some(), draft.rate), (Some(3), None, true, Some(500)));

    // 别款鼠标的传感器设置不导入，其余照常。有的取值在两套设置里都合法，得看文件里的标记
    let both = Slot { land_a: 2, land_b: 2, ..trio::STOCK };
    assert!(PRODUCTS[0].takes(&both) && PRODUCTS[1].takes(&both));
    for (product, slot, trio, ok) in [
        (0, trio::STOCK, true, false), (1, trio::STOCK, true, true), (1, Slot::STOCK, false, false), (0, Slot::STOCK, false, true),
        (0, both, true, false), (1, both, true, true), (1, both, false, false), (0, both, false, true),
    ] {
        draft.slot = Some(Slot::EMPTY);
        draft.import(&Settings { slot: Some(slot), sleep_s: Some(77), trio, ..Default::default() }, &PRODUCTS[product]);
        assert_eq!((draft.slot, draft.sleep_s), (Some(if ok { slot } else { Slot::EMPTY }), Some(77)));
    }

    // 没有动态灵敏度的那款不收曲线，否则写到那里就停下，排在后面的按键写不进去
    let mut draft = Settings { buttons: old.buttons, ..Default::default() };
    draft.import(&file, &PRODUCTS[3]);
    assert_eq!(draft.curve, None);

    assert_eq!([0, 2, 20, 32].map(landing_regs), [(0, 0), (2, 2), (16, 20), (2, 32)]);

    let nodes = [0.25, 3.0, 1.05, 0.8, 2.95];
    assert_eq!(curve_nodes(&curve_from(nodes)), nodes);
}
