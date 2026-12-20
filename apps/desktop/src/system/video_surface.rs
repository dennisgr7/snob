#[cfg(any(windows, test))]
use anyhow::Result;

pub const SURFACE_BG_RGB: [f32; 3] = [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0];

pub struct Nv12Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub y_plane: &'a [u8],
    pub y_stride: u32,
    pub uv_plane: &'a [u8],
    pub uv_stride: u32,
    pub bt709: bool,
}

pub fn contain_rect(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> [f32; 4] {
    let sw = src_w.max(1) as f32;
    let sh = src_h.max(1) as f32;
    let dw = dst_w.max(1) as f32;
    let dh = dst_h.max(1) as f32;
    let scale = (dw / sw).min(dh / sh);
    let vw = (sw * scale).max(1.0);
    let vh = (sh * scale).max(1.0);
    let vx = (dw - vw) * 0.5;
    let vy = (dh - vh) * 0.5;
    [vx, vy, vw, vh]
}

#[cfg(any(windows, test))]
fn plane_min_bytes(row_bytes: u32, rows: u32, stride: u32) -> Option<usize> {
    if row_bytes == 0 || rows == 0 || stride < row_bytes {
        return None;
    }
    let prefix = (rows - 1) as usize;
    prefix
        .checked_mul(stride as usize)?
        .checked_add(row_bytes as usize)
}

#[cfg(any(windows, test))]
fn validate_nv12(frame: &Nv12Frame<'_>) -> Result<(u32, u32)> {
    if frame.width == 0 || frame.height == 0 {
        anyhow::bail!("empty NV12 frame: {}x{}", frame.width, frame.height);
    }
    let y_need = plane_min_bytes(frame.width, frame.height, frame.y_stride).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid NV12 Y stride {} for width {}",
            frame.y_stride,
            frame.width
        )
    })?;
    if frame.y_plane.len() < y_need {
        anyhow::bail!(
            "NV12 Y plane too short: {} < {}",
            frame.y_plane.len(),
            y_need
        );
    }
    let chroma_w = frame.width.div_ceil(2);
    let chroma_h = frame.height.div_ceil(2);
    let uv_row_bytes = chroma_w
        .checked_mul(2)
        .ok_or_else(|| anyhow::anyhow!("NV12 chroma width overflow"))?;
    let uv_need = plane_min_bytes(uv_row_bytes, chroma_h, frame.uv_stride).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid NV12 UV stride {} for chroma row bytes {}",
            frame.uv_stride,
            uv_row_bytes
        )
    })?;
    if frame.uv_plane.len() < uv_need {
        anyhow::bail!(
            "NV12 UV plane too short: {} < {}",
            frame.uv_plane.len(),
            uv_need
        );
    }
    Ok((chroma_w, chroma_h))
}

#[cfg(any(windows, test))]
fn validate_bgra(width: u32, height: u32, stride: u32, bgra: &[u8]) -> Result<()> {
    if width == 0 || height == 0 {
        anyhow::bail!("empty BGRA frame: {}x{}", width, height);
    }
    let row_bytes = width
        .checked_mul(4)
        .ok_or_else(|| anyhow::anyhow!("BGRA width overflow"))?;
    let need = plane_min_bytes(row_bytes, height, stride)
        .ok_or_else(|| anyhow::anyhow!("invalid BGRA stride {} for width {}", stride, width))?;
    if bgra.len() < need {
        anyhow::bail!("BGRA buffer too short: {} < {}", bgra.len(), need);
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use anyhow::{Context, Result, anyhow};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_SAMPLER_DESC,
        D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Buffer, ID3D11DepthStencilView, ID3D11Device,
        ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    };
    #[cfg(test)]
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
        DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3,
        IDXGIFactory2, IDXGISwapChain1,
    };
    use windows::core::{BOOL, IUnknown, Interface, PCSTR, s};

    use super::{Nv12Frame, SURFACE_BG_RGB, contain_rect, validate_bgra, validate_nv12};

    const SHADER_SOURCE: &str = r#"
cbuffer Params : register(b0) {
    float4 m0;
    float4 m1;
    float4 m2;
    float4 target;
    float4 video_rect;
    float4 bg_mode;
};
Texture2D tex_primary : register(t0);
Texture2D tex_chroma : register(t1);
SamplerState linear_sampler : register(s0);
struct VertexOut {
    float4 pos : SV_Position;
};
VertexOut vs(uint id : SV_VertexID) {
    VertexOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}
float4 ps(VertexOut i) : SV_Target {
    float2 p = i.pos.xy;
    float2 half_size = target.xy * 0.5;
    float r = clamp(target.z, 0.0, min(half_size.x, half_size.y));
    float2 q = abs(p - half_size) - (half_size - r);
    float sdf = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    float alpha = saturate(0.5 - sdf);
    if (alpha <= 0.0) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    float2 uv = (p - video_rect.xy) / video_rect.zw;
    float3 rgb = bg_mode.xyz;
    if (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) {
        if (bg_mode.w > 0.5) {
            rgb = tex_primary.SampleLevel(linear_sampler, uv, 0.0).rgb;
        } else {
            float y = tex_primary.SampleLevel(linear_sampler, uv, 0.0).r - (16.0 / 255.0);
            float2 c = tex_chroma.SampleLevel(linear_sampler, uv, 0.0).rg - (128.0 / 255.0);
            float3 yuv = float3(y, c.x, c.y);
            rgb = saturate(float3(dot(m0.xyz, yuv), dot(m1.xyz, yuv), dot(m2.xyz, yuv)));
        }
    }
    return float4(rgb * alpha, alpha);
}
"#;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ShaderParams {
        m0: [f32; 4],
        m1: [f32; 4],
        m2: [f32; 4],
        target: [f32; 4],
        video_rect: [f32; 4],
        bg_mode: [f32; 4],
    }

    impl ShaderParams {
        fn new(
            src_size: (u32, u32),
            dst_size: (u32, u32),
            radius_px: f32,
            bgra: bool,
            bt709: bool,
        ) -> Self {
            let (m0, m1, m2) = if bt709 {
                (
                    [1.164384, 0.0, 1.792741, 0.0],
                    [1.164384, -0.213249, -0.532909, 0.0],
                    [1.164384, 2.112402, 0.0, 0.0],
                )
            } else {
                (
                    [1.164384, 0.0, 1.596027, 0.0],
                    [1.164384, -0.391762, -0.812968, 0.0],
                    [1.164384, 2.017232, 0.0, 0.0],
                )
            };
            let radius = if radius_px.is_finite() {
                radius_px.max(0.0)
            } else {
                0.0
            };
            Self {
                m0,
                m1,
                m2,
                target: [
                    dst_size.0.max(1) as f32,
                    dst_size.1.max(1) as f32,
                    radius,
                    0.0,
                ],
                video_rect: contain_rect(src_size.0, src_size.1, dst_size.0, dst_size.1),
                bg_mode: [
                    SURFACE_BG_RGB[0],
                    SURFACE_BG_RGB[1],
                    SURFACE_BG_RGB[2],
                    if bgra { 1.0 } else { 0.0 },
                ],
            }
        }
    }

    fn compile_shader(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: `SHADER_SOURCE` is a valid UTF-8 byte buffer alive for the call,
        // `entry` and `target` are NUL-terminated ASCII strings, and output blobs are
        // owned COM pointers written by `D3DCompile`.
        let res = unsafe {
            D3DCompile(
                SHADER_SOURCE.as_ptr().cast::<c_void>(),
                SHADER_SOURCE.len(),
                PCSTR::null(),
                None,
                None,
                entry,
                target,
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        if let Err(err) = res {
            let detail = errors
                .map(|blob| {
                    // SAFETY: `blob` is a valid `ID3DBlob` returned by `D3DCompile`; its
                    // pointer and byte length remain valid while `blob` is alive.
                    let bytes = unsafe {
                        std::slice::from_raw_parts(
                            blob.GetBufferPointer().cast::<u8>(),
                            blob.GetBufferSize(),
                        )
                    };
                    String::from_utf8_lossy(bytes).into_owned()
                })
                .unwrap_or_default();
            return Err(anyhow!("shader compile failed: {err} {detail}"));
        }
        let blob = code.context("D3DCompile produced no bytecode")?;
        // SAFETY: `blob` is a valid `ID3DBlob` returned by `D3DCompile`; its buffer
        // pointer and byte size are valid for the duration of the copy.
        let bytes = unsafe {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        Ok(bytes.to_vec())
    }

    type ShaderBytecode = Result<(Vec<u8>, Vec<u8>), String>;

    fn compiled_shaders() -> Result<&'static (Vec<u8>, Vec<u8>)> {
        static CACHE: OnceLock<ShaderBytecode> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                let vs = compile_shader(s!("vs"), s!("vs_4_0")).map_err(|e| e.to_string())?;
                let ps = compile_shader(s!("ps"), s!("ps_4_0")).map_err(|e| e.to_string())?;
                Ok((vs, ps))
            })
            .as_ref()
            .map_err(|err| anyhow!("{err}"))
    }

    fn create_device(driver: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device = None;
        let mut context = None;
        // SAFETY: `D3D11CreateDevice` writes valid COM pointers into `device` and
        // `context` on success; `levels` outlives the call.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        match (device, context) {
            (Some(device), Some(context)) => Ok((device, context)),
            _ => Err(anyhow!("D3D11CreateDevice returned no device")),
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum PixelFormat {
        Nv12,
        Bgra,
    }

    struct SourceTextures {
        width: u32,
        height: u32,
        format: PixelFormat,
        primary: ID3D11Texture2D,
        primary_srv: ID3D11ShaderResourceView,
        chroma: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
    }

    pub(super) struct GpuPipeline {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        vs: ID3D11VertexShader,
        ps: ID3D11PixelShader,
        cb: ID3D11Buffer,
        sampler: ID3D11SamplerState,
        textures: Option<SourceTextures>,
        #[cfg(test)]
        texture_allocations: u64,
    }

    impl GpuPipeline {
        pub(super) fn new() -> Result<Self> {
            let (device, context) = create_device(D3D_DRIVER_TYPE_HARDWARE)
                .or_else(|_| create_device(D3D_DRIVER_TYPE_WARP))
                .context("creating D3D11 device for video surface")?;
            let (vs_bytes, ps_bytes) = compiled_shaders()?;
            let mut vs = None;
            let mut ps = None;
            let mut cb = None;
            let mut sampler = None;
            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<ShaderParams>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            // SAFETY: `device` is a live `ID3D11Device`; shader bytecode slices and
            // descriptor references are valid for the duration of each creation call.
            unsafe {
                device.CreateVertexShader(vs_bytes, None, Some(&mut vs))?;
                device.CreatePixelShader(ps_bytes, None, Some(&mut ps))?;
                device.CreateBuffer(&cb_desc, None, Some(&mut cb))?;
                device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            }
            Ok(Self {
                device,
                context,
                vs: vs.context("CreateVertexShader returned none")?,
                ps: ps.context("CreatePixelShader returned none")?,
                cb: cb.context("CreateBuffer returned none")?,
                sampler: sampler.context("CreateSamplerState returned none")?,
                textures: None,
                #[cfg(test)]
                texture_allocations: 0,
            })
        }

        fn create_texture_srv(
            &self,
            width: u32,
            height: u32,
            format: DXGI_FORMAT,
        ) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width.max(1),
                Height: height.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let mut texture = None;
            let mut srv = None;
            // SAFETY: `self.device` is live and `desc` describes a valid 2D shader
            // resource texture; `texture` is checked before creating its view.
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.context("CreateTexture2D returned none")?;
                self.device
                    .CreateShaderResourceView(&texture, None, Some(&mut srv))?;
                Ok((
                    texture,
                    srv.context("CreateShaderResourceView returned none")?,
                ))
            }
        }

        fn ensure_textures(
            &mut self,
            width: u32,
            height: u32,
            format: PixelFormat,
        ) -> Result<&SourceTextures> {
            let needs_alloc = self.textures.as_ref().is_none_or(|tex| {
                tex.width != width || tex.height != height || tex.format != format
            });
            if needs_alloc {
                let (primary, primary_srv, chroma) = match format {
                    PixelFormat::Nv12 => {
                        let (y_tex, y_srv) =
                            self.create_texture_srv(width, height, DXGI_FORMAT_R8_UNORM)?;
                        let (uv_tex, uv_srv) = self.create_texture_srv(
                            width.div_ceil(2),
                            height.div_ceil(2),
                            DXGI_FORMAT_R8G8_UNORM,
                        )?;
                        (y_tex, y_srv, Some((uv_tex, uv_srv)))
                    }
                    PixelFormat::Bgra => {
                        let (tex, srv) =
                            self.create_texture_srv(width, height, DXGI_FORMAT_B8G8R8A8_UNORM)?;
                        (tex, srv, None)
                    }
                };
                self.textures = Some(SourceTextures {
                    width,
                    height,
                    format,
                    primary,
                    primary_srv,
                    chroma,
                });
                #[cfg(test)]
                {
                    self.texture_allocations += 1;
                }
            }
            Ok(self.textures.as_ref().expect("source textures allocated"))
        }

        pub(super) fn upload_nv12(&mut self, frame: &Nv12Frame<'_>) -> Result<()> {
            let _ = validate_nv12(frame)?;
            self.ensure_textures(frame.width, frame.height, PixelFormat::Nv12)?;
            let tex = self.textures.as_ref().expect("NV12 textures allocated");
            let (uv_tex, _) = tex.chroma.as_ref().expect("NV12 chroma texture allocated");
            // SAFETY: `validate_nv12` verified that `y_plane` and `uv_plane` contain
            // enough bytes for their full texture dimensions and row strides.
            unsafe {
                self.context.UpdateSubresource(
                    &tex.primary,
                    0,
                    None,
                    frame.y_plane.as_ptr().cast::<c_void>(),
                    frame.y_stride,
                    0,
                );
                self.context.UpdateSubresource(
                    uv_tex,
                    0,
                    None,
                    frame.uv_plane.as_ptr().cast::<c_void>(),
                    frame.uv_stride,
                    0,
                );
            }
            Ok(())
        }

        pub(super) fn upload_bgra(
            &mut self,
            width: u32,
            height: u32,
            stride: u32,
            bgra: &[u8],
        ) -> Result<()> {
            validate_bgra(width, height, stride, bgra)?;
            self.ensure_textures(width, height, PixelFormat::Bgra)?;
            let tex = self.textures.as_ref().expect("BGRA texture allocated");
            // SAFETY: `validate_bgra` verified that `bgra` contains enough bytes for
            // `height` rows with row pitch `stride`.
            unsafe {
                self.context.UpdateSubresource(
                    &tex.primary,
                    0,
                    None,
                    bgra.as_ptr().cast::<c_void>(),
                    stride,
                    0,
                );
            }
            Ok(())
        }

        pub(super) fn draw(
            &self,
            rtv: &ID3D11RenderTargetView,
            dst_size: (u32, u32),
            radius_px: f32,
            bt709: bool,
        ) -> Result<()> {
            let tex = self
                .textures
                .as_ref()
                .context("no uploaded video frame to draw")?;
            let params = ShaderParams::new(
                (tex.width, tex.height),
                dst_size,
                radius_px,
                tex.format == PixelFormat::Bgra,
                bt709,
            );
            let viewport = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: dst_size.0.max(1) as f32,
                Height: dst_size.1.max(1) as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            let srvs = [
                Some(tex.primary_srv.clone()),
                tex.chroma.as_ref().map(|(_, srv)| srv.clone()),
            ];
            // SAFETY: all D3D11 objects belong to `self.device`, `params` matches the
            // constant buffer layout and size, and the shader draws a 3-vertex fullscreen
            // triangle using `SV_VertexID` with no vertex buffer needed.
            unsafe {
                self.context.UpdateSubresource(
                    &self.cb,
                    0,
                    None,
                    (&raw const params).cast::<c_void>(),
                    0,
                    0,
                );
                self.context.OMSetRenderTargets(
                    Some(&[Some(rtv.clone())]),
                    None::<&ID3D11DepthStencilView>,
                );
                self.context.RSSetViewports(Some(&[viewport]));
                self.context
                    .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.context.VSSetShader(&self.vs, None);
                self.context.PSSetShader(&self.ps, None);
                self.context
                    .PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
                self.context
                    .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
                self.context.PSSetShaderResources(0, Some(&srvs));
                self.context.Draw(3, 0);
                self.context.PSSetShaderResources(0, Some(&[None, None]));
                self.context
                    .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
            }
            Ok(())
        }

        pub(super) fn unbind(&self) {
            // SAFETY: unbinding resources and clearing pipeline state on a live context
            // drops any internal references held by D3D11 before resizing or teardown.
            unsafe {
                self.context.PSSetShaderResources(0, Some(&[None, None]));
                self.context
                    .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
                self.context.ClearState();
                self.context.Flush();
            }
        }

        pub(super) fn trim(&self) {
            self.unbind();
            if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
                // SAFETY: `dxgi` is a live `IDXGIDevice3` for our D3D11 device; trimming
                // releases driver-cached allocations safely when idle.
                unsafe {
                    dxgi.Trim();
                }
            }
        }

        #[cfg(test)]
        pub(super) fn texture_allocations(&self) -> u64 {
            self.texture_allocations
        }

        #[cfg(test)]
        pub(super) fn render_offscreen(
            &self,
            dst_w: u32,
            dst_h: u32,
            radius_px: f32,
            bt709: bool,
        ) -> Result<Vec<u8>> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: dst_w,
                Height: dst_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..desc
            };
            let mut target = None;
            let mut rtv = None;
            let mut staging = None;
            // SAFETY: all textures and views are created on `self.device` with matching
            // `dst_w`x`dst_h` dimensions; the mapped staging memory is read strictly
            // within `dst_w * 4` bytes per row and unmapped before returning.
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut target))?;
                let target = target.context("offscreen target texture missing")?;
                self.device
                    .CreateRenderTargetView(&target, None, Some(&mut rtv))?;
                let rtv = rtv.context("offscreen render target view missing")?;
                self.draw(&rtv, (dst_w, dst_h), radius_px, bt709)?;
                self.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
                let staging = staging.context("offscreen staging texture missing")?;
                self.context.CopyResource(&staging, &target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let row_bytes = (dst_w as usize) * 4;
                let mut out = Vec::with_capacity(row_bytes * (dst_h as usize));
                for y in 0..dst_h {
                    let row = std::slice::from_raw_parts(
                        mapped
                            .pData
                            .cast::<u8>()
                            .add((y as usize) * (mapped.RowPitch as usize)),
                        row_bytes,
                    );
                    out.extend_from_slice(row);
                }
                self.context.Unmap(&staging, 0);
                Ok(out)
            }
        }
    }

    fn hwnd_of(window: &gpui_kit::Window) -> Result<HWND> {
        let handle = HasWindowHandle::window_handle(window)
            .map_err(|err| anyhow!("failed to read window handle: {err}"))?;
        match handle.as_raw() {
            RawWindowHandle::Win32(raw) => Ok(HWND(raw.hwnd.get() as *mut c_void)),
            _ => Err(anyhow!("window is not a Win32 HWND")),
        }
    }

    pub struct VideoSurface {
        gpu: GpuPipeline,
        dcomp: IDCompositionDevice,
        target: IDCompositionTarget,
        visual: IDCompositionVisual,
        swap_chain: IDXGISwapChain1,
        width: u32,
        height: u32,
        offset_x: f32,
        offset_y: f32,
        radius_px: f32,
        visible: bool,
    }

    impl VideoSurface {
        pub fn new(window: &gpui_kit::Window) -> Result<Self> {
            let hwnd = hwnd_of(window)?;
            let gpu = GpuPipeline::new()?;
            let dxgi_device: IDXGIDevice = gpu
                .device
                .cast()
                .context("casting D3D11 device to IDXGIDevice")?;
            // SAFETY: `dxgi_device` is a live COM interface on `gpu.device`; adapter
            // and parent factory are standard DXGI object hierarchy queries.
            let factory: IDXGIFactory2 = unsafe {
                dxgi_device
                    .GetAdapter()
                    .context("querying DXGI adapter")?
                    .GetParent()
                    .context("querying IDXGIFactory2")?
            };
            let initial_w = 2;
            let initial_h = 2;
            let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: initial_w,
                Height: initial_h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: BOOL(0),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            // SAFETY: `factory`, `gpu.device`, `dxgi_device`, and `hwnd` are valid;
            // creating the composition target with `topmost = false` places the visual
            // behind GPUI's own `topmost = true` composition tree on the same HWND.
            let (swap_chain, dcomp, visual, target) = unsafe {
                let swap_chain = factory
                    .CreateSwapChainForComposition(&gpu.device, &swap_desc, None)
                    .context("CreateSwapChainForComposition failed")?;
                let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                    .context("DCompositionCreateDevice failed")?;
                let visual = dcomp.CreateVisual().context("CreateVisual failed")?;
                visual
                    .SetContent(&swap_chain)
                    .context("IDCompositionVisual::SetContent failed")?;
                let target = dcomp
                    .CreateTargetForHwnd(hwnd, false)
                    .context("CreateTargetForHwnd failed")?;
                (swap_chain, dcomp, visual, target)
            };
            let surface = Self {
                gpu,
                dcomp,
                target,
                visual,
                swap_chain,
                width: initial_w,
                height: initial_h,
                offset_x: 0.0,
                offset_y: 0.0,
                radius_px: 0.0,
                visible: false,
            };
            for _ in 0..2 {
                surface.clear_and_present()?;
            }
            Ok(surface)
        }

        fn clear_and_present(&self) -> Result<()> {
            // SAFETY: buffer 0 is owned by `self.swap_chain`; the temporary RTV is
            // dropped before `Present` returns and `self.gpu.device` is live.
            unsafe {
                let back: ID3D11Texture2D = self
                    .swap_chain
                    .GetBuffer(0)
                    .context("getting swap chain back buffer")?;
                let mut rtv = None;
                self.gpu
                    .device
                    .CreateRenderTargetView(&back, None, Some(&mut rtv))
                    .context("creating back buffer RTV")?;
                if let Some(rtv) = rtv {
                    self.gpu.context.ClearRenderTargetView(&rtv, &[0.0; 4]);
                }
                self.swap_chain
                    .Present(0, DXGI_PRESENT(0))
                    .ok()
                    .context("presenting cleared swap chain buffer")?;
            }
            Ok(())
        }

        fn ensure_visible(&mut self) -> Result<()> {
            if self.visible {
                return Ok(());
            }
            // SAFETY: `self.target`, `self.visual`, and `self.dcomp` are live COM
            // interfaces created on the same DirectComposition device.
            unsafe {
                self.target
                    .SetRoot(&self.visual)
                    .context("attaching video visual root")?;
                self.dcomp
                    .Commit()
                    .context("committing DirectComposition visual")?;
            }
            self.visible = true;
            Ok(())
        }

        pub fn resize_and_place(
            &mut self,
            x: f32,
            y: f32,
            width: u32,
            height: u32,
            radius_px: f32,
        ) -> Result<()> {
            if width == 0 || height == 0 {
                self.hide();
                return Ok(());
            }
            let x = if x.is_finite() { x } else { 0.0 };
            let y = if y.is_finite() { y } else { 0.0 };
            self.radius_px = if radius_px.is_finite() {
                radius_px.max(0.0)
            } else {
                0.0
            };
            if self.width != width || self.height != height {
                self.gpu.unbind();
                // SAFETY: no swap chain buffer or RTV is retained outside a draw call,
                // and `unbind` cleared the D3D11 context state before resizing.
                unsafe {
                    self.swap_chain
                        .ResizeBuffers(
                            0,
                            width,
                            height,
                            DXGI_FORMAT_UNKNOWN,
                            DXGI_SWAP_CHAIN_FLAG(0),
                        )
                        .context("resizing video swap chain buffers")?;
                }
                self.width = width;
                self.height = height;
            }
            if (self.offset_x - x).abs() > f32::EPSILON || (self.offset_y - y).abs() > f32::EPSILON
            {
                // SAFETY: `self.visual` and `self.dcomp` are live DirectComposition
                // interfaces; setting float offsets and committing updates placement.
                unsafe {
                    self.visual
                        .SetOffsetX2(x)
                        .context("IDCompositionVisual::SetOffsetX2 failed")?;
                    self.visual
                        .SetOffsetY2(y)
                        .context("IDCompositionVisual::SetOffsetY2 failed")?;
                    self.dcomp
                        .Commit()
                        .context("committing DirectComposition offset")?;
                }
                self.offset_x = x;
                self.offset_y = y;
            }
            Ok(())
        }

        fn draw_and_present(&mut self, bt709: bool) -> Result<()> {
            // SAFETY: `back` is acquired for the duration of this draw call and
            // released when `rtv` and `back` drop before `Present`.
            unsafe {
                let back: ID3D11Texture2D = self
                    .swap_chain
                    .GetBuffer(0)
                    .context("acquiring video swap chain buffer")?;
                let mut rtv = None;
                self.gpu
                    .device
                    .CreateRenderTargetView(&back, None, Some(&mut rtv))
                    .context("creating swap chain RTV")?;
                let rtv = rtv.context("CreateRenderTargetView returned none")?;
                self.gpu
                    .draw(&rtv, (self.width, self.height), self.radius_px, bt709)?;
            }
            // SAFETY: `self.swap_chain` is live and all render targets were unbound.
            unsafe {
                self.swap_chain
                    .Present(0, DXGI_PRESENT(0))
                    .ok()
                    .context("presenting video frame")?;
            }
            self.ensure_visible()?;
            Ok(())
        }

        pub fn present_nv12(&mut self, frame: &Nv12Frame<'_>) -> Result<()> {
            self.gpu.upload_nv12(frame)?;
            self.draw_and_present(frame.bt709)
        }

        pub fn present_bgra(
            &mut self,
            width: u32,
            height: u32,
            stride: u32,
            bgra: &[u8],
        ) -> Result<()> {
            self.gpu.upload_bgra(width, height, stride, bgra)?;
            self.draw_and_present(true)
        }

        pub fn hide(&mut self) {
            if !self.visible {
                return;
            }
            // SAFETY: detaching the root visual hides the DirectComposition layer
            // without destroying the swap chain or D3D11 textures.
            unsafe {
                let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
                let _ = self.dcomp.Commit();
            }
            self.visible = false;
        }

        pub fn trim(&mut self) {
            self.gpu.trim();
        }

        pub fn is_visible(&self) -> bool {
            self.visible
        }

        pub fn size(&self) -> (u32, u32) {
            (self.width, self.height)
        }
    }

    impl Drop for VideoSurface {
        fn drop(&mut self) {
            self.gpu.unbind();
            // SAFETY: detaching the root visual and clearing visual content tears down
            // the DirectComposition tree cleanly; errors when the HWND is already gone
            // are ignored.
            unsafe {
                let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
                let _ = self.visual.SetContent(None::<&IUnknown>);
                let _ = self.dcomp.Commit();
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use anyhow::{Result, anyhow};

    use super::Nv12Frame;

    pub struct VideoSurface {
        width: u32,
        height: u32,
    }

    impl VideoSurface {
        pub fn new(_window: &gpui_kit::Window) -> Result<Self> {
            Err(anyhow!("video surface is only available on Windows"))
        }

        pub fn resize_and_place(
            &mut self,
            _x: f32,
            _y: f32,
            width: u32,
            height: u32,
            _radius_px: f32,
        ) -> Result<()> {
            self.width = width;
            self.height = height;
            Ok(())
        }

        pub fn present_nv12(&mut self, _frame: &Nv12Frame<'_>) -> Result<()> {
            Ok(())
        }

        pub fn present_bgra(
            &mut self,
            _width: u32,
            _height: u32,
            _stride: u32,
            _bgra: &[u8],
        ) -> Result<()> {
            Ok(())
        }

        pub fn hide(&mut self) {}

        pub fn trim(&mut self) {}

        pub fn is_visible(&self) -> bool {
            false
        }

        pub fn size(&self) -> (u32, u32) {
            (self.width, self.height)
        }
    }
}

pub use platform::VideoSurface;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contain_rect_preserves_aspect_ratio_and_centers_the_video() {
        assert_eq!(contain_rect(1080, 1920, 540, 960), [0.0, 0.0, 540.0, 960.0]);
        assert_eq!(
            contain_rect(1920, 1080, 540, 960),
            [0.0, 328.125, 540.0, 303.75]
        );
        assert_eq!(contain_rect(720, 720, 540, 960), [0.0, 210.0, 540.0, 540.0]);
        assert_eq!(contain_rect(540, 960, 960, 960), [210.0, 0.0, 540.0, 960.0]);
    }

    #[test]
    fn buffer_validation_rejects_short_or_misaligned_planes() {
        let short_nv12 = Nv12Frame {
            width: 8,
            height: 8,
            y_plane: &[16u8; 63],
            y_stride: 8,
            uv_plane: &[128u8; 32],
            uv_stride: 8,
            bt709: true,
        };
        assert!(validate_nv12(&short_nv12).is_err());

        let bad_stride = Nv12Frame {
            width: 8,
            height: 8,
            y_plane: &[16u8; 64],
            y_stride: 4,
            uv_plane: &[128u8; 32],
            uv_stride: 8,
            bt709: true,
        };
        assert!(validate_nv12(&bad_stride).is_err());

        let valid_padded = Nv12Frame {
            width: 8,
            height: 8,
            y_plane: &[16u8; 120],
            y_stride: 16,
            uv_plane: &[128u8; 56],
            uv_stride: 16,
            bt709: true,
        };
        assert_eq!(validate_nv12(&valid_padded).unwrap(), (4, 4));

        assert!(validate_bgra(4, 4, 12, &[0u8; 64]).is_err());
        assert!(validate_bgra(4, 4, 16, &[0u8; 63]).is_err());
        assert!(validate_bgra(4, 4, 16, &[0u8; 64]).is_ok());
    }

    #[cfg(windows)]
    mod windows_gpu_tests {
        use super::super::platform::GpuPipeline;
        use super::*;

        fn solid_nv12(width: u32, height: u32, y: u8, u: u8, v: u8) -> (Vec<u8>, Vec<u8>) {
            let y_plane = vec![y; (width * height) as usize];
            let cw = width.div_ceil(2) as usize;
            let ch = height.div_ceil(2) as usize;
            let mut uv_plane = Vec::with_capacity(cw * ch * 2);
            for _ in 0..(cw * ch) {
                uv_plane.push(u);
                uv_plane.push(v);
            }
            (y_plane, uv_plane)
        }

        fn pixel_at(buf: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
            let at = ((y * width + x) * 4) as usize;
            [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]
        }

        #[test]
        fn gpu_nv12_converts_limited_range_colors_and_reuses_persistent_textures() {
            let mut gpu = GpuPipeline::new().expect("D3D11 pipeline initializes");

            let (y_white, uv_white) = solid_nv12(32, 32, 235, 128, 128);
            gpu.upload_nv12(&Nv12Frame {
                width: 32,
                height: 32,
                y_plane: &y_white,
                y_stride: 32,
                uv_plane: &uv_white,
                uv_stride: 32,
                bt709: true,
            })
            .unwrap();
            let out = gpu.render_offscreen(32, 32, 0.0, true).unwrap();
            let white = pixel_at(&out, 32, 16, 16);
            assert!(white[0] >= 253 && white[1] >= 253 && white[2] >= 253 && white[3] == 255);

            let (y_black, uv_black) = solid_nv12(32, 32, 16, 128, 128);
            gpu.upload_nv12(&Nv12Frame {
                width: 32,
                height: 32,
                y_plane: &y_black,
                y_stride: 32,
                uv_plane: &uv_black,
                uv_stride: 32,
                bt709: false,
            })
            .unwrap();
            let out = gpu.render_offscreen(32, 32, 0.0, false).unwrap();
            let black = pixel_at(&out, 32, 16, 16);
            assert!(black[0] <= 2 && black[1] <= 2 && black[2] <= 2 && black[3] == 255);

            let (y_red, uv_red) = solid_nv12(32, 32, 63, 102, 240);
            for _ in 0..4 {
                gpu.upload_nv12(&Nv12Frame {
                    width: 32,
                    height: 32,
                    y_plane: &y_red,
                    y_stride: 32,
                    uv_plane: &uv_red,
                    uv_stride: 32,
                    bt709: true,
                })
                .unwrap();
            }
            assert_eq!(
                gpu.texture_allocations(),
                1,
                "same dimensions and format must reuse persistent textures"
            );

            let out = gpu.render_offscreen(32, 32, 0.0, true).unwrap();
            let red = pixel_at(&out, 32, 16, 16);
            assert!(red[2] >= 245, "expected high red channel, got {red:?}");
            assert!(red[1] <= 10, "expected low green channel, got {red:?}");
            assert!(red[0] <= 10, "expected low blue channel, got {red:?}");
            assert_eq!(red[3], 255);

            let (y_bigger, uv_bigger) = solid_nv12(64, 32, 235, 128, 128);
            gpu.upload_nv12(&Nv12Frame {
                width: 64,
                height: 32,
                y_plane: &y_bigger,
                y_stride: 64,
                uv_plane: &uv_bigger,
                uv_stride: 64,
                bt709: true,
            })
            .unwrap();
            assert_eq!(
                gpu.texture_allocations(),
                2,
                "dimension change reallocates textures once"
            );
        }

        #[test]
        fn gpu_bgra_clips_rounded_corners_and_preserves_letterbox_aspect_ratio() {
            let mut gpu = GpuPipeline::new().expect("D3D11 pipeline initializes");
            let mut bgra = Vec::with_capacity(64 * 32 * 4);
            for _ in 0..(64 * 32) {
                bgra.extend_from_slice(&[10, 120, 230, 255]);
            }
            gpu.upload_bgra(64, 32, 64 * 4, &bgra).unwrap();
            let out = gpu.render_offscreen(64, 64, 16.0, true).unwrap();

            let corner = pixel_at(&out, 64, 0, 0);
            assert_eq!(
                corner,
                [0, 0, 0, 0],
                "outside rounded corner must be premultiplied transparent"
            );

            let center = pixel_at(&out, 64, 32, 32);
            assert_eq!(center, [10, 120, 230, 255]);

            let bar = pixel_at(&out, 64, 32, 4);
            assert_eq!(
                bar,
                [0x18, 0x14, 0x14, 0xff],
                "letterbox area inside card must fill with surface background"
            );

            gpu.trim();
            gpu.upload_bgra(64, 32, 64 * 4, &bgra).unwrap();
            assert_eq!(
                gpu.texture_allocations(),
                1,
                "trim preserves persistent BGRA texture"
            );
            let after_trim = gpu.render_offscreen(64, 64, 16.0, true).unwrap();
            assert_eq!(pixel_at(&after_trim, 64, 32, 32), [10, 120, 230, 255]);
        }
    }
}
