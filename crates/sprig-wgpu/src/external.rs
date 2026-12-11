//! Engine textures share the paint shader's image binding and sampling rules.
use super::*;

pub(crate) struct ExternalTexture {
    pub(crate) key: u64,
    pub(crate) view: wgpu::TextureView,
    pub(crate) bind: wgpu::BindGroup,
}

impl Renderer {
    /// Binds a host texture to an [`sprig_paint::sprig_image::Image::external`] key. `None` restores its CPU
    /// reference (transparent if absent). The renderer holds a texture handle until replaced or removed.
    /// Textures must be 2D, single-layer, single-sampled RGBA8/BGRA8 unorm with TEXTURE_BINDING usage and
    /// premultiplied, sRGB-encoded colors. Their dimensions must match every image using the key.
    /// Host writes must be submitted before Sprig samples it; do not sample the current render target.
    /// Changing its contents requires no document update or prepare. Rebinding works between renders too.
    /// For a resize, use a new key for the new source and texture, prepare the changed document, then remove
    /// the old key. This lets frames still in flight retain their original texture and dimensions.
    pub fn set_texture(
        &mut self,
        queue: &wgpu::Queue,
        key: u64,
        texture: Option<wgpu::Texture>,
    ) -> Result<(), &'static str> {
        if key == 0 {
            return Err("a texture key must be nonzero");
        }
        if let Some(t) = &texture {
            if t.dimension() != wgpu::TextureDimension::D2
                || t.depth_or_array_layers() != 1
                || t.sample_count() != 1
                || !matches!(
                    t.format(),
                    wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
                )
                || !t.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
            {
                return Err("texture needs single-sample 2D RGBA8/BGRA8 unorm and TEXTURE_BINDING usage");
            }
            if self.core.passes().iter().flat_map(|p| &p.items).any(|item| {
                matches!(item, PassItem::Image(image, _) if image.texture_key() == Some(key) && image.size() != (t.width(), t.height()))
            }) { return Err("texture dimensions do not match the image"); }
        }
        match texture {
            Some(t) => {
                self.textures.insert(key, t);
            }
            None => {
                self.textures.remove(&key);
            }
        }
        self.external.retain(|_, t| t.key != key);
        self.sync_external(&self.device.clone(), queue);
        Ok(())
    }

    pub(crate) fn sync_external(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let images: std::collections::BTreeMap<_, _> = self
            .core
            .passes()
            .iter()
            .flat_map(|p| &p.items)
            .filter_map(|item| match item {
                PassItem::Image(image, _) => Some((image.id(), image.clone())),
                _ => None,
            })
            .collect();
        self.external.retain(|id, _| images.contains_key(id));
        for (id, image) in images {
            if self.external.contains_key(&id) {
                continue;
            }
            let key = image.texture_key().expect("external image");
            let (width, height) = image.size();
            let texture = if let Some(texture) = self.textures.get(&key) {
                assert_eq!(
                    (texture.width(), texture.height()),
                    (width, height),
                    "host texture dimensions must match the image"
                );
                texture.clone()
            } else {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("sprig external image reference"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                queue.write_texture(
                    texture.as_image_copy(),
                    image.rgba(0),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    texture.size(),
                );
                texture
            };
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                mip_level_count: Some(1),
                ..Default::default()
            });
            let bind = self.paint_bind(device, &view);
            self.external.insert(id, ExternalTexture { key, view, bind });
        }
    }
}
