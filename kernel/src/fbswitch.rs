//! The base layer moved from ABL's splash onto ferros's own framebuffer (docs/DISPLAY.md "The first frame from ferros"; the owner, 2026-12-06, the Pro on the production release: "about a 1/10th of a sec with a stupid ass google logo and a blinding screen").
//! The rule is the order of operations, never a timer: the buffer is written whole, black, before the layer's DMA is pointed at it, so no frame the DPU can send reads a word nobody wrote.
//! The DMA's address is a shadowed register (cal_9865 regs-dpp.h, DMA_SHD_OFFSET G#400): the copy it fetches with takes it only at DECON's shadow update, at a frame's start, which `Panel::present` and `present_nowait` request after this.
//! So the switch from ABL's buffer to this one happens at the DPU's own update point, never mid-frame, and the order holds even if a shadow update were already pending: the buffer is black before its address can reach the working copy.
//! No kernel types, so the host tests it as the kernel runs it (`rustc --edition 2024 --test kernel/src/fbswitch.rs`); display.rs `adopt` runs it on the hardware.

/// The layer DMA's source width in pixels (the row pitch), its offset, and its first plane's address (cal_9865 regs-dpp.h).
pub const RDMA_SRC_WIDTH: usize = 0x0010;
pub const RDMA_SRC_OFFSET: usize = 0x0018;
pub const RDMA_BASEADDR_P0: usize = 0x0040;

/// Black in every layout the layer is read in: BGRX8888, XRGB8888, and BGRA1010102 (no light, and nothing behind the base layer to show thru).
pub const BLACK: u32 = 0;

/// What the switch touches: memory by physical address, the barrier that orders it before the DPU's registers, and the registers.
pub trait Hw {
    /// `words` u32 words of `v`, from physical address `at` up.
    fn fill(&mut self, at: usize, words: usize, v: u32);
    /// Every store before it reaches memory before any store after it (dsb sy).
    fn barrier(&mut self);
    /// One register word.
    fn wr(&mut self, reg: usize, v: u32);
}

/// Point the layer DMA at `dma` onto the framebuffer at `fb` (physical: the DPU SYSMMU's translation is off on a cold boot), `width` by `height`, stride = width, no offset: the whole buffer black first, then the barrier, then the three words.
pub fn point<H: Hw>(hw: &mut H, dma: usize, fb: usize, width: usize, height: usize) {
    hw.fill(fb, width * height, BLACK);
    hw.barrier();
    hw.wr(dma + RDMA_BASEADDR_P0, fb as u32);
    hw.wr(dma + RDMA_SRC_WIDTH, width as u32);
    hw.wr(dma + RDMA_SRC_OFFSET, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device on the host: the bytes written so far (the buffer's words, one flag each), the barriers, and for each register write what the memory held at that moment.
    struct Bench {
        fb: usize,
        written: Vec<bool>,
        value: Vec<u32>,
        barriers: usize,
        regs: Vec<(usize, u32, bool, usize)>,
    }

    impl Bench {
        fn new(fb: usize, words: usize) -> Bench {
            // DRAM as a cold boot finds it: whatever was there, here all ones (white in BGRX8888), and nothing written.
            Bench { fb, written: vec![false; words], value: vec![0xFFFF_FFFF; words], barriers: 0, regs: Vec::new() }
        }
    }

    impl Hw for Bench {
        fn fill(&mut self, at: usize, words: usize, v: u32) {
            let first = (at - self.fb) / 4;
            for i in first..first + words {
                self.written[i] = true;
                self.value[i] = v;
            }
        }
        fn barrier(&mut self) {
            self.barriers += 1;
        }
        fn wr(&mut self, reg: usize, v: u32) {
            let whole = self.written.iter().all(|&w| w) && self.value.iter().all(|&p| p == BLACK);
            self.regs.push((reg, v, whole, self.barriers));
        }
    }

    /// The first word the DPU can scan from, the layer's address, is written only when every word of the buffer it names is written black and a barrier stands between them: husky's HK3 raster and akita's AK3B raster.
    #[test]
    fn the_address_follows_a_written_buffer() {
        let dma = 0x1990_0000;
        let fb = 0x8400_0000;
        for (w, h) in [(1344usize, 2992usize), (1080, 2400)] {
            let mut b = Bench::new(fb, w * h);
            point(&mut b, dma, fb, w, h);
            let at = b.regs.iter().position(|r| r.0 == dma + RDMA_BASEADDR_P0).expect("the address is written");
            let (_, v, whole, barriers) = b.regs[at];
            assert_eq!(v, fb as u32);
            assert!(whole, "the address written before the whole buffer was black ({w}x{h})");
            assert!(barriers >= 1, "no barrier between the buffer and the address ({w}x{h})");
            // Nothing of the layer's geometry before the address: the address is the first register touched.
            assert_eq!(at, 0);
        }
    }

    /// The geometry the switch leaves: stride = width, no offset.
    #[test]
    fn the_geometry_is_the_buffers() {
        let (dma, fb, w, h) = (0x19D0_0000, 0x8400_0000, 1344, 2992);
        let mut b = Bench::new(fb, w * h);
        point(&mut b, dma, fb, w, h);
        let words: Vec<(usize, u32)> = b.regs.iter().map(|r| (r.0, r.1)).collect();
        assert_eq!(words, vec![(dma + RDMA_BASEADDR_P0, fb as u32), (dma + RDMA_SRC_WIDTH, w as u32), (dma + RDMA_SRC_OFFSET, 0)]);
    }

    /// Black is black in every layout the layer may be read in before its format is switched: BGRX8888 (4), XRGB8888 (7, ABL's), BGRA1010102 (19, the display server's).
    #[test]
    fn black_in_every_layout() {
        let bgrx = |p: u32| [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF];
        let xrgb = |p: u32| [(p >> 8) & 0xFF, (p >> 16) & 0xFF, p >> 24];
        let bgra10 = |p: u32| [(p >> 2) & 0x3FF, (p >> 12) & 0x3FF, p >> 22];
        assert_eq!(bgrx(BLACK), [0; 3]);
        assert_eq!(xrgb(BLACK), [0; 3]);
        assert_eq!(bgra10(BLACK), [0; 3]);
    }
}
