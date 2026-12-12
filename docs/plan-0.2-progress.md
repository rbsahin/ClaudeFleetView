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
| 7 | Elle doğrulama + 0.3.0 sürüm notu | — | done |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Elle doğrulama: planın dört maddesi de çalışan bir derlemede görüldü.**

`npm run tauri dev` ile açılan derleme ekran görüntüsü alınarak ve fare/klavye
ile sürülerek sınandı. Kurulu 0.2.0 derlemesi de aynı anda çalışıyordu; ikisi
aynı durum dizinini paylaşıyor (`%LOCALAPPDATA%\fleetview`), bu yüzden dizin
önce yedeklendi. Kurulu derleme 11 Aralık'tan, yani feed/diff/hesap/kuyruk
dosyalarının hiçbirini tanımıyor — çakışan ikinci bir koşturucu yoktu.

1. **Çekmecenin üç sekmesi.** Feed / Diff / Queue duruyor, başlıktaki üç düğme
   her birini açıyor, sekme değişince genişlik atlamıyor: çekmece 340'tan
   540'a sürüklendi, üç sekmede de 540 kaldı (`prefs.drawer.width`).
2. **Çoklu hesap ve "N queued" çipi.** İkinci hesap eklenince başlık iki
   ölçek satırı gösteriyor (`default` + eklenen); silinince tek ölçeğe dönüyor.
   Kuyrukta iş varken başlıkta "1 queued" / "2 queued" çipi çıkıyor.
3. **Kuyruğun uçtan uca turu.** Aynı dizinde iki iş zincirlendi: A
   (`startedAt` 111304 → `endedAt` 126298), B `dependsOn: A` ile 186247'de
   başladı — yani öncülün bitişi yazıldıktan **sonraki** taramada, hiç
   üst üste binmeden. Sonra biri çalışırken biri beklerken iki iş iptal
   edildi; ikisi de `cancelled` oldu ve kuyruk durdu.
4. **Bekleyen oturum kuyruğu durduruyor.** Gerçek bir izin istemi
   çıkartılamadı: bu makinede `claude --bg` oturumları `auto` izin kipinde
   açılıyor ve denenen üç şey de (çalışma dizini dışına dosya yazma, yeni bir
   alan adına `WebFetch`) sorulmadan yapıldı. Aynı kuralın (`blocked`) öteki
   yarısı sınandı: soru soran bir oturum. İş `running` kaldı, başka bir
   dizindeki bağımsız iş ise `pending` kaldı — tek bir bekleyen oturum tüm
   hattı tutuyor.

**Bulunan üç kusur, üçü de kendi commit'inde:**

- `319a5ba` — kuyruğa konan **ilk iş bir tik sonra `failed`** oluyordu. Runner
  `start_session` döner dönmez oturum kimliğini iliştiriyor, ama oturumu
  listeleyecek tarama henüz koşmamış oluyor; `next` bakıyor, bulamıyor,
  `Why::Vanished` yazıyordu. Oysa oturum yaşıyor ve cevabı yazıyordu.
  `START_MS` bu boşluğu kimliksiz iş için zaten örtüyordu, artık kimlik
  geldikten sonrasını da örtüyor. (+1 test; `cargo test --lib` 196.)
- `cd06146` — **düzyazıyla soru soran** bir oturumun işi sekiz saniye sonra
  "bitti" sayılıyor ve zincirin sonraki halkası salınıyordu. Böyle bir soruda
  araç yok: `pending_question` boş, `pending_tool` yanlış, kayıt `Idle` diyor.
  `transcript.rs` artık mesajın son satırındaki soru işaretini okuyor
  (`ends_on_a_question`, paneldeki `looksLikeQuestion` ile aynı kural),
  `Session.asked_question` olarak taşıyor ve `queue::blocked` bunu da sayıyor.
  (+3 test; `cargo test --lib` 199.)
- `4fe8bb3` — iki eskimiş ayar metni: çekmeceyi "iki düğme" diye anlatan
  yardım satırı ve `~/.fleetview.json`'u gösteren altbilgi (durum dosyaları
  bir sürüm önce `%LOCALAPPDATA%\fleetview`'e taşınmıştı).

**Sürüm numarası 0.3.0.** Plan "0.2" diyor ama `v0.2.0` 11 Aralık'ta, planın
hiçbir maddesi yokken etiketlenmiş ve `main` o etiket. Bu dal main'in üstüne
beş özellik koyuyor, yani semver'e göre küçük sürüm artışı. `package.json`,
`tauri.conf.json`, `Cargo.toml` 0.3.0'a çekildi ve sürüm notu
`docs/release-0.3.0.md`'ye yazıldı.

Doğrulama: `cargo test --lib` 199, `cargo clippy --all-targets -- -D warnings`
temiz, `cargo fmt --check` temiz, `npm test` 203, `npm run check` 0 hata.

## Sıradaki ilk adım

**Kod tarafında planlanan iş kalmadı.** Dal `main`'e PR olarak açıldı; kalan
tek şey PR'ın gözden geçirilip birleştirilmesi ve ardından `v0.3.0` etiketi —
etiketi `release.yml` paketliyor.

Birleştirmeden önce bakılabilecek, bu sürümde bilerek bırakılmış iki şey:

- Kuyruğu durduran soru soran oturum tabloda hâlâ **Idle** okunuyor. `blocked`
  artık doğruyu biliyor ama rozet bilmiyor; rozeti değiştirmek `Needs you`
  filtresini, bildirimleri ve auto-sleep'i de etkilerdi, o yüzden bu kusur
  düzeltmesinin dışında bırakıldı.
- Uzun süren ama sessiz bir araç çağrısı (CPU'suz bekleyen bir kabuk)
  `is_stalled` tarafından izin istemi gibi okunuyor ve oturum `Permission`
  görünüyor. 0.2 öncesinden gelen bilinçli bir sezgi; kuyruk da bu yüzden
  duruyor olabilir.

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
