ENTRY(setup)
SECTIONS
{
    . = 0x01C00000;
    .text : { *(.text*) *(.rodata*) *(.data*) *(.sdata*) . = ALIGN(4); }
    .bss : { *(.bss*) *(.sbss*) *(COMMON) . = ALIGN(4); }
    /DISCARD/ : { *(.comment) *(.note*) }
}
