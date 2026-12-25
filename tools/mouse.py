"""离线渲染 Viper V4 Pro 的产品图：按外形尺寸建高度场，再打光。
用法：python tools/mouse.py panel/ui/img [top-white under-black …]，需要 numpy、scipy、pillow。
单位都是毫米。俯视图 x 以中线为 0、向右，y 从主键前端往后。"""
import os
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.interpolate import PchipInterpolator, splev, splprep
from scipy.ndimage import distance_transform_edt, gaussian_filter, map_coordinates

OUT, SUPER = 6, int(os.environ.get('SUPER', 3))           # 成图每毫米像素数；超采样倍数
K = OUT * SUPER
PAD = 12                    # 四周留给阴影的毫米数
WHITE, BLACK = 'white', 'black'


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


def shell(n, finish, up=(-.30, -.52)):
    """外壳：漫反射加几盏大柔光箱。`up` 是主光在画面里的方向。"""
    lx, ly = up
    key = n @ unit(lx, ly, .95).astype(np.float32)
    rim = lambda x, y, z, e: np.maximum(n @ unit(x, y, z + 1).astype(np.float32), 0) ** e
    if finish == WHITE:
        base = .34 + .60 * np.clip(key * .5 + .5, 0, 1) ** 1.7
        glow = .16 * rim(lx, ly, .8, 26) + .05 * rim(-lx * 2.6, ly, .35, 18)
        tint = np.array([.965, .975, 1.0])
        return (base * .93 + glow)[..., None] * tint
    base = .0065 + .017 * np.clip(key * .5 + .5, 0, 1) ** 2
    glow = .060 * rim(lx * 1.5, ly * 1.3, .72, 30) + .030 * rim(-lx * 3.4, ly * .6, .30, 26) + .012 * rim(0, .9, .35, 20)
    return (base + glow)[..., None] * np.array([.96, .98, 1.06])


LED = lin('2BE51E')
PTFE = {WHITE: lin('C9CBD0'), BLACK: lin('8E9197')}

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
SENSOR = 57.7
SIDE = [  # 俯视图左侧露出的两个侧键，前一个在先；最后一个数是圆角
    [(483, 388, 1), (475, 388, 7), (468, 402, 12), (468.3, 460, 60), (469.4, 509, 6), (473, 515.5, 3), (483.5, 515.5, 2), (483.5, 460, 60)],
    [(483.5, 535, 1), (473, 534.5, 5), (467.3, 547, 10), (465.4, 600, 80), (465.6, 646, 14), (486, 670.5, 3), (487.5, 668, 2), (485, 600, 80)],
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
    q = [(733 / 1, 80, 3), (898.5, 137.5, 2.5), (901.5, 230, 60), (901.5, 330, 90), (897, 430, 90), (892, 525, 30), (700, 525, 2), (700, 341, 1.5), (733, 341, 13)]
    pts = np.array([(*p2(x, y), r / MM) for x, y, r in q])
    poly = rounded(pts)
    if g:
        c = poly.mean(0)
        d = poly - c
        poly = c + d * (1 + g / np.abs(d).max(0))
    return poly


def top(finish, out):
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    dark = lin('08090A') if finish == BLACK else lin('17181A')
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
    z = CROWN(y) * (1 - np.minimum(u, 1.02) ** 3.0 * .93).clip(.004) ** .62
    z = gaussian_filter(z.astype(np.float32), .5 * K)

    v.put(solid, dark)
    # 机身，主键外面露出一条缝
    gap = distance_transform_edt(~buttons) / K
    hull = body & (gap > np.where(y > 58, .30, .42)) & ~((np.abs(x) < 4.9) & (y < 36)) & ~((y < 60) & (np.abs(x) < 25))
    d = depth(hull)
    n = v.normal(z - bevel(d, .45) * (gap < 2))
    light = shell(n, finish) * (1 - .34 * np.exp(-gap / .55) * (gap < 6))[..., None]
    edge = depth(body | sides[0] | sides[1])
    light *= (.72 + .28 * np.clip(edge / 1.6, 0, 1))[..., None]
    v.put(hull, light)
    for s in sides:                            # 侧键，和机身之间留一条缝
        v.put((distance_transform_edt(~s) / K < .26) & body, dark)
        zz = 1.5 * np.sqrt(np.clip(depth(s) / 1.2, 0, 1)) + .55 * x
        v.put(s, shell(v.normal(zz), finish) * .96)
    # 主键：比机身平一些，前半段有一道浅指槽
    flat = CROWN(y) * (1 - (np.abs(x) / 37) ** 2.6).clip(.01) ** .8
    flat -= .75 * np.exp(-((np.abs(x) - 15.5) / 7.5) ** 2) * np.clip(1 - y / 62, 0, 1)
    for m in (left, right):
        d = depth(m)
        n = v.normal(flat - bevel(d, .55))
        near = np.exp(-np.clip(np.abs(x) - 4.8, 0, 9) / 2.2) * np.clip((y - 8) / 14, 0, 1) * np.clip((40 - y) / 6, 0, 1)
        v.put(m, shell(n, finish) * (1 - .13 * near)[..., None])
    # 滚轮槽
    v.put(slot & ~buttons, lin('050506'))
    v.put(nose, shell(v.normal(CROWN(y) * .62 - bevel(depth(nose), .5)), finish) * .93)
    wheel(v, 205, 339.5)
    led = v.mask(rounded([(*p2(a, b), 3 / MM) for a, b in [(686, 144.3), (709, 144.3), (709, 151.3), (686, 151.3)]]))
    halo = gaussian_filter(led.astype(np.float32), .9 * K) * nose
    v.rgb += (halo * .55)[..., None] * LED
    v.put(led, LED * 1.15 + .02)
    # 标志
    logo = [chaikin([p2(600 + a / 6, 790 + b / 6) for a, b in s]) for s in SNAKES]
    ink = gaussian_filter(v.stroke(logo, .27), .05 * K)
    v.put(ink * (.88 if finish == WHITE else .80), lin('26282B') if finish == WHITE else lin('6B6F76'))
    v.a = solid.astype(np.float32)
    v.save(out / f'top-{finish}.png', solid)
    if finish == WHITE:                        # 每个键的形状，界面上用来着色
        keys = {'left': left, 'right': right, 'wheel': slot & ~buttons & (y > 16), 'front': sides[0], 'back': sides[1]}
        for name, m in keys.items():
            stencil(v, m, out / f'key-{name}.png')


def under(finish, out):
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    dark = lin('060708') if finish == BLACK else lin('3A3C41')
    line = lin('050506') if finish == BLACK else lin('8C9097')
    body = v.mask(mirror(RIM))
    right = v.mask(plate())
    buttons = right | right[:, ::-1]
    sides = [v.mask(rounded([(*p2(a, b), r / MM) for a, b, r in s]) * [-1, 1]) for s in SIDE]   # 翻过来看，侧键在右边
    nose = v.mask(rounded([(-3.9, 3.2, .5), (0, 2.9, 8), (3.9, 3.2, .5), (3.9, 16, 0), (-3.9, 16, 0)]))
    solid = body | buttons | sides[0] | sides[1] | nose
    v.put(solid, dark)
    for s in sides:
        d = depth(s)
        v.put(s, shell(v.normal(1.6 * np.sqrt(np.clip(d / 1.1, 0, 1)) - .35 * x), finish) * .8)
    # 主键在前端露出一条唇，后面是往回收的斜面
    v.put(buttons, shell(v.normal(-bevel(depth(buttons), .5)), finish) * .78)
    wall = v.mask(mirror(rounded([(5.0, 1.5, .4), (27.6, 9.3, .6), (28.2, 24, 0), (0, 24, 0), (0, 3.4, 0), (5.0, 3.4, 0)])))
    v.put((distance_transform_edt(~wall) / K < .28) & solid, dark)
    v.put(wall & solid, shell(v.normal((-.6 * y).astype(np.float32)), finish) * .80)
    v.put(nose & (y < 12), dark)
    v.put(nose & (y < 12) & (np.abs(x) < 3.6), shell(v.normal(-bevel(depth(nose), .6)), finish) * .84)
    # 底板：最外一圈是机身，往里一道缝，再是斜边和平面
    ring = RIM[RIM[:, 1] > 26]
    ring = np.column_stack([ring[:, 0] * (1 - .9 / 32), np.where(ring[:, 1] > 90, 90 + (ring[:, 1] - 90) * (1 - .9 / 37), ring[:, 1])])
    front = rounded([(0, 11.6, 0), (8.8, 11.6, 1.2), (10.4, 7.0, 1.6), (28.7, 14.6, 2.6), (*ring[0], 0)])
    outer = v.mask(mirror(np.vstack([front, ring])))
    v.put(body & ~outer & ~wall & ~nose, shell(v.normal(-bevel(depth(body), 2.2)), finish) * .86)
    d = depth(outer)
    v.put(outer, dark if finish == BLACK else line)
    plate_ = d > .16
    slope = np.clip(d - .16, 0, 3.4)
    v.put(plate_, shell(v.normal((slope * .55 - .55 * np.clip(slope - 2.9, 0, 1) ** 2).astype(np.float32), .25), finish) * (1.0 - .12 * y / 127)[..., None])
    # 充电口
    port = v.mask(rounded([(-6.0, 7.4, 1.3), (6.0, 7.4, 1.3), (6.0, 11.3, 1.0), (-6.0, 11.3, 1.0)])) & ~outer
    v.put(port, dark)
    # 脚贴：比底板高出一点
    front = v.mask(mirror(rounded([(0, 13.2, 0), (7.4, 13.2, 1.4), (11.6, 9.4, 2.4), (24.4, 16.6, 4.5), (24.4, 36, 4.2), (0, 36, 0)])))
    arc = [(a, 95.4 + 27 * np.sqrt(max(1 - (a / 27.6) ** 2.15, 0))) for a in np.linspace(0, 26.6, 60)]
    rear = v.mask(mirror(np.vstack([arc, rounded([(*arc[-1], 0), (26.4, 95.4, 4.2), (0, 95.0, 0)])])))
    far = np.hypot(x, y - SENSOR)
    disc = (far < 7.4) & (far > 4.1)
    for m in (front, rear, disc):
        rim = distance_transform_edt(~m) / K
        v.put(np.exp(-(rim / .34) ** 4) * ~m, line * .8)
        d = depth(m)
        n = v.normal(-bevel(d, .5), .1)
        v.put(m, (PTFE[finish] * (.90 + .10 * n[..., 1:2] * -1 + .10 * (1 - y / 127)[..., None])))
    # 传感器窗口
    v.put(far < 3.95, shell(v.normal(-bevel(np.maximum(3.95 - far, 0), .7)), finish) * .86)
    lens = v.mask(rounded([(-2.2, 55.2, 2.1), (2.2, 55.2, 2.1), (2.2, 60.2, .4), (-2.2, 60.2, .4)]))
    v.put(lens, lin('0A0B0D'))
    v.put(np.exp(-((x + .1) ** 2 + (y - 57.5) ** 2) / 1.7) * .55 * lens, lin('4C525C'))
    v.put(np.exp(-((x + .6) ** 2 + (y - 56.9) ** 2) / .10) * .9 * lens, lin('C6CCD6'))
    # 电源/DPI 键
    pill = lambda g: v.mask(rounded([(a * (2.4 + g) + DPI_KEY[0], b * (3.1 + g) + DPI_KEY[1], 2.0 + g) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))]))
    well, cap = pill(.55), pill(0)
    v.put(well, dark if finish == BLACK else lin('9A9DA3'))
    hatch = .12 * np.maximum(np.sin((x - y) * 7), 0)
    v.put(cap, shell(v.normal(-bevel(depth(cap), .9) + hatch, .06), finish) * .97)
    # 字
    ink = lin('54585F') if finish == BLACK else lin('9EA2A9')
    for text, size, at in (('VIPER V4 PRO', 4.3, (0, 46.6)), ('POWER/DPI', 1.75, (DPI_KEY[0], 64.2))):
        v.put(label(v, text, size, at), ink)
    v.a = solid.astype(np.float32)
    v.save(out / f'under-{finish}.png', solid)
    if finish == WHITE:
        stencil(v, cap, out / 'key-dpi.png')


DPI_KEY = (-16.3, SENSOR)


def label(v, text, size, at):
    im = Image.new('L', (v.w, v.h))
    f = ImageFont.truetype('C:/Windows/Fonts/bahnschrift.ttf', round(size * K))
    ImageDraw.Draw(im).text(v.px([at])[0], text, 255, f, 'mm')
    return np.asarray(im, np.float32) / 255


def wheel(v, y0, y1):
    """黑色齿纹滚轮，两侧各一圈亮边"""
    (_, a), (_, b) = p2(0, y0), p2(0, y1)
    c, r = (a + b) / 2, (b - a) / 2
    t = np.clip((v.y - c) / r, -1, 1)
    ang = np.arcsin(t)
    tread = (np.abs(v.x) < 22.5 / MM) & (np.abs(v.y - c) < r)
    rib = np.abs(np.sin(ang * 21))
    lum = (.010 + .052 * np.exp(-((t + .22) / .5) ** 2)) * (.22 + .78 * rib ** .7) + .004
    lum = lum * (1 - .5 * (np.abs(v.x) * MM / 22.5) ** 6)
    v.put(tread, lum[..., None] * np.array([.98, 1, 1.05]))
    for s in (-1, 1):
        rim = (np.abs(v.x * s - 25 / MM) < 2.1 / MM) & (np.abs(v.y - c) < r * .975)
        k = .10 + .62 * np.exp(-((t + .15) / .62) ** 2)
        v.put(rim, k[..., None] * np.array([.95, .98, 1.0]))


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
    for name in ('top', 'under'):
        for finish in (WHITE, BLACK):
            if not pick or f'{name}-{finish}' in pick:
                globals()[name](finish, out)
