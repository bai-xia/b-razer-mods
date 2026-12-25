/* 单段只读镜像：没有 .data/.bss，载荷不占用任何 RAM。 */
ENTRY(ENTRIES)
SECTIONS
{
  . = PAYLOAD_ADDR;
  .payload : ALIGN(4)
  {
    KEEP(*(.entries))
    *(.text .text.* .rodata .rodata.*)
    . = ALIGN(4);
  }
  ASSERT(SIZEOF(.payload) <= PAYLOAD_MAX, "payload crosses the 4 KiB page")
  .ram (NOLOAD) : { *(.data .data.* .bss .bss.* COMMON) }
  ASSERT(SIZEOF(.ram) == 0, "payload must not use static RAM")
  /DISCARD/ : { *(.ARM.exidx .ARM.exidx.* .ARM.extab.* .comment .ARM.attributes .debug_*) }
}
