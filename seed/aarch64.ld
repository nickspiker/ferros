/*
 * Linker script for the ferros seed on husky (Pixel 8 Pro).
 *
 * The bootloader (or, on a development image, the hv) puts the seed at G#8008_0000 and enters it there with the MMU off.
 * The seed's own map (seed/src/map.rs) is made from the symbols here: the text up to __rodata_start, the read-only data up to __data_start, the UFS driver's pages, the stack's guard page.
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
        __rodata_start = .;
        *(.rodata .rodata.*)

        /* Ed25519 public key: 32 bytes, patched by ferros-mkimg seed */
        . = ALIGN(32);
        KEEP(*(.rodata.pubkey))

        /* Ed25519 signature: 64 bytes, zero at build, patched by ferros-mkimg seed */
        . = ALIGN(64);
        KEEP(*(.rodata.sig))
        KEEP(*(.rodata.production))  /* the mark of a production seed, when built so: ferros-mkimg reads the symbol */
    }

    .data : ALIGN(4096) {
        __data_start = .;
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

    /* The stack: 64 KiB, above one page the seed's map leaves unmapped, so a stack that overruns faults where it would have written over .bss. */
    . = ALIGN(4096);
    __stack_guard = .;
    . = . + 0x1000;
    . = . + 0x10000;
    __stack_top = .;

    /* What the seed's map takes as given (seed/src/map.rs): the whole seed, stack included, in one 2 MiB block, which one level-3 table covers, in the GiB of the load address G#8008_0000 (seed/src/board.rs LOAD), which one level-2 table covers. */
    ASSERT(__stack_top <= (SEED_BASE & ~0x1FFFFF) + 0x200000, "the seed and its stack must lie inside one 2 MiB block")
    ASSERT((SEED_BASE >> 30) == (0x80080000 >> 30), "the seed must lie in the GiB of the load address")

    /DISCARD/ : {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}
