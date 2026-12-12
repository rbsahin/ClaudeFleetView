# 0.2 planı — durum

Sözleşme: `docs/plan-0.2.md`. Dal: `feat/0.2-plan-items`. Bu dosya ve
commit'ler oturumlar arasında hatırlanan tek şey; her faz sonunda, fazın
kendi commit'i içinde güncelleniyor.

| # | Faz | Plan | Durum |
|---|-----|------|-------|
| 0 | Çalışma ağacındaki hazır işi commit et | ön koşul | done |
| 1 | `watch.rs` — ortak geçiş dedektörü | § 0 | done |
| 2 | Bildirimler (yalnız yerel) | § 1 | done |
| 3 | Agents feed | § 2 | done |
| 4 | Diff viewer | § 4 | todo |
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | todo |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 3 — agents feed.** Olay akışı iki yerde tutuluyor: host dosyaya yazıyor,
panel kendi halka tamponunda gösteriyor.

Önce faz 1'den kalan bir hata çıktı: `watch::EventKind`'ın `Doing(String)` ve
`ContextCrossed(u8)` varyantları serde'nin içsel etiketlemesiyle (`tag =
"kind"`) **serialize edilemiyor** — "cannot serialize tagged newtype variant".
`app.emit("watch", …)` sonucu `let _ =` ile yutulduğu için sessizce
kaybolmuştu; her tarama bir `Doing` taşıdığı için pratikte frontend'e hiç olay
gitmiyordu. İkisi struct varyanta çevrildi (`Doing { text }`,
`ContextCrossed { percent }`), `notify.rs` ve testler güncellendi, ve
`watch.rs`'e JSON şeklini sabitleyen bir test eklendi
(`serialises_the_shape_the_panel_reads`) — frontend ayrıştırıcısı bu şekle
bağlı.

Host (`src-tauri/src/feed.rs`, yeni):

- `Store`: bellekte `VecDeque` halka (`CAP = 2000`) + state dizininde
  `feed.jsonl`, olay başına bir satır, append-only. `watch::Event` aynen
  saklanıyor, ayrı bir şekil yok.
- Rotasyon: dosya 5 MB'ı geçince halka geçici dosya üzerinden yeniden
  yazılıyor (`bytes` alanı boyutu takip ediyor, tarama başına `stat` yok).
  Okumada 7 günden eski satırlar ve `CAP`'ten fazlası atılıyor.
- Saf `parse(text, now)`: yarım yazılmış son satır, bu derlemenin bilmediği
  bir `kind` ve JSON olmayan satır atlanıyor; testler metni doğrudan veriyor.
- `events(since, session_id, limit)` yeniden yeniye doğru; `since` dışlayıcı.
  `clear()` dosyayı da siliyor.
- `api.rs`: `Fleet.feed: Mutex<feed::Store>` (startup'ta `Store::load()`),
  düz `feed_events`/`feed_clear` fonksiyonları, `dispatch` arm'ları,
  `feed_events` `is_write` listesinde okuma tarafında. `lib.rs`: iki ince
  `#[tauri::command]` sarmalayıcı + `broadcast()` içinde `emit`'ten **önce**
  `store.record(&events)` (webview küçültülmüşken de yazılmalı).

Frontend:

- `src/lib/feed.ts` (saf): `WatchEvent` tipi — `watch::EventKind`'ın tel
  şeklinin aynısı —, `lineText`/`rowText`, `FEED_GLYPH`, `tone` (bir
  `stateChanged` ağırlığını *vardığı* durumdan alıyor), `matches` filtresi,
  `FEED_MAX = 2000`, `STEPS_PER_MINUTE = 12`.
- `src/lib/feed.svelte.ts`: halka tampon. İlk parti atılıyor (ilk tarama her
  oturumu `Started` diye bildiriyor — bunu tanıyacak olan tüketici, burada da
  "gelen ilk parti"), ama o partideki `started` dışındaki olaylar gerçek haber
  sayılıp tutuluyor. Adımlar katlanıyor: aynı oturumun ardışık `doing`'i
  mevcut satırın üstüne yazılıyor (`folded++`), dakikada 12'yi geçince
  araya başka oturum girse de oturumun kendi son satırına katlanıyor
  (`FOLD_REACH = 200` satır geriye bakıyor). `hydrate(stored)` host'un
  kuyruğunu önüne ekliyor — saklanan `started`'lar gerçek tarih olduğu için
  korunuyor, katlama uygulanmıyor, `sessionId|at|kind` ile tekilleştiriliyor.
  `loadFeed()` çağrıyı yapıyor, hata sessizce yutuluyor.
- `src/lib/FeedPanel.svelte`: sağda çekmece, sol kenarı sürüklenebilir
  (`prefs.feed.width`, çift tıkla varsayılana döner), tip çipleri, oturum
  seçici, bağıl zaman, satıra tıklayınca tabloda o oturum seçiliyor.
  `prefs.feed = { open, width, types }`, `clampFeedWidth` (240–720).
- `App.svelte`: `.layout` sarmalayıcı (tablo + çekmece yan yana), header'da
  "Activity" düğmesi, `watch` aboneliği → `ingest`, abonelikten **sonra**
  `loadFeed()`.
- `types.ts`: `relativeTime(ms, now = Date.now())` — çekmece panelin tik'ini
  geçiriyor, böylece satır onunla yeniden çiziliyor.
- `i18n.ts`: feed metinleri (başlık, ipucu, 9 olay satırı, 9 filtre etiketi,
  katlama, düşen satır).
- README: "Activity" özellik bölümü, state dosyaları tablosuna `feed.jsonl`,
  Layout'a 4 satır, tasarım notuna "feed neden iki kez tutuluyor".

Doğrulama: `cargo test` 127 geçti, `cargo clippy --all-targets -D warnings`
temiz, `cargo fmt --check` temiz, `npm test` 152 geçti, `npm run check` 0
hata, `npm run build` temiz. **Çekmece çalışan bir derlemede elle
görülmedi** — yerleşim (çekmece açıkken tablonun yatay kayması) ve sürükleme
bir sonraki `tauri dev` çalıştırmasında bakılmalı.

## Sıradaki ilk adım

**Faz 4 — diff viewer (plan § 4).** Sırayla:

1. `docs/plan-0.2.md` § 4'ü oku.
2. Mevcut malzeme: `src-tauri/src/git.rs` depo başına sayıları önbellekli
   veriyor (`GitStatus`: changed/ahead/behind) ve `view.ts` bunları satırda
   gösteriyor. Diff'in kendisi henüz hiç okunmuyor.
3. Komut yüzeyi deseni: `api.rs` düz fonksiyon + `lib.rs` ince
   `#[tauri::command]` sarmalayıcı + `dispatch` arm'ı + `is_write` listesi
   (feed bu turda aynı deseni izledi, örnek olarak bakılabilir).

## Kararlar

- Faz 0 commit'i doğrudan `feat/0.2-plan-items` dalına atıldı, main'e değil.
  Plan "commit et, sonra dalı aç" diyor ama main'e commit atmak geri alınması
  daha zor olan seçenek; dalı önce açmak aynı sonucu veriyor ve main hiç
  kıpırdamıyor.
- `watch.rs` tek bir bağlam eşiği taşıyor: 85. Plan sadece bunu adlandırıyor
  (prefs alanı da `context85`) ve eşik değeri olayın içinde gidiyor, yani
  ikincisini eklemek tek satır. En küçük seçenek alındı.
- `Finished` olayı yalnız `handoff_done` false→true geçişinde üretiliyor.
  "Uzun süre `Idle`" kararı tüketiciye (notify, queue) bırakıldı: "ne kadar
  uzun" bir politika sorusu, dedektörün işi değil. Plan § 1 bunu zaten
  "`Finished` (owned + `handoff_done`, ya da uzun `Idle`)" diye ikiye
  ayırıyor; ikinci yarı `StateChanged{to: Idle}` üstünden karşılanıyor.
- Faz 1 kullanıcıya görünen bir özellik getirmediği için README'ye özellik
  notu yerine Layout satırı + tasarım notu yazıldı (titreme korumasının bir
  tarama gecikmesi getirdiği sınır dahil).
- Toast metni `notify.rs`'te, `i18n.ts`'te değil. Plan § 1 şablonları
  `i18n.ts`'e koymayı söylüyordu, ama toast'ın bütün amacı pencere arkadayken
  haber vermek: küçültülmüş bir webview kısıtlanabiliyor ya da askıya
  alınabiliyor, yani kararın da gönderimin de frontend olmadan çalışması
  gerekiyor. Arayüz tek dilli olduğu için tek kaybı beş satırın yer değişmesi.
  Aynı sebeple ayarlar host tarafında `prefs.json`'un `notify` alt ağacından
  okunuyor (mtime önbellekli) — `prefs.rs` dosyayı yine opak taşıyor.
- Cooldown ile "aynı olayın tekrarı atlanıyor" tek kurala indirildi: oturum
  başına sessiz pencere. Ayrı bir "son olay neydi" kuralı, bir saat sonra
  tekrar izin isteyen oturumu susturuyordu; bir taramada aynı oturumun
  birkaç olayı varsa önceliğe göre biri seçiliyor, bu da plan'ın istediği
  tekilleştirmeyi veriyor.
- Toast'a buton eklenmedi (plan da istemiyor), ama tıklama çalışıyor:
  eklenti `on_action`'da "tap" bildiriyor, oturum kimliği `extra` ile
  taşınıyor.
- Feed satır metni `i18n.ts`'te, `notify.rs`'in tersine. Feed'i çizen taraf
  frontend; host'un sakladığı şey olayın kendisi, cümlesi değil. Böylece
  saklanan satırın anlamı derleme değiştikçe yeniden yazılabiliyor ve dosya
  tek bir şekil taşıyor.
- Katlama (adım gürültüsü) panelde, host'ta değil. Dosya her satırı tutuyor:
  katlama "akış okunabileceğinden hızlı geliyor" sorununun cevabı, dosyada
  böyle bir sorun yok ve geçmişi geri alınamaz biçimde ezmek pahalı.
- Bileşen adı `FeedPanel.svelte`, plandaki `Feed.svelte` değil: Windows'ta
  dosya adları büyük/küçük harf duyarsız, `Feed.svelte` ile
  `feed.svelte.ts` aynı modüle çözülüyor ve import çakışıyordu. Halka
  tamponun adı (`feed.svelte.ts`) korundu.
- `since` dışlayıcı ve `limit = 0` "ne varsa" demek: panel zaten elindeki en
  yeni zamanı sorup eksiğini istiyor, soru sormayan da boş değil tamponun
  tamamını alıyor.
