# 0.2 planı — durum

Sözleşme: `docs/plan-0.2.md`. Dal: `feat/0.2-plan-items`. Bu dosya ve
commit'ler oturumlar arasında hatırlanan tek şey; her faz sonunda, fazın
kendi commit'i içinde güncelleniyor.

| # | Faz | Plan | Durum |
|---|-----|------|-------|
| 0 | Çalışma ağacındaki hazır işi commit et | ön koşul | done |
| 1 | `watch.rs` — ortak geçiş dedektörü | § 0 | todo |
| 2 | Bildirimler (yalnız yerel) | § 1 | todo |
| 3 | Agents feed | § 2 | todo |
| 4 | Diff viewer | § 4 | todo |
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | todo |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

Faz 0. `autocontinue.ts`'teki `holding()` + `keyOf()` hatırlama, `autosleep.ts`
içindeki `holding()` kontrolü ve yeni `autocontinue.test.ts` commit edildi.
`feat/0.2-plan-items` dalı açıldı. Doğrulama: `npm test` 126 geçti,
`cargo test` 81 geçti, `npm run check` 0 hata.

## Sıradaki ilk adım

Faz 1 — `src-tauri/src/watch.rs`. `registry.rs`'teki `SessionState` ve
`Session` tiplerini okuyarak başla, sonra `Seen` + saf `events()` + `EventKind`
yaz, `Fleet`'e `watch: Mutex<HashMap<String, Seen>>` ekle ve `lib.rs`'teki
broadcast/heartbeat yolundan çağır. `api.rs` saf kalıyor, `api::list_sessions`
değişmiyor.

## Kararlar

- Faz 0 commit'i doğrudan `feat/0.2-plan-items` dalına atıldı, main'e değil.
  Plan "commit et, sonra dalı aç" diyor ama main'e commit atmak geri alınması
  daha zor olan seçenek; dalı önce açmak aynı sonucu veriyor ve main hiç
  kıpırdamıyor.
