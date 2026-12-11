# 0.2 ilerleme notu

Plan: `docs/plan-0.2.md`. Bu dosya sadece "nerede kaldık" diyor.

## Bitti

### Faz 1 — `watch.rs` geçiş dedektörü (plan bölüm 0)

- `src-tauri/src/watch.rs`: `Seen`, `EventKind`, `Event`, `Watch` ve saf
  `events(seen, prev, next, now) -> (Vec<Event>, HashMap<String, Seen>)`.
  17 test aynı dosyada.
- `Fleet`'e `pub watch: Mutex<Watch>`; `api::observe(fleet, &sessions)`
  dedektörü besleyip olayları döndürüyor.
- `lib.rs::broadcast` her taramada `observe` çağırıyor — yayın atlanmış olsa
  bile, çünkü dedektör tarama sayıyor. **Tüketici yok:** olaylar `_events`
  olarak düşüyor. `api::list_sessions` ve `dispatch` değişmedi.
  *(Faz 2'de tüketici geldi; `_events` artık `events`.)*

Plandan sapmalar, nedenleriyle:

- Plan `Fleet`'te `Mutex<HashMap<String, Seen>>` diyordu; bir `Watch` struct'ı
  var (`seen` + `prev`). İki-ardışık-tarama kuralı üç bilgi istiyor: onaylanmış
  durum, bir önceki tarama, şimdiki tarama. Haritanın tek başına yetmemesinin
  nedeni bu; `prev` olmadan kural üç tarama belleği gerektirirdi.
- `Seen`'de plandaki üç alanın yanında `done`, `pct`, `git` var: `Finished`,
  `ContextCrossed` ve `GitChanged` olaylarının bellek ihtiyacı.
- İlk tarama sessiz yutuluyor (`prev: None`): panel açılırken çalışan her
  oturum aksi halde "başladı" diye bildirilirdi.
- `ContextCrossed` eşikleri `[75, 85, 95]`, yukarı yönde ve bir geçişte
  yalnızca en yüksek eşik. Plan 85'ten söz ediyor; filtre tüketicide.
- Okunamayan git durumu (`None`) "değişti" saymıyor — bilinmeyen, değişiklik
  değil.
- `Vanished`, onaylanmış durumu `Asleep` olan satır için üretilmiyor.

### Faz 2 — bildirimler (plan bölüm 1)

- `src-tauri/src/notify.rs`: `Prefs` (+ permissive `Prefs::parse`), `Sent`,
  `Toast`, `Sink` ve saf `should_send(event, prefs, last_sent, now) -> bool`
  + `tag(event, prefs) -> Option<String>`. 18 test aynı dosyada.
- `watch::Event`'e `owned: bool` eklendi (`ownership == Attached`): "bitti" ve
  "öldü" yalnız bizim oturumlar için; "izin/soru" herkesin oturumu için.
- `Fleet`'e `pub notify: Mutex<Sink>`, `Sink::from_stored()` ile açılışta
  `prefs.json`'dan doluyor. `api::save_prefs` artık `fleet` alıyor ve kaydettiği
  JSON'u sink'e geri yüklüyor (tarama başına disk okuması olmasın diye);
  `dispatch`'teki `save_prefs` ve `lib.rs` sarmalayıcısı da güncellendi.
- `api::toasts(fleet, sessions, events, visible)`: pick + `retain` (önce pick,
  sonra retain — `Vanished` zaten listede olmayan oturum hakkında).
- `lib.rs`: `tauri-plugin-notification` kaydı, `capabilities/default.json`'a
  `notification:default`, `broadcast` içinde `toast(app, &sessions, &events)`,
  ve `in_front(app)` (`on_screen`'den katı: `is_focused` de şart).
- Frontend: `prefs.notify.*` (varsayılan `enabled: false`), `reconcile` alan
  alan permissive + `clampCooldown`, `COOLDOWN_MAX_SEC`, Settings → Fleet'te
  "Notifications" bölümü, `i18n.ts`'e `set.notify*` metinleri, 4 yeni
  `reconcile.test.ts` testi. README'ye "### Notifications" + Layout satırları.

Plandan sapmalar, nedenleriyle:

- **Toast tıklaması yok.** Plan "tıklayınca öne gelsin + `notify-click`" diyor;
  plugin'in Rust tarafında Windows için güvenilir bir tıklama kancası yok,
  JS tarafı ise toast'u gönderen taraf değil. Yapmış gibi görünen bir kod
  yerine hiç yapmamak seçildi — satırı seçmek panele dönünce bir tık.
- **Toast metinleri `notify.rs` içinde**, `i18n.ts`'te değil: metni Windows'a
  veren taraf host. `i18n.ts` yalnız Settings metinlerini aldı.
- `cooldown` + ayrı bir **10 dakikalık tekrar penceresi** (`REPEAT_WINDOW_MS`)
  var: cooldown patlamalar için, tekrar penceresi kararsız duruma takılan bir
  oturum için. Tek kuralla ikisi birden anlatılamıyordu.
- `ContextCrossed` için eşik 85 **ve üstü** (85 ile 95), tek `context85`
  anahtarı altında. 95'i 85 açıkken susturmak tuhaf olurdu; etiket (`tag`)
  eşiği içerdiği için ikisi ayrı haber sayılıyor.
- `finished`: `EventKind::Finished` ile `StateChanged → Idle` **aynı etiketi**
  paylaşıyor, çünkü biten bir oturum ikisini bir tarama arayla üretiyor.
- `sound` tercihi `.sound("Default")` isteğini açıp kapatıyor; Windows'ta
  plugin üzerinden tamamen sessiz toast garanti değil.
- **Doğrulanmadı:** toast'un kendisi kurulu derlemede denenmedi (plandaki
  kenar durum). `cargo test` 116, `vitest` 122 test geçiyor; `cargo clippy
  --all-targets` ve `svelte-check` temiz.

### Faz 3 — agents feed (plan bölüm 2)

- `src-tauri/src/feed.rs`: saf `admit` (hız bütçesi), `parse_lines`, `prune`,
  `select`, `stale` + bunları tutan `Feed` (ring + `budgets` + dosya). 17 test
  aynı dosyada; biri gerçek bir temp dosyasına yazıp rotasyonu ve geri okumayı
  deniyor.
- `watch::Event` ve `EventKind` artık `Deserialize` de: diske yazılan şekil
  okunan şekil. Round-trip testi dokuz olay türünü de geçiyor.
- `api::observe` olayları dönmeden önce `feed.push` + `feed.retain` yapıyor —
  toast gitmiş olsun ya da olmasın, çekmece açık olsun ya da olmasın. İki
  kilit sırayla alınıyor, birlikte değil.
- `api::feed_events`/`feed_clear` + `lib.rs` sarmalayıcıları + `dispatch`
  adları + `is_write` listesinde `feed_events` okuma tarafında.
- `src/lib/feed.ts`: `parseEvents` (permissive), `step`/`transition`/`mark`,
  `matches`, `fold`, `rows`, `look`, `waiting` ve `fetchFeed`/`clearFeed`.
  21 test `feed.test.ts` içinde.
- `src/lib/Feed.svelte`: sağda sabit çekmece, sol kenarından sürüklenebilir
  genişlik (buton grip — tablodaki kolon gripleriyle aynı desen), tür çipleri,
  oturum daraltma, satıra tıklayınca tabloda seçim, Clear.
- `prefs.feed = { open, width, kinds }` + `clampFeedWidth` + `setFeedOpen` /
  `setFeedWidth` / `toggleFeedKind` / `clearFeedKinds`; `reconcile` alan alan
  permissive, 3 yeni test. Header'da "Feed" düğmesi, Settings → Fleet'te Feed
  bölümü. `i18n.ts`'e `feed.*` ve `set.feed*`. README'ye "### Feed", state
  tablosuna `feed.jsonl`, Layout'a üç satır.

Plandan sapmalar, nedenleriyle:

- **Katlama iki yerde değil, iki farklı iş.** Plan "dakikada en fazla N olay,
  fazlası +12 adım" diyordu. Rust tarafı yalnız *düşürüyor* (oturum başına
  dakikada 6 `Doing`; başka hiçbir tür bütçe harcamıyor, harcasa bir
  `Finished` patlamanın ortasında elenebilirdi), "+n more" ise UI'da ardışık
  `Doing` satırlarının katlanması. Olayı kaydeden tarafın bir sayaç uydurup
  saklaması gerekmiyor; plan "olayları aynen saklar" diyor ve bu onunla
  tutarlı.
- Prefs alanı `types` değil **`kinds`**: kod her yerde `EventKind`/`FeedKind`
  diyor, üçüncü bir ad daha taşımanın karşılığı yok.
- Tür filtresi **hosta gönderilmiyor**, oturum filtresi gönderiliyor. Tür
  filtresi getirilmiş olayların görünümü — değiştirmek ne gidiş-dönüş ne de
  ekrandaki listede boşluk demek. Oturum filtresi ise host'un ring'inde
  uygulanıyor; her oturumun olayını taşıyıp birini ayıklamaktan ucuz.
- Rotasyon "dosyayı kırpmak" değil, **ring'den yeniden yazmak**: ring zaten
  budanmış ve sınırlı cevap, ve yeniden yazma dosyayı kayıt ortasından
  kesemez. Yaş sınırını fiilen uygulayan da bu.
- Bilinmeyen bir olay türü **satır olarak kalıyor** (sessiz ikon, "something
  else happened"); ama `prefs.feed.kinds` içindeki bilinmeyen bir etiket
  **düşüyor** — kalsa her şeyi filtreleyip bozuk çekmece gibi görünürdü.
- Çekmece "push" almıyor, **2 saniyede bir `since` ile soruyor**. Host'un
  feed için bir yayını yok; olay zaten diskte, ve tablo kendi hızında
  yenilenmeye devam ediyor.
- **Doğrulanmadı:** kurulu/çalışan derlemede çekmece denenmedi (faz 2'deki
  toast gibi). `cargo test` 133, `vitest` 146 test geçiyor; `cargo clippy
  --all-targets`, `svelte-check` (0 uyarı) ve `npm run build` temiz.

## Sırada

4. **Diff viewer** (plan bölüm 3'ten sonraki madde) → 5. Çoklu hesap faz 1 →
   6. Orchestration (prompt kuyruğu). Feed'in olay yolu (`observe` →
   `events`) kuyruk için de hazır duruyor: üçüncü tüketici oraya takılır.
