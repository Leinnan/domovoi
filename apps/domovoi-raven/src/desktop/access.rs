//! Settings › Access: reaching this server from other devices, and who is
//! signed in to it.

use domovoi_core::Event;
use domovoi_core::view::{AccessEntryView, RemoteAccessView, ViewModel};
use raven::*;

use super::schedule::local_time;
use super::ui::Action;
use super::widgets::*;

pub struct AccessPage {
    root: Rid,
    /// The pairing link's code, as a texture.
    code: Rid,
    shown: Option<(bool, bool, RemoteAccessView, Vec<AccessEntryView>)>,
}

impl AccessPage {
    pub fn new(root: Rid) -> Self {
        Self {
            root,
            code: R_INVALID_ID,
            shown: None,
        }
    }

    pub fn update(&mut self, view: &ViewModel, actions: &Actions) {
        let connected = view.connection.state == "connected";
        // Whoever came in through remote access can't turn it off from here.
        let remotely = view.connection.remote;
        let next = (
            connected,
            remotely,
            view.settings.remote.clone(),
            view.settings.access.clone(),
        );
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        unsafe { Rwidget_clear_children(self.root) };
        if self.code != R_INVALID_ID {
            unsafe { Rtexture_destroy(self.code) };
            self.code = R_INVALID_ID;
        }
        self.remote(&next.2, connected, remotely, actions);
        self.sign_ins(&next.3, connected, actions);
        self.shown = Some(next);
    }

    fn remote(
        &mut self,
        remote: &RemoteAccessView,
        connected: bool,
        remotely: bool,
        actions: &Actions,
    ) {
        heading(self.root, "Remote access");
        let column = card_column(self.root, SPACE_SM);
        if !remote.available {
            note(column, "This server does not offer remote access.", "muted");
            return;
        }
        let active = remote.enabled || remote.running;
        let head = row(column, SPACE_SM);
        let info = fill(head, panel(R_WIDGET_VBOX, 2.0));
        note(info, "Reach this server from other devices", "row-title");
        let state = match remote.state.as_str() {
            "online" => "Online and ready for a pairing link.",
            "starting" => "Starting remote access…",
            "lanOnly" => "Available on the local network; internet relay is not connected.",
            "error" => "Remote access could not start.",
            _ if remote.running => "Remote access is running.",
            _ => "Off. Pairing links cannot be created until this is on.",
        };
        note(info, state, "muted");
        let toggle = add(
            head,
            button(
                if active { "Turn off" } else { "Turn on" },
                if active {
                    R_BUTTON_DEFAULT
                } else {
                    R_BUTTON_PRIMARY
                },
                actions,
                Action::core(Event::SetRemoteAccess { enabled: !active }),
            ),
        );
        class(toggle, "chip");
        name(toggle, "access-remote");
        enabled(toggle, connected && !remote.busy && !remotely);
        unsafe { Rslot_set_valign(toggle, R_VALIGN_CENTER) };
        if remote.running {
            let line = row(column, SPACE_SM);
            word(line, "Endpoint", 12.0, "meta");
            let endpoint = wide(line, &remote.endpoint_id, 12.0, "muted");
            unsafe {
                Rlabel_set_font(endpoint, Rfont_get_monospace());
                Rlabel_set_selectable(endpoint, 1);
            }
            let line = row(column, SPACE_SM);
            word(line, "Relay", 12.0, "meta");
            let relay = if remote.home_relay.is_empty() {
                remote.relays.first().map_or("connecting…", String::as_str)
            } else {
                &remote.home_relay
            };
            wide(line, relay, 12.0, "muted");
        }
        if let Some(error) = remote.error.as_deref().filter(|error| !error.is_empty()) {
            let line = row(column, SPACE_SM);
            wide(line, error, 12.0, "error-text");
            let retry = chip(
                line,
                "Try again",
                actions,
                Action::core(Event::LoadRemoteAccess),
            );
            name(retry, "access-retry");
            enabled(retry, connected && !remote.busy);
        }
        if remote.busy {
            note(column, "Working…", "muted");
        }
        note(
            column,
            if remotely {
                "You are connected remotely; turn remote access off on the server's computer."
            } else {
                "Devices connect over iroh: end-to-end encrypted, direct when possible, through a relay otherwise. Each paired device signs in with its own key."
            },
            "muted",
        );

        heading(self.root, "Pair a device");
        let column = card_column(self.root, SPACE_SM);
        note(
            column,
            "A pairing link works once and lets another device sign in to this server.",
            "muted",
        );
        let create = chip(
            row(column, 0.0),
            if remote.link.is_empty() {
                "Create pairing link"
            } else {
                "Create a new link"
            },
            actions,
            Action::core(Event::CreatePairingLink),
        );
        name(create, "access-pair");
        enabled(create, connected && active && !remote.busy);
        if remote.link.is_empty() {
            return;
        }
        let line = row(column, 14.0);
        if let Some((texture, side)) = qr_code(&remote.link) {
            self.code = texture;
            let image = add(line, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
            name(image, "access-code");
            unsafe {
                Rimage_set_texture(image, texture);
                Rimage_set_stretch(image, R_STRETCH_FIT);
                Rwidget_set_size(image, side, side);
                Rwidget_set_accessible_name(image, c"Pairing link as a QR code".as_ptr());
                Rslot_set_valign(image, R_VALIGN_TOP);
            }
        }
        let info = fill(line, panel(R_WIDGET_VBOX, SPACE_SM));
        note(
            info,
            "Scan with Domovoi on a phone, or paste the link into Domovoi on another computer.",
            "meta",
        );
        let expires =
            local_time(&remote.link_expires_at).unwrap_or_else(|| remote.link_expires_at.clone());
        note(
            info,
            &format!("Code {} · works once, until {expires}", remote.code),
            "muted",
        );
        let buttons = wrap_row(info);
        chip(
            buttons,
            "Copy link",
            actions,
            Action::CopyText(remote.link.clone()),
        );
        chip(
            buttons,
            "Copy code",
            actions,
            Action::CopyText(remote.code.clone()),
        );
    }

    fn sign_ins(&self, access: &[AccessEntryView], connected: bool, actions: &Actions) {
        heading(self.root, "Signed-in devices");
        let column = card_column(self.root, SPACE_SM);
        if access.is_empty() {
            note(column, "No sign-ins have been loaded.", "muted");
        }
        for entry in access {
            let line = row(column, 10.0);
            let session = entry.kind == "session";
            let glyph = icon(
                line,
                match entry.device_type.as_str() {
                    _ if !session => "qr-code",
                    "mobile" | "tablet" => "smartphone",
                    _ => "laptop",
                },
                16.0,
            );
            unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
            let info = fill(line, panel(R_WIDGET_VBOX, 2.0));
            let this = if entry.current { " (this app)" } else { "" };
            note(info, &format!("{}{this}", entry.label), "row-title");
            let online = if entry.connected { " · connected" } else { "" };
            note(info, &format!("{}{online}", entry.detail), "muted");
            if session && !entry.current {
                let out = chip(
                    line,
                    "Sign out…",
                    actions,
                    Action::Confirm {
                        title: "Sign out this device?".into(),
                        detail: format!(
                            "{} loses access to this server until it's paired again.",
                            entry.label
                        ),
                        event: Box::new(Event::RevokeClient {
                            session_id: entry.id.clone(),
                        }),
                    },
                );
                name(out, &format!("access-sign-out:{}", entry.id));
                enabled(out, connected);
            }
        }
    }
}

/// `text` as a black on white code with its quiet zone, and how large to show it.
fn qr_code(text: &str) -> Option<(Rid, f32)> {
    const SCALE: usize = 4;
    const QUIET: usize = 4;
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let modules = code.width();
    let colors = code.to_colors();
    let side = (modules + 2 * QUIET) * SCALE;
    let mut pixels = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let dark = (y / SCALE)
                .checked_sub(QUIET)
                .zip((x / SCALE).checked_sub(QUIET))
                .is_some_and(|(y, x)| {
                    y < modules && x < modules && colors[y * modules + x] == qrcode::Color::Dark
                });
            let shade = if dark { 0 } else { 255 };
            pixels.extend([shade, shade, shade, 255]);
        }
    }
    let size = i32::try_from(side).ok()?;
    let texture = unsafe { Rtexture_create_from_pixels(pixels.as_ptr(), size, size) };
    (texture != R_INVALID_ID).then_some((texture, (side as f32 / 2.0).clamp(150.0, 260.0)))
}
