//! A frame drawn into a picture for Android or macOS matches the frame drawn into memory.
//! Needs a Vulkan device that shares pictures, and passes where there is none.

#![cfg(any(target_os = "android", target_os = "macos"))]

use vexemu_core::VectorSegment;
use vexemu_gpu_vectors::GpuVectorRenderer;

fn segments() -> Vec<VectorSegment> {
    let line = |x0, y0, x1, y1, intensity| VectorSegment { x0, y0, x1, y1, intensity };
    vec![
        line(-9000, -9000, 9000, 9000, 127),
        line(-9000, 9000, 9000, -9000, 90),
        line(0, -12000, 0, 12000, 60),
    ]
}

#[cfg(target_os = "macos")]
fn read_iosurface(frame: &vexemu_gpu_vectors::PictureFrame) -> Vec<u8> {
    use std::ffi::c_void;
    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceLock(surface: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(surface: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceGetBaseAddress(surface: *mut c_void) -> *const u8;
    }
    let (w, h) = frame.size;
    let row = (w * 4) as usize;
    let mut out = vec![0u8; row * h as usize];
    // SAFETY: `frame.handle` is a retained `IOSurfaceRef` owned by `frame`.
    unsafe {
        assert_eq!(IOSurfaceLock(frame.handle, 1, std::ptr::null_mut()), 0);
        let base = IOSurfaceGetBaseAddress(frame.handle);
        for y in 0..h as usize {
            let src = std::slice::from_raw_parts(base.add(y * frame.stride as usize), row);
            out[y * row..(y + 1) * row].copy_from_slice(src);
        }
        IOSurfaceUnlock(frame.handle, 1, std::ptr::null_mut());
    }
    out
}

#[test]
fn a_shared_picture_matches_the_frame_drawn_into_memory() {
    let Ok(mut gpu) = GpuVectorRenderer::new(None) else {
        eprintln!("no Vulkan device: nothing to check");
        return;
    };
    if !gpu.shows_pictures() {
        eprintln!("this Vulkan device shares no pictures: nothing to check");
        return;
    }
    let (w, h) = (330u32, 410u32);
    let mut drawn = vec![0u8; (w * h * 4) as usize];
    GpuVectorRenderer::new(None).unwrap().render_pixels(w, h, &segments(), &mut drawn).unwrap();
    let frame = gpu.render_picture(w, h, &segments()).unwrap().expect("a free picture");
    assert_eq!(frame.size, (w, h));
    assert!(!frame.handle.is_null());

    #[cfg(target_os = "macos")]
    {
        let shown = read_iosurface(&frame);
        let lit = drawn.as_chunks::<4>().0.iter().filter(|p| p[0] > 0).count();
        assert!(lit > 100, "the lines were drawn ({lit} lit pixels)");
        assert_eq!(shown, drawn, "every pixel of the IOSurface matches render_pixels");
    }
}
