# خطة نقل الميزات الناقصة من NuvioAstragtk4 إلى NuvioDesktop-rs

- **الهدف:** نقل كل الميزات الموجودة في `F:\home\ahmed\Downloads\NuvioAstragtk4` (Nuvio Astra / Nuvio GTK4) وغير الموجودة في `D:\opencode\NuvioDesktop-rs` (Nuvio RD / GPUI).
- **المرجع (قراءة فقط):** `F:\home\ahmed\Downloads\NuvioAstragtk4`
- **الهدف (تنفيذ):** `D:\opencode\NuvioDesktop-rs`
- **التاريخ:** 2026-12-28
- **الحالة:** قيد التنفيذ.
- **القرارات المعتمدة من المستخدم (2026-12-28):**
  1. DoH: الافتراضي `cloudflare` بنفس أسلوب Astra.
  2. Anime4K/تحسين الصورة: على كل المنصات.
  3. IPTV: محلي ومشفّر فقط كما في Astra (بلا مزامنة سحابية).
  4. شاشة EPG ومشغل المعاينة المصغّر: ضمن نفس الدفعة.
- **التقدم:**
  - WP1 (DoH): ✅ منفّذ ومختبر (اختبارات nuvio-net وnuvio-storage).
  - WP2 (title_names + TMDB-first aliases + elCinema): ✅ منفّذ ومختبر (nuvio-core، nuvio-metadata، nuvio-engines usenet).
  - WP3 (تحسين الصورة والحركة): ✅ النواة + الشيدرات + الإعدادات + لوحة المشغل + watchdog، ومختبرة الوحدات.
  - WP4 (Live TV/IPTV): ✅ النواة + الخدمات + شاشة Live TV (قنوات/دليل/مباريات/Xtream/إدارة) + دمج Xtream VOD في المصادر + تخزين مشفّر. غير منفّذ: نافذة معاينة مصغّرة منفصلة، واقتراح القناة الناقلة لكل مباراة من الـEPG.
  - WP5 (Easynews): ✅ core + الدمج في المصادر والتشغيل + صفحة الإعدادات (تحت Settings → Services → Integrations → Easynews) + اختبارات المحرك.

### ملفات WP1–WP3 وWP5 المنفّذة (ملخص سريع)

- **WP1:** `crates/nuvio-net/src/doh.rs`، `crates/nuvio-storage/src/dns_prefs.rs`، `apps/desktop-gpui/src/services/dns.rs`، `apps/desktop-gpui/src/desktop/settings/network.rs`، وربط resolver في `nuvio-net` (ipv4_first/target_guard) و`nuvio-engines`/`nuvio-sync`/`nuvio-party`/`shared`.
- **WP2:** `crates/nuvio-core/src/title_names.rs`، `crates/nuvio-metadata/src/tmdb/search_titles.rs`، `crates/nuvio-metadata/src/title_search.rs`، دمج في `apps/desktop-gpui/shared/src/usenet_platform.rs` و`crates/nuvio-engines/src/usenet/service.rs` (محاولات alias لاتينية).
- **WP3:** `crates/nuvio-core/src/picture.rs`، `crates/nuvio-player/src/{picture,visuals}.rs` + `src/shaders/anime4k/*`، تعديلات `mpv_session.rs` و`player.rs` (Command Picture/PictureCompare + Watchdog)، `services/settings.rs` (video_enhancement/motion_smoothing/video_picture)، صفحة `desktop/settings/playback.rs` → Image quality، ولوحة Picture داخل المشغل في `hud/panels.rs` + `hud/rails.rs` + `hud.rs` + `main.rs`.
- **WP4:** crate جديدة `crates/nuvio-iptv` (`channels.rs`, `m3u.rs`, `epg.rs`, `xtream.rs`, `matches.rs`)، `apps/desktop-gpui/src/services/iptv.rs`، `apps/desktop-gpui/src/desktop/live_tv.rs`، دمج Xtream VOD في `services/stream_search.rs`، قسم `Section::LiveTv` في الشريط الجانبي/العلوي (`shell.rs`, `topbar.rs`, `assets/nav/live-tv.svg`)، وفتح القنوات في `main.rs::open_live_channel`.
- **WP5:** `crates/nuvio-engines/src/usenet/easynews.rs`، `crates/nuvio-core/src/streams.rs` (`StreamEasynews` + `StreamItem.easynews`)، `apps/desktop-gpui/src/services/easynews.rs`، دمج البحث في `services/stream_search.rs`، التشغيل في `services/engine.rs` + `services/usenet.rs::prepare_easynews` + `tracking/src/news.rs::open_release`، صفحة `desktop/settings/easynews.rs`، وتشفير المفاتيح عبر `crates/nuvio-storage/src/secrets.rs`.
- **اختبارات جديدة ناجحة:** nuvio-core (title_names + picture)، nuvio-metadata، nuvio-engines usenet + easynews، nuvio-player (visuals/picture/watchdog)، nuvio-storage. ملاحظة: اختبار `nuvio-net::media_download::tests::pause_retains_partial_then_range_finishes_atomically` يفشل على النسخة الأصلية أيضًا (عابر/بيئي وغير مرتبط بالتعديلات).

> ملاحظة: `NuvioDesktop-rs` هو مشروع مستقل بـ GPUI + libmpv، وفيه أصلًا معظم ميزات Nuvio Desktop الأصلية.
> المطلوب هو **نقل السلوك والميزات** من مشروع Astra/GTK4 وإعادة تنفيذها بمعمارية `NuvioDesktop-rs` (GPUI + crates الحالية)، وليس نسخ كود GTK4 إلى مشروع GPUI.

---

## 1. المنهجية

1. لكل ميزة: تُنقل **المنطق** إلى أنسب crate حالية (أو crate جديدة عند الحاجة)، ثم تُربط بواجهة GPUI وبتخزين الإعدادات والترجمة.
2. لا يُنقل كود GTK4/WebView ولا تُضاف تبعيات `gtk4`/`tauri`.
3. تُحفظ أنماط `NuvioDesktop-rs`: `option_env!` للإعدادات المدمجة، SQLite عبر `nuvio-storage`، الأسرار عبر `nuvio-secret-store`، الاختبارات داخل الوحدات + اختبارات عزل دون شبكة، والترجمة عبر `assets/i18n/*.json` + `locale::tr`.
4. كل حزمة عمل تُسلَّم مع: `cargo build` + `cargo test` ناجحين على Windows، ومفاتيح i18n في `en.json` و`ar.json` (والباقي يسقط للإنجليزية).
5. الميزات الجديدة لهذا التطبيق **لا تُضاف** إلى `crates/nuvio-sync/src/settings_blob.rs` (المزامنة السحابية) إلا إذا ثبت أن نسخة Astra تزامنها؛ الافتراضي: إعدادات محلية لكل بروفايل.

---

## 2. جرد الفجوات المؤكدة

| # | الميزة | في NuvioAstragtk4 | في NuvioDesktop-rs اليوم | الأولوية |
|---|--------|-------------------|---------------------------|---------|
| 1 | **DNS-over-HTTPS (DoH)** | `crates/nuvio-core/src/net.rs` (427 سطر) + `services/network.rs` + صفحة إعدادات | غير موجودة إطلاقًا (`nuvio-net` يستخدم DNS النظام فقط + `Ipv4FirstResolver` + `GuardedResolver`) | عالية (صغيرة ومؤثرة) |
| 2 | **البحث العربي ومطابقة العناوين/الإصدارات** (`title_names`) | `crates/nuvio-app/src/services/title_names.rs` (1597 سطر) + تعديلات `tmdb.rs`/`meta.rs` + ربطها بـ streams/details/usenet/xtream | لا يوجد تطبيع عربي ولا Franco/Arabizi ولا elCinema ولا أولوية بدائل TMDB؛ بحث المصادر يستخدم العنوان كما هو | عالية |
| 3 | **تحسين الصورة والحركة في المشغل** | `crates/nuvio-player/src/{picture,levels,visuals,enhance}.rs` + 18 shader Anime4K + قوائم المشغل | لا Anime4K ولا مؤثرات (حدة/تنعيم/إزالة تشويش/تفتيح) ولا تحكم ألوان (سطوع/تباين/تشبع/جاما/تدرج) ولا Motion (Steady/Fluid)؛ الموجود فقط RTX VSR/HDR و`deband`/`scale` ثابتة | عالية |
| 4 | **البث المباشر IPTV / Live TV** | `crates/nuvio-app/src/services/{livetv,m3u,epg,matches}.rs` + `apps/nuvio-gtk4/src/gtk_ui/xtream.rs` + شاشة `screens/livetv.rs` (~1946 سطر) + دمج Xtream VOD في شاشة المصادر | غير موجودة إطلاقًا (لا قنوات إضافات `tv`، لا M3U، لا Xtream، لا EPG، لا مباريات، ولا تبويب Live TV) | عالية (الأكبر) |
| 5 | **Easynews كمصدر مباشر** | `crates/nuvio-app/src/services/easynews.rs` (712 سطر) + واجهة في إعدادات Usenet والمصادر | Usenet (NNTP/Newznab) موجود، لكن Easynews غير موجود (لا بحث Easynews ولا مرحّل NZB المحلي) | متوسطة |

### مؤكد أنه موجود أصلًا في NuvioDesktop-rs (لا يحتاج نقلًا)

- مصادر التخطي: IntroDB + AniSkip + Anime-Skip + الطوابع الزمنية (`shared/src/skip_segments.rs`).
- RTX Video Super Resolution / RTX HDR، فلاتر الفيديو الأساسية، PiP، Next Episode، الترجمة والمزامنة الصوتية (AutoSync/AudioSync)، وWhisper.
- مصادر مخصصة للبوسترات (`desktop/own_posters.rs`)، معاينات التمرير والتريلر، المجموعات، التنزيلات، خوادم الوسائط، Debrid، P2P، Usenet، Party، التقويم، Discord، العضوية.
- زر تحديث المصادر (force refresh) موجود في `services/stream_search.rs` (عامل `force`) و`desktop/streams.rs` (`refresh_visible_streams`).
- فحص تحديثات التطبيق: **فحص فقط** في المشروعين (لا تثبيت تلقائي في GTK4 أيضًا) — لا شيء يُنقل الآن.

### أمور خاصة بـ GTK4 لا تُنقل

- شاشة الإقلاع المتحركة (`launch.webp`)، إصلاح PiP الخاص بـ GTK، تغليف .deb/NSIS/macOS، تعديلات اتجاه النصوص الخاصة بـ GTK.

---

## 3. حزم العمل التفصيلية

### WP1 — DNS-over-HTTPS (DoH)

**المرجع في Astra:** `crates/nuvio-core/src/net.rs`، `crates/nuvio-app/src/services/network.rs`، إعدادات الشبكة في `apps/nuvio-gtk4/src/gtk_ui/screens/settings.rs` (~2270–2370).

**السلوك المطلوب:**
- إعداد عام على مستوى التطبيق (ليس لكل بروفايل): `DnsConfig { mode: off | cloudflare | google | quad9 | custom, custom_url }`، الافتراضي `cloudflare` (مطابق لـ Astra).
- مزوّدات جاهزة: Cloudflare `https://cloudflare-dns.com/dns-query`، Google `https://dns.google/resolve`، Quad9 `https://dns.quad9.net:5053/dns-query`، أو رابط DNS JSON مخصص (يجب أن يبدأ بـ `https://`).
- `DohResolver` ينفّذ `reqwest::dns::Resolve`: يسأل المزوّد عبر HTTPS (DNS JSON)، يخزّن النتائج مؤقتًا 10 دقائق، ويسقط إلى DNS النظام عند الفشل. TLS/SNI يبقيان على اسم المضيف الأصلي.
- أسماء محلية (`localhost`، `*.local`، أسماء بلا نقطة) لا تمر أبدًا عبر DoH.
- متغيرات بيئة للتجاوز: `NUVIO_DOH_URL` (مزوّد مخصص)، `NUVIO_DOH_OFF` (تعطيل)، `NUVIO_DOH_POISONED` (عناوين إضافية تُعدّ مسمومة).
- تغيير الإعداد من الواجهة يُطبَّق فورًا.

**أماكن التنفيذ في NuvioDesktop-rs:**
- وحدة جديدة `crates/nuvio-net/src/doh.rs` (الإعداد + resolver + الكاش + اختبارات الوحدة).
- `crates/nuvio-net/src/lib.rs`: ربط DoH داخل `HttpClient` وكل البُناة (`new`, `with_resolver`, `with_read_timeout`, `api`, `guarded*`, `build_download_client`)، مع الحفاظ على `Ipv4FirstResolver` و`GuardedResolver` (تُطبَّق حماية `LocalTargetGuard` على عناوين DoH أيضًا).
- `crates/nuvio-net/src/target_guard.rs` و`ipv4_first.rs`: استخدام دالة حلّ مشتركة تفضّل DoH ثم DNS النظام.
- تمرير نفس الـ resolver لكل مواضع بناء `reqwest::Client::builder()` (12 موضعًا): `nuvio-net/media_download.rs`، `nuvio-engines/servers/relay.rs`، `nuvio-engines/usenet/newznab/client.rs`، `usenet/nntp/tuner.rs`، `nuvio-engines/plugins.rs`، `nuvio-party/api.rs`، `nuvio-sync/{backend,server}.rs`، `nuvio-player/autosync/source.rs`، `shared/{external_player,plugins}.rs`.
- إعدادات: صفحة جديدة **Settings → Network** (ضمن `desktop/settings.rs` routing + `desktop/settings/search.rs` + ملف `desktop/settings/network_dns.rs`) مع تخزين عام (قاعدة الإعدادات العامة) واستدعاء `set_dns_config` عند الإقلاع وعند التغيير.
- المفاتيح الجديدة في `assets/i18n/en.json` و`ar.json` و`apps/desktop-gpui/locales.keys`.

**الاختبارات ومعيار القبول:**
- اختبارات وحدة لتحليل رد DNS JSON، الكاش/انتهاء TTL، تجاوز الأسماء المحلية، التطبيع والتحقق من الرابط المخصص.
- اختبار أن `DohConfig::off` يعيد سلوك DNS النظام السابق حرفيًا.
- اختبارات `target_guard` و`ipv4_first` الحالية تبقى خضراء.

**التقدير:** 0.5–1 يوم.

---

### WP2 — البحث العربي ومطابقة العناوين والإصدارات (`title_names`)

**المرجع في Astra:** `crates/nuvio-app/src/services/title_names.rs` (1597 سطرًا)، تعديلات `services/tmdb.rs`، `nuvio-core/src/meta.rs`، الربط في `apps/nuvio-gtk4/src/gtk_ui/screens/{streams,details,usenet_settings}.rs` و`xtream.rs`، وآخر commits: `7f97854` (TMDB-first aliases) و`fa112ad`/`6d29aff` (iptv/episode matching/title_names).

**السلوك المطلوب:**
- تطبيع عربي (إزالة التشكيل والتطويل، توحيد الهمزات/الياء/التاء المربوطة، ضغط المسافات).
- توليد بدائل Franco/Arabizi (حتى 8 بدائل) وطي الحروف اللاتينية المشكولة.
- `base_search_title`: حذف زخارف الكتالوج الملحقة بعد `·` أو `|` (مثل `الكذبة · ترتيب شاهد`).
- `original_title_forms`: صيغ العنوان الأصلي/البديل/الترجمات من TMDB.
- `elcinema_names`: جلب الاسم الإنجليزي للعمل العربي من elCinema (كاش؛ الفشل/المهلة لا يُخزَّن؛ يُستخدم كاحتياطي في الخلفية).
- **أولوية TMDB** في البدائل قبل Franco/المحلي، وجلب العناوين المشتركة مرة واحدة لكل نافذة مصادر مع انتظارات قصيرة، وجلب مسبق من صفحة التفاصيل (TMDB + elCinema) لتقليل زمن فتح المصادر.
- تحليل توقيت الإصدار: `S01E02`، `1x02`، `Season 1 Episode 2`، والعربية `الحلقة 2` / `الموسم 1`، مع فصل العنوان عن وسم الحلقة/الموسم.
- مطابقة هيكلية للعناوين (`skeleton_tokens` / `skeleton_covers` / `title_matches`) ونظام نقاط كتالوج (`CatalogMatcher` + `catalog_match_score` + `timing_matches`) لاستخدامه في مطابقة مصادر Usenet/Easynews/IPTV VOD.

**أماكن التنفيذ في NuvioDesktop-rs:**
- منطق نقي جديد في `crates/nuvio-core/src/title_names.rs` (بدون شبكة؛ يُصدَّر من `nuvio-core`).
- الجزء الشبكي (TMDB + elCinema) في `crates/nuvio-metadata` (استخدام `nuvio-net::HttpClient` الموجود + كاش موحد)، مع دعم إعدادات TMDB الحالية (`nuvio_metadata::tmdb`).
- الربط في `apps/desktop-gpui/src/services/stream_search.rs` (بناء استعلامات البحث للمزوّدات: addons/usenet/plugins مع البدائل) وفي `shared/src/usenet_platform.rs` و`services/usenet.rs`.
- جلب مسبق في مسار فتح التفاصيل (`desktop/details/open.rs` / `desktop/details.rs`).
- جهوزية للاستخدام لاحقًا في WP4 (مطابقة Xtream VOD في نافذة المصادر) وفي WP5 (بحث Easynews).
- عند البحث العربي: لا تُرسل كل البدائل دفعة واحدة؛ تُرتَّب (TMDB أولًا ثم Franco ثم elCinema) وتُستخدم بحد أقصى محدود لكل نافذة مع كاش.

**الاختبارات ومعيار القبول:**
- نقل/كتابة اختبارات وحدة لكل: التطبيع العربي، Franco، base_search_title، parse_release_timing (عربي/إنجليزي)، skeleton_covers، CatalogMatcher.
- اختبارات عزل (بدون شبكة) لترتيب البدائل وسلوك انتهاء المهلة وعدم تخزين الفشل.
- اختبارات `stream_search` الحالية تبقى خضراء، مع اختبار جديد يثبت أن بحث عنوان عربي يرسل بديلًا لاتينيًا/إنجليزيًا للمزوّد.

**المخاطر:** الاعتماد على scraping elCinema (هشّ) — يجب أن يبقى احتياطيًا دائمًا وألا يعطّل البحث عند فشله.

**التقدير:** 3–4 أيام.

---

### WP3 — تحسين الصورة والحركة في المشغل (Anime4K / مؤثرات / ألوان / Motion)

**المرجع في Astra:**
- `crates/nuvio-player/src/picture.rs` (245 سطرًا: مستويات `Enhancement`: Movies / AnimeFast / AnimeQuality؛ `AnimeMode` Auto/A/B/C؛ `Picture` (denoise, deblur, thin, darken + brightness/contrast/saturation/gamma/hue)؛ سلسلة الشيدرات حسب الدقة؛ `TUNED`/`MOVIES`).
- `crates/nuvio-player/src/shaders/anime4k/*.glsl` (18 ملفًا + LICENSE MIT، واثنان Unlicense) — تُنسخ كما هي مع ذكر الترخيص في `attributions`.
- `levels.rs` (Motion: Off/Steady/Fluid → `video-sync`/`interpolation`/`tscale`/`interpolation-threshold`).
- `visuals.rs` (تطبيق الخيارات و`change-list glsl-shaders` بعد معرفة دقة الفيديو؛ إعادة التطبيق عند تحميل ملف جديد؛ `compare` يعرض الصورة الأصلية).
- `enhance.rs` (Tuner + watchdog: مراقبة `frame-drop-count`/`avsync`/`estimated-vf-fps`/السرعة؛ خفض تلقائي للحركة ثم التحسين ثم الصورة عند تجاوز الحدود؛ تعليق الحركة عند تصغير النافذة؛ مقارنة «اضغط باستمرار»).
- واجهة القوائم في `apps/nuvio-gtk4/src/gtk_ui/player_menus.rs` (4 صفحات: الجودة/المؤثرات/اللون/الحركة).

**السلوك المطلوب:**
- **الجودة:** إيقاف / أفلام / أنمي سريع / أنمي عالي (A/B/C + Auto حسب الدقة)، بدون Anime4K فوق 1080p أو عرض > 2048 (يبقى الاختيار محفوظًا).
- **المؤثرات:** Denoise / Deblur / Thin / Darken — 3 درجات لكل منها (تعديل ثوابت `#define` في الشيدر).
- **اللون:** Brightness / Contrast / Saturation / Gamma / Hue ضمن حدود (±50 كما في Astra) مع إمكانية الرجوع للافتراضي.
- **الحركة:** Off / Steady / Fluid مع خيار معدل الإطارات/المقارنة.
- **التعايش مع RTX VSR/HDR:** عند تشغيل Anime4K يُعطَّل RTX VSR تلقائيًا (كما في Astra) والعكس.
- **المقارنة:** زر «اضغط للمقارنة» يعرض الصورة الأصلية مؤقتًا.
- **الحماية:** watchdog يخفض تلقائيًا عند تدهور الإطارات/التزامن الصوتي، ويوقف الحركة عند تصغير النافذة؛ وعلى Windows تُستخدم `d3d11-flip=no` عند تشغيل الحركة لأن نموذج flip لا يضبط الإيقاع (نفس مشكلة Astra المقيسة).
- **التخزين:** لكل بروفايل ضمن إعدادات التشغيل: `video_enhancement`، `motion_smoothing`، و`picture` (محلي، غير مزامن سحابيًا افتراضيًا).

**أماكن التنفيذ في NuvioDesktop-rs:**
- `crates/nuvio-player/src/picture.rs` + `levels.rs` + `shaders/anime4k/` (نقل المنطق والشيدرات مع الاختبارات).
- `crates/nuvio-player/src/mpv_session.rs`: تطبيق الخيارات في `build_mpv_options` + دوال وقت التشغيل (`apply_picture/enhancement/motion/compare`) اعتمادًا على `set_string` و`command` الموجودتين (سطرا 948/952).
- حاقن الحركة/الإيقاع + الـ watchdog في مسار تشغيل Windows (`apps/desktop-gpui/src/player.rs` + `shared/src/player_host*` أو `crates/nuvio-player/src/mpv_session.rs` حسب مكان حلقة الأحداث)، مع مراعاة `IsIconic` والتركيز.
- الإعدادات: `crates/nuvio-core/src/player.rs` (`PlayerInitConfig` + نسخة `Enhancement`/`Motion`/`Picture`)، `crates/nuvio-core/src/player_settings.rs`، `apps/desktop-gpui/src/services/settings.rs` (مفاتيح `video_enhancement`, `motion_smoothing`, `picture` + `PlaybackPreferences`)، و`apps/desktop-gpui/src/desktop/settings/playback.rs` (قسم «تحسين الصورة»).
- واجهة المشغل: `apps/desktop-gpui/src/desktop/player_drawers.rs` (زر ولوحة تحسين الصورة بأقسامها الأربعة + المقارنة) و`developer/player.rs`، بنفس نمط `hold_speed.rs` للمقارنة.
- الترخيص: إضافة Anime4K إلى `desktop/attributions.rs`/الملفات المخصصة.
- مفاتيح i18n في `en.json` و`ar.json`.

**الاختبارات ومعيار القبول:**
- اختبارات وحدة لاختيار سلسلة الشيدرات (دقة/وضع/درجة آثار)، حدود الألوان، خريطة خيارات mpv لكل مستوى Motion.
- اختبارات عزل لـ watchdog (قيم إطارات/av تسبب خفضًا، وقيم سليمة لا تفعل).
- اختبار أن تشغيل Anime4K يطفئ RTX VSR.
- تشغيل يدوي على Windows بفيديو مولّد: تبديل المستويات أثناء التشغيل، المقارنة، عدم انهيار عند ملف 4K.
- `cargo build --locked` + `cargo test --locked` أخضران، بما فيه اختبارات المشغل الحالية.

**المخاطر:** الحركة على GPUI (D3D11) حساسة لنموذج العرض — تُختبر أولًا كتجربة معزولة قبل دمجها في الواجهة؛ على Linux/macOS تُطبَّق الخيارات حيث يدعم مسار libmpv الشيدرات، مع توثيق أي قيود.

**التقدير:** 3–4 أيام.

---

### WP4 — البث المباشر IPTV / Live TV

**المرجع في Astra:**
- `crates/nuvio-app/src/services/livetv.rs` (359): قنوات من كتالوجات `tv` للإضافات (حتى 5 صفحات لكل كتالوج)، هوية القناة `<addon>|<type>|<meta id>` (نفس مفتاح الأصل لترحيل المفضلة)، دمج المكرر، تصنيفات `genre` مع «أخرى»، وروابط M3U في الذاكرة.
- `m3u.rs` (255): تحليل M3U (حد 40MB و20,000 قناة)، `group-title`، `tvg-logo`، ترويسات `#EXTVLCOPT`/`#EXTHTTP`، دعم ملف محلي أو رابط.
- `epg.rs` (337): دليل البرامج من وصف ميتا القناة (نافذة −6h..+24h، حتى 64 قناة، طلب قناة واحدة فقط عند اختيارها).
- `matches.rs` (573): مباريات مباشرة من ESPN scoreboard العام (بدون مفتاح) + مطابقة القناة الناقلة عبر EPG حول وقت البدء.
- `xtream.rs` (~1058 في تطبيق GTK): بوابات Xtream Codes (live/VOD/series)، المصادقة `player_api.php`، التصنيفات، القنوات، الأفلام، الحلقات، تاريخ الانتهاء، استنتاج البوابة من الرابط، كاش VOD، بحث VOD ومطابقة عناوينه لتظهر كمصادر في نافذة المصادر.
- شاشة `screens/livetv.rs` (~1946): عرض القنوات/التصنيفات/البحث/المفضلة، شاشة EPG، تبويب المباريات، إدارة البوابات، تصفح Xtream (قنوات/أفلام/مسلسلات وحلقات)، ترتيب التصنيفات والقنوات، سطر البرنامج الحالي، ومشغل معاينة مصغّر (تشغيل/إيقاف/كتم/صوت + انتقال لملء الشاشة بنفس المشغل).
- التخزين: بوابات Xtream وقوائم M3U محفوظة محليًا (بيانات البوابات حساسة: يوزر/باسورد).

**المرحلة 4أ — النواة والبيانات:**
- crate جديدة `crates/nuvio-iptv` (تُسجَّل في `Cargo.toml` الجذر + `apps/desktop-gpui/Cargo.toml`) وتعتمد `nuvio-net`/`nuvio-addons`/`nuvio-core::title_names`:
  - `channels.rs` (قنوات الإضافات + الدمج + التصنيفات + المفضلة).
  - `m3u.rs` (تحليل + قنوات + ترويسات).
  - `xtream.rs` (عميل البوابة: مصادقة/تصنيفات/بث/أفلام/مسلسلات/حلقات/انتهاء/بحث + استنتاج الرابط).
  - `epg.rs` (دليل الإضافات + دليل Xtream إن توفر).
  - `matches.rs` (ESPN + مطابقة القنوات).
- التخزين في `crates/nuvio-storage` (جداول/مفاتيح جديدة للبوابات والقوائم والمفضلة) مع تشفير بيانات البوابات/روابط الاشتراك عبر `nuvio-secret-store` (لا نص صريح في SQLite ولا في قاعدة المزامنة).
- الأنواع العامة (قناة/برنامج/مباراة/عنصر VOD) تُصدَّر من `nuvio-iptv`.

**المرحلة 4ب — طبقة التطبيق:**
- `apps/desktop-gpui/src/services/iptv.rs` (تحميل القنوات مع كل الإضافات، إدارة البوابات/القوائم، كاش VOD، تحويل اختيار القناة إلى طلب تشغيل بالمصادر/الترويسات الصحيحة).
- `shared/src/iptv*.rs` للأنواع/المطابقة المشتركة مع نافذة المصادر.
- دمج Xtream VOD في بحث المصادر (`services/stream_search.rs` + `desktop/streams.rs`): نتائج البوابة كمزوّد إضافي مع مطابقة `CatalogMatcher` من WP2.

**المرحلة 4ج — الواجهة (GPUI):**
- إضافة `Section::LiveTv` (أو `Page::LiveTv`) في `desktop.rs` + الشريط الجانبي/العلوي (`desktop/shell*`/`navigation.rs`) + مفاتيح `compose_nav_live_tv`.
- شاشة جديدة `desktop/livetv/` (قائمة القنوات + التصنيفات + البحث + المفضلة، EPG، المباريات، إدارة البوابات/القوائم، تصفح Xtream: أفلام/مسلسلات/حلقات) بنفس هوية GPUI الحالية.
- مشغل المعاينة المصغّر: يبدأ كمرحلة ثانية (بعد عمل الشاشة والتشغيل الكامل) عبر نفس مسار فتح المشغل مع نافذة/سطح معاينة.
- صفحة إعدادات/حوارات: إضافة بوابة Xtream (الاسم/السيرفر/المستخدم/كلمة المرور + استنتاج من URL)، إضافة قائمة M3U (رابط أو ملف محلي).
- مفاتيح i18n في `en.json` و`ar.json` + فهرس بحث الإعدادات.

**الدعم والاختبارات:**
- اختبارات وحدة: M3U (ترويسات/تصنيفات/حدود/ملف تالف)، Xtream (JSON مصطنع للمصادقة/التصنيفات/البث/الحلقات/انتهاء الحساب)، EPG (نصوص عربية/برتغالية كما في المرجع)، matches (بيانات ESPN مصطنعة)، المفضلة والدمج.
- اختبار عزل لتدفق «فتح صفحة Live TV → تحميل القنوات → اختيار قناة → طلب التشغيل» بخادم loopback.
- عدم تسرب بيانات البوابة في السجلات؛ فحص `log_privacy`.
- لا كسر لاختبارات الإضافات/المصادر الحالية.

**المخاطر:** حجم الواجهة كبير (إعادة بناء شاشة GTK ضخمة بـ GPUI)؛ لذلك التقسيم 4أ/4ب/4ج إلزامي بمراجعة بعد كل مرحلة.

**التقدير:** 8–12 يومًا (4أ: 3، 4ب: 2–3، 4ج: 4–6).

---

### WP5 — Easynews كمصدر مباشر

**المرجع في Astra:** `crates/nuvio-app/src/services/easynews.rs` (712 سطرًا) + `usenet_settings.rs` + `streams.rs`.

**السلوك المطلوب:**
- مزوّد مدمج باسم `Easynews` يظهر في المصادر وفي قسم Usenet.
- إعدادات لكل بروفايل: اسم المستخدم/كلمة المرور، تصفية الحجم الأدنى، وإعدادات الترتيب/التصنيف كما في المرجع (مخزنة مشفرة عبر `nuvio-secret-store`).
- البحث عبر `GET https://members.easynews.com/1.0/global5/search.html` بترويسة Basic Auth و`RSS 2.0`، وتحويل النتائج إلى `StreamItem` (مع بيانات `hit_from_stream` / `stream_of` لإعادة فتح النتيجة).
- مرحّل محلي صغير: `GET /nzb/<token>` يحوّل إلى `POST https://members.easynews.com/2.0/api/dl-nzb` بنفس بيانات الدخول، لأن محرك Usenet يجلب NZB عبر GET فقط.
- دمج نتائج Easynews في بحث المصادر/Usenet والاستفادة من بدائل WP2 (بحث عربي).

**أماكن التنفيذ في NuvioDesktop-rs:**
- `crates/nuvio-engines/src/usenet/easynews.rs` (عميل البحث + تحليل RSS + بناء StreamItems + المرحّل المحلي باستخدام نفس نمط `servers/relay.rs`).
- ربط المحرك في `apps/desktop-gpui/shared/src/usenet*.rs` و`services/usenet.rs` و`services/stream_search.rs` (مصدر إضافي عند تفعيل Easynews).
- إعدادات: قسم Easynews في `desktop/settings/usenet.rs` + مفاتيح جديدة في `services/settings.rs` + i18n.
- حفظ الاعتماديات عبر `nuvio-secret-store` (لا نص صريح).

**الاختبارات ومعيار القبول:**
- اختبارات تحليل RSS بعينات (أسماء/أحجام/روابط) + `display_name` + بناء/استرجاع StreamItem.
- اختبار المرحّل المحلي (طلب GET → تحقق من POST الصحيح) دون شبكة خارجية.
- اختبار أن تعطيل Easynews لا يغيّر نتائج Usenet الحالية.

**التقدير:** 2–3 أيام.

---

## 4. ترتيب التنفيذ

| المرحلة | الحزم | لماذا هذا الترتيب | المدة التقديرية |
|---------|-------|-------------------|------------------|
| **المرحلة 1** | WP1 (DoH) | أصغر وأسرع قيمة، مستقلة، تُفيد كل الشبكة | 0.5–1 يوم |
| **المرحلة 2** | WP2 (title_names) | تحتاجها WP4 (مطابقة Xtream VOD) وWP5 (بحث Easynews) | 3–4 أيام |
| **المرحلة 3** | WP3 (تحسين الصورة) + WP5 (Easynews) | مستقلتان عن بعضهما؛ يمكن تنفيذ WP5 بالتوازي بعد WP2 | 3–4 + 2–3 أيام |
| **المرحلة 4** | WP4أ (نواة IPTV + تخزين) | بيانات ومنطق قابل للاختبار بلا واجهة | 3 أيام |
| **المرحلة 5** | WP4ب (خدمات + دمج المصادر) | ربط النواة بتطبيق GPUI | 2–3 أيام |
| **المرحلة 6** | WP4ج (شاشة Live TV + مشغل المعاينة) | أكبر عمل واجهة | 4–6 أيام |

بعد كل مرحلة: `cargo build --locked` + `cargo test --locked` + `cargo clippy` (على الأقل للوحدات المتأثرة) + تحديث `docs/gpui/CURRENT.md`/توثيق مستقل.

**إجمالي تقديري:** 15–22 يوم عمل.

---

## 5. ما لا يُنقل (لتجنب الالتباس)

- أي كود خاص بـ GTK4 أو WebView2 أو Tauri.
- مصادر تخطي المقدمة/النهاية (IntroDB + AniSkip + Anime-Skip + الطوابع الزمنية) — موجودة في `apps/desktop-gpui/shared/src/skip_segments.rs`.
- RTX VSR / RTX HDR — موجودة في `crates/nuvio-player/src/mpv_session.rs`.
- البوسترات المخصصة والأغلفة المتحركة — موجودة في `own_posters.rs` و`art/moving.rs`.
- فحص التحديثات (موجود في الاثنين ولا يوجد تثبيت تلقائي في GTK4).
- شاشة الإقلاع المتحركة وإصلاحات GTK/PiP وتغليف Linux/macOS.

---

## 6. القرارات المطلوبة قبل بدء كل حزمة

1. **WP1:** هل يبقى الافتراضي `cloudflare` كما في Astra أم `off` احترامًا لسلوك D الحالي؟ (المقترح: `off` افتراضيًا في D لتجنب تغيير سلوك الشبكة دون طلب، مع إتاحة cloudflare في صفحة Network.)
2. **WP3:** هل تُطبَّق Anime4K على Linux/macOS أيضًا أم Windows أولًا؟ (المقترح: Windows أولًا ثم تعميم الخيارات حيث يدعمها مسار libmpv.)
3. **WP4:** هل نحتاج مزامنة سحابية للقنوات المفضلة/بوابات Xtream؟ (المقترح: لا — محلية مشفرة فقط كما في Astra.)
4. **WP4:** هل تُنقل شاشة EPG الكاملة ومشغل المعاينة المصغّر في نفس الدفعة أم كتحسين لاحق؟ (المقترح: ضمن WP4ج لكن على مرحلتين.)

---

## 7. المراجع الرئيسية في NuvioAstragtk4

- `crates/nuvio-core/src/net.rs` — DoH.
- `crates/nuvio-app/src/services/title_names.rs` + `tmdb.rs` — البحث العربي/المطابقة.
- `crates/nuvio-player/src/{picture,levels,visuals,enhance}.rs` + `shaders/anime4k/` — تحسين الصورة والحركة.
- `crates/nuvio-app/src/services/{livetv,m3u,epg,matches}.rs` + `apps/nuvio-gtk4/src/gtk_ui/{xtream.rs,screens/livetv.rs}` — Live TV/IPTV.
- `crates/nuvio-app/src/services/easynews.rs` + `apps/nuvio-gtk4/src/gtk_ui/screens/usenet_settings.rs` — Easynews.
- `gtk4-migration/{IPTV_SETUP,FULL_COMPARISON,PLAYER_PARITY,USENET_REFERENCE}.md` — توثيق الميزات.
