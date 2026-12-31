//! Some desktop clients expose a playlist editor after the first save.
//! Only a user command may open it. Never assume a playlist icon is a like.
use super::*;

const LIKED: &[&str] = &["Liked Songs", "Любимые треки"];
const CANCEL: &[&str] = &["Cancel", "Отмена", "Отменить"];
const DONE: &[&str] = &["Done", "Готово", "Сохранить"];

pub(super) fn is_playlist(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "add to playlist" | "edit playlists" | "добавить в плейлист" | "изменить плейлисты"
    )
}

pub(super) fn usable(item: &IUIAutomationElement, pid: u32) -> WinResult<bool> {
    unsafe {
        Ok(item.CurrentProcessId()? as u32 == pid
            && item.CurrentIsEnabled()?.as_bool()
            && !item.CurrentIsOffscreen()?.as_bool())
    }
}

// The Spotify playback button can advertise both legacy "press" and
// ExpandCollapse. Its legacy action can return success without doing anything.
// Choose exactly once, before dispatch. Never turn a failed press into a toggle.
fn choose_song_press<T>(
    direct: Option<T>,
    popup: Option<(ExpandCollapseState, T)>,
    legacy: impl FnOnce() -> Option<T>,
) -> Result<Option<T>, Outcome> {
    match popup {
        Some((state, expand)) if state == ExpandCollapseState_Collapsed => {
            Ok(direct.or(Some(expand)))
        }
        Some((state, _)) if state != ExpandCollapseState_LeafNode => Err(Outcome::Ambiguous),
        _ => Ok(direct.or_else(legacy)),
    }
}

pub(super) enum Press {
    Direct(IUIAutomationInvokePattern),
    Expand(IUIAutomationExpandCollapsePattern),
    Legacy(IUIAutomationLegacyIAccessiblePattern),
}
impl Press {
    fn direct(button: &IUIAutomationElement) -> Option<Self> {
        unsafe {
            button
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .ok()
                .map(Self::Direct)
        }
    }

    pub(super) fn song(button: &IUIAutomationElement) -> Result<Option<Self>, Outcome> {
        // Only a playback control with a verified song and a specific Liked
        // Songs action gets this treatment. Dialog buttons keep their own role.
        let popup = unsafe {
            match button.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                Ok(p) => Some((p.CurrentExpandCollapseState()?, Self::Expand(p))),
                Err(_) => None,
            }
        };
        choose_song_press(Self::direct(button), popup, || Self::legacy(button).ok())
    }

    pub(super) fn get(button: &IUIAutomationElement) -> Result<Self, Outcome> {
        Self::direct(button).map_or_else(|| Self::legacy(button), Ok)
    }

    fn legacy(button: &IUIAutomationElement) -> Result<Self, Outcome> {
        unsafe {
            let legacy = button.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                UIA_LegacyIAccessiblePatternId,
            )?;
            let label = legacy.CurrentDefaultAction()?.to_string();
            if !matches!(
                label.to_lowercase().as_str(),
                "press" | "click" | "нажать" | "щелкнуть" | "щёлкнуть"
            ) {
                return Err(Outcome::Unavailable);
            }
            Ok(Self::Legacy(legacy))
        }
    }
    pub(super) fn send(self) -> WinResult<()> {
        unsafe {
            match self {
                Self::Direct(i) => i.Invoke(),
                Self::Expand(e) => e.Expand(),
                Self::Legacy(l) => l.DoDefaultAction(),
            }
        }
    }
}

struct Editor {
    container: IUIAutomationElement,
    liked: IUIAutomationElement,
    cancel: IUIAutomationElement,
    done: Option<IUIAutomationElement>,
}

#[derive(Debug, PartialEq, Eq)]
enum Plan {
    Close(bool),
    Change,
    Save,
}
fn plan(
    task: Task,
    initial: Option<bool>,
    saved: bool,
    done: bool,
    others_unchanged: bool,
) -> Result<Plan, Outcome> {
    if !others_unchanged {
        return Err(Outcome::Ambiguous);
    }
    match (task, initial, done) {
        (Task::Inspect | Task::AfterKey { .. }, None, false) => Ok(Plan::Close(saved)),
        (Task::Set(desired), None, false) if desired == saved => Ok(Plan::Close(saved)),
        (Task::Set(_), None, false) => Ok(Plan::Change),
        (Task::Set(desired), Some(before), true) if saved != before && saved == desired => {
            Ok(Plan::Save)
        }
        _ => Err(Outcome::Ambiguous),
    }
}
impl Reader {
    fn same(&self, a: &IUIAutomationElement, b: &IUIAutomationElement) -> bool {
        unsafe { self.ui.CompareElements(a, b).is_ok_and(|v| v.as_bool()) }
    }
    fn named_child(
        &self,
        parent: &IUIAutomationElement,
        labels: &[&str],
        ty: UIA_CONTROLTYPE_ID,
        role: &str,
    ) -> Result<Option<IUIAutomationElement>, Outcome> {
        unsafe {
            let query = self
                .ui
                .CreateAndCondition(&self.typed(ty)?, &self.named(labels)?)?;
            let candidates = parent.FindAll(TreeScope_Descendants, &query)?;
            let count = candidates.Length()?;
            if !(0..=8).contains(&count) {
                return Err(Outcome::Ambiguous);
            }
            let mut matching = None;
            for i in 0..count {
                let item = candidates.GetElement(i)?;
                if item.CurrentAriaRole()? == role && usable(&item, self.pid)? {
                    if matching.is_some() {
                        return Err(Outcome::Ambiguous);
                    }
                    matching = Some(item);
                }
            }
            Ok(matching)
        }
    }
    fn menu_open(&self) -> Result<bool, Outcome> {
        unsafe {
            let menus = self
                .root
                .FindAll(TreeScope_Descendants, &self.typed(UIA_MenuControlTypeId)?)?;
            let n = menus.Length()?;
            if !(0..=8).contains(&n) {
                return Err(Outcome::Ambiguous);
            }
            for i in 0..n {
                if !menus.GetElement(i)?.CurrentIsOffscreen()?.as_bool() {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
    fn editor(&self) -> Result<Option<Editor>, Outcome> {
        let Some(liked) = self.named_child(
            &self.root,
            LIKED,
            UIA_CheckBoxControlTypeId,
            "menuitemcheckbox",
        )?
        else {
            return Ok(None);
        };
        unsafe {
            // The checkbox is a child of a menu within the editor form. Bind
            // both footer buttons to that form, never to the Spotify window.
            let parents = self.ui.ControlViewWalker()?;
            let mut node = liked.clone();
            let mut menu = false;
            for _ in 0..5 {
                node = parents.GetParentElement(&node)?;
                if node.CurrentProcessId()? as u32 != self.pid {
                    return Err(Outcome::Ambiguous);
                }
                let role = node.CurrentAriaRole()?;
                if role == "menu" && node.CurrentControlType()? == UIA_MenuControlTypeId {
                    menu = true;
                }
                if role == "form" && menu {
                    let Some(cancel) =
                        self.named_child(&node, CANCEL, UIA_ButtonControlTypeId, "button")?
                    else {
                        return Ok(None);
                    };
                    let done = self.named_child(&node, DONE, UIA_ButtonControlTypeId, "button")?;
                    return Ok(Some(Editor {
                        container: node,
                        liked,
                        cancel,
                        done,
                    }));
                }
            }
        }
        Err(Outcome::Ambiguous)
    }
    fn other_checks(&self, editor: &Editor) -> Result<Vec<IUIAutomationElement>, Outcome> {
        // Compare identities only. There is no reason to read playlist names.
        unsafe {
            let on = self.ui.CreatePropertyCondition(
                UIA_ToggleToggleStatePropertyId,
                &VARIANT::from(ToggleState_On.0),
            )?;
            let query = self
                .ui
                .CreateAndCondition(&on, &self.typed(UIA_CheckBoxControlTypeId)?)?;
            let list = editor.container.FindAll(TreeScope_Descendants, &query)?;
            let count = list.Length()?;
            if !(0..=64).contains(&count) {
                return Err(Outcome::Ambiguous);
            }
            let mut others = Vec::new();
            for i in 0..count {
                let entry = list.GetElement(i)?;
                if !self.same(&entry, &editor.liked) {
                    others.push(entry);
                }
            }
            Ok(others)
        }
    }

    fn owned(&self, request: &Request, button: &IUIAutomationElement, start: Instant) -> bool {
        request.gate.current(request.id)
            && self.valid()
            && matches!(self.control(&request.selection),Ok(Some(Control::Playlist(b))) if self.same(button,&b))
            && start.elapsed() < Duration::from_secs(3)
            && request.gate.current(request.id)
    }
    pub(super) fn playlist(
        &self,
        request: &Request,
        button: &IUIAutomationElement,
        start: Instant,
    ) -> Result<Outcome, Outcome> {
        if !request.task.can_open_menu() || self.menu_open()? || self.editor()?.is_some() {
            return Err(Outcome::Ambiguous);
        }
        let expand = unsafe {
            button.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
        }
        .ok();
        if !self.owned(request, button, start) || !request.task.can_open_menu() {
            return Err(Outcome::Cancelled);
        }
        if let Some(e) = &expand {
            unsafe {
                if e.CurrentExpandCollapseState()? != ExpandCollapseState_Collapsed {
                    return Err(Outcome::Ambiguous);
                }
                e.Expand()?;
            }
        } else {
            let press = Press::get(button)?;
            if !request.gate.current(request.id) || !request.task.can_open_menu() {
                return Err(Outcome::Cancelled);
            }
            press.send()?;
        }
        let mut original = None;
        for ms in [65, 110, 175, 250] {
            std::thread::sleep(Duration::from_millis(ms));
            if let Some(v) = self.editor()? {
                original = Some(v);
                break;
            }
        }
        let Some(editor) = original else {
            if let Some(e) = expand
                && self.owned(request, button, start)
            {
                unsafe {
                    let _ = e.Collapse();
                }
            }
            return Err(Outcome::Ambiguous);
        };
        // Do not touch a pre-edited popup or someone else's editor.
        let (initial, toggle) = editor.state()?;
        let action = plan(request.task, None, initial, editor.done.is_some(), true)?;
        if !self.owned(request, button, start) {
            return Err(Outcome::Cancelled);
        }
        if let Plan::Close(saved) = action {
            // Recheck the editor immediately before closing. If the user
            // changed a selection, leave their editor and changes alone.
            let clean = self.editor()?.ok_or(Outcome::Ambiguous)?;
            if !self.same(&editor.container, &clean.container)
                || !self.same(&editor.liked, &clean.liked)
                || clean.done.is_some()
                || clean.state()?.0 != saved
                || !request.gate.current(request.id)
            {
                return Err(Outcome::Ambiguous);
            }
            Press::get(&clean.cancel)?.send()?;
            return Ok(Outcome::Observed(saved));
        }
        let toggle = toggle.ok_or(Outcome::Unavailable)?;
        let before = self.other_checks(&editor)?;
        if editor.state()?.0 != initial
            || !self.owned(request, button, start)
            || self
                .named_child(&editor.container, DONE, UIA_ButtonControlTypeId, "button")?
                .is_some()
        {
            return Err(Outcome::Cancelled);
        }
        unsafe {
            toggle.Toggle().map_err(|_| Outcome::Unconfirmed)?;
        }
        // From here on a check may already have changed. Treat a timeout
        // or a dismissed editor as an uncertain result, never as a retry.
        let commit = || -> Result<Outcome, Outcome> {
            for ms in [70, 115, 175, 230] {
                std::thread::sleep(Duration::from_millis(ms));
                let Some(changed) = self.editor()? else {
                    continue;
                };
                if !self.same(&editor.container, &changed.container) {
                    return Err(Outcome::Unconfirmed);
                }
                let Some(done) = &changed.done else { continue };
                let after = self.other_checks(&changed)?;
                let same = before.len() == after.len()
                    && before.iter().zip(&after).all(|(a, b)| self.same(a, b));
                let saved = changed.state()?.0;
                if plan(request.task, Some(initial), saved, true, same) != Ok(Plan::Save) {
                    return Err(Outcome::Unconfirmed);
                }
                let action = Press::get(done)?;
                if !self.owned(request, button, start)
                    || changed.state()?.0 != saved
                    || !usable(done, self.pid)?
                    || !request.gate.current(request.id)
                {
                    return Err(Outcome::Unconfirmed);
                }
                let _ = action.send();
                return Ok(probe_change(self, request, Some(initial)));
            }
            Err(Outcome::Unconfirmed)
        };
        commit().map_err(|_| Outcome::Unconfirmed)
    }
}

fn legacy_checked(role: u32, state: u32) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{
        STATE_SYSTEM_BUSY, STATE_SYSTEM_CHECKED, STATE_SYSTEM_MIXED,
    };
    (role == ROLE_SYSTEM_CHECKBUTTON && state & (STATE_SYSTEM_MIXED | STATE_SYSTEM_BUSY) == 0)
        .then_some(state & STATE_SYSTEM_CHECKED != 0)
}
// UIA exposes the ARIA attributes as a delimited string. Read only the
// checked field of the unique menuitemcheckbox selected by Reader::editor.
// The client has no need to accept arbitrary escaped attribute text.
fn checkbox_evidence(properties: &str, legacy: Option<bool>) -> Result<bool, Outcome> {
    if properties.len() > 2048 || properties.contains('\\') {
        return Err(Outcome::Ambiguous);
    }
    let mut checked = None;
    for field in properties.split(';').filter(|part| !part.is_empty()) {
        let (key, value) = field.split_once('=').ok_or(Outcome::Ambiguous)?;
        if key.is_empty() || key.trim() != key || value.contains('=') {
            return Err(Outcome::Ambiguous);
        }
        match key {
            "checked" if checked.is_none() => {
                checked = Some(match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err(Outcome::Ambiguous),
                });
            }
            "checked" => return Err(Outcome::Ambiguous),
            "busy" | "hidden" | "disabled" if value != "false" => return Err(Outcome::Ambiguous),
            _ => {}
        }
    }
    if let (Some(a), Some(b)) = (checked, legacy)
        && a != b
    {
        return Err(Outcome::Ambiguous);
    }
    checked.or(legacy).ok_or(Outcome::Unavailable)
}

impl Editor {
    fn state(&self) -> Result<(bool, Option<IUIAutomationTogglePattern>), Outcome> {
        unsafe {
            if !self.liked.CurrentIsEnabled()?.as_bool()
                || self.liked.CurrentIsOffscreen()?.as_bool()
            {
                return Err(Outcome::Unavailable);
            }
            if let Ok(pattern) = self
                .liked
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                let state = pattern.CurrentToggleState()?;
                if state != ToggleState_On && state != ToggleState_Off {
                    return Err(Outcome::Ambiguous);
                }
                return Ok((state == ToggleState_On, Some(pattern)));
            }
            // If TogglePattern is missing, ARIA and MSAA can still expose
            // a read-only state. Conflicting or indeterminate results fail.
            let legacy = self
                .liked
                .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                    UIA_LegacyIAccessiblePatternId,
                )
                .ok();
            let state = if let Some(provider) = legacy
                && provider.CurrentRole()? == ROLE_SYSTEM_CHECKBUTTON
            {
                Some(
                    legacy_checked(ROLE_SYSTEM_CHECKBUTTON, provider.CurrentState()?)
                        .ok_or(Outcome::Ambiguous)?,
                )
            } else {
                None
            };
            let properties = self.liked.CurrentAriaProperties().unwrap_or_default();
            let checked = checkbox_evidence(&properties.to_string(), state)?;
            Ok((checked, None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_chromium_prefers_the_collapsed_song_action_to_a_noop_legacy_click() {
        let collapsed = Some((ExpandCollapseState_Collapsed, "expand"));
        assert_eq!(
            choose_song_press(None, collapsed, || panic!("legacy must not be used")),
            Ok(Some("expand"))
        );
        assert_eq!(
            choose_song_press(Some("invoke"), collapsed, || panic!("unused")),
            Ok(Some("invoke"))
        );
        assert_eq!(
            choose_song_press(None, None, || Some("legacy")),
            Ok(Some("legacy"))
        );
        assert_eq!(choose_song_press(None, None, || None::<u8>), Ok(None));
        assert_eq!(
            choose_song_press(None, Some((ExpandCollapseState_LeafNode, 1)), || Some(2)),
            Ok(Some(2))
        );
    }

    #[test]
    fn an_open_or_unstable_editor_cannot_trigger_an_action_or_key_fallback() {
        for state in [
            ExpandCollapseState_Expanded,
            ExpandCollapseState_PartiallyExpanded,
        ] {
            for direct in [None, Some(1)] {
                assert_eq!(
                    choose_song_press(direct, Some((state, 2)), || panic!("must not press")),
                    Err(Outcome::Ambiguous)
                );
            }
        }
    }

    #[test]
    fn playlist_checkbox_can_report_explicit_aria_state_without_a_toggle_pattern() {
        for saved in [true, false] {
            let properties = format!("checked={saved};disabled=false;level=1");
            assert_eq!(checkbox_evidence(&properties, None), Ok(saved));
            assert_eq!(checkbox_evidence(&properties, Some(saved)), Ok(saved));
            assert_eq!(
                checkbox_evidence(&properties, Some(!saved)),
                Err(Outcome::Ambiguous)
            );
            assert_eq!(checkbox_evidence("", Some(saved)), Ok(saved));
            assert_eq!(checkbox_evidence("checked=true;", None), Ok(true));
        }
        for properties in [
            "",
            "pressed=true",
            "multiselectable=true",
            "selected=true",
            "available=false",
        ] {
            assert_eq!(
                checkbox_evidence(properties, None),
                Err(Outcome::Unavailable)
            );
        }
    }

    #[test]
    fn disabled_busy_mixed_or_duplicate_properties_cannot_confirm_a_save() {
        for properties in [
            "checked=true;checked=true",
            "checked=false;checked=true",
            "checked=mixed",
            "checked=1",
            "checked=TRUE",
            "checked=true;disabled=true",
            "checked=false;busy=true",
            "checked=false;hidden=true",
            r"label=property\;checked=true",
            "checked=true;malformed",
            "checked=true;=x",
        ] {
            for legacy in [None, Some(false), Some(true)] {
                assert_eq!(
                    checkbox_evidence(properties, legacy),
                    Err(Outcome::Ambiguous),
                    "{properties}"
                );
            }
        }
    }

    #[test]
    fn legacy_state_can_only_prove_a_stable_checkbox() {
        use windows::Win32::UI::WindowsAndMessaging::{
            STATE_SYSTEM_BUSY, STATE_SYSTEM_CHECKED, STATE_SYSTEM_MIXED,
        };
        assert_eq!(legacy_checked(ROLE_SYSTEM_CHECKBUTTON, 0), Some(false));
        assert_eq!(
            legacy_checked(ROLE_SYSTEM_CHECKBUTTON, STATE_SYSTEM_CHECKED),
            Some(true)
        );
        assert_eq!(
            legacy_checked(ROLE_SYSTEM_PUSHBUTTON, STATE_SYSTEM_CHECKED),
            None
        );
        for state in [STATE_SYSTEM_MIXED, STATE_SYSTEM_BUSY] {
            assert_eq!(legacy_checked(ROLE_SYSTEM_CHECKBUTTON, state), None);
            assert_eq!(
                legacy_checked(ROLE_SYSTEM_CHECKBUTTON, state | STATE_SYSTEM_CHECKED),
                None
            );
        }
    }
    #[test]
    fn after_a_spotify_key_verification_never_edits_or_commits_a_playlist() {
        for before in [None, Some(true), Some(false)] {
            let task = Task::AfterKey { before, window: 7 };
            for current in [true, false] {
                assert_eq!(
                    plan(task, None, current, false, true),
                    Ok(Plan::Close(current))
                );
                assert!(plan(task, None, current, true, true).is_err());
                assert!(plan(task, None, current, false, false).is_err());
                for initial in [true, false] {
                    for done in [true, false] {
                        assert!(plan(task, Some(initial), current, done, true).is_err());
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_single_matching_change_enables_commit() {
        for before in [true, false] {
            assert_eq!(
                plan(Task::Set(before), None, before, false, true),
                Ok(Plan::Close(before))
            );
            assert_eq!(
                plan(Task::Inspect, None, before, false, true),
                Ok(Plan::Close(before))
            );
            assert_eq!(
                plan(Task::Set(!before), None, before, false, true),
                Ok(Plan::Change)
            );
            for task in [Task::Read, Task::Inspect, Task::Set(true), Task::Set(false)] {
                assert!(plan(task, None, before, true, true).is_err());
                for done in [true, false] {
                    for clean in [true, false] {
                        for current in [true, false] {
                            let confirmed =
                                plan(task, Some(before), current, done, clean) == Ok(Plan::Save);
                            assert_eq!(
                                confirmed,
                                done && clean && task == Task::Set(!before) && current != before
                            );
                        }
                    }
                }
            }
        }
    }
}
