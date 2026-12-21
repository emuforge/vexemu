//! A frame drawn into a dmabuf for a streaming host is the frame drawn into memory, at the
//! dmabuf's row stride. Needs a Vulkan device that exports dmabufs, and passes where there is none.

#![cfg(unix)]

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

#[test]
fn a_dmabuf_frame_is_the_frame_drawn_into_memory() {
    let Ok(mut gpu) = GpuVectorRenderer::new(None) else {
        eprintln!("no Vulkan device: nothing to check");
        return;
    };
    if !gpu.can_dmabuf() {
        eprintln!("this Vulkan device exports no dmabufs: nothing to check");
        return;
    }
    // A width whose rows are not a multiple of 256 bytes, so that the stride is checked too.
    let (w, h) = (330u32, 410u32);
    let mut drawn = vec![0u8; (w * h * 4) as usize];
    GpuVectorRenderer::new(None).unwrap().render_pixels(w, h, &segments(), &mut drawn).unwrap();
    let frame = gpu.render_dmabuf(w, h, &segments()).unwrap();
    assert_eq!(frame.size, (w, h));
    assert_eq!(frame.stride % 256, 0);
    assert!(frame.stride >= w * 4);

    let len = frame.stride as usize * h as usize;
    // SAFETY: a read-only mapping of the renderer's dmabuf, which outlives it; unmapped below.
    let map = unsafe {
        libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, frame.fd, 0)
    };
    assert_ne!(map, libc::MAP_FAILED, "the dmabuf maps");
    // SAFETY: `map` is `len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(map.cast::<u8>(), len) };
    let rows_differ = (0..h as usize)
        .filter(|&y| {
            let row = w as usize * 4;
            bytes[y * frame.stride as usize..][..row] != drawn[y * row..][..row]
        })
        .count();
    let lit = drawn.as_chunks::<4>().0.iter().filter(|p| p[0] > 0).count();
    // SAFETY: mapped above.
    unsafe { libc::munmap(map, len) };
    assert!(lit > 100, "the lines were drawn ({lit} lit pixels)");
    assert_eq!(rows_differ, 0, "every row of the dmabuf is the row drawn into memory");
}
