//! 每款鼠标一个文件：原厂固件里要用到的地址。链接脚本、载荷、补丁器共用。
//! 每个地址都用反汇编核对过。
#![allow(dead_code)]

pub mod deathadder_v2_pro;
pub mod deathadder_v3_pro;
pub mod deathadder_v4_pro;
pub mod viper_v2_pro;
pub mod viper_v3_pro;
pub mod viper_v4_pro;

/// 原厂的一处跳转，改成跳进载荷。
pub struct Hook {
    pub at: u32,
    pub kind: Jump,
    /// 原来跳到哪
    pub to: u32,
    /// 换成载荷入口表里的第几个
    pub entry: usize,
}
pub enum Jump {
    /// `bl`
    Call,
    /// `b.w`
    Tail,
    /// 存着地址的 4 个字节
    Pointer,
}

/// 除毒蝰 V4 Pro 外几款的补丁：只改这些地方，镜像长度不变。
pub struct Edits {
    /// 镜像文件偏移 0 对应的运行时地址
    pub base: u32,
    /// 载荷盖掉原厂用不到的一段，多半是处理 FE 类命令的函数。那些命令是工厂测试用的，面板不发。
    pub payload: u32,
    pub room: u32,
    /// 那一段开头的字节
    pub head: [u8; 8],
    /// 分派 FE 类命令的那条跳转：(地址, 原字节, 新字节)。改过之后这类命令一律回“不支持”。没盖掉那个函数就不用改。
    pub factory: Option<(u32, [u8; 2], [u8; 2])>,
    /// 固件版本号 4 字节
    pub version: (u32, [u8; 4]),
    pub hooks: &'static [Hook],
}
