/*
 * Linker script for the ferros seed on husky (Pixel 8 Pro).
 *
 * The bootloader (or, on a development image, the hv) puts the seed at G#8008_0000 and enters it there with the MMU off.
 * That address is where the kernel is linked to run, so the seed cannot stay: its first instructions, all PC-relative, copy it to SEED_BASE and go on there, and everything else is linked at SEED_BASE.
 * SEED_BASE is a board value (seed/src/board.rs says what it must clear): the memory from G#8008_0000 up to it is the room a kernel is loaded into.
 */

SEED_BASE = 0x84080000;

ENTRY(_start)

SECTIONS
{
    . = SEED_BASE;

    .text : {
        KEEP(*(.text.boot))    /* the header and the copy stub first */
        *(.text .text.*)
    }

    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)

        /* Ed25519 public key: 32 bytes, patched by ferros-mkimg seed */
        . = ALIGN(32);
        KEEP(*(.rodata.pubkey))

        /* Ed25519 signature: 64 bytes, zero at build, patched by ferros-mkimg seed */
        . = ALIGN(64);
        KEEP(*(.rodata.sig))
    }

    .data : ALIGN(4096) {
        *(.data .data.*)
    }

    /* Everything below is zeroed by the stub and is outside the self-check's hash, which covers _start to __bss_start. */
    .bss : ALIGN(4096) {
        __bss_start = .;
        /* UFS's descriptors and its one data block (ferros_hal ufs.rs), on pages of their own: the HSI2 S2MPU lets the UFS controller reach exactly these (seed/src/cold.rs `fence`). */
        __dma_ufs_start = .;
        *(.bss.dma.ufs)
        . = ALIGN(4096);
        __dma_ufs_end = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    }

    __seed_end = .;
    __seed_size = __seed_end - _start;

    /* The stack: 64 KiB. */
    . = ALIGN(4096);
    . = . + 0x10000;
    __stack_top = .;

    /DISCARD/ : {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}
