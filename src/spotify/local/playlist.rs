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

// Chromium sometimes exposes only the legacy default action and an expand
// pattern for the very same button. Pick one before acting, never retry.
pub(super) enum Press {
    Direct(IUIAutomationInvokePattern),
    Legacy(IUIAutomationLegacyIAccessiblePattern),
}
impl Press {
    pub(super) fn get(button: &IUIAutomationElement) -> Result<Self, Outcome> {
        unsafe {
            if let Ok(invoke) =
                button.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            {
                return Ok(Self::Direct(invoke));
            }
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
        (Task::Inspect, None, false) => Ok(Plan::Close(saved)),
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
        if !request.task.opens_menu() || self.menu_open()? || self.editor()?.is_some() {
            return Err(Outcome::Ambiguous);
        }
        let expand = unsafe {
            button.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
        }
        .ok();
        if !self.owned(request, button, start) {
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
            if !request.gate.current(request.id) {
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
            Press::get(&editor.cancel)?.send()?;
            return Ok(Outcome::Observed(saved));
        }
        let before = self.other_checks(&editor)?;
        let no_notice = matches!(self.notice(), Ok(None));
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
            let sent = action.send().is_ok();
            return Ok(probe_change(
                self,
                request,
                Some(initial),
                sent && no_notice,
            ));
        }
        Err(Outcome::Unconfirmed)
    }
}
impl Editor {
    fn state(&self) -> Result<(bool, IUIAutomationTogglePattern), Outcome> {
        unsafe {
            let pattern = self
                .liked
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?;
            let state = pattern.CurrentToggleState()?;
            if state != ToggleState_On && state != ToggleState_Off {
                return Err(Outcome::Ambiguous);
            }
            let value = state == ToggleState_On;
            Ok((value, pattern))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
            for task in [
                Task::Read,
                Task::BeforeKey,
                Task::Inspect,
                Task::Set(true),
                Task::Set(false),
            ] {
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
