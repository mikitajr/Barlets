//! Standard WDDM adapter performance data. On drivers without a temperature
//! reading, try an existing vendor installation only while the card is open.
use windows_sys::Wdk::Graphics::Direct3D::*;

pub(super) enum Temperature {
    Windows(Option<u16>),
    Vendor(Nvml),
}

impl Temperature {
    pub(super) fn open() -> Option<Self> {
        if let Some(value) = windows_temperature() {
            Some(Self::Windows(Some(value)))
        } else {
            Nvml::open().map(Self::Vendor)
        }
    }
    pub(super) fn sample(&mut self) -> Option<u16> {
        match self {
            Self::Windows(first) => first.take().or_else(windows_temperature),
            Self::Vendor(nv) => nv.sample(),
        }
    }
}

fn celsius(tenths: u32) -> Option<u16> {
    (1..=1500)
        .contains(&tenths)
        .then(|| ((tenths + 5) / 10) as u16)
}

fn windows_temperature() -> Option<u16> {
    let mut list = [D3DKMT_ADAPTERINFO::default(); 32];
    let mut request = D3DKMT_ENUMADAPTERS2 {
        NumAdapters: list.len() as u32,
        pAdapters: list.as_mut_ptr(),
    };
    // SAFETY: the initialized array has exactly the advertised capacity.
    if unsafe { D3DKMTEnumAdapters2(&mut request) } != 0 {
        return None;
    }
    let mut best = None;
    for adapter in list.into_iter().take(request.NumAdapters as usize) {
        let handle = Adapter(adapter.hAdapter);
        let mut count = D3DKMT_PHYSICAL_ADAPTER_COUNT::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: handle.0,
            Type: KMTQAITYPE_PHYSICALADAPTERCOUNT,
            pPrivateDriverData: (&raw mut count).cast(),
            PrivateDriverDataSize: size_of_val(&count) as u32,
        };
        // SAFETY: the type and size match the documented output structure.
        let n = if unsafe { D3DKMTQueryAdapterInfo(&mut query) } == 0 {
            count.Count.clamp(1, 16)
        } else {
            1
        };
        for index in 0..n {
            let mut data = D3DKMT_ADAPTER_PERFDATA {
                PhysicalAdapterIndex: index,
                ..Default::default()
            };
            let mut request = D3DKMT_QUERYADAPTERINFO {
                hAdapter: handle.0,
                Type: KMTQAITYPE_ADAPTERPERFDATA,
                pPrivateDriverData: (&raw mut data).cast(),
                PrivateDriverDataSize: size_of_val(&data) as u32,
            };
            // SAFETY: a read-only query on the open adapter with the
            // matching driver struct and a zero-based physical GPU index.
            if unsafe { D3DKMTQueryAdapterInfo(&mut request) } == 0 {
                best = best.max(celsius(data.Temperature));
            }
        }
    }
    best
}
struct Adapter(u32);
impl Drop for Adapter {
    fn drop(&mut self) {
        // The successful enumeration returned an open handle per adapter.
        unsafe {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 });
        }
    }
}

// Optional installed NVIDIA NVML. Read-only calls; no bundled vendor code,
// driver installation, privilege changes, registry scans or DLL path search.
use std::{ffi::c_void, ptr};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};
type Init = unsafe extern "C" fn() -> u32;
type Shutdown = unsafe extern "C" fn() -> u32;
type Count = unsafe extern "C" fn(*mut u32) -> u32;
type Device = unsafe extern "C" fn(u32, *mut *mut c_void) -> u32;
type Read = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
type ReadV = unsafe extern "C" fn(*mut c_void, *mut TemperatureV1) -> u32;
type Symbol = unsafe extern "system" fn() -> isize;
#[repr(C)]
struct TemperatureV1 {
    version: u32,
    sensor: u32,
    celsius: i32,
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
pub(super) struct Nvml {
    library: Library,
    shutdown: Shutdown,
    count: Count,
    device: Device,
    read: Option<Read>,
    read_v: Option<ReadV>,
}
impl Nvml {
    pub(super) fn open() -> Option<Self> {
        let name: Vec<_> = "nvml.dll\0".encode_utf16().collect();
        // SAFETY: explicit System32-only loader policy, never current directory/PATH.
        let raw =
            unsafe { LoadLibraryExW(name.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if raw.is_null() {
            return None;
        }
        let library = Library(raw);
        // SAFETY: each symbol has the exact signature from NVIDIA's public NVML
        // reference, and the Library guard outlives every copied function pointer.
        let (init, shutdown, count, device): (Init, Shutdown, Count, Device) = unsafe {
            (
                std::mem::transmute::<Symbol, Init>(GetProcAddress(
                    raw,
                    c"nvmlInit_v2".as_ptr().cast(),
                )?),
                std::mem::transmute::<Symbol, Shutdown>(GetProcAddress(
                    raw,
                    c"nvmlShutdown".as_ptr().cast(),
                )?),
                std::mem::transmute::<Symbol, Count>(GetProcAddress(
                    raw,
                    c"nvmlDeviceGetCount_v2".as_ptr().cast(),
                )?),
                std::mem::transmute::<Symbol, Device>(GetProcAddress(
                    raw,
                    c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast(),
                )?),
            )
        };
        // Prefer the current versioned API; retain the documented older reader
        // for existing drivers that predate nvmlDeviceGetTemperatureV.
        let read = unsafe { GetProcAddress(raw, c"nvmlDeviceGetTemperature".as_ptr().cast()) }
            .map(|symbol| unsafe { std::mem::transmute::<Symbol, Read>(symbol) });
        let read_v = unsafe { GetProcAddress(raw, c"nvmlDeviceGetTemperatureV".as_ptr().cast()) }
            .map(|symbol| unsafe { std::mem::transmute::<Symbol, ReadV>(symbol) });
        if read.is_none() && read_v.is_none() {
            return None;
        }
        if unsafe { init() } != 0 {
            return None;
        }
        Some(Self {
            library,
            shutdown,
            count,
            device,
            read,
            read_v,
        })
    }
    pub(super) fn sample(&self) -> Option<u16> {
        let mut count = 0;
        if unsafe { (self.count)(&mut count) } != 0 || count == 0 || count > 16 {
            return None;
        }
        let mut hottest = None;
        for index in 0..count {
            let mut device = ptr::null_mut();
            if unsafe { (self.device)(index, &mut device) } != 0 || device.is_null() {
                continue;
            }
            // NVML_TEMPERATURE_GPU = 0. Permission/unsupported/lost GPU is unknown.
            if let Some(celsius) = self.read_device(device) {
                hottest = Some(hottest.unwrap_or(0u16).max(celsius));
            }
        }
        hottest
    }
    fn read_device(&self, device: *mut c_void) -> Option<u16> {
        if let Some(read) = self.read_v {
            let mut value = TemperatureV1 {
                // NVML_STRUCT_VERSION(Temperature, 1).
                version: (std::mem::size_of::<TemperatureV1>() as u32) | (1 << 24),
                sensor: 0,
                celsius: 0,
            };
            if unsafe { read(device, &mut value) } == 0 && (0..=150).contains(&value.celsius) {
                return Some(value.celsius as u16);
            }
        }
        let read = self.read?;
        let mut celsius = 0;
        if unsafe { read(device, 0, &mut celsius) } == 0 && celsius <= 150 {
            Some(celsius as u16)
        } else {
            None
        }
    }
}
impl Drop for Nvml {
    fn drop(&mut self) {
        // Balance exactly one successful nvmlInit_v2 before unloading the DLL.
        unsafe {
            (self.shutdown)();
        }
        let _ = &self.library;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adapter_values_are_degrees_without_zero_sentinels() {
        assert_eq!(celsius(428), Some(43));
        assert_eq!(celsius(425), Some(43));
        assert_eq!(celsius(424), Some(42));
        assert_eq!(celsius(0), None);
        assert_eq!(celsius(u32::MAX), None);
    }
    #[test]
    fn versioned_temperature_matches_nvml_abi() {
        assert_eq!(std::mem::size_of::<TemperatureV1>(), 12);
        assert_eq!(12u32 | (1 << 24), 0x0100000c);
    }
}
