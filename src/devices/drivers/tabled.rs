//! Native Rust execution engine for Battery Hub's 531 declarative table entries.
use super::{
    DriverOutcome, DriverState,
    table_data::{
        ChannelRule, DEVICES, PathMatch, ProductMatch, Step, StepReq, StepVia, TableEntry,
        UsageRule,
    },
    table_parsers::{DynReqOut, StepCtx, StepPart, build_dyn_req, run_parser},
};
use crate::devices::catalog::{Channel, HidError, HidHandle, LogicalDevice};
use std::{
    collections::HashSet,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

const WAKE_COOLDOWN: Duration = Duration::from_secs(5 * 60);

pub fn is_candidate_vid(vid: u16) -> bool {
    static VIDS: OnceLock<HashSet<u16>> = OnceLock::new();
    VIDS.get_or_init(|| {
        let mut set = HashSet::new();
        for e in DEVICES {
            set.insert(e.vid);
        }
        set
    })
    .contains(&vid)
}

pub fn matches_product(rule: ProductMatch, product: &str) -> bool {
    let low = product.trim().to_ascii_lowercase();
    match rule {
        ProductMatch::Any => true,
        ProductMatch::Contains(needle) => low.contains(needle),
        ProductMatch::Exact(want) => low == want,
        ProductMatch::Rsq20055 => low.contains("rsq 20055") || low.contains("rsq_20055"),
        ProductMatch::F108Pro => {
            let compact: String = low.chars().filter(|c| !c.is_whitespace()).collect();
            compact.contains("f108pro")
        }
        ProductMatch::Mini60He => {
            let compact: String = low.chars().filter(|c| !c.is_whitespace()).collect();
            compact.contains("mini60he")
        }
        ProductMatch::Vgs9Pro => {
            for w in low.split(|c: char| !c.is_ascii_alphanumeric()) {
                if matches!(w, "v9pro" | "g9pro" | "s9pro") {
                    return true;
                }
            }
            let tokens: Vec<&str> = low
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            tokens
                .windows(2)
                .any(|w| matches!(w[0], "v9" | "g9" | "s9") && w[1] == "pro")
        }
    }
}

fn matches_path(rule: PathMatch, path_str: &str) -> bool {
    let low = path_str.to_ascii_lowercase();
    match rule {
        PathMatch::Any => true,
        PathMatch::Contains(sub) => low.contains(sub),
        PathMatch::Mi03Col02To09 => {
            if let Some(i) = low.find("mi_03&col0")
                && let Some(b) = low.as_bytes().get(i + 10)
            {
                (b'2'..=b'9').contains(b)
            } else {
                false
            }
        }
    }
}

fn fits_rule(rule: &ChannelRule, c: &Channel) -> bool {
    if let Some(page) = rule.page
        && c.page != page
    {
        return false;
    }
    match rule.usage {
        UsageRule::Any => {}
        UsageRule::Zero => {
            if c.usage != 0 {
                return false;
            }
        }
        UsageRule::Exact(u) => {
            if c.usage != u {
                return false;
            }
        }
    }
    if let Some(iface) = rule.interface
        && c.interface != Some(iface)
    {
        return false;
    }
    matches_path(rule.path, &c.path_str)
}

pub fn find_entry(dev: &LogicalDevice) -> Option<&'static TableEntry> {
    DEVICES.iter().find(|e| {
        e.vid == dev.vid
            && e.pids.contains(&dev.pid)
            && matches_product(e.product_match, dev.display_product())
    })
}

pub fn channels_for<'a>(dev: &'a LogicalDevice, entry: &TableEntry) -> Vec<&'a Channel> {
    if entry.any_vendor_pages {
        return dev
            .channels
            .iter()
            .filter(|c| c.page == 0x00ff || c.page >= 0xff00)
            .collect();
    }
    if entry.channels.is_empty() {
        return dev.channels.iter().filter(|c| c.page >= 0xff00).collect();
    }
    let mut found: Vec<&'a Channel> = Vec::new();
    for rule in entry.channels {
        for c in &dev.channels {
            if fits_rule(rule, c) && !found.iter().any(|x| x.path == c.path) {
                found.push(c);
            }
        }
    }
    found
}

pub fn matches(dev: &LogicalDevice) -> bool {
    find_entry(dev).is_some_and(|e| !channels_for(dev, e).is_empty())
}

enum StepExecErr {
    Offline,
    NoLevel,
    Timeout,
    Refused,
    Waiting,
    Other,
}

fn run_step(
    channel: &Channel,
    step: &Step,
    pid: u16,
    ctx: &mut StepCtx,
    state: &mut DriverState,
) -> Result<StepPart, StepExecErr> {
    let req_bytes: Option<Vec<u8>> = match step.req {
        StepReq::None => None,
        StepReq::Static(b) => Some(b.to_vec()),
        StepReq::Dynamic(d) => match build_dyn_req(d, ctx) {
            DynReqOut::Skip => return Ok(StepPart::Ack),
            DynReqOut::Offline => return Err(StepExecErr::Offline),
            DynReqOut::Bytes(v) => Some(v),
        },
    };
    let timeout_ms = u32::from(step.timeout_ms).clamp(250, 2200);
    let again_ms = (step.again_ms > 0).then_some(u32::from(step.again_ms));

    match step.via {
        StepVia::NoReply { wait_ms } => {
            if let Some(req) = &req_bytes {
                let h = HidHandle::open_rw(channel).map_err(|_| StepExecErr::Refused)?;
                h.write_report(req, 250).map_err(map_hid_err)?;
                thread::sleep(Duration::from_millis(u64::from(wait_ms.min(250))));
            }
            Ok(StepPart::Ack)
        }
        StepVia::Listen => {
            let h = state
                .listeners
                .acquire_rw_or_ro(channel)
                .map_err(map_hid_err)?;
            let mut latest: Option<StepPart> = None;
            for frame in h.drain_queued() {
                match run_parser(step.parser, &frame, pid, ctx) {
                    StepPart::Skip => {}
                    part => latest = Some(part),
                }
            }
            if let Some(part) = latest {
                return Ok(part);
            }
            let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms.min(1800)));
            while Instant::now() < deadline {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 100) as u32;
                match h.read_report(rem) {
                    Ok(frame) if !frame.is_empty() => {
                        let part = run_parser(step.parser, &frame, pid, ctx);
                        if part != StepPart::Skip {
                            return Ok(part);
                        }
                    }
                    Ok(_) | Err(HidError::Timeout) => continue,
                    Err(_) => {
                        state.listeners.drop_path(&channel.path);
                        return Err(StepExecErr::Other);
                    }
                }
            }
            Err(StepExecErr::Waiting)
        }
        StepVia::Feature {
            report_id,
            length,
            wait_ms,
            tries,
        } => {
            let h = HidHandle::open_feature(channel).map_err(map_hid_err)?;
            if let Some(req) = &req_bytes {
                h.set_feature(req, 250).map_err(map_hid_err)?;
            }
            let desired = usize::from(length).max(65);
            let wait = Duration::from_millis(u64::from(wait_ms.min(250)));
            let attempts = tries.clamp(1, 12);
            for _ in 0..attempts {
                if !wait.is_zero() {
                    thread::sleep(wait);
                }
                let frame = match h.get_feature(report_id, desired, 250) {
                    Ok(f) => f,
                    Err(e) => return Err(map_hid_err(e)),
                };
                let part = run_parser(step.parser, &frame, pid, ctx);
                if part != StepPart::Skip {
                    return Ok(part);
                }
            }
            Err(StepExecErr::Timeout)
        }
        StepVia::FeatureInput => {
            let h = HidHandle::open_rw(channel).map_err(map_hid_err)?;
            let _ = h.drain_queued();
            if let Some(req) = &req_bytes {
                h.set_feature(req, 250).map_err(map_hid_err)?;
            }
            let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
            while Instant::now() < deadline {
                let rem = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 100) as u32;
                match h.read_report(rem) {
                    Ok(frame) if !frame.is_empty() => {
                        let part = run_parser(step.parser, &frame, pid, ctx);
                        if part != StepPart::Skip {
                            return Ok(part);
                        }
                    }
                    Ok(_) | Err(HidError::Timeout) => continue,
                    Err(e) => return Err(map_hid_err(e)),
                }
            }
            Err(StepExecErr::Timeout)
        }
        StepVia::Exchange => {
            let Some(req) = req_bytes else {
                return Ok(StepPart::Ack);
            };
            let h = HidHandle::open_rw(channel).map_err(map_hid_err)?;
            if !step.report_ids.is_empty() {
                let mut ids = Vec::with_capacity(step.report_ids.len());
                if let Some(&known) = state.taken_report_id.get(&channel.path) {
                    ids.push(known);
                }
                for &id in step.report_ids {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                let mut last_err = StepExecErr::Refused;
                for rid in ids {
                    let mut patched = req.clone();
                    if !patched.is_empty() {
                        patched[0] = rid;
                    }
                    match h.exchange(&patched, timeout_ms, again_ms, |f| {
                        let p = run_parser(step.parser, f, pid, ctx);
                        (p != StepPart::Skip).then_some(p)
                    }) {
                        Ok(part) => {
                            state.taken_report_id.insert(channel.path.clone(), rid);
                            return Ok(part);
                        }
                        Err(e) if e.is_refused() => {
                            last_err = StepExecErr::Refused;
                            continue;
                        }
                        Err(e) => {
                            state.taken_report_id.insert(channel.path.clone(), rid);
                            return Err(map_hid_err(e));
                        }
                    }
                }
                return Err(last_err);
            }
            h.exchange(&req, timeout_ms, again_ms, |f| {
                let p = run_parser(step.parser, f, pid, ctx);
                (p != StepPart::Skip).then_some(p)
            })
            .map_err(map_hid_err)
        }
    }
}

fn map_hid_err(e: HidError) -> StepExecErr {
    match e {
        HidError::Timeout => StepExecErr::Timeout,
        HidError::Refused => StepExecErr::Refused,
        _ => StepExecErr::Other,
    }
}

fn run_steps(
    channel: &Channel,
    steps: &[Step],
    pid: u16,
    state: &mut DriverState,
) -> Result<DriverOutcome, StepExecErr> {
    let mut ctx = StepCtx::default();
    for step in steps {
        let part = match run_step(channel, step, pid, &mut ctx, state) {
            Ok(p) => p,
            Err(StepExecErr::Timeout) if step.silent_is_off => return Err(StepExecErr::Offline),
            Err(_) if step.optional => continue,
            Err(e) => return Err(e),
        };
        match part {
            StepPart::Skip | StepPart::Ack => {}
            StepPart::NoLevel => return Err(StepExecErr::NoLevel),
            StepPart::Offline => {
                if step.optional && ctx.capacity.is_some() {
                    continue;
                }
                return Err(StepExecErr::Offline);
            }
            StepPart::Reading {
                capacity,
                charging,
                mv,
            } => {
                if let Some(c) = capacity {
                    ctx.capacity = Some(c);
                }
                if let Some(ch) = charging {
                    ctx.charging = Some(ch);
                }
                if let Some(v) = mv {
                    ctx.mv = Some(v);
                }
            }
        }
    }
    if let Some(percent) = ctx.capacity {
        Ok(DriverOutcome::Live {
            percent: percent.min(100),
            charging: ctx.charging.unwrap_or(false),
            mv: ctx.mv,
            model: None,
        })
    } else {
        Err(StepExecErr::Waiting)
    }
}

fn read_channel(
    channel: &Channel,
    entry: &TableEntry,
    pid: u16,
    state: &mut DriverState,
) -> Result<DriverOutcome, StepExecErr> {
    if let Some((page, steps)) = entry.steps_on
        && channel.page == page
    {
        return run_steps(channel, steps, pid, state);
    }
    match run_steps(channel, entry.steps, pid, state) {
        Ok(r) => Ok(r),
        Err(e) => {
            let can_fallback = !entry.fallback_steps.is_empty()
                && (matches!(e, StepExecErr::Timeout)
                    || (entry.fallback_on_refusal && matches!(e, StepExecErr::Refused)));
            if can_fallback {
                run_steps(channel, entry.fallback_steps, pid, state)
            } else {
                Err(e)
            }
        }
    }
}

fn try_wake(dev: &LogicalDevice, entry: &TableEntry, state: &mut DriverState) -> bool {
    let Some(wake) = entry.wake else {
        return false;
    };
    let Some(ch) = dev.channels.iter().find(|c| fits_rule(&wake.channel, c)) else {
        return false;
    };
    if state
        .last_wake
        .get(&ch.path)
        .is_some_and(|at| at.elapsed() < WAKE_COOLDOWN)
    {
        return false;
    }
    state.last_wake.insert(ch.path.clone(), Instant::now());
    let Ok(h) = HidHandle::open_rw(ch) else {
        return false;
    };
    if h.write_report(wake.req, 200).is_err() {
        return false;
    }
    thread::sleep(Duration::from_millis(u64::from(wake.wait_ms.min(250))));
    true
}

pub fn read(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(entry) = find_entry(dev) else {
        return DriverOutcome::Unsupported;
    };
    let channels = channels_for(dev, entry);
    if channels.is_empty() {
        return DriverOutcome::Unsupported;
    }
    let mut saw_timeout = false;
    let mut saw_waiting = false;
    for attempt in 0..2 {
        let mut definite_stop = false;
        for ch in &channels {
            match read_channel(ch, entry, dev.pid, state) {
                Ok(mut out) => {
                    if let DriverOutcome::Live { ref mut model, .. } = out
                        && model.is_none()
                    {
                        *model = Some(entry.name.trim_end_matches(" (cable)").to_owned());
                    }
                    return out;
                }
                Err(StepExecErr::Offline) => return DriverOutcome::Offline,
                Err(StepExecErr::NoLevel) => {
                    definite_stop = true;
                    break;
                }
                Err(StepExecErr::Timeout) => saw_timeout = true,
                Err(StepExecErr::Waiting) => saw_waiting = true,
                Err(StepExecErr::Refused | StepExecErr::Other) => {}
            }
        }
        if attempt > 0 || definite_stop || !saw_timeout || !try_wake(dev, entry, state) {
            break;
        }
    }
    if saw_waiting {
        DriverOutcome::Waiting
    } else if saw_timeout && !entry.wired {
        DriverOutcome::Offline
    } else {
        DriverOutcome::Error
    }
}
