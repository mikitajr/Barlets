//! Windows GPU Engine, PerfLib v2. Read the raw 100 ns counter directly:
//! PDH's process-wide tables cost several MiB even for a single wildcard query.
//! Keep only two bounded, adjacent snapshots. No names or history leave the meter.
use super::super::{STALE, percent};
use std::{
    mem::{offset_of, size_of},
    ptr,
    time::Instant,
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_NOT_ENOUGH_MEMORY, HANDLE},
        System::Performance::*,
    },
    core::GUID,
};

// PERF_REG_COUNTERSET_STRUCT for "GPU Engine". ID 2 is Utilization Percentage,
// PERF_100NSEC_TIMER. This identifier is independent of the display language.
const ENGINE: GUID = GUID::from_u128(0x978c167d_4764_4d9c_9824_14747351dc81);
const MAX_ITEMS: usize = 4096;
const MAX_BYTES: usize = 768 * 1024;
#[repr(C, align(8))]
#[derive(Default)]
struct Wildcard {
    id: PERF_COUNTER_IDENTIFIER,
    name: [u16; 4],
}

pub(super) struct Gpu {
    query: HANDLE,
    buffer: Vec<u64>,
    previous: Vec<Counter>,
    current: Vec<Counter>,
    stamp: Option<(Instant, u64)>,
}

impl Gpu {
    pub(super) fn open() -> Option<Self> {
        let mut query = ptr::null_mut();
        // SAFETY: null machine selects only local data. Drop owns the query.
        if unsafe { PerfOpenQueryHandle(ptr::null(), &mut query) } != 0 {
            return None;
        }
        let gpu = Self {
            query,
            buffer: Vec::new(),
            previous: Vec::new(),
            current: Vec::new(),
            stamp: None,
        };
        let mut spec = Wildcard {
            id: PERF_COUNTER_IDENTIFIER {
                CounterSetGuid: ENGINE,
                CounterId: 2,
                InstanceId: u32::MAX,
                Size: size_of::<Wildcard>() as u32,
                ..Default::default()
            },
            name: [b'*' as u16, 0, 0, 0],
        };
        // SAFETY: a PERF_COUNTER_IDENTIFIER followed by a terminated wildcard
        // and padding. Pass the address of the entire allocation to PerfLib.
        let rc =
            unsafe { PerfAddCounters(query, (&raw mut spec).cast(), size_of::<Wildcard>() as u32) };
        (rc == 0 && spec.id.Status == 0).then_some(gpu)
    }

    pub(super) fn sample(&mut self) -> Option<u16> {
        let now = Instant::now();
        let old = self.stamp.take();
        self.current.clear();
        let raw = query(self.query, &mut self.buffer)?;
        let ticks = decode(raw, &mut self.current)?;
        self.current.sort_unstable_by_key(|row| row.key);
        let value = old.and_then(|(at, prior)| {
            let elapsed = ticks.checked_sub(prior)?;
            if now.duration_since(at) > STALE
                || elapsed == 0
                || elapsed > STALE.as_secs() * 10_000_000
            {
                return None;
            }
            busiest(&self.previous, &self.current, elapsed)
        });
        self.stamp = Some((now, ticks));
        std::mem::swap(&mut self.current, &mut self.previous);
        value
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            PerfCloseQueryHandle(self.query);
        }
    }
}

fn query(handle: HANDLE, buf: &mut Vec<u64>) -> Option<&[u8]> {
    if buf.is_empty() {
        buf.resize(12 * 1024, 0);
    }
    for _ in 0..3 {
        let capacity = buf.len() * 8;
        let mut used = 0;
        // SAFETY: the initialized allocation has 8-byte alignment and at least
        // capacity writable bytes. No reads beyond the returned byte count.
        let code = unsafe {
            PerfQueryCounterData(handle, buf.as_mut_ptr().cast(), capacity as u32, &mut used)
        };
        let used = used as usize;
        if code == 0 && used <= capacity {
            return Some(unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), used) });
        }
        if !matches!(
            code,
            ERROR_MORE_DATA | ERROR_INSUFFICIENT_BUFFER | ERROR_NOT_ENOUGH_MEMORY
        ) || used <= capacity
            || used > MAX_BYTES
        {
            return None;
        }
        // An app can open more engines between the size probe and the next read.
        buf.resize((used + 8192).min(MAX_BYTES).div_ceil(8), 0);
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Engine {
    luid: u64,
    physical: u16,
    node: u16,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Key {
    engine: Engine,
    pid: u32,
    instance: u32,
}
#[derive(Clone, Copy, Debug)]
struct Counter {
    key: Key,
    running: u64,
}

// Parse the fixed ASCII prefix of each UTF-16 counter name on the stack.
// Engine type is descriptive; physical adapter and node identify the engine.
fn key(name: &[u8], instance: u32) -> Option<Key> {
    let mut ascii = [0u8; 112];
    let mut len = 0;
    for pair in name.chunks_exact(2).take(ascii.len()) {
        if pair[1] != 0 || pair[0] == 0 {
            break;
        }
        ascii[len] = pair[0];
        len += 1;
    }
    let text = std::str::from_utf8(&ascii[..len]).ok()?;
    let (pid, tail) = text.strip_prefix("pid_")?.split_once("_luid_")?;
    let (hi, tail) = tail.split_once('_')?;
    let (lo, tail) = tail.split_once("_phys_")?;
    let (physical, tail) = tail.split_once("_eng_")?;
    let (node, _) = tail.split_once("_engtype_")?;
    let hex = |n: &str| u32::from_str_radix(n.strip_prefix("0x")?, 16).ok();
    Some(Key {
        engine: Engine {
            luid: u64::from(hex(hi)?) << 32 | u64::from(hex(lo)?),
            physical: physical.parse().ok()?,
            node: node.parse().ok()?,
        },
        pid: pid.parse().ok()?,
        instance,
    })
}

fn read32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn read64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}
fn block<'a>(data: &mut &'a [u8], size_at: usize, min: usize) -> Option<&'a [u8]> {
    let size = read32(data, size_at)? as usize;
    if size < min || !size.is_multiple_of(8) {
        return None;
    }
    let (entry, tail) = data.split_at_checked(size)?;
    *data = tail;
    Some(entry)
}
fn decode(mut data: &[u8], out: &mut Vec<Counter>) -> Option<u64> {
    let all = block(&mut data, 0, size_of::<PERF_DATA_HEADER>())?;
    if read32(all, offset_of!(PERF_DATA_HEADER, dwNumCounters))? != 1 {
        return None;
    }
    let stamp = read64(all, offset_of!(PERF_DATA_HEADER, PerfTime100NSec))?;
    let mut raw = &all[size_of::<PERF_DATA_HEADER>()..];
    let result = block(
        &mut raw,
        offset_of!(PERF_COUNTER_HEADER, dwSize),
        size_of::<PERF_COUNTER_HEADER>(),
    )?;
    if read32(result, 0)? != 0
        || read32(result, offset_of!(PERF_COUNTER_HEADER, dwType))?
            != PERF_MULTIPLE_INSTANCES as u32
    {
        return None;
    }
    let mut raw = &result[size_of::<PERF_COUNTER_HEADER>()..];
    let instances = block(&mut raw, 0, size_of::<PERF_MULTI_INSTANCES>())?;
    let count = read32(instances, offset_of!(PERF_MULTI_INSTANCES, dwInstances))? as usize;
    if count == 0 || count > MAX_ITEMS {
        return None;
    }
    let mut entries = &instances[size_of::<PERF_MULTI_INSTANCES>()..];
    out.reserve(count);
    for _ in 0..count {
        let entry = block(&mut entries, 0, size_of::<PERF_INSTANCE_HEADER>())?;
        let instance = read32(entry, offset_of!(PERF_INSTANCE_HEADER, InstanceId))?;
        let raw = block(
            &mut entries,
            offset_of!(PERF_COUNTER_DATA, dwSize),
            size_of::<PERF_COUNTER_DATA>(),
        )?;
        if read32(raw, 0)? != 8 {
            continue;
        }
        let running = read64(raw, size_of::<PERF_COUNTER_DATA>())?;
        if let Some(key) = key(&entry[size_of::<PERF_INSTANCE_HEADER>()..], instance) {
            out.push(Counter { key, running });
        }
    }
    (!out.is_empty()).then_some(stamp)
}

// Join only the same instances across adjacent reads. New, removed and
// reset counters cannot turn into a spike. Different engines run in parallel.
fn busiest(before: &[Counter], now: &[Counter], elapsed: u64) -> Option<u16> {
    let mut i = 0;
    let mut group = None;
    let (mut sum, mut max) = (0u64, 0u64);
    for row in now {
        while i < before.len() && before[i].key < row.key {
            i += 1;
        }
        let Some(old) = before.get(i) else {
            break;
        };
        if old.key != row.key {
            continue;
        }
        i += 1;
        let Some(delta) = row.running.checked_sub(old.running) else {
            continue;
        };
        if group != Some(row.key.engine) {
            group = Some(row.key.engine);
            sum = 0;
        }
        sum = sum.saturating_add(delta);
        max = max.max(sum);
    }
    group.and_then(|_| percent(max.min(elapsed), elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(pid: u32, luid: u64, physical: u16, node: u16, running: u64) -> Counter {
        Counter {
            key: Key {
                pid,
                instance: pid,
                engine: Engine {
                    luid,
                    physical,
                    node,
                },
            },
            running,
        }
    }
    fn wire(name: &str) -> Vec<u8> {
        let mut name: Vec<u8> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        name.resize(name.len().next_multiple_of(8), 0);
        let all = 48 + 16 + 8 + 8 + name.len() + 16;
        let mut frame = vec![0u8; all];
        for (i, u) in [
            (0, all),
            (4, 1),
            (16, 500),
            (52, 4),
            (56, all - 48),
            (64, all - 64),
            (68, 1),
            (72, 8 + name.len()),
            (76, 11),
            (all - 16, 8),
            (all - 12, 16),
            (all - 8, 157),
        ] {
            frame[i..i + 4].copy_from_slice(&(u as u32).to_le_bytes());
        }
        frame[80..80 + name.len()].copy_from_slice(&name);
        frame
    }

    #[test]
    fn bounded_query_decodes_engine_and_rejects_all_truncations() {
        let data = wire("pid_11_luid_0x00000000_0x000000A1_phys_0_eng_12_engtype_3D#1");
        let mut out = Vec::new();
        assert_eq!(decode(&data, &mut out), Some(500));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].key, row(11, 161, 0, 12, 157).key);
        assert_eq!(out[0].running, 157);
        for end in 0..data.len() {
            out.clear();
            assert!(decode(&data[..end], &mut out).is_none());
        }
        for i in [
            0,
            4,
            48,
            52,
            56,
            64,
            68,
            72,
            data.len() - 16,
            data.len() - 12,
        ] {
            let mut bad = data.clone();
            bad[i..i + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(decode(&bad, &mut Vec::new()).is_none());
        }
        assert!(decode(&wire("_Total"), &mut Vec::new()).is_none());
        assert_eq!(size_of::<Wildcard>(), 48);
    }

    #[test]
    fn groups_activity_by_hardware_and_ignores_churn_and_resets() {
        let a = [
            row(1, 1, 0, 2, 10),
            row(3, 1, 0, 2, 3),
            row(4, 1, 0, 2, 1),
            row(5, 1, 0, 3, 200),
            row(6, 1, 1, 2, 100),
            row(9, 2, 0, 2, 20),
        ];
        let b = [
            row(1, 1, 0, 2, 30),
            row(2, 1, 0, 2, 8945),
            row(3, 1, 0, 2, 43),
            row(5, 1, 0, 3, 210),
            row(6, 1, 1, 2, 122),
            row(9, 2, 0, 2, 15),
        ];
        assert_eq!(busiest(&a, &b, 100), Some(600));
        assert_eq!(busiest(&a, &b, 55), Some(1000));
        assert_eq!(busiest(&a, &a, 100), Some(0));
        assert_eq!(busiest(&[], &b, 100), None);
        assert_eq!(busiest(&a[5..], &b[5..], 100), None);
        let mut reused = b[0];
        reused.key.instance += 1;
        assert_eq!(busiest(&a[..1], &[reused], 100), None);
    }
}
