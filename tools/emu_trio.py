"""在模拟器里跑 Viper V4 Pro 以外几款的鼠标固件，原厂的和打过补丁的都行。给 Rust 集成测试用。

用法：python tools/emu_trio.py <鼠标固件.bin> --serve wired|dongle|wireless
dongle 最高 1000 Hz，wireless 最高 8000 Hz（两款 V2 Pro 只到 1000）。每行读一条，回一行：
  91 字节报文（十六进制）        交给固件处理，回应答
  reboot                        存盘、重启
  run <起> <止> [r0 r1 …]       从某处跑到某处，止是 0 就跑到函数返回
  poke <地址> <字节>            peek <地址> <长度>
  regs                          传感器寄存器，每个写成“bank 寄存器 值”
启动搬运、读设置、命令处理、存盘都是固件自己的代码；无线收发和接收器没有模拟。
"""
import struct
import sys

from unicorn import (UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_INTR, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE, UC_MEM_READ,
                     UC_MODE_MCLASS, UC_MODE_THUMB, Uc)
from unicorn.arm_const import (UC_ARM_REG_BASEPRI, UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_PRIMASK, UC_ARM_REG_R0,
                               UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_SP, UC_CPU_ARM_CORTEX_M4,
                               UC_CPU_ARM_CORTEX_M33)

ARGS = UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3
STACK = 0x1000  # 主循环的栈，每款都不小于这么多


class Mouse:
    def __init__(self, image, link, store=None):
        self.image, self.link, self.store = image, link, store
        self.uc = uc = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        uc.ctl_set_cpu_model(self.CPU)
        for base, size in self.MEMORY:
            uc.mem_map(base, size)
        self.stack = struct.unpack_from("<I", image)[0]
        self.bank, self.sensor = 0, {(0, 0): self.CHIP}  # 寄存器按 bank 存，写 7F 换 bank；0 号是芯片编号
        self.boot()
        for f in self.SENSOR:
            uc.hook_add(UC_HOOK_CODE, self.check_guard, begin=f, end=f)

    def check_guard(self, uc, at, *_):
        """载荷读写传感器之前必须已经挡住读位移的代码，否则它会读错 bank。"""
        back = uc.reg_read(UC_ARM_REG_LR) & ~1
        if not 0 <= back - self.PAYLOAD[0] < self.PAYLOAD[1] or self.guarded():
            return
        # 载荷调用的原厂函数最后也可能跳到这里，返回地址一样，那不归载荷管
        hi, lo = struct.unpack("<HH", uc.mem_read(back - 4, 4))
        s = hi >> 10 & 1
        far = s << 24 | (lo >> 13 & 1 ^ s ^ 1) << 23 | (lo >> 11 & 1 ^ s ^ 1) << 22 | (hi & 0x3FF) << 12 | (lo & 0x7FF) << 1
        if hi >> 11 != 0x1E or back + far - (s << 25) == at:
            self.fault = "载荷读写传感器时，中断没有按要求开关"
            uc.emu_stop()

    def run(self, start, stop=0, *args):
        uc, stop, self.fault = self.uc, stop or self.STOP, None
        for reg, v in zip(ARGS, args):
            uc.reg_write(reg, v)
        uc.reg_write(UC_ARM_REG_SP, self.stack - 0x400)
        uc.reg_write(UC_ARM_REG_LR, self.STOP | 1)
        self.before_run()
        uc.ctl_flush_tb()  # 跑过的代码有缓存，不清掉就不理会新的停止位置
        uc.emu_start(start | 1, stop, count=20_000_000)
        assert not self.fault, self.fault
        assert uc.reg_read(UC_ARM_REG_PC) == stop, f"{start:#x} 没有跑完，停在 {uc.reg_read(UC_ARM_REG_PC):#x}"
        assert self.bank == 0, f"{start:#x} 跑完停在 bank {self.bank}"

    def before_run(self):
        pass

    def write(self, reg, val):
        if reg == 0x7F:
            self.bank = val
        else:
            self.sensor[self.bank, reg] = val

    def command(self, report):
        self.uc.mem_write(self.REPORT, report[1:])
        self.uc.mem_write(self.PENDING, b"\x01")
        self.run(self.DISPATCH)
        reply = b"\0" + bytes(self.uc.mem_read(self.REPORT, 90))
        self.after_command()
        return reply

    def serve(self, line):
        """执行一行，返回 (接着用的鼠标, 应答)。"""
        word, *rest = line.split()
        if word == "reboot":
            return type(self)(self.image, self.link, self.save()), "ok"
        if word == "run":
            self.run(*(int(x, 16) for x in rest))
            return self, "ok"
        if word == "poke":
            self.uc.mem_write(int(rest[0], 16), bytes.fromhex(rest[1]))
            return self, "ok"
        if word == "peek":
            return self, self.uc.mem_read(int(rest[0], 16), int(rest[1], 16)).hex()
        if word == "regs":
            return self, " ".join(f"{b:02x}{r:02x}{v:02x}" for (b, r), v in sorted(self.sensor.items()))
        return self, self.command(bytes.fromhex(word)).hex()


class Nrf52(Mouse):
    """V2、V3 几款：nRF52840，传感器挂在 SPIM3 上，设置直接写内部 Flash。"""
    CPU, STOP = UC_CPU_ARM_CORTEX_M4, 0xF0000
    MEMORY = [(0, 0x100000), (0x10000000, 0x2000), (0x20000000, 0x40000), (0x40000000, 0x80000),
              (0x50000000, 0x10000), (0xE0000000, 0x100000)]
    SPI_START, SPI_RX, SPI_TX, ERASE = 0x4002F010, 0x4002F534, 0x4002F544, 0x4001E508

    def attach(self):
        """外设。"""
        uc = self.uc
        uc.mem_write(self.SETTINGS[0], self.store or b"\xFF" * self.SETTINGS[1])
        self.polls = {}
        uc.hook_add(UC_HOOK_MEM_READ, self.poll, begin=0x40000000, end=0x5FFFFFFF)
        uc.hook_add(UC_HOOK_MEM_WRITE, self.spi, begin=self.SPI_START, end=self.SPI_START)
        uc.hook_add(UC_HOOK_MEM_WRITE, lambda uc, a, b, c, page, _: uc.mem_write(page, b"\xFF" * 0x1000), begin=self.ERASE, end=self.ERASE)

    def before_run(self):
        self.polls.clear()

    def guarded(self):
        return self.uc.reg_read(UC_ARM_REG_BASEPRI) == self.MASK

    def poll(self, uc, access, addr, size, value, _):
        """等外设就绪的循环：同一条指令反复读同一个地址，就让它读到 1。"""
        key = uc.reg_read(UC_ARM_REG_PC), addr
        self.polls[key] = self.polls.get(key, 0) + 1
        if access == UC_MEM_READ and self.polls[key] > 50:
            uc.mem_write(addr, b"\x01\0\0\0")

    def spi(self, uc, *_):
        tx, sent = struct.unpack("<II", uc.mem_read(self.SPI_TX, 8))
        rx, want = struct.unpack("<II", uc.mem_read(self.SPI_RX, 8))
        if sent:
            reg, val = uc.mem_read(tx, 2)
            if reg & 0x80:
                assert (sent, want) == (2, 0)
                self.write(reg & 0x7F, val)
            self.reg = reg
        if want:  # 发和收可以是同一次传输：收到的前几个字节没用；也可以分两次
            got = bytes(self.sensor.get((self.bank, self.reg + i), 0) for i in range(want - sent))
            uc.mem_write(rx, bytes(sent) + got)
        uc.mem_write(self.SPI_DONE, b"\x01")

    def save(self):
        """鼠标闲下来时固件自己会存盘。"""
        while self.uc.mem_read(self.DIRTY, 1) != b"\0":
            self.uc.mem_write(self.SAVE_DELAY, b"\0\0")
            self.run(self.SAVE)
        return bytes(self.uc.mem_read(*self.SETTINGS))

    def after_command(self):
        pass


class ViperV3Pro(Nrf52):
    CHIP = 0x59
    RESET = 0x10200                      # 启动代码，会把大半个固件搬进内存
    PAYLOAD, SENSOR, MASK = (0x2002CF1C, 852), (0x20030934, 0x200308E8), 0x80
    DISPATCH, LOAD, SAVE, LOD_BOOT = 0x2002E5FC, 0x2002AF3C, 0x2002F13C, 0x20020E3C
    PENDING, REPORT = 0x2000003D, 0x200004B8  # 有新命令；报文缓冲，不含报告号
    LINK, HUB, BATTERY = 0x20000044, 0x20000047, 0x200000FA  # 1 无线 4 有线；1 普通接收器，大于 1 是 8K 接收器
    DIRTY, SAVE_DELAY, SPI_DONE = 0x20000036, 0x2000003E, 0x2000021A
    SETTINGS = 0x8A000, 0x8000           # 设置在 Flash 里的位置和长度
    PROFILES, PROFILE_SIZE, BUTTONS = 0x200005B4, 0xF3, 0x20002680
    RATE, LIVE_RATE = 0x200000FD, 0x20000514  # 从存储里读出来的回报率；正在用的

    def boot(self):
        uc = self.uc
        uc.mem_write(0x10000, self.image)
        uc.reg_write(UC_ARM_REG_SP, self.stack)
        # 跑完搬运，到第一次碰外设为止
        touched = uc.hook_add(UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, lambda uc, *_: uc.emu_stop(), begin=0x40000000, end=0xFFFFFFFF)
        uc.emu_start(self.RESET | 1, self.STOP, count=2_000_000)
        uc.hook_del(touched)
        self.attach()
        self.run(self.LOAD)
        profile = self.PROFILES + uc.mem_read(self.PROFILES + 3, 1)[0] * self.PROFILE_SIZE
        uc.mem_write(self.BUTTONS, bytes(uc.mem_read(profile + 0x90, 0x80)))
        uc.mem_write(self.LIVE_RATE, bytes(uc.mem_read(self.RATE, 1)))
        uc.mem_write(self.LINK, bytes([4 if self.link == "wired" else 1]))
        uc.mem_write(self.HUB, bytes([{"wired": 0, "dongle": 1, "wireless": 2}[self.link]]))
        uc.mem_write(self.BATTERY, bytes([200]))
        self.run(self.LOD_BOOT)         # 传感器初始化里恢复抬起高度的那个函数


class DeathAdderV3Pro(Nrf52):
    CHIP, IMAGE = 0x53, 0x20010000
    RESET, MAIN = 0x20010200, 0x2001ABCC # 启动代码：搬 .data、清 .bss；跑到 main 为止
    PAYLOAD, SENSOR, MASK = (0x2001FC44, 708), (0x200221DC, 0x20022174), 0xA0
    DISPATCH, LOAD, SAVE = 0x2001F55C, 0x2001A480, 0x200203A4
    LOD_BOOT, LOOP_LOD, LOOP_DPI = 0x20010D68, 0x2001ACB0, 0x2001A0EC
    PENDING, REPORT = 0x20000048, 0x20000594
    LINK, HUB, BATTERY = 0x20000050, 0x20000051, 0x200000DE  # 1 无线 3 USB；1 普通接收器 4 4K 接收器 16 8K 接收器
    DIRTY, SAVE_DELAY, SPI_DONE = 0x20000042, 0x2000004A, 0x20000315
    SETTINGS = 0x8A000, 0x5000

    def boot(self):
        uc = self.uc
        uc.mem_write(self.IMAGE, self.image)
        self.attach()
        self.run(self.RESET, self.MAIN)
        self.run(self.LOAD)
        uc.mem_write(self.LINK, bytes([3 if self.link == "wired" else 1, {"wired": 0, "dongle": 1, "wireless": 16}[self.link]]))
        uc.mem_write(self.BATTERY, bytes([200]))
        self.run(self.LOD_BOOT)         # 传感器初始化里恢复抬起高度的那个函数

    def after_command(self):            # 主循环接着做的两件事：收尾抬起高度命令，把新 DPI 写进传感器
        self.run(self.LOOP_LOD)
        self.run(self.LOOP_DPI, 0, 1)


class ViperV2Pro(DeathAdderV3Pro):
    IMAGE, RESET, MAIN = 0x26000, 0x26200, 0x20028228
    PAYLOAD, SENSOR = (0x2002B7DC, 708), (0x2002D7F4, 0x2002D78C)
    DISPATCH, LOAD, SAVE = 0x2002B0F4, 0x20027C88, 0x2002BF3C
    LOD_BOOT, LOOP_LOD, LOOP_DPI = 0x200208D0, 0x2002830C, 0x200278F4
    PENDING, REPORT = 0x20003048, 0x20003594
    LINK, HUB, BATTERY = 0x20003050, 0x20003051, 0x200030DE
    DIRTY, SAVE_DELAY, SPI_DONE = 0x20003042, 0x2000304A, 0x20003315


class DeathAdderV2Pro(Nrf52):
    """传感器读写由脚本顶替。"""
    CHIP, SENSOR = 0, ()
    RESET, MAIN = 0x26200, 0x26208
    PAYLOAD = 0x55018, 1976
    SENSOR_WRITE, SENSOR_READ = 0x507E4, 0x50790
    DISPATCH, LOAD, KEYS, SAVE = 0x4944C, 0x3A168, 0x3A0C0, 0x4A738  # KEYS 把当前档案的按键装进生效的表
    SENSOR_INIT = 0x4E2E4
    LOOP = 0x3BE2C, 0x26888, 0x395E8     # 主循环接着做的：抬起高度命令的两步收尾、把新 DPI 写进传感器
    PENDING, REPORT, LINK = 0x20003081, 0x20003B64, 0x2000305C  # 1 无线 4 USB
    DIRTY, SAVE_DELAY = 0x20003059, 0x2000305A
    SETTINGS = 0x8A000, 0x6000

    def boot(self):
        uc = self.uc
        uc.mem_write(0x26000, self.image)
        self.attach()
        uc.hook_add(UC_HOOK_INTR, lambda uc, *_: uc.reg_write(UC_ARM_REG_R0, 0))  # 蓝牙协议栈的调用都算成功
        for at in self.SENSOR_WRITE, self.SENSOR_READ:
            uc.hook_add(UC_HOOK_CODE, self.stub, begin=at, end=at)
        self.sensor[0, 0x6C] = 0x80      # 初始化时等它就绪
        self.run(self.RESET, self.MAIN)
        self.run(self.LOAD)
        self.run(self.KEYS)
        uc.mem_write(self.LINK, bytes([4 if self.link == "wired" else 1]))
        self.run(self.SENSOR_INIT)
        self.after_command()

    def stub(self, uc, at, *_):
        self.check_guard(uc, at)
        reg, val = uc.reg_read(UC_ARM_REG_R0) & 0x7F, uc.reg_read(UC_ARM_REG_R1) & 0xFF
        if at == self.SENSOR_WRITE:
            self.write(reg, val)
        else:
            uc.reg_write(UC_ARM_REG_R0, self.sensor.get((self.bank, reg), 0))
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR))

    def guarded(self):
        """这款正相反：读写要等中断，关着中断会一直等下去。"""
        return self.uc.reg_read(UC_ARM_REG_PRIMASK) == self.uc.reg_read(UC_ARM_REG_BASEPRI) == 0

    def after_command(self):
        for f in self.LOOP:
            self.run(f, 0, 1)


class DeathAdderV4Pro(Mouse):
    """射频核。存储读写、传感器寄存器、互斥锁和延时由脚本顶替。"""
    CPU, STOP, CHIP = UC_CPU_ARM_CORTEX_M33, 0x0E1F0000, 0x59
    MEMORY = [(0x0E000000, 0x200000), (0x0FFFE000, 0x2000), (0x23000000, 0x80000), (0x2F000000, 0x1000000),
              (0x40000000, 0x20000000), (0xE0000000, 0x200000)]
    RESET, KERNEL = 0x0E089DB8, 0x0E08A07C          # 复位入口；搬完内存、准备进内核的地方
    PAYLOAD, SENSOR = (0x0E07CDDC, 1312), (0x0E0977F8, 0x0E0977A8)
    DISPATCH, LOAD, LOD_INIT = 0x0E07D2FC, 0x0E07D3C8, 0x0E080800
    AFTER = 0x0E07D864                              # 主循环每圈都调：把 DPI 写进传感器，参数 0 时马上存盘
    PENDING, REPORT = 0x2300776D, 0x23003F3C
    LINK, USB_FAST, HUB_FAST = 0x2300777B, 0x230077FA, 0x230077CD  # 1 无线 4 有线；鼠标 / 接收器跑在高速 USB
    RADIO_UP, USB_UP, VBUS, BATTERY = 0x230077DB, 0x230077FD, 0x230077FE, 0x2300778B

    def boot(self):
        uc = self.uc
        uc.mem_write(0x0E06C000, self.image)
        uc.reg_write(UC_ARM_REG_SP, self.stack)
        uc.emu_start(self.RESET | 1, self.KERNEL, count=20_000_000)
        assert uc.reg_read(UC_ARM_REG_PC) == self.KERNEL, "启动搬运没有跑完"
        self.store = self.store or {}  # 编号 -> 内容，重启后还在
        self.locks = 0
        for at, f in {0x0E07DFB8: self.nvs_read, 0x0E07DF88: self.nvs_write, 0x2302AB44: self.sensor_write,
                      0x2302A94C: self.sensor_read, 0x2302AA44: self.sensor_read, 0x0E094D84: lambda *_: self.lock(1),
                      0x0E094E80: lambda *_: self.lock(-1), 0x0E09628C: lambda *_: 0,
                      0x2302BB6C: lambda *_: 0, 0x2302BBA0: lambda *_: 0}.items():  # 后两个开关 USB 帧同步的定时器
            uc.mem_write(at, b"\x70\x47")  # bx lr
            uc.hook_add(UC_HOOK_CODE, self.stub, f, at, at)
        self.run(self.LOAD)
        self.run(self.LOD_INIT)
        wired = self.link == "wired"
        for at, v in [(self.LINK, 4 if wired else 1), (self.USB_FAST, wired), (self.HUB_FAST, self.link == "wireless"),
                      (self.RADIO_UP, not wired), (self.USB_UP, wired), (self.VBUS, wired), (self.BATTERY, 200)]:
            uc.mem_write(at, bytes([v]))

    def stub(self, uc, at, size, f):
        uc.reg_write(UC_ARM_REG_R0, f(*(uc.reg_read(r) for r in ARGS)))

    def before_run(self):
        self.locks = 0

    def lock(self, step):
        self.locks += step
        return 0

    def guarded(self):
        return self.locks > 0

    def nvs_read(self, fs, key, to, size):
        if key not in self.store:
            return 0
        self.uc.mem_write(to, self.store[key][:size])
        return 1

    def nvs_write(self, fs, key, at, size):
        self.store[key] = bytes(self.uc.mem_read(at, size))
        return 1

    def sensor_write(self, reg, val, *_):
        self.write(reg & 0x7F, val & 0xFF)
        return 1

    def sensor_read(self, reg, *_):
        return self.sensor.get((self.bank, reg & 0x7F), 0)

    def after_command(self):
        self.run(self.AFTER, 0, 1)

    def save(self):
        self.run(self.AFTER, 0, 0)
        return self.store


MODELS = {0x200069C8: ViperV3Pro, 0x20004B58: DeathAdderV3Pro, 0x23013B40: DeathAdderV4Pro,
          0x20007B58: ViperV2Pro, 0x2000FD28: DeathAdderV2Pro}  # 按栈顶认型号

if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    image = open(sys.argv[1], "rb").read()
    mouse = MODELS[struct.unpack_from("<I", image)[0]](image, sys.argv[3])
    for line in sys.stdin:
        try:
            mouse, reply = mouse.serve(line)
            print(reply, flush=True)
        except Exception as e:  # 让测试看到原因，而不是等不到应答
            print("error", e, flush=True)
