# Karakter tasarımı

Durum: **taslak, onay bekliyor (2026-12-22)**. Kod yazılmadı. Sorunlar `game-review.md` içindeki ekran görüntüsü incelemesinden alındı.

## Amaç
Uzaktan bakınca üç şey anlaşılsın: hangi aşamada, ne giyiyor, hangi oyuncu.

## Bugünkü sorunlar
1. İlk dört aşama birbirine benziyor: aynı kahverengi, aynı duruş, karanlık yüz.
2. Portre ile beden uyuşmuyor. Portrede hatlar açık, bedende yüz birkaç koyu piksel.
3. Bacaklar ince; kol ve omuz ayrı toplar gibi.
4. 7-9. aşamada bronz zırh tuniğin içinde kalıyor.
5. Zırhlı kişiler aynı turuncu-kahve lekeye dönüyor.
6. Oyuncu ağaç arkasında kayboluyor.

## Tasarım

### Siluet: her aşama grubunun tek bir işareti olur
| Aşama | Duruş | Uzaktan ayıran işaret |
|---|---|---|
| 0-1 | çok eğik, kollar dize kadar | koyu, kabarık post; açık renk yüz ve avuç |
| 2-3 | yarı eğik | post seyrelir, omuzda deri parçası |
| 4-5 | neredeyse dik | çıplak ten, bel örtüsü, dağınık saç |
| 6-7 | dik | dokuma tunik, toplu saç |
| 8-9 | dik, sakin | uzun giysi; bilgede ak saç ve sakal |

Bu işaretler bugünkü kanallarla (`Evo`) yapılır. Yeni bir aşama eklenmez.

### Yüz
- Yüz, çevresindeki posttan belirgin biçimde açık olur.
- Göz yuvası, burun ve ağız uzaktan üç ayrı leke olarak okunur.
- Portre ile beden aynı ten, saç ve göz rengini tek yerden alır.

### Beden
- Baldır ve uyluk kalınlaşır. Omuz tek parça bir eğimle kola bağlanır.
- Parça sayısı artmaz. Uzaktaki sade beden (`lod`) aynı kalır.

### Giysi ve zırh
- Sıra sabit: ten, tunik, zırh, pelerin, çanta. Dıştaki katman her zaman biraz daha geniştir. Bu, sorun 4'ü çözer.
- Bronz sarımsı ve parlak, demir gri, deri koyu kahve olur.

### Oyuncuyu ayırmak
- Her oyuncunun bir **rengi** olur: kuşak ve saç bağı. Renk oyuncu numarasından gelir, kaydedilmez.
- Kendi bedenin ağaç arkasındayken bütün siluetin soluk görünür, yalnız çizgi değil.

## Kapsam dışı
Karakter yaratma ekranı, cinsiyet ve yaş seçimi, yüz ifadesi. İstenirse ayrı belge olur.

## Kayıt ve ağ
Değişmez. Hepsi çizimdir.

## Teslimler
| Sıra | İş | Emek |
|---|---|---|
| 1 | Giysi sırası ve metal renkleri | küçük |
| 2 | Yüz ve portre-beden uyumu | orta |
| 3 | İlk dört aşamanın silueti | orta |
| 4 | Bacak, omuz ve oyuncu rengi | orta |
| 5 | Ağaç arkasındaki siluet | küçük; zayıf ekran kartında hız ölçülmeli |

## Nasıl sınanır
- `ALAZ_DEMO_LINEUP` on aşamayı yan yana çizer. Her teslimden önce ve sonra aynı görüntü alınır, **kullanıcı seçer**.
- Test: zırh köşeleri tuniğin dışında kalır. Biçim özetleri bilerek yenilenir.

## Karar isteyen sorular
1. Oyuncu rengi kuşakta mı, bütün giyside mi? **Öneri:** kuşak ve saç bağı; bütün giysi zırhı örter.
2. İlk iki aşamada yüz ne kadar maymunsu kalsın? **Öneri:** kalsın, yalnız aydınlansın.
