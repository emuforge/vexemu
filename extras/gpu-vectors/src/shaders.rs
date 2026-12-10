//! Precompiled SPIR-V shaders for the Vulkan GPU vector renderer.
//!
//! Rebuild with `shaders/build.sh` (requires `glslc`) after modifying any `.vert`, `.frag`, or
//! `.comp` source under `shaders/`.

pub(crate) const DECAY_VERT: &[u8] = include_bytes!("../shaders/spv/decay.vert.spv");
pub(crate) const DECAY_FRAG: &[u8] = include_bytes!("../shaders/spv/decay.frag.spv");
pub(crate) const BEAM_VERT: &[u8] = include_bytes!("../shaders/spv/beam.vert.spv");
pub(crate) const BEAM_FRAG: &[u8] = include_bytes!("../shaders/spv/beam.frag.spv");
pub(crate) const COMPOSITE_COMP: &[u8] = include_bytes!("../shaders/spv/composite.comp.spv");
