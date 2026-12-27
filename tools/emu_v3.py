"""在模拟器里跑 Viper V3 Pro 原厂固件 v1.14.00 的 HID 命令分派，核对面板发的命令。

用法：python tools/emu_v3.py <鼠标固件.bin> --serve wired|dongle|wireless
每行读一条 91 字节的报文（十六进制），回一行应答。dongle 是普通接收器，wireless 是 8K 接收器。
只模拟命令处理和传感器寄存器：无线和掉电保存都没有模拟。
"""
import struct
import sys

from unicorn import (UC_ARCH_ARM, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE, UC_MEM_READ, UC_MODE_MCLASS,
                     UC_MODE_THUMB, Uc)
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_SP, UC_CPU_ARM_CORTEX_M4

FLASH, STOP = 0x10000, 0xF0000
START = 0x10200                      # 启动代码，会把大半个固件搬进内存
MOVED = 0x2000A328                   # 搬进内存的代码比原地址高这么多
DISPATCH = 0x242D4 + MOVED
PENDING, REPORT = 0x2000003D, 0x200004B8  # 有新命令；报文缓冲，不含报告号
LINK, HUB = 0x20000044, 0x20000047   # 1 无线 4 有线；1 普通接收器，大于 1 是 8K 接收器
GLOBALS, PROFILES, BUTTONS, LIVE_RATE = 0x20000574, 0x200005B4, 0x20002680, 0x20000514
FACTORY_GLOBALS, FACTORY_PROFILES = (0x2788B, 0x3E), (0x278C9, 0x4DF)
PROFILE_SIZE = 0xF3
SPI_START, SPI_RX, SPI_TX, SPI_DONE = 0x4002F010, 0x4002F534, 0x4002F544, 0x2000021A  # SPIM3；传完时中断会置位的标志


class Mouse:
    def __init__(self, image, link):
        self.uc = uc = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        uc.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M4)
        for base, size in [(0, 0x100000), (0x10000000, 0x2000), (0x20000000, 0x40000), (0x40000000, 0x80000),
                           (0x50000000, 0x10000), (0xE0000000, 0x100000)]:
            uc.mem_map(base, size)
        uc.mem_write(FLASH, image)
        self.stack = struct.unpack_from("<I", image)[0]
        uc.reg_write(UC_ARM_REG_SP, self.stack)
        # 跑完搬运，到第一次碰外设为止
        touched = uc.hook_add(UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, lambda uc, *_: uc.emu_stop(), begin=0x40000000, end=0xFFFFFFFF)
        uc.emu_start(START | 1, STOP, count=2_000_000)
        uc.hook_del(touched)
        body = DISPATCH - MOVED - FLASH
        assert uc.mem_read(DISPATCH, 64) == image[body:body + 64], "不是 v1.14.00 的固件"
        # 等外设就绪的循环：同一条指令反复读同一个地址，就让它读到 1
        self.polls = {}
        uc.hook_add(UC_HOOK_MEM_READ, self.poll, begin=0x40000000, end=0x5FFFFFFF)
        # 传感器：寄存器按 bank 存，写 7F 换 bank
        self.bank, self.sensor = 0, {}
        uc.hook_add(UC_HOOK_MEM_WRITE, self.spi, begin=SPI_START, end=SPI_START)
        # 出厂设置，照固件恢复出厂的那个函数填
        for to, (at, size) in [(GLOBALS, FACTORY_GLOBALS), (PROFILES, FACTORY_PROFILES)]:
            uc.mem_write(to, image[at - FLASH:at - FLASH + size])
        profile = PROFILES + uc.mem_read(PROFILES + 3, 1)[0] * PROFILE_SIZE
        uc.mem_write(BUTTONS, bytes(uc.mem_read(profile + 0x90, 0x80)))
        uc.mem_write(LIVE_RATE, b"\x08")
        uc.mem_write(LINK, bytes([4 if link == "wired" else 1]))
        uc.mem_write(HUB, bytes([{"wired": 0, "dongle": 1, "wireless": 2}[link]]))

    def poll(self, uc, access, addr, size, value, _):
        key = uc.reg_read(UC_ARM_REG_PC), addr
        self.polls[key] = self.polls.get(key, 0) + 1
        if access == UC_MEM_READ and self.polls[key] > 50:
            uc.mem_write(addr, b"\x01\0\0\0")

    def spi(self, uc, *_):
        tx, sent = struct.unpack("<II", uc.mem_read(SPI_TX, 8))
        rx, _ = struct.unpack("<II", uc.mem_read(SPI_RX, 8))
        reg, val = uc.mem_read(tx, 2)
        if not reg & 0x80:  # 读：前两个字节没用，后面从 reg 起连着读
            got = [self.sensor.get((self.bank, reg + i), 0) for i in range(sent - 2)]
            uc.mem_write(rx + 2, bytes(got))
        elif reg == 0xFF:
            self.bank = val
        else:
            self.sensor[self.bank, reg & 0x7F] = val
        uc.mem_write(SPI_DONE, b"\x01")

    def command(self, report):
        uc = self.uc
        self.polls.clear()
        uc.mem_write(REPORT, report[1:])
        uc.mem_write(PENDING, b"\x01")
        uc.reg_write(UC_ARM_REG_SP, self.stack - 0x400)
        uc.reg_write(UC_ARM_REG_LR, STOP | 1)
        uc.emu_start(DISPATCH | 1, STOP, count=2_000_000)
        assert uc.reg_read(UC_ARM_REG_PC) == STOP, f"命令没有处理完，停在 {uc.reg_read(UC_ARM_REG_PC):#x}"
        return b"\0" + bytes(uc.mem_read(REPORT, 90))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    mouse = Mouse(open(sys.argv[1], "rb").read(), sys.argv[3])
    for line in sys.stdin:
        try:
            print(mouse.command(bytes.fromhex(line)).hex(), flush=True)
        except Exception as e:  # 让测试看到原因，而不是等不到应答
            print("error", e, flush=True)
