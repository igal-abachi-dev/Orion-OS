.limine_requests : ALIGN(8) {
    KEEP(*(.limine_requests_start))
    KEEP(*(.limine_base))
    KEEP(*(.limine_requests))
    KEEP(*(.limine_requests_end))
} :data
