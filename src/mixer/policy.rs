//! Windows has a public endpoint enumerator but no documented default-output
//! setter. Isolate the opt-in IPolicyConfig ABI. No registration, settings file,
//! service or persistent interface. The UI also offers the Windows Sound page.
use std::ffi::c_void;
use windows::Win32::{
    Media::Audio::{ERole, eMultimedia},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows_core::{GUID, HRESULT, IUnknown_Vtbl, Interface, PCWSTR};

const CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
windows_core::imp::define_interface!(
    IPolicyConfig,
    PolicyMethods,
    0xf8679f50_850a_41cf_9c72_430f290290c8
);

#[repr(C)]
pub struct PolicyMethods {
    base: IUnknown_Vtbl,
    // The F8679F50 version has ten format, period, share and property
    // methods between IUnknown and SetDefaultEndpoint. Never call them.
    unused: [usize; 10],
    set_default: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}
fn connect() -> Option<IPolicyConfig> {
    // Called on the mixer MTA only. Query the exact IID, never assume a Vista vtable.
    unsafe { CoCreateInstance(&CLIENT, None, CLSCTX_INPROC_SERVER) }.ok()
}
#[cfg(test)]
pub(super) fn available() -> bool {
    connect().is_some()
}

/// One deliberate playback request. Never set eCommunications or touch capture.
pub(super) fn select(key: &str) -> Option<bool> {
    let policy = connect()?;
    let id = crate::storage::wide(key);
    // SAFETY: the retained policy owns its vtable. The endpoint key comes
    // directly from IMMDevice::GetId and stays NUL-terminated during the call.
    let hr =
        unsafe { (policy.vtable().set_default)(policy.as_raw(), PCWSTR(id.as_ptr()), eMultimedia) };
    Some(hr.is_ok())
}
