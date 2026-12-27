"""离机验证：在 Unicorn 里执行打过补丁的真实固件镜像。

跑的是镜像自己的启动搬运、HID 命令处理、配置块落盘/加载和载荷代码；
只有传感器 SPI、对齐帧同步的定时器、NV 存储、日志和内核调度原语用 Python 顶替。

  python emu.py patched.bin            自检：核对 SPI 事务、模式改道、断电保持、栈用量
  python emu.py patched.bin --serve [wired]   从标准输入逐行读十六进制 HID 报文，给 Rust 集成测试用

依赖：pip install unicorn（镜像由 `b-razer-mods image` 导出）
"""
import struct
import sys

from unicorn import *
from unicorn.arm_const import *

BASE = 0x0801C000
SLOT = 0x04008BE4
HANDLE, FAKE_HANDLE = 0x0400AA9C, 0x04070000
REPORT, PENDING = 0x04008670, 0x0400BE1C
LINK_STATE, SENSOR_READY = 0x0400BDCE, 0x0400BDF0
RF_RATE, RF_RESTART = 0x04008C73, 0x0400BDC7
EXITS = [0x0807A080, 0x0807A31E, 0x0807A5C4, 0x0807A868, 0x0807AC54]  # 最后一个在空闲唤醒函数里
IDLE, WAKE = 0x0807AC7C, 0x0807AC28
CALLS = [(0x08052AA0, 0), (0x08052B00, 0), (0x08052B38, 1), (0x08052B4E, 2), (0x08052B7C, 3), (0x08052BA8, 3)]
MODES = [0x08079DE8, 0x0807A09C, 0x0807A340, 0x0807A5E4]
MODE_E = 0x0807A888
# 主循环：检查该用哪个模式，和当前的不同就调用对应的模式函数
LOOP, LOOP_END, LOOP_R6 = 0x08052A80, 0x08052AD6, 0x04008C70
LOOP_SEM = 0x0400442C  # 主循环等的信号量
SENSOR_ON, BEAT_DONE, BATTERY = 0x0400BDEF, 0x0400C3F2, 0x0400BE13
# Mode A..D、E 结束时的 (b24:41, b24:46, b6:57)
MODE_REGS = [(0x11, 0x80, 0x64), (0x12, 0, 0x32), (0x13, 0, 0x19), (0x14, 0, 0x19), (0x14, 0, 0x0D)]
REGS = [UC_ARM_REG_R4, UC_ARM_REG_R5, UC_ARM_REG_R6, UC_ARM_REG_R7, UC_ARM_REG_R8, UC_ARM_REG_R9, UC_ARM_REG_R10, UC_ARM_REG_R11]
STACK = 0x04078000
RETURN = 0x04079000


class Firmware:
    def __init__(self, image, nv=None, wired=True):
        self.nv = {} if nv is None else nv
        self.wired, self.event = wired, None
        self.sensor, self.bank, self.log, self.awake = {}, 0, [], 0
        self.fail_after, self.beats, self.woken = None, 0, False
        self.locked, self.unlocked_spi = 0, False
        self.set_mode(0)
        u = self.u = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        u.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M33)
        u.mem_map(0x04000000, 0x80000)
        u.mem_map(0x06000000, 0x20000)
        u.mem_map(0x08000000, 0x200000)
        u.mem_map(0x42000000, 0x400000)
        u.mem_map(0xE0000000, 0x200000)
        u.mem_write(BASE, image)
        self.stubs = {
            0x08079AE0: self.sensor_write,
            0x08079D0C: self.sensor_read,
            0x08079B5C: lambda *a: self.wake(1),
            0x08079C3C: lambda *a: self.wake(-1),
            0x08090AB8: lambda *a: self.lock(1),
            0x08090B54: lambda *a: self.lock(-1),
            0x08051744: self.nv_write,
            0x0805177C: self.nv_read,
            0x08079C88: lambda *a: 0,  # 传感器批量写
            0x08052D00: lambda pin, *a: pin == 0x19 and self.wired,  # 读 GPIO；0x19 = USB 供电
            0x08053410: self.post_rate,
            0x0808F7C0: self.sem_give,
            # 帧同步对齐用的拍子：等一拍、发一拍、批量读、准备定时器、用定时器数完 40 拍
            0x08051D80: lambda *a: 1,
            0x080C577E: lambda *a: self.beat(1),
            0x08079DA0: lambda *a: 0,
            0x08051DF4: lambda *a: self.beat_flag(0),
            0x08051E48: lambda *a: self.beat(40) or self.beat_flag(1),
            **dict.fromkeys([
                0x080CEA48, 0x080CE2D0, 0x04022BB4, 0x04022BE4,  # 日志（后两个在 RAM 里）
                0x080CE4E0,  # 延时
                0x080913B0, 0x08091428, 0x080CE6E8,  # 唤醒等待者、提交工作项
                0x0808C7B4, 0x0808C804, 0x08052CCC,  # 退出低功耗、按回报率调 CPU 频率
            ], lambda *a: 0),
        }
        self.trace_calls = {}
        self.min_sp = STACK
        u.hook_add(UC_HOOK_CODE, self.on_code)
        u.reg_write(UC_ARM_REG_SP, STACK)
        u.emu_start(BASE + 0x209, BASE + 0x2A0, count=3_000_000)  # 启动代码：搬运 .data、清 .bss
        assert u.reg_read(UC_ARM_REG_PC) == BASE + 0x2A0, "启动搬运没跑完"
        u.mem_write(HANDLE, struct.pack("<I", FAKE_HANDLE))
        self.call(0x08055FA4)  # 从 NV 加载配置块，缺失或 CRC 错就装出厂默认
        u.mem_write(LINK_STATE, bytes([4 if wired else 1]))
        u.mem_write(SENSOR_READY, b"\1")
        u.mem_write(SENSOR_ON, b"\1")
        u.mem_write(BATTERY, bytes([171]))  # 67%；电量是 0 的话，1000 Hz 及以下会进低电量模式
        self.run(0x0807CA8A, 0x0807CAAE)  # 传感器初始化的末段：恢复抬起高度
        self.main_loop()

    def set_mode(self, m):
        div, lock, period = MODE_REGS[m]
        self.sensor |= {
            (0, 0x40): 0x83, (0, 0x56): 0, (5, 0x44): 0x44, (6, 0x6B): 0xE8, (12, 0x4D): 2, (24, 0x54): 0x20,
            (24, 0x40): 0x41, (24, 0x41): div, (24, 0x46): lock, (6, 0x57): period, (6, 0x53): 2, (7, 0x40): 0x40,
            (0, 0): 0x5A,
        }

    def main_loop(self):
        self.u.reg_write(UC_ARM_REG_R6, LOOP_R6)
        self.run(LOOP, LOOP_END)
        assert self.awake == 0 and self.bank == 0 and self.locked == 0

    def wake_loop(self):
        """主循环的优先级比处理 HID 命令的线程高，收到信号就会先跑完一轮。"""
        if self.woken:
            self.woken = False
            self.main_loop()

    # ---- 顶替的底层函数 ----
    def sem_give(self, sem, *_):
        self.woken |= sem == LOOP_SEM
        return 0

    def beat(self, n):
        self.beats += n
        return 0

    def beat_flag(self, v):
        self.u.mem_write(BEAT_DONE, bytes([v]))
        return 0

    def broken(self):
        if self.fail_after is None:
            return False
        self.fail_after -= 1
        return self.fail_after == -1  # 只坏一次，之后的事务都会成功

    def sensor_write(self, handle, reg, val, _):
        assert handle == FAKE_HANDLE and self.awake > 0 and reg < 0x80 and val < 0x100, (hex(handle), self.awake, reg, val)
        self.unlocked_spi |= not self.locked
        if self.broken():
            return 0xFFFFFFFB
        self.log.append(("w", self.bank, reg, val))
        if reg == 0x7F:
            self.bank = val
        else:
            self.sensor[self.bank, reg] = val
        return 0

    def sensor_read(self, handle, reg, out, _):
        assert handle == FAKE_HANDLE and self.awake > 0 and reg < 0x7F
        if self.broken():
            return 0xFFFFFFFB
        v = self.sensor.get((self.bank, reg), 0)
        self.log.append(("r", self.bank, reg, v))
        self.u.mem_write(out, bytes([v]))
        return 0

    def wake(self, d):
        self.awake += d
        assert self.awake in (0, 1), "唤醒/释放不成对"
        return 0

    def lock(self, d):
        self.locked += d
        assert self.locked >= 0, "调度器解锁次数多于上锁"
        return 0

    def nv_write(self, index, key, ptr, size):
        assert not self.locked, "锁着调度器写 Flash"
        self.nv[key] = bytes(self.u.mem_read(ptr, size))
        return 1

    def nv_read(self, index, key, ptr, size):
        if len(self.nv.get(key, b"")) != size:
            return 0
        self.u.mem_write(ptr, self.nv[key])
        return 1

    def post_rate(self, hz, *_):
        self.event = hz
        return 0

    def rate_event(self):
        """回报率切换在真机上由无线/USB 任务异步完成，然后回调 0x080532E0；这里直接补上回调。"""
        if self.u.mem_read(RF_RESTART, 1)[0]:  # 无线升速：链路按新速率重建后回调
            self.u.mem_write(RF_RESTART, b"\0")
            self.event = 8000 // self.u.mem_read(RF_RATE, 1)[0]
        if self.event:
            ev = bytes(8) + bytes([0 if self.wired else 1, 0]) + struct.pack("<H", self.event)
            self.event = None
            self.u.mem_write(RETURN + 0x100, ev)
            self.call(0x080532E0, RETURN + 0x100)
            self.main_loop()  # 原厂定时器 0x08052060 每一拍都会唤醒主循环

    def stage(self, n):
        """无线协处理器执行按键动作 06/03 后发来的事件；它只检查 n <= 5，固件也不和档位数比较。"""
        self.u.mem_write(RETURN + 0x100, bytes([n - 1]))
        self.u.reg_write(UC_ARM_REG_R1, 1)
        self.u.reg_write(UC_ARM_REG_R2, RETURN + 0x100)
        self.call(0x080521F0, 3)

    # ---- 执行 ----
    def on_code(self, u, pc, size, _):
        self.min_sp = min(self.min_sp, u.reg_read(UC_ARM_REG_SP))
        if pc in self.trace_calls:
            self.trace_calls[pc] += 1
            u.reg_write(UC_ARM_REG_PC, u.reg_read(UC_ARM_REG_LR))
        elif pc in self.stubs:
            args = [u.reg_read(r) for r in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)]
            u.reg_write(UC_ARM_REG_R0, self.stubs[pc](*args) & 0xFFFFFFFF)
            for r in (UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_R12):
                u.reg_write(r, 0xDEADBEEF)  # 调用者保存寄存器一律作废
            u.reg_write(UC_ARM_REG_PC, u.reg_read(UC_ARM_REG_LR))

    def run(self, start, stop, r0=0):
        u = self.u
        u.reg_write(UC_ARM_REG_SP, STACK)
        u.reg_write(UC_ARM_REG_LR, RETURN | 1)
        u.reg_write(UC_ARM_REG_R0, r0)
        self.min_sp = STACK
        u.ctl_flush_tb()  # 跑过的代码有缓存，不清掉就不理会新的停止位置
        try:
            u.emu_start(start | 1, stop, count=2_000_000)
        except UcError as e:
            raise RuntimeError(f"{e} pc={u.reg_read(UC_ARM_REG_PC):#x} lr={u.reg_read(UC_ARM_REG_LR):#x}") from None
        pc = u.reg_read(UC_ARM_REG_PC)
        if pc != stop:
            raise RuntimeError(f"没跑到 {stop:#x}，停在 {pc:#x} lr={u.reg_read(UC_ARM_REG_LR):#x}")
        return STACK - self.min_sp

    def call(self, addr, r0=0):
        return self.run(addr, RETURN, r0)

    def hid(self, frame):
        """frame 是主机侧 91 字节报文；返回同格式的应答。走固件真正的命令路由。"""
        u = self.u
        u.mem_write(REPORT, frame[1:91])
        u.mem_write(PENDING, b"\1")
        self.stack = self.run(0x08055DFC, 0x08055E68)
        assert self.awake == 0 and self.bank == 0 and self.locked == 0
        reply = b"\0" + bytes(u.mem_read(REPORT, 90))
        self.wake_loop()
        return reply

    def shutdown(self):
        self.call(0x08056320, 0)  # 固件休眠/关机前的“全部落盘”
        return self

    def reboot(self, image):
        return Firmware(image, self.nv, self.wired)


SYNC = [(24, 0x40), (24, 0x41), (24, 0x46), (6, 0x57), (6, 0x53)]


def frame(cls, cmd, args, size=None, tx=0x1F):
    r = bytearray(91)
    r[2], r[6], r[7], r[8] = tx, len(args) if size is None else size, cls, cmd
    r[9:9 + len(args)] = bytes(args)
    for b in r[3:89]:
        r[89] ^= b
    return bytes(r)


def expected(slot, regs):
    """应有的事务序列，不看 Rust 代码单独写一遍。"""
    magic, flags, dz, la, lb = slot[:5]
    s, log, bank = dict(regs), [], [0]

    def w(b, r, v):
        if bank[0] != b or b is None:
            log.append(("w", bank[0], 0x7F, b))
            bank[0] = b
        log.append(("w", b, r, v))
        s[b, r] = v

    def rd(b, r):
        if bank[0] != b:
            log.append(("w", bank[0], 0x7F, b))
            bank[0] = b
        log.append(("r", b, r, s[b, r]))
        return s[b, r]

    if magic != 0xA5:
        return [], s
    log.append(("w", 0, 0x7F, 0))
    w(0, 0x40, rd(0, 0x40) & 0x7F | (flags & 1) << 7)
    w(0, 0x56, 0x0D if flags & 2 else 0)
    w(5, 0x44, rd(5, 0x44) & 0xBF | (0x40 if flags & 4 else 0))
    w(6, 0x6B, rd(6, 0x6B) & 0xC0 | dz & 0x3F)
    w(12, 0x4D, la)
    w(24, 0x54, lb)
    log.append(("w", bank[0], 0x7F, 0))
    return log, s


def selftest(image):
    fw = Firmware(image)
    u = fw.u
    checks = 0

    # 1. 模式出口钩子：全部标志 × 五种寄存器状态
    worst = 0
    for flags in range(32):
        for m in range(5):
            slot = bytes([0xA5, flags, 0x3F - flags, 7, 9, 0, 0, 0])
            for active in (True, False):
                raw = slot if active else b"\0" + slot[1:]
                u.mem_write(SLOT, raw)
                fw.set_mode(m)
                fw.log, fw.awake, fw.unlocked_spi = [], 1, False
                keep = [0x11110000 + i for i in range(8)]
                for r, v in zip(REGS, keep):
                    u.reg_write(r, v)
                want, regs = expected(raw, fw.sensor)
                site = EXITS[m]
                worst = max(worst, fw.run(site, site + 4))
                assert fw.log == want, (flags, m, fw.log, want)
                assert fw.sensor == regs and fw.awake == 0 and fw.bank == 0 and fw.locked == 0 and not fw.unlocked_spi
                assert [u.reg_read(r) for r in REGS] == keep, "破坏了被调用者保存寄存器"
                assert u.reg_read(UC_ARM_REG_SP) == STACK
                checks += 1

    # 1b. 把原厂模式函数从头跑到尾，核对它打开帧同步的那几步实际写了什么
    start = lambda div, on: [(0x40, 0)] + [(0x40, on and 0x11), (0x43, on and 0x80), (0x43, 0), (0x41, div), (0x40, on and 0x41)]
    for m, entry in enumerate(MODES + [MODE_E]):
        div, lock, period = MODE_REGS[m]
        base = None
        for magic, flags in [(0, 0x18)] + [(0xA5, f) for f in range(32)]:
            u.mem_write(SLOT, bytes([magic, flags, 0x28, 2, 0x20, 0, 0, 0]))
            fw.sensor = {(0, 0): 0x5A, (5, 0x44): 0x44, (6, 0x6B): 0x28}
            fw.log, fw.awake, fw.beats, fw.unlocked_spi = [], 0, 0, False
            for r in REGS:
                u.reg_write(r, 0x33330000)
            worst = max(worst, fw.call(entry))
            assert all(u.reg_read(r) == 0x33330000 for r in REGS), "破坏了被调用者保存寄存器"
            assert fw.awake == 0 and fw.bank == 0 and fw.locked == 0 and not fw.unlocked_spi and fw.beats == 40
            ours = magic == 0xA5 and m < 4  # Mode E（低电量）完全不动
            on, fast = not (ours and flags & 0x10), ours and flags & 8 and m == 0
            want = 0x10 if fast else div
            got = [(r, v) for op, b, r, v in fw.log if op == "w" and b == 24 and r in (0x40, 0x41, 0x43)]
            assert got == start(want, on), (m, flags, got)
            assert [fw.sensor[k] for k in SYNC] == [on and 0x41, want, lock, period, 2], (m, flags)
            # 除了这几步和末尾重放的手感设置，其余写入必须和原厂一模一样
            rest = [e for e in fw.log if e[1:3] not in ((24, 0x40), (24, 0x41), (24, 0x43))]
            base = base or rest
            assert rest[:len(base)] == base and (magic == 0xA5 or rest == base), (m, flags)
            checks += 1

    # 2. SPI 的第 n 步出错：之后只允许再选回 bank 0，总线和锁照样释放
    raw = bytes([0xA5, 0x1F, 1, 2, 3, 4, 0, 0])
    u.mem_write(SLOT, raw)
    fw.set_mode(0)
    want, _ = expected(raw, fw.sensor)
    for n in range(len(want)):
        fw.set_mode(0)
        fw.log, fw.awake, fw.bank, fw.fail_after = [], 1, 0, n
        fw.run(EXITS[0], EXITS[0] + 4)
        last = n == len(want) - 1  # 坏的就是最后那次选回 bank 0，没有后续
        assert fw.log[:n] == want[:n] and [e[2:] for e in fw.log[n:]] == [(0x7F, 0)] * (not last), (n, fw.log)
        assert fw.awake == 0 and fw.locked == 0
        fw.fail_after, fw.bank = None, 0
        checks += 1

    # 空闲再唤醒：原厂会强行禁用休息模式，槽必须重新生效；空槽保持原厂行为
    for raw, rest_off in (bytes([0xA5, 4, 0x28, 2, 0x20, 0, 0, 0]), 0), (bytes(8), 0x80):
        u.mem_write(SLOT, raw)
        fw.set_mode(0)
        fw.call(IDLE)
        assert fw.sensor[0, 0x40] & 0x80 == 0
        fw.call(WAKE)
        assert fw.sensor[0, 0x40] & 0x80 == rest_off, (raw.hex(), hex(fw.sensor[0, 0x40]))
        assert fw.awake == 0 and fw.bank == 0 and fw.locked == 0
        checks += 1

    # 3. 模式改道：每个调用点 × 每个 fps 取值
    for fps in range(6):
        for magic in (0xA5, 0):
            u.mem_write(SLOT, bytes([magic, 5, 0, 0, 0, fps, 0, 0]))
            for site, mode in CALLS:
                fw.trace_calls = dict.fromkeys(MODES, 0)
                for r in REGS:
                    u.reg_write(r, 0x22220000)
                worst = max(worst, fw.run(site, site + 4))
                want = mode if magic == 0 else {2: min(mode, 1), 3: 0, 4: 0}.get(fps, mode)
                assert [fw.trace_calls[m] for m in MODES] == [int(i == want) for i in range(4)], (hex(site), fps)
                assert all(u.reg_read(r) == 0x22220000 for r in REGS)
                fw.trace_calls = {}
                checks += 1
    # 句柄还没初始化时不得碰 SPI
    u.mem_write(SLOT, bytes([0xA5, 0x1F, 0, 0, 0, 0, 0, 0]))
    u.mem_write(HANDLE, bytes(4))
    fw.log, fw.awake = [], 1
    fw.run(EXITS[0], EXITS[0] + 4)
    assert fw.log == [] and fw.awake == 0
    u.mem_write(HANDLE, struct.pack("<I", FAKE_HANDLE))

    # 4. HID 命令，经由固件真正的路由；保存后立即断电重启，由固件自己验 CRC 加载
    fw = Firmware(image)
    hid = lambda *a, **k: fw.hid(frame(*a, **k))
    assert hid(0, 0x87, [0] * 4)[9:12] == image[0xC2125:0xC2128]
    assert hid(0x0B, 0x8E, [0] * 6)[9:15] == bytes([4, 0, 0, 0, 8, 0x12]), "原厂 0B:8E 应答变了"
    fw.unlocked_spi = False  # 原厂启动时的 SPI 操作不上锁，从这里开始只看载荷
    assert hid(0x0B, 0x86, [2, 0, 0, 0])[9:13] == bytes([0xAA, 0, 0, 0x5A])
    assert hid(0x0B, 0x86, [4] + [0] * 6)[9:16] == bytes([0xAA] + [0] * 6)
    r = hid(0x0B, 0x86, [3, 0x1D, 0, 2, 2, 4])
    hid_stack = fw.stack
    assert not fw.unlocked_spi, "HID 命令没锁调度器就访问了传感器"
    assert (r[1], r[9]) == (2, 0xAA)
    assert [fw.sensor[k] for k in SYNC] == [0, 0x10, 0x80, 0x64, 2], "保存后没有马上重新进入模式"
    fw = fw.reboot(image)
    assert [fw.sensor[k] for k in SYNC] == [0, 0x10, 0x80, 0x64, 2], "重启后没有按设置进入模式"
    assert hid(0x0B, 0x86, [4] + [0] * 6)[9:16] == bytes([0xAA, 0xA5, 0x1D, 0, 2, 2, 4]), "断电后槽丢失"
    # 开回帧同步要等重启；只改手感不重新进入模式
    for args, want in ([3, 0x0D, 0, 2, 2, 4], [0, 0x10]), ([3, 0x0C, 0, 2, 2, 4], [0, 0x10]):
        fw.beats = 0
        assert hid(0x0B, 0x86, args)[1] == 2
        assert [fw.sensor[k] for k in SYNC[:2]] == want and fw.beats == 0
    fw = fw.reboot(image)
    assert [fw.sensor[k] for k in SYNC] == [0x41, 0x10, 0x80, 0x64, 2]
    # 传感器休眠时保存：先不动它，醒来后主循环再转一轮就生效
    fw.u.mem_write(SENSOR_ON, b"\0")
    assert hid(0x0B, 0x86, [3, 0x14, 0, 2, 2, 0])[1] == 2
    assert fw.sensor[24, 0x40] == 0x41
    fw.u.mem_write(SENSOR_ON, b"\1")
    fw.main_loop()
    assert [fw.sensor[k] for k in SYNC] == [0, 0x11, 0x80, 0x64, 2]
    # 低电量模式里保存：扫描率和帧同步保持原厂
    low = Firmware(image, wired=False)
    low.u.mem_write(BATTERY, b"\0")
    low.hid(frame(0x0B, 0x86, [3, 0x10, 0x28, 2, 0x20, 0]))
    assert [low.sensor[k] for k in SYNC] == [0x41, 0x14, 0, 0x0D, 2]
    for bad in ([1, 0x20, 0, 0], [1, 0, 0x7F, 0], [3, 0x20, 0, 0, 0, 0], [3, 0, 0x40, 0, 0, 0], [3, 0, 0, 0, 0, 5]):
        fw.log = []
        assert hid(0x0B, 0x86, bad)[1] == 3 and fw.log == []
    assert hid(0x0B, 0x86, [9])[1] == 5
    assert hid(0x0B, 0x87, [0])[1] in (3, 5)
    assert hid(0x0B, 0x86, [3, 0xFF])[1] == 2
    fw = fw.reboot(image)
    assert hid(0x0B, 0x86, [4] + [0] * 6)[9:16] == bytes([0xAA] + [0] * 6), "清槽没有落盘"
    print(f"通过：{checks} 组钩子场景；钩子栈用量 ≤ {worst} 字节，HID 命令栈用量 {hid_stack} 字节（均不含被顶替的底层函数）")


def serve(image, wired):
    fw = Firmware(image, wired=wired)
    for line in sys.stdin:
        line = line.strip()
        if line == "reboot":
            fw = fw.shutdown().reboot(image)
            print("ok", flush=True)
            continue
        if line.startswith("stage "):  # 按键动作“跳到第 N 档”，固件不检查 N 是否超过档位数
            fw.stage(int(line[6:]))
            print("ok", flush=True)
            continue
        try:
            reply = fw.hid(bytes.fromhex(line)).hex()
            fw.rate_event()
            print(reply, flush=True)
        except Exception as e:  # 让 Rust 端看到原因而不是管道断开
            print(f"error {type(e).__name__} {e}", flush=True)


if __name__ == "__main__":
    data = open(sys.argv[1], "rb").read()
    serve(data, "wired" in sys.argv) if "--serve" in sys.argv else selftest(data)
