//! Two-phase install. The release pointer stays on the last known working
//! version up to the exact moment that the candidate passes a live health check.
use crate::files::{Bundle, Error, Options, Result, Slot, State, Tree, Trial};
use barlets::updates::Version;

pub trait System {
    fn preflight(&self, tree: &Tree, before: Option<State>, options: Option<Options>)
    -> Result<()>;
    fn stop(&mut self, tree: &Tree, expected: Option<Slot>) -> Result<bool>;
    fn start(&mut self, tree: &Tree, slot: Slot) -> Result<()>;
    fn configure(&mut self, tree: &Tree, before: Option<State>, after: Option<State>)
    -> Result<()>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Interactive {
        options: Options,
        shown: Option<Slot>,
        reports: bool,
    },
    Update(Version),
}

fn prune(tree: &Tree, trial: Trial) {
    // Failure here is harmless. Never undo a successful commit to reclaim space.
    if let Some(slot) = trial.after.previous {
        let _ = tree.retire_reports(slot);
    }
    if let Some(stale) = trial.before.and_then(|s| s.previous)
        && Some(stale) != trial.after.previous
        && stale != trial.after.active
    {
        let _ = tree.delete(stale);
    }
    let _ = tree.finish();
}
fn restore(tree: &Tree, sys: &mut impl System, t: Trial, block: bool) -> Result<()> {
    let mut before = t.before;
    if let Some(old) = before.as_mut() {
        if block && old.active.version < t.after.active.version {
            old.blocked = Some(t.after.active.version);
        }
        tree.replace_entry_points(old.active)?;
        tree.record(old)?;
    }
    sys.configure(tree, Some(t.after), before)?;
    tree.delete(t.after.active)?;
    if before.is_none() {
        tree.reset()
    } else {
        tree.finish()
    }
}
/// Called with the per-install lock held. Power loss may leave either the
/// old pointer or an atomically committed new pointer, never a partial file.
pub fn recover(tree: &Tree, sys: &mut impl System) -> Result<()> {
    let Some(t) = tree.trial()? else {
        return Ok(());
    };
    let current = tree.read()?;
    if current == Some(t.after) {
        prune(tree, t);
        return Ok(());
    }
    if current.map(|s| s.active) != t.before.map(|s| s.active) {
        return Err(Error::Recovery);
    }
    // A restart while a candidate is still alive must not delete its files.
    restore(tree, sys, t, true).map_err(|_| Error::Recovery)
}

pub fn install(
    tree: &Tree,
    sys: &mut impl System,
    payload: &Bundle<'_>,
    request: Request,
) -> Result<State> {
    let _guard = tree.lock(matches!(request, Request::Interactive { .. }))?;
    recover(tree, sys)?;
    let before = tree.read()?;
    if before.is_some_and(|s| payload.version < s.active.version) {
        return Err(Error::Older);
    }
    let (options, choice) = match request {
        Request::Interactive {
            options,
            shown,
            reports,
        } => {
            // A second wizard may already have changed the user's choice.
            if shown != before.map(|s| s.active) {
                return Err(Error::Conflict);
            }
            (options, Some(reports))
        }
        Request::Update(expected) => {
            let s = before.ok_or(Error::Conflict)?;
            if s.active.version != expected {
                return Err(Error::Conflict);
            }
            if payload.version <= expected {
                return Err(Error::Older);
            }
            if s.blocked == Some(payload.version) {
                return Err(Error::Blocked);
            }
            (s.options, None)
        }
    };
    let next = prepare(tree, sys, before, payload, options);
    let after = match next {
        Ok(state) => state,
        Err(err) => {
            if before.is_none() {
                let _ = tree.clear();
            }
            return Err(err);
        }
    };
    let trial = Trial { before, after };
    let stopped = match sys.stop(tree, after.previous) {
        Ok(stopped) => stopped,
        Err(e) => {
            tree.delete(after.active)?;
            tree.finish()?;
            if before.is_none() {
                tree.clear()?;
            }
            return Err(e);
        }
    };
    let mut started = false;
    let result = (|| -> Result<()> {
        tree.stage_reports(after, choice)?;
        tree.replace_entry_points(after.active)?;
        sys.configure(tree, before, Some(after))?;
        sys.start(tree, after.active)?;
        started = true;
        tree.record(&after)
    })();
    if let Err(e) = result {
        if started {
            sys.stop(tree, Some(after.active))
                .map_err(|_| Error::Recovery)?;
        }
        restore(tree, sys, trial, e == Error::Launch).map_err(|_| Error::Recovery)?;
        if before.is_none() {
            tree.clear()?;
        }
        if let Some(old) = before
            && stopped
        {
            sys.start(tree, old.active).map_err(|_| Error::Recovery)?;
        }
        if before.is_some() && e == Error::Launch {
            return Err(Error::RolledBack);
        }
        return Err(e);
    }
    prune(tree, trial);
    Ok(after)
}
fn prepare(
    tree: &Tree,
    sys: &impl System,
    before: Option<State>,
    payload: &Bundle<'_>,
    options: Options,
) -> Result<State> {
    sys.preflight(tree, before, Some(options))?;
    let active = tree.stage(payload)?;
    let after = State {
        schema: 1,
        active,
        previous: before.map(|s| s.active),
        options,
        blocked: None,
    };
    if let Err(e) = tree.begin(&Trial { before, after }) {
        let _ = tree.delete(active);
        return Err(e);
    }
    Ok(after)
}
pub fn uninstall(tree: &Tree, sys: &mut impl System, confirmed: Slot) -> Result<()> {
    let _guard = tree.lock(false)?;
    recover(tree, sys)?;
    let state = tree.read()?.ok_or(Error::Invalid)?;
    if state.active != confirmed {
        return Err(Error::Conflict);
    }
    sys.preflight(tree, Some(state), None)?;
    let stopped = sys.stop(tree, Some(confirmed))?;
    if let Err(e) = tree.can_uninstall(state) {
        if stopped {
            sys.start(tree, confirmed).map_err(|_| Error::Recovery)?;
        }
        return Err(e);
    }
    if let Err(e) = sys.configure(tree, Some(state), None) {
        let _ = sys.configure(tree, None, Some(state));
        if stopped {
            let _ = sys.start(tree, confirmed);
        }
        return Err(e);
    }
    if let Some(slot) = state.previous {
        tree.delete(slot)?;
    }
    tree.delete(state.active)?;
    tree.clear()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::{Temp, bundle};
    #[derive(Default)]
    struct Desktop {
        active: Option<Slot>,
        registered: Option<State>,
        failed: Option<Version>,
        conflict: bool,
        reject_shell: bool,
        launches: usize,
        stops: usize,
    }
    impl System for Desktop {
        fn preflight(&self, _: &Tree, _: Option<State>, _: Option<Options>) -> Result<()> {
            if self.conflict {
                return Err(Error::Conflict);
            }
            Ok(())
        }
        fn stop(&mut self, _: &Tree, expected: Option<Slot>) -> Result<bool> {
            if self.active.is_some() && self.active != expected {
                return Err(Error::Conflict);
            }
            self.stops += 1;
            Ok(self.active.take().is_some())
        }
        fn start(&mut self, t: &Tree, slot: Slot) -> Result<()> {
            self.launches += 1;
            t.check(slot)?;
            if self.failed == Some(slot.version) {
                return Err(Error::Launch);
            }
            self.active = Some(slot);
            Ok(())
        }
        fn configure(&mut self, _: &Tree, _: Option<State>, to: Option<State>) -> Result<()> {
            self.registered = to;
            if std::mem::take(&mut self.reject_shell) {
                return Err(Error::Shell);
            }
            Ok(())
        }
    }
    fn initial(t: &Tree, d: &mut Desktop) -> State {
        let opt = Options {
            startup: true,
            desktop: false,
        };
        install(t, d, &bundle("0.1.0"), interactive(None, opt, false)).unwrap()
    }
    fn interactive(before: Option<State>, options: Options, reports: bool) -> Request {
        Request::Interactive {
            shown: before.map(|s| s.active),
            options,
            reports,
        }
    }
    #[test]
    fn statistics_follow_the_installed_copy_across_rollback_update_and_uninstall() {
        if !barlets::usage::available() {
            return;
        }
        let tmp = Temp::new();
        let tree = &tmp.0;
        let mut d = Desktop::default();
        let package = bundle("0.1.4");
        let setup = interactive(None, Options::default(), true);
        let fresh = install(tree, &mut d, &package, setup).unwrap();
        assert!(tree.reports_enabled(fresh.active));
        let path = |slot| tree.dir(slot).join(barlets::usage::JOURNAL);
        let journal = std::fs::read(path(fresh.active)).unwrap();
        assert_eq!(install(tree, &mut d, &package, setup), Err(Error::Conflict));
        d.failed = Version::parse("0.1.5");
        assert_eq!(update(tree, &mut d, "0.1.5", fresh), Err(Error::RolledBack));
        assert_eq!(std::fs::read(path(fresh.active)).unwrap(), journal);
        d.failed = None;
        let newer = update(tree, &mut d, "0.1.6", fresh).unwrap();
        assert!(!path(fresh.active).exists());
        assert_eq!(std::fs::read(path(newer.active)).unwrap(), journal);
        let off = install(
            tree,
            &mut d,
            &bundle("0.1.6"),
            interactive(Some(newer), newer.options, false),
        )
        .unwrap();
        assert!(!tree.reports_enabled(off.active));
        assert!(!path(newer.active).exists());
        assert!(!path(off.active).exists());
        let next = update(tree, &mut d, "0.1.7", off).unwrap();
        assert!(!tree.reports_enabled(next.active));
        let opted = install(
            tree,
            &mut d,
            &bundle("0.1.7"),
            interactive(Some(next), next.options, true),
        )
        .unwrap();
        assert!(tree.reports_enabled(opted.active));
        uninstall(tree, &mut d, opted.active).unwrap();
        assert!(!tree.base.exists());
    }
    #[test]
    fn portable_legacy_and_damaged_state_never_default_on_during_updates() {
        for portable in [false, true] {
            let tmp = Temp::new();
            let tree = &tmp.0;
            let mut d = Desktop::default();
            let legacy = initial(tree, &mut d);
            if portable {
                std::fs::write(tree.base.join(".barlets"), barlets::updates::PORTABLE_OWNER)
                    .unwrap();
            }
            let updated = update(tree, &mut d, "0.1.4", legacy).unwrap();
            assert!(!tree.reports_enabled(updated.active));
            if !portable {
                std::fs::write(
                    tree.dir(updated.active).join(barlets::usage::JOURNAL),
                    b"broken",
                )
                .unwrap();
            }
            let other = update(tree, &mut d, "0.1.5", updated).unwrap();
            assert!(!tree.reports_enabled(other.active));
            assert!(
                !tree
                    .dir(other.active)
                    .join(barlets::usage::JOURNAL)
                    .exists()
            );
            uninstall(tree, &mut d, other.active).unwrap();
            assert!(!tree.base.exists());
        }
    }
    #[test]
    fn busy_legacy_helper_prevents_partial_uninstall() {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let old = install(
            tree,
            &mut d,
            &bundle("0.1.3"),
            interactive(None, Options::default(), false),
        )
        .unwrap();
        let legacy = tree.dir(old.active).join("barlets-spotify.exe");
        std::fs::write(&legacy, b"old helper").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&legacy)
            .unwrap();
        assert_eq!(uninstall(tree, &mut d, old.active), Err(Error::Busy));
        assert_eq!(tree.read().unwrap(), Some(old));
        assert_eq!(d.registered, Some(old));
        assert_eq!(d.active, Some(old.active));
        assert!(tree.program(old.active).exists());
        drop(lock);
        uninstall(tree, &mut d, old.active).unwrap();
        assert!(!tree.base.exists());
    }
    #[test]
    fn legacy_layout_upgrade_rollback_repair_and_prune_without_shipping_spotify() {
        for portable in [false, true] {
            let t = Temp::new();
            let tree = &t.0;
            let mut d = Desktop::default();
            let old = install(
                tree,
                &mut d,
                &bundle("0.1.3"),
                interactive(None, Options::default(), false),
            )
            .unwrap();
            if portable {
                std::fs::write(tree.base.join(".barlets"), barlets::updates::PORTABLE_OWNER)
                    .unwrap();
            }
            let legacy = tree.dir(old.active).join("barlets-spotify.exe");
            std::fs::write(&legacy, b"legacy helper").unwrap();
            d.failed = Version::parse("0.1.4");
            assert_eq!(update(tree, &mut d, "0.1.4", old), Err(Error::RolledBack));
            assert!(legacy.exists());
            assert_eq!(tree.read().unwrap().unwrap().active, old.active);
            d.failed = None;
            let new = install(
                tree,
                &mut d,
                &bundle("0.1.4"),
                interactive(Some(old), old.options, false),
            )
            .unwrap();
            assert!(!tree.dir(new.active).join("barlets-spotify.exe").exists());
            assert!(legacy.exists());
            let repaired = install(
                tree,
                &mut d,
                &bundle("0.1.4"),
                interactive(Some(new), new.options, false),
            )
            .unwrap();
            assert!(!tree.dir(old.active).exists());
            assert_eq!(repaired.previous, Some(new.active));
            uninstall(tree, &mut d, repaired.active).unwrap();
            assert!(!tree.base.exists());
        }
    }
    fn update(t: &Tree, d: &mut Desktop, new: &str, old: State) -> Result<State> {
        install(t, d, &bundle(new), Request::Update(old.active.version))
    }
    #[test]
    fn install_upgrade_twice_and_uninstall_only_owned_files() {
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let a = initial(tree, &mut d);
        assert!(tree.launcher().is_file() && a.previous.is_none());
        let b = update(tree, &mut d, "0.2.0", a).unwrap();
        assert_eq!(b.previous, Some(a.active));
        assert_eq!(b.options, a.options);
        assert!(tree.program(a.active).is_file());
        assert_eq!(update(tree, &mut d, "0.3.0", a), Err(Error::Conflict));
        assert_eq!(update(tree, &mut d, "0.2.0", b), Err(Error::Older));
        assert_eq!(update(tree, &mut d, "0.1.0", b), Err(Error::Older));
        let c = update(tree, &mut d, "0.3.0", b).unwrap();
        assert!(!tree.dir(a.active).exists());
        assert!(tree.program(b.active).is_file());
        assert_eq!(d.active, Some(c.active));
        assert_eq!(d.registered, Some(c));
        assert_eq!(uninstall(tree, &mut d, b.active), Err(Error::Conflict));
        uninstall(tree, &mut d, c.active).unwrap();
        assert!(d.registered.is_none() && d.active.is_none());
        assert!(!tree.base.exists());
    }
    #[test]
    fn failed_first_launch_and_partial_registration_undo_everything() {
        for shell in [true, false] {
            let tmp = Temp::new();
            let tree = &tmp.0;
            let mut d = Desktop {
                reject_shell: shell,
                failed: Some(Version::current()),
                ..Desktop::default()
            };
            let b = bundle(&Version::current().to_string());
            assert!(
                install(
                    tree,
                    &mut d,
                    &b,
                    interactive(None, Options::default(), false)
                )
                .is_err()
            );
            assert!(d.active.is_none() && d.registered.is_none());
            assert!(!tree.base.exists());
        }
    }
    #[test]
    fn rollback_restores_previous_registration_and_blocks_repeat_install() {
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let a = initial(tree, &mut d);
        d.failed = Version::parse("0.2.0");
        assert_eq!(update(tree, &mut d, "0.2.0", a), Err(Error::RolledBack));
        let stable = tree.read().unwrap().unwrap();
        assert_eq!(stable.active, a.active);
        assert_eq!(stable.blocked, d.failed);
        assert_eq!(d.active, Some(a.active));
        assert_eq!(d.registered.unwrap().active, a.active);
        let launches = d.launches;
        assert_eq!(update(tree, &mut d, "0.2.0", a), Err(Error::Blocked));
        assert_eq!(d.launches, launches);
        d.failed = None;
        let c = update(tree, &mut d, "0.2.1", stable).unwrap();
        assert_eq!(c.blocked, None);
        uninstall(tree, &mut d, c.active).unwrap();
    }
    #[test]
    fn interrupted_trial_recovers_while_committed_switch_survives() {
        for committed in [false, true] {
            let t = Temp::new();
            let tree = &t.0;
            let mut d = Desktop::default();
            let a = initial(tree, &mut d);
            let b = State {
                active: tree.stage(&bundle("0.2.0")).unwrap(),
                previous: Some(a.active),
                ..a
            };
            tree.begin(&Trial {
                before: Some(a),
                after: b,
            })
            .unwrap();
            d.registered = Some(b);
            d.active = None;
            if committed {
                tree.record(&b).unwrap();
            }
            recover(tree, &mut d).unwrap();
            assert!(tree.trial().unwrap().is_none());
            let expected = if committed { b } else { a };
            assert_eq!(tree.read().unwrap().unwrap().active, expected.active);
            assert_eq!(d.registered.unwrap().active, expected.active);
            assert_eq!(tree.dir(b.active).exists(), committed);
            uninstall(tree, &mut d, expected.active).unwrap();
        }
    }
    #[test]
    fn keep_running_version_until_files_and_shell_pass_preflight() {
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let a = initial(tree, &mut d);
        let stops = d.stops;
        let mut bad = bundle("0.2.0");
        bad.parts[2] = b"";
        assert!(install(tree, &mut d, &bad, Request::Update(a.active.version)).is_err());
        d.conflict = true;
        assert_eq!(update(tree, &mut d, "0.2.0", a), Err(Error::Conflict));
        assert_eq!(d.stops, stops);
        assert_eq!(d.active, Some(a.active));
        d.conflict = false;
        uninstall(tree, &mut d, a.active).unwrap();
    }

    #[test]
    fn recover_interrupted_first_install_without_a_second_click() {
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        {
            let _guard = tree.lock(true).unwrap();
            let partial = prepare(tree, &d, None, &bundle("0.1.0"), Options::default()).unwrap();
            d.registered = Some(partial);
            tree.replace_entry_points(partial.active).unwrap();
        }
        let installed = initial(tree, &mut d);
        assert!(tree.program(installed.active).exists());
        uninstall(tree, &mut d, installed.active).unwrap();
    }
    #[test]
    fn keep_registered_files_when_a_single_file_is_busy() {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let a = initial(tree, &mut d);
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(tree.dir(a.active).join("barlets-speed.exe"))
            .unwrap();
        assert_eq!(uninstall(tree, &mut d, a.active), Err(Error::Busy));
        assert!(tree.program(a.active).exists());
        assert_eq!(d.registered, Some(a));
        assert_eq!(d.active, Some(a.active));
        drop(lock);
        uninstall(tree, &mut d, a.active).unwrap();
    }

    #[test]
    fn cli_entry_point_survives_upgrade_and_rollback_without_changing_client_paths() {
        let t = Temp::new();
        let tree = &t.0;
        let mut d = Desktop::default();
        let a = initial(tree, &mut d);
        let link = tree.base.join("barlets-feed.exe");
        assert_eq!(std::fs::read(&link).unwrap(), b"feed");
        let mut b = bundle("0.2.0");
        b.parts[2] = b"updated feed";
        let requested = Request::Update(a.active.version);
        let state = install(tree, &mut d, &b, requested).unwrap();
        assert_eq!(std::fs::read(&link).unwrap(), b"updated feed");
        let mut broken = bundle("0.2.1");
        broken.parts[2] = b"broken";
        d.failed = Some(broken.version);
        assert_eq!(
            install(tree, &mut d, &broken, Request::Update(state.active.version)),
            Err(Error::RolledBack)
        );
        assert_eq!(std::fs::read(&link).unwrap(), b"updated feed");
        uninstall(tree, &mut d, state.active).unwrap();
        assert!(!link.exists());
    }
}
