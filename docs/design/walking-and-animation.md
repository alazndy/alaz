# Yürüyüş hissi ve animasyon

Durum: **taslak, onay bekliyor (2026-12-22)**. Kod yazılmadı. Aşağıdaki bugünkü durum yalnız koddan okundu, ekranda izlenmedi.

## Amaç
Yürümek ağırlığı olan bir beden gibi gelsin, ama tuşa basınca gecikme olmasın.

## Bugün
- **Hız bir anda değişiyor.** Kişi ilk tikte tam hıza çıkıyor, tuş bırakılınca aynı tikte duruyor (`nav.rs`, `walk_free`, `step_toward`).
- **Tuş yönü saniyede 5 kez gönderiliyor** (`main.rs`, `walk_cool`). Yön değişimi 0,2 saniyeye kadar gecikebilir.
- **Ayak kaymıyor.** Basan ayak yerle aynı hızda geri gider (`foot_cycle`). Bu korunacak.
- **Eğim ve zemin hızı değiştiriyor** (yokuş, çamur, su, zırh), ama bedenin duruşu yalnız dik yamaçta değişiyor.
- Kırık veya kayıp bacak hızı düşürüyor. Topallama çizilmiyor.

## Ne değişir

### A. Yalnız görüntü (kayıt ve ağ değişmez)
1. **Kalkış ve duruş:** ilk adımda beden öne eğilir, dururken bir adım toplar.
2. **Dönüş:** önce baş, sonra omuz, en son kalça döner.
3. **Yük:** çanta doluyken gövde öne eğilir, adım kısalır.
4. **Topallama:** kırık bacakta basış kısa sürer. Tahta bacak ve değnek ayrı görünür.
5. **Yorgunluk:** uykusuz ya da soluksuz kişi omuzları düşük yürür.
6. **Boşta durma:** ağırlık bir ayaktan ötekine geçer, arada etrafa bakar.
7. **Koşu:** kollar bükülür, iki ayağın da yerden kesildiği kısa bir an olur.

### B. Hareketin kendisi (`PROTOCOL` artar, kayıt değişmez)
1. Yön değişince komut hemen gider, 0,2 saniye beklenmez. Bu tek başına yalnız oyun tarafıdır.
2. Tam hıza 6 tikte (0,1 sn) çıkılır, 4 tikte durulur. Buzda ikisi de uzar.

Hızlanma, konumu bütün bilgisayarlarda etkiler. Bu yüzden tamsayıyla ve simülasyonda yapılır. O anki hız kaydedilmez; yüklemede sıfırdan başlar. **Dikkat:** oyuna sonradan katılan da kayıtla başlar. Hız kayıtta olmazsa dünyalar ayrılır. Ya kayda girer (yeni biçim) ya da son iki konumdan hesaplanır. Kodlamadan önce bu seçilmeli.

## Teslimler
| Sıra | İş | Emek | Risk |
|---|---|---|---|
| 1 | Tuş gecikmesi (B1) ve kalkış, duruş, dönüş (A1-A2) | küçük | düşük |
| 2 | Yük, topallama, yorgunluk (A3-A5) | orta | düşük |
| 3 | Boşta durma ve koşu (A6-A7) | orta | düşük; biçim testlerinin özetleri yenilenir |
| 4 | Hızlanma (B2) | orta | orta: av, kaçış ve rota testleri etkilenir |

## Nasıl sınanır
- Test: basan ayak hiçbir hızda kaymaz; topallayan ve yüklü bedende de.
- Test: kalabalıkta beden çizme süresi en çok %10 artar.
- Göz: 60 ve 144 Hz'de gerçek pencerede yürüyüp bakmak gerekir.

## Karar isteyen sorular
1. B2 (hızlanma) istenir mi? **Öneri:** önce 1-3 yapılsın, his yetmezse 4'e geçilsin.
2. Yorgunluk duruşta görünsün mü? **Öneri:** evet, uykunun etkisi böyle anlaşılır.
