#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod art;
mod hid;
mod mouse;
mod patch;
mod sim;
#[cfg(test)]
mod tests;
mod worker;

use std::{fs, path::Path, process::ExitCode};

const HELP: &str = "\
b-razer-mods：雷蛇鼠标的固件补丁，以及官方调不了的设置，支持 Viper V4 Pro、Viper V3 Pro、DeathAdder V4 Pro、DeathAdder V3 Pro、Viper V2 Pro、DeathAdder V2 Pro
DeathAdder V4 Pro 碳纤维版还没有固件补丁，只能改基本设置

  b-razer-mods                               打开图形界面
  b-razer-mods demo [stock]                  用模拟鼠标打开图形界面（加 stock 则模拟原厂固件）
  b-razer-mods status                        显示鼠标状态与全部设置（JSON）
  b-razer-mods build <官方更新器.exe> <目录>  只生成补丁包和回滚包，不刷机
  b-razer-mods image <官方更新器.exe> <文件>  导出打过补丁的固件镜像，供 tools 里的模拟器离机验证";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let demo = match args[..] {
        [] => None,
        ["demo"] => Some(true),
        ["demo", "stock"] => Some(false),
        _ => {
            // 发布版是窗口程序，命令行输出要接到父控制台
            unsafe { windows_sys::Win32::System::Console::AttachConsole(u32::MAX) };
            return match cli(&args) {
                Ok(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            };
        }
    };
    match app::run(demo) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            rfd::MessageDialog::new().set_title("无法打开界面").set_description(e.to_string()).show();
            ExitCode::FAILURE
        }
    }
}

fn cli(args: &[&str]) -> Result<String, String> {
    let read = |p: &str| fs::read(p).map_err(|e| format!("读取 {p} 失败：{e}"));
    let write = |p: &Path, b: &[u8]| fs::write(p, b).map_err(|e| format!("写入 {} 失败：{e}", p.display()));
    match *args {
        ["status"] => {
            let mut last = mouse::NOT_FOUND.to_owned();
            for mut h in hid::discover() {
                let mut m = mouse::Mouse(&mut h);
                match m.info() {
                    Ok(info) => {
                        let s = m.settings();
                        let mode = s.slot.and_then(|_| m.sensor_mode().ok());
                        let json = serde_json::to_string_pretty(&s).unwrap();
                        return Ok(format!("{info:?}\n传感器寄存器 {mode:02x?}\n{json}"));
                    }
                    Err(e) => last = e.to_string(),
                }
            }
            Err(last)
        }
        ["build", updater, dir] => {
            let updater = read(updater)?;
            let fw = patch::identify(&updater)?;
            let mut out = vec![];
            for pkg in [patch::Package::Custom, patch::Package::Rollback] {
                let path = Path::new(dir).join(fw.file_name(pkg));
                write(&path, &fw.build(pkg, &updater)?)?;
                out.push(path.display().to_string());
            }
            Ok(out.join("\n"))
        }
        ["image", updater, out] => {
            let updater = read(updater)?;
            let fw = patch::identify(&updater)?;
            let image = fw.patch_image(&fw.extract_image(&updater)?)?;
            write(Path::new(out), &image)?;
            Ok(format!("{out}：{} 字节", image.len()))
        }
        _ => Err(HELP.into()),
    }
}
