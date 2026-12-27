"""离线渲染炼狱蝰蛇 V2 Pro 的产品图，画法和公共函数在 tools/mouse.py、tools/deathadder.py，这里只放这一款自己的尺寸和部件。
用法：python tools/deathadder_v2.py panel/ui/img/deathadder-v2 [top-black under-black …]
单位毫米。x 以滚轮中线为 0、向右，y 从主键前端往后；底面图是翻过来看，x 取反。尺寸照实物图和说明书线稿量的。
联名款只画机身底色和部件颜色，图案有版权。"""
import sys
from pathlib import Path
import numpy as np
from scipy.ndimage import distance_transform_edt, gaussian_filter, map_coordinates
from deathadder import DUSK, EBONY, IVORY, SOOT, V3, Look, arc, rise, skin, wheel
from mouse import COOL, K, SNAKES, Paint, View, bevel, chaikin, depth, label, lin, rounded, shell, spline, stencil
from viper_v3 import box

MID = .3                    # 机身左右的正中，比滚轮中线偏右一点

# 前沿：主键前端，从滚轮槽往外；侧沿：前角往后到尾端
FRONT = ([(-5.05, 3, 0), (-5.05, .55, .3), (-5.75, .18, .6), (-9.7, 1.05, 60), (-14.7, 2.48, 60), (-19.7, 4.2, 60), (-23.7, 5.8, 60), (-27.7, 7.83, 60), (-30.7, 9.77, 60), (-32.7, 11.33, 60), (-34.2, 12.8, 60), (-35.35, 14.1, 60), (-35.88, 15.3, 0)],
         [(5.05, 3, 0), (5.05, .48, .3), (5.75, .1, .6), (10.3, 1.16, 60), (15.3, 2.97, 60), (20.3, 5.06, 60), (25.3, 7.11, 60), (28.3, 8.46, 60), (30.3, 9.58, 60), (31.9, 10.75, 60), (33, 11.75, 60), (33.86, 13, 60), (34.2, 14.4, 0)])
LEFT = [(-35.88, 15.3), (-35.84, 16), (-35.7, 18), (-35.36, 20), (-34.9, 22), (-34.3, 24), (-33.15, 28), (-32.28, 32), (-31.85, 34.3), (-30.9, 38.5), (-29.9, 43.5), (-29.1, 48.5), (-28.6, 53), (-28.25, 58), (-28.15, 62), (-28.4, 67), (-29, 70.5), (-29.8, 73.2), (-30.5, 75.1), (-30.95, 76.3),
        (-31.57, 80), (-32.21, 84), (-32.79, 88), (-33.2, 92), (-33.36, 96), (-33.16, 100), (-32.47, 104), (-31.25, 108), (-29.45, 112), (-26.59, 116), (-22.45, 120), (-19.49, 122), (-15.57, 124), (-13.04, 125), (-9.52, 126), (-7.05, 126.5), (-1.1, 127)]
RIGHT = [(34.2, 14.4), (34.15, 15.1), (33.92, 16), (33.41, 18), (33.03, 20), (32.51, 24), (32.27, 28), (32.24, 32), (32.38, 36), (32.54, 40), (32.81, 44), (33.14, 48), (33.54, 52), (33.98, 56), (34.48, 60), (35.01, 64), (35.5, 68), (35.96, 72), (36.32, 76), (36.59, 80),
         (36.63, 84), (36.44, 88), (35.95, 92), (35.1, 96), (33.94, 100), (32.35, 104), (30.31, 108), (27.68, 112), (24.28, 116), (19.78, 120), (16.83, 122), (13.05, 124), (10.58, 125), (7.22, 126), (4.75, 126.5), (-1.1, 127)]
SEAM = ([(-35.88, 15.3), (-35.1, 17.5), (-33.7, 21), (-31.7, 26), (-30.1, 30.5), (-28.7, 35), (-27.25, 40.5), (-26, 47), (-25, 53), (-24.55, 58), (-24.4, 63), (-24.7, 68), (-25.55, 73), (-26.7, 77), (-27.75, 80), (-29.2, 85), (-30.25, 89), (-30.9, 92),
         (-31.3, 96), (-31.3, 101), (-30.85, 105), (-29.9, 109.5), (-28.3, 113), (-25.75, 116.5), (-22.2, 120)],
        [(34.2, 14.4), (32.5, 20), (31.4, 25), (30.3, 30.5), (29.2, 35), (28.3, 40), (27.6, 45), (27.1, 50), (26.95, 55), (27, 60), (27.1, 65), (27.5, 70), (28.2, 75), (28.9, 80), (29.6, 85), (30.4, 90), (30.8, 95), (31, 99), (30.6, 104), (29.5, 108),
         (27.8, 111.5), (24.1, 116), (19.6, 120)])            # 上壳和侧面胶皮的接缝，尾端并进外沿
M = V3._replace(left=LEFT, right=RIGHT)     # 只为借用 rise
SLOT = [(-5.05, -9, 0), (-5.05, 63.8, 1.9), (5.05, 63.8, 1.9), (5.05, -9, 0)]       # 中间的开槽，前端敞开
STRIP = [(-4.2, 3, .3), (-3.9, 2.6, .5), (0, 2.38, 30), (3.9, 2.6, .5), (4.2, 3, .3), (4.2, 63, 1.5), (-4.2, 63, 1.5)]       # 槽里的长条
HOLE = [(-4.3, 13.75, 0), (-2.4, 12.85, 60), (0, 12.5, 60), (2.4, 12.85, 60), (4.3, 13.75, 0), (4.3, 32.2, 0), (2.4, 32.95, 60), (0, 33.2, 60), (-2.4, 32.95, 60), (-4.3, 32.2, 0)]      # 长条上让出滚轮的口
DPI = (42.6, 49.35, 48.3), (51.45, 58.1, 52.45)      # 两个 DPI 键：键帽前后端，和相邻那头斜面的棱
SIDES = [[(-32.3, 35.5, .3), (-31.9, 34.85, .3), (-31.5, 35.1, .3), (-30.45, 39.25, 60), (-29.45, 44, 60), (-28.7, 49, 60), (-28.35, 52.55, .3), (-29.45, 52.35, .3), (-30.2, 53.1, .3), (-30.7, 47, 60), (-31.45, 41.5, 60)],
         [(-30.35, 54.95, .4), (-28.35, 53.3, .3), (-27.95, 57, 60), (-27.85, 62, 60), (-27.85, 67, 60), (-28.2, 71, 60), (-28.7, 74, 60), (-29.5, 75.95, .5), (-30.45, 75, .5), (-30.8, 73.75, 2), (-30.8, 69.5, 60), (-30.55, 64.5, 60), (-30.3, 59.5, 60)]]
RIDGES = [[(-32, 35), (-31.2, 40), (-30.2, 47), (-29.45, 52.4)], [(-29.45, 54.2), (-29.1, 59.5), (-28.95, 64.5), (-29.2, 69.5), (-30.1, 75.5)]]       # 侧键外侧斜面和顶面之间的棱
CLEFT = [(-30.35, 52.8), (-29.45, 52.2), (-28.6, 52.3), (-28.2, 53.3), (-29.4, 54.5), (-30.4, 54.8)]      # 两个侧键之间的缺口
LOGO = np.array([(.02913, .00092, -17), (-.00145, .03276, 81.97)])      # SNAKES 的坐标到毫米的仿射变换
# 曲面修正和灯一起对着官方图拟合，格点同 deathadder.SAG，十分之一毫米
BUMP = np.array([
    [-180, -180, -144, -57, -16, -1, 80], [-122, -129, -100, -26, 12, 70, 180], [-25, -75, -72, -10, 30, 79, 159], [51, -28, -44, -7, 33, 73, 138], [131, 37, -7, -1, 31, 78, 111], [171, 79, 9, 5, 29, 67, 77],
    [168, 89, 9, -10, 5, 36, 59], [108, 54, 1, -23, -12, 4, 31], [38, 10, -17, -30, -24, -26, -8], [-29, -23, -31, -32, -38, -56, -57], [-39, -28, -27, -32, -52, -79, -88], [-4, 8, 12, -4, -42, -61, -74], [28, 41, 42, 19, -8, -35, -60]])
COAL = EBONY._replace(lights=(.008, (.0876, (-.97, .23, 1), 19.5), (.103, (1.40, .31, 1), 21.3), (.0132, (.35, -.15, 1), 9.61), (.2342, (-1.26, -.66, 1), 23), (.1256, (.21, -.82, 1), 40)))
NAVY = Paint(np.array([.545, .736, 1.719]), COOL * 0, (.0036, (.0346, (-1.37, .39, 1), 8.23), (.0357, (1.60, .43, 1), 10.8), (.0103, (.30, -.24, 1), 6.02), (.0332, (-1.02, -.72, 1), 19.3), (.0319, (.15, -.85, 1), 35.8)), .02)
SLAB = DUSK._replace(grain=.07)         # 黑底板，细磨砂
LOOKS = {
    'black': Look(COAL, COAL, SOOT, SLAB, ('48AE39', .95), rim=COOL * .10),
    'genshin': Look(NAVY, IVORY, IVORY, SLAB, rim=lin('9A6A2C')),
}


def shape(v, s=1):
    """机身、上壳、开槽、两个侧键的遮罩；底面图左右翻过来，`s` 是 -1"""
    mask = lambda *p: v.mask(np.vstack(p) * [s, 1])
    front, seam = [rounded(p) for p in FRONT], [spline(p) for p in SEAM]
    tail = [spline(LEFT), spline(RIGHT)[::-1]]
    slot = mask(rounded(SLOT))
    hull = mask(front[0], *tail, front[1][::-1]) & ~slot
    cover = mask(front[0], seam[0], *(t[t[:, 1] > 120] for t in tail), seam[1][::-1], front[1][::-1]) & ~slot      # 主键和掌背是一整片
    return hull, cover, slot, [mask(rounded(p)) for p in SIDES]


def top(name, out):
    f = LOOKS[name]
    v = View(MID - 32.5, MID + 32.5, 0, 127.1)
    x, y = v.x, v.y
    hull, cover, slot, sides = shape(v)
    strip, hole = v.mask(rounded(STRIP)), v.mask(rounded(HOLE))
    cleft = v.mask(CLEFT)
    solid = hull | sides[0] | sides[1] | cleft | strip | slot & (y > 3.2)
    dark = lin('050506')
    v.put(solid, dark)

    z = rise(M, x, np.minimum(y, 126.6), 0) + map_coordinates(BUMP / 10, [(y + 6) / 12, (x + 36) / 12], order=3, mode='nearest')
    z = gaussian_filter(z.astype(np.float32), .4 * K)
    edge = (.8 + .2 * np.clip(depth(solid) / 1.2, 0, 1))[..., None]
    # 侧面胶皮：细密的凹点，往外沿淡掉
    grip = hull & ~cover
    d = np.where(x < 0, np.interp(y, *np.array(SEAM[0]).T[::-1]) - x, x - np.interp(y, *np.array(SEAM[1]).T[::-1]))
    dots = np.clip(np.cos(2 * np.pi * d / 1.1) * np.cos(2 * np.pi * (y - .15 * d) / 1.15), 0, 1) * np.clip((7 - d) / 5, 0, 1)
    light = skin(v.normal(z, .3), f.body) * edge
    gap = distance_transform_edt(~cover) / K
    v.put(grip, light * ((.72 - .42 * dots) * (1 - .9 * np.exp(-(gap / .32) ** 2) - .25 * np.exp(-gap / .9)))[..., None])
    # 上壳，靠接缝的一圈往下弯，暗一点
    lip = np.exp(-(distance_transform_edt(~grip) / K / .45) ** 2)
    v.put(cover, skin(v.normal(z - bevel(depth(cover), .6), .12), f.body) * edge * (1 - .5 * lip)[..., None])

    # 侧键：外侧是斜面，顶面往机身那边斜下去，中间一道棱
    for s, ridge in zip(sides, RIDGES):
        off = distance_transform_edt(~s) / K
        cx, cy = np.array(ridge).T
        e = x - np.interp(y, cy, cx)               # 到棱的距离，外侧是负的
        v.rgb *= (1 - .75 * np.exp(-(off / .3) ** 2) * hull)[..., None]
        tone = .80 + .13 * np.clip(e / .12 + .5, 0, 1) + .10 * np.exp(-((e + .04) / .12) ** 2)
        tone *= 1 - .12 * np.exp(-(depth(s) / .15) ** 2) * (e > 0)
        if f.side is SOOT:                         # 黑的反差小，要拉开一点才看得出棱
            tone = 1.5 * tone ** 5
        v.put(s, skin(np.broadcast_to(np.float32([0, 0, 1]), (*x.shape, 3)), f.side) * tone[..., None])

    # 长条、滚轮和两个 DPI 键
    bar = skin(v.normal(.5 * z - .06 * (x - 3) ** 2 - .3 * bevel(depth(strip), .5)), f.body)
    v.put(strip, bar)
    v.put(hole, dark)
    wheel(v, 12.7, 33, f.rim)
    v.put(strip & ~hole, bar)
    caps = []
    lean, dim, lit = (3, .5, 1.15) if f.keys is COAL else (-1, .72, .95)      # 黑键帽和长条一样左亮右暗，白的差不多平
    for a, b, c in DPI:
        cell = lambda g: v.mask(rounded([(i * (2.75 + g), j, .7 + g) for i, j in ((-1, a - g), (1, a - g), (1, b + g), (-1, b + g))]))
        cap, well = cell(0), cell(.55)
        caps.append(cap)
        v.rgb *= (1 + .5 * np.exp(-((distance_transform_edt(~well) / K - .14) / .1) ** 2) * strip)[..., None]
        v.put(well, dark)
        slant = (y - c) * (1 if c > (a + b) / 2 else -1) > 0
        n = v.normal(.5 * z - .06 * (x - lean) ** 2 - .5 * bevel(depth(cap), .5), .08)
        v.put(cap, skin(n, f.keys) * np.where(slant, dim, lit)[..., None])

    if f.logo:
        logo = [chaikin(np.c_[line, np.ones(len(line))] @ LOGO.T) for line in SNAKES]
        ink = v.stroke(logo, .42)
        v.rgb += (gaussian_filter(ink, .7 * K) * .05)[..., None] * lin(f.logo[0])
        v.put(gaussian_filter(ink, .05 * K) * f.logo[1], lin(f.logo[0]))
    glow = (.8,) if f.body is COAL else (.4 * f.body.color, .25)      # 彩色机身描自己的颜色，窄一点
    v.outline(solid | (np.abs(x) < 5.3) & (y > .8) & (y < 40), *glow)      # 先填上开槽，免得槽底前沿也被描亮
    v.put(gaussian_filter(cleft.astype(np.float32), .06 * K) * solid * ~(sides[0] | sides[1]), dark)     # 描边会照亮缺口，放在后面画
    v.a = solid.astype(np.float32)
    v.save(out / f'top-{name}.png', solid)
    if name == 'black':                            # 每个键的形状，界面上用来着色
        press = np.clip((63 - y) / 18, 0, 1)
        press = press * press * (3 - 2 * press)    # 主键没有后缘，到开槽后端渐渐淡掉
        for part, m in {'left': cover * (x < 0) * press, 'right': cover * (x > 0) * press, 'wheel': hole, 'front': sides[0], 'back': sides[1], 'up': caps[0], 'down': caps[1]}.items():
            stencil(v, m, out / f'key-{part}.png')
        near = distance_transform_edt(~(sides[0] | sides[1])) / K
        stencil(v, np.clip((depth(cover) - .15) / .4, 0, 1) * (near > .26), out / 'print.png')       # 联名款的图案能印到的地方


# ---- 底面图，按说明书线稿和拉正的实物照片量的，x 已经翻过来 ----
EDGE = ([(-5.05, 10.1), (-10, 10.8), (-15, 12.2), (-20, 14.2), (-25, 16.9), (-28.5, 19)], [(5.05, 10.3), (10, 11.2), (15, 12.7), (20, 14.9), (25, 17.5), (30.9, 20.7)])      # 底板前缘
BASE = ([(-28.5, 19), (-28.45, 24), (-28.4, 30), (-28.4, 36), (-28.6, 42), (-29.1, 48), (-29.9, 54), (-30.8, 60), (-31.6, 66), (-32.3, 72), (-32.75, 78), (-32.75, 84), (-32.25, 90), (-31, 96), (-28.9, 102), (-25.8, 108), (-21.1, 114),
         (-13.3, 120), (-4.7, 123), (1.2, 123.7)],
        [(30.9, 20.7), (29.7, 24), (27.9, 30), (26.2, 36), (24.9, 42), (24, 48), (23.5, 54), (23.5, 60), (24, 66), (24.9, 72), (26.1, 78), (27.6, 84), (28.8, 90), (29.3, 96), (28.8, 102), (27, 108), (23.4, 114),
         (15.7, 120), (6.8, 123), (1.2, 123.7)])       # 底板两侧到尾端
BAND = ([(-32.1, 19), (-31.1, 20.7), (-31.1, 30), (-31.3, 40), (-32.2, 50), (-33.3, 60), (-34.6, 70), (-35.4, 78), (-35.6, 83), (-35.2, 90), (-34.1, 96), (-32, 102.4), (-28.6, 104)],
        [(34.6, 21.3), (33.4, 23), (31.7, 28), (29.7, 35), (28.2, 40), (26.8, 50), (26.4, 57), (26.5, 63), (27.4, 70), (28.8, 78), (30.4, 86), (31.6, 92), (31.9, 97), (31.5, 102.3), (28.6, 104)])        # 底板外面那圈胶皮的外沿
FEET = [[(*p, 60) for p in foot] for foot in (
    [(-9.9, 13.1), (-12.1, 13.1), (-17.3, 14.9), (-20.5, 16.3), (-25.1, 18.9), (-26.6, 20.7), (-27, 22.3), (-26.3, 24.3), (-24.7, 25.9), (-23, 26.4), (-21.3, 26.2), (-18, 24.2), (-15.6, 23.1), (-11.7, 21.6), (-9.4, 21.1), (-7.7, 19.7),
     (-6.9, 18), (-7, 15.9), (-8.4, 14)],
    [(11.7, 13.4), (10.1, 13.4), (8.4, 14.4), (7, 16.3), (7, 18.8), (7.7, 20), (8.7, 21), (10, 21.6), (15.5, 23.3), (19.2, 25.1), (23.2, 27.3), (25.3, 27.3), (27.5, 25.9), (28.3, 24.4), (28.3, 22.1), (26.8, 20), (21.6, 17.1), (16.8, 15.1), (14, 14.1)],
    [(-25.8, 103.2), (-25.7, 105.7), (-24, 108.6), (-21.1, 112.1), (-16.4, 116.5), (-11, 119.7), (-3.7, 121.9), (0, 122.3), (3.4, 122.2), (8.5, 121.3), (12.9, 119.9), (17.3, 117.6), (20.6, 115.1), (23.4, 112), (25.7, 108.1), (26.6, 105.6), (26.6, 103.7),
     (25.1, 101.2), (23.1, 100.4), (21.8, 100.4), (20.2, 101), (18.5, 103.1), (16.9, 106.8), (14.5, 109.5), (9.9, 112.4), (3.4, 114.1), (-1.1, 114.1), (-5.9, 112.9), (-10.7, 110.4), (-14.1, 107.3), (-17, 103.8), (-18.4, 101.5), (-20.7, 100.1),
     (-22.4, 100.1), (-25, 101.7)])]
STICKER = [(-8, 23, 60), (7.6, 22.9, 60), (11.2, 23.7, 60), (16.4, 25.7, 60), (19.3, 27.1, 60), (24.8, 30.5, 60), (25.95, 31.6, 60), (25.7, 33.2, 60), (24.1, 39.7, 60), (22.7, 47.6, 60), (22.1, 55.2, .8), (20.9, 56.2, .8), (15.3, 56.2, .8), (14.5, 55.7, 60),
           (13.3, 53.1, 60), (11.3, 51.3, 60), (9.7, 50.7, 60), (-9.8, 50.7, 60), (-12.2, 51.8, 60), (-13.5, 53.3, 60), (-14.5, 55.6, 60), (-15.1, 56.1, .8), (-27.5, 56.1, .8), (-28.5, 54, 60), (-27.5, 45.4, 60), (-26.9, 33, 60), (-26.3, 31.5, 60),
           (-17.6, 26, 60), (-13.1, 24, 60)]
PROFILE, SWITCH = (17.75, 77.8), (17.75, 92.2)       # 配置键；模式开关的滑块，停在 2.4 GHz
TEXT = (('RAZER', 1.8, -15.5, 29.8, .1), ('TM', .55, -7.6, 28.5), ('DEATHADDER', 1.8, -5.6, 29.8, -.05), ('V2', 1, 9.9, 29), ('PRO', 1.8, 11.9, 29.8), ('BC', 1.9, -22.65, 43.95, .1), ('NYCE', 1.15, -4.4, 47.4, .15),
        ('FCC ID: RWO-RZ010335', 1.25, 3, 43.4), ('IC: 8092D-RZ010335', 1.25, 3, 45.7), ('©RAZER INC.', 1.25, 9.9, 49.5), ('20K DPI OPTICAL', 1.35, -6.4, 76.5, -.03), ('Model No.: RZ01-0335', 1.2, -8.9, 79.3), ('Gaming Mouse', 1.2, -1.4, 81.4),
        ('P/No.: RZ01-03350100', 1.2, -8.3, 92.7, .05), ('Rating: 5V', 1.2, -8.3, 94.6), ('500mA', 1.2, 2.7, 94.6, .05), ('®', 1.1, -4.2, 97.3), ('Complies with', 1.15, -2.2, 97.5), ('CAN ICES-3 (B)/', 1.15, -2.2, 99.2), ('NMB-3(B)', 1.15, -2.2, 101),
        ('MADE IN THAILAND', 1.25, -7.6, 104.6), ('PROFILE', 1.35, 14.4, 68.4), ('BT', 1.4, 22, 87.6), ('OFF', 1.4, 22, 91.5), ('2.4', 1.4, 22, 95.1))


def marks(v):
    """认证标志"""
    bold = [[(-23.8, 54.2), (-23.8, 49), (-21.8, 49)], [(-23.8, 51.6), (-22.1, 51.6)], arc(-19.5, 51.6, 2.7, 45, 315), arc(-19.5, 51.6, 1.4, 45, 315)]        # FCC
    nom = [[(-14.5, 46), (-14.5, 41.6), (-12.7, 46), (-12.7, 41.6)], rounded([(-11.7, 41.5, .9), (-9.8, 41.5, .9), (-9.8, 46.1, .9), (-11.7, 46.1, .9), (-11.7, 43, 0)]), [(-8.8, 46), (-8.8, 41.6), (-7.75, 44.8), (-6.7, 41.6), (-6.7, 46)],
           [(-14.6, 40.4), (-6.6, 40.4)], [(-14.6, 47.2), (-6.6, 47.2)]]
    thin = [arc(-20.9, 43, 3.05, 0, 360), [(-4.4, 42), (-4.4, 41.2), (-2.2, 41.2)], [(-4.4, 44.2), (-4.4, 45.6), (1, 45.6)], [(-.2, 41.2), (.8, 41.2), (.8, 42.6)], arc(1.5, 40.5, .55, 0, 360), [(-.1, 93.7), (1.9, 93.7)], *([(t, 94.3), (t + .45, 94.3)] for t in (-.1, .67, 1.45))]
    arrows = v.stroke([[(-3.9, 43.1), (-2, 43.1)], [(-1.2, 41.8), (-1.2, 43.6)], [(-2.2, 44.5), (.2, 44.5)]], .75), v.mask([(-5.1, 43.1), (-3.8, 42.1), (-3.8, 44.1)], [(-1.2, 40.2), (-2.3, 41.6), (-.1, 41.6)], [(1.4, 44.5), (.1, 43.5), (.1, 45.5)])
    tooth = v.mask(box(-8.5, -4.4, 96.5, 102.2, 2.05)) - v.stroke([[(-7.6, 98), (-5.35, 100.6), (-6.45, 101.55), (-6.45, 97.15), (-5.35, 98.1), (-7.6, 100.7)]], .34)     # 蓝牙
    return np.maximum.reduce([v.stroke(bold, .72), v.stroke(nom, .66), v.stroke(thin, .24), *arrows, tooth.clip(0)])


def under(name, out):
    f = LOOKS[name]
    v = View(-MID - 32.5, 32.5 - MID, 0, 127.1)
    x, y = v.x, v.y
    dark, line = lin('060708'), lin('050506')
    hull, _, slot, sides = shape(v, -1)
    slot &= y < 21.8
    nose = v.mask(rounded([*STRIP[:5], (4.2, 7.5, 0), (-4.2, 7.5, 0)]))
    hull |= v.mask(box(-6, 6, 21.7, 66, 0))
    solid = hull | sides[0] | sides[1] | v.mask(np.array(CLEFT) * [-1, 1]) | nose | slot & (y > 3.2)
    v.put(solid, dark)
    for s in sides:
        v.put(s, shell(v.normal(1.6 * np.sqrt(np.clip(depth(s) / 1.1, 0, 1)) - .35 * x), DUSK) * .8)
    v.put(hull, shell(v.normal(-bevel(depth(hull), 3) * 1.2, .5), DUSK) * .86)
    # 前端：按键伸出来一条唇，下面是往后收的斜面，开槽两侧也是斜面
    face = hull & v.mask(np.vstack([[(-34.5, 14.2), (-60, -9), (60, -9), (35.6, 14.6)], BAND[1][:1], EDGE[1][::-1], EDGE[0], BAND[0][:1]]))
    v.put(face, shell(v.normal((.55 * y - .008 * np.abs(x) ** 1.5).astype(np.float32)), DUSK) * (.76 + .24 * np.clip((20 - y) / 14, 0, 1))[..., None])
    lip = face & ~np.roll(hull, round(1.4 * K), 0)
    v.put((distance_transform_edt(~lip) / K < .3) & face, dark)
    v.put(lip, shell(v.normal(-bevel(depth(lip), .6)), DUSK) * .84)
    v.put(face & (np.abs(x) < 6.2) & (y > 1.4), shell(v.normal(.6 * np.abs(x)), DUSK) * .42)
    v.put(v.stroke([[(-34.4, 14.2), *BAND[0][:1], EDGE[0][-1]], [(35.5, 14.6), *BAND[1][:1], EDGE[1][-1]]], .14) * solid, line)
    # 开槽里：前鼻底下、插线口、后面一段槽底
    floor = slot & (y > 13)
    v.put(depth(floor) > .16, shell(v.normal(bevel(depth(floor), .8)), f.base) * np.clip(.85 - (y - 13) / 20, 0, 1)[..., None])
    v.put(nose, shell(v.normal((.35 * y - bevel(depth(nose), .5)).astype(np.float32)), DUSK) * (.8 - .05 * y)[..., None])
    # 侧面胶皮的下缘和底板
    base = v.mask(np.vstack([EDGE[0], spline(BASE[0], 900), spline(BASE[1], 900)[::-1], EDGE[1][::-1]])) & ~slot
    band = v.mask(np.vstack([chaikin(BAND[0]), chaikin(BAND[1])[::-1]])) & hull & ~base
    slope = distance_transform_edt(~base) / K
    v.put((distance_transform_edt(~band) / K < .14) & hull & ~face, dark)
    shine = .0055 + .024 * np.exp(-((y - 42) / 20) ** 2) * np.clip(slope / 2.6, .15, 1) + .014 * np.exp(-((slope - 2.4) / .5) ** 2) * np.clip((y - 60) / 30, 0, 1)
    v.put(band, shine[..., None] * SOOT.color)
    v.put((slope < .16) & hull, line)
    shade = (1.06 - .12 * y / 127)[..., None]
    paint = lambda m, r=.5, k=1.: shell(v.normal(-bevel(depth(m), r), .1), f.base) * shade * k
    v.put(gaussian_filter(base.astype(np.float32), .06 * K), paint(base))

    def inset(m, k, w=.13):
        """嵌在底板上的一块，外面一圈细缝"""
        v.put((distance_transform_edt(~m) / K < w) & ~m, line)
        v.put(m, paint(m, .3, k))

    # 贴纸，上面一条白底条码
    card, ink = v.mask(rounded(STICKER)), lin('1D2026')
    inset(card, .82)
    v.put(card & (y > 30.6) & (y < 38.7), lin('A9AEB2'))
    bars = np.random.default_rng(7).random(127) < .48
    v.put(bars[((x + 18.3) / .28).astype(int).clip(0, 126)] & (np.abs(x + .5) < 17.7) & (y > 32) & (y < 35.8), ink)
    v.put(label(v, 'S/N: PM20WWAAAAXXXXX', 1.4, -12.5, 38, .1), ink)
    # 中间的下沉槽
    trough = v.mask(box(-13.2, 13, 51.3, 107.8, 3.6))
    v.put(gaussian_filter(trough.astype(np.float32), .06 * K), shell(v.normal(1.3 * bevel(depth(trough), 1), .12), f.base) * shade * .86)
    # 接收器仓盖，左边是抠手的弧
    door, thumb = v.mask(box(-29.6, -14.6, 68.4, 96.2, 1.6)), np.hypot(x + 24.5, y - 82.4) < 7.5
    v.put(thumb & ~door, (.004 + .016 * np.clip((y - 77) / 11, 0, 1) ** 2)[..., None] * SOOT.color)
    inset(door, .86, .16)
    v.put(v.mask(box(-28.6, -27.4, 71, 93.5, .55)), dark)
    # 充电触点
    inset(v.mask(box(-6.9, 6.9, 82.4, 89.2, 3.4)), .8)
    for c in (-3.55, 3.55):
        far = np.hypot(x - c, y - 85.8)
        v.put(gaussian_filter((far < 2.95).astype(np.float32), .1 * K), dark * (1 + 2.5 * np.clip((y - 85.8) / 3, 0, 1))[..., None])
        n = v.normal(-bevel(np.clip(2.1 - far, 0, None), .35) + .5 * bevel(np.clip(1.15 - far, 0, None), .5), .06)
        v.put(far < 2.1, lin('BC9849') * (.75 - .7 * n[..., :1] - n[..., 1:2]))
    # 传感器：白框、深色窗口、开口
    stand = v.mask(box(-7.7, 7.7, 51.3, 72.9, 3.4, .8))
    v.put(gaussian_filter(np.roll(stand, round(.5 * K), 0).astype(np.float32), .35 * K) * trough * .8, dark)
    v.put(stand, paint(stand, 1.1, .6))
    pane, eye = v.mask(box(-3.5, 3.5, 55, 68.7, .4)), v.mask(box(-2.05, 2.05, 56.4, 62.4, .2, 2.05))
    for m in (*(v.mask(rounded(p)) for p in FEET), v.mask(box(-6.45, 6.45, 52.2, 71.5, 2.5, .5)) & ~pane):        # 脚贴和白框，比底板高出一点
        v.put(np.exp(-(distance_transform_edt(~m) / K / .24) ** 4) * ~m, line)
        n = v.normal(-bevel(depth(m), .5), .1)
        v.put(m, lin('C9CBD0') * (1 - .14 * n[..., 1:2] - .10 * n[..., :1] - .05 * y[..., None] / 127))
    v.put(pane & (depth(pane) > .14), paint(pane, .4, .9))
    v.put(eye, lin('0A0B0E') * (1.5 - .1 * (y - 56.4))[..., None])
    for b, h, tone in ((59.2, .45, '3A3F49'), (61.3, .5, '4A4F59')):       # 镜头和支架
        v.put(eye & (np.abs(y - b) < h) & (np.abs(x) < 1.6), lin(tone))
    v.put(np.exp(-((x + .3) ** 2 + (y - 58) ** 2) / .07) * .8, lin('A9B1BD'))
    # 配置键、指示灯、模式开关
    pill = lambda w, a, b: v.mask(box(PROFILE[0] - w, PROFILE[0] + w, a, b, w))
    cap = pill(2.1, 75, 80.7)
    for well, inner in ((pill(3.65, 73.4, 82.1), pill(2.25, 74.85, 80.85)), (pill(3.65, 85.3, 95.8), pill(2.2, 86.6, 94.4))):
        v.put(gaussian_filter(well.astype(np.float32), .1 * K), shell(v.normal(-.7 * np.minimum(depth(well), 1.4), .2), f.base) * .42)
        v.put(inner, dark)
    mesh = 1.7 * (1 + .45 * np.cos((x + y) * 7) * np.cos((x - y) * 7))
    v.put(cap, shell(v.normal(-bevel(depth(cap), .8)), f.base) * mesh[..., None])
    knob = np.hypot(x - SWITCH[0], y - SWITCH[1])
    v.put(knob < 2.05, shell(v.normal(-bevel(np.clip(2.05 - knob, 0, None), .7)), f.base) * 1.5)
    lamp = np.hypot(x - 17.7, y - 70.1)
    v.rgb += (.06 * np.exp(-(lamp / .9) ** 2))[..., None] * COOL
    v.put(lamp < .42, lin('E6EDF5'))
    v.put(np.maximum.reduce([label(v, *t) for t in TEXT] + [marks(v)]) * .9, lin('6E737B'))
    v.outline(solid, .8)
    v.a = solid.astype(np.float32)
    v.save(out / f'under-{name}.png', solid)
    stencil(v, cap, out / 'key-profile.png')


if __name__ == '__main__':
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for draw, names in ((top, LOOKS), (under, ['black'])):      # 原神款的底面没有资料，用黑色款的
        for name in names:
            if not sys.argv[2:] or f'{draw.__name__}-{name}' in sys.argv[2:]:
                draw(name, out)
