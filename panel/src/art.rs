//! 鼠标的产品图：按型号和外观编号选自绘的机身图。
//! 联名款的图案有版权，仓库和程序里都不放。读到这些款时从雷蛇官网下载产品图，
//! 在本机抠出图案、收紧边缘，做成透明图叠在自绘机身上。下载不到就只显示机身。
use crate::{app::Spot, patch, worker::{data_dir, fetch}};
use image::{RgbImage, imageops};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{fs, path::Path};

/// 颜色已经乘过透明度，缩放时线条边上才不会发灰
pub type Layer = SharedPixelBuffer<Rgba8Pixel>;

/// 鼠标的有线 USB 编号和外观编号
pub type Key = (u16, u8);

/// 同一种外形的几张图共用的位置，单位毫米，从图的左上角量
pub struct Shape {
    /// 能改的键的遮罩和引线落点，顺序同 `Product::button_ids`；最后一个是底部按键，在底面图上
    keys: &'static [(&'static [u8], [f32; 2])],
    /// 联名款的图案能印到的地方
    print: &'static [u8],
    /// 机身在俯视图里的位置，像素：左、上、宽、高
    body: [u32; 4],
    /// 底面图上传感器的高度
    pub sensor: f32,
    /// 底面图上，引线接上的那一行（85 毫米处）机身的右边缘
    pub edge: f32,
}
pub struct Look {
    key: Key,
    pub shape: &'static Shape,
    top: &'static [u8],
    under: &'static [u8],
}
macro_rules! png {
    ($($name:tt)*) => { include_bytes!(concat!("../ui/img/", $($name)*, ".png")) };
}
macro_rules! keys {
    ($dir:literal, $left:expr, $right:expr, $wheel:expr, $back:expr, $front:expr, $dpi:expr) => {
        &[
            (png!($dir, "/key-left"), $left), (png!($dir, "/key-right"), $right), (png!($dir, "/key-wheel"), $wheel),
            (png!($dir, "/key-back"), $back), (png!($dir, "/key-front"), $front), (png!($dir, "/key-dpi"), $dpi),
        ]
    };
}
static VIPER_V4: Shape = Shape {
    keys: keys!("viper-v4", [27.5, 31.0], [61.5, 26.0], [44.5, 39.0], [14.3, 81.0], [14.3, 61.5], [28.2, 74.2]),
    print: png!("viper-v4/print"),
    body: [76, 73, 382, 761],
    sensor: 74.2,
    edge: 75.7,
};
static VIPER_V3: Shape = Shape {
    keys: keys!("viper-v3", [28.5, 32.0], [61.5, 27.0], [44.5, 38.0], [14.6, 82.5], [14.6, 62.6], [28.8, 73.4]),
    print: png!("viper-v3/print"),
    body: [76, 72, 382, 762],
    sensor: 73.6,
    edge: 75.7,
};
static DEATHADDER_V4: Shape = Shape {
    keys: keys!("deathadder-v4", [27.5, 32.0], [61.5, 27.0], [44.35, 40.0], [15.0, 80.5], [14.7, 60.0], [27.85, 75.9]),
    print: png!("deathadder-v4/print"),
    body: [64, 70, 407, 767],
    sensor: 75.95,
    edge: 75.7,
};
static DEATHADDER_V3: Shape = Shape {
    keys: keys!("deathadder-v3", [27.5, 32.0], [61.5, 27.0], [44.35, 39.5], [14.1, 81.0], [13.8, 60.5], [26.05, 81.15]),
    print: png!("deathadder-v3/print"),
    body: [66, 70, 404, 767],
    sensor: 77.3,
    edge: 76.2,
};
static VIPER_V2: Shape = Shape {
    keys: keys!("viper-v2", [27.5, 40.0], [61.5, 35.0], [44.5, 34.7], [15.1, 80.5], [14.1, 63.3], [28.3, 76.0]),
    print: png!("viper-v2/print"),
    body: [69, 72, 396, 760],
    sensor: 76.3,
    edge: 75.2,
};
static DEATHADDER_V2: Shape = Shape {
    keys: &[
        (png!("deathadder-v2/key-left"), [26.5, 38.0]), (png!("deathadder-v2/key-right"), [62.0, 33.0]),
        (png!("deathadder-v2/key-wheel"), [44.2, 35.0]), (png!("deathadder-v2/key-back"), [14.75, 77.0]),
        (png!("deathadder-v2/key-front"), [13.95, 56.0]), (png!("deathadder-v2/key-up"), [44.2, 57.5]),
        (png!("deathadder-v2/key-down"), [44.2, 67.2]), (png!("deathadder-v2/key-profile"), [62.55, 89.8]),
    ],
    print: png!("deathadder-v2/print"),
    body: [50, 73, 435, 761],
    sensor: 71.4,
    edge: 75.5,
};

macro_rules! looks {
    ($($wired:literal $shape:ident $dir:literal { $($edition:literal $top:literal $under:literal,)* })*) => {
        &[$($(Look { key: ($wired, $edition), shape: &$shape, top: png!($dir, "/top-", $top), under: png!($dir, "/under-", $under) },)*)*]
    };
}
/// 每款的第一个是黑色，不认识的编号都用它
static LOOKS: &[Look] = looks! {
    0x00E5 VIPER_V4 "viper-v4" {
        0 "black" "black",
        128 "white" "white",
        129 "carbon" "black",
        130 "green" "green",
        131 "faker" "faker",
        132 "purple" "purple",
        133 "pixel" "pixel",
    }
    0x00C0 VIPER_V3 "viper-v3" {
        0 "black" "black",
        128 "white" "white",
        129 "gengar" "gengar",
        130 "sentinels" "sentinels",
        131 "faker" "faker",
        132 "green" "green",
        133 "pikachu" "pikachu",
        134 "cs2" "cs2",
        135 "eva" "eva",
    }
    0x00BE DEATHADDER_V4 "deathadder-v4" {
        0 "black" "black",
        128 "white" "white",
        130 "green" "green",
        131 "niko" "niko",
        132 "eva" "eva",
    }
    0x00B6 DEATHADDER_V3 "deathadder-v3" {
        0 "black" "black",
        128 "white" "white",
        129 "faker" "faker",
        130 "black" "black",
        131 "black" "black",
        132 "fortnite" "fortnite",
    }
    0x00EF DEATHADDER_V4 "deathadder-cf" {
        0 "carbon" "carbon",
    }
    0x00A5 VIPER_V2 "viper-v2" {
        0 "black" "black",
        128 "white" "white",
        130 "pubg" "black",
    }
    0x007C DEATHADDER_V2 "deathadder-v2" {
        0 "black" "black",
        128 "genshin" "black",
    }
};

pub fn look(key: Key) -> &'static Look {
    let black = || LOOKS.iter().find(|l| l.key.0 == key.0);
    LOOKS.iter().find(|l| l.key == key).or_else(black).unwrap_or(&LOOKS[0])
}
fn decode(png: &[u8]) -> slint::Image {
    let im = image::load_from_memory(png).unwrap().into_rgba8(); // 都是编译时放进来的
    slint::Image::from_rgba8(Layer::clone_from_slice(im.as_raw(), im.width(), im.height()))
}
impl Look {
    pub fn top(&self) -> slint::Image {
        decode(self.top)
    }
    pub fn under(&self) -> slint::Image {
        decode(self.under)
    }
}
impl Shape {
    /// 键的范围就是遮罩占的那块长方形
    pub fn spots(&self) -> impl Iterator<Item = Spot> {
        self.keys.iter().map(|&(png, [dot_x, dot_y])| {
            let im = image::load_from_memory(png).unwrap().into_rgba8();
            let inked = im.enumerate_pixels().filter(|(_, _, p)| p[3] > 0).map(|(x, y, _)| (x as f32, y as f32));
            let (x0, y0, x1, y1) = inked.fold((f32::MAX, f32::MAX, 0.0_f32, 0.0_f32), |b, (x, y)| (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)));
            let [x, y, w, h] = [x0, y0, x1 + 1.0 - x0, y1 + 1.0 - y0].map(|v| v / 6.0); // 图是每毫米 6 像素
            Spot { mask: decode(png), x, y, w, h, dot_x, dot_y }
        })
    }
}

pub struct Art {
    pub key: Key,
    url: &'static str,
    sha: &'static str,
    /// 产品图里机身的位置，像素：左、上、宽、高
    body: [f32; 4],
    /// 成图里从上往下到这一行，整块用产品图；再往下只取金色的部分
    whole: u32,
}

static ARTS: [Art; 16] = [
    Art {
        key: (0x00E5, 131), // Faker
        url: "https://www.razer.com/newsroom/wp-content/uploads/2026/12/Faker-Collection-3.jpg",
        sha: "4e5c5509da8ac01c1734b3b0e97c8acc02bb77cfe11fa2dd88b62ab470986c89",
        body: [769.0, 160.0, 382.0, 761.0],
        whole: 0,
    },
    Art {
        key: (0x00E5, 133), // 宝可梦像素
        url: "https://synapse.razer.com/products/229/229_133/PluginImages/229_133_0_dashboard3x.png",
        sha: "fb3b83573e071e8be67e019bf5969c17571168af9842848aed48bce1a1a3d019",
        body: [297.0, 52.0, 155.0, 309.0],
        whole: 433,
    },
    Art {
        key: (0x00C0, 129), // 耿鬼
        url: "https://apps.razer.com/synapse/products/192/ui/192_129/PluginImages/192_129_0_dashboard3x.png",
        sha: "926ef3387f72a3788cdd2b24370f0cc25def2bbd353de1d6aa554ae7855fc10e",
        body: [296.1, 55.1, 157.9, 313.9],
        whole: u32::MAX,
    },
    Art {
        key: (0x00C0, 130), // Sentinels
        url: "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/h47/hbb/9926492454942/250630-viper-v3-pro-sentinels-1500x1000-1.jpg",
        sha: "3797c8fc4bae3773600f7b343e34263204c09651999cc8cbcba9d33bf3584b46",
        body: [582.2, 167.3, 338.3, 672.0],
        whole: u32::MAX,
    },
    Art {
        key: (0x00C0, 131), // Faker
        url: "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/hbc/hd3/9874162941982/viper-v3-pro-faker-500x500.png",
        sha: "abe1c2970124e8710b0400b25d7a4fc127020a22e17a827a71f6b154b29bcab9",
        body: [159.0, 70.1, 182.9, 365.9],
        whole: u32::MAX,
    },
    Art {
        key: (0x00C0, 133), // 皮卡丘
        url: "https://apps.razer.com/synapse/products/192/ui/192_133/PluginImages/192_133_0_dashboard3x.png",
        sha: "027cb1eeeb719c4fa9f41e715627ee8866928442ffe70beca2cf3818ad5a0981",
        body: [297.8, 53.0, 154.2, 307.9],
        whole: u32::MAX,
    },
    Art {
        key: (0x00C0, 134), // CS2
        url: "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/h03/haf/9982238031902/251030-viper-v3-pro-cs2-1500x1000-5.jpg",
        sha: "1307dd6fc0f3dc01884e2a296125ef1b1c3c61fa6cd576b70a4051d10e3f2216",
        body: [557.6, 116.4, 385.8, 768.1],
        whole: u32::MAX,
    },
    Art {
        key: (0x00C0, 135), // EVA 2 号机
        url: "https://apps.razer.com/synapse/products/192/ui/192_135/PluginImages/192_135_0_dashboard3x.png",
        sha: "db9673c12c4dc4073d70e31dc281c3bb9a6300516d83715810a396567d2e4bc6",
        body: [296.0, 53.1, 157.9, 313.9],
        whole: u32::MAX,
    },
    Art {
        key: (0x00B6, 129), // Faker
        url: "https://apps.razer.com/synapse/products/182/ui/182_129/PluginImages/182_129_0_dashboard3x.png",
        sha: "9977f316daf3bf216c3e43cc2da4ac63d8a6fcb6dc7d229f6eec93e431061101",
        body: [292.0, 50.6, 167.1, 317.5],
        whole: u32::MAX,
    },
    Art {
        key: (0x00B6, 130), // Gamers8
        url: "https://apps.razer.com/synapse/products/182/ui/182_130/PluginImages/182_130_0_dashboard3x.png",
        sha: "7d2709762ab46b073c5ce6707c6cc3bd268aae07c4de0ab8c32860b095dd57b6",
        body: [292.0, 43.5, 167.0, 317.5],
        whole: u32::MAX,
    },
    Art {
        key: (0x00B6, 131), // Gamers8 Qiddiya
        url: "https://apps.razer.com/synapse/products/182/ui/182_131/PluginImages/182_131_0_dashboard3x.png",
        sha: "bf455f4851e23b11dcd9b54810af855caca2021f1dd02a60d0986e91c6104139",
        body: [292.0, 44.2, 167.0, 316.8],
        whole: u32::MAX,
    },
    Art {
        key: (0x00B6, 132), // 堡垒之夜
        url: "https://apps.razer.com/synapse/products/182/ui/182_132/PluginImages/182_132_0_dashboard3x.png",
        sha: "0ba8a797666c2dce5a99d819ec23a84dcd3f756553126374d016af647f32ae0a",
        body: [291.8, 43.6, 167.0, 316.4],
        whole: u32::MAX,
    },
    Art {
        key: (0x00BE, 131), // NiKo
        url: "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/h84/hd2/10023908802590/260216-deathadder-v4-pro-niko-1500x1000-4.jpg",
        sha: "488d75bc8e314f7cc5fbfd828bc1bd39e44c9fa8e489a43c4c379c5c9b2c47ca",
        body: [582.9, 179.7, 339.9, 640.5],
        whole: u32::MAX,
    },
    Art {
        key: (0x00BE, 132), // EVA 初号机
        url: "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/hdd/h40/10519770267678/261029-dae-v4-pro-evangelion-1500x1000-1.jpg",
        sha: "2e539834dce9714b201112e42966316c7425d7da7aa67e993961552f0914b026",
        body: [573.2, 161.3, 353.2, 668.5],
        whole: u32::MAX,
    },
    Art {
        key: (0x00A5, 130), // PUBG
        url: "https://apps.razer.com/synapse/products/165/ui/165_130/PluginImages/165_130_0_dashboard3x.png",
        sha: "1e15e75048bfd11a9f260d4c2b67e5d342ac44ef2c5c0a530f068c7286409891",
        body: [293.2, 56.0, 161.8, 310.8],
        whole: u32::MAX,
    },
    Art {
        key: (0x007C, 128), // 原神
        url: "https://apps.razer.com/synapse/products/124/ui/124_128/PluginImages/124_128_0_dashboard3x.png",
        sha: "78fc2bfb579342aee20f3f6c5959ab2459d8cf6cc34239996fdbc659be67bead",
        body: [289.0, 59.0, 174.0, 303.0],
        whole: u32::MAX,
    },
];

/// 成图的大小，和 tools/ 里画的一致
const SIZE: [u32; 2] = [534, 906];
/// 先放大到成图的几倍再处理，缩回来时边缘才平滑
const FINE: u32 = 3;

pub fn find(key: Key) -> Option<&'static Art> {
    ARTS.iter().find(|a| a.key == key)
}

impl Art {
    /// 优先用本机存着的那份，没有才下载。会等网络，要放在单独的线程里。
    pub fn load(&self) -> Option<Layer> {
        let path = data_dir().join(format!("art-{:x}-{}", self.key.0, self.key.1));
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
        let shape = look(self.key).shape;
        let print = image::load_from_memory(shape.print).ok()?.into_rgba8();
        let ([x, y, w, h], [left, top, wide, high]) = (self.body, shape.body);
        // 机身的边不在整像素上：多裁一圈，放大后再裁准
        let (sx, sy) = ((wide * FINE) as f32 / w, (high * FINE) as f32 / h);
        let [cols, rows] = [w, h].map(|v| v as u32 + 5);
        let body = imageops::crop_imm(&photo, x as u32 - 2, y as u32 - 2, cols, rows).to_image();
        let body = imageops::resize(&body, (cols as f32 * sx) as u32, (rows as f32 * sy) as u32, imageops::CatmullRom);
        let (dx, dy) = ((x.fract() + 2.0) * sx, (y.fract() + 2.0) * sy);
        let fine = imageops::crop_imm(&body, dx as u32, dy as u32, wide * FINE, high * FINE).to_image();
        let whole = self.whole.clamp(top, top + high) - top;
        let mut sharp = imageops::crop_imm(&fine, 0, 0, wide * FINE, whole * FINE).to_image();
        if h * 1.5 < high as f32 {
            sharp = (0..5).fold(sharp, |im, _| tighten(&im)); // 小图放大后发糊
        }
        let mut layer = Layer::new(SIZE[0], SIZE[1]);
        let out = layer.make_mut_slice();
        for (x, y) in (0..wide).flat_map(|x| (0..high).map(move |y| (x, y))) {
            let mut sum = [0.0; 4];
            for (i, j) in (0..FINE).flat_map(|i| (0..FINE).map(move |j| (i, j))) {
                let p = if y < whole { &sharp } else { &fine }.get_pixel(x * FINE + i, y * FINE + j).0;
                let ink = if y < whole { 1.0 } else { gold(p) };
                (0..3).for_each(|c| sum[c] += f32::from(p[c]) * ink);
                sum[3] += 255.0 * ink;
            }
            let room = f32::from(print.get_pixel(x + left, y + top).0[3]) / 255.0 / (FINE * FINE) as f32;
            let [r, g, b, a] = sum.map(|v| (v * room).round() as u8);
            out[((y + top) * SIZE[0] + x + left) as usize] = Rgba8Pixel { r, g, b, a };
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
        RgbImage::from_fn(159, 313, |x, _| Rgb(if (59..66).contains(&x) { [200, 150, 80] } else { [240; 3] }))
    }
    fn layer(whole: u32) -> Layer {
        let mut png = std::io::Cursor::new(vec![]);
        photo().write_to(&mut png, ImageFormat::Png).unwrap();
        let art = Art { key: (0, 0), url: "", sha: "", body: [2.0, 2.0, 155.0, 309.0], whole };
        art.layer(png.get_ref()).unwrap()
    }
    fn at(l: &Layer, x: u32, y: u32) -> [u8; 4] {
        let p = l.as_slice()[(y * SIZE[0] + x) as usize];
        [p.r, p.g, p.b, p.a]
    }

    #[test]
    fn only_the_print_is_kept() {
        let line = 76 + 60 * 382 / 155;
        let gold = layer(0);
        let [r, _, b, a] = at(&gold, line, 600);
        assert_eq!([r, b, a], [200, 80, 255], "线条本身要完整留下");
        assert_eq!(at(&gold, 380, 600)[3], 0, "白底要抠掉");
        let keys = layer(433);
        assert_eq!(at(&keys, 150, 300), [240, 240, 240, 255], "主键整块照搬");
        assert_eq!(at(&keys, 200, 430)[3], 255, "主键要一直盖到后沿");
        assert_eq!(at(&keys, 380, 436)[3], 0, "尾部仍然只取金色");
        assert_eq!(at(&keys, 267, 420)[3], 0, "两个主键之间的缝要空着");
    }

    /// 每个能改的键在图上都有位置
    #[test]
    fn every_key_is_drawn() {
        for p in &crate::mouse::PRODUCTS {
            assert_eq!(look((p.wired, 0)).key.0, p.wired, "{}", p.name);
            assert_eq!(look((p.wired, 0)).shape.keys.len(), crate::mouse::editable(&p.stock_buttons()), "{}", p.name);
        }
    }

    #[test]
    fn tighten_narrows_the_blur() {
        let soft = |im: &RgbImage| (0..im.width()).filter(|&x| (90..230).contains(&im.get_pixel(x, 9)[2])).count();
        let before = imageops::resize(&photo(), 159 * 7, 20, imageops::CatmullRom);
        let after = (0..5).fold(before.clone(), |im, _| tighten(&im));
        assert!(soft(&before) >= 8 && soft(&after) <= 2, "{} -> {}", soft(&before), soft(&after));
    }

    #[test]
    #[ignore = "需要联网"]
    fn official_photos_still_match() {
        for art in &ARTS {
            let to = std::env::temp_dir().join(format!("b-razer-mods-art-{:?}", art.key));
            fetch(art.url, &to).unwrap();
            let bytes = fs::read(&to).unwrap();
            fs::remove_file(&to).unwrap();
            assert_eq!(patch::sha(&bytes), art.sha, "{}", art.url);
            let layer = art.layer(&bytes).unwrap();
            let ink = layer.as_slice().iter().filter(|p| p.a > 128).count() as f32 / (SIZE[0] * SIZE[1]) as f32;
            assert!((0.05..0.7).contains(&ink), "{ink}");
        }
    }
}
