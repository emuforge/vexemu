//! GCE Vectrex controller state (two 4-button analog-joystick controllers).
//!
//! Each Vectrex controller has:
//! - Four momentary pushbuttons (1–4), wired active-LOW to GI AY-3-8912 I/O Port A (`R14`):
//!   bits `0..=3` for Port 1 buttons `1..=4`, bits `4..=7` for Port 2 buttons `1..=4`.
//! - A self-centering two-axis analog joystick (`X` and `Y` potentiometers), read through the
//!   CD4052B multiplexer and analog comparator on VIA Port B bit 5 (`PB5`).
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful};

/// Button bit masks within [`Controller::buttons`] (active HIGH in this struct).
pub mod button {
    /// Button 1 (leftmost).
    pub const B1: u8 = 1 << 0;
    /// Button 2.
    pub const B2: u8 = 1 << 1;
    /// Button 3.
    pub const B3: u8 = 1 << 2;
    /// Button 4 (rightmost, primary fire in most games).
    pub const B4: u8 = 1 << 3;
}

/// State of a single Vectrex hand controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controller {
    /// Analog stick X axis (`-128` = full left, `0` = center, `+127` = full right).
    pub x: i8,
    /// Analog stick Y axis (`-128` = full down, `0` = center, `+127` = full up).
    pub y: i8,
    /// Four pushbuttons in bits `0..=3` (`1` = pressed).
    pub buttons: u8,
}

impl Stateful for Controller {
    fn state(&mut self, io: &mut StateIo) {
        self.x.state(io);
        self.y.state(io);
        self.buttons.state(io);
    }
}

/// Complete controller input snapshot for both Vectrex ports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// Port 1 (`[0]`) and Port 2 (`[1]`) hand controllers.
    pub ports: [Controller; 2],
}

impl Input {
    /// Active-LOW 8-bit button state presented to AY-3-8912 Port A (`R14`).
    #[inline]
    #[must_use]
    pub const fn port_a_buttons(&self) -> u8 {
        let p1 = self.ports[0].buttons & 0x0F;
        let p2 = self.ports[1].buttons & 0x0F;
        !(p1 | (p2 << 4))
    }

    /// Selected joystick potentiometer voltage (`-128..=+127`) for CD4052B channel `sel` (`0..=3`):
    /// `0` = P1 X, `1` = P1 Y, `2` = P2 X, `3` = P2 Y.
    #[inline]
    #[must_use]
    pub const fn pot(&self, sel: u8) -> i8 {
        match sel & 3 {
            0 => self.ports[0].x,
            1 => self.ports[0].y,
            2 => self.ports[1].x,
            _ => self.ports[1].y,
        }
    }
}

impl Stateful for Input {
    fn state(&mut self, io: &mut StateIo) {
        self.ports[0].state(io);
        self.ports[1].state(io);
    }
}
