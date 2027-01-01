//! A choice made while restoring the session is just an intent. Only the
//! restored profile may supply the name, PIN policy and index for entry.
use nuvio_sync::{NuvioProfile, ProfileState};

pub(super) fn automatic(state: &ProfileState) -> Option<&NuvioProfile> {
    if state.remember_last_profile_enabled && state.has_ever_selected_profile {
        state
            .profiles
            .iter()
            .find(|p| p.profile_index == state.active_profile_index)
    } else if state.profiles.len() == 1 && !state.profiles[0].pin_enabled {
        state.profiles.first()
    } else {
        None
    }
}

pub(super) fn eligible(state: &ProfileState) -> bool {
    !state.profiles.is_empty()
        && automatic(state).is_none()
        && state.profiles.iter().all(|p| !p.id.is_empty())
}

pub(super) struct Picker {
    pub state: ProfileState,
    queued: Option<i32>,
}

impl Picker {
    pub(super) fn new(state: ProfileState) -> Self {
        Self { state, queued: None }
    }

    pub(super) fn queued(&self) -> Option<i32> {
        self.queued
    }

    pub(super) fn choose(&mut self, index: i32) {
        self.queued = (self.queued != Some(index)).then_some(index);
    }

    pub(super) fn resolve(self, restored: &ProfileState, fresh: bool) -> Option<&NuvioProfile> {
        if !fresh {
            return None;
        }
        let index = self.queued?;
        let old = self.state.profiles.iter().find(|p| p.profile_index == index)?;
        // A deleted profile's slot may now belong to somebody else.
        restored
            .profiles
            .iter()
            .find(|p| p.profile_index == index && p.id == old.id && p.user_id == old.user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles() -> ProfileState {
        ProfileState {
            profiles: (1..=2)
                .map(|index| NuvioProfile {
                    id: format!("profile-{index}"),
                    profile_index: index,
                    user_id: "owner".into(),
                    ..Default::default()
                })
                .collect(),
            active_profile_index: 2,
            has_ever_selected_profile: true,
            ..Default::default()
        }
    }

    #[test]
    fn revealing_the_picker_does_not_open_an_account_or_profile() {
        let mut desktop = super::super::Desktop::new();
        assert!(!desktop.launch_ready());
        desktop.startup_picker = Some(Picker::new(profiles()));
        desktop.startup_picker.as_mut().unwrap().choose(2);
        assert!(desktop.launch_ready());
        assert!(desktop.loading);
        assert!(desktop.data.is_none() && desktop.host.is_none());
        assert!(desktop.selected_profile.is_none());
    }

    #[test]
    fn cached_picker_only_appears_when_a_choice_is_needed() {
        assert!(!eligible(&ProfileState::default()));
        let mut state = profiles();
        assert!(eligible(&state));
        state.remember_last_profile_enabled = true;
        assert!(!eligible(&state));
        assert_eq!(automatic(&state).unwrap().profile_index, 2);
        state.remember_last_profile_enabled = false;
        state.profiles.pop();
        assert!(!eligible(&state));
        state.profiles[0].pin_enabled = true;
        assert!(eligible(&state));
        state.profiles[0].id.clear();
        assert!(!eligible(&state));
    }

    #[test]
    fn queued_choice_can_change_or_cancel_and_uses_the_current_pin_policy() {
        let mut picker = Picker::new(profiles());
        picker.choose(1);
        picker.choose(1);
        assert_eq!(picker.queued(), None);
        picker.choose(1);
        picker.choose(2);
        let mut restored = profiles();
        restored.profiles[1].pin_enabled = true;
        restored.profiles[1].name = "New name".into();
        let chosen = picker.resolve(&restored, true).unwrap();
        assert!(chosen.pin_enabled);
        assert_eq!(chosen.name, "New name");
    }

    #[test]
    fn unconfirmed_or_replaced_profiles_require_another_choice() {
        let queued = || {
            let mut picker = Picker::new(profiles());
            picker.choose(2);
            picker
        };
        let mut restored = profiles();
        assert!(queued().resolve(&restored, false).is_none());
        restored.profiles[1].id = "replacement".into();
        assert!(queued().resolve(&restored, true).is_none());
        restored.profiles.pop();
        assert!(queued().resolve(&restored, true).is_none());
    }
}
