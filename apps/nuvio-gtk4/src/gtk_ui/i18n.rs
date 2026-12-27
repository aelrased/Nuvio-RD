//! Interface translations for the GTK4 shell.
//!
//! Every UI language has its own table in `i18n/locales/<lang>.rs` (sorted
//! `(key, translation)` pairs, looked up with a binary search). The key is the Arabic source
//! string for UI text and the short identifier for navigation labels (`tr`). English is used
//! as the fallback when a translation is missing.

mod locales;

use nuvio_app::AppCore;
use std::sync::atomic::{AtomicU8, Ordering};

/// The 29 interface languages, in the web's `LANGS` order.
pub const LANGS: [&str; 29] = [
    "pt", "pt-PT", "ar", "bn", "bg", "hr", "cs", "nl", "en", "fr", "de", "el", "he", "hu", "id",
    "it", "pl", "ro", "ru", "sk", "es", "ta", "tr", "uk", "ur", "nb", "ja", "vi", "zh",
];

/// (code, native name) pairs for the language switcher, alphabetical by English name.
pub const LANGUAGE_CHOICES: [(&str, &str); 29] = [
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("bg", "Български"),
    ("zh", "中文"),
    ("hr", "Hrvatski"),
    ("cs", "Čeština"),
    ("nl", "Nederlands"),
    ("en", "English"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("he", "עברית"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("nb", "Norsk bokmål"),
    ("pl", "Polski"),
    ("pt", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sk", "Slovenčina"),
    ("es", "Español"),
    ("ta", "தமிழ்"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
];

const EN_IDX: u8 = 8;
const AR_IDX: u8 = 2;

/// Short navigation/section keys handled by the locale tables' `tr()` lookup.
#[cfg(test)]
static NAV_KEYS: &[&str] = &[
    "about",
    "account",
    "addons",
    "app",
    "appearance",
    "catalog",
    "collections",
    "content",
    "continuewatching",
    "debrid",
    "details",
    "fonts",
    "home",
    "integrations",
    "language",
    "library",
    "licenses",
    "live",
    "look",
    "manage_profiles",
    "media",
    "network",
    "parental",
    "playback",
    "player",
    "plugins",
    "profile",
    "search",
    "see_all",
    "servers",
    "services",
    "settings",
    "sources",
    "streams",
    "system",
    "updates",
    "usenet",
    "you",
];

/// Best match for a BCP-47 tag among `LANGS` (exact tag first, then the base subtag).
pub fn normalize_code(tag: &str) -> &'static str {
    let lower = tag.to_ascii_lowercase();
    for lang in LANGS {
        if lang.eq_ignore_ascii_case(&lower) {
            return lang;
        }
    }
    let base = lower.split('-').next().unwrap_or("");
    for lang in LANGS {
        if lang.eq_ignore_ascii_case(base) {
            return lang;
        }
    }
    "en"
}

fn locale_table(code: &str) -> &'static [(&'static str, &'static str)] {
    match normalize_code(code) {
        "pt" => locales::pt::ENTRIES,
        "pt-PT" => locales::pt_pt::ENTRIES,
        "ar" => locales::ar::ENTRIES,
        "bn" => locales::bn::ENTRIES,
        "bg" => locales::bg::ENTRIES,
        "hr" => locales::hr::ENTRIES,
        "cs" => locales::cs::ENTRIES,
        "nl" => locales::nl::ENTRIES,
        "en" => locales::en::ENTRIES,
        "fr" => locales::fr::ENTRIES,
        "de" => locales::de::ENTRIES,
        "el" => locales::el::ENTRIES,
        "he" => locales::he::ENTRIES,
        "hu" => locales::hu::ENTRIES,
        "id" => locales::id::ENTRIES,
        "it" => locales::it::ENTRIES,
        "pl" => locales::pl::ENTRIES,
        "ro" => locales::ro::ENTRIES,
        "ru" => locales::ru::ENTRIES,
        "sk" => locales::sk::ENTRIES,
        "es" => locales::es::ENTRIES,
        "ta" => locales::ta::ENTRIES,
        "tr" => locales::tr::ENTRIES,
        "uk" => locales::uk::ENTRIES,
        "ur" => locales::ur::ENTRIES,
        "nb" => locales::nb::ENTRIES,
        "ja" => locales::ja::ENTRIES,
        "vi" => locales::vi::ENTRIES,
        "zh" => locales::zh::ENTRIES,
        _ => locales::en::ENTRIES,
    }
}

fn find(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|entry| entry.0.cmp(key))
        .ok()
        .map(|index| table[index].1)
}

/// Normalizes a stored per-profile language setting, defaulting to Arabic when unset.
pub fn language_from_setting(selected: Option<&str>) -> &'static str {
    normalize_code(selected.unwrap_or("ar"))
}

/// The interface language stored in one profile, independent of the active profile.
pub fn profile_language(core: &AppCore, profile: i64) -> &'static str {
    let selected = core
        .app_store
        .profile_settings(profile)
        .ok()
        .and_then(|settings| settings.player.app_language);
    language_from_setting(selected.as_deref())
}

pub fn language(core: &AppCore) -> &'static str {
    profile_language(core, core.active_profile())
}

/// Reads the active profile's language into the global UI language state. Returns whether it
/// differs from the language that was active before. Other profiles' settings are untouched.
pub fn sync_language_from_profile(core: &AppCore) -> bool {
    let previous = current_code();
    let next = language(core);
    set_language(next);
    previous != next
}

pub fn is_rtl(lang: &str) -> bool {
    // By the maintainer's direction: Arabic is the only right-to-left layout;
    // every other language lays out left-aligned like English.
    lang == "ar"
}

/// The `xalign` value that aligns to the reading start side.
///
/// Widgets use GTK's default LTR direction (only layout containers opt into RTL), so label
/// text aligns right in Arabic via `1.0` and left in LTR languages via `0.0`.
pub fn start_align() -> f32 {
    match text_direction() {
        gtk4::TextDirection::Rtl => 1.0,
        _ => 0.0,
    }
}

pub fn text_direction() -> gtk4::TextDirection {
    if is_rtl(LANGS[LANG.load(Ordering::Relaxed) as usize]) {
        gtk4::TextDirection::Rtl
    } else {
        gtk4::TextDirection::Ltr
    }
}

pub fn current_code() -> &'static str {
    LANGS[LANG.load(Ordering::Relaxed) as usize]
}

/// Looks up a navigation/section label, falling back to English and finally to the key itself so
/// a missing translation can never render an empty label.
pub fn tr<'a>(lang: &str, key: &'a str) -> &'a str {
    find(locale_table(lang), key)
        .or_else(|| find(locale_table("en"), key))
        .unwrap_or(key)
}

static LANG: AtomicU8 = AtomicU8::new(AR_IDX);

/// Called at startup and when the language setting changes.
pub fn set_language(code: &str) {
    let normalized = normalize_code(code);
    let value = LANGS
        .iter()
        .position(|lang| *lang == normalized)
        .unwrap_or(EN_IDX as usize) as u8;
    LANG.store(value, Ordering::Relaxed);
}

/// Translates an Arabic UI string into the active language (Arabic passes through).
pub fn t(text: &str) -> String {
    let lang = LANG.load(Ordering::Relaxed);
    if lang == AR_IDX {
        return text.to_string();
    }
    lookup(lang, text)
        .or_else(|| lookup(EN_IDX, text))
        .map(str::to_string)
        .unwrap_or_else(|| text.to_string())
}

/// Translates a template with sequential `{}` placeholders and substitutes the
/// already-rendered arguments in order (the `format!` replacement for UI strings).
pub fn t_fmt(text: &str, args: &[String]) -> String {
    let mut out = t(text);
    for (index, arg) in args.iter().enumerate() {
        let arg = localize(arg);
        let indexed = format!("{{{index}}}");
        if out.contains(&indexed) {
            out = out.replacen(&indexed, &arg, 1);
        } else if out.contains("{}") {
            out = out.replacen("{}", &arg, 1);
        }
    }
    out
}

fn lookup(lang: u8, text: &str) -> Option<&'static str> {
    let idx = lang as usize;
    if idx >= LANGS.len() || idx == AR_IDX as usize {
        return None;
    }
    find(locale_table(LANGS[idx]), text)
}

/// Translates an Arabic error message returned by the backend (including formatted
/// messages built by `crates/nuvio-app`) into the active language. Only known
/// backend messages are translated, so user content (titles, names) is never
/// rewritten; unknown or non-Arabic text is returned unchanged.
pub fn localize(text: &str) -> String {
    let lang = LANG.load(Ordering::Relaxed);
    if lang == AR_IDX || text.is_empty() {
        return text.to_string();
    }
    if let Some(value) = lookup_backend(lang, text) {
        return value.to_string();
    }
    for template in BACKEND_TEMPLATES {
        if let Some(captures) = match_template(template, text) {
            let translated = lookup_backend(lang, template).unwrap_or(template);
            let mut translated = translated.to_string();
            for capture in captures {
                if let Some(pos) = translated.find("{}") {
                    translated.replace_range(pos..pos + 2, &localize(capture));
                }
            }
            return translated;
        }
    }
    text.to_string()
}

/// Looks up a known backend message key (exact or template), falling back to
/// the English translation for a valid target language.
fn lookup_backend(lang: u8, text: &str) -> Option<&'static str> {
    if BACKEND_KEYS.binary_search(&text).is_err() {
        return None;
    }
    lookup(lang, text).or_else(|| lookup(EN_IDX, text))
}

/// Matches `text` against a template containing `{}` placeholders, returning
/// the captured substrings in order.
fn match_template<'a>(template: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = template.split("{}").collect();
    if parts.len() < 2 {
        return None;
    }
    let mut rest = text;
    let mut captures = Vec::new();
    if !parts[0].is_empty() {
        rest = rest.strip_prefix(parts[0])?;
    }
    for (index, part) in parts.iter().enumerate().skip(1) {
        if index == parts.len() - 1 {
            if part.is_empty() {
                captures.push(rest);
                return Some(captures);
            }
            captures.push(rest.strip_suffix(part)?);
            return Some(captures);
        }
        let position = rest.find(part)?;
        captures.push(&rest[..position]);
        rest = &rest[position + part.len()..];
    }
    None
}

static BACKEND_TEMPLATES: &[&str] = &[
    "المحرّك رفض الجلسة ({}, {}): {}",
    "المحرّك رفض الجلسة ({}): {}",
    "الحلقة التالية: S{}E{}",
    "بروتوكول المحرّك غير متوافق ({}).",
    "تعذّر الاتصال بـ Easynews: {}",
    "رفض Easynews الطلب (HTTP {}).",
    "تعذّر تشغيل محرّك Usenet: {}",
    "تعذّر فتح NZB في المحرّك: {}",
    "ردّ المحرّك غير صالح: {}",
    "فهرس غير صالح: {}",
];

static BACKEND_KEYS: &[&str] = &[
    "الحلقة التالية: S{}E{}",
    "المحرّك رفض الجلسة ({}): {}",
    "المحرّك رفض الجلسة ({}, {}): {}",
    "المحرّك غير مشغّل.",
    "المحرّك لم يبلّغ عن منفذ صالح.",
    "المحرّك لم يفتح stdout.",
    "المصدر لا يحوي رابطاً قابلاً للتشغيل.",
    "المصدر ليس مصدر Easynews.",
    "المصدر ليس مصدر Usenet.",
    "انتهت مدة طلب Easynews.",
    "بروتوكول المحرّك غير متوافق ({}).",
    "بيانات Easynews غير صحيحة (HTTP 401).",
    "تعذّر الاتصال بـ Easynews: {}",
    "تعذّر تشغيل محرّك Usenet: {}",
    "تعذّر فتح NZB في المحرّك: {}",
    "تنزيل التورنت غير متاح في هذه النسخة.",
    "تنزيل تورنت آخر قيد التنفيذ. انتظر اكتماله أولاً.",
    "رابط التورنت لا يحمل hash.",
    "ردّ المحرّك غير صالح: {}",
    "رفض Easynews الطلب (HTTP 429).",
    "رفض Easynews الطلب (HTTP {}).",
    "فعّل «التورنت (P2P)» من الإعدادات ← التشغيل ثم أعد المحاولة.",
    "فهرس غير صالح: {}",
    "لا مزوّد NNTP مفعّل وصالح. أضف مزوّداً في الإعدادات.",
    "لا يمكن الكتابة إلى محرّك Usenet.",
    "لم يتمكن أي خدمة debrid من حل هذا المصدر.",
    "ليست رابط مشاركة لهذه الخدمة.",
    "محرك P2P (libnuvio_engine.so) غير مثبت مع هذه النسخة.",
    "محرّك Usenet غير موجود. ثبّت nuvio-usenet أو اضبط NUVIO_USENET_ENGINE على مساره.",
    "مصدر التورنت لا يحمل hash.",
    "مصدر غير معروف (أعد البحث)",
    "مصدر غير معروف (أعد البحث).",
    "مصدر يوتيوب غير صالح.",
    "هذا البروفايل مقفل. أدخل رمز PIN للمتابعة.",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_has_key(lang: &str, key: &str) -> bool {
        locale_table(lang)
            .binary_search_by(|entry| entry.0.cmp(key))
            .is_ok()
    }

    #[test]
    fn normalization_and_fallbacks() {
        assert_eq!("pt", normalize_code("pt-BR"));
        assert_eq!("pt-PT", normalize_code("pt-PT"));
        assert_eq!("pt-PT", normalize_code("pt-pt"));
        assert_eq!("en", normalize_code("en-GB"));
        assert_eq!("zh", normalize_code("zh-Hans"));
        assert_eq!("en", normalize_code("xx"));
        assert_eq!("fr", normalize_code("fr-FR"));

        set_language("fr");
        assert_eq!("Supprimer", t("إزالة"));
        set_language("de");
        assert_eq!("Entfernen", t("إزالة"));
        set_language("ar");
        assert_eq!("إزالة", t("إزالة"));
        // Unknown keys fall back to the Arabic source itself.
        assert_eq!("zzz-no-such-string", t("zzz-no-such-string"));
        // Regression: {} templates must actually substitute, in order.
        set_language("en");
        assert_eq!(
            "Status: signed-in · yes",
            t_fmt(
                "الحالة: {} · {}",
                &["signed-in".to_string(), "yes".to_string()]
            )
        );
        // Regression: poisoned Greek/Chinese fallbacks must never come back.
        assert_eq!("Sync now", t("مزامنة الآن"));
        set_language("pt");
        assert_eq!("Copiado ✓", t("تم النسخ ✓"));

        // Regression: Playback/Streams settings strings that were previously missing from
        // the table must translate (English and other languages) instead of passing through.
        set_language("en");
        assert_eq!("User sources only", t("مصادر المستخدم فقط"));
        assert_eq!("IPTV sources", t("مصادر IPTV"));
        assert_eq!("Player", t("المشغّل"));
        assert_eq!("Decoder priority", t("أولوية فك الترميز"));
        assert_eq!("Skip intros", t("تخطي المقدمات"));
        assert_eq!("Reuse last link", t("إعادة استخدام آخر رابط"));
        assert_eq!("Link retention (hours)", t("مدة الاحتفاظ بالرابط (ساعات)"));
        assert_eq!("Auto play mode", t("وضع التشغيل التلقائي"));
        set_language("fr");
        assert_eq!("Sources utilisateur uniquement", t("مصادر المستخدم فقط"));
        assert_eq!("Lecteur", t("المشغّل"));
        assert_eq!("Passer les introductions", t("تخطي المقدمات"));

        // Regression: settings navigation labels (`tr`) must be real translations, not
        // English fallbacks, brand-name mistranslations or all-caps dictionary noise.
        assert_eq!("Über die App", tr("de", "about"));
        assert_eq!("Usenet", tr("fr", "usenet"));
        assert_eq!("À propos de l'application", tr("fr", "app"));
        assert_eq!("Medios", tr("es", "media"));
        assert_eq!("Catalogo", tr("it", "catalog"));
        assert_eq!("Conteúdo", tr("pt", "content"));
        assert_eq!("言語", tr("ja", "language"));

        // Language settings are normalized independently for parsing/fallback.
        assert_eq!("ar", language_from_setting(None));
        assert_eq!("en", language_from_setting(Some("")));
        assert_eq!("en", language_from_setting(Some("en-US")));
        assert_eq!("pt-PT", language_from_setting(Some("pt-pt")));
        assert_eq!("de", language_from_setting(Some("de-AT")));

        // Navigation labels cover representative scripts and directions, and never go empty.
        assert_eq!("الرئيسية", tr("ar", "home"));
        assert_eq!("מסך הבית", tr("he", "home"));
        assert_eq!("首页", tr("zh", "home"));
        assert_eq!("ホーム", tr("ja", "home"));
        assert_eq!("Einstellungen", tr("de", "settings"));
        assert_eq!("Configuración", tr("es", "settings"));
        assert_eq!("Home", tr("xx", "home"));
        assert_eq!("missing-key", tr("fr", "missing-key"));

        set_language("ar");
        assert_eq!(gtk4::TextDirection::Rtl, text_direction());
        assert_eq!(1.0, start_align());
        set_language("he");
        assert_eq!(gtk4::TextDirection::Ltr, text_direction());
        set_language("fr");
        assert_eq!(gtk4::TextDirection::Ltr, text_direction());
        assert_eq!(0.0, start_align());

        // Actual navigation keys used by the sidebar and settings must exist in every table.
        for key in [
            "home",
            "live",
            "search",
            "library",
            "settings",
        ] {
            assert!(
                reference_has_key("en", key),
                "sidebar navigation key {key:?} missing from locale tables"
            );
        }
        for key in crate::gtk_ui::screens::settings::SECTION_IDS
            .iter()
            .chain(
                crate::gtk_ui::screens::settings::GROUPS
                    .iter()
                    .flat_map(|(group, sections)| {
                        std::iter::once(group).chain(sections.iter())
                    }),
            )
        {
            assert!(
                reference_has_key("en", key),
                "settings navigation key {key:?} missing from locale tables"
            );
        }

        // Regression: backend errors surfaced through the UI are translated, including
        // formatted templates, and `t_fmt` localizes arguments that are backend errors.
        set_language("en");
        assert_eq!("The engine is not running.", localize("المحرّك غير مشغّل."));
        assert_eq!("Invalid index: broken", localize("فهرس غير صالح: broken"));
        assert_eq!("plain text", localize("plain text"));
        assert_eq!(
            "Download failed: Invalid index: broken",
            t_fmt("تعذّر التنزيل: {}", &["فهرس غير صالح: broken".to_string()])
        );
        set_language("fr");
        assert_eq!("Le moteur ne tourne pas.", localize("المحرّك غير مشغّل."));
        assert_eq!("Échec du téléchargement : Index invalide : broken", t_fmt("تعذّر التنزيل: {}", &["فهرس غير صالح: broken".to_string()]));
        set_language("ar");
        assert_eq!("المحرّك غير مشغّل.", localize("المحرّك غير مشغّل."));
    }

    #[test]
    fn generated_tables_are_complete_and_localized() {
        fn has_arabic(text: &str) -> bool {
            text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
        }
        let reference = locale_table("en");
        for lang in LANGS {
            let table = locale_table(lang);
            assert_eq!(table.len(), reference.len(), "entry count mismatch for {lang}");
            let mut previous: Option<&str> = None;
            for (index, &(key, value)) in table.iter().enumerate() {
                if let Some(prev) = previous {
                    assert!(prev < key, "table for {lang} is not sorted at {key:?}");
                }
                previous = Some(key);
                assert_eq!(key, reference[index].0, "key mismatch for {lang} at {index}");
                assert!(!value.is_empty(), "empty translation for {lang} {key:?}");
                assert!(
                    !(lang != "ar" && lang != "ur" && has_arabic(value)),
                    "Arabic text leaked into {lang} for {key:?}: {value:?}"
                );
                assert_eq!(
                    key.matches("{}").count(),
                    value.matches("{}").count(),
                    "placeholder mismatch for {lang} {key:?}: {value:?}"
                );
            }
        }
        for key in NAV_KEYS {
            assert!(
                reference.iter().any(|(k, _)| k == key),
                "navigation key {key:?} missing from locale tables"
            );
            assert!(
                reference.binary_search_by(|entry| entry.0.cmp(key)).is_ok(),
                "locale tables are not sorted for navigation key {key:?}"
            );
        }
    }
}
