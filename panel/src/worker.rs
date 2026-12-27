//! 后台线程：独占 HID，界面只通过消息与它交互。刷机也在这里等待，因此刷机期间不会有任何 HID 读写。
use crate::{art, hid, mouse::*, patch, sim::Sim};
use std::{fs, path::{Path, PathBuf}, process::Command, sync::{Arc, atomic::{AtomicU8, Ordering::Relaxed}, mpsc::*}, thread::sleep, time::Duration};

pub enum Job {
    /// 接收器发来通知：鼠标连上或断开了
    Link,
    Refresh,
    /// 换成模拟鼠标（Some(是否已打补丁)），或换回真鼠标
    Demo(Option<bool>),
    Apply { wired: bool, now: Box<Settings>, want: Box<Settings> },
    ReapplyLod(Lod),
    ClearSlot,
    DownloadUpdater,
    UseUpdater(PathBuf),
    Flash(patch::Package),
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
    /// 这个外观编号的图案准备好了
    Art(u8, art::Layer),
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
pub fn updater_path() -> PathBuf {
    data_dir().join("official-updater.exe")
}

struct Worker {
    port: Option<Port>,
    /// 设置已写入，但传感器要等鼠标重启才会照做；这里是重启前读到的寄存器
    stale: Option<[u8; 5]>,
    events: Sender<Msg>,
    /// 有新消息时叫醒界面
    wake: Arc<dyn Fn() + Send + Sync>,
    /// 最近一次去取图案的外观编号，0 是还没取过；没取到也不再试，等下次启动
    art: Arc<AtomicU8>,
}

/// `demo`：Some(是否已打补丁) 时用模拟鼠标。
pub fn spawn(demo: Option<bool>, wake: impl Fn() + Send + Sync + 'static) -> (Sender<Job>, Receiver<Msg>) {
    let (jobs, inbox) = channel();
    let (events, outbox) = channel();
    let link = jobs.clone();
    std::thread::spawn(move || hid::listen(|| _ = link.send(Job::Link)));
    std::thread::spawn(move || Worker { port: simulated(demo), stale: None, events, wake: Arc::new(wake), art: Arc::default() }.run(inbox));
    (jobs, outbox)
}

fn simulated(demo: Option<bool>) -> Option<Port> {
    demo.map(|hooked| Port::Sim(Box::new(Sim::new(false, hooked))))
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
        let mut why = Error::Invalid(format!("没有找到 {NAME}"));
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
                let mut m = Mouse(p.link());
                let settings = m.settings();
                let sensor = settings.slot.and_then(|_| m.sensor_mode().ok());
                // 最后再问一次：读到一半断开的话，这里会失败，不会把没读到的项当成新设置
                m.info().map_err(|e| e.to_string()).map(|info| Box::new(State { info, settings, sensor }))
            }
        };
        if state.is_err() && !matches!(self.port, Some(Port::Sim(_))) {
            self.port = None;
        }
        self.stale = state.as_ref().ok().and_then(|s| {
            let want = expected_mode(s.settings.rate?, s.info.wired, s.settings.slot?);
            s.sensor.filter(|&regs| classify(regs) != Some(want))
        });
        let art = state.as_ref().ok().and_then(|s| art::find(s.info.edition?));
        self.send(Msg::State(state));
        if let Some(art) = art
            && self.art.swap(art.edition, Relaxed) != art.edition
        {
            let (events, wake, latest) = (self.events.clone(), self.wake.clone(), self.art.clone());
            std::thread::spawn(move || {
                // 下载期间可能换了另一只鼠标，别盖掉它的图案
                if let Some(layer) = art.load()
                    && latest.load(Relaxed) == art.edition
                {
                    let _ = events.send(Msg::Art(art.edition, layer));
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
            Job::Link => return, // 在 run 里处理
            Job::Refresh => {
                self.send(Msg::Busy("正在读取…"));
                Ok(String::new()) // 有没有读到，标题栏会显示
            }
            Job::Demo(demo) => {
                self.send(Msg::Busy("正在读取…"));
                self.port = simulated(demo);
                Ok(String::new())
            }
            Job::Apply { wired, now, want } => {
                self.send(Msg::Busy("正在写入…"));
                // 改动是按另一种连接的设置做的话，回报率会写错地方
                self.mouse().and_then(|mut m| {
                    if m.0.wired() != wired {
                        return Err("连接方式变了，请检查后重新应用".into());
                    }
                    match m.apply(&now, &want) {
                        Ok(done) if done.is_empty() => Ok("没有需要写入的更改".into()),
                        Ok(_) => Ok("已写入".into()),
                        Err((done, e)) if done.is_empty() => Err(text(e)),
                        Err((done, e)) => Err(format!("{e}（已写入：{}；其余未写）", done.join("、"))),
                    }
                })
            }
            Job::ReapplyLod(l) => {
                self.mouse().and_then(|mut m| m.set_lod(&l).map_err(text)).map(|_| "抬起高度已重新生效".into())
            }
            Job::ClearSlot => {
                self.send(Msg::Busy("正在清除…"));
                match &mut self.port {
                    Some(Port::Sim(s)) => {
                        Mouse(&mut **s).clear_slot().map_err(text).map(|_| "只清除了模拟鼠标。要清除真鼠标，请先退出演示。".into())
                    }
                    _ => rescue().map(|_| "已清除，请拔掉数据线，关机 5 秒以上再打开".into()),
                }
            }
            Job::DownloadUpdater => {
                self.send(Msg::Busy("正在下载更新器…"));
                download_updater().map(|_| "更新器已下载".into())
            }
            Job::UseUpdater(path) => use_updater(&path).map(|_| "更新器校验通过".into()),
            Job::Flash(pkg) => {
                self.send(Msg::Busy("请在更新器窗口里操作，关闭后自动继续"));
                match &self.port {
                    Some(Port::Sim(_)) => Err("演示模式不能刷机".into()),
                    _ => flash(pkg).and_then(|before| verify_flash(pkg, before)),
                }
            }
        };
        self.refresh();
        self.send(Msg::Done(result));
    }
}

/// 清空高级传感器设置：逐个尝试所有接口，任意一个成功即可。
pub fn rescue() -> std::result::Result<(), String> {
    let mut last = "没有找到鼠标".to_string();
    for mut h in hid::discover() {
        match Mouse(&mut h).clear_slot() {
            Ok(()) => return Ok(()),
            Err(Error::Status(3 | 5)) => last = "鼠标拒绝了清除命令：没打固件补丁，或保存失败，请重试".into(),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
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

pub fn use_updater(path: &Path) -> std::result::Result<(), String> {
    let bytes = fs::read(path).map_err(io("读取更新器失败"))?;
    patch::check_updater(&bytes)?;
    fs::create_dir_all(data_dir()).map_err(io("创建数据目录失败"))?;
    fs::write(updater_path(), bytes).map_err(io("保存更新器失败"))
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

fn download_updater() -> std::result::Result<(), String> {
    let tmp = data_dir().join("download.tmp");
    fetch(patch::UPDATER_URL, &tmp)?;
    let result = use_updater(&tmp);
    let _ = fs::remove_file(&tmp);
    result
}

/// 生成刷机包并运行它，直到它退出。返回刷机前的固件版本。
fn flash(pkg: patch::Package) -> std::result::Result<[u8; 3], String> {
    let mut found = hid::discover();
    if !found.iter().any(|h| h.wired()) {
        return Err("刷机必须用数据线直连鼠标".into());
    }
    if found.iter().any(|h| !h.wired()) {
        return Err("请先拔掉接收器".into());
    }
    let (before, patched) = found
        .iter_mut()
        .find_map(|h| Some((Mouse(h).info().ok()?.version, Mouse(h).slot().is_ok())))
        .ok_or("读不到鼠标固件版本，没有刷入")?;
    // 刷机包的版本号被抬高了，更新器自己不会再拦住“用旧固件覆盖更新的官方固件”
    if before > [1, 4, 1] && !patched {
        let v = patch::version_string(before);
        return Err(format!("只支持 v1.04.01，鼠标现在是 v{v}，没有刷入"));
    }
    let tasks = hidden("tasklist.exe").args(["/FO", "CSV", "/NH"]).output().map_err(io("检查 Synapse 失败"))?;
    let tasks = String::from_utf8_lossy(&tasks.stdout);
    if let Some(name) = ["Razer Synapse 3.exe", "RazerAppEngine"].iter().find(|n| tasks.contains(*n)) {
        return Err(format!("请先从托盘退出雷蛇软件（{name} 正在运行）"));
    }
    let updater = fs::read(updater_path()).map_err(io("请先准备官方更新器"))?;
    let exe = data_dir().join(pkg.file_name());
    fs::write(&exe, pkg.build(&updater)?).map_err(io("保存刷机包失败"))?;
    // 更新器会把自己解压到 %TEMP% 下的同名位置，残留的旧文件会让它静默退出。
    // 先整体改名：若上次的更新器仍在运行，改名会失败，它的文件一个都不会被动到。
    let temp = |ext: &str| std::env::temp_dir().join(pkg.file_name().replace(".exe", ext));
    let trash = temp(".old");
    let _ = fs::remove_dir_all(&trash);
    let missing = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r.map_err(io("上次的更新器还没退出，请先关闭它")),
    };
    missing(fs::rename(temp(""), &trash))?;
    let _ = fs::remove_dir_all(&trash);
    missing(fs::remove_file(temp(".exe")))?;
    missing(fs::remove_file(temp(".zip")))?;
    run_elevated(&exe).map(|_| before)
}

/// 等鼠标重启并重新枚举，再核对它上报的固件版本。
/// 更新器自己最多等约 80 秒；这里等得更久，免得在鼠标还在写固件时就叫用户拔线。
fn verify_flash(pkg: patch::Package, before: [u8; 3]) -> std::result::Result<String, String> {
    for _ in 0..45 {
        sleep(Duration::from_secs(2));
        let info = hid::discover().iter_mut().filter(|h| h.wired()).find_map(|h| Mouse(h).info().ok());
        if let Some(i) = info {
            let now = patch::version_string(i.version);
            return if i.version == before && before == pkg.device_version() {
                Ok(format!(
                    "刷入前后都是 v{now}，请确认更新器没报失败，且今天的日志里有“Upgrade success.”：%APPDATA%\\Razer\\CFU\\Logs\\ViperV4ProCFU"
                ))
            } else if i.version == pkg.device_version() {
                Ok(format!("刷入成功，鼠标固件是 v{now}"))
            } else {
                Err(format!("没有刷入，鼠标固件仍是 v{now}"))
            };
        }
    }
    Err("鼠标没有重新连上，请重新插拔数据线".into())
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
