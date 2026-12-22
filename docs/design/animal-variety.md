# Hayvan çeşitliliği

Durum: **taslak, onay bekliyor (2026-12-22)**. Kod yazılmadı.

## Amaç
Önce var olan hayvanlar birbirinden ayrılsın. Sonra her yeni hayvan oyuna **yeni bir karar** getirsin, yalnız yeni bir görüntü değil.

## Bugün
- Beş tür var: köpek, öküz, at, geyik, kurt. Bir de balık.
- Hepsi tek kalıptan çıkıyor, yalnız ölçü ve renk değişiyor (`creatures.rs`, `Quad`). At zürafaya benziyor; geyiğin boynuzu sığırınkiyle aynı.
- Tür yalnız zemine göre seçiliyor (`wildlife.rs`, `wild_at`). Orman: köpek, geyik, kurt. Çayır: öküz, at, geyik. Kum ve kayada hayvan yok.
- Yalnız geyik kaçıyor, yalnız kurt saldırıyor. Sürü, yavru ve mevsim davranışı yok.

## Adım 1: var olanlar ayrılsın (yalnız çizim)
| Hayvan | Eklenen |
|---|---|
| At | yele, uzun burun, kalın boyun, tek renk post |
| Geyik | dallı boynuz (erkekte), beyaz kuyruk altı, ince bacak |
| Öküz | hörgüç, geniş alın, yana açılan boynuz |
| Köpek | kıvrık kuyruk, dik kulak, iki renkli post |
| Kurt | basık baş, kabarık ense, gri sırt ve açık karın |

Her hayvanın rengi numarasına göre hafifçe değişir. Sürüdekiler kopya gibi durmaz.

## Adım 2: yeni türler
| Hayvan | Yeri | Oyuncuya getirdiği karar |
|---|---|---|
| **Tavşan** | çayır | az et, kolay av. Mızrakla zor, **tuzakla** kolay: ilk günün yemeği |
| **Yaban keçisi** | kayalık | kayaya kaçar; evcilleşirse süt ve yün verir |
| **Yaban domuzu** | orman | rahat bırakılırsa zararsız, vurulursa **saldırır**; çok et |
| **Ayı** | orman, seyrek | mağara ağzı çevresinde; ateşten kurt kadar korkmaz. Uzak durma kararı |
| **Kuş sürüsü** | kıyı, çayır | yaklaşınca havalanır; yalnız canlılık, avlanmaz |

## Adım 3: davranış
- **Sürü:** geyik, at ve öküz 3-6'lık gruplar halinde durur. Biri ürkerse hepsi kaçar.
- **Gün:** gündüz otlar, gece yatar. Kurt gece gezer.
- **Kış:** ayı görünmez, geyik ormana çekilir.

Davranışlar tohumdan, hayvan numarasından ve saatten hesaplanır. Yeni bilgi kaydedilmez.

## Kayıt ve ağ
- Yeni tür kodları listenin **sonuna** eklenir. Eski kayıt açılır.
- Süt, yün ve tuzak yeni eşyadır. Yeni eşya her seferinde yeni kayıt biçimi ister (`sim/memory.md`).
- `PROTOCOL` artar.
- **Eski dünyalar:** hayvanlar dünya kurulurken yerleşir ve kayıtta durur. Eski küçük dünyada yeni tür çıkmaz. Parça parça kurulan büyük dünyada henüz gezilmemiş yerlerde çıkar.
- `wild_at` içindeki mevcut olasılıklar değişmez, yeni türler boş aralıklara konur. Yoksa aynı tohum başka hayvanlar verir.

## Hız
4096 dünyasında bugün 53.000 hayvan var. Yalnız oyunculara yakın olanlar hesaplanıyor. Sürü, komşu aramayı gerektirir; en çok bir bölge (16 m) içinde aranmalı.

## Teslimler
| Sıra | İş | Emek | Risk |
|---|---|---|---|
| 1 | Beş hayvanın görünümü | orta | düşük |
| 2 | Tavşan ve tuzak | orta | düşük |
| 3 | Yaban domuzu ve ayı | orta | orta: ilk günler zorlaşabilir |
| 4 | Keçi, süt, yün | orta | orta |
| 5 | Sürü, gün ve kış davranışı, kuşlar | büyük | orta: av testleri etkilenir |

## Karar isteyen sorular
1. Ayı olsun mu? **Öneri:** evet, ama doğuş yerine 60 kareden yakın olmasın ve Forgiving kipinde saldırmasın.
2. Eski küçük dünyalara da yeni hayvan konsun mu? **Öneri:** hayır; oyuncunun bildiği dünya değişmesin.
