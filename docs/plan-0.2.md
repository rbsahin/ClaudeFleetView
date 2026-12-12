# 0.2 planı — bildirimler, feed, kuyruk, diff, çoklu hesap

Orca karşılaştırmasından alınan beş madde. Hiçbiri ağa çıkmıyor: "model
çağrılmaz, pencereyi açık tutmak bedava" sözü 0.2'de de duruyor. Mobil
bildirim kapsam dışı — bildirim sadece bu makinede.

Ön koşul: çalışma ağacındaki yarım işler (`sleep.rs`, `restore.rs`,
`paste.rs`, `git.rs`) önce commit edilsin. Aşağıdaki her madde bunların
üstüne oturuyor.

## 0. Ortak temel: `watch.rs` (önce bu)

Üç madde de aynı şeye ihtiyaç duyuyor: "bir önceki listeye göre ne değişti".
Tek bir geçiş dedektörü yazılıyor, üç tüketici onu okuyor.

- Yeni `src-tauri/src/watch.rs`:
  - `struct Seen { state: SessionState, doing: Option<String>, at: i64 }`
  - `Fleet`'e `pub watch: Mutex<HashMap<String, Seen>>` (anahtar `session_id`).
  - Saf fonksiyon: `fn events(prev, next: &[Session], now: i64) -> Vec<Event>`
  - `enum EventKind { Started, StateChanged { from, to }, Doing(String),
    Finished, Vanished, Slept, Woke, ContextCrossed(u8), GitChanged }`
- Çağrı yeri: `lib.rs`'teki broadcast/heartbeat yolu — `AppHandle` orada,
  `api.rs` saf kalıyor. `api::list_sessions` değişmiyor.
- **Titreme koruması:** registry status dosyası sık sık dalgalanıyor ve
  `SessionState::from_raw` substring eşliyor. Bir geçiş, yeni durum **iki
  ardışık taramada** sabit kalmadan olay üretmiyor.
- Aynı `doing` değeri üst üste geldiğinde olay üretilmiyor (coalesce).
- Test: `watch.rs` içinde `#[cfg(test)] mod tests` — titreme, ardışık aynı
  olay, kaybolan oturum, uyuyan oturumun `Vanished` sayılmaması.

Tahmin: ~0.5 gün.

## 1. Bildirimler (yalnız yerel)

**Amaç:** pencere arkadayken izin isteyen / soru soran / işi biten oturumu
Windows toast'u ile haber vermek.

- Crate: `tauri-plugin-notification = "2"` → `Cargo.toml` + `src-tauri/capabilities/*.json`
  izni + `lib.rs`'de plugin kaydı.
- Yeni `src-tauri/src/notify.rs`: `watch::Event` listesini filtreleyip toast
  atıyor. Hiçbir hata yukarı taşınmıyor — bildirim gidemedi diye panel durmaz.
- Hangi olay bildirilir:
  - `→ Permission` ve `→ NeedsYou`: yüksek öncelik, her zaman
  - `Finished` (owned + `handoff_done`, ya da uzun `Idle`): normal
  - `Vanished` (owned oturum çöktü): yüksek
  - `ContextCrossed(85)`: opsiyonel, varsayılan kapalı
- Gürültü kontrolü:
  - oturum başına cooldown (varsayılan 60 sn)
  - FleetView penceresi odaktaysa bildirim yok (`onlyWhenHidden`, varsayılan açık)
  - aynı oturumun aynı olayı tekrarlarsa yeni toast yerine atlanıyor
- Tıklama: Windows'ta toast aksiyonları sınırlı; tıklayınca uygulama öne
  geliyor ve `app.emit("notify-click", session_id)` ile ilgili satır
  seçiliyor. Toast içinde "Allow/Deny" butonu **yok** — toast'tan PTY'ye
  yazmak bu sürümün kapsamı değil.
- Prefs (`src/lib/prefs.svelte.ts`): `notify: { enabled: false, needsYou,
  permission, finished, died, context85, sound, onlyWhenHidden, cooldownSec }`
  — varsayılan kapalı, Settings'te yeni bölüm.
- i18n: `src/lib/i18n.ts`'e başlık/gövde şablonları.
- **Kenar durum:** `dev` çalıştırmasında Windows toast'u görünmeyebilir ya da
  yanlış uygulama adıyla çıkabilir; doğrulama **kurulu** (MSI/NSIS)
  derlemede yapılacak.
- Test: filtreleme ve cooldown saf fonksiyon olarak (`notify::should_send`);
  toast çağrısının kendisi test edilmiyor.

Tahmin: ~0.5–1 gün.

## 2. Agents feed

**Amaç:** "sabah ne oldu" sorusunun cevabı. Anlık durum değil, zaman sıralı akış.

- Yeni `src-tauri/src/feed.rs`:
  - bellekte ring buffer (2000 olay) + state dizinine `feed.jsonl` (append-only)
  - rotasyon: ~5 MB veya 7 günden eskisi atılır; açılışta son N olay okunur
  - `watch::Event`'leri aynen saklar, ayrı bir hesaplama yok
- Komutlar (`api.rs` düz fonksiyon + `lib.rs` ince sarmalayıcı + `dispatch`
  adı): `feed_events { since: Option<i64>, session_id: Option<String>,
  limit: u32 }`, `feed_clear`.
- UI: `src/lib/Feed.svelte` — sağda açılır çekmece (genişliği sürüklenebilir,
  `prefs.feed.width`). Olay tipine ve oturuma göre filtre, bağıl zaman
  ("3 dk önce"), satıra tıklayınca tabloda o oturum seçiliyor.
- `src/lib/feed.ts`: tipler + gruplama (aynı oturumun ardışık `Doing`
  olayları tek satırda toplanıyor) + tip başına ikon/renk.
- Prefs: `feed: { open: false, width: 340, types: [...] }`
- **Kenar durum:** çalışan oturum `doing`'ini saniyede birkaç kez
  değiştirebiliyor → oturum başına dakikada en fazla N olay, fazlası
  "+12 adım" olarak katlanıyor.
- Test: `feed.test.ts` gruplama/filtre; Rust tarafında rotasyon ve yarım
  yazılmış jsonl satırının atlanması.

Tahmin: ~1–2 gün.

## 3. Orchestration — prompt kuyruğu ve basit zincir

**Kapsam kararı:** DAG yok. İki şey var: (a) iş kuyruğu, "A bitince B
başlasın" tek bağımlılıkla; (b) açık bir oturuma sıradaki promptu yazmak.
`autocontinue.ts` + `protocol.ts` mekaniği aynen yeniden kullanılıyor.

- Yeni `src-tauri/src/queue.rs`: state dizininde `queue.json`, atomik yazım
  (`prefs.rs`'deki tmp+rename deseni). Komutlar: `queue_load`, `queue_save`.
- `Job { id, cwd, prompt, model, effort, dependsOn: Option<String>,
  status: pending|running|done|failed, sessionId: Option<String>,
  createdAt, startedAt, endedAt }`
- Koşturucu frontend'de (`autocontinue.ts` gibi, aynı nedenle: oturum
  durumunu zaten orada izliyoruz):
  - `src/lib/queue.svelte.ts` — durum ve kalıcılık
  - `src/lib/plan.ts` — **saf** planlayıcı:
    `next(jobs, sessions, limits) -> Action[]`. Testlerin tamamı buraya bakıyor.
- Bir iş ne zaman "bitti" sayılır: `handoff_done`, ya da `Idle` + bekleyen
  soru yok + `GRACE_MS` boyunca sabit. `Permission`/`NeedsYou` işi durdurur
  ve bir sonrakini **başlatmaz** — kullanıcı müdahalesi bekleniyor.
- Korumalar (`autocontinue.ts`'ten birebir): yalnız `Attached`/owned oturum,
  `pending_question` varsa yazma yok, cooldown, tur sayısı üst sınırı,
  eşzamanlı iş sınırı (`prefs.queue.concurrency`, varsayılan 2).
- UI: `src/lib/Queue.svelte` — iş ekle (dizin `pick.ts`, model/effort
  `choices.ts`), sırala, iptal et, "şu bitince" seç; tablo başlığında
  "kuyrukta N" sayacı; bekleyen işler tabloda ayrı bölümde soluk satırlar.
- **Risk:** beş maddenin en riskli olanı. Bir işin bittiğini yanlış anlamak,
  sıradakini yarım bir ağacın üstüne başlatır. Bu yüzden "bitti" kararı tek
  bir saf fonksiyonda ve testli; şüphede kalırsa **başlatmıyor**.
- Test: `plan.test.ts` — bağımlılık sırası, eşzamanlılık sınırı, soru gelince
  durma, başarısız işin bağımlılarını `pending` bırakması, aynı işin iki kez
  başlatılmaması.

Tahmin: ~2–3 gün.

## 4. Diff viewer

**Amaç:** Git kolonu şu an sadece sayı veriyor (●N ↑N ↓N). İçeriği görmek.

- Yeni `src-tauri/src/diff.rs`, `git.rs`'in disiplinini aynen izliyor: repo
  başına TTL'li cache, yavaş repo daha seyrek sorulur, `--no-optional-locks`
  ile hiçbir kilit alınmaz.
  - liste: `git -C <repo> --no-optional-locks diff --numstat --name-status`
    (ayrıca `--cached` ile staged), untracked için `status --porcelain`
  - dosya: `git ... diff --unified=<n> -- <path>`; binary atlanıyor
  - sınırlar: dosya başına ~200 KB / 2000 satır, üstü kırpılıyor ve
    "kırpıldı" olarak işaretleniyor
- Komutlar: `session_diff { id, staged } -> DiffSummary { files: [{ path,
  status, added, removed, binary, truncated }] }` ve
  `file_diff { id, path, staged, context } -> String`.
- UI: `src/lib/Diff.svelte` — satır genişletme yerine sağ panel (feed ile
  aynı çekmece alanını sekmeli paylaşıyor). Üstte dosya listesi + ekleme/
  silme sayıları, altta seçili dosyanın unified diff'i. Renkler `theme.css`'e
  iki token olarak ekleniyor; sözdizimi boyama yok.
- `src/lib/diff.ts`: unified çıktıyı satır satır sınıflandırma (hunk başlığı,
  ekleme, silme, bağlam) ve rename gösterimi.
- Prefs: `diff: { open: false, context: 3, wrap: false }`
- Faz 2 (bu sürümde değil): seçili satırları prompt olarak ajana gönder —
  kuyruk ve `terminal_write` yolu hazır olacağı için küçük bir ek.
- Test: Rust'ta `--numstat`/`--name-status` parse (rename, binary, untracked,
  boşluk içeren yol); `diff.test.ts`'te satır sınıflandırma.

Tahmin: ~1.5–2 gün.

## 5. Çoklu abonelik / hesap

**Amaç:** birden fazla Claude hesabının kotasını tek yerde görmek.

Bu maddenin görünmeyen bir yarısı var, o yüzden iki faza bölünüyor.

**Faz 1 — kota göstergesi (bu sürüm).**
- `quota.rs` bugün sabit `~/.claude/fleetview-quota.json` ve `~/.claude.json`
  okuyor. Yollar bir config dizinine göre çözülecek şekilde
  parametreleştiriliyor (`CLAUDE_CONFIG_DIR` mantığı).
- Prefs: `accounts: [{ id, label, configDir }]`. **Liste boşsa bugünkü
  davranış aynen sürüyor** (tek "default" hesap) — geriye tam uyumlu.
- `host_metrics` payload'ı `quota: Quota` yerine `quotas: Vec<AccountQuota>`
  taşıyor; tek hesapta görünüm değişmiyor.
- UI: `HostBar.svelte`'de hesap başına kompakt satır (etiket + 5s/7g yüzde +
  `Live`/`Cache` işareti). Settings'te hesap ekle/kaldır (dizin seçimi
  `pick.ts` ile).
- Test: hesap başına parse, boş liste geriye uyumu, okunamayan bir dizinin
  diğerlerini düşürmemesi.

**Faz 2 — hesap başına oturum keşfi (sonraki sürüm).**
Oturum listesi `~/.claude/sessions` dizinine bağlı ve her hesabın kendi
dizini var. Çoklu hesabı gerçekten desteklemek `registry::scan`'i dizin
başına çalıştırmak, `Session`'a `account` alanı eklemek ve bir "Account"
kolonu getirmek demek. Kapsam sürprizi burada; faz 1'e karıştırılmıyor.

Tahmin: faz 1 ~1 gün, faz 2 ~1–2 gün.

## Sıra ve toplam

1. Yarım işleri commit et
2. `watch.rs` (ortak temel)
3. Bildirimler
4. Agents feed
5. Diff viewer
6. Çoklu hesap faz 1
7. Orchestration (en riskli, en sona)

Toplam ~7–10 gün. 5. ve 6. maddeler diğerlerinden bağımsız; sadece
bildirimler ve feed `watch.rs`'e bağlı.

## Her maddede unutulmayacaklar

- `api.rs` düz fonksiyon → `lib.rs` ince `#[tauri::command]` → `dispatch`
  adı: üçü birlikte, yoksa yerel ve uzak panel ayrışır.
- Yeni prefs alanı → `prefs.svelte.ts`'te varsayılan + Settings'te kontrol +
  eski `prefs.json`'ın o alan olmadan açılabilmesi.
- Yeni metin → `i18n.ts`.
- Diskten okunan her yeni alan permissive: eksik ya da tip değiştirmiş bir
  alan o kolonu düşürür, listeyi düşürmez.
- README'ye özellik ve sınır notu.

## Durum (2026-12-12)

Dal: `worktree-watch-phase1` (origin'e push'lu). **0.2'nin yedi maddesi de
bitti**; 7. madde (Orchestration) 7a + 7b + 7c ile kapandı.

| Sıra | Madde | Durum | Commit |
| --- | --- | --- | --- |
| 1 | Yarım işleri commit et | bitti | `3581c3d` |
| 2 | `watch.rs` ortak temel | bitti | `e763ee1` |
| 3 | Bildirimler | bitti | `0d426bb` |
| 4 | Agents feed | bitti | `88805e2` |
| 5 | Diff viewer | bitti | `a8cb45f` |
| 6 | Çoklu hesap faz 1 | bitti | `ba54b1f` |
| 7 | Orchestration (kuyruk) | bitti — 7a + 7b + 7c | — |

Çoklu hesabın faz 2'si (hesap başına oturum keşfi) bilerek dışarıda; 0.2'nin
kapsamı değil, README'de sınır olarak yazılı.

Her fazdan sonra yeşil kalması gerekenler: `cargo test --lib`,
`cargo clippy --all-targets -- -D warnings`, `npm test`,
`npx svelte-check --threshold error`. Bu commit'te dördü de yeşil
(201 + 194 test, 0 uyarı).

### 7. maddenin adımları

- **7a — veri modeli ve planlayıcı (bitti).** `src-tauri/src/queue.rs`:
  `Job`/`Status`/`Limits`/`Action` + saf `next(jobs, sessions, limits, now)
  -> Vec<Action>` + `apply`/`attach`/`cancel`/`prune` + `load`/`save`
  (`queue.json`, tmp+rename). 31 test `#[cfg(test)]` içinde.
- **7b — host tarafı koşturucu (bitti).** `queue.rs`'de `Runner` (worklist +
  `Limits`), `Fleet`'e `queue: Mutex<Runner>`; `broadcast` içinde
  `api::run_queue` her taramada `tick` çağırıyor ve bir şey çıkarsa
  `app.emit("queue", Update { actions, jobs })`. Komutlar: `queue_load`
  (okuma), `queue_save`, `queue_cancel`, `queue_attach` — üçü de
  `api.rs` + `lib.rs` + `dispatch` + `is_write`. `#![allow(dead_code)]`
  kaldırıldı. 9 yeni test (toplam 199).
- **7c — frontend (bitti).** `src/lib/jobs.svelte.ts` (`queue` state +
  `startQueue` + ekle/düzenle/sırala/sil/iptal + izinli ayrıştırma),
  `src/lib/Queue.svelte` (drawer'ın üçüncü sekmesi: form, sıra, denetimler),
  başlıkta "N queued" çipi, `prefs.queue.concurrency` + Settings → Fleet
  kontrolü, i18n metinleri, README'de "Queue" bölümü ve sınırları.
  `jobs.test.ts` 15 test (ayrıştırma, sayım, sıralama, döngü reddi).

7c'deki kararlar (ve plandan iki sapma):

- **Dosya adı `jobs.svelte.ts`, planda yazan `queue.svelte.ts` değil.**
  Windows'ta `queue.svelte.ts` ile `Queue.svelte` TypeScript için tek dosya
  (yalnız harf büyüklüğüyle ayrılıyor) ve `svelte-check` 34 hata veriyor.
  Panel `Queue.svelte` kaldı (Feed/Diff ile aynı desen), veri `jobs`.
- **`Start` eylemi `start_session` ile yürütülüyor, `terminal_open` + paste
  ile değil.** Prompt oturumun kendi ilk prompt'u olarak gidiyor
  (`claude --bg -- <prompt>`, `NewSession.svelte`'in yıllardır kullandığı yol):
  tek çağrı, ya işi başlatıyor ya nedenini söylüyor. `autocontinue.ts` paste
  ediyor çünkü oturumu zaten var ve başka giriş yok; bir işin oturumu henüz
  yok, `terminal_open` da var olan bir job id'sine `claude attach` yapıyor —
  yani paste yolu zorunlu olarak "önce spawn et" ile başlıyor. Paste'in
  getirdiği her şey (pty, 2.5 s + 4 s bekleme, düşen paste, üç deneme,
  transkriptten doğrulama) kârsız risk.
- **Protokol (`protocol.ts`) işin prompt'una eklenmiyor.** Protokol "durakla,
  handoff'unu yaz, ben geri yazacağım" diyor; kuyruktaki bir iş için bunu
  yapacak kimse yok, ve bekleyen oturum `GRACE_MS` sonra "bitti" okunur —
  yani yarım ağacın üstüne sıradaki iş başlar. Bir iş tek prompt; fazları
  olan kullanıcı onları ayrı işler olarak yazıyor (`dependsOn` zinciri).
- **7a'ya bir kural eklendi** (`settled` artık `job.started_at` alıyor):
  oturum, iş alındığı andan *sonra* kendi adına bir hareket göstermedikçe
  "bitti" sayılmıyor. Yeni açılmış bir oturum prompt'unu alıp çalışmaya
  başlayana kadar `Idle` okunuyor — soğuk başlangıçta 8 sn'den uzun — ve
  "bu iş var olmadan önce beri sessiz" cümlesi "bu işi bitirdi" demek değil.
  Bu kuralsız kuyruk işi başlattıktan saniyeler sonra `Done` yazıp bağımlısını
  dokunulmamış bir ağaca salıyordu. Bedeli: prompt'u hiç ulaşmayan bir oturum
  işini sonsuza dek `Running` tutuyor — modülün tercih ettiği duruş.
  2 yeni test; `running()` fixture'ı artık `T0 - GRACE_MS * 4`'te alınmış.
- Panel `queue` olayına **drawer açık olmasa da** abone (App.svelte'in açılış
  effect'i): host işleri açık panele dağıtıyor, yalnız izlenirken çalışan bir
  kuyruk kuyruk olmaz.
- `queue_cancel` host'ta olay yayınlamıyor, bu yüzden panel iptal ettiği satırı
  kendi güncelliyor (`cancelJob`). Tek yazar olan satır o an panelin elinde.
- Aynı host'ta iki panel (pencere + tarayıcı) aynı `Start`'ı iki kez yürütür.
  Panelin tek olduğunu anlamasının yolu yok; README'de sınır olarak yazılı.

**Plandan sapma (bilinçli):** planın 3. bölümü saf planlayıcıyı
`src/lib/plan.ts`'e koyuyordu; `queue.rs`'de, Rust'ta duruyor. Gerekçe:
"iş bitti mi" kararı bu maddenin tek riskli parçası ve host hem taramaya
hem `watch`'a zaten sahip — karar tek yerde, `cargo test` altında. Frontend
yalnız eylemleri yürütüyor, karar vermiyor. Dolayısıyla `plan.test.ts` yok;
onun karşılığı `queue::tests`.

7a'daki kararlar (koddan okunmayan kısmı):

- Bir iş "bitti": `handoff_done`, ya da `Idle` + bekleyen soru yok +
  `GRACE_MS` (8 sn) sabit. Başka hiçbir şey. Şüphede kalırsa başlatmıyor.
- `Permission`/`NeedsYou`/`Asleep`/`pending_question` olan **tek bir** oturum
  tüm kuyruğu durduruyor; sadece kendi işini değil.
- Aynı `cwd`'de iki iş asla birlikte koşmuyor (eşzamanlılık sınırı ne derse).
- Bağımlısı aynı tur içinde başlamıyor: `Done` bir tarama yazılıp okunuyor.
- Başarısız/iptal/olmayan öncül, bağımlılarını sonsuza dek `pending`
  bırakıyor — duran kuyruk, okunan kuyruk.
- `session_id` alanı hem oturum id'si hem arka plan job id'si ile eşleşiyor
  (`/clear` oturum id'sini değiştiriyor).
- İş alındığı anda `Running`; `START_MS` (60 sn) içinde oturum doğmazsa
  `Failed { NeverStarted }` — yoksa slot sonsuza kadar tutulur.

7b'deki kararlar (7c'nin bilmesi gerekenler):

- Alan adı `queue` ama tipi `Mutex<Runner>`, planda yazan `Mutex<Queue>`
  değil: `Queue` dosyanın şekli, `Runner` çalışma zamanı (worklist + prefs'ten
  okunan `Limits`). `notify::Sink` ile aynı desen; `save_prefs` her ikisinin
  de `load_prefs`'ini çağırıyor, yani eşzamanlılık sınırı bir sonraki
  taramada geçerli.
- `tick` planlar, `apply` eder, dosyayı yazar ve **yalnız gerçekten uygulanan**
  eylemleri döndürür. Bu yüzden aynı `Start` iki kez yayınlanamaz; frontend
  idempotentlik derdi taşımıyor.
- `queue_save` listeyi ezmiyor, `queue::merge` ile birleştiriyor: panel
  kullanıcının yazdığına sahip (cwd, prompt, model, effort, dependsOn, sıra),
  host çalıştırmanın yazdığına (status, sessionId, createdAt, startedAt,
  endedAt). Panelin listeden attığı satır silinir — `Running` olan hariç, o
  kalır (slot muhasebesi host'ta). İş silmek değil durdurmak isteniyorsa
  `queue_cancel`.
- Yeni iş her zaman `Pending` doğar; panel status gönderemez.
- `queue` olayı yalnız eylem varken çıkıyor (neredeyse her tarama boş) ve
  `jobs`'u da taşıyor: panelin gördüğü satırlar ile yapacağı iş tek taramadan
  geliyor. Panel açılışta bir kez `queue_load` çağırıyor.
- Yazma hatası yukarı taşınmıyor (`queue_save` hariç): dosya kilitliyse kuyruk
  bellekte çalışmaya devam ediyor.
- Testler `Runner::persist`'te `cfg!(test)` ile diske çıkmıyor; `cargo test`
  makinenin gerçek state dizinine dokunmuyor.
