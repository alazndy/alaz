# Uyku ve barınak

Durum: **onaylandı (2026-12-22)**. Açıkta uyku yok; tablodaki sayılar kullanılır.

## Yapıldı (2026-12-22)
Kod yazıldı, testler geçti. Ekranda ve oynanarak bakılmadı.
- **Hız ölçüldü:** en yavaş durumda saniyede yaklaşık 20.000 tik. 20:00-06:00 arası 36.000 tiktir; yalnız hesap 2 saniyeden kısa sürer.
- **Hız 24 kat:** 36.000 tik 25 saniyede, 8 saatlik gece 20 saniyede geçer. Bu, 24 katın hesabıdır; gerçek pencerede ölçülmedi.
- **"Yarım dinlenme" şöyle yorumlandı:** ateş yanında yarı hızda dinlenilir ve uykusuzluk yarım günün altına inmez.
- **"Barınağın içinde"** barınağın hemen yanı demektir. Bugün kimse binanın içine giremiyor.
- Ateş gece sönerse uyuyan uyanır. Yeni yakılan ateşin odunu (20.000 tik) bütün geceye yetmez.
- Çok oyunculuda yalnız **bağlı** oyuncular sayılır. Ayrılan oyuncunun bedeni geceyi tutmaz.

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
