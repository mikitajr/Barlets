//! Per-account presentation stays local. A profile stores no client state.
use super::{CLIENTS, Profile, Snapshot};
use serde::{Deserialize, Serialize};

const MAX_CHOICES: usize = CLIENTS.len() * 16;

#[derive(Clone, Debug, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Accounts {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    choices: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Choice {
    provider: String,
    id: String,
    alias: String,
    hidden: bool,
}

impl Choice {
    fn matches(&self, s: &Snapshot) -> bool {
        self.provider == s.provider && s.profile_id() == Some(self.id.as_str())
    }
    fn needed(&self) -> bool {
        self.hidden || !self.alias.is_empty()
    }
}

impl Accounts {
    pub fn is_empty(&self) -> bool {
        self.choices.is_empty()
    }
    pub(crate) fn normalize(&mut self) {
        self.choices.retain(|c| {
            CLIENTS.iter().any(|e| e.0 == c.provider)
                && c.needed()
                && Profile::valid_id(&c.id)
                && (c.alias.is_empty() || Profile::valid(&c.id, &c.alias))
        });
        self.choices.truncate(MAX_CHOICES);
    }

    pub fn visible(&self, s: &Snapshot) -> bool {
        !self.choices.iter().any(|c| c.matches(s) && c.hidden)
    }

    pub fn label<'a>(&'a self, s: &'a Snapshot) -> Option<&'a str> {
        let p = s.profile.as_ref()?;
        Some(
            self.choices
                .iter()
                .find(|c| c.matches(s) && !c.alias.is_empty())
                .map_or(p.label.as_str(), |c| c.alias.as_str()),
        )
    }

    fn change(&mut self, s: &Snapshot, f: impl FnOnce(&mut Choice)) -> bool {
        let Some(p) = s.profile.as_ref() else {
            return false;
        };
        let index = self
            .choices
            .iter()
            .position(|c| c.matches(s))
            .unwrap_or(self.choices.len());
        if index == self.choices.len() {
            if index >= MAX_CHOICES {
                return false;
            }
            self.choices.push(Choice {
                provider: s.provider.clone(),
                id: p.id.clone(),
                alias: String::new(),
                hidden: false,
            });
        }
        f(&mut self.choices[index]);
        if !self.choices[index].needed() {
            self.choices.swap_remove(index);
        }
        true
    }

    pub fn rename(&mut self, s: &Snapshot, label: &str) -> bool {
        let label = label.trim();
        if !label.is_empty() && !s.profile_id().is_some_and(|id| Profile::valid(id, label)) {
            return false;
        }
        self.change(s, |c| c.alias = label.into())
    }

    pub fn toggle(&mut self, s: &Snapshot) {
        self.change(s, |c| c.hidden = !c.hidden);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::Profile;
    fn report(service: &str, key: &str) -> Snapshot {
        Snapshot {
            provider: service.into(),
            profile: Profile::new(key, "Home"),
            captured: 1,
            rows: Vec::new(),
        }
    }

    #[test]
    fn legacy_directory_preferences_are_ignored_and_dropped_on_save() {
        let mut accounts: Accounts =
            serde_json::from_str(r#"{"homes":["C:/Unused/Example"],"choices":[]}"#).unwrap();
        accounts.normalize();
        assert_eq!(serde_json::to_string(&accounts).unwrap(), "{}");
        assert!(accounts.is_empty());
    }

    #[test]
    fn visibility_and_local_names_belong_to_one_service_and_one_profile() {
        let a = report("codex", "first");
        let b = report("codex", "second");
        let c = report("claude", "first");
        let mut settings = Accounts::default();
        settings.rename(&a, "My desk");
        settings.toggle(&a);
        assert!(settings.visible(&b) && settings.visible(&c) && !settings.visible(&a));
        assert_eq!(settings.label(&a), Some("My desk"));
        assert_eq!(settings.label(&b), Some("Home"));
        assert_eq!(settings.label(&c), Some("Home"));
        let saved = serde_json::to_string(&settings).unwrap();
        let mut settings: Accounts = serde_json::from_str(&saved).unwrap();
        settings.normalize();
        assert_eq!(settings.label(&a), Some("My desk"));
        assert!(!settings.rename(&a, "a@example.org"));
        assert!(settings.rename(&a, ""));
        assert_eq!(settings.label(&a), Some("Home"));
        settings.toggle(&a);
        assert!(settings.is_empty());
    }
}
