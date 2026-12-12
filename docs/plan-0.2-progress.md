# 0.2 planı — durum

Sözleşme: `docs/plan-0.2.md`. Dal: `feat/0.2-plan-items`. Bu dosya ve
commit'ler oturumlar arasında hatırlanan tek şey; her faz sonunda, fazın
kendi commit'i içinde güncelleniyor.

| # | Faz | Plan | Durum |
|---|-----|------|-------|
| 0 | Çalışma ağacındaki hazır işi commit et | ön koşul | done |
| 1 | `watch.rs` — ortak geçiş dedektörü | § 0 | done |
| 2 | Bildirimler (yalnız yerel) | § 1 | done |
| 3 | Agents feed | § 2 | todo |
| 4 | Diff viewer | § 4 | todo |
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | todo |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 2 — bildirimler.** `tauri-plugin-notification = "2"` eklendi
(`Cargo.toml`, `capabilities/default.json` içinde `notification:default`,
`lib.rs`'de plugin kaydı). Yeni `src-tauri/src/notify.rs`:

- Saf `should_send(settings, recent, events, hidden, now)`: hangi olay toast
  olur (`→ Permission`, `→ NeedsYou`, `Finished`, `Vanished` yalnız
  `Attached`, opsiyonel `ContextCrossed(85)`), oturum başına cooldown ve
  `onlyWhenHidden`. Bir taramada aynı oturumun birkaç olayı varsa
  `Reason` sıralamasına göre en ağırı kazanıyor, tek toast çıkıyor.
- `Settings`: `prefs.json`'un `notify` alt ağacından okunuyor; her alan
  `#[serde(default)]`, bilinmeyen/bozuk dosya "kapalı" demek. `Host`
  dosyanın mtime'ına göre önbellekliyor, yani tarama başına disk okuması yok.
- `dispatch(app, events, live, now)`: pencere odağını sorar, toast'ı
  `.group(session_id)` + `.extra("sessionId", …)` ile atar, hatayı yutar;
  `forget_missing` ile kaybolan oturumların cooldown'u temizlenir.
- `listen(app)`: `on_action` ile toast tıklaması ("tap") → pencere öne gelir
  ve `notify-click` olayı yayınlanır. Startup'ta `setup()` içinde kuruluyor.

Çağrı yeri `lib.rs::broadcast()`, `app.emit("watch", …)`'tan **önce**:
webview küçültülmüşken frontend dinlemiyor olabilir, toast yine gitmeli.
`Fleet`'e `notify: Mutex<notify::Host>` eklendi.

Frontend: `prefs.notify` (9 alan, Rust varsayılanlarının aynısı),
`clampCooldown` + `COOLDOWN_MAX = 3600`, `reconcile` içinde yalnız gerçek
boolean'lar anahtarı oynatıyor; Settings → Fleet'te yeni "Notifications"
bölümü (ana anahtar + 5 olay anahtarı + onlyWhenHidden + sound + cooldown);
`i18n.ts`'e 15 satır; `App.svelte` `notify-click`'i dinleyip ilgili satırı
seçiyor. README: özellik bölümü (üç sınır: yalnız bu makine, toast'ta
Allow/Deny yok, kurulu derlemede doğrulanmalı), Layout satırı ve metnin
neden host tarafında durduğu tasarım notu.

Yan iş: `watch.rs` testlerindeki iki `cloned_ref_to_slice_refs` clippy hatası
düzeltildi (yeni clippy sürümü, faz 1'den kalmış).

Doğrulama: `cargo test` 114 geçti, `cargo clippy --all-targets -D warnings`
temiz, `cargo fmt --check` temiz, `npm test` 128 geçti, `npm run check` 0
hata, `npm run build` temiz. **Kurulu (MSI/NSIS) derlemede toast'ın
görünümü henüz elle doğrulanmadı** — plan § 1 bunu dev çalıştırmasında
güvenilmez saydığı için bir sonraki paketlemede bakılmalı.

## Sıradaki ilk adım

**Faz 3 — agents feed (plan § 2).** Sırayla:

1. `docs/plan-0.2.md` § 2'yi oku. Veri kaynağı hazır: `watch::Event` listesi
   `app.emit("watch", …)` ile geliyor ve `notify.rs` zaten bir tüketici
   örneği.
2. Frontend tarafında olayları tutan bir halka tampon (`src/lib/feed.svelte.ts`
   gibi) + saf "olay → satır metni" fonksiyonu ve testi; metinler
   `i18n.ts`'e.
3. İlk tarama her oturum için `Started` üretiyor (watch.rs'in dokümante
   ettiği davranış); feed açılışta bu ilk partiyi atmalı.
4. Panelde feed yüzeyi + README özellik notu, sonra faz commit'i.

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
