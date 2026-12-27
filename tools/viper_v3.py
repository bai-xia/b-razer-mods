"""离线渲染 Viper V3 Pro 的产品图，做法和单位同 mouse.py，这里只放这款自己的尺寸和部件。
用法：python tools/viper_v3.py panel/ui/img/viper-v3 [top-white under-black …]
联名款只画机身底色和部件颜色，图案有版权。"""
import sys
from pathlib import Path
from typing import NamedTuple
import numpy as np
from scipy.interpolate import CubicSpline, PchipInterpolator
from scipy.ndimage import distance_transform_edt, gaussian_filter
from scipy.spatial import cKDTree
from mouse import COOL, K, LED, Paint, View, chaikin, depth, label, lin, mirror, pair, rounded, shell, spline, stencil

# 三组灯都是对着官方渲染图拟合的：哑光漆（黑色和联名款通用）、白、电竞绿
SATIN = (.004, *pair(.301, (.345, -.298, .89), 107), *pair(.0154, (.266, .103, .958), 97), (.0208, (0, -.46, .888), 136), (.012, (0, .25, .968), 60))
MILK = (.511, *pair(1.10, (.368, -.39, .844), 35.5), *pair(.201, (.097, -.041, .994), 45.4), *pair(.147, (.379, .107, .919), 54))
LIME = (.075, (.332, (.07, -.27, .96), 41), (.519, (-.241, -.313, .919), 28), (.066, (-.462, -.165, .871), 1.5))


class Coat(NamedTuple):
    base: np.ndarray                    # 不随灯变的底色，加上 paint 照出来的光泽
    paint: Paint
    peak: np.ndarray                    # 哑光漆的高光最亮到多少


def coat(base, tint, lights=SATIN, peak=None):
    return Coat(np.array(base), Paint(np.array(tint), None, lights), .108 * np.array(tint) if peak is None else np.array(peak))


BLACK = coat([.0112, .0117, .0132], [.93, .98, 1.10])
WHITE = coat([0, 0, 0], COOL * 1.05, MILK)
GENGAR = coat([.005, .002, .032], [1.10, 1.01, 1.59])


class Finish(NamedTuple):
    body: Coat
    side: Coat = BLACK                  # 侧键
    base: Coat = BLACK                  # 底板
    logo: tuple = None                  # 尾部标志的颜色和浓度，联名款没有
    led: np.ndarray = lin('F4F6FA')
    rim: tuple = (.02, .021, .024)      # 滚轮两侧
    cheek: str = '050607'               # 指示灯两边的凹槽，照官方图取的色
    tread: tuple = (.94, 1, 1.13)       # 滚轮胎面


FINISHES = {
    'black': Finish(BLACK, logo=('6B6F76', .80), led=LED),
    'white': Finish(WHITE, WHITE, WHITE, ('17181A', .95), LED, COOL),
    'green': Finish(coat([.008, 0, .0003], [.002, 1, .001], LIME), logo=('021A04', .9), cheek='093D01'),
    'gengar': Finish(GENGAR, GENGAR, GENGAR, led=LED, rim=(.018, .013, .045), tread=(.42, .34, 1.3)),
    'sentinels': Finish(coat([.052, -.002, -.002], [6.59, .85, 1.15]), cheek='47090E'),
    'faker': Finish(coat([.79, 0, .002], [1.2, .77, .9]), cheek='7A0B08'),
    'pikachu': Finish(coat([.443, .228, -.013], [33, 21, 1.42], peak=[.55, .56, .11]), cheek='CC9703'),
    'cs2': Finish(coat([.17, .115, .035], [9, 8.3, 6.6]), coat(lin('5E1020') * .8, [2.6, .9, 1.1]), cheek='452D01'),
    'eva': Finish(coat([.066, -.009, -.009], [5.3, 1, .95]), cheek='500100'),
}

# ---- 尺寸，左右对称的只写右半边；最后一个数是圆角，很大的只是把折线抹顺 ----
RIM = [(27.72, 9.95, 0), (27.62, 8.9, 60), (27.75, 8.35, .5), (28.3, 8.22, .5), (29, 8.66, 6), (30, 9.6, 6), (30.66, 11, 9), (30.86, 12, 30), (31.03, 14.5, 60),
       (31.13, 18, 60), (31.14, 23, 60), (30.82, 32, 90), (30.38, 40, 90), (30.06, 48, 90), (29.93, 55, 90), (30.07, 62, 90), (30.44, 68, 90), (30.98, 76, 90)]
TAIL = [(31.27, 80), (31.53, 84), (31.77, 88), (31.9, 92), (31.86, 95), (31.33, 100), (30.5, 104), (29.17, 108), (27.26, 112), (24.47, 116), (20.4, 120),
        (17.67, 122), (13.98, 124), (11.69, 125), (8.52, 126), (5.2, 126.7), (2, 127.06)]
EDGE = np.vstack([rounded(RIM)[:-1], spline([(30.98, 76), *TAIL, *np.array(TAIL[::-1]) * [-1, 1]], 1600)[:800]])
half = PchipInterpolator(*np.array([(y, x) for x, y, *_ in [(29.6, 9.2), *RIM[5:-1], *TAIL]]).T, extrapolate=True)
PLATE = [(4.83, -.3, .85), (8, .57, 60), (12, 1.84, 60), (15, 2.86, 60), (18, 3.94, 60), (22, 5.53, 60), (27.04, 7.55, .35), (27.25, 11, 60), (27.5, 18, 60), (27.6, 26, 60),
         (27.42, 36, 60), (27.15, 44, 60), (26.76, 52, 60), (26.5, 60.17, 5), (.26, 60.17, .3), (.26, 35.25, .3), (3.8, 35.15, 1), (4.7, 34.35, 1.2), (4.83, 32.4, 4)]
WELL = [(0, 5, 0), (4.95, 5.04, .3), (4.95, 9.5, 0), (27.7, 9.95, 0), (28, 14, 60), (28.2, 20, 60), (28.2, 27, 60), (27.95, 36, 60), (27.6, 44, 60), (27.1, 52, 60),
        (26.85, 60.67, 5), (0, 60.67, 0)]        # 按键四周凹下去的槽，外沿就是机身
NOSE = [(3.75, 3.62, .5), (0, 3.02, 40), (-3.75, 3.62, .5), (-3.75, 15.95, .6), (0, 15.6, 60), (3.75, 15.95, .6)]
SLOT = [(4.83, 15.75, 1.5), (0, 15.45, 60), (-4.83, 15.75, 1.5), (-4.83, 36, 0), (4.83, 36, 0)]     # 滚轮槽
SIDE = [  # 俯视图左侧露出的两个侧键，前一个在先
    [(-29.5, 41.95, .2), (-30.12, 41.95, .5), (-30.62, 43, 4), (-31.03, 44.3, 4), (-31.03, 47, 30), (-30.88, 53, 60), (-30.86, 58.35, .3), (-29.95, 58.95, .3), (-28.68, 58.95, .2),
     (-28.8, 55, 60), (-29.0, 50, 60), (-29.25, 45, 60)],
    [(-28.65, 61.95, .2), (-30.1, 61.95, .3), (-30.97, 62.5, .3), (-31.08, 67, 60), (-31.27, 72.5, 20), (-31.27, 75, 5), (-30.9, 76.6, 6), (-29.6, 78.9, 5), (-29.1, 79.35, .5),
     (-28.32, 79.35, .2), (-28.4, 77, 60), (-28.58, 70, 60)],
]
RIDGE = [  # 侧键外侧斜面和顶面之间的棱
    [(-30.05, 42), (-30.5, 43.3), (-30.38, 45), (-30.08, 50), (-29.92, 55), (-29.9, 58.95)],
    [(-29.75, 61.9), (-29.87, 62.8), (-29.85, 70), (-29.8, 77.6), (-29.1, 79.3)],
]
NOTCH = [  # 侧键前后两端露出的缝
    [(-29.75, 41.3), (-29.45, 42.1), (-30.05, 42.1)], [(-29.9, 58.8), (-28.68, 58.8), (-28.72, 59.35), (-28.95, 59.5), (-29.9, 59.5)],
    [(-29.95, 62.1), (-29.95, 61.25), (-28.85, 61.28), (-28.65, 61.5), (-28.65, 62.1)], [(-30.1, 78.2), (-29.5, 79.4), (-28.9, 79.88), (-28.5, 79.9), (-28.28, 79.5), (-28.28, 79)],
]
CREST = CubicSpline([-14, 4, 18, 34, 50, 62, 76, 92, 108, 120, 132], [-6.83, -.69, 4.18, 8.67, 12.60, 14.93, 17.05, 18.18, 17.75, 15.98, 12.58], bc_type='natural')     # 曲面起伏，和灯一起拟合的
SNAKES = [  # 尾部的标志，按官方白色款描的中心线，单位是 0.01 毫米；几张官方图的位置前后差两毫米，画的时候取中间
    [(-1075, 10491), (-1051, 10477), (-996, 10520), (-913, 10543), (-843, 10605), (-790, 10547), (-713, 10568), (-688, 10629), (-725, 10717), (-660, 10753), (-585, 10698),
     (-526, 10518), (-468, 10376), (-368, 10312), (-276, 10305), (-175, 10334), (-98, 10402), (-70, 10491), (19, 10534), (80, 10608), (89, 10678), (187, 10696), (264, 10757), (318, 10784)],
    [(-1074, 10488), (-1024, 10532), (-981, 10603), (-899, 10666), (-795, 10676), (-808, 10732), (-753, 10799), (-644, 10836), (-532, 10796), (-461, 10677), (-415, 10521),
     (-348, 10421), (-265, 10403), (-175, 10463), (-283, 10486), (-350, 10562), (-344, 10644), (-279, 10672), (-306, 10604), (-256, 10530), (-156, 10521), (-207, 10624),
     (-191, 10743), (-273, 10791), (-312, 10882), (-308, 10932), (-393, 10995), (-417, 11082), (-380, 11164), (-294, 11222), (-172, 11237), (4, 11209), (209, 11162), (325, 11181),
     (290, 11249), (190, 11252), (144, 11307), (183, 11359), (276, 11347), (246, 11418), (286, 11476), (262, 11530), (320, 11531), (316, 11473), (367, 11421), (364, 11344),
     (332, 11290), (403, 11253), (421, 11170), (357, 11100), (237, 11084), (63, 11110), (-97, 11146), (-243, 11142), (-297, 11092), (-277, 11015), (-217, 11066), (-115, 11091),
     (-21, 11061), (12, 11011), (-14, 10995), (-73, 11043), (-167, 11038), (-231, 10977), (-96, 10969), (19, 10901), (146, 10931), (306, 10874), (427, 10889), (557, 10840),
     (634, 10736), (605, 10622), (480, 10523), (331, 10414), (272, 10335), (327, 10269), (405, 10332), (480, 10360), (548, 10308), (510, 10217), (589, 10203), (652, 10127),
     (723, 10101), (706, 10063), (658, 10101), (556, 10109), (458, 10155), (414, 10228), (331, 10197), (224, 10231), (165, 10327), (205, 10432), (338, 10546), (475, 10646),
     (508, 10725), (463, 10782), (378, 10804), (408, 10740), (372, 10651), (279, 10605), (204, 10643), (289, 10654), (340, 10703), (335, 10763), (314, 10782)],
    [(-76, 10576), (-15, 10647), (-25, 10714), (-70, 10719), (-97, 10662), (-74, 10574)], [(-212, 10899), (-171, 10828), (-76, 10800), (-68, 10846), (-132, 10882), (-212, 10897)],
    [(49, 10777), (110, 10768), (225, 10833), (135, 10842), (58, 10819), (48, 10786)],
    [(455, 10278), (431, 10249), (424, 10219)], [(-769, 10636), (-785, 10661), (-805, 10686)], [(252, 11305), (299, 11303), (349, 11301)],
]


def skin(n, c):
    glow = shell(n, c.paint)
    if c.paint.lights is SATIN:                    # 哑光漆的高光到顶就不再变亮
        glow = glow / (1 + (glow / c.peak) ** 4) ** .25
    return c.base + np.minimum(glow, 1)


def lip(mask, h, r=.25):
    """边缘往下弯多少：比 mouse.py 的 bevel 平缓，这组灯很集中，边太陡会闪出断续的亮点"""
    return -h * np.exp(-depth(mask) / r)


def box(x0, x1, y0, y1, r=0, top=None):
    """圆角矩形；`top` 给了就是前圆后方"""
    t = r if top is None else top
    return rounded([(x0, y0, t), (x1, y0, t), (x1, y1, r), (x0, y1, r)])


def rim(v, solid):
    """黑色机身的轮廓亮边；一毫米以内的窄缝先填上，免得缝里也描一圈"""
    v.outline(distance_transform_edt(distance_transform_edt(~solid) < .7 * K) > .7 * K, .9)


def plate(v):
    right = v.mask(rounded(PLATE))
    return right[:, ::-1], right


def top(name, out):
    f = FINISHES[name]
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    white = f.body is WHITE
    dark = lin('17181A' if white else '050607')
    body = v.mask(mirror(np.vstack([rounded(WELL[:4])[:-1], EDGE])))
    left, right = plate(v)
    buttons = left | right
    sides = [v.mask(rounded(s)) for s in SIDE]
    nose, slot = v.mask(rounded(NOSE)), v.mask(rounded(SLOT)) & ~buttons
    solid = body | buttons | sides[0] | sides[1] | nose

    # 尾部逐渐改成从 (0, 92) 往外放射着落下去，光才连着绕过去
    tail = EDGE[EDGE[:, 1] >= 92] - (0, 92)
    back = np.maximum(y - 92, 0)
    far = np.hypot(x, back) / np.interp(np.arctan2(back, np.abs(x)), np.arctan2(tail[:, 1], tail[:, 0]), np.hypot(*tail.T))
    turn = np.clip(back / 28, 0, 1)
    turn = turn * turn * (3 - 2 * turn)
    u = np.abs(x) / np.maximum(half(np.clip(y, 9.7, 126.6)), .5)
    u = np.minimum(np.hypot(u + (far - u) * turn, .1), 1.02)
    z = (CREST(y) + (CREST(92) - CREST(y)) * turn) * (1 - u ** 1.569 * .898).clip(.004) ** .282
    ax = np.hypot(x, 2)
    flat = CREST(y) * (1 - (ax / 38.28) ** 2.277).clip(.01) ** .6 - 3.92 * np.exp(-((ax - 21.71) / 17.86) ** 2) * np.logaddexp(0, 6 * (1 - y / 58.25)) / 6
    z = gaussian_filter(z.astype(np.float32), .5 * K)

    # 缝里是阴影里的塑料：白色款里面也是白的，喷漆的几款里面没喷
    v.put(solid, dark)
    gap = distance_transform_edt(~buttons) / K
    if white:
        v.put(body & ~buttons, COOL * (.115 - .075 * np.clip(gap / .5, 0, 1) * np.clip((y - 9) / 4, 0, 1))[..., None])
    else:
        v.put(body & ~buttons & (np.abs(x) < 4.95) & (y < 15.7), lin(f.cheek))
    hull = body & ~v.mask(mirror(rounded(WELL)))
    light = skin(v.normal(z + lip(hull, .03) * (gap < 2.5), .25), f.body)
    edge = depth(body | sides[0] | sides[1])
    light *= (.72 + .28 * np.clip(edge / 1.4, 0, 1))[..., None]
    v.put(hull, light)
    # 侧键：外侧是斜面，顶面往机身那边斜下去，中间一道棱
    for pts in NOTCH:
        v.put(v.mask(pts) & body, dark + light * .13 * np.clip((-28.9 - x) / .5, 0, 1)[..., None])
    for s, ridge, low in zip(sides, RIDGE, (.86, .92)):
        off = distance_transform_edt(~s) / K
        d = depth(s)
        cx, cy = np.array(ridge).T
        e = x - np.interp(y, cy, cx)               # 到棱的距离，外侧是负的
        inner = np.clip(e / .12 + .5, 0, 1)
        v.rgb *= (1 - .6 * np.exp(-(off / .2) ** 2) * body)[..., None]
        tone = (low + (1.1 - low) * np.clip(1 + e / .8, 0, 1)) * (1 - .35 * np.exp(-(d / .15) ** 2))
        tone += (.76 * (1 - .4 * np.exp(-(d / .3) ** 2)) - tone) * inner + .2 * np.exp(-((e + .1) / .15) ** 2)
        if f.side is not WHITE:                    # 深色的反差小，要拉开一点才看得出棱
            tone = tone ** 1.6 * 1.25
        glint = 0 if white or f.body is BLACK else .02 * (1 - inner)       # 黑色款有轮廓亮边，别的款靠斜面反光才不会融进深色界面
        v.put(s, skin(np.broadcast_to(np.float32([0, 0, 1]), (*x.shape, 3)), f.side) * tone[..., None] + np.float32(glint)[..., None] * f.side.paint.color)
    for m in (left, right):
        n = v.normal(flat + lip(m, .06), .25)
        near = np.exp(-np.clip(np.abs(x) - 4.8, 0, 9) / 1.6) * np.clip((y - 20) / 6, 0, 1) * np.clip((38 - y) / 6, 0, 1)
        v.put(m, skin(n, f.body) * (1 - .12 * near)[..., None])
    if not white:                                  # 滚轮槽后沿有一圈倒角，它的外沿和中缝两边各有一道细亮线
        off = distance_transform_edt(~(slot & (y < 35.25))) / K
        rear = (.2 * np.clip((.78 - off) / .1, 0, 1) + .6 * np.exp(-((off - .7) / .09) ** 2)) * np.clip((y - 32) / 2, 0, 1)
        rear = np.where((np.abs(x) < .5) & (y > 35.25), .5 * np.exp(-((np.abs(x) - .34) / .07) ** 2), rear)
        v.rgb *= (1 + (.5 if f.body is BLACK else 1) * rear * buttons)[..., None]
    v.put(slot, lin('050506'))
    v.put(slot * np.exp(-((y - 28.8) / 1.6) ** 2) * .5, lin('3A3C40'))      # 滚轮轴
    v.put(nose, skin(v.normal(.3 * y - .006 * x * x + lip(nose, .1)), f.body) * .9)
    wheel(v, f, slot | (np.abs(x) < 3.8) & (y < 35.2))
    led = v.mask(rounded([(a, b, .45) for a, b in ((-1.53, 8.78), (1.53, 8.78), (1.53, 9.68), (-1.53, 9.68))]))
    v.put(np.exp(-(distance_transform_edt(~led) / K / .12) ** 2) * .5, dark)
    v.rgb += (gaussian_filter(led.astype(np.float32), .8 * K) * nose * (.4 if f.led is LED else .15))[..., None] * f.led
    v.put(led, f.led * 1.15 + .02)
    if f.logo:
        ink = v.stroke([chaikin(np.array(s) / 100 - (0, 1.7)) for s in SNAKES], .27)
        v.put(ink * f.logo[1], lin(f.logo[0]))
    if f.body is BLACK:
        rim(v, solid)
    v.a = solid.astype(np.float32)
    v.save(out / f'top-{name}.png', solid)
    if name == 'white':                            # 每个键的形状，界面上用来着色
        for key, m in {'left': left, 'right': right, 'wheel': slot & (y < 35.25), 'front': sides[0], 'back': sides[1]}.items():
            stencil(v, m, out / f'key-{key}.png')
        near = distance_transform_edt(~(sides[0] | sides[1])) / K
        fade = np.clip((depth(buttons | hull) - .15) / .4, 0, 1)      # 到缝边和外沿淡出，产品图放大后发毛的边不露出来
        stencil(v, fade * (near > .26), out / 'print.png')       # 联名款的图案能印到的地方


def wheel(v, f, clip):
    """滚轮：一圈 42 排棱锥，每排六个；圆心在 y=29，前后都被外壳挡住"""
    t = np.clip((v.y - 29) / 12, -1, 1)
    row = (np.arcsin(t) - .092) / .148
    row = (row - np.round(row)) * .148 * 12             # 离最近一排的中线多少毫米，后面是正的
    wide = np.abs((v.x / .91) % 1 - .5) * .91           # 离棱锥中线多少毫米
    face = np.where(wide > np.abs(row), .075, np.where(row > 0, .040, .006))      # 棱锥的左右面、后面、前面
    lum = np.where((np.abs(row) < .43) & (np.abs(v.x) < 2.73), face, .011) * (.25 + np.exp(-((t + .30) / .42) ** 2))
    v.put(clip & (np.abs(v.x) < 3.0) & (v.y > 17), lum[..., None] * f.tread)
    side = clip & v.mask(box(-3.76, 3.76, 17.05, 36, 0, .7)) & (np.abs(v.x) > 3)
    v.put(side, (.12 + .85 * np.clip((34.6 - v.y) / 2, 0, 1) * np.clip((v.y - 16.4) / 1.2, 0, 1))[..., None] * f.rim * (1 - .5 * np.exp(-(depth(side) / .12) ** 2))[..., None])


# ---- 底面图，按说明书的线图量的，字的位置是把官方斜视图按脚贴拉正后量的 ----
DPI_KEY = (-15.72, 61.42)
SLIT = [(6.3, 1.75, 0), (12, 3.35, 60), (18, 5.4, 60), (23, 7.4, 60), (26.3, 8.75, .1), (26.3, 9.75, .1), (23, 8.3, 60), (18, 6.35, 60), (12, 4.3, 60), (6.6, 2.6, .1)]       # 主键前唇和前壁之间的缝
WALL = [(6.4, 2.35), (12, 4.2), (18, 6.3), (23, 8.25), (26.5, 9.8), (27.7, 9.95)]       # 前壁上沿
MOUTH = [(5.4, 0, 0), (5.75, 3, 9), (8.4, 11.2, 9), (8.3, 17, 0), (0, 17, 0), (0, 0, 0)]        # 放线的缺口
FRONT = [(0, 15.12, 0), (3, 15.26, 60), (6, 15.8, 30), (8.2, 16.35, .35), (8.4, 12, 0), (8.5, 10.75, .9), (9.6, 10.72, 3), (12, 11.41, 60), (15, 12.27, 60), (18, 13.34, 60), (21, 14.85, 60),
         (23.5, 16.3, 60), (25.7, 17.45, 5), (27.3, 17.65, 2), (29.24, 19.1, .3), (29.24, 21, 0)]        # 底板前缘
OUTER = [(29.24, 21), (29.17, 25), (28.89, 30), (28.74, 34), (28.46, 38), (28.17, 42), (28.0, 46), (27.89, 50), (27.84, 54), (27.89, 58), (28.17, 62), (28.6, 66), (29.17, 70), (29.76, 74),
         (30.36, 78), (30.88, 82), (31.3, 86), (31.52, 90), (31.55, 94), (31.3, 98), (30.7, 102), (29.62, 106), (28.05, 110), (25.75, 114), (22.4, 118), (17.3, 122), (11.2, 124.8), (5, 126.4), (0, 126.8)]
FLAT = [(0, 16.3), (3, 16.42), (6, 16.95), (8, 17.25), (9, 16.6), (9.25, 14.5), (9.3, 12.1), (12, 12.84), (15, 13.69), (18, 14.84), (21, 16.35), (23, 17.55), (25, 18.83), (25.75, 19.5),
        (25.7, 22), (25.61, 26), (25.46, 30), (25.18, 34), (24.89, 38), (24.61, 42), (24.45, 46), (24.32, 50), (24.27, 54), (24.36, 58), (24.61, 62), (25.04, 66), (25.61, 70),
        (26.2, 74), (26.87, 78), (27.46, 82), (27.89, 86), (28.14, 90), (28.14, 94), (27.89, 97.5), (27.6, 100), (26.6, 104), (25.04, 108), (22.75, 112), (19.12, 116), (13.3, 120), (9, 121.68),
        (6, 122.54), (3, 122.97), (0, 123.11)]       # 底板中间平的部分，外面是斜边
FOOT = [(0, 16.76, 0), (3, 16.9, 60), (5.8, 17.32, 60), (8.6, 17.95, 1.7), (9.75, 15.6, 6), (10.9, 13.55, 2.6), (12.9, 13.6, 8), (15, 14.34, 60), (18, 15.48, 60), (21, 16.98, 60), (23.6, 18.5, 4),
        (24.75, 21.3, 6), (24.45, 30, 60), (24.0, 37, 60), (23.8, 40.16, 2.4), (0, 40.16, 0)]        # 前脚贴
HEEL = [(0, 97.72, 0), (26.95, 97.72, 3), (26.45, 102, 20), (25.18, 106, 60), (23.32, 110, 60), (20.33, 114, 60), (15.55, 118, 60), (11.91, 120, 60), (9, 121.11, 60), (6, 121.97, 60),
        (3, 122.4, 60), (0, 122.61, 0)]         # 后脚贴


def under(name, out):
    f = FINISHES[name]
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    ax = np.abs(x)
    white = f.base is WHITE
    dark = lin('45474B' if white else '030405')
    line = lin('8E9197' if white else '030405')
    face = lambda z, c, k=1., soft=.12: skin(v.normal(np.float32(z), soft), c) * np.float32(k)[..., None]
    lift = 1 if white or f.body is BLACK else 1.35            # 喷漆的外壳从底下看比黑色的亮
    left, right = plate(v)
    buttons = left | right
    sides = [v.mask(rounded(s) * [-1, 1]) for s in SIDE]          # 翻过来看，侧键在右边
    mouth = v.mask(mirror(rounded(MOUTH)))
    shell_ = v.mask(mirror(np.vstack([WALL, EDGE]))) & ~mouth
    nose = v.mask(rounded([*NOSE[:3], (-3.95, 5, 0), (-5.9, 9.9, 3), (-7, 16.5, 0), (7, 16.5, 0), (5.9, 9.9, 3), (3.95, 5, 0)]))
    body = v.mask(mirror(np.vstack([rounded(WELL[:4])[:-1], EDGE])))
    solid = body | buttons | sides[0] | sides[1] | nose
    v.put(solid, dark)
    for s in sides:
        v.put(s, face(1.2 * np.sqrt(np.clip(depth(s) / 1.1, 0, 1)) - .1 * x, f.side, .8))
    # 主键在前端露出一条唇，隔一道缝是往回收的前壁，中间是放线的缺口
    v.put(buttons, face(lip(buttons, .15), f.body, .9 * lift))
    slit = rounded(SLIT)
    wall = np.where(ax > np.interp(y, (10, 14, 19), (31.4, 30.9, 29.3)), .76, .90 - .10 * np.clip((y - 4) / 12, 0, 1)) - (.1 if f.body is BLACK else 0)
    v.put(shell_, face(lip(shell_, .12), f.body, wall * lift))
    v.put(v.mask(slit, slit * [-1, 1]), dark)
    v.put(mouth & (y > np.interp(ax, (4.8, 5.7), (5, 2.6))) & solid, face(.3 * ax, f.body, (.66 if white else .5) * lift))
    v.put(nose, face(lip(nose, .1), f.body, .86 - .12 * np.clip((y - 4) / 6, 0, 1) - (0 if white else .2)) * lift)
    port = v.mask(box(-6.6, 6.6, 9.9, 16.5, 0, 3))      # 插线口凹进去一块，插口朝前，从底下看不到
    v.put(np.exp(-(distance_transform_edt(~port) / K / .13) ** 2) * nose, dark)
    v.put(port, face(lip(port, -.1), f.base, (.70 if white else .3) + (.14 if white else .25) * np.clip((y - 10) / 5, 0, 1) ** 2))
    # 底板：外沿一道缝，再是斜边和平面
    outer = v.mask(mirror(np.vstack([rounded(FRONT), spline(OUTER, 600)])))
    d = depth(outer)
    v.put(np.exp(-(distance_transform_edt(~outer) / K / .2) ** 2) * solid, dark)
    v.put(outer, line)
    flat = chaikin(mirror(FLAT), 6)
    m = outer & ~v.mask(flat)
    slope = np.zeros_like(d)
    slope[m] = cKDTree(flat).query(np.stack([x[m], y[m]], 1))[0]      # 直接量到折线的距离，免得斜边上出横纹
    band = np.clip(slope / .35, 0, 1)
    v.put(d > .1, face(-.25 * slope + lip(outer, .1), f.base, (1 - .08 * y / 127) * (1 - (.10 if white else .45) * band), .1))
    if not white:                                # 斜边是亮面的，映着周围的光
        sheen = np.interp(y, (19, 40, 58, 78, 96, 101, 104, 108, 118, 122, 127), (.010, .020, .010, .003, .002, .026, .030, .004, .002, .012, .010))
        glint = .035 * np.exp(-((slope - .22) / .14) ** 2) * m
        v.rgb += ((gaussian_filter(sheen, (K, 0)) * band * (d > .1) + glint) * np.interp(y, (17, 21), (.3, 1)))[..., None] * COOL
    # 脚贴：比底板高出一点
    ring = v.mask(box(-6.56, 6.56, 54.2, 69.12, 3.9, 6.56)) & ~v.mask(box(-3.42, 3.42, 57.13, 65.98, .9, 3.42))
    for m in (v.mask(mirror(rounded(FOOT))), v.mask(mirror(rounded(HEEL))), ring):
        off = distance_transform_edt(~m) / K
        v.put(np.exp(-(off / .24) ** 4) * ~m, line)
        n = v.normal(lip(m, .15), .1)
        v.put(m, lin('BFC1C5' if white else 'C9CBD0') * (.90 - .10 * n[..., 1:2] + .10 * (1 - y / 127)[..., None]))
    # 传感器：开口里凹进去一块，中间的窗口前圆后方
    hole = v.mask(box(-3.25, 3.25, 57.3, 65.8, .75, 3.25))
    v.put(hole, face(-.12 * np.minimum(depth(hole), .8), f.base, .86, .15))
    pane = v.mask(box(-1.93, 1.93, 58.6, 64.45, .15, 1.93))
    v.put(np.exp(-(distance_transform_edt(~pane) / K / .15) ** 2) * hole * .6, line)
    v.put(pane, lin('0A0B0D'))
    v.put(pane & (y > 60.5) & (y < 62.8), lin('121418'))
    v.put(pane & (np.hypot(x, y - 59.95) < 1.32) & (y < 60.4), lin('24282F'))
    v.put(pane & (y > 63.0) & (y < 63.9), lin('1F2329'))
    v.put(np.exp(-((ax - .85) ** 2 + (y - 63.9) ** 2) / .05) * .7 * pane, lin('C9CED6'))
    v.put(np.exp(-((x - .35) ** 2 + (y - 59.7) ** 2) / .06) * .6 * pane, lin('A9B1BD'))
    # 电源/DPI 键，外面一圈浅槽
    pill = lambda g: v.mask(box(*(DPI_KEY[0] + s * (2.18 + g) for s in (-1, 1)), *(DPI_KEY[1] + s * (2.97 + g) for s in (-1, 1)), 2.1 + g))
    well, cap = pill(1.03), pill(0)
    v.put(gaussian_filter(well.astype(np.float32), .1 * K), face(-.18 * np.minimum(depth(well), 1), f.base, .93 if white else .45, .2))
    v.put(pill(.13), line * (.7 if white else 1))
    mesh = (1 if white else 1.8) * (1 + (.04 if white else .4) * np.cos((x + y) * 4.6) * np.cos((x - y) * 4.6))      # 键面上的菱形网纹
    v.put(cap, face(lip(cap, .3, .5), f.base, mesh))
    # 字
    ink = lin('B2B4B8' if white else '54585F')
    for text in (('RΛZΞR', 1.66, -11.87, 46, .82), ('TM', .6, -1.03, 44.93, .1), ('VIPER', 2.8, -11.8, 49.94, .17), ('V3', 1.6, -.06, 48.78, .05), ('PRO', 2.8, 4.22, 49.94, .2),
                 ('POWER/DPI', 1.27, -20.2, 68, .1)):
        v.put(label(v, *text), ink)
    v.put(marks(v, '05120200' if white else '05120100') * .8, ink)
    if f.body is BLACK:
        rim(v, solid)
    v.a = solid.astype(np.float32)
    v.save(out / f'under-{name}.png', solid)
    if name == 'white':
        stencil(v, cap, out / 'key-dpi.png')


def marks(v, sku):
    """认证标志和型号小字；序列号和二维码是编的"""
    arc = lambda x, y, r, a, b: [(x + r * np.cos(t), y + r * np.sin(t)) for t in np.radians(np.linspace(a, b, 40))]
    rect = lambda *b: rounded([(b[0], b[1], 0), (b[2], b[1], 0), (b[2], b[3], 0), (b[0], b[3], 0)])
    fine = [[(-23.92, 87.05), (-19.1, 91.9)], [(-18.84, 87.05), (-23.86, 91.9)], [(-22.7, 87.9), (-20, 87.9)], [(-22.4, 87.9), (-22.1, 91.2), (-20.9, 91.2)], [(-20.3, 87.9), (-20.45, 90.6)],
            arc(-20.55, 91.05, .3, 0, 360), [(7.05, 95.95), (7.85, 95.95)], [(7.05, 96.25), (7.2, 96.25)], [(7.38, 96.25), (7.52, 96.25)], [(7.7, 96.25), (7.85, 96.25)], arc(-21.35, 88.1, 1, 200, 340), arc(-16, 89.36, 2.25, 38, 322), [(-15.95, 90.8), (-14.25, 88.85), (-15.9, 89.9)]]     # 垃圾桶打叉，圆圈
    solid = [rect(-23.4, 92.94, -19.36, 93.94), [(-15.9, 87.7), (-16.4, 89.2), (-15.95, 90)], [(-17.6, 88.85), (-15.95, 90.8), (-15.95, 89.95)], [(-14.25, 88.85), (-15.9, 89.9), (-15.5, 89.1)]]
    bold = [arc(-10.7, 89.46, 2.08, 90, 270), arc(-6.35, 89.46, 2.08, 90, 270), [(-8.2, 89.46), (-6.9, 89.46)]]      # CE
    thin = [[(-3.35, 87.3), (-4.3, 87.3), (-4.3, 91.65), (-3.35, 91.65)], [(-4.3, 89.46), (-3.35, 89.46)], [(-2.6, 91.95), (-2.6, 87.3), (-1.35, 87.3), (-1.35, 91.95)], [(-2.6, 89.7), (-1.35, 89.7)],
            [(.55, 87.3), (-.35, 87.3), (-.35, 91.65), (.55, 91.65)]]         # EAC
    ukca = [[(2.2, 87.2), (2.2, 88.6), (2.65, 89), (3.65, 89), (4.1, 88.6), (4.1, 87.2)], [(4.85, 87.2), (4.85, 89.1)], [(6.6, 87.2), (5, 88.2), (6.6, 89.1)], [(4.1, 89.95), (2.6, 89.95), (2.1, 90.4), (2.1, 91.2), (2.6, 91.7), (4.1, 91.7)],
            [(4.85, 91.8), (4.85, 90.4), (5.3, 89.95), (6.1, 89.95), (6.6, 90.4), (6.6, 91.8)], [(4.85, 91), (6.6, 91)]]
    code = np.random.default_rng(3).random((25, 25)) < .5         # 二维码
    a, b = np.abs(np.mgrid[:7, :7] - 3)
    for i, j in ((0, 0), (0, 18), (18, 0)):
        code[max(i - 1, 0):i + 8, max(j - 1, 0):j + 8] = False
        code[i:i + 7, j:j + 7] = np.maximum(a, b) != 2
    qx, qy = ((q / .2016).astype(int) for q in (v.x - 8.6, v.y - 87.04))
    inside = (v.x > 8.6) & (v.y > 87.04) & (qx < 25) & (qy < 25)
    m = np.maximum.reduce([v.stroke(fine, .16), v.stroke(bold, .78), v.stroke(thin, .48), v.stroke(ukca, .5), v.mask(*solid), code[np.clip(qy, 0, 24), np.clip(qx, 0, 24)] & inside])
    for text in (('052', 1.6, -17.9, 93.9), ('Serial No.:', 1.12, 15, 88.24, .03), ('PM2400', 1.12, 15, 90.16, .1), ('H00000000', 1.12, 15, 92.08, .1),
                 ('Razer (Europe) GmbH', .8, -23.4, 95.34, .02), ('Alter Teichweg 25, 22081 Hamburg, Germany', .76, -23.4, 96.55, -.005), ('Model No.: RZ01-0512', .8, 1.6, 94, .02),
                 ('P/No.: RZ01-' + sku, .8, 1.6, 95.24, .02), ('Rating: 5V    200mA', .8, 1.6, 96.48, .02), ('©RAZER INC.', .8, 17.2, 95.24, .02), ('MADE IN CHINA', .8, 16.2, 96.48, .02)):
        m = np.maximum(m, label(v, *text))
    return m


if __name__ == '__main__':
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    pick = sys.argv[2:]
    for side in (top, under):
        for name in FINISHES:
            if not pick or f'{side.__name__}-{name}' in pick:
                side(name, out)
