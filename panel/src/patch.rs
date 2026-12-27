//! 给原厂镜像打补丁，并重新打包官方更新器。
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::ops::Range;
use vv4_firmware::stock::{self, Edits, Jump, viper_v4_pro::*};
use vv4_firmware::{PACKAGE_VERSION, PAYLOAD_MAGIC, VERSION};

/// 一款鼠标的官方更新器，和给它里面的鼠标固件打补丁要用的资料。
pub struct Firmware {
    /// 文件名里用的简称
    pub stem: &'static str,
    pub url: &'static str,
    /// 更新器文件大小，给人看的
    pub size: &'static str,
    /// 里面的鼠标固件版本
    pub stock: [u8; 3],
    sha: &'static str,
    image_sha: &'static str,
    /// ZIP 在更新器里的位置，前 8 字节是它的长度
    zip: usize,
    pieces: Pieces,
    payload: &'static [u8],
    /// 毒蝰 V4 Pro 的改法和另外几款不同，见 `patch_v4`
    edits: Option<&'static Edits>,
}

/// 鼠标固件拆成多少个资源、怎么存的
enum Pieces {
    /// `Suit2FWData{i}`，拼起来就是镜像
    Raw(usize),
    /// `Suit2FWData{i}`，拼起来是 SUIT 包，镜像在里面
    Suit(usize),
    /// `Dev2FWLine{i}`，每个是一行 Intel HEX
    Hex(usize),
}

macro_rules! payload {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".bin"))
    };
}

pub static VIPER_V4_PRO: Firmware = Firmware {
    stem: "vv4",
    url: "https://dl.razerzone.com/drivers/ViperV4Pro/win/D00937B5E998B0489F3D98DAD62F9B2F/ViperV4Pro_00E600E5_FirmwareUpdater_v1.04.01_r1.exe",
    size: "7.5 MB",
    stock: [1, 4, 1],
    sha: "adee072a5ce007923e545b8b9885c1e5aa8593651b94ae449ee8a43a218e9df9",
    image_sha: "069b584a7e4d49fbc27cc44cf2704b933694f71c1b8f01006e53baa1ba7a3472",
    zip: 0x1_FA45,
    pieces: Pieces::Raw(920),
    payload: payload!("viper-v4-pro"),
    edits: None,
};
pub static VIPER_V3_PRO: Firmware = Firmware {
    stem: "vv3",
    url: "https://dl.razerzone.com/drivers/ViperV3Pro/win/9259258537D621881122A934CC728055/ViperV3Pro_00C100C0_FirmwareUpdater_v1.14.00_r2.exe",
    size: "5.5 MB",
    stock: [1, 14, 0],
    sha: "80dc13b70ac93d96cbe3a9af240d211acd2e12d2f798615fe157060c4d59a332",
    image_sha: "38381dbcd4a53f2a74430cacd720ba7f21f9e34b1d9cded2be15a5fc3f954b6a",
    zip: 0x1_FA45,
    pieces: Pieces::Hex(6611),
    payload: payload!("viper-v3-pro"),
    edits: Some(&stock::viper_v3_pro::EDITS),
};
pub static DEATHADDER_V4_PRO: Firmware = Firmware {
    stem: "dav4",
    url: "https://dl.razerzone.com/drivers/DeathAdderV4Pro/win/78E688C3C8B6E0247BC725357021C444/DeathAdderV4Pro_00BF00BE_FirmwareUpdater_v1.21.00_r1.exe",
    size: "6.0 MB",
    stock: [1, 21, 0],
    sha: "9a29659c35510d86186570f3ccfff8e6320a71414cec37c99dcd6dbeba1a8717",
    image_sha: "bbd18ebd210dd7aeef8839c77d169c399e106441988d41aadb9f403a08b246bf",
    zip: 0x1_FA45,
    pieces: Pieces::Suit(525),
    payload: payload!("deathadder-v4-pro"),
    edits: Some(&stock::deathadder_v4_pro::EDITS),
};
pub static DEATHADDER_V3_PRO: Firmware = Firmware {
    stem: "dav3",
    url: "https://dl.razerzone.com/drivers/DeathAdderV3Pro/win/300B12B1418CB3E04202C2F8227AA71E/DeathAdderV3Pro_00B700B6_FirmwareUpdater_v2.02.00_r2.exe",
    size: "4.8 MB",
    stock: [2, 2, 0],
    sha: "5ed5a01874006c814e74aa4713f3f4b7c71a60a31e0eb856eca89fbc51c0ea14",
    image_sha: "89f416a75fefe32e3153dc6b346ecd3099d5d906ec9070c0e72ab2e3adc3691b",
    zip: 0x1_FA3D,
    pieces: Pieces::Hex(5361),
    payload: payload!("deathadder-v3-pro"),
    edits: Some(&stock::deathadder_v3_pro::EDITS),
};
pub static VIPER_V2_PRO: Firmware = Firmware {
    stem: "vv2",
    url: "https://dl.razerzone.com/drivers/Viper%20V2%20Pro/win/ViperV2Pro_00A600A5_FirmwareUpdater_v2.01.01_r1.exe",
    size: "4.4 MB",
    stock: [2, 1, 1],
    sha: "7960d9ea4ff60f59de92c632bd86a92aee5714c908bf75361323eb07f2467626",
    image_sha: "640ac07964f9698f64c81281608d8c90eddff3b38c48238bf7ece73ed67c8acf",
    zip: 0x1_FA3D,
    pieces: Pieces::Hex(5378),
    payload: payload!("viper-v2-pro"),
    edits: Some(&stock::viper_v2_pro::EDITS),
};
pub static DEATHADDER_V2_PRO: Firmware = Firmware {
    stem: "dav2",
    url: "https://dl.razerzone.com/drivers/DeathAdderV2Pro/win/DeathAdderV2Pro_007D007C_FirmwareUpdater_v2.05.01_r1.exe",
    size: "4.2 MB",
    stock: [2, 5, 1],
    sha: "945ea29e37e2b5a14550d12766b84dce73490427bb48800d1ba696d9d8182ab5",
    image_sha: "f761e1c7a804d594cec628fc5d1fc7106d440dcef01ef20ec165a35bbedb6b0a",
    zip: 0x1_FA3D,
    pieces: Pieces::Hex(12520),
    payload: payload!("deathadder-v2-pro"),
    edits: Some(&stock::deathadder_v2_pro::EDITS),
};

// 官方更新器（自解压外壳）的固定布局；整个文件先过 SHA-256，所以可以直接用常量。
const PE_CHECKSUM: usize = 0xD8;
const PE_SECURITY_DIR: usize = 0x118;
const RESOURCES: &str = "DeviceUpdater.resources";
/// 毒蝰 V4 Pro 镜像末尾的 MCUboot 标记
const TRAILER: usize = 0xE_5FE8;

/// 炼狱蝰蛇 V4 Pro 的 SUIT 包里，射频核镜像的位置
const RADIO: Range<usize> = 0x622..0x3_18E6;
/// 包里只有摘要，没有雷蛇的签名。(被摘要的内容, 它的 SHA-256 写在哪些地方)，从里到外。
const SUIT_DIGESTS: [(Range<usize>, &[usize]); 3] = [
    (RADIO, &[0x45C, 0x4BE, 0x53A]),
    (0x3FA..0x586, &[0x3D9, 0x144, 0x1FA, 0x271, 0x2ED]),
    (0x2E..0x3C0, &[0x0D]),
];

type Res<T> = Result<T, String>;

pub fn version_string([a, b, c]: [u8; 3]) -> String {
    format!("{a}.{b:02}.{c:02}")
}

pub fn sha(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// 这是哪款鼠标的官方更新器
pub fn identify(updater: &[u8]) -> Res<&'static Firmware> {
    let mut all = crate::mouse::PRODUCTS.iter().filter_map(|p| p.firmware);
    all.find(|f| f.check_updater(updater).is_ok()).ok_or_else(|| "不是受支持的官方更新器".into())
}

/// Thumb-2 `bl`
fn bl(from: u32, to: u32) -> [u8; 4] {
    let off = (to & !1).wrapping_sub(from + 4) as i32;
    assert!((-(1 << 24)..1 << 24).contains(&off), "bl 跳转超出范围");
    let o = off as u32;
    let (s, i1, i2) = (o >> 24 & 1, o >> 23 & 1, o >> 22 & 1);
    let hi = 0xF000 | s << 10 | o >> 12 & 0x3FF;
    let lo = 0xD000 | (i1 ^ s ^ 1) << 13 | (i2 ^ s ^ 1) << 11 | o >> 1 & 0x7FF;
    (hi | lo << 16).to_le_bytes()
}
/// Thumb-2 `b.w`，编码和 `bl` 只差一位
fn b_w(from: u32, to: u32) -> [u8; 4] {
    let mut code = bl(from, to);
    code[3] &= !0x40;
    code
}

struct Image {
    /// 第一个字节的运行时地址
    base: u32,
    bytes: Vec<u8>,
    touched: Vec<Range<usize>>,
}

impl Image {
    /// 先核对原字节再改写。镜像已过 SHA-256，这里防的是 stock 里地址写错。
    fn replace(&mut self, addr: u32, old: &[u8], new: &[u8]) -> Res<()> {
        let at = (addr - self.base) as usize;
        let range = at..at + new.len();
        if !self.bytes[at..].starts_with(old) {
            return Err(format!("{addr:#010x} 处的原厂字节与预期不符"));
        }
        self.bytes[range.clone()].copy_from_slice(new);
        self.touched.push(range);
        Ok(())
    }
}

/// 载荷开头是标记和 `count` 个入口，逐个核对后返回。
fn entries(payload: &[u8], at: u32, room: u32, count: usize) -> Res<Vec<u32>> {
    if !payload.starts_with(&PAYLOAD_MAGIC) || !payload.len().is_multiple_of(4) || payload.len() > room as usize {
        return Err("内嵌载荷损坏".into());
    }
    let code = at + 4 * (1 + count as u32)..at + payload.len() as u32;
    let entries = payload[4..].chunks(4).take(count).map(|w| u32::from_le_bytes(w.try_into().unwrap()));
    entries.map(|a| if code.contains(&a) && a & 1 == 1 { Ok(a) } else { Err(format!("载荷入口无效：{a:#x}")) }).collect()
}

/// 毒蝰 V4 Pro：载荷接在镜像末尾
fn patch_v4(stock: &[u8], payload: &[u8]) -> Res<Image> {
    let entry = entries(payload, PAYLOAD_ADDR, PAYLOAD_MAX, 6)?;
    let (command, mode_exit, mode, sync_write) = (entry[0], entry[1], &entry[2..5], entry[5]);

    let mut img = Image { base: FLASH_BASE, bytes: stock.to_vec(), touched: vec![] };
    let new_len = IMAGE_LEN + payload.len() as u32;
    img.replace(FLASH_BASE + 12, &IMAGE_LEN.to_le_bytes(), &new_len.to_le_bytes())?;
    img.replace(VERSION_ADDR, &[1, 4, 1, 0], &VERSION)?;

    // HID 命令 0B:86 -> 0x8E 的处理体 -> 载荷：mov r0,r4; bl command; pop {r4,r5,r6,pc}; nop; nop
    let index = (CMD8E_BODY - (CMD86_TBH - 6 * 2)) / 2;
    img.replace(CMD86_TBH, &[0x1C, 0], &(index as u16).to_le_bytes())?;
    let mut body = vec![0x20, 0x46];
    body.extend(bl(CMD8E_BODY + 2, command));
    body.extend([0x70, 0xBD, 0x00, 0xBF, 0x00, 0xBF]);
    img.replace(CMD8E_BODY, &[], &body)?;

    for site in MODE_EXIT_CALL {
        img.replace(site, &bl(site, SENSOR_SLEEP), &bl(site, mode_exit))?;
    }
    for (site, n) in MODE_CALL {
        img.replace(site, &bl(site, MODE_ENTRY[n]), &bl(site, mode[n - 1]))?; // 模式 A 不挂钩
    }

    for site in SYNC_WRITE_CALL {
        img.replace(site, &bl(site, SENSOR_WRITE), &bl(site, sync_write))?;
    }

    // 载荷盖掉旧 TLV，新 TLV 紧随其后；再往后必须还是擦除态
    const TLV: [u8; 8] = [0x07, 0x69, 0x28, 0x00, 0x10, 0x00, 0x20, 0x00];
    img.replace(PAYLOAD_ADDR, &TLV, payload)?;
    let end = (PAYLOAD_ADDR - FLASH_BASE) as usize + payload.len();
    let digest = Sha256::digest(&img.bytes[..end]);
    img.replace(FLASH_BASE + end as u32, &[0xFF; 40], &[&TLV[..], &digest[..]].concat())?;

    Ok(img)
}

/// 另外几款：载荷盖掉原厂用不到的一段，长度不变
fn patch_in_place(stock: &[u8], payload: &[u8], e: &Edits) -> Res<Image> {
    let count = e.hooks.iter().map(|h| h.entry + 1).max().unwrap();
    let entry = entries(payload, e.payload, e.room, count)?;
    let mut img = Image { base: e.base, bytes: stock.to_vec(), touched: vec![] };
    let [major, minor, patch] = VERSION;
    img.replace(e.version.0, &e.version.1, &[major, minor, patch, 0])?;
    if let Some((at, old, new)) = &e.factory {
        img.replace(*at, old, new)?;
    }
    img.replace(e.payload, &e.head, payload)?;
    for h in e.hooks {
        let jump = |to: u32| match h.kind {
            Jump::Call => bl(h.at, to),
            Jump::Tail => b_w(h.at, to),
            Jump::Pointer => (to | 1).to_le_bytes(),
        };
        img.replace(h.at, &jump(h.to), &jump(entry[h.entry]))?;
    }
    Ok(img)
}

/// .NET ResourceSet v2：名字 -> 该资源“类型码之后”的文件偏移
fn resource_offsets(r: &[u8]) -> HashMap<String, usize> {
    let u32_at = |p: usize| u32::from_le_bytes(r[p..p + 4].try_into().unwrap()) as usize;
    let varint = |mut p: usize| {
        let (mut v, mut shift) = (0, 0);
        loop {
            v |= ((r[p] & 0x7F) as usize) << shift;
            shift += 7;
            p += 1;
            if r[p - 1] < 0x80 {
                return (v, p);
            }
        }
    };
    let runtime = 12 + u32_at(8);
    let count = u32_at(runtime + 4);
    let hashes = (runtime + 12).next_multiple_of(8); // 自定义类型表为空
    let positions = hashes + 4 * count;
    let data = u32_at(positions + 4 * count);
    let names = positions + 4 * count + 4;
    (0..count)
        .map(|i| {
            let (len, p) = varint(names + u32_at(positions + 4 * i));
            let units: Vec<u16> = r[p..p + len].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let (_type, content) = varint(data + u32_at(p + len));
            (String::from_utf16_lossy(&units), content)
        })
        .collect()
}

/// 每片固件在资源文件里的位置，按序号排列
fn chunks(r: &[u8], count: usize) -> Vec<Range<usize>> {
    let names = resource_offsets(r);
    (0..count)
        .map(|i| {
            let at = names[&format!("Suit2FWData{i}")] + 4; // 前面 4 字节是长度
            at..at + u32::from_le_bytes(r[at - 4..at].try_into().unwrap()) as usize
        })
        .collect()
}

/// Intel HEX 里的数据行：(内容在资源文件里的位置, 内容)。位置指向表示内容的十六进制字符，后面紧跟 2 个字符的校验和。
fn hex_lines(r: &[u8], count: usize) -> Vec<(usize, Vec<u8>)> {
    let names = resource_offsets(r);
    let byte = |at: usize| u8::from_str_radix(std::str::from_utf8(&r[at..at + 2]).unwrap(), 16).unwrap();
    (0..count)
        .map(|i| names[&format!("Dev2FWLine{i}")] + 2) // 跳过 1 字节长度和冒号
        .filter(|at| byte(at + 6) == 0) // 0 是数据，其余是换段地址、入口和结尾
        .map(|at| (at + 8, (0..byte(at) as usize).map(|i| byte(at + 8 + 2 * i)).collect()))
        .collect()
}

/// 按里到外的顺序重算 SUIT 包里的摘要
fn seal(suit: &mut [u8]) {
    for (content, places) in SUIT_DIGESTS {
        let digest = Sha256::digest(&suit[content]);
        for &at in places {
            suit[at..at + 32].copy_from_slice(&digest);
        }
    }
}

fn pe_checksum(pe: &[u8]) -> u32 {
    let mut sum = 0u32;
    for (i, c) in pe.chunks(2).enumerate() {
        if i * 2 != PE_CHECKSUM && i * 2 != PE_CHECKSUM + 2 {
            sum += u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]) as u32;
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
    }
    sum + pe.len() as u32
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Package {
    /// 打过补丁的固件
    Custom,
    /// 原封不动的原厂固件
    Rollback,
}

impl Firmware {
    /// 官方更新器的版本，比如 v1.04.01_r1
    pub fn release(&self) -> &'static str {
        self.url.rsplit_once("Updater_").unwrap().1.trim_end_matches(".exe")
    }
    pub fn file_name(&self, package: Package) -> String {
        let v = version_string(self.device_version(package));
        match package {
            Package::Custom => format!("{}_custom_v{v}.exe", self.stem),
            Package::Rollback => format!("{}_rollback_to_stock_v{v}.exe", self.stem),
        }
    }
    /// 刷完后设备应当上报的版本
    pub fn device_version(&self, package: Package) -> [u8; 3] {
        match package {
            Package::Custom => VERSION,
            Package::Rollback => self.stock,
        }
    }

    pub fn check_updater(&self, updater: &[u8]) -> Res<()> {
        let got = sha(updater);
        if got != self.sha {
            return Err(format!("不是这款鼠标的官方更新器 v{}（SHA-256 开头是 {}）", version_string(self.stock), &got[..12]));
        }
        Ok(())
    }

    pub fn build(&self, package: Package, updater: &[u8]) -> Res<Vec<u8>> {
        self.check_updater(updater)?;
        let stock = self.extract_image(updater)?;
        match package {
            Package::Custom => self.repack(updater, &self.patch_image(&stock)?),
            Package::Rollback if sha(&stock) == self.image_sha => self.repack(updater, &stock),
            Package::Rollback => Err("原厂固件镜像的 SHA-256 不符".into()),
        }
    }

    /// 原厂镜像 -> 打过补丁的镜像
    pub fn patch_image(&self, stock: &[u8]) -> Res<Vec<u8>> {
        if sha(stock) != self.image_sha {
            return Err("原厂固件镜像的 SHA-256 不符".into());
        }
        let img = match self.edits {
            Some(edits) => patch_in_place(stock, self.payload, edits)?,
            None => patch_v4(stock, self.payload)?,
        };
        // 审计：改动只能落在登记过的区间里，且不碰毒蝰 V4 Pro 的 trailer
        let end = if self.edits.is_some() { stock.len() } else { TRAILER };
        let stray = (0..stock.len()).find(|&i| {
            img.bytes[i] != stock[i] && (i >= end || !img.touched.iter().any(|r| r.contains(&i)))
        });
        match stray {
            Some(i) => Err(format!("补丁越界：{i:#x}")),
            None => Ok(img.bytes),
        }
    }

    fn zip_part<'a>(&self, exe: &'a [u8]) -> &'a [u8] {
        let len = u64::from_le_bytes(exe[self.zip - 8..self.zip].try_into().unwrap());
        &exe[self.zip..self.zip + len as usize]
    }

    fn read_resources(&self, updater: &[u8]) -> Res<Vec<u8>> {
        let mut out = vec![];
        zip::ZipArchive::new(Cursor::new(self.zip_part(updater)))
            .and_then(|mut z| Ok(z.by_name(RESOURCES)?.read_to_end(&mut out)?))
            .map_err(|e| format!("读取更新器资源失败：{e}"))?;
        Ok(out)
    }

    pub fn extract_image(&self, updater: &[u8]) -> Res<Vec<u8>> {
        let r = self.read_resources(updater)?;
        let join = |n| chunks(&r, n).into_iter().flat_map(|c| &r[c]).copied().collect::<Vec<u8>>();
        Ok(match self.pieces {
            Pieces::Raw(n) => join(n),
            Pieces::Suit(n) => join(n)[RADIO].to_vec(),
            Pieces::Hex(n) => hex_lines(&r, n).into_iter().flat_map(|(_, data)| data).collect(),
        })
    }

    /// 等长改写资源文件里的镜像
    fn write_image(&self, r: &mut [u8], image: &[u8]) {
        let (Pieces::Raw(n) | Pieces::Suit(n) | Pieces::Hex(n)) = self.pieces;
        if let Pieces::Hex(_) = self.pieces {
            let mut rest = image;
            for (at, old) in hex_lines(r, n) {
                let (data, tail) = rest.split_at(old.len());
                rest = tail;
                // 校验和是整行各字节之和取负，行头没变，按内容的差值改就行
                let sum = |d: &[u8]| d.iter().fold(0u8, |a, b| a.wrapping_add(*b));
                let end = at + 2 * data.len();
                let check = u8::from_str_radix(std::str::from_utf8(&r[end..end + 2]).unwrap(), 16).unwrap();
                let check = check.wrapping_add(sum(&old)).wrapping_sub(sum(data));
                let text: String = data.iter().chain([&check]).map(|b| format!("{b:02X}")).collect();
                r[at..end + 2].copy_from_slice(text.as_bytes());
            }
            return;
        }
        let places = chunks(r, n);
        let mut whole: Vec<u8> = places.iter().flat_map(|c| &r[c.clone()]).copied().collect();
        if let Pieces::Suit(_) = self.pieces {
            whole[RADIO].copy_from_slice(image);
            seal(&mut whole);
        } else {
            whole.copy_from_slice(image);
        }
        let mut rest = &whole[..];
        for c in places {
            let (data, tail) = rest.split_at(c.len());
            r[c].copy_from_slice(data);
            rest = tail;
        }
    }

    fn repack(&self, updater: &[u8], image: &[u8]) -> Res<Vec<u8>> {
        let mut r = self.read_resources(updater)?;
        self.write_image(&mut r, image);
        // 等长改写，前面还有 1 字节长度（7）
        let at = resource_offsets(&r)["DevFWVer2"] + 1;
        r[at..at + 7].copy_from_slice(version_string(PACKAGE_VERSION).as_bytes());

        let zip = || -> zip::result::ZipResult<Vec<u8>> {
            let mut src = zip::ZipArchive::new(Cursor::new(self.zip_part(updater)))?;
            let mut dst = zip::ZipWriter::new(Cursor::new(vec![]));
            for i in 0..src.len() {
                let file = src.by_index_raw(i)?;
                if file.name()? == RESOURCES {
                    let options = zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated)
                        .last_modified_time(file.last_modified().unwrap_or_default());
                    dst.start_file(RESOURCES, options)?;
                    dst.write_all(&r)?;
                } else {
                    dst.raw_copy_file(file)?;
                }
            }
            Ok(dst.finish()?.into_inner())
        }()
        .map_err(|e| format!("重新打包失败：{e}"))?;

        // 内容变了，原签名必然失效：去掉证书，文件止于 ZIP 末尾
        let mut out = [&updater[..self.zip], &zip].concat();
        out[self.zip - 8..self.zip].copy_from_slice(&(zip.len() as u64).to_le_bytes());
        out[PE_SECURITY_DIR..PE_SECURITY_DIR + 8].fill(0);
        let sum = pe_checksum(&out);
        out[PE_CHECKSUM..PE_CHECKSUM + 4].copy_from_slice(&sum.to_le_bytes());

        if self.extract_image(&out)? != image {
            return Err("回读校验失败：包内固件与目标镜像不一致".into());
        }
        Ok(out)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mouse::PRODUCTS;

    #[test]
    fn branch_encoding() {
        // 取自原厂镜像的真实指令
        assert_eq!(bl(0x0805_1478, 0x080C_EA40), [0x7D, 0xF0, 0xE2, 0xFA]);
        assert_eq!(bl(0x0805_6332, 0x0805_6184), [0xFF, 0xF7, 0x27, 0xFF]);
        assert_eq!(b_w(0x2002_0E6A, 0x2002_5C68), [0x04, 0xF0, 0xFD, 0xBE]);
    }

    #[test]
    fn versions() {
        assert!(version_string(PACKAGE_VERSION) > version_string(VERSION));
        for f in PRODUCTS.iter().filter_map(|p| p.firmware) {
            assert!(f.file_name(Package::Custom).contains("6.94.20"));
            assert!(f.file_name(Package::Rollback).contains(&version_string(f.stock)));
            assert!(f.release().starts_with("v") && f.release().len() == 11, "{}", f.release());
            // 官方更新器按字符串比大小，包里的版本要比原厂大才会刷；写进去时长度也不能变
            assert!(version_string(PACKAGE_VERSION) > version_string(f.stock));
            assert!([VERSION, PACKAGE_VERSION, f.stock].iter().all(|&v| version_string(v).len() == 7));
        }
    }

    /// 官方更新器有版权，不入库。UPDATERS 是放着它们的文件夹，文件名就是官网上的名字。
    pub fn updater(f: &Firmware) -> Vec<u8> {
        let dir = std::env::var("UPDATERS").expect("设置 UPDATERS 为放着各款官方更新器的文件夹");
        std::fs::read(std::path::Path::new(&dir).join(f.url.rsplit('/').next().unwrap())).unwrap()
    }

    #[test]
    #[ignore = "需要 UPDATERS"]
    fn viper_v4_pro_packages() {
        packages(&VIPER_V4_PRO);
    }
    #[test]
    #[ignore = "需要 UPDATERS"]
    fn viper_v3_pro_packages() {
        packages(&VIPER_V3_PRO);
    }
    #[test]
    #[ignore = "需要 UPDATERS"]
    fn deathadder_v4_pro_packages() {
        packages(&DEATHADDER_V4_PRO);
    }
    #[test]
    #[ignore = "需要 UPDATERS"]
    fn deathadder_v3_pro_packages() {
        packages(&DEATHADDER_V3_PRO);
    }
    #[test]
    #[ignore = "需要 UPDATERS"]
    fn viper_v2_pro_packages() {
        packages(&VIPER_V2_PRO);
    }
    #[test]
    #[ignore = "需要 UPDATERS"]
    fn deathadder_v2_pro_packages() {
        packages(&DEATHADDER_V2_PRO);
    }

    fn packages(f: &'static Firmware) {
        let updater = updater(f);
        assert!(std::ptr::eq(identify(&updater).unwrap(), f));
        assert_eq!(pe_checksum(&updater).to_le_bytes(), updater[PE_CHECKSUM..][..4]);
        let stock = f.extract_image(&updater).unwrap();
        // 把原厂镜像写回去，一个字节都不变：说明拆法、行校验和、SUIT 摘要都对
        let official = f.read_resources(&updater).unwrap();
        let mut again = official.clone();
        f.write_image(&mut again, &stock);
        assert!(again == official);

        for p in [Package::Custom, Package::Rollback] {
            let exe = f.build(p, &updater).unwrap();
            let len = u64::from_le_bytes(exe[f.zip - 8..f.zip].try_into().unwrap());
            assert_eq!(f.zip as u64 + len, exe.len() as u64);
            // 除 RESOURCES 外每个条目逐字节不变
            let mut a = zip::ZipArchive::new(Cursor::new(f.zip_part(&updater))).unwrap();
            let mut b = zip::ZipArchive::new(Cursor::new(f.zip_part(&exe))).unwrap();
            assert_eq!(a.len(), b.len());
            for i in 0..a.len() {
                let (mut x, mut y) = (vec![], vec![]);
                let (mut fa, mut fb) = (a.by_index(i).unwrap(), b.by_index(i).unwrap());
                assert_eq!(fa.name().unwrap(), fb.name().unwrap());
                assert_eq!(fb.compression(), fa.compression());
                fa.read_to_end(&mut x).unwrap();
                fb.read_to_end(&mut y).unwrap();
                assert_eq!(x == y, fa.name().unwrap() != RESOURCES);
            }
            // RESOURCES 只有固件和 DevFWVer2 变化：把这两样改回去就和官方的一样
            let mut r = f.read_resources(&exe).unwrap();
            let at = resource_offsets(&r)["DevFWVer2"] + 1;
            assert_eq!(&r[at..at + 7], version_string(PACKAGE_VERSION).as_bytes());
            if let Pieces::Hex(n) = f.pieces {
                for (at, data) in hex_lines(&r, n) {
                    let line = std::str::from_utf8(&r[at - 8..at + 2 * data.len() + 2]).unwrap();
                    let bytes = (0..line.len()).step_by(2).map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap());
                    assert_eq!(bytes.fold(0u8, u8::wrapping_add), 0, "{line}");
                }
            }
            f.write_image(&mut r, &stock);
            r[at..at + 7].copy_from_slice(&official[at..at + 7]);
            assert!(r == official);

            let image = f.extract_image(&exe).unwrap();
            let v = match f.edits {
                Some(e) => (e.version.0 - e.base) as usize,
                None => {
                    let end = 0x200 + u32::from_le_bytes(image[12..16].try_into().unwrap()) as usize;
                    assert_eq!(image[end + 8..end + 40], Sha256::digest(&image[..end])[..]);
                    assert_eq!(image[TRAILER..], stock[TRAILER..]);
                    (VERSION_ADDR - FLASH_BASE) as usize
                }
            };
            assert_eq!(image[v..v + 3], f.device_version(p));
        }
        let mut bad = updater.clone();
        bad[0x40_0000] ^= 1;
        assert!(f.build(Package::Custom, &bad).is_err());
    }
}
