//! Fetch at most one small icon per local executable while enumerating render sessions.
//! Never launch an executable or ask the shell to load a file association/thumbnail handler.
use std::{cell::OnceCell, collections::HashMap, ptr::null_mut, sync::Arc};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICConvertBitmapSource,
    },
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::WindowsAndMessaging::HICON,
};
use windows_sys::Win32::{
    Storage::FileSystem::GetDriveTypeW,
    UI::{Shell::ExtractIconExW, WindowsAndMessaging::DestroyIcon},
};

// The session snapshot may cross threads. Only immutable BGRA pixels leave the MTA.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Icon {
    pub side: u32,
    pub pixels: Arc<[u8]>,
}
impl std::fmt::Debug for Icon {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Icon").field("side", &self.side).finish()
    }
}
struct Handle(HICON);
impl Drop for Handle {
    fn drop(&mut self) {
        // This is a private HICON from ExtractIconExW, not a shared system handle.
        unsafe {
            DestroyIcon(self.0.0);
        }
    }
}

fn drive(path: &str) -> Option<[u16; 4]> {
    let [letter, b':', b'\\', ..] = path.as_bytes() else {
        return None;
    };
    if !letter.is_ascii_alphabetic()
        || path.encode_utf16().count() >= 260
        || path[3..].contains([':', '/', '\0'])
        || path[3..].split('\\').any(|p| matches!(p, "." | ".." | ""))
        || !std::path::Path::new(path)
            .extension()?
            .eq_ignore_ascii_case("exe")
    {
        return None;
    }
    Some([u16::from(*letter), 58, 92, 0])
}

pub(super) type IconCache = HashMap<String, Option<Icon>>;

pub(super) struct Icons<'a> {
    seen: &'a mut IconCache,
    previous: IconCache,
    factory: OnceCell<Option<IWICImagingFactory>>,
}
impl<'a> Icons<'a> {
    pub fn new(seen: &'a mut IconCache) -> Self {
        // Transfer only this pass's live executable paths back to the owner.
        // A removed app, a lost render device or a closed panel frees its cache.
        let previous = std::mem::take(seen);
        Self {
            seen,
            previous,
            factory: OnceCell::new(),
        }
    }
    pub fn get(&mut self, path: &str) -> Option<Icon> {
        let root = drive(path)?;
        // DRIVE_FIXED = 3. Exclude network, removable and inaccessible roots.
        if !self.seen.contains_key(path) && unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
            return None;
        }
        self.lookup(path, |icons| icons.read(path))
    }
    fn lookup(&mut self, path: &str, load: impl FnOnce(&Self) -> Option<Icon>) -> Option<Icon> {
        if let Some(icon) = self.seen.get(path) {
            return icon.clone();
        }
        if self.seen.len() >= 24 {
            return None;
        }
        // A failed conversion is shared only within one enumeration. Retry
        // after the next session change without scheduling a timer.
        if let Some((key, Some(icon))) = self.previous.remove_entry(path) {
            self.seen.insert(key, Some(icon.clone()));
            return Some(icon);
        }
        let icon = load(self);
        self.seen.insert(path.to_owned(), icon.clone());
        icon
    }
    fn read(&self, path: &str) -> Option<Icon> {
        // Called only during a full rebind on a COM-initialized WASAPI thread.
        let factory = self
            .factory
            .get_or_init(|| unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
            })
            .as_ref()?;
        let path = crate::storage::wide(path);
        let mut raw = null_mut();
        // Extract at index 0 from this specific process image. Always destroy its HICON,
        // including on a failed format conversion. No disk cache or file handles survive.
        unsafe {
            let count = ExtractIconExW(path.as_ptr(), 0, &mut raw, null_mut(), 1);
            if raw.is_null() {
                return None;
            }
            let handle = Handle(HICON(raw));
            if count != 1 {
                return None;
            }
            let bitmap = factory.CreateBitmapFromHICON(handle.0).ok()?;
            let src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap).ok()?;
            let (mut width, mut height) = (0, 0);
            src.GetSize(&mut width, &mut height).ok()?;
            if !(1..=64).contains(&width) || width != height {
                return None;
            }
            let mut pixels = Arc::<[u8]>::from(vec![0u8; (4 * width * height) as usize]);
            src.CopyPixels(std::ptr::null(), width * 4, Arc::get_mut(&mut pixels)?)
                .ok()?;
            pixels.chunks_exact(4).any(|p| p[3] > 0).then_some(Icon {
                side: width,
                pixels,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refreshing_sessions_reuses_live_pixels_and_drops_departed_apps() {
        let current = r"C:\Demo\current.exe";
        let left = r"C:\Demo\left.exe";
        let pixels: Arc<[u8]> = [4, 5, 6, 255].into();
        let icon = Icon {
            side: 1,
            pixels: pixels.clone(),
        };
        let mut cache = IconCache::default();
        {
            let mut first = Icons::new(&mut cache);
            assert!(first.lookup(current, |_| Some(icon.clone())).is_some());
            assert!(first.lookup(left, |_| Some(icon.clone())).is_some());
        }
        {
            let mut next = Icons::new(&mut cache);
            let reused = next.lookup(current, |_| None).expect("still running");
            assert!(Arc::ptr_eq(&pixels, &reused.pixels));
        }
        assert_eq!(cache.len(), 1);
        assert!(!cache.contains_key(left));
        drop(Icons::new(&mut cache));
        assert!(cache.is_empty());
    }

    #[test]
    fn unavailable_icons_retry_once_at_the_next_session_refresh() {
        let path = r"C:\Demo\retry.exe";
        let mut cache = IconCache::default();
        let mut first = Icons::new(&mut cache);
        assert!(first.lookup(path, |_| None).is_none());
        assert!(first.lookup(path, |_| panic!("duplicate read")).is_none());
        let mut next = Icons::new(&mut cache);
        assert!(
            next.lookup(path, |_| Some(Icon {
                side: 1,
                pixels: [0, 0, 0, 255].into()
            }))
            .is_some()
        );
    }

    #[test]
    fn only_a_plain_absolute_executable_can_supply_an_icon() {
        for name in [
            r"\\server\apps\demo.exe",
            r"\\?\C:\Demo.exe",
            r"C:demo.exe",
            r"C:\test.cmd",
            r"D:\file:stream.exe",
            r"c:\foo\..\x.exe",
            r"E:\.exe",
            r"A:/test.exe",
            "D:\\bad\0name.exe",
            r"Some.exe",
            "",
            r"ab:\test.exe",
        ] {
            assert!(drive(name).is_none(), "{name:?}");
        }
        assert_eq!(drive(r"c:\Program Files\Звук.EXE"), Some([99, 58, 92, 0]));
    }

    #[test]
    #[ignore = "read-only check of Windows Explorer icon conversion and cache lifetime"]
    fn native_icon_pixels_are_bounded_and_shared() {
        std::thread::spawn(|| unsafe {
            use windows::Win32::System::Com::{
                COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
            };
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("explorer.exe");
            let path = exe.to_str().unwrap();
            let mut cache = IconCache::default();
            let mut atlas = Icons::new(&mut cache);
            let one = atlas.get(path).unwrap();
            let two = atlas.get(path).unwrap();
            assert!(std::sync::Arc::ptr_eq(&one.pixels, &two.pixels));
            assert_eq!(atlas.seen.len(), 1);
            assert!(one.side > 0 && one.side <= 64);
            assert_eq!(one.pixels.len(), (one.side * one.side * 4) as usize);
            assert!(one.pixels.chunks_exact(4).any(|p| p[3] > 0));
            assert!(
                one.pixels
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|v| *v <= p[3]))
            );
            drop(atlas);
            CoUninitialize();
        })
        .join()
        .unwrap();
    }
}
