"""离线渲染 Viper V4 Pro 的产品图：按外形尺寸建高度场，再打光。
用法：python tools/mouse.py panel/ui/img/viper-v4 [top-white under-black …]，需要 numpy、scipy、pillow。
联名款只画机身，上面的图案有版权，由面板从官网下载（见 panel/src/art.rs）。
单位都是毫米。俯视图 x 以中线为 0、向右，y 从主键前端往后。"""
import os
import sys
from pathlib import Path
from typing import NamedTuple
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.interpolate import CubicSpline, PchipInterpolator, splev, splprep
from scipy.ndimage import distance_transform_edt, gaussian_filter, map_coordinates
from scipy.spatial import cKDTree

OUT, SUPER = 6, int(os.environ.get('SUPER', 3))           # 成图每毫米像素数；超采样倍数
K = OUT * SUPER
PAD = 12                    # 四周留给阴影的毫米数


def spline(points, n=600, closed=False):
    p = np.array(points, float)
    if closed:
        p = np.vstack([p, p[:1]])
    tck, _ = splprep(p.T, s=0, per=closed, k=min(3, len(p) - 1))
    return np.array(splev(np.linspace(0, 1, n), tck)).T


def rounded(points):
    """每个顶点是 (x, y, 圆角半径)"""
    out, n = [], len(points)
    for i, (x, y, r) in enumerate(points):
        p = np.array([x, y], float)
        a, b = (np.array(points[j % n][:2], float) - p for j in (i - 1, i + 1))
        la, lb = np.linalg.norm(a), np.linalg.norm(b)
        if r == 0:
            out.append(p)
            continue
        a, b = a / la, b / lb
        half = np.arccos(np.clip(a @ b, -1, 1)) / 2
        t = min(r / np.tan(half), la / 2, lb / 2)
        p0, p1 = p + a * t, p + b * t
        for u in np.linspace(0, 1, 14):       # 用圆锥曲线代替圆弧，过渡更顺
            w = np.sin(half)
            k = [(1 - u) ** 2, 2 * u * (1 - u) * w, u ** 2]
            out.append((k[0] * p0 + k[1] * p + k[2] * p1) / sum(k))
    return np.array(out)


class View:
    """一张图的画布：坐标网格、遮罩、分层上色"""

    def __init__(self, x0, x1, y0, y1):
        self.box = (x0 - PAD, x1 + PAD, y0 - PAD, y1 + PAD)
        x0, x1, y0, y1 = self.box
        self.w, self.h = round((x1 - x0) * K), round((y1 - y0) * K)
        gx, gy = np.meshgrid((np.arange(self.w) + .5) / K + x0, (np.arange(self.h) + .5) / K)
        self.x, self.y = gx.astype(np.float32), (gy + y0).astype(np.float32)
        self.rgb = np.zeros((self.h, self.w, 3), np.float32)
        self.a = np.zeros((self.h, self.w), np.float32)

    def px(self, pts):
        x0, _, y0, _ = self.box
        p = np.asarray(pts, float)
        return [((x - x0) * K, (y - y0) * K) for x, y in p]

    def mask(self, *polys):
        im = Image.new('L', (self.w, self.h))
        for p in polys:
            ImageDraw.Draw(im).polygon(self.px(p), fill=255)
        return np.asarray(im) > 0

    def stroke(self, lines, width):
        im = Image.new('L', (self.w, self.h))
        d, r = ImageDraw.Draw(im), width * K / 2
        for line in lines:
            q = self.px(line)
            d.line(q, fill=255, width=max(1, round(2 * r)), joint='curve')
            for x, y in (q[0], q[-1]):
                d.ellipse((x - r, y - r, x + r, y + r), fill=255)
        return np.asarray(im, np.float32) / 255

    def put(self, mask, color):
        m = np.asarray(mask, np.float32)[..., None]
        self.rgb = self.rgb * (1 - m) + np.asarray(color, np.float32) * m
        self.a = np.maximum(self.a, m[..., 0])

    def normal(self, z, soft=0.12):
        z = gaussian_filter(z.astype(np.float32), soft * K)
        gy, gx = np.gradient(z, 1 / K)
        n = np.stack([-gx, -gy, np.ones_like(z)], -1)
        return n / np.linalg.norm(n, axis=-1, keepdims=True)

    def outline(self, solid, power=1, width=.45):
        """黑色机身贴着外沿打一圈窄光，放在深色界面上才看得清轮廓"""
        d = distance_transform_edt(solid) / K
        self.rgb += (.075 * np.exp(-(d / width) ** 2) + .012 * np.exp(-d / 1.8))[..., None] * COOL.astype(np.float32) * power

    def save(self, path, solid, drop=1.3, blur=3.2, dark=.42):
        """加上投影，缩小成带透明通道的图"""
        s = gaussian_filter(np.roll(solid.astype(np.float32), round(drop * K), 0), blur * K) * dark
        s = np.maximum(s, gaussian_filter(solid.astype(np.float32), .7 * K) * dark)
        a = self.a + (1 - self.a) * s
        srgb = encode(self.rgb)
        pre = np.concatenate([srgb * self.a[..., None], a[..., None]], -1)
        h, w = self.h // SUPER, self.w // SUPER
        pre = pre[:h * SUPER, :w * SUPER].reshape(h, SUPER, w, SUPER, 4).mean((1, 3))
        rgb = pre[..., :3] / np.maximum(pre[..., 3:], 1e-4)
        rng = np.random.default_rng(1).uniform(-.5, .5, rgb.shape[:2])[..., None]  # 抖动，免得渐变出色带
        out = np.concatenate([rgb * 255 + rng, pre[..., 3:] * 255], -1)
        Image.fromarray(np.clip(np.round(out), 0, 255).astype(np.uint8), 'RGBA').save(path, optimize=True)


def encode(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= .0031308, 12.92 * c, 1.055 * c ** (1 / 2.4) - .055)


def lin(h):
    c = np.array([int(h[i:i + 2], 16) for i in (0, 2, 4)]) / 255
    return np.where(c <= .04045, c / 12.92, ((c + .055) / 1.055) ** 2.4)


def unit(*v):
    return np.array(v) / np.linalg.norm(v)


def depth(mask):
    """遮罩里每点离边缘多少毫米"""
    return (distance_transform_edt(mask) / K).astype(np.float32)


def bevel(d, r):
    """边缘倒圆：离边 d 处比平面低多少"""
    return r - np.sqrt(np.maximum(r * r - (r - np.minimum(d, r)) ** 2, 0))


def shell(n, paint, up=(-.30, -.52)):
    """外壳：漫反射加几盏大柔光箱。`up` 是主光在画面里的方向。"""
    lx, ly = up
    key = n @ unit(lx, ly, .95).astype(np.float32)
    rim = lambda x, y, z, e: np.maximum(n @ unit(x, y, z + 1).astype(np.float32), 0) ** e
    if paint.lights:
        light = np.full(n.shape[:2], paint.lights[0], np.float32)
        for power, at, sharp in paint.lights[1:]:
            light += power * np.maximum(n @ unit(*at).astype(np.float32), 0) ** sharp
        speck = np.random.default_rng(2).normal(0, 1, light.shape).astype(np.float32)
        light *= 1 + paint.grain * gaussian_filter(speck, .07 * K) * .07 * K * 3.5    # 漆里的金属粉
        return light[..., None] * paint.color
    if paint is not BLACK:
        base = .34 + .60 * np.clip(key * .5 + .5, 0, 1) ** 1.7
        glow = .16 * rim(lx, ly, .8, 26) + .05 * rim(-lx * 2.6, ly, .35, 18)
        return base[..., None] * paint.color + glow[..., None] * paint.gloss
    base = .0065 + .017 * np.clip(key * .5 + .5, 0, 1) ** 2
    glow = .060 * rim(lx * 1.5, ly * 1.3, .72, 30) + .030 * rim(-lx * 3.4, ly * .6, .30, 26) + .012 * rim(0, .9, .35, 20)
    return (base + glow)[..., None] * np.array([.96, .98, 1.06])


class Paint(NamedTuple):
    color: np.ndarray
    gloss: np.ndarray
    lights: tuple = ()                  # 环境光，后面每盏灯是（强度，方向，集中程度）；照着实物照片量的
    grain: float = 0                    # 金属颗粒有多明显


def pair(power, at, sharp):
    """左右对称的一对灯"""
    return [(power, (s * at[0], *at[1:]), sharp) for s in (-1, 1)]


COOL = np.array([.965, .975, 1.0])
BLACK = Paint(COOL * 0, COOL * 0)       # 黑色另有一套打光，见 shell
WHITE = Paint(COOL * .93, COOL)
GREEN = Paint(np.array([.002, 1, .002]), COOL * 0, (.109, (.253, (.10, -.22, .97), 59), (.648, (-.23, -.35, .91), 20.6)))
PURPLE = Paint(np.array([1.9, .62, 2.15]), COOL * 0, (.0078, *pair(.24, (.31, -.31, .90), 80), (.880, (0, -.60, .80), 78.6), (.021, (0, .03, 1), 14.6)), .06)
GOLD = Paint(lin('CDA768'), lin('FFE9BE'))
SILVER = Paint(COOL, COOL * 0, (.082, *pair(1.585, (.33, -.32, .89), 72), (.379, (0, -.49, .87), 32.5), *pair(.173, (.55, .05, .83), 15.5)), .03)
RESIN = Paint(lin('B3B1AF'), COOL * .3)  # 银色款的侧键是没喷漆的灰塑料
SATIN = Paint(lin('C4C5C8'), COOL)      # 银色漆翻过来看：上面那组灯照不到底面，换普通打光
INK = Paint(np.array([.86, 1, 1.32]), COOL * 0, (.004, *pair(.034, (.90, -.20, .40), 10), (.021, (0, -.30, .95), 20)), .03)     # 碳纤维款上的塑料件，黑里带蓝


class Finish(NamedTuple):
    body: Paint
    side: Paint                         # 侧键
    base: Paint                         # 底板
    logo: tuple = None                  # 尾部标志的颜色和浓度，联名款没有
    led: np.ndarray = lin('F4F6FA')
    wheel: tuple = (1, COOL * .08)            # 滚轮胎面的亮度倍数、两侧亮边的颜色、高光的位置和宽窄、齿纹对比度
    cloth: bool = False                 # 碳纤维布纹


LED = lin('2BE51E')
FINISHES = {
    'black': Finish(BLACK, BLACK, BLACK, ('6B6F76', .80), LED),
    'white': Finish(WHITE, WHITE, WHITE, ('26282B', .88), LED, wheel=(1, COOL)),
    'carbon': Finish(INK, INK, BLACK, ('9DAAB5', .9), np.array([-.017, .68, -.017]),               # 负数抵掉画灯时加的底光，灯才是纯绿
                     (1.6 * np.array([.90, 1, 1.12]), lin('5A626D'), (-.78, .58), 10), True),
    'green': Finish(GREEN, BLACK, BLACK, ('021A04', .95)),
    'faker': Finish(WHITE, GOLD, WHITE, wheel=(14, GOLD.color * 1.6)),
    'purple': Finish(PURPLE, BLACK, BLACK, ('0B0510', .95)),
    'pixel': Finish(SILVER, RESIN, BLACK, wheel=(6, COOL)),
}

# ---- 俯视图 ----
MM = 940 / 127.1


def p2(x, y):
    """量尺寸时用的像素坐标换算成毫米"""
    return (x - 697.5) / MM, (y - 80) / MM


# 机身右半边轮廓，左边对称
RIM = [(141, 905), (146, 916), (156, 923), (176, 926.5), (216, 928.5), (256, 928), (296, 926), (336, 923.5), (376, 921.5), (416, 919.7), (456, 918.7),
       (496, 918.7), (536, 920), (576, 922.2), (616, 925), (656, 928), (696, 930.8), (736, 933), (766, 933.7), (796, 932), (816, 929.8), (836, 926.5),
       (856, 922), (876, 915.8), (896, 907.8), (916, 897), (936, 883), (956, 864.5), (976, 840), (996, 806), (1008, 775), (1016, 742), (1020, 697.5)]
RIM = np.array([p2(x, y) for y, x in RIM])
RIM = np.vstack([spline(RIM[:4], 40), spline(RIM[3:], 500)[1:]])
half = PchipInterpolator(*np.array(sorted({round(y, 4): x for x, y in RIM[:-1]}.items())).T, extrapolate=True)
CROWN = PchipInterpolator([-14, 0, 6, 15.6, 32.6, 49.7, 60.7, 69, 83.7, 100.7, 112, 120, 125, 127.1, 140],
                          [5, 15, 18.2, 22.8, 32.2, 37.8, 39.6, 39.9, 38.0, 30.2, 21.4, 13.0, 6.6, 2.0, -20])
# 另一套曲面起伏，和各款的 lights 一起对着实物照片拟合，只用来打光；黑白两款用上面那套
CREST = CubicSpline([-14, 4, 18, 34, 50, 62, 76, 92, 108, 120, 132], [-6.43, -1.46, 3.05, 8.15, 12.29, 14.98, 17.23, 18.24, 17.75, 15.05, 8.5], bc_type='natural')
SENSOR = 62.2
SIDE = [  # 俯视图左侧露出的两个侧键，前一个在先，照实物照片量的；最后一个数是圆角
    [(478.5, 386.5, 1), (469.7, 399.6, 12), (468.1, 419.3, 40), (469.8, 450, 60), (470, 511, 1.5), (475.8, 512.5, 1), (485.5, 515.5, 1), (485.5, 486.6, 80),
     (484, 451, 80), (481.9, 425.5, 80), (480, 387.4, .5)],
    [(486.5, 539.5, 1), (475.8, 539.9, 1), (468.7, 542.8, 1.5), (468.1, 568, 60), (466.8, 613.9, 80), (466.4, 633.9, 40), (468.4, 648.7, 20), (473.2, 658.3, 20),
     (481.4, 668.6, 10), (485, 671, 1), (488.5, 669.8, 1), (487.5, 598.3, 90)],
]
RIDGE = [  # 侧键外侧斜面和顶面之间的棱
    [(478.5, 387), (471.5, 400), (473.4, 415.6), (475.3, 446), (475.8, 516)],
    [(476.5, 539), (477.3, 590), (477.5, 640), (479, 661), (484, 672)],
]
NOTCH = [  # 侧键前后两端露出的缝
    [(478.7, 381.5), (481, 388), (475.6, 388)], [(476, 511), (487, 514), (487, 517), (485.5, 519.3), (476, 519.3)],
    [(477, 541), (477, 535.3), (485.7, 535.3), (487.5, 537.5), (487.5, 541)], [(478, 667), (487, 676), (489.8, 673.5), (489.5, 668)],
]
SNAKES = [  # 尾部的标志，按照片描的中心线
    [(140, 262), (165, 250), (180, 280), (215, 295), (243, 315), (268, 296), (298, 300), (308, 330), (300, 362), (318, 376), (350, 355), (378, 290),
     (405, 225), (440, 195), (480, 188), (525, 200), (555, 230), (570, 268), (605, 292), (628, 325), (634, 357), (670, 368), (705, 392), (728, 410)],
    [(140, 262), (165, 285), (190, 315), (222, 338), (255, 345), (258, 375), (280, 402), (325, 414), (370, 400), (400, 355), (425, 290), (450, 248),
     (485, 238), (522, 262), (480, 275), (455, 305), (462, 340), (478, 350), (482, 330), (495, 300), (530, 290), (515, 330), (520, 378), (480, 405),
     (462, 440), (462, 462), (425, 490), (412, 530), (430, 570), (470, 592), (520, 597), (600, 583), (680, 570), (712, 585), (700, 605), (660, 612),
     (640, 635), (655, 655), (690, 655), (682, 680), (692, 705), (680, 735), (710, 735), (712, 705), (730, 680), (728, 650), (722, 630), (752, 605),
     (758, 575), (735, 545), (690, 537), (620, 543), (550, 556), (495, 550), (468, 530), (470, 502), (500, 520), (545, 528), (580, 515), (594, 497),
     (580, 490), (560, 507), (525, 505), (497, 485), (550, 480), (598, 455), (650, 465), (718, 443), (770, 453), (825, 430), (855, 380), (845, 330),
     (800, 285), (745, 240), (722, 210), (735, 190), (765, 205), (800, 222), (828, 205), (820, 170), (850, 165), (880, 130), (910, 115), (900, 97),
     (878, 115), (830, 125), (795, 145), (776, 165), (740, 153), (700, 168), (676, 205), (690, 245), (740, 300), (790, 345), (802, 380), (785, 410),
     (750, 415), (762, 385), (745, 350), (710, 330), (682, 342), (710, 352), (735, 370), (738, 400), (728, 410)],
    [(562, 305), (588, 340), (585, 370), (565, 372), (553, 345), (562, 305)],
    [(497, 452), (520, 420), (560, 408), (562, 430), (540, 445), (497, 452)],
    [(610, 400), (640, 397), (690, 425), (650, 432), (620, 420), (610, 400)],
]


def chaikin(p, n=3):
    """切角细分：线条顺，又不会像样条那样冲过头"""
    p = np.array(p, float)
    for _ in range(n):
        a, b = p[:-1], p[1:]
        p = np.vstack([p[:1], np.stack([a * .75 + b * .25, a * .25 + b * .75], 1).reshape(-1, 2), p[-1:]])
    return p


def mirror(p):
    return np.vstack([p, (np.asarray(p) * [-1, 1])[::-1]])


def plate(grow=0.):
    """右边主键的轮廓；`grow` 往外扩出接缝"""
    g = grow
    q = [(733 / 1, 80, 3), (898.5, 137.5, 2.5), (901.5, 230, 60), (901.5, 330, 90), (897, 430, 90), (892, 525, 30), (699.1, 525, .3), (699.1, 341, 1.5), (733, 341, 13)]
    pts = np.array([(*p2(x, y), r / MM) for x, y, r in q])
    poly = rounded(pts)
    if g:
        c = poly.mean(0)
        d = poly - c
        poly = c + d * (1 + g / np.abs(d).max(0))
    return poly


def top(name, out):
    f = FINISHES[name]
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    dark = lin('08090A' if f.body is BLACK else '04060B' if f.cloth else '17181A')
    body = v.mask(mirror(RIM))
    right = v.mask(plate())
    left = right[:, ::-1]
    buttons = left | right
    sides = [v.mask(rounded([(*p2(a, b), r / MM) for a, b, r in s])) for s in SIDE]
    nose = rounded([(*p2(a, b), r / MM) for a, b, r in [(669, 104.5, 4), (697.5, 101, 60), (726, 104.5, 4), (726, 197, 4), (669, 197, 4)]])
    nose = v.mask(nose)
    slot = v.mask(rounded([(*p2(a, b), r / MM) for a, b, r in [(663, 117, 0), (732, 117, 0), (733, 341, 12), (662, 341, 12)]]))
    solid = body | buttons | sides[0] | sides[1] | nose

    # 高度场：纵向是侧面轮廓，横向是越靠边越陡的圆拱
    w = np.maximum(half(np.clip(y, 8.3, 126.9)), .5)
    u = np.abs(x) / w
    fitted = f.body.lights
    crown = CREST(y) if fitted else CROWN(y)
    if fitted:
        z = crown * (1 - np.minimum(np.hypot(u, .1), 1.02) ** 1.397 * .873).clip(.004) ** .326
        ax = np.hypot(x, 2)
        flat = crown * (1 - (ax / 38.6) ** 1.796).clip(.01) ** .53 - 3.085 * np.exp(-((ax - 21.25) / 16.2) ** 2) * np.logaddexp(0, 6 * (1 - y / 48.2)) / 6
    else:                                      # 主键比机身平一些，前半段有一道浅指槽
        z = crown * (1 - np.minimum(u, 1.02) ** 3.0 * .93).clip(.004) ** .62
        flat = crown * (1 - (np.abs(x) / 37) ** 2.6).clip(.01) ** .8
        flat -= .75 * np.exp(-((np.abs(x) - 15.5) / 7.5) ** 2) * np.clip(1 - y / 62, 0, 1)
    z = gaussian_filter(z.astype(np.float32), .5 * K)

    v.put(solid, dark)
    # 机身，主键外面露出一条缝
    covers = buttons | ((np.abs(x) < 1) & (y > 36) & (y < p2(0, 525)[1] + .03))      # 中缝填上再量，两条缝才交成干净的丁字
    gap = distance_transform_edt(~covers) / K
    hull = body & (gap > .42) & ~((np.abs(x) < 4.9) & (y < 60))    # 中缝和滚轮槽里没有机身
    d = depth(hull)
    n = v.normal(z - bevel(d, .45) * (gap < 2) * (0 if f.cloth else .4 if fitted else 1), .3 if fitted else .12)
    if f.cloth:                                # 主键外侧的窄条往下弯，中间有一道顺着缝走的亮线
        side = .28 + .15 * np.abs(gap - np.interp(y, (12, 50), (2.5, .9)))
        n[..., 0] += (np.sign(x) * side * n[..., 2] - n[..., 0]) * np.clip((60 - y) / 14, 0, 1)
    skin = (lambda n: weave(n, x, y)) if f.cloth else (lambda n: shell(n, f.body))
    light = skin(n) * (1 - .34 * np.exp(-gap / .55) * (gap < 6))[..., None]
    edge = depth(body | sides[0] | sides[1])
    light *= (.72 + .28 * np.clip(edge / 1.6, 0, 1))[..., None]
    if f.cloth:                                # 缝的外沿有一道细亮边
        light += .06 * np.exp(-((gap - .65) / .14) ** 2)[..., None] * f.body.color
    v.put(hull, light)
    # 侧键：外侧是斜面，顶面往机身那边斜下去，中间一道亮棱。和机身之间的缝大半被挡住，只剩一条细暗线，两端各露出一点
    for pts in NOTCH:
        v.put(v.mask([p2(*p) for p in pts]) & body, dark + light * .13 * np.clip((-28.9 - x) / .5, 0, 1)[..., None])
    for s, ridge, low in zip(sides, RIDGE, (.7, .84)):
        off = distance_transform_edt(~s) / K
        d = depth(s)
        cx, cy = np.array([p2(*p) for p in ridge]).T
        e = x - np.interp(y, cy, cx)               # 到棱的距离，外侧是负的
        inner = np.clip(e / .12 + .5, 0, 1)
        v.rgb *= (1 + ((.12 * np.exp(-((off - .5) / .2) ** 2) - .68 * np.exp(-(off / .2) ** 2)) * body))[..., None]
        tone = (low + (1.1 - low) * np.clip(1 + e / .8, 0, 1)) * (1 - .4 * np.exp(-(d / .17) ** 2))
        tone += (.72 * (1 - .45 * np.exp(-(d / .2) ** 2)) - tone) * inner + .34 * np.exp(-((e + .1) / .15) ** 2)
        if f.side is BLACK:                        # 黑的反差小，要拉开一点才看得出棱
            tone **= 1.6
        v.put(s, shell(np.broadcast_to(np.float32([0, 0, 1]), (*x.shape, 3)), f.side) * tone[..., None])
    for m in (left, right):
        d = depth(m)
        n = v.normal(flat - bevel(d, .08 if fitted else .55), .3 if fitted else .12)
        near = np.exp(-np.clip(np.abs(x) - 4.8, 0, 9) / 2.2) * np.clip((y - 8) / 14, 0, 1) * np.clip((40 - y) / 6, 0, 1)
        shade = 1 - .13 * near
        if f.cloth:                            # 主键外沿往下弯，缝看着更宽
            shade *= np.clip((distance_transform_edt(~hull) / K - .6) / .25, 0, 1)
        v.put(m, skin(n) * shade[..., None])
    if f.body is not BLACK and not f.cloth:    # 缝里面也是同色的塑料，只是落在阴影里：取旁边按键的颜色压暗，越靠后越暗。喷漆的几款里面没喷，更暗
        near = gaussian_filter(buttons.astype(np.float32), 1.2 * K)[..., None]
        tint = gaussian_filter(v.rgb * buttons[..., None], (1.2 * K, 1.2 * K, 0)) / np.maximum(near, 1e-3) * (.45 if fitted else 1)
        v.put(body & ~buttons & ~hull & ((np.abs(x) > 6) | (y > 58)), tint * (.36 - .35 * np.clip(gap, 0, .42))[..., None])
        v.put(((np.abs(x) < 1) & ~buttons & (y < 60)) * np.clip((y - 36) / 5, 0, 1), tint * .285)
    # 滚轮槽
    v.put(slot & ~buttons, lin('050506'))
    if f.cloth:
        v.put(slot & ~buttons & (y < 15.4), lin('181B20'))
        lip = np.exp(-((distance_transform_edt(~slot) / K - .4) / .3) ** 2) * np.clip((y - 33) / 3, 0, 1) * buttons
        v.put(lip * .7, lin('4A505A'))
    v.put(nose, shell(v.normal(crown * .62 - bevel(depth(nose), .5)), f.body) * .93)
    wheel(v, 205, 339.5, *f.wheel)
    led = v.mask(rounded([(*p2(a, b), 3 / MM) for a, b in [(686, 144.3), (709, 144.3), (709, 151.3), (686, 151.3)]]))
    halo = gaussian_filter(led.astype(np.float32), .9 * K) * nose
    v.rgb += (halo * (.55 if f.led is LED else .2))[..., None] * f.led
    v.put(led, f.led * 1.15 + .02)
    if f.logo:
        logo = [chaikin([p2(600 + a / 6, 790 + b / 6) for a, b in s]) for s in SNAKES]
        ink = gaussian_filter(v.stroke(logo, .27), .05 * K)
        shine = np.exp(-((x - 4) / 9) ** 2 - ((y - 100.5) / 8) ** 2)[..., None] if f.cloth else 1     # 碳纤维款的标志右上亮、左下暗
        v.put(ink * f.logo[1], lin(f.logo[0]) * shine)
    if f.body is BLACK:
        v.outline(solid)
    elif f.cloth:
        v.outline(solid, .4 * f.body.color, .25)
    v.a = solid.astype(np.float32)
    v.save(out / f'top-{name}.png', solid)
    if name == 'white':                            # 每个键的形状，界面上用来着色
        keys = {'left': left, 'right': right, 'wheel': slot & ~buttons & (y > 16), 'front': sides[0], 'back': sides[1]}
        for name, m in keys.items():
            stencil(v, m, out / f'key-{name}.png')
        near = distance_transform_edt(~(sides[0] | sides[1])) / K
        rim = np.where(y > 107.4, .8, .3)          # 尾端两角没有图案，多让一点，免得把产品图的金色背景带进来
        stencil(v, buttons | hull & (y > 60.2) & (near > .26) & (edge > rim), out / 'print.png')    # 联名款的图案能印到的地方


FRONT = [  # 底板前缘的右半边，照实物照片量的；最后一个数是圆角，很大的只是把折线抹顺
    (0, 12.45, 0), (4.5, 12.7, 60), (8.95, 13.45, .3), (8.95, 8.2, .8), (12.5, 8.75, 60), (15, 9.5, 60), (17.5, 10.4, 60), (20, 11.45, 60), (22.5, 12.7, 60),
    (25, 14.05, 60), (27.5, 15.7, 60), (30.6, 17.55, .6)]
FOOT = [  # 前脚贴的右半边
    (0, 14.05, 0), (4.5, 14.3, 60), (9.0, 15.55, 1.15), (10.7, 12.05, 60), (12.1, 10.7, 60), (14.4, 10.8, 60), (17.5, 12.0, 60), (21.5, 13.95, 60), (25.6, 16.35, 4.5),
    (26.45, 21.95, 60), (25.5, 39.2, 6), (0, 39.2, 0)]
HEEL = [(21.3, 99.05), (23.7, 99.5), (25.3, 100.9), (26.2, 103.6), (25.9, 107.2), (24.3, 111.2), (21.4, 115.2), (17, 119.1), (11.5, 122.2), (5.8, 124.1), (1.5, 124.6)]     # 后脚贴
FLAT = [(28.3, 6), (28.1, 14.5), (27.8, 22), (27.2, 32), (26.3, 45), (26.0, 53), (26.4, 63), (27.6, 75), (28.9, 86), (29.2, 94), (28.4, 101.5), (26.5, 107.5),
        (23.5, 113.8), (18.8, 118.8), (12.4, 122.8), (6.4, 125.0), (2, 125.6)]     # 底板中间平的部分，外面是斜边


def under(name, out):
    f = FINISHES[name]
    if f.body is SILVER:
        f = f._replace(body=SATIN)
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    black = f.base is BLACK
    dark = lin('3A3C41' if f.body is WHITE else '060708')
    line = lin('050506') if black else lin('A3A6AC')
    body = v.mask(mirror(RIM))
    right = v.mask(plate())
    buttons = right | right[:, ::-1]
    sides = [v.mask(rounded([(*p2(a, b), r / MM) for a, b, r in s]) * [-1, 1]) for s in SIDE]   # 翻过来看，侧键在右边
    nose = v.mask(rounded([(-3.9, 3.2, .5), (0, 2.9, 8), (3.9, 3.2, .5), (3.9, 14, 0), (-3.9, 14, 0)]), mirror([(0, 6), (5.4, 6), (7.6, 14), (0, 14)]))
    lip = v.mask(mirror(rounded([(0, 7.8, 0), (4.5, 8.1, 9), (6.6, 9.5, .4), (4.7, 10.1, 3), (0, 9.8, 0)])))
    solid = body | buttons | sides[0] | sides[1] | nose | lip
    v.put(solid, dark)
    for s in sides:
        d = depth(s)
        v.put(s, shell(v.normal(1.6 * np.sqrt(np.clip(d / 1.1, 0, 1)) - .35 * x), f.side) * .8)
    # 主键在前端露出一条唇，后面是往回收的斜面，中间的缺口两侧也是斜面
    v.put(buttons, shell(v.normal(-bevel(depth(buttons), .5)), f.body) * .78)
    wall = v.mask(mirror([(4.9, 1.4), (27.3, 9.2), (28, 7.5), (33, 7.5), (33, 26), (8.95, 26), (8.95, 8.9)]))
    v.put((distance_transform_edt(~wall) / K < .28) & solid, dark)
    v.put(wall & solid, shell(v.normal((-.6 * y).astype(np.float32)), f.body) * .55)
    cheek = v.mask(mirror([(4.9, 1.4), (8.95, 8.9), (8.95, 14), (4.9, 14)])) & solid
    v.put(cheek, shell(v.normal(.6 * np.abs(x)), f.body) * .45)
    v.put(nose, dark)
    d = depth(nose)
    v.put((d > .3) & (y < 7.5), shell(v.normal(-bevel(d, .9)), f.body) * .45)
    v.put(lip, shell(v.normal(-bevel(depth(lip), .9)), f.body) * .84)
    # 底板：最外一圈是机身，往里一道缝，再是斜边和平面
    ring = RIM[RIM[:, 1] > 17.6]
    ring = np.column_stack([ring[:, 0] * (1 - .6 / 32), np.where(ring[:, 1] > 90, 90 + (ring[:, 1] - 90) * (1 - .6 / 37), ring[:, 1])])
    outer = v.mask(mirror(np.vstack([rounded([*FRONT, (*ring[0], 0)]), ring])))
    v.put(body & ~outer & (y > 17.4), shell(v.normal(-bevel(depth(body), 2.2)), f.body) * .86)
    d = depth(outer)
    v.put(outer, dark if black else line)
    flat = spline(mirror(FLAT), 9000)
    m = (d > 0) & ~v.mask(flat)
    slope = np.zeros_like(d)
    slope[m] = cKDTree(flat).query(np.stack([x[m], y[m]], 1))[0]      # 直接量到折线的距离，免得斜边上出横纹
    shade = (1 - .12 * y / 127) * (1 - (0 if black else .12) * np.clip(slope / .3, 0, 1))
    v.put(d > .16, shell(v.normal(-.5 * slope - bevel(d, .9), .1), f.base) * shade[..., None])
    # 脚贴：比底板高出一点
    far = np.hypot(x, y - SENSOR)
    for m in (v.mask(mirror(rounded(FOOT))), v.mask(spline(mirror(HEEL))), (far < 7.5) & (far > 4.3)):
        rim = distance_transform_edt(~m) / K
        v.put(np.exp(-(rim / .24) ** 4) * ~m, line)
        n = v.normal(-bevel(depth(m), .5), .1)
        v.put(m, (lin('C0C2C6' if f.base is WHITE else 'C9CBD0') * (.90 + .10 * n[..., 1:2] * -1 + .10 * (1 - y / 127)[..., None])))
    # 传感器窗口：上半是镜头，下半是一块深色的盖子
    v.put(far < 4.15, shell(v.normal(-bevel(np.maximum(4.15 - far, 0), .4)), f.base) * .94)
    lens = v.mask(rounded([(a, b + SENSOR, r) for a, b, r in ((-2.08, -3.05, 2.08), (2.08, -3.05, 2.08), (2.08, 2.4, .15), (-2.08, 2.4, .15))]))
    v.put(lens, lin('363B45' if black else '24272D'))
    eye = np.hypot(x, y - SENSOR + 1.2)
    v.put(lens & (eye < 1.25), lin('4A4F59'))
    v.put(lens & (eye < 1.1), lin('08090B'))
    v.put(np.exp(-((x - .4) ** 2 + (y - SENSOR + 1.5) ** 2) / .08) * .7, lin('A9B1BD'))
    v.put(lens & (y > SENSOR - .1), lin('0C0D12'))
    # 电源/DPI 键，外面一圈浅槽
    pill = lambda g: v.mask(rounded([(a * (2.33 + g) + DPI_KEY[0], b * (3.12 + g) + DPI_KEY[1], 2.2 + g) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))]))
    well, cap = pill(1.15), pill(0)
    dish = shell(v.normal(-.15 * np.minimum(depth(well), 1.1), .2), f.base) * (.5 if black else .8)
    v.put(gaussian_filter(well.astype(np.float32), .12 * K), dish)
    v.put(pill(.12), dark if black else line * .6)
    mesh = (1.9 if black else .97) * (1 + (.35 if black else .035) * np.cos(x * 6.5) * np.cos(y * 6.5))      # 键面上的菱形网纹
    v.put(cap, shell(v.normal(-bevel(depth(cap), .9)), f.base) * mesh[..., None])
    # 字
    ink = lin('54585F') if black else lin('B4B7BD' if f.base is WHITE else '808388')
    for text in (('RΛZΞR', 1.7, -13.1, 45.1, .94), ('TM', .65, -1.6, 44.05, .17), ('VIPER', 2.9, -12.85, 49.2, .19), ('V4', 1.7, -.65, 48, .05),
                 ('PRO', 2.9, 3.5, 49.2, .2), ('POWER/DPI', 1.35, -21.4, SENSOR + 7.2)):
        v.put(label(v, *text), ink)
    v.put(marks(v) * .34, ink)
    if f.body is BLACK:
        v.outline(solid)
    v.a = solid.astype(np.float32)
    v.save(out / f'under-{name}.png', solid)
    if name == 'white':
        stencil(v, cap, out / 'key-dpi.png')


DPI_KEY = (-16.3, SENSOR)


def label(v, text, cap, x, y, gap=0):
    """字高 `cap`，从 x 起笔，底边在 y，字距多加 `gap`"""
    im = Image.new('L', (v.w, v.h))
    f = ImageFont.truetype('C:/Windows/Fonts/bahnschrift.ttf', cap * K / .713)
    f.set_variation_by_axes([350 if cap > 1.6 else 480, 100])
    d = ImageDraw.Draw(im)
    for c in text:
        d.text(v.px([(x, y)])[0], c, 255, f, 'ls')
        x += f.getlength(c) / K + gap
    return np.asarray(im, np.float32) / 255


def marks(v):
    """认证标志和型号小字，看不清的字只画竖纹"""
    arc = lambda x, r, a, b, y=84.6: [(x + r * np.cos(t), y + r * np.sin(t)) for t in np.radians(np.linspace(a, b, 40))]
    bold = [arc(-17.9, 2.1, 90, 270), arc(-13.5, 2.1, 90, 270), [(-15.5, 84.6), (-13.8, 84.6)],                     # CE
            [(-11.2, 86.7), (-11.2, 82.5), (-9.4, 82.5)], [(-11.2, 84.6), (-10, 84.6)], arc(-7.6, 2.1, 40, 320), arc(-7.6, 1.1, 45, 315)]   # FCC
    fine = [[(-25.5, 86.8), (-21.6, 82.4)], [(-25.3, 82.4), (-21.4, 86.8)], [(-25, 82.8), (-22, 82.8), (-22.4, 86.3), (-24.5, 86.3), (-25, 82.8)],  # 垃圾桶打叉
            rounded([(4.7, 86.8, 0), (1.3, 86.8, .7), (4.7, 81.6, .7), (8.1, 86.8, .7), (4.7, 86.8, 0)]), arc(4.7, 1.15, 60, 330, 84.9), [(4.1, 84.8), (4.6, 85.4), (5.8, 84)],  # 三角打勾
            [(-2, 88.8), (-3.9, 88.8), (-3.9, 91.2), (-2, 91.2)], arc(-2.3, .7, 60, 300, 90), arc(-2.5, 1.35, 0, 360, 93.6), [(-3.3, 93.6), (-1.7, 93.6)],
            [(-12.8, 95.7), (-11.3, 95.7)], [(-12.8, 96.2), (-11.3, 96.2)]]
    blur = [[(x + t, y - .85), (x + t, y)] for x0, n, y in ((-18.8, 5, 91.6), (-9.2, 3, 91.6), (-15.9, 9, 93.2), (-21.4, 14, 94.8), (-20.6, 5, 96.4), (-10.5, 4, 96.4), (-3.1, 6, 96.4))
            for x in x0 + 7 / 6 * np.arange(n) for t in (0, 1 / 3, 2 / 3)]       # 每个字三竖
    m = np.maximum.reduce([v.stroke(bold, .48), v.stroke(fine, .24), v.stroke(blur, .18) * .55, v.stroke([arc(-1.7, 2.05, 185, 315), arc(-1.7, 2.05, 5, 143)], .75),
                           v.mask([(-25.4, 87.9), (-21.3, 87.9), (-21.3, 88.8), (-25.4, 88.8)], [(-4.35, 84.5), (-3.15, 84.5), (-3.75, 85.3)], [(-.25, 84.7), (.95, 84.7), (.35, 83.9)])])      # 圆圈 10 的粗圈和箭头
    for text in (('10', 2, -2.75, 85.6), ('Model No.', .8, -25.1, 91.6, .04), ('RZ01-', .8, -12.6, 91.6, .12), ('Gaming Mouse', .8, -25.1, 93.2, .09), ('P/No.', .8, -25.1, 94.8, .08),
                 ('Rating', .8, -25.1, 96.4, .08), ('5V', .8, -14.6, 96.4), ('R-R-RA', .8, -1.4, 89.7, .1), ('RZ01', .8, -1.4, 91, .1)):
        m = np.maximum(m, label(v, *text))
    return m


def weave(n, x, y, w=1.49, h=1.8615):
    """碳纤维斜纹布：横丝竖丝各压两格，每往下一行右移一格。常数是把官方图逐格分类后拟合的。
    左右各一条长灯，前面强后面弱；横丝中间拱起，两头朝向不同，所以一头暗一头亮。"""
    u, t = x / w - 1.13, y / h - .55
    row, col = np.floor(t), np.floor(u)
    weft = (col - row) % 4 < 2
    q = np.where(weft, (u - row) % 4, (t - col + 3) % 4) - 1                  # 在这一段丝上的位置，-1 到 1
    calm = 1 - .65 * np.exp(-((np.abs(x) - 27) / 8) ** 2 - ((y - 50) / 9) ** 2)     # 主键外侧下角迎着灯，几乎看不出格子
    s = np.hypot(n[..., 0] / n[..., 2] + .045 * q * weft * calm, .02)                # 表面往左右歪多少，取绝对值，中线处抹圆，免得有断缝
    lamp = .116 * np.exp(-((s - .28 - .0022 * (y - 33)) / .138) ** 2 - ((y - 33) / 33) ** 2)
    lamp += .0035 * np.exp(-((s - .29) / .08) ** 2) * np.interp(y, (98, 116), (1, 0))     # 尾部两侧还剩一点光
    base = np.where(weft, np.interp(y, (48, 75), (.0022, .0103)), .016) * np.interp(y, (100, 122), (1, .8))
    tilt = np.interp(y, (20, 42, 68, 88, 127), (-.21, -.02, .50, 0, .26)) * np.clip(np.abs(x) / 16, .2, 1)    # 竖丝两头的明暗差
    noise = np.random.default_rng(3).normal(0, 1, x.shape).astype(np.float32)
    hair = np.where(weft, gaussian_filter(noise, (.05 * K, .7 * K)), gaussian_filter(noise, (.7 * K, .05 * K))) * K * .7
    light = (base + lamp) * np.where(weft, 1, np.exp(tilt * q - np.interp(y, (62, 80), (.16, .04)) * q * q)) * (1 + np.interp(y, (70, 95), (.08, .035)) * calm * hair)
    return light[..., None] * np.stack([.84 + .6 * light, np.full_like(light, 1.01), np.maximum(1.36 - 2.4 * light, 1.2)], -1)      # 越暗越蓝


def wheel(v, y0, y1, bright, edge, spot=(-.22, .5), deep=1):
    """齿纹滚轮，两侧各一圈亮边"""
    (_, a), (_, b) = p2(0, y0), p2(0, y1)
    c, r = (a + b) / 2, (b - a) / 2
    t = np.clip((v.y - c) / r, -1, 1)
    ang = np.arcsin(t)
    tread = (np.abs(v.x) < 22.5 / MM) & (np.abs(v.y - c) < r)
    rib = np.abs(np.sin(ang * 21))
    lum = (.010 + .052 * np.exp(-((t - spot[0]) / spot[1]) ** 2)) * (.22 + .78 * rib ** .7) ** deep + .004 / deep
    lum = lum * (1 - .5 * (np.abs(v.x) * MM / 22.5) ** 6)
    v.put(tread, lum[..., None] * bright * np.array([.98, 1, 1.05]))
    for s in (-1, 1):
        rim = (np.abs(v.x * s - 25 / MM) < 2.1 / MM) & (np.abs(v.y - c) < r * .975)
        k = .10 + .62 * np.exp(-((t + .15) / .62) ** 2)
        v.put(rim, k[..., None] * edge)


def stencil(v, m, path):
    a = m.astype(np.float32)
    h, w = v.h // SUPER, v.w // SUPER
    a = a[:h * SUPER, :w * SUPER].reshape(h, SUPER, w, SUPER).mean((1, 3))
    im = np.full((h, w, 4), 255, np.uint8)
    im[..., 3] = np.round(a * 255)
    Image.fromarray(im, 'RGBA').save(path, optimize=True)


if __name__ == '__main__':
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    pick = sys.argv[2:]
    for side in (top, under):
        for name in FINISHES:
            if side is under and name == 'carbon':     # 碳纤维款的底面就是黑色款
                continue
            if not pick or f'{side.__name__}-{name}' in pick:
                side(name, out)
