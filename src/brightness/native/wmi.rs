//! Internal-panel support through the documented root\wmi provider. No shell,
//! process, policy changes or global brightness override is involved.
use super::super::{Failure, MAX_DISPLAYS};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Ole::{SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound},
        Variant::{VARIANT, VT_ARRAY, VT_BSTR, VT_UI1},
        Wmi::{
            IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
            WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_FALSE, WbemLocator,
        },
    },
    core::{BSTR, PCWSTR, w},
};

const WAIT_MS: i32 = 1500;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // Every successful initialization, including S_FALSE, is balanced on
        // this same worker after all interfaces and variants have been dropped.
        unsafe { CoUninitialize() }
    }
}

#[derive(Clone)]
pub(super) struct Panel {
    pub instance: String,
    pub value: u8,
    levels: Vec<u8>,
    read_path: String,
    method_path: String,
}

pub(super) struct Wmi {
    services: IWbemServices,
    _apartment: Apartment,
}
impl Wmi {
    pub fn open() -> Result<Self, Failure> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| Failure::Read)?;
        let apartment = Apartment;
        let locator: IWbemLocator =
            unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| Failure::Read)?;
        let empty = BSTR::new();
        // MAX_WAIT prevents an indefinitely unavailable provider connection.
        // WMI/driver calls still cannot be forcibly interrupted safely; they
        // always stay off the UI thread, and cancellation fences future calls.
        let services = unsafe {
            locator.ConnectServer(
                &BSTR::from("ROOT\\WMI"),
                &empty,
                &empty,
                &empty,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &empty,
                None,
            )
        }
        .map_err(|_| Failure::Read)?;
        // RPC_C_AUTHN_WINNT = 10, RPC_C_AUTHZ_NONE = 0. Use the local caller's
        // existing identity; no saved or explicit credentials are requested.
        unsafe {
            CoSetProxyBlanket(
                &services,
                10,
                0,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
        }
        .map_err(|_| Failure::Read)?;
        Ok(Self {
            services,
            _apartment: apartment,
        })
    }

    fn query(
        &self,
        query: &str,
        current: &AtomicU64,
        epoch: u64,
    ) -> Result<Vec<IWbemClassObject>, Failure> {
        fence(current, epoch)?;
        let enumerator = unsafe {
            self.services.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(query),
                WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
                None,
            )
        }
        .map_err(|_| Failure::Read)?;
        let mut rows = Vec::new();
        let started = Instant::now();
        loop {
            fence(current, epoch)?;
            if started.elapsed() > Duration::from_secs(3) {
                return Err(Failure::Read);
            }
            let mut item = [None];
            let mut returned = 0;
            let result = unsafe { enumerator.Next(WAIT_MS, &mut item, &mut returned) };
            result.ok().map_err(|_| Failure::Read)?;
            if returned == 0 {
                // A timeout is a partial failure, never an empty discovery.
                return if result.0 == WBEM_S_FALSE.0 {
                    Ok(rows)
                } else {
                    Err(Failure::Read)
                };
            }
            rows.push(item[0].take().ok_or(Failure::Read)?);
            if rows.len() >= MAX_DISPLAYS {
                return Ok(rows);
            }
        }
    }

    fn object(&self, path: &str) -> Result<IWbemClassObject, Failure> {
        let mut result = None;
        unsafe {
            self.services.GetObject(
                &BSTR::from(path),
                WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
                None,
                Some(&mut result),
            )
        }
        .map_err(|_| Failure::Read)?;
        unsafe { result.ok_or(Failure::Read)?.GetResultObject(WAIT_MS) }.map_err(|_| Failure::Read)
    }

    pub fn panels(&self, current: &AtomicU64, epoch: u64) -> Result<Vec<Panel>, Failure> {
        let brightness = self.query(
            "SELECT * FROM WmiMonitorBrightness WHERE Active = TRUE",
            current,
            epoch,
        )?;
        if brightness.is_empty() {
            return Ok(Vec::new());
        }
        let methods = self.query(
            "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE",
            current,
            epoch,
        )?;
        let mut panels = Vec::new();
        for object in brightness {
            fence(current, epoch)?;
            let Some(instance) = string(&object, w!("InstanceName")) else {
                continue;
            };
            let Some(value) = number(&object, w!("CurrentBrightness"))
                .and_then(|v| u8::try_from(v).ok())
                .filter(|v| *v <= 100)
            else {
                continue;
            };
            let Some(read_path) = string(&object, w!("__PATH")) else {
                continue;
            };
            let Some(levels) = levels(&object) else {
                continue;
            };
            if !levels.contains(&value) {
                continue;
            }
            let matching: Vec<_> = methods
                .iter()
                .filter(|method| {
                    string(method, w!("InstanceName"))
                        .is_some_and(|name| name.eq_ignore_ascii_case(&instance))
                })
                .collect();
            let [method] = matching.as_slice() else {
                continue;
            };
            let Some(method_path) = string(method, w!("__PATH")) else {
                continue;
            };
            panels.push(Panel {
                instance,
                value,
                levels,
                read_path,
                method_path,
            });
        }
        Ok(panels)
    }

    pub fn write(
        &self,
        panel: &Panel,
        value: u8,
        current: &AtomicU64,
        epoch: u64,
        valid_topology: impl Fn() -> bool,
    ) -> Result<u8, Failure> {
        fence(current, epoch)?;
        let percent = nearest(&panel.levels, value).ok_or(Failure::Write)?;
        let class = self
            .object("WmiMonitorBrightnessMethods")
            .map_err(|_| Failure::Write)?;
        let mut signature = None;
        unsafe {
            class.GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut signature,
                std::ptr::null_mut(),
            )
        }
        .map_err(|_| Failure::Write)?;
        let parameters = unsafe { signature.ok_or(Failure::Write)?.SpawnInstance(0) }
            .map_err(|_| Failure::Write)?;
        // WmiSetBrightness takes uint32 seconds and a supported uint8 level.
        // A zero timeout asks for the explicit change immediately. Nothing
        // modifies ALS settings, automatic brightness, or AC/DC power policy.
        unsafe {
            parameters
                .Put(w!("Timeout"), 0, &VARIANT::from(0u32), 0)
                .map_err(|_| Failure::Write)?;
            parameters
                .Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)
                .map_err(|_| Failure::Write)?;
        }
        let mut completion = None;
        // The metadata RPCs above may have taken time. Recheck cancellation
        // immediately before the only internal-panel hardware write boundary.
        fence(current, epoch)?;
        if !valid_topology() {
            return Err(Failure::Topology);
        }
        unsafe {
            self.services.ExecMethod(
                &BSTR::from(&panel.method_path),
                &BSTR::from("WmiSetBrightness"),
                WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
                &parameters,
                None,
                Some(&mut completion),
            )
        }
        .map_err(|_| Failure::Write)?;
        let output = unsafe { completion.ok_or(Failure::Write)?.GetResultObject(WAIT_MS) }
            .map_err(|_| Failure::Write)?;
        if number(&output, w!("ReturnValue")) != Some(0) {
            return Err(Failure::Write);
        }
        fence(current, epoch)?;
        let readback = self.object(&panel.read_path)?;
        let actual = number(&readback, w!("CurrentBrightness"))
            .and_then(|value| u8::try_from(value).ok())
            .filter(|value| *value <= 100)
            .ok_or(Failure::Read)?;
        if !panel.levels.contains(&actual) {
            return Err(Failure::Read);
        }
        Ok(actual)
    }
}

fn property(object: &IWbemClassObject, key: PCWSTR) -> Option<VARIANT> {
    let mut value = VARIANT::default();
    // VARIANT's windows-rs Drop calls VariantClear, including on failure.
    unsafe { object.Get(key, 0, &mut value, None, None) }.ok()?;
    Some(value)
}
fn string(object: &IWbemClassObject, key: PCWSTR) -> Option<String> {
    let value = property(object, key)?;
    if value.vt() != VT_BSTR {
        return None;
    }
    Some(BSTR::try_from(&value).ok()?.to_string())
}
fn number(object: &IWbemClassObject, key: PCWSTR) -> Option<u32> {
    u32::try_from(&property(object, key)?).ok()
}
fn levels(object: &IWbemClassObject) -> Option<Vec<u8>> {
    let value = property(object, w!("Level"))?;
    if value.vt() != (VT_ARRAY | VT_UI1) {
        return None;
    }
    // The discriminant guarantees a SAFEARRAY(UI1). The owning VARIANT stays
    // live; SafeArrayGetElement copies one byte, without exposing driver memory.
    let array = unsafe { value.Anonymous.Anonymous.Anonymous.parray };
    if array.is_null() || unsafe { SafeArrayGetDim(array) } != 1 {
        return None;
    }
    let low = unsafe { SafeArrayGetLBound(array, 1) }.ok()?;
    let high = unsafe { SafeArrayGetUBound(array, 1) }.ok()?;
    if high < low || i64::from(high) - i64::from(low) >= 256 {
        return None;
    }
    let mut levels = Vec::new();
    for index in low..=high {
        let mut byte: u8 = 0;
        unsafe { SafeArrayGetElement(array, &index, (&raw mut byte).cast()) }.ok()?;
        if byte <= 100 {
            levels.push(byte);
        }
    }
    levels.sort_unstable();
    levels.dedup();
    (!levels.is_empty()).then_some(levels)
}
impl Panel {
    pub(super) fn same_step(&self, old: u8, new: u8) -> bool {
        nearest(&self.levels, old) == nearest(&self.levels, new)
    }
}
fn nearest(levels: &[u8], value: u8) -> Option<u8> {
    levels
        .iter()
        .copied()
        .filter(|level| *level <= 100)
        .min_by_key(|level| (level.abs_diff(value.min(100)), *level))
}
fn fence(current: &AtomicU64, epoch: u64) -> Result<(), Failure> {
    if current.load(Ordering::Acquire) == epoch {
        Ok(())
    } else {
        Err(Failure::Topology)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quantization_only_uses_advertised_levels_and_never_overshoots_a_tie() {
        assert_eq!(nearest(&[10, 30, 50, 100], 20), Some(10));
        assert_eq!(nearest(&[10, 30, 50, 100], 0), Some(10));
        assert_eq!(nearest(&[10, 30, 50, 100], 90), Some(100));
        assert_eq!(nearest(&[], 50), None);
        assert_eq!(nearest(&[150], 50), None);
    }
}
