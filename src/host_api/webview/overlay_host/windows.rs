//! A non-activating owned window. WebView2 keeps its existing HWND and input gate.
//! UpdateLayeredWindow consumes premultiplied BGRA, including transparent page edges.
use std::cell::{Cell, RefCell};
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetSystemMetrics, SM_REMOTESESSION, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_POPUP,
};
use windows::core::w;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::{HostComposite, OverlayHostError, OverlayNativeHost};

struct Layer {
    _window: Arc<Window>,
    owner: HWND,
    hwnd: HWND,
    origin: Cell<Option<POINT>>,
    bitmap: RefCell<Option<Bitmap>>,
}

pub(super) fn create(window: &Arc<Window>) -> Result<Box<dyn OverlayNativeHost>, OverlayHostError> {
    // SAFETY: this metric takes no extra parameters.
    if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
        return Err(OverlayHostError::Failed("remote desktop session".into()));
    }
    let RawWindowHandle::Win32(raw) = window
        .window_handle()
        .map_err(|e| OverlayHostError::Failed(e.to_string()))?
        .as_raw()
    else {
        return Err(OverlayHostError::Unsupported);
    };
    let owner = HWND(raw.hwnd.get() as _);
    // SAFETY: the event thread owns both HWNDs; STATIC is a system class with no custom state.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            None,
            None,
        )
    }
    .map_err(|e| OverlayHostError::Failed(format!("create layered window: {e}")))?;
    Ok(Box::new(Layer {
        _window: Arc::clone(window),
        owner,
        hwnd,
        origin: Cell::new(None),
        bitmap: RefCell::new(None),
    }))
}

impl Layer {
    fn position(&self) -> Result<POINT, String> {
        let mut point = POINT::default();
        // SAFETY: the Arc retains the owner and the point is writable.
        if !unsafe { ClientToScreen(self.owner, &mut point) }.as_bool() {
            return Err("overlay client origin unavailable".into());
        }
        Ok(point)
    }
}

impl OverlayNativeHost for Layer {
    fn composite(&self) -> HostComposite {
        HostComposite::ExternalArgb
    }

    fn present_bitmap(
        &self,
        size: [u32; 2],
        pitch: u32,
        pixels: &[u8],
        rgba: bool,
    ) -> Result<(), String> {
        let pos = self.position()?;
        let mut cached = self.bitmap.borrow_mut();
        let [width, height] = size;
        if width == 0 || width > pitch / 4 {
            return Err("invalid overlay width".into());
        }
        if cached
            .as_ref()
            .is_none_or(|b| b.pitch != pitch || b.height != height)
        {
            *cached = Some(Bitmap::new(pitch, height)?);
        }
        let bitmap = cached.as_mut().ok_or("missing overlay bitmap")?;
        bitmap.write(pixels, rgba)?;
        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the selected top-down bitmap covers size, and all arguments live through the call.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(bitmap.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .map_err(|e| format!("UpdateLayeredWindow: {e}"))?;
        self.origin.set(Some(pos));
        Ok(())
    }

    fn follow(&self) {
        let Ok(pos) = self.position() else { return };
        if self.origin.get() == Some(pos) {
            return;
        }
        // SAFETY: only move our own window. The next upload sets the new bitmap dimensions.
        if let Err(e) = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                pos.x,
                pos.y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
            )
        } {
            tracing::warn!("overlay move failed: {e}");
        } else {
            self.origin.set(Some(pos));
        }
    }

    fn set_shown(&self, shown: bool) {
        // SAFETY: hwnd belongs to this host; the return value is prior visibility.
        let _previous_visibility =
            unsafe { ShowWindow(self.hwnd, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }

    fn raise(&self) {
        // The owned popup stays above its owner's child windows. Never raise it over other apps.
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        // SAFETY: this host owns the popup and only runs on the creating thread.
        if let Err(e) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::warn!("overlay window cleanup failed: {e}");
        }
    }
}

struct Bitmap {
    dc: HDC,
    handle: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u8,
    pitch: u32,
    height: u32,
}

impl Bitmap {
    fn new(pitch: u32, height: u32) -> Result<Self, String> {
        if pitch == 0
            || !pitch.is_multiple_of(4)
            || height == 0
            || height > i32::MAX as u32
            || u64::from(pitch) * u64::from(height) > isize::MAX as u64
        {
            return Err("invalid overlay bitmap layout".into());
        }
        // Allocate the padded width so a single copy includes wgpu's row padding.
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: (pitch / 4) as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a private memory DC is used only on this thread.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err("CreateCompatibleDC failed".into());
        }
        let mut data = std::ptr::null_mut();
        // SAFETY: valid DC, initialized header and writable out pointer; no file mapping.
        let handle = match unsafe {
            CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut data, None, 0)
        } {
            Ok(handle) => handle,
            Err(e) => {
                // SAFETY: no bitmap was selected.
                let _deleted = unsafe { DeleteDC(dc) };
                return Err(format!("CreateDIBSection: {e}"));
            }
        };
        // SAFETY: this bitmap and memory DC are private to the host.
        let previous = unsafe { SelectObject(dc, handle.into()) };
        let bitmap = Self {
            dc,
            handle,
            previous,
            pixels: data.cast(),
            pitch,
            height,
        };
        if previous.is_invalid() || data.is_null() {
            return Err("overlay DIB selection failed".into());
        }
        Ok(bitmap)
    }

    fn write(&mut self, src: &[u8], rgba: bool) -> Result<(), String> {
        if src.len() != self.pitch as usize * self.height as usize {
            return Err("unexpected overlay bitmap length".into());
        }
        // SAFETY: a 32-bit DIB has exactly pitch * height bytes; mapped GPU memory is separate.
        let dst = unsafe { std::slice::from_raw_parts_mut(self.pixels, src.len()) };
        dst.copy_from_slice(src);
        if rgba {
            for pixel in dst.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        Ok(())
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.previous.is_invalid() {
            // SAFETY: restore the object previously selected into our live DC.
            unsafe { SelectObject(self.dc, self.previous) };
        }
        // SAFETY: the DC belongs to us and is no longer used.
        let _deleted = unsafe { DeleteDC(self.dc) };
        // SAFETY: the bitmap is no longer selected.
        let _deleted = unsafe { DeleteObject(self.handle.into()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_dib_validates_layout_and_swaps_only_red_and_blue() {
        assert!(Bitmap::new(7, 1).is_err());
        assert!(Bitmap::new(4, 0).is_err());
        assert!(Bitmap::new(4, u32::MAX).is_err());
        let mut bitmap = Bitmap::new(8, 1).unwrap();
        assert!(bitmap.write(&[0; 4], false).is_err());
        let row = [1, 2, 3, 4, 0, 0, 0, 0];
        for rgba in [true, false] {
            bitmap.write(&row, rgba).unwrap();
            // SAFETY: the live DIB owns one initialized row of eight bytes.
            let pixels = unsafe { std::slice::from_raw_parts(bitmap.pixels, 8) };
            assert_eq!(pixels, if rgba { [3, 2, 1, 4, 0, 0, 0, 0] } else { row });
        }
    }
}
