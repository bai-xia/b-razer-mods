//! 给原厂镜像打补丁，并重新打包官方更新器。
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use vv4_firmware::{PACKAGE_VERSION, PAYLOAD_MAGIC, VERSION, stock::*};

pub const UPDATER_URL: &str = "https://dl.razerzone.com/drivers/ViperV4Pro/win/D00937B5E998B0489F3D98DAD62F9B2F/ViperV4Pro_00E600E5_FirmwareUpdater_v1.04.01_r1.exe";
const UPDATER_SHA: &str = "adee072a5ce007923e545b8b9885c1e5aa8593651b94ae449ee8a43a218e9df9";
const IMAGE_SHA: &str = "069b584a7e4d49fbc27cc44cf2704b933694f71c1b8f01006e53baa1ba7a3472";

static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

// 官方更新器（自解压外壳）的固定布局；整个文件先过 SHA-256，所以可以直接用常量。
const PE_CHECKSUM: usize = 0xD8;
const PE_SECURITY_DIR: usize = 0x118;
const ZIP_LEN: usize = 0x1_FA3D;
const ZIP: usize = 0x1_FA45;
const RESOURCES: &str = "DeviceUpdater.resources";
const CHUNKS: usize = 920;
const TRAILER: usize = 0xE_5FE8;

type Res<T> = Result<T, String>;

pub fn version_string([a, b, c]: [u8; 3]) -> String {
    format!("{a}.{b:02}.{c:02}")
}

pub fn sha(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn check_updater(updater: &[u8]) -> Res<()> {
    let got = sha(updater);
    if got != UPDATER_SHA {
        return Err(format!("不是受支持的官方更新器 v1.04.01_r1（SHA-256 开头是 {}）", &got[..12]));
    }
    Ok(())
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

struct Image {
    bytes: Vec<u8>,
    touched: Vec<std::ops::Range<usize>>,
}

impl Image {
    /// 先核对原字节再改写。镜像已过 SHA-256，这里防的是 stock.rs 里地址写错。
    fn replace(&mut self, addr: u32, old: &[u8], new: &[u8]) -> Res<()> {
        let at = (addr - FLASH_BASE) as usize;
        let range = at..at + new.len();
        if !self.bytes[at..].starts_with(old) {
            return Err(format!("{addr:#010x} 处的原厂字节与预期不符"));
        }
        self.bytes[range.clone()].copy_from_slice(new);
        self.touched.push(range);
        Ok(())
    }
}

/// 原厂镜像 -> 打过补丁的镜像
pub fn patch_image(stock: &[u8]) -> Res<Vec<u8>> {
    if sha(stock) != IMAGE_SHA {
        return Err("原厂固件镜像的 SHA-256 不符".into());
    }
    let word = |i: usize| u32::from_le_bytes(PAYLOAD[i * 4..][..4].try_into().unwrap());
    let entry = |i: usize| {
        let a = word(i);
        let inside = (PAYLOAD_ADDR + 28..PAYLOAD_ADDR + PAYLOAD.len() as u32).contains(&a);
        if inside && a & 1 == 1 { Ok(a) } else { Err(format!("载荷入口 {i} 无效：{a:#x}")) }
    };
    if !PAYLOAD.starts_with(&PAYLOAD_MAGIC) || !PAYLOAD.len().is_multiple_of(4) || PAYLOAD.len() > PAYLOAD_MAX as usize {
        return Err("内嵌载荷损坏".into());
    }
    let (command, mode_exit, sync_write) = (entry(1)?, entry(2)?, entry(6)?);

    let mut img = Image { bytes: stock.to_vec(), touched: vec![] };
    let new_len = IMAGE_LEN + PAYLOAD.len() as u32;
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
    for (site, mode) in MODE_CALL {
        img.replace(site, &bl(site, MODE_ENTRY[mode]), &bl(site, entry(2 + mode)?))?;
    }

    for site in SYNC_WRITE_CALL {
        img.replace(site, &bl(site, SENSOR_WRITE), &bl(site, sync_write))?;
    }

    // 载荷盖掉旧 TLV，新 TLV 紧随其后；再往后必须还是擦除态
    const TLV: [u8; 8] = [0x07, 0x69, 0x28, 0x00, 0x10, 0x00, 0x20, 0x00];
    img.replace(PAYLOAD_ADDR, &TLV, PAYLOAD)?;
    let end = (PAYLOAD_ADDR - FLASH_BASE) as usize + PAYLOAD.len();
    let digest = Sha256::digest(&img.bytes[..end]);
    img.replace(FLASH_BASE + end as u32, &[0xFF; 40], &[&TLV[..], &digest[..]].concat())?;

    // 审计：改动只能落在上面登记过的区间里，且不碰 trailer
    let stray = (0..stock.len()).find(|&i| {
        img.bytes[i] != stock[i] && (i >= TRAILER || !img.touched.iter().any(|r| r.contains(&i)))
    });
    match stray {
        Some(i) => Err(format!("补丁越界：{i:#x}")),
        None => Ok(img.bytes),
    }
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

/// 鼠标固件（Suit2）920 个 1024 字节分片在资源文件里的位置，按序号排列
fn chunk_offsets(names: &HashMap<String, usize>) -> Vec<usize> {
    (0..CHUNKS).map(|i| names[&format!("Suit2FWData{i}")] + 4).collect()
}

fn zip_part(exe: &[u8]) -> &[u8] {
    let len = u64::from_le_bytes(exe[ZIP_LEN..ZIP].try_into().unwrap());
    &exe[ZIP..ZIP + len as usize]
}

fn read_resources(updater: &[u8]) -> Res<Vec<u8>> {
    let mut out = vec![];
    zip::ZipArchive::new(Cursor::new(zip_part(updater)))
        .and_then(|mut z| Ok(z.by_name(RESOURCES)?.read_to_end(&mut out)?))
        .map_err(|e| format!("读取更新器资源失败：{e}"))?;
    Ok(out)
}

pub fn extract_image(updater: &[u8]) -> Res<Vec<u8>> {
    let r = read_resources(updater)?;
    Ok(chunk_offsets(&resource_offsets(&r)).iter().flat_map(|&o| &r[o..o + 1024]).copied().collect())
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

fn repack(updater: &[u8], image: &[u8]) -> Res<Vec<u8>> {
    let mut r = read_resources(updater)?;
    let names = resource_offsets(&r);
    for (o, chunk) in chunk_offsets(&names).into_iter().zip(image.chunks(1024)) {
        r[o..o + 1024].copy_from_slice(chunk);
    }
    // 等长改写，前面还有 1 字节长度（7）
    let at = names["DevFWVer2"] + 1;
    r[at..at + 7].copy_from_slice(version_string(PACKAGE_VERSION).as_bytes());

    let zip = || -> zip::result::ZipResult<Vec<u8>> {
        let mut src = zip::ZipArchive::new(Cursor::new(zip_part(updater)))?;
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
    let mut out = [&updater[..ZIP], &zip].concat();
    out[ZIP_LEN..ZIP].copy_from_slice(&(zip.len() as u64).to_le_bytes());
    out[PE_SECURITY_DIR..PE_SECURITY_DIR + 8].fill(0);
    let sum = pe_checksum(&out);
    out[PE_CHECKSUM..PE_CHECKSUM + 4].copy_from_slice(&sum.to_le_bytes());

    if extract_image(&out)? != image {
        return Err("回读校验失败：包内固件与目标镜像不一致".into());
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Package {
    /// 打过补丁的固件
    Custom,
    /// 原封不动的原厂固件
    Rollback,
}

impl Package {
    pub fn file_name(self) -> &'static str {
        match self {
            Package::Custom => "vv4_custom_v6.94.20.exe",
            Package::Rollback => "vv4_rollback_to_stock_v1.04.01.exe",
        }
    }
    /// 刷完后设备应当上报的版本
    pub fn device_version(self) -> [u8; 3] {
        match self {
            Package::Custom => VERSION,
            Package::Rollback => [1, 4, 1],
        }
    }
    pub fn build(self, updater: &[u8]) -> Res<Vec<u8>> {
        check_updater(updater)?;
        let stock = extract_image(updater)?;
        match self {
            Package::Custom => repack(updater, &patch_image(&stock)?),
            Package::Rollback if sha(&stock) == IMAGE_SHA => repack(updater, &stock),
            Package::Rollback => Err("原厂固件镜像的 SHA-256 不符".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bl_encoding() {
        // 取自原厂镜像的真实指令
        assert_eq!(bl(0x0805_1478, 0x080C_EA40), [0x7D, 0xF0, 0xE2, 0xFA]);
        assert_eq!(bl(0x0805_6332, 0x0805_6184), [0xFF, 0xF7, 0x27, 0xFF]);
    }

    #[test]
    fn file_name_carries_version() {
        assert!(Package::Custom.file_name().contains(&version_string(VERSION)));
        assert!(version_string(PACKAGE_VERSION) > version_string(VERSION));
        assert!([VERSION, PACKAGE_VERSION].iter().all(|&v| version_string(v).len() == 7));
    }

    /// 需要官方更新器（版权原因不入库）：VV4_UPDATER=路径 cargo test -- --ignored
    #[test]
    #[ignore = "需要环境变量 VV4_UPDATER 指向官方更新器"]
    fn packages_from_official_updater() {
        let updater = std::fs::read(std::env::var("VV4_UPDATER").unwrap()).unwrap();
        check_updater(&updater).unwrap();
        assert_eq!(pe_checksum(&updater).to_le_bytes(), updater[PE_CHECKSUM..][..4]);
        let stock = extract_image(&updater).unwrap();

        for p in [Package::Custom, Package::Rollback] {
            let exe = p.build(&updater).unwrap();
            assert_eq!(ZIP as u64 + u64::from_le_bytes(exe[ZIP_LEN..ZIP].try_into().unwrap()), exe.len() as u64);
            // 除 RESOURCES 外 16 个条目逐字节不变，RESOURCES 只有固件分片和 DevFWVer2 变化
            let mut a = zip::ZipArchive::new(Cursor::new(zip_part(&updater))).unwrap();
            let mut b = zip::ZipArchive::new(Cursor::new(zip_part(&exe))).unwrap();
            assert_eq!((a.len(), b.len()), (17, 17));
            for i in 0..17 {
                let (mut x, mut y) = (vec![], vec![]);
                let (mut fa, mut fb) = (a.by_index(i).unwrap(), b.by_index(i).unwrap());
                assert_eq!(fa.name().unwrap(), fb.name().unwrap());
                assert_eq!(fb.compression(), zip::CompressionMethod::Deflated);
                fa.read_to_end(&mut x).unwrap();
                fb.read_to_end(&mut y).unwrap();
                assert_eq!(x.len(), y.len());
                if fa.name().unwrap() == RESOURCES {
                    let diff = (0..x.len()).filter(|&i| x[i] != y[i]).count();
                    let names = resource_offsets(&y);
                    assert_eq!(&y[names["DevFWVer1"] + 1..][..7], b"1.04.01");
                    assert_eq!(&y[names["DevFWVer2"] + 1..][..7], version_string(PACKAGE_VERSION).as_bytes());
                    let image = extract_image(&exe).unwrap();
                    let fw = (0..stock.len()).filter(|&i| image[i] != stock[i]).count();
                    assert!((1..=7).contains(&(diff - fw)));
                } else {
                    assert_eq!(x, y);
                }
            }
            let image = extract_image(&exe).unwrap();
            let end = 0x200 + u32::from_le_bytes(image[12..16].try_into().unwrap()) as usize;
            assert_eq!(image[end + 8..end + 40], Sha256::digest(&image[..end])[..]);
            assert_eq!(image[TRAILER..], stock[TRAILER..]);
            let v = (VERSION_ADDR - FLASH_BASE) as usize;
            assert_eq!(image[v..v + 3], p.device_version());
        }
        let mut bad = updater.clone();
        bad[0x40_0000] ^= 1;
        assert!(Package::Custom.build(&bad).is_err());
    }
}
