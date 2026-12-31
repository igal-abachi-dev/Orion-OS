OUTPUT_FORMAT(elf64-x86-64)
ENTRY(_start)
PHDRS {
    text PT_LOAD FLAGS(5);
    ro PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    stack PT_GNU_STACK FLAGS(6);
    dynamic PT_DYNAMIC FLAGS(6);
}
SECTIONS {
    . = 0xffffffff80000000;
    __image_start = .;
    .text : { KEEP(*(.text.entry)) *(.text .text.*) } :text
    . = ALIGN(4096);
    __ro_start = .;
    .rodata : {
        KEEP(*(.rodata.identity))
        RUN = .;
        BYTE(0x6c) BYTE(0x61) BYTE(0x62)
        . += 61;
        MODULE_DIGEST = .;
        . += 32;
        *(.rodata .rodata.*)
    } :ro
    . = ALIGN(4096);
    .dynsym : { *(.dynsym) } :ro
    .dynstr : { *(.dynstr) } :ro
    .gnu.hash : { *(.gnu.hash) } :ro
    .hash : { *(.hash) } :ro
    .rela.dyn : { *(.rela.dyn) } :ro
    . = ALIGN(4096);
    __rw_start = .;
    INCLUDE requests.ld
    .data : { *(.data .data.* .got .got.*) } :data
    .dynamic : { *(.dynamic) } :data :dynamic
    .bss (NOLOAD) : {
        *(.bss .bss.* COMMON)
        . = ALIGN(4096);
        __df_guard = .;
        . += 4096;
        . += 16K;
        __df_top = .;
        __nmi_guard = .;
        . += 4096;
        . += 16K;
        __nmi_top = .;
        __mc_guard = .;
        . += 4096;
        . += 16K;
        __mc_top = .;
        __stack_guard = .;
        . += 4096;
        /* BSP dispatcher, fixed registry and worst-case admission frames.
           Keep the unmapped guard immediately below the stack. */
        . += 512K;
        __stack_top = .;
    } :data
    __image_end = .;
    ASSERT(__stack_top - __stack_guard == 512K + 4096, "invalid guarded BSP stack")
    /DISCARD/ : { *(.eh_frame* .note* .comment) }
}
