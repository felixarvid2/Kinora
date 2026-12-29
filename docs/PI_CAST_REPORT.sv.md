# Casta från Raspberry Pi till Nvidia Shield – testrapport

**Resultat** Kinora 2.9.0 fungerar på en riktig Raspberry Pi 4 och kan casta till en riktig Shield. Servern i 2.9.0 kodar dock alltid om videon när den castar. Det gav lång väntan vid start och 480p i testet, och HEVC stannade. Med en ändring som skickar kompatibel H.264 utan omkodning sjönk starttiden från 17–19 till 5 sekunder. Torrent och RD+ spelade då utan buffring.

Ändringen ingår inte i 2.9.0 och inte i den här grenen. Rader märkta *ändrad server* gäller en lokal testversion.

Testat 2026-12-29.

## Utrustning

| Del | Detaljer |
| --- | --- |
| Server | Raspberry Pi 4 Model B, 2 GB, Debian 13 (64-bitars), FFmpeg 7.1.6, SD-kort |
| Mottagare | Nvidia Shield med Android TV 11, inbyggd Google Cast |
| Sändande dator | Linux x86-64 på 5 GHz-wifi |

Servern installerades enligt [guiden för Raspberry Pi](RASPBERRY_PI.md) med den färdiga arm64-filen och den medföljande systemd-tjänsten.

Testfilmerna var två genererade klipp på fyra minuter i 1080p med synlig klocka, AAC och textspår på svenska och engelska. Det ena var H.264 (8 Mbit/s), det andra HEVC 10-bit (6 Mbit/s). Torrent och RD+ testades med *Sintel* från Blender Foundation.

## Så mättes det

Start är tiden från kommandot tills mottagarens klocka går framåt. Läget lästes från serverns API och från Androids mediesession. Skärmbilder från Shield bekräftade bild, tid och undertext. Varje värde kommer från en enda körning, om inget annat anges. Se dem som en fingervisning, inte som statistik.

## Direktströmning till datorn

- Hela filer hämtades med 11–39 MB/s. Filmerna behöver ungefär 1 MB/s.
- H.264-filmen spelades i mpv från 01:00 i 15 sekunder utan tappade bildrutor.
- Omkodning av HEVC till 720p med programvara gick i 1,09 gånger realtid. Det ger nästan ingen marginal.

## Casta testfilmerna

| Väg | Video | Start | Hopp | Uppspelning |
| --- | --- | ---: | ---: | --- |
| Från datorn | H.264, kopierad | 2,0 s | – | 35 s utan avbrott |
| Från datorn | HEVC, omkodad | 5,4 s | – | 35 s utan avbrott |
| Server 2.9.0, programvarukodning | H.264 | 19,0 s | 20,6 s | 18 s utan avbrott |
| Server 2.9.0, programvarukodning | HEVC | 25,9 s | 47,7 s | Stannade efter cirka 28 s |
| Server 2.9.0, hårdvarukodning | H.264 | 16,8 s | 19,6 s | 41 s utan avbrott |
| Server 2.9.0, hårdvarukodning | HEVC | 23,9 s | 27,1 s | 40 av 41 s, buffrade på slutet |
| **Ändrad server** | **H.264, kopierad** | **5,3 s** | **3,5 s** | **41 s utan avbrott** |

Pi:ns belastning (medelvärde över en minut) var omkring 6 med server 2.9.0 och 0,2 med den ändrade servern. Mottagaren valde 480p när servern kodade om. Den ändrade servern skickar originalbilden i 1080p.

Från datorn användes Kinoras castmotor direkt med en lokal fil.

### Varför servern var långsam

Servern startar en ny FFmpeg-process för varje segment på fyra sekunder och kodar alltid om videon. Med hårdvarukodaren tog ett segment 2,8–3,1 sekunder för H.264 och 4,3–4,6 sekunder för HEVC. HEVC hinner alltså inte med ens då.

Den ändrade servern undersöker filen först. H.264 i 8-bitars 4:2:0 upp till 1080p kopieras i en enda process av samma castmotor som i appen. Övriga format kodas om som tidigare.

## Torrent från servern

Ändrad server med `--allow-torrent-cast`. *Sintel* castades från 01:30 med engelska undertexter från en extern fil.

| Mätning | Resultat |
| --- | --- |
| Start, inklusive att hitta deltagare | 8,4 s |
| Uppspelning | 708 s film på 708 s |
| Buffring | 0 av cirka 350 avläsningar |
| Hopp till 05:00 och 10:00 | 4,9 s och 3,6 s |
| Paus och återuppta | Fungerar |
| Tillfälliga filer | 116 MB, borttagna efter stopp |

Rätt undertext syntes vid 01:52. I en separat session som startade vid 06:20 syntes rätt text vid 07:41.

**Fel i 2.9.0:** torrentdata sparas i systemets tillfälliga mapp. På Raspberry Pi OS ligger den i minnet, på test-Pi:n högst 923 MB, så en vanlig långfilm får inte plats. Den ändrade servern sparar i sin egen datamapp på disken.

## RD+ från servern

Ändrad server och samma film via en direktlänk från Real-Debrid. Filmen fanns redan i tjänstens cache.

| Mätning | Resultat |
| --- | --- |
| Start | 5,2 s |
| Uppspelning | 175 s film på 175 s |
| Buffring | 0 av 327 avläsningar |
| Hopp till 10:00 och 03:20 | 3,9 s och 5,6 s |
| Paus och återuppta | Fungerar |

Rätt undertext syntes vid 01:52, 03:48 och 04:10.

Servern kräver HTTPS för RD+. I testet skickades länken genom en krypterad SSH-anslutning till serverns lokala adress. Appens väg via en [HTTPS-proxy](LINUX_SERVER.md#rd-over-https) är inte testad.

## Bekräftat på riktig Pi

Guiden för Raspberry Pi listar flera saker som inte var testade på riktig hårdvara. Följande fungerade:

- Tjänsten startade under systemd med sina säkerhetsbegränsningar och nåddes från det lokala nätet.
- Hårdvarukodaren `h264_v4l2m2m` klarade serverns kontroll vid start och användes vid castning.
- Skanning, inloggning, direktströmning, omkodning och castning.

## Inte testat

- Knapparna i appen. Testerna använde serverns API och Kinoras castmotor.
- Ljudet. Ingen lyssnade på ljudkvalitet eller ljudsynk.
- Volym på tv:n. Servern godkände kommandot, men Shields egen volymnivå ändrades inte.
- RD+ och torrent från den sändande datorn, och RD+-märkningen av källor i appen.
- Filmer i full längd, andra mottagare och 4K.

## Rekommendationer

1. Ta in kopiering av H.264 i servern. Det gav störst skillnad.
2. Flytta serverns torrentdata från den tillfälliga mappen till datamappen.
3. Ge HEVC en egen lösning, till exempel att skicka originalet till mottagare som klarar det.
4. Beskriv en enkel väg till HTTPS för RD+ på en hemmaserver.
5. Kör om mätningarna flera gånger och med en film i full längd före nästa version.
