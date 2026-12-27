//! 毒蝰 V2 Pro：注入原厂镜像的载荷入口。
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
use vv4_firmware::stock::viper_v2_pro as stock;
#[cfg(target_os = "none")]
#[path = "common.rs"]
mod common;
#[cfg(target_os = "none")]
#[path = "nrf52.rs"]
mod payload;
