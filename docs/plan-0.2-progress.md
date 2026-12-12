# 0.2 planı — durum

Sözleşme: `docs/plan-0.2.md`. Dal: `feat/0.2-plan-items`. Bu dosya ve
commit'ler oturumlar arasında hatırlanan tek şey; her faz sonunda, fazın
kendi commit'i içinde güncelleniyor.

| # | Faz | Plan | Durum |
|---|-----|------|-------|
| 0 | Çalışma ağacındaki hazır işi commit et | ön koşul | done |
| 1 | `watch.rs` — ortak geçiş dedektörü | § 0 | done |
| 2 | Bildirimler (yalnız yerel) | § 1 | todo |
| 3 | Agents feed | § 2 | todo |
| 4 | Diff viewer | § 4 | todo |
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | todo |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 1 — `watch.rs`.** `src-tauri/src/watch.rs`: `Seen`, `EventKind`,
`Event` ve saf `events(seen, next, now)`. Titreme koruması (yeni durum iki
ardışık taramada sabit kalmazsa olay yok; uyku/uyanma muaf), `doing`
coalesce, `Vanished` ile atılmış uyuyan satır ayrımı, `ContextCrossed(85)`,
`GitChanged`, `Finished`. `Fleet`'e `watch: Mutex<HashMap<String, Seen>>`
eklendi (`api.rs`), çağrı `lib.rs`'teki `broadcast()` içinde ve yayın
tekilleştirmesinden **önce** — dedektörün taramaları sayması gerekiyor.
Olaylar `app.emit("watch", events)` ile çıkıyor; tüketicileri faz 2 ve 3.
README'ye Layout satırı + titreme korumasının tasarım notu.

`watch.rs` içinde 14 test: titreme, üçüncü bir duruma sapan titreme,
ardışık aynı olay, kaybolan oturum, uyuyan oturumun `Vanished` sayılmaması,
atılan uyuyan satır, eşik geçişi ve compact sonrası tekrar, git ilk okuması,
sıfır `window_limit`.

Faz 0 (daha önce): `autocontinue.ts` `holding()` + `keyOf()` hatırlama,
`autosleep.ts` içindeki `holding()` kontrolü, yeni `autocontinue.test.ts`.

Doğrulama (faz 1 sonu): `cargo test` 95 geçti, `cargo check` temiz,
`npm test` 126 geçti, `npm run check` 0 hata.

## Sıradaki ilk adım

**Faz 2 — bildirimler (plan § 1).** Sırayla:

1. `tauri-plugin-notification = "2"` → `src-tauri/Cargo.toml`, izni
   `src-tauri/capabilities/*.json`'a, plugin kaydı `lib.rs`'deki
   `tauri::Builder` zincirine.
2. Yeni `src-tauri/src/notify.rs`: saf `should_send` (hangi olay bildirilir +
   oturum başına cooldown + `onlyWhenHidden`) ve hiçbir hatayı yukarı
   taşımayan toast çağrısı. Testler `should_send`'e bakıyor.
3. `broadcast()` içinde `watch::events` çıktısı `notify`'a verilir; prefs
   host tarafında okunamadığı için eşikler oradan geçirilmeli — `prefs.rs`
   JSON'u opak taşıyor, karar o yüzden `notify.rs`'in imzasında.
4. Prefs `notify: { enabled: false, needsYou, permission, finished, died,
   context85, sound, onlyWhenHidden, cooldownSec }` → `prefs.svelte.ts`
   varsayılanları + `Settings.svelte` bölümü + eski `prefs.json` uyumu.
5. `i18n.ts`'e başlık/gövde şablonları; `notify-click` olayıyla ilgili
   satırın seçilmesi (`App.svelte`).
6. README: özellik + "toast yalnız bu makinede, toast'ta Allow/Deny yok"
   sınırı. Kurulu derleme gerektiren doğrulama bu dosyaya not düşülür.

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
