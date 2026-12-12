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
| 5 | Çoklu hesap faz 1 | § 5 (yalnız faz 1) | done |
| 6 | Orchestration: kuyruk + basit zincir | § 3 | done |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 6 — orchestration: kuyruk + basit zincir. 0.2'nin altı fazı bitti.**

Faz 4 ve 5 gibi taşındı: paralel `worktree-watch-phase1` hattında § 3 üç
commit'e bölünmüştü ve üçü sırayla `cherry-pick -n` edildi —
`0ef8770` (veri modeli + saf planlayıcı), `a373c90` (host koşturucu),
`30513bf` (frontend). Her üçünün `docs/plan-0.2.md` değişikliği **atıldı**
(`git checkout HEAD -- docs/plan-0.2.md`): o hat durum tablosunu plan
dosyasının içinde tutuyor, bu dal bu dosyada tutuyor ve plan § 3 bir
sözleşme — kendi kaydını geriye dönük yeniden yazmıyor.

Host:

- `queue.rs` (yeni): `Job`/`Status`/`Limits`/`Action`, saf
  `next(jobs, sessions, limits, now) -> Vec<Action>`, `apply`/`attach`/
  `cancel`/`prune`/`merge`, `load`/`save` (`queue.json`, `prefs.rs`'in
  tmp+rename deseni) ve `Runner` (worklist + prefs'ten okunan `Limits`).
- `api.rs`: `run_queue` (her taramada `tick`, bir şey çıkarsa
  `Update { actions, jobs }`), `queue_load`/`queue_save`/`queue_cancel`/
  `queue_attach`. `save_prefs` artık `Runner::load_prefs`'i de çağırıyor,
  yani eşzamanlılık sınırı bir sonraki taramada geçerli.
- `lib.rs`: `mod queue`, dört ince sarmalayıcı, `dispatch` arm'ları,
  `is_write` ayrımı (`queue_load` okuma, diğer üçü yazma) ve `broadcast`'te
  kuyruk tiki — **karşılaştırmadan önce**, `observe` ile aynı sebeple: bir
  taramanın tablosu değişmemiş olabilir, ama kuyruğun başlatacağı iş
  değişikliği beklemeyecek tek şey.

Frontend: `src/lib/jobs.svelte.ts` (`queue` state, `startQueue`,
ekle/düzenle/sırala/sil/iptal, izinli ayrıştırma), `src/lib/Queue.svelte`
(çekmecenin **üçüncü** sekmesi: form, sıra, denetimler), başlıkta
"N queued" çipi, `prefs.queue.concurrency` (1–8, varsayılan 2) +
Settings → Fleet kontrolü, `queue.*`/`set.queue*`/`drawer.queue*` metinleri,
README'de "Queue" bölümü ve sınırları. `jobs.test.ts` 15 test.

Çatışmalar ve nasıl çözüldü (hepsi bu dalın kendi kararlarından):

- `api.rs` — gelen taraf `observe`/`feed_events`/`feed_clear`'ı da getiriyordu;
  bu dalda ikisi zaten var ve `observe`'un karşılığı `lib.rs`'in içinde.
  Yalnız `queue` bloğu alındı. `dispatch` ve `is_write` testi iki taraf
  birleştirilerek çözüldü.
- `lib.rs` — `broadcast`'in bu daldaki gövdesi (watch + notify + feed) olduğu
  gibi korundu, gelen taraftan yalnız kuyruk tiki eklendi.
- `prefs.svelte.ts` — gelen blok notify bayraklarını, çekmece genişliğini ve
  diff bağlamını da taşıyordu; üçü de bu dalda var (ve çekmece tabanı 240,
  o hattın 260'ı değil). Yalnız `CONCURRENCY_*` + `clampConcurrency` alındı.
- `i18n.ts` — gelen blok feed satır/çip metinlerini de taşıyordu; bu dalda
  var. Yalnız `queue.*` ve `set.queue*` alındı.
- `App.svelte` — gelen `import Feed from "./lib/Feed.svelte"` atıldı (bu dal
  `FeedPanel.svelte`, faz 3 kararı); `Queue` import'u ve `startQueue()`
  aboneliği bu dalın `notify-click`/`watch` aboneliklerinin yanına eklendi.
- `README.md` — üç çatışma, üçü de bu dalın kendi satırlarının korunması
  (`feed.jsonl`'in kendi cümlesi, `watch`/`notify`/`feed` satırları,
  `FeedPanel`/`feed.svelte.ts` satırları); gelenden `queue.json`, `queue.rs`,
  `jobs.svelte.ts`, `Queue.svelte` satırları ve "iki sekme" → "üç sekme".
  "Four files" → "Five files" elle düzeltildi.

Doğrulama: `cargo test --lib` 195 geçti (153 → +42), `cargo clippy
--all-targets -- -D warnings` temiz, `cargo fmt --check` temiz, `npm test`
203 geçti (188 → +15), `npm run check` 0 hata, `npm run build` temiz.

## Sıradaki ilk adım

**Plandaki altı fazın hepsi bitti; kod tarafında yapılacak bir madde yok.**
Kalan tek iş doğrulama: faz 3/4/5/6'nın hiçbiri çalışan bir derlemede elle
görülmedi. `npm run tauri dev` ile bakılacaklar, sırayla:

1. Çekmecenin **üç** sekmesi (Feed / Diff / Queue) ve tek genişliğin sekme
   değişince atlamaması.
2. Başlıktaki çoklu hesap satırları (faz 5) ve "N queued" çipi.
3. Kuyruğun uçtan uca bir turu: iki işi `dependsOn` ile zincirle, birincinin
   bittiğinin **doğru** anlaşıldığını gör (yarım ağacın üstüne ikinciyi
   başlatmak bu maddenin tek gerçek riski), sonra bir işi iptal et.
4. Bir izin istemi çıkarıp tüm kuyruğun durduğunu doğrula.

Sonra 0.2 sürüm notu + `main`'e PR.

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
- Faz 5 de taşındı (`ba54b1f`), sıfırdan yazılmadı — faz 4'teki gerekçe aynen
  geçerli. Taşınırken paralel hattın iki parçası **atıldı**: `save_prefs`'in
  notify'ı yeniden yüklemesi (bu dalda notify ayarlarını mtime'a karşı kendi
  okuyor, çünkü frontend hiç yokken de çalışmak zorunda) ve
  `toggleFeedKind`/`clearFeedKinds` (o hat `prefs.feed.kinds`, bu dal
  `prefs.feed.types` diyor ve kendi eşdeğerleri var).
- Hesap listesi yine de `save_prefs`'te yeniden okunuyor, notify gibi mtime'a
  bakmıyor: dosyanın tek yazarı o çağrı ve yeni metin zaten elinde. Her
  örnekleme tikinde dosyayı stat etmek yılda iki kez değişen bir değer için
  saniyede bir disk erişimi demek.
- Boş hesap listesi "tek default hesap" demek ve `prefs.accounts` varsayılanı
  **boş**, tek bir açık "default" girdisi değil: dolu bir liste kullanıcının
  buraya geldiği anlamına geliyor, başlık da hesap adlarını yalnız ayırt
  edilecek birden fazla hesap varken gösteriyor. İlk hesap eklenirken o anda
  okunmakta olan dizin için de bir girdi tohumlanıyor — yoksa ikinci hesabı
  eklemek birincinin göstergelerini başlıktan silerdi.
- `.claude.json` yapılandırma dizininin hem içinde hem yanında aranıyor.
  Varsayılan kurulumda dosya `~/.claude.json`, dizin ise `~/.claude`:
  yalnız içine bakmak bugünkü tek hesabı okunamaz yapardı.
- Hesap sayısı 8 ile sınırlı ve sınır iki tarafta da var (host `ACCOUNTS_MAX`,
  frontend aynı sabit). Her hesap örnekleyicinin iki saniyelik timer'ında
  birkaç dosya stat'ı demek; bundan uzun bir liste bir filo değil, bir hata.
- Oturum listesi tek hesaplı kaldı ve README bunu açıkça söylüyor. Plan § 5
  bunu faz 2 diye ayırmış; keşfedilmeye bırakılan bir sınır, yazılmış bir
  sınırdan kötüdür.
- Faz 6 da taşındı (`0ef8770` + `a373c90` + `30513bf`); gerekçe faz 4/5'in
  aynısı. Taşınan hattın **plandan bilinçli sapması** devralındı: saf
  planlayıcı `src/lib/plan.ts`'te değil, `queue.rs`'te, Rust'ta. "İş bitti mi"
  bu maddenin tek riskli kararı ve host hem taramaya hem `watch`'a zaten
  sahip; karar tek yerde ve `cargo test` altında duruyor. Frontend yalnız
  eylemleri yürütüyor. Dolayısıyla `plan.test.ts` yok, karşılığı
  `queue::tests`.
- Bir iş "bitti": `handoff_done`, ya da `Idle` + bekleyen soru yok +
  `GRACE_MS` (8 sn) sabit **ve** oturum işin alındığı andan sonra kendi adına
  bir hareket göstermiş. Son koşul olmadan soğuk başlayan bir oturum (prompt'u
  alana kadar `Idle` okunuyor, 8 sn'den uzun) saniyeler içinde `Done` yazılıp
  bağımlısı dokunulmamış bir ağaca salınıyordu. Bedeli: prompt'u hiç ulaşmayan
  oturum işini `Running` tutuyor — şüphede kalınca başlatmamak modülün duruşu.
- `Permission`/`NeedsYou`/`Asleep`/`pending_question` olan **tek bir** oturum
  tüm kuyruğu durduruyor, sadece kendi işini değil: sorulacak şey pekâlâ "bu
  doğru mu?" olabilir.
- Aynı `cwd`'de iki iş asla birlikte koşmuyor, eşzamanlılık sınırı ne derse.
  Bağımlı iş aynı turda başlamıyor: `Done` bir tarama yazılıp okunuyor.
  Başarısız/iptal/olmayan öncül bağımlılarını sonsuza dek `pending` bırakıyor
  — duran kuyruk, okunan kuyruk.
- `Start` eylemi `start_session` ile yürütülüyor, `terminal_open` + paste ile
  değil: prompt oturumun kendi ilk prompt'u olarak gidiyor
  (`claude --bg -- <prompt>`, `NewSession.svelte`'in yolu). `autocontinue.ts`
  paste ediyor çünkü oturumu zaten var; bir işin oturumu henüz yok, yani paste
  yolu zorunlu olarak "önce spawn et" ile başlıyor ve pty + beklemeler + üç
  deneme + transkriptten doğrulama kârsız risk oluyor.
- Protokol (`protocol.ts`) işin prompt'una **eklenmiyor**. Protokol "durakla,
  handoff'unu yaz, ben geri yazacağım" diyor; kuyruktaki bir iş için bunu
  yapacak kimse yok, ve bekleyen oturum `GRACE_MS` sonra "bitti" okunur. Bir
  iş tek prompt; fazları olan kullanıcı onları ayrı işler olarak yazıyor.
- `Mutex<Runner>`, planda yazan `Mutex<Queue>` değil: `Queue` dosyanın şekli,
  `Runner` çalışma zamanı. `notify::Sink` ile aynı desen.
- `queue_save` listeyi ezmiyor, `queue::merge` ile birleştiriyor: panel
  kullanıcının yazdığına sahip (cwd, prompt, model, effort, dependsOn, sıra),
  host çalıştırmanın yazdığına (status, sessionId, zamanlar). Panelin attığı
  satır silinir — `Running` olan hariç, slot muhasebesi host'ta. Yeni iş her
  zaman `Pending` doğuyor; panel status gönderemiyor.
- `queue` olayı yalnız gerçekten uygulanan eylemler varken çıkıyor, bu yüzden
  aynı `Start` iki kez yayınlanamıyor ve frontend idempotentlik derdi
  taşımıyor. Panel bu olaya **çekmece kapalıyken de** abone: host işleri açık
  panele dağıtıyor, yalnız izlenirken çalışan bir kuyruk kuyruk olmaz.
- Dosya adı `jobs.svelte.ts`, planda yazan `queue.svelte.ts` değil — faz 3'teki
  `FeedPanel` ile aynı sebep: Windows'ta `queue.svelte.ts` ile `Queue.svelte`
  TypeScript için tek dosya. Panel `Queue.svelte` kaldı, veri `jobs`.
- Aynı host'ta iki panel (pencere + tarayıcı) aynı `Start`'ı iki kez yürütür;
  panelin tek olduğunu anlamasının yolu yok ve README'de sınır olarak yazılı.
