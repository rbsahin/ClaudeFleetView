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

## Sırada

3. **Agents feed** (plan bölüm 2) — `feed.rs` ring buffer + `feed.jsonl`,
   `feed_events`/`feed_clear`, `Feed.svelte` çekmecesi. Olayları aynı
   `broadcast` yolundaki `events`'ten alır; `notify` ile yan yana duracak.
4. Diff viewer → 5. Çoklu hesap faz 1 → 6. Orchestration.
