"""离线渲染 Viper V2 Pro 的产品图，做法和单位同 mouse.py，灯和漆沿用 viper_v3.py，这里只放这款自己的尺寸和部件。
用法：python tools/viper_v2.py panel/ui/img/viper-v2 [top-white under-black …]
联名款只画机身底色和部件颜色，图案有版权。"""
import copy
import sys
from pathlib import Path
from typing import NamedTuple
import numpy as np
from scipy.interpolate import PchipInterpolator
from scipy.ndimage import distance_transform_edt, gaussian_filter
from scipy.spatial import cKDTree
from deathadder import stamps
from mouse import COOL, K, LED, View, chaikin, depth, label, lin, mirror, rounded, spline, stencil
from viper_v3 import BLACK, CREST, SNAKES, WHITE, Coat, box, coat, lip, rim, skin, wheel

YELLOW = coat([.56, .30, -.004], [28, 17.5, .6], peak=[.5, .34, .02])


class Finish(NamedTuple):
    body: Coat
    left: Coat                          # 左键
    side: Coat                          # 侧键
    logo: tuple = None                  # 尾部标志的颜色和浓度，联名款没有
    rim: tuple = (.02, .021, .024)      # 滚轮两侧
    tread: tuple = (.94, 1, 1.13)       # 滚轮胎面


FINISHES = {
    'black': Finish(BLACK, BLACK, BLACK, ('6B6F76', .80)),
    'white': Finish(WHITE, WHITE, WHITE, ('17181A', .95), COOL),
    'pubg': Finish(coat([.0165, .0185, .0170], [1.02, 1.08, 1.05]), YELLOW, YELLOW, tread=(13, 8.6, .3)),
}

# ---- 尺寸，左右对称的只写右半边；最后一个数是圆角，很大的只是把折线抹顺 ----
EDGE = [(5.6, 0), (6.6, .25), (8.84, 1), (10.97, 2), (15.8, 4), (22, 6), (26.2, 7.45), (27.5, 8), (28.5, 9), (29.28, 10), (29.89, 11), (30.44, 12), (30.78, 14), (31.1, 16), (31.33, 18), (31.47, 20), (31.7, 24),
        (31.85, 28), (31.81, 32), (31.67, 36), (31.45, 40), (31.13, 44), (30.85, 48), (30.55, 52), (30.3, 56), (30.1, 60), (30.04, 64), (30.17, 68), (30.55, 72), (31.13, 76), (31.81, 80), (32.5, 84), (32.95, 88),
        (33.11, 92), (32.9, 96), (32.32, 100), (31.33, 104), (29.78, 108), (27.56, 112), (25.4, 115), (22.47, 118), (20.05, 120), (17.05, 122), (12.98, 124), (10.33, 125), (6.5, 126), (3.4, 126.52), (1, 126.68), (0, 126.7)]
half = PchipInterpolator(*np.array([(y, x) for x, y in EDGE]).T, extrapolate=True)
EDGE = chaikin(EDGE, 4)
FRONT = EDGE[EDGE[:, 1] < 29]               # 主键一直盖到机身外沿，y=29 往后才露出一窄条机身
KEY = [(5.15, .9, .3), (5.45, .1, .4), *((*p, 0) for p in FRONT[1:]), (31.62, 34, 60), (31.15, 38, 60), (30.4, 43.2, 60), (29.75, 48, 60), (29.05, 54, 60), (28.4, 60.2, .6), (25.5, 64.6, 9), (24, 66.3, 9), (22, 68.3, 2),
       (21.35, 70.75, .7), (12.05, 64.95, .3), (11.95, 62.7, 1.5), (10.75, 60.05, 9), (6.4, 52.7, 9), (5.3, 51.55, 1.5), (.4, 51.45, .1), (.4, 41.75, .7), (5.15, 41.75, 2.9)]
CREASE = [(5.7, .9, 0), (10, 2.6, 60), (15, 4.7, 60), (20, 6.6, 60), (25, 8.2, 60), (27, 8.8, 3), (29.4, 10.6, 9), (30.5, 12.4, 0)]       # 主键顶面和前唇的分界
WEDGE = [(28.55, 60, 0), (27.6, 62, 60), (22.45, 71.05, .9), (20.8, 70.2, 0), (22, 66, 0)]         # 主键后角外侧那块三角形的空当
PALM = [(0, 56.6, 0), (3.5, 56.6, 3), (5.9, 57.4, 2), (7, 59.3, 9), (9.6, 64, 3), (12.4, 66, 0), (40, 40, 0), (40, 130, 0), (0, 130, 0)]      # 掌背，前面到主键后缝是一圈倒角
SIDE = [  # 俯视图左侧露出的两个侧键，前一个在先
    [(-30.4, 43.1, .1), (-31, 43.2, .3), (-31.4, 44.2, 3), (-31.7, 46.5, 9), (-31.75, 49, 9), (-31.5, 51.5, 20), (-31.1, 57, 60), (-30.95, 59.1, .3), (-30.5, 59.6, .3), (-28.2, 59.6, .1), (-28.7, 54, 60), (-29.1, 50, 60),
     (-29.9, 44.8, 60)],
    [(-28.3, 60.2, .1), (-30, 60.2, .2), (-30.8, 60.6, .3), (-30.85, 63, 60), (-30.6, 69, 60), (-30.5, 73, 9), (-30, 75.2, 6), (-28.7, 77.6, 6), (-28.3, 78.1, .3), (-27.6, 77.8, .3), (-27.45, 77, .5), (-27.8, 70, 60),
     (-28.2, 62, 60)],
]
RIDGE = [[(-30.7, 43.1), (-31.2, 44.6), (-30.6, 52), (-30.1, 59.6)], [(-29.9, 60.2), (-29.9, 61), (-29.1, 76), (-28.5, 78.1)]]         # 侧键外侧斜面和顶面之间的棱
NOTCH = [  # 侧键前后两端露出的缝
    [(-30.62, 41.2), (-30.1, 43.3), (-30.95, 43.3)], [(-30, 59.4), (-28.1, 59.4), (-28.1, 60.4), (-30, 60.4)], [(-28.7, 77.4), (-28.35, 78.5), (-27.9, 78.75), (-27.5, 78.5), (-27.35, 77.6), (-27.5, 76.5)],
]
NOSE = [(4.25, 2, .4), (0, 1.62, 40), (-4.25, 2, .4), (-4.25, 12.7, .2), (0, 12.35, 40), (4.25, 12.7, .2)]
BRIDGE = [(-4.35, 31.85, .1), (4.35, 31.85, .1), (4.35, 41.6, 2.5), (-4.35, 41.6, 2.5)]


def plate(v):
    right = v.mask(rounded(KEY))
    return right[:, ::-1], right


def roller(v, f, clip, up=3.4):
    """滚轮和 V3 Pro 的一样，只是往前挪 `up` 毫米"""
    w = copy.copy(v)
    w.y, w.box = v.y + up, (*v.box[:2], v.box[2] + up, v.box[3] + up)
    wheel(w, f, clip)
    v.rgb = w.rgb


def dome(x, y):
    """掌背的高度，算法同 V3 Pro：尾部逐渐改成从 (0, 90) 往外放射着落下去"""
    tail = EDGE[EDGE[:, 1] >= 90] - (0, 90)
    back = np.maximum(y - 90, 0)
    far = np.hypot(x, back) / np.interp(np.arctan2(back, np.abs(x)), np.arctan2(tail[:, 1], tail[:, 0]), np.hypot(*tail.T))
    turn = np.clip(back / 28, 0, 1)
    turn = turn * turn * (3 - 2 * turn)
    u = np.abs(x) / np.maximum(half(np.clip(y, 12, 126)), .5)
    u = np.minimum(np.hypot(u + (far - u) * turn, .1), 1.02)
    return (CREST(y) + (CREST(90) - CREST(y)) * turn) * (1 - u ** 1.569 * .898).clip(.004) ** .282


def top(name, out):
    f = FINISHES[name]
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    ax = np.abs(x)
    white = f.body is WHITE
    dark = lin('17181A' if white else '050607')
    left, right = plate(v)
    buttons = left | right
    body = v.mask(mirror(np.vstack([[(0, 3), (5, 3)], EDGE[EDGE[:, 1] > 3]])))
    nose, bridge, slot = v.mask(rounded(NOSE)), v.mask(rounded(BRIDGE)), v.mask(box(-5, 5, 12.4, 31.9, 1.6)) & ~buttons
    sides = [v.mask(rounded(s)) & ~buttons for s in SIDE]
    solid = body | buttons | sides[0] | sides[1] | nose

    # 缝里是阴影里的塑料：白色款里面也是白的
    v.put(solid, dark)
    gap, wedge = distance_transform_edt(~buttons) / K, rounded(WEDGE)
    if white:
        v.put(body & ~buttons, COOL * (.115 - .075 * np.clip(gap / .5, 0, 1))[..., None])
    gap = distance_transform_edt(~(buttons | (ax < .5) & (y > 41.75) & (y < 51.5))) / K       # 中缝填上再量，两条缝才交成干净的丁字
    outer = (ax > 26) & (y < 60.2)                 # 主键外侧的缝很窄，机身先盖到键边，再叠一条软影
    hull = body & ~buttons & (outer | (gap > np.interp(ax, (11.5, 14, 22, 28), (.6, .3, .3, .16)))) & ~v.mask(wedge, wedge * [-1, 1]) & ~((ax < 5.2) & (y < 50))
    # 主键后角外侧的空当：从机身的颜色往主键底下暗下去
    well = body & ~hull & ~buttons & (ax > 20) & (y > 59)
    slope = gap / (gap + distance_transform_edt(~hull) / K + 1e-3)
    v.put(well, (COOL if white else f.body.base * 1.5) * (.03 + .55 * slope ** 1.6)[..., None])

    palm = v.mask(mirror(rounded(PALM)))
    fall = distance_transform_edt(~palm) / K
    z = gaussian_filter(dome(x, y).astype(np.float32), .5 * K) - .5 * fall ** 2 / (fall + .6) * (ax < 13)
    light = skin(v.normal(z + lip(hull, .03) * (gap < 2.5), .25), f.body)
    shade = (.72 + .28 * np.clip(depth(solid) / 1.4, 0, 1))[..., None]
    light *= shade
    v.put(hull, light)
    seam = COOL * .1 if white else dark
    v.put(np.exp(-(gap / np.interp(y, (36, 58), (.12, .3))) ** 2) * hull * outer * np.interp(y, (34, 58), (.25, .75)), seam)      # 前面几乎合着，越往后越宽
    # 侧键：外侧是斜面，顶面往机身那边斜下去，中间一道棱
    for pts in NOTCH:
        v.put(v.mask(pts) & body & ~buttons, seam + (0 if white else light * .13))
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
        v.put(s, skin(np.broadcast_to(np.float32([0, 0, 1]), (*x.shape, 3)), f.side) * tone[..., None])

    # 主键：两侧往下弯，前面一圈斜唇，后面先沿一道浅折线往下斜
    hx = np.hypot(x, 2)
    flat = CREST(y) * (1 - (hx / 38.28) ** 2.277).clip(.01) ** .6 - 3 * np.exp(-((hx - 20) / 17) ** 2) * np.logaddexp(0, 6 * (1 - y / 56)) / 6
    roll = np.maximum(ax - np.interp(y, (9, 20, 28, 35, 43, 50, 62), (26.6, 27.4, 27.9, 27.7, 27, 26.4, 25)), 0)
    flat = gaussian_filter((flat - .15 * roll ** 2).astype(np.float32), .9 * K)
    cx, cy = rounded(CREASE).T
    nib = np.clip((np.interp(ax, cx, cy) - y) * (y < 13) / .12, 0, 1)            # 前唇
    dip = y - np.interp(ax, (0, 7, 14, 21, 25, 29), (50, 53.5, 57.5, 61, 62.5, 63.5))
    flat -= .22 * np.logaddexp(0, dip * 1.6) / 1.6
    heel = np.clip((y - np.interp(ax, (12.4, 14.5, 18.5, 21.8), (62.7, 63.7, 65.9, 67.9))) / .2, 0, 1) * (ax > 11.9) * (ax < 24)      # 后沿那条亮边
    off = distance_transform_edt(~((ax < 5.15) & (y < 41.75))) / K              # 滚轮槽外面那圈倒角
    scoop = gaussian_filter(v.mask(box(-5.75, 5.75, -9, 44.2, 3.2)).astype(np.float32), .05 * K)
    for m, c in ((left, f.left), (right, f.body)):
        glossy = c is not WHITE and c is not YELLOW
        front = np.interp(ax, (6, 10, 15, 21, 25, 28, 30.4), (.4, .9, 3.2, 1.8, 1.7, 1.9, 1)) if glossy else np.interp(ax, (6, 10, 16, 26, 30), (.86, 1, 1.1, 1.04, 1))
        rear = np.interp(ax, (12, 14, 19.5, 21.4, 22), (.55, .8, 2.3, 1.5, .5)) if glossy else np.interp(ax, (12, 14, 20, 22), (1.02, 1.09, 1.12, .9))
        tone = 1 - (.3 if glossy else .16) * np.clip(dip / 9, 0, 1)
        tone += (front - tone) * nib + (rear - tone) * heel
        tone *= 1 + (.5 if glossy else -.24) * scoop * (1 - np.clip(off / 3.2, 0, 1))
        v.put(m, skin(v.normal(flat + lip(m, .06), .2), c) * tone[..., None] * (shade + (1 - shade) * nib[..., None]))

    # 滚轮、前鼻和滚轮后面的小桥；这两块是亮面的，映着一道竖直的明暗分界
    v.put(slot, lin('050506'))
    v.put(slot * np.exp(-((y - 24.2) / 2) ** 2) * .5, lin('3A3C40'))      # 滚轮轴
    roller(v, f, slot)
    if f.side is YELLOW:                           # 黄色胶皮，齿缝里也是黄的
        v.put((slot & (ax < 3) & (y > 13.6)) * .35, lin('D9A000'))
    split = np.clip((x + 1.6 - .05 * y) / .25 + .5, 0, 1)
    for m, y0 in ((nose, 7), (bridge, 36)):
        if white:
            v.put(m, skin(v.normal(.15 * y - .012 * x * x + lip(m, .1)), WHITE) * (.82 + .18 * split)[..., None])
        else:
            v.put(m, (.0035 + .03 * split * np.exp(-(x + 1) / 7) * (1 - .4 * np.clip((y - y0) / 5, -1, 1)))[..., None] * BLACK.paint.color * (1 - .5 * np.exp(-depth(m) / .15))[..., None])
    far = np.hypot(x, y - 38.65)
    v.rgb += (np.exp(-(far / 1.1) ** 2) * bridge * (.08 if white else .3))[..., None] * LED
    v.put(np.clip((.62 - far) * K / 3 + .5, 0, 1) * .8, dark)
    v.put(np.clip((.5 - far) * K / 3 + .5, 0, 1), LED * 1.15 + .02)
    if f.logo:
        ink = v.stroke([chaikin(np.array(s) / 100 @ [[.97, .03], [-.043, 1.072]] + (4.86, -13.89)) for s in SNAKES], .27)
        v.put(ink * f.logo[1], lin(f.logo[0]))
    if not white:
        plain = v.rgb.copy()
        rim(v, solid)
        if f.side is YELLOW:                       # 冷灰的亮边只留在深色部件上，黄的描了会发脏
            v.rgb = np.where((left | sides[0] | sides[1])[..., None], plain, v.rgb)
    v.a = solid.astype(np.float32)
    v.save(out / f'top-{name}.png', solid)
    if white:                                      # 每个键的形状，界面上用来着色
        for key, m in {'left': left, 'right': right, 'wheel': slot & ~nose & ~bridge, 'front': sides[0], 'back': sides[1]}.items():
            stencil(v, m, out / f'key-{key}.png')
        near = distance_transform_edt(~(sides[0] | sides[1])) / K
        fade = np.clip((depth(buttons | hull & (gap > .16)) - .15) / .4, 0, 1)      # 到缝边和外沿淡出，产品图放大后发毛的边不露出来
        stencil(v, fade * np.clip((near - .45) / .3, 0, 1), out / 'print.png')       # 联名款的图案能印到的地方；产品图的黄侧键宽一点，离远些


# ---- 底面图，按说明书的线图量的，字的位置照实物照片 ----
DPI_KEY = (-16.2, 63.9)
LIP = [(7.2, 2.4), (10, 3.5), (14.9, 5.55), (19.75, 7.1), (24.9, 8.85), (27.7, 10.8), (29.7, 11.35)]      # 主键从前端露出一条唇，这是它的下沿
MOUTH = [(5.25, -1, 0), (5.45, 2.8, 9), (6.35, 7.1, 9), (8.25, 14.2, 2), (8.8, 15.4, 0), (0, 15, 0), (0, -1, 0)]        # 插线的缺口
STEP = [(8.1, 13.2, 0), (8.3, 12.2, .5), (10, 11.75, 3), (14.9, 13.3, 60), (19.75, 15.1, 60), (26.5, 18.15, 0)]        # 前壁下面那圈斜面的上沿
SILL = [(0, 13.5, 0), (4.85, 14.05, 30), (8.3, 15, 30), (10, 14.95, 9), (14.2, 16.4, 60), (19.75, 18.4, 60), (26.5, 21.35, .4)]      # 底板前缘
CORNER = [(29.6, 11.3), (28.25, 17.7), (26.5, 18.15), (26.5, 21.35), (29.2, 20.2), (30.95, 15.2)]       # 前壁拐到侧壁的棱
OUTER = [(29.2, 20.2), (29.25, 26), (29.05, 34), (28.6, 43), (28.1, 49), (27.95, 55), (28.1, 59), (28.7, 64), (29.45, 69), (30.05, 72.5), (30.8, 77), (31.5, 81), (32.1, 85), (32.5, 89), (32.6, 93), (32.3, 97), (31.6, 101),
         (30.4, 105), (28.6, 109), (26.2, 113), (22.9, 116.8), (18.5, 120.6), (12.7, 123.7), (6.3, 125.5), (0, 126.1)]       # 斜边的外沿
FLAT = [(26.5, 21.35), (26.2, 26.2), (25.7, 37), (24.6, 50), (24.5, 59.5), (25.3, 66.1), (26.9, 74.6), (28.8, 83.8), (29.4, 92.1), (28.6, 100.1), (26.2, 107.2), (24.5, 110.3), (21.9, 113.9), (18.6, 116.9), (14.9, 119.3),
        (10.6, 121.2), (5.9, 122.5), (0, 122.95)]       # 底板中间平的部分，外面是斜边
FOOT = [(11.5, 16.2), (13.2, 16.2), (16.8, 17.4), (23.6, 20.3), (25, 21.5), (25.8, 23), (26, 25.7), (25.5, 27.1), (24.1, 28.7), (22.5, 29.4), (20.3, 29.4), (15.3, 27.1), (9.7, 25.1), (8.3, 23.6), (7.6, 21.8), (7.6, 20), (8.5, 18), (9.5, 17.1)]
HEEL = [(0, 112.9), (4.4, 112.4), (7.6, 111.3), (9.9, 110.1), (13.2, 107.7), (15.2, 105.5), (17.4, 102.1), (18.3, 101.3), (20.3, 100.4), (22, 100.4), (24.1, 101.3), (25.2, 102.4), (26, 105), (25.7, 107), (24.5, 109.3), (22, 112.6), (18.6, 115.9),
        (14.9, 118.5), (10.6, 120.6), (5.9, 122), (0, 122.5)]        # 前后脚贴
CARD = [(0, 24.9), (2.8, 24.9), (6.6, 25.4), (9.5, 26.1), (15.6, 28.3), (22.2, 31.4), (23.6, 32.6), (24.8, 34.9), (24.8, 37.3), (23.6, 50.5), (23.6, 54.3), (23.1, 56), (21.5, 57.8), (19.2, 58.7), (6.8, 58.7), (6.3, 58.5), (3.7, 56.4),
        (2.1, 55.7), (0, 55.4)]          # 标签贴纸
SEALS = np.array([  # 贴纸上的标志：炼狱蝰蛇 V3 贴纸上的中心，挪到这里的哪，放大多少
    (-21.1, 50.7, -18.65, 50.75, 1.13), (-13.4, 50.3, -10.05, 50, 1.08), (-6.4, 50.2, -1.85, 49.95, 1.18), (.2, 50.32, 5.9, 50.1, 1.12), (6.5, 50.3, 12.75, 49.95, 1.18), (12.9, 50.35, 19.4, 50.1, 1.12),
    (18.5, 50.2, 21.1, 42.1, 1), (10.5, 42.4, 10.7, 41.9, 1), (16.75, 43.4, 16.1, 43.1, 1), (-16.3, 45.85, -14.95, 45.25, 1)])
TEXT = (('RΛZΞR', 1.5, -9.65, 28.75, .76), ('TM', .6, .3, 27.85, .1), ('VIPER', 2.6, -9.75, 31.9, .03), ('V2', 1.45, .65, 30.75, .05), ('PRO', 2.6, 4.4, 31.9, .05),
        ('Model No.: RZ01-0439', 1.1, -23.2, 40.95), ('Gaming Mouse', 1.1, -23.2, 42.55), ('Rating: 5V', 1.1, -23.2, 45.75), ('200mA', 1.1, -13.4, 45.75),
        ('FCC ID: RWO-RZ010439', .95, -6.2, 40.85), ('IC: 8092D-RZ010439', .95, -6.2, 42.4), ('CAN ICES-003(B) /', .95, -6.2, 44.3), ('NMB-003(B)', .95, -6.2, 45.7), ('052', 1.45, 9.3, 46.5), ('BC', 1.4, 19.85, 42.8, .1),
        ('NYCE', 1.15, -12.7, 53.85, .15), ('©RAZER INC.', 1.1, -19.8, 55.85), ('MADE IN CHINA', 1.1, -19.8, 57.55), ('Razer (Europe) GmbH', 1, 6.8, 54.6), ('Essener Bogen 23,', .9, 6.8, 55.95), ('22419 Hamburg, Germany', .9, 6.8, 57.4),
        ('POWER/DPI', 1.35, -21.4, 70.9, .02), ('30K DPI OPTICAL', 1.35, -7.2, 74.7, .01))


def smooth(p):
    return rounded([(*q, 60) for q in p])


def loop(p):
    """两头都在中线上的半边，补成左右对称的一圈"""
    return smooth([*p, *np.array(p[-2:0:-1]) * [-1, 1]])


class Moved(View):
    """`stamps` 按炼狱蝰蛇 V3 的贴纸画，每个标志在这里各自平移、放大"""

    def __init__(self, v):
        self.__dict__ = v.__dict__

    def px(self, pts):
        p = np.asarray(pts, float)
        x, y, u, w, k = SEALS[np.hypot(*(SEALS[:, :2] - (p.min(0) + p.max(0)) / 2).T).argmin()]
        return super().px((p - (x, y)) * k + (u, w))


def under(name, out):
    f = FINISHES[name]
    v = View(-32.5, 32.5, 0, 127.1)
    x, y = v.x, v.y
    ax = np.abs(x)
    white = f.body is WHITE
    dark, line = lin('45474B' if white else '030405'), lin('8E9197' if white else '030405')
    face = lambda z, c, k=1., soft=.12: skin(v.normal(np.float32(z), soft), c) * np.float32(k)[..., None]
    pair = lambda p: v.mask(p, np.asarray(p) * [-1, 1])
    left, right = plate(v)
    buttons = left | right
    sides = [v.mask(rounded(s) * [-1, 1]) for s in SIDE]          # 翻过来看，侧键在右边
    nose = v.mask(rounded([*NOSE[:3], (-4.25, 2.9, 0), (-5.6, 3.1, 0), (-8.8, 15, 0), (8.8, 15, 0), (5.6, 3.1, 0), (4.25, 2.9, 0)]))
    shape = v.mask(mirror(np.vstack([[(0, 13), (8, 13)], EDGE[EDGE[:, 1] > 3]]))) | buttons
    solid = shape | sides[0] | sides[1] | nose
    v.put(solid, dark)
    for s in sides:
        v.put(s, face(1.2 * np.sqrt(np.clip(depth(s) / 1.1, 0, 1)) - .1 * x, f.side, .8))
    v.put(shape, face(lip(shape, .15), f.body, .78 if white else .66))
    # 前面：主键的唇、往回收的前壁、前壁下面的一圈斜面，中间是插线的缺口
    lx, ly = chaikin(LIP).T
    low = y - np.interp(ax, lx, ly)                 # 到唇的下沿
    v.put(buttons & (low < 0), face(lip(buttons, .15), f.body, .92))
    step, base = rounded(STEP), rounded(SILL)
    wall = (low > 0) & (y < np.interp(ax, base[:, 0], base[:, 1])) & pair(np.vstack([[(5, 0)], chaikin(LIP), CORNER[1:4], [(0, 22)]]))
    v.put(wall, face(.1 * y, f.body, (.80 if white else .62) - .10 * np.clip(low / 9, 0, 1)))
    bevel = wall & pair(np.vstack([step, base[::-1]]))
    v.put(bevel, face(.1 * y, f.body, (.93 if white else 1.0) * np.interp(ax, (8, 14, 20, 26), (.85, 1.3, 1.6, .9) if not white else (1, 1.05, 1.05, 1))))
    v.put(pair(CORNER[:2] + CORNER[4:]), face(.1 * y, f.body, .72 if white else .85))
    v.put(pair(CORNER[1:5]), face(.1 * y, f.body, .86 if white else .5))
    v.put(np.exp(-(low / .16) ** 2) * (buttons | wall) * (ax < 29.5), dark)
    v.put(np.exp(-((low + 1.05) / .1) ** 2) * buttons * .35 * (ax < 28), dark)
    mouth = v.mask(mirror(rounded(MOUTH))) & solid
    v.put(mouth, face(.3 * ax, f.body, .62 if white else .42))
    v.put(nose & (ax < np.interp(y, (2.9, 13), (4.25, 6.9))), face(lip(nose, .1), f.body, (.84 if white else .60) - .10 * np.clip((y - 3) / 5, 0, 1)))
    port = v.mask(box(-6.2, 6.2, 7.3, 12.8, 1.5, .6))           # 插口在前鼻底下，朝前，后面隔一道边才是底板
    v.put(np.exp(-(distance_transform_edt(~port) / K / .13) ** 2) * mouth, dark)
    v.put(port, (COOL * .30 if white else BLACK.base * .35) * np.clip((y - 7) / 6, .25, 1)[..., None])
    # 底板：外沿一道缝，再是亮面的斜边和平面
    outer = v.mask(mirror(np.vstack([base[:-1], spline(OUTER, 700)])))
    d = depth(outer)
    v.put(np.exp(-(distance_transform_edt(~outer) / K / .16) ** 2) * solid, dark)
    v.put(outer, line)
    flat = chaikin(mirror(np.vstack([base[:-1:4], FLAT])), 6)
    m = outer & ~v.mask(flat)
    slope = np.zeros_like(d)
    slope[m] = cKDTree(flat).query(np.stack([x[m], y[m]], 1))[0]      # 直接量到折线的距离，免得斜边上出横纹
    band = np.clip(slope / .3, 0, 1)
    v.put(d > .1, face(-.25 * slope + lip(outer, .1), WHITE if white else BLACK, (1 - .08 * y / 127) * (1 - (.10 if white else .45) * band), .1))
    if not white:
        sheen = np.interp(y, (21, 34, 58, 76, 96, 104, 110, 118, 127), (.012, .022, .010, .004, .004, .018, .010, .004, .010))
        glint = .035 * np.exp(-((slope - .2) / .14) ** 2) * m
        v.rgb += ((gaussian_filter(sheen, (K, 0)) * band * (d > .1) + glint) * np.interp(y, (19, 24), (.2, 1)))[..., None] * COOL
    # 贴纸：条码那条是浅的
    card = v.mask(loop(CARD))
    v.put(np.exp(-(distance_transform_edt(~card) / K / .16) ** 2) * ~card, line)
    c = WHITE if white else BLACK
    v.put(card, face(lip(card, .02), c, (1.02 if white else .84) * (1 - .08 * y / 127)))
    ink = lin('B2B4B8' if white else '6B7077')
    if not white:
        v.put(card & (y > 32.2) & (y < 39.2), lin('4F565C'))
    bars = np.random.default_rng(7).random(154) < .48
    code = lin('46474A' if white else '1D2026')
    v.put(bars[((x + 21.4) / .28).astype(int).clip(0, 153)] & (np.abs(x - .15) < 21.5) & (y > 32.9) & (y < 36.7), code)
    v.put(label(v, 'S/N: PM22WWAAAAXXXXX', 1.45, -11.5, 38.65, .06), code)
    # 脚贴：比底板高出一点
    ring = v.mask(box(-6.8, 6.8, 56.6, 72, 3.7, 6.8)) & ~v.mask(box(-3.3, 3.3, 59.9, 68.5, .6, 3.3))
    for m in (pair(smooth(FOOT)), v.mask(loop(HEEL)), ring):
        v.put(np.exp(-(distance_transform_edt(~m) / K / .24) ** 4) * ~m, line)
        n = v.normal(lip(m, .15), .1)
        v.put(m, lin('BFC1C5' if white else 'C9CBD0') * (.90 - .10 * n[..., 1:2] + .10 * (1 - y / 127)[..., None]))
    # 传感器：开口里凹进去一块，中间的窗口前圆后方
    hole = v.mask(box(-3.15, 3.15, 60.05, 68.35, .5, 3.15))
    v.put(hole, face(-.12 * np.minimum(depth(hole), .8), c, .86, .15))
    pane = v.mask(box(-2, 2, 61.2, 67.3, .15, 2))
    v.put(np.exp(-(distance_transform_edt(~pane) / K / .15) ** 2) * hole * .6, line)
    v.put(pane, lin('0A0B0D'))
    for y0, y1, wide, tone in ((61.5, 63.2, 1.32, '24282F'), (63.7, 65.6, 1.6, '14161B'), (66, 66.9, 1.6, '1F2329')):        # 镜头和支架
        v.put(v.mask(box(-wide, wide, y0, y1, .1, 1.3 if y0 < 62 else .1)), lin(tone))
    v.put(np.exp(-((x - .35) ** 2 + (y - 62.3) ** 2) / .06) * .6 * pane, lin('A9B1BD'))
    # 电源/DPI 键，外面一圈浅槽
    pill = lambda g: v.mask(box(*(DPI_KEY[0] + s * (2 + g) for s in (-1, 1)), *(DPI_KEY[1] + s * (2.8 + g) for s in (-1, 1)), 1.95 + g))
    well, cap = pill(1.4), pill(0)
    v.put(gaussian_filter(well.astype(np.float32), .1 * K), face(-.18 * np.minimum(depth(well), 1.2), c, .93 if white else .42, .2))
    v.put(pill(.13), line * (.7 if white else 1))
    mesh = (1 if white else 1.8) * (1 + (.04 if white else .4) * np.cos((x + y) * 4.6) * np.cos((x - y) * 4.6))      # 键面上的菱形网纹
    v.put(cap, face(lip(cap, .3, .5), c, mesh))
    v.put(np.maximum.reduce([label(v, *t) for t in (*TEXT, (f'P/No.: RZ01-04390{2 if white else 1}00', 1.1, -23.2, 44.25))] + [stamps(Moved(v))]) * .9, ink)
    if not white:
        rim(v, solid)
    v.a = solid.astype(np.float32)
    v.save(out / f'under-{name}.png', solid)
    if white:
        stencil(v, cap, out / 'key-dpi.png')


if __name__ == '__main__':
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    pick = sys.argv[2:]
    for side in (top, under):
        for name in FINISHES:
            if side is under and name == 'pubg':       # 联名款的底面就是黑色款
                continue
            if not pick or f'{side.__name__}-{name}' in pick:
                side(name, out)
