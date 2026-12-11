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

## Sırada

2. **Bildirimler** (plan bölüm 1) — `notify.rs`, `tauri-plugin-notification`,
   `notify::should_send` saf filtresi + cooldown, prefs `notify.*`, i18n.
   `watch::Event` listesini `lib.rs::broadcast` içindeki `_events`'ten alır.
3. Agents feed → 4. Diff viewer → 5. Çoklu hesap faz 1 → 6. Orchestration.
