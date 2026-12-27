//! 把固件载荷交叉编译成裸二进制，嵌进面板；再编译界面文件。
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../firmware");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target = out.join("payload");
    let ok = Command::new(env::var("CARGO").unwrap())
        .current_dir("..")
        .args(["build", "-p", "vv4-firmware", "--bins"])
        .args(["--profile", "payload", "--target", "thumbv7m-none-eabi", "--target-dir"])
        .arg(&target)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("无法启动 cargo");
    assert!(ok.success(), "固件载荷编译失败；缺目标时执行 rustup target add thumbv7m-none-eabi");
    for name in ["viper-v4-pro", "viper-v3-pro", "deathadder-v4-pro", "deathadder-v3-pro", "viper-v2-pro", "deathadder-v2-pro"] {
        std::fs::copy(target.join("thumbv7m-none-eabi/payload").join(name), out.join(name).with_extension("bin")).unwrap();
    }
    // 测试按名字找控件要用调试信息，发布版不带
    let ui = slint_build::CompilerConfiguration::new().with_debug_info(env::var("PROFILE").unwrap() == "debug");
    slint_build::compile_with_config("ui/app.slint", ui).unwrap();
    let mut exe = winresource::WindowsResource::new();
    exe.set_icon("ui/img/app.ico").set("FileDescription", "b-razer-mods").set("ProductName", "b-razer-mods");
    exe.compile().unwrap();
}
