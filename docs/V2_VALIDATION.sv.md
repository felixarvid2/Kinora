# Kinora v2.0 – stabilitet och prestanda

**Lokalt resultat** Alla 240 Cast-starter gav rätt bildmarkör och svensk text i första segmentet. Alla klarade även tidsgränsen för sin grupp. Mätningarna gäller den simulerade mottagaren. Tiden tills en fysisk tv visar bilden har inte mätts. Prov med fysisk utrustning är frivilliga enligt [färdplanen](../ROADMAP.sv.md).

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

- Kontrollera ljudsynk, språk och uppspelning med sökbar HTTPS, verifierad RD+ och en torrent med tillgängliga delar i testmiljön. Mät även tiden tills det går att byta från en torrent utan tillgängliga delar.
- Uppgradera installerade appar med befintliga bibliotek i en Android-emulator och i virtuella Linux- och Windows-miljöer. Verifiera återställning från säkerhetskopia. Kontrollera även Flatpak i en Wayland-session och det separata Linux-paketet.

[Kommandon för lokal omkörning](CAST.md#local-startup-and-interruption-tests-for-20)

## v2.4 Skärmbyte och konflikter

- Synkronisering av Open Streams väntar på att pausens position har sparats. Gränssnittstestet skickar först en händelse för fel avsnitt och kontrollerar att den ignoreras.
- Databastestet börjar vid 12 minuter. En enhet fortsätter till 29 minuter medan en annan ändrar samma avsnitt. Båda valen måste bevaras tills användaren väljer. Om servern hinner ändras igen ska frågan visa den nya positionen. Testerna täcker även ett färdigtittat avsnitt och ett äldre avsnitt som fallit utanför de senaste 150.
- En separat användare saknar tillgång till tittarhistoriken. Den parkopplade enhetens synkanrop nekas efter återkallad inloggning. Biblioteksfiler på servern använder sitt befintliga konto för att skicka position vid paus. Konfliktvalet gäller Open Streams.

## v2.5 Server och sändare

Tre lokala körningar per alternativ på Linux med samma tio sekunder långa testbild i 1280 × 720, 24 bilder/s och AAC. Båda använde FFmpeg i mjukvara. Sändaren använde Kinoras plan för omkodning till 720p. Starttiden är uppmätt bearbetning fram till första segmentet plus beräknad överföringstid. För servern ingår även lokal HTTP-trafik och skapandet av en tillfällig länk. Siffrorna säger inget säkert om hur snabbt en viss telefon eller tv visar första bilden.

| Leverans | Start i ms | Median | Simulerad buffring efter start | Videodata med ljud | Bildlikhet (SSIM) |
| --- | --- | ---: | ---: | ---: | --- |
| Server, 4 s per segment | 847, 744, 745 | 745 ms | 0 s | 417 360 byte | 0,9989 / 0,9661 / 0,9990 |
| Sändare, 2 s per segment | 1 298, 948, 858 | 948 ms | 0 s | 1 328 408 byte | 0,9993 |

Mottagaren i testet väljer högsta annonserade bithastighet med 20 procent marginal. Kapaciteten är 10 Mbit/s de första fyra sekunderna, 2 Mbit/s i fyra sekunder och sedan 10 Mbit/s igen. Servern levererade 720p → 480p → 720p. FFprobe bekräftade upplösning, H.264 och tidsstämplar för varje segment. I en riktig Cast-session väljer tv:ns HLS-spelare kvalitet. Den får uppskatta nätets hastighet själv.

SSIM jämför de avkodade bilderna med källan. 1 betyder identiska bilder. Servervärdena gäller vart och ett av de tre segmenten efter skalning till 720p, sändarens värde gäller hela klippet. Servern skickade mindre data och tappade bilddetaljer vid 480p. Klippet innehåller lite rörelse och är för kort för att bedöma buffring under ett helt avsnitt.

Ytterligare tester kontrollerar en simulerad Cast-start vid 29 minuter, svensk WebVTT med 750 ms fördröjning, fel mottagaradress, spärrad inloggning och avslutad delning. Tv:n får en tidsbegränsad länk till en fil. Inloggningsuppgifterna stannar i appen.

### Kör om jämförelsen

Kör från projektroten med FFmpeg och FFprobe på sökvägen. Upprepa de två Cargo-kommandona tre gånger för att ta medianen.

```bash
export KINORA_CAST_BENCH="$(mktemp -d)"
cargo test --locked -p kinora-server --test transcode receiver_switches -- --nocapture
cargo test --locked -p kinora-cast --lib compare_sender_conversion -- --ignored --nocapture
cd "$KINORA_CAST_BENCH"
for file in high-0 low-1 high-2 sender; do
    start=0
    case "$file" in low-1) start=4;; high-2) start=8;; esac
    ffmpeg -ss "$start" -i input.mkv -i "$file.ts" \
      -filter_complex "[0:v]setpts=PTS-STARTPTS[ref];[1:v]scale=1280:720:flags=bicubic,setpts=PTS-STARTPTS[test];[test][ref]ssim=shortest=1" \
      -f null - 2>&1 | grep 'All:'
done
```

## Hemmaserver med RD+ och BitTorrent

- **Torrenter** En lokal BitTorrent-källa delar en genererad testfil. Två nya sessioner på serversidan öppnar samma publika filindex. Den ena läser först vid en position motsvarande 29 av 60 minuter och sedan vid filens början. Den andra läser i omvänd ordning. Varje läsning ska ge rätt byte inom fem sekunder. Testet använder en lokalt angiven deltagare och stänger av extern sökning. Fel hash, fel filindex, privata torrents och metadata med extra fält utanför info-delen avvisas. När servern tar över slutar telefonen schemalägga hämtning av hela filen. Testet kontrollerar att valet återställs vid återgång.
- **RD+** Kontroll av tillåtna slutlänkar, lokala HTTP-svar med byteintervall, återförsök efter avbrott och spärr mot privata adresser. Testerna använder inget aktivt Real-Debrid-konto.
- **Server** En lokal HTTP-källa levererar en genererad 30 sekunder lång MKV-fil. Testet begär först text vid 16 sekunder, sedan föregående segment. Båda innehåller samma överlappande text med 500 ms fördröjning. Ett senare segment är tomt. FFprobe bekräftar H.264 och AAC vid 16 sekunder med högst 200 ms avvikelse. En återkallad session får ingen ny text.
- **Cast** Vid 29:00 tilldelar en simulerad mottagare ljudet spår 1 och texten spår 7. Kinora väljer spår 7 och kontrollerar att uppspelningen går framåt. Gränssnittstesterna kontrollerar att servern väljs aktivt för respektive källa och att servernamnet visas under uppspelning.

Testerna täcker delarna var för sig. De mäter varken hastighet i ett publikt torrentnät eller uppspelning från en aktiv RD+-länk till en fysisk tv.

## v2.6 och v2.7 i utvecklingsgrenen

### Start och återanslutning

Vi körde samma rörliga 720p-film mot taggen `v2.5.0` och utvecklingsgrenen.
Filmen är 61 minuter lång med två AAC-spår och gles svensk och engelsk text.
Mottagaren hämtar första fragmentet och kontrollerar både den avkodade
bildmarkören och den svenska texten. Markören syns inom 0,75 sekunder
från den begärda tiden.

Varje rad omfattar 20 starter i vart och ett av sex fall. Vi startade vid
0, 12 och 29 minuter, både pausat och med uppspelning. Alla grupper klarade
20 av 20 försök inom 5 sekunder för H.264 och 10 sekunder vid omkodning.
Tiderna anges i millisekunder. p95 är det 114:e värdet av 120 i stigande ordning.

| Version | Video | Median | p95 | Längsta tid |
|---|---|---:|---:|---:|
| v2.5.0 | Kopierad H.264 | 856 | 1 332 | 2 373 |
| Utvecklingsgren | Kopierad H.264 | 756 | 1 074 | 1 306 |
| v2.5.0 | Omkodad 720p | 1 755 | 2 875 | 3 607 |
| Utvecklingsgren | Omkodad 720p | 1 496 | 2 349 | 3 112 |

Belastningen från andra tester varierade. Värdena visar att tidsgränserna
höll i båda körningarna. De räcker inte för att förutsäga en viss
hastighetsvinst på en telefon.

- **Avsändare.** En lokal mottagare läste minst 1 800 fMP4-fragment med
  tillhörande WebVTT. Efter fem sekunders avbrott vid 29:00 återkom rätt
  avkodad bild och svensk text efter 1,34 sekunder. För att korta provtiden
  höjdes FFmpegs inläsningstakt till 15 gånger normal hastighet i testmiljön.
  Ett separat prov pausade i två minuter i realtid. Ett annat bröt
  styranslutningen två gånger och kontrollerade att samma session fortsatte.
- **Hemmaserver.** När Kinora bad FFmpeg 7.1.5 om tolv sekunders
  text vid 29:00 läste det tidigare 182 MB från filen eftersom nästa
  textrad låg långt fram. Nu följer läsningen videons tidsstämplar. I serverprovet
  levererade den lokala HTTP-källan 14,2 MB för den första textförfrågan
  vid 29:00, inklusive text för upp till fyra segment. Testet kräver mindre
  än 32 MiB med just den här testfilen.
- **En timme via servern.** Alla 900 fyrasekunderssegment gick igenom.
  Vi kontrollerade MPEG-TS-paket, svensk WebVTT och ett nytt anrop efter
  avbrottet. Modellen växlade tolv gånger mellan 720p och 480p med
  10 respektive 2 Mbit/s. Med högst 24 sekunders buffert blev väntan
  efter start 0,00 sekunder inklusive ett simulerat avbrott på fem sekunder.
  Modellen summerar faktisk bearbetningstid och beräknad överföringstid
  till mottagaren. Källan var lokal. Den levererade totalt 12,26 GB till
  FFmpeg för en fil på 346 MB eftersom segmenten öppnas separat och
  läsningarna överlappar. Det är en kvarstående kostnad. Mätningen säger
  inte hur mycket data en extern leverantör skickar via Kinoras cache.
- **Mätning i appen.** Cast-protokollet visar när mottagaren rapporterar
  att klockan går framåt. Den faktiska bildkontrollen görs i testmottagaren.
  Appens frivilliga rapport innehåller tider, räknare och fasta kategorier.
  Testet för rapporten kontrollerar att privata värden utelämnas.

### Källor och källbyte

- **HTTPS och simulerad RD+.** En lokal TLS-server med tillfälligt certifikat
  tillhandahåller samma film. En direktlänk och en länk som löper ut efter
  första anropet provas var för sig. FFmpeg avkodar markören vid 29:00 och
  läser en timme med video, andra ljudspåret och svensk text. Ytterligare
  prov avvisar fel byteintervall, ändrad storlek och avvikande filhuvud.
- **En fildelare.** En lokal BitTorrent-session delar testfilen. En separat
  Cast-läsare hämtar scenen vid 29:00 och läser sedan en timme från början.
  Vid upprepade prov tappades delar i skarven mellan två läsningar.
  Med en läsare parkerad vid filslutet klarade sex körningar i följd hela
  förloppet. Ett separat prov utan fildelare kontrollerar att en väntande
  läsning vid 29:00 stängs inom en sekund när källan tas bort.
- **Spelare.** Fyra prov med libmpv och genererade mediefiler kontrollerade
  bland annat att rätt avsnitt öppnades vid 29:00. Svensk text följde med
  från spår 2 till spår 1 när filen byttes. Vid en annan klippning väntade
  spelaren på bekräftelse innan den skrev ny historik.
- **Gränssnitt.** Ett tillägg som aldrig svarar får fördröja den första
  användbara träffen med högst 500 ms jämfört med en ensam snabb leverantör.
  Vid avsnittsbyte avbryts sökningen. En simulerad klocka kontrollerar att
  källbyte blir synligt efter tre sekunders buffring i helskärm.

Testerna mäter källor, Cast-styrning och medieleverans i separata steg.
De använder varken en fysisk Chromecast, ett publikt torrentnät eller
ett aktivt Real-Debrid-konto.

### Kör lokalt

Kör från projektroten på Linux med FFmpeg, libmpv, OpenSSL, Python 3, Rust och
installerade npm-beroenden. Lägg testfilen på en disk med plats för både
original och torrentkopia. Kör de tidskänsliga proven i tur och ordning.

```sh
export KINORA_CAST_CLOCK="$(mktemp -d)/clock.mkv"
sh scripts/cast-clock.sh "$KINORA_CAST_CLOCK" --720p
cargo test --locked -p kinora-cast --lib cast_startup_matrix -- --ignored --nocapture
cargo test --locked -p kinora-cast --lib cast_pause_and_sparse_subtitles -- --ignored --nocapture
cargo test --locked -p kinora-cast --lib sender_episode -- --ignored --nocapture
cargo test --locked -p kinora-server --lib server_episode -- --ignored --nocapture
python3 scripts/check-stream-clock.py
cargo test --locked -p kinora-torrent --lib one_peer_episode -- --ignored --nocapture
cargo test --locked -p kinora-cast -p kinora-server -p kinora-network -p kinora-torrent --lib
cargo test --locked -p kinora-playback --test mpv_playback -- --test-threads=1 resumes_at_29 different_cut a_replacement_stream resumes_from_start_position
npm test -- --maxWorkers=2
```

Utan särskild FFmpeg-konfiguration tar `sender_episode` ungefär en timme.
För jämförelsen med v2.5.0 kör du endast `cast_startup_matrix` på den
taggen med samma genererade fil.

## v2.8 · Uppspelning utan telefon

Kör på en isolerad Linuxdator med FFmpeg, OpenSSL och ledig TCP-port 8009.
Ange datorns egen privata IPv4-adress i `LAN_IP`.

```sh
cargo build --locked -p kinora-server
python3 scripts/test-owned-cast.py target/debug/kinora-server "$LAN_IP" --seconds 900 --queue
```

En simulerad Cast-mottagare använder TLS och hämtar HLS från den riktiga
servern. Under provet med 15 minuter utan anrop från telefonen avkodade
mottagaren totalt 227 segment över två filer. En andra inloggning öppnade
fjärrkontrollen och pausade på 0,71 sekunder. Mottagaren fick bara ett
laddningskommando före återanslutningen.
Provet kontrollerar svensk extern text förskjuten 500 ms och att återkallad
åtkomst stoppar nya segment. Med `--queue` avslutar mottagaren också den
första filen. Ljudets frekvens och första hörbara sampel i nästa fil visar
vilket språkspår som valdes och om fördröjningen på 500 ms följde med.
Svensk inbäddad text ska väljas och den första filens länk ska sluta gälla.
Källorna är genererade. Provet använder varken en fysisk tv eller ett RD-konto.

## v2.9 · Gemensam kö och tittarstatus

```sh
cargo test --locked -p kinora-db profile_sync
cargo test --locked -p kinora-db catalogue_versions
cargo test --locked -p kinora-server --test api
npm test -- src/components/ProfileQueue.test.tsx
```

Två klientdatabaser ändrar samma avsnitt utan kontakt med servern.
Välj mellan 23:30 och 29:00 en gång. Öppna databaserna igen och kontrollera
tittarstatus, kö och nästa avsnitt. En annan profil ska ha kvar sina egna val.
Ett uttryckligt val av sett eller osett ska vinna över en äldre uppdatering.
Kontrollera även språk och textvariant, olika klippningar, avvisade sökvägar
och hemligheter samt uppgradering av schema från v2.5.0 och återställning
av både äldre och nyare säkerhetskopior.

## v2.9.1 · Serverns Cast-uppspelning och Barn

Mätningarna använder en lokal Linuxserver, FFmpeg och en simulerad
Cast-mottagare med TLS. De mäter serverns leverans och den avkodade filen.
Tiderna varierar med datorns belastning. Ingen fysisk tv eller extern
Real-Debrid-inloggning ingick.

| Video med originalbild | Start, körning 1 | Start, körning 2 | Återanslutning och paus |
| --- | ---: | ---: | ---: |
| H.264 | 1,91 s | 4,42 s | 0,11–0,18 s |
| HEVC Main 10 | 2,89 s | 3,47 s | 0,11–0,20 s |

I de fyra korta körningarna avslutades ljudet 514 ms efter bilden med
500 ms inställd förskjutning. Mottagaren hämtade den svenska texten.
Vid automatiskt byte till nästa fil valde servern det engelska ljudspåret
trots att det franska låg först. Testet kontrollerade frekvensen på en
genererad ton, ljudstarten och den inbäddade svenska texten.

**Långtest** Det första accelererade försöket avbröts när anslutningen
stängdes under hämtningen av ett segment. Vid omkörningen begränsades
testklockans försprång så att mottagaren fortsatte svara medan den hämtade
segment. Testet använde `--queue --copy h264 --seconds 5400 --speed 16`.
Den simulerade mottagaren avkodade hela den genererade filmen på 5 401,05 s.
Ljudet slutade 519 ms efter bilden med 500 ms inställd förskjutning.
Återanslutning och paus tog 0,117 s. Två filer gav två LOAD-kommandon
och sammanlagt 2 703 segment. Testet kördes med accelererad klocka och
låg upplösning. Det mäter tidslinjen och övergången till nästa fil.

När mottagaren avvisade HEVC vid start fick den omkodad video från början.
Vid fel mitt i uppspelningen började reservströmmen vid 4,59 s och vid
fastnad buffring vid 4,80 s. Båda var de senast bekräftade positionerna.
Den gamla länken slutade fungera och fjärrkontrollen behöll
samma session.

- En lokal torrentkälla levererade en timmes video med ljud och text.
  Testet kontrollerade bildmarkören vid 29:00 och att servern skapade sin
  arbetsmapp under den angivna datamappen.
- HTTPS-testet kontrollerade hopp till 29:00, svensk text och förnyelse av
  en testlänk. Ett separat test använde appens Rust-klient och den
  dokumenterade nginx-konfigurationen. En ogiltig RD+-länk gav
  `needs_phone` vid 29:00 utan att URL:en syntes i fjärrkontrollen.
- Gränssnittstestet öppnade Barn, bytte från svenska till engelska och
  kontrollerade ordningen på filmer, serier och källor. Spårtestet
  kontrollerade att ett aktivt språkval fungerar även vid återupptagning.

Se [Cast-testerna](CAST.md) och [HTTPS-guiden](LINUX_SERVER.md#rd-over-https).
För torrent och HTTPS används den [genererade testfilen](CAST.md)
i miljövariabeln `KINORA_CAST_CLOCK`.

```sh
cargo test --locked -p kinora-torrent --lib one_peer_episode -- --ignored
python3 scripts/check-stream-clock.py
npm test -- src/pages/Streams.test.tsx src/services/seriesTracks.test.ts
```
