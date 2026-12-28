# Kinora v2.0 – stabilitet och prestanda

**Lokalt resultat** Alla 240 Cast-starter gav rätt bildmarkör och svensk text i första segmentet. Alla klarade även tidsgränsen för sin grupp. För att avgöra om Kinora når [målen för en stabil version](../ROADMAP.sv.md) behöver vi mäta tiden till synlig bild på två fysiska mottagare.

## Tid till avkodad bild på Linux

Testet kördes på Linux med fyra virtuella processorkärnor och FFmpeg 7.1.5. En lokal HTTP-server levererade en 61 minuter lång syntetisk MKV-fil i 1280 × 720 med H.264, AAC och två textspår. Varje försök startade en ny Cast-session och en ny FFmpeg-process. Filen, operativsystemets cache och programprocessen var gemensamma för försöken. Andra byggjobb på datorn kan påverka enskilda mätningar.

Klockan startade när Kinora påbörjade anslutningen. En simulerad mottagare tog emot Cast-kommandot över TLS, hämtade spellistor, video och WebVTT över HTTP och avkodade bilden vid den begärda tiden. Varje startpunkt har en egen markör som bara syns inom 0,75 sekunder från rätt tid. Filmen har en enkel bild som är lätt att koda om.

Tiderna anges i millisekunder. P95 är det näst långsammaste försöket av 20. Gränsen är 5 000 ms för H.264 utan omkodning och 10 000 ms för omkodning till 720p.

| Video | Start | Läge | Median | P95 | Längst | Inom gränsen |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| H.264 | 00:00 | Spelar | 343 | 447 | 537 | 20/20 |
| H.264 | 00:00 | Pausad | 324 | 379 | 382 | 20/20 |
| H.264 | 12:00 | Spelar | 449 | 549 | 641 | 20/20 |
| H.264 | 12:00 | Pausad | 447 | 488 | 512 | 20/20 |
| H.264 | 29:00 | Spelar | 387 | 437 | 441 | 20/20 |
| H.264 | 29:00 | Pausad | 384 | 452 | 461 | 20/20 |
| 720p | 00:00 | Spelar | 669 | 912 | 958 | 20/20 |
| 720p | 00:00 | Pausad | 716 | 859 | 868 | 20/20 |
| 720p | 12:00 | Spelar | 827 | 1274 | 1694 | 20/20 |
| 720p | 12:00 | Pausad | 796 | 949 | 953 | 20/20 |
| 720p | 29:00 | Spelar | 762 | 844 | 943 | 20/20 |
| 720p | 29:00 | Pausad | 751 | 858 | 921 | 20/20 |

## Avbrott och bibliotek

- **Styranslutning** Under pågående uppspelning bröts TLS-anslutningen två gånger i följd. Före ändringen avslutade Kinora sessionen efter det första misslyckade återanslutningsförsöket. Efter ändringen fortsatte mottagaren från 12:03 i samma session utan ett nytt laddningskommando. Testet klarade även tio omkörningar i följd.
- **Paus och gles textning** Testet tog 246 sekunder i realtid. Det började vid 58:00 och pausade i två minuter efter tio sekunders uppspelning. Bufferten höll sig inom gränsen vid pausens slut. En ny HTTP-anslutning hämtade om föregående segment med identiska byte. Den svenska texten återkom vid 60:00 och spelaren rensade gamla segment.
- **Databas** Ett testbibliotek med schema 21 från v1.9.3 öppnades direkt och återställdes sedan från en kopia. Båda vägarna bevarade sparad serie, sett avsnitt, påbörjat avsnitt vid 29:00, RD-filens identitet, spårval, tidsförskjutningar och sökväg till en läsbar extern svensk undertext. Undertextfilen låg kvar på disken. Databaskopian innehåller sökvägen.
- **Stort bibliotek** Testet med 50 000 filmer kontrollerade sidindelning, dubbletter och svarstid för sena sidor i biblioteket.

## Återstår före stabil version

- Mät från val av tv till första synliga bild på en äldre Chromecast och Google TV. Filma telefon och tv samtidigt och kontrollera att ingen bild från början visas vid återupptagning. Redovisa 20 försök per kombination av källa, mottagare, kvalitet, starttid och pausläge.
- Kör en timme per mottagare med släckt telefonskärm, två minuters paus, ett kort nätavbrott och långa luckor mellan textreplikerna. Kontrollera ljudsynk och språk. Testa sökbar HTTPS, verifierad RD+ och en torrent med tillgängliga delar. Mät även tiden tills det går att byta från en torrent utan tillgängliga delar.
- Uppgradera installerade appar med befintliga bibliotek på Android, Linux och Windows. Kontrollera även Flatpak i en Wayland-session och det separata Linux-paketet.

[Kommandon för lokal omkörning](CAST.md#local-startup-and-interruption-tests-for-20) · [Test på fysisk mottagare](CAST.md#kinora-20-receiver-checks)
