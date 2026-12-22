# Arazi şekillendirme

Durum: **taslak, onay bekliyor (2026-12-22)**. Kod yazılmadı. Sayılar aksi yazılmadıkça öneridir, ölçülmedi.

## Amaç
Oyuncu dünyayı kalıcı olarak değiştirir: düzleştirir, kazar, maden açıp iner, suyu yönlendirir. Dört iş de **aynı temeli** kullanır.

## Asıl engel
Yer yüksekliği hiçbir yerde saklanmıyor. Her sorulduğunda **yalnız tohumdan** hesaplanıyor (`map.rs`, `elevation_mm(seed, x, y)`).
- Yürüme, düşme, su, mağara tavanı ve çizim hep bu hesabı kullanıyor. Test dışında yaklaşık 60 yerde, 15 kadar dosyada çağrılıyor. [sayıldı]
- Fonksiyon dünyayı değil yalnız tohumu görüyor. Kazılmış bir çukuru bilmesi imkânsız.

Bu yüzden ilk teslim görünür bir şey getirmez, ama ötekilerin hepsi ona dayanır.

## Temel: değişiklik katmanı
Tohumdan gelen yer aynı kalır. Üstüne yalnız **değişen köşeler** yazılır:

`yükseklik = tohumdan gelen + oyuncunun farkı`

- Fark, kare köşesi başına bir tamsayıdır. Adım **25 cm**.
- Sınır: en çok 6 m aşağı, 4 m yukarı. Daha derini maden işidir (aşağıda).
- Katman 64 x 64 karelik bölgelere ayrılır. Dokunulmamış bölge yer kaplamaz ve hızı düşürmez.
- Yükseklik soran her yer tohum yerine **dünyayı** sorar. Tek kapı olur.

## Dört iş

### 1. Düzleştirme
- Kürekle bir alan seçilir (en çok 8 x 8), hedef yükseklik ilk karedir.
- Yüksek yerden çıkan toprak alçak yere dolar. Artan toprak yığın olur, eksikse iş durur.
- Bina yalnız altı düzse tam sağlam olur. **Bu kural yeni binalara uygulanır**, eskiler etkilenmez.

### 2. Kazma ve doldurma
- Kürek toprağı ve kumu, kazma kayayı söker. Kayada süre çok daha uzundur.
- Yeni eşya: **toprak**. Kum, taş ve kil zaten var.
- Kenar çok dikse kendiliğinden kayar: toprakta karede 1 m, kumda 0,5 m, kayada sınır yok. Kayma sırası sabittir, her bilgisayar aynı sonucu bulur.
- Bina, ağaç kökü ve mağara ağzının 2 kare çevresi kazılmaz.

### 3. Maden açma ve inme
Yerin altı zaten 1 metrelik küplerle çalışıyor ve kazılan küpler kaydediliyor (`CaveTile`, `dug_cave`). Yeni bir sistem gerekmez.
- **Kuyu:** yüzeyden aşağı küp küp inilir. Her 3 metrede ahşap destek ister; yoksa çökme olasılığı artar.
- **İniş:** merdiven ya da ip. Dik kuyuda yürüyerek inilmez.
- Kuyu ağzı, doğal mağara ağzı gibi bir geçiş sayılır. Işık, çökme, su basması ve pompa kuralları aynen geçer.
- Bugünkü "Maden kuyusu" binası kalır; derin ve otomatik üretim onun işidir.
- Tohumunda doğal mağara olmayan eski dünyalarda bu iş **kapalı** kalır.

### 4. Su yönlendirme
Bugün bütün sular aynı düzeyde (0). Su tohumdan geliyor ve akmıyor; tam sıvı benzetimi önerilmiyor (`game-review.md`).
- **Hendek:** suya bağlı ve su düzeyinin altına kazılmış kare suyla dolar.
- **Set:** su düzeyinin üstüne doldurulan kare kurur. Bağlantısı kesilen su yavaşça çekilir.
- Hesap, değişen yerden başlayıp yayılır. Tikte en çok 64 kare işlenir, sırası sabittir. Büyük hendek gözle görülür biçimde dolar.
- **Kazanç:** hendeğe 3 kare yakın tarla sulanmış sayılır; değirmen suyun getirildiği yere kurulabilir.
- Eğimli nehir ve şelale bu işin **dışında**. O, yeni dünya üretimidir (`game-review.md`, 9 ve 10. teslim).

## Neyi değiştirir

### Kayıt
- Yeni biçim: değişen köşeler, değişen su kareleri, kuyu destekleri. Yalnız değişenler yazılır.
- Yer: köşe başına yaklaşık 3-5 bayt. 10.000 köşe 50 KB'tan az tutar.
- Eski kayıt boş katmanla açılır, yani **aynı dünya** olur. Eski derlemeden örnek dosya konur.
- Durum özeti (`hash`) katmanı da kapsar, ama her tikte baştan toplamaz; değiştikçe güncellenir.

### Ağ
- Komut küçüktür: "şu alanı şu yüksekliğe getir". Sonucu her bilgisayar kendi hesaplar.
- `PROTOCOL` her teslimde artar. Katılan oyuncu katmanı kayıtla alır.
- Aynı kareye iki kişi kazarsa sıra komut sırasıdır.

### Su
- "Bu kare su mu?" sorusu da tohum yerine dünyaya sorulur. Yüzme, balık, su içme, hayvanların su araması ve çark bundan etkilenir.
- Doğal su kaynağı bitmez. Göl boşaltılamaz, yalnız bölünür.

### Mağaralar
- Mağara tavanı yüzey yüksekliğinden hesaplanıyor (`cave_terrain.rs`, `column`). Kazı buna karışırsa **var olan mağaralar kayar**.
- Kural: mağaranın biçimi her zaman **ilk** yüzeyden hesaplanır. Kazı yalnız üstteki toprağı alır.
- Çukur bir mağaraya 1 metreden fazla yaklaşırsa tavan delinir ve yeni bir giriş olur. İlk sürümde buna izin verilmez: kazı durur, "Altı boş" denir.

### Yürüme ve çizim
- Rota planı yüksekliğe bakmıyor, yalnız engele bakıyor. Dik çukur kenarı engel sayılmalı; yoksa işçiler düşer.
- Çizim, yer parçasını tohumdan kuruyor. Parça, değişince yeniden kurulmalı. Arka planda kuran kod dünyanın küçük bir kopyasıyla çalışıyor (`ChunkSnapshot`); katman o kopyaya da girmeli.

## Teslimler
Her biri tek başına yayınlanabilir.

| Sıra | Teslim | Oyuncu ne görür | Emek | Risk |
|---|---|---|---|---|
| 0 | Tek kapı: yükseklik ve su dünyaya sorulur | hiçbir şey; bütün dünyalar bit bit aynı | büyük | orta |
| 1 | Katman, kayıt, düzleştirme | bina yeri düzlenir | orta | orta |
| 2 | Kazma, doldurma, toprak eşyası, kayma | çukur, set, basamak | orta | orta |
| 3 | Hendek ve set ile su | su getirilir, tarla sulanır | büyük | yüksek |
| 4 | Kuyu, merdiven, destek | istenen yerden madene inilir | büyük | yüksek |
| 5 | Çukurdan mağaraya geçiş | tavan delinir | orta | yüksek |

3 ile 4 birbirinden bağımsızdır, sıra değişebilir.

## Nasıl sınanır
- Teslim 0: her tohum etiketinden bir dünyada eski ve yeni yükseklik her köşede aynı; durum özeti değişmez.
- Teslim 0 ve 1: tik hızı ve dünya açılışı önce ve sonra ölçülür. En çok %5 yavaşlama kabul edilir.
- Her teslim: iki oyuncu rastgele kazar, dünyalar ayrılmaz; ortada kaydedilip yüklenen dünya aynı yoldan gider.
- Göz: çukur kenarı, gölge ve su kıyısı ekranda bakılmalı.

## Karar isteyen sorular
1. Adım 25 cm mi, 50 cm mi? **Öneri:** 25 cm; yamaç daha yumuşak durur.
2. Teslim 3 mü önce, 4 mü? **Öneri:** 3; tarım ve değirmene hemen yarar.
3. Büyük kazı pahalı mı olsun? **Öneri:** evet, elle yavaş; hayvan ve makineyle hızlanan bir iş olsun.
4. Creative kipinde anında olsun mu? **Öneri:** evet.
