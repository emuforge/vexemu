//! Optional Vulkan GPU vector renderer extra for `vexemu`.
//!
//! Renders resolution-independent LLE beam segments from [`vexemu_core::VectorSegment`] directly
//! on the GPU at any arbitrary or fractional display resolution (matching the window's exact
//! viewport pixels 1:1) with:
//! - thin, crisp 1-pixel anti-aliased line segments blended with `MAX` (no blown-out corners),
//! - smooth hardware-blended CRT phosphor persistence in `R16_SFLOAT`,
//! - native-resolution bilinear overlay compositing (`.ovr` or high-res `.png`), and
//! - zero-copy Vulkan-to-OpenGL buffer sharing on Unix (with automatic pixel-readback fallback).
//!
//! Nothing in `crates/vexemu-core` depends on this crate; the desktop app enables it behind the
//! default-on `gpu-vectors` Cargo feature while WebAssembly, libretro, and `--no-default-features`
//! builds keep the pure CPU path.

mod shaders;

#[cfg(any(unix, target_os = "macos", target_os = "ios"))]
use std::ffi::CStr;
use std::ffi::c_void;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr;

use ash::vk;
#[cfg(any(target_os = "android", target_os = "macos"))]
pub use forge_gpu_picture::Frame as PictureFrame;
use vexemu_core::VectorSegment;
use vexemu_core::vector::MAX_COORD;

/// Clamp an arbitrary display viewport dimension `(width, height)` into safe GPU target limits.
#[must_use]
pub fn clamp_dimensions(width: u32, height: u32) -> (u32, u32) {
    (width.clamp(64, 4096), height.clamp(64, 4096))
}

/// Maximum beam segments uploaded per frame (real Vectrex games emit ~200–2,000).
const MAX_SEGMENTS: usize = 16_384;

/// Ring-buffer depth for shared output frames and per-frame command buffers.
const RING_SLOTS: usize = 3;

/// Per-frame phosphor persistence decay factor (matches `PERSISTENCE_NUM / 256` in `vexemu-core`).
const PERSISTENCE: f32 = 0.42;

/// Stock anti-aliased 1-pixel beam radius in `beam.vert`.
const STOCK_LINE_RADIUS: f32 = 0.70;

/// Live-configurable CRT vector beam tuning parameters for [`GpuVectorRenderer`].
///
/// [`Default`] matches stock `vexemu-core` P4 CRT appearance identically.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorTuning {
    /// Per-frame phosphor persistence factor (`0.0..=0.99`, stock `0.42`).
    pub persistence: f32,
    /// Beam brightness multiplier (`0.2..=1.8`, stock `1.0`).
    pub brightness_scale: f32,
    /// Beam half-width / bloom radius in pixels (`0.5..=3.0`, stock `0.70`).
    pub line_radius: f32,
}

impl Default for VectorTuning {
    fn default() -> Self {
        Self { persistence: PERSISTENCE, brightness_scale: 1.0, line_radius: STOCK_LINE_RADIUS }
    }
}

/// One Vulkan output buffer exported via `VK_KHR_external_memory_fd` and synchronized by two
/// exported binary semaphores (`ready` and `released`), ready for `forge_app::screen::SharedBuffer`.
#[cfg(unix)]
#[derive(Debug)]
pub struct ExportedBuffer {
    /// Monotonically unique buffer identifier for `SharedPicture::id`.
    pub id: u32,
    /// Opaque FD backing the dedicated buffer allocation.
    pub memory: OwnedFd,
    /// Allocation size in bytes.
    pub allocation: u64,
    /// Usable RGBA8888 buffer size in bytes (`width * height * 4`).
    pub size: u64,
    /// Always `true` (dedicated allocation for clean GL import).
    pub dedicated: bool,
    /// Signaled by Vulkan when the rendered frame is complete.
    pub ready: OwnedFd,
    /// Signaled by OpenGL when it is done reading this buffer.
    pub released: OwnedFd,
}

/// Result of one zero-copy [`GpuVectorRenderer::render_shared`] call.
#[cfg(unix)]
#[derive(Debug)]
pub struct SharedFrame {
    /// Newly exported buffers to hand to `Screen::share` before calling `Screen::shared`.
    pub buffers: Vec<ExportedBuffer>,
    /// Identifier of the buffer containing the finished frame.
    pub id: u32,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Row stride in bytes (`width * 4`).
    pub stride: u32,
}

/// **A frame drawn into a Linux dmabuf for a host that streams the game** ([`GpuVectorRenderer::render_dmabuf`]):
/// linear RGBA8 (`DRM_FORMAT_ABGR8888`, `DRM_FORMAT_MOD_LINEAR`) from its first byte, which the host
/// reads before it returns.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmabufFrame {
    /// The dmabuf, the renderer's own until the size changes or it is dropped.
    pub fd: RawFd,
    /// Width and height in pixels.
    pub size: (u32, u32),
    /// Bytes from one row to the next: rows aligned to 256 bytes, as hardware encoders take them.
    pub stride: u32,
}

/// The dmabuf a streaming host reads, and the tightly packed buffer the composite pass writes
/// before its rows are copied there at the dmabuf's stride.
#[cfg(unix)]
struct DmabufTarget {
    width: u32,
    height: u32,
    stride: u32,
    packed: vk::Buffer,
    packed_memory: vk::DeviceMemory,
    out: vk::Buffer,
    out_memory: vk::DeviceMemory,
    fd: OwnedFd,
}

/// GPU-side segment record matching `struct GpuSegment` in `beam.vert` (`std430`, 32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GpuSegment {
    coords: [f32; 4],
    params: [f32; 4],
}

/// Push constants for `beam.vert`.
#[repr(C)]
#[derive(Clone, Copy)]
struct BeamPush {
    resolution: [f32; 2],
    inv_max_coord: f32,
    line_radius: f32,
}

/// Push constants for `composite.comp`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CompositePush {
    width: u32,
    height: u32,
    has_overlay: u32,
    _pad: u32,
}

struct MappedBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    ptr: *mut c_void,
}

struct OverlayImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    has_overlay: bool,
}

struct BeamTarget {
    width: u32,
    height: u32,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    needs_clear: bool,
}

#[cfg(unix)]
struct SharedSlot {
    id: u32,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    ready: vk::Semaphore,
    released: vk::Semaphore,
    used: bool,
}

struct FrameSlot {
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    segments: MappedBuffer,
    beam_set: vk::DescriptorSet,
    composite_set: vk::DescriptorSet,
}

/// Self-contained Vulkan vector renderer for `vexemu`.
pub struct GpuVectorRenderer {
    _entry: ash::Entry,
    instance: ash::Instance,
    device: ash::Device,
    queue: vk::Queue,
    #[cfg(unix)]
    queue_family: u32,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    device_uuid: [u8; 16],
    driver_uuid: [u8; 16],
    can_share: bool,
    #[cfg(unix)]
    can_dmabuf: bool,
    #[cfg(unix)]
    ext_mem_fd: Option<ash::khr::external_memory_fd::Device>,
    #[cfg(unix)]
    ext_sem_fd: Option<ash::khr::external_semaphore_fd::Device>,

    cmd_pool: vk::CommandPool,
    desc_pool: vk::DescriptorPool,
    render_pass: vk::RenderPass,
    decay_layout: vk::PipelineLayout,
    decay_pipeline: vk::Pipeline,
    beam_set_layout: vk::DescriptorSetLayout,
    beam_layout: vk::PipelineLayout,
    beam_pipeline: vk::Pipeline,
    composite_set_layout: vk::DescriptorSetLayout,
    composite_layout: vk::PipelineLayout,
    composite_pipeline: vk::Pipeline,
    nearest_sampler: vk::Sampler,
    linear_sampler: vk::Sampler,

    slots: Vec<FrameSlot>,
    slot_idx: usize,
    target: Option<BeamTarget>,
    overlay: OverlayImage,
    readback: Option<(u32, u32, MappedBuffer)>,
    #[cfg(unix)]
    shared: Option<(u32, u32, Vec<SharedSlot>)>,
    #[cfg(unix)]
    next_shared_id: u32,
    #[cfg(unix)]
    dmabuf: Option<DmabufTarget>,
    #[cfg(any(target_os = "android", target_os = "macos"))]
    pictures: Option<forge_gpu_picture::Ring>,
    #[cfg(any(target_os = "android", target_os = "macos"))]
    picture_out: Option<(u32, u32, vk::Buffer, vk::DeviceMemory)>,
    tuning: VectorTuning,
}

fn load_vulkan_entry() -> Result<ash::Entry, String> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let mut candidates = Vec::new();
        #[cfg(target_os = "macos")]
        {
            if let Ok(exe) = std::env::current_exe()
                && let Some(contents) = exe.parent().and_then(std::path::Path::parent)
            {
                candidates.push(contents.join("Frameworks/libMoltenVK.dylib"));
            }
            candidates.extend(
                [
                    "libvulkan.1.dylib",
                    "libvulkan.dylib",
                    "/opt/homebrew/lib/libvulkan.1.dylib",
                    "/opt/homebrew/opt/molten-vk/lib/libMoltenVK.dylib",
                    "/usr/local/lib/libvulkan.1.dylib",
                    "/usr/local/lib/libMoltenVK.dylib",
                ]
                .map(std::path::PathBuf::from),
            );
        }
        #[cfg(target_os = "ios")]
        {
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                candidates.push(dir.join("Frameworks/MoltenVK.framework/MoltenVK"));
                candidates.push(dir.join("Frameworks/libMoltenVK.dylib"));
            }
            candidates.extend(
                ["MoltenVK.framework/MoltenVK", "libMoltenVK.dylib"].map(std::path::PathBuf::from),
            );
        }
        for path in &candidates {
            if path.is_absolute() && !path.exists() {
                continue;
            }
            // SAFETY: loading a platform Vulkan/MoltenVK loader dynamic library.
            if let Ok(entry) = unsafe { ash::Entry::load_from(path) } {
                return Ok(entry);
            }
        }
    }
    // SAFETY: dynamically loads the system Vulkan loader (`libvulkan.so.1` / `vulkan-1.dll`).
    unsafe { ash::Entry::load() }.map_err(|e| format!("could not load Vulkan loader: {e}"))
}

impl GpuVectorRenderer {
    /// Initialize a Vulkan renderer, preferring a physical device whose `(device_uuid, driver_uuid)`
    /// matches `preferred` (so zero-copy sharing with `forge-app`'s OpenGL context succeeds).
    ///
    /// # Errors
    /// Returns a descriptive error string if Vulkan is unavailable or initialization fails.
    pub fn new(preferred: Option<(&[[u8; 16]], [u8; 16])>) -> Result<Self, String> {
        let entry = load_vulkan_entry()?;

        let app_info = vk::ApplicationInfo::default()
            .application_name(c"vexemu")
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_name(c"vexemu-gpu-vectors")
            .engine_version(vk::make_api_version(0, 0, 1, 0))
            .api_version(vk::API_VERSION_1_1);

        let mut inst_exts: Vec<*const std::ffi::c_char> = Vec::new();
        let mut inst_flags = vk::InstanceCreateFlags::empty();
        // SAFETY: querying available instance extensions before instance creation.
        if let Ok(avail) = unsafe { entry.enumerate_instance_extension_properties(None) } {
            let port = ash::khr::portability_enumeration::NAME;
            if avail.iter().any(|p| p.extension_name_as_c_str() == Ok(port)) {
                inst_exts.push(port.as_ptr());
                inst_flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
            }
        }

        let instance_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&inst_exts)
            .flags(inst_flags);
        // SAFETY: `app_info` and `instance_info` are valid for the duration of the call.
        let instance = unsafe { entry.create_instance(&instance_info, None) }
            .map_err(|e| format!("vkCreateInstance failed: {e}"))?;

        match Self::init_with_instance(entry, instance.clone(), preferred) {
            Ok(renderer) => Ok(renderer),
            Err(err) => {
                // SAFETY: `instance` has no remaining child objects on error.
                unsafe { instance.destroy_instance(None) };
                Err(err)
            }
        }
    }

    fn init_with_instance(
        entry: ash::Entry,
        instance: ash::Instance,
        preferred: Option<(&[[u8; 16]], [u8; 16])>,
    ) -> Result<Self, String> {
        // SAFETY: `instance` is valid.
        let physicals = unsafe { instance.enumerate_physical_devices() }
            .map_err(|e| format!("vkEnumeratePhysicalDevices failed: {e}"))?;
        if physicals.is_empty() {
            return Err("no Vulkan physical devices found".into());
        }

        let PickedDevice {
            physical,
            queue_family,
            device_uuid,
            driver_uuid,
            can_share,
            #[cfg(unix)]
            can_dmabuf,
            has_portability_subset,
            #[cfg(any(target_os = "android", target_os = "macos"))]
            picture_exts,
        } = pick_physical_device(&instance, &physicals, preferred)?;

        // SAFETY: `physical` belongs to `instance`.
        let mem_props = unsafe { instance.get_physical_device_memory_properties(physical) };

        let queue_priority = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&queue_priority)];

        let mut ext_names: Vec<*const std::ffi::c_char> = Vec::new();
        if has_portability_subset {
            ext_names.push(c"VK_KHR_portability_subset".as_ptr());
        }
        #[cfg(unix)]
        {
            if can_share || can_dmabuf {
                ext_names.push(ash::khr::external_memory_fd::NAME.as_ptr());
            }
            if can_share {
                ext_names.push(ash::khr::external_semaphore_fd::NAME.as_ptr());
            }
            if can_dmabuf {
                ext_names.push(ash::ext::external_memory_dma_buf::NAME.as_ptr());
            }
        }
        #[cfg(any(target_os = "android", target_os = "macos"))]
        if let Some(needed) = picture_exts {
            let fences = ash::khr::external_semaphore_fd::NAME;
            for &name in needed {
                if !(can_share && name == fences) {
                    ext_names.push(name.as_ptr());
                }
            }
        }

        let device_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_info)
            .enabled_extension_names(&ext_names);

        // SAFETY: `physical` and `device_info` are valid; requested extensions were verified.
        let device = unsafe { instance.create_device(physical, &device_info, None) }
            .map_err(|e| format!("vkCreateDevice failed: {e}"))?;

        #[cfg(any(target_os = "android", target_os = "macos"))]
        let pictures = if picture_exts.is_some() {
            // SAFETY: `device` was made from `physical` with `picture_exts`, and `Drop` destroys
            // the ring before destroying `device`.
            unsafe { forge_gpu_picture::Ring::new(&instance, physical, &device) }
        } else {
            None
        };

        // SAFETY: queue family index `queue_family` and queue index 0 were created above.
        let queue = unsafe { device.get_device_queue(queue_family, 0) };

        #[cfg(unix)]
        let ext_mem_fd = (can_share || can_dmabuf)
            .then(|| ash::khr::external_memory_fd::Device::new(&instance, &device));
        #[cfg(unix)]
        let ext_sem_fd =
            can_share.then(|| ash::khr::external_semaphore_fd::Device::new(&instance, &device));

        let pool_info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
            .queue_family_index(queue_family);
        // SAFETY: `device` is valid.
        let cmd_pool = unsafe { device.create_command_pool(&pool_info, None) }
            .map_err(|e| format!("vkCreateCommandPool failed: {e}"))?;

        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: (RING_SLOTS * 2) as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: (RING_SLOTS * 2) as u32,
            },
        ];
        let desc_pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets((RING_SLOTS * 2) as u32)
            .pool_sizes(&pool_sizes);
        // SAFETY: `device` is valid.
        let desc_pool = unsafe { device.create_descriptor_pool(&desc_pool_info, None) }
            .map_err(|e| format!("vkCreateDescriptorPool failed: {e}"))?;

        let render_pass = create_beam_render_pass(&device)?;
        let (decay_layout, decay_pipeline) = create_decay_pipeline(&device, render_pass)?;
        let (beam_set_layout, beam_layout, beam_pipeline) =
            create_beam_pipeline(&device, render_pass)?;
        let (composite_set_layout, composite_layout, composite_pipeline) =
            create_composite_pipeline(&device)?;

        let nearest_sampler = create_sampler(&device, vk::Filter::NEAREST)?;
        let linear_sampler = create_sampler(&device, vk::Filter::LINEAR)?;

        let cmd_alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(RING_SLOTS as u32);
        // SAFETY: `cmd_pool` belongs to `device`.
        let cmds = unsafe { device.allocate_command_buffers(&cmd_alloc) }
            .map_err(|e| format!("vkAllocateCommandBuffers failed: {e}"))?;

        let beam_layouts = [beam_set_layout; RING_SLOTS];
        let beam_alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(desc_pool)
            .set_layouts(&beam_layouts);
        // SAFETY: `desc_pool` has capacity for all sets.
        let beam_sets = unsafe { device.allocate_descriptor_sets(&beam_alloc) }
            .map_err(|e| format!("allocate beam descriptor sets failed: {e}"))?;

        let comp_layouts = [composite_set_layout; RING_SLOTS];
        let comp_alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(desc_pool)
            .set_layouts(&comp_layouts);
        // SAFETY: `desc_pool` has capacity for all sets.
        let comp_sets = unsafe { device.allocate_descriptor_sets(&comp_alloc) }
            .map_err(|e| format!("allocate composite descriptor sets failed: {e}"))?;

        let seg_bytes = (MAX_SEGMENTS * std::mem::size_of::<GpuSegment>()) as u64;
        let mut slots = Vec::with_capacity(RING_SLOTS);
        for i in 0..RING_SLOTS {
            let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            // SAFETY: `device` is valid.
            let fence = unsafe { device.create_fence(&fence_info, None) }
                .map_err(|e| format!("vkCreateFence failed: {e}"))?;
            let segments = create_mapped_buffer(
                &device,
                &mem_props,
                seg_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?;

            let seg_info =
                [vk::DescriptorBufferInfo { buffer: segments.buffer, offset: 0, range: seg_bytes }];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(beam_sets[i])
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&seg_info)];
            // SAFETY: `beam_sets[i]` and `segments.buffer` are valid.
            unsafe { device.update_descriptor_sets(&write, &[]) };

            slots.push(FrameSlot {
                cmd: cmds[i],
                fence,
                segments,
                beam_set: beam_sets[i],
                composite_set: comp_sets[i],
            });
        }

        // Create a dummy 1×1 transparent overlay image so descriptor binding 1 is always valid.
        let overlay = upload_overlay_image(
            &device,
            &mem_props,
            queue,
            cmd_pool,
            1,
            1,
            &[[0, 0, 0, 0]],
            false,
        )?;

        Ok(Self {
            _entry: entry,
            instance,
            device,
            queue,
            #[cfg(unix)]
            queue_family,
            mem_props,
            device_uuid,
            driver_uuid,
            can_share,
            #[cfg(unix)]
            can_dmabuf,
            #[cfg(unix)]
            ext_mem_fd,
            #[cfg(unix)]
            ext_sem_fd,
            cmd_pool,
            desc_pool,
            render_pass,
            decay_layout,
            decay_pipeline,
            beam_set_layout,
            beam_layout,
            beam_pipeline,
            composite_set_layout,
            composite_layout,
            composite_pipeline,
            nearest_sampler,
            linear_sampler,
            slots,
            slot_idx: 0,
            target: None,
            overlay,
            readback: None,
            #[cfg(unix)]
            shared: None,
            #[cfg(unix)]
            next_shared_id: 1,
            #[cfg(unix)]
            dmabuf: None,
            #[cfg(any(target_os = "android", target_os = "macos"))]
            pictures,
            #[cfg(any(target_os = "android", target_os = "macos"))]
            picture_out: None,
            tuning: VectorTuning::default(),
        })
    }

    /// Update live CRT vector beam tuning parameters (persistence, brightness, bloom radius).
    pub fn set_tuning(&mut self, tuning: VectorTuning) {
        self.tuning = VectorTuning {
            persistence: tuning.persistence.clamp(0.0, 0.99),
            brightness_scale: tuning.brightness_scale.clamp(0.2, 1.8),
            line_radius: tuning.line_radius.clamp(0.5, 3.0),
        };
    }

    /// Physical device UUID and driver UUID (`VkPhysicalDeviceIDProperties`), for matching
    /// `forge_app::screen::Sharing::accepts`.
    #[must_use]
    pub const fn device_uuids(&self) -> ([u8; 16], [u8; 16]) {
        (self.device_uuid, self.driver_uuid)
    }

    /// Whether this Vulkan device supports zero-copy opaque-FD buffer and semaphore export.
    #[must_use]
    pub const fn can_share(&self) -> bool {
        self.can_share
    }

    /// Whether frames can be drawn into a Linux dmabuf for a host that streams the game
    /// ([`Self::render_dmabuf`]).
    #[cfg(unix)]
    #[must_use]
    pub const fn can_dmabuf(&self) -> bool {
        self.can_dmabuf
    }

    /// Whether Android or macOS can show this GPU's pictures from where they are
    /// ([`Self::render_picture`]).
    #[cfg(any(target_os = "android", target_os = "macos"))]
    #[must_use]
    pub const fn shows_pictures(&self) -> bool {
        self.pictures.is_some()
    }

    /// Clear accumulated phosphor persistence before the next rendered frame (for reset / load).
    pub fn clear_persistence(&mut self) {
        if let Some(target) = &mut self.target {
            target.needs_clear = true;
        }
    }

    /// Drop any previously exported shared buffers so the next [`Self::render_shared`] call
    /// exports a fresh set (used after temporarily switching back to CPU pixel presentation).
    #[cfg(unix)]
    pub fn invalidate_shared(&mut self) {
        if let Some((_, _, old)) = self.shared.take() {
            // SAFETY: drain GPU work before freeing old shared slots.
            unsafe {
                let _ = self.device.device_wait_idle();
            }
            for slot in old {
                destroy_shared_slot(&self.device, slot);
            }
        }
    }

    /// Upload a native-resolution RGBA8888 overlay texture (or clear back to no overlay).
    ///
    /// # Errors
    /// Returns an error if texture allocation or upload fails.
    pub fn set_overlay(&mut self, overlay: Option<(u32, u32, &[[u8; 4]])>) -> Result<(), String> {
        // SAFETY: wait until no in-flight frame samples the previous overlay image.
        unsafe { self.device.device_wait_idle() }
            .map_err(|e| format!("vkDeviceWaitIdle failed: {e}"))?;

        let new_img = match overlay {
            Some((w, h, px)) if w > 0 && h > 0 && px.len() >= (w as usize) * (h as usize) => {
                upload_overlay_image(
                    &self.device,
                    &self.mem_props,
                    self.queue,
                    self.cmd_pool,
                    w,
                    h,
                    px,
                    true,
                )?
            }
            _ => upload_overlay_image(
                &self.device,
                &self.mem_props,
                self.queue,
                self.cmd_pool,
                1,
                1,
                &[[0, 0, 0, 0]],
                false,
            )?,
        };

        let old = std::mem::replace(&mut self.overlay, new_img);
        destroy_overlay_image(&self.device, old);
        Ok(())
    }

    /// Render `segments` at `(width, height)` into a zero-copy shared Vulkan output buffer.
    ///
    /// # Errors
    /// Returns an error if sharing is unsupported or Vulkan submission fails.
    #[cfg(unix)]
    pub fn render_shared(
        &mut self,
        width: u32,
        height: u32,
        segments: &[VectorSegment],
    ) -> Result<SharedFrame, String> {
        if !self.can_share {
            return Err("Vulkan external memory/semaphore FD extensions unavailable".into());
        }
        self.ensure_beam_target(width, height)?;
        let exported = self.ensure_shared_buffers(width, height)?;

        let idx = self.slot_idx;
        self.slot_idx = (self.slot_idx + 1) % RING_SLOTS;

        let fence = self.slots[idx].fence;
        // SAFETY: `fence` is valid; waits for this ring slot's previous submission.
        unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences failed: {e}"))?;
            self.device.reset_fences(&[fence]).map_err(|e| format!("vkResetFences failed: {e}"))?;
        }

        let seg_count =
            upload_segments(&self.slots[idx].segments, segments, self.tuning.brightness_scale);
        let target = self.target.as_mut().ok_or("missing beam target")?;
        let shared_slots = &mut self.shared.as_mut().ok_or("missing shared buffers")?.2;
        let out_slot = &mut shared_slots[idx];
        let out_bytes = u64::from(width) * u64::from(height) * 4;

        update_composite_descriptor(
            &self.device,
            self.slots[idx].composite_set,
            self.nearest_sampler,
            target.view,
            self.linear_sampler,
            self.overlay.view,
            out_slot.buffer,
            out_bytes,
        );

        let cmd = self.slots[idx].cmd;
        let was_used = out_slot.used;
        out_slot.used = true;
        let need_clear = target.needs_clear;
        target.needs_clear = false;

        record_frame_commands(
            &self.device,
            cmd,
            self.render_pass,
            self.decay_layout,
            self.decay_pipeline,
            self.beam_layout,
            self.beam_pipeline,
            self.composite_layout,
            self.composite_pipeline,
            self.slots[idx].beam_set,
            self.slots[idx].composite_set,
            target,
            need_clear,
            seg_count,
            self.overlay.has_overlay,
            self.tuning,
            out_slot.buffer,
            out_bytes,
            OutputSync::Shared { queue_family: self.queue_family, acquire_from_external: was_used },
        )?;

        let wait_sems = [out_slot.released];
        let wait_stages = [vk::PipelineStageFlags::COMPUTE_SHADER];
        let signal_sems = [out_slot.ready];
        let cmds = [cmd];
        let mut submit =
            vk::SubmitInfo::default().command_buffers(&cmds).signal_semaphores(&signal_sems);
        if was_used {
            submit = submit.wait_semaphores(&wait_sems).wait_dst_stage_mask(&wait_stages);
        }

        // SAFETY: command buffer, semaphores, and fence are valid and synchronized.
        unsafe {
            self.device
                .queue_submit(self.queue, &[submit], fence)
                .map_err(|e| format!("vkQueueSubmit failed: {e}"))?;
        }

        Ok(SharedFrame { buffers: exported, id: out_slot.id, width, height, stride: width * 4 })
    }

    /// **Renders `segments` at `(width, height)` into a Linux dmabuf** for a host that streams the
    /// game: the composite pass writes a packed buffer, whose rows are copied into the dmabuf at
    /// a 256-byte stride. The GPU has finished when this returns, so the host reads it at once.
    ///
    /// # Errors
    /// Returns an error if dmabuf export is unsupported or Vulkan execution fails.
    #[cfg(unix)]
    pub fn render_dmabuf(
        &mut self,
        width: u32,
        height: u32,
        segments: &[VectorSegment],
    ) -> Result<DmabufFrame, String> {
        if !self.can_dmabuf {
            return Err("VK_EXT_external_memory_dma_buf unavailable".into());
        }
        self.ensure_beam_target(width, height)?;
        self.ensure_dmabuf(width, height)?;

        let idx = self.slot_idx;
        self.slot_idx = (self.slot_idx + 1) % RING_SLOTS;
        let fence = self.slots[idx].fence;
        // SAFETY: `fence` is valid.
        unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences failed: {e}"))?;
            self.device.reset_fences(&[fence]).map_err(|e| format!("vkResetFences failed: {e}"))?;
        }

        let seg_count =
            upload_segments(&self.slots[idx].segments, segments, self.tuning.brightness_scale);
        let target = self.target.as_mut().ok_or("missing beam target")?;
        let out = self.dmabuf.as_ref().ok_or("missing dmabuf")?;
        let out_bytes = u64::from(width) * u64::from(height) * 4;

        update_composite_descriptor(
            &self.device,
            self.slots[idx].composite_set,
            self.nearest_sampler,
            target.view,
            self.linear_sampler,
            self.overlay.view,
            out.packed,
            out_bytes,
        );

        let cmd = self.slots[idx].cmd;
        let need_clear = target.needs_clear;
        target.needs_clear = false;

        record_frame_commands(
            &self.device,
            cmd,
            self.render_pass,
            self.decay_layout,
            self.decay_pipeline,
            self.beam_layout,
            self.beam_pipeline,
            self.composite_layout,
            self.composite_pipeline,
            self.slots[idx].beam_set,
            self.slots[idx].composite_set,
            target,
            need_clear,
            seg_count,
            self.overlay.has_overlay,
            self.tuning,
            out.packed,
            out_bytes,
            OutputSync::Dmabuf { dst: out.out, stride: out.stride },
        )?;

        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        // SAFETY: `cmd` and `fence` are valid; waited on at once, as the host reads the dmabuf
        // as soon as this returns.
        unsafe {
            self.device
                .queue_submit(self.queue, &[submit], fence)
                .map_err(|e| format!("vkQueueSubmit failed: {e}"))?;
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences (dmabuf) failed: {e}"))?;
        }
        Ok(DmabufFrame { fd: out.fd.as_raw_fd(), size: (width, height), stride: out.stride })
    }

    /// Drops the dmabuf, so that the next [`Self::render_dmabuf`] makes it again.
    #[cfg(unix)]
    pub fn invalidate_dmabuf(&mut self) {
        if let Some(old) = self.dmabuf.take() {
            // SAFETY: drain GPU work before freeing the dmabuf.
            unsafe {
                let _ = self.device.device_wait_idle();
            }
            destroy_dmabuf_target(&self.device, old);
        }
    }

    /// Render `segments` at `(width, height)` into a picture that Android or macOS shows from
    /// where it is (`AHardwareBuffer` with fences on Android, `IOSurface` on macOS).
    ///
    /// Returns `Ok(None)` while every picture of the ring is still shown or waiting to be.
    ///
    /// # Errors
    /// Returns an error if the device cannot share pictures or Vulkan execution fails.
    #[cfg(any(target_os = "android", target_os = "macos"))]
    pub fn render_picture(
        &mut self,
        width: u32,
        height: u32,
        segments: &[VectorSegment],
    ) -> Result<Option<PictureFrame>, String> {
        if self.pictures.is_none() {
            return Err("the GPU shares no pictures".into());
        }
        self.ensure_beam_target(width, height)?;
        self.ensure_picture_buffer(width, height)?;

        let Some(pic_target) =
            self.pictures.as_mut().ok_or("the GPU shares no pictures")?.begin((width, height))?
        else {
            return Ok(None);
        };

        let idx = self.slot_idx;
        self.slot_idx = (self.slot_idx + 1) % RING_SLOTS;
        let fence = self.slots[idx].fence;
        // SAFETY: `fence` is valid.
        let wait_res = unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences failed: {e}"))
                .and_then(|()| {
                    self.device
                        .reset_fences(&[fence])
                        .map_err(|e| format!("vkResetFences failed: {e}"))
                })
        };
        if let Err(err) = wait_res {
            if let Some(ring) = &mut self.pictures {
                ring.abandon(pic_target);
            }
            return Err(err);
        }

        let seg_count =
            upload_segments(&self.slots[idx].segments, segments, self.tuning.brightness_scale);
        let out_buf = match &self.picture_out {
            Some((_, _, buf, _)) => *buf,
            None => {
                if let Some(ring) = &mut self.pictures {
                    ring.abandon(pic_target);
                }
                return Err("missing picture output buffer".into());
            }
        };
        let out_bytes = u64::from(width) * u64::from(height) * 4;
        let Some(target) = self.target.as_mut() else {
            if let Some(ring) = &mut self.pictures {
                ring.abandon(pic_target);
            }
            return Err("missing beam target".into());
        };

        update_composite_descriptor(
            &self.device,
            self.slots[idx].composite_set,
            self.nearest_sampler,
            target.view,
            self.linear_sampler,
            self.overlay.view,
            out_buf,
            out_bytes,
        );

        let cmd = self.slots[idx].cmd;
        let need_clear = target.needs_clear;
        target.needs_clear = false;

        let ring = self.pictures.as_ref().ok_or("missing picture ring")?;
        let record_res = record_frame_commands(
            &self.device,
            cmd,
            self.render_pass,
            self.decay_layout,
            self.decay_pipeline,
            self.beam_layout,
            self.beam_pipeline,
            self.composite_layout,
            self.composite_pipeline,
            self.slots[idx].beam_set,
            self.slots[idx].composite_set,
            target,
            need_clear,
            seg_count,
            self.overlay.has_overlay,
            self.tuning,
            out_buf,
            out_bytes,
            OutputSync::Picture { ring, target: &pic_target },
        );
        if let Err(err) = record_res {
            if let Some(ring) = &mut self.pictures {
                ring.abandon(pic_target);
            }
            return Err(err);
        }

        let cmds = [cmd];
        let (waits, signals) = (pic_target.wait.as_slice(), pic_target.signal.as_slice());
        let stages = [vk::PipelineStageFlags::TRANSFER];
        let submit = vk::SubmitInfo::default()
            .command_buffers(&cmds)
            .wait_semaphores(waits)
            .wait_dst_stage_mask(&stages[..waits.len()])
            .signal_semaphores(signals);
        // SAFETY: `cmd`, semaphores, and `fence` are valid for this submission.
        let submit_res = unsafe {
            self.device
                .queue_submit(self.queue, &[submit], fence)
                .map_err(|e| format!("vkQueueSubmit (picture) failed: {e}"))
        };
        if let Err(err) = submit_res {
            if let Some(ring) = &mut self.pictures {
                ring.abandon(pic_target);
            }
            return Err(err);
        }

        // An `IOSurface` has no fence that the window waits for.
        #[cfg(target_os = "macos")]
        // SAFETY: `fence` was submitted above.
        unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences (picture) failed: {e}"))?;
        }

        self.pictures.as_mut().ok_or("missing picture ring")?.finish(pic_target).map(Some)
    }

    #[cfg(any(target_os = "android", target_os = "macos"))]
    fn ensure_picture_buffer(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some((w, h, _, _)) = &self.picture_out
            && *w == width
            && *h == height
        {
            return Ok(());
        }
        // SAFETY: drain GPU work before replacing the picture output buffer.
        unsafe { self.device.device_wait_idle() }
            .map_err(|e| format!("vkDeviceWaitIdle failed: {e}"))?;
        if let Some((_, _, buf, mem)) = self.picture_out.take() {
            // SAFETY: GPU is idle above.
            unsafe {
                self.device.destroy_buffer(buf, None);
                self.device.free_memory(mem, None);
            }
        }
        let bytes = u64::from(width) * u64::from(height) * 4;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let (buf, mem) = create_device_buffer(&self.device, &self.mem_props, bytes, usage)?;
        self.picture_out = Some((width, height, buf, mem));
        Ok(())
    }

    /// Render `segments` at `(width, height)` on the GPU and copy the RGBA8888 result into `dst`.
    ///
    /// Used when zero-copy OpenGL sharing is unavailable (headless tests, different GPUs, Windows,
    /// macOS).
    ///
    /// # Errors
    /// Returns an error if `dst` has the wrong length or Vulkan execution fails.
    pub fn render_pixels(
        &mut self,
        width: u32,
        height: u32,
        segments: &[VectorSegment],
        dst: &mut [u8],
    ) -> Result<(), String> {
        let expected = (width as usize) * (height as usize) * 4;
        if dst.len() != expected {
            return Err(format!("output slice length {} != expected {expected}", dst.len()));
        }
        self.ensure_beam_target(width, height)?;
        self.ensure_readback_buffer(width, height)?;

        let idx = self.slot_idx;
        self.slot_idx = (self.slot_idx + 1) % RING_SLOTS;

        let fence = self.slots[idx].fence;
        // SAFETY: `fence` is valid.
        unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences failed: {e}"))?;
            self.device.reset_fences(&[fence]).map_err(|e| format!("vkResetFences failed: {e}"))?;
        }

        let seg_count =
            upload_segments(&self.slots[idx].segments, segments, self.tuning.brightness_scale);
        let target = self.target.as_mut().ok_or("missing beam target")?;
        let rb = &self.readback.as_ref().ok_or("missing readback buffer")?.2;
        let out_bytes = expected as u64;

        update_composite_descriptor(
            &self.device,
            self.slots[idx].composite_set,
            self.nearest_sampler,
            target.view,
            self.linear_sampler,
            self.overlay.view,
            rb.buffer,
            out_bytes,
        );

        let cmd = self.slots[idx].cmd;
        let need_clear = target.needs_clear;
        target.needs_clear = false;

        record_frame_commands(
            &self.device,
            cmd,
            self.render_pass,
            self.decay_layout,
            self.decay_pipeline,
            self.beam_layout,
            self.beam_pipeline,
            self.composite_layout,
            self.composite_pipeline,
            self.slots[idx].beam_set,
            self.slots[idx].composite_set,
            target,
            need_clear,
            seg_count,
            self.overlay.has_overlay,
            self.tuning,
            rb.buffer,
            out_bytes,
            OutputSync::HostReadback,
        )?;

        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        // SAFETY: `cmd` and `fence` are valid; wait immediately so `rb.ptr` is host-visible.
        unsafe {
            self.device
                .queue_submit(self.queue, &[submit], fence)
                .map_err(|e| format!("vkQueueSubmit failed: {e}"))?;
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(|e| format!("vkWaitForFences (readback) failed: {e}"))?;
            ptr::copy_nonoverlapping(rb.ptr.cast::<u8>(), dst.as_mut_ptr(), expected);
        }
        Ok(())
    }

    fn ensure_beam_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some(t) = &self.target
            && t.width == width
            && t.height == height
        {
            return Ok(());
        }
        // SAFETY: drain GPU work before destroying old target resources.
        unsafe { self.device.device_wait_idle() }
            .map_err(|e| format!("vkDeviceWaitIdle failed: {e}"))?;
        if let Some(old) = self.target.take() {
            destroy_beam_target(&self.device, old);
        }
        self.target = Some(create_beam_target(
            &self.device,
            &self.mem_props,
            self.render_pass,
            width,
            height,
        )?);
        Ok(())
    }

    fn ensure_readback_buffer(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some((w, h, _)) = &self.readback
            && *w == width
            && *h == height
        {
            return Ok(());
        }
        // SAFETY: wait for GPU idle before replacing readback buffer.
        unsafe { self.device.device_wait_idle() }
            .map_err(|e| format!("vkDeviceWaitIdle failed: {e}"))?;
        if let Some((_, _, old)) = self.readback.take() {
            destroy_mapped_buffer(&self.device, old);
        }
        let bytes = u64::from(width) * u64::from(height) * 4;
        let buf = create_mapped_buffer(
            &self.device,
            &self.mem_props,
            bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.readback = Some((width, height, buf));
        Ok(())
    }

    #[cfg(unix)]
    fn ensure_dmabuf(&mut self, width: u32, height: u32) -> Result<(), String> {
        if let Some(t) = &self.dmabuf
            && t.width == width
            && t.height == height
        {
            return Ok(());
        }
        self.invalidate_dmabuf();
        let ext_mem = self.ext_mem_fd.as_ref().ok_or("missing external_memory_fd")?;
        let stride = (width * 4).next_multiple_of(256);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let (packed, packed_memory) = create_device_buffer(
            &self.device,
            &self.mem_props,
            u64::from(width) * u64::from(height) * 4,
            usage,
        )?;
        let made = create_dmabuf_buffer(
            &self.device,
            &self.mem_props,
            ext_mem,
            (u64::from(stride) * u64::from(height)).next_multiple_of(4096),
        );
        let (out, out_memory, fd) = match made {
            Ok(made) => made,
            Err(why) => {
                // SAFETY: `packed` was never used.
                unsafe {
                    self.device.destroy_buffer(packed, None);
                    self.device.free_memory(packed_memory, None);
                }
                return Err(why);
            }
        };
        self.dmabuf = Some(DmabufTarget {
            width,
            height,
            stride,
            packed,
            packed_memory,
            out,
            out_memory,
            fd,
        });
        Ok(())
    }

    #[cfg(unix)]
    fn ensure_shared_buffers(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<Vec<ExportedBuffer>, String> {
        if let Some((w, h, _)) = &self.shared
            && *w == width
            && *h == height
        {
            return Ok(Vec::new());
        }
        // SAFETY: wait for GPU idle before destroying previous shared buffers.
        unsafe { self.device.device_wait_idle() }
            .map_err(|e| format!("vkDeviceWaitIdle failed: {e}"))?;
        if let Some((_, _, old)) = self.shared.take() {
            for slot in old {
                destroy_shared_slot(&self.device, slot);
            }
        }

        let ext_mem = self.ext_mem_fd.as_ref().ok_or("missing external_memory_fd")?;
        let ext_sem = self.ext_sem_fd.as_ref().ok_or("missing external_semaphore_fd")?;
        let bytes = u64::from(width) * u64::from(height) * 4;

        let mut internal = Vec::with_capacity(RING_SLOTS);
        let mut exported = Vec::with_capacity(RING_SLOTS);

        for _ in 0..RING_SLOTS {
            let id = self.next_shared_id;
            self.next_shared_id = self.next_shared_id.wrapping_add(1).max(1);
            let (slot, exp) =
                create_shared_slot(&self.device, &self.mem_props, ext_mem, ext_sem, id, bytes)?;
            internal.push(slot);
            exported.push(exp);
        }
        self.slot_idx = 0;
        self.shared = Some((width, height, internal));
        Ok(exported)
    }
}

impl Drop for GpuVectorRenderer {
    fn drop(&mut self) {
        // SAFETY: wait for all GPU commands to finish, then destroy all Vulkan objects in reverse
        // dependency order.
        unsafe {
            let _ = self.device.device_wait_idle();
            #[cfg(unix)]
            if let Some((_, _, shared)) = self.shared.take() {
                for slot in shared {
                    destroy_shared_slot(&self.device, slot);
                }
            }
            if let Some((_, _, rb)) = self.readback.take() {
                destroy_mapped_buffer(&self.device, rb);
            }
            #[cfg(unix)]
            if let Some(out) = self.dmabuf.take() {
                destroy_dmabuf_target(&self.device, out);
            }
            #[cfg(any(target_os = "android", target_os = "macos"))]
            {
                if let Some(mut ring) = self.pictures.take() {
                    ring.destroy();
                }
                if let Some((_, _, buf, mem)) = self.picture_out.take() {
                    self.device.destroy_buffer(buf, None);
                    self.device.free_memory(mem, None);
                }
            }
            if let Some(target) = self.target.take() {
                destroy_beam_target(&self.device, target);
            }
            let dummy = OverlayImage {
                image: vk::Image::null(),
                memory: vk::DeviceMemory::null(),
                view: vk::ImageView::null(),
                has_overlay: false,
            };
            let ov = std::mem::replace(&mut self.overlay, dummy);
            destroy_overlay_image(&self.device, ov);

            for slot in self.slots.drain(..) {
                self.device.destroy_fence(slot.fence, None);
                destroy_mapped_buffer(&self.device, slot.segments);
            }
            self.device.destroy_sampler(self.nearest_sampler, None);
            self.device.destroy_sampler(self.linear_sampler, None);
            self.device.destroy_pipeline(self.composite_pipeline, None);
            self.device.destroy_pipeline_layout(self.composite_layout, None);
            self.device.destroy_descriptor_set_layout(self.composite_set_layout, None);
            self.device.destroy_pipeline(self.beam_pipeline, None);
            self.device.destroy_pipeline_layout(self.beam_layout, None);
            self.device.destroy_descriptor_set_layout(self.beam_set_layout, None);
            self.device.destroy_pipeline(self.decay_pipeline, None);
            self.device.destroy_pipeline_layout(self.decay_layout, None);
            self.device.destroy_render_pass(self.render_pass, None);
            self.device.destroy_descriptor_pool(self.desc_pool, None);
            self.device.destroy_command_pool(self.cmd_pool, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

enum OutputSync<'a> {
    #[cfg(unix)]
    Shared {
        queue_family: u32,
        acquire_from_external: bool,
    },
    HostReadback,
    /// The packed output's rows are copied into a streaming host's dmabuf at its stride.
    #[cfg(unix)]
    Dmabuf {
        dst: vk::Buffer,
        stride: u32,
    },
    /// The packed output is copied into a picture that Android or macOS shows from where it is.
    #[cfg(any(target_os = "android", target_os = "macos"))]
    Picture {
        ring: &'a forge_gpu_picture::Ring,
        target: &'a forge_gpu_picture::Target,
    },
    #[cfg(not(any(target_os = "android", target_os = "macos")))]
    _Marker(std::marker::PhantomData<&'a ()>),
}

fn upload_segments(buf: &MappedBuffer, segments: &[VectorSegment], brightness_scale: f32) -> u32 {
    let count = segments.len().min(MAX_SEGMENTS);
    if count == 0 {
        return 0;
    }
    let dst = buf.ptr.cast::<GpuSegment>();
    for (i, seg) in segments.iter().take(count).enumerate() {
        let z = f32::from(seg.intensity & 0x7F);
        // Match `Z_TO_BRIGHTNESS` gamma lift in `vexemu-core` (0.125..=1.0), scaled by tuning.
        let base = if z <= 0.0 { 0.0 } else { (32.0 + (z * 223.0) / 127.0) / 255.0 };
        let bright = (base * brightness_scale).clamp(0.0, 1.0);
        let rec = GpuSegment {
            coords: [seg.x0 as f32, seg.y0 as f32, seg.x1 as f32, seg.y1 as f32],
            params: [bright, 0.0, 0.0, 0.0],
        };
        // SAFETY: `buf.ptr` is mapped for `MAX_SEGMENTS` `GpuSegment` entries and `i < count <= MAX_SEGMENTS`.
        unsafe { dst.add(i).write(rec) };
    }
    count as u32
}

#[allow(clippy::too_many_arguments)]
fn record_frame_commands(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    render_pass: vk::RenderPass,
    decay_layout: vk::PipelineLayout,
    decay_pipeline: vk::Pipeline,
    beam_layout: vk::PipelineLayout,
    beam_pipeline: vk::Pipeline,
    composite_layout: vk::PipelineLayout,
    composite_pipeline: vk::Pipeline,
    beam_set: vk::DescriptorSet,
    composite_set: vk::DescriptorSet,
    target: &BeamTarget,
    need_clear: bool,
    seg_count: u32,
    has_overlay: bool,
    tuning: VectorTuning,
    out_buffer: vk::Buffer,
    out_bytes: u64,
    sync: OutputSync<'_>,
) -> Result<(), String> {
    let begin =
        vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    // SAFETY: `cmd` is not in flight (its fence was waited on) and its pool allows reset.
    unsafe {
        device
            .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
            .map_err(|e| format!("vkResetCommandBuffer failed: {e}"))?;
        device
            .begin_command_buffer(cmd, &begin)
            .map_err(|e| format!("vkBeginCommandBuffer failed: {e}"))?;

        let subresource = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };

        if need_clear {
            let to_clear = [vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .image(target.image)
                .subresource_range(subresource)];
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_clear,
            );
            let clear = vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 0.0] };
            device.cmd_clear_color_image(
                cmd,
                target.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &clear,
                &[subresource],
            );
            let to_attach = [vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(
                    vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                )
                .image(target.image)
                .subresource_range(subresource)];
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_attach,
            );
        } else {
            let to_attach = [vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_access_mask(vk::AccessFlags::SHADER_READ)
                .dst_access_mask(
                    vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                )
                .image(target.image)
                .subresource_range(subresource)];
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_attach,
            );
        }

        // Pass 1: decay previous phosphor persistence and accumulate new CRT beam segments.
        let rp_begin = vk::RenderPassBeginInfo::default()
            .render_pass(render_pass)
            .framebuffer(target.framebuffer)
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D { width: target.width, height: target.height },
            });
        device.cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);

        let viewport = [vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: target.width as f32,
            height: target.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }];
        let scissor = [vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D { width: target.width, height: target.height },
        }];
        device.cmd_set_viewport(cmd, 0, &viewport);
        device.cmd_set_scissor(cmd, 0, &scissor);

        if !need_clear {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, decay_pipeline);
            let decay_bytes = tuning.persistence.to_ne_bytes();
            device.cmd_push_constants(
                cmd,
                decay_layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                &decay_bytes,
            );
            device.cmd_draw(cmd, 3, 1, 0, 0);
        }

        if seg_count > 0 {
            let push = BeamPush {
                resolution: [target.width as f32, target.height as f32],
                inv_max_coord: 1.0 / (MAX_COORD as f32),
                line_radius: tuning.line_radius,
            };
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, beam_pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                beam_layout,
                0,
                &[beam_set],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                beam_layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                as_bytes(&push),
            );
            device.cmd_draw(cmd, 6, seg_count, 0, 0);
        }

        device.cmd_end_render_pass(cmd);

        // Acquire shared output buffer from OpenGL if it was previously handed out.
        #[cfg(unix)]
        if let OutputSync::Shared { queue_family, acquire_from_external: true } = sync {
            let acquire = [vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .dst_queue_family_index(queue_family)
                .buffer(out_buffer)
                .offset(0)
                .size(out_bytes)];
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &acquire,
                &[],
            );
        }

        // Prevent a previous frame's copy from reading `out_buffer` while this frame writes it.
        #[cfg(any(target_os = "android", target_os = "macos"))]
        if matches!(sync, OutputSync::Picture { .. }) {
            let reuse = [vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
                .buffer(out_buffer)
                .offset(0)
                .size(out_bytes)];
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &reuse,
                &[],
            );
        }

        // Pass 2: P4 phosphor tone-curve + native-resolution overlay composite into RGBA8888.
        let comp_push = CompositePush {
            width: target.width,
            height: target.height,
            has_overlay: u32::from(has_overlay),
            _pad: 0,
        };
        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, composite_pipeline);
        device.cmd_bind_descriptor_sets(
            cmd,
            vk::PipelineBindPoint::COMPUTE,
            composite_layout,
            0,
            &[composite_set],
            &[],
        );
        device.cmd_push_constants(
            cmd,
            composite_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            as_bytes(&comp_push),
        );
        device.cmd_dispatch(cmd, target.width.div_ceil(16), target.height.div_ceil(16), 1);

        match sync {
            #[cfg(unix)]
            OutputSync::Shared { queue_family, .. } => {
                let release = [vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::empty())
                    .src_queue_family_index(queue_family)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .buffer(out_buffer)
                    .offset(0)
                    .size(out_bytes)];
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &release,
                    &[],
                );
            }
            #[cfg(unix)]
            OutputSync::Dmabuf { dst, stride } => {
                let to_copy = [vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .buffer(out_buffer)
                    .offset(0)
                    .size(out_bytes)];
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &to_copy,
                    &[],
                );
                let row = u64::from(target.width) * 4;
                let regions: Vec<vk::BufferCopy> = (0..u64::from(target.height))
                    .map(|r| {
                        vk::BufferCopy::default()
                            .src_offset(r * row)
                            .dst_offset(r * u64::from(stride))
                            .size(row)
                    })
                    .collect();
                device.cmd_copy_buffer(cmd, out_buffer, dst, &regions);
                let done = [vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::MEMORY_READ)
                    .buffer(dst)
                    .offset(0)
                    .size(vk::WHOLE_SIZE)];
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &done,
                    &[],
                );
            }
            #[cfg(any(target_os = "android", target_os = "macos"))]
            OutputSync::Picture { ring, target: pic_target } => {
                let to_copy = [vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .buffer(out_buffer)
                    .offset(0)
                    .size(out_bytes)];
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &to_copy,
                    &[],
                );
                ring.copy_buffer(cmd, pic_target, out_buffer, 0, target.width);
            }
            #[cfg(not(any(target_os = "android", target_os = "macos")))]
            OutputSync::_Marker(_) => unreachable!(),
            OutputSync::HostReadback => {
                let to_host = [vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::HOST_READ)
                    .buffer(out_buffer)
                    .offset(0)
                    .size(out_bytes)];
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &[],
                    &to_host,
                    &[],
                );
            }
        }

        device.end_command_buffer(cmd).map_err(|e| format!("vkEndCommandBuffer failed: {e}"))?;
    }
    Ok(())
}

struct PickedDevice {
    physical: vk::PhysicalDevice,
    queue_family: u32,
    device_uuid: [u8; 16],
    driver_uuid: [u8; 16],
    can_share: bool,
    #[cfg(unix)]
    can_dmabuf: bool,
    has_portability_subset: bool,
    #[cfg(any(target_os = "android", target_os = "macos"))]
    picture_exts: Option<&'static [&'static CStr]>,
}

fn pick_physical_device(
    instance: &ash::Instance,
    physicals: &[vk::PhysicalDevice],
    preferred: Option<(&[[u8; 16]], [u8; 16])>,
) -> Result<PickedDevice, String> {
    let mut best: Option<(i32, PickedDevice)> = None;

    for &phys in physicals {
        // SAFETY: `phys` belongs to `instance`.
        let families = unsafe { instance.get_physical_device_queue_family_properties(phys) };
        let Some(qf) = families.iter().position(|f| {
            f.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
        }) else {
            continue;
        };

        let mut id_props = vk::PhysicalDeviceIDProperties::default();
        let device_type = {
            let mut props2 = vk::PhysicalDeviceProperties2::default().push_next(&mut id_props);
            // SAFETY: `phys` is valid and `props2` has `id_props` chained cleanly.
            unsafe { instance.get_physical_device_properties2(phys, &mut props2) };
            props2.properties.device_type
        };

        let dev_uuid = id_props.device_uuid;
        let drv_uuid = id_props.driver_uuid;

        // SAFETY: `phys` belongs to `instance`.
        let exts =
            unsafe { instance.enumerate_device_extension_properties(phys) }.unwrap_or_default();
        let has = |target: &std::ffi::CStr| {
            exts.iter().any(|e| e.extension_name_as_c_str() == Ok(target))
        };

        let has_portability_subset = has(c"VK_KHR_portability_subset");
        #[cfg(unix)]
        let can_share =
            has(ash::khr::external_memory_fd::NAME) && has(ash::khr::external_semaphore_fd::NAME);
        #[cfg(not(unix))]
        let can_share = false;
        #[cfg(unix)]
        let can_dmabuf = exports_dmabuf(instance, phys);
        #[cfg(any(target_os = "android", target_os = "macos"))]
        let picture_exts = forge_gpu_picture::extensions(has);

        let mut score = match device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 300,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 200,
            vk::PhysicalDeviceType::VIRTUAL_GPU => 100,
            _ => 10,
        };
        if let Some((pref_devs, pref_drv)) = preferred
            && drv_uuid == pref_drv
            && pref_devs.contains(&dev_uuid)
        {
            score += 1000;
        }
        if can_share {
            score += 50;
        }
        #[cfg(any(target_os = "android", target_os = "macos"))]
        if picture_exts.is_some() {
            score += 50;
        }

        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((
                score,
                PickedDevice {
                    physical: phys,
                    queue_family: qf as u32,
                    device_uuid: dev_uuid,
                    driver_uuid: drv_uuid,
                    can_share,
                    #[cfg(unix)]
                    can_dmabuf,
                    has_portability_subset,
                    #[cfg(any(target_os = "android", target_os = "macos"))]
                    picture_exts,
                },
            ));
        }
    }

    best.map(|(_, picked)| picked)
        .ok_or_else(|| "no Vulkan device with graphics+compute queue found".into())
}

/// Whether `phys` exports a storage buffer's memory as a Linux dmabuf.
#[cfg(unix)]
fn exports_dmabuf(instance: &ash::Instance, phys: vk::PhysicalDevice) -> bool {
    // SAFETY: `phys` belongs to `instance`.
    let exts = unsafe { instance.enumerate_device_extension_properties(phys) }.unwrap_or_default();
    let has = |target: &CStr| {
        exts.iter().any(|e| {
            // SAFETY: Vulkan guarantees null-terminated extension names.
            unsafe { CStr::from_ptr(e.extension_name.as_ptr()) == target }
        })
    };
    if !has(ash::khr::external_memory_fd::NAME) || !has(ash::ext::external_memory_dma_buf::NAME) {
        return false;
    }
    let dma = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let info = vk::PhysicalDeviceExternalBufferInfo::default()
        .usage(vk::BufferUsageFlags::TRANSFER_DST)
        .handle_type(dma);
    let mut props = vk::ExternalBufferProperties::default();
    // SAFETY: a Vulkan 1.1 query on `phys`, which the instance was made for.
    unsafe { instance.get_physical_device_external_buffer_properties(phys, &info, &mut props) };
    let memory = props.external_memory_properties;
    memory.external_memory_features.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
        && memory.compatible_handle_types.contains(dma)
}

/// A device-local buffer of `size` bytes.
#[cfg(unix)]
fn create_device_buffer(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    size: u64,
    usage: vk::BufferUsageFlags,
) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
    let info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    // SAFETY: `device` is valid.
    let buffer = unsafe { device.create_buffer(&info, None) }
        .map_err(|e| format!("vkCreateBuffer failed: {e}"))?;
    // SAFETY: `buffer` belongs to `device`.
    let reqs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let memory =
        find_memory_type(mem_props, reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
            .and_then(|mem_type| {
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(reqs.size)
                    .memory_type_index(mem_type);
                // SAFETY: `alloc` is valid for `device`.
                unsafe { device.allocate_memory(&alloc, None) }
                    .map_err(|e| format!("vkAllocateMemory failed: {e}"))
            })
            .and_then(|memory| {
                // SAFETY: `memory` satisfies `buffer`'s requirements.
                match unsafe { device.bind_buffer_memory(buffer, memory, 0) } {
                    Ok(()) => Ok(memory),
                    Err(e) => {
                        // SAFETY: `memory` is unused.
                        unsafe { device.free_memory(memory, None) };
                        Err(format!("vkBindBufferMemory failed: {e}"))
                    }
                }
            });
    match memory {
        Ok(memory) => Ok((buffer, memory)),
        Err(why) => {
            // SAFETY: `buffer` is unused.
            unsafe { device.destroy_buffer(buffer, None) };
            Err(why)
        }
    }
}

/// A device-local buffer of `size` bytes whose memory is exported as a Linux dmabuf
/// (dedicated, `DMA_BUF_EXT`).
#[cfg(unix)]
fn create_dmabuf_buffer(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    ext_mem: &ash::khr::external_memory_fd::Device,
    size: u64,
) -> Result<(vk::Buffer, vk::DeviceMemory, OwnedFd), String> {
    let handle_type = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(handle_type);
    let info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(vk::BufferUsageFlags::TRANSFER_DST)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .push_next(&mut external);
    // SAFETY: `device` is valid and `external` outlives the call.
    let buffer = unsafe { device.create_buffer(&info, None) }
        .map_err(|e| format!("vkCreateBuffer(dmabuf) failed: {e}"))?;
    // SAFETY: `buffer` belongs to `device`.
    let reqs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let fail = |why: String, memory: Option<vk::DeviceMemory>| {
        // SAFETY: neither is in use.
        unsafe {
            device.destroy_buffer(buffer, None);
            if let Some(memory) = memory {
                device.free_memory(memory, None);
            }
        }
        Err(why)
    };
    let mem_type = match find_memory_type(
        mem_props,
        reqs.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    ) {
        Ok(t) => t,
        Err(why) => return fail(why, None),
    };
    let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(handle_type);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
    let alloc = vk::MemoryAllocateInfo::default()
        .allocation_size(reqs.size)
        .memory_type_index(mem_type)
        .push_next(&mut export)
        .push_next(&mut dedicated);
    // SAFETY: `alloc` and its chain are valid for this call.
    let memory = match unsafe { device.allocate_memory(&alloc, None) } {
        Ok(memory) => memory,
        Err(e) => return fail(format!("vkAllocateMemory(dmabuf) failed: {e}"), None),
    };
    // SAFETY: `memory` satisfies `buffer`'s requirements.
    if let Err(e) = unsafe { device.bind_buffer_memory(buffer, memory, 0) } {
        return fail(format!("vkBindBufferMemory(dmabuf) failed: {e}"), Some(memory));
    }
    let fd_info = vk::MemoryGetFdInfoKHR::default().memory(memory).handle_type(handle_type);
    // SAFETY: `memory` was allocated for export as a dmabuf.
    let raw = match unsafe { ext_mem.get_memory_fd(&fd_info) } {
        Ok(raw) => raw,
        Err(e) => return fail(format!("vkGetMemoryFdKHR(dmabuf) failed: {e}"), Some(memory)),
    };
    // SAFETY: Vulkan handed this process the descriptor.
    Ok((buffer, memory, unsafe { OwnedFd::from_raw_fd(raw) }))
}

#[cfg(unix)]
fn destroy_dmabuf_target(device: &ash::Device, target: DmabufTarget) {
    // SAFETY: the caller drained the GPU; the descriptor closes with `target.fd`.
    unsafe {
        device.destroy_buffer(target.packed, None);
        device.free_memory(target.packed_memory, None);
        device.destroy_buffer(target.out, None);
        device.free_memory(target.out_memory, None);
    }
}

fn find_memory_type(
    props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    required: vk::MemoryPropertyFlags,
) -> Result<u32, String> {
    for i in 0..props.memory_type_count {
        if (type_bits & (1 << i)) != 0
            && props.memory_types[i as usize].property_flags.contains(required)
        {
            return Ok(i);
        }
    }
    Err(format!("no suitable Vulkan memory type (bits={type_bits:#x}, flags={required:?})"))
}

fn create_shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule, String> {
    if !bytes.len().is_multiple_of(4) {
        return Err("SPIR-V byte length is not a multiple of 4".into());
    }
    let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c)).collect();
    let info = vk::ShaderModuleCreateInfo::default().code(&words);
    // SAFETY: `words` is a valid 32-bit aligned SPIR-V stream for the duration of this call.
    unsafe { device.create_shader_module(&info, None) }
        .map_err(|e| format!("vkCreateShaderModule failed: {e}"))
}

fn create_beam_render_pass(device: &ash::Device) -> Result<vk::RenderPass, String> {
    let attachment = [vk::AttachmentDescription::default()
        .format(vk::Format::R16_SFLOAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::LOAD)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];

    let color_ref = [vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    }];
    let subpass = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_ref)];
    let dep = [vk::SubpassDependency::default()
        .src_subpass(0)
        .dst_subpass(vk::SUBPASS_EXTERNAL)
        .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags::COMPUTE_SHADER)
        .dst_access_mask(vk::AccessFlags::SHADER_READ)];

    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachment)
        .subpasses(&subpass)
        .dependencies(&dep);
    // SAFETY: `device` and `info` are valid.
    unsafe { device.create_render_pass(&info, None) }
        .map_err(|e| format!("vkCreateRenderPass failed: {e}"))
}

fn create_decay_pipeline(
    device: &ash::Device,
    render_pass: vk::RenderPass,
) -> Result<(vk::PipelineLayout, vk::Pipeline), String> {
    let push = [vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::FRAGMENT,
        offset: 0,
        size: std::mem::size_of::<f32>() as u32,
    }];
    let layout_info = vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&push);
    // SAFETY: `device` is valid.
    let layout = unsafe { device.create_pipeline_layout(&layout_info, None) }
        .map_err(|e| format!("create decay pipeline layout failed: {e}"))?;

    let vs = create_shader_module(device, shaders::DECAY_VERT)?;
    let fs = create_shader_module(device, shaders::DECAY_FRAG)?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vs)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fs)
            .name(c"main"),
    ];
    let blend = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::DST_COLOR)
        .dst_color_blend_factor(vk::BlendFactor::ZERO)
        .color_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::R)];

    let pipe = create_graphics_pipeline(device, render_pass, layout, &stages, &blend);
    // SAFETY: shader modules can be destroyed immediately after pipeline creation.
    unsafe {
        device.destroy_shader_module(vs, None);
        device.destroy_shader_module(fs, None);
    }
    Ok((layout, pipe?))
}

fn create_beam_pipeline(
    device: &ash::Device,
    render_pass: vk::RenderPass,
) -> Result<(vk::DescriptorSetLayout, vk::PipelineLayout, vk::Pipeline), String> {
    let bindings = [vk::DescriptorSetLayoutBinding::default()
        .binding(0)
        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::VERTEX)];
    let set_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
    // SAFETY: `device` is valid.
    let set_layout = unsafe { device.create_descriptor_set_layout(&set_info, None) }
        .map_err(|e| format!("create beam set layout failed: {e}"))?;

    let set_layouts = [set_layout];
    let push = [vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::VERTEX,
        offset: 0,
        size: std::mem::size_of::<BeamPush>() as u32,
    }];
    let layout_info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&set_layouts)
        .push_constant_ranges(&push);
    // SAFETY: `device` and `set_layout` are valid.
    let layout = unsafe { device.create_pipeline_layout(&layout_info, None) }
        .map_err(|e| format!("create beam pipeline layout failed: {e}"))?;

    let vs = create_shader_module(device, shaders::BEAM_VERT)?;
    let fs = create_shader_module(device, shaders::BEAM_FRAG)?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vs)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fs)
            .name(c"main"),
    ];
    let blend = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE)
        .color_blend_op(vk::BlendOp::MAX)
        .color_write_mask(vk::ColorComponentFlags::R)];

    let pipe = create_graphics_pipeline(device, render_pass, layout, &stages, &blend);
    // SAFETY: shader modules can be destroyed immediately after pipeline creation.
    unsafe {
        device.destroy_shader_module(vs, None);
        device.destroy_shader_module(fs, None);
    }
    Ok((set_layout, layout, pipe?))
}

fn create_graphics_pipeline(
    device: &ash::Device,
    render_pass: vk::RenderPass,
    layout: vk::PipelineLayout,
    stages: &[vk::PipelineShaderStageCreateInfo<'_>],
    blend_attachments: &[vk::PipelineColorBlendAttachmentState],
) -> Result<vk::Pipeline, String> {
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state =
        vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let color_blend =
        vk::PipelineColorBlendStateCreateInfo::default().attachments(blend_attachments);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let info = [vk::GraphicsPipelineCreateInfo::default()
        .stages(stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0)];

    // SAFETY: all referenced pipeline state structs live through the call.
    let pipes = unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }
        .map_err(|(_, e)| format!("vkCreateGraphicsPipelines failed: {e}"))?;
    Ok(pipes[0])
}

fn create_composite_pipeline(
    device: &ash::Device,
) -> Result<(vk::DescriptorSetLayout, vk::PipelineLayout, vk::Pipeline), String> {
    let bindings = [
        vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
        vk::DescriptorSetLayoutBinding::default()
            .binding(1)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
        vk::DescriptorSetLayoutBinding::default()
            .binding(2)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
    ];
    let set_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
    // SAFETY: `device` is valid.
    let set_layout = unsafe { device.create_descriptor_set_layout(&set_info, None) }
        .map_err(|e| format!("create composite set layout failed: {e}"))?;

    let set_layouts = [set_layout];
    let push = [vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::COMPUTE,
        offset: 0,
        size: std::mem::size_of::<CompositePush>() as u32,
    }];
    let layout_info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&set_layouts)
        .push_constant_ranges(&push);
    // SAFETY: `device` and `set_layout` are valid.
    let layout = unsafe { device.create_pipeline_layout(&layout_info, None) }
        .map_err(|e| format!("create composite pipeline layout failed: {e}"))?;

    let cs = create_shader_module(device, shaders::COMPOSITE_COMP)?;
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(cs)
        .name(c"main");
    let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout)];
    // SAFETY: `stage` and `layout` are valid.
    let pipes = unsafe { device.create_compute_pipelines(vk::PipelineCache::null(), &info, None) }
        .map_err(|(_, e)| format!("vkCreateComputePipelines failed: {e}"));
    // SAFETY: shader module is no longer needed after pipeline creation.
    unsafe { device.destroy_shader_module(cs, None) };
    Ok((set_layout, layout, pipes?[0]))
}

fn create_sampler(device: &ash::Device, filter: vk::Filter) -> Result<vk::Sampler, String> {
    let info = vk::SamplerCreateInfo::default()
        .mag_filter(filter)
        .min_filter(filter)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
    // SAFETY: `device` is valid.
    unsafe { device.create_sampler(&info, None) }
        .map_err(|e| format!("vkCreateSampler failed: {e}"))
}

fn create_mapped_buffer(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    size: u64,
    usage: vk::BufferUsageFlags,
) -> Result<MappedBuffer, String> {
    let buf_info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    // SAFETY: `device` is valid.
    let buffer = unsafe { device.create_buffer(&buf_info, None) }
        .map_err(|e| format!("vkCreateBuffer failed: {e}"))?;
    // SAFETY: `buffer` belongs to `device`.
    let reqs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let mem_type = find_memory_type(
        mem_props,
        reqs.memory_type_bits,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    let alloc =
        vk::MemoryAllocateInfo::default().allocation_size(reqs.size).memory_type_index(mem_type);
    // SAFETY: `alloc` is valid for `device`.
    let memory = unsafe { device.allocate_memory(&alloc, None) }
        .map_err(|e| format!("vkAllocateMemory failed: {e}"))?;
    // SAFETY: `memory` satisfies `buffer` requirements and is mapped once for the buffer's lifetime.
    let ptr = unsafe {
        device
            .bind_buffer_memory(buffer, memory, 0)
            .map_err(|e| format!("vkBindBufferMemory failed: {e}"))?;
        device
            .map_memory(memory, 0, size, vk::MemoryMapFlags::empty())
            .map_err(|e| format!("vkMapMemory failed: {e}"))?
    };
    Ok(MappedBuffer { buffer, memory, ptr })
}

fn destroy_mapped_buffer(device: &ash::Device, buf: MappedBuffer) {
    // SAFETY: caller ensured buffer is not in use.
    unsafe {
        device.unmap_memory(buf.memory);
        device.destroy_buffer(buf.buffer, None);
        device.free_memory(buf.memory, None);
    }
}

fn create_beam_target(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    render_pass: vk::RenderPass,
    width: u32,
    height: u32,
) -> Result<BeamTarget, String> {
    let img_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R16_SFLOAT)
        .extent(vk::Extent3D { width, height, depth: 1 })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_DST,
        )
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: `device` is valid.
    let image = unsafe { device.create_image(&img_info, None) }
        .map_err(|e| format!("create beam image failed: {e}"))?;
    // SAFETY: `image` belongs to `device`.
    let reqs = unsafe { device.get_image_memory_requirements(image) };
    let mem_type =
        find_memory_type(mem_props, reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
    let alloc =
        vk::MemoryAllocateInfo::default().allocation_size(reqs.size).memory_type_index(mem_type);
    // SAFETY: `alloc` satisfies `image` requirements.
    let memory = unsafe { device.allocate_memory(&alloc, None) }
        .map_err(|e| format!("allocate beam image memory failed: {e}"))?;
    // SAFETY: `memory` satisfies `image` requirements.
    unsafe { device.bind_image_memory(image, memory, 0) }
        .map_err(|e| format!("bind beam image memory failed: {e}"))?;

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(vk::Format::R16_SFLOAT)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        });
    // SAFETY: `image` is bound and valid.
    let view = unsafe { device.create_image_view(&view_info, None) }
        .map_err(|e| format!("create beam image view failed: {e}"))?;

    let attachments = [view];
    let fb_info = vk::FramebufferCreateInfo::default()
        .render_pass(render_pass)
        .attachments(&attachments)
        .width(width)
        .height(height)
        .layers(1);
    // SAFETY: `render_pass` and `view` match in format and dimensions.
    let framebuffer = unsafe { device.create_framebuffer(&fb_info, None) }
        .map_err(|e| format!("create beam framebuffer failed: {e}"))?;

    Ok(BeamTarget { width, height, image, memory, view, framebuffer, needs_clear: true })
}

fn destroy_beam_target(device: &ash::Device, target: BeamTarget) {
    // SAFETY: caller waited for GPU idle before destroying target.
    unsafe {
        device.destroy_framebuffer(target.framebuffer, None);
        device.destroy_image_view(target.view, None);
        device.destroy_image(target.image, None);
        device.free_memory(target.memory, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn upload_overlay_image(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    cmd_pool: vk::CommandPool,
    width: u32,
    height: u32,
    pixels: &[[u8; 4]],
    has_overlay: bool,
) -> Result<OverlayImage, String> {
    let byte_len = (width as usize) * (height as usize) * 4;
    let staging = create_mapped_buffer(
        device,
        mem_props,
        byte_len as u64,
        vk::BufferUsageFlags::TRANSFER_SRC,
    )?;
    // SAFETY: `staging.ptr` is mapped for `byte_len` bytes and `pixels` has at least `width * height` entries.
    unsafe {
        ptr::copy_nonoverlapping(pixels.as_ptr().cast::<u8>(), staging.ptr.cast::<u8>(), byte_len);
    }

    let img_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .extent(vk::Extent3D { width, height, depth: 1 })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: `device` is valid.
    let image = unsafe { device.create_image(&img_info, None) }
        .map_err(|e| format!("create overlay image failed: {e}"))?;
    // SAFETY: `image` belongs to `device`.
    let reqs = unsafe { device.get_image_memory_requirements(image) };
    let mem_type =
        find_memory_type(mem_props, reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
    let alloc =
        vk::MemoryAllocateInfo::default().allocation_size(reqs.size).memory_type_index(mem_type);
    // SAFETY: `alloc` is valid for `image`.
    let memory = unsafe { device.allocate_memory(&alloc, None) }
        .map_err(|e| format!("allocate overlay image memory failed: {e}"))?;
    // SAFETY: `memory` satisfies `image` requirements.
    unsafe { device.bind_image_memory(image, memory, 0) }
        .map_err(|e| format!("bind overlay image memory failed: {e}"))?;

    let cmd_alloc = vk::CommandBufferAllocateInfo::default()
        .command_pool(cmd_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    // SAFETY: `cmd_pool` belongs to `device`.
    let cmd = unsafe { device.allocate_command_buffers(&cmd_alloc) }
        .map_err(|e| format!("allocate overlay upload cmd failed: {e}"))?[0];

    let subresource = vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    };

    // SAFETY: one-shot upload command buffer submitted and waited to completion before freeing staging.
    unsafe {
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        device
            .begin_command_buffer(cmd, &begin)
            .map_err(|e| format!("begin overlay upload failed: {e}"))?;
        let to_dst = [vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .image(image)
            .subresource_range(subresource)];
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &to_dst,
        );
        let region = [vk::BufferImageCopy {
            buffer_offset: 0,
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            },
            image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
            image_extent: vk::Extent3D { width, height, depth: 1 },
        }];
        device.cmd_copy_buffer_to_image(
            cmd,
            staging.buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &region,
        );
        let to_shader = [vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .image(image)
            .subresource_range(subresource)];
        device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &to_shader,
        );
        device.end_command_buffer(cmd).map_err(|e| format!("end overlay upload failed: {e}"))?;

        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        device
            .queue_submit(queue, &[submit], vk::Fence::null())
            .map_err(|e| format!("submit overlay upload failed: {e}"))?;
        device.queue_wait_idle(queue).map_err(|e| format!("wait overlay upload failed: {e}"))?;
        device.free_command_buffers(cmd_pool, &cmds);
    }
    destroy_mapped_buffer(device, staging);

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .subresource_range(subresource);
    // SAFETY: `image` is bound and populated.
    let view = unsafe { device.create_image_view(&view_info, None) }
        .map_err(|e| format!("create overlay image view failed: {e}"))?;

    Ok(OverlayImage { image, memory, view, has_overlay })
}

fn destroy_overlay_image(device: &ash::Device, img: OverlayImage) {
    if img.image == vk::Image::null() {
        return;
    }
    // SAFETY: caller ensured no command buffer uses `img`.
    unsafe {
        device.destroy_image_view(img.view, None);
        device.destroy_image(img.image, None);
        device.free_memory(img.memory, None);
    }
}

#[cfg(unix)]
fn create_shared_slot(
    device: &ash::Device,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    ext_mem: &ash::khr::external_memory_fd::Device,
    ext_sem: &ash::khr::external_semaphore_fd::Device,
    id: u32,
    size: u64,
) -> Result<(SharedSlot, ExportedBuffer), String> {
    let mut ext_buf = vk::ExternalMemoryBufferCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    let buf_info = vk::BufferCreateInfo::default()
        .push_next(&mut ext_buf)
        .size(size)
        .usage(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    // SAFETY: `device` has `VK_KHR_external_memory_fd` enabled.
    let buffer = unsafe { device.create_buffer(&buf_info, None) }
        .map_err(|e| format!("create shared buffer failed: {e}"))?;
    // SAFETY: `buffer` belongs to `device`.
    let reqs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let mem_type =
        find_memory_type(mem_props, reqs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;

    let mut export_alloc = vk::ExportMemoryAllocateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
    let alloc = vk::MemoryAllocateInfo::default()
        .push_next(&mut export_alloc)
        .push_next(&mut dedicated)
        .allocation_size(reqs.size)
        .memory_type_index(mem_type);
    // SAFETY: `alloc` chains valid export and dedicated allocation structs.
    let memory = unsafe { device.allocate_memory(&alloc, None) }
        .map_err(|e| format!("allocate shared buffer memory failed: {e}"))?;
    // SAFETY: `memory` satisfies `buffer` requirements.
    unsafe { device.bind_buffer_memory(buffer, memory, 0) }
        .map_err(|e| format!("bind shared buffer memory failed: {e}"))?;

    let fd_info = vk::MemoryGetFdInfoKHR::default()
        .memory(memory)
        .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    // SAFETY: `memory` was allocated with `OPAQUE_FD` export enabled; returned FD is newly owned.
    let mem_fd = unsafe {
        let raw =
            ext_mem.get_memory_fd(&fd_info).map_err(|e| format!("vkGetMemoryFdKHR failed: {e}"))?;
        OwnedFd::from_raw_fd(raw)
    };

    let (ready, ready_fd) = create_exported_semaphore(device, ext_sem)?;
    let (released, released_fd) = create_exported_semaphore(device, ext_sem)?;

    let slot = SharedSlot { id, buffer, memory, ready, released, used: false };
    let exported = ExportedBuffer {
        id,
        memory: mem_fd,
        allocation: reqs.size,
        size,
        dedicated: true,
        ready: ready_fd,
        released: released_fd,
    };
    Ok((slot, exported))
}

#[cfg(unix)]
fn create_exported_semaphore(
    device: &ash::Device,
    ext_sem: &ash::khr::external_semaphore_fd::Device,
) -> Result<(vk::Semaphore, OwnedFd), String> {
    let mut export = vk::ExportSemaphoreCreateInfo::default()
        .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
    let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);
    // SAFETY: `device` has `VK_KHR_external_semaphore_fd` enabled.
    let sem = unsafe { device.create_semaphore(&info, None) }
        .map_err(|e| format!("create exported semaphore failed: {e}"))?;
    let fd_info = vk::SemaphoreGetFdInfoKHR::default()
        .semaphore(sem)
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
    // SAFETY: `sem` was created with `OPAQUE_FD` export enabled; returned FD is newly owned.
    let fd = unsafe {
        let raw = ext_sem
            .get_semaphore_fd(&fd_info)
            .map_err(|e| format!("vkGetSemaphoreFdKHR failed: {e}"))?;
        OwnedFd::from_raw_fd(raw)
    };
    Ok((sem, fd))
}

#[cfg(unix)]
fn destroy_shared_slot(device: &ash::Device, slot: SharedSlot) {
    // SAFETY: caller waited for GPU idle before destroying shared slot.
    unsafe {
        device.destroy_semaphore(slot.ready, None);
        device.destroy_semaphore(slot.released, None);
        device.destroy_buffer(slot.buffer, None);
        device.free_memory(slot.memory, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_composite_descriptor(
    device: &ash::Device,
    set: vk::DescriptorSet,
    beam_sampler: vk::Sampler,
    beam_view: vk::ImageView,
    overlay_sampler: vk::Sampler,
    overlay_view: vk::ImageView,
    out_buffer: vk::Buffer,
    out_bytes: u64,
) {
    let beam_info = [vk::DescriptorImageInfo {
        sampler: beam_sampler,
        image_view: beam_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let ov_info = [vk::DescriptorImageInfo {
        sampler: overlay_sampler,
        image_view: overlay_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let out_info = [vk::DescriptorBufferInfo { buffer: out_buffer, offset: 0, range: out_bytes }];
    let writes = [
        vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&beam_info),
        vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(1)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&ov_info),
        vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(2)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&out_info),
    ];
    // SAFETY: all referenced samplers, image views, and output buffer are valid and live.
    unsafe { device.update_descriptor_sets(&writes, &[]) };
}

fn as_bytes<T: Copy>(val: &T) -> &[u8] {
    // SAFETY: `T` is a plain `#[repr(C)]` `Copy` push-constant struct of `f32`/`u32` fields with no padding.
    unsafe { std::slice::from_raw_parts(ptr::from_ref(val).cast::<u8>(), std::mem::size_of::<T>()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_dimensions_preserves_arbitrary_and_fractional_sizes() {
        assert_eq!(clamp_dimensions(668, 891), (668, 891));
        assert_eq!(clamp_dimensions(810, 1080), (810, 1080));
        assert_eq!(clamp_dimensions(1620, 2160), (1620, 2160));
        assert_eq!(clamp_dimensions(10, 10), (64, 64));
        assert_eq!(clamp_dimensions(9999, 9999), (4096, 4096));
    }

    #[test]
    fn embedded_spirv_shaders_have_valid_magic() {
        for spv in [
            shaders::DECAY_VERT,
            shaders::DECAY_FRAG,
            shaders::BEAM_VERT,
            shaders::BEAM_FRAG,
            shaders::COMPOSITE_COMP,
        ] {
            assert!(spv.len() >= 20 && spv.len().is_multiple_of(4));
            let magic = u32::from_le_bytes([spv[0], spv[1], spv[2], spv[3]]);
            assert_eq!(magic, 0x0723_0203, "expected SPIR-V magic word");
        }
    }
}
