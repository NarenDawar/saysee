//! Pure hold/toggle hotkey state machine.
#[cfg(windows)]
pub mod hook;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Hold,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    #[default]
    RightCtrl,
    RightAlt,
    RightShift,
    ScrollLock,
}

impl Trigger {
    pub fn vk(self) -> u32 {
        match self {
            Trigger::RightCtrl => 0xA3,
            Trigger::RightAlt => 0xA5,
            Trigger::RightShift => 0xA1,
            Trigger::ScrollLock => 0x91,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    TriggerDown(u64),
    TriggerUp(u64),
    OtherDown(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Cancel,
}

pub const MIN_HOLD_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Held(u64),
    Suppressed,
    StartPress,
    Recording,
    StopPress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    mode: Mode,
    state: State,
}

impl Machine {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            state: State::Idle,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.state = State::Idle;
    }

    pub fn reset(&mut self) {
        self.state = State::Idle;
    }

    pub fn on_event(&mut self, event: KeyEvent) -> Option<Action> {
        match self.mode {
            Mode::Hold => self.on_event_hold(event),
            Mode::Toggle => self.on_event_toggle(event),
        }
    }

    fn on_event_hold(&mut self, event: KeyEvent) -> Option<Action> {
        match (self.state, event) {
            (State::Idle, KeyEvent::TriggerDown(t)) => {
                self.state = State::Held(t);
                Some(Action::Start)
            }
            (State::Held(_), KeyEvent::TriggerDown(_)) => None,
            (State::Held(_), KeyEvent::OtherDown(_)) => {
                self.state = State::Suppressed;
                Some(Action::Cancel)
            }
            (State::Held(since), KeyEvent::TriggerUp(now)) => {
                self.state = State::Idle;
                if now.saturating_sub(since) < MIN_HOLD_MS {
                    Some(Action::Cancel)
                } else {
                    Some(Action::Stop)
                }
            }
            (State::Suppressed, KeyEvent::TriggerUp(_)) => {
                self.state = State::Idle;
                None
            }
            _ => None,
        }
    }

    fn on_event_toggle(&mut self, event: KeyEvent) -> Option<Action> {
        match (self.state, event) {
            (State::Idle, KeyEvent::TriggerDown(_)) => {
                self.state = State::StartPress;
                Some(Action::Start)
            }
            (State::StartPress, KeyEvent::OtherDown(_)) => {
                self.state = State::Suppressed;
                Some(Action::Cancel)
            }
            (State::StartPress, KeyEvent::TriggerUp(_)) => {
                self.state = State::Recording;
                None
            }
            (State::Recording, KeyEvent::TriggerDown(_)) => {
                self.state = State::StopPress;
                Some(Action::Stop)
            }
            (State::StopPress, KeyEvent::TriggerUp(_)) => {
                self.state = State::Idle;
                None
            }
            (State::Suppressed, KeyEvent::TriggerUp(_)) => {
                self.state = State::Idle;
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_000;

    #[test]
    fn hold_trigger_down_starts() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
    }

    #[test]
    fn hold_auto_repeat_is_ignored() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 50)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 100)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 500)), Some(Action::Stop));
    }

    #[test]
    fn hold_other_key_cancels_and_trigger_up_returns_to_idle() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::OtherDown(T0 + 50)), Some(Action::Cancel));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 500)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 1000)), Some(Action::Start));
    }

    #[test]
    fn hold_short_hold_cancels() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(
            m.on_event(KeyEvent::TriggerUp(T0 + MIN_HOLD_MS - 1)),
            Some(Action::Cancel)
        );
    }

    #[test]
    fn hold_exactly_min_hold_stops() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(
            m.on_event(KeyEvent::TriggerUp(T0 + MIN_HOLD_MS)),
            Some(Action::Stop)
        );
    }

    #[test]
    fn hold_long_hold_stops() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 2_000)), Some(Action::Stop));
    }

    #[test]
    fn hold_trigger_up_in_idle_is_ignored() {
        let mut m = Machine::new(Mode::Hold);
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0)), None);
        assert_eq!(m.on_event(KeyEvent::OtherDown(T0 + 10)), None);
    }

    #[test]
    fn toggle_tap_starts() {
        let mut m = Machine::new(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 50)), None);
    }

    #[test]
    fn toggle_other_key_during_first_press_cancels() {
        let mut m = Machine::new(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::OtherDown(T0 + 20)), Some(Action::Cancel));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 50)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 500)), Some(Action::Start));
    }

    #[test]
    fn toggle_second_press_stops() {
        let mut m = Machine::new(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 50)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 500)), Some(Action::Stop));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 550)), None);
    }

    #[test]
    fn toggle_keys_after_stop_press_are_ignored_until_trigger_up() {
        let mut m = Machine::new(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 50)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 500)), Some(Action::Stop));
        assert_eq!(m.on_event(KeyEvent::OtherDown(T0 + 520)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 540)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerUp(T0 + 560)), None);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0 + 1000)), Some(Action::Start));
    }

    #[test]
    fn reset_returns_to_idle_from_every_state() {
        let mut hold = Machine::new(Mode::Hold);
        hold.on_event(KeyEvent::TriggerDown(T0));
        hold.reset();
        assert_eq!(hold.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        hold.on_event(KeyEvent::OtherDown(T0));
        hold.reset();
        assert_eq!(hold.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        let mut toggle = Machine::new(Mode::Toggle);
        toggle.on_event(KeyEvent::TriggerDown(T0));
        toggle.reset();
        assert_eq!(toggle.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        toggle.on_event(KeyEvent::OtherDown(T0));
        toggle.reset();
        assert_eq!(toggle.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        toggle.on_event(KeyEvent::TriggerUp(T0));
        toggle.reset();
        assert_eq!(toggle.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        toggle.on_event(KeyEvent::TriggerUp(T0));
        toggle.on_event(KeyEvent::TriggerDown(T0));
        toggle.reset();
        assert_eq!(toggle.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
    }

    #[test]
    fn set_mode_resets_to_idle() {
        let mut m = Machine::new(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        m.set_mode(Mode::Toggle);
        assert_eq!(m.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));

        let mut hold = Machine::new(Mode::Hold);
        assert_eq!(hold.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        hold.set_mode(Mode::Hold);
        assert_eq!(hold.on_event(KeyEvent::TriggerDown(T0)), Some(Action::Start));
        assert_eq!(hold.on_event(KeyEvent::TriggerUp(T0 + MIN_HOLD_MS)), Some(Action::Stop));
    }
}
