ENTRY(_start)
PHDRS {
  text PT_LOAD FLAGS(5);
  rodata PT_LOAD FLAGS(4);
  data PT_LOAD FLAGS(6);
}
SECTIONS {
  . = 0xFFFFFFFF80000000;
  .text : ALIGN(4K) { *(.text .text.*) } :text
  .rodata : ALIGN(4K) { *(.rodata .rodata.*) } :rodata
  .eh_frame : { *(.eh_frame .eh_frame_hdr) } :rodata
  .data : ALIGN(4K) { *(.data .data.*) *(.got .got.*) } :data
  .bss : { *(.bss .bss.*) *(COMMON) } :data
  /DISCARD/ : { *(.comment) *(.note*) }
}
