//! 界面的控制层。界面本身在 ui/ 里，只负责显示和上报操作；草稿都在这里改。
//! 按“应用”才写鼠标，重新写入传感器、清除自定义设置和刷机会立即执行。
use crate::{art, mouse::*, patch::{Firmware, Package, version_string}, worker::*};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, winit_030::{EventResult, WinitWindowAccessor, winit}};
use std::{cell::{Cell, RefCell}, path::Path, rc::Rc, result::Result, sync::mpsc::*};
use vv4_firmware::{Slot, flag, trio};

slint::include_modules!();

type Shared = Rc<RefCell<App>>;

/// 任务已经交给后台，还没轮到它
const QUEUED: &str = "处理中…";

struct App {
    ui: slint::Weak<Main>,
    jobs: Sender<Job>,
    events: Receiver<Msg>,
    device: Result<Box<State>, String>,
    /// 上次从鼠标读到的设置；断开后仍保留，重连时用来判断哪些是用户改过的
    base: Settings,
    draft: Settings,
    busy: Option<&'static str>,
    message: Result<String, String>,
    /// DPI 的 X、Y 分开设置
    split: bool,
    /// 上次读到的设置是从哪来的
    link: Option<Place>,
    demo: Option<bool>,
    /// 界面上现在画的是哪个外观
    look: Cell<Option<art::Key>>,
    /// 下载来的图案，以及它属于哪个外观
    art: Option<(art::Key, slint::Image)>,
    /// 关掉自定义传感器设置之前调好的值，再打开时放回来
    parked: Option<Slot>,
    /// 抬起降到落下以下时，落下被临时压低；这里记着原来的值，抬起升回去时还原
    land: Option<u8>,
    updater: bool,
    confirm: Option<Package>,
}

pub fn run(demo: Option<bool>) -> Result<(), slint::PlatformError> {
    let ui = Main::new()?;
    let wake = ui.as_weak();
    let (jobs, events) = spawn(demo, move || _ = wake.upgrade_in_event_loop(|ui| ui.global::<S>().invoke_poll()));
    App::attach(&ui, jobs, events, demo);
    // 标题栏跟着界面的颜色走，只有 Windows 11 支持
    let bar = ui.as_weak();
    ui.global::<S>().on_paint(move |back, text, line| {
        use winit::platform::windows::{Color, WindowExtWindows};
        let rgb = |c: slint::Color| Color::from_rgb(c.red(), c.green(), c.blue());
        let Some(ui) = bar.upgrade() else { return };
        ui.window().with_winit_window(|w| {
            w.set_title_background_color(Some(rgb(back)));
            w.set_title_text_color(rgb(text));
            w.set_border_color(Some(rgb(line)));
        });
    });
    let mut painted = false;
    // 快捷键挂在窗口上：指针失灵时，不管焦点在哪里，救援都要管用
    let mut mods = winit::keyboard::ModifiersState::empty();
    let shown = ui.as_weak();
    ui.window().on_winit_window_event(move |_, e| {
        use winit::{event::WindowEvent, keyboard::{KeyCode, PhysicalKey}};
        if !std::mem::replace(&mut painted, true)
            && let Some(ui) = shown.upgrade()
        {
            // 有了窗口才上得了色。图标从程序资源里按大小取，直接缩那张 256 像素的会糊
            use winit::{dpi::PhysicalSize, platform::windows::{IconExtWindows, WindowExtWindows}, window::Icon};
            ui.invoke_paint();
            ui.window().with_winit_window(|w| {
                let small = (16.0 * w.scale_factor()).round() as u32;
                if let (Ok(big), Ok(small)) = (Icon::from_resource(1, None), Icon::from_resource(1, Some(PhysicalSize::new(small, small)))) {
                    w.set_taskbar_icon(Some(big));
                    w.set_window_icon(Some(small));
                }
            });
        }
        match e {
            WindowEvent::ModifiersChanged(m) => mods = m.state(),
            WindowEvent::KeyboardInput { event, .. }
                if mods.control_key()
                    && !mods.shift_key()
                    && event.state.is_pressed()
                    && (event.logical_key.to_text().is_some_and(|t| t.eq_ignore_ascii_case("s"))
                        || event.physical_key == PhysicalKey::Code(KeyCode::KeyS)) =>
            {
                // 先让正在打字的数值框收尾，下一轮事件再应用，写进去的才是框里显示的值
                _ = shown.upgrade_in_event_loop(|ui| ui.invoke_commit());
                _ = shown.upgrade_in_event_loop(|ui| ui.global::<S>().invoke_act(Act::Apply, 0));
                return EventResult::PreventDefault;
            }
            _ => {}
        }
        EventResult::Propagate
    });
    ui.run()
}

fn act(app: &Shared, what: Act, i: usize) {
    if matches!(what, Act::Import | Act::Export | Act::Browse) {
        return choose(app, what);
    }
    let mut a = app.borrow_mut();
    a.act(what, i);
    a.sync();
}

/// 打开文件对话框，选好后再接着做
fn choose(app: &Shared, what: Act) {
    let Some(ui) = app.borrow().ui.upgrade().filter(|_| app.borrow().busy.is_none()) else { return };
    let dialog = rfd::AsyncFileDialog::new().set_parent(&ui.window().window_handle());
    let app = app.clone();
    app.borrow_mut().busy = Some("请选择文件"); // 免得连点两下打开两个
    app.borrow().sync();
    let name = file_name(app.borrow().product());
    let _ = slint::spawn_local(async move {
        let json = |d: rfd::AsyncFileDialog| d.add_filter("设置", &["json"]);
        let file = match what {
            Act::Export => json(dialog).set_file_name(name).save_file().await,
            Act::Import => json(dialog).pick_file().await,
            _ => dialog.add_filter("官方更新器", &["exe"]).pick_file().await,
        };
        let mut a = app.borrow_mut();
        a.busy = None;
        match (what, &file) {
            (_, None) => {}
            (Act::Export, Some(f)) => a.export(f.path()),
            (Act::Import, Some(f)) => a.import(f.path()),
            (_, Some(f)) => {
                if let Some(firmware) = a.product().firmware {
                    a.start(Job::UseUpdater(firmware, f.path().into()));
                }
            }
        }
        a.sync();
    });
}

impl App {
    fn attach(ui: &Main, jobs: Sender<Job>, events: Receiver<Msg>, demo: Option<bool>) -> Shared {
        let s = ui.global::<S>();
        s.set_rates(list());
        s.on_shrink(|im, w, h| art::shrink(&im, w as u32, h as u32).unwrap_or(im));
        s.set_compare(list());
        s.set_edited(list());
        s.set_stages(list());
        s.set_leds(list());
        s.set_nodes(list());
        s.set_node_notes(list());
        s.set_keys(list());
        s.set_usages(choices(usages().map(|u| (key_name(u).unwrap(), ""))));
        s.set_led_choices(choices(LEDS.map(|l| (l.to_owned(), "")).into_iter()));
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            jobs,
            events,
            device: Err(String::new()),
            base: Settings::default(),
            draft: Settings::default(),
            busy: Some("正在读取…"),
            message: Ok(String::new()),
            split: false,
            link: None,
            demo,
            look: Cell::default(),
            art: None,
            parked: None,
            land: None,
            updater: has_updater(&PRODUCTS[0]),
            confirm: None,
        }));
        let a = app.clone();
        s.on_set(move |item, i, v| {
            let mut a = a.borrow_mut();
            a.edit(item, i as usize, v);
            a.sync();
        });
        let a = app.clone();
        s.on_revert(move |item| {
            let mut a = a.borrow_mut();
            a.revert(item);
            a.sync();
        });
        let a = app.clone();
        s.on_act(move |what, i| act(&a, what, i as usize));
        let a = app.clone();
        s.on_poll(move || {
            let mut a = a.borrow_mut();
            while let Ok(e) = a.events.try_recv() {
                a.receive(e);
            }
            a.sync();
        });
        app.borrow().sync();
        app
    }

    fn start(&mut self, job: Job) {
        self.busy = Some(QUEUED);
        let _ = self.jobs.send(job);
    }

    fn receive(&mut self, e: Msg) {
        match e {
            Msg::Busy(text) => self.busy = Some(text),
            Msg::State(state) => {
                if let Ok(s) = &state {
                    let link = (s.info.product, s.info.wired, s.info.profile);
                    let old = self.link.replace(link);
                    if old.is_some_and(|l| l.0 != link.0) {
                        // 换了一款鼠标，没应用的改动不能带过去
                        (self.base, self.draft, self.parked, self.confirm) = Default::default();
                    } else if old != Some(link) {
                        // 有线和无线的回报率分开保存，也不能带到另一种连接上
                        self.draft.rate = self.base.rate;
                        if old.is_some_and(|l| l.2 != link.2) {
                            // 这两样每个板载档案各存一份
                            self.draft.dpi.clone_from(&self.base.dpi);
                            self.draft.buttons.clone_from(&self.base.buttons);
                        }
                    }
                    let (lod, land) = (self.draft.lod, self.land);
                    self.draft.follow(&self.base, &s.settings);
                    self.base = s.settings.clone();
                    self.settle();
                    if self.draft.lod == lod {
                        self.land = land;
                    }
                    self.updater = has_updater(link.0);
                }
                self.device = state;
                if self.busy != Some(QUEUED) {
                    self.busy = None; // 还有任务在排队的话，等它的 Done
                }
            }
            Msg::Done(m) => {
                self.message = m;
                self.busy = None;
                self.updater = has_updater(self.product());
            }
            Msg::Art(key, layer) => {
                self.art = Some((key, slint::Image::from_rgba8_premultiplied(layer)));
                self.look.take(); // 重画一次，把图案叠上去
            }
        }
    }

    fn product(&self) -> &'static Product {
        self.link.map_or(&PRODUCTS[0], |l| l.0)
    }

    /// 草稿整个换过之后，重新认定跟着它走的界面状态
    fn settle(&mut self) {
        self.land = None;
        self.split |= self.uneven(); // 用户自己打开的不替他关
    }
    fn uneven(&self) -> bool {
        self.draft.dpi.as_ref().is_some_and(|d| d.stages.iter().any(|s| s.x != s.y))
    }

    /// 正在做的事很快就完，期间可以继续改草稿：读完后 follow 会留住这些改动
    fn brief(&self) -> bool {
        self.busy.is_none_or(|b| [QUEUED, "正在读取…", "正在写入…"].contains(&b))
    }

    fn act(&mut self, what: Act, i: usize) {
        let drafting = matches!(what, Act::AddStage | Act::RemoveStage | Act::NewCurve | Act::UseCurve | Act::ResetKey | Act::ResetKeys);
        if self.busy.is_some() && !(drafting && self.brief()) {
            return;
        }
        let before = self.draft.changes(&self.base);
        let confirm = self.confirm.take(); // 除了下面两个刷入，点什么都会关掉确认框
        match what {
            Act::Refresh => self.start(Job::Refresh),
            Act::Apply if !self.can_apply() || confirm.is_some() => {}
            Act::Apply => self.start(Job::Apply { to: self.link, now: Box::new(self.base.clone()), want: Box::new(self.draft.clone()) }),
            Act::Discard => {
                self.draft = self.base.clone();
                self.settle();
            }
            Act::Dismiss => self.message = Ok(String::new()),
            Act::Reapply => {
                if let Some(l) = self.base.lod {
                    self.start(Job::ReapplyLod(l));
                }
            }
            Act::AddStage => {
                if let Some(d) = self.draft.dpi.as_mut().filter(|d| d.stages.len() < 5) {
                    d.stages.push(Stage { x: 1600, y: 1600, extra: 1600 });
                }
            }
            Act::RemoveStage => {
                if let Some(d) = self.draft.dpi.as_mut().filter(|d| d.stages.len() > 1 && i < d.stages.len()) {
                    d.stages.remove(i);
                    d.active = (d.active - (d.active > i) as usize).min(d.stages.len() - 1);
                }
            }
            Act::NewCurve => self.draft.curve = Some(curve_from([1.0; 5])),
            Act::UseCurve => {
                if let Some(y) = &mut self.draft.dynamic {
                    (y.enabled, y.mode) = (true, 3);
                }
            }
            Act::DemoCustom => self.switch(Some(true)),
            Act::DemoStock => self.switch(Some(false)),
            Act::DemoOff => self.switch(None),
            Act::ResetKey | Act::ResetKeys => {
                // 单个键先改回鼠标里的动作；本来就没改过，才恢复默认
                let stock = self.product().stock_buttons();
                let saved = self.base.buttons.as_ref().and_then(|b| b.get(i));
                for (k, r) in self.draft.buttons.iter_mut().flat_map(|b| keys_mut(b).iter_mut().enumerate()) {
                    if what == Act::ResetKeys {
                        *r = stock[k];
                    } else if k == i {
                        *r = *saved.filter(|s| *s != r).unwrap_or(&stock[k]);
                    }
                }
            }
            Act::Download => {
                if let Some(firmware) = self.product().firmware {
                    self.start(Job::DownloadUpdater(firmware));
                }
            }
            Act::FlashStock => self.confirm = Some(Package::Rollback),
            Act::FlashCustom => self.confirm = Some(Package::Custom),
            Act::Confirm => {
                if let Some(package) = confirm {
                    self.start(Job::Flash(self.product(), package));
                }
            }
            Act::Cancel | Act::Import | Act::Export | Act::Browse => {}
        }
        if self.draft.changes(&self.base) != before {
            self.clear_done();
        }
    }

    /// 在真鼠标和模拟鼠标之间切换。两边的设置和没应用的更改都不能带过去。
    fn switch(&mut self, demo: Option<bool>) {
        (self.base, self.draft) = Default::default();
        (self.link, self.parked, self.land, self.split) = (None, None, None, false);
        self.device = Err(String::new());
        self.message = Ok(String::new());
        self.demo = demo;
        self.start(Job::Demo(demo));
    }

    /// 按键全改掉、一个左键都不剩时不让应用
    fn no_left(&self) -> bool {
        let keys = &self.draft.buttons;
        *keys != self.base.buttons && keys.as_ref().is_some_and(|b| !b[..editable(b)].iter().any(is_left_click))
    }
    fn can_apply(&self) -> bool {
        self.device.is_ok() && self.draft != self.base && !self.no_left()
    }

    /// 清掉上一次的结果；错误，以及请用户接着做什么的消息留着
    fn clear_done(&mut self) {
        if self.message.as_ref().is_ok_and(|m| !m.contains('请')) {
            self.message = Ok(String::new());
        }
    }

    fn export(&mut self, path: &Path) {
        let text = serde_json::to_string_pretty(&Settings { trio: self.product().trio, ..self.draft.clone() }).unwrap();
        self.message = std::fs::write(path, text).map(|_| "已导出".into()).map_err(|e| format!("导出失败：{e}"));
    }

    fn import(&mut self, path: &Path) {
        let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
        self.message = match read.and_then(|t| serde_json::from_str::<Settings>(&t).map_err(|e| e.to_string())) {
            Ok(file) if file.curve.as_ref().is_some_and(|c| !curve_ok(c)) => Err("导入失败：曲线数据无效".into()),
            Ok(file) if file == Settings::default() || file.rate.is_some_and(|hz| RATES.iter().all(|r| r.0 != hz)) => {
                Err("导入失败：文件无效".into())
            }
            Ok(file) => {
                self.draft.import(&file, self.product());
                self.settle();
                Ok("已导入".into())
            }
            Err(e) => Err(format!("导入失败：{e}")),
        };
    }

    /// 界面上改了一个值。范围在这里把关；鼠标里原有的值即使越界也能改回去。
    fn edit(&mut self, item: Item, i: usize, v: f32) {
        if !self.brief() {
            return; // 控件变灰后，还握着焦点的那个仍会收到按键
        }
        let before = self.draft.changes(&self.base);
        let product = self.product();
        let (max_dpi, stock) = (product.max_dpi.into(), product.stock_slot());
        let (d, b) = (&mut self.draft, &self.base);
        let (n, on) = (v.round() as i32, v != 0.0);
        let fit = |lo: i32, hi: i32, was: Option<i32>| if was == Some(n) { n } else { n.clamp(lo, hi) };
        match item {
            Item::Rate => d.rate = d.rate.map(|_| RATES[6 - i.min(6)].0),
            Item::Stage | Item::DpiX | Item::DpiY | Item::Split => {
                let Some(dpi) = &mut d.dpi else { return };
                let was = b.dpi.as_ref().and_then(|d| d.stages.get(i));
                let fit = |was: Option<u16>| fit(MIN_DPI.into(), max_dpi, was.map(Into::into)) as u16;
                match (item, dpi.stages.get_mut(i)) {
                    (Item::Split, _) => {
                        self.split = on;
                        if !on {
                            dpi.stages.iter_mut().for_each(|s| s.y = s.x);
                        }
                    }
                    (_, None) => {}
                    (Item::Stage, _) => dpi.active = i,
                    (Item::DpiY, Some(s)) => s.y = fit(was.map(|s| s.y)),
                    (_, Some(s)) => {
                        s.x = fit(was.map(|s| s.x));
                        if !self.split {
                            s.y = s.x;
                        }
                    }
                }
            }
            Item::Lod => {
                self.land = None;
                d.lod = d.lod.map(|now| match (i, now) {
                    (0..=2, _) => Lod::Symmetric(i as u8),
                    (_, Lod::Asymmetric { .. }) => now,
                    _ => b.lod.filter(|l| matches!(l, Lod::Asymmetric { .. })).unwrap_or(Lod::Asymmetric { lift: 12, land: 11 }),
                });
            }
            Item::Lift | Item::Land => {
                let Some(Lod::Asymmetric { lift, land }) = &mut d.lod else { return };
                if item == Item::Lift {
                    *lift = n.clamp(2, 26) as u8;
                    *land = (*self.land.get_or_insert(*land)).min(highest_land(*lift));
                } else {
                    self.land = None;
                    *land = n.clamp(1, highest_land(*lift).into()) as u8;
                }
            }
            Item::Angle => d.angle = d.angle.map(|_| fit(-44, 44, b.angle.map(Into::into)) as i8),
            Item::Sleep => d.sleep_s = d.sleep_s.map(|_| fit(15, 65535, b.sleep_s.map(Into::into)) as u16),
            Item::Battery => d.low_battery = d.low_battery.map(|_| fit(5, 100, b.low_battery.map(Into::into)) as u8),
            Item::Led => {
                if let Some(l) = d.leds.as_mut().and_then(|l| l.get_mut(i)) {
                    *l = n.clamp(0, 4) as u8;
                }
            }
            Item::Slot => {
                let Some(s) = &mut d.slot else { return };
                if on && !s.active() {
                    *s = self.parked.take().or(b.slot.filter(Slot::active)).unwrap_or(stock);
                } else if !on && s.active() {
                    self.parked = Some(std::mem::replace(s, Slot::EMPTY));
                }
            }
            Item::Deadzone | Item::Landing | Item::Rest | Item::Downshift | Item::Snap | Item::Scan | Item::Sync => {
                // 没开自定义设置时直接改也行，从原厂值开始
                let Some(s) = &mut d.slot else { return };
                let was = saved_slot(b, stock);
                if !s.active() {
                    *s = stock;
                }
                match item {
                    Item::Deadzone => s.deadzone = fit(0, 63, Some(was.deadzone.into())) as u8,
                    Item::Landing if product.trio => (s.land_a, s.land_b) = if on { (trio::FOLLOW, trio::FOLLOW) } else { (trio::NO_SMOOTHING, trio::NO_SMOOTHING) },
                    Item::Landing if n == was.land_b as i32 => (s.land_a, s.land_b) = (was.land_a, was.land_b),
                    Item::Landing => (s.land_a, s.land_b) = landing_regs(n.clamp(0, 32) as u8),
                    Item::Rest => set(&mut s.flags, flag::DISABLE_REST, !on),
                    Item::Downshift => set(&mut s.flags, flag::NO_DOWNSHIFT, !on),
                    Item::Snap => set(&mut s.flags, flag::ANGLE_SNAP, on),
                    Item::Sync => set(&mut s.flags, flag::SYNC_OFF, !on),
                    _ => {
                        let scan = scans(product);
                        let scan = scan[i.min(scan.len() - 1)];
                        s.fps = scan.0;
                        set(&mut s.flags, flag::SCAN_16K, scan.1);
                    }
                }
                self.unslot();
            }
            Item::Dynamic | Item::Mode | Item::Threshold => {
                let Some(y) = &mut d.dynamic else { return };
                let mode = y.mode as usize & 3;
                match item {
                    Item::Dynamic => y.enabled = on,
                    Item::Mode => y.mode = i.min(3) as u8,
                    _ => y.thresholds[mode] = fit(0, 250, b.dynamic.as_ref().map(|b| b.thresholds[mode].into())) as u8,
                }
            }
            Item::Node => {
                let Some(curve) = d.curve.as_mut().filter(|_| i < 5) else { return };
                let mut nodes = curve_nodes(curve);
                let was = b.curve.as_ref().map(|c| (c, curve_nodes(c)));
                let v = (v * 20.0).round() / 20.0;
                nodes[i] = if was.is_some_and(|w| w.1[i] == v) { v } else { v.clamp(0.25, 3.0) };
                // 改回原样时用鼠标里那条原曲线，它不一定是折线
                *curve = was.filter(|w| w.1 == nodes).map_or_else(|| curve_from(nodes), |w| w.0.clone());
            }
            Item::Action | Item::Modifier | Item::Usage => {
                let Some(r) = d.buttons.as_mut().and_then(|b| keys_mut(b).get_mut(i)) else { return };
                match item {
                    Item::Action => {
                        if let Some((new, _)) = actions(product).get(n as usize).filter(|a| !same_action(&a.0, r)) {
                            *r = *new;
                        }
                    }
                    _ if !is_key(r) => {}
                    Item::Modifier => set(&mut r[2], n.unsigned_abs() as u8, n > 0),
                    _ => r[3] = usages().nth(n as usize).unwrap_or(r[3]),
                }
            }
        }
        if self.draft.changes(&self.base) != before {
            self.clear_done();
        }
    }

    /// 改来改去又和原厂一样，而鼠标里本来就没有自定义设置，那就不算改过
    fn unslot(&mut self) {
        if self.draft.slot == Some(self.product().stock_slot()) && self.base.slot == Some(Slot::EMPTY) {
            self.draft.slot = self.base.slot;
        }
    }

    /// 把一项改回鼠标里的值。传感器那几组只改回自己管的部分。
    fn revert(&mut self, item: Item) {
        let stock = self.product().stock_slot();
        let (d, b) = (&mut self.draft, &self.base);
        match item {
            Item::Rate => d.rate = b.rate,
            Item::Stage => {
                d.dpi.clone_from(&b.dpi);
                self.split = self.uneven();
            }
            Item::Lod => (d.lod, self.land) = (b.lod, None),
            Item::Angle => d.angle = b.angle,
            Item::Sleep => d.sleep_s = b.sleep_s,
            Item::Battery => d.low_battery = b.low_battery,
            Item::Led => d.leds = b.leds,
            Item::Dynamic => d.dynamic.clone_from(&b.dynamic),
            Item::Node => d.curve.clone_from(&b.curve),
            Item::Deadzone | Item::Landing | Item::Scan => {
                let Some(s) = &mut d.slot else { return };
                let was = saved_slot(b, stock);
                if !s.active() {
                    *s = stock;
                }
                let bits = match item {
                    Item::Deadzone => {
                        s.deadzone = was.deadzone;
                        flag::DISABLE_REST
                    }
                    Item::Landing => {
                        (s.land_a, s.land_b) = (was.land_a, was.land_b);
                        flag::NO_DOWNSHIFT | flag::ANGLE_SNAP
                    }
                    _ => {
                        s.fps = was.fps;
                        flag::SCAN_16K | flag::SYNC_OFF
                    }
                };
                s.flags = s.flags & !bits | was.flags & bits;
                self.unslot();
            }
            _ => {}
        }
        self.clear_done();
    }

    /// 把现在的状态整个推给界面；没变的值不会引起重画
    fn sync(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let s = ui.global::<S>();
        let (d, b) = (&self.draft, &self.base);
        let state = self.device.as_ref().ok();
        let info = state.map(|s| &s.info);
        s.set_demo(self.demo.is_some());
        s.set_trouble(self.device.as_ref().err().map(|e| if e.is_empty() { "正在连接…" } else { e }).unwrap_or_default().into());
        s.set_loaded(*b != Settings::default());
        let look = info.map(|i| (i.product.wired, i.edition));
        if let Some(key) = look
            && self.look.replace(look) != look
        {
            let look = art::look(key);
            s.set_top(look.top());
            s.set_under(look.under());
            s.set_art(self.art.as_ref().filter(|a| a.0 == key).map(|a| a.1.clone()).unwrap_or_default());
            s.set_spots(Rc::new(look.shape.spots().collect::<VecModel<_>>()).into());
            s.set_sensor(look.shape.sensor);
            s.set_under_edge(look.shape.edge);
        }
        let product = self.product();
        s.set_model(self.link.map_or("", |l| l.0.name).into());
        s.set_trio(product.trio);
        s.set_dav2(product.dav2());
        let actions = actions(product);
        if s.get_actions().row_count() != actions.len() {
            let group = |i| GROUPS.iter().find(|g| g.0 == i).map_or("", |g| g.1);
            s.set_actions(choices(actions.iter().enumerate().map(|(i, a)| (a.1.to_owned(), group(i)))));
        }
        s.set_tuning(product.tuning);
        s.set_three_leds(product.leds);
        s.set_max_dpi(product.max_dpi.into());
        s.set_patchable(product.firmware.is_some());
        if let Some(firmware) = product.firmware {
            s.set_release(firmware.release().into());
            s.set_updater_size(firmware.size.into());
            s.set_stock_version(version_string(firmware.stock).into());
        }
        s.set_patch_version(version_string(vv4_firmware::VERSION).into());
        let page = s.get_page();
        if !product.tuning && page == 3 || product.firmware.is_none() && page == 0 {
            s.set_page(2);
        }
        let max_rate = info.map_or(product.max_rate, |i| i.max_rate);
        fill(s.get_rates(), RATES.iter().rev().filter(|r| r.0 <= max_rate).map(|r| r.0.to_string().into()));
        s.set_wired(info.is_some_and(|i| i.wired));
        s.set_charge(info.and_then(|i| i.battery).map_or(-1, Into::into));
        s.set_charging(info.is_some_and(|i| i.charging == Some(true)));
        let custom = b.slot.is_some() || info.is_some_and(|i| i.version == vv4_firmware::VERSION);
        s.set_custom(custom);
        let kind = if custom { "固件补丁" } else { "原厂固件" };
        s.set_firmware(info.map(|i| format!("{kind} v{}", version_string(i.version))).unwrap_or_default().into());
        s.set_receiver(info.and_then(|i| i.receiver).map(|v| format!("接收器 v{}", version_string(v))).unwrap_or_default().into());
        s.set_busy(self.busy.unwrap_or_default().into());
        s.set_brief(self.brief());
        s.set_failed(self.message.is_err());
        s.set_message(self.message.as_ref().unwrap_or_else(|e| e).into());
        let pending = d.changes(b);
        fill(s.get_edited(), (0..5).map(|page| pending.iter().any(|name| page_of(name) == page)));
        // 传感器算一项写入，但在界面上是好几个设置，逐个数
        let sensor = slot_parts(product, b.slot).into_iter().zip(slot_parts(product, d.slot)).filter(|(old, new)| old != new);
        let sensor: Vec<_> = sensor.map(|(_, new)| new.0.to_owned()).collect();
        let named = pending.iter().flat_map(|&name| match name {
            "传感器" if !sensor.is_empty() => sensor.clone(),
            "传感器" => vec!["自定义传感器设置".to_owned()],
            _ => vec![name.to_owned()],
        });
        let named: Vec<_> = named.collect();
        s.set_pending(named.len() as i32);
        s.set_pending_text(named.join("、").into());
        let ask = |(p, firmware): (_, &Firmware)| {
            let kind = if p == Package::Custom { "固件补丁" } else { "原厂固件" };
            format!("刷入{kind} v{}？", version_string(firmware.device_version(p)))
        };
        s.set_dialog(self.confirm.zip(product.firmware).map_or(String::new(), ask).into());
        s.set_updater(self.updater && self.link.is_some());

        s.set_rate_was(was(&d.rate, &b.rate, |old, _| format!("{old} Hz")));
        s.set_rate(d.rate.and_then(|hz| RATES.iter().rev().position(|r| r.0 == hz)).map_or(-1, |i| i as i32));
        s.set_has_dpi(d.dpi.is_some());
        s.set_dpi_was(was(&d.dpi, &b.dpi, dpi_diff));
        s.set_split(self.split || self.uneven());
        if let Some(dpi) = &d.dpi {
            fill(s.get_stages(), dpi.stages.iter().map(|s| Speed { x: s.x.into(), y: s.y.into() }));
            s.set_stage(if dpi.active < dpi.stages.len() { dpi.active as i32 } else { -1 });
        }
        s.set_has_lod(d.lod.is_some());
        s.set_lod_was(was(&d.lod, &b.lod, |old, _| lod_text(old)));
        s.set_lod_saved(d.lod == b.lod);
        s.set_lod(match d.lod {
            None => -1,
            Some(Lod::Symmetric(l)) => if l < 3 { l as i32 } else { -1 },
            Some(Lod::Asymmetric { lift, land }) => {
                s.set_lift(lift.into());
                s.set_land(land.into());
                s.set_land_top(highest_land(lift).into());
                3
            }
        });
        s.set_has_angle(d.angle.is_some());
        s.set_angle_was(was(&d.angle, &b.angle, |old, _| format!("{old}°")));
        s.set_angle(d.angle.unwrap_or_default().into());
        s.set_has_sleep(d.sleep_s.is_some());
        s.set_sleep_was(was(&d.sleep_s, &b.sleep_s, |old, _| format!("{old} 秒")));
        s.set_sleep(d.sleep_s.unwrap_or_default().into());
        s.set_sleep_hint(d.sleep_s.filter(|s| *s >= 60).map(minutes).unwrap_or_default().into());
        s.set_has_battery(d.low_battery.is_some());
        s.set_battery_was(was(&d.low_battery, &b.low_battery, |old, _| format!("{old}%")));
        s.set_battery(d.low_battery.unwrap_or_default().into());
        s.set_has_leds(d.leds.is_some());
        s.set_leds_was(was(&d.leds, &b.leds, |old, new| {
            let changed = (0..3).filter(|&i| old[i] != new[i]);
            changed.map(|i| format!("灯 {} {}", i + 1, LEDS[old[i].min(4) as usize])).collect::<Vec<_>>().join("、")
        }));
        fill(s.get_leds(), d.leds.iter().flatten().map(|&l| if l < 5 { l.into() } else { -1 }));

        self.sync_sensor(&s);

        s.set_has_dynamic(d.dynamic.is_some());
        s.set_dynamic_was(was(&d.dynamic, &b.dynamic, dynamic_diff));
        if let Some(y) = &d.dynamic {
            s.set_dynamic(y.enabled);
            s.set_mode(y.mode.into());
            s.set_threshold(y.thresholds[y.mode as usize & 3].into());
        }
        let saved = b.curve.as_ref().filter(|c| d.curve.as_ref() != Some(c));
        s.set_has_curve(d.curve.is_some());
        s.set_curve_was(if d.curve == b.curve { "" } else if saved.is_some() { "原曲线（虚线）" } else { "原先未读到" }.into());
        s.set_curve_line(d.curve.as_deref().map(path).unwrap_or_default().into());
        s.set_saved_line(saved.map(|c| path(c)).unwrap_or_default().into());
        let nodes = d.curve.as_deref().map(curve_nodes);
        fill(s.get_nodes(), nodes.into_iter().flatten());
        fill(s.get_node_notes(), nodes.into_iter().flatten().enumerate().map(|(i, v)| self.node_note(i, v)));

        let (ids, stock) = (product.button_ids(), product.stock_buttons());
        let keys = d.buttons.iter().flat_map(|k| k[..editable(k)].iter().enumerate());
        fill(s.get_keys(), keys.map(|(i, r)| {
            let old = b.buttons.as_ref().map(|b| b[i]).filter(|old| old != r);
            let key = is_key(r);
            KeyInfo {
                name: KEYS.iter().find(|k| k.0 == ids[i]).unwrap().1.into(),
                action: actions.iter().position(|a| same_action(&a.0, r)).map_or(-1, |i| i as i32),
                text: action_name(r).unwrap_or("其他动作").into(),
                stock: *r == stock[i],
                stock_text: action_text(&stock[i]).into(),
                was: old.map(|r| action_text(&r)).unwrap_or_default().into(),
                note: [
                    (ids[i] == 0x60 && !keeps_power_off(r)).then(|| "长按可能无法关机".to_owned()),
                    action_name(r).is_none().then(|| format!("其他工具设置的：{r:02X?}")),
                ].into_iter().flatten().collect::<Vec<_>>().join("\n").into(),
                keyboard: key,
                ctrl: key && r[2] & 1 != 0,
                shift: key && r[2] & 2 != 0,
                alt: key && r[2] & 4 != 0,
                win: key && r[2] & 8 != 0,
                usage: usages().position(|u| key && u == r[3]).map_or(-1, |i| i as i32),
            }
        }));
        s.set_no_left(self.no_left());
        s.set_all_stock(d.buttons.as_ref().is_none_or(|b| b[..editable(b)] == stock[..editable(b)]));
    }

    fn sync_sensor(&self, s: &S) {
        let slot = self.draft.slot;
        s.set_has_slot(slot.is_some());
        let on = slot.is_some_and(|s| s.active());
        let product = self.product();
        let old = saved_slot(&self.base, product.stock_slot());
        // 关闭时照样列出各项，显示的就是原厂值
        let now = slot.filter(|_| on).unwrap_or(product.stock_slot());
        s.set_slot(on);
        let has = |s: &Slot, bit: u8| s.flags & bit != 0;
        let flip = |bit, name: &str, invert| (has(&now, bit) != has(&old, bit), format!("{name}{}", on_off(has(&old, bit) != invert)));
        s.set_still_was(differing([
            (now.deadzone != old.deadzone, format!("死区 {}", old.deadzone)),
            flip(flag::DISABLE_REST, "休息模式", true),
        ]));
        s.set_motion_was(differing([
            ((now.land_a, now.land_b) != (old.land_a, old.land_b), format!("平滑 {}", landing(product, &old))),
            flip(flag::NO_DOWNSHIFT, "降 CPI ", true),
            flip(flag::ANGLE_SNAP, "直线修正", false),
        ]));
        s.set_deadzone(now.deadzone.into());
        s.set_landing(now.land_b.into());
        s.set_smooth(now.land_a == trio::FOLLOW);
        s.set_rest(!has(&now, flag::DISABLE_REST));
        s.set_downshift(!has(&now, flag::NO_DOWNSHIFT));
        s.set_snap(has(&now, flag::ANGLE_SNAP));
        let scans = scans(product);
        let scan = |s: &Slot| scans.iter().position(|c| (c.0, c.1) == (s.fps, has(s, flag::SCAN_16K)));
        s.set_scan_was(differing([
            ((now.fps, has(&now, flag::SCAN_16K)) != (old.fps, has(&old, flag::SCAN_16K)), scan(&old).map_or("其他组合", |i| scans[i].2).into()),
            flip(flag::SYNC_OFF, "帧同步", true),
        ]));
        s.set_scan(scan(&now).map_or(-1, |i| i as i32));
        let other = || format!("其他工具设置的：fps={} 16K={}", now.fps, has(&now, flag::SCAN_16K));
        s.set_scan_other(scan(&now).map_or_else(other, |_| String::new()).into());
        s.set_sync(!has(&now, flag::SYNC_OFF));

        let rows = slot_parts(product, None).into_iter().zip(slot_parts(product, slot)).filter(|(stock, now)| stock != now);
        fill(s.get_compare(), rows.map(|(stock, now)| Compare { name: now.0.into(), stock: stock.1.into(), now: now.1.into() }));
        let (hz, title, note) = self.scan().filter(|_| !product.trio).map_or(("未读到".into(), "扫描率", String::new()), |(hz, title, note)| (format!("{hz} Hz"), title, note));
        s.set_hz(hz.into());
        s.set_hz_title(title.into());
        s.set_hz_note(note.into());

        let mut notice = "";
        if let Ok(d) = &self.device
            && let (Some(regs), Some(rate), Some(saved)) = (d.sensor, d.settings.rate, d.settings.slot)
        {
            let want = expected_mode(rate, d.info.wired, saved);
            let got = classify(regs);
            if regs[3] == LOW_POWER && saved.active() {
                notice = "低电量模式中，扫描率和帧同步不生效";
            } else if got != Some(want) {
                notice = "重启鼠标后生效";
            }
        }
        s.set_sensor_notice(notice.into());
    }

    /// 右边显示的扫描率，以及标题和说明。以实测为准；读不到、认不出，或有会影响它的更改没应用时，显示推算值。
    fn scan(&self) -> Option<(u32, &'static str, String)> {
        let state = self.device.as_ref().ok()?;
        let expect = |s: &Settings| Some(expected_mode(s.rate?, state.info.wired, s.slot.unwrap_or(Slot::EMPTY)));
        let want = expect(&self.draft)?;
        Some(match state.sensor.map(|r| (classify(r), r[3] == LOW_POWER)) {
            None | Some((None, _)) => (want.0, "扫描率", "按设置推算".into()),
            Some((Some(got), _)) if got == want => (got.0, "当前扫描率", String::new()),
            // 回报率改到 1000 Hz 以上才会离开低电量模式
            Some((Some(got), true)) if self.draft.rate <= Some(1000) => (got.0, "当前扫描率（低电量模式）", format!("平时应为 {}", mode_diff(want, got))),
            Some((Some(got), low)) if low || expect(&self.base) != Some(want) => (want.0, "生效后的扫描率", format!("现在是 {}", mode_diff(got, want))),
            Some((Some(got), _)) => (got.0, "当前扫描率", format!("应为 {}", mode_diff(want, got))),
        })
    }

    fn node_note(&self, i: usize, v: f32) -> SharedString {
        let speed = ["最慢时", "较慢时", "中速时", "较快时", "最快时"][i];
        let stage = self.draft.dpi.as_ref().and_then(|d| d.stages.get(d.active));
        let same = stage.map(|s| {
            let by = |n: u16| (n as f32 * v).round() as u32;
            let to = if s.x == s.y { by(s.x).to_string() } else { format!("{} × {}", by(s.x), by(s.y)) };
            format!("，{} → {to} DPI", size(s))
        });
        format!("{speed} {v:.2} 倍{}", same.unwrap_or_default()).into()
    }
}

fn list<T: Clone + 'static>() -> ModelRc<T> {
    ModelRc::new(VecModel::default())
}
/// 逐行更新，不换掉整个列表，正在操作的控件才不会被重建
fn fill<T: Clone + PartialEq + 'static>(model: ModelRc<T>, items: impl IntoIterator<Item = T>) {
    let model = model.as_any().downcast_ref::<VecModel<T>>().unwrap();
    let mut n = 0;
    for v in items {
        match model.row_data(n) {
            None => model.push(v),
            Some(old) if old != v => model.set_row_data(n, v),
            _ => {}
        }
        n += 1;
    }
    while model.row_count() > n {
        model.remove(model.row_count() - 1);
    }
}
/// 下拉列表的内容；行高与 kit.slint 里的 Select 一致
fn choices<'a>(items: impl Iterator<Item = (String, &'a str)>) -> ModelRc<Choice> {
    let mut top = 0.0;
    let row = |(text, group): (String, &str)| {
        top += if group.is_empty() { 0.0 } else { 26.0 };
        let c = Choice { text: text.into(), group: group.into(), top };
        top += 32.0;
        c
    };
    ModelRc::new(items.map(row).collect::<VecModel<_>>())
}
/// 曲线的 SVG 路径：横 0 到 249，纵 0（3 倍）到 3（0 倍）
fn path(curve: &[f32]) -> String {
    let point = |(i, v): (usize, &f32)| format!("{}{i} {:.3}", if i == 0 { 'M' } else { 'L' }, 3.0 - v.clamp(0.0, 3.0));
    curve.iter().enumerate().map(point).collect::<Vec<_>>().join(" ")
}

const LEDS: [&str; 5] = ["关闭", "电量", "连接质量", "回报率", "DPI 档位"];
/// 按键编号和名字
const KEYS: [(u8, &str); 9] = [
    (1, "左键"), (2, "右键"), (3, "滚轮按下"), (4, "侧键（后）"), (5, "侧键（前）"), (0x60, "底部 DPI 键"),
    (0x0B, "DPI 键（前）"), (0x0C, "DPI 键（后）"), (0x0E, "底部档案键"),
];
const MODES: [&str; 4] = ["经典", "自然", "跳跃", "自定义曲线"];
/// fps 档、是否 16K、名字；顺序同界面
const SCAN: [(u8, bool, &str); 4] = [(0, false, "跟随回报率"), (2, false, "至少 4000"), (3, false, "固定 8000"), (4, true, "固定 16000")];
/// 另外几款：始终最高就是无线时也用插线时的模式
const TRIO_SCAN: [(u8, bool, &str); 2] = [(0, false, "跟随回报率"), (0, true, "始终最高")];
/// 只有原厂低电量模式（Mode E）会把 b6:57 设成这个值
const LOW_POWER: u8 = 0x0D;

/// 设置项在第几页，名字见 Settings::changes
fn page_of(name: &str) -> usize {
    match name {
        "传感器" => 0,
        "动态灵敏度" | "自定义曲线" => 3,
        "按键" => 4,
        _ => 2,
    }
}
/// 鼠标里正在用的传感器设置
fn saved_slot(base: &Settings, stock: Slot) -> Slot {
    base.slot.filter(Slot::active).unwrap_or(stock)
}
fn scans(p: &Product) -> &'static [(u8, bool, &'static str)] {
    if p.trio { &TRIO_SCAN } else { &SCAN }
}
fn landing(p: &Product, s: &Slot) -> String {
    if p.trio { on_off(s.land_a == trio::FOLLOW).into() } else { s.land_b.to_string() }
}
/// 传感器设置拆成一项一项的名字和值；没有自定义设置时就是原厂值
fn slot_parts(p: &Product, slot: Option<Slot>) -> [(&'static str, String); 7] {
    let s = slot.filter(Slot::active).unwrap_or(p.stock_slot());
    let has = |bit| s.flags & bit != 0;
    let scan = scans(p).iter().find(|c| (c.0, c.1) == (s.fps, has(flag::SCAN_16K))).map_or("其他组合", |c| c.2);
    // 这款没有的项目和原厂值总是一样，不会被当成改动
    [
        ("静止死区", s.deadzone.to_string()),
        ("休息模式", on_off(!has(flag::DISABLE_REST)).into()),
        ("落地平滑", landing(p, &s)),
        ("低速时降低 CPI", on_off(!has(flag::NO_DOWNSHIFT)).into()),
        ("直线修正", on_off(has(flag::ANGLE_SNAP)).into()),
        ("扫描率", scan.into()),
        ("帧同步", on_off(!has(flag::SYNC_OFF)).into()),
    ]
}
fn on_off(on: bool) -> &'static str {
    if on { "开" } else { "关" }
}
/// 只写和另一个状态不同的部分
fn mode_diff((hz, sync): (u32, bool), other: (u32, bool)) -> String {
    match (hz != other.0, sync != other.1) {
        (true, false) => format!("{hz} Hz"),
        (false, _) => format!("帧同步{}", on_off(sync)),
        _ => format!("{hz} Hz，帧同步{}", on_off(sync)),
    }
}
fn size(s: &Stage) -> String {
    if s.x == s.y { s.x.to_string() } else { format!("{} × {}", s.x, s.y) }
}
fn lod_text(l: &Lod) -> String {
    match l {
        Lod::Symmetric(l) => ["低", "中", "高"][(*l).min(2) as usize].into(),
        Lod::Asymmetric { lift, land } => format!("抬起 {lift}、落下 {land}"),
    }
}
fn minutes(s: u16) -> String {
    match (s / 60, s % 60) {
        (m, 0) => format!("{m} 分钟"),
        (m, s) => format!("{m} 分 {s} 秒"),
    }
}
/// 这款鼠标的官方更新器已经准备好
fn has_updater(product: &Product) -> bool {
    product.firmware.is_some_and(|f| updater_path(f).exists())
}

/// 导出时默认的文件名
fn file_name(product: &Product) -> String {
    format!("{}.json", product.name.to_lowercase().replace(char::is_whitespace, "-"))
}

/// 改过还没应用时，说明鼠标里现在的值；没改过是空
fn was<T: PartialEq>(now: &Option<T>, old: &Option<T>, text: impl Fn(&T, &T) -> String) -> SharedString {
    match (old, now) {
        _ if now == old => SharedString::new(),
        (Some(old), Some(now)) => text(old, now).into(),
        _ => "原先未读到".into(),
    }
}
/// 同上，一项里有几个值时只列有变化的
fn differing(parts: impl IntoIterator<Item = (bool, String)>) -> SharedString {
    let old: Vec<_> = parts.into_iter().filter(|p| p.0).map(|p| p.1).collect();
    old.join("、").into()
}
fn dpi_diff(old: &Dpi, new: &Dpi) -> String {
    if old.stages.len() != new.stages.len() {
        return format!("{} 档（{}）", old.stages.len(), old.stages.iter().map(size).collect::<Vec<_>>().join("、"));
    }
    let stages = old.stages.iter().zip(&new.stages).enumerate().filter(|(_, (a, b))| a != b);
    let stages = stages.map(|(i, (a, _))| format!("{} 档 {}", i + 1, size(a)));
    stages.chain((old.active != new.active).then(|| format!("选中 {} 档", old.active + 1))).collect::<Vec<_>>().join("、")
}
fn dynamic_diff(old: &Dynamic, new: &Dynamic) -> String {
    let mut parts = vec![];
    if old.enabled != new.enabled {
        parts.push(if old.enabled { "启用" } else { "关闭" }.to_string());
    }
    if old.mode != new.mode {
        parts.push(MODES[old.mode as usize & 3].into());
    }
    for (i, mode) in MODES.iter().enumerate().filter(|(i, _)| old.thresholds[*i] != new.thresholds[*i]) {
        parts.push(format!("{mode}阈值 {}", old.thresholds[i]));
    }
    parts.join("、")
}
fn set(flags: &mut u8, bit: u8, on: bool) {
    *flags = if on { *flags | bit } else { *flags & !bit };
}
/// 抬起为 `lift` 时，落下最高能设到几
fn highest_land(lift: u8) -> u8 {
    lift.saturating_sub(1).max(1)
}

/// 动作列表里各组的标题，以及从第几个动作开始
const GROUPS: [(usize, &str); 4] = [(0, "鼠标"), (8, "DPI"), (11, "媒体"), (17, "其他")];
const ACTIONS: [(Record, &str); 20] = [
    ([1, 1, 1, 0, 0, 0, 0], "左键"),
    ([1, 1, 2, 0, 0, 0, 0], "右键"),
    ([1, 1, 3, 0, 0, 0, 0], "中键"),
    ([1, 1, 4, 0, 0, 0, 0], "后退"),
    ([1, 1, 5, 0, 0, 0, 0], "前进"),
    ([1, 1, 9, 0, 0, 0, 0], "滚轮向上"),
    ([1, 1, 10, 0, 0, 0, 0], "滚轮向下"),
    ([0x0B, 1, 1, 0, 0, 0, 0], "双击左键"),
    (DPI_CYCLE, "DPI 循环"),
    ([6, 1, 1, 0, 0, 0, 0], "DPI 加一档"),
    ([6, 1, 2, 0, 0, 0, 0], "DPI 减一档"),
    // 消费类用途码为大端
    ([0x0A, 2, 0, 0xCD, 0, 0, 0], "播放/暂停"),
    ([0x0A, 2, 0, 0xB5, 0, 0, 0], "下一首"),
    ([0x0A, 2, 0, 0xB6, 0, 0, 0], "上一首"),
    ([0x0A, 2, 0, 0xE9, 0, 0, 0], "音量加"),
    ([0x0A, 2, 0, 0xEA, 0, 0, 0], "音量减"),
    ([0x0A, 2, 0, 0xE2, 0, 0, 0], "静音"),
    ([2, 2, 0, 0x04, 0, 0, 0], "键盘按键"),
    ([0; 7], "禁用"),
    (PROFILE_CYCLE, "切换板载档案"), // 只有 DeathAdder V2 Pro 有，见 actions
];
fn actions(p: &Product) -> &'static [(Record, &'static str)] {
    &ACTIONS[..ACTIONS.len() - !p.dav2() as usize]
}
/// 能改的那些键
fn keys_mut(buttons: &mut [Record]) -> &mut [Record] {
    let n = editable(buttons);
    &mut buttons[..n]
}

/// HID 键盘用途码
fn key_name(usage: u8) -> Option<String> {
    const REST: [(u8, &str); 51] = [
        (0x27, "0"), (0x28, "Enter"), (0x29, "Esc"), (0x2A, "Backspace"), (0x2B, "Tab"), (0x2C, "空格"), (0x2D, "-"),
        (0x2E, "="), (0x2F, "["), (0x30, "]"), (0x31, "\\"), (0x33, ";"), (0x34, "'"), (0x35, "`"), (0x36, ","),
        (0x37, "."), (0x38, "/"), (0x39, "CapsLock"), (0x46, "PrintScreen"), (0x47, "ScrollLock"), (0x48, "Pause"),
        (0x49, "Insert"), (0x4A, "Home"), (0x4B, "PageUp"), (0x4C, "Delete"), (0x4D, "End"), (0x4E, "PageDown"),
        (0x4F, "→"), (0x50, "←"), (0x51, "↓"), (0x52, "↑"), (0x53, "NumLock"), (0x54, "小键盘 /"), (0x55, "小键盘 *"),
        (0x56, "小键盘 -"), (0x57, "小键盘 +"), (0x58, "小键盘 Enter"), (0x59, "小键盘 1"), (0x5A, "小键盘 2"),
        (0x5B, "小键盘 3"), (0x5C, "小键盘 4"), (0x5D, "小键盘 5"), (0x5E, "小键盘 6"), (0x5F, "小键盘 7"),
        (0x60, "小键盘 8"), (0x61, "小键盘 9"), (0x62, "小键盘 0"), (0x63, "小键盘 ."), (0x64, "\\（ISO）"),
        (0x65, "菜单键"), (0x00, "（仅修饰键）"),
    ];
    match usage {
        0x04..=0x1D => Some(((b'A' + usage - 0x04) as char).to_string()),
        0x1E..=0x26 => Some((usage - 0x1D).to_string()),
        0x3A..=0x45 => Some(format!("F{}", usage - 0x39)),
        0x68..=0x73 => Some(format!("F{}", usage - 0x68 + 13)),
        _ => REST.iter().find(|k| k.0 == usage).map(|k| k.1.to_owned()),
    }
}

/// 键盘按键列表里的用途码，按显示顺序
fn usages() -> impl Iterator<Item = u8> {
    (0x04..=0x73).chain([0]).filter(|&u| key_name(u).is_some())
}

fn is_key(r: &Record) -> bool {
    r[..2] == [2, 2] && key_name(r[3]).is_some()
}
fn same_action(a: &Record, r: &Record) -> bool {
    if is_key(a) { is_key(r) } else { a == r }
}
fn action_name(r: &Record) -> Option<&'static str> {
    ACTIONS.iter().find(|a| same_action(&a.0, r)).map(|a| a.1)
}
const MODS: [(u8, &str); 4] = [(1, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Win")];
/// 动作的完整说法：键盘按键写成“Ctrl + C”，认不出的给出原始字节
fn action_text(r: &Record) -> String {
    if is_key(r) {
        let mods = MODS.iter().filter(|m| r[2] & m.0 != 0).map(|m| m.1.to_owned());
        return mods.chain(key_name(r[3])).collect::<Vec<_>>().join(" + ");
    }
    action_name(r).map_or_else(|| format!("{r:02X?}"), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Sim;
    use i_slint_backend_testing::*;
    use vv4_firmware::dav2;
    use slint::platform::{Key, PointerEventButton::Left, WindowEvent};
    use std::time::Duration;

    fn state(wired: bool) -> Msg {
        state_of(&PRODUCTS[0], wired)
    }
    fn state_of(product: &'static Product, wired: bool) -> Msg {
        let mut sim = Sim::of(product, wired, true);
        let mut m = Mouse(&mut sim);
        Msg::State(Ok(Box::new(State { info: m.info().unwrap(), settings: m.settings(), sensor: None })))
    }

    /// 不开窗口地操作界面。测试里不能点导入、导出和“选择文件…”“更换…”，它们会弹出系统对话框。
    struct Desk {
        ui: Main,
        app: Shared,
        sent: Receiver<Job>,
    }
    impl Desk {
        fn new() -> Self {
            init_no_event_loop();
            let ui = Main::new().unwrap();
            let (jobs, sent) = channel();
            let app = App::attach(&ui, jobs, channel().1, None);
            ui.window().set_size(slint::LogicalSize::new(1140.0, 1700.0));
            ui.show().unwrap();
            let desk = Self { ui, app, sent };
            desk.receive(state(false));
            desk
        }
        fn tick(&self) {
            (0..6).for_each(|_| mock_elapsed_time(Duration::from_millis(100)));
        }
        fn receive(&self, m: Msg) {
            let mut a = self.app.borrow_mut();
            a.receive(m);
            a.sync();
            drop(a);
            self.tick();
        }
        /// 同时改鼠标里的值和草稿
        fn both(&self, f: impl Fn(&mut Settings)) {
            let mut a = self.app.borrow_mut();
            f(&mut a.base);
            f(&mut a.draft);
            a.settle();
            a.sync();
            drop(a);
            self.tick();
        }
        fn draft(&self) -> Settings {
            self.app.borrow().draft.clone()
        }
        fn edited(&self) -> Vec<&'static str> {
            let a = self.app.borrow();
            a.draft.changes(&a.base)
        }
        fn page(&self, page: i32) {
            self.ui.global::<S>().set_page(page);
            self.tick();
        }
        fn find(&self, role: AccessibleRole, label: &str) -> ElementHandle {
            let mut all = ElementHandle::find_by_accessible_label(&self.ui, label);
            all.find(|e| e.accessible_role() == Some(role)).unwrap_or_else(|| panic!("界面上没有“{label}”"))
        }
        fn click(&self, role: AccessibleRole, label: &str) {
            self.find(role, label).mock_single_click(Left);
            self.tick();
        }
        fn key(&self, key: impl Into<SharedString>) {
            let text = key.into();
            self.ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            self.ui.window().dispatch_event(WindowEvent::KeyReleased { text });
            self.tick();
        }
        /// 点进数值框，一个字一个字地输入
        fn type_over(&self, label: &str, text: &str) {
            self.click(AccessibleRole::Spinbox, label);
            text.chars().for_each(|c| self.key(c));
        }
        /// 点页面标题旁的空白处
        fn leave(&self) {
            let position = slint::LogicalPosition::new(700.0, 30.0);
            self.ui.window().dispatch_event(WindowEvent::PointerPressed { position, button: Left });
            self.ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: Left });
            self.tick();
        }
    }
    const BOX: AccessibleRole = AccessibleRole::Spinbox;
    const BUTTON: AccessibleRole = AccessibleRole::Button;

    #[test]
    fn pending_edits_do_not_leak() {
        let t = Desk::new();
        let app = || t.app.borrow_mut();
        app().draft.sleep_s = Some(900);
        // 没应用的回报率不跟到另一种连接上，中间断开过也一样；其他改动保留
        for gap in [false, true] {
            t.receive(state(false));
            app().draft.rate = Some(2000);
            if gap {
                t.receive(Msg::State(Err("断开".into())));
                t.receive(state(false)); // 回到同一种连接，改动还在
                assert_eq!(app().draft.rate, Some(2000));
                t.receive(Msg::State(Err("断开".into())));
            }
            t.receive(state(true));
            assert_eq!((t.draft().rate, t.draft().sleep_s), (app().base.rate, Some(900)));
        }
    }

    /// 输入到一半时界面会重排，手上的操作不能断；发出去的必须是合法的、用户看得到的值
    #[test]
    fn typing() {
        let t = Desk::new();
        t.page(2);
        t.both(|s| {
            (s.sleep_s, s.low_battery, s.lod) = (Some(300), Some(2), Some(Lod::Asymmetric { lift: 12, land: 5 }));
            s.dpi.as_mut().unwrap().stages[0] = Stage { x: 1234, y: 1234, extra: 7 };
        });
        let stage = || t.draft().dpi.map(|d| (d.stages[0].x, d.stages[0].y)).unwrap();
        t.type_over("自动休眠", "600");
        t.type_over("第 1 档 DPI", "1650");
        assert_eq!((t.draft().sleep_s, stage()), (Some(600), (1650, 1650)));
        // 抬起先打出“3”会把落下压低，接着打成 15 时要还原
        t.type_over("抬起时停止追踪", "3");
        assert!(t.draft().lod == Some(Lod::Asymmetric { lift: 3, land: 2 }));
        t.key(Key::Backspace);
        t.key("1");
        t.key("5");
        assert!(t.draft().lod == Some(Lod::Asymmetric { lift: 15, land: 5 }));

        // 打到一半越界的不生效，离开时夹进范围；Esc 回到点进来之前的值，哪怕它越界
        t.type_over("自动休眠", "7");
        assert_eq!(t.draft().sleep_s, Some(600));
        t.leave();
        assert_eq!(t.draft().sleep_s, Some(15));
        t.type_over("低电量阈值", "50");
        assert_eq!(t.draft().low_battery, Some(50));
        t.key(Key::Escape);
        assert_eq!(t.draft().low_battery, Some(2));
        // 点进越界值又离开、删空又离开，都不算改动
        t.leave();
        t.type_over("低电量阈值", "");
        t.leave();
        t.type_over("低电量阈值", "");
        t.key(Key::Backspace);
        t.leave();
        assert_eq!(t.draft().low_battery, Some(2));
        assert_eq!(t.find(BOX, "低电量阈值").accessible_value().unwrap(), "2");
        t.type_over("自动休眠", "16");
        (0..3).for_each(|_| t.key(Key::DownArrow)); // 停在范围边上
        assert_eq!(t.draft().sleep_s, Some(15));

        // X、Y 分开时只改 Y，打到一半和 X 相等也不能合回去
        t.click(AccessibleRole::Switch, "X、Y 分别设置");
        t.type_over("第 1 档 DPI，Y", "1650");
        t.key("0");
        assert_eq!(stage(), (1650, 16500));

        // Ctrl+S 应用之前先收尾，写进去的是框里显示的值
        t.type_over("低电量阈值", "200");
        assert_eq!(t.draft().low_battery, Some(20));
        t.ui.invoke_commit();
        t.tick();
        assert_eq!(t.draft().low_battery, Some(100));
        // 正在读写时照样能改，读回来之后还在
        t.receive(Msg::Busy("正在读取…"));
        t.type_over("低电量阈值", "2");
        t.key("5");
        let mut now = Settings::default();
        now.clone_from(&t.app.borrow().base);
        t.receive(Msg::State(match state(false) {
            Msg::State(Ok(s)) => Ok(Box::new(State { settings: now, ..*s })),
            _ => unreachable!(),
        }));
        assert_eq!(t.draft().low_battery, Some(25));

        t.click(BUTTON, "应用 4 项");
        let Ok(Job::Apply { to: Some((_, false, 1)), now, want }) = t.sent.try_recv() else { panic!("没有发出应用") };
        assert!(*now == t.app.borrow().base && *want == t.draft());
        t.receive(Msg::Done(Err("失败".into())));
        t.click(BUTTON, "放弃");
        assert!(t.edited().is_empty());
        assert_eq!(t.draft().low_battery, Some(2));
    }

    #[test]
    fn curve_and_keys() {
        let t = Desk::new();
        t.page(3);
        // 按 Esc 连原来的弯曲形状一起还原；超出图的值照实显示，不改写
        t.both(|s| s.curve = Some((0..250).map(|i| 1.0 + 3.0 * (i as f32 / 249.0).powi(3)).collect()));
        t.type_over("第 5 个控制点", "1.5");
        assert_eq!(curve_nodes(&t.draft().curve.unwrap())[4], 1.5);
        t.key(Key::Escape);
        assert!(t.edited().is_empty());

        t.page(4);
        let select = |label: &str, down: usize| {
            t.click(AccessibleRole::Combobox, label);
            (0..down).for_each(|_| t.key(Key::DownArrow));
            t.key(Key::Return);
        };
        select("左键", 1);
        assert_eq!(t.edited(), ["按键"]);
        assert_eq!(t.find(BUTTON, "应用 1 项").accessible_enabled(), Some(false)); // 一个左键都没有了
        t.click(BUTTON, "左键改回鼠标里的值");
        assert!(t.edited().is_empty());
        select("侧键（前）", 13); // 从“前进”往下数是“键盘按键”
        t.click(AccessibleRole::Checkbox, "Ctrl");
        select("侧键（前）的键盘按键", 2);
        assert_eq!(t.draft().buttons.unwrap()[4], [2, 2, 1, 6, 0, 0, 0]);
    }

    /// 刷机必须先确认；确认框开着时别的都点不动
    #[test]
    fn flashing_asks_first() {
        let t = Desk::new();
        t.receive(state(true));
        t.app.borrow_mut().updater = true;
        t.page(1);
        t.app.borrow().sync();
        t.tick();
        let flash = || {
            t.find(BUTTON, "刷入原厂…").mock_single_click(Left);
            t.tick();
        };
        flash();
        assert!(t.sent.try_recv().is_err());
        assert_eq!(t.find(BUTTON, "更换…").accessible_enabled(), Some(false));
        t.key(Key::Return); // 焦点默认在“取消”上
        assert!(t.sent.try_recv().is_err() && t.app.borrow().confirm.is_none());
        flash();
        t.key(Key::Escape);
        assert!(t.sent.try_recv().is_err() && t.app.borrow().confirm.is_none());
        flash();
        t.click(BUTTON, "继续刷入");
        assert!(matches!(t.sent.try_recv(), Ok(Job::Flash(_, Package::Rollback))));
        t.app.borrow_mut().act(Act::Refresh, 0); // 正在处理时不再发新任务
        assert!(t.sent.try_recv().is_err());
    }

    /// 传感器页：不用先开总开关；改回原样就不算改过；关掉再打开，调好的值还在
    #[test]
    fn sensor_edits() {
        let t = Desk::new();
        let slot = || t.draft().slot.unwrap();
        t.type_over("静止死区", "20");
        assert!(slot().active() && slot().deadzone == 20);
        t.leave();
        t.type_over("静止死区", "40");
        assert!(t.edited().is_empty());
        t.leave();

        let tuned = Slot { deadzone: 20, fps: 3, ..Slot::STOCK };
        t.both(|s| s.slot = Some(tuned));
        t.type_over("静止死区", "5");
        t.click(AccessibleRole::Switch, "休息模式"); // 原厂是关
        t.type_over("落地平滑", "2");
        t.click(AccessibleRole::Switch, "直线修正"); // 原厂是关
        assert!(!t.ui.global::<S>().get_downshift());
        t.click(AccessibleRole::Switch, "低速时降低 CPI"); // 原厂是关
        assert_eq!(slot().flags & (flag::DISABLE_REST | flag::ANGLE_SNAP | flag::NO_DOWNSHIFT), flag::ANGLE_SNAP);
        assert_eq!(t.ui.global::<S>().get_pending(), 5);
        t.click(BUTTON, "静止时改回鼠标里的值");
        assert_eq!((slot().deadzone, slot().land_b, t.ui.global::<S>().get_pending()), (20, 2, 3));
        t.click(BUTTON, "移动时改回鼠标里的值");
        assert!(t.edited().is_empty());

        t.click(AccessibleRole::Switch, "自定义传感器设置");
        assert!(slot() == Slot::EMPTY);
        t.both(|s| s.slot = Some(Slot::EMPTY)); // 应用之后
        t.click(AccessibleRole::Switch, "自定义传感器设置");
        assert!(slot() == tuned);

        assert_eq!(mode_diff((8000, true), (1000, true)), "8000 Hz");
        assert_eq!(mode_diff((8000, false), (8000, true)), "帧同步关");
        assert_eq!(mode_diff((8000, false), (1000, true)), "8000 Hz，帧同步关");
    }

    /// 没有官方固件的鼠标：不显示传感器页，固件页没有刷机按钮，其他设置照常
    #[test]
    fn carbon_pages() {
        let carbon = PRODUCTS.iter().find(|p| p.firmware.is_none()).unwrap();
        let t = Desk::new();
        let has = |label: &str| ElementHandle::find_by_accessible_label(&t.ui, label).next().is_some();
        t.page(0);
        let mut sim = Sim::of(carbon, true, true); // 就算有应答，也不发补丁命令
        let mut m = Mouse(&mut sim);
        let state = State { info: m.info().unwrap(), settings: m.settings(), sensor: None };
        assert_eq!(state.settings.slot, None);
        t.receive(Msg::State(Ok(Box::new(state))));
        assert_eq!(t.ui.global::<S>().get_page(), 2);
        assert!(has("旋转角度") && !has("传感器"));
        t.page(1);
        assert!(has("还没有固件补丁") && !has("从官网下载") && !has("刷入补丁…"));
        t.app.borrow_mut().act(Act::Download, 0);
        assert!(t.sent.try_recv().is_err());
        assert_eq!(file_name(carbon), "deathadder-v4-pro-碳纤维版.json");
    }

    /// 另外几款：没有的设置不出现，值是这几款自己的；刷机前要说明没在真鼠标上试过
    #[test]
    fn trio_pages() {
        let t = Desk::new();
        let has = |label: &str| ElementHandle::find_by_accessible_label(&t.ui, label).next().is_some();
        // 还不知道是哪一款时，不能下载更新器
        t.app.borrow_mut().link = None;
        t.receive(Msg::State(Err(NOT_FOUND.into())));
        t.page(1);
        t.click(BUTTON, "从官网下载");
        assert!(t.sent.try_recv().is_err());
        for product in PRODUCTS.iter().filter(|p| p.trio && !p.dav2()) {
            let risk = "未经真机测试，风险自负";
            t.page(3);
            t.receive(state_of(product, true));
            assert_eq!(t.ui.global::<S>().get_page(), if product.tuning { 3 } else { 2 });
            t.page(2);
            assert_eq!(has("旋转角度"), product.tuning);
            t.page(0);
            assert!(!has("直线修正") && !has("低速时降低 CPI"));
            let slot = || t.draft().slot.unwrap();
            t.type_over("静止死区", "20");
            t.click(AccessibleRole::Switch, "落地平滑"); // 原厂是开
            t.click(AccessibleRole::RadioButton, "始终最高");
            t.click(AccessibleRole::Switch, "帧同步");
            let want = Slot { flags: trio::STOCK.flags | flag::SCAN_16K | flag::SYNC_OFF, deadzone: 20, land_a: 2, land_b: 2, ..trio::STOCK };
            assert!(slot() == want && product.takes(&want));
            assert_eq!(t.ui.global::<S>().get_pending(), 4);
            t.click(BUTTON, "移动时改回鼠标里的值");
            t.click(BUTTON, "扫描率改回鼠标里的值");
            t.click(BUTTON, "静止时改回鼠标里的值");
            assert!(t.edited().is_empty());

            t.app.borrow_mut().updater = true;
            t.page(1);
            t.app.borrow().sync();
            t.tick();
            t.click(BUTTON, "刷入补丁…");
            assert!(has(risk));
            t.click(BUTTON, "继续刷入");
            assert!(matches!(t.sent.try_recv(), Ok(Job::Flash(p, Package::Custom)) if p == product));
            t.receive(Msg::Done(Ok(String::new())));
        }
    }

    /// DeathAdder V2 Pro：传感器设置又少几项，按键多两个；换了板载档案，照旧档案改的东西不能写进去
    /// 指针和焦点各亮各的键，互不影响；换成键数不同的鼠标后不留着
    #[test]
    fn keys_light_up() {
        let t = Desk::new();
        t.page(4);
        let lit = || -> Vec<usize> {
            let masks = ElementHandle::find_by_element_type_name(&t.ui, "Mask");
            masks.enumerate().filter(|(_, m)| m.computed_opacity() > 0.5).map(|(i, _)| i).collect()
        };
        let point = |label: &str| {
            let e = t.find(AccessibleRole::Combobox, label);
            let (at, size) = (e.absolute_position(), e.size());
            let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
            t.ui.window().dispatch_event(WindowEvent::PointerMoved { position });
            t.tick();
        };
        t.click(AccessibleRole::Combobox, "右键");
        t.key(Key::Escape);
        point("左键");
        assert_eq!(lit(), [0, 1]);
        t.ui.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(700.0, 30.0) });
        t.tick();
        assert_eq!(lit(), [1]);
        point("侧键（前）");
        t.receive(state_of(&PRODUCTS[6], false));
        t.ui.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(700.0, 30.0) });
        t.tick();
        assert_eq!(lit(), [0; 0]);
    }

    #[test]
    fn dav2_pages() {
        let product = PRODUCTS.iter().find(|p| p.dav2()).unwrap();
        let t = Desk::new();
        let has = |label: &str| ElementHandle::find_by_accessible_label(&t.ui, label).next().is_some();
        let on = |profile| {
            let Msg::State(Ok(mut s)) = state_of(product, true) else { unreachable!() };
            s.info.profile = profile;
            t.receive(Msg::State(Ok(s)));
        };
        assert!(!t.ui.global::<S>().get_actions().iter().any(|a| a.text == "切换板载档案"));
        on(1);
        t.page(0);
        assert!(!has("静止死区") && !has("落地平滑") && !has("低速时降低 CPI"));
        t.click(AccessibleRole::Switch, "休息模式"); // 原厂睡醒后是开的
        t.click(AccessibleRole::Switch, "直线修正");
        t.click(AccessibleRole::RadioButton, "始终最高");
        t.click(AccessibleRole::Switch, "帧同步");
        let want = Slot { flags: dav2::FLAGS, ..dav2::STOCK };
        assert!(t.draft().slot == Some(want) && product.takes(&want));
        assert_eq!(t.ui.global::<S>().get_pending(), 4);
        t.page(2);
        assert!(has("高") && !has("分别设置"));

        t.page(4);
        for name in ["滚轮按下", "DPI 键（前）", "DPI 键（后）", "底部档案键"] {
            t.find(AccessibleRole::Combobox, name);
        }
        t.click(AccessibleRole::Combobox, "右键");
        (0..18).for_each(|_| t.key(Key::DownArrow));
        t.key(Key::Return);
        assert_eq!(t.draft().buttons.unwrap()[1], PROFILE_CYCLE);
        t.app.borrow_mut().draft.sleep_s = Some(900);
        on(2);
        assert_eq!((t.edited(), t.draft().slot), (vec!["自动休眠", "传感器"], Some(want)));
        t.click(BUTTON, "应用 5 项");
        assert!(matches!(t.sent.try_recv(), Ok(Job::Apply { to: Some((_, true, 2)), .. })));
    }

    /// 界面上的鼠标跟着真鼠标的外观走，断开就不画
    #[test]
    fn edition_follows_mouse() {
        let t = Desk::new();
        let s = || t.ui.global::<S>();
        let shown = || s().get_pictured().then(|| t.app.borrow().look.get().unwrap().1);
        let seen = |edition| {
            let Msg::State(Ok(mut s)) = state(true) else { unreachable!() };
            s.info.edition = edition;
            t.receive(Msg::State(Ok(s)));
        };
        assert_eq!(shown(), Some(0));
        seen(130);
        assert_eq!(shown(), Some(130));
        t.receive(Msg::State(Err("没有找到".into())));
        assert_eq!(shown(), None);
        // 图案下载好就叠上去，而且只叠在它自己那款上
        seen(131);
        assert_eq!(s().get_art().size().width, 0);
        t.receive(Msg::Art((0x00E5, 131), crate::art::Layer::new(534, 906)));
        assert_eq!(s().get_art().size().width, 534);
        seen(130);
        assert_eq!(s().get_art().size().width, 0);
    }

    /// 演示里改的东西不能带到真鼠标上，反过来也一样
    #[test]
    fn demo_stays_apart() {
        let t = Desk::new();
        let app = || t.app.borrow_mut();
        app().draft.sleep_s = Some(900);
        app().act(Act::DemoCustom, 0);
        assert!(matches!(t.sent.try_recv(), Ok(Job::Demo(Some(true)))));
        assert!(app().base == Settings::default() && app().draft == Settings::default());
        t.receive(state(true));
        t.receive(Msg::Done(Ok(String::new())));
        assert!(t.edited().is_empty());
        app().draft.sleep_s = Some(800);
        app().act(Act::DemoOff, 0);
        assert!(matches!(t.sent.try_recv(), Ok(Job::Demo(None))));
        app().act(Act::Apply, 0); // 还没重新读到设置，不能写
        t.receive(state(false));
        assert!(t.edited().is_empty() && t.sent.try_recv().is_err());
    }

    /// 没有操作时只画界面，草稿一个值都不能变，越界的也一样
    #[test]
    fn drawing_never_edits() {
        let t = Desk::new();
        t.both(|d| {
            (d.angle, d.low_battery, d.sleep_s, d.lod) = (Some(90), Some(1), Some(3), Some(Lod::Symmetric(7)));
            d.slot = Some(Slot { deadzone: 200, land_a: 9, land_b: 77, fps: 1, ..Slot::STOCK });
            d.leds = Some([9; 3]);
            d.curve = Some(vec![4.0; 250]);
            let dpi = d.dpi.as_mut().unwrap();
            (dpi.active, dpi.stages[0].x, dpi.stages[1].y) = (9, 3, 60000);
            let dynamic = d.dynamic.as_mut().unwrap();
            (dynamic.mode, dynamic.thresholds) = (3, [255; 4]);
        });
        let before = t.draft();
        for page in 0..5 {
            t.page(page);
            (0..60).for_each(|_| t.key(Key::Tab)); // 键盘走一遍也不算改动
            assert!(t.draft() == before, "第 {page} 页");
        }
        assert!(t.sent.try_recv().is_err());
    }
}
