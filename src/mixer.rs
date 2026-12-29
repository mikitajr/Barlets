//! Audio session identities never leave this process. A change targets an endpoint or
//! a concrete session instance, never a row number, executable name or recycled PID.
mod app_icon;
mod notify;
mod policy;
mod wasapi;
pub(crate) use app_icon::Icon;
pub use wasapi::Audio;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Id(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub id: Id,
    pub name: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    pub current: Option<Id>,
    pub entries: Vec<Output>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OutputRequest {
    expected: Option<Id>,
    pub target: Id,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SwitchResult {
    Applied,
    Changed,
    Unsupported,
    Failed,
}
impl Outputs {
    pub fn example() -> Self {
        Self {
            current: Some(Id(1)),
            entries: [
                (1, "Наушники (USB Audio)"),
                (7, "Динамики (Realtek Audio)"),
                (8, "Монитор (HDMI)"),
            ]
            .map(|(id, name)| Output {
                id: Id(id),
                name: name.into(),
            })
            .into(),
        }
    }
    pub fn request(&self, target: Id) -> Option<OutputRequest> {
        let req = OutputRequest {
            target,
            expected: self.current,
        };
        self.accepts(req).then_some(req)
    }
    fn accepts(&self, req: OutputRequest) -> bool {
        self.current == req.expected
            && self.current != Some(req.target)
            && self.entries.iter().filter(|v| v.id == req.target).count() == 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub id: Id,
    pub name: String,
    pub(crate) icon: Option<Icon>,
    pub volume: u8,
    pub muted: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub output: Option<Channel>,
    pub mic: Option<Channel>,
    pub sessions: Vec<Channel>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Value {
    Level(u8),
    Mute(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edit {
    pub target: Id,
    pub value: Value,
}

impl Snapshot {
    pub fn example() -> Self {
        let channel = |id, name: &str, volume, muted, active| Channel {
            id: Id(id),
            name: name.into(),
            icon: None,
            volume,
            muted,
            active,
        };
        Self {
            output: Some(channel(1, "Наушники (USB Audio)", 46, false, true)),
            mic: Some(channel(2, "Микрофон (USB Audio)", 0, true, true)),
            sessions: vec![
                channel(3, "Spotify", 74, false, true),
                channel(4, "Discord", 58, false, true),
                channel(5, "Chrome", 33, true, true),
                channel(6, "Системные звуки", 24, false, false),
            ],
        }
    }
    pub fn get(&self, id: Id) -> Option<&Channel> {
        self.output
            .iter()
            .chain(&self.mic)
            .chain(&self.sessions)
            .find(|c| c.id == id)
    }
    pub fn change(&mut self, id: Id, value: Value) -> Option<Edit> {
        let mic = self.mic.as_ref().is_some_and(|c| c.id == id);
        let c = self
            .output
            .iter_mut()
            .chain(&mut self.mic)
            .chain(&mut self.sessions)
            .find(|c| c.id == id)?;
        let value = match value {
            Value::Level(v) if !mic && c.volume != v.min(100) => {
                c.volume = v.min(100);
                Value::Level(c.volume)
            }
            Value::Mute(v) if c.muted != v => {
                c.muted = v;
                value
            }
            _ => return None,
        };
        Some(Edit { target: id, value })
    }
}
pub fn slider(at: i32, left: i32, width: i32) -> u8 {
    let span = i64::from(width.saturating_sub(1).max(1));
    let offset = i64::from(at.saturating_sub(left)).clamp(0, span);
    ((100 * offset + span / 2) / span) as u8
}
fn percentage(v: f32) -> Option<u8> {
    (0.0..=1.0).contains(&v).then(|| (v * 100.).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_change_targets_a_live_endpoint_in_the_same_binding() {
        let mut list = Outputs::example();
        let wanted = list.entries[1].id;
        assert!(list.request(list.current.unwrap()).is_none());
        assert!(list.request(Id(2)).is_none()); // simulated capture endpoint
        let request = list.request(wanted).unwrap();
        assert_eq!(request.target, wanted);
        list.entries[1].name = list.entries[0].name.clone();
        list.entries.swap(0, 1);
        assert!(
            list.accepts(request),
            "identity must survive duplicate labels and a reorder"
        );
        list.current = Some(Id(91));
        assert!(
            !list.accepts(request),
            "Windows changed playback while the list was open"
        );
        list.current = request.expected;
        list.entries.remove(0);
        assert!(
            !list.accepts(request),
            "unplugged between press and release"
        );
        list.current = None;
        assert!(list.request(list.entries[0].id).is_some());
        list.entries.push(list.entries[0].clone());
        assert!(list.request(list.entries[0].id).is_none());
    }
    #[test]
    fn stale_targets_cannot_be_applied_to_another_application_or_device() {
        let mut state = Snapshot::example();
        let radio = state.sessions[0].id;
        let old = state.sessions.remove(0);
        let before = state.clone();
        assert_eq!(state.change(radio, Value::Level(45)), None);
        assert_eq!(state, before);
        assert_ne!(old.id, state.sessions[0].id);
        let mic = state.mic.as_ref().unwrap().id;
        assert_eq!(state.change(mic, Value::Level(80)), None);
        let v = state.mic.as_ref().unwrap().muted;
        assert!(state.change(mic, Value::Mute(!v)).is_some());
        assert_eq!(state.mic.unwrap().muted, !v);
        assert_eq!(state.output, before.output);
    }
    #[test]
    fn level_and_mute_are_independent_and_slider_is_bounded() {
        let mut state = Snapshot::example();
        let id = state.sessions[0].id;
        state.change(id, Value::Mute(true));
        state.change(id, Value::Level(188));
        assert_eq!(state.get(id).unwrap().volume, 100);
        assert!(state.get(id).unwrap().muted);
        assert_eq!(state.change(id, Value::Level(100)), None);
        assert_eq!(slider(-5, 14, 201), 0);
        assert_eq!(slider(114, 14, 201), 50);
        assert_eq!(slider(214, 14, 201), 100);
        assert_eq!(slider(350, 14, 201), 100);
    }
    #[test]
    fn invalid_volume_cannot_be_mistaken_for_silence() {
        assert_eq!(percentage(0.0), Some(0));
        assert_eq!(percentage(0.504), Some(50));
        assert_eq!(percentage(f32::NAN), None);
        assert_eq!(percentage(1.05), None);
    }
}
