//! The GPU drawing path.
//!
//! A hardware D3D11 device backs a DXGI flip-model swap chain created for composition
//! (premultiplied alpha). A `DirectComposition` visual shows it on the window, which has
//! no redirection bitmap, so the Mica backdrop shows through every transparent pixel.
//! A Direct2D device context draws into the swap chain's back buffer, in DIPs, except
//! the image, which it draws in physical pixels.

mod chrome;
mod image;
mod overlay;
mod text;

pub(crate) use chrome::TitleBar;
pub(crate) use image::BitmapStore;

use std::mem::ManuallyDrop;

use lightimage_core::chrome::ControlId;
use lightimage_core::frame::Frame;
use lightimage_core::geometry::{PixelSize, Rect, Rotation};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_RANGE, IDWriteTextLayout};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{HRESULT, Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::render::chrome::CHECKER_DIP;
use crate::render::overlay::{Checkerboard, PaneBuilder, draw_panes};
use crate::render::text::Text;
use crate::window::DEFAULT_DPI;

const TRANSPARENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

/// Draws frames into the window. Recreate it when [`Renderer::device_lost`] says so.
pub(crate) struct Renderer {
    d3d: ID3D11DeviceContext,
    /// Kept for [`Renderer::release_caches`].
    dxgi: IDXGIDevice3,
    d2d: ID2D1Device,
    swap_chain: IDXGISwapChain1,
    dc: ID2D1DeviceContext,
    // Kept alive: the window shows the swap chain only while these exist.
    _composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    checkerboard: Checkerboard,
    text: Text,
    brush: ID2D1SolidColorBrush,
    secondary: ID2D1SolidColorBrush,
    bitmaps: BitmapStore,
    /// The swap chain's buffer size.
    size: PixelSize,
    /// The last size asked for; zero while minimized.
    requested: PixelSize,
    device_lost: bool,
}

impl Renderer {
    /// Sets up the device, the swap chain at `size` (client pixels, non-zero), and the
    /// composition target on `hwnd`. Only one renderer may exist per window at a time.
    ///
    /// # Errors
    ///
    /// Returns the graphics error if any part can't be created, such as when there is
    /// no hardware D3D11 device.
    pub(crate) fn new(hwnd: HWND, size: PixelSize) -> Result<Self> {
        let (device, d3d) = create_device()?;
        let dxgi: IDXGIDevice3 = device.cast()?;

        // SAFETY: plain COM object creation from live interfaces; every out value is
        // returned as an owned interface.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?;
            let dc = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            // ClearType needs an opaque target; ours is transparent over Mica.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            // The factory that made the device, so the swap chain is on the same adapter.
            let dxgi_factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.w,
                Height: size.h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap_chain =
                dxgi_factory.CreateSwapChainForComposition(&device, &raw const desc, None)?;
            // One queued frame at most, so a resize shows the new size without lag.
            dxgi.SetMaximumFrameLatency(1)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            set_target(&dc, &swap_chain)?;
            let brush = dc.CreateSolidColorBrush(&chrome::TEXT.into(), None)?;
            let secondary = dc.CreateSolidColorBrush(&chrome::SECONDARY.into(), None)?;
            let checkerboard = Checkerboard::new(&dc)?;

            Ok(Self {
                d3d,
                dxgi,
                d2d,
                swap_chain,
                bitmaps: BitmapStore::new(dc.clone()),
                dc,
                _composition: composition,
                _target: target,
                _visual: visual,
                checkerboard,
                text: Text::new()?,
                brush,
                secondary,
                size,
                requested: size,
                device_lost: false,
            })
        }
    }

    /// Frees Direct2D's and the driver's caches. Drawing is unchanged, and they
    /// refill on the next frames.
    pub(crate) fn release_caches(&self) {
        // SAFETY: plain COM calls on the UI thread's live device objects, outside
        // drawing. ClearState unbinds the pipeline first, as Trim's documentation asks.
        unsafe {
            self.d2d.ClearResources(0);
            self.d3d.ClearState();
            self.dxgi.Trim();
        }
    }

    /// The uploaded images.
    pub(crate) fn bitmaps(&mut self) -> &mut BitmapStore {
        &mut self.bitmaps
    }

    /// Resizes the swap chain to the client `size`. A zero size (minimized) keeps the
    /// buffers and pauses drawing; the next non-zero size is applied.
    ///
    /// # Errors
    ///
    /// Returns the graphics error if the buffers can't be resized, except a device loss,
    /// which sets [`Renderer::device_lost`] instead.
    pub(crate) fn resize(&mut self, size: PixelSize) -> Result<()> {
        self.requested = size;
        if size.w == 0 || size.h == 0 || size == self.size {
            return Ok(());
        }
        // SAFETY: the context's target bitmap is the only reference to the back buffer.
        // Unsetting it and flushing the D3D context's deferred releases lets
        // ResizeBuffers succeed, as its documentation requires.
        unsafe {
            self.dc.SetTarget(None);
            self.d3d.Flush();
            let resized = self
                .swap_chain
                .ResizeBuffers(
                    0,
                    size.w,
                    size.h,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .and_then(|()| set_target(&self.dc, &self.swap_chain));
            if let Err(error) = resized {
                return self.lost_or(error.code());
            }
        }
        self.size = size;
        Ok(())
    }

    /// Draws `frame` under the title bar described by `title_bar`, with the control
    /// `pressed` held down, and presents it with vsync. Does nothing while minimized.
    ///
    /// # Errors
    ///
    /// Returns the graphics error if drawing or presenting fails, except a device loss,
    /// which sets [`Renderer::device_lost`] instead.
    pub(crate) fn draw(
        &mut self,
        frame: &Frame,
        title_bar: &TitleBar,
        pressed: Option<ControlId>,
    ) -> Result<()> {
        if self.requested.w == 0 || self.requested.h == 0 {
            return Ok(());
        }
        let dpi = title_bar.dpi as f32;
        let scale = DEFAULT_DPI as f32 / dpi;
        // Zero in fullscreen, which has no title bar.
        let title_h = title_bar.height as f32;

        // Text layouts first, so nothing between BeginDraw and EndDraw can fail.
        let title = self.title_layout(frame, title_bar, scale)?;
        let image_area = Rect {
            x: 0.0,
            y: title_h,
            w: self.size.w as f32,
            h: (self.size.h as f32 - title_h).max(0.0),
        };
        let message = self.message_layout(frame, image_area, scale)?;
        // The image's place in client pixels, with its bitmap.
        let image = frame.image.as_ref().and_then(|image| {
            let bitmap = self.bitmaps.get(image.id)?;
            let dest = Rect {
                y: image.dest.y + title_h,
                ..image.dest
            };
            Some((bitmap, dest, image.rotation, image.checkerboard))
        });
        let panes = PaneBuilder {
            text: &self.text,
            layout: &frame.layout,
            pressed,
            title_h,
            scale,
        }
        .panes(frame)?;

        // SAFETY: drawing calls on our own live device context, brushes, bitmaps and
        // layouts; every pointer passed refers to a local that outlives the call.
        unsafe {
            self.dc.SetDpi(dpi, dpi);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&TRANSPARENT));

            if let Some((bitmap, dest, rotation, checkerboard)) = image {
                let checkerboard = checkerboard.then_some(&self.checkerboard);
                draw_image(
                    &self.dc,
                    bitmap,
                    image_area,
                    dest,
                    rotation,
                    checkerboard,
                    dpi,
                );
            }

            if title_bar.height > 0 {
                // The title, centered in the title bar.
                let title_box = chrome::title_rect(self.size.w, title_bar);
                let color = chrome::text_color(title_bar);
                self.draw_layout(&title, title_box, scale, color);
            }
            if let Some(message) = &message {
                self.draw_layout(message, image_area, scale, chrome::SECONDARY);
            }
            draw_panes(&self.dc, &self.brush, &panes, scale);

            if let Err(error) = self.dc.EndDraw(None, None) {
                return self.lost_or(error.code());
            }
            let presented = self.swap_chain.Present(1, DXGI_PRESENT(0));
            if presented.is_err() {
                return self.lost_or(presented);
            }
        }
        Ok(())
    }

    /// Whether the GPU device was removed or reset. Drop the renderer, then create a
    /// new one (the window takes one composition target at a time).
    #[must_use]
    pub(crate) fn device_lost(&self) -> bool {
        self.device_lost
    }

    /// The title and, when known, `"  12 / 48"`, in the secondary color in an active window.
    fn title_layout(
        &self,
        frame: &Frame,
        title_bar: &TitleBar,
        scale: f32,
    ) -> Result<IDWriteTextLayout> {
        let name = utf16(&frame.title);
        let position = frame.position.map_or_else(Vec::new, |(index, count)| {
            utf16(&format!("  {index} / {count}"))
        });
        let text = [name.as_slice(), position.as_slice()].concat();
        let rect = chrome::title_rect(self.size.w, title_bar);
        let layout = self
            .text
            .layout(&text, &self.text.caption, rect.w * scale, rect.h * scale)?;
        if title_bar.active && !position.is_empty() {
            let range = DWRITE_TEXT_RANGE {
                startPosition: utf16_len(&name),
                length: utf16_len(&position),
            };
            // SAFETY: the brush is a live Direct2D resource, used as the drawing effect.
            unsafe { layout.SetDrawingEffect(&self.secondary, range)? };
        }
        Ok(layout)
    }

    /// The empty-state message of `frame`, centered in `image_area`.
    fn message_layout(
        &self,
        frame: &Frame,
        image_area: Rect,
        scale: f32,
    ) -> Result<Option<IDWriteTextLayout>> {
        frame
            .message
            .as_deref()
            .map(|m| {
                self.text.layout(
                    &utf16(m),
                    &self.text.message,
                    image_area.w * scale,
                    image_area.h * scale,
                )
            })
            .transpose()
    }

    /// Draws `layout` with its box at `rect` (physical pixels) in `color`.
    ///
    /// # Safety
    ///
    /// Call between `BeginDraw` and `EndDraw`.
    unsafe fn draw_layout(
        &self,
        layout: &IDWriteTextLayout,
        rect: Rect,
        scale: f32,
        color: chrome::Color,
    ) {
        let origin = Vector2 {
            X: rect.x * scale,
            Y: rect.y * scale,
        };
        // SAFETY: the caller is inside BeginDraw/EndDraw; brush and layout are live.
        unsafe {
            self.brush.SetColor(&color.into());
            self.dc
                .DrawTextLayout(origin, layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    /// Marks the device lost if `code` says so, else returns it as the error.
    fn lost_or(&mut self, code: HRESULT) -> Result<()> {
        if [
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
            D2DERR_RECREATE_TARGET,
        ]
        .contains(&code)
        {
            self.device_lost = true;
            Ok(())
        } else {
            Err(code.into())
        }
    }
}

/// A hardware D3D11 device that Direct2D can draw with.
fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    // SAFETY: the out pointers are valid locals; the default feature levels are used.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )?;
    }
    // Success fills in both.
    Ok((device.expect("device"), context.expect("context")))
}

/// Properties of a premultiplied BGRA bitmap at the default DPI, with `options`.
fn bitmap_properties(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: DEFAULT_DPI as f32,
        dpiY: DEFAULT_DPI as f32,
        bitmapOptions: options,
        colorContext: ManuallyDrop::new(None),
    }
}

/// Makes the swap chain's back buffer the device context's target.
///
/// # Safety
///
/// `dc` and `swap_chain` must belong to the same D3D device.
unsafe fn set_target(dc: &ID2D1DeviceContext, swap_chain: &IDXGISwapChain1) -> Result<()> {
    let properties =
        bitmap_properties(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
    // SAFETY: buffer 0 of a live swap chain on the context's device; `properties`
    // outlives the call.
    unsafe {
        let surface: IDXGISurface = swap_chain.GetBuffer(0)?;
        let bitmap = dc.CreateBitmapFromDxgiSurface(&surface, Some(&raw const properties))?;
        dc.SetTarget(&bitmap);
    }
    Ok(())
}

/// The transform that draws a `bitmap`-sized image (in its pixels, which are DIPs at
/// 96 DPI) turned by `rotation` into `dest`, the place of the turned image.
#[must_use]
fn image_transform(dest: Rect, rotation: Rotation, bitmap: PixelSize) -> Matrix3x2 {
    let Rect { x, y, w, h } = dest;
    let (bw, bh) = (bitmap.w as f32, bitmap.h as f32);
    // A bitmap point (u, v) lands at (u·M11 + v·M21 + M31, u·M12 + v·M22 + M32).
    let (m11, m12, m21, m22, m31, m32) = match rotation {
        Rotation::R0 => (w / bw, 0.0, 0.0, h / bh, x, y),
        Rotation::R90 => (0.0, h / bw, -w / bh, 0.0, x + w, y),
        Rotation::R180 => (-w / bw, 0.0, 0.0, -h / bh, x + w, y + h),
        Rotation::R270 => (0.0, -h / bw, w / bh, 0.0, x, y + h),
    };
    Matrix3x2 {
        M11: m11,
        M12: m12,
        M21: m21,
        M22: m22,
        M31: m31,
        M32: m32,
    }
}

/// Draws `bitmap` turned by `rotation` into `dest`, over the checkerboard of `checkerboard`
/// when given. `area` (client pixels, like `dest`) cuts it off, so that a zoomed image
/// doesn't cover the title bar and the system's buttons there. It draws with the context at
/// 96 DPI, where a DIP is a pixel, so a bitmap pixel lands on one screen pixel; then it
/// restores `dpi`, the context's DPI.
///
/// # Safety
///
/// Call between `BeginDraw` and `EndDraw` on `dc`, with `bitmap` and `checkerboard` made
/// on its device.
unsafe fn draw_image(
    dc: &ID2D1DeviceContext,
    bitmap: &ID2D1Bitmap1,
    area: Rect,
    dest: Rect,
    rotation: Rotation,
    checkerboard: Option<&Checkerboard>,
    dpi: f32,
) {
    let transform = image_transform(dest, rotation, pixel_size(bitmap));
    // SAFETY: the caller is inside BeginDraw/EndDraw; every resource is live and
    // `transform` outlives its call.
    unsafe {
        // At 96 DPI a DIP is a pixel, so the transform is in pixels: at 100 % and Fit
        // it is a whole-pixel move (and a quarter turn), with no scale to round.
        dc.SetDpi(DEFAULT_DPI as f32, DEFAULT_DPI as f32);
        dc.PushAxisAlignedClip(&d2d_rect(area), D2D1_ANTIALIAS_MODE_ALIASED);
        if let Some(checkerboard) = checkerboard {
            checkerboard.draw(dc, d2d_rect(dest), CHECKER_DIP * dpi / DEFAULT_DPI as f32);
        }
        // Without a destination the bitmap is drawn at its size in DIPs (its pixels,
        // at 96 DPI) at the origin, which the transform puts in place. High-quality
        // cubic copies pixels exactly for a whole-pixel move and quarter turn (the
        // tests in `tests.rs` check it), so 1:1 needs no other mode.
        dc.SetTransform(&raw const transform);
        dc.DrawBitmap(
            bitmap,
            None,
            1.0,
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            None,
            None,
        );
        dc.SetTransform(&Matrix3x2::identity());
        dc.PopAxisAlignedClip();
        dc.SetDpi(dpi, dpi);
    }
}

/// The size of `bitmap` in its pixels.
fn pixel_size(bitmap: &ID2D1Bitmap1) -> PixelSize {
    // SAFETY: a plain query on a live bitmap.
    let size = unsafe { bitmap.GetPixelSize() };
    PixelSize {
        w: size.width,
        h: size.height,
    }
}

/// `rect` as a Direct2D rectangle, in the same units.
fn d2d_rect(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.w,
        bottom: rect.y + rect.h,
    }
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The length of a UTF-16 string as the `u32` Direct2D takes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "these are short UI strings"
)]
fn utf16_len(s: &[u16]) -> u32 {
    s.len() as u32
}

#[cfg(test)]
mod tests;
