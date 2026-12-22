use image::RgbaImage;
use std::{ffi::c_void, ptr::{null, null_mut}};
use windows_sys::core::BOOL;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

pub struct Desktop {
    pub origin: [i32; 2],
    pub image: RgbaImage,
    pub windows: Vec<[i32; 4]>,
}

impl Desktop {
    pub fn grab() -> Result<Self, &'static str> {
        unsafe {
            let origin = [GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)];
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            if w <= 0 || h <= 0 || w as u64 * h as u64 > 100_000_000 {
                return Err("Không đọc được kích thước màn hình.");
            }
            let dc = GetDC(null_mut());
            if dc.is_null() { return Err("Không mở được màn hình."); }
            let mem = CreateCompatibleDC(dc);
            if mem.is_null() {
                ReleaseDC(null_mut(), dc);
                return Err("Không tạo được bộ đệm chụp.");
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut pixels: *mut c_void = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            let rgba = if bmp.is_null() || pixels.is_null() { None } else {
                let old = SelectObject(mem, bmp);
                let copied = BitBlt(mem, 0, 0, w, h, dc, origin[0], origin[1], SRCCOPY | CAPTUREBLT) != 0;
                GdiFlush();
                let data = copied.then(|| {
                    let mut bytes = std::slice::from_raw_parts(pixels.cast::<u8>(), w as usize * h as usize * 4).to_vec();
                    for p in bytes.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        p[3] = 255;
                    }
                    bytes
                });
                SelectObject(mem, old);
                data
            };
            if !bmp.is_null() { DeleteObject(bmp); }
            DeleteDC(mem);
            ReleaseDC(null_mut(), dc);
            let image = rgba.and_then(|p| RgbaImage::from_raw(w as u32, h as u32, p))
                .ok_or("Windows không trả về ảnh màn hình.")?;
            let mut windows = Vec::new();
            EnumWindows(Some(collect_window), (&mut windows as *mut Vec<[i32; 4]>) as LPARAM);
            Ok(Self { origin, image, windows })
        }
    }
}

unsafe extern "system" fn collect_window(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || GetWindowTextLengthW(hwnd) == 0 { return 1; }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) != 0 && r.right > r.left && r.bottom > r.top {
            (*(data as *mut Vec<[i32; 4]>)).push([r.left, r.top, r.right, r.bottom]);
        }
        1
    }
}

pub fn place_overlay(origin: [i32; 2], size: [u32; 2]) -> bool {
    let name: Vec<u16> = "WinRust Capture — Select".encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = FindWindowW(null(), name.as_ptr());
        !hwnd.is_null() && SetWindowPos(hwnd, HWND_TOPMOST, origin[0], origin[1],
            size[0] as i32, size[1] as i32, SWP_SHOWWINDOW) != 0
    }
}

pub fn root_visible(visible: bool, asynchronous: bool) {
    let title: Vec<u16> = "WinRust Capture".encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        if !hwnd.is_null() {
            let mode = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            if asynchronous { ShowWindowAsync(hwnd, mode); } else { ShowWindow(hwnd, mode); }
        }
    }
}
