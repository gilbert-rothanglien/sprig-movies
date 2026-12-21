use windows::{
    core::BOOL,
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, WPARAM},
        Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
        },
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject,
        },
        UI::WindowsAndMessaging::{
            CreateIconIndirect, EnumThreadWindows, ICON_BIG, ICON_SMALL, ICONINFO, SendMessageW,
            WM_SETICON,
        },
    },
};

/// Convert `#RRGGBB` hex to Win32 `COLORREF` (`0x00BBGGRR`).
const fn colorref(rgb: u32) -> COLORREF {
    let r = (rgb >> 16) & 0xff;
    let g = (rgb >> 8) & 0xff;
    let b = rgb & 0xff;
    COLORREF((b << 16) | (g << 8) | r)
}

unsafe extern "system" fn find_hwnd(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Option<HWND>) };
    if out.is_none() {
        *out = Some(hwnd);
    }
    BOOL(0)
}

/// Apply dark seamless DWM title bar styling & a custom emerald play icon
/// to our thread's main window without modifying Project A. Returns the HWND.
pub fn apply_custom_titlebar() -> Option<HWND> {
    unsafe {
        let mut found: Option<HWND> = None;
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(find_hwnd),
            LPARAM(&mut found as *mut _ as isize),
        );
        let hwnd = found?;

        // Immersive dark mode (Windows 10 20H1+ & Windows 11)
        let dark: BOOL = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );

        // Seamless obsidian caption bar (#0b0f17), subtle border (#1e2738), crisp text (#f1f5f9)
        let caption = colorref(0x0b0f17);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &caption as *const _ as *const _,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let text = colorref(0xf1f5f9);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            &text as *const _ as *const _,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let border = colorref(0x1f293b);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const _ as *const _,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            std::mem::size_of_val(&round) as u32,
        );

        // Programmatic crisp rounded-square emerald Sprig Movies icon
        if let Some(hicon) = build_app_icon(32) {
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(hicon.0 as isize)));
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(hicon.0 as isize)));
        }
        Some(hwnd)
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

unsafe fn build_app_icon(size: i32) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let color_bmp = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()? };
    if bits.is_null() {
        let _ = unsafe { DeleteObject(color_bmp.into()) };
        return None;
    }
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize) };
    let sf = size as f32;
    // Generous transparent inset so the icon doesn't touch the left title bar edge or title text.
    let pad = (sf * 0.16).round();
    let box_s = sf - pad * 2.0;
    let r = box_s * 0.28;

    for y in 0..size {
        let py = y as f32 + 0.5 - pad;
        for x in 0..size {
            let px = x as f32 + 0.5 - pad;
            let cx = px.clamp(r, box_s - r);
            let cy = py.clamp(r, box_s - r);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r;
            let mask = (0.5 - d).clamp(0.0, 1.0);
            if mask <= 0.0 {
                continue;
            }
            let nx = (px / box_s).clamp(0.0, 1.0);
            let ny = (py / box_s).clamp(0.0, 1.0);
            // Crisp dark emerald gradient with bright play triangle
            let mut cr = 18.0 + nx * 16.0;
            let mut cg = 192.0 - ny * 40.0 + nx * 24.0;
            let mut cb = 114.0 + nx * 64.0;

            // Play triangle centered slightly right
            let tx = (nx - 0.36) / 0.36;
            let ty = (ny - 0.50).abs() / 0.28;
            if tx >= 0.0 && tx <= 1.0 && ty <= (1.0 - tx) {
                cr = 5.0;
                cg = 28.0;
                cb = 18.0;
            }

            let i = ((y * size + x) * 4) as usize;
            pixels[i] = (cb * mask) as u8;
            pixels[i + 1] = (cg * mask) as u8;
            pixels[i + 2] = (cr * mask) as u8;
            pixels[i + 3] = (mask * 255.0) as u8;
        }
    }

    let mask_bytes = vec![0u8; ((size + 7) / 8 * size) as usize];
    let mask_bmp = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr().cast())) };
    let ii = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let hicon = unsafe { CreateIconIndirect(&ii).ok() };
    unsafe {
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
    }
    hicon
}
