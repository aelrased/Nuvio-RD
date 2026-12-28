//! Settings → Services → Easynews: the profile's Easynews login used by the built-in
//! Easynews source in the Sources window.
use super::controls::{Row, Slider, TextQuestion, note, say, words};
use super::*;
use nuvio_engines::usenet::easynews::Settings;
use std::rc::Rc;

pub(super) const ROUTE: &str = "Easynews";

pub(super) fn screen(p: Div, a: &Desktop, cx: &Context<Player>) -> Div {
    let Some(data) = a.data.as_ref() else { return p };
    let saved = data.easynews_settings();
    let enabled = Row::switch(
        "easynews-enabled",
        say(cx, "settings_easynews_enabled"),
        say(cx, "settings_easynews_enabled_desc"),
        saved.enabled,
        |on, v, cx| v.save_easynews(|settings| settings.enabled = on, cx),
    );
    let username = Row::open(
        "easynews-username",
        say(cx, "settings_easynews_username"),
        say(cx, "settings_easynews_username_desc"),
        |v, cx| v.ask_easynews_username(cx),
    )
    .value(if saved.username.is_empty() {
        say(cx, "settings_easynews_not_set")
    } else {
        ""
    });
    let password = Row::open(
        "easynews-password",
        say(cx, "settings_easynews_password"),
        say(cx, "settings_easynews_password_desc"),
        |v, cx| v.ask_easynews_password(cx),
    )
    .value(if saved.password.is_empty() {
        say(cx, "settings_easynews_not_set")
    } else {
        say(cx, "settings_easynews_password_set")
    });
    let current_size = saved.min_size_mb;
    let size = Row::slider(
        "easynews-min-size",
        say(cx, "settings_easynews_min_size"),
        say(cx, "settings_easynews_min_size_desc"),
        Slider::new(
            current_size as f32,
            0.0..=1000.0,
            50.0,
            |value, _| format!("{} MB", value.round() as i64),
            |value, v, cx| {
                v.save_easynews(|settings| settings.min_size_mb = value.round() as i64, cx);
            },
        ),
    );
    let rows = vec![enabled, username, password, size];
    let mut page = p.child(controls::section(
        say(cx, "settings_easynews_section"),
        rows,
        a,
        cx,
    ));
    if !data.engines.usenet.installed() {
        page = page.child(
            note(say(cx, "settings_easynews_engine_missing"))
                .text_color(rgb(dialog::DANGER)),
        );
    }
    page = page.child(note(say(cx, "settings_easynews_note")));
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
    fn save_easynews(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let a = self.app();
        a.native_settings.text_error.clear();
        let Some(data) = a.data.clone() else { return };
        let mut settings = data.easynews_settings();
        edit(&mut settings);
        if let Err(error) = data.save_easynews_settings(&settings) {
            a.native_settings.text_error = error;
        }
        cx.notify();
    }

    fn ask_easynews_username(&mut self, cx: &mut Context<Self>) {
        let saved = self.app().data.as_ref().map(|data| data.easynews_settings().username).unwrap_or_default();
        let question = TextQuestion {
            title: say(cx, "settings_easynews_username"),
            text: saved,
            secret: false,
            clears: true,
            above: Rc::new(|_: &Desktop, cx: &Context<Player>| {
                note(say(cx, "settings_easynews_username_desc")).into_any_element()
            }),
        };
        self.ask_text(
            question,
            |text, v, cx| {
                v.save_easynews(|settings| settings.username = text, cx);
                if v.app().native_settings.text_error.is_empty() {
                    v.drop_setting_dialog(cx);
                }
            },
            cx,
        );
    }

    fn ask_easynews_password(&mut self, cx: &mut Context<Self>) {
        let saved = self.app().data.as_ref().map(|data| data.easynews_settings().password).unwrap_or_default();
        let question = TextQuestion {
            title: say(cx, "settings_easynews_password"),
            text: saved,
            secret: true,
            clears: true,
            above: Rc::new(|_: &Desktop, cx: &Context<Player>| {
                note(say(cx, "settings_easynews_password_desc")).into_any_element()
            }),
        };
        self.ask_text(
            question,
            |text, v, cx| {
                v.save_easynews(|settings| settings.password = text, cx);
                if v.app().native_settings.text_error.is_empty() {
                    v.drop_setting_dialog(cx);
                }
            },
            cx,
        );
    }
}
