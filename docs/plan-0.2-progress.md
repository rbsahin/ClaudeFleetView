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
| 6 | Orchestration: kuyruk + basit zincir | § 3 | todo |

Faz 5'in "faz 2"si (hesap başına oturum keşfi) bu sürümün kapsamı dışında;
plan böyle söylüyor.

## Son oturumda ne yapıldı

**Faz 5 — çoklu hesap, faz 1 (kota göstergesi).**

Faz 4 gibi sıfırdan yazılmadı: paralel `worktree-watch-phase1` hattındaki
`ba54b1f` ("A gauge for every account, not just the one") `cherry-pick -n`
ile alındı. İki çatışma çıktı, ikisi de bu dalın kendi kararlarından:
`api.rs`'in `save_prefs`'i ve `prefs.svelte.ts`. Geri kalan dokuz dosya
(`quota.rs`, `metrics.rs`, `HostBar.svelte`, `Settings.svelte`, `i18n.ts`,
`types.ts`, `App.svelte`, `reconcile.test.ts`, README) temiz uyguladı.

Host:

- `quota.rs`: `~/.claude` sabiti kalktı. Her okuma bir yapılandırma dizini
  üstünden gidiyor, hesap başına çözülüyor: prefs'in adlandırdığı dizin,
  yoksa `CLAUDE_CONFIG_DIR`, yoksa `~/.claude`. `.claude.json` dizinin
  **içinde ve yanında** aranıyor — varsayılan kurulumun eskisi gibi okunması
  bunu gerektiriyor. `Accounts::parse` prefs'i permissive okuyor (id'siz ya
  da nesne olmayan girdi kendi başına düşüyor, yinelenen id atılıyor, en çok
  8), boş/yok liste tek "default" hesap demek. `read_all` hesapları
  figürlerine eşliyor; okunamayan dizin o hesabın tirelerini veriyor ve
  diğerlerine hiçbir şeye mal olmuyor. `(path, mtime)` önbelleği korundu.
- `metrics.rs`: payload `quota: Quota` yerine `quotas: Vec<AccountQuota>`.
  `MetricsPayload::of` artık `&Accounts` alıyor — diskten burada okumuyor,
  çünkü bu iki saniyede bir koşuyor.
- `api.rs`: `Fleet.accounts: Mutex<Accounts>`, başlangıçta
  `Accounts::from_stored()`. `store_sample`/`host_metrics` listeyi
  **klonlayıp kilidi bırakarak** metrics kilidini alıyor; ikisini ters
  sırada almak kilitlenme yazmaktır.

Frontend: `prefs.accounts: Account[]` (varsayılan boş), `reconcile` alan alan
okuyor, `addAccount`/`removeAccount`/`setAccountLabel`, `ACCOUNTS_MAX = 8`,
`DEFAULT_ACCOUNT = "default"`. `HostBar` hesap başına kompakt satır çiziyor
(etiket + 5s/7g + `live`/`cache` işareti), **etiketleri yalnız birden fazla
hesap varken** gösteriyor. Settings → Interface → Accounts ekle/kaldır/
yeniden adlandır, dizin `pickDirectory` ile seçiliyor.

Doğrulama: `cargo test` 153 geçti (145 → +8), `cargo clippy --all-targets -D
warnings` temiz, `cargo fmt` uygulandı ve `--check` temiz (taşınan commit iki
yerde farklı sarılmıştı), `npm test` 188 geçti (185 → +3), `npm run check` 0
hata, `npm run build` temiz. Faz 3/4/5'in hiçbiri çalışan bir derlemede elle
görülmedi: çekmecenin yerleşimi ve **başlıktaki çoklu hesap satırları** bir
sonraki `tauri dev`'de bakılmalı.

## Sıradaki ilk adım

**Faz 6 — orchestration: kuyruk + basit zincir (plan § 3).** Sırayla:

1. `docs/plan-0.2.md` § 3'ü oku. Plan bunu en riskli madde sayıyor ve en sona
   koymuş; 0.2'nin son fazı bu.
2. Paralel hattaki karşılıkları: `git show 0ef8770`, `a373c90`, `30513bf` —
   § 3 orada üç commit'e bölünmüş. Faz 4 ve 5 bu yolla taşındı; önce
   üçünün `--stat`'ına bakıp hangi sırayla `cherry-pick -n` edileceğine karar
   ver. Çatışma `api.rs` (dispatch + `Fleet`), `prefs.svelte.ts`,
   `App.svelte` ve `watch.rs`'in tüketicilerinde beklenir.
3. Kuyruk `watch.rs`'in `Finished` olayına bağlanacak — "uzun `Idle`"
   kararının tüketicide olduğu notu (aşağıdaki Kararlar) burada işe yarıyor.
4. Komut/prefs deseni değişmedi: `api.rs` düz fonksiyon + `lib.rs` ince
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
