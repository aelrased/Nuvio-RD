//! Settings → System → Network: the device-wide DNS-over-HTTPS choice.
use super::controls::{self, Row, say, words};
use super::*;
use crate::services::dns::{self, DnsConfig, valid_custom_url};

pub(super) const ROUTE: &str = "Network";

const MODES: [(&str, &str, &str); 5] = [
    (
        "off",
        "settings_network_mode_off",
        "settings_network_mode_off_about",
    ),
    (
        "cloudflare",
        "settings_network_mode_cloudflare",
        "settings_network_mode_cloudflare_about",
    ),
    (
        "google",
        "settings_network_mode_google",
        "settings_network_mode_google_about",
    ),
    (
        "quad9",
        "settings_network_mode_quad9",
        "settings_network_mode_quad9_about",
    ),
    (
        "custom",
        "settings_network_mode_custom",
        "settings_network_mode_custom_about",
    ),
];

pub(super) fn load(view: &mut Player, cx: &mut Context<Player>) {
    let a = view.app();
    let config = nuvio_net::doh::current_dns_config();
    *a.fields.get_mut(Field::SettingText) = config.custom_url;
    a.native_settings.text_error.clear();
    cx.notify();
}

pub(super) fn screen(p: Div, a: &Desktop, cx: &Context<Player>) -> Div {
    let config = nuvio_net::doh::current_dns_config();
    let mut rows = vec![Row::note("dns-about", say(cx, "settings_network_dns_about"))];
    for (mode, title, about) in MODES {
        let active = config.mode == mode;
        rows.push(
            Row::open(
                format!("dns-mode-{mode}"),
                say(cx, title),
                say(cx, about),
                move |v, cx| v.choose_doh_mode(mode, cx),
            )
            .value(if active {
                say(cx, "settings_network_active")
            } else {
                ""
            }),
        );
    }
    let input = controls::text_input(
        Field::SettingText,
        say(cx, "settings_network_custom_label"),
        a,
        cx,
    );
    let typed = a.fields.get(Field::SettingText).trim().to_owned();
    let ready = config.mode == "custom" && valid_custom_url(&typed);
    let save = Row::open(
        "dns-save-custom",
        say(cx, "action_save"),
        say(cx, "settings_network_custom_save_about"),
        |v, cx| v.save_doh_custom(cx),
    )
    .enabled(ready);
    let custom = controls::titled(say(cx, "settings_network_custom_title")).child(
        controls::group(a)
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(input)
            .child(controls::line_of(save, a, cx)),
    );
    let mut page = p
        .child(controls::section(
            say(cx, "settings_network_dns_section"),
            rows,
            a,
            cx,
        ))
        .child(custom);
    if !a.native_settings.text_error.is_empty() {
        page = page.child(
            words(13., 18.)
                .text_color(rgb(dialog::DANGER))
                .child(a.native_settings.text_error.clone()),
        );
    }
    page
}

impl Player {
    fn apply_doh(&mut self, config: DnsConfig, cx: &mut Context<Self>) {
        let a = self.app();
        a.native_settings.text_error.clear();
        if config.mode == "custom" && !valid_custom_url(&config.custom_url) {
            a.native_settings.text_error = say(cx, "settings_network_invalid").to_owned();
            cx.notify();
            return;
        }
        let saved = crate::services::app_data_root()
            .map_err(|error| error.to_string())
            .and_then(|root| dns::set(&root, config));
        match saved {
            Ok(_) => {
                *a.fields.get_mut(Field::SettingText) = nuvio_net::doh::current_dns_config().custom_url;
                a.notify(say(cx, "settings_network_saved").to_owned());
            }
            Err(error) => a.native_settings.text_error = error,
        }
        cx.notify();
    }

    fn choose_doh_mode(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        let current = nuvio_net::doh::current_dns_config();
        let typed = self.app().fields.get(Field::SettingText).trim().to_owned();
        let custom_url = if mode == "custom" {
            typed
        } else {
            current.custom_url
        };
        self.apply_doh(
            DnsConfig {
                mode: mode.to_owned(),
                custom_url,
            },
            cx,
        );
    }

    fn save_doh_custom(&mut self, cx: &mut Context<Self>) {
        let custom_url = self.app().fields.get(Field::SettingText).trim().to_owned();
        self.apply_doh(
            DnsConfig {
                mode: "custom".into(),
                custom_url,
            },
            cx,
        );
    }
}
