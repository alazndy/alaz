# Ölüm nedenleri, özellikler ve kalıcı hasar (Aşama 1)

Durum: **onaylandı**. 1a ve 1b yapıldı (2026-12-22, `feat/body-1a`). Denge sayıları oynanarak ölçülmedi.

## Verilmiş kararlar
- Özellik yalnız ölümde gelir, rastgeledir, iyi de olabilir kötü de. (Önceki "hayatta kalınan hasar da özellik verir" kararının yerine geçti.)
- Forgiving kipinde kalıcı uzuv kaybı yok.
- Tam körlük yok. Yalnız görüş ve derinlik azalır.

## Kapsam dışı
- Aşama 2: kalıcı uzuv kaybı, tedavi, değnek ve protez, duyu kaybı, portre izleri.
- Aşama 3: göçük, kazan patlaması, elektrik, kimyasal.
- Kararı verilmemiş: nesiller, kabile, şef, çoklu kabile, yapay zekâ kabileleri, PvP.

## Hasar tek noktaya toplanır
`Agent::hurt(miktar, neden)` sağlığı düşüren tek yer olur. Son nedeni kaydeder.

| Bugünkü yer | Neden |
|---|---|
| `world.rs` `run_needs`: açlık, susuzluk, soğuk (tek satırda toplanıyor) | üç ayrı çağrı, sıra: susuzluk, açlık, soğuk (aynı anda öldürürlerse ilki yazılır) |
| `world.rs` `run_needs`: boğulma, kanama, hastalık | `Drowning`, `Bleeding`, `Sickness` |
| `world.rs` kurt ısırığı | `Wolf` |
| `physics.rs` düşme / yuvarlanan taş ve devrilen ağaç | `Fall` / `Blow` |
| `surface.rs` yangın / buzda kayma | `Fire` / `Fall` |

`crates/game/src/main.rs` içindeki `a.health -= 1500` yalnız geliştirici demosudur, kalır.

## Ölüm
- `Event::Died(id)` yerine `Event::Died(id, neden)` olur.
- Bugün ölen kişi `Agent::new` ile sıfırlanıyor (`world.rs` `run_needs`). Özellikler bu satırda yeni bedene taşınır. "Kalıtsal" Aşama 1'de bu demektir.
- İşçi hayvanlar ve botlar bugün ölmüyor. Özellik de almazlar.

## Özellikler
Her ölümde aşağıdaki listeden **bir** özellik rastgele çekilir. İyi ve kötü olasılığı eşittir. Ölüm nedeni sonucu etkilemez.

| Konu | İyi özellik | Kötü özellik |
|---|---|---|
| Kurt | Tetikte: ısırık hasarı %30 az | İnce deri: ısırık hasarı %30 çok |
| Soğuk | Kalın kanlı: soğuk yarı hızda işler | Üşüyen: soğuk %50 hızlı işler |
| Hastalık | Demir mide: hastalık %40 kısa | Hassas mide: hastalık %40 uzun |
| Düşme | Keçi ayağı: düşme hasarı %30 az | Sakar: düşme hasarı %30 çok |

- En çok 3 özellik. Yer doluysa rastgele bir eskisi gider.
- Bir özellik ile karşıtı birlikte olmaz. Karşıtı çekilirse eskisinin yerini alır.
- Aynısı tekrar çekilirse süresi yenilenir.
- **1 gün şartı:** yalnız son doğuşundan beri en az 1 oyun günü yaşayan yeni özellik çeker. Eski özellikler her ölümde taşınır.
- Seçim `rng::hash2` ile (dünya tohumu, kişi, ölüm anı) yapılır. Her bilgisayar aynı sonucu bulur.
- Bilinen sınır: oyuncu günde bir kez ölerek özellikleri yeniden çekebilir. Kötü gelme riski bunun bedelidir.

## Üç yeni neden
| Neden | Ne zaman | Etki |
|---|---|---|
| Sıcak çarpması | 25 °C üstü, su 2000 altında, açıkta ve suda değil (en sıcak an yaz, 27 °C) | susuzluk gibi yavaş hasar |
| Yılan | ilkbahar ve yazda lif veya ot toplarken, %1 | 1500 hasar, 3600 tik hastalık |
| Zehirli bitki | meyve toplarken, %1 | 800 hasar, 5400 tik hastalık |

Şans hesapları `rng::hash2` ile yapılır. Her bilgisayar aynı sonucu bulur.

## Kırık bacak veya kola bağlanır
- Düşme kırığı bacakta olur. Taş veya ağaç kırığı kolda ya da bacakta olur (`hash2`).
- `broken` sayacı kalır. Parça durumu onunla birlikte açılır ve kapanır.
- Bacak: bugünkü yavaşlama. Kol: yavaşlama yok, yük sınırı %50 az, atel yine işe yarar.
- Parçalar sağ ve sol olarak tutulur. Aşama 2'de "iki göz birden kaybolmaz" kuralı bunu gerektirir.

## Zorluk (onayın gerekiyor, soru 1)
| Kip | Özellikler |
|---|---|
| Forgiving | 12 günde solar |
| Realistic | solmaz |
| Creative | verilmez |

## Kayıt ve ağ
- Kayıt biçimi 33'ten 34'e çıkar. 34 = 33 düzeni + sonuna kişi başı `BodyState`. `Agent` içindeki yeni alan `#[serde(skip)]` olur; böylece eski kayıtların okunuşu bozulmaz.
- Eski kayıt yüklenince herkes sağlam ve özelliksiz başlar.
- Yeni alanlar durum özetine (`World::hash`) girer. Eski sürüm kayıtlarda özet zaten doğrulanmıyor (`save.rs`, `version == FORMAT_VERSION`).
- `PROTOCOL` 5'ten 6'ya çıkar.
- Yeni `Event` ve günlükteki yeni `Hazard` değerleri listenin **sonuna** eklenir. Günlük kayda yazılıyor.

## Arayüz (`hud.rs`)
- Ölüm metni nedene göre değişir: "Susuzluktan öldün. Her şeyi bırakıp yeniden başladın."
- "Kırık bacak N sn" çipi kol için "Kırık kol N sn" olur.
- Kazanılan özellik bir kez bildirilir; sağlık panelinde artısı ve eksisiyle görünür.

## Teslimler (onaydan sonra)
**1a: hasar, ölüm ve kırık**
1. `hurt` ve ölüm nedeni. Davranış aynı kalır, testle kanıtlanır.
2. Kayıt 34, göç testi, `PROTOCOL` 6. `BodyState` tümüyle kaydedilir; özellik alanları ve doğuş zamanı 1a'da boş durur. Böylece 1b kayıt biçimini değiştirmez.
3. Kol ve bacak kırığı.
4. `hud.rs` ölüm, hasar ve kırık metinleri.

**1b: özellikler ve yeni nedenler** (1a oynanıp denendikten sonra)
1. Özellikler ve 1 gün şartı.
2. Üç yeni neden. Sıcak çarpması çok seyrek çıkarsa eşiği oynayarak ayarlanır.
3. Özellik ve yeni neden metinleri.

`PROTOCOL` 1b'de 7'ye çıkar, çünkü simülasyon davranışı değişir. 1a ve 1b sürümleri birlikte oynayamaz.

## Doğrulama
- Her neden için sim testi: hasar ve ölüm.
- Özellik testi: aynı ölüm aynı özelliği verir, en çok 3, karşıtlar birlikte olmaz.
- Aynı seed ve aynı komutlar aynı özeti verir.
- 33 biçimli kayıt yüklenir, hiçbir şey kaybolmaz.
- Tam test seti temiz. Denge sayıları insan hızında oynanarak ölçülür.

## Açık sorular
1. Planda "Forgiving geçici, Realistic kalıcı" yazıyor. Kalıcı uzuv kaybı Aşama 2'de olduğu için bunu **özelliklerin solması** olarak yorumladım. Doğru mu?
2. Tablolardaki sayılar uygun mu? Hepsi sonradan ayarlanabilir.

---

# Aşama 2a: kalıcı kol ve bacak kaybı

Durum: **yapıldı** (2026-12-22, `feat/body-2a`). Oynanarak denenmedi.

## Verilmiş kararlar
- Yalnız Realistic. Forgiving ve Creative'de kayıp yok.
- Kayıp, tedavisiz kalınca olur.
- Ölünce yeni beden sağlam doğar.
- Bu teslimde kol ve bacak. Göz, kulak ve portre izleri 2b'de.

## Kayıp ne zaman olur
| Durum | Önleme | Risk |
|---|---|---|
| Kırık atelsiz kaynadı | Atel bağla (`Splinted`) | %30 |
| Yara iltihaplandı: rastgele bir uzuv işaretlenir (`Injured`), ateş tedavisiz geçti | Şifalı ot, alkol ya da sabun | %30 |

- Risk doğunca oyuncu uyarılır: "Kırık bacağın atelsiz; sakat kalabilirsin."
- Bir kişi en çok bir kol ve bir bacak kaybeder. Oyun her zaman oynanabilir kalır.
- İşçi hayvanlar ve botlar kaybetmez.

## Etkiler ve araçlar
| Kayıp | Araçsız | Değnek | Tahta bacak / kanca el |
|---|---|---|---|
| Bacak | hız %45, koşu ve zıplama yok | hız %70, koşu yok | hız %90, koşu var |
| Kol | yük yarı, toplama %30 yavaş | işe yaramaz | yük %20 az, toplama %10 yavaş |

| Eşya | Tarif | Kullanım |
|---|---|---|
| Değnek | 2 dal, 1 lif; elde | çantada durması yeter |
| Tahta bacak | 2 tahta, 1 deri; `tanning` | takılır ve tükenir (`Fitted`) |
| Kanca el | 1 bakır külçe, 1 deri; `tanning` | takılır ve tükenir (`Fitted`) |

## Kayıt ve ağ
- Kayıt biçimi 34'ten 35'e çıkar. Yeni alan yok, ama durum özeti her eşya yuvasını kapsadığı için yeni eşya yeni biçim numarası ister. 33 ve 34 kayıtları açılır.
- Üç yeni eşya `ItemKind` sonuna eklenir. Eski sürümler yeni kaydı okuyamaz.
- `PROTOCOL` 7'den 8'e çıkar.

## Uygulama sırası
1. Atel `Splinted` yapar; kayıp riski ve etkileri.
2. İltihap işareti ve tedaviyle silinmesi.
3. Üç eşya, tarifler, takma.
4. Uyarılar, sağlık göstergesi, `hud.rs` metinleri.

## Doğrulama
- Her yol için sim testi: atelli kırık hiç kaybettirmez, atelsiz bazen kaybettirir, Forgiving hiç.
- Aynı seed aynı sonuç. Kayıt gidiş dönüşü.

---

# Aşama 2b: göz, kulak ve portre izleri

Durum: **yapıldı** (2026-12-22). Ekranda ve sesle denenmedi. Portre yalnız yüz ve omuz gösterdiği için kanca el ve tahta bacak portrede çizilmedi.

## Kayıp ve etkiler (yalnız Realistic)
- Yeni kayıp yolu yok: iltihap artık göz ve kulağı da işaretleyebilir. Aynı %30 risk ve aynı tedavi.
- Aşama 3'teki kazan patlaması kulağı, kimyasal zehirlenme gözü de tehlikeye atar.
- En çok bir göz ve bir kulak. Tam körlük ve tam sağırlık yok.

| Kayıp | Etki | Araç | Araçla |
|---|---|---|---|
| Göz | o taraftaki ekran kenarı kararır; av atışı menzili %25 kısa | Tek gözlük (mevcut `Lens` takılır) | kararma yarıya, menzil %10 kısa |
| Kulak | o taraftan gelen ses %30, genel ses %80 | Kulak borusu (yeni: 1 bakır külçe; `bronzework`) | o taraf %70, genel %100 |

"Derinlik azalır" kararını av menzili olarak yorumladım. Kamera yukarıdan baktığı için ayrı bir derinlik efekti önermiyorum.

## Portre
Göz bandı ya da tek gözlük, kulak yarası, kanca el ve tahta bacak portrede çizilir. Kurt ısırığı ya da darbeyle yaralanan kişide yara izi ölene kadar kalmaz; bu iş kapsam dışı (yeni kayıt bilgisi ister).

# Aşama 3: çağa bağlı ölüm nedenleri

Durum: **yapıldı** (2026-12-22). Oynanarak denenmedi. "Her oyun dakikasında" yerine **her gerçek oynama dakikasında** bir kez zar atılır: oyun dakikası 1 saniyedir ve bu sıklık oynanamaz olurdu.

| Neden | Ne zaman | Etki | Korunma |
|---|---|---|---|
| Göçük (`Collapse`) | derin mağara katında tavandan taş düşerken %10 | 4000 hasar, bacak kırığı | çelik miğfer (hasarı azaltır), sığ katta kal |
| Kazan patlaması (`Explosion`) | buhar altındaki kazanın 3 m yakınında, her oyun dakikasında 1/200 | 3000 hasar, kulak tehlikede | uzak dur |
| Elektrik (`Shock`) | yağmurda, akım altındaki makinenin 1,5 m yakınında, her oyun dakikasında 1/50 | 2000 hasar | yağmurda dokunma |
| Kimyasal (`Chemical`) | çalışan rafinerinin 2 m yakınında, her oyun dakikasında 1/50 | 500 hasar ve hastalık, göz tehlikede | uzak dur, sabun |

- Creative'de hiçbiri olmaz. Forgiving'de hasar vardır, uzuv ya da duyu kaybı yoktur.
- Makine patlayınca bina yok olmaz.
- Şanslar `rng::hash2` ile hesaplanır.

## İskelet (onaydan sonra ilk adım)
- `Cause` sonuna `Collapse`, `Explosion`, `Shock`, `Chemical`.
- `ItemKind` sonuna `EarTrumpet`.
- Takılı tek gözlük ve kulak borusu `PartState::Fitted` olur.
- Kayıt 35'ten 36'ya, `PROTOCOL` 8'den 9'a. `testdata/` içine 35 biçimli örnek kayıt konur.

Sıra: önce 2b, sonra 3.
