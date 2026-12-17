//! The talk key while another app is in front: a global shortcut.

/// Why the talk key can't work while another app is in front, if it can't.
pub fn limit() -> Option<&'static str> {
    if cfg!(mobile) {
        return Some("A phone has no keyboard to listen to in the background.");
    }
    let session = std::env::var("XDG_SESSION_TYPE").ok();
    let wayland_display = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if cfg!(target_os = "linux") && on_wayland(session.as_deref(), wayland_display) {
        return Some(
            "Wayland doesn't let apps listen for keys in the background. The key works while \
             Takkie's window is in front.",
        );
    }
    None
}

fn on_wayland(session: Option<&str>, wayland_display: bool) -> bool {
    session.map_or(wayland_display, |kind| kind.eq_ignore_ascii_case("wayland"))
}

#[cfg(desktop)]
pub use desktop::{plugin, set};

#[cfg(desktop)]
mod desktop {
    use std::str::FromStr;

    use tauri::plugin::TauriPlugin;
    use tauri::{AppHandle, Manager, Runtime};
    use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};

    use crate::commands::Radio;

    /// Talks while the registered key is held.
    pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                let on = event.state() == ShortcutState::Pressed;
                // Fails only while the radio is off, with nothing to talk on.
                let _ = app.state::<Radio>().talk_from_shortcut(on);
            })
            .build()
    }

    /// Listens for `key`, a `KeyboardEvent.code`, in every app, or stops
    /// listening with `None`.
    ///
    /// # Errors
    /// A sentence when the key isn't one, or the system won't give it to us.
    pub fn set<R: Runtime>(app: &AppHandle<R>, key: Option<&str>) -> Result<(), String> {
        let shortcuts = app.global_shortcut();
        shortcuts
            .unregister_all()
            .map_err(|error| error.to_string())?;
        let _ = app.state::<Radio>().talk_from_shortcut(false);
        let Some(key) = key else {
            return Ok(());
        };
        let code = Code::from_str(key).map_err(|_| format!("{key:?} isn't a key"))?;
        shortcuts
            .register(Shortcut::new(None, code))
            .map_err(|error| error.to_string())
    }
}

/// Phones have no background key.
///
/// # Errors
/// Always, with the reason.
#[cfg(mobile)]
pub fn set<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    _key: Option<&str>,
) -> Result<(), String> {
    Err(limit().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wayland_session_is_seen_from_its_type_or_its_display() {
        assert!(on_wayland(Some("wayland"), false));
        assert!(on_wayland(Some("Wayland"), true));
        assert!(!on_wayland(Some("x11"), true), "the session type wins");
        assert!(on_wayland(None, true));
        assert!(!on_wayland(None, false));
    }
}
