//! 后台线程：独占 HID，界面只通过消息与它交互。刷机也在这里等待，因此刷机期间不会有任何 HID 读写。
use crate::{art, hid, mouse::*, patch::{self, Firmware}, sim::Sim};
use std::{fs, path::{Path, PathBuf}, process::Command, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}, mpsc::*}, thread::sleep, time::Duration};

/// 设置是从哪读来的：哪款鼠标，是不是有线，第几个板载档案
pub type Place = (&'static Product, bool, u8);

pub enum Job {
    /// 接收器发来通知：鼠标连上或断开了
    Link,
    /// 接收器发来通知：在鼠标上换了 DPI 或回报率
    Changed,
    Refresh,
    /// 换成模拟鼠标（Some(是否已打补丁)），或换回真鼠标
    Demo(Option<bool>),
    Apply { to: Option<Place>, now: Box<Settings>, want: Box<Settings> },
    ReapplyLod(Lod),
    DownloadUpdater(&'static Firmware),
    UseUpdater(&'static Firmware, PathBuf),
    Flash(&'static Product, patch::Package),
}
pub struct State {
    pub info: Info,
    pub settings: Settings,
    pub sensor: Option<[u8; 5]>,
}
pub enum Msg {
    Busy(&'static str),
    /// Err = 没连上，附原因
    State(std::result::Result<Box<State>, String>),
    Done(std::result::Result<String, String>),
    /// 这个外观的图案准备好了
    Art(art::Key, art::Layer),
}

enum Port {
    Hid(hid::Hid),
    Sim(Box<Sim>),
}
impl Port {
    fn link(&mut self) -> &mut dyn Link {
        match self {
            Port::Hid(h) => h,
            Port::Sim(s) => &mut **s,
        }
    }
}

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("b-razer-mods")
}
/// 校验过的官方更新器副本
pub fn updater_path(firmware: &Firmware) -> PathBuf {
    let name = match firmware.stem {
        "vv4" => "official-updater.exe".into(), // 旧版本就用这个名字，免得已经下载过的又下一遍
        stem => format!("official-updater-{stem}-{}.exe", firmware.release()), // 官方出了新版，旧的就不算数
    };
    data_dir().join(name)
}

struct Worker {
    port: Option<Port>,
    /// 上次读到的设置，以及是哪只鼠标、哪种连接的
    last: Option<(&'static Product, bool, Settings)>,
    /// 设置已写入，但传感器要等鼠标重启才会照做；这里是重启前读到的寄存器
    stale: Option<[u8; 5]>,
    events: Sender<Msg>,
    /// 有新消息时叫醒界面
    wake: Arc<dyn Fn() + Send + Sync>,
    /// 最近一次去取的是哪个外观的图案；没取到也不再试，等下次启动
    art: Arc<Mutex<art::Key>>,
    /// 已经有一个 `Job::Changed` 在排队。连按几下只读一次
    changed: Arc<AtomicBool>,
}

/// `demo`：Some(是否已打补丁) 时用模拟鼠标。
pub fn spawn(demo: Option<bool>, wake: impl Fn() + Send + Sync + 'static) -> (Sender<Job>, Receiver<Msg>) {
    let (jobs, inbox) = channel();
    let (events, outbox) = channel();
    let changed = Arc::new(AtomicBool::new(false));
    let (notify, queued) = (jobs.clone(), changed.clone());
    std::thread::spawn(move || {
        hid::listen(|what| {
            _ = match what {
                hid::Heard::Link => notify.send(Job::Link),
                hid::Heard::Changed if queued.swap(true, Relaxed) => Ok(()),
                hid::Heard::Changed => notify.send(Job::Changed),
            }
        })
    });
    std::thread::spawn(move || Worker { port: simulated(demo), last: None, stale: None, events, wake: Arc::new(wake), art: Arc::default(), changed }.run(inbox));
    (jobs, outbox)
}

fn simulated(demo: Option<bool>) -> Option<Port> {
    demo.map(|hooked| Port::Sim(Box::new(Sim::new(false, hooked))))
}

/// 读取全部状态。读到一半无线断一下，会有几项没读到，界面会以为鼠标没有这些项，把没应用的改动也扔掉。
/// 所以比上次少了就再读，最多三遍。读到一半换了档案也再读，免得两个档案的设置混在一起。
pub fn read(link: &mut dyn Link, last: Option<&(&'static Product, bool, Settings)>) -> Result<Box<State>> {
    let before = last.filter(|l| (l.0, l.1) == (link.product(), link.wired()));
    let mut m = Mouse(link);
    for last in [false, false, true] {
        let profile = m.profile().ok();
        let settings = m.settings();
        if !last && before.is_some_and(|b| settings.lacks(&b.2)) {
            sleep(Duration::from_millis(300));
            continue;
        }
        let sensor = settings.slot.and_then(|_| m.sensor_mode().ok());
        // 最后再问一次：读到一半断开的话，这里会失败，不会把没读到的项当成新设置
        let info = m.info()?;
        if profile == Some(info.profile) {
            return Ok(Box::new(State { info, settings, sensor }));
        }
    }
    Err(Error::Mismatch("板载档案"))
}

impl Worker {
    fn send(&self, e: Msg) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    fn run(mut self, jobs: Receiver<Job>) {
        let mut seen = hid::fingerprint();
        self.refresh();
        loop {
            match jobs.recv_timeout(Duration::from_secs(2)) {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(Job::Changed) => {
                    sleep(Duration::from_millis(400)); // 等连按结束，换回报率时无线也会断一下
                    self.changed.store(false, Relaxed);
                    if matches!(self.port, Some(Port::Hid(_))) {
                        self.refresh();
                    }
                }
                Ok(Job::Link) | Err(RecvTimeoutError::Timeout) if matches!(self.port, Some(Port::Sim(_))) => {}
                Ok(job) if !matches!(job, Job::Link) => self.job(job),
                heard => {
                    // 插拔，鼠标刚才在休眠，接收器通知说它断开了，或者等到了它重启
                    let now = hid::fingerprint();
                    if now != seen || (self.port.is_none() && !now.is_empty()) || (heard.is_ok() && self.lost()) || self.restarted() {
                        seen = now;
                        self.refresh();
                    }
                }
            }
        }
    }

    fn lost(&mut self) -> bool {
        self.mouse().is_ok_and(|mut m| m.lost())
    }

    /// 无线连接时鼠标重启不会有插拔，只能看寄存器变没变。关机期间读不到，不算。
    fn restarted(&mut self) -> bool {
        self.stale.is_some_and(|old| self.mouse().is_ok_and(|mut m| m.sensor_mode().is_ok_and(|now| now != old)))
    }

    /// 重新选择连接（有线优先）并读取全部状态。
    fn refresh(&mut self) {
        let mut why = Error::Invalid(NOT_FOUND.into());
        if !matches!(self.port, Some(Port::Sim(_))) {
            self.port = None;
            for mut h in hid::discover() {
                match Mouse(&mut h).info() {
                    Ok(_) => {
                        self.port = Some(Port::Hid(h));
                        break;
                    }
                    Err(e) => why = e,
                }
            }
        }
        let state = match &mut self.port {
            None => Err(why.to_string()),
            Some(p) => {
                if let Port::Sim(s) = p {
                    s.restart(); // 模拟鼠标没有电源开关，每次读之前都当作刚重启过
                }
                read(p.link(), self.last.as_ref()).map_err(|e| e.to_string())
            }
        };
        if let Ok(s) = &state {
            self.last = Some((s.info.product, s.info.wired, s.settings.clone()));
        }
        if state.is_err() && !matches!(self.port, Some(Port::Sim(_))) {
            self.port = None;
        }
        self.stale = state.as_ref().ok().and_then(|s| {
            let want = expected_mode(s.settings.rate?, s.info.wired, s.settings.slot?);
            s.sensor.filter(|&regs| classify(regs) != Some(want))
        });
        let art = state.as_ref().ok().and_then(|s| art::find((s.info.product.wired, s.info.edition)));
        self.send(Msg::State(state));
        if let Some(art) = art
            && std::mem::replace(&mut *self.art.lock().unwrap(), art.key) != art.key
        {
            let (events, wake, latest) = (self.events.clone(), self.wake.clone(), self.art.clone());
            std::thread::spawn(move || {
                // 下载期间可能换了另一只鼠标，别盖掉它的图案
                if let Some(layer) = art.load()
                    && *latest.lock().unwrap() == art.key
                {
                    let _ = events.send(Msg::Art(art.key, layer));
                    wake();
                }
            });
        }
    }

    fn mouse(&mut self) -> std::result::Result<Mouse<'_>, String> {
        self.port.as_mut().map(|p| Mouse(p.link())).ok_or_else(|| "鼠标未连接".into())
    }

    fn job(&mut self, job: Job) {
        let text = |e: Error| e.to_string();
        let result = match job {
            Job::Link | Job::Changed => return, // 在 run 里处理
            Job::Refresh => {
                self.send(Msg::Busy("正在读取…"));
                Ok(String::new()) // 有没有读到，标题栏会显示
            }
            Job::Demo(demo) => {
                self.send(Msg::Busy("正在读取…"));
                self.port = simulated(demo);
                Ok(String::new())
            }
            Job::Apply { to, now, want } => {
                self.send(Msg::Busy("正在写入…"));
                // 改动可能是照着另一款鼠标、另一种连接或另一个档案的设置做的
                self.mouse().and_then(|mut m| {
                    let Some(to) = to.filter(|t| (t.0, t.1) == (m.0.product(), m.0.wired())) else {
                        return Err("连接变了，请重新应用".into());
                    };
                    if m.profile().map_err(text)? != to.2 {
                        return Err(MOVED.into());
                    }
                    match m.apply(&now, &want) {
                        Ok(done) if done.is_empty() => Ok("没有更改".into()),
                        Ok(_) => Ok("已写入".into()),
                        Err((done, e)) if done.is_empty() => Err(text(e)),
                        Err((done, e)) => Err(format!("{e}（已写入：{}）", done.join("、"))),
                    }
                })
            }
            Job::ReapplyLod(l) => {
                self.mouse().and_then(|mut m| m.set_lod(&l).map_err(text)).map(|_| "抬起高度已重新生效".into())
            }
            Job::DownloadUpdater(firmware) => {
                self.send(Msg::Busy("正在下载更新器…"));
                download_updater(firmware).map(|_| "更新器已下载".into())
            }
            Job::UseUpdater(firmware, path) => use_updater(firmware, &path).map(|_| "更新器校验通过".into()),
            Job::Flash(product, pkg) => {
                self.send(Msg::Busy("刷完后直接关掉更新器"));
                match (&self.port, product.firmware) {
                    (Some(Port::Sim(_)), _) => Err("演示模式不能刷机".into()),
                    (_, None) => Err("没有这款鼠标的固件".into()),
                    (_, Some(f)) => flash(product, f, pkg).and_then(|(before, logged)| {
                        self.send(Msg::Busy("正在核对…"));
                        verify_flash(product, f, pkg, before, logged)
                    }),
                }
            }
        };
        self.refresh();
        self.send(Msg::Done(result));
    }
}

/// 面板是窗口程序，不加这个标志会闪出控制台窗口。
fn hidden(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(program);
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    c
}

fn io(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}：{e}")
}

pub fn use_updater(firmware: &Firmware, path: &Path) -> std::result::Result<(), String> {
    let bytes = fs::read(path).map_err(io("读取更新器失败"))?;
    firmware.check_updater(&bytes)?;
    fs::create_dir_all(data_dir()).map_err(io("创建数据目录失败"))?;
    fs::write(updater_path(firmware), bytes).map_err(io("保存更新器失败"))
}

/// 用 Windows 自带的 curl 下载。内容对不对由调用的地方用 SHA-256 把关。
pub fn fetch(url: &str, to: &Path) -> std::result::Result<(), String> {
    fs::create_dir_all(data_dir()).map_err(io("创建数据目录失败"))?;
    let out = hidden("curl.exe")
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--max-time", "120", "--output"])
        .arg(to)
        .arg(url)
        .output()
        .map_err(io("启动 curl.exe 失败"))?;
    if !out.status.success() {
        return Err(format!("下载失败：{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

fn download_updater(firmware: &Firmware) -> std::result::Result<(), String> {
    let tmp = data_dir().join("download.tmp");
    fetch(firmware.url, &tmp)?;
    let result = use_updater(firmware, &tmp);
    let _ = fs::remove_file(&tmp);
    result
}

/// Viper V4 Pro 的更新器每刷成一次就在日志里记一行，日志只增不减。返回一共记了几次；另外几款的日志里没有这个，返回 None。
fn upgrades_logged(product: &Product) -> Option<usize> {
    if product.trio {
        return None;
    }
    let dir = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Razer\CFU\Logs\ViperV4ProCFU");
    let logs = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| fs::read(f.path()).ok());
    Some(logs.map(|log| String::from_utf8_lossy(&log).matches("Upgrade success.").count()).sum())
}

/// 生成刷机包并运行它，直到它退出。返回刷机前的固件版本，以及当时的 `upgrades_logged`。
fn flash(product: &Product, firmware: &Firmware, pkg: patch::Package) -> std::result::Result<([u8; 3], Option<usize>), String> {
    let mut found = hid::discover();
    found.retain(|h| h.product() == product);
    if !found.iter().any(|h| h.wired()) {
        return Err("请用数据线连接鼠标".into());
    }
    if found.iter().any(|h| !h.wired()) {
        return Err("请先拔掉接收器".into());
    }
    let (before, patched) = found
        .iter_mut()
        .find_map(|h| Some((Mouse(h).info().ok()?.version, Mouse(h).slot().is_ok())))
        .ok_or("读不到固件版本")?;
    // 刷机包的版本号被抬高了，更新器自己不会再拦住“用旧固件覆盖更新的官方固件”
    // 补丁自己的版本号总能刷，哪怕补丁不应答：那正是要刷回原厂的时候
    if before > firmware.stock && before != vv4_firmware::VERSION && !patched {
        let v = patch::version_string(before);
        return Err(format!("不支持固件 v{v}"));
    }
    let tasks = hidden("tasklist.exe").args(["/FO", "CSV", "/NH"]).output().map_err(io("检查 Synapse 失败"))?;
    let tasks = String::from_utf8_lossy(&tasks.stdout);
    if ["Razer Synapse 3.exe", "RazerAppEngine"].iter().any(|n| tasks.contains(n)) {
        return Err("请先从托盘退出 Razer Synapse".into());
    }
    let updater = fs::read(updater_path(firmware)).map_err(io("请先准备官方更新器"))?;
    let name = firmware.file_name(pkg);
    let exe = data_dir().join(&name);
    fs::write(&exe, firmware.build(pkg, &updater)?).map_err(io("保存刷机包失败"))?;
    // 更新器会把自己解压到 %TEMP% 下的同名位置，残留的旧文件会让它静默退出。
    // 先整体改名：若上次的更新器仍在运行，改名会失败，它的文件一个都不会被动到。
    let temp = |ext: &str| std::env::temp_dir().join(name.replace(".exe", ext));
    let trash = temp(".old");
    let _ = fs::remove_dir_all(&trash);
    let missing = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r.map_err(io("请先关闭上次的更新器")),
    };
    missing(fs::rename(temp(""), &trash))?;
    let _ = fs::remove_dir_all(&trash);
    missing(fs::remove_file(temp(".exe")))?;
    missing(fs::remove_file(temp(".zip")))?;
    let logged = upgrades_logged(product);
    run_elevated(&exe).map(|_| (before, logged))
}

/// 等鼠标重启并重新枚举，再核对它上报的固件版本。
/// 更新器自己最多等约 80 秒；这里等得更久，免得在鼠标还在写固件时就叫用户拔线。
fn verify_flash(product: &Product, firmware: &Firmware, pkg: patch::Package, before: [u8; 3], logged: Option<usize>) -> std::result::Result<String, String> {
    for _ in 0..45 {
        sleep(Duration::from_secs(2));
        let info = hid::discover().iter_mut().filter(|h| h.product() == product && h.wired()).find_map(|h| Mouse(h).info().ok());
        if let Some(i) = info {
            let logged = logged.map(|n| upgrades_logged(product) > Some(n));
            return flash_result(firmware.device_version(pkg), before, i.version, logged);
        }
    }
    // 另外几款刷到一半可能停在刷机模式，面板认不出来，但更新器能接着刷。DeathAdder V4 Pro 的更新器要在鼠标页等着它插上
    let exe = data_dir().join(firmware.file_name(pkg));
    Err(match product.wired {
        0x00BE => format!("鼠标未连接。没刷完的话，拔掉线运行 {}，关掉面板，到鼠标那一页再插上", exe.display()),
        _ if product.trio => format!("鼠标未连接。没刷完的话，插着线再运行一次 {}", exe.display()),
        _ => "鼠标未连接".into(),
    })
}

/// 重刷同一个版本时，刷入前后的版本号一样，只能看更新器的日志；`logged` 是 None 就是日志里看不出来。
pub fn flash_result(want: [u8; 3], before: [u8; 3], now: [u8; 3], logged: Option<bool>) -> std::result::Result<String, String> {
    let v = patch::version_string(now);
    match logged {
        _ if now != want => Err(format!("没有刷入，仍是 v{v}")),
        _ if now != before => Ok(format!("刷入成功：v{v}")),
        Some(true) => Ok(format!("刷入成功：v{v}")),
        Some(false) => Err(format!("没查到刷入记录，当前是 v{v}")), // 多半是没刷就关了更新器
        None => Ok(format!("当前固件 v{v}")),
    }
}

fn run_elevated(exe: &std::path::Path) -> std::result::Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::*, System::Threading::*, UI::Shell::*, UI::WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file) = (wide("runas".as_ref()), wide(exe.as_os_str()));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        (info.lpVerb, info.lpFile, info.nShow) = (verb.as_ptr(), file.as_ptr(), SW_SHOWNORMAL);
        if ShellExecuteExW(&mut info) == 0 {
            return Err(format!("更新器没有启动：{}", std::io::Error::last_os_error()));
        }
        if info.hProcess.is_null() {
            return Err("更新器没有启动".into());
        }
        let waited = WaitForSingleObject(info.hProcess, INFINITE);
        CloseHandle(info.hProcess);
        if waited == WAIT_OBJECT_0 { Ok(()) } else { Err("等待更新器失败".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 改动是照着哪只鼠标、哪种连接、哪个档案做的，就只能写回那里
    #[test]
    fn apply_checks_the_place() {
        let product = &PRODUCTS[6];
        for (to, off, said) in [
            ((product, false, 1), false, Ok("已写入".to_owned())),
            ((product, false, 2), false, Err(MOVED.to_owned())),
            ((product, true, 1), false, Err("连接变了，请重新应用".to_owned())),
            ((&PRODUCTS[5], false, 1), false, Err("连接变了，请重新应用".to_owned())),
            ((product, false, 1), true, Err(Error::Asleep.to_string())),
        ] {
            let mut sim = Sim::of(product, false, true);
            let now = Mouse(&mut sim).settings();
            sim.off = off;
            let (events, inbox) = channel();
            let mut worker = Worker {
                port: Some(Port::Sim(Box::new(sim))), last: None, stale: None, events, wake: Arc::new(|| {}), art: Arc::default(), changed: Arc::default(),
            };
            let want = Settings { sleep_s: Some(600), ..now.clone() };
            worker.job(Job::Apply { to: Some(to), now: Box::new(now), want: Box::new(want) });
            let Some(Port::Sim(sim)) = &worker.port else { unreachable!() };
            assert_eq!(sim.writes.is_empty(), said.is_err());
            assert!(inbox.try_iter().any(|m| matches!(m, Msg::Done(r) if r == said)), "{said:?}");
        }
    }
}
