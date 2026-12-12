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
| 4 | Diff viewer | § 4 | done |
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | todo |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 4 — diff viewer.**

Önce bir keşif: `.claude/worktrees/watch-phase1` (dal
`worktree-watch-phase1`) aynı tabandan (`3d75ad8`) kalkan **paralel bir
hat** ve faz 1–6'nın tamamını ayrı ayrı uygulamış. Faz 4'ün oradaki commit'i
`a8cb45f` ("A look at what the fleet actually changed"). Sıfırdan yazmak
yerine o commit bu dala taşındı: `cherry-pick -n` ile alınıp çatışmalar elle
çözüldü. Yeni dosyalar (`diff.rs`, `diff.ts`, `diff.test.ts`, `Diff.svelte`,
`Drawer.svelte`, `theme.css` token'ları) temiz geldi; entegrasyon
(`api.rs`, `App.svelte`, `prefs.svelte.ts`, `i18n.ts`, `Settings.svelte`,
`reconcile.test.ts`, README) iki hattın feed/notify farkları yüzünden elle
uyarlandı. Paralel hattın faz 5 ve 6 commit'leri (`ba54b1f`, `0ef8770`,
`a373c90`, `30513bf`) aynı yolla taşınabilir — sıradaki fazlar için
bakılacak ilk yer orası.

Host (`src-tauri/src/diff.rs`, yeni, `git.rs`'in disiplinini birebir izliyor):

- `DiffCache`: `(repo, staged)` başına TTL'li önbellek. `MIN_TTL = 2s`,
  `SLOW_FACTOR = 12`, `MAX_TTL = 30s`, `FAILURE_TTL = 30s`. İki taraf ayrı
  önbellekleniyor; `retain(live)` `list_sessions`'ın sonunda çağrılıyor.
- Dosya listesi: `git diff [--cached] --raw --numstat -z --find-renames`.
  **`--name-status` kullanılamıyor**: `--numstat` ile birlikte istendiğinde
  onu *değiştiriyor* ve sayılar sessizce kayboluyor (plan § 4 ikisini birden
  söylüyordu). `-z`, boşluklu yolun bir blokta tırnaklı bir blokta çıplak
  gelmesini engelliyor. İki blok konuma değil **şekle** göre ayırt ediliyor.
- İzlenmeyen dosyalar `status --porcelain -z`'den ekleniyor (yalnız çalışma
  ağacı tarafında) ve içeriği `diff --no-index -- /dev/null <path>` ile
  okunuyor — git `/dev/null`'ı Windows'ta da tanıyor, çıkış kodu 1
  "farklılar" demek olduğu için başarı sayılıyor.
- Sınırlar: dosya başına 200 KB / 2000 satır (`FileDiff.truncated`), depo
  başına 1000 dosya (`DiffSummary.truncated`), `context` 0–20.
  `safe_path` depo dışına çıkan yolu reddediyor.
- `api.rs`: `Fleet.diff: Mutex<DiffCache>`, düz `session_diff(fleet, cwd,
  staged)` / `file_diff(cwd, path, staged, context)`, `dispatch` arm'ları,
  ikisi de `is_write` listesinde okuma tarafında. `lib.rs`: iki ince `async`
  `#[tauri::command]` sarmalayıcı.

Frontend:

- `src/lib/Drawer.svelte` (yeni): sağ kenardaki tek çekmece. Sekme şeridi
  (Feed / Diff), sürüklenebilir sol kenar (ok tuşlarıyla da), kapatma. İçerik
  `children` snippet'i olarak çağırandan geliyor.
- `src/lib/diff.ts` + `diff.test.ts` (yeni): tel şeklinin permissive
  ayrıştırılması, `totals`, rename etiketi, hunk başlığı, ve unified çıktının
  satır satır sınıflandırılması (iki tarafın satır numaraları dahil).
- `src/lib/Diff.svelte` (yeni): üstte taraf seçici (Working tree / Staged) +
  toplamlar + context stepper + Wrap, ortada dosya listesi, altta seçili
  dosyanın diff'i. Liste açıkken 3s'de bir yeniden okunuyor; tek dosya
  tıklamada okunuyor ve **poll edilmiyor**.
- `FeedPanel.svelte` çekmecenin içine taşındı: kendi `aside`'ı, grip'i,
  başlığı ve kapatma düğmesi Drawer'a geçti; filtre çipleri, oturum seçici,
  satırlar ve Clear kaldı.
- `App.svelte`: `.layout` flex sarmalayıcısı kaldırıldı — çekmece artık
  `position: fixed`, tabloya `margin-right` ile yer açılıyor. Header'da
  Activity'nin yanında **Diff** düğmesi; `drawerOn`/`toggleDrawer` ikisini bir
  çekmecenin iki sekmesi olarak sürüyor. `selectedSession` türetiliyor.
- Prefs: `drawer: { open, width, tab }` + `diff: { context, wrap }`.
  `feed.open`/`feed.width` **eski** şekil olarak hâlâ okunuyor
  (`raw.drawer === undefined` ise), `feed` yalnız `types` taşıyor.
  `theme.css`'e dört token (`--diff-add-bg/text`, `--diff-del-bg/text`).

Doğrulama: `cargo test` 145 geçti (127 → +18), `cargo clippy --all-targets -D
warnings` temiz, `cargo fmt --check` temiz, `npm test` 185 geçti (152 → +33),
`npm run check` 0 hata, `npm run build` temiz. **Faz 3 ve 4'ün çekmecesi
çalışan bir derlemede hâlâ elle görülmedi** — yerleşim (sabit çekmece +
tablonun margin'i), sürükleme ve diff'in gövdesi bir sonraki `tauri dev`
çalıştırmasında bakılmalı.

## Sıradaki ilk adım

**Faz 5 — çoklu hesap, faz 1 (plan § 5).** Sırayla:

1. `docs/plan-0.2.md` § 5'i oku (yalnız "Faz 1 — kota göstergesi"; faz 2 bu
   sürümün kapsamı dışında).
2. Paralel hattaki karşılığına bak: `git show ba54b1f` ("A gauge for every
   account, not just the one"). Faz 4 bu yolla taşındı, aynısı denenebilir:
   `git cherry-pick -n ba54b1f`, sonra çatışmaları elle çözmek. Taban
   `3d75ad8` olduğu için `quota.rs`/`HostBar.svelte`/`metrics.rs` dışında
   çakışma beklenmiyor.
3. Mevcut malzeme: `src-tauri/src/quota.rs` bugün sabit
   `~/.claude/fleetview-quota.json` ve `~/.claude.json` okuyor;
   `host_metrics` payload'ı tek `quota` taşıyor.
4. Komut/prefs deseni her fazda aynı: `api.rs` düz fonksiyon + `lib.rs` ince
   sarmalayıcı + `dispatch` arm'ı + `is_write`; yeni prefs alanı için
   `defaults()` + `reconcile` + Settings kontrolü + eski dosyanın o alan
   olmadan açılabilmesi.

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
- Faz 4 sıfırdan yazılmadı: paralel `worktree-watch-phase1` hattındaki
  `a8cb45f` taşındı. Aynı özelliği iki kez yazmak, ikinci kez daha kötü
  yazmaktır; o commit zaten bu deponun diliyle yazılmış ve testleri vardı.
  Taşınan şeyin bu dalın feed/notify kararlarına uydurulması gereken yeri
  entegrasyon dosyaları oldu.
- Çekmece tek: feed ile diff aynı alanı sekmeyle paylaşıyor (plan § 4 böyle
  söylüyor). Genişlik de tek, `prefs.drawer.width`: aynı çekmece sekme
  değişince genişlik atlasa, panel kendini yeniden boyutluyor gibi okunurdu.
  Bu yüzden geometri `feed`'in altından `drawer`'a taşındı ve `reconcile`
  eski `feed.open`/`feed.width`'i hâlâ okuyor — açık bıraktığı çekmeceyi
  kapatmak sürüm yükseltmesinin yapmaması gereken şey.
- Çekmece `position: fixed`, tabloya `margin-right` ile yer açılıyor; faz
  3'ün flex `.layout` sarmalayıcısı kaldırıldı. Tabloyu sıkıştırmak kolon
  genişliklerini ve kendi kaydırmasını çekmecenin durumuna bağlıyordu.
- Diff'in iki seviyesi ayrı önbellekleniyor: liste host'ta TTL'li ve panel
  açıkken poll ediliyor, tek dosyanın metni hiç önbelleklenmiyor ve hiç poll
  edilmiyor. Okurken altından akan bir gövde okunamaz.
- `file_diff` düz `String` değil `FileDiff { text, truncated, binary }`
  döndürüyor (plan `String` diyordu): bir metin kendi kesildiğini söyleyemez
  ve sessizce kesilmiş bir diff, hiç diff'ten kötüdür.
- Hangi taraf gösteriliyor (staged / çalışma ağacı) prefs'e **girmiyor**: o
  ana ait bir soru, bir tercih değil. `context` ve `wrap` tercih.
- İzlenmeyen dosyanın sayıları listede 0: `status` onları yol olarak veriyor,
  satır saymak dosya başına bir `git` demek olurdu. Metni tıklandığında
  `--no-index` ile tam olarak okunuyor.
