//! The HANDSET colours, in as many of them as the terminal can show.

use ratatui::style::{Color, Modifier, Style};

/// How much colour the terminal gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colors {
    /// The exact palette, on its own dark background.
    True,
    /// The terminal's own 16 colours, on its own background.
    Sixteen,
    /// None at all, for `NO_COLOR`: bold and reversed text carry the states.
    Off,
}

impl Colors {
    /// Reads the environment through `var`. `NO_COLOR` wins; true colour
    /// needs the terminal to say it has it.
    pub fn detect(var: impl Fn(&str) -> Option<String>) -> Self {
        if var("NO_COLOR").is_some_and(|value| !value.is_empty()) {
            return Self::Off;
        }
        let said = var("COLORTERM").is_some_and(|value| {
            let value = value.to_ascii_lowercase();
            value == "truecolor" || value == "24bit"
        });
        // Windows Terminal and these apps have true colour but don't always set COLORTERM.
        let known = var("WT_SESSION").is_some()
            || var("TERM_PROGRAM").is_some_and(|app| {
                matches!(app.as_str(), "iTerm.app" | "WezTerm" | "vscode" | "ghostty")
            });
        if said || known {
            Self::True
        } else {
            Self::Sixteen
        }
    }
}

/// A colour from the design, by its name there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// Graphite 900, the background.
    Ground,
    /// Graphite 700, raised parts.
    Raised,
    /// Borders and unlit lamps.
    Line,
    /// Main text.
    Text,
    /// Labels and secondary text.
    Muted,
    /// The display, and the selected channel.
    Lcd,
    /// Text on the display.
    LcdText,
    /// You are transmitting, and nothing else.
    Signal,
    /// Someone else is talking.
    Receive,
    /// Passphrase problems and warnings.
    Caution,
}

/// Styles for one level of [`Colors`].
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    colors: Colors,
}

impl Palette {
    pub fn new(colors: Colors) -> Self {
        Self { colors }
    }

    pub fn colors(self) -> Colors {
        self.colors
    }

    fn color(self, ink: Ink) -> Color {
        match self.colors {
            Colors::True => match ink {
                Ink::Ground => Color::Rgb(0x17, 0x19, 0x1A),
                Ink::Raised => Color::Rgb(0x2B, 0x2F, 0x31),
                Ink::Line => Color::Rgb(0x3A, 0x3F, 0x42),
                Ink::Text => Color::Rgb(0xEC, 0xEA, 0xE3),
                Ink::Muted => Color::Rgb(0xA3, 0xA7, 0xA2),
                Ink::Lcd => Color::Rgb(0xC9, 0xD1, 0xB7),
                Ink::LcdText => Color::Rgb(0x1C, 0x23, 0x18),
                Ink::Signal => Color::Rgb(0xFF, 0x5B, 0x1F),
                Ink::Receive => Color::Rgb(0x8C, 0xC8, 0xFF),
                Ink::Caution => Color::Rgb(0xF2, 0xC1, 0x4E),
            },
            // The terminal's theme picks the shades, so light themes still work.
            Colors::Sixteen => match ink {
                Ink::Ground | Ink::Text => Color::Reset,
                Ink::Raised | Ink::Line | Ink::Muted => Color::DarkGray,
                Ink::Lcd => Color::Gray,
                Ink::LcdText => Color::Black,
                Ink::Signal => Color::LightRed,
                Ink::Receive => Color::LightCyan,
                Ink::Caution => Color::Yellow,
            },
            Colors::Off => Color::Reset,
        }
    }

    /// The whole screen: palette text on the dark ground in true colour,
    /// the terminal's own otherwise.
    pub fn base(self) -> Style {
        match self.colors {
            Colors::True => Style::new()
                .fg(self.color(Ink::Text))
                .bg(self.color(Ink::Ground)),
            Colors::Sixteen | Colors::Off => Style::new(),
        }
    }

    /// Text in `ink`.
    pub fn fg(self, ink: Ink) -> Style {
        Style::new().fg(self.color(ink))
    }

    /// Text that has to stand out even without colour.
    pub fn strong(self, ink: Ink) -> Style {
        self.fg(ink).add_modifier(Modifier::BOLD)
    }

    /// A tag such as `CH 04` or `RX`: `ink` text on a `paper` block, or
    /// reversed text when there is no colour.
    pub fn tag(self, paper: Ink, ink: Ink) -> Style {
        match self.colors {
            Colors::Off => Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            Colors::True | Colors::Sixteen => Style::new()
                .fg(self.color(ink))
                .bg(self.color(paper))
                .add_modifier(Modifier::BOLD),
        }
    }

    /// A band of raised background, such as the talk bar.
    pub fn raised(self) -> Style {
        match self.colors {
            Colors::True => Style::new().bg(self.color(Ink::Raised)),
            Colors::Sixteen | Colors::Off => Style::new(),
        }
    }

    /// A lamp: lit in its colour, or dark. Without colour the shape says which.
    pub fn lamp(self, ink: Ink, lit: bool) -> (&'static str, Style) {
        match (self.colors, lit) {
            (Colors::Off, true) => ("■", Style::new()),
            (Colors::Off, false) => ("□", Style::new()),
            (_, true) => ("■", self.fg(ink)),
            (_, false) => ("■", self.fg(Ink::Line)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn no_color_wins_and_true_colour_must_be_announced() {
        assert_eq!(Colors::detect(env(&[])), Colors::Sixteen);
        assert_eq!(
            Colors::detect(env(&[("COLORTERM", "truecolor")])),
            Colors::True
        );
        assert_eq!(Colors::detect(env(&[("COLORTERM", "24BIT")])), Colors::True);
        assert_eq!(Colors::detect(env(&[("WT_SESSION", "abc")])), Colors::True);
        assert_eq!(
            Colors::detect(env(&[("TERM_PROGRAM", "iTerm.app")])),
            Colors::True
        );
        assert_eq!(
            Colors::detect(env(&[("TERM_PROGRAM", "Apple_Terminal")])),
            Colors::Sixteen
        );
        assert_eq!(
            Colors::detect(env(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")])),
            Colors::Off
        );
        assert_eq!(Colors::detect(env(&[("NO_COLOR", "")])), Colors::Sixteen);
    }

    #[test]
    fn without_colour_nothing_is_coloured_and_states_keep_a_shape() {
        let off = Palette::new(Colors::Off);
        let inks = [
            Ink::Ground,
            Ink::Raised,
            Ink::Line,
            Ink::Text,
            Ink::Muted,
            Ink::Lcd,
            Ink::LcdText,
            Ink::Signal,
            Ink::Receive,
            Ink::Caution,
        ];
        for ink in inks {
            let style = off
                .tag(ink, ink)
                .patch(off.fg(ink))
                .patch(off.raised())
                .patch(off.base());
            assert!(matches!(style.fg, None | Some(Color::Reset)), "{ink:?}");
            assert!(matches!(style.bg, None | Some(Color::Reset)), "{ink:?}");
        }
        assert!(
            off.tag(Ink::Lcd, Ink::LcdText)
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        assert_ne!(
            off.lamp(Ink::Signal, true).0,
            off.lamp(Ink::Signal, false).0
        );
    }

    #[test]
    fn true_colour_uses_the_design_values() {
        let full = Palette::new(Colors::True);
        assert_eq!(full.fg(Ink::Signal).fg, Some(Color::Rgb(0xFF, 0x5B, 0x1F)));
        assert_eq!(full.base().bg, Some(Color::Rgb(0x17, 0x19, 0x1A)));
        let sixteen = Palette::new(Colors::Sixteen);
        assert_eq!(sixteen.base(), Style::new());
        assert_eq!(sixteen.fg(Ink::Caution).fg, Some(Color::Yellow));
    }
}
