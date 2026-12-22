# Oyunun genel incelemesi: kıyı, su, fizik, karakterler

Tarih: 2026-12-22. Dal: `feat/body-2b`. Durum: **yalnız inceleme ve plan**, oyunun kodu değişmedi.

Her iddianın kaynağı yazılıdır:
- **[ölçüldü]**: geçici bir denetim programı sayıyı verdi.
- **[görüldü]**: oyunun ekran görüntüsünde var.
- **[koddan]**: yalnız kod okundu, denenmedi.

## Özet

**Önce kıyı hatası düzeltilsin.** Hata gerçek, sebebi belli ve denenen düzeltme işe yaradı.

1. **Su yokuş yukarı tırmanıyor.** Göl ve nehir kenarında su yüzeyi 10,7 metreye kadar yükseliyor. Açık denizde bu hata neredeyse yok. [ölçüldü, görüldü]
2. **Çok oyunculu oyun bozulabiliyor.** Kurtların listesi eskiyor. Oyuna sonradan katılanın dünyası ev sahibininkinden ayrılıyor. 6 denemenin 3'ünde oldu. [ölçüldü]
3. **Zıplamak kuralları deliyor.** Zıplayan kişi barınağın içinden geçiyor. Suda da yüzmekten 2,3 kat hızlı gidiyor. [ölçüldü]
4. **Kurtlar binaların içinden geçiyor ve kayalığa anında tırmanıyor.** [ölçüldü]
5. **Suyun gerçek bir derinliği, dibi ve eğimi yok.** Bütün sular tek düzeyde duruyor. [koddan]
6. **Karakterlerin ilk dört aşaması birbirinin aynısı gibi.** At, geyik ve köpek de birbirine çok benziyor. [görüldü]

## Kıyı ve deniz seviyesi

### Ne oluyor
Su karesinin doğu ve güney kenarı, yanındaki karanın yüksekliğine çekiliyor. Su da yamaca bir örtü gibi tırmanıyor. [görüldü]

Hata her yönde görünmez. Varsayılan kamera açısında tırmanan su çoğu kez tepenin arkasında kalır. Kamera döndürülünce açıkça görünür. "Bazen oluyor" izlenimi büyük olasılıkla bundandır.

### Ölçüm
Her boyutta 8 tohum (1-8) denendi. Deniz seviyesi 0'dır. Tabloda yüzeyi yükselen su karelerinin oranı var. [ölçüldü]

| Dünya | Su türü | Su karesi | 5 cm üstü | 50 cm üstü | 1,3 m üstü | En yüksek |
|---|---|---|---|---|---|---|
| 128 | göl/durgun | 5.188 | %11,6 | %9,5 | %4,3 | 4,5 m |
| 128 | nehir | 9.466 | %1,6 | %0,8 | %0,1 | 2,5 m |
| 256 | göl/durgun | 18.322 | %13,9 | %10,3 | %6,2 | 7,0 m |
| 256 | nehir | 28.392 | %1,9 | %1,0 | %0,3 | 7,2 m |
| 512 | göl/durgun | 29.408 | %2,2 | %2,1 | %2,0 | 6,7 m |
| 512 | nehir | 56.088 | %3,5 | %2,2 | %0,8 | 10,7 m |
| 1024 | göl/durgun | 113.163 | %2,5 | %2,4 | %2,3 | 9,6 m |
| 1024 | nehir | 266.104 | %3,5 | %2,1 | %0,8 | 10,7 m |
| 2048 | göl/durgun | 550.300 | %2,5 | %2,5 | %2,3 | 10,5 m |
| 2048 | nehir | 1.172.173 | %3,2 | %2,0 | %0,8 | 10,7 m |
| 8192 (orta 2048 karelik alan) | göl/durgun | 419.019 | %0,06 | %0,06 | %0,06 | 9,6 m |
| 8192 (orta alan) | nehir | 690.416 | %0,1 | %0,1 | %0,1 | 9,9 m |
| 128-2048 | deniz | 8,9 milyon | 0 kare | 0 | 0 | 0 |
| 8192 (orta alan) | deniz | 13 milyon | 22 kare | 0 | 0 | 0,24 m |

"Göl/durgun" satırında akıntısı sıfır olan bütün iç sular var. Bir bölümü akıntısı sıfıra yuvarlanmış nehir kenarı olabilir.

Bakılacak örnekler (tohum / boyut / kare):
- 5 / 256 / (93, 191): 5,9 m
- 2 / 256 / (23, 52): 4,0 m
- 8 / 256 / (255, 39): 7,2 m, haritanın doğu kenarı
- 1 / 512 / (313, 418): 8,6 m
- 4 / 512 / (90, 314): 10,7 m

Kıyı karaları da çok dik. 256'lık dünyada suya değen kara karelerinin %12,6'sı 1,3 metreden yüksek bir köşe taşıyor. [ölçüldü]

### Kök sebep
1. Yükseklik karenin ortasında değil, **kuzeybatı köşesinde** tutuluyor (`crates/sim/src/map.rs:674`, `elevation_mm`). Su karesinin öbür üç köşesi komşu karelere ait. Komşu karaysa köşe karanın yüksekliğini alıyor.
2. Ayrı bir su düzeyi yok. Çizim suyu zemin yüzeyinin üstüne boyuyor (`crates/render/src/shader.wgsl:188`, `place`). Simülasyon da yüzen kişiyi aynı yüzeye koyuyor (`crates/sim/src/nav.rs:330`, `crates/sim/src/world.rs:3841`). Yüzen bir kişi 5,6 m yükseklikte ölçüldü. [ölçüldü]
3. Küçük dünyada göller kıyı eğimi olmadan kesiliyor. Göl içi 94'e iniyor, komşu kare olduğu gibi kalıyor (`crates/sim/src/rivers.rs:158-163`). Küçük dünyadaki göl oranının yüksek olması buna uyuyor.
4. 256'lık haritanın dışında nehir oyulmuyor (`rivers.rs:50-55`). Bu yüzden doğu ve güney kenarındaki nehir, dışarıdaki tepeye tırmanıyor.

### Denenen düzeltme
Kural: **"Suya değen köşe deniz seviyesindedir."** Kural geçici bir kopyada `elevation_mm` içine yazıldı.
- Yükselen su karesi bütün boyutlarda **0** oldu. [ölçüldü]
- Aynı iki yerin görüntüsünde su düz duruyor. [görüldü]
- `alaz-sim` testleri geçti: 306 geçti, 0 kaldı, 14'ü zaten atlanıyor. [ölçüldü]
- Kalan kusur: çok dik kıyıda su kenarı küçük dişler yapıyor. Kıyı çizgisi karaya biraz taşıyor. [görüldü]

Ölçülmeyen: büyük dünyada açılış süresine etkisi, eski kayıtlarla davranışı.

**Eski kayıtlar için uyarı.** Mağara biçimi yüzey yüksekliğinden hesaplanıyor (`crates/sim/src/cave_terrain.rs:98`). Kural simülasyonda herkese açılırsa eski dünyalarda su kenarındaki mağaralar kayabilir. Bu yüzden iki adım öneriliyor: önce yalnız çizim, sonra yeni tohum etiketiyle simülasyon. Yalnız çizimde yapılan biçimi ayrıca denenmedi.

### Dünyanın kenarı
Deniz ve kara haritanın sınırında düz bir çizgiyle bitiyor. Ötesi koyu bir boşluk. [görüldü] "Denizin devamı" sözüyle bu da kastedilmiş olabilir.

## Su

### Bugün nasıl çalışıyor
- **Yükseklik:** deniz, göl ve nehir aynı düzeyde, 0'da. Tepedeki nehir bile deniz seviyesine kadar oyuluyor (`rivers.rs:17`, `map.rs:968-995`). Şelale ve eğim yok. [koddan]
- **Derinlik:** yalnız üç değer var: kuru, sığ, derin. Karaya bir kare uzaklık sığ, ötesi derin (`map.rs:1250`). Dip yok. [koddan]
- **Akıntı:** yalnız nehirlerde var. 256'lık 6 dünyada nehir karelerinin %54-70'i en çok 2 mm/tik, yani saniyede 12 cm. En hızlısı 10 mm/tik, saniyede 60 cm. [ölçüldü] Tamsayı yuvarlaması yavaş suyu basamaklı yapıyor (`map.rs:1269-1271`). [koddan]
- **Çizim:** renk kıyıya uzaklıktan geliyor. Dalga, köpük, güneş parıltısı ve akıntı çizgileri var (`shader.wgsl:733-820`). [koddan]

### Gerçekçi durmayan şeyler
1. Yamaca tırmanan su (yukarıda). [görüldü]
2. Kıyı çizgisi köşeli. Kareler 45 ve 90 derecelik kırıklar olarak okunuyor. [görüldü]
3. Her kıyıda aynı kalınlıkta açık mavi bir şerit var. Küçük gölet ve nehir de deniz gibi köpürüyor. [görüldü]
4. Su neredeyse opak. Dip yalnız ilk 0,9 metrede hafif bir benek (`shader.wgsl`, "sea floor shows through"). [görüldü, koddan]
5. Kumsal eğimsiz. Kara karelerinin %14-22'si tam su düzeyinde duruyor. Ham yükseklik 95-108 arası hep 0 oluyor (`map.rs:999`). [ölçüldü]
6. Su çarkı durgun gölde ve denizde de çalışıyor. Yerleştirme yalnız "3 kare içinde su var mı" diye bakıyor (`world.rs:1998-2006`). Güç hesabı akıntıya hiç bakmıyor (`world.rs:3565`). [koddan]

### Gerçekçi su bu oyunda ne demek
Tam sıvı benzetimi önerilmiyor. Her oyuncuda aynı sonucu tamsayıyla vermesi ve her tikte hesaplanması gerekir. Bunun yerine:
- **Simülasyon (tamsayı, tohumdan):** su düzeyi ile dip iki ayrı sayı olsun. Derinlik = düzey − dip. Yüzme, yürüme ve akıntı bu derinliği kullansın.
- **Nehir eğimi:** düzey akış yönünde hep insin. Kaynaktan denize basamaklı düzey, dik yerde şelale çıkar.
- **Çizim (ondalık sayı serbest):** ayrı bir su yüzeyi, altında görünen dip, derinliğe bağlı renk ve saydamlık. Dalga boyu su kütlesinin genişliğine bağlansın.

## Fizik

### Neler var
Zıplama ve düşme, devrilen ağaç, yuvarlanan taş, suda sürüklenen parça, tırmanma hızı sınırı, eğim, çamur, buz, yangın, nehir akıntısı. Hepsi tamsayı. Yerçekimi 9,81 m/sn² ve ağacın devrilme ivmesi doğru formülle hesaplanıyor. [koddan]

### Hatalar (önem sırasıyla)

| # | Hata ve örnek | Yer | Kaynak |
|---|---|---|---|
| F1 | **Kurt listesi eskiyor, dünyalar ayrılıyor.** Kovalayan kurt 16 metrelik bölgesini değiştirince liste yenilenmiyor. Ortadaki anlık görüntüden başlayan ikinci dünya 3, 5 ve 6 numaralı tohumda (512) saptı. Tohum 3 ve 5'te ilk tikte, 6'da 8.278 tik sonra. Liste her tikte yeniden kurulunca 6 tohumda da sapma kalmadı. | `world.rs:3713-3717` | ölçüldü |
| F2 | **Zıplayınca bina yok sayılıyor.** Yürüyen kişi barınağın merkezine 2 m kala durdu. Zıplayan kişi merkezin 2 mm yanından geçti. | `physics.rs:319` | ölçüldü |
| F3 | **Suda zıplanabiliyor.** 7,8 m derin suyu yüzerek 704 tik, zıplayarak 311 tik sürdü. Yüzen kişi sudan 72 cm yükseldi. Denemede nefes en az 500'de tutuldu. | `physics.rs:210-231` | ölçüldü |
| F4 | **Kurt binadan geçiyor.** Oyuncunun çevresine 16 ambar dizildi. Kurt düz çizgide içinden geçip ısırdı. | `world.rs:3766-3774` | ölçüldü |
| F5 | **Kurt kayalığa anında çıkıyor.** 5,7 metrelik basamakta tikte 114 mm yükseldi. İnsanın sınırı 12 mm. | `world.rs:3766-3774` | ölçüldü |
| F6 | **Sığ su her düşüşü siliyor.** 12 metreden diz boyu suya düşen hiç zarar görmedi. Aynı düşüş çimende öldürdü. | `physics.rs:340-345` | ölçüldü |
| F7 | **Zıplama zırh yükünü siliyor.** 200 tikte zırhlı yürüyen 4,18 m, zırhlı zıplayan 4,99 m gitti. | `physics.rs:215-226` | ölçüldü |
| F8 | **Devrilen ağaç ve taş yalnız kişilere ve işçilere çarpıyor.** Bina ve yabani hayvan listesine bakılmıyor. | `physics.rs:379`, `486` | koddan |

### Eksik davranışlar [koddan]
- Tırmanmak nefes harcamıyor (`nav.rs:300-309`).
- Kişiler, hayvanlar, ağaçlar ve büyük taşlar birbirini durdurmuyor. Ağaçların durdurmaması bilinçli bir karar (`nav.rs:4`).
- Yatan kütük yürüyeni durdurmuyor.
- Taş suya girince sıçramadan yok oluyor (`physics.rs:418`).

## Karakterler

Beden kodla kurulan küre ve koni parçalarından oluşuyor. On gelişim aşaması var.

**İyi olanlar:** maymundan insana boy ve duruş değişimi okunuyor. Portreler net ve ayırt edici. [görüldü]

**Zayıf olanlar:** [görüldü]
1. İlk dört aşama birbirinden zor ayrılıyor. Aynı kahverengi, aynı duruş, karanlık yüz.
2. Portre ile beden uyuşmuyor. Portrede kürk benekleri ve hatlar belirgin. Bedende yüz birkaç koyu piksel.
3. Bacaklar gövdeye göre ince. Kollar ve omuzlar ayrı toplar gibi duruyor.
4. Tunik ile bronz zırh birlikte giyilince zırh 7-9. aşamalarda büyük ölçüde tuniğin içinde kalıyor.
5. Zırhlı ve miğferli orman görüntüsünde kişiler neredeyse aynı turuncu-kahve lekeye dönüşüyor.
6. **At** zürafaya benziyor: uzun düz boyun, yele yok, burun yok.
7. **Köpek, geyik ve at** aynı turuncu-kahve benekli kumaşta. Geyiğin boynuzu sığırınkiyle aynı tür.
8. Oyuncu ağaç ve yamaç arkasında yalnız sarı bir çizgi olarak görünüyor. Ormanda sık oluyor.

Hayvanların hepsi tek kalıptan çıkıyor; yalnız ölçü ve renk değişiyor (`crates/render/src/mesh/creatures.rs:93-101`, `151-156`). Otomat iki küre (`creatures.rs:104-111`). [koddan]

## Diğer bulgular
- **Kar örtüsü patlıyor.** 11,5 metreden yüksek yerler öğle ışığında düz beyaz. Kabartma kayboluyor (`shader.wgsl:585`). [görüldü]
- **Kar mevsime bakmıyor.** Aynı görüntüde bahar ve 16 °C yazıyor. [görüldü]
- **Yamaçta doku uzuyor.** Dik yüzeylerde çim ve taş deseni dikey çizgilere dönüşüyor. [görüldü]

## Önerilen plan

Sıra: önce görünen hata ve bozulan oyun, sonra küçük fizik işleri, en son yeni dünya üretimi. Her teslim tek başına yayınlanabilir.

`PROTOCOL` bugün 9, kayıt biçimi 36. Protokolü değiştiren teslimler birlikte yayınlanırsa tek artış yeter.

| Sıra | Teslim | Oyuncu ne görür | Emek | Risk | Kayıt / protokol |
|---|---|---|---|---|---|
| 1 | **Düz su (yalnız çizim).** Suya değen köşe 0'da çizilir. | Su yamaca tırmanmaz, eski dünyalarda da. | Küçük | Düşük. İşlemci ve gölgelendirici formülü birlikte kontrol edilmeli. | Yok / yok |
| 2 | **Kurt listesi (F1).** Kovalayan kurt da listede taşınır. | Sonradan katılınca dünya kaymaz. | Küçük | Düşük | Yok / +1 |
| 3 | **Zıplama ve düşme (F2, F3, F6, F7).** | Duvardan geçilmez, suda zıplanmaz, sığ su korumaz. | Küçük-orta | Orta. Kıyıya çıkış bozulmamalı. | Yok / +1 |
| 4 | **Kurt yürüyüşü (F4, F5).** Bina ve dik yüz kurdu durdurur. | Duvar ve kayalık korur. | Orta | Orta. Kurt takılabilir, oyun kolaylaşır. | Yok / +1 |
| 5 | **Su görünümü.** Yumuşak kıyı, derinlik rengi, küçük suda az köpük. | Su daha doğal durur. | Orta | Orta. Zayıf ekran kartında hız ölçülmeli. | Yok / yok |
| 6 | **Hayvanlar.** At yelesi ve burnu, geyik boynuzu, ayrı post renkleri. | Hayvan uzaktan tanınır. | Orta | Düşük. Biçim testlerinin özetleri yenilenir. | Yok / yok |
| 7 | **İnsan bedeni.** İlk dört aşama ayrışır, yüz açılır, zırh tuniğin üstüne çıkar. | Gelişim görünür. | Orta | Düşük | Yok / yok |
| 8 | **Kar ve dünya kenarı.** Kar ışığı kısılır, sınırın ötesine deniz veya sis çizilir. | Beyaz leke ve boşluk kalkar. | Küçük-orta | Düşük | Yok / yok |
| 9 | **Yeni dünya üretimi.** Göle kıyı eğimi, kumsala eğim, simülasyonda da düz su, dip derinliği. | Yeni dünyada doğal kıyı ve kademeli derinlik. | Büyük | Yüksek. Mağara, doğum yeri ve geçitler yeniden sınanır. | Yeni tohum etiketi; eski dünyalar aynı kalır / +1 |
| 10 | **Eğimli nehir ve şelale**, akıntı isteyen su çarkı. | Nehir tepeden iner, çark nehir ister. | Büyük | Yüksek. Göldeki eski çarklar için karar gerekir. | 9 ile aynı etikette / +1 |

**Öneri:** 1 ve 2 hemen yapılsın. Kalanı için sıra onaylansın.

### Karar isteyen sorular
1. Eski dünyalardaki göl çarkları çalışmaya devam etsin mi? Öneri: evet, kural yalnız yeni dünyada olsun.
2. Dünyanın kenarı deniz mi, sis mi olsun? Öneri: sis. Haritanın dışı oynanabilir görünmesin.

## Bakılmayanlar
- F8, göl çarkı ve eksik davranışlar denenmedi, yalnız koddan okundu.
- Hareketli görüntü izlenmedi. Dalga, yürüyüş ve yüzme animasyonu tek karelerden değerlendirildi.
- Mağara içi fizik ve su, gece ve yağmurda su, zayıf ekran kartında hız incelenmedi.
- Ekran görüntüleri gizli bir pencerede, geliştirici demosuyla alındı. Gerçek oynanış değildir.
