/* The Android library's linker script (docs/APK.md "The library"), a payload's (payloads/clock/payload.ld) with its own entry: PIE, code PC-relative, every absolute address in data an R_AARCH64_RELATIVE entry for ferros_sys::relocate(), which the host loop runs first. toka places this image whole inside an app's image (its text after toka's code on a page of its own, its data at the same distance past it), so .text starts at 0 and nothing else shares its pages (the masked build puts .rodata on the next page). Every exported member is kept: toka binds an app's calls to them by symbol, and nothing in the library itself calls most of them. */
ENTRY(ferros_android_main)
SECTIONS {
    . = 0;
    __image_start = .;
    .text : {
        KEEP(*(.text.ferros_android_main))
        KEEP(*(.text.ferros_java_*))
        KEEP(*(.text.ferros_android_alloc*))
        KEEP(*(.text.ferros_android_fmod))
        KEEP(*(.text.ferros_android_missing))
        *(.text*)
    }
    .rodata : { *(.rodata*) }
    .rela.dyn : {
        __rela_start = .;
        *(.rela.dyn) *(.rela*)
        __rela_end = .;
    }
    .data : { *(.data*) *(.got*) *(.got.plt*) }
    .dynamic : { *(.dynamic) }
    __file_end = .;
    . = ALIGN(64);
    .bss : { *(.bss*) *(COMMON) }
    /DISCARD/ : { *(.comment) *(.eh_frame*) *(.dynsym) *(.dynstr) *(.hash) *(.gnu.hash) *(.interp) }
}
/* The end of .bss (the library's own heap starts past the app's Java heap instead, which the app table names). */
__bss_end = ADDR(.bss) + SIZEOF(.bss);
