use crate::config::AppConfig;
use crate::icons::IconData;
use crate::preview::PreviewStatus;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::mem::ManuallyDrop;
use std::time::Instant;
use windows::core::{w, Interface};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1Layer, ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE,
    D2D1_LAYER_PARAMETERS, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelMode {
    Apps,
    Pinned,
}

#[derive(Clone)]
pub struct SlotRenderItem {
    pub title: String,
    pub app_name: String,
    pub icon_key: String,
    pub group_icon_keys: Vec<String>,
    pub global_index: usize,
    pub is_minimized: bool,
    pub is_running: bool,
}

pub struct RenderState<'a> {
    pub width: f32,
    pub height: f32,
    pub dpi_scale: f32,
    pub config: &'a AppConfig,
    pub mode: WheelMode,
    pub slots: &'a [Option<SlotRenderItem>],
    pub slot_scales: &'a [f32],
    pub total_items: usize,
    pub current_page: usize,
    pub total_pages: usize,
    pub selected_slot: Option<usize>,
    pub display_angle: f32,
    pub has_selection: bool,
    pub open_progress: f32,
    pub toast_text: Option<&'a str>,
    pub toast_alpha: f32,
    pub selected_is_pinned: bool,
    pub preview_enabled: bool,
    pub preview_size: f32,
    pub preview_position: &'a str,
    pub preview_hwnd: isize,
    pub preview_status: PreviewStatus,
    pub preview_aspect: f32,
    pub preview_title: &'a str,
}

#[derive(Debug, Clone, Copy)]
struct PreviewCardLayout {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct BrushCache {
    white: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    empty: ID2D1SolidColorBrush,
    badge_bg: ID2D1SolidColorBrush,
    div: ID2D1SolidColorBrush,
    rim: ID2D1SolidColorBrush,
    side: ID2D1SolidColorBrush,
    outer_dark: ID2D1SolidColorBrush,
    outer_rim: ID2D1SolidColorBrush,
    hub_bg: ID2D1SolidColorBrush,
    hub_rim: ID2D1SolidColorBrush,
    toast: ID2D1SolidColorBrush,
    keycap_bg: ID2D1SolidColorBrush,
    keycap_border: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    hint: ID2D1SolidColorBrush,
    preview_shadow: ID2D1SolidColorBrush,
    preview_bg: ID2D1SolidColorBrush,
    preview_inner_bg: ID2D1SolidColorBrush,
    preview_border: ID2D1SolidColorBrush,
}

impl BrushCache {
    fn new(rt: &ID2D1RenderTarget) -> Option<Self> {
        unsafe {
            let z = color(0.0, 0.0, 0.0, 0.0);
            Some(Self {
                white: rt.CreateSolidColorBrush(&z, None).ok()?,
                muted: rt.CreateSolidColorBrush(&z, None).ok()?,
                empty: rt.CreateSolidColorBrush(&z, None).ok()?,
                badge_bg: rt.CreateSolidColorBrush(&z, None).ok()?,
                div: rt.CreateSolidColorBrush(&z, None).ok()?,
                rim: rt.CreateSolidColorBrush(&z, None).ok()?,
                side: rt.CreateSolidColorBrush(&z, None).ok()?,
                outer_dark: rt.CreateSolidColorBrush(&z, None).ok()?,
                outer_rim: rt.CreateSolidColorBrush(&z, None).ok()?,
                hub_bg: rt.CreateSolidColorBrush(&z, None).ok()?,
                hub_rim: rt.CreateSolidColorBrush(&z, None).ok()?,
                toast: rt.CreateSolidColorBrush(&z, None).ok()?,
                keycap_bg: rt.CreateSolidColorBrush(&z, None).ok()?,
                keycap_border: rt.CreateSolidColorBrush(&z, None).ok()?,
                accent: rt.CreateSolidColorBrush(&z, None).ok()?,
                hint: rt.CreateSolidColorBrush(&z, None).ok()?,
                preview_shadow: rt.CreateSolidColorBrush(&z, None).ok()?,
                preview_bg: rt.CreateSolidColorBrush(&z, None).ok()?,
                preview_inner_bg: rt.CreateSolidColorBrush(&z, None).ok()?,
                preview_border: rt.CreateSolidColorBrush(&z, None).ok()?,
            })
        }
    }
}

pub struct WheelRenderer {
    d2d_factory: ID2D1Factory1,
    #[allow(dead_code)]
    dwrite_factory: IDWriteFactory,

    // Persistent GPU device objects (kept warm for ~1ms summon)
    #[allow(dead_code)]
    d3d_device: Option<ID3D11Device>,
    dxgi_device: Option<IDXGIDevice>,
    dxgi_factory: Option<IDXGIFactory2>,
    #[allow(dead_code)]
    d2d_device: Option<ID2D1Device>,
    d2d_context: Option<ID2D1DeviceContext>,
    dcomp_device: Option<IDCompositionDevice>,
    dcomp_target: Option<IDCompositionTarget>,
    dcomp_visual: Option<IDCompositionVisual>,

    // Per-monitor full-screen swapchain resources (released when idle)
    swap_chain: Option<IDXGISwapChain1>,
    target_bitmap: Option<ID2D1Bitmap1>,
    surface_w: u32,
    surface_h: u32,
    bound_hwnd: HWND,

    raw_backdrop: Option<(u32, u32, Vec<u8>)>,
    backdrop_bitmap: Option<ID2D1Bitmap>,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,
    brushes: Option<BrushCache>,

    // Window preview GPU texture & smooth card glide state (released when idle)
    preview_bitmap: Option<ID2D1Bitmap>,
    preview_hwnd: isize,
    preview_bmp_w: u32,
    preview_bmp_h: u32,
    preview_layer: Option<ID2D1Layer>,
    anim_preview_pos: Option<(f32, f32)>,
    preview_animating: bool,
    last_preview_frame: Option<Instant>,

    fmt_app_name: IDWriteTextFormat,
    fmt_subtitle: IDWriteTextFormat,
    fmt_slot_num_bold: IDWriteTextFormat,
    fmt_slot_num_muted: IDWriteTextFormat,
    fmt_empty_slot: IDWriteTextFormat,
    fmt_tab: IDWriteTextFormat,
    fmt_keycap: IDWriteTextFormat,
    fmt_hint: IDWriteTextFormat,
    fmt_preview_status: IDWriteTextFormat,
    fmt_preview_title: IDWriteTextFormat,
}

fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn ease_out_quart(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

impl WheelRenderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;

            let dwrite_factory: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                    .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let make_fmt = |size: f32,
                            weight,
                            align,
                            ellipsis: bool|
             -> Result<IDWriteTextFormat, String> {
                let fmt = dwrite_factory
                    .CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-us"),
                    )
                    .map_err(|e| format!("CreateTextFormat failed: {e}"))?;
                let _ = fmt.SetTextAlignment(align);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if ellipsis {
                    if let Ok(sign) = dwrite_factory.CreateEllipsisTrimmingSign(&fmt) {
                        let trimming = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            delimiter: 0,
                            delimiterCount: 0,
                        };
                        let _ = fmt.SetTrimming(&trimming, &sign);
                    }
                }
                Ok(fmt)
            };

            let fmt_app_name = make_fmt(21.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, true)?;
            let fmt_subtitle = make_fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, true)?;
            let fmt_slot_num_bold = make_fmt(11.5, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING, false)?;
            let fmt_slot_num_muted = make_fmt(11.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, false)?;
            let fmt_empty_slot = make_fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
            let fmt_tab = make_fmt(10.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
            let fmt_keycap = make_fmt(9.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
            let fmt_hint = make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
            let fmt_preview_status = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
            let fmt_preview_title = make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, true)?;

            let mut renderer = Self {
                d2d_factory,
                dwrite_factory,
                d3d_device: None,
                dxgi_device: None,
                dxgi_factory: None,
                d2d_device: None,
                d2d_context: None,
                dcomp_device: None,
                dcomp_target: None,
                dcomp_visual: None,
                swap_chain: None,
                target_bitmap: None,
                surface_w: 0,
                surface_h: 0,
                bound_hwnd: HWND::default(),
                raw_backdrop: None,
                backdrop_bitmap: None,
                bitmap_cache: HashMap::new(),
                brushes: None,
                preview_bitmap: None,
                preview_hwnd: 0,
                preview_bmp_w: 0,
                preview_bmp_h: 0,
                preview_layer: None,
                anim_preview_pos: None,
                preview_animating: false,
                last_preview_frame: None,
                fmt_app_name,
                fmt_subtitle,
                fmt_slot_num_bold,
                fmt_slot_num_muted,
                fmt_empty_slot,
                fmt_tab,
                fmt_keycap,
                fmt_hint,
                fmt_preview_status,
                fmt_preview_title,
            };

            renderer.ensure_device()?;
            Ok(renderer)
        }
    }

    fn ensure_device(&mut self) -> Result<(), String> {
        if self.d2d_context.is_some() && self.dcomp_device.is_some() {
            return Ok(());
        }
        unsafe {
            let feature_levels = [
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ];
            let mut d3d_dev: Option<ID3D11Device> = None;
            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_dev),
                None,
                None,
            );
            if hr.is_err() || d3d_dev.is_none() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_dev),
                    None,
                    None,
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }
            let d3d_device = d3d_dev.ok_or("D3D11CreateDevice returned null")?;
            let dxgi_device: IDXGIDevice = d3d_device
                .cast()
                .map_err(|e| format!("IDXGIDevice cast failed: {e}"))?;
            let adapter: IDXGIAdapter = dxgi_device
                .GetAdapter()
                .map_err(|e| format!("GetAdapter failed: {e}"))?;
            let dxgi_factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| format!("GetParent IDXGIFactory2 failed: {e}"))?;

            let d2d_device = self
                .d2d_factory
                .CreateDevice(&dxgi_device)
                .map_err(|e| format!("CreateDevice failed: {e}"))?;
            let d2d_context = d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                .map_err(|e| format!("DCompositionCreateDevice failed: {e}"))?;

            self.d3d_device = Some(d3d_device);
            self.dxgi_device = Some(dxgi_device);
            self.dxgi_factory = Some(dxgi_factory);
            self.d2d_device = Some(d2d_device);
            self.d2d_context = Some(d2d_context);
            self.dcomp_device = Some(dcomp_device);
            self.bitmap_cache.clear();
            self.brushes = None;
            self.preview_layer = None;
            self.clear_preview_bitmap();
            Ok(())
        }
    }

    fn bind_backbuffer(&mut self) -> Result<(), String> {
        let Some(ref ctx) = self.d2d_context else {
            return Err("No D2D context".into());
        };
        let Some(ref sc) = self.swap_chain else {
            return Err("No swap chain".into());
        };
        unsafe {
            let surface: IDXGISurface = sc
                .GetBuffer(0)
                .map_err(|e| format!("GetBuffer failed: {e}"))?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = ctx
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))
                .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))?;
            ctx.SetTarget(&bmp);
            self.target_bitmap = Some(bmp);
            Ok(())
        }
    }

    pub fn ensure_target(&mut self, hwnd: HWND, width_px: u32, height_px: u32) -> Result<(), String> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        self.ensure_device()?;

        unsafe {
            // Bind DirectComposition target/visual to hwnd once
            if self.dcomp_target.is_none() || self.bound_hwnd != hwnd {
                let dcomp = self.dcomp_device.as_ref().unwrap();
                let target = dcomp
                    .CreateTargetForHwnd(hwnd, true)
                    .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;
                let visual = dcomp
                    .CreateVisual()
                    .map_err(|e| format!("CreateVisual failed: {e}"))?;
                target
                    .SetRoot(&visual)
                    .map_err(|e| format!("SetRoot failed: {e}"))?;
                self.dcomp_target = Some(target);
                self.dcomp_visual = Some(visual);
                self.bound_hwnd = hwnd;
            }

            if self.swap_chain.is_none() {
                let factory = self.dxgi_factory.as_ref().unwrap();
                let dxgi_dev = self.dxgi_device.as_ref().unwrap();
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    Stereo: false.into(),
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    Flags: 0,
                };
                let sc = factory
                    .CreateSwapChainForComposition(dxgi_dev, &desc, None)
                    .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;
                if let Some(ref visual) = self.dcomp_visual {
                    let _ = visual.SetContent(&sc);
                }
                if let Some(ref dcomp) = self.dcomp_device {
                    let _ = dcomp.Commit();
                }
                self.swap_chain = Some(sc);
                self.surface_w = w;
                self.surface_h = h;
                self.bind_backbuffer()?;
            } else if self.surface_w != w || self.surface_h != h {
                if let Some(ref ctx) = self.d2d_context {
                    ctx.SetTarget(None);
                }
                self.target_bitmap = None;
                if let Some(ref sc) = self.swap_chain {
                    sc.ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))
                        .map_err(|e| format!("ResizeBuffers failed: {e}"))?;
                }
                self.surface_w = w;
                self.surface_h = h;
                self.bind_backbuffer()?;
            }
            Ok(())
        }
    }

    pub fn discard_all(&mut self) {
        self.release_idle_resources();
        self.dcomp_target = None;
        self.dcomp_visual = None;
        self.dcomp_device = None;
        self.d2d_context = None;
        self.d2d_device = None;
        self.dxgi_factory = None;
        self.dxgi_device = None;
        self.d3d_device = None;
        self.raw_backdrop = None;
        self.bitmap_cache.clear();
        self.brushes = None;
        self.preview_layer = None;
        self.clear_preview_bitmap();
        self.reset_preview_anim();
    }

    /// Releases heavy full-screen swapchain backbuffers & backdrop texture while hidden in tray,
    /// keeping the GPU device warm so reopening takes ~1-2ms.
    pub fn release_idle_resources(&mut self) {
        unsafe {
            if let Some(ref ctx) = self.d2d_context {
                ctx.SetTarget(None);
            }
            if let Some(ref visual) = self.dcomp_visual {
                let _ = visual.SetContent(None);
            }
            if let Some(ref dcomp) = self.dcomp_device {
                let _ = dcomp.Commit();
            }
        }
        self.target_bitmap = None;
        self.swap_chain = None;
        self.backdrop_bitmap = None;
        self.raw_backdrop = None;
        self.preview_layer = None;
        self.clear_preview_bitmap();
        self.reset_preview_anim();
        self.surface_w = 0;
        self.surface_h = 0;
    }

    pub fn clear_backdrop(&mut self) {
        self.backdrop_bitmap = None;
        self.raw_backdrop = None;
    }

    /// Re-runs the 2-pass blur on the cached 1/4-resolution desktop capture when blur_radius changes live.
    pub fn reblur_cached_backdrop(&mut self, blur_radius: f32) {
        self.backdrop_bitmap = None;
        if blur_radius <= 0.5 {
            return;
        }
        let Some((dw_u, dh_u, ref raw)) = self.raw_backdrop else {
            return;
        };
        let Some(ref ctx) = self.d2d_context else {
            return;
        };
        let dw = dw_u as usize;
        let dh = dh_u as usize;
        let mut down = raw.clone();
        let r = ((blur_radius / 3.2).round() as usize).clamp(1, 16);
        let mut tmp = vec![0u8; down.len()];
        for _ in 0..2 {
            box_blur_h(&down, &mut tmp, dw, dh, r);
            box_blur_v(&tmp, &mut down, dw, dh, r);
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            if let Ok(rt) = ctx.cast::<ID2D1RenderTarget>() {
                if let Ok(bmp) = rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: dw_u,
                        height: dh_u,
                    },
                    Some(down.as_ptr() as *const _),
                    dw_u * 4,
                    &props,
                ) {
                    self.backdrop_bitmap = Some(bmp);
                }
            }
        }
    }

    /// Captures the monitor desktop right before showing the overlay and applies a fast,
    /// subtle separable Gaussian-like blur on a 1/4-resolution buffer (~3ms total).
    pub fn capture_blurred_backdrop(&mut self, mon_rect: RECT, blur_radius: f32) {
        self.backdrop_bitmap = None;
        self.raw_backdrop = None;
        if self.d2d_context.is_none() {
            return;
        }

        let w = (mon_rect.right - mon_rect.left).max(1) as usize;
        let h = (mon_rect.bottom - mon_rect.top).max(1) as usize;

        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.is_invalid() {
                return;
            }
            let cap_dc = CreateCompatibleDC(screen_dc);
            if cap_dc.is_invalid() {
                ReleaseDC(HWND::default(), screen_dc);
                return;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(cap_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(cap_dc);
                ReleaseDC(HWND::default(), screen_dc);
                return;
            };
            let old = SelectObject(cap_dc, dib);

            let ok = BitBlt(
                cap_dc,
                0,
                0,
                w as i32,
                h as i32,
                screen_dc,
                mon_rect.left,
                mon_rect.top,
                SRCCOPY,
            )
            .is_ok();

            let mut down = Vec::new();
            let scale = 4usize;
            let dw = (w / scale).max(1);
            let dh = (h / scale).max(1);

            if ok && !bits.is_null() {
                let src = std::slice::from_raw_parts(bits as *const u8, w * h * 4);
                down.resize(dw * dh * 4, 0u8);
                for dy in 0..dh {
                    let sy = (dy * scale).min(h - 1);
                    for dx in 0..dw {
                        let sx = (dx * scale).min(w - 1);
                        let sx2 = (sx + 2).min(w - 1);
                        let sy2 = (sy + 2).min(h - 1);
                        let i0 = (sy * w + sx) * 4;
                        let i1 = (sy * w + sx2) * 4;
                        let i2 = (sy2 * w + sx) * 4;
                        let i3 = (sy2 * w + sx2) * 4;
                        let o = (dy * dw + dx) * 4;
                        down[o] = ((src[i0] as u32 + src[i1] as u32 + src[i2] as u32 + src[i3] as u32) >> 2) as u8;
                        down[o + 1] = ((src[i0 + 1] as u32 + src[i1 + 1] as u32 + src[i2 + 1] as u32 + src[i3 + 1] as u32) >> 2) as u8;
                        down[o + 2] = ((src[i0 + 2] as u32 + src[i1 + 2] as u32 + src[i2 + 2] as u32 + src[i3 + 2] as u32) >> 2) as u8;
                        down[o + 3] = 255;
                    }
                }
            }

            SelectObject(cap_dc, old);
            let _ = DeleteObject(dib);
            let _ = DeleteDC(cap_dc);
            ReleaseDC(HWND::default(), screen_dc);

            if down.is_empty() {
                return;
            }

            self.raw_backdrop = Some((dw as u32, dh as u32, down));
            self.reblur_cached_backdrop(blur_radius);
        }
    }

    pub fn upload_icon(&mut self, key: &str, data: &IconData) {
        if self.bitmap_cache.contains_key(key) {
            return;
        }
        let Some(ref ctx) = self.d2d_context else {
            return;
        };
        if self.bitmap_cache.len() > 48 {
            self.bitmap_cache.clear();
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            if let Ok(rt) = ctx.cast::<ID2D1RenderTarget>() {
                if let Ok(bmp) = rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: data.width,
                        height: data.height,
                    },
                    Some(data.pixels.as_ptr() as *const _),
                    data.width * 4,
                    &props,
                ) {
                    self.bitmap_cache.insert(key.to_string(), bmp);
                }
            }
        }
    }

    pub fn set_preview_bitmap(&mut self, hwnd: isize, width: u32, height: u32, bgra_premul: &[u8]) {
        if hwnd == 0 || width == 0 || height == 0 {
            return;
        }
        if self.preview_hwnd == hwnd && self.preview_bitmap.is_some() {
            return;
        }
        let expected_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if bgra_premul.len() < expected_len {
            return;
        }
        let Some(ref ctx) = self.d2d_context else {
            return;
        };
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            if let Ok(rt) = ctx.cast::<ID2D1RenderTarget>() {
                if let Ok(bmp) = rt.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra_premul.as_ptr() as *const _),
                    width * 4,
                    &props,
                ) {
                    self.preview_bitmap = Some(bmp);
                    self.preview_hwnd = hwnd;
                    self.preview_bmp_w = width;
                    self.preview_bmp_h = height;
                }
            }
        }
    }

    pub fn clear_preview_bitmap(&mut self) {
        self.preview_bitmap = None;
        self.preview_hwnd = 0;
        self.preview_bmp_w = 0;
        self.preview_bmp_h = 0;
    }

    pub fn reset_preview_anim(&mut self) {
        self.anim_preview_pos = None;
        self.preview_animating = false;
        self.last_preview_frame = None;
    }

    pub fn is_preview_animating(&self) -> bool {
        self.preview_animating
    }

    fn compute_preview_layout(&mut self, state: &RenderState) -> Option<PreviewCardLayout> {
        let sel_slot = state.selected_slot?;
        let has_occupied_item = state
            .slots
            .get(sel_slot)
            .and_then(|opt| opt.as_ref())
            .is_some();
        if !state.preview_enabled
            || !has_occupied_item
            || state.preview_status == PreviewStatus::None
        {
            self.reset_preview_anim();
            return None;
        }

        let num_slots = state.config.slots_per_wheel.max(4);
        let slice_angle = TAU / num_slots as f32;
        let sel_angle = -FRAC_PI_2 + (sel_slot as f32) * slice_angle;

        let target = compute_preview_target(
            state.width,
            state.height,
            state.dpi_scale,
            state.config.outer_radius,
            sel_angle,
            state.preview_size,
            state.preview_aspect,
            state.preview_status,
            state.preview_position,
        );

        let now = Instant::now();
        let dt = self
            .last_preview_frame
            .map(|t| (now - t).as_secs_f32().clamp(0.0005, 0.05))
            .unwrap_or(1.0 / 60.0);
        self.last_preview_frame = Some(now);

        if state.open_progress < 0.05 {
            self.anim_preview_pos = None;
        }

        let (px, py) = match self.anim_preview_pos {
            None => {
                self.anim_preview_pos = Some((target.x, target.y));
                self.preview_animating = false;
                (target.x, target.y)
            }
            Some((ax, ay)) => {
                let dx = target.x - ax;
                let dy = target.y - ay;
                if dx * dx + dy * dy < 0.36 {
                    self.anim_preview_pos = Some((target.x, target.y));
                    self.preview_animating = false;
                    (target.x, target.y)
                } else {
                    let factor = 1.0 - (-20.0 * dt).exp();
                    let nx = ax + dx * factor;
                    let ny = ay + dy * factor;
                    self.anim_preview_pos = Some((nx, ny));
                    self.preview_animating = true;
                    (nx, ny)
                }
            }
        };

        Some(PreviewCardLayout {
            x: px,
            y: py,
            w: target.w,
            h: target.h,
        })
    }

    fn create_wedge_geometry(
        &self,
        cx: f32,
        cy: f32,
        r_inner: f32,
        r_outer: f32,
        start_angle: f32,
        end_angle: f32,
    ) -> Option<ID2D1PathGeometry> {
        unsafe {
            let geom = self.d2d_factory.CreatePathGeometry().ok()?;
            let sink = geom.Open().ok()?;

            let sweep = end_angle - start_angle;
            let arc_size = if sweep.abs() > PI {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            };

            let p_in_start = pt(cx + r_inner * start_angle.cos(), cy + r_inner * start_angle.sin());
            let p_out_start = pt(cx + r_outer * start_angle.cos(), cy + r_outer * start_angle.sin());
            let p_out_end = pt(cx + r_outer * end_angle.cos(), cy + r_outer * end_angle.sin());
            let p_in_end = pt(cx + r_inner * end_angle.cos(), cy + r_inner * end_angle.sin());

            sink.BeginFigure(p_in_start, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p_out_start);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: p_out_end,
                size: D2D_SIZE_F {
                    width: r_outer,
                    height: r_outer,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.AddLine(p_in_end);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: p_in_start,
                size: D2D_SIZE_F {
                    width: r_inner,
                    height: r_inner,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().ok()?;
            Some(geom.into())
        }
    }

    fn create_arc_geometry(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        start_angle: f32,
        end_angle: f32,
    ) -> Option<ID2D1PathGeometry> {
        unsafe {
            let geom = self.d2d_factory.CreatePathGeometry().ok()?;
            let sink = geom.Open().ok()?;
            let sweep = end_angle - start_angle;
            let arc_size = if sweep.abs() > PI {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            };
            let p_start = pt(cx + radius * start_angle.cos(), cy + radius * start_angle.sin());
            let p_end = pt(cx + radius * end_angle.cos(), cy + radius * end_angle.sin());
            sink.BeginFigure(p_start, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: p_end,
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close().ok()?;
            Some(geom.into())
        }
    }

    /// Renders a GPU-accelerated frame and presents to DirectComposition.
    /// Set `vsync = true` to lock to native monitor refresh rate (e.g. 144 Hz).
    pub fn render(&mut self, state: &RenderState, vsync: bool) -> bool {
        if self.d2d_context.is_none() || self.swap_chain.is_none() {
            return false;
        }
        let preview_layout = self.compute_preview_layout(state);

        let rt: ID2D1RenderTarget = {
            let Some(ref ctx) = self.d2d_context else {
                return false;
            };
            let Ok(rt) = ctx.cast::<ID2D1RenderTarget>() else {
                return false;
            };
            rt
        };
        if self.brushes.is_none() {
            self.brushes = BrushCache::new(&rt);
        }
        if preview_layout.is_some() && self.preview_layer.is_none() {
            self.preview_layer = unsafe { rt.CreateLayer(None).ok() };
        }
        let Some(ref sc) = self.swap_chain else {
            return false;
        };
        let Some(ref brushes) = self.brushes else {
            return false;
        };

        unsafe {
            let alpha_open = ease_out_quart(state.open_progress);
            let scale_open = 0.90 + 0.10 * alpha_open;

            let ar = state.config.accent_color[0] as f32 / 255.0;
            let ag = state.config.accent_color[1] as f32 / 255.0;
            let ab = state.config.accent_color[2] as f32 / 255.0;

            brushes.div.SetColor(&color(1.0, 1.0, 1.0, 0.085 * alpha_open));
            brushes.rim.SetColor(&color(
                (ar * 1.35).min(1.0),
                (ag * 1.32).min(1.0),
                (ab * 1.25).min(1.0),
                0.95 * alpha_open,
            ));
            brushes.side.SetColor(&color(
                (ar * 1.25).min(1.0),
                (ag * 1.25).min(1.0),
                (ab * 1.20).min(1.0),
                0.32 * alpha_open,
            ));
            brushes.outer_dark.SetColor(&color(0.0, 0.0, 0.0, 0.80 * alpha_open));
            brushes.outer_rim.SetColor(&color(1.0, 1.0, 1.0, 0.12 * alpha_open));
            brushes.hub_bg.SetColor(&color(0.045, 0.050, 0.064, 0.94 * alpha_open));
            brushes.hub_rim.SetColor(&color(1.0, 1.0, 1.0, 0.12 * alpha_open));
            brushes.white.SetColor(&color(1.0, 1.0, 1.0, 0.96 * alpha_open));
            brushes.muted.SetColor(&color(0.72, 0.76, 0.83, 0.65 * alpha_open));
            brushes.empty.SetColor(&color(1.0, 1.0, 1.0, 0.22 * alpha_open));
            brushes.badge_bg.SetColor(&color(0.14, 0.17, 0.22, 0.85 * alpha_open));
            brushes.toast.SetColor(&color(
                ar * 1.2,
                ag * 1.2,
                ab * 1.15,
                state.toast_alpha * alpha_open,
            ));
            brushes.keycap_bg.SetColor(&color(1.0, 1.0, 1.0, 0.08 * alpha_open));
            brushes.keycap_border.SetColor(&color(1.0, 1.0, 1.0, 0.22 * alpha_open));
            brushes.accent.SetColor(&color(ar, ag, ab, 0.95 * alpha_open));
            brushes.hint.SetColor(&color(1.0, 1.0, 1.0, 0.42 * alpha_open));
            brushes.preview_bg.SetColor(&color(0.067, 0.067, 0.086, 0.92 * alpha_open));
            brushes.preview_inner_bg.SetColor(&color(0.038, 0.042, 0.055, 0.90 * alpha_open));
            brushes.preview_border.SetColor(&color(
                (0.55 + ar * 0.45).min(1.0),
                (0.55 + ag * 0.45).min(1.0),
                (0.58 + ab * 0.42).min(1.0),
                0.42 * alpha_open,
            ));

            rt.BeginDraw();
            rt.SetTransform(&Matrix3x2::identity());

            rt.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));

            let w = state.width;
            let h = state.height;
            let cx = w * 0.5;
            let cy = h * 0.5;
            let dpi = state.dpi_scale.max(1.0);

            // 0. GPU-accelerated blurred desktop backdrop
            if state.config.blur_backdrop {
                if let Some(ref bg_bmp) = self.backdrop_bitmap {
                    rt.DrawBitmap(
                        bg_bmp,
                        Some(&rect(0.0, 0.0, w, h)),
                        alpha_open,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }

            // 1. Subtle cinematic dark vignette over blurred or live desktop
            let bg_alpha = state.config.backdrop_opacity * alpha_open;
            let vig_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color(0.025, 0.032, 0.048, bg_alpha * 0.72),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: color(0.02, 0.025, 0.038, bg_alpha * 0.90),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(0.01, 0.014, 0.022, (bg_alpha * 1.15).min(0.92)),
                },
            ];
            if let Ok(sc_col) = rt.CreateGradientStopCollection(&vig_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let rad = (w.max(h) * 0.68).max(1.0);
                if let Ok(brush) = rt.CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: pt(cx, cy),
                        gradientOriginOffset: pt(0.0, 0.0),
                        radiusX: rad,
                        radiusY: rad,
                    },
                    None,
                    &sc_col,
                ) {
                    rt.FillRectangle(&rect(0.0, 0.0, w, h), &brush);
                }
            }

            // Apply wheel open scale + DPI scale transform centered at (cx, cy)
            let s = dpi * scale_open;
            let transform = Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: cx - cx * s,
                M32: cy - cy * s,
            };
            rt.SetTransform(&transform);

            let r_outer = state.config.outer_radius;
            let r_inner = state.config.inner_radius;
            let num_slots = state.config.slots_per_wheel.max(4);
            let slice_angle = TAU / num_slots as f32;

            // 2. Soft drop shadow behind wheel
            let shadow_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.78,
                    color: color(0.0, 0.0, 0.0, 0.62 * alpha_open),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(0.0, 0.0, 0.0, 0.0),
                },
            ];
            if let Ok(sc_col) = rt.CreateGradientStopCollection(&shadow_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let sr = r_outer + 36.0;
                if let Ok(brush) = rt.CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: pt(cx, cy),
                        gradientOriginOffset: pt(0.0, 6.0),
                        radiusX: sr,
                        radiusY: sr,
                    },
                    None,
                    &sc_col,
                ) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(cx, cy),
                            radiusX: sr,
                            radiusY: sr,
                        },
                        &brush,
                    );
                }
            }

            // 3. Main wheel dark obsidian ring fill
            let ring_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color(0.055, 0.062, 0.080, 0.90 * alpha_open),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: color(0.068, 0.076, 0.098, 0.89 * alpha_open),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(0.045, 0.050, 0.065, 0.92 * alpha_open),
                },
            ];
            if let Ok(sc_col) = rt.CreateGradientStopCollection(&ring_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                if let Ok(brush) = rt.CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: pt(cx, cy),
                        gradientOriginOffset: pt(0.0, 0.0),
                        radiusX: r_outer,
                        radiusY: r_outer,
                    },
                    None,
                    &sc_col,
                ) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(cx, cy),
                            radiusX: r_outer,
                            radiusY: r_outer,
                        },
                        &brush,
                    );
                }
            }

            // 4. Radial slice dividers
            for i in 0..num_slots {
                let boundary = -FRAC_PI_2 + (i as f32 - 0.5) * slice_angle;
                let p0 = pt(cx + r_inner * boundary.cos(), cy + r_inner * boundary.sin());
                let p1 = pt(cx + r_outer * boundary.cos(), cy + r_outer * boundary.sin());
                rt.DrawLine(p0, p1, &brushes.div, 1.0, None);
            }

            // 5. Highlighted active wedge (smoothly animated around the ring at 144Hz!)
            if state.has_selection {
                let start_a = state.display_angle - slice_angle * 0.5;
                let end_a = state.display_angle + slice_angle * 0.5;
                if let Some(wedge_geom) =
                    self.create_wedge_geometry(cx, cy, r_inner, r_outer, start_a, end_a)
                {
                    let inner_ratio = (r_inner / r_outer).clamp(0.1, 0.9);
                    let sel_stops = [
                        D2D1_GRADIENT_STOP {
                            position: inner_ratio,
                            color: color(ar * 0.42, ag * 0.48, ab * 0.58, 0.34 * alpha_open),
                        },
                        D2D1_GRADIENT_STOP {
                            position: inner_ratio + (1.0 - inner_ratio) * 0.55,
                            color: color(ar * 0.78, ag * 0.84, ab * 0.92, 0.74 * alpha_open),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: color(
                                (ar * 1.12).min(1.0),
                                (ag * 1.12).min(1.0),
                                (ab * 1.08).min(1.0),
                                0.92 * alpha_open,
                            ),
                        },
                    ];
                    if let Ok(sc_col) = rt.CreateGradientStopCollection(
                        &sel_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        if let Ok(brush) = rt.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: pt(cx, cy),
                                gradientOriginOffset: pt(0.0, 0.0),
                                radiusX: r_outer,
                                radiusY: r_outer,
                            },
                            None,
                            &sc_col,
                        ) {
                            rt.FillGeometry(&wedge_geom, &brush, None);
                        }
                    }

                    if let Some(arc_geom) =
                        self.create_arc_geometry(cx, cy, r_outer - 1.0, start_a, end_a)
                    {
                        rt.DrawGeometry(&arc_geom, &brushes.rim, 2.2, None);
                    }

                    for angle in [start_a, end_a] {
                        let p0 = pt(cx + r_inner * angle.cos(), cy + r_inner * angle.sin());
                        let p1 = pt(cx + r_outer * angle.cos(), cy + r_outer * angle.sin());
                        rt.DrawLine(p0, p1, &brushes.side, 1.1, None);
                    }
                }
            }

            // 6. Outer wheel subtle glass border
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r_outer + 1.0,
                    radiusY: r_outer + 1.0,
                },
                &brushes.outer_dark,
                2.0,
                None,
            );
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r_outer,
                    radiusY: r_outer,
                },
                &brushes.outer_rim,
                1.0,
                None,
            );

            // 7. Center hub circle + directional glow from active wedge
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r_inner,
                    radiusY: r_inner,
                },
                &brushes.hub_bg,
            );

            if state.has_selection {
                let glow_cx = cx + (r_inner * 0.82) * state.display_angle.cos();
                let glow_cy = cy + (r_inner * 0.82) * state.display_angle.sin();
                let glow_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: color(ar * 0.95, ag * 1.0, ab * 1.05, 0.28 * alpha_open),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.55,
                        color: color(ar * 0.55, ag * 0.65, ab * 0.80, 0.08 * alpha_open),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: color(0.0, 0.0, 0.0, 0.0),
                    },
                ];
                if let Ok(sc_col) = rt.CreateGradientStopCollection(
                    &glow_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    if let Ok(hub_geom) = self.d2d_factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: r_inner,
                        radiusY: r_inner,
                    }) {
                        if let Ok(brush) = rt.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: pt(glow_cx, glow_cy),
                                gradientOriginOffset: pt(0.0, 0.0),
                                radiusX: r_inner * 0.95,
                                radiusY: r_inner * 0.95,
                            },
                            None,
                            &sc_col,
                        ) {
                            rt.FillGeometry(&hub_geom, &brush, None);
                        }
                    }
                }
            }

            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: r_inner,
                    radiusY: r_inner,
                },
                &brushes.hub_rim,
                1.1,
                None,
            );

            // 8. Icons & slot numbers around the ring
            let r_icon = (r_inner + r_outer) * 0.5 - 2.0;

            for i in 0..num_slots {
                let angle = -FRAC_PI_2 + (i as f32) * slice_angle;
                let ix = cx + r_icon * angle.cos();
                let iy = cy + r_icon * angle.sin();
                let is_sel = state.selected_slot == Some(i);

                if let Some(Some(item)) = state.slots.get(i) {
                    let hover_t = state.slot_scales.get(i).copied().unwrap_or(if is_sel { 1.0 } else { 0.0 });
                    let icon_size = 44.0 + 7.0 * hover_t;
                    let half = icon_size * 0.5;
                    let icon_y = iy - 7.0;

                    // Soft radial ambient shadow behind icon
                    let icon_shadow_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: color(0.0, 0.0, 0.0, 0.38 * alpha_open),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.65,
                            color: color(0.0, 0.0, 0.0, 0.14 * alpha_open),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: color(0.0, 0.0, 0.0, 0.0),
                        },
                    ];
                    if let Ok(sc_col) = rt.CreateGradientStopCollection(
                        &icon_shadow_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let sr = half * 1.15;
                        if let Ok(sb) = rt.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: pt(ix, icon_y + 4.0),
                                gradientOriginOffset: pt(0.0, 0.0),
                                radiusX: sr,
                                radiusY: sr * 0.85,
                            },
                            None,
                            &sc_col,
                        ) {
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: pt(ix, icon_y + 4.0),
                                    radiusX: sr,
                                    radiusY: sr * 0.85,
                                },
                                &sb,
                            );
                        }
                    }

                    if item.group_icon_keys.len() >= 2 {
                        let count = item.group_icon_keys.len().min(4);
                        let box_r = D2D1_ROUNDED_RECT {
                            rect: rect(ix - half - 2.0, icon_y - half - 2.0, ix + half + 2.0, icon_y + half + 2.0),
                            radiusX: 9.0,
                            radiusY: 9.0,
                        };
                        rt.FillRoundedRectangle(&box_r, &brushes.badge_bg);
                        rt.DrawRoundedRectangle(&box_r, &brushes.keycap_border, 1.0, None);

                        let pad = 3.0;
                        let mini = if count == 2 { (half * 2.0 - pad * 3.0) * 0.54 } else { (half * 2.0 - pad * 3.0) * 0.5 };
                        for (gi, gkey) in item.group_icon_keys.iter().take(4).enumerate() {
                            let (mx, my) = if count == 2 {
                                let ox = if gi == 0 { -(mini * 0.55) } else { mini * 0.55 };
                                (ix + ox, icon_y)
                            } else {
                                let col = (gi % 2) as f32;
                                let row = (gi / 2) as f32;
                                let ox = (col - 0.5) * (mini + 2.5);
                                let oy = (row - 0.5) * (mini + 2.5);
                                (ix + ox, icon_y + oy)
                            };
                            let mh = mini * 0.5;
                            if let Some(bmp) = self.bitmap_cache.get(gkey) {
                                rt.DrawBitmap(
                                    bmp,
                                    Some(&rect(mx - mh, my - mh, mx + mh, my + mh)),
                                    alpha_open,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                    } else if let Some(bmp) = self.bitmap_cache.get(&item.icon_key) {
                        let opacity = if item.is_minimized && !is_sel {
                            0.72 * alpha_open
                        } else if !item.is_running && !is_sel {
                            0.78 * alpha_open
                        } else {
                            alpha_open
                        };
                        rt.DrawBitmap(
                            bmp,
                            Some(&rect(ix - half, icon_y - half, ix + half, icon_y + half)),
                            opacity,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(ix - half, icon_y - half, ix + half, icon_y + half),
                                radiusX: 10.0,
                                radiusY: 10.0,
                            },
                            &brushes.badge_bg,
                        );
                        let initial: String = item.app_name.chars().take(2).collect();
                        let w_txt = to_wide(&initial);
                        rt.DrawText(
                            &w_txt,
                            &self.fmt_app_name,
                            &rect(ix - half, icon_y - half, ix + half, icon_y + half),
                            &brushes.white,
                            Default::default(),
                            Default::default(),
                        );
                    }

                    let label_y = icon_y + 22.0 + 13.0;
                    let num_str = to_wide(&format!("{}", item.global_index));
                    let tot_str = to_wide(&format!("/{}", state.total_items));
                    rt.DrawText(
                        &num_str,
                        &self.fmt_slot_num_bold,
                        &rect(ix - 30.0, label_y - 9.0, ix - 1.0, label_y + 9.0),
                        &brushes.white,
                        Default::default(),
                        Default::default(),
                    );
                    rt.DrawText(
                        &tot_str,
                        &self.fmt_slot_num_muted,
                        &rect(ix, label_y - 9.0, ix + 30.0, label_y + 9.0),
                        if is_sel { &brushes.white } else { &brushes.muted },
                        Default::default(),
                        Default::default(),
                    );
                } else {
                    let slot_txt = to_wide(&format!("{}", i + 1));
                    rt.DrawText(
                        &slot_txt,
                        &self.fmt_empty_slot,
                        &rect(ix - 20.0, iy - 12.0, ix + 20.0, iy + 12.0),
                        &brushes.empty,
                        Default::default(),
                        Default::default(),
                    );
                }
            }

            // 9. Center hub info
            let selected_item = state
                .selected_slot
                .and_then(|idx| state.slots.get(idx))
                .and_then(|opt| opt.as_ref());

            let hub_text_w = r_inner * 1.62;
            if let Some(item) = selected_item {
                let app_w = to_wide(&item.app_name);
                rt.DrawText(
                    &app_w,
                    &self.fmt_app_name,
                    &rect(cx - hub_text_w * 0.5, cy - 42.0, cx + hub_text_w * 0.5, cy - 8.0),
                    &brushes.white,
                    Default::default(),
                    Default::default(),
                );
                let sub_text = if state.mode == WheelMode::Pinned && !item.is_running {
                    "Click or release Alt to launch".to_string()
                } else if state.selected_is_pinned && state.mode == WheelMode::Apps {
                    format!("★ {}", item.title)
                } else {
                    item.title.clone()
                };
                let sub_w = to_wide(&sub_text);
                rt.DrawText(
                    &sub_w,
                    &self.fmt_subtitle,
                    &rect(cx - hub_text_w * 0.5, cy - 4.0, cx + hub_text_w * 0.5, cy + 22.0),
                    &brushes.muted,
                    Default::default(),
                    Default::default(),
                );
            } else {
                let empty_title = match state.mode {
                    WheelMode::Apps => "No Open Windows",
                    WheelMode::Pinned => "No Pinned Apps",
                };
                let empty_sub = match state.mode {
                    WheelMode::Apps => "Press Esc to close",
                    WheelMode::Pinned => "Press P on an app in APPS tab to pin",
                };
                let t = to_wide(empty_title);
                rt.DrawText(
                    &t,
                    &self.fmt_app_name,
                    &rect(cx - hub_text_w * 0.5, cy - 38.0, cx + hub_text_w * 0.5, cy - 8.0),
                    &brushes.white,
                    Default::default(),
                    Default::default(),
                );
                let s = to_wide(empty_sub);
                rt.DrawText(
                    &s,
                    &self.fmt_subtitle,
                    &rect(cx - hub_text_w * 0.5, cy - 2.0, cx + hub_text_w * 0.5, cy + 24.0),
                    &brushes.muted,
                    Default::default(),
                    Default::default(),
                );
            }

            if state.total_pages > 1 {
                let pg = to_wide(&format!("PAGE {}/{}", state.current_page + 1, state.total_pages));
                rt.DrawText(
                    &pg,
                    &self.fmt_keycap,
                    &rect(cx - 50.0, cy - 68.0, cx + 50.0, cy - 50.0),
                    &brushes.muted,
                    Default::default(),
                    Default::default(),
                );
            }

            if let Some(toast) = state.toast_text {
                if state.toast_alpha > 0.01 {
                    let tw = to_wide(toast);
                    rt.DrawText(
                        &tw,
                        &self.fmt_tab,
                        &rect(cx - 80.0, cy + 28.0, cx + 80.0, cy + 48.0),
                        &brushes.toast,
                        Default::default(),
                        Default::default(),
                    );
                }
            }

            // [Q] APPS | PINNED [E] (scaled cleanly if r_inner < 136)
            let hub_scale = (r_inner / 136.0).min(1.0);
            let tab_y = cy + r_inner * 0.52;

            let draw_keycap = |x: f32, label: &str| {
                let r = D2D1_ROUNDED_RECT {
                    rect: rect(x - 8.5, tab_y - 8.5, x + 8.5, tab_y + 8.5),
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                rt.FillRoundedRectangle(&r, &brushes.keycap_bg);
                rt.DrawRoundedRectangle(&r, &brushes.keycap_border, 0.9, None);
                let lw = to_wide(label);
                rt.DrawText(&lw, &self.fmt_keycap, &r.rect, &brushes.muted, Default::default(), Default::default());
            };

            draw_keycap(cx - 62.0 * hub_scale, "Q");
            draw_keycap(cx + 62.0 * hub_scale, "E");

            let apps_rect = rect(cx - 48.0 * hub_scale, tab_y - 10.0, cx - 5.0 * hub_scale, tab_y + 10.0);
            let pin_rect = rect(cx + 2.0 * hub_scale, tab_y - 10.0, cx + 50.0 * hub_scale, tab_y + 10.0);

            let apps_w = to_wide("APPS");
            let pin_w = to_wide("PINNED");
            rt.DrawText(
                &apps_w,
                &self.fmt_tab,
                &apps_rect,
                if state.mode == WheelMode::Apps { &brushes.white } else { &brushes.muted },
                Default::default(),
                Default::default(),
            );
            rt.DrawText(
                &pin_w,
                &self.fmt_tab,
                &pin_rect,
                if state.mode == WheelMode::Pinned { &brushes.white } else { &brushes.muted },
                Default::default(),
                Default::default(),
            );

            rt.DrawLine(pt(cx - 2.0, tab_y - 5.0), pt(cx - 2.0, tab_y + 5.0), &brushes.keycap_border, 1.0, None);

            let (ux0, ux1) = match state.mode {
                WheelMode::Apps => (cx - 41.0 * hub_scale, cx - 12.0 * hub_scale),
                WheelMode::Pinned => (cx + 7.0 * hub_scale, cx + 45.0 * hub_scale),
            };
            rt.DrawLine(pt(ux0, tab_y + 11.0), pt(ux1, tab_y + 11.0), &brushes.accent, 2.0, None);

            // 10. Subtle bottom controls legend (dynamic quick-pick range)
            let pick_range = if num_slots >= 10 {
                "1-0"
            } else {
                match num_slots {
                    6 => "1-6",
                    4 => "1-4",
                    _ => "1-8",
                }
            };
            let hint_str = match state.mode {
                WheelMode::Apps => format!(
                    "Move mouse or Tab to select  ·  {pick_range} quick pick  ·  P pin  ·  W close  ·  Esc cancel"
                ),
                WheelMode::Pinned => {
                    "Move mouse or Tab to select  ·  P unpin  ·  Q back to Apps  ·  Esc cancel"
                        .to_string()
                }
            };
            let hw = to_wide(&hint_str);
            rt.DrawText(
                &hw,
                &self.fmt_hint,
                &rect(cx - 320.0, cy + r_outer + 20.0, cx + 320.0, cy + r_outer + 44.0),
                &brushes.hint,
                Default::default(),
                Default::default(),
            );

            // 11. Optional live Window Preview card (GTA-style dark obsidian glass)
            if let Some(pl) = preview_layout {
                let card_rect = rect(pl.x, pl.y, pl.x + pl.w, pl.y + pl.h);
                let card_radius = 10.0f32;
                let pad = 4.0f32;
                let inner_rect = rect(
                    pl.x + pad,
                    pl.y + pad,
                    (pl.x + pl.w - pad).max(pl.x + pad + 1.0),
                    (pl.y + pl.h - pad).max(pl.y + pad + 1.0),
                );
                let inner_radius = (card_radius - pad + 1.0).max(4.0);

                // Outer soft multi-step drop shadow behind card
                let shadow_steps = [
                    (12.0f32, 7.0f32, 0.11f32),
                    (7.0f32, 5.0f32, 0.17f32),
                    (3.0f32, 3.0f32, 0.24f32),
                ];
                for (spread, dy_off, a) in shadow_steps {
                    brushes
                        .preview_shadow
                        .SetColor(&color(0.0, 0.0, 0.0, a * alpha_open));
                    let sr = D2D1_ROUNDED_RECT {
                        rect: rect(
                            card_rect.left - spread,
                            card_rect.top - spread * 0.5 + dy_off,
                            card_rect.right + spread,
                            card_rect.bottom + spread + dy_off,
                        ),
                        radiusX: card_radius + spread * 0.65,
                        radiusY: card_radius + spread * 0.65,
                    };
                    rt.FillRoundedRectangle(&sr, &brushes.preview_shadow);
                }

                // Dark obsidian card backdrop (#111116 @ 0.92 alpha)
                let card_rr = D2D1_ROUNDED_RECT {
                    rect: card_rect,
                    radiusX: card_radius,
                    radiusY: card_radius,
                };
                rt.FillRoundedRectangle(&card_rr, &brushes.preview_bg);

                // Recessed inner content well
                let inner_rr = D2D1_ROUNDED_RECT {
                    rect: inner_rect,
                    radiusX: inner_radius,
                    radiusY: inner_radius,
                };
                rt.FillRoundedRectangle(&inner_rr, &brushes.preview_inner_bg);

                // Rounded-clipped inner content via reused ID2D1Layer + rounded rect geometry
                let clip_geom = self
                    .d2d_factory
                    .CreateRoundedRectangleGeometry(&inner_rr)
                    .ok();
                let mut layer_params_geom: Option<ManuallyDrop<Option<windows::Win32::Graphics::Direct2D::ID2D1Geometry>>> = None;
                let pushed_layer = if let (Some(geom), Some(ref layer)) = (clip_geom, &self.preview_layer) {
                    let mut params = D2D1_LAYER_PARAMETERS {
                        contentBounds: inner_rect,
                        geometricMask: ManuallyDrop::new(Some(geom.into())),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: Matrix3x2::identity(),
                        opacity: 1.0,
                        opacityBrush: ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    };
                    rt.PushLayer(&params, layer);
                    layer_params_geom = Some(std::mem::replace(
                        &mut params.geometricMask,
                        ManuallyDrop::new(None),
                    ));
                    true
                } else {
                    false
                };

                let has_ready_bmp = state.preview_status == PreviewStatus::Ready
                    && self.preview_hwnd == state.preview_hwnd
                    && self.preview_bitmap.is_some();

                if has_ready_bmp {
                    if let Some(ref bmp) = self.preview_bitmap {
                        let iw = (inner_rect.right - inner_rect.left).max(1.0);
                        let ih = (inner_rect.bottom - inner_rect.top).max(1.0);
                        let bw = self.preview_bmp_w.max(1) as f32;
                        let bh = self.preview_bmp_h.max(1) as f32;
                        let fit_scale = (iw / bw).min(ih / bh);
                        let dw = bw * fit_scale;
                        let dh = bh * fit_scale;
                        let dx0 = inner_rect.left + (iw - dw) * 0.5;
                        let dy0 = inner_rect.top + (ih - dh) * 0.5;
                        rt.DrawBitmap(
                            bmp,
                            Some(&rect(dx0, dy0, dx0 + dw, dy0 + dh)),
                            alpha_open,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                } else {
                    let status_label = match state.preview_status {
                        PreviewStatus::Minimized => "Minimized",
                        PreviewStatus::Unavailable => {
                            if selected_item.map(|i| !i.is_running).unwrap_or(false) {
                                "Not running"
                            } else {
                                "Preview unavailable"
                            }
                        }
                        PreviewStatus::Ready => "Preview unavailable",
                        PreviewStatus::None => "",
                    };
                    let title_fallback = if !state.preview_title.is_empty() {
                        state.preview_title
                    } else {
                        selected_item
                            .map(|i| i.title.as_str())
                            .unwrap_or("")
                    };
                    let mid_y = (inner_rect.top + inner_rect.bottom) * 0.5;
                    let text_l = inner_rect.left + 14.0;
                    let text_r = (inner_rect.right - 14.0).max(text_l + 1.0);

                    if !status_label.is_empty() {
                        let sw = to_wide(status_label);
                        rt.DrawText(
                            &sw,
                            &self.fmt_preview_status,
                            &rect(text_l, mid_y - 24.0, text_r, mid_y - 2.0),
                            &brushes.white,
                            Default::default(),
                            Default::default(),
                        );
                    }
                    if !title_fallback.is_empty() {
                        let tw = to_wide(title_fallback);
                        rt.DrawText(
                            &tw,
                            &self.fmt_preview_title,
                            &rect(text_l, mid_y + 2.0, text_r, mid_y + 22.0),
                            &brushes.muted,
                            Default::default(),
                            Default::default(),
                        );
                    }
                }

                if pushed_layer {
                    rt.PopLayer();
                }
                if let Some(mut geom_slot) = layer_params_geom {
                    ManuallyDrop::drop(&mut geom_slot);
                }

                // Crisp outer dark hairline + 1.25px accent-tinted glass border
                let outer_card_rr = D2D1_ROUNDED_RECT {
                    rect: rect(
                        card_rect.left - 0.75,
                        card_rect.top - 0.75,
                        card_rect.right + 0.75,
                        card_rect.bottom + 0.75,
                    ),
                    radiusX: card_radius + 0.75,
                    radiusY: card_radius + 0.75,
                };
                rt.DrawRoundedRectangle(&outer_card_rr, &brushes.outer_dark, 1.0, None);
                rt.DrawRoundedRectangle(&card_rr, &brushes.preview_border, 1.25, None);
            }

            let hr = rt.EndDraw(None, None);
            if hr.is_err() {
                self.discard_all();
                return false;
            }

            let sync_interval = if vsync { 1 } else { 0 };
            let present_hr = sc.Present(sync_interval, DXGI_PRESENT(0));
            if present_hr.is_err() {
                self.discard_all();
                return false;
            }
            true
        }
    }
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let div = (r * 2 + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut sb = 0u32;
        let mut sg = 0u32;
        let mut sr = 0u32;

        let first = row * 4;
        sb += src[first] as u32 * (r as u32 + 1);
        sg += src[first + 1] as u32 * (r as u32 + 1);
        sr += src[first + 2] as u32 * (r as u32 + 1);
        for k in 1..=r {
            let idx = (row + k.min(w - 1)) * 4;
            sb += src[idx] as u32;
            sg += src[idx + 1] as u32;
            sr += src[idx + 2] as u32;
        }

        for x in 0..w {
            let o = (row + x) * 4;
            dst[o] = (sb / div) as u8;
            dst[o + 1] = (sg / div) as u8;
            dst[o + 2] = (sr / div) as u8;
            dst[o + 3] = 255;

            let rem_x = x.saturating_sub(r);
            let add_x = (x + r + 1).min(w - 1);
            let rem_i = (row + rem_x) * 4;
            let add_i = (row + add_x) * 4;
            sb = sb + src[add_i] as u32 - src[rem_i] as u32;
            sg = sg + src[add_i + 1] as u32 - src[rem_i + 1] as u32;
            sr = sr + src[add_i + 2] as u32 - src[rem_i + 2] as u32;
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let div = (r * 2 + 1) as u32;
    for x in 0..w {
        let mut sb = 0u32;
        let mut sg = 0u32;
        let mut sr = 0u32;

        let first = x * 4;
        sb += src[first] as u32 * (r as u32 + 1);
        sg += src[first + 1] as u32 * (r as u32 + 1);
        sr += src[first + 2] as u32 * (r as u32 + 1);
        for k in 1..=r {
            let idx = (k.min(h - 1) * w + x) * 4;
            sb += src[idx] as u32;
            sg += src[idx + 1] as u32;
            sr += src[idx + 2] as u32;
        }

        for y in 0..h {
            let o = (y * w + x) * 4;
            dst[o] = (sb / div) as u8;
            dst[o + 1] = (sg / div) as u8;
            dst[o + 2] = (sr / div) as u8;
            dst[o + 3] = 255;

            let rem_y = y.saturating_sub(r);
            let add_y = (y + r + 1).min(h - 1);
            let rem_i = (rem_y * w + x) * 4;
            let add_i = (add_y * w + x) * 4;
            sb = sb + src[add_i] as u32 - src[rem_i] as u32;
            sg = sg + src[add_i + 1] as u32 - src[rem_i + 1] as u32;
            sr = sr + src[add_i + 2] as u32 - src[rem_i + 2] as u32;
        }
    }
}

/// Shortest signed angular delta from `from` to `to` in [-PI, PI]
pub fn shortest_angle_diff(from: f32, to: f32) -> f32 {
    let mut diff = (to - from) % TAU;
    if diff > PI {
        diff -= TAU;
    } else if diff < -PI {
        diff += TAU;
    }
    diff
}

#[allow(clippy::too_many_arguments)]
fn compute_preview_target(
    screen_w: f32,
    screen_h: f32,
    dpi_scale: f32,
    outer_r: f32,
    sel_angle: f32,
    preview_size: f32,
    preview_aspect: f32,
    preview_status: PreviewStatus,
    preview_position: &str,
) -> PreviewCardLayout {
    let cx = screen_w * 0.5;
    let cy = screen_h * 0.5;
    let dpi = dpi_scale.max(1.0);
    let half_w_dip = (screen_w * 0.5) / dpi;
    let half_h_dip = (screen_h * 0.5) / dpi;
    let min_x = cx - half_w_dip;
    let max_x = cx + half_w_dip;
    let min_y = cy - half_h_dip;
    let max_y = cy + half_h_dip;

    let card_w = if preview_size.is_finite() {
        preview_size.clamp(180.0, 560.0)
    } else {
        320.0
    };
    let raw_aspect = match preview_status {
        PreviewStatus::Ready if preview_aspect.is_finite() && preview_aspect > 0.1 => {
            preview_aspect
        }
        _ => 16.0 / 9.0,
    };
    let aspect = raw_aspect.clamp(1.15, 2.35);
    let card_h = ((card_w - 8.0) / aspect + 8.0).clamp(110.0, 400.0);

    let gap = 26.0f32;
    let (mut tx, mut ty) = match preview_position {
        "right" => (cx + outer_r + gap, cy - card_h * 0.5),
        "left" => (cx - outer_r - gap - card_w, cy - card_h * 0.5),
        "top" => (cx - card_w * 0.5, cy - outer_r - gap - card_h),
        "bottom" => (cx - card_w * 0.5, cy + outer_r + 52.0),
        _ => {
            // "follow" (default): track selected wedge cleanly outside the wheel
            let cos_a = sel_angle.cos();
            let sin_a = sel_angle.sin();
            if cos_a >= 0.30 {
                (
                    cx + outer_r + gap,
                    cy + sin_a * outer_r * 0.55 - card_h * 0.5,
                )
            } else if cos_a <= -0.30 {
                (
                    cx - outer_r - gap - card_w,
                    cy + sin_a * outer_r * 0.55 - card_h * 0.5,
                )
            } else if sin_a < 0.0 {
                let top_y = cy - outer_r - gap - card_h;
                if top_y < min_y + 20.0 {
                    // Gracefully fall back to right of wheel when top edge would clip
                    (cx + outer_r + gap, cy - card_h * 0.5)
                } else {
                    (cx + cos_a * outer_r * 0.55 - card_w * 0.5, top_y)
                }
            } else {
                let bot_y = cy + outer_r + 52.0;
                if bot_y + card_h > max_y - 20.0 {
                    // Gracefully fall back to right of wheel when bottom edge would clip
                    (cx + outer_r + gap, cy - card_h * 0.5)
                } else {
                    (cx + cos_a * outer_r * 0.55 - card_w * 0.5, bot_y)
                }
            }
        }
    };

    let margin = 16.0f32;
    let clamp_min_x = min_x + margin;
    let clamp_max_x = (max_x - card_w - margin).max(clamp_min_x);
    let clamp_min_y = min_y + margin;
    let clamp_max_y = (max_y - card_h - margin).max(clamp_min_y);
    tx = tx.clamp(clamp_min_x, clamp_max_x);
    ty = ty.clamp(clamp_min_y, clamp_max_y);

    PreviewCardLayout {
        x: tx,
        y: ty,
        w: card_w,
        h: card_h,
    }
}

#[cfg(test)]
mod preview_layout_tests {
    use super::*;

    #[test]
    fn follow_right_wedge_places_card_directly_right_of_wheel() {
        // Slot 2 in an 8-slot wheel has angle 0.0 (3 o'clock, matching user mockup)
        let l = compute_preview_target(
            1920.0,
            1080.0,
            1.0,
            264.0,
            0.0,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        assert!((l.x - (960.0 + 264.0 + 26.0)).abs() < 0.1);
        assert!((l.y - (540.0 - l.h * 0.5)).abs() < 0.1);
        assert!((l.w - 320.0).abs() < 0.1);
    }

    #[test]
    fn follow_left_wedge_places_card_left_of_wheel() {
        let l = compute_preview_target(
            1920.0,
            1080.0,
            1.0,
            264.0,
            PI,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        assert!((l.x - (960.0 - 264.0 - 26.0 - 320.0)).abs() < 0.1);
        assert!((l.y - (540.0 - l.h * 0.5)).abs() < 0.1);
    }

    #[test]
    fn follow_top_and_bottom_fallback_to_right_when_screen_is_short() {
        // 1080p at 150% DPI has 720 DIP height: half_h = 360, outer_r = 264 -> top/bottom clip!
        let top = compute_preview_target(
            1920.0,
            1080.0,
            1.5,
            264.0,
            -FRAC_PI_2,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        // Should gracefully fall back to the right of the wheel (clamped inside DPI bounds)
        assert!(top.x > 960.0);

        let bot = compute_preview_target(
            1920.0,
            1080.0,
            1.5,
            264.0,
            FRAC_PI_2,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        assert!(bot.x > 960.0);
    }

    #[test]
    fn follow_top_and_bottom_place_above_and_below_when_space_available() {
        // 2560x1440 at 100% DPI has plenty of vertical room
        let top = compute_preview_target(
            2560.0,
            1440.0,
            1.0,
            264.0,
            -FRAC_PI_2,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        assert!((top.x - (1280.0 - 160.0)).abs() < 0.1);
        assert!(top.y + top.h < 720.0 - 264.0);

        let bot = compute_preview_target(
            2560.0,
            1440.0,
            1.0,
            264.0,
            FRAC_PI_2,
            320.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "follow",
        );
        assert!((bot.x - (1280.0 - 160.0)).abs() < 0.1);
        assert!(bot.y >= 720.0 + 264.0 + 52.0 - 0.1);
    }

    #[test]
    fn fixed_positions_and_clamping_respect_dpi_bounds() {
        // 1920x1080 @ 150% DPI: DIP x range is [320, 1600], y range is [180, 900]
        let r = compute_preview_target(
            1920.0,
            1080.0,
            1.5,
            264.0,
            0.0,
            560.0,
            16.0 / 9.0,
            PreviewStatus::Ready,
            "right",
        );
        assert!(r.x >= 320.0 + 16.0 - 0.1);
        assert!(r.x + r.w <= 1600.0 - 16.0 + 0.1);
        assert!(r.y >= 180.0 + 16.0 - 0.1);
        assert!(r.y + r.h <= 900.0 - 16.0 + 0.1);
    }

    #[test]
    fn minimized_uses_default_16_9_aspect_and_clamps_dimensions() {
        let m = compute_preview_target(
            1920.0,
            1080.0,
            1.0,
            264.0,
            0.0,
            999.0,
            0.2, // ignored for Minimized
            PreviewStatus::Minimized,
            "right",
        );
        assert!((m.w - 560.0).abs() < 0.1);
        let expected_h = (552.0_f32 / (16.0 / 9.0) + 8.0).clamp(110.0, 400.0);
        assert!((m.h - expected_h).abs() < 0.1);
    }
}
