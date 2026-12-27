//! 联名款的图案有版权，仓库和程序里都不放。读到这两款时从雷蛇官网下载产品图，
//! 在本机抠出图案、收紧边缘，做成透明图叠在自绘机身上。下载不到就只显示机身。
use crate::{patch, worker::{data_dir, fetch}};
use image::{RgbImage, imageops};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{fs, path::Path};

/// 颜色已经乘过透明度，缩放时线条边上才不会发灰
pub type Layer = SharedPixelBuffer<Rgba8Pixel>;

pub struct Art {
    /// 鼠标的外观编号
    pub edition: u8,
    url: &'static str,
    sha: &'static str,
    /// 产品图里机身的位置：左、上、宽、高
    body: [u32; 4],
    /// 两个主键整块用产品图；否则和尾部一样，只取金色的部分
    keys: bool,
}

static ARTS: [Art; 2] = [
    Art {
        edition: 131, // Faker
        url: "https://www.razer.com/newsroom/wp-content/uploads/2026/12/Faker-Collection-3.jpg",
        sha: "4e5c5509da8ac01c1734b3b0e97c8acc02bb77cfe11fa2dd88b62ab470986c89",
        body: [769, 160, 382, 761],
        keys: false,
    },
    Art {
        edition: 133, // 宝可梦像素
        url: "https://synapse.razer.com/products/229/229_133/PluginImages/229_133_0_dashboard3x.png",
        sha: "fb3b83573e071e8be67e019bf5969c17571168af9842848aed48bce1a1a3d019",
        body: [297, 52, 155, 309],
        keys: true,
    },
];

// 成图的大小，以及机身在里面的位置，和 tools/mouse.py 画的一致
const SIZE: [u32; 2] = [534, 906];
const BODY: [u32; 4] = [76, 73, 382, 761];
/// 从这一行起是主键后面的机身
const TAIL: u32 = 433;
/// 先放大到成图的几倍再处理，缩回来时边缘才平滑
const FINE: u32 = 3;
/// 图案能印到的地方
static PRINT: &[u8] = include_bytes!("../ui/img/print.png");

pub fn find(edition: u8) -> Option<&'static Art> {
    ARTS.iter().find(|a| a.edition == edition)
}

impl Art {
    /// 优先用本机存着的那份，没有才下载。会等网络，要放在单独的线程里。
    pub fn load(&self) -> Option<Layer> {
        let path = data_dir().join(format!("art-{}", self.edition));
        let read = |p: &Path| fs::read(p).ok().filter(|b| patch::sha(b) == self.sha);
        let bytes = read(&path).or_else(|| {
            let tmp = path.with_extension(std::process::id().to_string()); // 同时开两个面板时各下各的
            let bytes = fetch(self.url, &tmp).ok().and_then(|_| read(&tmp));
            let _ = if bytes.is_some() { fs::rename(&tmp, &path) } else { fs::remove_file(&tmp) };
            bytes
        })?;
        self.layer(&bytes)
    }

    fn layer(&self, photo: &[u8]) -> Option<Layer> {
        let photo = image::load_from_memory(photo).ok()?.into_rgb8();
        let print = image::load_from_memory(PRINT).ok()?.into_rgba8();
        let [x, y, w, h] = self.body;
        let body = imageops::crop_imm(&photo, x, y, w, h).to_image();
        let fine = imageops::resize(&body, BODY[2] * FINE, BODY[3] * FINE, imageops::CatmullRom);
        let keys = self.keys.then(|| {
            let blurry = imageops::crop_imm(&fine, 0, 0, BODY[2] * FINE, (TAIL - BODY[1]) * FINE).to_image();
            (0..5).fold(blurry, |im, _| tighten(&im))
        });
        let mut layer = Layer::new(SIZE[0], SIZE[1]);
        let out = layer.make_mut_slice();
        for (x, y) in (0..BODY[2]).flat_map(|x| (0..BODY[3]).map(move |y| (x, y))) {
            let (to_x, to_y) = (x + BODY[0], y + BODY[1]);
            let keys = keys.as_ref().filter(|_| to_y < TAIL);
            let mut sum = [0.0; 4];
            for (i, j) in (0..FINE).flat_map(|i| (0..FINE).map(move |j| (i, j))) {
                let p = keys.unwrap_or(&fine).get_pixel(x * FINE + i, y * FINE + j).0;
                let ink = if keys.is_some() { 1.0 } else { gold(p) };
                (0..3).for_each(|c| sum[c] += f32::from(p[c]) * ink);
                sum[3] += 255.0 * ink;
            }
            let room = f32::from(print.get_pixel(to_x, to_y).0[3]) / 255.0 / (FINE * FINE) as f32;
            let [r, g, b, a] = sum.map(|v| (v * room).round() as u8);
            out[(to_y * SIZE[0] + to_x) as usize] = Rgba8Pixel { r, g, b, a };
        }
        Some(layer)
    }
}

/// 缩小时每个像素都算进去，细线才不会断。不用缩小的返回 None。
pub fn shrink(im: &slint::Image, w: u32, h: u32) -> Option<slint::Image> {
    let im = im.to_rgba8_premultiplied().filter(|im| w > 0 && h > 0 && w < im.width())?;
    let im = image::RgbaImage::from_raw(im.width(), im.height(), im.as_bytes().to_vec())?;
    let small = imageops::resize(&im, w, h, imageops::Triangle);
    Some(slint::Image::from_rgba8_premultiplied(Layer::clone_from_slice(small.as_raw(), w, h)))
}

/// 有多像金色：白色和银色的红蓝差不多，金色红比蓝多得多。中间过渡得快，发糊的边也就收紧了。
fn gold([r, _, b]: [u8; 3]) -> f32 {
    let t = ((f32::from(r) - f32::from(b) - 30.0) / 40.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 每个像素换成相邻里最亮或最暗的那个，看自己离谁近。每来一遍，线条边上发糊的一圈就窄一点。
fn tighten(im: &RgbImage) -> RgbImage {
    let (w, h) = im.dimensions();
    let light: Vec<u32> = im.pixels().map(|p| p[0] as u32 * 30 + p[1] as u32 * 59 + p[2] as u32 * 11).collect();
    RgbImage::from_fn(w, h, |x, y| {
        let me = (y * w + x) as usize;
        let (mut dark, mut bright) = (me, me);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let i = (ny * w + nx) as usize;
                if light[i] < light[dark] {
                    dark = i;
                }
                if light[i] > light[bright] {
                    bright = i;
                }
            }
        }
        let pick = if light[bright] - light[me] < light[me] - light[dark] { bright } else { dark } as u32;
        *im.get_pixel(pick % w, pick / w)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb};

    /// 白底上一条金色竖线
    fn photo() -> RgbImage {
        RgbImage::from_fn(155, 309, |x, _| Rgb(if (57..64).contains(&x) { [200, 150, 80] } else { [240; 3] }))
    }
    fn layer(keys: bool) -> Layer {
        let mut png = std::io::Cursor::new(vec![]);
        photo().write_to(&mut png, ImageFormat::Png).unwrap();
        let art = Art { edition: 0, url: "", sha: "", body: [0, 0, 155, 309], keys };
        art.layer(png.get_ref()).unwrap()
    }
    fn at(l: &Layer, x: u32, y: u32) -> [u8; 4] {
        let p = l.as_slice()[(y * SIZE[0] + x) as usize];
        [p.r, p.g, p.b, p.a]
    }

    #[test]
    fn only_the_print_is_kept() {
        let line = BODY[0] + 60 * BODY[2] / 155;
        let gold = layer(false);
        let [r, _, b, a] = at(&gold, line, 600);
        assert_eq!([r, b, a], [200, 80, 255], "线条本身要完整留下");
        assert_eq!(at(&gold, 380, 600)[3], 0, "白底要抠掉");
        let keys = layer(true);
        assert_eq!(at(&keys, 150, 300), [240, 240, 240, 255], "主键整块照搬");
        assert_eq!(at(&keys, 200, TAIL - 3)[3], 255, "主键要一直盖到后沿");
        assert_eq!(at(&keys, 380, TAIL + 3)[3], 0, "尾部仍然只取金色");
        assert_eq!(at(&keys, 267, 420)[3], 0, "两个主键之间的缝要空着");
    }

    #[test]
    fn tighten_narrows_the_blur() {
        let soft = |im: &RgbImage| (0..im.width()).filter(|&x| (90..230).contains(&im.get_pixel(x, 9)[2])).count();
        let before = imageops::resize(&photo(), 155 * 7, 20, imageops::CatmullRom);
        let after = (0..5).fold(before.clone(), |im, _| tighten(&im));
        assert!(soft(&before) >= 8 && soft(&after) <= 2, "{} -> {}", soft(&before), soft(&after));
    }

    #[test]
    #[ignore = "需要联网"]
    fn official_photos_still_match() {
        for art in &ARTS {
            let to = std::env::temp_dir().join(format!("b-razer-mods-art-{}", art.edition));
            fetch(art.url, &to).unwrap();
            let bytes = fs::read(&to).unwrap();
            fs::remove_file(&to).unwrap();
            assert_eq!(patch::sha(&bytes), art.sha, "{}", art.url);
            let layer = art.layer(&bytes).unwrap();
            let ink = layer.as_slice().iter().filter(|p| p.a > 128).count() as f32 / (SIZE[0] * SIZE[1]) as f32;
            assert!((0.05..0.5).contains(&ink), "{ink}");
        }
    }
}
