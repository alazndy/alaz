# Uyku ve barınak

Durum: **onay bekliyor**. Kod yok.

## Yol haritası (kullanıcı kararı, 2026-12-22)
1. Uyku ve barınağın amacı (bu belge)
2. Yürüyüş ve animasyon
3. Karakter tasarımı
4. Hayvan çeşitliliği
5. Arazi şekillendirme: **her şey için** (düzleştirme, kazma, maden açma ve inme, su yönlendirme). Ayrı ve büyük bir tasarım ister.

## Uyku ne zaman olur
- Barınağın içinde ya da ateşin yanında "Uyu" düğmesi çıkar. Saat 20:00 ile 06:00 arasında.
- Herkes uyuyunca gece hızlanır. Biri uyanıksa zaman normal akar, uyuyan yalnız dinlenir.
- Uyanma: saat 06:00, düğmeye basma, ya da hasar alma.

## Gece nasıl geçer
Zaman **atlanmaz, hızlandırılır**. Oyun geceyi yine tik tik hesaplar: ateş yanar, ekin büyür, kurt gelebilir. Her bilgisayar aynı tikleri işler.
- `time.rs` bugün "hızlandırma yok" der. Uyku bu kuralın tek istisnası olur.
- Gece 8 oyun saatidir (28.800 tik). Kaç kat hızlanabileceği **henüz ölçülmedi**; kodlamanın ilk adımı bunu ölçmek. Hedef: gece 30 saniyeden kısa.

## Yorgunluk
Uykunun bir anlamı olması için yeni bir değer: **uykusuzluk**.

| Uyumadan geçen süre | Etki |
|---|---|
| 1 günden az | yok |
| 1-2 gün | nefes yavaş dolar, iş %15 yavaş |
| 2 günden fazla | iş %30 yavaş, sağlık sınırı %10 düşük |

Creative'de yorgunluk yok.

## Nerede uyuduğunuz önemli
| Yer | Dinlenme | Risk |
|---|---|---|
| Barınak | tam; sağlığın bir kısmı geri gelir | kurt içeri giremez |
| Ateş yanı | yarım | kurt ateşten uzak durur, yağmur ıslatır |
| Açık alan | uyunamaz | yok |

Barınağın amacı böylece: tam dinlenme ve güvenli gece.

## Kayıt ve ağ
- Kişiye iki yeni bilgi: uykusuzluk ve uyuyor mu. Kayıt 36'dan 37'ye. `testdata/` içine 36 biçimli örnek kayıt konur.
- `PROTOCOL` 10'dan 11'e.

## Görüntü
Uyuyan kişi yatar. Ekran hafif kararır, saat hızla ilerler.

## Açık sorular
1. Tablolardaki süre ve cezalar uygun mu?
2. Açıkta uyumak hiç olmasın mı, yoksa riskli ve az dinlendiren bir seçenek mi olsun? Önerim: hiç olmasın.
