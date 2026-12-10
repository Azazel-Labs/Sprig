//! Sprig's shaders as SPIR-V for RenderingDevice: their math (the WGSL the wgpu renderer runs) with Godot's
//! bindings (paint_godot.wgsl, fx_godot.wgsl), translated by naga. Each stage is a module of its own whose entry
//! point is `main`, as RenderingDevice's drivers look it up.

/// A shader's two stages, as SPIR-V words.
pub struct Spirv {
    pub vertex: Vec<u32>,
    pub fragment: Vec<u32>,
}

/// Sprig's paint shader for RenderingDevice.
pub fn paint() -> Result<Spirv, String> {
    translate(sprig::render::SHADER_CORE, include_str!("paint_godot.wgsl"))
}

/// Sprig's effect shader for RenderingDevice.
pub fn effects() -> Result<Spirv, String> {
    translate(sprig::fx::SHADER_CORE, include_str!("fx_godot.wgsl"))
}

/// The blit that copies a scene into the root target, opaque.
pub fn scene() -> Result<Spirv, String> {
    translate("", include_str!("scene_godot.wgsl"))
}

/// The shader made of `math` and `bindings` (WGSL), whose entry points are `vs` and `fs`.
fn translate(math: &str, bindings: &str) -> Result<Spirv, String> {
    let source = format!("{math}\n{bindings}");
    let module = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
    Ok(Spirv {
        vertex: stage(&module, "vs", naga::ShaderStage::Vertex)?,
        fragment: stage(&module, "fs", naga::ShaderStage::Fragment)?,
    })
}

/// Entry point `name` of `module` alone, renamed `main`, as SPIR-V.
fn stage(module: &naga::Module, name: &str, stage: naga::ShaderStage) -> Result<Vec<u32>, String> {
    let mut module = module.clone();
    module.entry_points.retain(|e| e.name == name && e.stage == stage);
    let Some(entry) = module.entry_points.first_mut() else {
        return Err(format!("the shader has no {stage:?} entry point `{name}`"));
    };
    entry.name = "main".to_owned();
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::IMMEDIATES,
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string(""))?;
    let options = naga::back::spv::Options {
        // Godot's drivers take SPIR-V 1.0 to 1.3.
        lang_version: (1, 3),
        flags: naga::back::spv::WriterFlags::empty(),
        ..Default::default()
    };
    let pipeline = naga::back::spv::PipelineOptions {
        shader_stage: stage,
        entry_point: "main".to_owned(),
    };
    naga::back::spv::write_vec(&module, &info, &options, Some(&pipeline)).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shaders_translate() {
        for spirv in [super::paint(), super::effects(), super::scene()] {
            let spirv = spirv.expect("the shader translates");
            // SPIR-V's magic number heads both stages.
            assert_eq!(spirv.vertex[0], 0x0723_0203);
            assert_eq!(spirv.fragment[0], 0x0723_0203);
        }
    }

    /// The size of the struct `name` in the shader of `math` and `bindings`, as a storage buffer lays it out.
    fn size_of_struct(math: &str, bindings: &str, name: &str) -> u32 {
        let source = format!(
            "{math}
{bindings}"
        );
        let module = naga::front::wgsl::parse_str(&source).expect("it parses");
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no struct {name}"));
        ty.inner.size(module.to_ctx())
    }

    #[test]
    fn the_records_have_the_render_cores_strides() {
        let paint = (sprig::render::SHADER_CORE, include_str!("paint_godot.wgsl"));
        let fx = (sprig::fx::SHADER_CORE, include_str!("fx_godot.wgsl"));
        let stride = sprig::render::GLOBALS_STRIDE as u32;
        assert_eq!(size_of_struct(paint.0, paint.1, "GlobalsSlot"), stride);
        assert_eq!(
            size_of_struct(paint.0, paint.1, "InstanceRecord") as u64,
            sprig::render::INSTANCE_STRIDE
        );
        assert_eq!(size_of_struct(fx.0, fx.1, "FxGlobalsSlot"), stride);
        assert_eq!(
            size_of_struct(fx.0, fx.1, "InstRecord") as usize,
            size_of::<sprig::fx::Instance>()
        );
    }
}
