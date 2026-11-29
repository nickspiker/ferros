//! android.graphics.Bitmap: a picture of the app's own, its pixels fluor's 16-bit α + darkness (G2t16), premultiplied as `under` leaves a composite, in a buffer of the library's heap that the collector frees with the bitmap (gc.rs `finalize`).
//! A bitmap is drawn into thru a `Canvas` made on it (canvas.rs: each call lands at once, in front of what the bitmap holds) or a pixel at a time (`setPixel`), and drawn by a canvas's `drawBitmap`.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use alloc::boxed::Box;
use alloc::vec;
use fluor::pixel::{Blend, BlendMode, G2t16, Pixel};

/// `Bitmap`'s area: its pixels (a `Box<[u64]>`'s, width × height, row by row), its width, its height.
const PIXELS: usize = 0;
const WIDTH: usize = 1;
const HEIGHT: usize = 2;

/// A bitmap's size and pixels.
///
/// # Safety
/// `bitmap` is a Bitmap object `createBitmap` made, alive.
pub unsafe fn pixels<'a>(bitmap: i64) -> (usize, usize, &'a mut [u64]) {
    unsafe {
        let (w, h) = (word(bitmap, WIDTH) as usize, word(bitmap, HEIGHT) as usize);
        (w, h, core::slice::from_raw_parts_mut(word(bitmap, PIXELS) as *mut u64, w * h))
    }
}

/// `android.graphics.Bitmap.createBitmap(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;`: a bitmap of `w` × `h` transparent pixels (Android's ARGB_8888 starts so; every config is kept at fluor's 16 bits).
/// A null config throws a NullPointerException, a size not above 0 an IllegalArgumentException, as Android's do.
/// WHY the size test: the sizes are the app's ints, and a negative one cast to a count would ask for an impossible buffer.
/// PROOF it is needed: Java code may pass any int; Android refuses `width <= 0 || height <= 0` with that exception.
pub fn create_bitmap(w: i64, h: i64, config: i64) -> Ret {
    if config == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    if w <= 0 || h <= 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let n = (w as usize) * (h as usize);
    let buf: Box<[u64]> = vec![G2t16::EMPTY; n].into_boxed_slice();
    let at = Box::into_raw(buf) as *mut u64 as i64;
    // The object from the collector, its buffer counted with the heap's bytes, so pictures the app drops are collected as their memory piles up.
    let obj = object::new_collected(object::id(abi::BITMAP));
    unsafe {
        set_word(obj, PIXELS, at);
        set_word(obj, WIDTH, w);
        set_word(obj, HEIGHT, h);
    }
    #[cfg(not(test))]
    crate::gc::global().external_add(8 * n);
    Ret::of(obj)
}

/// A dead bitmap's buffer freed, as the collector sweeps it: the bytes it held outside the heap (0 for one made but not yet given its buffer).
///
/// # Safety
/// `bitmap` is a dead Bitmap object, never reached again.
pub unsafe fn free(bitmap: i64) -> usize {
    unsafe {
        let p = word(bitmap, PIXELS) as *mut u64;
        if p.is_null() {
            return 0;
        }
        let n = word(bitmap, WIDTH) as usize * word(bitmap, HEIGHT) as usize;
        drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(p, n)));
        set_word(bitmap, PIXELS, 0);
        8 * n
    }
}

/// `android.graphics.Bitmap.getWidth()I`.
///
/// # Safety
/// `this` is a Bitmap object (all these: their receiver is one).
pub unsafe fn get_width(this: i64) -> Ret {
    Ret::of(unsafe { word(this, WIDTH) })
}

/// `android.graphics.Bitmap.getHeight()I`.
///
/// # Safety
/// As `get_width`.
pub unsafe fn get_height(this: i64) -> Ret {
    Ret::of(unsafe { word(this, HEIGHT) })
}

/// `android.graphics.Bitmap.setPixel(III)V`: the pixel replaced by the colour (an unpremultiplied ARGB int, converted as every colour is, `graphics::colour_of`), premultiplied as the bitmap holds it.
/// WHY the bounds test: (x, y) are the app's ints; outside the bitmap the write would land past its buffer. Android throws IllegalArgumentException there.
/// PROOF it is needed: Java code may pass any int, and Toddler draw's loops pass every pixel of its pictures, so an off-by-one there would write past them.
///
/// # Safety
/// As `get_width`.
pub unsafe fn set_pixel(this: i64, x: i64, y: i64, colour: i64) -> i64 {
    let (w, h, px) = unsafe { pixels(this) };
    if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
        return object::throw(abi::ILLEGAL_ARGUMENT);
    }
    px[y as usize * w + x as usize] = G2t16::EMPTY.under(G2t16::from_g2t8(crate::graphics::colour_of(colour)), BlendMode::Normal);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics;

    #[test]
    fn a_bitmap_is_made_and_painted_a_pixel_at_a_time() {
        let config = graphics::config_argb_8888().value;
        let b = create_bitmap(3, 2, config).value;
        unsafe {
            assert_eq!((get_width(b), get_height(b)), (Ret::of(3), Ret::of(2)));
            let (w, h, px) = pixels(b);
            assert_eq!((w, h), (3, 2));
            assert!(px.iter().all(|&p| p == G2t16::EMPTY));
            assert_eq!(set_pixel(b, 2, 1, graphics::color_rgb(255, 255, 255).value), 0);
            assert_eq!(pixels(b).2[5].alpha(), G2t16::ONE);
            // Half transparent: α at half, its darkness premultiplied (at most α).
            set_pixel(b, 0, 0, graphics::color_argb(128, 0, 0, 0).value);
            let p = pixels(b).2[0];
            assert!(p.alpha() > G2t16::ONE / 2 - 256 && p.alpha() < G2t16::ONE / 2 + 256);
            assert!(p.channels().iter().all(|&c| c <= p.alpha()));
            for (x, y) in [(3, 0), (0, 2), (-1, 0), (0, -1)] {
                assert_eq!(object::class_of(set_pixel(b, x, y, 0)), abi::ILLEGAL_ARGUMENT);
            }
            free(b);
        }
        unsafe {
            assert_eq!(object::class_of(create_bitmap(0, 4, config).thrown), abi::ILLEGAL_ARGUMENT);
            assert_eq!(object::class_of(create_bitmap(4, 4, 0).thrown), abi::NULL_POINTER);
        }
    }
}
